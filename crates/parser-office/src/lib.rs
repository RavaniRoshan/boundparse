//! OOXML package relationship traversal and DOCX/XLSX/PPTX adapters.
#![forbid(unsafe_code)]

pub mod docx;
pub mod ooxml;
pub mod pptx;
pub mod xlsx;

pub use docx::parse_docx;
pub use pptx::parse_pptx;
pub use xlsx::parse_xlsx;

use boundparse_model::{Block, Diagnostic, MetadataEntry};
use boundparse_policy::BudgetError;
use boundparse_source::SourceError;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum OfficeError {
    #[error("budget or cancellation limit triggered: {0}")]
    Budget(#[from] BudgetError),
    #[error("source input error: {0}")]
    Source(#[from] SourceError),
    #[error("security policy rejected OOXML input ({code}): {message}")]
    SecurityPolicy {
        code: String,
        message: String,
        diagnostics: Vec<Diagnostic>,
    },
    #[error("OOXML parse error: {0}")]
    Parse(String),
}

#[derive(Debug, Clone)]
pub struct OfficeOutput {
    pub metadata: Vec<MetadataEntry>,
    pub blocks: Vec<Block>,
    pub diagnostics: Vec<Diagnostic>,
    pub partial_reasons: Vec<String>,
}
