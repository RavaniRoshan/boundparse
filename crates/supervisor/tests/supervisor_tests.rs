use boundparse_model::{Completeness, ExtractOptions, PolicyMode};
use boundparse_policy::{IsolationProfile, Limits};
use boundparse_source::Spooler;
use boundparse_supervisor::{Supervisor, SupervisorConfig, SupervisorError};
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::{Arc, atomic::AtomicBool};

fn worker_bin_path() -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    manifest
        .join("../..")
        .join("target/debug/boundparse-worker")
}

#[test]
fn extracts_document_through_isolated_worker_and_cleans_scratch() {
    // Ensure worker binary is built first via cargo build -p boundparse-worker or Cargo test dep
    let worker = worker_bin_path();
    if !worker.exists() {
        let status = std::process::Command::new("cargo")
            .args(["build", "-p", "boundparse-worker"])
            .status()
            .expect("build worker");
        assert!(status.success());
    }

    let scratch_root = tempfile::tempdir().unwrap();
    let cfg = SupervisorConfig {
        worker_binary: Some(worker),
        scratch_root: Some(scratch_root.path().to_path_buf()),
        ..Default::default()
    };
    let sup = Supervisor::new(cfg).expect("supervisor init");
    let limits = Limits::default();
    let cancel = Arc::new(AtomicBool::new(false));
    let spooled = Spooler::spool_reader(
        Cursor::new(b"# Isolation Test\n\n- Verified via worker\n".as_slice()),
        Some("test.md"),
        None,
        &limits,
        &cancel,
        None,
    )
    .unwrap();

    let res = sup
        .extract(
            &spooled,
            &ExtractOptions {
                mode: PolicyMode::Strict,
                include_operational: true,
                ..Default::default()
            },
            &limits,
            IsolationProfile::Standard,
            &cancel,
        )
        .expect("worker extraction succeeds");

    assert_eq!(res.completeness, Completeness::Complete);
    assert!(res.document.blocks.len() >= 2);
    assert_eq!(
        res.operational.as_ref().map(|o| o.isolation_level.as_str()),
        Some("standard")
    );

    // Scratch dir must have zero leftover job directories
    let leftovers: Vec<_> = std::fs::read_dir(scratch_root.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .collect();
    assert!(leftovers.is_empty(), "scratch leftovers: {:?}", leftovers);
}

#[test]
fn hardened_profile_fails_closed_when_host_lacks_required_control() {
    let worker = worker_bin_path();
    let cfg = SupervisorConfig {
        worker_binary: Some(worker),
        ..Default::default()
    };
    let sup = Supervisor::new(cfg).unwrap();
    let limits = Limits::default();
    let cancel = Arc::new(AtomicBool::new(false));
    let spooled = Spooler::spool_reader(
        Cursor::new(b"hello".as_slice()),
        Some("a.txt"),
        None,
        &limits,
        &cancel,
        None,
    )
    .unwrap();

    let caps = boundparse_policy::CapabilityMatrix::probe_current_host();
    let res = sup.extract(
        &spooled,
        &ExtractOptions::default(),
        &limits,
        IsolationProfile::Hardened,
        &cancel,
    );
    if !caps.supports_hardened() {
        assert!(
            matches!(res, Err(SupervisorError::IsolationUnavailable(_))),
            "must fail closed when hardened unsupported, got: {res:?}"
        );
    }
}

#[test]
fn worker_sandbox_blocks_canary_file_network_and_inherited_secrets() {
    let worker = worker_bin_path();
    if !worker.exists() {
        let status = std::process::Command::new("cargo")
            .args(["build", "-p", "boundparse-worker"])
            .status()
            .expect("build worker");
        assert!(status.success());
    }
    let canary_dir = tempfile::tempdir().unwrap();
    let canary = canary_dir.path().join("canary_secret.txt");
    std::fs::write(&canary, b"TOP_SECRET_HOST_CANARY").unwrap();

    let cfg = SupervisorConfig {
        worker_binary: Some(worker),
        ..Default::default()
    };
    let sup = Supervisor::new(cfg).unwrap();
    let audit = sup
        .run_sandbox_audit(&canary)
        .expect("sandbox self-audit completes");
    assert!(audit.canary_denied, "worker must NOT read host canary");
    assert!(audit.network_denied, "worker must NOT open network sockets");
    assert!(
        audit.env_secret_absent,
        "worker must NOT inherit parent environment vars (HOME/PATH/USER)"
    );
    assert!(audit.scratch_writable, "worker scratch must be writable");
}

#[test]
fn timeout_kills_worker_and_cleans_scratch() {
    let worker = worker_bin_path();
    let scratch_root = tempfile::tempdir().unwrap();
    let cfg = SupervisorConfig {
        worker_binary: Some(worker),
        scratch_root: Some(scratch_root.path().to_path_buf()),
        ..Default::default()
    };
    let sup = Supervisor::new(cfg).unwrap();
    let err = sup
        .run_timeout_drill(50)
        .expect_err("hung worker must time out");
    assert!(
        matches!(err, SupervisorError::Timeout { .. }),
        "expected Timeout, got {err:?}"
    );
    let leftovers: Vec<_> = std::fs::read_dir(scratch_root.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .collect();
    assert!(leftovers.is_empty());
}

#[test]
fn handles_worker_crash_and_enforces_bounded_queue() {
    let worker = worker_bin_path();
    let cfg = SupervisorConfig {
        worker_binary: Some(worker.clone()),
        max_queue_depth: 1,
        max_active_workers: 1,
        ..Default::default()
    };
    let sup = Arc::new(Supervisor::new(cfg).unwrap());

    // Simulate queue saturation: spawn one blocking timeout drill in a background thread,
    // wait briefly so it holds the single active slot, then check queue capacity / crash handling cleanly.
    let s1 = Arc::clone(&sup);
    let h1 = std::thread::spawn(move || s1.run_timeout_drill(250));
    std::thread::sleep(std::time::Duration::from_millis(30));

    let s2 = Arc::clone(&sup);
    let h2 = std::thread::spawn(move || s2.run_timeout_drill(250));
    std::thread::sleep(std::time::Duration::from_millis(20));

    // Third concurrent request exceeds max_queue_depth(1) and must fail fast with QueueFull
    let third = sup.run_timeout_drill(250);
    assert!(
        matches!(third, Err(SupervisorError::QueueFull)),
        "expected QueueFull, got {third:?}"
    );
    assert!(matches!(
        h1.join().unwrap(),
        Err(SupervisorError::Timeout { .. })
    ));
    assert!(matches!(
        h2.join().unwrap(),
        Err(SupervisorError::Timeout { .. })
    ));

    // Pre-cancelled job must return Cancelled cleanly without panicking or leaving artifacts
    let limits = Limits::default();
    let cancel = Arc::new(AtomicBool::new(true));
    let spooled = Spooler::spool_reader(
        Cursor::new(b"hello".as_slice()),
        Some("a.txt"),
        None,
        &limits,
        &AtomicBool::new(false),
        None,
    )
    .unwrap();
    let cancelled = sup.extract(
        &spooled,
        &ExtractOptions::default(),
        &limits,
        IsolationProfile::Standard,
        &cancel,
    );
    assert!(matches!(cancelled, Err(SupervisorError::Cancelled)));
}
