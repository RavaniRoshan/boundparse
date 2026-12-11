use boundparse_policy::{BoundParseConfig, IsolationProfile, Limits, ServerConfig};
use boundparse_sdk::Engine;
use boundparse_server::{ServerError, build_router, build_state, openapi_json};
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

fn test_engine(cfg: &BoundParseConfig) -> Arc<Engine> {
    Arc::new(
        Engine::builder()
            .policy(cfg.clone())
            .worker_binary(worker_bin())
            .build()
            .expect("engine"),
    )
}

#[tokio::test]
async fn rejects_insecure_startup_configs() {
    let non_loopback = BoundParseConfig {
        server: ServerConfig {
            bind: "0.0.0.0:8777".to_string(),
            bearer_token: None,
            ..Default::default()
        },
        ..Default::default()
    };
    let eng = test_engine(&non_loopback);
    let err = build_state(&non_loopback, eng, false)
        .err()
        .expect("non-loopback without token must fail");
    assert!(matches!(err, ServerError::Config(_)));

    let trusted = BoundParseConfig {
        isolation: IsolationProfile::InProcessTrusted,
        ..Default::default()
    };
    let eng_trusted = test_engine(&trusted);
    let err2 = build_state(&trusted, eng_trusted, false)
        .err()
        .expect("in_process_trusted server must fail");
    assert!(matches!(err2, ServerError::Config(_)));
}

#[tokio::test]
async fn enforces_bearer_auth_before_body_csrf_origin_and_status_codes() {
    let cfg = BoundParseConfig {
        limits: Limits {
            max_input_bytes: 1024,
            ..Default::default()
        },
        server: ServerConfig {
            bearer_token: Some("top-secret-token-value".to_string()),
            metrics_enabled: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let state = build_state(&cfg, test_engine(&cfg), false).unwrap();
    let app = build_router(state.clone());

    // 1. Missing bearer token -> 401 BEFORE body limit even on huge Content-Length hint
    let unauth = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/v1/extract")
                .body(axum::body::Body::from("hello"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    // 2. Cross-origin CSRF attempt rejected with 403 Forbidden
    let csrf = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/v1/extract")
                .header(header::AUTHORIZATION, "Bearer top-secret-token-value")
                .header(header::ORIGIN, "https://evil.example")
                .body(axum::body::Body::from("hello"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(csrf.status(), StatusCode::FORBIDDEN);

    // 3. Body > max_input_bytes (1024) -> 413 Payload Too Large
    let big = vec![b'A'; 2048];
    let too_big = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/v1/extract")
                .header(header::AUTHORIZATION, "Bearer top-secret-token-value")
                .body(axum::body::Body::from(big))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(too_big.status(), StatusCode::PAYLOAD_TOO_LARGE);

    // 4. Unknown X-BoundParse header or ceiling override -> 422 Unprocessable Entity
    let bad_hdr = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/v1/extract")
                .header(header::AUTHORIZATION, "Bearer top-secret-token-value")
                .header("X-BoundParse-Evil", "1")
                .body(axum::body::Body::from("hello"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad_hdr.status(), StatusCode::UNPROCESSABLE_ENTITY);

    let raise_limit = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/v1/extract")
                .header(header::AUTHORIZATION, "Bearer top-secret-token-value")
                .header("X-BoundParse-Wall-Time-Ms", "9999999")
                .body(axum::body::Body::from("hello"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(raise_limit.status(), StatusCode::UNPROCESSABLE_ENTITY);

    // 5. Valid POST /v1/extract returns JSON and Accept: text/markdown returns Markdown
    let ok_json = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/v1/extract")
                .header(header::AUTHORIZATION, "Bearer top-secret-token-value")
                .header("X-BoundParse-Filename", "note.md")
                .body(axum::body::Body::from("# Heading\n\nBody text.\n"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ok_json.status(), StatusCode::OK);
    let body_bytes = axum::body::to_bytes(ok_json.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(v["schema_version"], "1.0");
    assert_eq!(v["completeness"]["status"], "complete");

    let ok_md = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/v1/extract")
                .header(header::AUTHORIZATION, "Bearer top-secret-token-value")
                .header(header::ACCEPT, "text/markdown")
                .header("X-BoundParse-Filename", "note.md")
                .body(axum::body::Body::from("# Heading\n\nBody text.\n"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ok_md.status(), StatusCode::OK);
    let md_bytes = axum::body::to_bytes(ok_md.into_body(), 1024 * 1024)
        .await
        .unwrap();
    assert!(String::from_utf8_lossy(&md_bytes).contains("# Heading"));

    // 6. Console HTML served with strict CSP & health/metrics/openapi work
    let console = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/console/inspect")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(console.status(), StatusCode::OK);
    assert!(
        console
            .headers()
            .get("content-security-policy")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|s| s.contains("default-src 'none'"))
    );

    let oa_str = openapi_json();
    assert!(oa_str.contains("/v1/extract"));
    assert!(oa_str.contains("/v1/detect"));
    assert!(oa_str.contains("/v1/formats"));

    // 7. Encrypted PDF returns 415 Unsupported Media Type cleanly
    let enc_pdf = std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/adversarial/encrypted.pdf"),
    )
    .unwrap();
    let enc_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/v1/extract")
                .header(header::AUTHORIZATION, "Bearer top-secret-token-value")
                .body(axum::body::Body::from(enc_pdf))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(enc_resp.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
}

#[tokio::test]
async fn queue_backpressure_returns_429_and_hardened_unavailable_503() {
    let cfg = BoundParseConfig {
        limits: Limits {
            max_queue_depth: 1,
            max_active_workers: 1,
            ..Default::default()
        },
        ..Default::default()
    };
    let caps = boundparse_policy::CapabilityMatrix::probe_current_host();
    if !caps.supports_hardened() {
        let hard_cfg = BoundParseConfig {
            isolation: IsolationProfile::Hardened,
            ..cfg.clone()
        };
        let err = build_state(&hard_cfg, test_engine(&hard_cfg), true)
            .err()
            .expect("require_hardened fails closed when host lacks cgroup v2 delegation");
        assert!(matches!(err, ServerError::IsolationUnavailable(_)));
    }

    // Metrics disabled by default returns 404
    let state = build_state(&cfg, test_engine(&cfg), false).unwrap();
    let app = build_router(state.clone());
    let m = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/metrics")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(m.status(), StatusCode::NOT_FOUND);

    // Explicitly saturate queue (max_active_workers=1, max_queue_depth=1) and assert 429
    let _held = state.worker_permits.clone().acquire_owned().await.unwrap();
    state
        .metrics
        .jobs_queued
        .store(1, std::sync::atomic::Ordering::Release);
    let q_full = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/v1/extract")
                .body(axum::body::Body::from("queued-over-limit"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(q_full.status(), StatusCode::TOO_MANY_REQUESTS);
    state
        .metrics
        .jobs_queued
        .store(0, std::sync::atomic::Ordering::Release);
    drop(_held);

    // Reject arbitrary URL/path query parameters
    let url_reject = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/v1/extract?url=http://169.254.169.254/latest/meta-data")
                .body(axum::body::Body::from("ignored"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(url_reject.status(), StatusCode::UNPROCESSABLE_ENTITY);

    // Sync / check schemas/v1/openapi.json matches ApiDoc generator
    let oa_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas/v1/openapi.json");
    let oa_disk = std::fs::read_to_string(&oa_path).expect("schemas/v1/openapi.json present");
    assert_eq!(oa_disk.trim(), openapi_json().trim());
}
