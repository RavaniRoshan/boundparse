//! Format adapter registry, dispatch, and lightweight format parsers.
#![forbid(unsafe_code)]

pub mod csv_adapter;
pub mod html_adapter;
pub mod image_adapter;
pub mod json_adapter;
pub mod mail_archive_adapter;
pub mod office_adapter;
pub mod pdf_adapter;
pub mod text;
pub mod xml_adapter;

use boundparse_detector::{DetectOutcome, Detector};
use boundparse_model::{
    Block, Completeness, Diagnostic, Document, Embedded, EmbeddedState, ExtractOptions, Extraction,
    FormatDescriptor, IdGenerator, MetadataEntry, PolicyMode, SCHEMA_VERSION_V1, Severity,
};
use boundparse_policy::{Budget, BudgetError};
use boundparse_source::{SourceError, SpooledInput, Spooler};
use sha2::{Digest, Sha256};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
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

#[derive(Debug, Clone)]
pub struct ChildExecOptions {
    pub mode: PolicyMode,
    pub recursive: bool,
    pub include_raw_text: bool,
    pub ocr: bool,
    pub scratch_dir: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct ExtractedChild {
    pub sha256: String,
    pub media_type: Option<String>,
    pub state: EmbeddedState,
    pub reason: Option<String>,
    pub document: Option<Document>,
    pub nested: Vec<Embedded>,
    pub diagnostics: Vec<Diagnostic>,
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
    pub parent_doc_id: String,
    pub container_path: Vec<String>,
    pub budget: &'a Budget,
    pub ids: &'a mut IdGenerator,
    pub registry: &'a AdapterRegistry,
    pub child_options: ChildExecOptions,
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
                Box::new(mail_archive_adapter::EmlAdapter),
                Box::new(mail_archive_adapter::ArchiveAdapter),
                Box::new(image_adapter::ImageAdapter),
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
        self.extract_in_scratch(spooled, detect, opts, budget, ids, None)
    }

    /// Execute extraction confining any nested child spools inside `scratch_dir`.
    pub fn extract_in_scratch(
        &self,
        spooled: &mut SpooledInput,
        detect: &DetectOutcome,
        opts: &ExtractOptions,
        budget: &Budget,
        ids: &mut IdGenerator,
        scratch_dir: Option<&Path>,
    ) -> Result<Extraction, AdapterError> {
        self.extract_at_depth(spooled, detect, opts, 0, &[], budget, ids, scratch_dir)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn extract_child_bytes(
        &self,
        bytes: &[u8],
        filename_hint: Option<&str>,
        media_type_hint: Option<&str>,
        opts: &ChildExecOptions,
        depth: u32,
        container_path: &[String],
        budget: &Budget,
        ids: &mut IdGenerator,
    ) -> Result<ExtractedChild, AdapterError> {
        let cancel = AtomicBool::new(false);
        let mut child_spooled = Spooler::spool_reader(
            Cursor::new(bytes),
            filename_hint,
            media_type_hint,
            budget.limits(),
            &cancel,
            opts.scratch_dir.as_deref(),
        )?;
        let det = Detector::detect(&mut child_spooled, budget.limits())
            .map_err(|e| AdapterError::Parse(e.to_string()))?;
        let extract_opts = ExtractOptions {
            mode: opts.mode,
            recursive: opts.recursive,
            include_raw_text: opts.include_raw_text,
            ocr: opts.ocr,
            ..Default::default()
        };
        let ext = self.extract_at_depth(
            &mut child_spooled,
            &det,
            &extract_opts,
            depth,
            container_path,
            budget,
            ids,
            opts.scratch_dir.as_deref(),
        )?;

        let (state, reason, document) = match ext.completeness {
            Completeness::Complete => (EmbeddedState::Extracted, None, Some(ext.document)),
            Completeness::Partial { reasons } => (
                EmbeddedState::Partial,
                Some(reasons.join("; ")),
                Some(ext.document),
            ),
            Completeness::Unsupported { reason } => {
                (EmbeddedState::Unsupported, Some(reason), None)
            }
            Completeness::Failed { reason } => (EmbeddedState::Failed, Some(reason), None),
        };

        Ok(ExtractedChild {
            sha256: child_spooled.sha256().to_string(),
            media_type: Some(det.detection.mime),
            state,
            reason,
            document,
            nested: ext.embedded,
            diagnostics: ext.diagnostics,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn extract_at_depth(
        &self,
        spooled: &mut SpooledInput,
        detect: &DetectOutcome,
        opts: &ExtractOptions,
        embedded_depth: u32,
        container_path: &[String],
        budget: &Budget,
        ids: &mut IdGenerator,
        scratch_dir: Option<&Path>,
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
            embedded_depth,
            parent_doc_id: doc_id.clone(),
            container_path: container_path.to_vec(),
            budget,
            ids,
            registry: self,
            child_options: ChildExecOptions {
                mode: opts.mode,
                recursive: opts.recursive,
                include_raw_text: opts.include_raw_text,
                ocr: opts.ocr,
                scratch_dir: scratch_dir.map(Path::to_path_buf),
            },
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
