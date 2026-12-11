use crate::ooxml::{OoxmlPackage, xxe_forbidden};
use crate::{OfficeError, OfficeOutput};
use boundparse_model::{
    Block, BlockKind, Diagnostic, EvidenceQuality, IdGenerator, Locator, MetadataEntry, PolicyMode,
    Severity, SourceSpan, TableCellData,
};
use boundparse_policy::{Budget, BudgetKind};
use boundparse_source::SpooledInput;
use quick_xml::Reader;
use quick_xml::events::Event;

pub fn parse_docx(
    spooled: &mut SpooledInput,
    mode: PolicyMode,
    container_path: &[String],
    budget: &Budget,
    ids: &mut IdGenerator,
) -> Result<OfficeOutput, OfficeError> {
    let mut pkg = OoxmlPackage::open(spooled, budget)?;
    let mut diagnostics = Vec::new();
    let mut metadata: Vec<MetadataEntry> = Vec::new();
    let mut blocks = Vec::new();
    let mut partial_reasons = Vec::new();

    let root_rels = pkg.read_relationships(None, "_rels/.rels", budget, &mut diagnostics)?;
    pkg.read_core_properties(&root_rels, budget, &mut metadata, &mut diagnostics)?;

    let main_part = root_rels
        .iter()
        .find(|r| r.rel_type.ends_with("/officeDocument"))
        .map(|r| r.target.clone())
        .filter(|t| pkg.contains_part(t))
        .unwrap_or_else(|| "word/document.xml".to_string());

    let rels_part = part_rels_path(&main_part);
    let doc_rels =
        pkg.read_relationships(Some(&main_part), &rels_part, budget, &mut diagnostics)?;

    if mode == PolicyMode::MetadataOnly {
        return Ok(OfficeOutput {
            metadata,
            blocks,
            diagnostics,
            partial_reasons,
        });
    }

    let mut headers = Vec::new();
    let mut footers = Vec::new();
    for rel in &doc_rels {
        if rel.rel_type.ends_with("/header") && !headers.contains(&rel.target) {
            headers.push(rel.target.clone());
        } else if rel.rel_type.ends_with("/footer") && !footers.contains(&rel.target) {
            footers.push(rel.target.clone());
        }
    }

    for hdr in headers {
        if let Some(xml) = pkg.read_part_utf8(&hdr, budget, &mut diagnostics)? {
            parse_word_xml(
                &xml,
                &hdr,
                container_path,
                budget,
                ids,
                &mut blocks,
                &mut diagnostics,
                &mut partial_reasons,
            )?;
        }
    }

    if let Some(xml) = pkg.read_part_utf8(&main_part, budget, &mut diagnostics)? {
        parse_word_xml(
            &xml,
            &main_part,
            container_path,
            budget,
            ids,
            &mut blocks,
            &mut diagnostics,
            &mut partial_reasons,
        )?;
    } else {
        return Err(OfficeError::Parse(format!(
            "missing main DOCX part '{main_part}'"
        )));
    }

    for ftr in footers {
        if let Some(xml) = pkg.read_part_utf8(&ftr, budget, &mut diagnostics)? {
            parse_word_xml(
                &xml,
                &ftr,
                container_path,
                budget,
                ids,
                &mut blocks,
                &mut diagnostics,
                &mut partial_reasons,
            )?;
        }
    }

    Ok(OfficeOutput {
        metadata,
        blocks,
        diagnostics,
        partial_reasons,
    })
}

fn part_rels_path(part: &str) -> String {
    match part.rsplit_once('/') {
        Some((dir, file)) => format!("{dir}/_rels/{file}.rels"),
        None => format!("_rels/{part}.rels"),
    }
}

