//! HTTP layer: the accept loop, the central method/path dispatch, the download
//! concurrency gate and the one error-envelope constructor.

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use bytes::Bytes;
use futures_core::Stream;
use hyper::body::Incoming;
use hyper::header::HeaderValue;
use hyper::header::{ALLOW, CACHE_CONTROL, CONTENT_LENGTH, CONTENT_TYPE};
use hyper::service::Service;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, watch, OwnedSemaphorePermit, Semaphore};
use tokio::task::JoinSet;

use crate::protocol::{ErrorCode, ErrorResponse, PayloadStream};
use crate::service::ProbeService;

/// Concurrent `/v1/download` streams; one more is answered `503 busy`.
pub const MAX_DOWNLOADS: usize = 4;

/// JSON media type of `hello`, `ping` and every error envelope.
pub const CONTENT_TYPE_JSON: &str = "application/json; charset=utf-8";
/// Media type of a download body.
pub const CONTENT_TYPE_OCTETS: &str = "application/octet-stream";
/// Request and response header carrying the protocol version.
pub const PROTOCOL_HEADER: &str = "x-mapfi-protocol";
/// The header value every response echoes.
pub const HEADER_VALUE: &str = "1";

/// Connection and response deadlines carried to the HTTP builder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timeouts {
    /// Reading one request head.
    pub read_header: Duration,
    /// Idle keep-alive.
    pub keepalive: Duration,
    /// Graceful-shutdown drain.
    pub shutdown_drain: Duration,
    /// One response-body write.
    pub response_write: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            read_header: Duration::from_secs(5),
            keepalive: Duration::from_secs(30),
            shutdown_drain: Duration::from_secs(2),
            response_write: Duration::from_secs(30),
        }
    }
}

/// Shared state of one listener.
pub struct AppState {
    /// Protocol core the handlers call.
    pub service: Arc<dyn ProbeService>,
    /// Deadlines applied to connections and response writes.
    pub timeouts: Timeouts,
    /// Download concurrency gate.
    pub downloads: Arc<Semaphore>,
}

impl AppState {
    /// Builds the state a listener serves with.
    pub fn new(service: Arc<dyn ProbeService>) -> Self {
        Self {
            service,
            timeouts: Timeouts::default(),
            downloads: Arc::new(Semaphore::new(MAX_DOWNLOADS)),
        }
    }
}

/// The future type every connection's service call returns.
pub type HandlerFuture =
    std::pin::Pin<Box<dyn std::future::Future<Output = Result<Response<Body>, Infallible>> + Send>>;

/// The service dispatched for every request on a connection.
#[derive(Clone)]
pub struct Router {
    state: Arc<AppState>,
}

impl Service<Request<Incoming>> for Router {
    type Response = Response<Body>;
    type Error = Infallible;
    type Future = HandlerFuture;

    fn call(&self, request: Request<Incoming>) -> Self::Future {
        let state = self.state.clone();
        Box::pin(async move { Ok::<Response<Body>, Infallible>(handle(state, request).await) })
    }
}

/// The service function dispatched for every request on a connection.
pub fn router(state: Arc<AppState>) -> Router {
    Router { state }
}

/// Accepts connections until `shutdown` fires, then stops accepting, closes
/// idle keep-alive connections, finishes in-flight responses and drains for at
/// most `Timeouts::shutdown_drain`.
pub async fn serve(
    listener: TcpListener,
    state: Arc<AppState>,
    mut shutdown: watch::Receiver<bool>,
) {
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            changed = shutdown.changed() => {
                if changed.is_err() || *shutdown.borrow() {
                    break;
                }
            }
            accepted = listener.accept() => {
                match accepted {
                    Ok((stream, _peer)) => {
                        let service = router(state.clone());
                        let timeouts = state.timeouts;
                        let connection_shutdown = shutdown.clone();
                        connections.spawn(serve_connection(
                            stream,
                            service,
                            timeouts,
                            connection_shutdown,
                        ));
                    }
                    Err(_) => break,
                }
            }
        }
    }
    drop(listener);
    let drain = async { while connections.join_next().await.is_some() {} };
    let _ = tokio::time::timeout(state.timeouts.shutdown_drain, drain).await;
    connections.abort_all();
}

async fn serve_connection(
    stream: tokio::net::TcpStream,
    service: Router,
    timeouts: Timeouts,
    mut shutdown: watch::Receiver<bool>,
) {
    let builder = connection_builder(timeouts);
    let connection = builder.serve_connection(TokioIo::new(stream), service);
    tokio::pin!(connection);
    tokio::select! {
        result = &mut connection => {
            let _ = result;
        }
        _ = shutdown.changed() => {
            // Finish the response in flight, then close; an idle keep-alive
            // connection closes immediately.
            connection.as_mut().graceful_shutdown();
            let _ = connection.await;
        }
    }
}

fn connection_builder(timeouts: Timeouts) -> hyper::server::conn::http1::Builder {
    let mut builder = hyper::server::conn::http1::Builder::new();
    builder
        .header_read_timeout(timeouts.read_header)
        .timer(TokioTimer::new())
        .keep_alive(true);
    // hyper 1.x exposes keep-alive as a switch but no idle deadline knob; the
    // value stays on `Timeouts` so a transport that offers one receives it.
    let _ = timeouts.keepalive;
    builder
}

