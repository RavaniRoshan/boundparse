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
use std::collections::HashMap;

const MAX_SPARSE_ROW: u64 = 100_000;
const MAX_SPARSE_COL: u64 = 4_096;

pub fn parse_xlsx(
    spooled: &mut SpooledInput,
    mode: PolicyMode,
    container_path: &[String],
    budget: &Budget,
    ids: &mut IdGenerator,
) -> Result<OfficeOutput, OfficeError> {
    let mut pkg = OoxmlPackage::open(spooled, budget)?;
    let mut diagnostics = Vec::new();
    let mut metadata = Vec::new();
    let mut blocks = Vec::new();
    let mut partial_reasons = Vec::new();

    let root_rels = pkg.read_relationships(None, "_rels/.rels", budget, &mut diagnostics)?;
    pkg.read_core_properties(&root_rels, budget, &mut metadata, &mut diagnostics)?;

    let workbook_part = root_rels
        .iter()
        .find(|r| r.rel_type.ends_with("/officeDocument"))
        .map(|r| r.target.clone())
        .filter(|t| pkg.contains_part(t))
        .unwrap_or_else(|| "xl/workbook.xml".to_string());

    let workbook_xml = pkg
        .read_part_utf8(&workbook_part, budget, &mut diagnostics)?
        .ok_or_else(|| OfficeError::Parse(format!("missing workbook part '{workbook_part}'")))?;

    let wb_rels_part = match workbook_part.rsplit_once('/') {
        Some((dir, file)) => format!("{dir}/_rels/{file}.rels"),
        None => format!("_rels/{workbook_part}.rels"),
    };
    let wb_rels = pkg.read_relationships(
        Some(&workbook_part),
        &wb_rels_part,
        budget,
        &mut diagnostics,
    )?;

    let rel_map: HashMap<&str, &str> = wb_rels
        .iter()
        .map(|r| (r.id.as_str(), r.target.as_str()))
        .collect();

    let wb = parse_workbook_xml(&workbook_xml, &workbook_part, budget)?;
    let (date_system, sheets) = (wb.date_system, wb.sheets);
    metadata.push(MetadataEntry {
        namespace: "xlsx".to_string(),
        key: "date_system".to_string(),
        value: date_system.to_string(),
        unit: None,
        raw: None,
    });
    metadata.push(MetadataEntry {
        namespace: "xlsx".to_string(),
        key: "sheet_count".to_string(),
        value: sheets.len().to_string(),
        unit: None,
        raw: None,
    });
    for (sheet_name, _) in &sheets {
        metadata.push(MetadataEntry {
            namespace: "xlsx".to_string(),
            key: "sheet".to_string(),
            value: sheet_name.clone(),
            unit: None,
            raw: None,
        });
    }

    if mode == PolicyMode::MetadataOnly {
        return Ok(OfficeOutput {
            metadata,
            blocks,
            diagnostics,
            partial_reasons,
        });
    }

    let shared_strings_part = wb_rels
        .iter()
        .find(|r| r.rel_type.ends_with("/sharedStrings"))
        .map(|r| r.target.clone())
        .unwrap_or_else(|| "xl/sharedStrings.xml".to_string());
    let shared_strings = if let Some(sst_xml) =
        pkg.read_part_utf8(&shared_strings_part, budget, &mut diagnostics)?
    {
        parse_shared_strings(&sst_xml, &shared_strings_part, budget, &mut partial_reasons)?
    } else {
        Vec::new()
    };

    for (sheet_name, r_id) in sheets {
        let Some(&sheet_part) = rel_map.get(r_id.as_str()) else {
            partial_reasons.push(format!("missing_worksheet_relationship:{r_id}"));
            continue;
        };
        let Some(sheet_xml) = pkg.read_part_utf8(sheet_part, budget, &mut diagnostics)? else {
            partial_reasons.push(format!("missing_worksheet_part:{sheet_part}"));
            continue;
        };
        parse_worksheet_xml(
            &sheet_xml,
            sheet_part,
            &sheet_name,
            &shared_strings,
            container_path,
            budget,
            ids,
            &mut metadata,
            &mut blocks,
            &mut diagnostics,
            &mut partial_reasons,
        )?;
    }

    Ok(OfficeOutput {
        metadata,
        blocks,
        diagnostics,
        partial_reasons,
    })
}

struct WorkbookMeta {
    date_system: &'static str,
    sheets: Vec<(String, String)>,
}

