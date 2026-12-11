use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::time::{Duration, Instant};
use thiserror::Error;

use crate::Limits;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BudgetKind {
    InputBytes,
    DecompressedBytes,
    OutputBytes,
    Blocks,
    StructuredNodes,
    ArchiveEntries,
    PdfPages,
    PdfObjects,
    ImagePixels,
    SpreadsheetCells,
    EmbeddedDepth,
    EmbeddedChildren,
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum BudgetError {
    #[error("job cancelled")]
    Cancelled,
    #[error("deadline exceeded ({elapsed_ms} ms > {limit_ms} ms)")]
    Timeout { elapsed_ms: u64, limit_ms: u64 },
    #[error("resource limit exceeded for {kind:?}: attempted {attempted}, limit {limit}")]
    LimitExceeded {
        kind: BudgetKind,
        attempted: u64,
        limit: u64,
    },
    #[error(
        "expansion ratio exceeded: {decompressed} bytes from {input} input bytes (max {max_ratio}:1)"
    )]
    ExpansionRatioExceeded {
        input: u64,
        decompressed: u64,
        max_ratio: u32,
    },
    #[error("checked arithmetic overflow accounting {0:?}")]
    Overflow(BudgetKind),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BudgetSnapshot {
    pub input_bytes: u64,
    pub decompressed_bytes: u64,
    pub output_bytes: u64,
    pub blocks: u64,
    pub structured_nodes: u64,
    pub archive_entries: u64,
    pub pdf_pages: u64,
    pub pdf_objects: u64,
    pub image_pixels: u64,
    pub spreadsheet_cells: u64,
    pub embedded_children: u64,
}

#[derive(Debug)]
struct Counters {
    input_bytes: AtomicU64,
    decompressed_bytes: AtomicU64,
    output_bytes: AtomicU64,
    blocks: AtomicU64,
    structured_nodes: AtomicU64,
    archive_entries: AtomicU64,
    pdf_pages: AtomicU64,
    pdf_objects: AtomicU64,
    image_pixels: AtomicU64,
    spreadsheet_cells: AtomicU64,
    embedded_children: AtomicU64,
}