#[derive(Default)]
struct DocxState {
    in_p: bool,
    is_list: bool,
    heading_level: Option<u8>,
    para_text: String,
    p_index: usize,
    in_tbl: bool,
    tbl_index: usize,
    in_tr: bool,
    row_index: u64,
    in_tc: bool,
    col_index: u64,
    col_span: u64,
    cell_text: String,
    row_cell_blocks: Vec<Block>,
    table_rows: Vec<(Vec<Block>, Vec<String>)>,
    in_del: usize,
    in_text: bool,
    saw_tracked_change: bool,
}

#[allow(clippy::too_many_arguments)]
fn parse_word_xml(
    xml: &str,
    part_name: &str,
    container_path: &[String],
    budget: &Budget,
    ids: &mut IdGenerator,
    blocks: &mut Vec<Block>,
    diagnostics: &mut Vec<Diagnostic>,
    partial_reasons: &mut Vec<String>,
) -> Result<(), OfficeError> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    reader.config_mut().expand_empty_elements = false;

    let mut depth: u32 = 0;
    let mut st = DocxState::default();

    loop {
        budget.checkpoint()?;
        match reader.read_event() {
            Ok(Event::DocType(_)) => return Err(xxe_forbidden(part_name)),
            Ok(Event::Start(e)) => {
                depth = depth.saturating_add(1);
                budget.check_structured_depth(depth)?;
                budget.consume(BudgetKind::StructuredNodes, 1)?;
                handle_word_open(&e, false, &mut st);
            }
            Ok(Event::Empty(e)) => {
                budget.check_structured_depth(depth.saturating_add(1))?;
                budget.consume(BudgetKind::StructuredNodes, 1)?;
                handle_word_open(&e, true, &mut st);
            }
            Ok(Event::Text(t)) => {
                if st.in_text && st.in_del == 0 {
                    let s = t.as_ref();
                    if st.in_tc {
                        st.cell_text.push_str(s);
                    } else if st.in_p {
                        st.para_text.push_str(s);
                    }
                }
            }
            Ok(Event::End(e)) => {
                depth = depth.saturating_sub(1);
                let name = e.name();
                let local = local_name(name.as_ref());
                match local {
                    "t" => st.in_text = false,
                    "del" => st.in_del = st.in_del.saturating_sub(1),
                    "p" => {
                        if st.in_tc {
                            let trimmed = st.cell_text.trim_end();
                            if !trimmed.is_empty() && !st.cell_text.ends_with('\n') {
                                st.cell_text.push('\n');
                            }
                            st.in_p = false;
                            st.para_text.clear();
                            st.heading_level = None;
                            st.is_list = false;
                        } else if st.in_p {
                            flush_paragraph(
                                part_name,
                                container_path,
                                budget,
                                ids,
                                &mut st,
                                blocks,
                                partial_reasons,
                            );
                        }
                    }
                    "tc" => {
                        if st.in_tc {
                            flush_cell(
                                part_name,
                                container_path,
                                budget,
                                ids,
                                &mut st,
                                partial_reasons,
                            );
                        }
                    }
                    "tr" => {
                        if st.in_tr {
                            let cells = std::mem::take(&mut st.row_cell_blocks);
                            let child_ids: Vec<String> =
                                cells.iter().map(|c| c.id.clone()).collect();
                            st.table_rows.push((cells, child_ids));
                            st.in_tr = false;
                            st.row_index += 1;
                            st.col_index = 0;
                        }
                    }
                    "tbl" if st.in_tbl => {
                        flush_table(
                            part_name,
                            container_path,
                            budget,
                            ids,
                            &mut st,
                            blocks,
                            partial_reasons,
                        );
                    }
                    _ => {}
                }
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(e) => {
                return Err(OfficeError::Parse(format!(
                    "malformed WordprocessingML in '{part_name}': {e}"
                )));
            }
        }
    }

    if st.saw_tracked_change {
        diagnostics.push(Diagnostic {
            code: "docx_tracked_changes_present".to_string(),
            severity: Severity::Info,
            stage: "parse".to_string(),
            message: format!(
                "tracked revisions (<w:ins>/<w:del>) found in '{part_name}'; insertions kept, deletions excluded"
            ),
            locator: Some(Locator::XmlPart {
                part: part_name.to_string(),
                element_path: "/w:document/w:body".to_string(),
            }),
            retriable: false,
        });
    }

    Ok(())
}

