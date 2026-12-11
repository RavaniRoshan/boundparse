use serde::Serialize;
use utoipa::{OpenApi, ToSchema};

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ApiErrorEnvelope {
    pub code: String,
    pub message: String,
    pub request_id: String,
    pub retriable: bool,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct HealthPayload {
    pub status: String,
    pub hardened_supported: bool,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct DetectApiPayload {
    pub detection: serde_json::Value,
    pub diagnostics: Vec<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct FormatsApiPayload {
    pub schema_version: String,
    pub registry_digest: String,
    pub formats: Vec<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct CapabilitiesApiPayload {
    pub platform: String,
    pub supports_hardened: bool,
    pub scrubbed_env: String,
    pub watchdog_tree_kill: String,
    pub rlimit_memory_cap: String,
    pub cgroup_v2_memory_cap: String,
    pub network_namespace: String,
    pub filesystem_jail: String,
    pub syscall_filter: String,
    pub cooperative_budget: String,
    pub isolation: String,
    pub details: Vec<String>,
}

#[utoipa::path(
    get,
    path = "/health/live",
    responses((status = 200, description = "Service is live", body = HealthPayload))
)]
#[allow(dead_code)]
fn doc_health_live() {}

#[utoipa::path(
    get,
    path = "/health/ready",
    responses(
        (status = 200, description = "Service is ready", body = HealthPayload),
        (status = 503, description = "Required hardened isolation unavailable", body = ApiErrorEnvelope)
    )
)]
#[allow(dead_code)]
fn doc_health_ready() {}

#[utoipa::path(
    get,
    path = "/v1/formats",
    responses((status = 200, description = "Compiled format adapters", body = FormatsApiPayload))
)]
#[allow(dead_code)]
fn doc_formats() {}

#[utoipa::path(
    get,
    path = "/v1/capabilities",
    responses((status = 200, description = "Host isolation capabilities", body = CapabilitiesApiPayload))
)]
#[allow(dead_code)]
fn doc_capabilities() {}

#[utoipa::path(
    post,
    path = "/v1/detect",
    request_body(content = Vec<u8>, content_type = "application/octet-stream"),
    params(
        ("X-BoundParse-Filename" = Option<String>, Header, description = "Optional filename hint")
    ),
    responses(
        (status = 200, description = "Media type detection signals", body = DetectApiPayload),
        (status = 401, description = "Unauthorized", body = ApiErrorEnvelope),
        (status = 403, description = "Cross-origin rejected", body = ApiErrorEnvelope),
        (status = 413, description = "Payload exceeds limit", body = ApiErrorEnvelope),
        (status = 422, description = "Invalid request options", body = ApiErrorEnvelope)
    )
)]
#[allow(dead_code)]
fn doc_detect() {}

#[utoipa::path(
    post,
    path = "/v1/extract",
    request_body(content = Vec<u8>, content_type = "application/octet-stream"),
    params(
        ("X-BoundParse-Filename" = Option<String>, Header, description = "Optional filename hint"),
        ("X-BoundParse-Mode" = Option<String>, Header, description = "strict | best_effort | metadata_only"),
        ("X-BoundParse-Recursive" = Option<String>, Header, description = "true | false"),
        ("X-BoundParse-Raw" = Option<String>, Header, description = "true | false")
    ),
    responses(
        (status = 200, description = "Extraction result JSON or rendered text/markdown", body = serde_json::Value),
        (status = 401, description = "Unauthorized", body = ApiErrorEnvelope),
        (status = 403, description = "Cross-origin rejected", body = ApiErrorEnvelope),
        (status = 413, description = "Payload exceeds limit", body = ApiErrorEnvelope),
        (status = 415, description = "Unsupported media type or encrypted document", body = ApiErrorEnvelope),
        (status = 422, description = "Parse failure or invalid options", body = ApiErrorEnvelope),
        (status = 429, description = "Queue full", body = ApiErrorEnvelope),
        (status = 503, description = "Required isolation unavailable", body = ApiErrorEnvelope),
        (status = 504, description = "Wall time limit exceeded", body = ApiErrorEnvelope)
    )
)]
#[allow(dead_code)]
fn doc_extract() {}

#[derive(OpenApi)]
#[openapi(
    info(
        title = "BoundParse HTTP API",
        version = "1.0.0",
        description = "Trustworthy bounded document detection and extraction service"
    ),
    paths(
        doc_health_live,
        doc_health_ready,
        doc_formats,
        doc_capabilities,
        doc_detect,
        doc_extract
    ),
    components(schemas(
        ApiErrorEnvelope,
        HealthPayload,
        DetectApiPayload,
        FormatsApiPayload,
        CapabilitiesApiPayload
    ))
)]
pub struct ApiDoc;

pub fn generate_openapi_json() -> String {
    ApiDoc::openapi()
        .to_pretty_json()
        .unwrap_or_else(|_| "{}".to_string())
}