async fn handle(state: Arc<AppState>, request: Request<Incoming>) -> Response<Body> {
    if !protocol_supported(request.headers()) {
        return error_response(ErrorCode::UnsupportedVersion);
    }

    let known = matches!(
        request.uri().path(),
        "/v1/hello" | "/v1/ping" | "/v1/download"
    );
    if !known {
        return error_response(ErrorCode::NotFound);
    }

    let method = request.method();
    let is_get = *method == Method::GET;
    let is_head = *method == Method::HEAD;
    if !is_get && !is_head {
        return method_not_allowed();
    }

    match request.uri().path() {
        "/v1/hello" => hello_response(&state),
        "/v1/ping" => ping_response(&state),
        _ => download_response(&state, request.uri().query(), is_head),
    }
}

fn protocol_supported(headers: &hyper::HeaderMap) -> bool {
    match headers.get(PROTOCOL_HEADER) {
        Some(value) => value.as_bytes() == HEADER_VALUE.as_bytes(),
        None => false,
    }
}

fn hello_response(state: &AppState) -> Response<Body> {
    match serde_json::to_vec(&state.service.hello()) {
        Ok(bytes) => json_response(bytes),
        Err(_) => error_response(ErrorCode::Internal),
    }
}

fn ping_response(state: &AppState) -> Response<Body> {
    match serde_json::to_vec(&state.service.ping()) {
        Ok(bytes) => json_response(bytes),
        Err(_) => error_response(ErrorCode::Internal),
    }
}

fn download_response(state: &AppState, query: Option<&str>, head: bool) -> Response<Body> {
    let download = match state.service.download(query) {
        Ok(download) => download,
        Err((code, message)) => return error_response_with(code, message),
    };

    if head {
        return download_headers(download.bytes, Body::empty());
    }

    let permit = match state.downloads.clone().try_acquire_owned() {
        Ok(permit) => permit,
        Err(_) => return error_response(ErrorCode::Busy),
    };
    let body = streaming_body(download.chunks, permit, state.timeouts.response_write);
    download_headers(download.bytes, body)
}

fn streaming_body(chunks: PayloadStream, permit: OwnedSemaphorePermit, write: Duration) -> Body {
    let (sender, receiver) = mpsc::channel::<Result<Bytes, std::io::Error>>(2);
    tokio::spawn(async move {
        let _permit = permit;
        for chunk in chunks {
            let send = sender.send(Ok(Bytes::from(chunk)));
            match tokio::time::timeout(write, send).await {
                Ok(Ok(())) => {}
                // A stalled or vanished client ends the write; dropping the
                // permit releases the download slot and the body ends short,
                // which closes the connection.
                _ => break,
            }
        }
    });
    Body::from_stream(BodyStream { receiver })
}

struct BodyStream {
    receiver: mpsc::Receiver<Result<Bytes, std::io::Error>>,
}

impl Stream for BodyStream {
    type Item = Result<Bytes, std::io::Error>;

    fn poll_next(
        mut self: std::pin::Pin<&mut Self>,
        context: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        self.receiver.poll_recv(context)
    }
}

fn json_response(bytes: Vec<u8>) -> Response<Body> {
    let length = bytes.len() as u64;
    let mut response = base_response(StatusCode::OK, Body::from(bytes));
    response
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static(CONTENT_TYPE_JSON));
    response
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    set_content_length(&mut response, length);
    response
}

fn download_headers(length: usize, body: Body) -> Response<Body> {
    let mut response = base_response(StatusCode::OK, body);
    response
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static(CONTENT_TYPE_OCTETS));
    response
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    set_content_length(&mut response, length as u64);
    response
}

fn method_not_allowed() -> Response<Body> {
    let mut response = error_response(ErrorCode::MethodNotAllowed);
    response
        .headers_mut()
        .insert(ALLOW, HeaderValue::from_static("GET"));
    response
}

fn error_response(code: ErrorCode) -> Response<Body> {
    error_response_with(code, code.message())
}

/// The only constructor of a non-2xx response, so no handler can skip the
/// version echo or the envelope.
fn error_response_with(code: ErrorCode, message: &'static str) -> Response<Body> {
    let envelope = ErrorResponse::new(code, message);
    let bytes = serde_json::to_vec(&envelope).unwrap_or_default();
    let length = bytes.len() as u64;
    let status =
        StatusCode::from_u16(code.http_status()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let mut response = base_response(status, Body::from(bytes));
    response
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static(CONTENT_TYPE_JSON));
    response
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    set_content_length(&mut response, length);
    response
}

fn base_response(status: StatusCode, body: Body) -> Response<Body> {
    let mut response = Response::new(body);
    *response.status_mut() = status;
    response
        .headers_mut()
        .insert(PROTOCOL_HEADER, HeaderValue::from_static(HEADER_VALUE));
    response
}

fn set_content_length(response: &mut Response<Body>, length: u64) {
    response
        .headers_mut()
        .insert(CONTENT_LENGTH, HeaderValue::from(length));
}

#[cfg(test)]
mod tests {
    // Test names carry their Testing Plan row id verbatim (T-<row>), so the
    // convention is deliberate at this scope.
    #![allow(non_snake_case)]

    use super::*;
    use crate::protocol::PROTOCOL_VERSION;

    #[test]
    fn test_T_timeouts_config() {
        let timeouts = Timeouts::default();
        assert_eq!(timeouts.read_header, Duration::from_secs(5));
        assert_eq!(timeouts.keepalive, Duration::from_secs(30));
        assert_eq!(timeouts.shutdown_drain, Duration::from_secs(2));
        assert_eq!(timeouts.response_write, Duration::from_secs(30));
        let builder_timeouts = connection_builder(timeouts);
        drop(builder_timeouts);
    }

    #[test]
    fn test_T_error_echo_unit_protocol_header_value() {
        assert_eq!(HEADER_VALUE, PROTOCOL_VERSION.to_string());
        assert_eq!(HEADER_VALUE, "1");
    }
}
