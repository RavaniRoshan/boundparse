use boundparse_model::{Completeness, ExtractOptions, InputRef, PolicyMode};
use boundparse_normalize::render_text;
use boundparse_policy::IsolationProfile;
use boundparse_sdk::Engine;
use std::path::{Path, PathBuf};

fn worker_bin() -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let worker = manifest.join("../../target/debug/boundparse-worker");
    if !worker.exists() {
        let status = std::process::Command::new("cargo")
            .args(["build", "-p", "boundparse-worker"])
            .status()
            .expect("build worker");
        assert!(status.success());
    }
    worker
}

#[test]
fn sdk_extract_defaults_to_isolated_worker_and_parses_docx_fixture() {
    let worker = worker_bin();
    let scratch_root = tempfile::tempdir().unwrap();
    let engine = Engine::builder()
        .isolation(IsolationProfile::Standard)
        .worker_binary(worker)
        .scratch_root(scratch_root.path().to_path_buf())
        .build()
        .expect("build engine");

    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/legal/09_master_service_agreement.docx");
    let ext = engine
        .extract(
            InputRef::Path {
                path: fixture,
                filename_hint: None,
                media_type_hint: None,
            },
            &ExtractOptions {
                mode: PolicyMode::Strict,
                include_operational: true,
                ..Default::default()
            },
        )
        .expect("isolated SDK extract succeeds");

    ext.validate().expect("valid schema graph");
    assert_eq!(ext.completeness, Completeness::Complete);
    assert_eq!(
        ext.operational.as_ref().map(|o| o.isolation_level.as_str()),
        Some("standard")
    );
    let rendered = render_text(&ext);
    for token in [
        "CONFIDENTIAL",
        "Scope of Services",
        "explicit resource limits",
        "Delivery",
        "25000",
    ] {
        assert!(
            rendered.contains(token),
            "missing token '{token}' in rendered DOCX text"
        );
    }

    let leftovers: Vec<_> = std::fs::read_dir(scratch_root.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .collect();
    assert!(leftovers.is_empty());
}
