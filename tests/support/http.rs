//! Drive the real router over in-memory requests, including backpressure.
use super::*;
use axum::body::Body;
use serde_json::{Value, json};
use std::ffi::OsString;
use std::io;
use tokio::runtime::Builder;
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;
use tower::ServiceExt;
use viafold::Engine;
use viafold::kernel::{BuildOptions, build_from_bytes};

fn router(
    engine: Arc<Graph>,
    admission: Admission,
    port: u16,
    query_timeout: Option<Duration>,
) -> Router {
    let state = Arc::new(Service {
        networks: Networks::Single(engine),
        admission,
        workers: Workers::new(1),
        query_timeout,
    });
    routes(state, port)
}

fn graph() -> Engine {
    Engine::new(
        build_from_bytes(
            include_bytes!("../fixtures/grid.osm.pbf"),
            &[("fixture.zip", include_bytes!("../fixtures/fixture.zip"))],
            &BuildOptions::default(),
        )
        .unwrap(),
    )
    .unwrap()
}

pub(super) fn get(path: &str) -> Request {
    Request::get(path)
        .header("host", "localhost:8080")
        .body(Body::empty())
        .unwrap()
}

pub(super) fn post_body(data: impl Into<Body>) -> Request {
    Request::post("/v1/query")
        .header("host", "127.0.0.1:8080")
        .header("content-type", "application/json; charset=utf-8")
        .body(data.into())
        .unwrap()
}

pub(super) async fn read(app: &Router, req: Request, status: StatusCode) -> Vec<u8> {
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), status);
    assert_eq!(resp.headers()[header::CACHE_CONTROL], "no-store");
    to_bytes(resp.into_body(), 1 << 20).await.unwrap().to_vec()
}

#[test]
fn serve_flags_are_bounded_and_unambiguous() {
    fn parse(flags: &str) -> Result<Config, String> {
        Config::parse(
            &flags
                .split_ascii_whitespace()
                .map(OsString::from)
                .collect::<Vec<_>>(),
        )
    }
    assert_eq!(
        parse("").unwrap(),
        Config {
            port: 8787,
            workers: 1,
            routing_threads: None,
            transport: transport::Limits {
                connections: 128,
                tcp_nodelay: false,
                timeout: Duration::from_secs(120),
                shutdown: Duration::from_secs(30)
            },
            refresh_s: None,
            queue: None,
            query_timeout: None,
        }
    );
    assert_eq!(
        parse("--workers 8 --port 0").unwrap(),
        Config {
            port: 0,
            workers: 8,
            routing_threads: None,
            transport: transport::Limits {
                connections: 128,
                tcp_nodelay: false,
                timeout: Duration::from_secs(120),
                shutdown: Duration::from_secs(30)
            },
            refresh_s: None,
            queue: None,
            query_timeout: None,
        }
    );
    assert_eq!(
        parse("--query-timeout-s 40").unwrap().query_timeout,
        Some(Duration::from_secs(40))
    );
    for (flags, total) in [
        ("--routing-threads 8 --workers 8", 8),
        ("--workers 4 --routing-threads 6", 6),
        ("--routing-threads 64 --workers 8", 64),
    ] {
        assert_eq!(parse(flags).unwrap().total_threads(), total);
    }
    for ms in [1, 10000] {
        assert_eq!(
            parse(&format!("--queue-timeout-ms {ms}")).unwrap().queue,
            Some(admission::Waiting {
                capacity: 1,
                timeout: Duration::from_millis(ms),
            })
        );
    }
    for queued in [1, 24, 65535] {
        let flags = format!("--workers 8 --max-queued {queued} --queue-timeout-ms 1000");
        assert_eq!(
            parse(&flags).unwrap().queue,
            Some(admission::Waiting {
                capacity: queued,
                timeout: Duration::from_secs(1),
            })
        );
    }
    for seconds in [1, 86400] {
        let config = parse(&format!("--shutdown-timeout-s {seconds}")).unwrap();
        assert_eq!(config.transport.shutdown, Duration::from_secs(seconds));
    }
    for n in [1, 65535] {
        let config = parse(&format!(
            "--max-connections {n} --connection-timeout-s 86400"
        ))
        .unwrap();
        assert_eq!(config.transport.connections, n);
        assert_eq!(config.transport.timeout, Duration::from_secs(86400));
    }
    for value in ["on", "off"] {
        let config = parse(&format!("--tcp-nodelay {value}")).unwrap();
        assert_eq!(config.transport.tcp_nodelay, value == "on");
    }
    for input in [
        "--tcp-nodelay",
        "--tcp-nodelay invalid",
        "--tcp-nodelay off --tcp-nodelay on",
        "--max-connections",
        "--max-connections 0",
        "--max-connections 65536",
        "--max-connections 10 --max-connections 1",
        "--shutdown-timeout-s",
        "--shutdown-timeout-s 0",
        "--shutdown-timeout-s 86401",
        "--shutdown-timeout-s 10 --shutdown-timeout-s 2",
        "--connection-timeout-s",
        "--connection-timeout-s 0",
        "--connection-timeout-s 86401",
        "--connection-timeout-s 10 --connection-timeout-s 2",
        "--max-queued",
        "--max-queued 1",
        "--queue-timeout-ms 100 --max-queued 0",
        "--queue-timeout-ms 100 --max-queued -1",
        "--queue-timeout-ms 100 --max-queued 65536",
        "--max-queued 1 --max-queued 2 --queue-timeout-ms 100",
        "--queue-timeout-ms",
        "--queue-timeout-ms 0",
        "--queue-timeout-ms 10001",
        "--queue-timeout-ms -1",
        "--queue-timeout-ms 10 --queue-timeout-ms 20",
        "--routing-threads",
        "--routing-threads 0",
        "--routing-threads 1 --workers 2",
        "--routing-threads 9",
        "--workers 8 --routing-threads 65",
        "--routing-threads 1 --routing-threads 1",
        "--query-timeout-s",
        "--query-timeout-s 0",
        "--query-timeout-s 86401",
        "--query-timeout-s 5 --query-timeout-s 5",
        "--host any",
        "--workers 0",
        "--refresh-s 0",
        "--refresh-s 1 --refresh-s 2",
        "--workers 9",
        "--port -1",
        "--port 65536",
        "--port 3 --port 3",
        "--port",
        "--workers",
        "--workers 1 --workers 2",
    ] {
        assert!(parse(input).is_err());
    }
}