fn parse_workbook_xml(
    xml: &str,
    part_name: &str,
    budget: &Budget,
) -> Result<WorkbookMeta, OfficeError> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut depth: u32 = 0;
    let mut date1904 = false;
    let mut sheets = Vec::new();

    loop {
        budget.checkpoint()?;
        match reader.read_event() {
            Ok(Event::DocType(_)) => return Err(xxe_forbidden(part_name)),
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                depth = depth.saturating_add(1);
                budget.check_structured_depth(depth)?;
                budget.consume(BudgetKind::StructuredNodes, 1)?;
                let name = e.name();
                let local = name
                    .as_ref()
                    .split_once(':')
                    .map_or(name.as_ref(), |(_, l)| l);
                if local == "workbookPr" {
                    for a in e.attributes().flatten() {
                        if a.key.as_ref() == "date1904"
                            && matches!(a.value.as_ref(), "1" | "true" | "TRUE")
                        {
                            date1904 = true;
                        }
                    }
                } else if local == "sheet" {
                    let mut sheet_name = String::new();
                    let mut r_id = String::new();
                    for a in e.attributes().flatten() {
                        match a.key.as_ref() {
                            "name" => sheet_name = a.value.as_ref().to_string(),
                            "r:id" | "id" => r_id = a.value.as_ref().to_string(),
                            _ => {}
                        }
                    }
                    if !sheet_name.is_empty() && !r_id.is_empty() {
                        sheets.push((sheet_name, r_id));
                    }
                }
                depth = depth.saturating_sub(1);
            }
            Ok(Event::End(_)) => depth = depth.saturating_sub(1),
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(e) => {
                return Err(OfficeError::Parse(format!(
                    "malformed workbook XML '{part_name}': {e}"
                )));
            }
        }
    }

    Ok(WorkbookMeta {
        date_system: if date1904 { "1904" } else { "1900" },
        sheets,
    })
}

fn parse_shared_strings(
    xml: &str,
    part_name: &str,
    budget: &Budget,
    partial_reasons: &mut Vec<String>,
) -> Result<Vec<String>, OfficeError> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut strings = Vec::new();
    let mut in_si = false;
    let mut in_t = false;
    let mut cur = String::new();
    let mut depth: u32 = 0;

    loop {
        budget.checkpoint()?;
        match reader.read_event() {
            Ok(Event::DocType(_)) => return Err(xxe_forbidden(part_name)),
            Ok(Event::Start(e)) => {
                depth = depth.saturating_add(1);
                budget.check_structured_depth(depth)?;
                budget.consume(BudgetKind::StructuredNodes, 1)?;
                let n = e.name();
                let local = n.as_ref().split_once(':').map_or(n.as_ref(), |(_, l)| l);
                match local {
                    "si" => {
                        in_si = true;
                        cur.clear();
                    }
                    "t" if in_si => in_t = true,
                    _ => {}
                }
            }
            Ok(Event::Text(t)) => {
                if in_si && in_t {
                    if cur.len() + t.as_ref().len() > 64 * 1024 {
                        partial_reasons.push("xlsx_shared_string_truncated".to_string());
                    } else {
                        cur.push_str(t.as_ref());
                    }
                }
            }
            Ok(Event::End(e)) => {
                depth = depth.saturating_sub(1);
                let n = e.name();
                let local = n.as_ref().split_once(':').map_or(n.as_ref(), |(_, l)| l);
                match local {
                    "t" => in_t = false,
                    "si" if in_si => {
                        in_si = false;
                        if budget
                            .consume(BudgetKind::OutputBytes, cur.len() as u64)
                            .is_err()
                        {
                            partial_reasons.push("xlsx_shared_strings_budget_exceeded".to_string());
                            break;
                        }
                        strings.push(std::mem::take(&mut cur));
                    }
                    _ => {}
                }
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(e) => {
                return Err(OfficeError::Parse(format!(
                    "malformed sharedStrings XML '{part_name}': {e}"
                )));
            }
        }
    }
    Ok(strings)
}

#[derive(Default)]
struct SheetParseState {
    merges: HashMap<(u64, u64), (u64, u64)>,
    merge_count: usize,
    in_cell: bool,
    cell_ref: String,
    cell_coord: Option<(u64, u64)>,
    cell_type: String,
    in_formula: bool,
    formula: String,
    in_val: bool,
    val: String,
    in_is: bool,
    in_t: bool,
    inline_str: String,
    rows: Vec<Vec<Block>>,
    current_row: Vec<Block>,
    truncated: bool,
}

