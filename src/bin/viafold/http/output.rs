//! Bounded transport from a blocking producer to the HTTP response.
use axum::body::{Body, Bytes};
use std::io::{self, BufWriter, Write};
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tokio_stream::Stream;
use tokio_stream::wrappers::ReceiverStream;
use viafold::CancelToken;

#[cfg(test)]
#[path = "../../../../tests/support/http_output.rs"]
mod tests;

pub(super) const CHUNK: usize = 16 * 1024;
const QUEUED: usize = 4;
pub(super) const QUEUED_BYTES: usize = QUEUED * CHUNK;
const SEND_TIMEOUT: Duration = Duration::from_secs(30);

pub(super) fn stream(
    cancel: &CancelToken,
    deadline: Option<Instant>,
) -> (Body, BufWriter<Channel>) {
    let (sender, reader) = mpsc::channel(QUEUED);
    let response = Results {
        reader: ReceiverStream::new(reader),
        cancel: cancel.clone(),
    };
    (
        Body::from_stream(response),
        BufWriter::with_capacity(CHUNK, Channel { sender, deadline }),
    )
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

pub(super) struct Channel {
    sender: mpsc::Sender<io::Result<Bytes>>,
    deadline: Option<Instant>,
}

impl Write for Channel {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if data.is_empty() {
            return Ok(0);
        }
        let n = data.len().min(CHUNK);
        let chunk = Ok(Bytes::copy_from_slice(&data[..n]));
        // A writable channel can still deliver a cancellation record.
        let pending = match self.sender.try_send(chunk) {
            Ok(()) => return Ok(n),
            Err(mpsc::error::TrySendError::Closed(_)) => {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            Err(mpsc::error::TrySendError::Full(chunk)) => chunk,
        };
        let wait = self.deadline.map_or(SEND_TIMEOUT, |end| {
            end.saturating_duration_since(Instant::now())
                .min(SEND_TIMEOUT)
        });
        if wait.is_zero() {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        tokio::runtime::Handle::current()
            .block_on(self.sender.send_timeout(pending, wait))
            .map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))?;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
