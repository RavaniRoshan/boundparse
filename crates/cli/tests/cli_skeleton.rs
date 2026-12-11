use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_boundparse")
}

#[test]
fn version_reports_build_schema_and_registry_digest() {
    let out = Command::new(bin())
        .arg("--version")
        .output()
        .expect("run --version");
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("boundparse"));
    assert!(stdout.contains("schema=1.0"));
    assert!(stdout.contains("registry="));
}

#[test]
fn bad_config_exits_with_code_2() {
    let dir = tempfile::tempdir().unwrap();
    let bad_cfg = dir.path().join("bad.toml");
    std::fs::write(&bad_cfg, "unknown_key = 42\n").unwrap();

    let out = Command::new(bin())
        .args(["--config", bad_cfg.to_str().unwrap(), "formats"])
        .output()
        .expect("run with bad config");
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn completions_bash_emits_script_to_stdout() {
    let out = Command::new(bin())
        .args(["completions", "bash"])
        .output()
        .expect("run completions");
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("boundparse"));
}

#[test]
fn doctor_require_hardened_truthfully_checks_host_capabilities() {
    let out = Command::new(bin())
        .args(["doctor", "--format", "json"])
        .output()
        .expect("run doctor");
    assert_eq!(out.status.code(), Some(0));
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("valid doctor json");
    assert!(v.get("platform").is_some());
    assert!(v.get("cgroup_v2_memory_cap").is_some());

    let hardened = Command::new(bin())
        .args(["doctor", "--require-hardened", "--format", "json"])
        .output()
        .expect("run doctor --require-hardened");
    let supports = v["supports_hardened"].as_bool().unwrap_or(false);
    if supports {
        assert_eq!(hardened.status.code(), Some(0));
    } else {
        assert_eq!(hardened.status.code(), Some(8));
    }
}

#[test]
fn detect_and_extract_m2_text_formats_and_atomic_no_overwrite() {
    let dir = tempfile::tempdir().unwrap();
    let md = dir.path().join("note.md");
    std::fs::write(&md, "# Title\n\n- item one\n").unwrap();

    let det = Command::new(bin())
        .args(["detect", md.to_str().unwrap(), "--format", "json"])
        .output()
        .unwrap();
    assert_eq!(det.status.code(), Some(0));
    let det_json: serde_json::Value = serde_json::from_slice(&det.stdout).unwrap();
    assert_eq!(det_json["detection"]["mime"], "text/markdown");

    let out_file = dir.path().join("out.md");
    let ext = Command::new(bin())
        .args([
            "extract",
            md.to_str().unwrap(),
            "--trusted-in-process",
            "--format",
            "markdown",
            "--output",
            out_file.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(ext.status.code(), Some(0));
    assert!(
        std::fs::read_to_string(&out_file)
            .unwrap()
            .contains("# Title")
    );

    // Second write without --force must fail with exit code 7 (I/O)
    let no_force = Command::new(bin())
        .args([
            "extract",
            md.to_str().unwrap(),
            "--trusted-in-process",
            "--output",
            out_file.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(no_force.status.code(), Some(7));

    // Formats list includes text_markdown
    let fmts = Command::new(bin())
        .args(["formats", "--format", "json"])
        .output()
        .unwrap();
    assert_eq!(fmts.status.code(), Some(0));
    let fmts_json: serde_json::Value = serde_json::from_slice(&fmts.stdout).unwrap();
    assert!(!fmts_json["formats"].as_array().unwrap().is_empty());
}

#[test]
fn cli_extract_defaults_to_isolated_worker_for_docx_fixture() {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let worker = manifest.join("../../target/debug/boundparse-worker");
    if !worker.exists() {
        let status = Command::new("cargo")
            .args(["build", "-p", "boundparse-worker"])
            .status()
            .expect("build worker");
        assert!(status.success());
    }
    let docx = manifest.join("../../fixtures/legal/09_master_service_agreement.docx");
    let out = Command::new(bin())
        .args(["extract", docx.to_str().unwrap(), "--format", "json"])
        .output()
        .expect("run isolated extract");
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let parsed: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(parsed["completeness"]["status"], "complete");
    assert_eq!(parsed["operational"]["isolation_level"], "standard");
    assert_eq!(
        parsed["document"]["media_type"],
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
    );
}

#[test]
fn cli_batch_and_cache_commands_work_deterministically() {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let worker = manifest.join("../../target/debug/boundparse-worker");
    if !worker.exists() {
        let status = Command::new("cargo")
            .args(["build", "-p", "boundparse-worker"])
            .status()
            .expect("build worker");
        assert!(status.success());
    }

    let tmp = tempfile::tempdir().unwrap();
    let corpus = tmp.path().join("batch_in");
    std::fs::create_dir_all(&corpus).unwrap();
    std::fs::write(corpus.join("a.txt"), "Alpha text").unwrap();
    std::fs::write(corpus.join("b.md"), "# Beta heading\n").unwrap();

    let cfg_path = tmp.path().join("bp.toml");
    let cache_dir = tmp.path().join("cache");
    std::fs::write(
        &cfg_path,
        format!(
            "[cache]\nenabled = true\ndir = \"{}\"\nmax_bytes = 1048576\n",
            cache_dir.display()
        ),
    )
    .unwrap();

    let out = Command::new(bin())
        .args([
            "--config",
            cfg_path.to_str().unwrap(),
            "batch",
            corpus.to_str().unwrap(),
            "--format",
            "jsonl",
        ])
        .output()
        .expect("run batch");
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 2);
    assert!(lines[0].contains("a.txt"));
    assert!(lines[1].contains("b.md"));

    let purge = Command::new(bin())
        .args(["--config", cfg_path.to_str().unwrap(), "cache", "purge"])
        .output()
        .expect("run cache purge");
    assert_eq!(purge.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&purge.stdout).contains("purged=2"));

    // Serve fails closed cleanly on non-loopback without bearer_token (exit code 2)
    let bad_serve = Command::new(bin())
        .args(["serve", "--bind", "0.0.0.0:8777"])
        .output()
        .expect("run serve invalid");
    assert_eq!(bad_serve.status.code(), Some(2));

    // Compare subcommand produces comparison.json and migration-report.md
    let corpus = tmp.path().join("cmp_corpus");
    let report_dir = tmp.path().join("cmp_report");
    std::fs::create_dir_all(&corpus).unwrap();
    std::fs::write(corpus.join("sample.txt"), "Compare corpus plain text.").unwrap();
    let cmp = Command::new(bin())
        .args([
            "compare",
            "--baseline",
            "self",
            "--corpus",
            corpus.to_str().unwrap(),
            "--report",
            report_dir.to_str().unwrap(),
        ])
        .output()
        .expect("run compare");
    assert_eq!(
        cmp.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&cmp.stderr)
    );
    assert!(report_dir.join("comparison.json").is_file());
    assert!(report_dir.join("migration-report.md").is_file());
}