#[test]
fn single_and_streamed_output_agree_with_the_cli() {
    Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let engine = Graph::from(graph());
            let app = router(
                Arc::new(graph().into()),
                Admission::new(1, None),
                8080,
                None,
            );
            let health = read(&app, get("/healthz"), StatusCode::OK).await;
            assert_eq!(
                serde_json::from_slice::<Value>(&health).unwrap(),
                json!({"status":"ok"})
            );
            assert_eq!(
                read(&app, get("/readyz"), StatusCode::OK).await,
                br#"{"status":"ready"}"#
            );
            let info = read(&app, get("/v1/info"), StatusCode::OK).await;
            assert_eq!(
                info,
                read(&app, post_body(r#"{"op":"info"}"#), StatusCode::OK).await
            );
            for line in include_str!("../../examples/transfer.ndjson").lines() {
                let mut reference = Vec::new();
                wire::stream(&engine, None, line.as_bytes(), &mut reference).unwrap();
                assert_eq!(reference, read(&app, post_body(line), StatusCode::OK).await);
            }
            let domain = read(
                &app,
                post_body(r#"{"op":"snap","points":[]}"#),
                StatusCode::OK,
            )
            .await;
            assert_eq!(
                serde_json::from_slice::<Value>(&domain).unwrap()["type"],
                "error"
            );
            let body = json!({"op":"snap","points":vec![[-77.05,38.9];4096]}).to_string();
            let big = read(&app, post_body(body), StatusCode::OK).await;
            assert!(big.len() > 4 * output::CHUNK);
            assert_eq!(
                serde_json::from_slice::<Value>(&big).unwrap()["projections"]
                    .as_array()
                    .unwrap()
                    .len(),
                4096
            );
        })
}

#[test]
fn reservations_precede_body_reads_and_interrupted_outputs_release_slots() {
    Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let service = Arc::new(Service {
                networks: Networks::Single(Arc::new(graph().into())),
                workers: Workers::new(1),
                admission: Admission::new(1, None),
                query_timeout: None,
            });
            let state = State(service.clone());
            let slot = service.admission.enter(None).await.unwrap();
            assert_eq!(
                info(state.clone(), get("/v1/info")).await.status(),
                StatusCode::SERVICE_UNAVAILABLE
            );
            let refused = query(state.clone(), post_body("{}")).await;
            assert_eq!(refused.status(), StatusCode::SERVICE_UNAVAILABLE);
            assert_eq!(refused.headers()[header::CONNECTION], "close");
            drop(slot);
            let data = json!({"op":"snap","points":vec![[-77.05,38.9];4096]}).to_string();
            let reply = query(state.clone(), post_body(data)).await;
            assert_eq!(reply.status(), StatusCode::OK);
            drop(reply);
            let permit =
                tokio::time::timeout(Duration::from_secs(5), service.admission.reserve_all(1))
                    .await
                    .unwrap();
            drop(permit);
            assert_eq!(info(state, get("/v1/info")).await.status(), StatusCode::OK);
        })
}

