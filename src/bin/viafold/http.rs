//! HTTP/1 adapter for trusted local programs. There is no public bind option.
#[cfg(test)]
#[path = "../../../tests/support/http.rs"]
mod tests;

use super::live::Graph;
use super::wire;
use axum::{
    Router,
    body::{Body, Bytes, to_bytes},
    extract::{Request, State},
    http::{HeaderMap, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use std::ffi::OsString;
use std::io::{self, BufWriter, Write};
use std::net::Ipv4Addr;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::{Duration, Instant};
use tokio::sync::{Semaphore, mpsc};
use tokio_stream::Stream;
use tokio_stream::wrappers::ReceiverStream;
use viafold::CancelToken;

const CHUNK: usize = 16 * 1024;
const READ_TIMEOUT: Duration = Duration::from_secs(10);
const SEND_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, PartialEq)]
pub(super) struct Config {
    port: u16,
    workers: usize,
    refresh_s: Option<u64>,
    query_timeout: Option<Duration>,
}

impl Config {
    pub(super) fn parse(flags: &[OsString]) -> Result<Self, String> {
        let mut port = None;
        let mut workers = None;
        let mut refresh_s = None;
        let mut query_timeout = None;
        for pair in flags.chunks(2) {
            let Some(value) = pair.get(1).and_then(|s| s.to_str()) else {
                return Err("missing or invalid option value".into());
            };
            match pair[0].to_str() {
                Some("--port") if port.is_none() => {
                    port = Some(value.parse().map_err(|_| "use a port from 0 to 65535")?);
                }
                Some("--refresh-s") if refresh_s.is_none() => {
                    refresh_s = Some(
                        value
                            .parse()
                            .ok()
                            .filter(|v| (1..=86400).contains(v))
                            .ok_or("use a refresh interval of 1..86400 seconds")?,
                    );
                }
                Some("--query-timeout-s") if query_timeout.is_none() => {
                    let seconds = value
                        .parse::<u64>()
                        .ok()
                        .filter(|n| (1..=86400).contains(n))
                        .ok_or("use a query timeout of 1..86400 seconds")?;
                    query_timeout = Some(Duration::from_secs(seconds));
                }
                Some("--workers") if workers.is_none() => {
                    workers = Some(
                        value
                            .parse()
                            .ok()
                            .filter(|n| (1..=8).contains(n))
                            .ok_or("use 1 to 8 workers")?,
                    );
                }
                _ => return Err("unknown or repeated serve option".into()),
            }
        }
        Ok(Self {
            port: port.unwrap_or(8787),
            workers: workers.unwrap_or(1),
            refresh_s,
            query_timeout,
        })
    }
}

struct Service {
    engine: Arc<Graph>,
    slots: Arc<Semaphore>,
    query_timeout: Option<Duration>,
}

type Shared = Arc<Service>;

pub(super) fn serve(engine: Graph, config: Config) -> Result<(), String> {
    if config.refresh_s.is_some() && !engine.has_sources() {
        return Err("--refresh-s requires --updates".into());
    }
    let engine = Arc::new(engine);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(config.workers + usize::from(config.refresh_s.is_some()))
        .build()
        .map_err(|e| e.to_string())?;
    runtime.block_on(async {
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, config.port))
            .await
            .map_err(|e| e.to_string())?;
        let addr = listener.local_addr().map_err(|e| e.to_string())?;
        if let Some(seconds) = config.refresh_s {
            let shared = engine.clone();
            tokio::spawn(async move {
                loop {
                    tokio::time::sleep(Duration::from_secs(seconds)).await;
                    let current = shared.clone();
                    if !matches!(
                        tokio::task::spawn_blocking(move || current.refresh()).await,
                        Ok(Ok(_))
                    ) {
                        eprintln!("GTFS-Realtime refresh failed. Retained previous revision.");
                    }
                }
            });
        }
        let app = router(engine, config.workers, addr.port(), config.query_timeout);
        eprintln!("Listening on http://{addr}");
        axum::serve(listener, app).await.map_err(|e| e.to_string())
    })
}

