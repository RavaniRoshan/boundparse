use crate::{AdapterError, AdapterOutput, FormatAdapter, ParseContext};
use boundparse_model::{
    Block, BlockKind, Diagnostic, EvidenceQuality, FormatDescriptor, Locator, MetadataEntry,
    PolicyMode, Severity, SourceSpan,
};
use boundparse_policy::BudgetKind;
use image::ImageReader;
use std::io::Cursor;

pub struct ImageAdapter;

impl FormatAdapter for ImageAdapter {
    fn descriptor(&self) -> FormatDescriptor {
        FormatDescriptor {
            id: "image".to_string(),
            media_types: vec!["image/png".to_string(), "image/jpeg".to_string()],
            extensions: vec!["png".to_string(), "jpg".to_string(), "jpeg".to_string()],
            contract_summary:
                "PNG/JPEG dimensions, text chunks / EXIF metadata, image reference block"
                    .to_string(),
            limits_summary:
                "Header dimension check bounds pixels (40M default) before decode; OCR off by default"
                    .to_string(),
            tier: "1.0".to_string(),
        }
    }

    fn supports(&self, mime: &str) -> bool {
        matches!(mime, "image/png" | "image/jpeg")
    }

    fn parse(&self, ctx: &mut ParseContext<'_>) -> Result<AdapterOutput, AdapterError> {
        let raw = ctx
            .spooled
            .read_all_at_depth(ctx.budget, ctx.embedded_depth)?;
        let mut diagnostics = Vec::new();
        let mut metadata = Vec::new();

        let reader = ImageReader::new(Cursor::new(&raw))
            .with_guessed_format()
            .map_err(|e| AdapterError::Parse(format!("unrecognized image header: {e}")))?;
        let (width, height) = reader
            .into_dimensions()
            .map_err(|e| AdapterError::Parse(format!("corrupt image dimensions: {e}")))?;

        let pixels = u64::from(width).saturating_mul(u64::from(height));
        ctx.budget.consume(BudgetKind::ImagePixels, pixels)?;

        metadata.push(MetadataEntry {
            namespace: "image".to_string(),
            key: "width".to_string(),
            value: width.to_string(),
            unit: Some("px".to_string()),
            raw: None,
        });
        metadata.push(MetadataEntry {
            namespace: "image".to_string(),
            key: "height".to_string(),
            value: height.to_string(),
            unit: Some("px".to_string()),
            raw: None,
        });

        if ctx.media_type == "image/png" {
            extract_png_text_chunks(&raw, &mut metadata);
        } else if ctx.media_type == "image/jpeg" {
            extract_jpeg_exif(&raw, &mut metadata, &mut diagnostics);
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

        let summary = format!("Image ({}, {}x{} px)", ctx.media_type, width, height);
        ctx.budget.consume(BudgetKind::Blocks, 1)?;
        ctx.budget
            .consume(BudgetKind::OutputBytes, summary.len() as u64)?;
        let block = Block {
            id: ctx.ids.next_block(),
            kind: BlockKind::ImageReference,
            text: Some(summary),
            table: None,
            children: Vec::new(),
            source: vec![SourceSpan {
                container_path: ctx.container_path.to_vec(),
                locator: Locator::ByteRange {
                    projection: "image_header".to_string(),
                    start: 0,
                    end: raw.len().min(64),
                },
                quality: EvidenceQuality::Exact,
            }],
        };

        Ok(AdapterOutput {
            metadata,
            blocks: vec![block],
            embedded: Vec::new(),
            diagnostics,
            partial_reasons: Vec::new(),
        })
    }
}

fn extract_png_text_chunks(raw: &[u8], metadata: &mut Vec<MetadataEntry>) {
    if raw.len() < 8 || &raw[..8] != b"\x89PNG\r\n\x1a\n" {
        return;
    }
    let mut pos = 8usize;
    let mut chunks = 0usize;
    while pos + 12 <= raw.len() && chunks < 256 {
        chunks += 1;
        let len = u32::from_be_bytes([raw[pos], raw[pos + 1], raw[pos + 2], raw[pos + 3]]) as usize;
        let ctype = &raw[pos + 4..pos + 8];
        pos += 8;
        let Some(end) = pos.checked_add(len) else {
            break;
        };
        if end + 4 > raw.len() {
            break;
        }
        let data = &raw[pos..end];
        if ctype == b"tEXt"
            && let Some(sep) = data.iter().position(|&b| b == 0)
        {
            let key = String::from_utf8_lossy(&data[..sep]).trim().to_string();
            let val = String::from_utf8_lossy(&data[sep + 1..]).trim().to_string();
            if !key.is_empty() && !val.is_empty() {
                metadata.push(MetadataEntry {
                    namespace: "png".to_string(),
                    key,
                    value: val,
                    unit: None,
                    raw: None,
                });
            }
        }
        pos = end + 4;
        if ctype == b"IEND" {
            break;
        }
    }
}

fn extract_jpeg_exif(
    raw: &[u8],
    metadata: &mut Vec<MetadataEntry>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let reader = exif::Reader::new();
    match reader.read_from_container(&mut Cursor::new(raw)) {
        Ok(exif_data) => {
            for field in exif_data.fields() {
                let key = field.tag.to_string();
                let val = field.display_value().with_unit(field).to_string();
                if !val.trim().is_empty() {
                    metadata.push(MetadataEntry {
                        namespace: "exif".to_string(),
                        key,
                        value: val,
                        unit: None,
                        raw: None,
                    });
                }
            }
        }
        Err(exif::Error::NotFound(_)) => {}
        Err(e) => {
            diagnostics.push(Diagnostic {
                code: "jpeg_exif_malformed".to_string(),
                severity: Severity::Info,
                stage: "parse".to_string(),
                message: format!("ignored malformed JPEG EXIF header: {e}"),
                locator: None,
                retriable: false,
            });
        }
    }
}
