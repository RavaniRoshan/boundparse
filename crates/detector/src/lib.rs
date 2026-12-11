//! Magic-byte, bounded container probe, BOM/encoding, and polyglot media-type detection.
#![forbid(unsafe_code)]

use boundparse_model::{Confidence, Detection, Diagnostic, Severity, Signal};
use boundparse_policy::Limits;
use boundparse_source::{SourceError, SpooledInput};
use std::io::{Read, Seek, SeekFrom};
use thiserror::Error;
use zip::ZipArchive;

/// Default bounded sniff prefix length (64 KiB).
pub const DEFAULT_SNIFF_BYTES: usize = 64 * 1024;
const MAX_ZIP_PROBE_ENTRIES: usize = 256;
const MAX_ZIP_MARKER_BYTES: u64 = 256 * 1024;

#[derive(Debug, Error)]
pub enum DetectError {
    #[error("source read failed during detection: {0}")]
    Source(#[from] SourceError),
}

/// Result of media type detection including warnings/conflict diagnostics.
#[derive(Debug, Clone)]
pub struct DetectOutcome {
    pub detection: Detection,
    pub diagnostics: Vec<Diagnostic>,
}

pub struct Detector;

impl Detector {
    /// Detect media type using bounded sniff, magic signatures, container probes, and weak hints.
    pub fn detect(
        spooled: &mut SpooledInput,
        _limits: &Limits,
    ) -> Result<DetectOutcome, DetectError> {
        let prefix = spooled.read_prefix(DEFAULT_SNIFF_BYTES)?;
        let mut evidence = Vec::new();
        let mut alternatives = Vec::new();
        let mut diagnostics = Vec::new();

        if prefix.is_empty() {
            diagnostics.push(Diagnostic {
                code: "empty_input".to_string(),
                severity: Severity::Info,
                stage: "detect".to_string(),
                message: "input is 0 bytes".to_string(),
                locator: None,
                retriable: false,
            });
            return Ok(DetectOutcome {
                detection: Detection {
                    mime: "text/plain".to_string(),
                    confidence: Confidence::Low,
                    evidence: vec![Signal::TextHeuristic {
                        detail: "empty_stream".to_string(),
                    }],
                    alternatives,
                },
                diagnostics,
            });
        }

        // 1. Magic signature checks (highest priority)
        if let Some(pdf_off) = find_pdf_header(&prefix) {
            evidence.push(Signal::MagicBytes {
                description: format!("%PDF- header at offset {pdf_off}"),
            });
            if pdf_off > 0 {
                diagnostics.push(Diagnostic {
                    code: "pdf_header_offset".to_string(),
                    severity: Severity::Warning,
                    stage: "detect".to_string(),
                    message: format!("%PDF- header found at non-zero offset {pdf_off}"),
                    locator: None,
                    retriable: false,
                });
            }
            if has_zip_polyglot_markers(spooled, &prefix)? {
                alternatives.push("application/zip".to_string());
                diagnostics.push(Diagnostic {
                    code: "polyglot_ambiguity".to_string(),
                    severity: Severity::Warning,
                    stage: "detect".to_string(),
                    message: "input contains both PDF header and ZIP signatures (polyglot)"
                        .to_string(),
                    locator: None,
                    retriable: false,
                });
            }
            return finalize(
                "application/pdf",
                Confidence::High,
                evidence,
                alternatives,
                diagnostics,
                spooled,
            );
        }

        if prefix.starts_with(b"\x89PNG\r\n\x1a\n") {
            evidence.push(Signal::MagicBytes {
                description: "PNG signature".to_string(),
            });
            return finalize(
                "image/png",
                Confidence::High,
                evidence,
                alternatives,
                diagnostics,
                spooled,
            );
        }

        if prefix.starts_with(b"\xff\xd8\xff") {
            evidence.push(Signal::MagicBytes {
                description: "JPEG SOI/marker signature".to_string(),
            });
            return finalize(
                "image/jpeg",
                Confidence::High,
                evidence,
                alternatives,
                diagnostics,
                spooled,
            );
        }

        if prefix.starts_with(b"\x1f\x8b") {
            evidence.push(Signal::MagicBytes {
                description: "GZIP magic bytes".to_string(),
            });
            return finalize(
                "application/gzip",
                Confidence::High,
                evidence,
                alternatives,
                diagnostics,
                spooled,
            );
        }

        if prefix.starts_with(b"PK\x03\x04")
            || prefix.starts_with(b"PK\x05\x06")
            || prefix.starts_with(b"PK\x07\x08")
        {
            evidence.push(Signal::MagicBytes {
                description: "ZIP local/central signature".to_string(),
            });
            let (zip_mime, conf) = probe_zip_container(spooled, &mut evidence, &mut diagnostics)?;
            return finalize(zip_mime, conf, evidence, alternatives, diagnostics, spooled);
        }

        if prefix.len() >= 263 && &prefix[257..262] == b"ustar" {
            evidence.push(Signal::MagicBytes {
                description: "POSIX/GNU TAR ustar signature".to_string(),
            });
            return finalize(
                "application/x-tar",
                Confidence::High,
                evidence,
                alternatives,
                diagnostics,
                spooled,
            );
        }

        // 2. BOM + text encoding plausibility
        let (decoded, bom_enc, is_text_plausible) = decode_sniff_text(&prefix);
        if let Some(enc) = bom_enc {
            evidence.push(Signal::BomEncoding {
                encoding: enc.to_string(),
            });
        }
        if !is_text_plausible {
            evidence.push(Signal::TextHeuristic {
                detail: "non_text_binary_bytes".to_string(),
            });
            return finalize(
                "application/octet-stream",
                Confidence::Low,
                evidence,
                alternatives,
                diagnostics,
                spooled,
            );
        }

        let trimmed = decoded.trim_start();
        let lower_head: String = trimmed
            .chars()
            .take(512)
            .collect::<String>()
            .to_ascii_lowercase();

        let ext = spooled
            .sanitized_filename()
            .and_then(|n| n.rsplit('.').next())
            .map(|s| s.to_ascii_lowercase());

        // 3. Text-based format heuristics
        if looks_like_eml(&decoded) {
            evidence.push(Signal::TextHeuristic {
                detail: "rfc5322_mail_headers".to_string(),
            });
            return finalize(
                "message/rfc822",
                Confidence::High,
                evidence,
                alternatives,
                diagnostics,
                spooled,
            );
        }

        if lower_head.starts_with("<!doctype html")
            || lower_head.starts_with("<html")
            || (lower_head.contains("<html") && lower_head.contains("<body"))
        {
            evidence.push(Signal::TextHeuristic {
                detail: "html_document_markers".to_string(),
            });
            return finalize(
                "text/html",
                Confidence::High,
                evidence,
                alternatives,
                diagnostics,
                spooled,
            );
        }

        if lower_head.starts_with("<?xml") || looks_like_xml(trimmed) {
            evidence.push(Signal::TextHeuristic {
                detail: "xml_declaration_or_root_element".to_string(),
            });
            return finalize(
                "application/xml",
                Confidence::High,
                evidence,
                alternatives,
                diagnostics,
                spooled,
            );
        }

        if looks_like_json(&decoded, spooled.size_bytes(), ext.as_deref()) {
            evidence.push(Signal::TextHeuristic {
                detail: "json_object_or_array".to_string(),
            });
            return finalize(
                "application/json",
                Confidence::High,
                evidence,
                alternatives,
                diagnostics,
                spooled,
            );
        }

        if let Some(ref e) = ext {
            evidence.push(Signal::ExtensionHint {
                extension: e.clone(),
            });
        }
        if let Some(hint_mime) = spooled.media_type_hint() {
            evidence.push(Signal::MimeHint {
                media_type: hint_mime.to_string(),
            });
        }

        if looks_like_tsv(&decoded, ext.as_deref()) {
            evidence.push(Signal::TextHeuristic {
                detail: "consistent_tab_delimited_rows".to_string(),
            });
            return finalize(
                "text/tab-separated-values",
                Confidence::Medium,
                evidence,
                alternatives,
                diagnostics,
                spooled,
            );
        }

        if looks_like_csv(&decoded, ext.as_deref()) {
            evidence.push(Signal::TextHeuristic {
                detail: "consistent_comma_delimited_rows".to_string(),
            });
            return finalize(
                "text/csv",
                Confidence::Medium,
                evidence,
                alternatives,
                diagnostics,
                spooled,
            );
        }

        if looks_like_markdown(&decoded, ext.as_deref()) {
            evidence.push(Signal::TextHeuristic {
                detail: "markdown_syntax_or_extension".to_string(),
            });
            return finalize(
                "text/markdown",
                Confidence::Medium,
                evidence,
                alternatives,
                diagnostics,
                spooled,
            );
        }

        evidence.push(Signal::TextHeuristic {
            detail: "plausible_plain_text".to_string(),
        });
        finalize(
            "text/plain",
            Confidence::Medium,
            evidence,
            alternatives,
            diagnostics,
            spooled,
        )
    }
}

fn find_pdf_header(prefix: &[u8]) -> Option<usize> {
    let limit = prefix.len().min(1024);
    prefix[..limit].windows(5).position(|w| w == b"%PDF-")
}

fn has_zip_polyglot_markers(spooled: &SpooledInput, prefix: &[u8]) -> Result<bool, DetectError> {
    if prefix
        .windows(4)
        .any(|w| w == b"PK\x03\x04" || w == b"PK\x05\x06")
    {
        return Ok(true);
    }
    if spooled.size_bytes() > prefix.len() as u64 {
        let mut handle = spooled.open_handle()?;
        let tail_len = spooled.size_bytes().min(4096);
        let start = spooled.size_bytes() - tail_len;
        handle
            .seek(SeekFrom::Start(start))
            .map_err(SourceError::Io)?;
        let mut buf = vec![0u8; tail_len as usize];
        let mut filled = 0usize;
        while filled < buf.len() {
            match handle.read(&mut buf[filled..]) {
                Ok(0) => break,
                Ok(n) => filled += n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(SourceError::Io(e).into()),
            }
        }
        if buf[..filled].windows(4).any(|w| w == b"PK\x05\x06") {
            return Ok(true);
        }
    }
    Ok(false)
}

fn probe_zip_container(
    spooled: &SpooledInput,
    evidence: &mut Vec<Signal>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<(&'static str, Confidence), DetectError> {
    let handle = spooled.open_handle()?;
    let mut archive = match ZipArchive::new(handle) {
        Ok(a) => a,
        Err(e) => {
            diagnostics.push(Diagnostic {
                code: "zip_container_probe_failed".to_string(),
                severity: Severity::Warning,
                stage: "detect".to_string(),
                message: format!("ZIP central directory unreadable during detection: {e}"),
                locator: None,
                retriable: false,
            });
            return Ok(("application/zip", Confidence::Medium));
        }
    };

    let count = archive.len().min(MAX_ZIP_PROBE_ENTRIES);
    if archive.len() > MAX_ZIP_PROBE_ENTRIES {
        diagnostics.push(Diagnostic {
            code: "zip_probe_entry_cap".to_string(),
            severity: Severity::Info,
            stage: "detect".to_string(),
            message: format!(
                "container probe inspected first {MAX_ZIP_PROBE_ENTRIES} of {} entries",
                archive.len()
            ),
            locator: None,
            retriable: false,
        });
    }

    let mut has_content_types = false;
    let mut has_word_doc = false;
    let mut has_xl_wb = false;
    let mut has_ppt_pres = false;
    let mut has_mimetype = false;

    for i in 0..count {
        if let Ok(entry) = archive.by_index_raw(i)
            && let Ok(name) = entry.name()
        {
            match name.as_ref() {
                "[Content_Types].xml" => has_content_types = true,
                "word/document.xml" => has_word_doc = true,
                "xl/workbook.xml" => has_xl_wb = true,
                "ppt/presentation.xml" => has_ppt_pres = true,
                "mimetype" => has_mimetype = true,
                _ => {}
            }
        }
    }

    if has_mimetype && let Ok(mime_bytes) = read_bounded_zip_entry(&mut archive, "mimetype") {
        let s = String::from_utf8_lossy(&mime_bytes).trim().to_string();
        if s == "application/epub+zip" {
            evidence.push(Signal::ContainerProbe {
                marker: "mimetype=application/epub+zip".to_string(),
            });
            return Ok(("application/epub+zip", Confidence::High));
        }
        if s == "application/vnd.oasis.opendocument.text" {
            evidence.push(Signal::ContainerProbe {
                marker: "mimetype=odt".to_string(),
            });
            return Ok(("application/vnd.oasis.opendocument.text", Confidence::High));
        }
        if s == "application/vnd.oasis.opendocument.spreadsheet" {
            evidence.push(Signal::ContainerProbe {
                marker: "mimetype=ods".to_string(),
            });
            return Ok((
                "application/vnd.oasis.opendocument.spreadsheet",
                Confidence::High,
            ));
        }
        if s == "application/vnd.oasis.opendocument.presentation" {
            evidence.push(Signal::ContainerProbe {
                marker: "mimetype=odp".to_string(),
            });
            return Ok((
                "application/vnd.oasis.opendocument.presentation",
                Confidence::High,
            ));
        }
    }

    if has_content_types
        && let Ok(ct_bytes) = read_bounded_zip_entry(&mut archive, "[Content_Types].xml")
    {
        let ct_text = String::from_utf8_lossy(&ct_bytes);
        if ct_text.contains("wordprocessingml.document.main+xml") || has_word_doc {
            evidence.push(Signal::ContainerProbe {
                marker: "OOXML wordprocessingml".to_string(),
            });
            return Ok((
                "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
                Confidence::High,
            ));
        }
        if ct_text.contains("spreadsheetml.sheet.main+xml") || has_xl_wb {
            evidence.push(Signal::ContainerProbe {
                marker: "OOXML spreadsheetml".to_string(),
            });
            return Ok((
                "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
                Confidence::High,
            ));
        }
        if ct_text.contains("presentationml.presentation.main+xml") || has_ppt_pres {
            evidence.push(Signal::ContainerProbe {
                marker: "OOXML presentationml".to_string(),
            });
            return Ok((
                "application/vnd.openxmlformats-officedocument.presentationml.presentation",
                Confidence::High,
            ));
        }
    }

    if has_word_doc {
        evidence.push(Signal::ContainerProbe {
            marker: "word/document.xml".to_string(),
        });
        return Ok((
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            Confidence::High,
        ));
    }
    if has_xl_wb {
        evidence.push(Signal::ContainerProbe {
            marker: "xl/workbook.xml".to_string(),
        });
        return Ok((
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            Confidence::High,
        ));
    }
    if has_ppt_pres {
        evidence.push(Signal::ContainerProbe {
            marker: "ppt/presentation.xml".to_string(),
        });
        return Ok((
            "application/vnd.openxmlformats-officedocument.presentationml.presentation",
            Confidence::High,
        ));
    }

    Ok(("application/zip", Confidence::High))
}

fn read_bounded_zip_entry<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    name: &str,
) -> Result<Vec<u8>, std::io::Error> {
    let entry = archive.by_name(name).map_err(std::io::Error::other)?;
    let mut buf = Vec::new();
    entry.take(MAX_ZIP_MARKER_BYTES).read_to_end(&mut buf)?;
    Ok(buf)
}

fn decode_sniff_text(prefix: &[u8]) -> (String, Option<&'static str>, bool) {
    if prefix.starts_with(&[0xEF, 0xBB, 0xBF]) {
        let s = String::from_utf8_lossy(&prefix[3..]).into_owned();
        return (s, Some("utf-8-bom"), true);
    }
    if prefix.starts_with(&[0xFF, 0xFE]) {
        let (cow, _, _) = encoding_rs::UTF_16LE.decode(&prefix[2..]);
        return (cow.into_owned(), Some("utf-16le"), true);
    }
    if prefix.starts_with(&[0xFE, 0xFF]) {
        let (cow, _, _) = encoding_rs::UTF_16BE.decode(&prefix[2..]);
        return (cow.into_owned(), Some("utf-16be"), true);
    }
    if prefix.contains(&0) {
        return (String::new(), None, false);
    }
    let bad_ctrl = prefix
        .iter()
        .filter(|&&b| b < 0x20 && !matches!(b, b'\t' | b'\n' | b'\r' | 0x0C))
        .count();
    if bad_ctrl * 10 > prefix.len() {
        return (String::new(), None, false);
    }
    let (cow, _, _) = encoding_rs::UTF_8.decode(prefix);
    (cow.into_owned(), None, true)
}

fn looks_like_xml(trimmed: &str) -> bool {
    if !trimmed.starts_with('<') {
        return false;
    }
    let mut reader = quick_xml::Reader::from_str(trimmed);
    reader.config_mut().trim_text(true);
    matches!(
        reader.read_event(),
        Ok(quick_xml::events::Event::Decl(_)) | Ok(quick_xml::events::Event::Start(_))
    )
}

fn looks_like_json(decoded: &str, total_size: u64, ext: Option<&str>) -> bool {
    let trimmed = decoded.trim();
    if !(trimmed.starts_with('{') || trimmed.starts_with('[')) {
        return false;
    }
    if total_size <= DEFAULT_SNIFF_BYTES as u64 {
        match serde_json::from_str::<serde_json::Value>(trimmed) {
            Ok(_) => return true,
            Err(e) if e.to_string().contains("recursion limit exceeded") => return true,
            Err(_) => return ext == Some("json"),
        }
    }
    ext == Some("json")
        || trimmed.starts_with('{') && trimmed.contains(':')
        || (trimmed.starts_with('[') && (trimmed.contains('{') || trimmed.contains('"')))
}

fn looks_like_eml(decoded: &str) -> bool {
    let mut has_from = false;
    let mut has_other_rfc_header = false;
    for line in decoded.lines().take(30) {
        let trimmed = line.trim_end_matches('\r');
        if trimmed.is_empty() {
            break;
        }
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("from:") {
            has_from = true;
        } else if lower.starts_with("subject:")
            || lower.starts_with("mime-version:")
            || lower.starts_with("message-id:")
            || lower.starts_with("date:")
            || lower.starts_with("content-type:")
        {
            has_other_rfc_header = true;
        }
    }
    has_from && has_other_rfc_header
}

fn looks_like_tsv(decoded: &str, ext: Option<&str>) -> bool {
    let lines: Vec<&str> = decoded
        .lines()
        .map(|l| l.trim_end_matches('\r'))
        .filter(|l| !l.trim().is_empty())
        .take(10)
        .collect();
    if lines.len() < 2 {
        return ext == Some("tsv") && lines.first().is_some_and(|l| l.contains('\t'));
    }
    let counts: Vec<usize> = lines.iter().map(|l| l.matches('\t').count()).collect();
    counts[0] >= 1 && counts.iter().all(|&c| c == counts[0])
}

fn looks_like_csv(decoded: &str, ext: Option<&str>) -> bool {
    let lines: Vec<&str> = decoded
        .lines()
        .map(|l| l.trim_end_matches('\r'))
        .filter(|l| !l.trim().is_empty())
        .take(10)
        .collect();
    if ext == Some("csv") && !lines.is_empty() {
        return true;
    }
    if lines.len() < 2 {
        return false;
    }
    let counts: Vec<usize> = lines.iter().map(|l| l.matches(',').count()).collect();
    counts[0] >= 2 && counts.iter().all(|&c| c == counts[0])
}

fn looks_like_markdown(decoded: &str, ext: Option<&str>) -> bool {
    if matches!(ext, Some("md") | Some("markdown")) {
        return true;
    }
    let mut has_heading = false;
    let mut has_other_md = false;
    for line in decoded.lines().take(40) {
        let t = line.trim_start();
        if t.starts_with("# ") || t.starts_with("## ") || t.starts_with("### ") {
            has_heading = true;
        } else if t.starts_with("```") || t.starts_with("- ") || t.starts_with("* ") {
            has_other_md = true;
        }
    }
    has_heading && has_other_md
}

fn extension_expected_family(ext: &str) -> Option<&'static str> {
    match ext {
        "txt" | "log" => Some("text/plain"),
        "md" | "markdown" => Some("text/markdown"),
        "csv" => Some("text/csv"),
        "tsv" => Some("text/tab-separated-values"),
        "json" => Some("application/json"),
        "xml" => Some("application/xml"),
        "html" | "htm" => Some("text/html"),
        "pdf" => Some("application/pdf"),
        "docx" => Some("application/vnd.openxmlformats-officedocument.wordprocessingml.document"),
        "xlsx" => Some("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"),
        "pptx" => Some("application/vnd.openxmlformats-officedocument.presentationml.presentation"),
        "eml" => Some("message/rfc822"),
        "zip" => Some("application/zip"),
        "gz" | "tgz" => Some("application/gzip"),
        "tar" => Some("application/x-tar"),
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        _ => None,
    }
}

