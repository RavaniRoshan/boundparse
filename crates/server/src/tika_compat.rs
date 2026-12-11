use crate::{
    AppState, DropCancel, InflightGuard, acquire_queue_slot, api_error, map_extraction_err,
    read_bounded_body, reject_query_params,
};
use axum::body::Body;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, put};
use axum::{Json, Router};
use boundparse_model::{
    Completeness, Document, ExtractOptions, InputRef, MetadataEntry, PolicyMode,
};
use boundparse_normalize::{render_doc_text, render_html, render_markdown, render_text};
use http::{HeaderMap, HeaderValue, StatusCode, header};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub(crate) fn mount_compat_routes(
    mut protected: Router<AppState>,
    state: &AppState,
) -> Router<AppState> {
    if !state.config.server.compat_tika_enabled {
        return protected;
    }

    let routes = Router::new()
        .route("/tika", put(compat_tika))
        .route("/meta", put(compat_meta))
        .route("/rmeta/text", put(compat_rmeta_text))
        .route("/detect/stream", put(compat_detect_stream))
        .route("/version", get(compat_version))
        .route("/parsers/details", get(compat_parsers_details))
        .route("/pipes", any(compat_unsupported))
        .route("/async", any(compat_unsupported))
        .route("/config", any(compat_unsupported))
        .route("/tika/{*rest}", any(compat_unsupported));

    protected = protected.nest("/compat/tika", routes.clone());
    if state.config.server.compat_root_aliases {
        protected = protected.merge(routes);
    }
    protected
}

fn attach_honest_headers(resp: &mut Response, completeness: &str) {
    let engine = format!("BoundParse/{}", env!("CARGO_PKG_VERSION"));
    if let Ok(v) = HeaderValue::from_str(&engine) {
        resp.headers_mut().insert("x-boundparse-engine", v);
    }
    resp.headers_mut().insert(
        "x-boundparse-compat",
        HeaderValue::from_static("tika-3.3-subset"),
    );
    if let Ok(v) = HeaderValue::from_str(completeness) {
        resp.headers_mut().insert("x-boundparse-completeness", v);
    }
}

fn filename_from_headers(headers: &HeaderMap) -> Option<String> {
    if let Some(raw) = headers
        .get("x-boundparse-filename")
        .and_then(|v| v.to_str().ok())
    {
        return Some(boundparse_model::sanitize_display_name(raw.as_bytes()).0);
    }
    if let Some(disp) = headers
        .get(header::CONTENT_DISPOSITION)
        .and_then(|v| v.to_str().ok())
    {
        for part in disp.split(';') {
            let trimmed = part.trim();
            if let Some(val) = trimmed
                .strip_prefix("filename=")
                .or_else(|| trimmed.strip_prefix("FILENAME="))
            {
                let unquoted = val.trim_matches('"').trim_matches('\'');
                return Some(boundparse_model::sanitize_display_name(unquoted.as_bytes()).0);
            }
        }
    }
    None
}

async fn compat_version() -> Response {
    let body = format!(
        "BoundParse {} (compat=tika-3.3-subset; not Apache Tika)\n",
        env!("CARGO_PKG_VERSION")
    );
    let mut resp = (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        body,
    )
        .into_response();
    attach_honest_headers(&mut resp, "complete");
    resp
}

async fn compat_parsers_details(State(state): State<AppState>) -> Response {
    let payload = serde_json::json!({
        "engine": "BoundParse",
        "compat": "tika-3.3-subset",
        "note": "Independent Rust-native compiled adapters (no JVM parsers)",
        "adapters": state.engine.supported_formats(),
    });
    let mut resp = Json(payload).into_response();
    attach_honest_headers(&mut resp, "complete");
    resp
}

async fn compat_unsupported() -> Response {
    api_error(
        StatusCode::NOT_IMPLEMENTED,
        "compat_route_unsupported",
        "upstream Tika /pipes, /async, and dynamic parser /config routes are not supported",
        "compat",
        false,
    )
}