#[test]
fn reject_browser_hosts_oversize_malformed_and_slow_bodies() {
    Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .build()
        .unwrap()
        .block_on(async {
            let app = router(
                Arc::new(graph().into()),
                Admission::new(1, None),
                8080,
                None,
            );
            for host in ["example.org", "127.0.0.1:9999", "localhost", "[::1]:8080"] {
                let req = Request::get("/healthz")
                    .header("host", host)
                    .body(Body::empty())
                    .unwrap();
                read(&app, req, StatusCode::FORBIDDEN).await;
            }
            let mut req = post_body("{}");
            req.headers_mut()
                .insert(header::ORIGIN, "null".parse().unwrap());
            read(&app, req, StatusCode::FORBIDDEN).await;
            read(&app, get("/healthz?x=1"), StatusCode::FORBIDDEN).await;
            read(&app, get("/readyz?x=1"), StatusCode::FORBIDDEN).await;
            let mut req = post_body("{}");
            req.headers_mut().remove(header::CONTENT_TYPE);
            read(&app, req, StatusCode::UNSUPPORTED_MEDIA_TYPE).await;
            let mut req = post_body("{}");
            req.headers_mut()
                .insert(header::CONTENT_ENCODING, "gzip".parse().unwrap());
            read(&app, req, StatusCode::UNSUPPORTED_MEDIA_TYPE).await;
            let bad = read(
                &app,
                post_body(r#"{"op":"info","untrusted":1234}"#),
                StatusCode::BAD_REQUEST,
            )
            .await;
            assert!(!String::from_utf8(bad).unwrap().contains("untrusted"));
            read(
                &app,
                post_body(vec![b' '; (1 << 20) + 1]),
                StatusCode::PAYLOAD_TOO_LARGE,
            )
            .await;
            let (_sender, receiver) = mpsc::channel::<io::Result<Bytes>>(1);
            let slow = Body::from_stream(ReceiverStream::new(receiver));
            read(&app, post_body(slow), StatusCode::REQUEST_TIMEOUT).await;
        })
}

#[test]
fn an_expired_search_returns_one_error_and_releases_capacity() {
    Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let engine = Arc::new(Graph::from(graph()));
            let app = router(
                engine.clone(),
                Admission::new(1, None),
                8080,
                Some(Duration::ZERO),
            );
            let ordinary = router(
                engine,
                Admission::new(1, None),
                8080,
                Some(Duration::from_secs(60)),
            );
            for input in include_str!("../../examples/transfer.ndjson")
                .lines()
                .chain(include_str!("../../examples/deadlines.ndjson").lines())
            {
                let bytes = read(&app, post_body(input), StatusCode::OK).await;
                let response: Value = serde_json::from_slice(&bytes).unwrap();
                assert_eq!(response["type"], "error");
                assert!(response["message"].as_str().unwrap().contains("cancelled"));
                let complete = read(&ordinary, post_body(input), StatusCode::OK).await;
                assert!(!String::from_utf8(complete).unwrap().contains("error"));
            }
            let health = read(&app, get("/healthz"), StatusCode::OK).await;
            assert_eq!(
                serde_json::from_slice::<Value>(&health).unwrap(),
                json!({"status":"ok"})
            );
        });
}

#[test]
fn slow_readers_cannot_starve_health_or_keep_all_slots_past_their_deadlines() {
    Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let engine = Arc::new(Graph::from(graph().with_routing_threads(8, 8).unwrap()));
            let service = Arc::new(Service {
                networks: Networks::Single(engine),
                workers: Workers::new(8),
                admission: Admission::new(8, None),
                query_timeout: Some(Duration::from_millis(200)),
            });
            let app = routes(service.clone(), 8080);

            let request = json!({"op":"snap","points":vec![[-77.05,38.9];4096]}).to_string();
            let mut stalled = Vec::new();
            for _ in 0..8 {
                let response = app
                    .clone()
                    .oneshot(post_body(request.clone()))
                    .await
                    .unwrap();
                assert_eq!(response.status(), StatusCode::OK);
                stalled.push(response);
            }
            read(&app, get("/healthz"), StatusCode::OK).await;
            read(&app, get("/readyz"), StatusCode::OK).await;
            // Keep the response handles alive. A request deadline must
            // free capacity even if no receiver ever reads or disconnects.
            let permits =
                tokio::time::timeout(Duration::from_secs(5), service.admission.reserve_all(8))
                    .await
                    .unwrap();
            drop(permits);
            read(&app, get("/v1/info"), StatusCode::OK).await;

            for response in stalled {
                let partial = to_bytes(response.into_body(), 1 << 20).await.unwrap();
                assert!(partial.len() <= 4 * output::CHUNK);
                assert!(serde_json::from_slice::<Value>(&partial).is_err());
            }
        });
}

