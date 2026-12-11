//! Bounded PDF page text, metadata, scan detection, and evidence extraction.
#![forbid(unsafe_code)]

use boundparse_model::{
    Block, BlockKind, Diagnostic, EvidenceQuality, IdGenerator, Locator, MetadataEntry, PolicyMode,
    Severity, SourceSpan,
};
use boundparse_policy::{Budget, BudgetError, BudgetKind};
use boundparse_source::SourceError;
use boundparse_source::SpooledInput;
use flate2::read::ZlibDecoder;
use lopdf::content::Content;
use lopdf::{Dictionary, Document, Object, ObjectId};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum PdfError {
    #[error("budget or cancellation limit triggered: {0}")]
    Budget(#[from] BudgetError),
    #[error("source input error: {0}")]
    Source(#[from] SourceError),
    #[error("unsupported PDF feature ({code}): {message}")]
    Unsupported {
        code: String,
        message: String,
        diagnostics: Vec<Diagnostic>,
    },
    #[error("PDF parse error: {0}")]
    Parse(String),
}

#[derive(Debug, Clone)]
pub struct PdfOutput {
    pub metadata: Vec<MetadataEntry>,
    pub blocks: Vec<Block>,
    pub diagnostics: Vec<Diagnostic>,
    pub partial_reasons: Vec<String>,
}

pub fn parse_pdf(
    spooled: &mut SpooledInput,
    mode: PolicyMode,
    ocr_enabled: bool,
    container_path: &[String],
    budget: &Budget,
    ids: &mut IdGenerator,
) -> Result<PdfOutput, PdfError> {
    let raw = spooled.read_all_checked(budget)?;
    let mut diagnostics = Vec::new();
    let mut metadata = Vec::new();
    let mut blocks = Vec::new();
    let mut partial_reasons = Vec::new();

    if !raw.starts_with(b"%PDF-") {
        return Err(PdfError::Parse(
            "missing %PDF- header signature".to_string(),
        ));
    }

    let doc = Document::load_mem(&raw)
        .map_err(|e| PdfError::Parse(format!("failed to parse PDF structure: {e}")))?;

    if doc.is_encrypted() || doc.trailer.get(b"Encrypt").is_ok() {
        let diag = Diagnostic {
            code: "pdf_encrypted_unsupported".to_string(),
            severity: Severity::Error,
            stage: "parse".to_string(),
            message:
                "encrypted PDF detected; password decryption is not enabled without explicit local credentials"
                    .to_string(),
            locator: None,
            retriable: false,
        };
        return Err(PdfError::Unsupported {
            code: "pdf_encrypted_unsupported".to_string(),
            message: diag.message.clone(),
            diagnostics: vec![diag],
        });
    }

    if let Err(e) = budget.consume(BudgetKind::PdfObjects, doc.objects.len() as u64) {
        diagnostics.push(Diagnostic {
            code: "pdf_object_limit_exceeded".to_string(),
            severity: Severity::Warning,
            stage: "parse".to_string(),
            message: e.to_string(),
            locator: None,
            retriable: false,
        });
        return Err(PdfError::Budget(e));
    }

    extract_info_metadata(&doc, &mut metadata);
    check_active_actions(&doc, &mut diagnostics);

    let pages = doc.get_pages();
    metadata.push(MetadataEntry {
        namespace: "pdf".to_string(),
        key: "page_count".to_string(),
        value: pages.len().to_string(),
        unit: None,
        raw: None,
    });

    if mode == PolicyMode::MetadataOnly {
        return Ok(PdfOutput {
            metadata,
            blocks,
            diagnostics,
            partial_reasons,
        });
    }

    let mut total_text_chars = 0usize;
    let mut total_images = 0usize;
    let mut image_draw_ops = 0usize;
    let mut tounicode_warned = false;
    let mut cmap_cache: HashMap<ObjectId, FontMap> = HashMap::new();

    for (page_num, page_id) in pages {
        if budget.consume(BudgetKind::PdfPages, 1).is_err() {
            diagnostics.push(Diagnostic {
                code: "pdf_page_limit_exceeded".to_string(),
                severity: Severity::Warning,
                stage: "parse".to_string(),
                message: format!("stopped extraction at PDF page {page_num} due to page limit"),
                locator: Some(Locator::PdfPage {
                    page: page_num,
                    bbox: None,
                }),
                retriable: false,
            });
            partial_reasons.push("pdf_page_limit_exceeded".to_string());
            break;
        }

        let (font_maps, page_images) = inspect_page_resources(
            &doc,
            page_id,
            page_num,
            budget,
            &mut cmap_cache,
            &mut tounicode_warned,
            &mut diagnostics,
        )?;
        total_images += page_images;

        let content_ids = doc.get_page_contents(page_id);
        let mut page_text = String::new();
        let mut seen_streams = HashSet::new();

        for stream_id in content_ids {
            if !seen_streams.insert(stream_id) {
                diagnostics.push(Diagnostic {
                    code: "pdf_cyclic_content_stream".to_string(),
                    severity: Severity::Warning,
                    stage: "parse".to_string(),
                    message: format!("ignored cyclic PDF content stream on page {page_num}"),
                    locator: Some(Locator::PdfPage {
                        page: page_num,
                        bbox: None,
                    }),
                    retriable: false,
                });
                continue;
            }
            let raw_stream = match decompress_stream_bounded(&doc, stream_id, budget) {
                Ok(bytes) => bytes,
                Err(PdfError::Budget(b)) => return Err(PdfError::Budget(b)),
                Err(e) => {
                    diagnostics.push(Diagnostic {
                        code: "pdf_stream_decode_error".to_string(),
                        severity: Severity::Warning,
                        stage: "parse".to_string(),
                        message: e.to_string(),
                        locator: Some(Locator::PdfPage {
                            page: page_num,
                            bbox: None,
                        }),
                        retriable: false,
                    });
                    partial_reasons.push(format!("pdf_stream_error_page_{page_num}"));
                    continue;
                }
            };

            match Content::decode(&raw_stream) {
                Ok(content) => {
                    let (chunk, draws) = decode_content_ops(&content, &font_maps);
                    image_draw_ops += draws;
                    if !chunk.trim().is_empty() {
                        if !page_text.is_empty() && !page_text.ends_with('\n') {
                            page_text.push('\n');
                        }
                        page_text.push_str(chunk.trim());
                    }
                }
                Err(e) => {
                    diagnostics.push(Diagnostic {
                        code: "pdf_content_malformed".to_string(),
                        severity: Severity::Warning,
                        stage: "parse".to_string(),
                        message: format!("malformed PDF operators on page {page_num}: {e}"),
                        locator: Some(Locator::PdfPage {
                            page: page_num,
                            bbox: None,
                        }),
                        retriable: false,
                    });
                    partial_reasons.push(format!("pdf_content_malformed_page_{page_num}"));
                }
            }
        }

        let cleaned = page_text.trim().to_string();
        if !cleaned.is_empty() {
            total_text_chars += cleaned.chars().filter(|c| !c.is_whitespace()).count();
            if budget.consume(BudgetKind::Blocks, 1).is_err()
                || budget
                    .consume(BudgetKind::OutputBytes, cleaned.len() as u64)
                    .is_err()
            {
                partial_reasons.push("pdf_output_budget_exceeded".to_string());
                break;
            }
            blocks.push(Block {
                id: ids.next_block(),
                kind: BlockKind::Paragraph,
                text: Some(cleaned),
                table: None,
                children: Vec::new(),
                source: vec![SourceSpan {
                    container_path: container_path.to_vec(),
                    locator: Locator::PdfPage {
                        page: page_num,
                        bbox: None,
                    },
                    quality: EvidenceQuality::Derived,
                }],
            });
        }
    }

    if total_text_chars == 0 && (total_images > 0 || image_draw_ops > 0) {
        metadata.push(MetadataEntry {
            namespace: "pdf".to_string(),
            key: "ocr_required".to_string(),
            value: "true".to_string(),
            unit: None,
            raw: None,
        });
        diagnostics.push(Diagnostic {
            code: "pdf_scan_ocr_required".to_string(),
            severity: Severity::Info,
            stage: "parse".to_string(),
            message: "PDF contains image objects with no extractable text; optional OCR required"
                .to_string(),
            locator: None,
            retriable: false,
        });
        if !ocr_enabled {
            partial_reasons.push("pdf_scan_ocr_required".to_string());
        }
    }

    Ok(PdfOutput {
        metadata,
        blocks,
        diagnostics,
        partial_reasons,
    })
}

fn resolve_dict<'a>(
    doc: &'a Document,
    obj: &'a Object,
    visited: &mut HashSet<ObjectId>,
) -> Option<&'a Dictionary> {
    let mut cur = obj;
    for _ in 0..16 {
        match cur {
            Object::Reference(id) => {
                if !visited.insert(*id) {
                    return None;
                }
                cur = doc.get_object(*id).ok()?;
            }
            Object::Dictionary(d) => return Some(d),
            Object::Stream(s) => return Some(&s.dict),
            _ => return None,
        }
    }
    None
}

