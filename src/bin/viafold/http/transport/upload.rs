//! Hyper waits for the application to poll a request body. While a
//! caller is waiting to upload, observe a TCP close without reading or
//! buffering that body. Keep one descriptor and one connection task.
use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, ready};
use tokio::io::{AsyncRead, ReadBuf};
use tokio::net::{TcpStream, tcp::OwnedReadHalf};

#[derive(Clone)]
pub(in crate::http) struct Upload(Arc<OwnedReadHalf>);

impl Upload {
    pub(super) fn new(reader: OwnedReadHalf) -> Self {
        Self(Arc::new(reader))
    }

    fn socket(&self) -> &TcpStream {
        self.0.as_ref().as_ref()
    }

    /// The HTTP driver is the only consumer. Once a byte is waiting,
    /// another peek would return it immediately. Defer to admission or
    /// timeout instead of polling in a loop or reading ahead.
    pub(in crate::http) async fn closed(&self) {
        loop {
            match self.socket().peek(&mut [0]).await {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Ok(0) | Err(_) => return,
                Ok(_) => std::future::pending::<()>().await,
            }
        }
    }
}

impl AsyncRead for Upload {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if buffer.remaining() == 0 {
            return Poll::Ready(Ok(()));
        }
        let socket = self.socket();
        loop {
            ready!(socket.poll_read_ready(cx))?;
            match socket.try_read_buf(buffer) {
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => continue,
                result => return Poll::Ready(result.map(|_| ())),
            }
        }
    }
}
