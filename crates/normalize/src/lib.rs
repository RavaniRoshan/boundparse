//! Deterministic block ordering, safe renderers, and deterministic chunking.
#![forbid(unsafe_code)]

use boundparse_model::{Block, BlockKind, ChunkOptions, Document, Extraction, SourceSpan};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Deterministic normalized text chunk carrying source provenance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextChunk {
    pub index: usize,
    pub text: String,
    pub char_start: usize,
    pub char_end: usize,
    pub source: Vec<SourceSpan>,
}

/// Render an extraction into normalized LF-separated plain text.
pub fn render_text(ext: &Extraction) -> String {
    let mut out = String::new();
    render_doc_text(&ext.document, &mut out);
    for emb in &ext.embedded {
        if let Some(doc) = &emb.document {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(&format!("\n[embedded: {}]\n", emb.sanitized_name));
            render_doc_text(doc, &mut out);
        }
    }
    out
}

/// Render a single document's blocks into normalized LF-separated plain text.
pub fn render_doc_text(doc: &Document, out: &mut String) {
    let block_map: HashMap<&str, &Block> = doc.blocks.iter().map(|b| (b.id.as_str(), b)).collect();
    let mut visited = std::collections::HashSet::new();

    for block in &doc.blocks {
        if visited.contains(block.id.as_str()) {
            continue;
        }
        render_block_text(block, &block_map, &mut visited, out);
    }
}

fn render_block_text<'a>(
    block: &'a Block,
    map: &HashMap<&'a str, &'a Block>,
    visited: &mut std::collections::HashSet<&'a str>,
    out: &mut String,
) {
    if !visited.insert(block.id.as_str()) {
        return;
    }
    match &block.kind {
        BlockKind::Table => {
            for child_id in &block.children {
                if let Some(child) = map.get(child_id.as_str()) {
                    render_block_text(child, map, visited, out);
                }
            }
        }
        BlockKind::Row => {
            let mut cells = Vec::new();
            for child_id in &block.children {
                if let Some(child) = map.get(child_id.as_str())
                    && visited.insert(child.id.as_str())
                {
                    let val = child
                        .table
                        .as_ref()
                        .map(|t| t.raw_display.as_str())
                        .or(child.text.as_deref())
                        .unwrap_or("");
                    cells.push(val);
                }
            }
            if !cells.is_empty() {
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str(&cells.join("\t"));
                out.push('\n');
            }
        }
        _ => {
            if let Some(text) = &block.text {
                let normalized = normalize_lf(text);
                if !normalized.is_empty() {
                    if !out.is_empty() && !out.ends_with('\n') {
                        out.push('\n');
                    }
                    out.push_str(&normalized);
                    if !out.ends_with('\n') {
                        out.push('\n');
                    }
                }
            }
            for child_id in &block.children {
                if let Some(child) = map.get(child_id.as_str()) {
                    render_block_text(child, map, visited, out);
                }
            }
        }
    }
}

/// Render extracted content as context-escaped CommonMark Markdown (untrusted data; active HTML neutralized).
pub fn render_markdown(ext: &Extraction) -> String {
    let mut out = String::new();
    render_doc_markdown(&ext.document, &mut out);
    for emb in &ext.embedded {
        if let Some(doc) = &emb.document {
            out.push_str(&format!(
                "\n---\n\n## Embedded: {}\n\n",
                escape_markdown_inline(&emb.sanitized_name)
            ));
            render_doc_markdown(doc, &mut out);
        }
    }
    out
}

fn render_doc_markdown(doc: &Document, out: &mut String) {
    let block_map: HashMap<&str, &Block> = doc.blocks.iter().map(|b| (b.id.as_str(), b)).collect();
    let mut visited = std::collections::HashSet::new();
    for block in &doc.blocks {
        if visited.contains(block.id.as_str()) {
            continue;
        }
        render_block_markdown(block, &block_map, &mut visited, out);
    }
}