impl Default for Counters {
    fn default() -> Self {
        Self {
            input_bytes: AtomicU64::new(0),
            decompressed_bytes: AtomicU64::new(0),
            output_bytes: AtomicU64::new(0),
            blocks: AtomicU64::new(0),
            structured_nodes: AtomicU64::new(0),
            archive_entries: AtomicU64::new(0),
            pdf_pages: AtomicU64::new(0),
            pdf_objects: AtomicU64::new(0),
            image_pixels: AtomicU64::new(0),
            spreadsheet_cells: AtomicU64::new(0),
            embedded_children: AtomicU64::new(0),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Budget {
    limits: Limits,
    started_at: Instant,
    deadline: Duration,
    cancel: Arc<AtomicBool>,
    counters: Arc<Counters>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmbeddedGuard {
    depth: u32,
}

impl EmbeddedGuard {
    pub fn depth(&self) -> u32 {
        self.depth
    }
}

impl Budget {
    pub fn new(limits: Limits, cancel: Arc<AtomicBool>) -> Self {
        let deadline = Duration::from_millis(limits.wall_time_ms);
        Self {
            limits,
            started_at: Instant::now(),
            deadline,
            cancel,
            counters: Arc::new(Counters::default()),
        }
    }

    pub fn for_ocr(limits: Limits, cancel: Arc<AtomicBool>) -> Self {
        let deadline = Duration::from_millis(limits.ocr_wall_time_ms);
        Self {
            limits,
            started_at: Instant::now(),
            deadline,
            cancel,
            counters: Arc::new(Counters::default()),
        }
    }

    pub fn limits(&self) -> &Limits {
        &self.limits
    }

    pub fn checkpoint(&self) -> Result<(), BudgetError> {
        if self.cancel.load(Ordering::Acquire) {
            return Err(BudgetError::Cancelled);
        }
        let elapsed = self.started_at.elapsed();
        if elapsed > self.deadline {
            return Err(BudgetError::Timeout {
                elapsed_ms: elapsed.as_millis() as u64,
                limit_ms: self.deadline.as_millis() as u64,
            });
        }
        Ok(())
    }

    pub fn consume(&self, kind: BudgetKind, amount: u64) -> Result<(), BudgetError> {
        self.checkpoint()?;
        let (counter, limit) = match kind {
            BudgetKind::InputBytes => (&self.counters.input_bytes, self.limits.max_input_bytes),
            BudgetKind::DecompressedBytes => (
                &self.counters.decompressed_bytes,
                self.limits.max_decompressed_bytes,
            ),
            BudgetKind::OutputBytes => (&self.counters.output_bytes, self.limits.max_output_bytes),
            BudgetKind::Blocks => (&self.counters.blocks, self.limits.max_blocks),
            BudgetKind::StructuredNodes => (
                &self.counters.structured_nodes,
                self.limits.max_structured_nodes,
            ),
            BudgetKind::ArchiveEntries => (
                &self.counters.archive_entries,
                self.limits.max_archive_entries,
            ),
            BudgetKind::PdfPages => (
                &self.counters.pdf_pages,
                u64::from(self.limits.max_pdf_pages),
            ),
            BudgetKind::PdfObjects => (&self.counters.pdf_objects, self.limits.max_pdf_objects),
            BudgetKind::ImagePixels => (&self.counters.image_pixels, self.limits.max_image_pixels),
            BudgetKind::SpreadsheetCells => (
                &self.counters.spreadsheet_cells,
                self.limits.max_spreadsheet_cells,
            ),
            BudgetKind::EmbeddedChildren => (
                &self.counters.embedded_children,
                u64::from(self.limits.max_embedded_children),
            ),
            BudgetKind::EmbeddedDepth => {
                return Err(BudgetError::LimitExceeded {
                    kind,
                    attempted: amount,
                    limit: u64::from(self.limits.max_embedded_depth),
                });
            }
        };

        // CAS loop ensures strict monotonicity and no TOCTOU overflow or wrap-around.
        loop {
            let cur = counter.load(Ordering::Acquire);
            let next = cur.checked_add(amount).ok_or(BudgetError::Overflow(kind))?;
            if next > limit {
                return Err(BudgetError::LimitExceeded {
                    kind,
                    attempted: next,
                    limit,
                });
            }
            if kind == BudgetKind::DecompressedBytes
                && next > self.limits.min_expansion_sample_bytes
            {
                let input = self.counters.input_bytes.load(Ordering::Acquire).max(1);
                let allowed = input.saturating_mul(u64::from(self.limits.max_expansion_ratio));
                if next > allowed {
                    return Err(BudgetError::ExpansionRatioExceeded {
                        input,
                        decompressed: next,
                        max_ratio: self.limits.max_expansion_ratio,
                    });
                }
            }
            if counter
                .compare_exchange_weak(cur, next, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                return Ok(());
            }
        }
    }

    pub fn enter_embedded(&self) -> Result<EmbeddedGuard, BudgetError> {
        self.enter_embedded_at(0)
    }

    pub fn enter_embedded_at(&self, current_depth: u32) -> Result<EmbeddedGuard, BudgetError> {
        let next_depth = current_depth
            .checked_add(1)
            .ok_or(BudgetError::Overflow(BudgetKind::EmbeddedDepth))?;
        if next_depth > self.limits.max_embedded_depth {
            return Err(BudgetError::LimitExceeded {
                kind: BudgetKind::EmbeddedDepth,
                attempted: u64::from(next_depth),
                limit: u64::from(self.limits.max_embedded_depth),
            });
        }
        self.consume(BudgetKind::EmbeddedChildren, 1)?;
        Ok(EmbeddedGuard { depth: next_depth })
    }

    pub fn check_structured_depth(&self, depth: u32) -> Result<(), BudgetError> {
        self.checkpoint()?;
        if depth > self.limits.max_structured_depth {
            return Err(BudgetError::LimitExceeded {
                kind: BudgetKind::EmbeddedDepth,
                attempted: u64::from(depth),
                limit: u64::from(self.limits.max_structured_depth),
            });
        }
        Ok(())
    }

    pub fn snapshot(&self) -> BudgetSnapshot {
        BudgetSnapshot {
            input_bytes: self.counters.input_bytes.load(Ordering::Acquire),
            decompressed_bytes: self.counters.decompressed_bytes.load(Ordering::Acquire),
            output_bytes: self.counters.output_bytes.load(Ordering::Acquire),
            blocks: self.counters.blocks.load(Ordering::Acquire),
            structured_nodes: self.counters.structured_nodes.load(Ordering::Acquire),
            archive_entries: self.counters.archive_entries.load(Ordering::Acquire),
            pdf_pages: self.counters.pdf_pages.load(Ordering::Acquire),
            pdf_objects: self.counters.pdf_objects.load(Ordering::Acquire),
            image_pixels: self.counters.image_pixels.load(Ordering::Acquire),
            spreadsheet_cells: self.counters.spreadsheet_cells.load(Ordering::Acquire),
            embedded_children: self.counters.embedded_children.load(Ordering::Acquire),
        }
    }
}
