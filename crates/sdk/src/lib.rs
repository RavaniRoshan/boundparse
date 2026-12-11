//! Public local and isolated extraction SDK for BoundParse.
#![forbid(unsafe_code)]

use boundparse_detector::{DetectOutcome, Detector};
use boundparse_model::{
    Completeness, Detection, ExtractOptions, Extraction, FormatDescriptor, IdGenerator, InputRef,
    OperationalEnvelope,
};
use boundparse_parsers::AdapterRegistry;
use boundparse_policy::{BoundParseConfig, Budget, IsolationProfile, PolicySnapshot};
use boundparse_source::{SourceError, SpooledInput, Spooler};
use std::io::Cursor;
use std::sync::{Arc, atomic::AtomicBool};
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
    #[error("worker execution error: {0}")]
    Worker(String),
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
        }
    }
}

/// Builder for BoundParse Engine.
pub struct EngineBuilder {
    config: BoundParseConfig,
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

    pub fn build(self) -> Result<Engine, ExtractionError> {
        self.config.validate()?;
        Ok(Engine {
            config: self.config,
            registry: AdapterRegistry::new(),
        })
    }
}

/// Primary BoundParse engine entry point.
pub struct Engine {
    config: BoundParseConfig,
    registry: AdapterRegistry,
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

    /// Synchronous extraction.
    ///
    /// Note: in M2, only `InProcessTrusted` execution is wired; M3 routes `Standard`/`Hardened`
    /// through the isolated worker supervisor by default.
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
            Budget::for_ocr(limits.clone(), cancel)
        } else {
            Budget::new(limits.clone(), cancel)
        };
        let mut ids = IdGenerator::new();
        let mut ext = self
            .registry
            .extract(&mut spooled, &detect, options, &budget, &mut ids)?;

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
