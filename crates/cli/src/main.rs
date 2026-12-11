//! BoundParse CLI (`boundparse`).

use boundparse_model::{PolicyMode, SCHEMA_VERSION_V1};
use boundparse_policy::{BoundParseConfig, CapabilityMatrix};
use clap::{CommandFactory, Parser, Subcommand, ValueEnum};
use clap_complete::{Shell, generate};
use sha2::{Digest, Sha256};
use std::io::{self, Write};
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

fn registry_digest() -> String {
    const ADAPTERS: &str = "text/plain,text/markdown,text/csv,text/tab-separated-values,application/json,application/xml,text/html,docx,xlsx,pptx,pdf,eml,zip,tar,gzip,png,jpeg";
    hex::encode(Sha256::digest(ADAPTERS.as_bytes()))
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

#[allow(dead_code)]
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

    if cli.show_version {
        let digest = registry_digest();
        let line = format!(
            "boundparse {} schema={} registry={}\n",
            env!("CARGO_PKG_VERSION"),
            SCHEMA_VERSION_V1,
            &digest[..16]
        );
        return write_stdout(line.as_bytes());
    }

    let _cfg = load_config(cli.config.as_deref())?;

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
            let placeholder = serde_json::json!({
                "schema_version": SCHEMA_VERSION_V1,
                "registry_digest": registry_digest(),
                "formats": [],
                "status": "m1_skeleton"
            });
            match format {
                OutputFormat::Json => {
                    let mut bytes =
                        serde_json::to_vec_pretty(&placeholder).map_err(|_| CliExit::Internal)?;
                    bytes.push(b'\n');
                    write_stdout(&bytes)
                }
                _ => write_stdout(
                    b"BoundParse format registry initialized (adapters populate in M2-M5)\n",
                ),
            }
        }
        _ => {
            write_stderr_line("subcommand wired in later milestone (M2-M8)");
            Err(CliExit::Unsupported)
        }
    }
}

fn main() -> StdExitCode {
    match run() {
        Ok(()) => CliExit::Success.into(),
        Err(code) => code.into(),
    }
}
