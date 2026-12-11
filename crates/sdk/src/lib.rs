//! Public local and isolated extraction SDK for BoundParse.
#![forbid(unsafe_code)]

pub mod batch;
pub mod cache;
pub mod compare;
pub mod ocr;

pub use batch::{BatchConfig, BatchItemOutcome, BatchSummary, discover_batch_files, glob_matches};
pub use cache::{CacheError, CachePruneStats, CacheStats, ExtractionCache};
pub use compare::{ComparisonItem, ComparisonReport, compute_token_f1, run_corpus_comparison};

use boundparse_detector::{DetectOutcome, Detector};
use boundparse_model::{
    Completeness, Detection, ExtractOptions, Extraction, FormatDescriptor, IdGenerator, InputRef,
    OperationalEnvelope, SCHEMA_VERSION_V1,
};
use boundparse_parsers::AdapterRegistry;
use boundparse_policy::{BoundParseConfig, Budget, BudgetError, IsolationProfile, PolicySnapshot};
use boundparse_source::{SourceError, SpooledInput, Spooler};
use boundparse_supervisor::{Supervisor, SupervisorConfig, SupervisorError};
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock, atomic::AtomicBool};
use std::time::Instant;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ExtractionError {
    #[error("input error: {0}")]
    Input(#[from] SourceError),
    #[error("budget or timeout error: {0}")]
    Budget(#[from] boundparse_policy::BudgetError),
    #[error("detection error: {0}")]
    Detect(String),
    #[error("unsupported media type: {0}")]
    Unsupported(String),
    #[error("security policy rejected input: {0}")]
    SecurityPolicy(String),
    #[error("parse error: {0}")]
    Parse(String),
    #[error("policy configuration error: {0}")]
    Policy(#[from] boundparse_policy::PolicyError),
    #[error("isolation unavailable for requested hardened profile")]
    IsolationUnavailable,
    #[error("worker queue is full")]
    QueueFull,
    #[error("worker execution error: {0}")]
    Worker(String),
    #[error("cache error: {0}")]
    Cache(#[from] CacheError),
    #[error("model invariant error: {0}")]
    Model(#[from] boundparse_model::ModelValidationError),
}

impl From<boundparse_detector::DetectError> for ExtractionError {
    fn from(e: boundparse_detector::DetectError) -> Self {
        Self::Detect(e.to_string())
    }
}

impl From<boundparse_parsers::AdapterError> for ExtractionError {
    fn from(e: boundparse_parsers::AdapterError) -> Self {
        match e {
            boundparse_parsers::AdapterError::Budget(b) => Self::Budget(b),
            boundparse_parsers::AdapterError::Source(s) => Self::Input(s),
            boundparse_parsers::AdapterError::SecurityPolicy { message, .. } => {
                Self::SecurityPolicy(message)
            }
            boundparse_parsers::AdapterError::Parse(m) => Self::Parse(m),
            boundparse_parsers::AdapterError::Unsupported(u) => Self::Unsupported(u),
            boundparse_parsers::AdapterError::UnsupportedWithDiagnostics { reason, .. } => {
                Self::Unsupported(reason)
            }
        }
    }
}

impl From<SupervisorError> for ExtractionError {
    fn from(e: SupervisorError) -> Self {
        match e {
            SupervisorError::IsolationUnavailable(_) => Self::IsolationUnavailable,
            SupervisorError::Timeout { limit_ms } => Self::Budget(BudgetError::Timeout {
                elapsed_ms: limit_ms,
                limit_ms,
            }),
            SupervisorError::Cancelled => Self::Budget(BudgetError::Cancelled),
            SupervisorError::QueueFull => Self::QueueFull,
            SupervisorError::WorkerCrashed(m) => Self::Worker(m),
            SupervisorError::Protocol(p) => Self::Worker(p.to_string()),
            SupervisorError::Source(s) => Self::Input(s),
            SupervisorError::Model(m) => Self::Model(m),
            SupervisorError::Io(i) => Self::Worker(i.to_string()),
        }
    }
}

/// Builder for BoundParse Engine.
pub struct EngineBuilder {
    config: BoundParseConfig,
    worker_binary: Option<PathBuf>,
    scratch_root: Option<PathBuf>,
}

impl Default for EngineBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl EngineBuilder {
    pub fn new() -> Self {
        Self {
            config: BoundParseConfig::default(),
            worker_binary: None,
            scratch_root: None,
        }
    }

    pub fn policy(mut self, config: BoundParseConfig) -> Self {
        self.config = config;
        self
    }

    pub fn isolation(mut self, profile: IsolationProfile) -> Self {
        self.config.isolation = profile;
        self
    }

    pub fn worker_binary(mut self, path: PathBuf) -> Self {
        self.worker_binary = Some(path);
        self
    }

    pub fn scratch_root(mut self, path: PathBuf) -> Self {
        self.scratch_root = Some(path);
        self
    }

    pub fn build(self) -> Result<Engine, ExtractionError> {
        self.config.validate()?;
        let sup_cfg = SupervisorConfig {
            worker_binary: self.worker_binary,
            scratch_root: self.scratch_root,
            max_queue_depth: self.config.limits.max_queue_depth,
            max_active_workers: self.config.limits.max_active_workers,
        };
        let cache = if self.config.cache.enabled {
            Some(Arc::new(ExtractionCache::open(&self.config.cache)?))
        } else {
            None
        };
        Ok(Engine {
            config: self.config,
            registry: AdapterRegistry::new(),
            sup_cfg,
            supervisor: OnceLock::new(),
            cache,
        })
    }
}

/// Primary BoundParse engine entry point.
pub struct Engine {
    pub(crate) config: BoundParseConfig,
    registry: AdapterRegistry,
    sup_cfg: SupervisorConfig,
    supervisor: OnceLock<Result<Supervisor, String>>,
    cache: Option<Arc<ExtractionCache>>,
}

impl Engine {
    pub fn builder() -> EngineBuilder {
        EngineBuilder::new()
    }

    pub fn supported_formats(&self) -> Vec<FormatDescriptor> {
        self.registry.descriptors()
    }

    pub fn registry_digest(&self) -> String {
        self.registry.registry_digest()
    }

    pub fn detect(
        &self,
        input: InputRef,
    ) -> Result<(Detection, Vec<boundparse_model::Diagnostic>), ExtractionError> {
        let cancel = AtomicBool::new(false);
        let mut spooled = spool_input(&input, &self.config.limits, &cancel)?;
        let out: DetectOutcome = Detector::detect(&mut spooled, &self.config.limits)?;
        Ok((out.detection, out.diagnostics))
    }

    fn supervisor(&self) -> Result<&Supervisor, ExtractionError> {
        let res = self
            .supervisor
            .get_or_init(|| Supervisor::new(self.sup_cfg.clone()).map_err(|e| e.to_string()));
        match res {
            Ok(s) => Ok(s),
            Err(msg) => Err(ExtractionError::Worker(msg.clone())),
        }
    }

    /// Primary extraction entry point honoring configured isolation profile (isolated worker by default).
    pub fn extract(
        &self,
        input: InputRef,
        options: &ExtractOptions,
    ) -> Result<Extraction, ExtractionError> {
        self.extract_with_cancel(input, options, &AtomicBool::new(false))
    }

    /// Return host isolation profile configured on this Engine.
    pub fn isolation_profile(&self) -> IsolationProfile {
        self.config.isolation
    }

    /// Primary extraction entry point with caller cancellation signal.
    pub fn extract_with_cancel(
        &self,
        input: InputRef,
        options: &ExtractOptions,
        cancel: &AtomicBool,
    ) -> Result<Extraction, ExtractionError> {
        if self.config.isolation == IsolationProfile::InProcessTrusted {
            return self.extract_local_trusted(input, options);
        }
        let limits = match &options.limits {
            Some(ov) => self.config.limits.apply_override(ov)?,
            None => self.config.limits.clone(),
        };
        let spooled = spool_input(&input, &limits, cancel)?;
        let policy_hash =
            PolicySnapshot::new(options.mode, self.config.isolation, limits.clone()).policy_hash;

        if let Some(cache) = &self.cache {
            let key = ExtractionCache::compute_key(
                spooled.sha256(),
                options,
                &self.registry.registry_digest(),
                &policy_hash,
                SCHEMA_VERSION_V1,
                None,
            );
            let now = cache::current_epoch_secs();
            if let Ok(Some(hit)) = cache.get(&key, now) {
                return Ok(hit);
            }
            let sup = self.supervisor()?;
            let mut ext = sup.extract(&spooled, options, &limits, self.config.isolation, cancel)?;
            if options.ocr {
                ocr::apply_optional_ocr(&spooled, &mut ext, options, &limits, cancel);
            }
            let _ = cache.put(&key, &ext, now);
            return Ok(ext);
        }

        let sup = self.supervisor()?;
        let mut ext = sup.extract(&spooled, options, &limits, self.config.isolation, cancel)?;
        if options.ocr {
            ocr::apply_optional_ocr(&spooled, &mut ext, options, &limits, cancel);
        }
        Ok(ext)
    }

    /// Bounded batch extraction streaming deterministic items cleanly without unbounded RSS growth.
    pub fn run_batch<F>(
        &self,
        dir: &std::path::Path,
        batch: &BatchConfig,
        options: &ExtractOptions,
        cancel: &AtomicBool,
        on_item: F,
    ) -> Result<BatchSummary, ExtractionError>
    where
        F: FnMut(BatchItemOutcome) -> Result<(), ExtractionError>,
    {
        batch::run_batch_stream(self, dir, batch, options, cancel, on_item)
    }

    /// Synchronous in-process extraction for trusted local execution only.
    pub fn extract_local_trusted(
        &self,
        input: InputRef,
        options: &ExtractOptions,
    ) -> Result<Extraction, ExtractionError> {
        let start = Instant::now();
        let cancel = Arc::new(AtomicBool::new(false));
        let limits = match &options.limits {
            Some(ov) => self.config.limits.apply_override(ov)?,
            None => self.config.limits.clone(),
        };
        let mut spooled = spool_input(&input, &limits, &cancel)?;
        let detect = Detector::detect(&mut spooled, &limits)?;
        let budget = if options.ocr {
            Budget::for_ocr(limits.clone(), Arc::clone(&cancel))
        } else {
            Budget::new(limits.clone(), Arc::clone(&cancel))
        };
        let mut ids = IdGenerator::new();
        let mut ext = self
            .registry
            .extract(&mut spooled, &detect, options, &budget, &mut ids)?;
        if options.ocr {
            ocr::apply_optional_ocr(&spooled, &mut ext, options, &limits, &cancel);
        }

        if options.include_operational {
            let snap = budget.snapshot();
            let policy =
                PolicySnapshot::new(options.mode, IsolationProfile::InProcessTrusted, limits);
            let exit_reason = match &ext.completeness {
                Completeness::Complete => "complete".to_string(),
                Completeness::Partial { .. } => "partial".to_string(),
                Completeness::Unsupported { .. } => "unsupported".to_string(),
                Completeness::Failed { .. } => "failed".to_string(),
            };
            ext.operational = Some(OperationalEnvelope {
                job_id: format!("local-{}", &spooled.sha256()[..12]),
                elapsed_ms: start.elapsed().as_millis() as u64,
                peak_memory_bytes: None,
                bytes_read: spooled.size_bytes(),
                decompressed_bytes: snap.decompressed_bytes,
                exit_reason,
                isolation_level: "in_process_trusted".to_string(),
                parser_version: env!("CARGO_PKG_VERSION").to_string(),
                policy_hash: policy.policy_hash,
            });
        }
        ext.validate()?;
        Ok(ext)
    }
}

fn spool_input(
    input: &InputRef,
    limits: &boundparse_policy::Limits,
    cancel: &AtomicBool,
) -> Result<SpooledInput, SourceError> {
    match input {
        InputRef::Path {
            path,
            filename_hint,
            media_type_hint,
        } => Spooler::spool_path(
            path,
            filename_hint.as_deref(),
            media_type_hint.as_deref(),
            limits,
            cancel,
            None,
        ),
        InputRef::Bytes {
            bytes,
            filename_hint,
            media_type_hint,
        } => Spooler::spool_reader(
            Cursor::new(bytes.as_slice()),
            filename_hint.as_deref(),
            media_type_hint.as_deref(),
            limits,
            cancel,
            None,
        ),
    }
}
