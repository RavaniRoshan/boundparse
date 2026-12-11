//! Core versioned schema, provenance, diagnostics, and request contract types for BoundParse.
#![forbid(unsafe_code)]

pub mod validate;

use base64::Engine;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub use validate::{ModelValidationError, is_valid_sha256, validate_document, validate_extraction};

/// Canonical schema version emitted by BoundParse 1.x.
pub const SCHEMA_VERSION_V1: &str = "1.0";

/// Policy strictness mode governing partial extraction vs failure on limits or unsupported features.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyMode {
    /// Fail the job on any truncation, limit breach, or partial parse condition.
    Strict,
    /// Return a partial result with explicit completeness reasons and diagnostics when recoverable.
    #[default]
    BestEffort,
    /// Extract container detection and metadata only without full body blocks.
    MetadataOnly,
}

/// Optional deterministic chunking configuration applied during normalization.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChunkOptions {
    pub max_chars: usize,
    pub overlap_chars: usize,
}

/// Optional downward limit overrides requested by a caller.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LimitsOverride {
    pub max_input_bytes: Option<u64>,
    pub max_decompressed_bytes: Option<u64>,
    pub max_output_bytes: Option<u64>,
    pub max_blocks: Option<u64>,
    pub max_embedded_depth: Option<u32>,
    pub max_embedded_children: Option<u32>,
    pub max_archive_entries: Option<u64>,
    pub max_pdf_pages: Option<u32>,
    pub max_spreadsheet_cells: Option<u64>,
    pub wall_time_ms: Option<u64>,
}

/// Extraction options attached to a request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtractOptions {
    #[serde(default)]
    pub mode: PolicyMode,
    #[serde(default)]
    pub recursive: bool,
    #[serde(default)]
    pub include_raw_text: bool,
    #[serde(default)]
    pub ocr: bool,
    #[serde(default)]
    pub chunking: Option<ChunkOptions>,
    #[serde(default)]
    pub limits: Option<LimitsOverride>,
    #[serde(default)]
    pub include_operational: bool,
}

impl Default for ExtractOptions {
    fn default() -> Self {
        Self {
            mode: PolicyMode::BestEffort,
            recursive: false,
            include_raw_text: false,
            ocr: false,
            chunking: None,
            limits: None,
            include_operational: false,
        }
    }
}

/// Caller input reference passed to SDK or internal extraction APIs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum InputRef {
    Path {
        path: PathBuf,
        filename_hint: Option<String>,
        media_type_hint: Option<String>,
    },
    Bytes {
        bytes: Vec<u8>,
        filename_hint: Option<String>,
        media_type_hint: Option<String>,
    },
}

/// Top-level extraction request contract.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtractRequest {
    pub input: InputRef,
    #[serde(default)]
    pub options: ExtractOptions,
}

/// Confidence assigned to a media type detection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    Low,
    Medium,
    High,
}

/// Concrete evidence signals observed during format detection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Signal {
    MagicBytes { description: String },
    ContainerProbe { marker: String },
    BomEncoding { encoding: String },
    TextHeuristic { detail: String },
    ExtensionHint { extension: String },
    MimeHint { media_type: String },
}

/// Detection result for a single input stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Detection {
    pub mime: String,
    pub confidence: Confidence,
    pub evidence: Vec<Signal>,
    pub alternatives: Vec<String>,
}

/// Structured table cell payload; formulas are never evaluated.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableCellData {
    pub row: u64,
    pub col: u64,
    pub row_span: u64,
    pub col_span: u64,
    pub raw_display: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub typed_value: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub formula: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cached_value: Option<String>,
}

/// Semantic kind of an extracted block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockKind {
    Document,
    Heading { level: u8 },
    Paragraph,
    ListItem,
    Code,
    Table,
    Row,
    Cell,
    ImageReference,
    Separator,
    Quote,
}

/// Trust/precision level for a source locator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceQuality {
    Exact,
    Derived,
    Approximate,
    Unavailable,
}

/// Physical or structural location inside an input or container part.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Locator {
    ByteRange {
        projection: String,
        start: usize,
        end: usize,
    },
    PdfPage {
        page: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bbox: Option<[f64; 4]>,
    },
    XmlPart {
        part: String,
        element_path: String,
    },
    SpreadsheetCellRange {
        sheet: String,
        start_row: u64,
        start_col: u64,
        end_row: u64,
        end_col: u64,
    },
    SlideIndex {
        slide: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shape_id: Option<String>,
    },
    MailPart {
        part_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        header_or_section: Option<String>,
    },
    Unknown {
        reason: String,
    },
}

/// Provenance span linking an extracted block back to source containers and locators.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SourceSpan {
    pub container_path: Vec<String>,
    pub locator: Locator,
    pub quality: EvidenceQuality,
}

