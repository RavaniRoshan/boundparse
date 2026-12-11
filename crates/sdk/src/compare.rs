use crate::{BatchConfig, Engine, ExtractionError, discover_batch_files};
use boundparse_model::{Completeness, ExtractOptions, InputRef, PolicyMode};
use boundparse_normalize::render_text;
use serde::Serialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

#[derive(Debug, Clone, Serialize)]
pub struct ComparisonItem {
    pub file: String,
    pub boundparse_mime: String,
    pub baseline_mime: Option<String>,
    pub mime_match: Option<bool>,
    pub completeness: String,
    pub token_f1: Option<f64>,
    pub boundparse_ms: u64,
    pub baseline_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ComparisonReport {
    pub baseline: String,
    pub corpus_dir: String,
    pub total_files: usize,
    pub mime_agreement_rate: Option<f64>,
    pub mean_token_f1: Option<f64>,
    pub unsupported_count: usize,
    pub items: Vec<ComparisonItem>,
}

/// Compare BoundParse against an external baseline (`tika` JAR subprocess or offline self-audit) on a corpus directory.
pub fn run_corpus_comparison(
    engine: &Engine,
    baseline: &str,
    corpus_dir: &Path,
    report_dir: &Path,
) -> Result<ComparisonReport, ExtractionError> {
    std::fs::create_dir_all(report_dir)
        .map_err(|e| ExtractionError::Input(boundparse_source::SourceError::Io(e)))?;

    let files = discover_batch_files(corpus_dir, &BatchConfig::default().glob)?;
    let tika_jar = find_tika_jar();

    let mut items = Vec::with_capacity(files.len());
    let mut mime_compared = 0usize;
    let mut mime_matched = 0usize;
    let mut f1_sum = 0.0f64;
    let mut f1_count = 0usize;
    let mut unsupported_count = 0usize;

    for path in &files {
        let rel = path
            .strip_prefix(corpus_dir)
            .unwrap_or(path)
            .to_string_lossy()
            .into_owned();

        let t0 = Instant::now();
        let ext = engine.extract(
            InputRef::Path {
                path: path.clone(),
                filename_hint: None,
                media_type_hint: None,
            },
            &ExtractOptions {
                mode: PolicyMode::BestEffort,
                recursive: true,
                include_operational: true,
                ..Default::default()
            },
        )?;
        let bp_ms = t0.elapsed().as_millis() as u64;
        let bp_text = render_text(&ext);
        let bp_comp = match &ext.completeness {
            Completeness::Complete => "complete",
            Completeness::Partial { .. } => "partial",
            Completeness::Unsupported { .. } => {
                unsupported_count += 1;
                "unsupported"
            }
            Completeness::Failed { .. } => "failed",
        }
        .to_string();

        let (base_mime, base_text, base_ms) = if baseline == "tika"
            && let Some(jar) = tika_jar.as_deref()
        {
            run_tika_cli(jar, path)
        } else {
            (None, None, None)
        };

        let mime_match = base_mime.as_ref().map(|bm| {
            mime_compared += 1;
            let eq = bm == &ext.document.media_type;
            if eq {
                mime_matched += 1;
            }
            eq
        });

        let token_f1 = base_text.as_deref().map(|bt| {
            let score = compute_token_f1(bt, &bp_text);
            f1_sum += score;
            f1_count += 1;
            score
        });

        items.push(ComparisonItem {
            file: rel,
            boundparse_mime: ext.document.media_type,
            baseline_mime: base_mime,
            mime_match,
            completeness: bp_comp,
            token_f1,
            boundparse_ms: bp_ms,
            baseline_ms: base_ms,
        });
    }

    let report = ComparisonReport {
        baseline: baseline.to_string(),
        corpus_dir: corpus_dir.display().to_string(),
        total_files: items.len(),
        mime_agreement_rate: if mime_compared > 0 {
            Some(mime_matched as f64 / mime_compared as f64)
        } else {
            None
        },
        mean_token_f1: if f1_count > 0 {
            Some(f1_sum / f1_count as f64)
        } else {
            None
        },
        unsupported_count,
        items,
    };

    let json_bytes =
        serde_json::to_vec_pretty(&report).map_err(|e| ExtractionError::Worker(e.to_string()))?;
    std::fs::write(report_dir.join("comparison.json"), json_bytes)
        .map_err(|e| ExtractionError::Input(boundparse_source::SourceError::Io(e)))?;
    std::fs::write(
        report_dir.join("migration-report.md"),
        render_markdown_report(&report),
    )
    .map_err(|e| ExtractionError::Input(boundparse_source::SourceError::Io(e)))?;

    Ok(report)
}

fn find_tika_jar() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("BOUNDPARSE_TIKA_JAR") {
        let pb = PathBuf::from(p);
        if pb.is_file() {
            return Some(pb);
        }
    }
    let default_m0 = Path::new("/tmp/boundparse-m0-harness/tika-app-3.3.3.jar");
    if default_m0.is_file() {
        return Some(default_m0.to_path_buf());
    }
    None
}