fn extract_info_metadata(doc: &Document, metadata: &mut Vec<MetadataEntry>) {
    let Ok(info_obj) = doc.trailer.get(b"Info") else {
        return;
    };
    let mut visited = HashSet::new();
    let Some(dict) = resolve_dict(doc, info_obj, &mut visited) else {
        return;
    };
    let keys: &[(&[u8], &str)] = &[
        (b"Title", "title"),
        (b"Author", "author"),
        (b"Subject", "subject"),
        (b"Keywords", "keywords"),
        (b"Creator", "creator"),
        (b"Producer", "producer"),
        (b"CreationDate", "creation_date"),
        (b"ModDate", "mod_date"),
    ];
    for &(raw_key, norm_key) in keys {
        if let Ok(obj) = dict.get(raw_key)
            && let Some(bytes) = resolve_pdf_bytes(doc, obj)
        {
            let text = decode_pdf_string(&bytes);
            if !text.trim().is_empty() {
                metadata.push(MetadataEntry {
                    namespace: "pdf".to_string(),
                    key: norm_key.to_string(),
                    value: text,
                    unit: None,
                    raw: None,
                });
            }
        }
    }
}

fn resolve_pdf_bytes(doc: &Document, obj: &Object) -> Option<Vec<u8>> {
    match obj {
        Object::String(b, _) => Some(b.clone()),
        Object::Reference(id) => {
            if let Ok(Object::String(b, _)) = doc.get_object(*id) {
                Some(b.clone())
            } else {
                None
            }
        }
        _ => None,
    }
}

