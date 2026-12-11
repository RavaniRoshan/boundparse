use boundparse_model::{
    Block, BlockKind, Completeness, Diagnostic, EvidenceQuality, ExtractOptions, Extraction,
    Locator, MetadataEntry, PolicyMode, Severity, SourceSpan,
};
use boundparse_policy::Limits;
use boundparse_source::SpooledInput;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Apply optional local Tesseract OCR on already-validated bounded raster images.
pub(crate) fn apply_optional_ocr(
    spooled: &SpooledInput,
    ext: &mut Extraction,
    options: &ExtractOptions,
    limits: &Limits,
    cancel: &AtomicBool,
) {
    if !options.ocr || options.mode == PolicyMode::MetadataOnly {
        return;
    }
    if matches!(
        ext.completeness,
        Completeness::Failed { .. } | Completeness::Unsupported { .. }
    ) {
        return;
    }

    if ext.document.media_type == "application/pdf" {
        ext.diagnostics.push(Diagnostic {
            code: "ocr_pdf_rasterizer_unavailable".to_string(),
            severity: Severity::Info,
            stage: "ocr".to_string(),
            message:
                "scanned PDF page rasterization requires an external page renderer; image OCR supported directly"
                    .to_string(),
            locator: None,
            retriable: false,
        });
        return;
    }

    if !matches!(ext.document.media_type.as_str(), "image/png" | "image/jpeg") {
        return;
    }

    let Some(tess_bin) = find_tesseract_binary() else {
        ext.diagnostics.push(Diagnostic {
            code: "ocr_engine_unavailable".to_string(),
            severity: Severity::Warning,
            stage: "ocr".to_string(),
            message: "OCR requested (--ocr) but verified local tesseract binary not found"
                .to_string(),
            locator: None,
            retriable: false,
        });
        if options.mode == PolicyMode::BestEffort {
            ext.completeness = Completeness::Partial {
                reasons: vec!["ocr_engine_unavailable".to_string()],
            };
        } else if options.mode == PolicyMode::Strict {
            ext.completeness = Completeness::Failed {
                reason: "ocr_engine_unavailable".to_string(),
            };
        }
        return;
    };

    let Ok(mut handle) = spooled.open_handle() else {
        return;
    };
    let mut img_bytes = Vec::with_capacity((spooled.size_bytes() as usize).min(16 * 1024 * 1024));
    if handle.read_to_end(&mut img_bytes).is_err() {
        return;
    }

    match run_tesseract_stdin(&tess_bin, &img_bytes, limits.ocr_wall_time_ms, cancel) {
        Ok(text) => {
            ext.document.metadata.push(MetadataEntry {
                namespace: "ocr".to_string(),
                key: "engine".to_string(),
                value: "tesseract-local".to_string(),
                unit: None,
                raw: None,
            });
            ext.document.metadata.push(MetadataEntry {
                namespace: "ocr".to_string(),
                key: "language".to_string(),
                value: "eng".to_string(),
                unit: None,
                raw: None,
            });
            let trimmed = text.trim().to_string();
            if !trimmed.is_empty() {
                let max_num = ext
                    .document
                    .blocks
                    .iter()
                    .filter_map(|b| b.id.strip_prefix('b').and_then(|s| s.parse::<u64>().ok()))
                    .max()
                    .unwrap_or(0);
                let block_id = format!("b{}", max_num + 1);
                ext.document.blocks.push(Block {
                    id: block_id,
                    kind: BlockKind::Paragraph,
                    text: Some(trimmed),
                    table: None,
                    children: Vec::new(),
                    source: vec![SourceSpan {
                        container_path: Vec::new(),
                        locator: Locator::ByteRange {
                            projection: "ocr_text".to_string(),
                            start: 0,
                            end: img_bytes.len(),
                        },
                        quality: EvidenceQuality::Approximate,
                    }],
                });
            }
            ext.diagnostics.push(Diagnostic {
                code: "ocr_text_extracted".to_string(),
                severity: Severity::Info,
                stage: "ocr".to_string(),
                message: "extracted approximate OCR text via local tesseract subprocess"
                    .to_string(),
                locator: None,
                retriable: false,
            });
        }
        Err(msg) => {
            ext.diagnostics.push(Diagnostic {
                code: "ocr_execution_failed".to_string(),
                severity: Severity::Warning,
                stage: "ocr".to_string(),
                message: msg.clone(),
                locator: None,
                retriable: false,
            });
            if options.mode == PolicyMode::Strict {
                ext.completeness = Completeness::Failed { reason: msg };
            } else if matches!(ext.completeness, Completeness::Complete) {
                ext.completeness = Completeness::Partial { reasons: vec![msg] };
            }
        }
    }
}

fn find_tesseract_binary() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("BOUNDPARSE_TESSERACT_BIN") {
        let pb = PathBuf::from(p);
        if pb.is_file() {
            return Some(pb);
        }
    }
    for cand in ["/usr/bin/tesseract", "/usr/local/bin/tesseract"] {
        let p = Path::new(cand);
        if p.is_file() {
            return Some(p.to_path_buf());
        }
    }
    None
}

fn run_tesseract_stdin(
    bin: &Path,
    bytes: &[u8],
    timeout_ms: u64,
    cancel: &AtomicBool,
) -> Result<String, String> {
    let mut child = Command::new(bin)
        .args(["stdin", "stdout", "--psm", "6", "-l", "eng"])
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("failed spawning tesseract: {e}"))?;

    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| "tesseract stdin missing".to_string())?;
    std::thread::scope(|s| {
        s.spawn(|| {
            let _ = stdin.write_all(bytes);
            drop(stdin);
        });
        let timeout = Duration::from_millis(timeout_ms.max(100));
        let start = Instant::now();
        loop {
            if cancel.load(Ordering::Acquire) {
                let _ = child.kill();
                let _ = child.wait();
                return Err("ocr_cancelled".to_string());
            }
            if start.elapsed() >= timeout {
                let _ = child.kill();
                let _ = child.wait();
                return Err("ocr_timeout_exceeded".to_string());
            }
            match child.try_wait() {
                Ok(Some(status)) => {
                    let mut out = Vec::new();
                    if let Some(mut stdout) = child.stdout.take() {
                        let _ = stdout.read_to_end(&mut out);
                    }
                    if status.success() {
                        return Ok(String::from_utf8_lossy(&out).into_owned());
                    }
                    let mut err_buf = String::new();
                    if let Some(mut stderr) = child.stderr.take() {
                        let _ = stderr.read_to_string(&mut err_buf);
                    }
                    return Err(format!("tesseract exited {}: {}", status, err_buf.trim()));
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(15)),
                Err(e) => return Err(format!("wait failed: {e}")),
            }
        }
    })
}
