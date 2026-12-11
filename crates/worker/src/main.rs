//! Isolated BoundParse parser worker binary.

mod sandbox;

use boundparse_detector::Detector;
use boundparse_model::{Completeness, IdGenerator, OperationalEnvelope};
use boundparse_parsers::AdapterRegistry;
use boundparse_policy::{Budget, IsolationProfile, PolicySnapshot};
use boundparse_source::Spooler;
use boundparse_worker_protocol::{
    PROTOCOL_VERSION, SupervisorMessage, WorkerMessage, WorkerStreamMeta, read_frame, write_frame,
    write_worker_stream,
};
use sandbox::{SandboxAuditReport, apply_worker_sandbox};
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, atomic::AtomicBool};
use std::time::Instant;

fn run_audit_mode(scratch: &Path, canary: &Path) -> Result<(), String> {
    let status = apply_worker_sandbox(scratch, None)?;

    let canary_denied = match File::open(canary) {
        Ok(mut f) => {
            let mut buf = [0u8; 16];
            let _ = f.read(&mut buf);
            false
        }
        Err(_) => true,
    };

    let network_denied = std::net::TcpListener::bind("127.0.0.1:0").is_err();

    let env_secret_absent = std::env::var_os("PATH").is_none()
        && std::env::var_os("HOME").is_none()
        && std::env::var_os("AWS_SECRET_ACCESS_KEY").is_none();

    let scratch_writable = std::fs::write(scratch.join("audit_probe.txt"), b"ok").is_ok();

    let report = SandboxAuditReport {
        canary_denied,
        network_denied,
        env_secret_absent,
        scratch_writable,
        capabilities: status.capabilities,
    };
    let json = serde_json::to_vec(&report).map_err(|e| e.to_string())?;
    let mut out = io::stdout().lock();
    use std::io::Write;
    out.write_all(&json).map_err(|e| e.to_string())?;
    out.flush().map_err(|e| e.to_string())?;
    Ok(())
}

fn open_input_file(input_path: Option<&str>) -> Result<File, String> {
    #[cfg(unix)]
    if let Ok(fd_str) = std::env::var("BOUNDPARSE_INPUT_FD")
        && let Ok(raw_fd) = fd_str.parse::<i32>()
    {
        use std::os::unix::io::FromRawFd;
        // SAFETY: supervisor duplicated the verified read-only input FD onto `raw_fd`
        // specifically for this single-job worker process, and we take ownership once here.
        let file = unsafe { File::from_raw_fd(raw_fd) };
        return Ok(file);
    }
    let path =
        input_path.ok_or_else(|| "no inherited input FD or input_path provided".to_string())?;
    File::open(path).map_err(|e| format!("failed to open input path: {e}"))
}

