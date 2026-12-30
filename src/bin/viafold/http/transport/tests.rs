//! Check accepted TCP sockets and use a paused clock for transport deadlines.
use super::*;
use axum::response::IntoResponse;
use hyper::service::service_fn;
use std::convert::Infallible;
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream, duplex};
use tokio::task::JoinHandle;
use tokio::time::{Instant, timeout};

#[tokio::test]
async fn accepted_sockets_use_the_requested_no_delay_policy() {
    let mut listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let address = listener.local_addr().unwrap();
    for enabled in [false, true, true, false] {
        let _client = TcpStream::connect(address).await.unwrap();
        let server = accept_socket(&mut listener, enabled).await;
        assert_eq!(server.nodelay().unwrap(), enabled);
    }
}

const SECOND: Duration = Duration::from_secs(1);

fn run(future: impl Future<Output = ()>) {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .unwrap()
        .block_on(async {
            timeout(SECOND * 10, future)
                .await
                .expect("transport made no progress")
        });
}

fn connect(delay: Duration, body: String) -> (DuplexStream, JoinHandle<hyper::Result<()>>) {
    let limits = Limits {
        connections: 1,
        tcp_nodelay: false,
        timeout: SECOND,
        shutdown: SECOND,
    };
    let (client, server) = duplex(4096);
    let response = service_fn(move |_| {
        let body = body.clone();
        async move {
            sleep(delay).await;
            Ok::<_, Infallible>(body.into_response())
        }
    });
    let io = TokioIo::new(Writer::new(server, limits.timeout));
    (
        client,
        tokio::spawn(limits.protocol().serve_connection(io, response)),
    )
}

#[test]
fn the_complete_header_must_arrive_before_the_deadline() {
    run(async {
        let (mut client, server) = connect(Duration::ZERO, "hello".to_owned());
        let start = Instant::now();
        client.write_all(b"GET / HTTP/1.1\r\n").await.unwrap();
        sleep(Duration::from_millis(650)).await;
        client.write_all(b"Host: localhost\r\n").await.unwrap();
        assert!(server.await.unwrap().unwrap_err().is_timeout());
        assert!(start.elapsed() >= SECOND);
        assert!(start.elapsed() < Duration::from_millis(1500));
    });
}

#[test]
fn a_long_request_can_finish_before_idle_keep_alive_expires() {
    run(async {
        let (mut client, server) = connect(SECOND * 3, "hello".to_owned());
        let start = Instant::now();
        client
            .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n")
            .await
            .unwrap();
        let mut bytes = Vec::new();
        client.read_to_end(&mut bytes).await.unwrap();
        assert!(bytes.starts_with(b"HTTP/1.1 200"));
        assert!(bytes.ends_with(b"hello"));
        assert!(server.await.unwrap().unwrap_err().is_timeout());
        assert!(start.elapsed() >= SECOND * 4);
        assert!(start.elapsed() < SECOND * 5);
    });
}

#[test]
fn progressing_writes_reset_the_stall_deadline() {
    run(async {
        let (out, mut input) = duplex(1);
        let mut writer = Writer::new(out, SECOND);
        let read = tokio::spawn(async move {
            for byte in b"ab" {
                sleep(Duration::from_millis(650)).await;
                assert_eq!(input.read_u8().await.unwrap(), *byte);
            }
            input
        });
        let start = Instant::now();
        writer.write_all(b"abc").await.unwrap();
        writer.flush().await.unwrap();
        let mut input = read.await.unwrap();
        assert!(start.elapsed() > SECOND);
        let blocked = Instant::now();
        let err = writer
            .write_vectored(&[IoSlice::new(b"d"), IoSlice::new(b"e")])
            .await
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
        assert!(blocked.elapsed() >= SECOND);
        assert_eq!(input.read_u8().await.unwrap(), b'c');
        writer.shutdown().await.unwrap();
    });
}
#[test]
fn the_http_driver_stops_writing_a_response_when_the_peer_never_reads() {
    run(async {
        let start = Instant::now();
        let (mut client, server) = connect(Duration::ZERO, "x".repeat(128 * 1024));
        client
            .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
        // Keep the receiver open without freeing buffer space. No other
        // request can be pending on a connection marked for closure.
        let error = server.await.unwrap().unwrap_err();
        let source = std::error::Error::source(&error)
            .and_then(|e| e.downcast_ref::<io::Error>())
            .expect("socket error");
        assert_eq!(source.kind(), io::ErrorKind::TimedOut);
        assert!(start.elapsed() >= SECOND);
        assert!(start.elapsed() < SECOND * 2);
    });
}

