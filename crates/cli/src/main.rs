//! BoundParse CLI (`boundparse`).

use boundparse_model::{Completeness, ExtractOptions, InputRef, PolicyMode, SCHEMA_VERSION_V1};
use boundparse_normalize::{render_csv, render_html, render_markdown, render_text};
use boundparse_policy::{BoundParseConfig, CapabilityMatrix};
use boundparse_sdk::{BatchConfig, Engine, ExtractionCache, ExtractionError};
use clap::{CommandFactory, Parser, Subcommand, ValueEnum};
use clap_complete::{Shell, generate};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode as StdExitCode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum CliExit {
    Success = 0,
    UsageOrConfig = 2,
    Unsupported = 3,
    Partial = 4,
    ParseFailure = 5,
    LimitOrTimeout = 6,
    Io = 7,
    IsolationUnavailable = 8,
    Internal = 9,
    Interrupted = 130,
}

impl From<CliExit> for StdExitCode {
    fn from(code: CliExit) -> Self {
        StdExitCode::from(code as u8)
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum OutputFormat {
    Json,
    Text,
    Markdown,
    Html,
    Csv,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum BatchFormat {
    Jsonl,
    Json,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum EmbeddedOpt {
    Off,
    Recursive,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum PolicyOpt {
    Strict,
    BestEffort,
    MetadataOnly,
}

impl From<PolicyOpt> for PolicyMode {
    fn from(value: PolicyOpt) -> Self {
        match value {
            PolicyOpt::Strict => PolicyMode::Strict,
            PolicyOpt::BestEffort => PolicyMode::BestEffort,
            PolicyOpt::MetadataOnly => PolicyMode::MetadataOnly,
        }
    }
}

#[derive(Debug, Parser)]
#[command(
    name = "boundparse",
    about = "BoundParse: trustworthy document extraction with explicit provenance and resource limits",
    disable_version_flag = true
)]
struct Cli {
    /// Print build version, schema version, and adapter registry digest
    #[arg(long = "version", short = 'V', global = true)]
    show_version: bool,

    /// Path to BoundParse TOML configuration file
    #[arg(long, global = true)]
    config: Option<PathBuf>,

    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Detect media type and signals for a document
    Detect {
        /// Input path or '-' for stdin
        input: PathBuf,
        #[arg(long)]
        filename: Option<String>,
        #[arg(long, value_enum, default_value_t = OutputFormat::Json)]
        format: OutputFormat,
    },
    /// Extract structured blocks, metadata, and diagnostics from a document
    Extract {
        /// Input path or '-' for stdin
        input: PathBuf,
        #[arg(long)]
        filename: Option<String>,
        #[arg(long, value_enum, default_value_t = OutputFormat::Json)]
        format: OutputFormat,
        #[arg(long, short = 'o')]
        output: Option<PathBuf>,
        #[arg(long)]
        force: bool,
        #[arg(long, value_enum, default_value_t = EmbeddedOpt::Off)]
        embedded: EmbeddedOpt,
        #[arg(long, value_enum)]
        policy: Option<PolicyOpt>,
        #[arg(long)]
        allow_partial: bool,
        #[arg(long)]
        raw: bool,
        #[arg(long)]
        ocr: bool,
        #[arg(long)]
        trusted_in_process: bool,
    },
    /// Batch extract documents under a directory
    Batch {
        dir: PathBuf,
        #[arg(long, default_value = "**/*")]
        glob: String,
        #[arg(long)]
        jobs: Option<usize>,
        #[arg(long, value_enum, default_value_t = BatchFormat::Jsonl)]
        format: BatchFormat,
        #[arg(long)]
        unordered: bool,
        #[arg(long)]
        allow_partial: bool,
    },
    /// Extract full canonical JSON evidence envelope
    Inspect {
        input: PathBuf,
        #[arg(long, short = 'o')]
        output: Option<PathBuf>,
        #[arg(long)]
        force: bool,
        #[arg(long)]
        trusted_in_process: bool,
    },
    /// List compiled format adapters and support contracts
    Formats {
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
    },
    /// Probe host isolation and resource enforcement capabilities
    Doctor {
        #[arg(long)]
        require_hardened: bool,
        #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
    },
    /// Run BoundParse HTTP service and local inspection console
    Serve {
        #[arg(long)]
        bind: Option<String>,
        #[arg(long)]
        require_hardened: bool,
    },
    /// Run differential quality/speed report against a baseline engine
    Compare {
        #[arg(long)]
        baseline: String,
        #[arg(long)]
        corpus: PathBuf,
        #[arg(long)]
        report: PathBuf,
    },
    /// Manage optional local extraction cache
    Cache {
        #[command(subcommand)]
        action: CacheCmd,
    },
    /// Generate shell completion script
    Completions {
        #[arg(value_enum)]
        shell: Shell,
    },
}

#[derive(Debug, Subcommand)]
enum CacheCmd {
    /// Prune local cache entries down to at most max-bytes
    Prune {
        #[arg(long, default_value_t = 1_073_741_824)]
        max_bytes: u64,
    },
    /// Purge all local cache entries
    Purge,
}

fn write_stdout(data: &[u8]) -> Result<(), CliExit> {
    let mut out = io::stdout().lock();
    out.write_all(data).map_err(|_| CliExit::Io)?;
    out.flush().map_err(|_| CliExit::Io)?;
    Ok(())
}

fn write_stderr_line(msg: &str) {
    let mut err = io::stderr().lock();
    let _ = writeln!(err, "{msg}");
}

pub fn write_atomic_output(path: &Path, bytes: &[u8], force: bool) -> Result<(), CliExit> {
    if path.exists() && !force {
        write_stderr_line(&format!(
            "refusing to overwrite existing file {} without --force",
            path.display()
        ));
        return Err(CliExit::Io);
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut tmp = tempfile::NamedTempFile::new_in(parent).map_err(|_| CliExit::Io)?;
    tmp.write_all(bytes).map_err(|_| CliExit::Io)?;
    tmp.flush().map_err(|_| CliExit::Io)?;
    tmp.persist(path).map_err(|_| CliExit::Io)?;
    Ok(())
}

fn load_config(path: Option<&Path>) -> Result<BoundParseConfig, CliExit> {
    match path {
        Some(p) => {
            let text = std::fs::read_to_string(p).map_err(|e| {
                write_stderr_line(&format!("failed to read config {}: {e}", p.display()));
                CliExit::UsageOrConfig
            })?;
            BoundParseConfig::from_toml_str(&text).map_err(|e| {
                write_stderr_line(&format!("invalid config {}: {e}", p.display()));
                CliExit::UsageOrConfig
            })
        }
        None => Ok(BoundParseConfig::default()),
    }
}

fn build_input_ref(
    path: &Path,
    filename: Option<String>,
    max_bytes: u64,
) -> Result<InputRef, CliExit> {
    if path == Path::new("-") {
        let mut buf = Vec::new();
        let mut stdin = io::stdin().lock();
        let mut limited = stdin.by_ref().take(max_bytes.saturating_add(1));
        limited.read_to_end(&mut buf).map_err(|e| {
            write_stderr_line(&format!("stdin read failed: {e}"));
            CliExit::Io
        })?;
        if buf.len() as u64 > max_bytes {
            write_stderr_line("stdin input exceeds configured max_input_bytes");
            return Err(CliExit::LimitOrTimeout);
        }
        return Ok(InputRef::Bytes {
            bytes: buf,
            filename_hint: filename,
            media_type_hint: None,
        });
    }
    Ok(InputRef::Path {
        path: path.to_path_buf(),
        filename_hint: filename,
        media_type_hint: None,
    })
}

fn map_sdk_err(err: ExtractionError) -> CliExit {
    write_stderr_line(&format!("error: {err}"));
    match err {
        ExtractionError::Input(e) => match e {
            boundparse_source::SourceError::InputTooLarge { .. }
            | boundparse_source::SourceError::Budget(_) => CliExit::LimitOrTimeout,
            boundparse_source::SourceError::Cancelled => CliExit::Interrupted,
            _ => CliExit::Io,
        },
        ExtractionError::Budget(_) => CliExit::LimitOrTimeout,
        ExtractionError::Detect(_) => CliExit::Io,
        ExtractionError::Unsupported(_) => CliExit::Unsupported,
        ExtractionError::SecurityPolicy(_) | ExtractionError::Parse(_) => CliExit::ParseFailure,
        ExtractionError::Policy(_) => CliExit::UsageOrConfig,
        ExtractionError::IsolationUnavailable => CliExit::IsolationUnavailable,
        ExtractionError::QueueFull => CliExit::LimitOrTimeout,
        ExtractionError::Worker(_) | ExtractionError::Model(_) | ExtractionError::Cache(_) => {
            CliExit::Internal
        }
    }
}

fn completeness_exit(comp: &Completeness, allow_partial: bool) -> CliExit {
    match comp {
        Completeness::Complete => CliExit::Success,
        Completeness::Partial { .. } => {
            if allow_partial {
                CliExit::Success
            } else {
                CliExit::Partial
            }
        }
        Completeness::Unsupported { .. } => CliExit::Unsupported,
        Completeness::Failed { reason } => {
            if reason.contains("limit") || reason.contains("timeout") || reason.contains("depth") {
                CliExit::LimitOrTimeout
            } else {
                CliExit::ParseFailure
            }
        }
    }
}

fn run() -> Result<(), CliExit> {
    let cli = match Cli::try_parse() {
        Ok(c) => c,
        Err(e) => {
            let code = if e.use_stderr() {
                CliExit::UsageOrConfig
            } else {
                CliExit::Success
            };
            let _ = e.print();
            return Err(code);
        }
    };

    let cfg = load_config(cli.config.as_deref())?;
    let engine = Engine::builder()
        .policy(cfg.clone())
        .build()
        .map_err(map_sdk_err)?;

    if cli.show_version {
        let digest = engine.registry_digest();
        let line = format!(
            "boundparse {} schema={} registry={}\n",
            env!("CARGO_PKG_VERSION"),
            SCHEMA_VERSION_V1,
            &digest[..16]
        );
        return write_stdout(line.as_bytes());
    }

    let Some(cmd) = cli.command else {
        let mut cmd = Cli::command();
        let mut buf = Vec::new();
        let _ = cmd.write_help(&mut buf);
        let _ = write_stdout(&buf);
        return Err(CliExit::UsageOrConfig);
    };

    match cmd {
        Commands::Completions { shell } => {
            let mut cmd = Cli::command();
            let mut buf = Vec::new();
            generate(shell, &mut cmd, "boundparse", &mut buf);
            write_stdout(&buf)
        }
        Commands::Doctor {
            require_hardened,
            format,
        } => {
            let caps = CapabilityMatrix::probe_current_host();
            let supports_hardened = caps.supports_hardened();
            match format {
                OutputFormat::Json => {
                    let payload = serde_json::json!({
                        "platform": caps.platform,
                        "supports_hardened": supports_hardened,
                        "scrubbed_env": caps.scrubbed_env,
                        "watchdog_tree_kill": caps.watchdog_tree_kill,
                        "rlimit_memory_cap": caps.rlimit_memory_cap,
                        "cgroup_v2_memory_cap": caps.cgroup_v2_memory_cap,
                        "network_namespace": caps.network_namespace,
                        "filesystem_jail": caps.filesystem_jail,
                        "syscall_filter": caps.syscall_filter,
                        "cooperative_budget": caps.cooperative_budget,
                        "details": caps.details,
                    });
                    let mut bytes =
                        serde_json::to_vec_pretty(&payload).map_err(|_| CliExit::Internal)?;
                    bytes.push(b'\n');
                    write_stdout(&bytes)?;
                }
                _ => {
                    let text = format!(
                        "platform: {}\nsupports_hardened: {}\ncgroup_v2_memory_cap: {:?}\nnetwork_namespace: {:?}\nfilesystem_jail: {:?}\nsyscall_filter: {:?}\n",
                        caps.platform,
                        supports_hardened,
                        caps.cgroup_v2_memory_cap,
                        caps.network_namespace,
                        caps.filesystem_jail,
                        caps.syscall_filter,
                    );
                    write_stdout(text.as_bytes())?;
                }
            }
            if require_hardened && !supports_hardened {
                Err(CliExit::IsolationUnavailable)
            } else {
                Ok(())
            }
        }
        Commands::Formats { format } => {
            let formats = engine.supported_formats();
            match format {
                OutputFormat::Json => {
                    let payload = serde_json::json!({
                        "schema_version": SCHEMA_VERSION_V1,
                        "registry_digest": engine.registry_digest(),
                        "formats": formats,
                    });
                    let mut bytes =
                        serde_json::to_vec_pretty(&payload).map_err(|_| CliExit::Internal)?;
                    bytes.push(b'\n');
                    write_stdout(&bytes)
                }
                _ => {
                    let mut out = String::new();
                    for f in formats {
                        out.push_str(&format!(
                            "{} [{}]: {}\n",
                            f.id,
                            f.media_types.join(", "),
                            f.contract_summary
                        ));
                    }
                    write_stdout(out.as_bytes())
                }
            }
        }
        Commands::Detect {
            input,
            filename,
            format,
        } => {
            let inp = build_input_ref(&input, filename, cfg.limits.max_input_bytes)?;
            let (det, diags) = engine.detect(inp).map_err(map_sdk_err)?;
            match format {
                OutputFormat::Json => {
                    let payload = serde_json::json!({
                        "detection": det,
                        "diagnostics": diags,
                    });
                    let mut bytes =
                        serde_json::to_vec_pretty(&payload).map_err(|_| CliExit::Internal)?;
                    bytes.push(b'\n');
                    write_stdout(&bytes)
                }
                _ => write_stdout(format!("{}\n", det.mime).as_bytes()),
            }
        }
        Commands::Extract {
            input,
            filename,
            format,
            output,
            force,
            embedded,
            policy,
            allow_partial,
            raw,
            ocr,
            trusted_in_process,
        } => {
            let inp = build_input_ref(&input, filename, cfg.limits.max_input_bytes)?;
            let opts = ExtractOptions {
                mode: policy.map(Into::into).unwrap_or(cfg.mode),
                recursive: matches!(embedded, EmbeddedOpt::Recursive),
                include_raw_text: raw,
                ocr,
                include_operational: true,
                ..Default::default()
            };
            let ext = if trusted_in_process {
                engine
                    .extract_local_trusted(inp, &opts)
                    .map_err(map_sdk_err)?
            } else {
                engine.extract(inp, &opts).map_err(map_sdk_err)?
            };
            let rendered: Vec<u8> = match format {
                OutputFormat::Json => {
                    let mut b = serde_json::to_vec_pretty(&ext).map_err(|_| CliExit::Internal)?;
                    b.push(b'\n');
                    b
                }
                OutputFormat::Text => render_text(&ext).into_bytes(),
                OutputFormat::Markdown => render_markdown(&ext).into_bytes(),
                OutputFormat::Html => render_html(&ext).into_bytes(),
                OutputFormat::Csv => render_csv(&ext, raw).into_bytes(),
            };
            if let Some(out_path) = output {
                write_atomic_output(&out_path, &rendered, force)?;
            } else {
                write_stdout(&rendered)?;
            }
            let code = completeness_exit(&ext.completeness, allow_partial);
            if code == CliExit::Success {
                Ok(())
            } else {
                Err(code)
            }
        }
        Commands::Inspect {
            input,
            output,
            force,
            trusted_in_process,
        } => {
            let inp = build_input_ref(&input, None, cfg.limits.max_input_bytes)?;
            let opts = ExtractOptions {
                include_operational: true,
                recursive: true,
                ..Default::default()
            };
            let ext = if trusted_in_process {
                engine
                    .extract_local_trusted(inp, &opts)
                    .map_err(map_sdk_err)?
            } else {
                engine.extract(inp, &opts).map_err(map_sdk_err)?
            };
            let mut b = serde_json::to_vec_pretty(&ext).map_err(|_| CliExit::Internal)?;
            b.push(b'\n');
            if let Some(out_path) = output {
                write_atomic_output(&out_path, &b, force)?;
            } else {
                write_stdout(&b)?;
            }
            Ok(())
        }
        Commands::Batch {
            dir,
            glob,
            jobs,
            format,
            unordered,
            allow_partial,
        } => {
            let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let batch_cfg = BatchConfig {
                glob,
                jobs: jobs.unwrap_or(cfg.limits.max_active_workers),
                ordered: !unordered,
                allow_partial,
            };
            let opts = ExtractOptions {
                mode: cfg.mode,
                include_operational: true,
                ..Default::default()
            };
            match format {
                BatchFormat::Jsonl => {
                    let summary = engine
                        .run_batch(&dir, &batch_cfg, &opts, &cancel, |item| {
                            let mut line = serde_json::to_vec(&item)
                                .map_err(|e| ExtractionError::Worker(e.to_string()))?;
                            line.push(b'\n');
                            write_stdout(&line).map_err(|_| {
                                ExtractionError::Input(boundparse_source::SourceError::Io(
                                    io::Error::other("stdout write failed"),
                                ))
                            })
                        })
                        .map_err(map_sdk_err)?;
                    if summary.max_exit_code == 0 {
                        Ok(())
                    } else {
                        Err(map_exit_u8(summary.max_exit_code))
                    }
                }
                BatchFormat::Json => {
                    let mut items = Vec::new();
                    let summary = engine
                        .run_batch(&dir, &batch_cfg, &opts, &cancel, |item| {
                            items.push(item);
                            Ok(())
                        })
                        .map_err(map_sdk_err)?;
                    let payload = serde_json::json!({
                        "items": items,
                        "summary": summary,
                    });
                    let mut out =
                        serde_json::to_vec_pretty(&payload).map_err(|_| CliExit::Internal)?;
                    out.push(b'\n');
                    write_stdout(&out)?;
                    if summary.max_exit_code == 0 {
                        Ok(())
                    } else {
                        Err(map_exit_u8(summary.max_exit_code))
                    }
                }
            }
        }
        Commands::Cache { action } => {
            let cache = ExtractionCache::open(&cfg.cache).map_err(|e| {
                write_stderr_line(&format!("cache error: {e}"));
                CliExit::Io
            })?;
            match action {
                CacheCmd::Prune { max_bytes } => {
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    let stats = cache.prune(max_bytes, now).map_err(|e| {
                        write_stderr_line(&format!("cache prune error: {e}"));
                        CliExit::Io
                    })?;
                    let line = format!(
                        "pruned={} remaining_bytes={}\n",
                        stats.removed_entries, stats.remaining_bytes
                    );
                    write_stdout(line.as_bytes())
                }
                CacheCmd::Purge => {
                    let removed = cache.purge().map_err(|e| {
                        write_stderr_line(&format!("cache purge error: {e}"));
                        CliExit::Io
                    })?;
                    let line = format!("purged={removed}\n");
                    write_stdout(line.as_bytes())
                }
            }
        }
        Commands::Serve {
            bind,
            require_hardened,
        } => {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .map_err(|_| CliExit::Internal)?;
            let eng_arc = std::sync::Arc::new(engine);
            match rt.block_on(boundparse_server::serve(
                cfg,
                eng_arc,
                bind.as_deref(),
                require_hardened,
            )) {
                Ok(()) => Ok(()),
                Err(boundparse_server::ServerError::IsolationUnavailable(m)) => {
                    write_stderr_line(&format!("hardened isolation unavailable: {m}"));
                    Err(CliExit::IsolationUnavailable)
                }
                Err(boundparse_server::ServerError::Config(m)) => {
                    write_stderr_line(&format!("server config error: {m}"));
                    Err(CliExit::UsageOrConfig)
                }
                Err(boundparse_server::ServerError::Io(e)) => {
                    write_stderr_line(&format!("server I/O error: {e}"));
                    Err(CliExit::Io)
                }
            }
        }
        Commands::Compare {
            baseline,
            corpus,
            report,
        } => {
            let summary =
                boundparse_sdk::run_corpus_comparison(&engine, &baseline, &corpus, &report)
                    .map_err(map_sdk_err)?;
            let out = serde_json::to_vec_pretty(&serde_json::json!({
                "baseline": summary.baseline,
                "total_files": summary.total_files,
                "mime_agreement_rate": summary.mime_agreement_rate,
                "mean_token_f1": summary.mean_token_f1,
                "unsupported_count": summary.unsupported_count,
                "report_dir": report,
            }))
            .map_err(|_| CliExit::Internal)?;
            write_stdout(&out)?;
            write_stdout(b"\n")
        }
    }
}

fn map_exit_u8(code: u8) -> CliExit {
    match code {
        0 => CliExit::Success,
        2 => CliExit::UsageOrConfig,
        3 => CliExit::Unsupported,
        4 => CliExit::Partial,
        5 => CliExit::ParseFailure,
        6 => CliExit::LimitOrTimeout,
        7 => CliExit::Io,
        8 => CliExit::IsolationUnavailable,
        130 => CliExit::Interrupted,
        _ => CliExit::Internal,
    }
}

fn main() -> StdExitCode {
    match run() {
        Ok(()) => CliExit::Success.into(),
        Err(code) => code.into(),
    }
}