async fn compat_detect_stream(
    State(state): State<AppState>,
    uri: http::Uri,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let req_id = format!(
        "tika-det-{}",
        state.next_req_id.fetch_add(1, Ordering::Relaxed)
    );
    if let Err(resp) = reject_query_params(&uri, &req_id) {
        return resp;
    }
    let filename = filename_from_headers(&headers);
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
        Ok(Ok((det, _))) => {
            let mut resp = (
                StatusCode::OK,
                [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
                det.mime,
            )
                .into_response();
            attach_honest_headers(&mut resp, "complete");
            resp
        }
        Ok(Err(e)) => map_extraction_err(e, &req_id, &state.metrics),
        Err(e) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal_error",
            &format!("compat detect task failed: {e}"),
            &req_id,
            false,
        ),
    }
}

async fn compat_tika(
    State(state): State<AppState>,
    uri: http::Uri,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let accept = headers
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("text/plain")
        .to_ascii_lowercase();

    let (ext, req_id) =
        match run_compat_extract(&state, &uri, &headers, body, PolicyMode::BestEffort, false).await
        {
            Ok(v) => v,
            Err(resp) => return resp,
        };
    let comp = completeness_str(&ext.completeness);

    let (ctype, rendered) = if accept.contains("text/html") {
        ("text/html; charset=utf-8", render_html(&ext))
    } else if accept.contains("text/markdown") {
        ("text/markdown; charset=utf-8", render_markdown(&ext))
    } else {
        ("text/plain; charset=utf-8", render_text(&ext))
    };

    let mut resp = (StatusCode::OK, [(header::CONTENT_TYPE, ctype)], rendered).into_response();
    if let Ok(hv) = HeaderValue::from_str(&req_id) {
        resp.headers_mut().insert("x-boundparse-request-id", hv);
    }
    attach_honest_headers(&mut resp, &comp);
    resp
}

async fn compat_meta(
    State(state): State<AppState>,
    uri: http::Uri,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let (ext, _) = match run_compat_extract(
        &state,
        &uri,
        &headers,
        body,
        PolicyMode::MetadataOnly,
        false,
    )
    .await
    {
        Ok(v) => v,
        Err(resp) => return resp,
    };
    let comp = completeness_str(&ext.completeness);
    let mut map = map_doc_metadata(&ext.document, None);
    map.insert(
        "X-BoundParse-Completeness".to_string(),
        Value::String(comp.clone()),
    );
    let mut resp = Json(Value::Object(map)).into_response();
    attach_honest_headers(&mut resp, &comp);
    resp
}

async fn compat_rmeta_text(
    State(state): State<AppState>,
    uri: http::Uri,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let (ext, _) = match run_compat_extract(
        &state,
        &uri,
        &headers,
        body,
        PolicyMode::BestEffort,
        true,
    )
    .await
    {
        Ok(v) => v,
        Err(resp) => return resp,
    };
    let comp = completeness_str(&ext.completeness);
    let mut entries = Vec::new();

    let mut root_txt = String::new();
    render_doc_text(&ext.document, &mut root_txt);
    let mut root_obj = map_doc_metadata(&ext.document, Some(root_txt));
    root_obj.insert(
        "X-BoundParse-Completeness".to_string(),
        Value::String(comp.clone()),
    );
    entries.push(Value::Object(root_obj));

    for emb in &ext.embedded {
        let mut child_map = if let Some(doc) = &emb.document {
            let mut ctxt = String::new();
            render_doc_text(doc, &mut ctxt);
            map_doc_metadata(doc, Some(ctxt))
        } else {
            let mut m = Map::new();
            m.insert(
                "Content-Type".to_string(),
                Value::String(
                    emb.media_type
                        .clone()
                        .unwrap_or_else(|| "application/octet-stream".to_string()),
                ),
            );
            m
        };
        child_map.insert(
            "X-TIKA:embedded_resource_path".to_string(),
            Value::String(format!("/{}", emb.sanitized_name)),
        );
        child_map.insert(
            "X-BoundParse-Embedded-State".to_string(),
            serde_json::to_value(emb.state).unwrap_or(Value::Null),
        );
        if let Some(r) = &emb.reason {
            child_map.insert(
                "X-BoundParse-Embedded-Reason".to_string(),
                Value::String(r.clone()),
            );
        }
        entries.push(Value::Object(child_map));
    }

    let mut resp = Json(entries).into_response();
    attach_honest_headers(&mut resp, &comp);
    resp
}

