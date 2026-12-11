use boundparse_model::{
    Block, BlockKind, Diagnostic, EvidenceQuality, FormatDescriptor, IdGenerator, Locator,
    MetadataEntry, PolicyMode, Severity, SourceSpan,
};
use boundparse_policy::{Budget, BudgetError, BudgetKind};

use crate::{AdapterError, AdapterOutput, FormatAdapter, ParseContext, decode_text_bytes};

pub struct TextMarkdownAdapter;

impl FormatAdapter for TextMarkdownAdapter {
    fn descriptor(&self) -> FormatDescriptor {
        FormatDescriptor {
            id: "text_markdown".to_string(),
            media_types: vec!["text/plain".to_string(), "text/markdown".to_string()],
            extensions: vec!["txt".to_string(), "log".to_string(), "md".to_string(), "markdown".to_string()],
            contract_summary: "UTF-8/UTF-16 BOM text & Markdown headings, lists, quotes, code fences, and LF ByteRange spans".to_string(),
            limits_summary: "Bounded input/output bytes, blocks; no include or macro evaluation".to_string(),
            tier: "1.0".to_string(),
        }
    }

    fn supports(&self, mime: &str) -> bool {
        matches!(mime, "text/plain" | "text/markdown" | "text/x-markdown")
    }

    fn parse(&self, ctx: &mut ParseContext<'_>) -> Result<AdapterOutput, AdapterError> {
        let raw = ctx
            .spooled
            .read_all_at_depth(ctx.budget, ctx.embedded_depth)?;
        let mut diagnostics = Vec::new();
        let (decoded, enc_name) = decode_text_bytes(&raw, &mut diagnostics);
        let normalized = decoded.replace("\r\n", "\n").replace('\r', "\n");

        let line_count = if normalized.is_empty() {
            0
        } else {
            normalized.lines().count()
        };
        let metadata = vec![
            MetadataEntry {
                namespace: "text".to_string(),
                key: "encoding".to_string(),
                value: enc_name.to_string(),
                unit: None,
                raw: None,
            },
            MetadataEntry {
                namespace: "text".to_string(),
                key: "line_count".to_string(),
                value: line_count.to_string(),
                unit: Some("lines".to_string()),
                raw: None,
            },
        ];

        if ctx.mode == PolicyMode::MetadataOnly {
            return Ok(AdapterOutput {
                metadata,
                blocks: Vec::new(),
                embedded: Vec::new(),
                diagnostics,
                partial_reasons: Vec::new(),
            });
        }

        let is_md = ctx.media_type == "text/markdown" || ctx.media_type == "text/x-markdown";
        let mut sink = TextBlockSink {
            blocks: Vec::new(),
            ids: ctx.ids,
            container_path: &ctx.container_path,
            budget: ctx.budget,
            partial_reasons: Vec::new(),
            diagnostics,
        };

        if is_md {
            parse_markdown_blocks(&normalized, &mut sink)?;
        } else {
            parse_plain_paragraphs(&normalized, &mut sink)?;
        }

        Ok(AdapterOutput {
            metadata,
            blocks: sink.blocks,
            embedded: Vec::new(),
            diagnostics: sink.diagnostics,
            partial_reasons: sink.partial_reasons,
        })
    }
}

struct TextBlockSink<'a> {
    blocks: Vec<Block>,
    ids: &'a mut IdGenerator,
    container_path: &'a [String],
    budget: &'a Budget,
    partial_reasons: Vec<String>,
    diagnostics: Vec<Diagnostic>,
}

impl<'a> TextBlockSink<'a> {
    fn push(
        &mut self,
        kind: BlockKind,
        text: &str,
        start: usize,
        end: usize,
    ) -> Result<bool, AdapterError> {
        if let Err(e) = self.budget.consume(BudgetKind::Blocks, 1) {
            return handle_truncation(e, &mut self.partial_reasons, &mut self.diagnostics);
        }
        if let Err(e) = self
            .budget
            .consume(BudgetKind::OutputBytes, text.len() as u64)
        {
            return handle_truncation(e, &mut self.partial_reasons, &mut self.diagnostics);
        }
        self.blocks.push(Block {
            id: self.ids.next_block(),
            kind,
            text: Some(text.to_string()),
            table: None,
            children: Vec::new(),
            source: vec![SourceSpan {
                container_path: self.container_path.to_vec(),
                locator: Locator::ByteRange {
                    projection: "normalized_text".to_string(),
                    start,
                    end,
                },
                quality: EvidenceQuality::Exact,
            }],
        });
        Ok(true)
    }

    fn flush_para(
        &mut self,
        para_start: &mut Option<usize>,
        para_buf: &mut String,
    ) -> Result<(), AdapterError> {
        if let Some(ps) = para_start.take() {
            let ptxt = para_buf.trim_end_matches('\n').to_string();
            para_buf.clear();
            if !ptxt.is_empty() {
                let _ = self.push(BlockKind::Paragraph, &ptxt, ps, ps + ptxt.len())?;
            }
        }
        Ok(())
    }
}

