use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, Method, StatusCode, Uri, header};
use axum::response::Response;
use axum::{Router, routing::any};
use cadence_protocol::RemotePairResponse;
use serde::Serialize;
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncSeekExt, SeekFrom};
use tokio::sync::watch;

use crate::devices::PairResult;
use crate::service::ServiceInner;
use crate::util::RangeParse;

const MAX_BODY_BYTES: usize = 4096;
const CHUNK_BYTES: usize = 64 * 1024;

#[derive(Clone)]
pub(crate) struct AppState {
    pub service: Arc<ServiceInner>,
    pub stop: watch::Receiver<bool>,
}

pub(crate) fn router(state: AppState) -> Router {
    Router::new()
        .route("/v1/info", any(info))
        .route("/v1/pair", any(pair))
        .route("/v1/media/{track_id}", any(media))
        .route("/v1/artwork/{track_id}", any(artwork))
        .route("/v1/live", any(crate::ws::live))
        .fallback(not_found)
        .with_state(state)
}

fn json_response(status: StatusCode, body: &impl Serialize) -> Response {
    let bytes = serde_json::to_vec(body).unwrap_or_else(|_| b"{\"error\":\"server error\"}".to_vec());
    let mut response = Response::new(Body::from(bytes.clone()));
    *response.status_mut() = status;
    response.headers_mut().insert(header::CONTENT_TYPE, header::HeaderValue::from_static("application/json; charset=utf-8"));
    response.headers_mut().insert(header::CACHE_CONTROL, header::HeaderValue::from_static("no-store"));
    response.headers_mut().insert(
        header::CONTENT_LENGTH,
        header::HeaderValue::from_str(&bytes.len().to_string()).expect("decimal content length is valid header text"),
    );
    response
}

fn error_response(status: StatusCode, message: &str) -> Response {
    json_response(status, &serde_json::json!({ "error": message }))
}

pub(crate) fn unauthorized() -> Response {
    error_response(StatusCode::UNAUTHORIZED, "not paired")
}

pub(crate) async fn not_found() -> Response {
    error_response(StatusCode::NOT_FOUND, "not found")
}

async fn info(State(state): State<AppState>, method: Method) -> Response {
    if method != Method::GET {
        return error_response(StatusCode::NOT_FOUND, "not found");
    }
    json_response(StatusCode::OK, &state.service.host_info())
}

async fn pair(State(state): State<AppState>, method: Method, body: Body) -> Response {
    if method != Method::POST {
        return error_response(StatusCode::NOT_FOUND, "not found");
    }
    // A body that trickles in is as unwelcome as an oversized one.
    let read = tokio::time::timeout(state.service.config.limits.body_read_timeout, axum::body::to_bytes(body, MAX_BODY_BYTES)).await;
    let Ok(Ok(bytes)) = read else {
        return error_response(StatusCode::BAD_REQUEST, "expected a JSON body");
    };
    let Ok(body) = serde_json::from_slice::<Value>(&bytes) else {
        return error_response(StatusCode::BAD_REQUEST, "expected a JSON body");
    };
    let object = body.as_object().cloned().unwrap_or_default();
    let (Some(code), Some(device_name)) = (object.get("code").and_then(Value::as_str), object.get("deviceName").and_then(Value::as_str))
    else {
        return error_response(StatusCode::BAD_REQUEST, "code and deviceName are required");
    };
    let result = match state.service.devices.pair(code, device_name) {
        Ok(result) => result,
        Err(e) => return error_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    };
    match result {
        PairResult::NoPairing => error_response(StatusCode::FORBIDDEN, "Pairing is not open. Click Pair a phone on the computer."),
        PairResult::WrongCode { attempts_left } => {
            if attempts_left == 0 {
                state.service.pairing_closed();
            }
            let message = if attempts_left > 0 {
                format!("Wrong code. {attempts_left} tries left.")
            } else {
                "Too many wrong codes. Start pairing again on the computer.".into()
            };
            error_response(StatusCode::FORBIDDEN, &message)
        }
        PairResult::Paired { token, device } => {
            state.service.pairing_closed();
            json_response(StatusCode::OK, &RemotePairResponse { token, device_id: device.id, host: state.service.host_info() })
        }
    }
}

