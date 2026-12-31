//! HTTP/1 adapter for trusted local programs. There is no public bind option.
#[cfg(test)]
#[path = "../../../tests/support/http.rs"]
mod tests;

mod admission;
mod config;
mod graphs;
mod output;
mod refresh;
mod selection;
use selection::{Networks, Selection};
mod shutdown;
mod transport;
mod workers;
use admission::{Admission, Permit};
pub(super) use config::Config;
use workers::Workers;

use super::diagnostic::{Advice, INVALID};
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
use tokio::sync::oneshot;
use viafold::{CancelToken, Engine};

const READ_TIMEOUT: Duration = Duration::from_secs(10);

struct Service {
    networks: Networks,
    workers: Workers,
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
    run(Networks::Single(Arc::new(engine)), config)
}

pub(super) fn serve_graphs(file: &std::path::Path, config: Config) -> Result<(), String> {
    let graphs = graphs::Directory::open(file, &config)?;
    run(Networks::Multiple(Arc::new(graphs)), config)
}

fn run(networks: Networks, config: Config) -> Result<(), String> {
    let extra = matches!(networks, Networks::Single(_)) && config.refresh_s.is_some();
    let service = Arc::new(Service {
        networks,
        workers: Workers::new(config.workers + usize::from(extra)),
        admission: Admission::new(config.workers, config.queue),
        query_timeout: config.query_timeout,
    });
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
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
            .map(|seconds| refresh::start(service.clone(), Duration::from_secs(seconds)));
        let app = routes(service, addr.port());
        eprintln!("Listening on http://{addr}");
        transport::serve(
            listener,
            app,
            config.transport,
            config.queue.is_some(),
            async move {
                stop.await;
                if let Some(task) = refresh {
                    task.abort();
                }
            },
        )
        .await
    });
    // Detached reads during refresh must not prevent this CLI from exiting.
    runtime.shutdown_background();
    result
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

/// Keep the existing status and JSON body for older local clients.
/// Only fixed, printable strings from the command may enter these headers.
fn diagnosed(mut response: Response, advice: Advice) -> Response {
    let headers = response.headers_mut();
    headers.insert(
        "viafold-error",
        header::HeaderValue::from_static(advice.code),
    );
    headers.insert(
        "viafold-recovery",
        header::HeaderValue::from_static(advice.recovery),
    );
    response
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

async fn ready(State(service): State<Shared>, request: Request) -> Response {
    let ready = match service.networks.ready(request.headers()) {
        Ok(ready) => ready,
        Err(error) => return error.response(),
    };
    if ready {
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

async fn info(State(service): State<Shared>, request: Request) -> Response {
    let selected = match service.networks.select(request.headers()) {
        Ok(selected) => selected,
        Err(error) => return error.response(),
    };
    let Some(slot) = service.admission.enter(selected.group()).await else {
        return busy();
    };
    service.respond(selected, slot, Input::Info).await
}

async fn query(State(service): State<Shared>, mut request: Request) -> Response {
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
    let selected = match service.networks.select(request.headers()) {
        Ok(selected) => selected,
        Err(error) => return unread_body(error.response()),
    };
    // Reserve capacity before reading or decoding a body. No unbounded job queue.
    let admission = service.admission.enter(selected.group());
    let slot = if let Some(upload) = request.extensions_mut().remove::<transport::Upload>() {
        tokio::select! {
            biased;
            slot = admission => slot,
            () = upload.closed() => {
                return unread_body(json(StatusCode::BAD_REQUEST, r#"{"error":"upload closed before admission"}"#));
            }
        }
    } else {
        admission.await
    };
    let Some(slot) = slot else {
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
            return unread_body(diagnosed(
                json(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    r#"{"error":"unreadable body or size exceeds 1 MiB"}"#,
                ),
                INVALID,
            ));
        }
        None => {
            return unread_body(json(
                StatusCode::REQUEST_TIMEOUT,
                r#"{"error":"body timed out"}"#,
            ));
        }
    };
    service.respond(selected, slot, Input::Query(bytes)).await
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

impl Service {
    /// Keep decoding, graph selection and production on one admitted worker.
    /// The status travels separately so malformed requests still receive 400.
    async fn respond(&self, selected: Selection, slot: Permit, input: Input) -> Response {
        const ERROR: &str = r#"{"error":"request worker unavailable"}"#;
        let (reply, response) = oneshot::channel();
        let timeout = self.query_timeout;
        if self
            .workers
            .submit(move || produce(selected, timeout, slot, input, reply))
            .is_err()
        {
            return json(StatusCode::SERVICE_UNAVAILABLE, ERROR);
        }
        response
            .await
            .unwrap_or_else(|_| json(StatusCode::INTERNAL_SERVER_ERROR, ERROR))
    }
}

fn produce(
    selected: Selection,
    timeout: Option<Duration>,
    slot: Permit,
    input: Input,
    reply: oneshot::Sender<Response>,
) {
    if reply.is_closed() {
        return;
    }
    let Ok((q, mime)) = input.decode() else {
        drop(slot);
        let _ = reply.send(diagnosed(
            json(
                StatusCode::BAD_REQUEST,
                r#"{"error":"invalid request or unknown field"}"#,
            ),
            INVALID,
        ));
        return;
    };
    let view = match selected.read(|| reply.is_closed()) {
        Ok(view) => view,
        Err(failure) => {
            drop(slot);
            let unavailable = |body| json(StatusCode::SERVICE_UNAVAILABLE, body);
            let snapshot = || unavailable(r#"{"error":"snapshot unavailable"}"#);
            let response = match failure {
                graphs::Failure::Closed => return,
                graphs::Failure::Capacity => {
                    unavailable(r#"{"error":"graph capacity unavailable"}"#)
                }
                graphs::Failure::Unavailable => snapshot(),
                graphs::Failure::Open(advice) => diagnosed(snapshot(), advice),
            };
            let _ = reply.send(response);
            return;
        }
    };
    let deadline = timeout.map(|limit| Instant::now() + limit);
    let cancel = deadline.map_or_else(CancelToken::new, CancelToken::with_deadline);
    let (body, mut out) = output::stream(&cancel, deadline);
    if reply
        .send(([(header::CONTENT_TYPE, mime)], body).into_response())
        .is_err()
    {
        return;
    }
    if wire::dispatch(view.engine(), q, &cancel, &mut out).is_ok() {
        let _ = out.flush();
    }
    // Do not retry a failed write or publish a success marker on drop.
    // Free the query slot before EOF can wake the next sequential client.
    let (channel, _) = out.into_parts();
    drop(view);
    drop(slot);
    drop(channel);
}
