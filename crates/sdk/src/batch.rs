use crate::{Engine, ExtractionError};
use boundparse_model::{Completeness, ExtractOptions, Extraction, InputRef};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;

#[derive(Debug, Clone)]
pub struct BatchConfig {
    pub glob: String,
    pub jobs: usize,
    pub ordered: bool,
    pub allow_partial: bool,
}

impl Default for BatchConfig {
    fn default() -> Self {
        Self {
            glob: "**/*".to_string(),
            jobs: 4,
            ordered: true,
            allow_partial: false,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct BatchItemOutcome {
    pub index: usize,
    pub path: PathBuf,
    pub exit_code: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extraction: Option<Extraction>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct BatchSummary {
    pub total: usize,
    pub succeeded: usize,
    pub partial: usize,
    pub unsupported: usize,
    pub failed: usize,
    pub max_exit_code: u8,
}

/// Discover deterministic lexicographically ordered matching files under `root`.
pub fn discover_batch_files(root: &Path, glob: &str) -> Result<Vec<PathBuf>, ExtractionError> {
    let mut files = Vec::new();
    collect_files_sorted(root, root, glob, &mut files)?;
    files.sort();
    Ok(files)
}

fn collect_files_sorted(
    root: &Path,
    dir: &Path,
    glob: &str,
    out: &mut Vec<PathBuf>,
) -> Result<(), ExtractionError> {
    let entries = std::fs::read_dir(dir)
        .map_err(|e| ExtractionError::Input(boundparse_source::SourceError::Io(e)))?;
    let mut paths: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|de| de.path())).collect();
    paths.sort();

    for path in paths {
        let meta = std::fs::symlink_metadata(&path)
            .map_err(|e| ExtractionError::Input(boundparse_source::SourceError::Io(e)))?;
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            collect_files_sorted(root, &path, glob, out)?;
        } else if meta.is_file() {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            if glob_matches(glob, &rel) {
                out.push(path);
            }
        }
    }
    Ok(())
}

/// Deterministic glob matcher supporting `**`, `*`, `?` across forward-slash paths.
pub fn glob_matches(pattern: &str, candidate: &str) -> bool {
    if pattern == "**/*" || pattern == "*" {
        return true;
    }
    let pat_segs: Vec<&str> = pattern.split('/').collect();
    let cand_segs: Vec<&str> = candidate.split('/').collect();
    match_segs(&pat_segs, &cand_segs)
}

fn match_segs(pat: &[&str], cand: &[&str]) -> bool {
    if pat.is_empty() {
        return cand.is_empty();
    }
    if pat[0] == "**" {
        if match_segs(&pat[1..], cand) {
            return true;
        }
        return !cand.is_empty() && match_segs(pat, &cand[1..]);
    }
    if cand.is_empty() {
        return false;
    }
    match_seg_chars(pat[0].as_bytes(), cand[0].as_bytes()) && match_segs(&pat[1..], &cand[1..])
}

fn match_seg_chars(p: &[u8], s: &[u8]) -> bool {
    match p.first() {
        None => s.is_empty(),
        Some(b'*') => {
            if match_seg_chars(&p[1..], s) {
                return true;
            }
            !s.is_empty() && match_seg_chars(p, &s[1..])
        }
        Some(b'?') => !s.is_empty() && match_seg_chars(&p[1..], &s[1..]),
        Some(&c) => s.first() == Some(&c) && match_seg_chars(&p[1..], &s[1..]),
    }
}

pub(crate) fn run_batch_stream<F>(
    engine: &Engine,
    root: &Path,
    cfg: &BatchConfig,
    opts: &ExtractOptions,
    cancel: &AtomicBool,
    mut on_item: F,
) -> Result<BatchSummary, ExtractionError>
where
    F: FnMut(BatchItemOutcome) -> Result<(), ExtractionError>,
{
    let files = discover_batch_files(root, &cfg.glob)?;
    let mut summary = BatchSummary {
        total: files.len(),
        ..Default::default()
    };
    if files.is_empty() {
        return Ok(summary);
    }

    let worker_count = cfg
        .jobs
        .max(1)
        .min(engine.config.limits.max_active_workers.max(1))
        .min(files.len());
    let next_idx = AtomicUsize::new(0);
    let (tx, rx) = mpsc::sync_channel::<BatchItemOutcome>(worker_count.saturating_mul(2).max(2));

    std::thread::scope(|s| -> Result<(), ExtractionError> {
        for _ in 0..worker_count {
            let tx_w = tx.clone();
            let files_ref = &files;
            let idx_ref = &next_idx;
            s.spawn(move || {
                loop {
                    if cancel.load(Ordering::Acquire) {
                        break;
                    }
                    let idx = idx_ref.fetch_add(1, Ordering::Relaxed);
                    if idx >= files_ref.len() {
                        break;
                    }
                    let path = &files_ref[idx];
                    let res = engine.extract_with_cancel(
                        InputRef::Path {
                            path: path.clone(),
                            filename_hint: None,
                            media_type_hint: None,
                        },
                        opts,
                        cancel,
                    );
                    let item = match res {
                        Ok(ext) => {
                            let code = map_completeness_exit(&ext.completeness, cfg.allow_partial);
                            BatchItemOutcome {
                                index: idx,
                                path: path.clone(),
                                exit_code: code,
                                extraction: Some(ext),
                                error: None,
                            }
                        }
                        Err(e) => {
                            let code = map_error_exit(&e);
                            BatchItemOutcome {
                                index: idx,
                                path: path.clone(),
                                exit_code: code,
                                extraction: None,
                                error: Some(e.to_string()),
                            }
                        }
                    };
                    if tx_w.send(item).is_err() {
                        break;
                    }
                }
            });
        }
        drop(tx);

        let mut next_emit = 0usize;
        let mut reorder: BTreeMap<usize, BatchItemOutcome> = BTreeMap::new();

        for outcome in rx {
            if cfg.ordered {
                reorder.insert(outcome.index, outcome);
                while let Some(ready) = reorder.remove(&next_emit) {
                    record_and_emit(&mut summary, ready, &mut on_item)?;
                    next_emit += 1;
                }
            } else {
                record_and_emit(&mut summary, outcome, &mut on_item)?;
            }
        }
        for (_, remaining) in reorder {
            record_and_emit(&mut summary, remaining, &mut on_item)?;
        }
        Ok(())
    })?;

    Ok(summary)
}

fn record_and_emit<F>(
    summary: &mut BatchSummary,
    item: BatchItemOutcome,
    on_item: &mut F,
) -> Result<(), ExtractionError>
where
    F: FnMut(BatchItemOutcome) -> Result<(), ExtractionError>,
{
    match item.exit_code {
        0 => summary.succeeded += 1,
        3 => summary.unsupported += 1,
        4 => summary.partial += 1,
        _ => summary.failed += 1,
    }
    if item.exit_code != 0 && (item.exit_code > summary.max_exit_code || summary.max_exit_code == 0)
    {
        summary.max_exit_code = item.exit_code;
    }
    on_item(item)
}

fn map_completeness_exit(comp: &Completeness, allow_partial: bool) -> u8 {
    match comp {
        Completeness::Complete => 0,
        Completeness::Partial { .. } => {
            if allow_partial {
                0
            } else {
                4
            }
        }
        Completeness::Unsupported { .. } => 3,
        Completeness::Failed { reason } => {
            if reason.contains("limit") || reason.contains("timeout") || reason.contains("depth") {
                6
            } else {
                5
            }
        }
    }
}

fn map_error_exit(err: &ExtractionError) -> u8 {
    match err {
        ExtractionError::Input(boundparse_source::SourceError::InputTooLarge { .. })
        | ExtractionError::Input(boundparse_source::SourceError::Budget(_))
        | ExtractionError::Budget(_)
        | ExtractionError::QueueFull => 6,
        ExtractionError::Input(boundparse_source::SourceError::Cancelled) => 130,
        ExtractionError::Input(_) | ExtractionError::Detect(_) => 7,
        ExtractionError::Unsupported(_) => 3,
        ExtractionError::SecurityPolicy(_) | ExtractionError::Parse(_) => 5,
        ExtractionError::Policy(_) => 2,
        ExtractionError::IsolationUnavailable => 8,
        ExtractionError::Worker(_) | ExtractionError::Model(_) | ExtractionError::Cache(_) => 9,
    }
}
