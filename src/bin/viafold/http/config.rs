//! Parse loopback server settings without loading a graph.
use super::{READ_TIMEOUT, admission::Waiting, transport};
use std::ffi::OsString;
use std::time::Duration;

#[derive(Debug, PartialEq)]
pub(crate) struct Config {
    pub(super) port: u16,
    pub(super) workers: usize,
    pub(super) routing_threads: Option<usize>,
    pub(super) refresh_s: Option<u64>,
    pub(super) queue: Option<Waiting>,
    pub(super) query_timeout: Option<Duration>,
    pub(super) transport: transport::Limits,
}

fn positive_count(value: &str, message: &'static str) -> Result<u16, String> {
    value
        .parse()
        .ok()
        .filter(|n| *n > 0)
        .ok_or_else(|| message.into())
}

fn seconds(value: &str, message: &'static str) -> Result<u64, String> {
    value
        .parse()
        .ok()
        .filter(|n| (1..=86400).contains(n))
        .ok_or_else(|| message.into())
}

impl Config {
    pub(super) fn total_threads(&self) -> usize {
        self.routing_threads.unwrap_or_else(|| {
            std::thread::available_parallelism()
                .map_or(1, |n| n.get())
                .clamp(self.workers, 8 * self.workers)
        })
    }

    pub(crate) fn parse(flags: &[OsString]) -> Result<Self, String> {
        let mut port = None;
        let mut workers = None;
        let mut routing_threads = None;
        let mut refresh_s = None;
        let mut queue_timeout = None;
        let mut max_queued = None;
        let mut query_timeout = None;
        let mut connections = None;
        let mut tcp_nodelay = None;
        let mut connection_timeout = None;
        let mut shutdown_timeout = None;
        for pair in flags.chunks(2) {
            let Some(value) = pair.get(1).and_then(|s| s.to_str()) else {
                return Err("missing or invalid option value".into());
            };
            match pair[0].to_str() {
                Some("--port") if port.is_none() => {
                    port = Some(value.parse().map_err(|_| "use a port from 0 to 65535")?);
                }
                Some("--max-connections") if connections.is_none() => {
                    connections = Some(positive_count(value, "use 1 to 65535 connections")?);
                }
                Some("--tcp-nodelay") if tcp_nodelay.is_none() => {
                    tcp_nodelay = Some(match value {
                        "on" => true,
                        "off" => false,
                        _ => return Err("use on or off for --tcp-nodelay".into()),
                    });
                }
                Some("--connection-timeout-s") if connection_timeout.is_none() => {
                    connection_timeout = Some(seconds(
                        value,
                        "use a connection timeout of 1..86400 seconds",
                    )?);
                }
                Some("--shutdown-timeout-s") if shutdown_timeout.is_none() => {
                    shutdown_timeout = Some(seconds(
                        value,
                        "use a shutdown timeout of 1..86400 seconds",
                    )?);
                }
                Some("--refresh-s") if refresh_s.is_none() => {
                    refresh_s = Some(seconds(
                        value,
                        "use a refresh interval of 1..86400 seconds",
                    )?);
                }
                Some("--queue-timeout-ms") if queue_timeout.is_none() => {
                    queue_timeout = Some(
                        value
                            .parse::<u64>()
                            .ok()
                            .map(Duration::from_millis)
                            .filter(|t| !t.is_zero() && *t <= READ_TIMEOUT)
                            .ok_or("use a queue timeout of 1..10000 milliseconds")?,
                    );
                }
                Some("--max-queued") if max_queued.is_none() => {
                    max_queued = Some(positive_count(value, "use 1 to 65535 waiting requests")?);
                }
                Some("--query-timeout-s") if query_timeout.is_none() => {
                    query_timeout = Some(Duration::from_secs(seconds(
                        value,
                        "use a query timeout of 1..86400 seconds",
                    )?));
                }
                Some("--routing-threads") if routing_threads.is_none() => {
                    routing_threads = Some(
                        value
                            .parse::<usize>()
                            .map_err(|_| "invalid routing thread count")?,
                    );
                }
                Some("--workers") if workers.is_none() => {
                    workers = Some(
                        value
                            .parse()
                            .ok()
                            .filter(|n| (1..=8).contains(n))
                            .ok_or("use 1 to 8 workers")?,
                    );
                }
                _ => return Err("unknown or repeated serve option".into()),
            }
        }
        let workers = workers.unwrap_or(1);
        if max_queued.is_some() && queue_timeout.is_none() {
            return Err("--max-queued requires --queue-timeout-ms".into());
        }
        let queue = queue_timeout.map(|timeout| Waiting {
            capacity: max_queued.map_or(workers, usize::from),
            timeout,
        });
        if routing_threads.is_some_and(|n| !(workers..=8 * workers).contains(&n)) {
            return Err("routing threads must be between workers and 8 times workers".into());
        }
        Ok(Self {
            port: port.unwrap_or(8787),
            workers,
            routing_threads,
            refresh_s,
            queue,
            query_timeout,
            transport: transport::Limits {
                connections: connections.unwrap_or(128),
                tcp_nodelay: tcp_nodelay.unwrap_or(false),
                timeout: Duration::from_secs(connection_timeout.unwrap_or(120)),
                shutdown: Duration::from_secs(shutdown_timeout.unwrap_or(30)),
            },
        })
    }
}
