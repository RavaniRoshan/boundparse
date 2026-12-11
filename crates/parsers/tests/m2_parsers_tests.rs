use boundparse_detector::Detector;
use boundparse_model::{BlockKind, Completeness, ExtractOptions, IdGenerator, PolicyMode};
use boundparse_normalize::render_text;
use boundparse_parsers::AdapterRegistry;
use boundparse_policy::{Budget, Limits};
use boundparse_source::Spooler;
use std::io::Cursor;
use std::path::Path;
use std::sync::{Arc, atomic::AtomicBool};

fn parse_bytes(
    bytes: &[u8],
    filename: Option<&str>,
    mode: PolicyMode,
    lim: Limits,
) -> boundparse_model::Extraction {
    let cancel = Arc::new(AtomicBool::new(false));
    let mut spooled =
        Spooler::spool_reader(Cursor::new(bytes), filename, None, &lim, &cancel, None).unwrap();
    let det = Detector::detect(&mut spooled, &lim).unwrap();
    let budget = Budget::new(lim, cancel);
    let mut ids = IdGenerator::new();
    let registry = AdapterRegistry::default();
    let opts = ExtractOptions {
        mode,
        ..Default::default()
    };
    registry
        .extract(&mut spooled, &det, &opts, &budget, &mut ids)
        .unwrap()
}

#[test]
fn parses_m2_legal_fixtures_cleanly_including_utf16le_csv_tsv_json_xml_html() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let cases = [
        (
            "fixtures/legal/01_contract_summary.txt",
            vec!["MUTUAL NON-DISCLOSURE", "Confidential"],
        ),
        (
            "fixtures/legal/02_policy_utf16le.txt",
            vec!["COMPLIANCE POLICY", "seven years"],
        ),
        (
            "fixtures/legal/03_clause_notes.md",
            vec!["Retention Standard", "SHA-256"],
        ),
        (
            "fixtures/legal/04_ledger_records.csv",
            vec!["Escrow, Phase 1", "=SUM(D2:D3)", "1500"],
        ),
        (
            "fixtures/legal/05_docket_export.tsv",
            vec!["D-2026-01", "Regulatory Filing"],
        ),
        (
            "fixtures/legal/06_filing_metadata.json",
            vec!["2026-BP-001", "Delaware"],
        ),
        (
            "fixtures/legal/07_statutory_notice.xml",
            vec!["Statutory Notice", "Section 9"],
        ),
        (
            "fixtures/legal/08_terms_of_service.html",
            vec!["Terms of Service", "retention policy", "64 MiB"],
        ),
    ];

    for (rel, expected) in cases {
        let data = std::fs::read(root.join(rel)).unwrap();
        let name = Path::new(rel).file_name().unwrap().to_str();
        let ext = parse_bytes(&data, name, PolicyMode::Strict, Limits::default());
        ext.validate().expect("valid schema graph");
        assert_eq!(
            ext.completeness,
            Completeness::Complete,
            "failed on {rel}: {:?}",
            ext.diagnostics
        );
        let txt = render_text(&ext);
        for tok in expected {
            assert!(txt.contains(tok), "missing '{tok}' in {rel}:\n{txt}");
        }
    }

    // Verify HTML stripped <script> and <style>
    let html_bytes = std::fs::read(root.join("fixtures/legal/08_terms_of_service.html")).unwrap();
    let html_ext = parse_bytes(
        &html_bytes,
        Some("08_terms_of_service.html"),
        PolicyMode::Strict,
        Limits::default(),
    );
    let html_txt = render_text(&html_ext);
    assert!(!html_txt.contains("window.pwned"));
    assert!(!html_txt.contains("color:red"));
    assert!(
        html_ext
            .document
            .metadata
            .iter()
            .any(|m| m.key == "title" && m.value == "Service Terms")
    );

    // Verify CSV stored formula literal without evaluating
    let csv_bytes = std::fs::read(root.join("fixtures/legal/04_ledger_records.csv")).unwrap();
    let csv_ext = parse_bytes(
        &csv_bytes,
        Some("04_ledger_records.csv"),
        PolicyMode::Strict,
        Limits::default(),
    );
    assert!(csv_ext.document.blocks.iter().any(|b| {
        b.kind == BlockKind::Cell
            && b.table
                .as_ref()
                .is_some_and(|t| t.formula.as_deref() == Some("=SUM(D2:D3)"))
    }));
}

#[test]
fn rejects_xxe_dtd_and_deep_json_and_lossy_utf8_warns() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");

    // 1. XXE DTD XML forbidden
    let xxe = std::fs::read(root.join("fixtures/adversarial/xxe_entity.xml")).unwrap();
    let xxe_ext = parse_bytes(
        &xxe,
        Some("xxe_entity.xml"),
        PolicyMode::BestEffort,
        Limits::default(),
    );
    assert!(matches!(xxe_ext.completeness, Completeness::Failed { .. }));
    assert!(
        xxe_ext
            .diagnostics
            .iter()
            .any(|d| d.code == "xxe_dtd_forbidden")
    );

    // 2. Deep JSON > 128 depth limit
    let deep = std::fs::read(root.join("fixtures/adversarial/deep_json.json")).unwrap();
    let deep_ext = parse_bytes(
        &deep,
        Some("deep_json.json"),
        PolicyMode::BestEffort,
        Limits::default(),
    );
    assert!(
        matches!(
            deep_ext.completeness,
            Completeness::Failed { .. } | Completeness::Partial { .. }
        ),
        "deep json must fail or partial: {:?}",
        deep_ext.completeness
    );

    // 3. Invalid UTF-8 triggers lossy replacement warning
    let bad_utf8 = b"Valid prefix \xff\xfe\xfd suffix";
    let txt_ext = parse_bytes(
        bad_utf8,
        Some("bad.txt"),
        PolicyMode::BestEffort,
        Limits::default(),
    );
    assert!(
        txt_ext
            .diagnostics
            .iter()
            .any(|d| d.code == "lossy_encoding_replacement")
    );
}
