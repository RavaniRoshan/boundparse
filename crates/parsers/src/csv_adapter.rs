use boundparse_model::{
    Block, BlockKind, Diagnostic, EvidenceQuality, FormatDescriptor, Locator, MetadataEntry,
    PolicyMode, Severity, SourceSpan, TableCellData,
};
use boundparse_policy::{BudgetError, BudgetKind};

use crate::{AdapterError, AdapterOutput, FormatAdapter, ParseContext, decode_text_bytes};

pub struct CsvTsvAdapter;

impl FormatAdapter for CsvTsvAdapter {
    fn descriptor(&self) -> FormatDescriptor {
        FormatDescriptor {
            id: "csv_tsv".to_string(),
            media_types: vec![
                "text/csv".to_string(),
                "text/tab-separated-values".to_string(),
            ],
            extensions: vec!["csv".to_string(), "tsv".to_string()],
            contract_summary:
                "Quoted fields, optional headers, row/col coordinates, literal formulas".to_string(),
            limits_summary:
                "Bounded cell count, output bytes, and blocks; never evaluates formulas".to_string(),
            tier: "1.0".to_string(),
        }
    }

    fn supports(&self, mime: &str) -> bool {
        matches!(mime, "text/csv" | "text/tab-separated-values")
    }

    fn parse(&self, ctx: &mut ParseContext<'_>) -> Result<AdapterOutput, AdapterError> {
        let raw = ctx
            .spooled
            .read_all_at_depth(ctx.budget, ctx.embedded_depth)?;
        let mut diagnostics = Vec::new();
        let (decoded, enc_name) = decode_text_bytes(&raw, &mut diagnostics);

        let delim = if ctx.media_type == "text/tab-separated-values" {
            b'\t'
        } else {
            b','
        };

        let mut reader = csv::ReaderBuilder::new()
            .has_headers(false)
            .delimiter(delim)
            .flexible(true)
            .from_reader(decoded.as_bytes());

        let mut rows_blocks = Vec::new();
        let mut cell_blocks = Vec::new();
        let mut row_ids = Vec::new();
        let mut row_idx = 0u64;
        let mut max_cols = 0u64;
        let mut partial_reasons = Vec::new();

        for rec in reader.records() {
            ctx.budget.checkpoint()?;
            let record = match rec {
                Ok(r) => r,
                Err(e) => {
                    diagnostics.push(Diagnostic {
                        code: "csv_record_error".to_string(),
                        severity: Severity::Warning,
                        stage: "parse".to_string(),
                        message: e.to_string(),
                        locator: None,
                        retriable: false,
                    });
                    partial_reasons.push(format!("csv parse error: {e}"));
                    break;
                }
            };

            let mut row_cell_ids = Vec::new();
            for (col_idx, field) in record.iter().enumerate() {
                if let Err(e) = ctx.budget.consume(BudgetKind::SpreadsheetCells, 1) {
                    handle_csv_limit(e, &mut partial_reasons, &mut diagnostics)?;
                    break;
                }
                if let Err(e) = ctx
                    .budget
                    .consume(BudgetKind::OutputBytes, field.len() as u64)
                {
                    handle_csv_limit(e, &mut partial_reasons, &mut diagnostics)?;
                    break;
                }
                if let Err(e) = ctx.budget.consume(BudgetKind::Blocks, 1) {
                    handle_csv_limit(e, &mut partial_reasons, &mut diagnostics)?;
                    break;
                }

                let c_id = ctx.ids.next_block();
                let formula = field.starts_with('=').then(|| field.to_string());
                cell_blocks.push(Block {
                    id: c_id.clone(),
                    kind: BlockKind::Cell,
                    text: Some(field.to_string()),
                    table: Some(TableCellData {
                        row: row_idx,
                        col: col_idx as u64,
                        row_span: 1,
                        col_span: 1,
                        raw_display: field.to_string(),
                        typed_value: None,
                        formula,
                        cached_value: None,
                    }),
                    children: Vec::new(),
                    source: vec![SourceSpan {
                        container_path: ctx.container_path.clone(),
                        locator: Locator::SpreadsheetCellRange {
                            sheet: "sheet1".to_string(),
                            start_row: row_idx,
                            start_col: col_idx as u64,
                            end_row: row_idx,
                            end_col: col_idx as u64,
                        },
                        quality: EvidenceQuality::Exact,
                    }],
                });
                row_cell_ids.push(c_id);
            }

            if !row_cell_ids.is_empty() {
                max_cols = max_cols.max(row_cell_ids.len() as u64);
                let r_id = ctx.ids.next_block();
                row_ids.push(r_id.clone());
                rows_blocks.push(Block {
                    id: r_id,
                    kind: BlockKind::Row,
                    text: None,
                    table: None,
                    children: row_cell_ids,
                    source: vec![SourceSpan {
                        container_path: ctx.container_path.clone(),
                        locator: Locator::SpreadsheetCellRange {
                            sheet: "sheet1".to_string(),
                            start_row: row_idx,
                            start_col: 0,
                            end_row: row_idx,
                            end_col: max_cols.saturating_sub(1),
                        },
                        quality: EvidenceQuality::Exact,
                    }],
                });
            }
            if !partial_reasons.is_empty() {
                break;
            }
            row_idx += 1;
        }

        let metadata = vec![
            MetadataEntry {
                namespace: "text".to_string(),
                key: "encoding".to_string(),
                value: enc_name.to_string(),
                unit: None,
                raw: None,
            },
            MetadataEntry {
                namespace: "table".to_string(),
                key: "rows".to_string(),
                value: row_ids.len().to_string(),
                unit: Some("rows".to_string()),
                raw: None,
            },
            MetadataEntry {
                namespace: "table".to_string(),
                key: "cols".to_string(),
                value: max_cols.to_string(),
                unit: Some("columns".to_string()),
                raw: None,
            },
        ];

        if ctx.mode == PolicyMode::MetadataOnly {
            return Ok(AdapterOutput {
                metadata,
                blocks: Vec::new(),
                embedded: Vec::new(),
                diagnostics,
                partial_reasons,
            });
        }

        let mut blocks = Vec::with_capacity(1 + rows_blocks.len() + cell_blocks.len());
        if !row_ids.is_empty() {
            let t_id = ctx.ids.next_block();
            blocks.push(Block {
                id: t_id,
                kind: BlockKind::Table,
                text: None,
                table: None,
                children: row_ids,
                source: vec![SourceSpan {
                    container_path: ctx.container_path.clone(),
                    locator: Locator::SpreadsheetCellRange {
                        sheet: "sheet1".to_string(),
                        start_row: 0,
                        start_col: 0,
                        end_row: row_idx.saturating_sub(1),
                        end_col: max_cols.saturating_sub(1),
                    },
                    quality: EvidenceQuality::Exact,
                }],
            });
            blocks.extend(rows_blocks);
            blocks.extend(cell_blocks);
        }

        Ok(AdapterOutput {
            metadata,
            blocks,
            embedded: Vec::new(),
            diagnostics,
            partial_reasons,
        })
    }
}

fn handle_csv_limit(
    err: BudgetError,
    partial_reasons: &mut Vec<String>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<(), AdapterError> {
    match err {
        BudgetError::Cancelled | BudgetError::Timeout { .. } => Err(AdapterError::Budget(err)),
        other => {
            partial_reasons.push(other.to_string());
            diagnostics.push(Diagnostic {
                code: "csv_budget_limit".to_string(),
                severity: Severity::Warning,
                stage: "parse".to_string(),
                message: other.to_string(),
                locator: None,
                retriable: false,
            });
            Ok(())
        }
    }
}
