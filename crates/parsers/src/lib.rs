//! Format adapter registry, dispatch, and lightweight format parsers.
#![forbid(unsafe_code)]

pub mod csv_adapter;
pub mod html_adapter;
pub mod json_adapter;
pub mod office_adapter;
pub mod pdf_adapter;
pub mod text;
pub mod xml_adapter;

use boundparse_detector::DetectOutcome;
use boundparse_model::{
    Block, Completeness, Diagnostic, Document, Embedded, ExtractOptions, Extraction,
    FormatDescriptor, IdGenerator, MetadataEntry, PolicyMode, SCHEMA_VERSION_V1, Severity,
};
use boundparse_policy::{Budget, BudgetError};
use boundparse_source::{SourceError, SpooledInput};
use sha2::{Digest, Sha256};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum AdapterError {
    #[error("budget or cancellation limit triggered: {0}")]
    Budget(#[from] BudgetError),
    #[error("source input error: {0}")]
    Source(#[from] SourceError),
    #[error("security policy rejected input ({code}): {message}")]
    SecurityPolicy {
        code: String,
        message: String,
        diagnostics: Vec<Diagnostic>,
    },
    #[error("parse error: {0}")]
    Parse(String),
    #[error("unsupported media type: {0}")]
    Unsupported(String),
    #[error("unsupported feature: {reason}")]
    UnsupportedWithDiagnostics {
        reason: String,
        diagnostics: Vec<Diagnostic>,
    },
}

/// Output produced by an individual format adapter.
#[derive(Debug, Clone)]
pub struct AdapterOutput {
    pub metadata: Vec<MetadataEntry>,
    pub blocks: Vec<Block>,
    pub embedded: Vec<Embedded>,
    pub diagnostics: Vec<Diagnostic>,
    pub partial_reasons: Vec<String>,
}

/// Context passed into an internal format adapter.
pub struct ParseContext<'a> {
    pub spooled: &'a mut SpooledInput,
    pub media_type: String,
    pub mode: PolicyMode,
    pub recursive: bool,
    pub include_raw_text: bool,
    pub ocr: bool,
    pub embedded_depth: u32,
    pub container_path: Vec<String>,
    pub budget: &'a Budget,
    pub ids: &'a mut IdGenerator,
}

/// Internal adapter trait implemented per format family.
pub trait FormatAdapter: Send + Sync {
    fn descriptor(&self) -> FormatDescriptor;
    fn supports(&self, mime: &str) -> bool;
    fn parse(&self, ctx: &mut ParseContext<'_>) -> Result<AdapterOutput, AdapterError>;
}

/// Registry owning all compiled-in format adapters.
pub struct AdapterRegistry {
    adapters: Vec<Box<dyn FormatAdapter>>,
}

impl Default for AdapterRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl AdapterRegistry {
    pub fn new() -> Self {
        Self {
            adapters: vec![
                Box::new(text::TextMarkdownAdapter),
                Box::new(csv_adapter::CsvTsvAdapter),
                Box::new(json_adapter::JsonAdapter),
                Box::new(xml_adapter::XmlAdapter),
                Box::new(html_adapter::HtmlAdapter),
                Box::new(office_adapter::DocxAdapter),
                Box::new(office_adapter::XlsxAdapter),
                Box::new(office_adapter::PptxAdapter),
                Box::new(pdf_adapter::PdfAdapter),
            ],
        }
    }

    pub fn descriptors(&self) -> Vec<FormatDescriptor> {
        self.adapters.iter().map(|a| a.descriptor()).collect()
    }

    pub fn registry_digest(&self) -> String {
        let mut h = Sha256::new();
        for d in self.descriptors() {
            h.update(d.id.as_bytes());
            for m in d.media_types {
                h.update(m.as_bytes());
            }
        }
        hex::encode(h.finalize())
    }

    pub fn extract(
        &self,
        spooled: &mut SpooledInput,
        detect: &DetectOutcome,
        opts: &ExtractOptions,
        budget: &Budget,
        ids: &mut IdGenerator,
    ) -> Result<Extraction, AdapterError> {
        let doc_id = ids.next_doc();
        let sha256 = spooled.sha256().to_string();
        let media_type = detect.detection.mime.clone();
        let mut diagnostics = detect.diagnostics.clone();

        let adapter = self.adapters.iter().find(|a| a.supports(&media_type));
        let Some(adapter) = adapter else {
            diagnostics.push(Diagnostic {
                code: "unsupported_media_type".to_string(),
                severity: Severity::Warning,
                stage: "dispatch".to_string(),
                message: format!("no 1.0 adapter handles detected media type '{media_type}'"),
                locator: None,
                retriable: false,
            });
            return Ok(Extraction {
                schema_version: SCHEMA_VERSION_V1.to_string(),
                document: Document {
                    id: doc_id,
                    sha256,
                    media_type,
                    metadata: Vec::new(),
                    blocks: Vec::new(),
                },
                embedded: Vec::new(),
                diagnostics,
                completeness: Completeness::Unsupported {
                    reason: format!("unsupported media type: {}", detect.detection.mime),
                },
                operational: None,
            });
        };

        let mut ctx = ParseContext {
            spooled,
            media_type: media_type.clone(),
            mode: opts.mode,
            recursive: opts.recursive,
            include_raw_text: opts.include_raw_text,
            ocr: opts.ocr,
            embedded_depth: 0,
            container_path: Vec::new(),
            budget,
            ids,
        };

        match adapter.parse(&mut ctx) {
            Ok(out) => {
                diagnostics.extend(out.diagnostics);
                let completeness = if out.partial_reasons.is_empty() {
                    Completeness::Complete
                } else if opts.mode == PolicyMode::Strict {
                    Completeness::Failed {
                        reason: out.partial_reasons.join("; "),
                    }
                } else {
                    Completeness::Partial {
                        reasons: out.partial_reasons,
                    }
                };
                Ok(Extraction {
                    schema_version: SCHEMA_VERSION_V1.to_string(),
                    document: Document {
                        id: doc_id,
                        sha256,
                        media_type,
                        metadata: out.metadata,
                        blocks: out.blocks,
                    },
                    embedded: out.embedded,
                    diagnostics,
                    completeness,
                    operational: None,
                })
            }
            Err(AdapterError::SecurityPolicy {
                message,
                diagnostics: extra,
                ..
            }) => {
                diagnostics.extend(extra);
                Ok(Extraction {
                    schema_version: SCHEMA_VERSION_V1.to_string(),
                    document: Document {
                        id: doc_id,
                        sha256,
                        media_type,
                        metadata: Vec::new(),
                        blocks: Vec::new(),
                    },
                    embedded: Vec::new(),
                    diagnostics,
                    completeness: Completeness::Failed { reason: message },
                    operational: None,
                })
            }
            Err(AdapterError::Budget(b)) => {
                let msg = b.to_string();
                diagnostics.push(Diagnostic {
                    code: "budget_exceeded".to_string(),
                    severity: Severity::Error,
                    stage: "parse".to_string(),
                    message: msg.clone(),
                    locator: None,
                    retriable: false,
                });
                Ok(Extraction {
                    schema_version: SCHEMA_VERSION_V1.to_string(),
                    document: Document {
                        id: doc_id,
                        sha256,
                        media_type,
                        metadata: Vec::new(),
                        blocks: Vec::new(),
                    },
                    embedded: Vec::new(),
                    diagnostics,
                    completeness: Completeness::Failed { reason: msg },
                    operational: None,
                })
            }
            Err(AdapterError::Parse(msg)) => {
                diagnostics.push(Diagnostic {
                    code: "parse_failure".to_string(),
                    severity: Severity::Error,
                    stage: "parse".to_string(),
                    message: msg.clone(),
                    locator: None,
                    retriable: false,
                });
                Ok(Extraction {
                    schema_version: SCHEMA_VERSION_V1.to_string(),
                    document: Document {
                        id: doc_id,
                        sha256,
                        media_type,
                        metadata: Vec::new(),
                        blocks: Vec::new(),
                    },
                    embedded: Vec::new(),
                    diagnostics,
                    completeness: Completeness::Failed { reason: msg },
                    operational: None,
                })
            }
            Err(AdapterError::UnsupportedWithDiagnostics {
                reason,
                diagnostics: extra,
            }) => {
                diagnostics.extend(extra);
                Ok(Extraction {
                    schema_version: SCHEMA_VERSION_V1.to_string(),
                    document: Document {
                        id: doc_id,
                        sha256,
                        media_type,
                        metadata: Vec::new(),
                        blocks: Vec::new(),
                    },
                    embedded: Vec::new(),
                    diagnostics,
                    completeness: Completeness::Unsupported { reason },
                    operational: None,
                })
            }
            Err(e) => Err(e),
        }
    }
}

/// Shared conservative BOM + UTF-8 decoder emitting explicit warnings on lossy replacement.
pub fn decode_text_bytes(raw: &[u8], diagnostics: &mut Vec<Diagnostic>) -> (String, &'static str) {
    if let Some(rest) = raw.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        let (cow, _, had_err) = encoding_rs::UTF_8.decode(rest);
        if had_err {
            push_lossy_warning(diagnostics, "utf-8-bom");
        }
        return (cow.into_owned(), "utf-8-bom");
    }
    if let Some(rest) = raw.strip_prefix(&[0xFF, 0xFE]) {
        let (cow, _, had_err) = encoding_rs::UTF_16LE.decode(rest);
        if had_err {
            push_lossy_warning(diagnostics, "utf-16le");
        }
        return (cow.into_owned(), "utf-16le");
    }
    if let Some(rest) = raw.strip_prefix(&[0xFE, 0xFF]) {
        let (cow, _, had_err) = encoding_rs::UTF_16BE.decode(rest);
        if had_err {
            push_lossy_warning(diagnostics, "utf-16be");
        }
        return (cow.into_owned(), "utf-16be");
    }
    match std::str::from_utf8(raw) {
        Ok(s) => (s.to_string(), "utf-8"),
        Err(_) => {
            let (cow, _, _) = encoding_rs::UTF_8.decode(raw);
            push_lossy_warning(diagnostics, "utf-8-lossy");
            (cow.into_owned(), "utf-8-lossy")
        }
    }
}

fn push_lossy_warning(diagnostics: &mut Vec<Diagnostic>, encoding: &str) {
    diagnostics.push(Diagnostic {
        code: "lossy_encoding_replacement".to_string(),
        severity: Severity::Warning,
        stage: "decode".to_string(),
        message: format!("invalid byte sequences replaced while decoding as {encoding}"),
        locator: None,
        retriable: false,
    });
}
