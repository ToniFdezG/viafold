//! Install the platform's shutdown handlers before announcing readiness.
use std::io;

pub(super) fn listen() -> io::Result<impl Future<Output = ()>> {
    #[cfg(unix)]
    let (mut stop, mut interrupt) = {
        use tokio::signal::unix::{SignalKind, signal};
        (
            signal(SignalKind::terminate())?,
            signal(SignalKind::interrupt())?,
        )
    };
    #[cfg(windows)]
    let (mut stop, mut interrupt) = {
        use tokio::signal::windows::{ctrl_break, ctrl_c};
        (ctrl_break()?, ctrl_c()?)
    };

    Ok(async move {
        #[cfg(any(unix, windows))]
        tokio::select! {
            _ = stop.recv() => {}
            _ = interrupt.recv() => {}
        }
        #[cfg(not(any(unix, windows)))]
        std::future::pending::<()>().await;
    })
}
