//! Streaming bounded ZIP/TAR/GZIP archive inventory and child extraction without host unpacking.
#![forbid(unsafe_code)]

use boundparse_model::{
    Block, BlockKind, Diagnostic, Document, Embedded, EmbeddedState, EvidenceQuality, IdGenerator,
    Locator, MetadataEntry, PolicyMode, Severity, SourceSpan, sanitize_display_name,
};
use boundparse_policy::{Budget, BudgetError, BudgetKind};
use boundparse_source::{SourceError, SpooledInput};
use flate2::read::GzDecoder;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::io::{Cursor, Read};
use tar::Archive;
use thiserror::Error;
use zip::ZipArchive;

#[derive(Debug, Error)]
pub enum ArchiveError {
    #[error("budget or cancellation limit triggered: {0}")]
    Budget(#[from] BudgetError),
    #[error("source input error: {0}")]
    Source(#[from] SourceError),
    #[error("security policy rejected archive entry ({code}): {message}")]
    SecurityPolicy {
        code: String,
        message: String,
        diagnostics: Vec<Diagnostic>,
    },
    #[error("archive parse error: {0}")]
    Parse(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveKind {
    Zip,
    Tar,
    Gzip,
}

#[derive(Debug, Clone)]
pub struct ChildOutcome {
    pub sha256: String,
    pub media_type: Option<String>,
    pub state: EmbeddedState,
    pub reason: Option<String>,
    pub document: Option<Document>,
    pub nested: Vec<Embedded>,
    pub diagnostics: Vec<Diagnostic>,
    pub override_name: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ArchiveOutput {
    pub metadata: Vec<MetadataEntry>,
    pub blocks: Vec<Block>,
    pub embedded: Vec<Embedded>,
    pub diagnostics: Vec<Diagnostic>,
    pub partial_reasons: Vec<String>,
}

pub struct ArchiveContext<'a> {
    pub kind: ArchiveKind,
    pub mode: PolicyMode,
    pub recursive: bool,
    pub embedded_depth: u32,
    pub parent_doc_id: &'a str,
    pub container_path: &'a [String],
}

pub type ChildDispatch<'a> = &'a mut dyn FnMut(
    &[u8],
    Option<&str>,
    u32,
    &[String],
    &Budget,
    &mut IdGenerator,
) -> Result<ChildOutcome, ArchiveError>;

pub fn parse_archive(
    spooled: &mut SpooledInput,
    ctx: &ArchiveContext<'_>,
    budget: &Budget,
    ids: &mut IdGenerator,
    dispatch: ChildDispatch<'_>,
) -> Result<ArchiveOutput, ArchiveError> {
    if ctx.embedded_depth == 0 {
        budget.consume(BudgetKind::InputBytes, spooled.size_bytes())?;
    }
    let mut state = ArchiveAccum::default();

    match ctx.kind {
        ArchiveKind::Zip => parse_zip(spooled, ctx, budget, ids, dispatch, &mut state)?,
        ArchiveKind::Tar => {
            let handle = spooled.open_handle()?;
            parse_tar_reader(handle, ctx, budget, ids, dispatch, &mut state)?;
        }
        ArchiveKind::Gzip => parse_gzip(spooled, ctx, budget, ids, dispatch, &mut state)?,
    }

    state.metadata.push(MetadataEntry {
        namespace: "archive".to_string(),
        key: "entry_count".to_string(),
        value: state.entry_count.to_string(),
        unit: None,
        raw: None,
    });

    Ok(ArchiveOutput {
        metadata: state.metadata,
        blocks: state.blocks,
        embedded: state.embedded,
        diagnostics: state.diagnostics,
        partial_reasons: state.partial_reasons,
    })
}

#[derive(Default)]
struct ArchiveAccum {
    metadata: Vec<MetadataEntry>,
    blocks: Vec<Block>,
    embedded: Vec<Embedded>,
    diagnostics: Vec<Diagnostic>,
    partial_reasons: Vec<String>,
    entry_count: usize,
}

fn parse_zip(
    spooled: &mut SpooledInput,
    ctx: &ArchiveContext<'_>,
    budget: &Budget,
    ids: &mut IdGenerator,
    dispatch: ChildDispatch<'_>,
    acc: &mut ArchiveAccum,
) -> Result<(), ArchiveError> {
    let handle = spooled.open_handle()?;
    let mut za = ZipArchive::new(handle)
        .map_err(|e| ArchiveError::Parse(format!("invalid ZIP archive: {e}")))?;
    let mut seen_names = HashSet::new();

    for idx in 0..za.len() {
        budget.checkpoint()?;
        if let Err(e) = budget.consume(BudgetKind::ArchiveEntries, 1) {
            acc.partial_reasons.push(e.to_string());
            break;
        }

        let entry = za
            .by_index(idx)
            .map_err(|e| ArchiveError::Parse(format!("corrupt ZIP entry {idx}: {e}")))?;
        let raw_name = entry
            .name()
            .map_err(|e| ArchiveError::Parse(format!("non-UTF8 ZIP entry name: {e}")))?
            .into_owned();
        if entry.is_symlink() {
            return Err(security_reject(
                "archive_symlink_rejected",
                format!("ZIP symlink entry rejected: '{raw_name}'"),
            ));
        }
        let clean = validate_archive_entry_path(&raw_name)?;
        if !seen_names.insert(clean.clone()) {
            return Err(security_reject(
                "zip_duplicate_entry",
                format!("duplicate ZIP archive entry rejected: '{clean}'"),
            ));
        }
        if entry.is_dir() {
            continue;
        }
        acc.entry_count += 1;

        // Always read bounded bytes through budget checks even for metadata/non-recursive inventory?
        // Never trust declared uncompressed size (`entry.size()`); bounded inflate catches zip bombs!
        let data = read_bounded_stream(entry, budget)?;
        record_archive_entry(&raw_name, &clean, &data, ctx, budget, ids, dispatch, acc)?;
    }
    Ok(())
}

fn parse_tar_reader<R: Read>(
    reader: R,
    ctx: &ArchiveContext<'_>,
    budget: &Budget,
    ids: &mut IdGenerator,
    dispatch: ChildDispatch<'_>,
    acc: &mut ArchiveAccum,
) -> Result<(), ArchiveError> {
    let mut tar = Archive::new(reader);
    let entries = tar
        .entries()
        .map_err(|e| ArchiveError::Parse(format!("invalid TAR header stream: {e}")))?;

    for entry_res in entries {
        budget.checkpoint()?;
        if let Err(e) = budget.consume(BudgetKind::ArchiveEntries, 1) {
            acc.partial_reasons.push(e.to_string());
            break;
        }
        let entry =
            entry_res.map_err(|e| ArchiveError::Parse(format!("corrupt TAR entry: {e}")))?;
        let etype = entry.header().entry_type();
        let raw_path = entry
            .path()
            .map_err(|e| ArchiveError::Parse(format!("invalid TAR path: {e}")))?
            .to_string_lossy()
            .into_owned();

        if etype.is_symlink()
            || etype.is_hard_link()
            || etype.is_fifo()
            || etype.is_character_special()
            || etype.is_block_special()
        {
            return Err(security_reject(
                "archive_symlink_or_device_rejected",
                format!("forbidden TAR special/link entry rejected: '{raw_path}'"),
            ));
        }
        let clean = validate_archive_entry_path(&raw_path)?;
        if etype.is_dir() {
            continue;
        }
        if !etype.is_file() {
            continue;
        }
        acc.entry_count += 1;

        let data = read_bounded_stream(entry, budget)?;
        record_archive_entry(&raw_path, &clean, &data, ctx, budget, ids, dispatch, acc)?;
    }
    Ok(())
}

fn parse_gzip(
    spooled: &mut SpooledInput,
    ctx: &ArchiveContext<'_>,
    budget: &Budget,
    ids: &mut IdGenerator,
    dispatch: ChildDispatch<'_>,
    acc: &mut ArchiveAccum,
) -> Result<(), ArchiveError> {
    let handle = spooled.open_handle()?;
    let gz = GzDecoder::new(handle);
    let decompressed = read_bounded_stream(gz, budget)?;

    // Check TAR `ustar` signature at offset 257..262
    if decompressed.len() >= 263 && &decompressed[257..262] == b"ustar" {
        parse_tar_reader(Cursor::new(decompressed), ctx, budget, ids, dispatch, acc)?;
        return Ok(());
    }

    // Single gzip-compressed payload
    acc.entry_count += 1;
    let base_name = spooled
        .sanitized_filename()
        .map(|n| n.strip_suffix(".gz").unwrap_or(n).to_string())
        .unwrap_or_else(|| "payload".to_string());
    let clean = validate_archive_entry_path(&base_name)?;
    record_archive_entry(
        &base_name,
        &clean,
        &decompressed,
        ctx,
        budget,
        ids,
        dispatch,
        acc,
    )?;
    Ok(())
}

fn read_bounded_stream<R: Read>(mut reader: R, budget: &Budget) -> Result<Vec<u8>, ArchiveError> {
    let mut out = Vec::new();
    let mut buf = [0u8; 32 * 1024];
    loop {
        budget.checkpoint()?;
        let n = reader
            .read(&mut buf)
            .map_err(|e| ArchiveError::Parse(format!("corrupt archive compressed stream: {e}")))?;
        if n == 0 {
            break;
        }
        budget.consume(BudgetKind::DecompressedBytes, n as u64)?;
        if out.len().saturating_add(n) as u64 > budget.limits().max_input_bytes {
            return Err(ArchiveError::Budget(BudgetError::LimitExceeded {
                kind: BudgetKind::DecompressedBytes,
                attempted: (out.len() + n) as u64,
                limit: budget.limits().max_input_bytes,
            }));
        }
        out.extend_from_slice(&buf[..n]);
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn record_archive_entry(
    raw_name: &str,
    clean_path: &str,
    data: &[u8],
    ctx: &ArchiveContext<'_>,
    budget: &Budget,
    ids: &mut IdGenerator,
    dispatch: ChildDispatch<'_>,
    acc: &mut ArchiveAccum,
) -> Result<(), ArchiveError> {
    let (sanitized_name, original_name_bytes_b64) = sanitize_display_name(raw_name.as_bytes());
    let sha256 = hex::encode(Sha256::digest(data));
    let emb_id = ids.next_embedded();

    if ctx.mode != PolicyMode::MetadataOnly {
        let label = format!("{clean_path} ({} bytes)", data.len());
        if budget.consume(BudgetKind::Blocks, 1).is_ok()
            && budget
                .consume(BudgetKind::OutputBytes, label.len() as u64)
                .is_ok()
        {
            acc.blocks.push(Block {
                id: ids.next_block(),
                kind: BlockKind::ListItem,
                text: Some(label),
                table: None,
                children: Vec::new(),
                source: vec![SourceSpan {
                    container_path: ctx.container_path.to_vec(),
                    locator: Locator::ByteRange {
                        projection: "archive_manifest".to_string(),
                        start: acc.entry_count.saturating_sub(1),
                        end: acc.entry_count,
                    },
                    quality: EvidenceQuality::Exact,
                }],
            });
        }
    }

    if !ctx.recursive || ctx.mode == PolicyMode::MetadataOnly {
        acc.embedded.push(Embedded {
            id: emb_id,
            parent_id: ctx.parent_doc_id.to_string(),
            sanitized_name,
            original_name_bytes_b64,
            sha256: Some(sha256),
            media_type: None,
            state: EmbeddedState::Skipped,
            reason: Some(if ctx.mode == PolicyMode::MetadataOnly {
                "metadata_only_policy".to_string()
            } else {
                "recursive_disabled_by_policy".to_string()
            }),
            document: None,
        });
        return Ok(());
    }

    let guard = match budget.enter_embedded_at(ctx.embedded_depth) {
        Ok(g) => g,
        Err(e) => {
            acc.partial_reasons.push(e.to_string());
            acc.embedded.push(Embedded {
                id: emb_id,
                parent_id: ctx.parent_doc_id.to_string(),
                sanitized_name,
                original_name_bytes_b64,
                sha256: Some(sha256),
                media_type: None,
                state: EmbeddedState::Skipped,
                reason: Some(e.to_string()),
                document: None,
            });
            return Ok(());
        }
    };

    let mut next_path = ctx.container_path.to_vec();
    next_path.push(clean_path.to_string());
    let outcome = dispatch(
        data,
        Some(clean_path),
        guard.depth(),
        &next_path,
        budget,
        ids,
    )?;

    acc.diagnostics.extend(outcome.diagnostics);
    if matches!(
        outcome.state,
        EmbeddedState::Partial | EmbeddedState::Failed
    ) && let Some(r) = &outcome.reason
    {
        acc.partial_reasons
            .push(format!("entry({clean_path}): {r}"));
    }
    let nested = outcome.nested;
    acc.embedded.push(Embedded {
        id: emb_id,
        parent_id: ctx.parent_doc_id.to_string(),
        sanitized_name: outcome
            .override_name
            .unwrap_or_else(|| clean_path.to_string()),
        original_name_bytes_b64,
        sha256: Some(sha256),
        media_type: outcome.media_type,
        state: outcome.state,
        reason: outcome.reason,
        document: outcome.document,
    });
    acc.embedded.extend(nested);
    Ok(())
}

fn validate_archive_entry_path(raw: &str) -> Result<String, ArchiveError> {
    if raw.contains('\0') {
        return Err(security_reject(
            "archive_path_traversal",
            "null byte in archive entry path".to_string(),
        ));
    }
    if raw.starts_with('/') || raw.starts_with('\\') {
        return Err(security_reject(
            "archive_path_traversal",
            format!("absolute path rejected in archive entry: '{raw}'"),
        ));
    }
    let normalized = raw.replace('\\', "/");
    let mut parts = Vec::new();
    for seg in normalized.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." || seg.contains(':') {
            return Err(security_reject(
                "archive_path_traversal",
                format!("path traversal segment rejected in archive entry: '{raw}'"),
            ));
        }
        parts.push(seg);
    }
    if parts.is_empty() {
        return Ok("entry".to_string());
    }
    Ok(parts.join("/"))
}

fn security_reject(code: &str, message: String) -> ArchiveError {
    let diag = Diagnostic {
        code: code.to_string(),
        severity: Severity::Error,
        stage: "parse".to_string(),
        message: message.clone(),
        locator: None,
        retriable: false,
    };
    ArchiveError::SecurityPolicy {
        code: code.to_string(),
        message,
        diagnostics: vec![diag],
    }
}
