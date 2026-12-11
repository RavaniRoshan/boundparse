//! BoundParse HTTP server with bearer auth, CSRF guards, bounded queue, OpenAPI, and Tika compat mount.
#![forbid(unsafe_code)]

pub mod openapi;
pub mod tika_compat;

use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use boundparse_console::{CONSOLE_CSP, resolve_console_asset};
use boundparse_model::{
    Completeness, ExtractOptions, InputRef, LimitsOverride, PolicyMode, SCHEMA_VERSION_V1,
};
use boundparse_normalize::{render_markdown, render_text};
use boundparse_policy::{BoundParseConfig, CapabilityMatrix, IsolationProfile, Limits};
use boundparse_sdk::{Engine, ExtractionError};
use http::{HeaderMap, HeaderValue, Method, Request, StatusCode, header};
use openapi::{ApiErrorEnvelope, HealthPayload, generate_openapi_json};
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use subtle::ConstantTimeEq;
use thiserror::Error;
use tokio::net::TcpListener;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

#[derive(Debug, Error)]
pub enum ServerError {
    #[error("invalid server configuration: {0}")]
    Config(String),
    #[error("required hardened isolation unavailable: {0}")]
    IsolationUnavailable(String),
    #[error("server I/O error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Default)]
pub struct ServerMetrics {
    pub jobs_total: AtomicU64,
    pub jobs_inflight: AtomicUsize,
    pub jobs_queued: AtomicUsize,
    pub jobs_rejected_queue_total: AtomicU64,
    pub jobs_failed_total: AtomicU64,
}

#[derive(Clone)]
pub struct AppState {
    pub config: BoundParseConfig,
    pub engine: Arc<Engine>,
    pub bearer_token: Option<String>,
    pub require_hardened: bool,
    pub bind_addr: SocketAddr,
    pub metrics: Arc<ServerMetrics>,
    pub worker_permits: Arc<Semaphore>,
    pub max_queue_depth: usize,
    pub next_req_id: Arc<AtomicU64>,
}

/// Return checked-in OpenAPI JSON specification string.
pub fn openapi_json() -> String {
    generate_openapi_json()
}

/// Validate operator policy and construct immutable shared HTTP server state (fails closed).
pub fn build_state(
    config: &BoundParseConfig,
    engine: Arc<Engine>,
    require_hardened: bool,
) -> Result<AppState, ServerError> {
    if config.isolation == IsolationProfile::InProcessTrusted {
        return Err(ServerError::Config(
            "server mode refuses InProcessTrusted isolation for untrusted requests".to_string(),
        ));
    }

    let bind_addr: SocketAddr = config.server.bind.parse().map_err(|e| {
        ServerError::Config(format!(
            "invalid bind address '{}': {e}",
            config.server.bind
        ))
    })?;

    let token = config
        .server
        .bearer_token
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);

    if !bind_addr.ip().is_loopback() && token.is_none() {
        return Err(ServerError::Config(format!(
            "non-loopback bind '{}' requires server.bearer_token to be configured",
            bind_addr
        )));
    }

    let must_harden = require_hardened || config.isolation == IsolationProfile::Hardened;
    if must_harden {
        let caps = CapabilityMatrix::probe_current_host();
        if !caps.supports_hardened() {
            return Err(ServerError::IsolationUnavailable(caps.details.join("; ")));
        }
    }

    let max_active = config.limits.max_active_workers.max(1);
    let max_queue = config.limits.max_queue_depth.max(1);

    Ok(AppState {
        config: config.clone(),
        engine,
        bearer_token: token,
        require_hardened: must_harden,
        bind_addr,
        metrics: Arc::new(ServerMetrics::default()),
        worker_permits: Arc::new(Semaphore::new(max_active)),
        max_queue_depth: max_queue,
        next_req_id: Arc::new(AtomicU64::new(1)),
    })
}

