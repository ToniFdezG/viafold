//! Bound active and waiting requests. Reassign a worker and return its
//! successor's waiting place together, before waking the successor.
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::Notify;

#[cfg(test)]
#[path = "../../../../tests/support/http_admission.rs"]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Waiting {
    pub(super) capacity: usize,
    pub(super) timeout: Duration,
}

/// One graph's limits, retained across revision changes. Two IDs with
/// identical limits still have independent queues.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Group {
    index: usize,
    workers: usize,
    max_queued: usize,
}

impl Group {
    pub(super) fn new(index: usize, workers: usize, max_queued: usize) -> Self {
        Self {
            index,
            workers,
            max_queued,
        }
    }
}

#[derive(Debug)]
pub(super) enum Busy {
    Graph,
    Server,
}

pub(super) struct Admission {
    pool: Arc<Pool>,
    timeout: Duration,
}

/// The lock protects only counters and queue membership. No socket,
/// graph access, await or notification occurs with the lock held.
struct Pool {
    state: Mutex<State>,
    #[cfg(test)]
    released: Notify,
}

type Ticket = u64;
type Key = Option<Group>;

struct State {
    free_workers: usize,
    free_places: usize,
    next: Ticket,
    // At most one entry per limited ID plus the shared queue.
    groups: BTreeMap<Key, Queue>,
    // Only the oldest eligible waiter of each group is indexed here.
    eligible: BTreeMap<Ticket, Key>,
}

#[derive(Default)]
struct Queue {
    active: usize,
    waiting: BTreeMap<Ticket, Arc<Notify>>,
}

impl Queue {
    fn available(&self, key: Key) -> bool {
        key.is_none_or(|group| self.active < group.workers)
    }

    fn index_head(&self, key: Key, eligible: &mut BTreeMap<Ticket, Key>) {
        if self.available(key)
            && let Some((&ticket, _)) = self.waiting.first_key_value()
        {
            eligible.insert(ticket, key);
        }
    }
}

impl State {
    fn reserve(&mut self, key: Key, wait: bool) -> Result<Option<(Ticket, Arc<Notify>)>, Busy> {
        let group = self.groups.entry(key).or_default();
        let available = group.available(key);
        if available && self.free_workers > 0 {
            debug_assert!(self.eligible.is_empty());
            self.free_workers -= 1;
            group.active += 1;
            return Ok(None);
        }
        if !wait
            || self.free_places == 0
            || key.is_some_and(|limits| group.waiting.len() == limits.max_queued)
        {
            return Err(if available { Busy::Server } else { Busy::Graph });
        }

        let ticket = self.next;
        self.next = ticket.checked_add(1).ok_or(Busy::Server)?;
        let signal = Arc::new(Notify::new());
        self.free_places -= 1;
        group.waiting.insert(ticket, signal.clone());
        if group.waiting.len() == 1 {
            group.index_head(key, &mut self.eligible);
        }
        Ok(Some((ticket, signal)))
    }

    fn release(&mut self, key: Key, ticket: Option<Ticket>) -> Option<Arc<Notify>> {
        let group = self.groups.get_mut(&key).expect("registered group");
        if let Some(ticket) = ticket
            && group.waiting.remove(&ticket).is_some()
        {
            self.free_places += 1;
            if self.eligible.remove(&ticket).is_some() {
                group.index_head(key, &mut self.eligible);
            }
            return None;
        }

        // A cancelled or expired caller may already own the worker even
        // if it has not resumed. Transfer it like any other active call.
        let blocked = !group.available(key);
        group.active -= 1;
        if blocked {
            group.index_head(key, &mut self.eligible);
        }
        let Some((head, next)) = self.eligible.pop_first() else {
            self.free_workers += 1;
            return None;
        };
        let queue = self.groups.get_mut(&next).expect("eligible group");
        let signal = queue.waiting.remove(&head).expect("eligible caller");
        self.free_places += 1;
        queue.active += 1;
        queue.index_head(next, &mut self.eligible);
        Some(signal)
    }
}

/// A caller owns exactly one place, either waiting or working.
pub(super) struct Permit {
    pool: Arc<Pool>,
    key: Key,
    ticket: Option<Ticket>,
}

impl Drop for Permit {
    fn drop(&mut self) {
        let next = self
            .pool
            .state
            .lock()
            .unwrap()
            .release(self.key, self.ticket);
        if let Some(signal) = next {
            signal.notify_one();
        }
        #[cfg(test)]
        self.pool.released.notify_one();
    }
}

impl Admission {
    pub(super) fn new(workers: usize, queue: Option<Waiting>) -> Self {
        Self {
            pool: Arc::new(Pool {
                state: Mutex::new(State {
                    free_workers: workers,
                    free_places: queue.map_or(0, |q| q.capacity),
                    next: 0,
                    groups: BTreeMap::new(),
                    eligible: BTreeMap::new(),
                }),
                #[cfg(test)]
                released: Notify::new(),
            }),
            timeout: queue.map_or(Duration::ZERO, |q| q.timeout),
        }
    }

    fn request(
        &self,
        graph: Option<&Group>,
        wait: bool,
    ) -> Result<(Permit, Option<Arc<Notify>>), Busy> {
        let key = graph.copied();
        let pending = self.pool.state.lock().unwrap().reserve(key, wait)?;
        let permit = Permit {
            pool: self.pool.clone(),
            key,
            ticket: pending.as_ref().map(|(ticket, _)| *ticket),
        };
        Ok((permit, pending.map(|(_, signal)| signal)))
    }

    pub(super) fn try_enter(&self, graph: Option<&Group>) -> Result<Permit, Busy> {
        self.request(graph, false).map(|(permit, _)| permit)
    }

    pub(super) async fn enter(&self, graph: Option<&Group>) -> Option<Permit> {
        let (mut permit, signal) = self.request(graph, true).ok()?;
        if let Some(signal) = signal {
            super::before_timeout(self.timeout, signal.notified()).await?;
            permit.ticket = None;
        }
        Some(permit)
    }
}
