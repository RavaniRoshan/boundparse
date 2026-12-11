use boundparse_policy::{BoundParseConfig, Limits, ServerConfig};
use boundparse_sdk::Engine;
use boundparse_server::{build_router, build_state};
use http::{Method, Request, StatusCode, header};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tower::ServiceExt;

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

fn app_with_compat(root_aliases: bool, bearer: Option<&str>) -> axum::Router {
    let cfg = BoundParseConfig {
        limits: Limits::default(),
        server: ServerConfig {
            bearer_token: bearer.map(ToOwned::to_owned),
            compat_tika_enabled: true,
            compat_root_aliases: root_aliases,
            ..Default::default()
        },
        ..Default::default()
    };
    let engine = Arc::new(
        Engine::builder()
            .policy(cfg.clone())
            .worker_binary(worker_bin())
            .build()
            .unwrap(),
    );
    let state = build_state(&cfg, engine, false).unwrap();
    build_router(state)
}

#[tokio::test]
async fn compat_tika_routes_behave_honestly_and_enforce_auth() {
    let app = app_with_compat(false, Some("compat-secret"));

    // Auth guard protects compat routes
    let unauth = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/compat/tika/version")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    // Honest version (never claims to be Apache Tika)
    let ver = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/compat/tika/version")
                .header(header::AUTHORIZATION, "Bearer compat-secret")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ver.status(), StatusCode::OK);
    let ver_bytes = axum::body::to_bytes(ver.into_body(), 65_536).await.unwrap();
    let ver_str = String::from_utf8_lossy(&ver_bytes);
    assert!(ver_str.contains("BoundParse"));
    assert!(ver_str.contains("not Apache Tika"));

    // Parsers details lists compiled BoundParse adapters
    let details = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/compat/tika/parsers/details")
                .header(header::AUTHORIZATION, "Bearer compat-secret")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(details.status(), StatusCode::OK);

    // Unsupported Tika routes (/pipes, /config) return 501 explicitly
    let pipes = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/compat/tika/pipes")
                .header(header::AUTHORIZATION, "Bearer compat-secret")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(pipes.status(), StatusCode::NOT_IMPLEMENTED);

    // PUT /compat/tika/tika returns text/plain or escaped text/html
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let docx = std::fs::read(root.join("fixtures/legal/09_master_service_agreement.docx")).unwrap();
    let put_tika = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri("/compat/tika/tika")
                .header(header::AUTHORIZATION, "Bearer compat-secret")
                .header(header::ACCEPT, "text/plain")
                .body(axum::body::Body::from(docx.clone()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(put_tika.status(), StatusCode::OK);
    assert!(
        put_tika
            .headers()
            .get("x-boundparse-compat")
            .and_then(|v| v.to_str().ok())
            == Some("tika-3.3-subset")
    );
    let txt_bytes = axum::body::to_bytes(put_tika.into_body(), 1024 * 1024)
        .await
        .unwrap();
    assert!(String::from_utf8_lossy(&txt_bytes).contains("Scope of Services"));

    // PUT /compat/tika/meta returns JSON metadata with dc:title
    let put_meta = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri("/compat/tika/meta")
                .header(header::AUTHORIZATION, "Bearer compat-secret")
                .body(axum::body::Body::from(docx))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(put_meta.status(), StatusCode::OK);
    let meta_bytes = axum::body::to_bytes(put_meta.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let meta_json: serde_json::Value = serde_json::from_slice(&meta_bytes).unwrap();
    assert_eq!(meta_json["dc:title"], "Master Service Agreement");

    // PUT /compat/tika/rmeta/text on recursive EML returns [root, child]
    let eml = std::fs::read(root.join("fixtures/legal/15_counsel_correspondence.eml")).unwrap();
    let put_rmeta = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri("/compat/tika/rmeta/text")
                .header(header::AUTHORIZATION, "Bearer compat-secret")
                .body(axum::body::Body::from(eml))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(put_rmeta.status(), StatusCode::OK);
    let rmeta_bytes = axum::body::to_bytes(put_rmeta.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let rmeta_arr: Vec<serde_json::Value> = serde_json::from_slice(&rmeta_bytes).unwrap();
    assert_eq!(rmeta_arr.len(), 2);
    assert!(
        rmeta_arr[0]["X-TIKA:content"]
            .as_str()
            .unwrap()
            .contains("enclosed plain text exhibit notice")
    );
    assert!(
        rmeta_arr[1]["X-TIKA:content"]
            .as_str()
            .unwrap()
            .contains("Attached evidence item 42")
    );
}

#[tokio::test]
async fn differential_check_against_pinned_tika_3_3_3_and_root_aliases() {
    // Optional root aliases verified
    let alias_app = app_with_compat(true, None);
    let det = alias_app
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri("/detect/stream")
                .header("content-disposition", "attachment; filename=\"doc.md\"")
                .body(axum::body::Body::from("# Hello\n\n- a\n"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(det.status(), StatusCode::OK);
    let det_bytes = axum::body::to_bytes(det.into_body(), 4096).await.unwrap();
    assert_eq!(String::from_utf8_lossy(&det_bytes).trim(), "text/markdown");

    // Run live differential test against /tmp/boundparse-m0-harness/tika-app-3.3.3.jar when present
    let tika_jar = Path::new("/tmp/boundparse-m0-harness/tika-app-3.3.3.jar");
    if !tika_jar.is_file() {
        return;
    }

    let app = app_with_compat(false, None);
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for rel in [
        "fixtures/legal/09_master_service_agreement.docx",
        "fixtures/legal/12_compliance_memo.pdf",
        "fixtures/legal/15_counsel_correspondence.eml",
    ] {
        let abs = root.join(rel);
        let bytes = std::fs::read(&abs).unwrap();

        let bp_det = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::PUT)
                    .uri("/compat/tika/detect/stream")
                    .header(
                        "content-disposition",
                        format!(
                            "attachment; filename=\"{}\"",
                            abs.file_name().unwrap().to_string_lossy()
                        ),
                    )
                    .body(axum::body::Body::from(bytes))
                    .unwrap(),
            )
            .await
            .unwrap();
        let bp_mime = String::from_utf8_lossy(
            &axum::body::to_bytes(bp_det.into_body(), 4096)
                .await
                .unwrap(),
        )
        .trim()
        .to_string();

        let java_out = std::process::Command::new("java")
            .args([
                "-jar",
                tika_jar.to_str().unwrap(),
                "--detect",
                abs.to_str().unwrap(),
            ])
            .output()
            .expect("run tika 3.3.3 detect");
        assert!(java_out.status.success());
        let tika_mime = String::from_utf8_lossy(&java_out.stdout).trim().to_string();
        assert_eq!(bp_mime, tika_mime, "MIME differential mismatch on {rel}");
    }
}