/// Construct Axum HTTP router with auth/CSRF middleware, strict body caps, API, metrics, and console routes.
pub fn build_router(state: AppState) -> Router {
    let max_body = (state.config.limits.max_input_bytes as usize).saturating_add(4096);

    let mut protected_api = Router::new()
        .route("/v1/detect", post(handle_detect))
        .route("/v1/extract", post(handle_extract))
        .route("/v1/formats", get(handle_formats))
        .route("/v1/capabilities", get(handle_capabilities))
        .route("/metrics", get(handle_metrics));
    protected_api = tika_compat::mount_compat_routes(protected_api, &state);
    let protected_api = protected_api
        .layer(middleware::from_fn_with_state(
            state.clone(),
            csrf_origin_guard,
        ))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            bearer_auth_guard,
        ));

    let public = Router::new()
        .route("/health/live", get(handle_health_live))
        .route("/health/ready", get(handle_health_ready))
        .route("/openapi.json", get(handle_openapi))
        .route("/console", get(handle_console_root))
        .route("/console/", get(handle_console_root))
        .route("/console/{*path}", get(handle_console_asset));

    Router::new()
        .merge(public)
        .merge(protected_api)
        .layer(DefaultBodyLimit::max(max_body))
        .with_state(state)
}

/// Bind TCP listener and serve HTTP requests with graceful shutdown on Ctrl-C.
pub async fn serve(
    config: BoundParseConfig,
    engine: Arc<Engine>,
    bind_override: Option<&str>,
    require_hardened: bool,
) -> Result<(), ServerError> {
    let mut eff = config;
    if let Some(b) = bind_override {
        eff.server.bind = b.to_string();
    }
    let state = build_state(&eff, engine, require_hardened)?;
    let addr = state.bind_addr;
    let router = build_router(state);

    let listener = TcpListener::bind(addr).await?;
    tracing::info!("boundparse HTTP server listening on {}", addr);
    axum::serve(listener, router)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
            tracing::info!("shutdown signal received; draining connections");
        })
        .await?;
    Ok(())
}

async fn bearer_auth_guard(
    State(state): State<AppState>,
    req: Request<Body>,
    next: Next,
) -> Response {
    let Some(expected) = state.bearer_token.as_deref() else {
        return next.run(req).await;
    };
    let req_id = format!("req-{}", state.next_req_id.fetch_add(1, Ordering::Relaxed));
    let auth = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "));

    let authorized = auth.is_some_and(|provided| ct_eq_secret(expected, provided));
    if !authorized {
        return api_error(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "missing or invalid bearer token",
            &req_id,
            false,
        );
    }
    next.run(req).await
}

async fn csrf_origin_guard(
    State(state): State<AppState>,
    req: Request<Body>,
    next: Next,
) -> Response {
    if !matches!(
        *req.method(),
        Method::POST | Method::PUT | Method::DELETE | Method::PATCH
    ) {
        return next.run(req).await;
    }
    let req_id = format!("req-{}", state.next_req_id.fetch_add(1, Ordering::Relaxed));
    if let Some(sec_site) = req
        .headers()
        .get("sec-fetch-site")
        .and_then(|v| v.to_str().ok())
        && sec_site.eq_ignore_ascii_case("cross-site")
    {
        return api_error(
            StatusCode::FORBIDDEN,
            "csrf_origin_rejected",
            "cross-site fetch rejected",
            &req_id,
            false,
        );
    }

    if let Some(origin) = req
        .headers()
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
    {
        let host = req
            .headers()
            .get(header::HOST)
            .and_then(|v| v.to_str().ok());
        let allowed = is_allowed_origin(origin, host, &state.config.server.allowed_origins);
        if !allowed {
            return api_error(
                StatusCode::FORBIDDEN,
                "csrf_origin_rejected",
                "cross-origin request blocked by server policy",
                &req_id,
                false,
            );
        }
    }
    next.run(req).await
}

fn is_allowed_origin(origin: &str, host: Option<&str>, allowlist: &[String]) -> bool {
    if allowlist.iter().any(|o| o == origin) {
        return true;
    }
    if let Some(h) = host {
        let http_match = format!("http://{h}");
        let https_match = format!("https://{h}");
        if origin == http_match || origin == https_match {
            return true;
        }
    }
    false
}

fn ct_eq_secret(expected: &str, provided: &str) -> bool {
    let eb = expected.as_bytes();
    let pb = provided.as_bytes();
    let max_len = eb.len().max(pb.len());
    let mut acc = (eb.len() as u64).ct_eq(&(pb.len() as u64));
    for i in 0..max_len {
        let a = *eb.get(i).unwrap_or(&0);
        let b = *pb.get(i).unwrap_or(&0);
        acc &= a.ct_eq(&b);
    }
    acc.into()
}