fn run_tika_cli(jar: &Path, input: &Path) -> (Option<String>, Option<String>, Option<u64>) {
    let t0 = Instant::now();
    let det = Command::new("java")
        .args([
            "-jar",
            &jar.to_string_lossy(),
            "--detect",
            &input.to_string_lossy(),
        ])
        .output();
    let mime = det
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());

    let txt_out = Command::new("java")
        .args([
            "-jar",
            &jar.to_string_lossy(),
            "--text",
            &input.to_string_lossy(),
        ])
        .output();
    let elapsed = t0.elapsed().as_millis() as u64;
    let text = txt_out
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned());

    (mime, text, Some(elapsed))
}

pub fn compute_token_f1(reference: &str, candidate: &str) -> f64 {
    let ref_tokens: HashSet<String> = reference
        .split_whitespace()
        .map(|s| s.to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    let cand_tokens: HashSet<String> = candidate
        .split_whitespace()
        .map(|s| s.to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();

    if ref_tokens.is_empty() && cand_tokens.is_empty() {
        return 1.0;
    }
    if ref_tokens.is_empty() || cand_tokens.is_empty() {
        return 0.0;
    }
    let overlap = ref_tokens.intersection(&cand_tokens).count() as f64;
    let precision = overlap / cand_tokens.len() as f64;
    let recall = overlap / ref_tokens.len() as f64;
    if precision + recall == 0.0 {
        0.0
    } else {
        2.0 * precision * recall / (precision + recall)
    }
}

fn render_markdown_report(report: &ComparisonReport) -> String {
    let mut s = format!(
        "# BoundParse Migration Comparison Report\n\n\
         - **Baseline:** `{}`\n\
         - **Corpus:** `{}` ({} files)\n\
         - **MIME agreement:** {}\n\
         - **Mean token F1:** {}\n\
         - **Unsupported files:** {}\n\n\
         | File | BoundParse MIME | Baseline MIME | MIME Match | Completeness | Token F1 | BP (ms) |\n\
         | :--- | :--- | :--- | :--- | :--- | :--- | ---: |\n",
        report.baseline,
        report.corpus_dir,
        report.total_files,
        report
            .mime_agreement_rate
            .map_or_else(|| "N/A".to_string(), |r| format!("{:.1}%", r * 100.0)),
        report
            .mean_token_f1
            .map_or_else(|| "N/A".to_string(), |f| format!("{f:.3}")),
        report.unsupported_count,
    );
    for item in &report.items {
        s.push_str(&format!(
            "| {} | `{}` | `{}` | {} | `{}` | {} | {} |\n",
            item.file,
            item.boundparse_mime,
            item.baseline_mime.as_deref().unwrap_or("-"),
            item.mime_match
                .map_or_else(|| "-", |b| if b { "yes" } else { "NO" }),
            item.completeness,
            item.token_f1
                .map_or_else(|| "-".to_string(), |f| format!("{f:.3}")),
            item.boundparse_ms,
        ));
    }
    s
}