fn local_name(raw: &str) -> &str {
    match raw.split_once(':') {
        Some((_, local)) => local,
        None => raw,
    }
}

fn handle_word_open(e: &quick_xml::events::BytesStart<'_>, is_empty: bool, st: &mut DocxState) {
    let name = e.name();
    let local = local_name(name.as_ref());
    match local {
        "tbl" if !is_empty => {
            st.in_tbl = true;
            st.tbl_index += 1;
            st.row_index = 0;
            st.table_rows.clear();
        }
        "tr" if st.in_tbl && !is_empty => {
            st.in_tr = true;
            st.col_index = 0;
            st.row_cell_blocks.clear();
        }
        "tc" if st.in_tr && !is_empty => {
            st.in_tc = true;
            st.col_span = 1;
            st.cell_text.clear();
        }
        "gridSpan" if st.in_tc => {
            for attr in e.attributes().flatten() {
                if local_name(attr.key.as_ref()) == "val"
                    && let Ok(span) = attr.value.as_ref().parse::<u64>()
                {
                    st.col_span = span.max(1);
                }
            }
        }
        "p" if !is_empty => {
            st.in_p = true;
            st.is_list = false;
            st.heading_level = None;
            st.para_text.clear();
        }
        "pStyle" if st.in_p => {
            for attr in e.attributes().flatten() {
                if local_name(attr.key.as_ref()) == "val" {
                    st.heading_level = parse_heading_style(attr.value.as_ref());
                }
            }
        }
        "numPr" if st.in_p => {
            st.is_list = true;
        }
        "ins" => {
            st.saw_tracked_change = true;
        }
        "del" => {
            st.saw_tracked_change = true;
            if !is_empty {
                st.in_del = st.in_del.saturating_add(1);
            }
        }
        "t" if !is_empty => {
            st.in_text = true;
        }
        "tab" if st.in_del == 0 => {
            if st.in_tc {
                st.cell_text.push('\t');
            } else if st.in_p {
                st.para_text.push('\t');
            }
        }
        "br" if st.in_del == 0 => {
            if st.in_tc {
                st.cell_text.push('\n');
            } else if st.in_p {
                st.para_text.push('\n');
            }
        }
        _ => {}
    }
}

fn parse_heading_style(style: &str) -> Option<u8> {
    let lower = style.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("heading")
        && let Ok(lvl) = rest.trim().parse::<u8>()
    {
        return Some(lvl.clamp(1, 6));
    }
    if lower == "title" {
        return Some(1);
    }
    None
}

fn flush_paragraph(
    part_name: &str,
    container_path: &[String],
    budget: &Budget,
    ids: &mut IdGenerator,
    st: &mut DocxState,
    blocks: &mut Vec<Block>,
    partial_reasons: &mut Vec<String>,
) {
    let text = st.para_text.trim().to_string();
    st.in_p = false;
    st.para_text.clear();
    let heading = st.heading_level.take();
    let is_list = st.is_list;
    st.is_list = false;
    if text.is_empty() {
        return;
    }

    st.p_index += 1;
    if budget.consume(BudgetKind::Blocks, 1).is_err()
        || budget
            .consume(BudgetKind::OutputBytes, text.len() as u64)
            .is_err()
    {
        partial_reasons.push("docx_output_budget_exceeded".to_string());
        return;
    }

    let kind = if let Some(level) = heading {
        BlockKind::Heading { level }
    } else if is_list {
        BlockKind::ListItem
    } else {
        BlockKind::Paragraph
    };

    blocks.push(Block {
        id: ids.next_block(),
        kind,
        text: Some(text),
        table: None,
        children: Vec::new(),
        source: vec![SourceSpan {
            container_path: container_path.to_vec(),
            locator: Locator::XmlPart {
                part: part_name.to_string(),
                element_path: format!("/w:body/w:p[{}]", st.p_index),
            },
            quality: EvidenceQuality::Exact,
        }],
    });
}