pub(crate) fn api_error(
    status: StatusCode,
    code: &str,
    message: &str,
    req_id: &str,
    retriable: bool,
) -> Response {
    (
        status,
        Json(ApiErrorEnvelope {
            code: code.to_string(),
            message: message.to_string(),
            request_id: req_id.to_string(),
            retriable,
        }),
    )
        .into_response()
}

pub(crate) struct DropCancel(pub(crate) Arc<AtomicBool>);
impl Drop for DropCancel {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

struct QueueGuard<'a> {
    metrics: &'a ServerMetrics,
}
impl Drop for QueueGuard<'_> {
    fn drop(&mut self) {
        self.metrics.jobs_queued.fetch_sub(1, Ordering::AcqRel);
    }
}

pub(crate) struct InflightGuard<'a> {
    pub(crate) metrics: &'a ServerMetrics,
}
impl Drop for InflightGuard<'_> {
    fn drop(&mut self) {
        self.metrics.jobs_inflight.fetch_sub(1, Ordering::AcqRel);
    }
}

pub(crate) async fn acquire_queue_slot(
    state: &AppState,
    req_id: &str,
) -> Result<OwnedSemaphorePermit, Response> {
    loop {
        let cur = state.metrics.jobs_queued.load(Ordering::Acquire);
        if cur >= state.max_queue_depth {
            state
                .metrics
                .jobs_rejected_queue_total
                .fetch_add(1, Ordering::Relaxed);
            return Err(api_error(
                StatusCode::TOO_MANY_REQUESTS,
                "queue_full",
                "server queue depth reached operator maximum",
                req_id,
                true,
            ));
        }
        if state
            .metrics
            .jobs_queued
            .compare_exchange_weak(cur, cur + 1, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            break;
        }
    }
    let _q_guard = QueueGuard {
        metrics: &state.metrics,
    };
    state
        .worker_permits
        .clone()
        .acquire_owned()
        .await
        .map_err(|_| {
            api_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "server_draining",
                "worker pool shutting down",
                req_id,
                true,
            )
        })
}

pub(crate) async fn read_bounded_body(
    body: Body,
    max_input_bytes: u64,
    req_id: &str,
) -> Result<Vec<u8>, Response> {
    let cap = usize::try_from(max_input_bytes).unwrap_or(usize::MAX);
    match axum::body::to_bytes(body, cap).await {
        Ok(b) => Ok(b.to_vec()),
        Err(_) => Err(api_error(
            StatusCode::PAYLOAD_TOO_LARGE,
            "payload_too_large",
            &format!("request body exceeds configured max_input_bytes ({max_input_bytes})"),
            req_id,
            false,
        )),
    }
}

pub(crate) fn reject_query_params(uri: &http::Uri, req_id: &str) -> Result<(), Response> {
    if let Some(q) = uri.query()
        && !q.is_empty()
    {
        return Err(api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "unsupported_query_parameters",
            "arbitrary path/URL query parameters are forbidden",
            req_id,
            false,
        ));
    }
    Ok(())
}

