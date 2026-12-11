//! Disposable worker supervision, bounded concurrency queues, limits, and OS sandboxing.

#[cfg(target_os = "windows")]
mod windows;

use boundparse_model::{ExtractOptions, Extraction, ModelValidationError, validate_extraction};
use boundparse_policy::{CapabilityMatrix, IsolationProfile, Limits, PolicySnapshot};
use boundparse_source::{SourceError, SpooledInput};
use boundparse_worker_protocol::{
    PROTOCOL_VERSION, ProtocolError, SupervisorMessage, read_worker_stream, write_frame,
};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tempfile::TempDir;
use thiserror::Error;

/// Configuration for the disposable worker supervisor.
#[derive(Debug, Clone)]
pub struct SupervisorConfig {
    pub worker_binary: Option<PathBuf>,
    pub scratch_root: Option<PathBuf>,
    pub max_queue_depth: usize,
    pub max_active_workers: usize,
}

impl Default for SupervisorConfig {
    fn default() -> Self {
        let limits = Limits::default();
        Self {
            worker_binary: None,
            scratch_root: None,
            max_queue_depth: limits.max_queue_depth,
            max_active_workers: limits.max_active_workers,
        }
    }
}

/// Self-audit report returned by running `boundparse-worker --sandbox-self-audit`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SandboxAuditReport {
    pub canary_denied: bool,
    pub network_denied: bool,
    pub env_secret_absent: bool,
    pub scratch_writable: bool,
    pub capabilities: CapabilityMatrix,
}