fn handle_truncation(
    err: BudgetError,
    partial_reasons: &mut Vec<String>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<bool, AdapterError> {
    match err {
        BudgetError::Cancelled | BudgetError::Timeout { .. } => Err(AdapterError::Budget(err)),
        other => {
            partial_reasons.push(other.to_string());
            diagnostics.push(Diagnostic {
                code: "output_budget_truncated".to_string(),
                severity: Severity::Warning,
                stage: "parse".to_string(),
                message: other.to_string(),
                locator: None,
                retriable: false,
            });
            Ok(false)
        }
    }
}

fn parse_plain_paragraphs(text: &str, sink: &mut TextBlockSink<'_>) -> Result<(), AdapterError> {
    let mut para_start: Option<usize> = None;
    let mut para_end = 0usize;
    let mut offset = 0usize;

    for raw_line in text.split('\n') {
        let line_len = raw_line.len();
        if raw_line.trim().is_empty() {
            if let Some(start) = para_start.take() {
                let slice = text[start..para_end].trim_end_matches('\n');
                if !slice.is_empty()
                    && !sink.push(BlockKind::Paragraph, slice, start, start + slice.len())?
                {
                    return Ok(());
                }
            }
        } else {
            if para_start.is_none() {
                para_start = Some(offset);
            }
            para_end = offset + line_len;
        }
        offset += line_len + 1;
    }

    if let Some(start) = para_start {
        let end = para_end.min(text.len());
        let slice = text[start..end].trim_end_matches('\n');
        if !slice.is_empty() {
            let _ = sink.push(BlockKind::Paragraph, slice, start, start + slice.len())?;
        }
    }
    Ok(())
}

fn parse_markdown_blocks(text: &str, sink: &mut TextBlockSink<'_>) -> Result<(), AdapterError> {
    let mut offset = 0usize;
    let mut in_code = false;
    let mut code_start = 0usize;
    let mut code_buf = String::new();
    let mut para_start: Option<usize> = None;
    let mut para_buf = String::new();

    for line in text.split('\n') {
        let line_start = offset;
        let line_end = offset + line.len();
        offset = line_end + 1;
        let trimmed = line.trim_start();

        if trimmed.starts_with("```") {
            sink.flush_para(&mut para_start, &mut para_buf)?;
            if !in_code {
                in_code = true;
                code_start = line_start;
                code_buf.clear();
            } else {
                in_code = false;
                let content = code_buf.trim_end_matches('\n').to_string();
                code_buf.clear();
                if !sink.push(
                    BlockKind::Code,
                    &content,
                    code_start,
                    line_end.min(text.len()),
                )? {
                    return Ok(());
                }
            }
            continue;
        }

        if in_code {
            if !code_buf.is_empty() {
                code_buf.push('\n');
            }
            code_buf.push_str(line);
            continue;
        }

        if trimmed.is_empty() {
            sink.flush_para(&mut para_start, &mut para_buf)?;
            continue;
        }

        if let Some((lvl, heading_txt)) = parse_atx_heading(trimmed) {
            sink.flush_para(&mut para_start, &mut para_buf)?;
            if !sink.push(
                BlockKind::Heading { level: lvl },
                heading_txt,
                line_start,
                line_end.min(text.len()),
            )? {
                return Ok(());
            }
            continue;
        }

        if trimmed == "---" || trimmed == "***" {
            sink.flush_para(&mut para_start, &mut para_buf)?;
            if !sink.push(
                BlockKind::Separator,
                "",
                line_start,
                line_end.min(text.len()),
            )? {
                return Ok(());
            }
            continue;
        }

        if let Some(item) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            sink.flush_para(&mut para_start, &mut para_buf)?;
            if !sink.push(
                BlockKind::ListItem,
                item.trim(),
                line_start,
                line_end.min(text.len()),
            )? {
                return Ok(());
            }
            continue;
        }

        if let Some(quote) = trimmed.strip_prefix("> ") {
            sink.flush_para(&mut para_start, &mut para_buf)?;
            if !sink.push(
                BlockKind::Quote,
                quote.trim(),
                line_start,
                line_end.min(text.len()),
            )? {
                return Ok(());
            }
            continue;
        }

        if para_start.is_none() {
            para_start = Some(line_start);
        } else {
            para_buf.push('\n');
        }
        para_buf.push_str(line);
    }

    if in_code && !code_buf.is_empty() {
        let _ = sink.push(
            BlockKind::Code,
            code_buf.trim_end_matches('\n'),
            code_start,
            text.len(),
        )?;
    } else {
        sink.flush_para(&mut para_start, &mut para_buf)?;
    }
    Ok(())
}

fn parse_atx_heading(trimmed: &str) -> Option<(u8, &str)> {
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) {
        let rest = &trimmed[hashes..];
        if let Some(stripped) = rest.strip_prefix(' ') {
            return Some((hashes as u8, stripped.trim()));
        }
    }
    None
}