fn parse_extract_headers(
    headers: &HeaderMap,
    operator_limits: &Limits,
    default_mode: PolicyMode,
    req_id: &str,
) -> Result<(Option<String>, ExtractOptions), Response> {
    let mut filename: Option<String> = None;
    let mut mode = default_mode;
    let mut recursive = false;
    let mut include_raw_text = false;
    let mut ocr = false;
    let mut ov = LimitsOverride::default();
    let mut has_ov = false;

    for (name, val) in headers {
        let lower = name.as_str().to_ascii_lowercase();
        if !lower.starts_with("x-boundparse-") {
            continue;
        }
        let s = val.to_str().map_err(|_| {
            api_error(
                StatusCode::UNPROCESSABLE_ENTITY,
                "invalid_header",
                &format!("non-ASCII header value for '{lower}'"),
                req_id,
                false,
            )
        })?;
        match lower.as_str() {
            "x-boundparse-filename" => {
                let (sanitized, _) = boundparse_model::sanitize_display_name(s.as_bytes());
                filename = Some(sanitized);
            }
            "x-boundparse-mode" => {
                mode = match s {
                    "strict" => PolicyMode::Strict,
                    "best_effort" => PolicyMode::BestEffort,
                    "metadata_only" => PolicyMode::MetadataOnly,
                    _ => {
                        return Err(api_error(
                            StatusCode::UNPROCESSABLE_ENTITY,
                            "invalid_mode",
                            &format!("unsupported policy mode '{s}'"),
                            req_id,
                            false,
                        ));
                    }
                };
            }
            "x-boundparse-recursive" => {
                recursive = parse_bool_hdr(&lower, s, req_id)?;
            }
            "x-boundparse-raw" => {
                include_raw_text = parse_bool_hdr(&lower, s, req_id)?;
            }
            "x-boundparse-ocr" => {
                ocr = parse_bool_hdr(&lower, s, req_id)?;
            }
            "x-boundparse-max-input-bytes" => {
                ov.max_input_bytes = Some(parse_u64_hdr(&lower, s, req_id)?);
                has_ov = true;
            }
            "x-boundparse-max-decompressed-bytes" => {
                ov.max_decompressed_bytes = Some(parse_u64_hdr(&lower, s, req_id)?);
                has_ov = true;
            }
            "x-boundparse-max-output-bytes" => {
                ov.max_output_bytes = Some(parse_u64_hdr(&lower, s, req_id)?);
                has_ov = true;
            }
            "x-boundparse-max-blocks" => {
                ov.max_blocks = Some(parse_u64_hdr(&lower, s, req_id)?);
                has_ov = true;
            }
            "x-boundparse-wall-time-ms" => {
                ov.wall_time_ms = Some(parse_u64_hdr(&lower, s, req_id)?);
                has_ov = true;
            }
            _ => {
                return Err(api_error(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "unknown_option_header",
                    &format!("unsupported configuration header '{lower}'"),
                    req_id,
                    false,
                ));
            }
        }
    }

    if has_ov && let Err(e) = operator_limits.apply_override(&ov) {
        return Err(api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "limit_override_rejected",
            &e.to_string(),
            req_id,
            false,
        ));
    }

    let opts = ExtractOptions {
        mode,
        recursive,
        include_raw_text,
        ocr,
        limits: if has_ov { Some(ov) } else { None },
        include_operational: true,
        chunking: None,
    };
    Ok((filename, opts))
}

fn parse_bool_hdr(hdr: &str, val: &str, req_id: &str) -> Result<bool, Response> {
    match val {
        "true" | "1" => Ok(true),
        "false" | "0" => Ok(false),
        _ => Err(api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_header",
            &format!("expected boolean true/false for '{hdr}'"),
            req_id,
            false,
        )),
    }
}

fn parse_u64_hdr(hdr: &str, val: &str, req_id: &str) -> Result<u64, Response> {
    val.parse::<u64>().map_err(|_| {
        api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_header",
            &format!("expected positive integer for '{hdr}'"),
            req_id,
            false,
        )
    })
}

async fn handle_health_live(State(state): State<AppState>) -> Json<HealthPayload> {
    let caps = CapabilityMatrix::probe_current_host();
    Json(HealthPayload {
        status: "live".to_string(),
        hardened_supported: caps.supports_hardened() && !state.require_hardened
            || caps.supports_hardened(),
    })
}

async fn handle_health_ready(State(state): State<AppState>) -> Response {
    let caps = CapabilityMatrix::probe_current_host();
    let hardened = caps.supports_hardened();
    if state.require_hardened && !hardened {
        return api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "isolation_unavailable",
            "required hardened isolation unavailable on host",
            "health",
            false,
        );
    }
    (
        StatusCode::OK,
        Json(HealthPayload {
            status: "ready".to_string(),
            hardened_supported: hardened,
        }),
    )
        .into_response()
}

async fn handle_openapi() -> Response {
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "application/json; charset=utf-8")],
        openapi_json(),
    )
        .into_response()
}

async fn handle_formats(State(state): State<AppState>) -> Response {
    let payload = serde_json::json!({
        "schema_version": SCHEMA_VERSION_V1,
        "registry_digest": state.engine.registry_digest(),
        "formats": state.engine.supported_formats(),
    });
    Json(payload).into_response()
}

async fn handle_capabilities(State(state): State<AppState>) -> Response {
    let caps = CapabilityMatrix::probe_current_host();
    let mut v = serde_json::to_value(&caps).unwrap_or_default();
    if let Some(obj) = v.as_object_mut() {
        obj.insert(
            "supports_hardened".to_string(),
            serde_json::Value::Bool(caps.supports_hardened()),
        );
        obj.insert(
            "isolation".to_string(),
            serde_json::to_value(state.config.isolation).unwrap_or_default(),
        );
    }
    Json(v).into_response()
}