#[allow(clippy::too_many_arguments)]
fn parse_worksheet_xml(
    xml: &str,
    part_name: &str,
    sheet_name: &str,
    shared_strings: &[String],
    container_path: &[String],
    budget: &Budget,
    ids: &mut IdGenerator,
    metadata: &mut Vec<MetadataEntry>,
    blocks: &mut Vec<Block>,
    diagnostics: &mut Vec<Diagnostic>,
    partial_reasons: &mut Vec<String>,
) -> Result<(), OfficeError> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut depth: u32 = 0;
    let mut st = SheetParseState::default();

    loop {
        budget.checkpoint()?;
        match reader.read_event() {
            Ok(Event::DocType(_)) => return Err(xxe_forbidden(part_name)),
            Ok(Event::Empty(e)) => {
                budget.check_structured_depth(depth.saturating_add(1))?;
                budget.consume(BudgetKind::StructuredNodes, 1)?;
                let n = e.name();
                let local = n.as_ref().split_once(':').map_or(n.as_ref(), |(_, l)| l);
                if local == "mergeCell" {
                    record_merge_cell(&e, &mut st);
                }
            }
            Ok(Event::Start(e)) => {
                depth = depth.saturating_add(1);
                budget.check_structured_depth(depth)?;
                budget.consume(BudgetKind::StructuredNodes, 1)?;
                let n = e.name();
                let local = n.as_ref().split_once(':').map_or(n.as_ref(), |(_, l)| l);
                match local {
                    "mergeCell" => record_merge_cell(&e, &mut st),
                    "row" => {
                        for a in e.attributes().flatten() {
                            if a.key.as_ref() == "r"
                                && let Ok(row_1) = a.value.as_ref().parse::<u64>()
                            {
                                let row_0 = row_1.saturating_sub(1);
                                if check_sparse_limit(
                                    row_0,
                                    0,
                                    sheet_name,
                                    container_path,
                                    budget,
                                    diagnostics,
                                    partial_reasons,
                                ) {
                                    st.truncated = true;
                                }
                            }
                        }
                        if st.truncated {
                            break;
                        }
                        st.current_row.clear();
                    }
                    "c" => {
                        st.in_cell = true;
                        st.cell_ref.clear();
                        st.cell_type.clear();
                        st.formula.clear();
                        st.val.clear();
                        st.inline_str.clear();
                        st.cell_coord = None;
                        for a in e.attributes().flatten() {
                            match a.key.as_ref() {
                                "r" => {
                                    st.cell_ref = a.value.as_ref().to_string();
                                    st.cell_coord = parse_cell_ref(&st.cell_ref);
                                }
                                "t" => st.cell_type = a.value.as_ref().to_string(),
                                _ => {}
                            }
                        }
                        if let Some((r, c)) = st.cell_coord
                            && check_sparse_limit(
                                r,
                                c,
                                sheet_name,
                                container_path,
                                budget,
                                diagnostics,
                                partial_reasons,
                            )
                        {
                            st.truncated = true;
                            break;
                        }
                    }
                    "f" if st.in_cell => st.in_formula = true,
                    "v" if st.in_cell => st.in_val = true,
                    "is" if st.in_cell => st.in_is = true,
                    "t" if st.in_is => st.in_t = true,
                    _ => {}
                }
            }
            Ok(Event::Text(t)) => {
                if st.in_formula {
                    st.formula.push_str(t.as_ref());
                } else if st.in_val {
                    st.val.push_str(t.as_ref());
                } else if st.in_t {
                    st.inline_str.push_str(t.as_ref());
                }
            }
            Ok(Event::End(e)) => {
                depth = depth.saturating_sub(1);
                let n = e.name();
                let local = n.as_ref().split_once(':').map_or(n.as_ref(), |(_, l)| l);
                match local {
                    "f" => st.in_formula = false,
                    "v" => st.in_val = false,
                    "is" => st.in_is = false,
                    "t" => st.in_t = false,
                    "c" if st.in_cell => {
                        st.in_cell = false;
                        if !push_cell(
                            sheet_name,
                            shared_strings,
                            container_path,
                            budget,
                            ids,
                            &mut st,
                            partial_reasons,
                        ) {
                            st.truncated = true;
                            break;
                        }
                    }
                    "row" if !st.current_row.is_empty() => {
                        st.rows.push(std::mem::take(&mut st.current_row));
                    }
                    _ => {}
                }
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(e) => {
                return Err(OfficeError::Parse(format!(
                    "malformed worksheet XML '{part_name}': {e}"
                )));
            }
        }
    }

    if !st.current_row.is_empty() {
        st.rows.push(std::mem::take(&mut st.current_row));
    }

    if st.merge_count > 0 {
        metadata.push(MetadataEntry {
            namespace: "xlsx".to_string(),
            key: format!("merged_cell_ranges:{sheet_name}"),
            value: st.merge_count.to_string(),
            unit: None,
            raw: None,
        });
    }

    emit_sheet_blocks(
        sheet_name,
        container_path,
        budget,
        ids,
        st.rows,
        blocks,
        partial_reasons,
    );
    Ok(())
}