fn router(
    engine: Arc<Graph>,
    workers: usize,
    port: u16,
    query_timeout: Option<Duration>,
) -> Router {
    let state = Arc::new(Service {
        engine,
        slots: Arc::new(Semaphore::new(workers)),
        query_timeout,
    });
    Router::new()
        .route(
            "/healthz",
            get(|| async { json(StatusCode::OK, r#"{"status":"ok"}"#) }),
        )
        .route("/v1/info", get(info))
        .route("/v1/query", post(query))
        .layer(middleware::from_fn_with_state(port, local_only))
        .with_state(state)
}

fn json(status: StatusCode, body: &'static str) -> Response {
    (status, [(header::CONTENT_TYPE, "application/json")], body).into_response()
}

fn local(headers: &HeaderMap, port: u16) -> bool {
    let mut hosts = headers.get_all(header::HOST).iter();
    let Some(host) = hosts.next().and_then(|h| h.to_str().ok()) else {
        return false;
    };
    hosts.next().is_none()
        && !headers.contains_key(header::ORIGIN)
        && (host == format!("127.0.0.1:{port}")
            || host == format!("localhost:{port}")
            || (port == 80 && matches!(host, "127.0.0.1" | "localhost")))
}

async fn local_only(State(port): State<u16>, request: Request, next: Next) -> Response {
    let mut response = if local(request.headers(), port) && request.uri().query().is_none() {
        next.run(request).await
    } else {
        json(StatusCode::FORBIDDEN, r#"{"error":"local clients only"}"#)
    };
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    response.headers_mut().insert(
        header::X_CONTENT_TYPE_OPTIONS,
        header::HeaderValue::from_static("nosniff"),
    );
    response
}

fn busy() -> Response {
    json(
        StatusCode::SERVICE_UNAVAILABLE,
        r#"{"error":"all query slots busy"}"#,
    )
}

async fn info(State(service): State<Shared>) -> Response {
    let Ok(slot) = service.slots.clone().try_acquire_owned() else {
        return busy();
    };
    respond(service, slot, wire::Query::info(), "application/json")
}

async fn query(State(service): State<Shared>, request: Request) -> Response {
    let is_json = request
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(';').next())
        .is_some_and(|s| s.trim().eq_ignore_ascii_case("application/json"));
    if !is_json || request.headers().contains_key(header::CONTENT_ENCODING) {
        return json(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            r#"{"error":"send uncompressed application/json"}"#,
        );
    }
    // Reserve capacity before reading or decoding a body. No unbounded job queue.
    let Ok(slot) = service.slots.clone().try_acquire_owned() else {
        return busy();
    };
    let bytes = match tokio::time::timeout(
        READ_TIMEOUT,
        to_bytes(request.into_body(), wire::MAX_LINE as usize),
    )
    .await
    {
        Ok(Ok(bytes)) => bytes,
        Ok(Err(_)) => {
            return json(
                StatusCode::PAYLOAD_TOO_LARGE,
                r#"{"error":"unreadable body or size exceeds 1 MiB"}"#,
            );
        }
        Err(_) => return json(StatusCode::REQUEST_TIMEOUT, r#"{"error":"body timed out"}"#),
    };
    let Ok(q) = wire::decode(&bytes) else {
        return json(
            StatusCode::BAD_REQUEST,
            r#"{"error":"invalid request or unknown field"}"#,
        );
    };
    respond(service, slot, q, "application/x-ndjson")
}

fn respond(
    service: Shared,
    slot: tokio::sync::OwnedSemaphorePermit,
    q: wire::Query,
    mime: &'static str,
) -> Response {
    // One in-flight response pins exactly one revision, even across a refresh.
    let Ok(view) = service.engine.read() else {
        return json(
            StatusCode::SERVICE_UNAVAILABLE,
            r#"{"error":"snapshot unavailable"}"#,
        );
    };
    let cancel = service
        .query_timeout
        .map_or_else(CancelToken::new, |limit| {
            CancelToken::with_deadline(Instant::now() + limit)
        });
    let (writer, reader) = mpsc::channel(4);
    let response = Results {
        reader: ReceiverStream::new(reader),
        cancel: cancel.clone(),
    };
    tokio::task::spawn_blocking(move || {
        let mut out = BufWriter::with_capacity(CHUNK, Channel(writer));
        // A dropped or stalled reader causes the next buffered write to fail.
        // Never synthesize a final success marker for an interrupted stream.
        if wire::dispatch(&view, q, &cancel, &mut out).is_ok() {
            let _ = out.flush();
        }
        // Release capacity before EOF can wake the next sequential client.
        let (sender, _) = out.into_parts();
        drop(slot);
        drop(sender);
    });
    let body = Body::from_stream(response);
    ([(header::CONTENT_TYPE, mime)], body).into_response()
}

/// Cancelling the producer must not depend on filling the channel.
/// A client can disappear before even the first row is ready.
struct Results {
    reader: ReceiverStream<io::Result<Bytes>>,
    cancel: CancelToken,
}

impl Stream for Results {
    type Item = io::Result<Bytes>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        Pin::new(&mut self.reader).poll_next(cx)
    }
}

impl Drop for Results {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

struct Channel(mpsc::Sender<io::Result<Bytes>>);

impl Write for Channel {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if data.is_empty() {
            return Ok(0);
        }
        let n = data.len().min(CHUNK);
        let chunk = Bytes::copy_from_slice(&data[..n]);
        // Only used on a blocking worker, never on a Tokio event loop.
        tokio::runtime::Handle::current()
            .block_on(self.0.send_timeout(Ok(chunk), SEND_TIMEOUT))
            .map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))?;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