async fn handle_metrics(State(state): State<AppState>) -> Response {
    if !state.config.server.metrics_enabled {
        return StatusCode::NOT_FOUND.into_response();
    }
    let body = format!(
        "# TYPE boundparse_jobs_total counter\nboundparse_jobs_total {}\n\
         # TYPE boundparse_jobs_inflight gauge\nboundparse_jobs_inflight {}\n\
         # TYPE boundparse_jobs_queued gauge\nboundparse_jobs_queued {}\n\
         # TYPE boundparse_jobs_rejected_queue_total counter\nboundparse_jobs_rejected_queue_total {}\n\
         # TYPE boundparse_jobs_failed_total counter\nboundparse_jobs_failed_total {}\n",
        state.metrics.jobs_total.load(Ordering::Relaxed),
        state.metrics.jobs_inflight.load(Ordering::Relaxed),
        state.metrics.jobs_queued.load(Ordering::Relaxed),
        state
            .metrics
            .jobs_rejected_queue_total
            .load(Ordering::Relaxed),
        state.metrics.jobs_failed_total.load(Ordering::Relaxed),
    );
    (
        StatusCode::OK,
        [(
            header::CONTENT_TYPE,
            "text/plain; version=0.0.4; charset=utf-8",
        )],
        body,
    )
        .into_response()
}

async fn handle_detect(
    State(state): State<AppState>,
    uri: http::Uri,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let req_id = format!("det-{}", state.next_req_id.fetch_add(1, Ordering::Relaxed));
    if let Err(resp) = reject_query_params(&uri, &req_id) {
        return resp;
    }
    let filename = headers
        .get("x-boundparse-filename")
        .and_then(|v| v.to_str().ok())
        .map(|s| boundparse_model::sanitize_display_name(s.as_bytes()).0);

    let bytes = match read_bounded_body(body, state.config.limits.max_input_bytes, &req_id).await {
        Ok(b) => b,
        Err(resp) => return resp,
    };

    let engine = Arc::clone(&state.engine);
    let res = tokio::task::spawn_blocking(move || {
        engine.detect(InputRef::Bytes {
            bytes,
            filename_hint: filename,
            media_type_hint: None,
        })
    })
    .await;

    match res {
        Ok(Ok((detection, diagnostics))) => Json(serde_json::json!({
            "detection": detection,
            "diagnostics": diagnostics,
        }))
        .into_response(),
        Ok(Err(e)) => map_extraction_err(e, &req_id, &state.metrics),
        Err(e) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal_error",
            &format!("worker task join failed: {e}"),
            &req_id,
            false,
        ),
    }
}