async fn run_compat_extract(
    state: &AppState,
    uri: &http::Uri,
    headers: &HeaderMap,
    body: Body,
    mode: PolicyMode,
    recursive: bool,
) -> Result<(boundparse_model::Extraction, String), Response> {
    let req_id = format!(
        "tika-ext-{}",
        state.next_req_id.fetch_add(1, Ordering::Relaxed)
    );
    reject_query_params(uri, &req_id)?;
    let filename = filename_from_headers(headers);
    let bytes = read_bounded_body(body, state.config.limits.max_input_bytes, &req_id).await?;
    let _permit = acquire_queue_slot(state, &req_id).await?;

    state.metrics.jobs_total.fetch_add(1, Ordering::Relaxed);
    state.metrics.jobs_inflight.fetch_add(1, Ordering::AcqRel);
    let _inflight = InflightGuard {
        metrics: &state.metrics,
    };

    let cancel = Arc::new(AtomicBool::new(false));
    let _drop_cancel = DropCancel(Arc::clone(&cancel));
    let cancel_bg = Arc::clone(&cancel);
    let engine = Arc::clone(&state.engine);
    let opts = ExtractOptions {
        mode,
        recursive,
        include_operational: true,
        ..Default::default()
    };

    let ext = tokio::task::spawn_blocking(move || {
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
    .await
    .map_err(|e| {
        state
            .metrics
            .jobs_failed_total
            .fetch_add(1, Ordering::Relaxed);
        api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal_error",
            &format!("compat worker failed: {e}"),
            &req_id,
            false,
        )
    })?
    .map_err(|e| map_extraction_err(e, &req_id, &state.metrics))?;

    match &ext.completeness {
        Completeness::Unsupported { reason } => Err(api_error(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported_media_type",
            reason,
            &req_id,
            false,
        )),
        Completeness::Failed { reason } => {
            state
                .metrics
                .jobs_failed_total
                .fetch_add(1, Ordering::Relaxed);
            Err(api_error(
                StatusCode::UNPROCESSABLE_ENTITY,
                "extraction_failed",
                reason,
                &req_id,
                false,
            ))
        }
        Completeness::Complete | Completeness::Partial { .. } => Ok((ext, req_id)),
    }
}

fn map_doc_metadata(doc: &Document, content: Option<String>) -> Map<String, Value> {
    let mut grouped: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for entry in &doc.metadata {
        let key = format_tika_meta_key(entry);
        grouped.entry(key).or_default().push(entry.value.clone());
    }
    let mut map = Map::new();
    map.insert(
        "Content-Type".to_string(),
        Value::String(doc.media_type.clone()),
    );
    map.insert(
        "X-BoundParse-SHA256".to_string(),
        Value::String(doc.sha256.clone()),
    );
    for (k, vals) in grouped {
        if vals.len() == 1 {
            map.insert(k, Value::String(vals[0].clone()));
        } else {
            map.insert(
                k,
                Value::Array(vals.into_iter().map(Value::String).collect()),
            );
        }
    }
    if let Some(txt) = content {
        map.insert("X-TIKA:content".to_string(), Value::String(txt));
    }
    map
}

fn format_tika_meta_key(entry: &MetadataEntry) -> String {
    match entry.namespace.as_str() {
        "dc" | "dcterms" | "cp" => format!("{}:{}", entry.namespace, entry.key),
        "mail" if entry.key == "subject" => "dc:title".to_string(),
        _ => format!("{}:{}", entry.namespace, entry.key),
    }
}

fn completeness_str(comp: &Completeness) -> String {
    match comp {
        Completeness::Complete => "complete".to_string(),
        Completeness::Partial { .. } => "partial".to_string(),
        Completeness::Unsupported { .. } => "unsupported".to_string(),
        Completeness::Failed { .. } => "failed".to_string(),
    }
}
