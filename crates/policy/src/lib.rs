//! Checked resource budgets, policy snapshots, TOML config, and platform capability checks.
#![forbid(unsafe_code)]

pub mod budget;
pub mod config;

use boundparse_model::{LimitsOverride, PolicyMode};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

pub use budget::{Budget, BudgetError, BudgetKind, BudgetSnapshot, EmbeddedGuard};
pub use config::{BoundParseConfig, CacheConfig, CapabilityMatrix, IsolationProfile, ServerConfig};

/// Canonical resource and structural limits with Section 7 defaults.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    pub max_input_bytes: u64,
    pub max_decompressed_bytes: u64,
    pub max_expansion_ratio: u32,
    pub min_expansion_sample_bytes: u64,
    pub max_embedded_depth: u32,
    pub max_embedded_children: u32,
    pub max_output_bytes: u64,
    pub max_blocks: u64,
    pub max_structured_depth: u32,
    pub max_structured_nodes: u64,
    pub max_archive_entries: u64,
    pub max_pdf_pages: u32,
    pub max_pdf_objects: u64,
    pub max_image_pixels: u64,
    pub max_spreadsheet_cells: u64,
    pub wall_time_ms: u64,
    pub ocr_wall_time_ms: u64,
    pub worker_memory_bytes: u64,
    pub worker_scratch_bytes: u64,
    pub max_queue_depth: usize,
    pub max_active_workers: usize,
    pub max_ipc_frame_bytes: usize,
    pub max_ipc_stream_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        let cpus = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(2);
        Self {
            max_input_bytes: 64 * 1024 * 1024,
            max_decompressed_bytes: 256 * 1024 * 1024,
            max_expansion_ratio: 100,
            min_expansion_sample_bytes: 1024 * 1024,
            max_embedded_depth: 5,
            max_embedded_children: 256,
            max_output_bytes: 16 * 1024 * 1024,
            max_blocks: 100_000,
            max_structured_depth: 128,
            max_structured_nodes: 1_000_000,
            max_archive_entries: 10_000,
            max_pdf_pages: 500,
            max_pdf_objects: 250_000,
            max_image_pixels: 40_000_000,
            max_spreadsheet_cells: 1_000_000,
            wall_time_ms: 30_000,
            ocr_wall_time_ms: 120_000,
            worker_memory_bytes: 512 * 1024 * 1024,
            worker_scratch_bytes: 128 * 1024 * 1024,
            max_queue_depth: 64,
            max_active_workers: cpus.clamp(1, 4),
            max_ipc_frame_bytes: 1024 * 1024,
            max_ipc_stream_bytes: 20 * 1024 * 1024,
        }
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum PolicyError {
    #[error("requested limit '{field}' ({requested}) exceeds operator ceiling ({ceiling})")]
    OverrideExceedsCeiling {
        field: &'static str,
        requested: u64,
        ceiling: u64,
    },
    #[error("invalid policy configuration: {0}")]
    InvalidConfig(String),
}

impl Limits {
    /// Apply caller downward limit overrides; refuses any attempt to raise a limit above operator ceiling.
    pub fn apply_override(&self, ov: &LimitsOverride) -> Result<Self, PolicyError> {
        let mut next = self.clone();
        if let Some(v) = ov.max_input_bytes {
            check_ceiling("max_input_bytes", v, self.max_input_bytes)?;
            next.max_input_bytes = v;
        }
        if let Some(v) = ov.max_decompressed_bytes {
            check_ceiling("max_decompressed_bytes", v, self.max_decompressed_bytes)?;
            next.max_decompressed_bytes = v;
        }
        if let Some(v) = ov.max_output_bytes {
            check_ceiling("max_output_bytes", v, self.max_output_bytes)?;
            next.max_output_bytes = v;
        }
        if let Some(v) = ov.max_blocks {
            check_ceiling("max_blocks", v, self.max_blocks)?;
            next.max_blocks = v;
        }
        if let Some(v) = ov.max_embedded_depth {
            check_ceiling(
                "max_embedded_depth",
                u64::from(v),
                u64::from(self.max_embedded_depth),
            )?;
            next.max_embedded_depth = v;
        }
        if let Some(v) = ov.max_embedded_children {
            check_ceiling(
                "max_embedded_children",
                u64::from(v),
                u64::from(self.max_embedded_children),
            )?;
            next.max_embedded_children = v;
        }
        if let Some(v) = ov.max_archive_entries {
            check_ceiling("max_archive_entries", v, self.max_archive_entries)?;
            next.max_archive_entries = v;
        }
        if let Some(v) = ov.max_pdf_pages {
            check_ceiling("max_pdf_pages", u64::from(v), u64::from(self.max_pdf_pages))?;
            next.max_pdf_pages = v;
        }
        if let Some(v) = ov.max_spreadsheet_cells {
            check_ceiling("max_spreadsheet_cells", v, self.max_spreadsheet_cells)?;
            next.max_spreadsheet_cells = v;
        }
        if let Some(v) = ov.wall_time_ms {
            check_ceiling("wall_time_ms", v, self.wall_time_ms)?;
            next.wall_time_ms = v;
        }
        Ok(next)
    }
}

fn check_ceiling(field: &'static str, requested: u64, ceiling: u64) -> Result<(), PolicyError> {
    if requested == 0 {
        return Err(PolicyError::InvalidConfig(format!(
            "limit '{field}' must be > 0"
        )));
    }
    if requested > ceiling {
        return Err(PolicyError::OverrideExceedsCeiling {
            field,
            requested,
            ceiling,
        });
    }
    Ok(())
}

/// Immutable policy snapshot hashed deterministically for auditing and cache keys.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicySnapshot {
    pub mode: PolicyMode,
    pub isolation: IsolationProfile,
    pub limits: Limits,
    pub policy_hash: String,
}

impl PolicySnapshot {
    pub fn new(mode: PolicyMode, isolation: IsolationProfile, limits: Limits) -> Self {
        #[derive(Serialize)]
        struct Canonical<'a> {
            mode: PolicyMode,
            isolation: IsolationProfile,
            limits: &'a Limits,
        }
        let encoded = serde_json::to_vec(&Canonical {
            mode,
            isolation,
            limits: &limits,
        })
        .unwrap_or_default();
        let digest = Sha256::digest(&encoded);
        let policy_hash = hex::encode(digest);
        Self {
            mode,
            isolation,
            limits,
            policy_hash,
        }
    }
}