fn record_merge_cell(e: &quick_xml::events::BytesStart<'_>, st: &mut SheetParseState) {
    for a in e.attributes().flatten() {
        if a.key.as_ref() == "ref" {
            let s = a.value.as_ref();
            if let Some((start, end)) = s.split_once(':')
                && let (Some((sr, sc)), Some((er, ec))) =
                    (parse_cell_ref(start), parse_cell_ref(end))
            {
                let r_span = er.saturating_sub(sr).saturating_add(1);
                let c_span = ec.saturating_sub(sc).saturating_add(1);
                st.merges.insert((sr, sc), (r_span, c_span));
                st.merge_count += 1;
            }
        }
    }
}

fn check_sparse_limit(
    row: u64,
    col: u64,
    sheet: &str,
    container_path: &[String],
    budget: &Budget,
    diagnostics: &mut Vec<Diagnostic>,
    partial_reasons: &mut Vec<String>,
) -> bool {
    let dense_area = row.saturating_add(1).saturating_mul(col.saturating_add(1));
    let area_cap = budget.limits().max_spreadsheet_cells.saturating_mul(16);
    if row >= MAX_SPARSE_ROW || col >= MAX_SPARSE_COL || dense_area > area_cap {
        diagnostics.push(Diagnostic {
            code: "sparse_coordinate_capped".to_string(),
            severity: Severity::Warning,
            stage: "parse".to_string(),
            message: format!(
                "sparse worksheet coordinate ({row}, {col}) in '{sheet}' exceeded dense safety limit"
            ),
            locator: Some(Locator::SpreadsheetCellRange {
                sheet: sheet.to_string(),
                start_row: row,
                start_col: col,
                end_row: row,
                end_col: col,
            }),
            retriable: false,
        });
        partial_reasons.push("sparse_coordinate_capped".to_string());
        return true;
    }
    let _ = container_path;
    false
}

fn push_cell(
    sheet: &str,
    shared_strings: &[String],
    container_path: &[String],
    budget: &Budget,
    ids: &mut IdGenerator,
    st: &mut SheetParseState,
    partial_reasons: &mut Vec<String>,
) -> bool {
    let (row, col) = st.cell_coord.unwrap_or((0, st.current_row.len() as u64));
    let formula = if st.formula.is_empty() {
        None
    } else {
        Some(st.formula.clone())
    };
    let (raw_display, typed_value, cached_value) = match st.cell_type.as_str() {
        "s" => {
            let txt = st
                .val
                .trim()
                .parse::<usize>()
                .ok()
                .and_then(|idx| shared_strings.get(idx))
                .cloned()
                .unwrap_or_default();
            (txt, Some("string".to_string()), None)
        }
        "inlineStr" => (st.inline_str.clone(), Some("string".to_string()), None),
        "b" => {
            let b = if st.val.trim() == "1" {
                "TRUE"
            } else {
                "FALSE"
            }
            .to_string();
            (b, Some("boolean".to_string()), None)
        }
        "str" => (
            st.val.clone(),
            Some("string".to_string()),
            if formula.is_some() {
                Some(st.val.clone())
            } else {
                None
            },
        ),
        _ => {
            let cached = if st.val.is_empty() {
                None
            } else {
                Some(st.val.clone())
            };
            let display = cached
                .clone()
                .or_else(|| formula.as_ref().map(|f| format!("={f}")))
                .unwrap_or_default();
            let ty = if formula.is_some() {
                Some("formula".to_string())
            } else if !display.is_empty() {
                Some("number".to_string())
            } else {
                None
            };
            (display, ty, cached)
        }
    };

    if budget.consume(BudgetKind::SpreadsheetCells, 1).is_err()
        || budget.consume(BudgetKind::Blocks, 1).is_err()
        || budget
            .consume(BudgetKind::OutputBytes, raw_display.len() as u64)
            .is_err()
    {
        partial_reasons.push("xlsx_cell_budget_exceeded".to_string());
        return false;
    }

    let (row_span, col_span) = st.merges.get(&(row, col)).copied().unwrap_or((1, 1));
    st.current_row.push(Block {
        id: ids.next_block(),
        kind: BlockKind::Cell,
        text: Some(raw_display.clone()),
        table: Some(TableCellData {
            row,
            col,
            row_span,
            col_span,
            raw_display,
            typed_value,
            formula,
            cached_value,
        }),
        children: Vec::new(),
        source: vec![SourceSpan {
            container_path: container_path.to_vec(),
            locator: Locator::SpreadsheetCellRange {
                sheet: sheet.to_string(),
                start_row: row,
                start_col: col,
                end_row: row.saturating_add(row_span.saturating_sub(1)),
                end_col: col.saturating_add(col_span.saturating_sub(1)),
            },
            quality: EvidenceQuality::Exact,
        }],
    });
    true
}

