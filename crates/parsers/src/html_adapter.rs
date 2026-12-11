use boundparse_model::{
    Block, BlockKind, Diagnostic, EvidenceQuality, FormatDescriptor, IdGenerator, Locator,
    MetadataEntry, PolicyMode, Severity, SourceSpan, TableCellData,
};
use boundparse_policy::{Budget, BudgetKind};
use scraper::{ElementRef, Html, Node, Selector};

use crate::{AdapterError, AdapterOutput, FormatAdapter, ParseContext, decode_text_bytes};

pub struct HtmlAdapter;

impl FormatAdapter for HtmlAdapter {
    fn descriptor(&self) -> FormatDescriptor {
        FormatDescriptor {
            id: "html".to_string(),
            media_types: vec!["text/html".to_string(), "application/xhtml+xml".to_string()],
            extensions: vec!["html".to_string(), "htm".to_string(), "xhtml".to_string()],
            contract_summary:
                "Visible text, headings, lists, tables, title/meta, and static link metadata"
                    .to_string(),
            limits_summary: "Zero JS/CSS execution, zero remote resource fetches".to_string(),
            tier: "1.0".to_string(),
        }
    }

    fn supports(&self, mime: &str) -> bool {
        matches!(mime, "text/html" | "application/xhtml+xml")
    }

    fn parse(&self, ctx: &mut ParseContext<'_>) -> Result<AdapterOutput, AdapterError> {
        let raw = ctx
            .spooled
            .read_all_at_depth(ctx.budget, ctx.embedded_depth)?;
        let mut diagnostics = Vec::new();
        let (decoded, _enc) = decode_text_bytes(&raw, &mut diagnostics);

        let doc = Html::parse_document(&decoded);
        let mut metadata = Vec::new();

        if let Ok(title_sel) = Selector::parse("title")
            && let Some(title_el) = doc.select(&title_sel).next()
        {
            let title_txt = normalize_ws(&title_el.text().collect::<Vec<_>>().join(" "));
            if !title_txt.is_empty() {
                metadata.push(MetadataEntry {
                    namespace: "html".to_string(),
                    key: "title".to_string(),
                    value: title_txt,
                    unit: None,
                    raw: None,
                });
            }
        }

        if let Ok(meta_sel) = Selector::parse("meta") {
            for m in doc.select(&meta_sel) {
                let key = m
                    .value()
                    .attr("name")
                    .or_else(|| m.value().attr("property"));
                let content = m.value().attr("content");
                if let (Some(k), Some(v)) = (key, content) {
                    metadata.push(MetadataEntry {
                        namespace: "html".to_string(),
                        key: k.to_string(),
                        value: v.to_string(),
                        unit: None,
                        raw: None,
                    });
                }
            }
        }

        if ctx.mode == PolicyMode::MetadataOnly {
            return Ok(AdapterOutput {
                metadata,
                blocks: Vec::new(),
                embedded: Vec::new(),
                diagnostics,
                partial_reasons: Vec::new(),
            });
        }

        let mut blocks = Vec::new();
        let mut partial_reasons = Vec::new();
        let root_node = if let Ok(body_sel) = Selector::parse("body") {
            doc.select(&body_sel)
                .next()
                .unwrap_or_else(|| doc.root_element())
        } else {
            doc.root_element()
        };

        walk_html(
            root_node,
            0,
            ctx.ids,
            &ctx.container_path,
            ctx.budget,
            &mut blocks,
            &mut metadata,
            &mut partial_reasons,
            &mut diagnostics,
        )?;

        Ok(AdapterOutput {
            metadata,
            blocks,
            embedded: Vec::new(),
            diagnostics,
            partial_reasons,
        })
    }
}

