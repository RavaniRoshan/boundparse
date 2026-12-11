use boundparse_model::{Completeness, EvidenceQuality, ExtractOptions, InputRef};
use boundparse_sdk::Engine;
use std::path::{Path, PathBuf};

fn worker_bin() -> PathBuf {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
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

fn generate_high_contrast_png_with_text(text: &str) -> Option<Vec<u8>> {
    // Use python3 + pillow if available locally OR ffmpeg/imagemagick? Check cleanly at runtime, fallback skip if no renderer
    let script = r#"
import sys
try:
    from PIL import Image, ImageDraw, ImageFont
except Exception:
    sys.exit(2)
img = Image.new("RGB", (600, 120), "white")
draw = ImageDraw.Draw(img)
font = ImageFont.load_default(size=36) if hasattr(ImageFont, "load_default") else None
draw.text((24, 36), sys.argv[1], fill="black", font=font)
import io
buf = io.BytesIO()
img.save(buf, format="PNG")
sys.stdout.buffer.write(buf.getvalue())
"#;
    let out = std::process::Command::new("python3")
        .args(["-c", script, text])
        .output()
        .ok()?;
    if out.status.success() && !out.stdout.is_empty() {
        Some(out.stdout)
    } else {
        None
    }
}

#[test]
fn ocr_is_disabled_by_default_and_extracts_text_when_explicitly_enabled() {
    let engine = Engine::builder()
        .worker_binary(worker_bin())
        .build()
        .expect("engine");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let png = std::fs::read(root.join("fixtures/legal/18_exhibit_diagram.png")).unwrap();

    // Default (ocr=false) produces ONLY ImageReference, no OCR engine metadata
    let default_ext = engine
        .extract(
            InputRef::Bytes {
                bytes: png,
                filename_hint: Some("exhibit.png".to_string()),
                media_type_hint: None,
            },
            &ExtractOptions::default(),
        )
        .unwrap();
    assert_eq!(default_ext.completeness, Completeness::Complete);
    assert!(
        !default_ext
            .document
            .metadata
            .iter()
            .any(|m| m.namespace == "ocr")
    );

    // Explicit ocr=true runs local tesseract if installed cleanly
    if !Path::new("/usr/bin/tesseract").is_file() {
        return;
    }
    let Some(text_png) = generate_high_contrast_png_with_text("BOUNDPARSE AUDIT 2026") else {
        return;
    };

    let ocr_ext = engine
        .extract(
            InputRef::Bytes {
                bytes: text_png,
                filename_hint: Some("scan.png".to_string()),
                media_type_hint: None,
            },
            &ExtractOptions {
                ocr: true,
                include_operational: true,
                ..Default::default()
            },
        )
        .expect("ocr extraction runs cleanly");

    assert_eq!(ocr_ext.completeness, Completeness::Complete);
    assert!(
        ocr_ext
            .document
            .metadata
            .iter()
            .any(|m| m.namespace == "ocr" && m.key == "engine" && m.value.contains("tesseract"))
    );
    let rendered = boundparse_normalize::render_text(&ocr_ext);
    assert!(
        rendered.to_uppercase().contains("BOUNDPARSE") || rendered.to_uppercase().contains("AUDIT"),
        "expected OCR token in rendered output, got:\n{rendered}"
    );
    assert!(ocr_ext.document.blocks.iter().any(|b| {
        b.source
            .iter()
            .any(|s| s.quality == EvidenceQuality::Approximate)
    }));
}