fn emit_sheet_blocks(
    sheet_name: &str,
    container_path: &[String],
    budget: &Budget,
    ids: &mut IdGenerator,
    rows: Vec<Vec<Block>>,
    blocks: &mut Vec<Block>,
    partial_reasons: &mut Vec<String>,
) {
    if budget.consume(BudgetKind::Blocks, 1).is_err() {
        partial_reasons.push("xlsx_block_budget_exceeded".to_string());
        return;
    }
    blocks.push(Block {
        id: ids.next_block(),
        kind: BlockKind::Heading { level: 2 },
        text: Some(sheet_name.to_string()),
        table: None,
        children: Vec::new(),
        source: vec![SourceSpan {
            container_path: container_path.to_vec(),
            locator: Locator::SpreadsheetCellRange {
                sheet: sheet_name.to_string(),
                start_row: 0,
                start_col: 0,
                end_row: 0,
                end_col: 0,
            },
            quality: EvidenceQuality::Exact,
        }],
    });
    if rows.is_empty() {
        return;
    }
    if budget
        .consume(BudgetKind::Blocks, 1 + rows.len() as u64)
        .is_err()
    {
        partial_reasons.push("xlsx_table_budget_exceeded".to_string());
        return;
    }

    let tbl_id = ids.next_block();
    let mut row_ids = Vec::with_capacity(rows.len());
    let mut row_blocks = Vec::with_capacity(rows.len());
    let mut cell_blocks = Vec::new();

    for row in rows {
        let row_idx = row
            .first()
            .and_then(|c| c.table.as_ref())
            .map(|t| t.row)
            .unwrap_or(0);
        let max_col = row
            .last()
            .and_then(|c| c.table.as_ref())
            .map(|t| t.col)
            .unwrap_or(0);
        let child_ids: Vec<String> = row.iter().map(|c| c.id.clone()).collect();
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
                locator: Locator::SpreadsheetCellRange {
                    sheet: sheet_name.to_string(),
                    start_row: row_idx,
                    start_col: 0,
                    end_row: row_idx,
                    end_col: max_col,
                },
                quality: EvidenceQuality::Exact,
            }],
        });
        cell_blocks.extend(row);
    }

    blocks.push(Block {
        id: tbl_id,
        kind: BlockKind::Table,
        text: None,
        table: None,
        children: row_ids,
        source: vec![SourceSpan {
            container_path: container_path.to_vec(),
            locator: Locator::SpreadsheetCellRange {
                sheet: sheet_name.to_string(),
                start_row: 0,
                start_col: 0,
                end_row: row_blocks.len().saturating_sub(1) as u64,
                end_col: 0,
            },
            quality: EvidenceQuality::Exact,
        }],
    });
    blocks.extend(row_blocks);
    blocks.extend(cell_blocks);
}

fn parse_cell_ref(cell_ref: &str) -> Option<(u64, u64)> {
    let mut col: u64 = 0;
    let mut row_start = 0usize;
    for (idx, ch) in cell_ref.char_indices() {
        if ch.is_ascii_alphabetic() {
            let upper = ch.to_ascii_uppercase() as u64;
            col = col.checked_mul(26)?.checked_add(upper - ('A' as u64) + 1)?;
            row_start = idx + ch.len_utf8();
        } else {
            break;
        }
    }
    if col == 0 || row_start >= cell_ref.len() {
        return None;
    }
    let row_1 = cell_ref[row_start..].parse::<u64>().ok()?;
    Some((row_1.checked_sub(1)?, col.checked_sub(1)?))
}