fn check_active_actions(doc: &Document, diagnostics: &mut Vec<Diagnostic>) {
    let Ok(catalog_ref) = doc.trailer.get(b"Root") else {
        return;
    };
    let mut visited = HashSet::new();
    let Some(cat) = resolve_dict(doc, catalog_ref, &mut visited) else {
        return;
    };
    let has_open_action = cat.get(b"OpenAction").is_ok()
        || cat.get(b"AA").is_ok()
        || cat
            .get(b"Names")
            .ok()
            .and_then(|n| resolve_dict(doc, n, &mut visited))
            .is_some_and(|d| d.get(b"JavaScript").is_ok());

    if has_open_action {
        diagnostics.push(Diagnostic {
            code: "pdf_active_actions_ignored".to_string(),
            severity: Severity::Info,
            stage: "parse".to_string(),
            message: "PDF catalog OpenAction/JavaScript entries ignored (never executed)"
                .to_string(),
            locator: None,
            retriable: false,
        });
    }
}

#[derive(Clone, Default)]
struct FontMap {
    map: HashMap<u32, String>,
    code_bytes: usize,
}

fn inspect_page_resources(
    doc: &Document,
    page_id: ObjectId,
    page_num: u32,
    budget: &Budget,
    cmap_cache: &mut HashMap<ObjectId, FontMap>,
    tounicode_warned: &mut bool,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<(HashMap<String, FontMap>, usize), PdfError> {
    let mut fonts = HashMap::new();
    let mut images = 0usize;

    let Ok(page_obj) = doc.get_object(page_id) else {
        return Ok((fonts, images));
    };
    let mut vis = HashSet::new();
    let Some(page_dict) = resolve_dict(doc, page_obj, &mut vis) else {
        return Ok((fonts, images));
    };

    // Walk page inheritance chain up briefly if Resources sits on /Pages parent.
    let res_obj = page_dict.get(b"Resources").ok().or_else(|| {
        page_dict
            .get(b"Parent")
            .ok()
            .and_then(|p| resolve_dict(doc, p, &mut HashSet::new()))
            .and_then(|pd| pd.get(b"Resources").ok())
    });

    let Some(res_dict) = res_obj.and_then(|r| resolve_dict(doc, r, &mut HashSet::new())) else {
        return Ok((fonts, images));
    };

    if let Ok(xobj_entry) = res_dict.get(b"XObject")
        && let Some(xdict) = resolve_dict(doc, xobj_entry, &mut HashSet::new())
    {
        for (_, val) in xdict.iter() {
            if let Some(d) = resolve_dict(doc, val, &mut HashSet::new())
                && d.get(b"Subtype")
                    .ok()
                    .and_then(|s| s.as_name().ok())
                    .is_some_and(|n| n == b"Image")
            {
                images += 1;
            }
        }
    }

    if let Ok(font_entry) = res_dict.get(b"Font")
        && let Some(fdict) = resolve_dict(doc, font_entry, &mut HashSet::new())
    {
        for (name_bytes, fref) in fdict.iter() {
            let font_name = String::from_utf8_lossy(name_bytes).into_owned();
            let font_id = match fref {
                Object::Reference(id) => Some(*id),
                _ => None,
            };
            if let Some(fid) = font_id
                && let Some(cached) = cmap_cache.get(&fid)
            {
                fonts.insert(font_name, cached.clone());
                continue;
            }
            if let Some(fd) = resolve_dict(doc, fref, &mut HashSet::new()) {
                let mut f_map = FontMap::default();
                let is_cid = fd
                    .get(b"Subtype")
                    .ok()
                    .and_then(|s| s.as_name().ok())
                    .is_some_and(|st| st == b"Type0");
                if let Ok(Object::Reference(tu_id)) = fd.get(b"ToUnicode") {
                    if let Ok(raw_cmap) = decompress_stream_bounded(doc, *tu_id, budget) {
                        f_map = parse_tounicode_cmap(&raw_cmap);
                    }
                } else if is_cid && !*tounicode_warned {
                    *tounicode_warned = true;
                    diagnostics.push(Diagnostic {
                        code: "pdf_font_tounicode_missing".to_string(),
                        severity: Severity::Warning,
                        stage: "parse".to_string(),
                        message: format!(
                            "composite font '/{font_name}' on page {page_num} lacks /ToUnicode map"
                        ),
                        locator: Some(Locator::PdfPage {
                            page: page_num,
                            bbox: None,
                        }),
                        retriable: false,
                    });
                }
                if let Some(fid) = font_id {
                    cmap_cache.insert(fid, f_map.clone());
                }
                fonts.insert(font_name, f_map);
            }
        }
    }

    Ok((fonts, images))
}

fn decompress_stream_bounded(
    doc: &Document,
    id: ObjectId,
    budget: &Budget,
) -> Result<Vec<u8>, PdfError> {
    let stream = doc
        .get_object(id)
        .map_err(|e| PdfError::Parse(format!("missing PDF stream {id:?}: {e}")))?
        .as_stream()
        .map_err(|e| PdfError::Parse(format!("PDF object {id:?} not a stream: {e}")))?;

    let is_flate = match stream.dict.get(b"Filter") {
        Ok(Object::Name(n)) => n == b"FlateDecode",
        Ok(Object::Array(arr)) => arr.len() == 1 && arr[0].as_name().ok() == Some(b"FlateDecode"),
        _ => false,
    };
    let has_predictor = stream.dict.get(b"DecodeParms").is_ok();

    if is_flate && !has_predictor {
        let mut decoder = ZlibDecoder::new(stream.content.as_slice());
        let mut out = Vec::new();
        let mut buf = [0u8; 16 * 1024];
        loop {
            budget.checkpoint()?;
            let n = decoder
                .read(&mut buf)
                .map_err(|e| PdfError::Parse(format!("corrupt PDF FlateDecode stream: {e}")))?;
            if n == 0 {
                break;
            }
            budget.consume(BudgetKind::DecompressedBytes, n as u64)?;
            out.extend_from_slice(&buf[..n]);
        }
        return Ok(out);
    }

    let raw = stream
        .decompressed_content()
        .unwrap_or_else(|_| stream.content.clone());
    budget.consume(BudgetKind::DecompressedBytes, raw.len() as u64)?;
    Ok(raw)
}

fn decode_content_ops(content: &Content, font_maps: &HashMap<String, FontMap>) -> (String, usize) {
    let mut out = String::new();
    let mut current_font: Option<&FontMap> = None;
    let mut image_draws = 0usize;

    for op in &content.operations {
        match op.operator.as_str() {
            "Tf" => {
                if let Some(Object::Name(name)) = op.operands.first() {
                    let key = String::from_utf8_lossy(name);
                    current_font = font_maps.get(key.as_ref());
                }
            }
            "Tj" => {
                if let Some(Object::String(bytes, _)) = op.operands.first() {
                    out.push_str(&decode_pdf_text_operand(bytes, current_font));
                }
            }
            "TJ" => {
                if let Some(Object::Array(arr)) = op.operands.first() {
                    for item in arr {
                        match item {
                            Object::String(bytes, _) => {
                                out.push_str(&decode_pdf_text_operand(bytes, current_font));
                            }
                            Object::Integer(n) if *n < -150 && !out.ends_with([' ', '\n']) => {
                                out.push(' ');
                            }
                            Object::Real(f) if *f < -150.0 && !out.ends_with([' ', '\n']) => {
                                out.push(' ');
                            }
                            _ => {}
                        }
                    }
                }
            }
            "'" | "\"" => {
                if let Some(Object::String(bytes, _)) = op.operands.last() {
                    if !out.is_empty() && !out.ends_with('\n') {
                        out.push('\n');
                    }
                    out.push_str(&decode_pdf_text_operand(bytes, current_font));
                }
            }
            "Td" | "TD" => {
                let dy = op
                    .operands
                    .get(1)
                    .and_then(|o| match o {
                        Object::Integer(i) => Some(*i as f64),
                        Object::Real(f) => Some(*f),
                        _ => None,
                    })
                    .unwrap_or(0.0);
                if dy.abs() > 1.0 {
                    if !out.is_empty() && !out.ends_with('\n') {
                        out.push('\n');
                    }
                } else if !out.is_empty() && !out.ends_with([' ', '\n']) {
                    out.push(' ');
                }
            }
            "T*" | "ET" => {
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
            }
            "Do" => {
                image_draws += 1;
            }
            _ => {}
        }
    }

    (out, image_draws)
}

fn decode_pdf_text_operand(bytes: &[u8], font: Option<&FontMap>) -> String {
    if bytes.starts_with(&[0xFE, 0xFF]) {
        return decode_utf16_be(&bytes[2..]);
    }
    if let Some(fm) = font
        && !fm.map.is_empty()
    {
        let step = fm.code_bytes.clamp(1, 2);
        let mut s = String::new();
        for chunk in bytes.chunks(step) {
            let mut code = 0u32;
            for &b in chunk {
                code = (code << 8) | u32::from(b);
            }
            if let Some(mapped) = fm.map.get(&code) {
                s.push_str(mapped);
            } else if chunk.len() == 1 {
                s.push(winansi_char(chunk[0]));
            }
        }
        return s;
    }
    decode_pdf_string(bytes)
}

fn decode_pdf_string(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return decode_utf16_be(rest);
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_string();
    }
    bytes.iter().map(|&b| winansi_char(b)).collect()
}

