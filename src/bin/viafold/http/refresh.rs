//! Periodic work never queues ahead of an application request.
use super::{
    Networks, Shared,
    admission::{Admission, Busy},
    graphs::Directory,
};
use std::time::Duration;
use tokio::task::JoinHandle;

pub(super) fn start(service: Shared, interval: Duration) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut start = 0;
        loop {
            tokio::time::sleep(interval).await;
            let current = service.clone();
            // Aborting this task cannot interrupt an in-progress blocking
            // read. It can stop the sweep before it opens another file.
            let (send, pass) = tokio::sync::oneshot::channel();
            let job = move || {
                let next = match &current.networks {
                    Networks::Single(graph) => {
                        if !send.is_closed() && graph.refresh().is_err() {
                            eprintln!("GTFS-Realtime refresh failed. Retained previous revision.");
                        }
                        0
                    }
                    Networks::Multiple(graphs) => {
                        sweep(graphs, &current.admission, start, || send.is_closed())
                    }
                };
                let _ = send.send(next);
            };
            // A refused start also closes the channel.
            let _ = service.workers.refresh(job);
            match pass.await {
                Ok(next) => start = next,
                Err(_) => eprintln!("Graph refresh worker unavailable."),
            }
        }
    })
}

/// Release the worker between graphs. If application callers are waiting,
/// resume at the next unvisited slot on the next interval.
pub(super) fn sweep(
    graphs: &Directory,
    admission: &Admission,
    start: usize,
    stopped: impl Fn() -> bool,
) -> usize {
    let mut failed = false;
    let mut next = 0;
    for (i, key) in graphs
        .keys()
        .enumerate()
        .skip(start)
        .chain(graphs.keys().enumerate().take(start))
    {
        if stopped() {
            return i;
        }
        let _slot = match admission.try_enter(graphs.group(key)) {
            Ok(slot) => slot,
            Err(Busy::Graph) => continue,
            Err(Busy::Server) => {
                next = i;
                break;
            }
        };
        failed |= graphs.refresh(key).is_err();
    }
    if failed {
        eprintln!("Graph refresh failed. Retained previous revisions.");
    }
    next
}
