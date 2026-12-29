//! Use a paused clock and an in-memory stream for transport deadlines.
use super::*;
use axum::response::IntoResponse;
use hyper::service::service_fn;
use std::convert::Infallible;
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream, duplex};
use tokio::task::JoinHandle;
use tokio::time::{Instant, timeout};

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
        timeout: SECOND,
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
