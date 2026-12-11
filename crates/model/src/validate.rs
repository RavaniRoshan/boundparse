use std::collections::{HashMap, HashSet};
use thiserror::Error;

use crate::{Completeness, Document, Embedded, Extraction, Locator, SCHEMA_VERSION_V1};

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ModelValidationError {
    #[error("unsupported schema_version '{0}'; expected '{SCHEMA_VERSION_V1}'")]
    InvalidSchemaVersion(String),
    #[error("invalid sha256 digest '{0}': expected 64 lowercase hex characters")]
    InvalidSha256(String),
    #[error("document id must not be empty")]
    EmptyDocumentId,
    #[error("document media_type must not be empty")]
    EmptyMediaType,
    #[error("block id must not be empty")]
    EmptyBlockId,
    #[error("duplicate block id '{0}'")]
    DuplicateBlockId(String),
    #[error("block '{parent}' references unknown child '{child}'")]
    UnknownChildBlock { parent: String, child: String },
    #[error("cycle detected in document block graph involving '{0}'")]
    CycleDetected(String),
    #[error("invalid source locator in block '{block_id}': {reason}")]
    InvalidLocator { block_id: String, reason: String },
    #[error("partial completeness must list at least one reason")]
    EmptyPartialReasons,
    #[error("duplicate embedded id '{0}'")]
    DuplicateEmbeddedId(String),
}

pub fn validate_extraction(ext: &Extraction) -> Result<(), ModelValidationError> {
    if ext.schema_version != SCHEMA_VERSION_V1 {
        return Err(ModelValidationError::InvalidSchemaVersion(
            ext.schema_version.clone(),
        ));
    }
    validate_document(&ext.document)?;

    if let Completeness::Partial { reasons } = &ext.completeness
        && reasons.is_empty()
    {
        return Err(ModelValidationError::EmptyPartialReasons);
    }

    let mut embedded_ids = HashSet::new();
    for emb in &ext.embedded {
        if !embedded_ids.insert(emb.id.as_str()) {
            return Err(ModelValidationError::DuplicateEmbeddedId(emb.id.clone()));
        }
        if let Some(sha) = &emb.sha256
            && !is_valid_sha256(sha)
        {
            return Err(ModelValidationError::InvalidSha256(sha.clone()));
        }
        if let Some(doc) = &emb.document {
            validate_document(doc)?;
        }
    }
    Ok(())
}

pub fn validate_document(doc: &Document) -> Result<(), ModelValidationError> {
    if doc.id.trim().is_empty() {
        return Err(ModelValidationError::EmptyDocumentId);
    }
    if !is_valid_sha256(&doc.sha256) {
        return Err(ModelValidationError::InvalidSha256(doc.sha256.clone()));
    }
    if doc.media_type.trim().is_empty() {
        return Err(ModelValidationError::EmptyMediaType);
    }

    let mut id_to_idx = HashMap::with_capacity(doc.blocks.len());
    for (idx, block) in doc.blocks.iter().enumerate() {
        if block.id.trim().is_empty() {
            return Err(ModelValidationError::EmptyBlockId);
        }
        if id_to_idx.insert(block.id.as_str(), idx).is_some() {
            return Err(ModelValidationError::DuplicateBlockId(block.id.clone()));
        }
        for span in &block.source {
            validate_locator(&block.id, &span.locator)?;
        }
    }

    for block in &doc.blocks {
        for child in &block.children {
            if !id_to_idx.contains_key(child.as_str()) {
                return Err(ModelValidationError::UnknownChildBlock {
                    parent: block.id.clone(),
                    child: child.clone(),
                });
            }
        }
    }

    // 3-color iterative/recursive cycle detection across block graph.
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Color {
        White,
        Gray,
        Black,
    }
    let mut colors = vec![Color::White; doc.blocks.len()];
    for start in 0..doc.blocks.len() {
        if colors[start] != Color::White {
            continue;
        }
        let mut stack: Vec<(usize, usize)> = vec![(start, 0)];
        colors[start] = Color::Gray;
        while let Some((node, child_pos)) = stack.last_mut() {
            let children = &doc.blocks[*node].children;
            if *child_pos < children.len() {
                let next_id = &children[*child_pos];
                *child_pos += 1;
                let next_idx = id_to_idx[next_id.as_str()];
                match colors[next_idx] {
                    Color::Gray => {
                        return Err(ModelValidationError::CycleDetected(next_id.clone()));
                    }
                    Color::White => {
                        colors[next_idx] = Color::Gray;
                        stack.push((next_idx, 0));
                    }
                    Color::Black => {}
                }
            } else {
                colors[*node] = Color::Black;
                stack.pop();
            }
        }
    }

    Ok(())
}

fn validate_locator(block_id: &str, locator: &Locator) -> Result<(), ModelValidationError> {
    match locator {
        Locator::ByteRange { start, end, .. } if start > end => {
            Err(ModelValidationError::InvalidLocator {
                block_id: block_id.to_string(),
                reason: format!("byte range start ({start}) > end ({end})"),
            })
        }
        Locator::PdfPage { page, bbox } => {
            if *page == 0 {
                return Err(ModelValidationError::InvalidLocator {
                    block_id: block_id.to_string(),
                    reason: "pdf page must be >= 1".to_string(),
                });
            }
            if let Some(coords) = bbox
                && coords.iter().any(|v| !v.is_finite())
            {
                return Err(ModelValidationError::InvalidLocator {
                    block_id: block_id.to_string(),
                    reason: "non-finite bounding box coordinate".to_string(),
                });
            }
            Ok(())
        }
        Locator::SlideIndex { slide, .. } if *slide == 0 => {
            Err(ModelValidationError::InvalidLocator {
                block_id: block_id.to_string(),
                reason: "slide index must be >= 1".to_string(),
            })
        }
        _ => Ok(()),
    }
}

pub fn is_valid_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

#[allow(dead_code)]
fn _embedded_ref(_: &Embedded) {}