fn decode_utf16_be(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&[hi, lo]| u16::from_be_bytes([hi, lo]))
        .collect();
    String::from_utf16_lossy(&units)
}

fn winansi_char(b: u8) -> char {
    if !(0x80..0xA0).contains(&b) {
        return char::from(b);
    }
    match b {
        0x80 => '\u{20AC}',
        0x82 => '\u{201A}',
        0x83 => '\u{0192}',
        0x84 => '\u{201E}',
        0x85 => '\u{2026}',
        0x86 => '\u{2020}',
        0x87 => '\u{2021}',
        0x88 => '\u{02C6}',
        0x89 => '\u{2030}',
        0x8A => '\u{0160}',
        0x8B => '\u{2039}',
        0x8C => '\u{0152}',
        0x91 => '\u{2018}',
        0x92 => '\u{2019}',
        0x93 => '\u{201C}',
        0x94 => '\u{201D}',
        0x95 => '\u{2022}',
        0x96 => '\u{2013}',
        0x97 => '\u{2014}',
        0x98 => '\u{02DC}',
        0x99 => '\u{2122}',
        0x9A => '\u{0161}',
        0x9B => '\u{203A}',
        0x9C => '\u{0153}',
        0x9F => '\u{0178}',
        _ => '\u{FFFD}',
    }
}