fn render_block_markdown<'a>(
    block: &'a Block,
    map: &HashMap<&'a str, &'a Block>,
    visited: &mut std::collections::HashSet<&'a str>,
    out: &mut String,
) {
    if !visited.insert(block.id.as_str()) {
        return;
    }
    match &block.kind {
        BlockKind::Heading { level } => {
            let lvl = (*level).clamp(1, 6) as usize;
            let text = block.text.as_deref().unwrap_or("");
            out.push_str(&"#".repeat(lvl));
            out.push(' ');
            out.push_str(&escape_markdown_inline(&normalize_lf(text)));
            out.push_str("\n\n");
        }
        BlockKind::Paragraph => {
            if let Some(text) = &block.text {
                let norm = normalize_lf(text);
                if !norm.is_empty() {
                    out.push_str(&escape_markdown_inline(&norm));
                    out.push_str("\n\n");
                }
            }
        }
        BlockKind::ListItem => {
            if let Some(text) = &block.text {
                out.push_str("- ");
                out.push_str(&escape_markdown_inline(&normalize_lf(text)));
                out.push('\n');
            }
        }
        BlockKind::Quote => {
            if let Some(text) = &block.text {
                for line in normalize_lf(text).lines() {
                    out.push_str("> ");
                    out.push_str(&escape_markdown_inline(line));
                    out.push('\n');
                }
                out.push('\n');
            }
        }
        BlockKind::Code => {
            if let Some(text) = &block.text {
                let norm = normalize_lf(text);
                let fence = if norm.contains("```") { "~~~~" } else { "```" };
                out.push_str(fence);
                out.push('\n');
                out.push_str(&norm);
                if !norm.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str(fence);
                out.push_str("\n\n");
            }
        }
        BlockKind::Separator => out.push_str("---\n\n"),
        BlockKind::ImageReference => {
            if let Some(text) = &block.text {
                out.push_str(&format!("[Image: {}]\n\n", escape_markdown_inline(text)));
            }
        }
        BlockKind::Table => {
            let mut first_row = true;
            for child_id in &block.children {
                if let Some(row) = map.get(child_id.as_str())
                    && visited.insert(row.id.as_str())
                {
                    let mut cells = Vec::new();
                    for cell_id in &row.children {
                        if let Some(cell) = map.get(cell_id.as_str())
                            && visited.insert(cell.id.as_str())
                        {
                            let raw = cell
                                .table
                                .as_ref()
                                .map(|t| t.raw_display.as_str())
                                .or(cell.text.as_deref())
                                .unwrap_or("");
                            cells.push(escape_markdown_inline(raw).replace('|', "\\|"));
                        }
                    }
                    if !cells.is_empty() {
                        out.push('|');
                        for c in &cells {
                            out.push(' ');
                            out.push_str(c);
                            out.push_str(" |");
                        }
                        out.push('\n');
                        if first_row {
                            out.push('|');
                            for _ in &cells {
                                out.push_str(" --- |");
                            }
                            out.push('\n');
                            first_row = false;
                        }
                    }
                }
            }
            out.push('\n');
        }
        BlockKind::Row | BlockKind::Cell | BlockKind::Document => {
            if let Some(text) = &block.text {
                out.push_str(&escape_markdown_inline(&normalize_lf(text)));
                out.push('\n');
            }
            for child_id in &block.children {
                if let Some(child) = map.get(child_id.as_str()) {
                    render_block_markdown(child, map, visited, out);
                }
            }
        }
    }
}

/// Render extracted content into escaped HTML with active tags and unsafe URIs neutralized.
pub fn render_html(ext: &Extraction) -> String {
    let mut out = String::from("<article class=\"boundparse-doc\">\n");
    render_doc_html(&ext.document, &mut out);
    out.push_str("</article>\n");
    out
}

fn render_doc_html(doc: &Document, out: &mut String) {
    let block_map: HashMap<&str, &Block> = doc.blocks.iter().map(|b| (b.id.as_str(), b)).collect();
    let mut visited = std::collections::HashSet::new();
    for block in &doc.blocks {
        if visited.contains(block.id.as_str()) {
            continue;
        }
        render_block_html(block, &block_map, &mut visited, out);
    }
}

fn render_block_html<'a>(
    block: &'a Block,
    map: &HashMap<&'a str, &'a Block>,
    visited: &mut std::collections::HashSet<&'a str>,
    out: &mut String,
) {
    if !visited.insert(block.id.as_str()) {
        return;
    }
    match &block.kind {
        BlockKind::Heading { level } => {
            let lvl = (*level).clamp(1, 6);
            let txt = escape_html(block.text.as_deref().unwrap_or(""));
            out.push_str(&format!("<h{lvl}>{txt}</h{lvl}>\n"));
        }
        BlockKind::Paragraph => {
            if let Some(t) = &block.text {
                out.push_str(&format!("<p>{}</p>\n", escape_html(t)));
            }
        }
        BlockKind::ListItem => {
            if let Some(t) = &block.text {
                out.push_str(&format!("<li>{}</li>\n", escape_html(t)));
            }
        }
        BlockKind::Code => {
            if let Some(t) = &block.text {
                out.push_str(&format!("<pre><code>{}</code></pre>\n", escape_html(t)));
            }
        }
        BlockKind::Quote => {
            if let Some(t) = &block.text {
                out.push_str(&format!("<blockquote>{}</blockquote>\n", escape_html(t)));
            }
        }
        BlockKind::Separator => out.push_str("<hr />\n"),
        BlockKind::ImageReference => {
            if let Some(t) = &block.text {
                out.push_str(&format!("<p class=\"image-ref\">{}</p>\n", escape_html(t)));
            }
        }
        BlockKind::Table => {
            out.push_str("<table>\n");
            for child_id in &block.children {
                if let Some(row) = map.get(child_id.as_str()) {
                    render_block_html(row, map, visited, out);
                }
            }
            out.push_str("</table>\n");
        }
        BlockKind::Row => {
            out.push_str("<tr>");
            for child_id in &block.children {
                if let Some(cell) = map.get(child_id.as_str()) {
                    render_block_html(cell, map, visited, out);
                }
            }
            out.push_str("</tr>\n");
        }
        BlockKind::Cell => {
            let val = block
                .table
                .as_ref()
                .map(|t| t.raw_display.as_str())
                .or(block.text.as_deref())
                .unwrap_or("");
            out.push_str(&format!("<td>{}</td>", escape_html(val)));
        }
        BlockKind::Document => {
            for child_id in &block.children {
                if let Some(child) = map.get(child_id.as_str()) {
                    render_block_html(child, map, visited, out);
                }
            }
        }
    }
}