fn form_decode(text: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(text.len());
    let raw = text.as_bytes();
    let mut i = 0;
    while i < raw.len() {
        match raw[i] {
            b'+' => {
                bytes.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < raw.len() => {
                let hi = hex(raw[i + 1])?;
                let lo = hex(raw[i + 2])?;
                bytes.push((hi << 4) | lo);
                i += 3;
            }
            b => {
                bytes.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(bytes).ok()
}

fn hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

pub(crate) fn query_param(query: Option<&str>, name: &str) -> Option<String> {
    for part in query?.split('&') {
        let (key, value) = part.split_once('=').unwrap_or((part, ""));
        if key == name {
            return form_decode(value);
        }
    }
    None
}

pub(crate) fn bearer(headers: &HeaderMap, uri: &Uri) -> String {
    if let Some(value) = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok())
        && let Some(token) = value.strip_prefix("Bearer ")
    {
        return token.trim().to_owned();
    }
    query_param(uri.query(), "t").unwrap_or_default()
}

fn audio_type(path: &std::path::Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
        Some("flac") => "audio/flac",
        Some("mp3") => "audio/mpeg",
        Some("wav") => "audio/wav",
        Some("m4a" | "mp4" | "alac") => "audio/mp4",
        Some("aac") => "audio/aac",
        Some("ogg" | "oga" | "opus") => "audio/ogg",
        Some("aif" | "aiff") => "audio/aiff",
        _ => "application/octet-stream",
    }
}

fn image_type(path: &std::path::Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        _ => "application/octet-stream",
    }
}

async fn media(State(state): State<AppState>, method: Method, headers: HeaderMap, uri: Uri, Path(track_id): Path<String>) -> Response {
    if method != Method::GET && method != Method::HEAD {
        return error_response(StatusCode::NOT_FOUND, "not found");
    }
    if state.service.devices.authenticate(&bearer(&headers, &uri)).is_none() {
        return error_response(StatusCode::UNAUTHORIZED, "not paired");
    }
    let range_header = headers.get(header::RANGE).and_then(|v| v.to_str().ok()).map(str::to_owned);
    serve_media(state, method == Method::HEAD, &track_id, range_header).await
}

async fn serve_media(state: AppState, head: bool, track_id: &str, range_header: Option<String>) -> Response {
    let Some(path) = state.service.host.media_file(track_id) else {
        return error_response(StatusCode::NOT_FOUND, "not a local library track");
    };
    let Ok(metadata) = tokio::fs::metadata(&path).await else {
        return error_response(StatusCode::NOT_FOUND, "file missing");
    };
    if !metadata.is_file() {
        return error_response(StatusCode::NOT_FOUND, "file missing");
    }
    let size = metadata.len();
    let (status, start, end) = match crate::parse_range(range_header.as_deref(), size) {
        RangeParse::Unsatisfiable => {
            let mut response = Response::new(Body::empty());
            *response.status_mut() = StatusCode::RANGE_NOT_SATISFIABLE;
            if let Ok(value) = header::HeaderValue::from_str(&format!("bytes */{size}")) {
                response.headers_mut().insert(header::CONTENT_RANGE, value);
            }
            return response;
        }
        RangeParse::Range(range) => (StatusCode::PARTIAL_CONTENT, range.start, range.end),
        RangeParse::None => (StatusCode::OK, 0, size.saturating_sub(1)),
    };
    let length = if size == 0 { 0 } else { end - start + 1 };
    let mut builder = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, audio_type(&path))
        .header(header::CONTENT_LENGTH, length)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CACHE_CONTROL, "private, max-age=3600");
    if status == StatusCode::PARTIAL_CONTENT {
        builder = builder.header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{size}"));
    }
    if head || size == 0 {
        return builder.body(Body::empty()).unwrap_or_else(|_| Response::new(Body::empty()));
    }
    match file_body(&path, start, length, state.stop.clone()).await {
        Ok(body) => builder.body(body).unwrap_or_else(|_| Response::new(Body::empty())),
        Err(_) => error_response(StatusCode::NOT_FOUND, "file missing"),
    }
}

/// Stream `length` bytes of a file from `start` in 64 KiB chunks, so memory stays flat for any file
/// and any phone speed. The stream ends early when the server stops.
async fn file_body(path: &std::path::Path, start: u64, length: u64, stop: watch::Receiver<bool>) -> std::io::Result<Body> {
    let mut file = tokio::fs::File::open(path).await?;
    file.seek(SeekFrom::Start(start)).await?;
    let stream = futures_util::stream::try_unfold((file, length, stop), |(mut file, remaining, stop)| async move {
        if remaining == 0 || *stop.borrow() {
            return Ok(None);
        }
        let amount = remaining.min(CHUNK_BYTES as u64) as usize;
        let mut buf = vec![0; amount];
        match file.read(&mut buf).await {
            Ok(0) => Ok(None),
            Ok(n) => {
                buf.truncate(n);
                Ok(Some((bytes::Bytes::from(buf), (file, remaining - n as u64, stop))))
            }
            Err(e) => Err(e),
        }
    });
    Ok(Body::from_stream(stream))
}

async fn artwork(State(state): State<AppState>, method: Method, headers: HeaderMap, uri: Uri, Path(track_id): Path<String>) -> Response {
    if method != Method::GET && method != Method::HEAD {
        return error_response(StatusCode::NOT_FOUND, "not found");
    }
    if state.service.devices.authenticate(&bearer(&headers, &uri)).is_none() {
        return error_response(StatusCode::UNAUTHORIZED, "not paired");
    }
    let Some(path) = state.service.host.artwork_file(&track_id) else {
        return error_response(StatusCode::NOT_FOUND, "no artwork");
    };
    let Ok(metadata) = tokio::fs::metadata(&path).await else {
        return error_response(StatusCode::NOT_FOUND, "no artwork");
    };
    if !metadata.is_file() {
        return error_response(StatusCode::NOT_FOUND, "no artwork");
    }
    let builder = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, image_type(&path))
        .header(header::CONTENT_LENGTH, metadata.len())
        .header(header::CACHE_CONTROL, "private, max-age=86400");
    if method == Method::HEAD || metadata.len() == 0 {
        return builder.body(Body::empty()).unwrap_or_else(|_| Response::new(Body::empty()));
    }
    match file_body(&path, 0, metadata.len(), state.stop.clone()).await {
        Ok(body) => builder.body(body).unwrap_or_else(|_| Response::new(Body::empty())),
        Err(_) => error_response(StatusCode::NOT_FOUND, "no artwork"),
    }
}
