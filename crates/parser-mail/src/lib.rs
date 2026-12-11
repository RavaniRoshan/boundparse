//! RFC 2045/5322 EML parser with multipart alternative selection and bounded attachments.
#![forbid(unsafe_code)]

use boundparse_model::{
    Block, BlockKind, Diagnostic, Document, Embedded, EmbeddedState, EvidenceQuality, IdGenerator,
    Locator, MetadataEntry, PolicyMode, Severity, SourceSpan, sanitize_display_name,
};
use boundparse_policy::{Budget, BudgetError, BudgetKind};
use boundparse_source::{SourceError, SpooledInput};
use mailparse::{MailHeaderMap, ParsedMail, parse_mail};
use scraper::{Html, Node};
use sha2::{Digest, Sha256};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum MailError {
    #[error("budget or cancellation limit triggered: {0}")]
    Budget(#[from] BudgetError),
    #[error("source input error: {0}")]
    Source(#[from] SourceError),
    #[error("EML parse error: {0}")]
    Parse(String),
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
    pub name_hint: Option<String>,
}

#[derive(Debug, Clone)]
pub struct MailOutput {
    pub metadata: Vec<MetadataEntry>,
    pub blocks: Vec<Block>,
    pub embedded: Vec<Embedded>,
    pub diagnostics: Vec<Diagnostic>,
    pub partial_reasons: Vec<String>,
}

pub struct MailContext<'a> {
    pub mode: PolicyMode,
    pub recursive: bool,
    pub embedded_depth: u32,
    pub parent_doc_id: &'a str,
    pub container_path: &'a [String],
}

pub type ChildDispatch<'a> = &'a mut dyn FnMut(
    &[u8],
    Option<&str>,
    Option<&str>,
    u32,
    &[String],
    &Budget,
    &mut IdGenerator,
) -> Result<ChildOutcome, MailError>;

pub fn parse_eml(
    spooled: &mut SpooledInput,
    ctx: &MailContext<'_>,
    budget: &Budget,
    ids: &mut IdGenerator,
    dispatch: ChildDispatch<'_>,
) -> Result<MailOutput, MailError> {
    let raw = spooled.read_all_at_depth(budget, ctx.embedded_depth)?;
    let parsed = parse_mail(&raw).map_err(|e| MailError::Parse(format!("invalid EML: {e}")))?;

    let mut metadata = Vec::new();
    let mut blocks = Vec::new();
    let mut embedded = Vec::new();
    let mut diagnostics = Vec::new();
    let mut partial_reasons = Vec::new();

    for (hdr, norm) in [
        ("Subject", "subject"),
        ("From", "from"),
        ("To", "to"),
        ("Cc", "cc"),
        ("Date", "date"),
        ("Message-ID", "message_id"),
    ] {
        for val in parsed.headers.get_all_values(hdr) {
            let trimmed = val.trim().to_string();
            if !trimmed.is_empty() {
                metadata.push(MetadataEntry {
                    namespace: "mail".to_string(),
                    key: norm.to_string(),
                    value: trimmed,
                    unit: None,
                    raw: None,
                });
            }
        }
    }

    if ctx.mode != PolicyMode::MetadataOnly
        && let Some(subj) = parsed.headers.get_first_value("Subject")
        && !subj.trim().is_empty()
        && budget.consume(BudgetKind::Blocks, 1).is_ok()
        && budget
            .consume(BudgetKind::OutputBytes, subj.trim().len() as u64)
            .is_ok()
    {
        blocks.push(Block {
            id: ids.next_block(),
            kind: BlockKind::Heading { level: 1 },
            text: Some(subj.trim().to_string()),
            table: None,
            children: Vec::new(),
            source: vec![SourceSpan {
                container_path: ctx.container_path.to_vec(),
                locator: Locator::MailPart {
                    part_id: "headers".to_string(),
                    header_or_section: Some("subject".to_string()),
                },
                quality: EvidenceQuality::Exact,
            }],
        });
    }

    let mut attachment_count = 0usize;
    walk_part(
        &parsed,
        "1",
        0,
        ctx,
        budget,
        ids,
        dispatch,
        &mut blocks,
        &mut embedded,
        &mut diagnostics,
        &mut partial_reasons,
        &mut attachment_count,
    )?;

    metadata.push(MetadataEntry {
        namespace: "mail".to_string(),
        key: "attachment_count".to_string(),
        value: attachment_count.to_string(),
        unit: None,
        raw: None,
    });

    Ok(MailOutput {
        metadata,
        blocks,
        embedded,
        diagnostics,
        partial_reasons,
    })
}

#[allow(clippy::too_many_arguments)]
fn walk_part(
    part: &ParsedMail<'_>,
    part_id: &str,
    mime_depth: u32,
    ctx: &MailContext<'_>,
    budget: &Budget,
    ids: &mut IdGenerator,
    dispatch: ChildDispatch<'_>,
    blocks: &mut Vec<Block>,
    embedded: &mut Vec<Embedded>,
    diagnostics: &mut Vec<Diagnostic>,
    partial_reasons: &mut Vec<String>,
    attachment_count: &mut usize,
) -> Result<(), MailError> {
    budget.checkpoint()?;
    budget.check_structured_depth(mime_depth.saturating_add(1))?;

    let ctype = part.ctype.mimetype.to_ascii_lowercase();
    let disp = part.get_content_disposition();
    let is_attachment = disp.disposition == mailparse::DispositionType::Attachment
        || (disp.disposition == mailparse::DispositionType::Inline
            && disp.params.contains_key("filename"))
        || (!ctype.starts_with("multipart/") && ctype != "text/plain" && ctype != "text/html");

    if is_attachment {
        *attachment_count += 1;
        if ctx.mode == PolicyMode::MetadataOnly {
            return Ok(());
        }
        handle_attachment(
            part,
            part_id,
            &ctype,
            ctx,
            budget,
            ids,
            dispatch,
            embedded,
            diagnostics,
            partial_reasons,
        )?;
        return Ok(());
    }

    if ctype == "multipart/alternative" {
        if ctx.mode == PolicyMode::MetadataOnly {
            for (idx, sub) in part.subparts.iter().enumerate() {
                walk_part(
                    sub,
                    &format!("{part_id}.{}", idx + 1),
                    mime_depth + 1,
                    ctx,
                    budget,
                    ids,
                    dispatch,
                    blocks,
                    embedded,
                    diagnostics,
                    partial_reasons,
                    attachment_count,
                )?;
            }
            return Ok(());
        }
        if let Some((idx, plain_sub)) = part
            .subparts
            .iter()
            .enumerate()
            .find(|(_, s)| s.ctype.mimetype.eq_ignore_ascii_case("text/plain"))
        {
            diagnostics.push(Diagnostic {
                code: "mail_alternative_plain_selected".to_string(),
                severity: Severity::Info,
                stage: "parse".to_string(),
                message: format!(
                    "selected text/plain alternative in '{part_id}' to avoid duplicate HTML body"
                ),
                locator: Some(Locator::MailPart {
                    part_id: format!("{part_id}.{}", idx + 1),
                    header_or_section: Some("body".to_string()),
                }),
                retriable: false,
            });
            extract_body_text(
                plain_sub,
                &format!("{part_id}.{}", idx + 1),
                false,
                ctx.container_path,
                budget,
                ids,
                blocks,
                partial_reasons,
            )?;
            return Ok(());
        }
        if let Some((idx, html_sub)) = part
            .subparts
            .iter()
            .enumerate()
            .find(|(_, s)| s.ctype.mimetype.eq_ignore_ascii_case("text/html"))
        {
            extract_body_text(
                html_sub,
                &format!("{part_id}.{}", idx + 1),
                true,
                ctx.container_path,
                budget,
                ids,
                blocks,
                partial_reasons,
            )?;
            return Ok(());
        }
    }

    if ctype.starts_with("multipart/") || !part.subparts.is_empty() {
        for (idx, sub) in part.subparts.iter().enumerate() {
            walk_part(
                sub,
                &format!("{part_id}.{}", idx + 1),
                mime_depth + 1,
                ctx,
                budget,
                ids,
                dispatch,
                blocks,
                embedded,
                diagnostics,
                partial_reasons,
                attachment_count,
            )?;
        }
        return Ok(());
    }

    if ctx.mode == PolicyMode::MetadataOnly {
        return Ok(());
    }

    if ctype == "text/html" {
        extract_body_text(
            part,
            part_id,
            true,
            ctx.container_path,
            budget,
            ids,
            blocks,
            partial_reasons,
        )?;
    } else if ctype == "text/plain" {
        extract_body_text(
            part,
            part_id,
            false,
            ctx.container_path,
            budget,
            ids,
            blocks,
            partial_reasons,
        )?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn extract_body_text(
    part: &ParsedMail<'_>,
    part_id: &str,
    is_html: bool,
    container_path: &[String],
    budget: &Budget,
    ids: &mut IdGenerator,
    blocks: &mut Vec<Block>,
    partial_reasons: &mut Vec<String>,
) -> Result<(), MailError> {
    let raw_bytes = part
        .get_body_raw()
        .map_err(|e| MailError::Parse(format!("failed decoding body part '{part_id}': {e}")))?;
    budget.consume(BudgetKind::DecompressedBytes, raw_bytes.len() as u64)?;
    let decoded = part
        .get_body()
        .unwrap_or_else(|_| String::from_utf8_lossy(&raw_bytes).into_owned());
    let text = if is_html {
        extract_sanitized_html(&decoded)
    } else {
        decoded.replace("\r\n", "\n")
    };
    for para in text.split("\n\n").map(str::trim).filter(|s| !s.is_empty()) {
        if budget.consume(BudgetKind::Blocks, 1).is_err()
            || budget
                .consume(BudgetKind::OutputBytes, para.len() as u64)
                .is_err()
        {
            partial_reasons.push("mail_body_output_budget_exceeded".to_string());
            break;
        }
        blocks.push(Block {
            id: ids.next_block(),
            kind: BlockKind::Paragraph,
            text: Some(para.to_string()),
            table: None,
            children: Vec::new(),
            source: vec![SourceSpan {
                container_path: container_path.to_vec(),
                locator: Locator::MailPart {
                    part_id: part_id.to_string(),
                    header_or_section: Some("body".to_string()),
                },
                quality: EvidenceQuality::Exact,
            }],
        });
    }
    Ok(())
}

fn extract_sanitized_html(html: &str) -> String {
    let doc = Html::parse_document(html);
    let mut out = String::new();
    collect_visible_html(doc.root_element(), &mut out);
    out.trim().to_string()
}

fn collect_visible_html(el: scraper::ElementRef<'_>, out: &mut String) {
    let name = el.value().name().to_ascii_lowercase();
    if matches!(
        name.as_str(),
        "script" | "style" | "noscript" | "iframe" | "object" | "embed"
    ) {
        return;
    }
    let is_block = matches!(
        name.as_str(),
        "p" | "div" | "li" | "tr" | "br" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
    );
    for child in el.children() {
        match child.value() {
            Node::Text(t) => {
                let norm = t.text.split_whitespace().collect::<Vec<_>>().join(" ");
                if !norm.is_empty() {
                    if !out.is_empty() && !out.ends_with([' ', '\n']) {
                        out.push(' ');
                    }
                    out.push_str(&norm);
                }
            }
            Node::Element(_) => {
                if let Some(sub) = scraper::ElementRef::wrap(child) {
                    collect_visible_html(sub, out);
                }
            }
            _ => {}
        }
    }
    if is_block && !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_attachment(
    part: &ParsedMail<'_>,
    part_id: &str,
    ctype: &str,
    ctx: &MailContext<'_>,
    budget: &Budget,
    ids: &mut IdGenerator,
    dispatch: ChildDispatch<'_>,
    embedded: &mut Vec<Embedded>,
    diagnostics: &mut Vec<Diagnostic>,
    partial_reasons: &mut Vec<String>,
) -> Result<(), MailError> {
    let disp = part.get_content_disposition();
    let raw_name = disp
        .params
        .get("filename")
        .or_else(|| part.ctype.params.get("name"))
        .cloned()
        .unwrap_or_else(|| format!("attachment_{part_id}"));
    let (sanitized_name, original_name_bytes_b64) = sanitize_display_name(raw_name.as_bytes());
    let emb_id = ids.next_embedded();

    if !ctx.recursive {
        embedded.push(Embedded {
            id: emb_id,
            parent_id: ctx.parent_doc_id.to_string(),
            sanitized_name,
            original_name_bytes_b64,
            sha256: None,
            media_type: Some(ctype.to_string()),
            state: EmbeddedState::Skipped,
            reason: Some("recursive_disabled_by_policy".to_string()),
            document: None,
        });
        return Ok(());
    }

    let Ok(guard) = budget.enter_embedded_at(ctx.embedded_depth) else {
        let msg = "mail_embedded_depth_or_children_exceeded".to_string();
        partial_reasons.push(msg.clone());
        embedded.push(Embedded {
            id: emb_id,
            parent_id: ctx.parent_doc_id.to_string(),
            sanitized_name,
            original_name_bytes_b64,
            sha256: None,
            media_type: Some(ctype.to_string()),
            state: EmbeddedState::Skipped,
            reason: Some(msg),
            document: None,
        });
        return Ok(());
    };

    let bytes = part
        .get_body_raw()
        .map_err(|e| MailError::Parse(format!("failed decoding attachment '{part_id}': {e}")))?;
    if let Err(e) = budget.consume(BudgetKind::DecompressedBytes, bytes.len() as u64) {
        let sha = hex::encode(Sha256::digest(&bytes));
        partial_reasons.push(e.to_string());
        embedded.push(Embedded {
            id: emb_id,
            parent_id: ctx.parent_doc_id.to_string(),
            sanitized_name,
            original_name_bytes_b64,
            sha256: Some(sha),
            media_type: Some(ctype.to_string()),
            state: EmbeddedState::Failed,
            reason: Some(e.to_string()),
            document: None,
        });
        return Ok(());
    }

    let mut next_path = ctx.container_path.to_vec();
    next_path.push(sanitized_name.clone());
    let outcome = dispatch(
        &bytes,
        Some(&sanitized_name),
        Some(ctype),
        guard.depth(),
        &next_path,
        budget,
        ids,
    )?;

    diagnostics.extend(outcome.diagnostics);
    if matches!(
        outcome.state,
        EmbeddedState::Partial | EmbeddedState::Failed
    ) && let Some(r) = &outcome.reason
    {
        partial_reasons.push(format!("attachment({sanitized_name}): {r}"));
    }
    let nested = outcome.nested;
    embedded.push(Embedded {
        id: emb_id,
        parent_id: ctx.parent_doc_id.to_string(),
        sanitized_name,
        original_name_bytes_b64,
        sha256: Some(outcome.sha256),
        media_type: outcome.media_type,
        state: outcome.state,
        reason: outcome.reason,
        document: outcome.document,
    });
    embedded.extend(nested);
    Ok(())
}