/// A single unit of extracted document content in the acyclic document graph.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Block {
    pub id: String,
    pub kind: BlockKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<TableCellData>,
    pub children: Vec<String>,
    pub source: Vec<SourceSpan>,
}

/// Preserved metadata entry with namespace, key, normalized value, and optional raw/unit fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetadataEntry {
    pub namespace: String,
    pub key: String,
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw: Option<String>,
}

/// Canonical extracted document node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Document {
    pub id: String,
    pub sha256: String,
    pub media_type: String,
    pub metadata: Vec<MetadataEntry>,
    pub blocks: Vec<Block>,
}

/// Extraction outcome for an embedded child record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EmbeddedState {
    Extracted,
    Partial,
    Unsupported,
    Failed,
    Skipped,
}

/// Child document or container entry inside a parent document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Embedded {
    pub id: String,
    pub parent_id: String,
    pub sanitized_name: String,
    pub original_name_bytes_b64: String,
    pub sha256: Option<String>,
    pub media_type: Option<String>,
    pub state: EmbeddedState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub document: Option<Document>,
}

/// Diagnostic severity level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Info,
    Warning,
    Error,
}

/// Structured diagnostic emitted during detection, parsing, or normalization.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub code: String,
    pub severity: Severity,
    pub stage: String,
    pub message: String,
    pub locator: Option<Locator>,
    pub retriable: bool,
}

/// Explicit completeness status of an extraction result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Completeness {
    Complete,
    Partial { reasons: Vec<String> },
    Unsupported { reason: String },
    Failed { reason: String },
}

/// Non-canonical operational telemetry kept strictly separate from document content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OperationalEnvelope {
    pub job_id: String,
    pub elapsed_ms: u64,
    pub peak_memory_bytes: Option<u64>,
    pub bytes_read: u64,
    pub decompressed_bytes: u64,
    pub exit_reason: String,
    pub isolation_level: String,
    pub parser_version: String,
    pub policy_hash: String,
}

/// Canonical top-level extraction output envelope (version 1.0).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Extraction {
    pub schema_version: String,
    pub document: Document,
    pub embedded: Vec<Embedded>,
    pub diagnostics: Vec<Diagnostic>,
    pub completeness: Completeness,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operational: Option<OperationalEnvelope>,
}

impl Extraction {
    /// Validate canonical schema invariants (version, digests, acyclic graph, finite locators).
    pub fn validate(&self) -> Result<(), ModelValidationError> {
        validate_extraction(self)
    }
}

/// Deterministic ID allocator within a single extraction result (no randomness).
#[derive(Debug, Clone, Default)]
pub struct IdGenerator {
    doc_seq: u64,
    block_seq: u64,
    embedded_seq: u64,
}

impl IdGenerator {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn next_doc(&mut self) -> String {
        let id = format!("d{}", self.doc_seq);
        self.doc_seq += 1;
        id
    }

    pub fn next_block(&mut self) -> String {
        let id = format!("b{}", self.block_seq);
        self.block_seq += 1;
        id
    }

    pub fn next_embedded(&mut self) -> String {
        let id = format!("e{}", self.embedded_seq);
        self.embedded_seq += 1;
        id
    }
}

/// Sanitize untrusted filename bytes into a safe leaf display name while preserving exact original bytes in base64.
pub fn sanitize_display_name(raw: &[u8]) -> (String, String) {
    let b64 = base64::engine::general_purpose::STANDARD.encode(raw);
    let lossy = String::from_utf8_lossy(raw);
    let leaf = lossy
        .rsplit(['/', '\\'])
        .find(|seg| !seg.is_empty() && *seg != "." && *seg != "..")
        .unwrap_or("unnamed");

    let mut clean = String::with_capacity(leaf.len().min(128));
    for ch in leaf.chars() {
        if clean.len() >= 120 {
            break;
        }
        if ch.is_control() || ch == '/' || ch == '\\' || ch == '\0' {
            clean.push('_');
        } else {
            clean.push(ch);
        }
    }
    while clean.contains("..") {
        clean = clean.replace("..", "_");
    }
    let trimmed = clean.trim_matches(|c: char| c == '.' || c.is_whitespace());
    let final_name = if trimmed.is_empty() {
        "unnamed".to_string()
    } else {
        trimmed.to_string()
    };
    (final_name, b64)
}

/// Enforcement state for an individual security/resource control on the current platform.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControlStatus {
    Enforced,
    Cooperative,
    Unavailable,
}

/// Public description of a compiled format adapter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormatDescriptor {
    pub id: String,
    pub media_types: Vec<String>,
    pub extensions: Vec<String>,
    pub contract_summary: String,
    pub limits_summary: String,
    pub tier: String,
}
