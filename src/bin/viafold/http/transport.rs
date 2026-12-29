//! Bound accepted sockets independently from the work and queue limits.
//! A request header and a blocked socket write have separate deadlines.
//! Neither timer limits how long the service may spend routing.
use axum::{Router, serve::Listener};
use hyper::server::conn::http1;
use hyper_util::{
    rt::{TokioIo, TokioTimer},
    service::TowerToHyperService,
};
use std::io::{self, IoSlice};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpListener;
use tokio::sync::Semaphore;
use tokio::time::{Sleep, sleep};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Limits {
    pub(super) connections: u16,
    pub(super) timeout: Duration,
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
    mut listener: TcpListener,
    app: Router,
    limits: Limits,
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
        let (socket, _) = Listener::accept(&mut listener).await;
        let io = TokioIo::new(Writer::new(socket, limits.timeout));
        let service = TowerToHyperService::new(app.clone());
        let connection = http.serve_connection(io, service);
        tokio::spawn(async move {
            let _slot = slot;
            // A disconnect or protocol error ends only this client.
            // Hyper errors can contain client data. Keep logs empty.
            let _ = connection.await;
        });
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
