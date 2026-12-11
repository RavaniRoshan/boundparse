use crate::{AdapterError, AdapterOutput, FormatAdapter, ParseContext};
use boundparse_model::FormatDescriptor;
use boundparse_parser_pdf::{PdfError, parse_pdf};

pub struct PdfAdapter;

impl FormatAdapter for PdfAdapter {
    fn descriptor(&self) -> FormatDescriptor {
        FormatDescriptor {
            id: "pdf".to_string(),
            media_types: vec!["application/pdf".to_string()],
            extensions: vec!["pdf".to_string()],
            contract_summary:
                "Page-ordered decoded text, /Info metadata, page provenance, ToUnicode & scan diagnostics"
                    .to_string(),
            limits_summary:
                "No scripts or OpenAction execution; encrypted unsupported; stream decompression & page/object caps enforced"
                    .to_string(),
            tier: "1.0".to_string(),
        }
    }

    fn supports(&self, mime: &str) -> bool {
        mime == "application/pdf"
    }

    fn parse(&self, ctx: &mut ParseContext<'_>) -> Result<AdapterOutput, AdapterError> {
        let out = parse_pdf(
            ctx.spooled,
            ctx.mode,
            ctx.ocr,
            &ctx.container_path,
            ctx.budget,
            ctx.ids,
        )
        .map_err(|e| match e {
            PdfError::Budget(b) => AdapterError::Budget(b),
            PdfError::Source(s) => AdapterError::Source(s),
            PdfError::Unsupported {
                message,
                diagnostics,
                ..
            } => AdapterError::UnsupportedWithDiagnostics {
                reason: message,
                diagnostics,
            },
            PdfError::Parse(m) => AdapterError::Parse(m),
        })?;

        Ok(AdapterOutput {
            metadata: out.metadata,
            blocks: out.blocks,
            embedded: Vec::new(),
            diagnostics: out.diagnostics,
            partial_reasons: out.partial_reasons,
        })
    }
}