#[test]
fn queued_uploads_leave_the_body_unread_until_a_worker_is_available() {
    Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .build()
        .unwrap()
        .block_on(async {
            let service = Arc::new(Service {
                networks: Networks::Single(Arc::new(graph().into())),
                workers: Workers::new(1),
                admission: Admission::new(
                    1,
                    Some(admission::Waiting {
                        capacity: 1,
                        timeout: Duration::from_millis(100),
                    }),
                ),
                query_timeout: None,
            });
            let app = routes(service.clone(), 8080);
            let held = service.admission.enter(None).await.unwrap();
            let (sender, receiver) = mpsc::channel::<io::Result<Bytes>>(1);
            sender
                .try_send(Ok(Bytes::from_static(br#"{"op":"info"}"#)))
                .unwrap();
            let body = Body::from_stream(ReceiverStream::new(receiver));
            let mut pending = Box::pin(query(State(service.clone()), post_body(body)));
            let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
            assert!(pending.as_mut().poll(&mut cx).is_pending());
            assert_eq!(sender.capacity(), 0);
            read(&app, get("/healthz"), StatusCode::OK).await;
            read(&app, get("/readyz"), StatusCode::OK).await;
            let busy = read(&app, get("/v1/info"), StatusCode::SERVICE_UNAVAILABLE).await;
            assert_eq!(busy, br#"{"error":"all query slots busy"}"#);
            assert_eq!(sender.capacity(), 0);
            tokio::time::advance(Duration::from_millis(100)).await;
            let timeout = pending.await;
            assert_eq!(timeout.status(), StatusCode::SERVICE_UNAVAILABLE);
            assert_eq!(timeout.headers()[header::CONNECTION], "close");
            assert!(sender.is_closed());
            drop(held);
            read(&app, get("/v1/info"), StatusCode::OK).await;
        });
}

#[test]
fn readiness_follows_the_snapshot_policy_without_disclosing_feed_details() {
    Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let engine = graph()
                .with_realtime(
                    "fixture",
                    20260715,
                    include_bytes!("../fixtures/delayed.pb"),
                    None,
                )
                .unwrap();
            let mut expired = Graph::from(engine);
            expired.require_current_snapshot();
            let app = router(Arc::new(expired), Admission::new(1, None), 8080, None);
            read(&app, get("/healthz"), StatusCode::OK).await;
            assert_eq!(
                read(&app, get("/readyz"), StatusCode::SERVICE_UNAVAILABLE).await,
                br#"{"status":"unavailable"}"#
            );
            read(&app, get("/v1/info"), StatusCode::SERVICE_UNAVAILABLE).await;
        });
}

#[test]
fn a_completed_upload_cannot_revive_an_expired_body_read() {
    Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .build()
        .unwrap()
        .block_on(async {
            let service = Arc::new(Service {
                networks: Networks::Single(Arc::new(graph().into())),
                workers: Workers::new(1),
                admission: Admission::new(1, None),
                query_timeout: None,
            });
            let one_ms = Duration::from_millis(1);
            for elapsed in [READ_TIMEOUT - one_ms, READ_TIMEOUT, READ_TIMEOUT + one_ms] {
                let (sender, receiver) = mpsc::channel::<io::Result<Bytes>>(1);
                let body = Body::from_stream(ReceiverStream::new(receiver));
                let mut request = Box::pin(query(State(service.clone()), post_body(body)));
                let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
                assert!(request.as_mut().poll(&mut cx).is_pending());
                tokio::time::advance(elapsed).await;
                sender
                    .try_send(Ok(Bytes::from_static(br#"{"op":"info"}"#)))
                    .unwrap();
                drop(sender);
                let reply = request.await;
                if elapsed < READ_TIMEOUT {
                    assert_eq!(reply.status(), StatusCode::OK);
                    to_bytes(reply.into_body(), 1 << 20).await.unwrap();
                } else {
                    assert_eq!(reply.status(), StatusCode::REQUEST_TIMEOUT);
                    assert_eq!(reply.headers()[header::CONNECTION], "close");
                }
                assert!(service.admission.enter(None).await.is_some());
            }
        });
}

#[tokio::test]
async fn refused_worker_releases_the_permit_without_claiming_a_busy_queue() {
    let service = Arc::new(Service {
        networks: Networks::Single(Arc::new(graph().into())),
        admission: Admission::new(1, None),
        workers: Workers::new(0),
        query_timeout: None,
    });
    let app = routes(service.clone(), 8080);
    for req in [get("/v1/info"), post_body(r#"{"op":"info"}"#)] {
        let reply = read(&app, req, StatusCode::SERVICE_UNAVAILABLE).await;
        assert_eq!(reply, br#"{"error":"request worker unavailable"}"#);
        drop(service.admission.try_enter(None).unwrap());
        assert_eq!(
            read(&app, get("/healthz"), StatusCode::OK).await,
            br#"{"status":"ok"}"#
        );
    }
}