#[allow(clippy::too_many_arguments)]
fn walk_html(
    el: ElementRef<'_>,
    depth: u32,
    ids: &mut IdGenerator,
    container_path: &[String],
    budget: &Budget,
    blocks: &mut Vec<Block>,
    metadata: &mut Vec<MetadataEntry>,
    partial_reasons: &mut Vec<String>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<(), AdapterError> {
    if !partial_reasons.is_empty() {
        return Ok(());
    }
    if budget.check_structured_depth(depth).is_err() {
        partial_reasons.push("html_depth_exceeded".to_string());
        return Ok(());
    }
    if budget.consume(BudgetKind::StructuredNodes, 1).is_err() {
        partial_reasons.push("html_node_limit".to_string());
        return Ok(());
    }

    let tag = el.value().name().to_ascii_lowercase();
    if matches!(
        tag.as_str(),
        "script" | "style" | "noscript" | "template" | "head"
    ) {
        return Ok(());
    }

    if tag == "a"
        && let Some(href) = el.value().attr("href")
    {
        let lower = href.trim().to_ascii_lowercase();
        if lower.starts_with("javascript:") || lower.starts_with("vbscript:") {
            diagnostics.push(Diagnostic {
                code: "unsafe_link_neutralized".to_string(),
                severity: Severity::Info,
                stage: "parse".to_string(),
                message: "neutralized script URI in HTML anchor".to_string(),
                locator: None,
                retriable: false,
            });
        } else {
            metadata.push(MetadataEntry {
                namespace: "html".to_string(),
                key: "link".to_string(),
                value: href.to_string(),
                unit: None,
                raw: None,
            });
        }
    }

    match tag.as_str() {
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
            let level = tag[1..].parse::<u8>().unwrap_or(1);
            let txt = visible_text(el);
            emit_html_block(
                BlockKind::Heading { level },
                &txt,
                &tag,
                ids,
                container_path,
                budget,
                blocks,
                partial_reasons,
            )?;
            return Ok(());
        }
        "p" | "li" | "blockquote" | "pre" => {
            let kind = match tag.as_str() {
                "li" => BlockKind::ListItem,
                "blockquote" => BlockKind::Quote,
                "pre" => BlockKind::Code,
                _ => BlockKind::Paragraph,
            };
            let txt = visible_text(el);
            emit_html_block(
                kind,
                &txt,
                &tag,
                ids,
                container_path,
                budget,
                blocks,
                partial_reasons,
            )?;
            collect_nested_links(el, metadata, diagnostics);
            return Ok(());
        }
        "table" => {
            parse_html_table(el, ids, container_path, budget, blocks, partial_reasons)?;
            return Ok(());
        }
        "hr" => {
            if budget.consume(BudgetKind::Blocks, 1).is_ok() {
                blocks.push(Block {
                    id: ids.next_block(),
                    kind: BlockKind::Separator,
                    text: None,
                    table: None,
                    children: Vec::new(),
                    source: Vec::new(),
                });
            }
            return Ok(());
        }
        _ => {}
    }

    for child in el.children() {
        if let Some(child_el) = ElementRef::wrap(child) {
            walk_html(
                child_el,
                depth + 1,
                ids,
                container_path,
                budget,
                blocks,
                metadata,
                partial_reasons,
                diagnostics,
            )?;
        } else if matches!(
            tag.as_str(),
            "body" | "div" | "section" | "main" | "article"
        ) && let Node::Text(t) = child.value()
        {
            let s = normalize_ws(t.text.as_ref());
            if !s.is_empty() {
                emit_html_block(
                    BlockKind::Paragraph,
                    &s,
                    &tag,
                    ids,
                    container_path,
                    budget,
                    blocks,
                    partial_reasons,
                )?;
            }
        }
    }
    Ok(())
}

fn collect_nested_links(
    el: ElementRef<'_>,
    metadata: &mut Vec<MetadataEntry>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    if let Ok(a_sel) = Selector::parse("a[href]") {
        for a in el.select(&a_sel) {
            if let Some(href) = a.value().attr("href") {
                let lower = href.trim().to_ascii_lowercase();
                if lower.starts_with("javascript:") || lower.starts_with("vbscript:") {
                    diagnostics.push(Diagnostic {
                        code: "unsafe_link_neutralized".to_string(),
                        severity: Severity::Info,
                        stage: "parse".to_string(),
                        message: "neutralized script URI in HTML anchor".to_string(),
                        locator: None,
                        retriable: false,
                    });
                } else {
                    metadata.push(MetadataEntry {
                        namespace: "html".to_string(),
                        key: "link".to_string(),
                        value: href.to_string(),
                        unit: None,
                        raw: None,
                    });
                }
            }
        }
    }
}