async fn handle_extract(
    State(state): State<AppState>,
    uri: http::Uri,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let req_id = format!("ext-{}", state.next_req_id.fetch_add(1, Ordering::Relaxed));
    if let Err(resp) = reject_query_params(&uri, &req_id) {
        return resp;
    }
    let (filename, opts) =
        match parse_extract_headers(&headers, &state.config.limits, state.config.mode, &req_id) {
            Ok(v) => v,
            Err(resp) => return resp,
        };

    let accept = headers
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/json")
        .to_ascii_lowercase();

    let max_body = opts
        .limits
        .as_ref()
        .and_then(|l| l.max_input_bytes)
        .unwrap_or(state.config.limits.max_input_bytes);
    let bytes = match read_bounded_body(body, max_body, &req_id).await {
        Ok(b) => b,
        Err(resp) => return resp,
    };

    let _permit = match acquire_queue_slot(&state, &req_id).await {
        Ok(p) => p,
        Err(resp) => return resp,
    };

    state.metrics.jobs_total.fetch_add(1, Ordering::Relaxed);
    state.metrics.jobs_inflight.fetch_add(1, Ordering::AcqRel);
    let _inflight_guard = InflightGuard {
        metrics: &state.metrics,
    };

    let cancel = Arc::new(AtomicBool::new(false));
    let _disconnect_cancel = DropCancel(Arc::clone(&cancel));
    let cancel_bg = Arc::clone(&cancel);
    let engine = Arc::clone(&state.engine);

    let join = tokio::task::spawn_blocking(move || {
        engine.extract_with_cancel(
            InputRef::Bytes {
                bytes,
                filename_hint: filename,
                media_type_hint: None,
            },
            &opts,
            &cancel_bg,
        )
    })
    .await;

    let ext = match join {
        Ok(Ok(ext)) => ext,
        Ok(Err(e)) => return map_extraction_err(e, &req_id, &state.metrics),
        Err(e) => {
            state
                .metrics
                .jobs_failed_total
                .fetch_add(1, Ordering::Relaxed);
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal_error",
                &format!("worker task failed: {e}"),
                &req_id,
                false,
            );
        }
    };

    tracing::info!(
        request_id = %req_id,
        media_type = %ext.document.media_type,
        sha256_prefix = %&ext.document.sha256[..12],
        "extraction finished"
    );

    match &ext.completeness {
        Completeness::Unsupported { reason } => {
            return api_error(
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "unsupported_media_type",
                reason,
                &req_id,
                false,
            );
        }
        Completeness::Failed { reason } => {
            state
                .metrics
                .jobs_failed_total
                .fetch_add(1, Ordering::Relaxed);
            let status = if reason.contains("timeout") || reason.contains("deadline") {
                StatusCode::GATEWAY_TIMEOUT
            } else {
                StatusCode::UNPROCESSABLE_ENTITY
            };
            return api_error(status, "extraction_failed", reason, &req_id, false);
        }
        Completeness::Complete | Completeness::Partial { .. } => {}
    }

    if accept.contains("text/markdown") {
        let md = render_markdown(&ext);
        return (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "text/markdown; charset=utf-8")],
            md,
        )
            .into_response();
    }
    if accept.contains("text/plain") {
        let txt = render_text(&ext);
        return (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
            txt,
        )
            .into_response();
    }

    let mut resp = Json(ext).into_response();
    if let Ok(hv) = HeaderValue::from_str(&req_id) {
        resp.headers_mut().insert("x-boundparse-request-id", hv);
    }
    resp
}

pub(crate) fn map_extraction_err(
    err: ExtractionError,
    req_id: &str,
    metrics: &ServerMetrics,
) -> Response {
    metrics.jobs_failed_total.fetch_add(1, Ordering::Relaxed);
    match err {
        ExtractionError::Input(boundparse_source::SourceError::InputTooLarge { .. }) => api_error(
            StatusCode::PAYLOAD_TOO_LARGE,
            "payload_too_large",
            &err.to_string(),
            req_id,
            false,
        ),
        ExtractionError::Budget(boundparse_policy::BudgetError::Timeout { .. }) => api_error(
            StatusCode::GATEWAY_TIMEOUT,
            "deadline_exceeded",
            &err.to_string(),
            req_id,
            true,
        ),
        ExtractionError::QueueFull => api_error(
            StatusCode::TOO_MANY_REQUESTS,
            "queue_full",
            "worker queue full",
            req_id,
            true,
        ),
        ExtractionError::IsolationUnavailable => api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "isolation_unavailable",
            &err.to_string(),
            req_id,
            false,
        ),
        ExtractionError::Unsupported(_) => api_error(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported_media_type",
            &err.to_string(),
            req_id,
            false,
        ),
        ExtractionError::Policy(_)
        | ExtractionError::SecurityPolicy(_)
        | ExtractionError::Parse(_)
        | ExtractionError::Budget(_) => api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "unprocessable_document",
            &err.to_string(),
            req_id,
            false,
        ),
        ExtractionError::Input(_)
        | ExtractionError::Detect(_)
        | ExtractionError::Worker(_)
        | ExtractionError::Cache(_)
        | ExtractionError::Model(_) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal_error",
            &err.to_string(),
            req_id,
            false,
        ),
    }
}

async fn handle_console_root() -> Response {
    serve_console_subpath("")
}

async fn handle_console_asset(Path(path): Path<String>) -> Response {
    serve_console_subpath(&path)
}

fn serve_console_subpath(subpath: &str) -> Response {
    let Some(asset) = resolve_console_asset(subpath) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mut resp = Response::new(Body::from(asset.body));
    *resp.status_mut() = StatusCode::OK;
    if let Ok(ct) = HeaderValue::from_str(asset.content_type) {
        resp.headers_mut().insert(header::CONTENT_TYPE, ct);
    }
    if let Ok(csp) = HeaderValue::from_str(CONSOLE_CSP) {
        resp.headers_mut().insert("content-security-policy", csp);
    }
    resp.headers_mut().insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    resp.headers_mut()
        .insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    resp.headers_mut().insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    resp
}