fn finalize(
    mime: &str,
    confidence: Confidence,
    evidence: Vec<Signal>,
    alternatives: Vec<String>,
    mut diagnostics: Vec<Diagnostic>,
    spooled: &SpooledInput,
) -> Result<DetectOutcome, DetectError> {
    if let Some(name) = spooled.sanitized_filename()
        && let Some(ext) = name.rsplit('.').next()
        && let Some(expected) = extension_expected_family(&ext.to_ascii_lowercase())
        && expected != mime
    {
        diagnostics.push(Diagnostic {
            code: "hint_conflict".to_string(),
            severity: Severity::Warning,
            stage: "detect".to_string(),
            message: format!(
                "filename extension '.{ext}' suggests '{expected}' but content detected as '{mime}'"
            ),
            locator: None,
            retriable: false,
        });
    }
    if let Some(hint) = spooled.media_type_hint()
        && hint != mime
        && !diagnostics.iter().any(|d| d.code == "hint_conflict")
    {
        diagnostics.push(Diagnostic {
            code: "hint_conflict".to_string(),
            severity: Severity::Warning,
            stage: "detect".to_string(),
            message: format!("caller MIME hint '{hint}' conflicts with detected '{mime}'"),
            locator: None,
            retriable: false,
        });
    }

    Ok(DetectOutcome {
        detection: Detection {
            mime: mime.to_string(),
            confidence,
            evidence,
            alternatives,
        },
        diagnostics,
    })
}
