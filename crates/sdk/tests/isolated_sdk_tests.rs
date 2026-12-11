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

#[test]
fn sdk_isolated_worker_extracts_xlsx_pptx_pdf_and_handles_hostile_m4_cases() {
    let worker = worker_bin();
    let scratch_root = tempfile::tempdir().unwrap();
    let engine = Engine::builder()
        .isolation(IsolationProfile::Standard)
        .worker_binary(worker)
        .scratch_root(scratch_root.path().to_path_buf())
        .build()
        .expect("build engine");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");

    // Legal XLSX, PPTX, PDFs
    let legal_cases = [
        (
            "fixtures/legal/10_damages_schedule.xlsx",
            vec!["Damages", "Direct Loss", "1200", "1500", "Audit Counsel"],
        ),
        (
            "fixtures/legal/11_board_briefing.pptx",
            vec![
                "Q4 Governance Review",
                "chain of custody",
                "Risk Controls Verified",
                "Speaker note",
            ],
        ),
        (
            "fixtures/legal/12_compliance_memo.pdf",
            vec!["Compliance Memorandum", "source provenance"],
        ),
        (
            "fixtures/legal/13_hearing_transcript.pdf",
            vec![
                "Page One",
                "Opening Statement",
                "Witness Testimony",
                "Closing Argument",
            ],
        ),
        (
            "fixtures/legal/14_compressed_filing.pdf",
            vec!["Compressed FlateDecode", "BP-2026-14"],
        ),
    ];

    for (rel, tokens) in legal_cases {
        let ext = engine
            .extract(
                InputRef::Path {
                    path: root.join(rel),
                    filename_hint: None,
                    media_type_hint: None,
                },
                &ExtractOptions {
                    mode: PolicyMode::Strict,
                    include_operational: true,
                    ..Default::default()
                },
            )
            .unwrap_or_else(|e| panic!("failed extracting {rel}: {e}"));
        ext.validate().expect("valid model graph");
        assert_eq!(ext.completeness, Completeness::Complete, "for {rel}");
        let txt = render_text(&ext);
        for tok in tokens {
            assert!(txt.contains(tok), "missing '{tok}' in {rel}:\n{txt}");
        }
    }

    // Scanned PDF -> Partial + ocr_required
    let scanned = engine
        .extract(
            InputRef::Path {
                path: root.join("fixtures/legal/20_scanned_affidavit.pdf"),
                filename_hint: None,
                media_type_hint: None,
            },
            &ExtractOptions {
                mode: PolicyMode::BestEffort,
                ..Default::default()
            },
        )
        .unwrap();
    assert!(matches!(scanned.completeness, Completeness::Partial { .. }));
    assert!(
        scanned
            .document
            .metadata
            .iter()
            .any(|m| m.key == "ocr_required" && m.value == "true")
    );

    // Encrypted PDF -> Unsupported
    let encrypted = engine
        .extract(
            InputRef::Path {
                path: root.join("fixtures/adversarial/encrypted.pdf"),
                filename_hint: None,
                media_type_hint: None,
            },
            &ExtractOptions::default(),
        )
        .unwrap();
    assert!(matches!(
        encrypted.completeness,
        Completeness::Unsupported { .. }
    ));

    // Sparse extreme sheet -> Partial with sparse_coordinate_capped
    let sparse = engine
        .extract(
            InputRef::Path {
                path: root.join("fixtures/adversarial/sparse_sheet.xlsx"),
                filename_hint: None,
                media_type_hint: None,
            },
            &ExtractOptions {
                mode: PolicyMode::BestEffort,
                ..Default::default()
            },
        )
        .unwrap();
    assert!(matches!(sparse.completeness, Completeness::Partial { .. }));
    assert!(
        sparse
            .diagnostics
            .iter()
            .any(|d| d.code == "sparse_coordinate_capped")
    );

    // Truncated PDF -> Failed cleanly without worker panic/crash propagation
    let truncated = engine
        .extract(
            InputRef::Path {
                path: root.join("fixtures/adversarial/truncated.pdf"),
                filename_hint: None,
                media_type_hint: None,
            },
            &ExtractOptions::default(),
        )
        .unwrap();
    assert!(matches!(
        truncated.completeness,
        Completeness::Failed { .. }
    ));

    let leftovers: Vec<_> = std::fs::read_dir(scratch_root.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .collect();
    assert!(leftovers.is_empty());
}

#[test]
fn sdk_isolated_worker_handles_all_20_legal_and_11_adversarial_fixtures() {
    let worker = worker_bin();
    let scratch_root = tempfile::tempdir().unwrap();
    let engine = Engine::builder()
        .isolation(IsolationProfile::Standard)
        .worker_binary(worker)
        .scratch_root(scratch_root.path().to_path_buf())
        .build()
        .expect("build engine");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let manifest_raw = std::fs::read_to_string(root.join("fixtures/manifest.json")).unwrap();
    let manifest: serde_json::Value = serde_json::from_str(&manifest_raw).unwrap();

    let items = manifest["items"].as_array().unwrap();
    assert_eq!(items.len(), 31);

    for item in items {
        let id = item["id"].as_str().unwrap();
        let rel = item["path"].as_str().unwrap();
        let cat = item["category"].as_str().unwrap();
        let expected_mime = item["expected_media_type"].as_str().unwrap();

        let ext = engine
            .extract(
                InputRef::Path {
                    path: root.join(rel),
                    filename_hint: None,
                    media_type_hint: None,
                },
                &ExtractOptions {
                    mode: PolicyMode::BestEffort,
                    recursive: true,
                    include_operational: true,
                    ..Default::default()
                },
            )
            .unwrap_or_else(|e| panic!("isolated extract errored unexpectedly for {id}: {e}"));

        ext.validate()
            .unwrap_or_else(|e| panic!("schema invariant broken for {id}: {e}"));
        assert_eq!(
            ext.document.media_type, expected_mime,
            "mime mismatch on {id}"
        );

        if cat == "legal_baseline" {
            let mut searchable = render_text(&ext);
            for m in &ext.document.metadata {
                searchable.push('\n');
                searchable.push_str(&m.value);
            }
            for b in &ext.document.blocks {
                if let Some(t) = &b.table
                    && let Some(f) = &t.formula
                {
                    searchable.push('\n');
                    searchable.push_str(f);
                }
            }
            for tok in item["expected_tokens"].as_array().unwrap() {
                let t = tok.as_str().unwrap();
                assert!(
                    searchable.contains(t),
                    "fixture {id} missing token '{t}':\n{searchable}"
                );
            }
            if id == "20_scanned_affidavit" {
                assert!(matches!(ext.completeness, Completeness::Partial { .. }));
            } else {
                assert_eq!(
                    ext.completeness,
                    Completeness::Complete,
                    "legal {id} incomplete"
                );
            }
        } else {
            // Every adversarial sample terminates cleanly without crash or complete bypass
            let gate = item["expected_metadata"]["expected_gate"].as_str().unwrap();
            match gate {
                "encrypted_unsupported" => {
                    assert!(
                        matches!(ext.completeness, Completeness::Unsupported { .. }),
                        "{id}"
                    );
                }
                "html_neutralized" => {
                    let md = boundparse_normalize::render_markdown(&ext);
                    assert!(!md.contains("alert("));
                }
                "csv_formula_neutralized" => {
                    let csv = boundparse_normalize::render_csv(&ext, false);
                    assert!(!csv.contains(",=SUM") && !csv.contains(",=1+1"));
                }
                "polyglot_ambiguity_diagnostic" => {
                    assert!(ext.diagnostics.iter().any(|d| d.code.contains("polyglot")));
                }
                _ => {
                    assert!(
                        !matches!(ext.completeness, Completeness::Complete),
                        "adversarial {id} ({gate}) must NOT silently return Complete"
                    );
                }
            }
        }
    }

    let leftovers: Vec<_> = std::fs::read_dir(scratch_root.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .collect();
    assert!(leftovers.is_empty());
}
