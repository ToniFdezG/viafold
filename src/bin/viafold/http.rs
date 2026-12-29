//! HTTP/1 adapter for trusted local programs. There is no public bind option.
#[cfg(test)]
#[path = "../../../tests/support/http.rs"]
mod tests;

mod admission;
mod output;
use admission::Admission;

use super::live::{Graph, Sources};
use super::wire;
use axum::{
    Router,
    body::{Bytes, to_bytes},
    extract::{Request, State},
    http::{HeaderMap, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use std::ffi::OsString;
use std::io::Write;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{OwnedSemaphorePermit, oneshot};
use viafold::{CancelToken, Engine};

const READ_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, PartialEq)]
pub(super) struct Config {
    port: u16,
    workers: usize,
    routing_threads: Option<usize>,
    refresh_s: Option<u64>,
    queue_timeout: Option<Duration>,
    query_timeout: Option<Duration>,
}

impl Config {
    fn total_threads(&self) -> usize {
        self.routing_threads.unwrap_or_else(|| {
            std::thread::available_parallelism()
                .map_or(1, |n| n.get())
                .clamp(self.workers, 8 * self.workers)
        })
    }

    pub(super) fn parse(flags: &[OsString]) -> Result<Self, String> {
        let mut port = None;
        let mut workers = None;
        let mut routing_threads = None;
        let mut refresh_s = None;
        let mut queue_timeout = None;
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
                Some("--queue-timeout-ms") if queue_timeout.is_none() => {
                    let wait = value
                        .parse::<u64>()
                        .ok()
                        .map(Duration::from_millis)
                        .filter(|t| !t.is_zero() && *t <= READ_TIMEOUT)
                        .ok_or("use a queue timeout of 1..10000 milliseconds")?;
                    queue_timeout = Some(wait);
                }
                Some("--query-timeout-s") if query_timeout.is_none() => {
                    let seconds = value
                        .parse::<u64>()
                        .ok()
                        .filter(|n| (1..=86400).contains(n))
                        .ok_or("use a query timeout of 1..86400 seconds")?;
                    query_timeout = Some(Duration::from_secs(seconds));
                }
                Some("--routing-threads") if routing_threads.is_none() => {
                    routing_threads = Some(
                        value
                            .parse::<usize>()
                            .map_err(|_| "invalid routing thread count")?,
                    );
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
        let workers = workers.unwrap_or(1);
        if routing_threads.is_some_and(|n| !(workers..=8 * workers).contains(&n)) {
            return Err("routing threads must be between workers and 8 times workers".into());
        }
        Ok(Self {
            port: port.unwrap_or(8787),
            workers,
            routing_threads,
            refresh_s,
            queue_timeout,
            query_timeout,
        })
    }
}

struct Service {
    engine: Arc<Graph>,
    admission: Admission,
    query_timeout: Option<Duration>,
}

type Shared = Arc<Service>;

pub(super) fn serve(base: Engine, sources: Sources, config: Config) -> Result<(), String> {
    let base = base.with_routing_threads(config.workers, config.total_threads())?;
    let engine = Graph::with_sources(base, sources)?;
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
        let admission = Admission::new(config.workers, config.queue_timeout);
        let app = router(engine, admission, addr.port(), config.query_timeout);
        eprintln!("Listening on http://{addr}");
        axum::serve(listener, app).await.map_err(|e| e.to_string())
    })
}

fn router(
    engine: Arc<Graph>,
    admission: Admission,
    port: u16,
    query_timeout: Option<Duration>,
) -> Router {
    let state = Arc::new(Service {
        engine,
        admission,
        query_timeout,
    });
    routes(state, port)
}

fn routes(state: Shared, port: u16) -> Router {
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

/// A rejected or unfinished upload can leave HTTP/1 bytes in flight.
/// Tell clients to start a fresh connection for their next request.
fn unread_body(mut response: Response) -> Response {
    response.headers_mut().insert(
        header::CONNECTION,
        header::HeaderValue::from_static("close"),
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
    let Some(slot) = service.admission.enter().await else {
        return busy();
    };
    respond(service, slot, Input::Info).await
}

async fn query(State(service): State<Shared>, request: Request) -> Response {
    let is_json = request
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(';').next())
        .is_some_and(|s| s.trim().eq_ignore_ascii_case("application/json"));
    if !is_json || request.headers().contains_key(header::CONTENT_ENCODING) {
        return unread_body(json(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            r#"{"error":"send uncompressed application/json"}"#,
        ));
    }
    // Reserve capacity before reading or decoding a body. No unbounded job queue.
    let Some(slot) = service.admission.enter().await else {
        return unread_body(busy());
    };
    let bytes = match tokio::time::timeout(
        READ_TIMEOUT,
        to_bytes(request.into_body(), wire::MAX_LINE as usize),
    )
    .await
    {
        Ok(Ok(bytes)) => bytes,
        Ok(Err(_)) => {
            return unread_body(json(
                StatusCode::PAYLOAD_TOO_LARGE,
                r#"{"error":"unreadable body or size exceeds 1 MiB"}"#,
            ));
        }
        Err(_) => {
            return unread_body(json(
                StatusCode::REQUEST_TIMEOUT,
                r#"{"error":"body timed out"}"#,
            ));
        }
    };
    respond(service, slot, Input::Query(bytes)).await
}

enum Input {
    Info,
    Query(Bytes),
}

impl Input {
    fn decode(self) -> Result<(wire::Query, &'static str), &'static str> {
        match self {
            Self::Info => Ok((wire::Query::info(), "application/json")),
            Self::Query(bytes) => wire::decode(&bytes).map(|q| (q, "application/x-ndjson")),
        }
    }
}

/// Keep decoding, graph selection and production on one admitted worker.
/// The status travels separately so malformed requests still receive 400.
async fn respond(service: Shared, slot: OwnedSemaphorePermit, input: Input) -> Response {
    let (reply, response) = oneshot::channel();
    tokio::task::spawn_blocking(move || produce(service, slot, input, reply));
    response.await.unwrap_or_else(|_| {
        json(
            StatusCode::INTERNAL_SERVER_ERROR,
            r#"{"error":"request worker unavailable"}"#,
        )
    })
}

fn produce(
    service: Shared,
    slot: OwnedSemaphorePermit,
    input: Input,
    reply: oneshot::Sender<Response>,
) {
    if reply.is_closed() {
        return;
    }
    let Ok((q, mime)) = input.decode() else {
        drop(slot);
        let _ = reply.send(json(
            StatusCode::BAD_REQUEST,
            r#"{"error":"invalid request or unknown field"}"#,
        ));
        return;
    };
    let Ok(view) = service.engine.read() else {
        drop(slot);
        let _ = reply.send(json(
            StatusCode::SERVICE_UNAVAILABLE,
            r#"{"error":"snapshot unavailable"}"#,
        ));
        return;
    };
    let deadline = service.query_timeout.map(|limit| Instant::now() + limit);
    let cancel = deadline.map_or_else(CancelToken::new, CancelToken::with_deadline);
    let (body, mut out) = output::stream(&cancel, deadline);
    if reply
        .send(([(header::CONTENT_TYPE, mime)], body).into_response())
        .is_err()
    {
        return;
    }
    if wire::dispatch(&view, q, &cancel, &mut out).is_ok() {
        let _ = out.flush();
    }
    // Do not retry a failed write or publish a success marker on drop.
    // Free the query slot before EOF can wake the next sequential client.
    let (channel, _) = out.into_parts();
    drop(view);
    drop(slot);
    drop(channel);
}
