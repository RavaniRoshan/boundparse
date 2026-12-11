use crate::{AdapterError, AdapterOutput, FormatAdapter, ParseContext};
use boundparse_model::FormatDescriptor;
use boundparse_parser_office::{OfficeError, parse_docx, parse_pptx, parse_xlsx};

pub struct DocxAdapter;

impl FormatAdapter for DocxAdapter {
    fn descriptor(&self) -> FormatDescriptor {
        FormatDescriptor {
            id: "docx".to_string(),
            media_types: vec![
                "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
                    .to_string(),
            ],
            extensions: vec!["docx".to_string()],
            contract_summary:
                "Paragraphs, headings, lists, tables, headers/footers, core properties, tracked change notes"
                    .to_string(),
            limits_summary:
                "Relationship traversal and external targets blocked; zip duplicate/bomb limits enforced"
                    .to_string(),
            tier: "1.0".to_string(),
        }
    }

    fn supports(&self, mime: &str) -> bool {
        mime == "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
    }

    fn parse(&self, ctx: &mut ParseContext<'_>) -> Result<AdapterOutput, AdapterError> {
        let out = parse_docx(
            ctx.spooled,
            ctx.mode,
            &ctx.container_path,
            ctx.budget,
            ctx.ids,
        )
        .map_err(map_office_err)?;

        Ok(AdapterOutput {
            metadata: out.metadata,
            blocks: out.blocks,
            embedded: Vec::new(),
            diagnostics: out.diagnostics,
            partial_reasons: out.partial_reasons,
        })
    }
}

pub struct XlsxAdapter;

impl FormatAdapter for XlsxAdapter {
    fn descriptor(&self) -> FormatDescriptor {
        FormatDescriptor {
            id: "xlsx".to_string(),
            media_types: vec![
                "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet".to_string(),
            ],
            extensions: vec!["xlsx".to_string()],
            contract_summary:
                "Worksheets, literal formulas, cached values, merged cell spans, date1904/1900 system metadata"
                    .to_string(),
            limits_summary:
                "Formulas never evaluated; sparse extreme coordinates capped; cell & zip bomb budgets enforced"
                    .to_string(),
            tier: "1.0".to_string(),
        }
    }

    fn supports(&self, mime: &str) -> bool {
        mime == "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
    }

    fn parse(&self, ctx: &mut ParseContext<'_>) -> Result<AdapterOutput, AdapterError> {
        let out = parse_xlsx(
            ctx.spooled,
            ctx.mode,
            &ctx.container_path,
            ctx.budget,
            ctx.ids,
        )
        .map_err(map_office_err)?;

        Ok(AdapterOutput {
            metadata: out.metadata,
            blocks: out.blocks,
            embedded: Vec::new(),
            diagnostics: out.diagnostics,
            partial_reasons: out.partial_reasons,
        })
    }
}

pub struct PptxAdapter;

impl FormatAdapter for PptxAdapter {
    fn descriptor(&self) -> FormatDescriptor {
        FormatDescriptor {
            id: "pptx".to_string(),
            media_types: vec![
                "application/vnd.openxmlformats-officedocument.presentationml.presentation"
                    .to_string(),
            ],
            extensions: vec!["pptx".to_string()],
            contract_summary:
                "Slides in presentation relationship order, shape text, speaker notes, slide+shape locators"
                    .to_string(),
            limits_summary:
                "Relationship traversal and external targets blocked; reading order follows shape order"
                    .to_string(),
            tier: "1.0".to_string(),
        }
    }

    fn supports(&self, mime: &str) -> bool {
        mime == "application/vnd.openxmlformats-officedocument.presentationml.presentation"
    }

    fn parse(&self, ctx: &mut ParseContext<'_>) -> Result<AdapterOutput, AdapterError> {
        let out = parse_pptx(
            ctx.spooled,
            ctx.mode,
            &ctx.container_path,
            ctx.budget,
            ctx.ids,
        )
        .map_err(map_office_err)?;

        Ok(AdapterOutput {
            metadata: out.metadata,
            blocks: out.blocks,
            embedded: Vec::new(),
            diagnostics: out.diagnostics,
            partial_reasons: out.partial_reasons,
        })
    }
}

pub(crate) fn map_office_err(err: OfficeError) -> AdapterError {
    match err {
        OfficeError::Budget(b) => AdapterError::Budget(b),
        OfficeError::Source(s) => AdapterError::Source(s),
        OfficeError::SecurityPolicy {
            code,
            message,
            diagnostics,
        } => AdapterError::SecurityPolicy {
            code,
            message,
            diagnostics,
        },
        OfficeError::Parse(msg) => AdapterError::Parse(msg),
    }
}
