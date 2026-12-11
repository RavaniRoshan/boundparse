use boundparse_model::Confidence;
use boundparse_policy::Limits;
use boundparse_source::Spooler;
use serde::Deserialize;
use std::io::Cursor;
use std::path::Path;
use std::sync::atomic::AtomicBool;

#[derive(Deserialize)]
struct Manifest {
    items: Vec<ManifestItem>,
}

#[derive(Deserialize)]
struct ManifestItem {
    id: String,
    path: String,
    category: String,
    expected_media_type: String,
}

#[test]
fn detects_all_20_legal_fixtures_accurately() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let manifest_raw = std::fs::read_to_string(root.join("fixtures/manifest.json")).unwrap();
    let manifest: Manifest = serde_json::from_str(&manifest_raw).unwrap();
    let limits = Limits::default();
    let cancel = AtomicBool::new(false);

    let mut matched = 0usize;
    let mut total = 0usize;
    for item in manifest
        .items
        .into_iter()
        .filter(|m| m.category == "legal_baseline")
    {
        total += 1;
        let full = root.join(&item.path);
        let mut spooled = Spooler::spool_path(&full, None, None, &limits, &cancel, None)
            .unwrap_or_else(|e| panic!("spool {}: {e}", item.id));
        let outcome = boundparse_detector::Detector::detect(&mut spooled, &limits)
            .unwrap_or_else(|e| panic!("detect {}: {e}", item.id));
        if outcome.detection.mime == item.expected_media_type {
            matched += 1;
        } else {
            panic!(
                "mismatch on {}: expected {}, got {} (evidence={:?})",
                item.id,
                item.expected_media_type,
                outcome.detection.mime,
                outcome.detection.evidence
            );
        }
    }
    assert_eq!(matched, 20);
    assert_eq!(total, 20);
}

#[test]
fn detects_polyglot_pdf_zip_and_extension_conflict_and_unknown_binary() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let limits = Limits::default();
    let cancel = AtomicBool::new(false);

    // 1. Polyglot PDF + ZIP
    let poly_path = root.join("fixtures/adversarial/polyglot_zip_pdf.bin");
    let mut spooled = Spooler::spool_path(&poly_path, None, None, &limits, &cancel, None).unwrap();
    let outcome = boundparse_detector::Detector::detect(&mut spooled, &limits).unwrap();
    assert_eq!(outcome.detection.mime, "application/pdf");
    assert!(
        outcome
            .detection
            .alternatives
            .iter()
            .any(|a| a == "application/zip"),
        "expected zip alternative: {:?}",
        outcome.detection.alternatives
    );
    assert!(
        outcome
            .diagnostics
            .iter()
            .any(|d| d.code == "polyglot_ambiguity"),
        "expected polyglot diagnostic: {:?}",
        outcome.diagnostics
    );

    // 2. Spoofed extension on PDF (report.txt -> still application/pdf + warning)
    let pdf_bytes = std::fs::read(root.join("fixtures/legal/12_compliance_memo.pdf")).unwrap();
    let mut spoofed = Spooler::spool_reader(
        Cursor::new(pdf_bytes),
        Some("disguised.txt"),
        Some("text/plain"),
        &limits,
        &cancel,
        None,
    )
    .unwrap();
    let conflict = boundparse_detector::Detector::detect(&mut spoofed, &limits).unwrap();
    assert_eq!(conflict.detection.mime, "application/pdf");
    assert_eq!(conflict.detection.confidence, Confidence::High);
    assert!(
        conflict
            .diagnostics
            .iter()
            .any(|d| d.code == "hint_conflict"),
        "expected hint conflict diagnostic"
    );

    // 3. Unknown binary -> application/octet-stream (low confidence)
    let mut bin = Spooler::spool_reader(
        Cursor::new(vec![0x00, 0x99, 0xFF, 0x13, 0x00, 0xFE, 0x01, 0x02]),
        Some("unknown.bin"),
        None,
        &limits,
        &cancel,
        None,
    )
    .unwrap();
    let unk = boundparse_detector::Detector::detect(&mut bin, &limits).unwrap();
    assert_eq!(unk.detection.mime, "application/octet-stream");
    assert_eq!(unk.detection.confidence, Confidence::Low);
}
