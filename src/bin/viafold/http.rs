//! HTTP/1 adapter for trusted local programs. There is no public bind option.
#[cfg(test)]
#[path = "../../../tests/support/http.rs"]
mod tests;

mod admission;
mod config;
mod output;
mod shutdown;
mod transport;
use admission::Admission;
pub(super) use config::Config;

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
use std::io::Write;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{OwnedSemaphorePermit, oneshot};
use viafold::{CancelToken, Engine};

const READ_TIMEOUT: Duration = Duration::from_secs(10);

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
    let result = runtime.block_on(async {
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, config.port))
            .await
            .map_err(|e| e.to_string())?;
        let addr = listener.local_addr().map_err(|e| e.to_string())?;
        let stop = shutdown::listen().map_err(|_| "could not install HTTP shutdown handlers")?;
        let refresh = config
            .refresh_s
            .map(|seconds| refresh_task(engine.clone(), Duration::from_secs(seconds)));
        let admission = Admission::new(config.workers, config.queue);
        let app = router(engine, admission, addr.port(), config.query_timeout);
        eprintln!("Listening on http://{addr}");
        transport::serve(listener, app, config.transport, async move {
            stop.await;
            if let Some(task) = refresh {
                task.abort();
            }
        })
        .await
    });
    // This is the CLI's sole runtime. Detached blocking work (for
    // example, a file read during refresh) must not prevent process exit.
    runtime.shutdown_background();
    result
}

fn refresh_task(engine: Arc<Graph>, interval: Duration) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(interval).await;
            let current = engine.clone();
            if !matches!(
                tokio::task::spawn_blocking(move || current.refresh()).await,
                Ok(Ok(_))
            ) {
                eprintln!("GTFS-Realtime refresh failed. Retained previous revision.");
            }
        }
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
        .route("/readyz", get(ready))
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

async fn ready(State(service): State<Shared>) -> Response {
    if service.engine.ready() {
        json(StatusCode::OK, r#"{"status":"ready"}"#)
    } else {
        json(
            StatusCode::SERVICE_UNAVAILABLE,
            r#"{"status":"unavailable"}"#,
        )
    }
}

/// A timeout can observe a ready future before polling its timer. Never
/// start the next stage with a permit or body obtained at or after expiry.
async fn before_timeout<T>(limit: Duration, job: impl Future<Output = T>) -> Option<T> {
    let deadline = tokio::time::Instant::now() + limit;
    let value = tokio::time::timeout_at(deadline, job).await.ok()?;
    (tokio::time::Instant::now() < deadline).then_some(value)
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
    let bytes = match before_timeout(
        READ_TIMEOUT,
        to_bytes(request.into_body(), wire::MAX_LINE as usize),
    )
    .await
    {
        Some(Ok(bytes)) => bytes,
        Some(Err(_)) => {
            return unread_body(json(
                StatusCode::PAYLOAD_TOO_LARGE,
                r#"{"error":"unreadable body or size exceeds 1 MiB"}"#,
            ));
        }
        None => {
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