/// Render table rows (or document text blocks) as CSV, neutralizing spreadsheet formula injection by default.
pub fn render_csv(ext: &Extraction, raw: bool) -> String {
    let mut out = String::new();
    let block_map: HashMap<&str, &Block> = ext
        .document
        .blocks
        .iter()
        .map(|b| (b.id.as_str(), b))
        .collect();
    let mut visited = std::collections::HashSet::new();
    let mut emitted_row = false;

    for block in &ext.document.blocks {
        if block.kind == BlockKind::Row && visited.insert(block.id.as_str()) {
            let mut fields = Vec::new();
            for cell_id in &block.children {
                if let Some(cell) = block_map.get(cell_id.as_str())
                    && visited.insert(cell.id.as_str())
                {
                    let val = cell
                        .table
                        .as_ref()
                        .map(|t| t.raw_display.as_str())
                        .or(cell.text.as_deref())
                        .unwrap_or("");
                    fields.push(csv_escape_field(val, raw));
                }
            }
            if !fields.is_empty() {
                out.push_str(&fields.join(","));
                out.push('\n');
                emitted_row = true;
            }
        }
    }

    if !emitted_row {
        out.push_str("block_id,kind,text\n");
        for block in &ext.document.blocks {
            if let Some(t) = &block.text {
                let kind_str = format!("{:?}", block.kind);
                out.push_str(&format!(
                    "{},{},{}\n",
                    csv_escape_field(&block.id, raw),
                    csv_escape_field(&kind_str, raw),
                    csv_escape_field(t, raw)
                ));
            }
        }
    }
    out
}

/// Deterministically chunk extracted document text while keeping source provenance.
pub fn chunk_document(ext: &Extraction, opts: &ChunkOptions) -> Vec<TextChunk> {
    let max_chars = opts.max_chars.max(1);
    let overlap = opts.overlap_chars.min(max_chars.saturating_sub(1));
    let step = (max_chars - overlap).max(1);

    let mut full_text = String::new();
    let mut char_spans: Vec<(usize, usize, Vec<SourceSpan>)> = Vec::new();
    for block in &ext.document.blocks {
        if let Some(text) = &block.text {
            let norm = normalize_lf(text);
            if norm.is_empty() {
                continue;
            }
            if !full_text.is_empty() {
                full_text.push('\n');
            }
            let start = full_text.chars().count();
            full_text.push_str(&norm);
            let end = full_text.chars().count();
            char_spans.push((start, end, block.source.clone()));
        }
    }

    let chars: Vec<char> = full_text.chars().collect();
    if chars.is_empty() {
        return Vec::new();
    }

    let mut chunks = Vec::new();
    let mut pos = 0usize;
    let mut index = 0usize;
    while pos < chars.len() {
        let end = (pos + max_chars).min(chars.len());
        let text: String = chars[pos..end].iter().collect();
        let mut source = Vec::new();
        for (s, e, spans) in &char_spans {
            if *e > pos && *s < end {
                source.extend(spans.iter().cloned());
            }
        }
        chunks.push(TextChunk {
            index,
            text,
            char_start: pos,
            char_end: end,
            source,
        });
        if end == chars.len() {
            break;
        }
        pos += step;
        index += 1;
    }
    chunks
}

/// Safe link URL policy check (rejects javascript:, data:, vbscript:).
pub fn is_safe_link_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    if lower.starts_with("javascript:")
        || lower.starts_with("data:")
        || lower.starts_with("vbscript:")
    {
        return false;
    }
    true
}

pub fn normalize_lf(input: &str) -> String {
    input.replace("\r\n", "\n").replace('\r', "\n")
}

pub fn escape_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

pub fn escape_markdown_inline(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\\' | '`' | '*' | '_' | '[' | ']' | '(' | ')' | '#' | '~' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out
}

fn csv_escape_field(val: &str, raw: bool) -> String {
    let neutralized = if !raw
        && val
            .as_bytes()
            .first()
            .is_some_and(|b| matches!(b, b'=' | b'+' | b'-' | b'@' | b'\t' | b'\r'))
    {
        format!("'{val}")
    } else {
        val.to_string()
    };

    if neutralized.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", neutralized.replace('"', "\"\""))
    } else {
        neutralized
    }
}
