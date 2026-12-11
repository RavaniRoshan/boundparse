use boundparse_detector::Detector;
use boundparse_model::{Completeness, EmbeddedState, ExtractOptions, IdGenerator, PolicyMode};
use boundparse_normalize::render_text;
use boundparse_parsers::AdapterRegistry;
use boundparse_policy::{Budget, Limits};
use boundparse_source::Spooler;
use std::io::{Cursor, Write};
use std::path::Path;
use std::sync::{Arc, atomic::AtomicBool};

fn extract_with(
    bytes: &[u8],
    name: Option<&str>,
    opts: ExtractOptions,
    limits: Limits,
) -> boundparse_model::Extraction {
    let cancel = Arc::new(AtomicBool::new(false));
    let mut spooled =
        Spooler::spool_reader(Cursor::new(bytes), name, None, &limits, &cancel, None).unwrap();
    let det = Detector::detect(&mut spooled, &limits).unwrap();
    let budget = Budget::new(limits, cancel);
    let mut ids = IdGenerator::new();
    let reg = AdapterRegistry::new();
    let ext = reg
        .extract(&mut spooled, &det, &opts, &budget, &mut ids)
        .unwrap();
    ext.validate().expect("valid schema graph");
    ext
}

#[test]
fn parses_images_with_dimensions_png_text_and_jpeg_exif() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let png = std::fs::read(root.join("fixtures/legal/18_exhibit_diagram.png")).unwrap();
    let png_ext = extract_with(
        &png,
        Some("18_exhibit_diagram.png"),
        ExtractOptions::default(),
        Limits::default(),
    );
    assert_eq!(png_ext.completeness, Completeness::Complete);
    assert!(
        png_ext
            .document
            .metadata
            .iter()
            .any(|m| m.key == "width" && m.value == "8")
    );
    assert!(
        png_ext
            .document
            .metadata
            .iter()
            .any(|m| m.namespace == "png" && m.key == "Title" && m.value == "Exhibit Diagram")
    );

    let jpg = std::fs::read(root.join("fixtures/legal/19_scan_exhibit.jpg")).unwrap();
    let jpg_ext = extract_with(
        &jpg,
        Some("19_scan_exhibit.jpg"),
        ExtractOptions::default(),
        Limits::default(),
    );
    assert_eq!(jpg_ext.completeness, Completeness::Complete);
    assert!(
        jpg_ext
            .document
            .metadata
            .iter()
            .any(|m| m.key == "height" && m.value == "8")
    );
    assert!(
        jpg_ext
            .document
            .metadata
            .iter()
            .any(|m| m.namespace == "exif" && m.value.contains("Exhibit Scan"))
    );

    // Oversized declared pixel dimensions fail image_pixels budget BEFORE decoding pixels
    // Craft minimal 24-byte PNG signature + IHDR with 10000 x 10000 = 100M px (> 40M default cap)
    let mut fake_huge_png = Vec::new();
    fake_huge_png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    fake_huge_png.extend_from_slice(&13u32.to_be_bytes());
    fake_huge_png.extend_from_slice(b"IHDR");
    fake_huge_png.extend_from_slice(&10_000u32.to_be_bytes());
    fake_huge_png.extend_from_slice(&10_000u32.to_be_bytes());
    fake_huge_png.extend_from_slice(&[8, 2, 0, 0, 0]);
    fake_huge_png.extend_from_slice(&[0u8; 4]);
    let huge_ext = extract_with(
        &fake_huge_png,
        Some("huge.png"),
        ExtractOptions::default(),
        Limits::default(),
    );
    assert!(matches!(huge_ext.completeness, Completeness::Failed { .. }));
}

#[test]
fn enforces_shared_nested_depth_and_explicit_skipped_states() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let zip_bytes = std::fs::read(root.join("fixtures/legal/16_evidence_bundle.zip")).unwrap();

    // Non-recursive extract leaves children explicitly Skipped
    let non_rec = extract_with(
        &zip_bytes,
        Some("bundle.zip"),
        ExtractOptions {
            recursive: false,
            ..Default::default()
        },
        Limits::default(),
    );
    assert_eq!(non_rec.embedded.len(), 2);
    assert!(
        non_rec
            .embedded
            .iter()
            .all(|e| e.state == EmbeddedState::Skipped
                && e.reason.as_deref() == Some("recursive_disabled_by_policy"))
    );

    // Build nested zip inside zip (depth 2) and enforce max_embedded_depth = 1
    let mut inner = Cursor::new(Vec::new());
    {
        let mut zw = zip::ZipWriter::new(&mut inner);
        zw.start_file("deep.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        zw.write_all(b"level 2 text").unwrap();
        zw.finish().unwrap();
    }
    let mut outer = Cursor::new(Vec::new());
    {
        let mut zw = zip::ZipWriter::new(&mut outer);
        zw.start_file("inner.zip", zip::write::SimpleFileOptions::default())
            .unwrap();
        zw.write_all(inner.get_ref()).unwrap();
        zw.finish().unwrap();
    }

    let limits = Limits {
        max_embedded_depth: 1,
        ..Default::default()
    };
    let bounded = extract_with(
        outer.get_ref(),
        Some("outer.zip"),
        ExtractOptions {
            mode: PolicyMode::BestEffort,
            recursive: true,
            ..Default::default()
        },
        limits,
    );
    assert!(matches!(bounded.completeness, Completeness::Partial { .. }));
    assert!(
        bounded
            .embedded
            .iter()
            .any(|e| e.sanitized_name == "deep.txt" && e.state == EmbeddedState::Skipped)
    );

    // Recursive legal EML / ZIP / TAR.GZ full extraction
    for (rel, tok) in [
        (
            "fixtures/legal/15_counsel_correspondence.eml",
            "Attached evidence item 42",
        ),
        (
            "fixtures/legal/16_evidence_bundle.zip",
            "Bundle root memorandum",
        ),
        (
            "fixtures/legal/17_audit_archive.tar.gz",
            "Verified tar.gz child",
        ),
    ] {
        let bytes = std::fs::read(root.join(rel)).unwrap();
        let ext = extract_with(
            &bytes,
            Some(rel),
            ExtractOptions {
                mode: PolicyMode::Strict,
                recursive: true,
                ..Default::default()
            },
            Limits::default(),
        );
        assert_eq!(ext.completeness, Completeness::Complete, "failed on {rel}");
        assert!(render_text(&ext).contains(tok));
    }
}