fn start_request(delay: Duration) -> (DuplexStream, watch::Sender<()>, Arc<tokio::sync::Notify>) {
    let limits = Limits {
        connections: 1,
        tcp_nodelay: false,
        timeout: SECOND * 20,
        shutdown: SECOND,
    };
    let (client, socket) = duplex(4096);
    let (closing, receiver) = watch::channel(());
    let signal = Arc::new(tokio::sync::Notify::new());
    let started = Arc::clone(&signal);
    let router = Router::new().route(
        "/",
        axum::routing::get(move || {
            let signal = Arc::clone(&signal);
            async move {
                signal.notify_one();
                sleep(delay).await;
                "done"
            }
        }),
    );
    tokio::spawn(drive(
        socket,
        router,
        limits.protocol(),
        limits.timeout,
        receiver,
        None,
    ));
    (client, closing, started)
}

const GET: &[u8] = b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n";

#[test]
fn shutdown_finishes_one_started_response_then_closes_keep_alive() {
    run(async {
        let (mut client, closing, started) = start_request(SECOND);
        client.write_all(GET).await.unwrap();
        started.notified().await;
        client.write_all(GET).await.unwrap();
        finish(closing, SECOND * 2).await.unwrap();
        let mut bytes = String::new();
        client.read_to_string(&mut bytes).await.unwrap();
        assert_eq!(bytes.matches("HTTP/1.1 200").count(), 1);
        assert!(bytes.ends_with("done"));
    });
}

#[test]
fn an_incomplete_first_header_cannot_consume_the_shutdown_period() {
    run(async {
        let (mut client, closing, _) = start_request(SECOND);
        client.write_all(b"GET / HTTP/1.1\r\n").await.unwrap();
        tokio::task::yield_now().await;
        finish(closing, SECOND).await.unwrap();
        assert_eq!(client.read(&mut [0]).await.unwrap(), 0);
    });
}

#[test]
fn shutdown_bounds_the_whole_drain() {
    run(async {
        let (mut client, closing, started) = start_request(SECOND * 5);
        client.write_all(GET).await.unwrap();
        started.notified().await;
        let start = Instant::now();
        assert!(finish(closing, SECOND).await.is_err());
        assert_eq!(start.elapsed(), SECOND);
    });
}

#[test]
fn shutdown_does_not_dispatch_a_head_waiting_in_the_socket() {
    run(async {
        let (mut client, closing, started) = start_request(SECOND * 5);
        // Keep the new connection off the executor until the signal is sent.
        client.write_all(GET).await.unwrap();
        finish(closing, SECOND).await.unwrap();
        assert_eq!(client.read(&mut [0]).await.unwrap(), 0);
        assert!(timeout(Duration::ZERO, started.notified()).await.is_err());
    });
}

#[test]
fn a_newly_writable_socket_cannot_revive_an_expired_write() {
    run(async {
        for vectored in [false, true] {
            for elapsed in [999, 1000, 1001] {
                let (out, mut input) = duplex(1);
                let mut writer = Writer::new(out, SECOND);
                writer.write_all(b"a").await.unwrap();
                let mut write = || {
                    let mut cx = Context::from_waker(std::task::Waker::noop());
                    let stream = Pin::new(&mut writer);
                    if vectored {
                        stream.poll_write_vectored(&mut cx, &[IoSlice::new(b"b")])
                    } else {
                        stream.poll_write(&mut cx, b"b")
                    }
                };
                assert!(write().is_pending());
                tokio::time::advance(Duration::from_millis(elapsed)).await;
                assert_eq!(input.read_u8().await.unwrap(), b'a');
                match write() {
                    Poll::Ready(Ok(1)) if elapsed < 1000 => {}
                    Poll::Ready(Err(e)) if elapsed >= 1000 => {
                        assert_eq!(e.kind(), io::ErrorKind::TimedOut);
                    }
                    result => panic!("write at {elapsed} ms, vectored={vectored}: {result:?}"),
                }
                writer.shutdown().await.unwrap();
                let mut received = Vec::new();
                input.read_to_end(&mut received).await.unwrap();
                assert_eq!(received, if elapsed < 1000 { &b"b"[..] } else { &[] });
            }
        }
    });
}
