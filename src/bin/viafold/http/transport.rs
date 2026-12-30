//! Bound accepted sockets independently from the work and queue limits.
//! A request header and a blocked socket write have separate deadlines.
//! Neither timer limits how long the service may spend routing.
mod upload;
pub(super) use upload::Upload;

use axum::{Router, serve::Listener};
use hyper::server::conn::http1;
use hyper_util::{
    rt::{TokioIo, TokioTimer},
    service::TowerToHyperService,
};
use std::io::{self, IoSlice};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Semaphore, watch};
use tokio::time::{Sleep, sleep};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Limits {
    pub(super) connections: u16,
    pub(super) tcp_nodelay: bool,
    pub(super) timeout: Duration,
    pub(super) shutdown: Duration,
}

impl Limits {
    fn protocol(self) -> http1::Builder {
        let mut http = http1::Builder::new();
        http.timer(TokioTimer::new())
            .header_read_timeout(self.timeout);
        http
    }
}

pub(super) async fn serve(
    listener: TcpListener,
    app: Router,
    limits: Limits,
    watch_uploads: bool,
    stop: impl Future<Output = ()>,
) -> Result<(), String> {
    let (closing, _) = watch::channel(());
    // Drop the accept future and its listener before notifying existing
    // sockets. This also releases a slot reserved for the next accept.
    tokio::select! {
        biased;
        () = stop => {}
        result = accept(listener, app, limits, watch_uploads, &closing) => return result,
    }
    finish(closing, limits.shutdown).await
}

async fn finish(closing: watch::Sender<()>, limit: Duration) -> Result<(), String> {
    closing.send_replace(());
    tokio::time::timeout(limit, closing.closed())
        .await
        .map_err(|_| "HTTP shutdown deadline reached".to_owned())
}

async fn accept_socket(listener: &mut TcpListener, tcp_nodelay: bool) -> TcpStream {
    let (socket, _) = Listener::accept(listener).await;
    if tcp_nodelay {
        // Headers, a short row and the final chunk can be separate writes.
        // Avoid waiting for a delayed ACK. Keep the connection usable if
        // the platform rejects this hint.
        let _ = socket.set_nodelay(true);
    }
    socket
}

async fn accept(
    mut listener: TcpListener,
    app: Router,
    limits: Limits,
    watch_uploads: bool,
    closing: &watch::Sender<()>,
) -> Result<(), String> {
    let slots = Arc::new(Semaphore::new(usize::from(limits.connections)));
    let http = limits.protocol();
    loop {
        // Leave excess connections in the OS listen queue. Reserve
        // before accept so even an incomplete header uses one place.
        let slot = slots
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| "HTTP listener closed")?;
        let socket = accept_socket(&mut listener, limits.tcp_nodelay).await;
        let router = app.clone();
        let http = http.clone();
        let closing = closing.subscribe();
        tokio::spawn(async move {
            let _slot = slot;
            if watch_uploads {
                let (read, write) = socket.into_split();
                let upload = Upload::new(read);
                let io = tokio::io::join(upload.clone(), write);
                drive(io, router, http, limits.timeout, closing, Some(upload)).await;
            } else {
                drive(socket, router, http, limits.timeout, closing, None).await;
            }
        });
    }
}

/// Hold one receiver until the socket finishes. A disconnect or protocol
/// error ends only this client. Hyper errors can contain request data.
async fn drive<T: AsyncRead + AsyncWrite + Unpin>(
    socket: T,
    app: Router,
    http: http1::Builder,
    timeout: Duration,
    mut closing: watch::Receiver<()>,
    upload: Option<Upload>,
) {
    let io = TokioIo::new(Writer::new(socket, timeout));
    // Hyper treats even an incomplete first header as a busy socket.
    // Wait only after the service has received a complete request head.
    let started = AtomicBool::new(false);
    let service = TowerToHyperService::new(app);
    let connection = http.serve_connection(
        io,
        hyper::service::service_fn(|mut request: hyper::Request<hyper::body::Incoming>| {
            started.store(true, Ordering::Relaxed);
            if let Some(upload) = &upload
                && request.method() == hyper::Method::POST
            {
                request.extensions_mut().insert(upload.clone());
            }
            hyper::service::Service::call(&service, request)
        }),
    );
    tokio::pin!(connection);
    tokio::select! {
        biased;
        _ = closing.changed() => {
            if started.load(Ordering::Relaxed) {
                connection.as_mut().graceful_shutdown();
                let _ = connection.await;
            }
        }
        _ = &mut connection => {}
    }
}

/// TCP flush and shutdown do not buffer application data. Arm a timer
/// only when a write cannot progress, and clear it after a ready poll.
struct Writer<T> {
    stream: T,
    timeout: Duration,
    stalled: Option<Pin<Box<Sleep>>>,
}

impl<T> Writer<T> {
    fn new(stream: T, timeout: Duration) -> Self {
        Self {
            stream,
            timeout,
            stalled: None,
        }
    }

    // A socket and its timer can wake together. Check before writing,
    // since any bytes passed to the transport cannot be taken back.
    fn check_stall(&self) -> io::Result<()> {
        if self
            .stalled
            .as_ref()
            .is_some_and(|timer| tokio::time::Instant::now() >= timer.deadline())
        {
            return Err(io::ErrorKind::TimedOut.into());
        }
        Ok(())
    }

    fn progress(
        &mut self,
        cx: &mut Context<'_>,
        written: Poll<io::Result<usize>>,
    ) -> Poll<io::Result<usize>> {
        if written.is_ready() {
            self.stalled = None;
            return written;
        }
        let deadline = self
            .stalled
            .get_or_insert_with(|| Box::pin(sleep(self.timeout)));
        if deadline.as_mut().poll(cx).is_ready() {
            return Poll::Ready(Err(io::ErrorKind::TimedOut.into()));
        }
        Poll::Pending
    }
}

impl<T: AsyncRead + Unpin> AsyncRead for Writer<T> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(cx, buf)
    }
}

impl<T: AsyncWrite + Unpin> AsyncWrite for Writer<T> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        self.check_stall()?;
        let written = Pin::new(&mut self.stream).poll_write(cx, buf);
        self.progress(cx, written)
    }

    fn is_write_vectored(&self) -> bool {
        self.stream.is_write_vectored()
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        self.check_stall()?;
        let written = Pin::new(&mut self.stream).poll_write_vectored(cx, bufs);
        self.progress(cx, written)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests;