#[derive(Debug, Error)]
pub enum SupervisorError {
    #[error("required isolation controls unavailable: {0}")]
    IsolationUnavailable(String),
    #[error("worker exceeded wall-time limit of {limit_ms} ms")]
    Timeout { limit_ms: u64 },
    #[error("job cancelled")]
    Cancelled,
    #[error("supervisor queue is full")]
    QueueFull,
    #[error("worker terminated unexpectedly: {0}")]
    WorkerCrashed(String),
    #[error("IPC protocol error: {0}")]
    Protocol(#[from] ProtocolError),
    #[error("source error: {0}")]
    Source(#[from] SourceError),
    #[error("worker produced invalid extraction model: {0}")]
    Model(#[from] ModelValidationError),
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
}

#[derive(Debug, Default)]
struct QueueState {
    queued: usize,
    active: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KillReason {
    Timeout,
    Cancelled,
}

/// Supervises isolated per-job worker execution with bounded queues, scratch cleanup, and watchdog kill.
pub struct Supervisor {
    worker_binary: PathBuf,
    scratch_root: Option<PathBuf>,
    max_queue_depth: usize,
    max_active_workers: usize,
    queue: Arc<(Mutex<QueueState>, Condvar)>,
    next_job_seq: AtomicU64,
}

struct ActiveWorkerGuard {
    queue: Arc<(Mutex<QueueState>, Condvar)>,
}

impl Drop for ActiveWorkerGuard {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.queue;
        let mut guard = lock_unpoison(lock);
        guard.active = guard.active.saturating_sub(1);
        cvar.notify_one();
    }
}

impl Supervisor {
    pub fn new(config: SupervisorConfig) -> Result<Self, SupervisorError> {
        let worker_binary = discover_worker_binary(config.worker_binary.as_deref())?;
        if let Some(root) = &config.scratch_root {
            std::fs::create_dir_all(root)?;
        }
        Ok(Self {
            worker_binary,
            scratch_root: config.scratch_root,
            max_queue_depth: config.max_queue_depth.max(1),
            max_active_workers: config.max_active_workers.max(1),
            queue: Arc::new((Mutex::new(QueueState::default()), Condvar::new())),
            next_job_seq: AtomicU64::new(1),
        })
    }

    pub fn worker_binary(&self) -> &Path {
        &self.worker_binary
    }

    /// Execute document extraction inside a freshly spawned disposable child worker.
    pub fn extract(
        &self,
        spooled: &SpooledInput,
        options: &ExtractOptions,
        limits: &Limits,
        isolation: IsolationProfile,
        cancel: &AtomicBool,
    ) -> Result<Extraction, SupervisorError> {
        if isolation == IsolationProfile::Hardened {
            let caps = CapabilityMatrix::probe_current_host();
            if !caps.supports_hardened() {
                return Err(SupervisorError::IsolationUnavailable(
                    caps.details.join("; "),
                ));
            }
        }

        let _slot = self.acquire_slot(cancel)?;
        let scratch = self.create_job_scratch()?;
        let request_id = format!("job-{}", self.next_job_seq.fetch_add(1, Ordering::Relaxed));
        let policy_hash = PolicySnapshot::new(options.mode, isolation, limits.clone()).policy_hash;

        let wall_ms = if options.ocr {
            limits.ocr_wall_time_ms.max(1)
        } else {
            limits.wall_time_ms.max(1)
        };

        let (mut child, _input_hold) =
            self.spawn_worker_process(Some(spooled), limits, scratch.path(), &[])?;

        let (exit_status, payload_result) = run_with_watchdog(
            &mut child,
            wall_ms,
            limits.worker_memory_bytes,
            cancel,
            |ch| {
                let mut child_stdin = ch
                    .stdin
                    .take()
                    .ok_or_else(|| io::Error::other("worker stdin missing"))?;
                let mut child_stdout = ch
                    .stdout
                    .take()
                    .ok_or_else(|| io::Error::other("worker stdout missing"))?;

                let write_res = (|| -> Result<(), SupervisorError> {
                    write_frame(
                        &mut child_stdin,
                        &SupervisorMessage::Handshake {
                            protocol_version: PROTOCOL_VERSION,
                            policy_hash,
                        },
                        limits.max_ipc_frame_bytes,
                    )?;

                    #[cfg(unix)]
                    let input_path = None;
                    #[cfg(not(unix))]
                    let input_path = spooled
                        .temp_path()
                        .map(|p| p.to_string_lossy().into_owned());

                    write_frame(
                        &mut child_stdin,
                        &SupervisorMessage::JobRequest {
                            request_id: request_id.clone(),
                            filename_hint: spooled.sanitized_filename().map(ToOwned::to_owned),
                            media_type_hint: spooled.media_type_hint().map(ToOwned::to_owned),
                            options: Box::new(options.clone()),
                            limits: Box::new(limits.clone()),
                            isolation,
                            scratch_dir: scratch.path().to_string_lossy().into_owned(),
                            input_path,
                        },
                        limits.max_ipc_frame_bytes,
                    )?;
                    Ok(())
                })();
                drop(child_stdin);

                write_res?;
                let stream = read_worker_stream(
                    &mut child_stdout,
                    &request_id,
                    limits.max_ipc_frame_bytes,
                    limits.max_ipc_stream_bytes,
                )?;
                Ok(stream.payload)
            },
        )?;

        let payload = match payload_result {
            Ok(p) => p,
            Err(SupervisorError::Protocol(ProtocolError::Io(ref ioe)))
                if !exit_status.success() && ioe.kind() == io::ErrorKind::UnexpectedEof =>
            {
                let mut err_buf = String::new();
                if let Some(mut stderr) = child.stderr.take() {
                    use std::io::Read;
                    let _ = stderr.read_to_string(&mut err_buf);
                }
                return Err(SupervisorError::WorkerCrashed(format!(
                    "worker exited with status {exit_status} before completing IPC stream: {}",
                    err_buf.trim()
                )));
            }
            Err(e) => return Err(e),
        };

        let extraction: Extraction = serde_json::from_slice(&payload)
            .map_err(|e| SupervisorError::Protocol(ProtocolError::Codec(e)))?;
        validate_extraction(&extraction)?;
        Ok(extraction)
    }

    /// Run a worker self-audit asserting canary, network, scrubbed env, and scratch behavior.
    pub fn run_sandbox_audit(&self, canary: &Path) -> Result<SandboxAuditReport, SupervisorError> {
        let scratch = self.create_job_scratch()?;
        let limits = Limits::default();
        let cancel = AtomicBool::new(false);
        let _slot = self.acquire_slot(&cancel)?;

        let scratch_str = scratch.path().to_string_lossy().into_owned();
        let canary_str = canary.to_string_lossy().into_owned();
        let (mut child, _) = self.spawn_worker_process(
            None,
            &limits,
            scratch.path(),
            &["--sandbox-self-audit", &scratch_str, &canary_str],
        )?;

        let (status, stdout_res) = run_with_watchdog(
            &mut child,
            5_000,
            limits.worker_memory_bytes,
            &cancel,
            |ch| {
                use std::io::Read;
                let mut stdout = ch
                    .stdout
                    .take()
                    .ok_or_else(|| io::Error::other("worker stdout missing"))?;
                let mut buf = Vec::new();
                stdout.read_to_end(&mut buf)?;
                Ok(buf)
            },
        )?;

        let stdout = stdout_res?;
        if !status.success() {
            return Err(SupervisorError::WorkerCrashed(format!(
                "sandbox audit exited {status}"
            )));
        }

        let report: SandboxAuditReport = serde_json::from_slice(&stdout)
            .map_err(|e| SupervisorError::Protocol(ProtocolError::Codec(e)))?;
        Ok(report)
    }

    /// Launch a worker configured to sleep, assert watchdog kills its process tree and cleans scratch.
    pub fn run_timeout_drill(&self, timeout_ms: u64) -> Result<(), SupervisorError> {
        let timeout_ms = timeout_ms.max(1);
        let scratch = self.create_job_scratch()?;
        let limits = Limits::default();
        let cancel = AtomicBool::new(false);
        let _slot = self.acquire_slot(&cancel)?;

        let scratch_str = scratch.path().to_string_lossy().into_owned();
        let (mut child, _) = self.spawn_worker_process(
            None,
            &limits,
            scratch.path(),
            &["--timeout-drill", &scratch_str],
        )?;

        let (status, _) = run_with_watchdog(
            &mut child,
            timeout_ms,
            limits.worker_memory_bytes,
            &cancel,
            |ch| {
                use std::io::Read;
                if let Some(mut stdout) = ch.stdout.take() {
                    let mut drain = [0u8; 64];
                    while stdout.read(&mut drain)? > 0 {}
                }
                Ok(())
            },
        )?;

        Err(SupervisorError::WorkerCrashed(format!(
            "timeout drill finished unexpectedly with {status}"
        )))
    }

    fn acquire_slot(&self, cancel: &AtomicBool) -> Result<ActiveWorkerGuard, SupervisorError> {
        if cancel.load(Ordering::Acquire) {
            return Err(SupervisorError::Cancelled);
        }
        let (lock, cvar) = &*self.queue;
        let mut state = lock_unpoison(lock);
        if state.queued >= self.max_queue_depth {
            return Err(SupervisorError::QueueFull);
        }
        state.queued += 1;

        while state.active >= self.max_active_workers {
            if cancel.load(Ordering::Acquire) {
                state.queued = state.queued.saturating_sub(1);
                cvar.notify_all();
                return Err(SupervisorError::Cancelled);
            }
            let (next, _) = cvar
                .wait_timeout(state, Duration::from_millis(20))
                .unwrap_or_else(|p| p.into_inner());
            state = next;
        }
        if cancel.load(Ordering::Acquire) {
            state.queued = state.queued.saturating_sub(1);
            cvar.notify_all();
            return Err(SupervisorError::Cancelled);
        }
        state.queued = state.queued.saturating_sub(1);
        state.active += 1;
        Ok(ActiveWorkerGuard {
            queue: Arc::clone(&self.queue),
        })
    }

    fn create_job_scratch(&self) -> Result<TempDir, SupervisorError> {
        match &self.scratch_root {
            Some(root) => Ok(tempfile::Builder::new()
                .prefix("bp-job-")
                .tempdir_in(root)?),
            None => Ok(tempfile::Builder::new().prefix("bp-job-").tempdir()?),
        }
    }

    fn spawn_worker_process(
        &self,
        spooled: Option<&SpooledInput>,
        limits: &Limits,
        scratch_dir: &Path,
        extra_args: &[&str],
    ) -> Result<(Child, Option<std::fs::File>), SupervisorError> {
        let mut cmd = Command::new(&self.worker_binary);
        cmd.args(extra_args)
            .env_clear()
            .current_dir(scratch_dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        #[cfg(unix)]
        let input_hold = {
            use nix::fcntl::{FcntlArg, FdFlag, fcntl};
            use nix::sys::resource::{Resource, setrlimit};
            use nix::unistd::{dup2_raw, setpgid};
            use std::os::unix::io::{AsRawFd, BorrowedFd};
            use std::os::unix::process::CommandExt;

            let hold = if let Some(s) = spooled {
                cmd.env("BOUNDPARSE_INPUT_FD", "3");
                Some(s.open_handle()?)
            } else {
                None
            };
            let src_raw_fd = hold.as_ref().map(|f| f.as_raw_fd());
            let scratch_cap = limits
                .worker_scratch_bytes
                .max(limits.max_ipc_stream_bytes as u64);
            let mem_cap = limits.worker_memory_bytes.max(128 * 1024 * 1024);

            // SAFETY: Executed between fork() and exec() in single-threaded child image.
            // Only async-signal-safe syscalls (setpgid, dup2_raw, fcntl, setrlimit) are invoked.
            unsafe {
                cmd.pre_exec(move || {
                    let _ = setpgid(nix::unistd::Pid::from_raw(0), nix::unistd::Pid::from_raw(0));
                    if let Some(fd) = src_raw_fd {
                        if fd != 3 {
                            let borrowed = BorrowedFd::borrow_raw(fd);
                            let kept: std::os::unix::io::OwnedFd =
                                dup2_raw(borrowed, 3).map_err(io::Error::other)?;
                            std::mem::forget(kept);
                        } else {
                            let borrowed = BorrowedFd::borrow_raw(3);
                            fcntl(borrowed, FcntlArg::F_SETFD(FdFlag::empty()))
                                .map_err(io::Error::other)?;
                        }
                    }
                    let _ = setrlimit(Resource::RLIMIT_FSIZE, scratch_cap, scratch_cap);
                    let _ = setrlimit(Resource::RLIMIT_NOFILE, 128, 128);
                    #[cfg(target_os = "linux")]
                    {
                        // Address space cap prevents runaway mmap/allocator growth even before cgroups.
                        let _ = setrlimit(Resource::RLIMIT_AS, mem_cap, mem_cap);
                    }
                    #[cfg(not(target_os = "linux"))]
                    let _ = mem_cap;
                    Ok(())
                });
            }
            hold
        };

        #[cfg(not(unix))]
        let input_hold = {
            let _ = (spooled, limits);
            None
        };

        let child = cmd.spawn()?;
        Ok((child, input_hold))
    }
}

fn run_with_watchdog<T>(
    child: &mut Child,
    wall_ms: u64,
    memory_limit_bytes: u64,
    cancel: &AtomicBool,
    io_fn: impl FnOnce(&mut Child) -> Result<T, SupervisorError>,
) -> Result<(ExitStatus, Result<T, SupervisorError>), SupervisorError> {
    #[cfg(target_os = "windows")]
    let win_job = {
        use std::os::windows::io::AsRawHandle;
        windows::WindowsJob::create_and_assign(child.as_raw_handle(), memory_limit_bytes)?
    };
    #[cfg(not(target_os = "windows"))]
    let _ = memory_limit_bytes;

    let pid = child.id();
    let done = AtomicBool::new(false);
    let kill_reason: Mutex<Option<KillReason>> = Mutex::new(None);
    let timeout = Duration::from_millis(wall_ms);

    let (io_res, status) = std::thread::scope(|s| {
        #[cfg(target_os = "windows")]
        let job_ref = &win_job;
        let done_ref = &done;
        let reason_ref = &kill_reason;

        s.spawn(move || {
            let start = Instant::now();
            while !done_ref.load(Ordering::Acquire) {
                let reason = if cancel.load(Ordering::Acquire) {
                    Some(KillReason::Cancelled)
                } else if start.elapsed() >= timeout {
                    Some(KillReason::Timeout)
                } else {
                    None
                };

                if let Some(r) = reason {
                    *lock_unpoison(reason_ref) = Some(r);
                    #[cfg(unix)]
                    kill_unix_process_tree(pid);
                    #[cfg(target_os = "windows")]
                    {
                        let _ = pid;
                        job_ref.terminate(1);
                    }
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        });

        let io_res = io_fn(child);
        let status = child.wait();
        done.store(true, Ordering::Release);
        (io_res, status)
    });

    let status = status?;
    if let Some(reason) = *lock_unpoison(&kill_reason) {
        return Err(match reason {
            KillReason::Timeout => SupervisorError::Timeout { limit_ms: wall_ms },
            KillReason::Cancelled => SupervisorError::Cancelled,
        });
    }
    Ok((status, io_res))
}

#[cfg(unix)]
fn kill_unix_process_tree(pid: u32) {
    use nix::sys::signal::{Signal, kill, killpg};
    use nix::unistd::Pid;
    let Ok(raw) = i32::try_from(pid) else {
        return;
    };
    if raw <= 0 {
        return;
    }
    let pgid = Pid::from_raw(raw);
    let _ = killpg(pgid, Signal::SIGKILL);
    let _ = kill(pgid, Signal::SIGKILL);
}

fn discover_worker_binary(explicit: Option<&Path>) -> Result<PathBuf, SupervisorError> {
    let bin_name = if cfg!(windows) {
        "boundparse-worker.exe"
    } else {
        "boundparse-worker"
    };

    if let Some(path) = explicit {
        if path.is_file() {
            return Ok(path.to_path_buf());
        }
        return Err(SupervisorError::IsolationUnavailable(format!(
            "configured worker binary not found at '{}'",
            path.display()
        )));
    }

    // Explicit sibling discovery next to current executable (never PATH lookup).
    if let Ok(exe) = std::env::current_exe() {
        for ancestor in exe.ancestors().skip(1).take(3) {
            let candidate = ancestor.join(bin_name);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }

    Err(SupervisorError::IsolationUnavailable(format!(
        "worker binary '{bin_name}' not found beside executable"
    )))
}

fn lock_unpoison<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    match m.lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    }
}