fn parse_html_table(
    table_el: ElementRef<'_>,
    ids: &mut IdGenerator,
    container_path: &[String],
    budget: &Budget,
    blocks: &mut Vec<Block>,
    partial_reasons: &mut Vec<String>,
) -> Result<(), AdapterError> {
    let Ok(tr_sel) = Selector::parse("tr") else {
        return Ok(());
    };
    let Ok(cell_sel) = Selector::parse("th, td") else {
        return Ok(());
    };
    let mut row_ids = Vec::new();
    let mut row_blocks = Vec::new();
    let mut cell_blocks = Vec::new();

    for (r_idx, tr) in table_el.select(&tr_sel).enumerate() {
        let mut c_ids = Vec::new();
        for (c_idx, td) in tr.select(&cell_sel).enumerate() {
            let txt = visible_text(td);
            if budget.consume(BudgetKind::SpreadsheetCells, 1).is_err()
                || budget.consume(BudgetKind::Blocks, 1).is_err()
                || budget
                    .consume(BudgetKind::OutputBytes, txt.len() as u64)
                    .is_err()
            {
                partial_reasons.push("html_table_budget_exceeded".to_string());
                break;
            }
            let c_id = ids.next_block();
            c_ids.push(c_id.clone());
            cell_blocks.push(Block {
                id: c_id,
                kind: BlockKind::Cell,
                text: Some(txt.clone()),
                table: Some(TableCellData {
                    row: r_idx as u64,
                    col: c_idx as u64,
                    row_span: 1,
                    col_span: 1,
                    raw_display: txt,
                    typed_value: None,
                    formula: None,
                    cached_value: None,
                }),
                children: Vec::new(),
                source: vec![SourceSpan {
                    container_path: container_path.to_vec(),
                    locator: Locator::XmlPart {
                        part: "html".to_string(),
                        element_path: format!("table/tr[{r_idx}]/td[{c_idx}]"),
                    },
                    quality: EvidenceQuality::Derived,
                }],
            });
        }
        if !c_ids.is_empty() {
            let r_id = ids.next_block();
            row_ids.push(r_id.clone());
            row_blocks.push(Block {
                id: r_id,
                kind: BlockKind::Row,
                text: None,
                table: None,
                children: c_ids,
                source: Vec::new(),
            });
        }
        if !partial_reasons.is_empty() {
            break;
        }
    }

    if !row_ids.is_empty() {
        let t_id = ids.next_block();
        blocks.push(Block {
            id: t_id,
            kind: BlockKind::Table,
            text: None,
            table: None,
            children: row_ids,
            source: Vec::new(),
        });
        blocks.extend(row_blocks);
        blocks.extend(cell_blocks);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn emit_html_block(
    kind: BlockKind,
    txt: &str,
    tag: &str,
    ids: &mut IdGenerator,
    container_path: &[String],
    budget: &Budget,
    blocks: &mut Vec<Block>,
    partial_reasons: &mut Vec<String>,
) -> Result<(), AdapterError> {
    if txt.is_empty() {
        return Ok(());
    }
    if budget.consume(BudgetKind::Blocks, 1).is_err()
        || budget
            .consume(BudgetKind::OutputBytes, txt.len() as u64)
            .is_err()
    {
        partial_reasons.push("html_output_limit".to_string());
        return Ok(());
    }
    blocks.push(Block {
        id: ids.next_block(),
        kind,
        text: Some(txt.to_string()),
        table: None,
        children: Vec::new(),
        source: vec![SourceSpan {
            container_path: container_path.to_vec(),
            locator: Locator::XmlPart {
                part: "html".to_string(),
                element_path: tag.to_string(),
            },
            quality: EvidenceQuality::Derived,
        }],
    });
    Ok(())
}

fn visible_text(el: ElementRef<'_>) -> String {
    let mut parts = Vec::new();
    collect_visible_text(el, &mut parts);
    normalize_ws(&parts.join(" "))
}

fn collect_visible_text(el: ElementRef<'_>, out: &mut Vec<String>) {
    let name = el.value().name().to_ascii_lowercase();
    if matches!(name.as_str(), "script" | "style" | "noscript" | "template") {
        return;
    }
    for child in el.children() {
        if let Some(sub) = ElementRef::wrap(child) {
            collect_visible_text(sub, out);
        } else if let Node::Text(t) = child.value() {
            let trimmed = t.text.trim();
            if !trimmed.is_empty() {
                out.push(trimmed.to_string());
            }
        }
    }
}

fn normalize_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}