fn parse_tounicode_cmap(bytes: &[u8]) -> FontMap {
    let text = String::from_utf8_lossy(bytes);
    let mut map = HashMap::new();
    let mut code_bytes = 1usize;

    let tokens: Vec<&str> = text.split_whitespace().collect();
    let mut i = 0usize;
    while i < tokens.len() {
        match tokens[i] {
            "beginbfchar" => {
                i += 1;
                while i + 1 < tokens.len() && tokens[i] != "endbfchar" {
                    if let (Some((code, len)), Some(dst)) =
                        (parse_hex_code(tokens[i]), parse_hex_unicode(tokens[i + 1]))
                    {
                        code_bytes = code_bytes.max(len);
                        map.insert(code, dst);
                    }
                    i += 2;
                }
            }
            "beginbfrange" => {
                i += 1;
                while i + 2 < tokens.len() && tokens[i] != "endbfrange" {
                    if let (Some((lo, len)), Some((hi, _))) =
                        (parse_hex_code(tokens[i]), parse_hex_code(tokens[i + 1]))
                    {
                        code_bytes = code_bytes.max(len);
                        let target = tokens[i + 2];
                        if let Some((start_u, _)) = parse_hex_code(target) {
                            let span = hi.saturating_sub(lo).min(4096);
                            for offset in 0..=span {
                                if let Some(ch) = char::from_u32(start_u + offset) {
                                    map.insert(lo + offset, ch.to_string());
                                }
                            }
                        }
                    }
                    i += 3;
                }
            }
            _ => i += 1,
        }
    }

    FontMap { map, code_bytes }
}

fn parse_hex_code(tok: &str) -> Option<(u32, usize)> {
    let inner = tok.strip_prefix('<')?.strip_suffix('>')?;
    let val = u32::from_str_radix(inner, 16).ok()?;
    Some((val, (inner.len() / 2).max(1)))
}

fn parse_hex_unicode(tok: &str) -> Option<String> {
    let inner = tok.strip_prefix('<')?.strip_suffix('>')?;
    let mut bytes = Vec::with_capacity(inner.len() / 2);
    for idx in (0..inner.len()).step_by(2) {
        if idx + 2 <= inner.len() {
            bytes.push(u8::from_str_radix(&inner[idx..idx + 2], 16).ok()?);
        }
    }
    Some(decode_utf16_be(&bytes))
}