fn run_worker_job() -> Result<(), String> {
    let start = Instant::now();
    let mut stdin = io::stdin().lock();
    let mut stdout = io::stdout().lock();
    let default_max_frame = 1024 * 1024;

    let handshake: SupervisorMessage =
        read_frame(&mut stdin, default_max_frame).map_err(|e| e.to_string())?;
    let expected_policy_hash = match handshake {
        SupervisorMessage::Handshake {
            protocol_version,
            policy_hash,
        } => {
            if protocol_version != PROTOCOL_VERSION {
                return Err(format!("protocol version mismatch: {protocol_version}"));
            }
            policy_hash
        }
        other => return Err(format!("expected Handshake, got {other:?}")),
    };

    let job_msg: SupervisorMessage =
        read_frame(&mut stdin, default_max_frame).map_err(|e| e.to_string())?;
    let (
        request_id,
        filename_hint,
        media_type_hint,
        options,
        limits,
        isolation,
        scratch_dir,
        input_path,
    ) = match job_msg {
        SupervisorMessage::JobRequest {
            request_id,
            filename_hint,
            media_type_hint,
            options,
            limits,
            isolation,
            scratch_dir,
            input_path,
        } => (
            request_id,
            filename_hint,
            media_type_hint,
            *options,
            *limits,
            isolation,
            scratch_dir,
            input_path,
        ),
        other => return Err(format!("expected JobRequest, got {other:?}")),
    };

    let scratch_path = PathBuf::from(&scratch_dir);
    let ro_input = if std::env::var_os("BOUNDPARSE_INPUT_FD").is_none() {
        input_path.as_deref().map(Path::new)
    } else {
        None
    };

    let sandbox = match apply_worker_sandbox(&scratch_path, ro_input) {
        Ok(s) => s,
        Err(e) => {
            let _ = write_frame(
                &mut stdout,
                &WorkerMessage::Error {
                    request_id,
                    code: "isolation_unavailable".to_string(),
                    message: e.clone(),
                },
                limits.max_ipc_frame_bytes,
            );
            return Err(e);
        }
    };

    if isolation == IsolationProfile::Hardened && !sandbox.capabilities.supports_hardened() {
        let msg = format!(
            "hardened isolation requested but unavailable: {:?}",
            sandbox.capabilities.details
        );
        let _ = write_frame(
            &mut stdout,
            &WorkerMessage::Error {
                request_id,
                code: "isolation_unavailable".to_string(),
                message: msg.clone(),
            },
            limits.max_ipc_frame_bytes,
        );
        return Err(msg);
    }

    write_frame(
        &mut stdout,
        &WorkerMessage::HandshakeAck {
            protocol_version: PROTOCOL_VERSION,
            worker_version: env!("CARGO_PKG_VERSION").to_string(),
            capabilities: sandbox.capabilities,
        },
        limits.max_ipc_frame_bytes,
    )
    .map_err(|e| e.to_string())?;

    let cancel = Arc::new(AtomicBool::new(false));
    let input_file = match open_input_file(input_path.as_deref()) {
        Ok(f) => f,
        Err(e) => {
            let _ = write_frame(
                &mut stdout,
                &WorkerMessage::Error {
                    request_id,
                    code: "input_open_error".to_string(),
                    message: e.clone(),
                },
                limits.max_ipc_frame_bytes,
            );
            return Err(e);
        }
    };

    let mut spooled = match Spooler::from_verified_file(
        input_file,
        filename_hint.as_deref(),
        media_type_hint.as_deref(),
        &limits,
        &cancel,
    ) {
        Ok(s) => s,
        Err(e) => {
            let _ = write_frame(
                &mut stdout,
                &WorkerMessage::Error {
                    request_id,
                    code: "input_spool_error".to_string(),
                    message: e.to_string(),
                },
                limits.max_ipc_frame_bytes,
            );
            return Err(e.to_string());
        }
    };

    let detect = Detector::detect(&mut spooled, &limits).map_err(|e| e.to_string())?;
    let budget = if options.ocr {
        Budget::for_ocr(limits.clone(), cancel)
    } else {
        Budget::new(limits.clone(), cancel)
    };
    let mut ids = IdGenerator::new();
    let registry = AdapterRegistry::new();
    let mut ext = registry
        .extract_in_scratch(
            &mut spooled,
            &detect,
            &options,
            &budget,
            &mut ids,
            Some(&scratch_path),
        )
        .map_err(|e| e.to_string())?;

    let snap = budget.snapshot();
    let exit_reason = match &ext.completeness {
        Completeness::Complete => "complete".to_string(),
        Completeness::Partial { .. } => "partial".to_string(),
        Completeness::Unsupported { .. } => "unsupported".to_string(),
        Completeness::Failed { .. } => "failed".to_string(),
    };

    if options.include_operational {
        let policy = PolicySnapshot::new(options.mode, isolation, limits.clone());
        let policy_hash = if expected_policy_hash.is_empty() {
            policy.policy_hash
        } else {
            expected_policy_hash
        };
        ext.operational = Some(OperationalEnvelope {
            job_id: request_id.clone(),
            elapsed_ms: start.elapsed().as_millis() as u64,
            peak_memory_bytes: read_peak_rss_bytes(),
            bytes_read: spooled.size_bytes(),
            decompressed_bytes: snap.decompressed_bytes,
            exit_reason: exit_reason.clone(),
            isolation_level: match isolation {
                IsolationProfile::Hardened => "hardened".to_string(),
                IsolationProfile::Standard => "standard".to_string(),
                IsolationProfile::InProcessTrusted => "in_process_trusted".to_string(),
            },
            parser_version: env!("CARGO_PKG_VERSION").to_string(),
            policy_hash,
        });
    }

    let payload = serde_json::to_vec(&ext).map_err(|e| e.to_string())?;
    let meta = WorkerStreamMeta {
        request_id: &request_id,
        max_frame_bytes: limits.max_ipc_frame_bytes,
        max_stream_bytes: limits.max_ipc_stream_bytes,
        exit_reason: &exit_reason,
        peak_memory_bytes: read_peak_rss_bytes(),
        decompressed_bytes: snap.decompressed_bytes,
    };
    write_worker_stream(&mut stdout, &meta, &payload).map_err(|e| e.to_string())?;

    Ok(())
}

fn read_peak_rss_bytes() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
            for line in status.lines() {
                if let Some(rest) = line.strip_prefix("VmHWM:")
                    && let Some(kb_str) = rest.split_whitespace().next()
                    && let Ok(kb) = kb_str.parse::<u64>()
                {
                    return Some(kb * 1024);
                }
            }
        }
    }
    None
}

fn main() {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("--sandbox-self-audit") => {
            let (Some(scratch), Some(canary)) = (args.next(), args.next()) else {
                let mut err = io::stderr().lock();
                use std::io::Write;
                let _ = writeln!(
                    err,
                    "usage: boundparse-worker --sandbox-self-audit <scratch> <canary>"
                );
                std::process::exit(2);
            };
            if let Err(e) = run_audit_mode(Path::new(&scratch), Path::new(&canary)) {
                let mut err = io::stderr().lock();
                use std::io::Write;
                let _ = writeln!(err, "audit error: {e}");
                std::process::exit(1);
            }
        }
        Some("--timeout-drill") => {
            let Some(scratch) = args.next() else {
                let mut err = io::stderr().lock();
                use std::io::Write;
                let _ = writeln!(err, "usage: boundparse-worker --timeout-drill <scratch>");
                std::process::exit(2);
            };
            let _ = apply_worker_sandbox(Path::new(&scratch), None);
            std::thread::sleep(std::time::Duration::from_secs(10));
        }
        _ => {
            if let Err(e) = run_worker_job() {
                let mut err = io::stderr().lock();
                use std::io::Write;
                let _ = writeln!(err, "worker error: {e}");
                std::process::exit(1);
            }
        }
    }
}
