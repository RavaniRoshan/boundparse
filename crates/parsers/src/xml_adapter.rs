use boundparse_model::{
    Block, BlockKind, Diagnostic, EvidenceQuality, FormatDescriptor, Locator, PolicyMode, Severity,
    SourceSpan,
};
use boundparse_policy::BudgetKind;
use quick_xml::Reader;
use quick_xml::events::Event;

use crate::{AdapterError, AdapterOutput, FormatAdapter, ParseContext, decode_text_bytes};

pub struct XmlAdapter;

impl FormatAdapter for XmlAdapter {
    fn descriptor(&self) -> FormatDescriptor {
        FormatDescriptor {
            id: "xml".to_string(),
            media_types: vec!["application/xml".to_string(), "text/xml".to_string()],
            extensions: vec!["xml".to_string()],
            contract_summary:
                "Incremental XML event reader with element path locators; DTD/XXE/XInclude forbidden"
                    .to_string(),
            limits_summary: "Bounded depth, node count, and zero external entity resolution"
                .to_string(),
            tier: "1.0".to_string(),
        }
    }

    fn supports(&self, mime: &str) -> bool {
        matches!(mime, "application/xml" | "text/xml")
    }

    fn parse(&self, ctx: &mut ParseContext<'_>) -> Result<AdapterOutput, AdapterError> {
        let raw = ctx
            .spooled
            .read_all_at_depth(ctx.budget, ctx.embedded_depth)?;
        let mut diagnostics = Vec::new();
        let (decoded, _enc) = decode_text_bytes(&raw, &mut diagnostics);

        let mut reader = Reader::from_str(&decoded);
        reader.config_mut().trim_text(true);
        reader.config_mut().expand_empty_elements = false;

        let mut stack: Vec<String> = Vec::new();
        let mut blocks = Vec::new();
        let mut partial_reasons = Vec::new();

        loop {
            ctx.budget.checkpoint()?;
            match reader.read_event() {
                Ok(Event::Start(e)) => {
                    let name = e.name().as_ref().to_string();
                    stack.push(name);
                    ctx.budget.check_structured_depth(stack.len() as u32)?;
                    ctx.budget.consume(BudgetKind::StructuredNodes, 1)?;
                }
                Ok(Event::Empty(e)) => {
                    let _name = e.name().as_ref();
                    ctx.budget
                        .check_structured_depth((stack.len() + 1) as u32)?;
                    ctx.budget.consume(BudgetKind::StructuredNodes, 1)?;
                }
                Ok(Event::End(_)) => {
                    stack.pop();
                }
                Ok(Event::DocType(_)) => {
                    diagnostics.push(Diagnostic {
                        code: "xxe_dtd_forbidden".to_string(),
                        severity: Severity::Error,
                        stage: "parse".to_string(),
                        message: "XML DOCTYPE / entity declarations are forbidden".to_string(),
                        locator: None,
                        retriable: false,
                    });
                    return Err(AdapterError::SecurityPolicy {
                        code: "xxe_dtd_forbidden".to_string(),
                        message: "XML DOCTYPE / entity declarations are forbidden".to_string(),
                        diagnostics,
                    });
                }
                Ok(Event::Text(t)) => {
                    if ctx.mode == PolicyMode::MetadataOnly {
                        continue;
                    }
                    let txt = t.as_ref().trim().to_string();
                    if txt.is_empty() {
                        continue;
                    }
                    if let Err(e) = ctx.budget.consume(BudgetKind::Blocks, 1) {
                        partial_reasons.push(e.to_string());
                        break;
                    }
                    if let Err(e) = ctx
                        .budget
                        .consume(BudgetKind::OutputBytes, txt.len() as u64)
                    {
                        partial_reasons.push(e.to_string());
                        break;
                    }
                    let path = format!("/{}", stack.join("/"));
                    blocks.push(Block {
                        id: ctx.ids.next_block(),
                        kind: BlockKind::Paragraph,
                        text: Some(txt),
                        table: None,
                        children: Vec::new(),
                        source: vec![SourceSpan {
                            container_path: ctx.container_path.clone(),
                            locator: Locator::XmlPart {
                                part: "xml".to_string(),
                                element_path: path,
                            },
                            quality: EvidenceQuality::Exact,
                        }],
                    });
                }
                Ok(Event::CData(c)) => {
                    if ctx.mode == PolicyMode::MetadataOnly {
                        continue;
                    }
                    let txt = c.as_ref().trim().to_string();
                    if !txt.is_empty() {
                        ctx.budget.consume(BudgetKind::Blocks, 1)?;
                        ctx.budget
                            .consume(BudgetKind::OutputBytes, txt.len() as u64)?;
                        let path = format!("/{}", stack.join("/"));
                        blocks.push(Block {
                            id: ctx.ids.next_block(),
                            kind: BlockKind::Paragraph,
                            text: Some(txt),
                            table: None,
                            children: Vec::new(),
                            source: vec![SourceSpan {
                                container_path: ctx.container_path.clone(),
                                locator: Locator::XmlPart {
                                    part: "xml".to_string(),
                                    element_path: path,
                                },
                                quality: EvidenceQuality::Exact,
                            }],
                        });
                    }
                }
                Ok(Event::Eof) => break,
                Ok(_) => {}
                Err(e) => {
                    diagnostics.push(Diagnostic {
                        code: "xml_parse_error".to_string(),
                        severity: Severity::Error,
                        stage: "parse".to_string(),
                        message: e.to_string(),
                        locator: None,
                        retriable: false,
                    });
                    return Err(AdapterError::Parse(e.to_string()));
                }
            }
        }

        Ok(AdapterOutput {
            metadata: Vec::new(),
            blocks,
            embedded: Vec::new(),
            diagnostics,
            partial_reasons,
        })
    }
}
