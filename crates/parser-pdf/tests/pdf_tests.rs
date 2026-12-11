use boundparse_model::{Locator, PolicyMode};
use boundparse_parser_pdf::{PdfError, parse_pdf};
use boundparse_policy::{Budget, Limits};
use boundparse_source::Spooler;
use std::io::Cursor;
use std::path::Path;
use std::sync::{Arc, atomic::AtomicBool};

fn run_pdf(
    bytes: &[u8],
    mode: PolicyMode,
    lim: Limits,
) -> Result<boundparse_parser_pdf::PdfOutput, PdfError> {
    let cancel = Arc::new(AtomicBool::new(false));
    let mut spooled = Spooler::spool_reader(
        Cursor::new(bytes),
        Some("doc.pdf"),
        None,
        &lim,
        &cancel,
        None,
    )
    .unwrap();
    let budget = Budget::new(lim, cancel);
    let mut ids = boundparse_model::IdGenerator::new();
    parse_pdf(&mut spooled, mode, false, &[], &budget, &mut ids)
}

#[test]
fn extracts_text_and_metadata_from_legal_pdf_fixtures() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");

    let memo = std::fs::read(root.join("fixtures/legal/12_compliance_memo.pdf")).unwrap();
    let out1 = run_pdf(&memo, PolicyMode::Strict, Limits::default()).expect("memo pdf parses");
    assert!(out1.partial_reasons.is_empty());
    assert!(
        out1.metadata
            .iter()
            .any(|m| m.key == "title" && m.value == "Compliance Memo")
    );
    let joined1: String = out1
        .blocks
        .iter()
        .filter_map(|b| b.text.as_deref())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(joined1.contains("Compliance Memorandum"));
    assert!(joined1.contains("source provenance"));

    let transcript = std::fs::read(root.join("fixtures/legal/13_hearing_transcript.pdf")).unwrap();
    let out2 = run_pdf(&transcript, PolicyMode::Strict, Limits::default())
        .expect("3-page transcript parses");
    assert!(
        out2.metadata
            .iter()
            .any(|m| m.key == "page_count" && m.value == "3")
    );
    for page in 1..=3 {
        assert!(out2.blocks.iter().any(|b| matches!(
            b.source.first().map(|s| &s.locator),
            Some(Locator::PdfPage { page: p, bbox: None }) if *p == page
        )));
    }
    let joined2: String = out2
        .blocks
        .iter()
        .filter_map(|b| b.text.as_deref())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(joined2.contains("Witness Testimony"));
    assert!(joined2.contains("Closing Argument"));

    let comp = std::fs::read(root.join("fixtures/legal/14_compressed_filing.pdf")).unwrap();
    let out3 = run_pdf(&comp, PolicyMode::Strict, Limits::default()).expect("flate pdf parses");
    let joined3: String = out3
        .blocks
        .iter()
        .filter_map(|b| b.text.as_deref())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(joined3.contains("Compressed FlateDecode"));
    assert!(joined3.contains("BP-2026-14"));
}

#[test]
fn detects_scanned_pdf_and_refuses_encrypted_or_truncated() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");

    let scanned = std::fs::read(root.join("fixtures/legal/20_scanned_affidavit.pdf")).unwrap();
    let scan_out = run_pdf(&scanned, PolicyMode::BestEffort, Limits::default())
        .expect("scanned returns partial");
    assert!(
        scan_out
            .metadata
            .iter()
            .any(|m| m.key == "ocr_required" && m.value == "true")
    );
    assert!(
        scan_out
            .diagnostics
            .iter()
            .any(|d| d.code == "pdf_scan_ocr_required")
    );
    assert!(
        scan_out
            .partial_reasons
            .iter()
            .any(|r| r == "pdf_scan_ocr_required")
    );

    let enc = std::fs::read(root.join("fixtures/adversarial/encrypted.pdf")).unwrap();
    let enc_err = run_pdf(&enc, PolicyMode::BestEffort, Limits::default())
        .expect_err("encrypted PDF must fail unsupported");
    assert!(
        matches!(enc_err, PdfError::Unsupported { ref code, .. } if code == "pdf_encrypted_unsupported")
    );

    let trunc = std::fs::read(root.join("fixtures/adversarial/truncated.pdf")).unwrap();
    let trunc_err = run_pdf(&trunc, PolicyMode::BestEffort, Limits::default());
    assert!(
        trunc_err.is_err(),
        "truncated PDF without xref/EOF must fail explicitly"
    );
}