fn flush_cell(
    part_name: &str,
    container_path: &[String],
    budget: &Budget,
    ids: &mut IdGenerator,
    st: &mut DocxState,
    partial_reasons: &mut Vec<String>,
) {
    let text = st.cell_text.trim().to_string();
    let r = st.row_index;
    let c = st.col_index;
    let span = st.col_span.max(1);
    st.in_tc = false;
    st.cell_text.clear();
    st.col_index += span;

    if budget.consume(BudgetKind::SpreadsheetCells, 1).is_err()
        || budget.consume(BudgetKind::Blocks, 1).is_err()
        || budget
            .consume(BudgetKind::OutputBytes, text.len() as u64)
            .is_err()
    {
        partial_reasons.push("docx_table_budget_exceeded".to_string());
        return;
    }

    st.row_cell_blocks.push(Block {
        id: ids.next_block(),
        kind: BlockKind::Cell,
        text: Some(text.clone()),
        table: Some(TableCellData {
            row: r,
            col: c,
            row_span: 1,
            col_span: span,
            raw_display: text,
            typed_value: None,
            formula: None,
            cached_value: None,
        }),
        children: Vec::new(),
        source: vec![SourceSpan {
            container_path: container_path.to_vec(),
            locator: Locator::XmlPart {
                part: part_name.to_string(),
                element_path: format!(
                    "/w:body/w:tbl[{}]/w:tr[{}]/w:tc[{}]",
                    st.tbl_index,
                    r + 1,
                    c + 1
                ),
            },
            quality: EvidenceQuality::Exact,
        }],
    });
}

fn flush_table(
    part_name: &str,
    container_path: &[String],
    budget: &Budget,
    ids: &mut IdGenerator,
    st: &mut DocxState,
    blocks: &mut Vec<Block>,
    partial_reasons: &mut Vec<String>,
) {
    st.in_tbl = false;
    let rows = std::mem::take(&mut st.table_rows);
    if rows.is_empty() {
        return;
    }
    if budget
        .consume(BudgetKind::Blocks, 1 + rows.len() as u64)
        .is_err()
    {
        partial_reasons.push("docx_table_structure_budget_exceeded".to_string());
        return;
    }

    let tbl_id = ids.next_block();
    let mut row_ids = Vec::with_capacity(rows.len());
    let mut row_blocks = Vec::with_capacity(rows.len());
    let mut cell_blocks = Vec::new();

    for (r_idx, (cells, child_ids)) in rows.into_iter().enumerate() {
        let row_id = ids.next_block();
        row_ids.push(row_id.clone());
        row_blocks.push(Block {
            id: row_id,
            kind: BlockKind::Row,
            text: None,
            table: None,
            children: child_ids,
            source: vec![SourceSpan {
                container_path: container_path.to_vec(),
                locator: Locator::XmlPart {
                    part: part_name.to_string(),
                    element_path: format!("/w:body/w:tbl[{}]/w:tr[{}]", st.tbl_index, r_idx + 1),
                },
                quality: EvidenceQuality::Exact,
            }],
        });
        cell_blocks.extend(cells);
    }

    blocks.push(Block {
        id: tbl_id,
        kind: BlockKind::Table,
        text: None,
        table: None,
        children: row_ids,
        source: vec![SourceSpan {
            container_path: container_path.to_vec(),
            locator: Locator::XmlPart {
                part: part_name.to_string(),
                element_path: format!("/w:body/w:tbl[{}]", st.tbl_index),
            },
            quality: EvidenceQuality::Exact,
        }],
    });
    blocks.extend(row_blocks);
    blocks.extend(cell_blocks);
}
