//! Real saved files with controlled interleavings. Use private folders so
//! corrupt inputs and replacements cannot cross test boundaries.
use super::*;
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use viafold::kernel::build_from_bytes;

mod refresh;
mod requests;

macro_rules! fixture {
    ($file:literal) => {
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/",
            $file
        ))
    };
}
use fixture;

const RESIDENT: u64 = 1 << 20;
const LOAD: u64 = 1024;
const QUERY: u64 = 256;
const EXTRA: u64 = LOAD + QUERY;
const A: Key = Key(0);
const B: Key = Key(1);
const C: Key = Key(2);

struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("vf-multi-{}-{id}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    fn save(&self, name: &str, marker: &str) {
        let mut net = build_from_bytes(
            fixture!("grid.osm.pbf"),
            &[("city.zip", fixture!("fixture.zip"))],
            &Default::default(),
        )
        .unwrap();
        net.set_note("id", marker);
        net.save(self.path(name)).unwrap();
    }

    fn config(&self, available: u64, ids: &[&str]) -> Value {
        let specs: Vec<_> = ids
            .iter()
            .map(|name| {
                json!({
                    "id": name,
                    "file": name,
                    "resident_bytes": RESIDENT,
                    "load_bytes": LOAD,
                    "query_bytes": QUERY,
                })
            })
            .collect();
        json!({"memory_bytes":available,"graphs":specs})
    }

    fn directory(&self, config: Value) -> Directory {
        let manifest = self.path("manifest.json");
        fs::write(&manifest, serde_json::to_vec(&config).unwrap()).unwrap();
        let plan = Plan::read(&manifest, 0, &Config::parse(&[]).unwrap()).unwrap();
        Directory::new(plan, RoutingBudget::new(8, 10).unwrap())
    }

    fn graphs(&self, bytes: u64) -> Directory {
        let names = ["one", "two", "three"];
        for name in names {
            self.save(name, name);
        }
        self.directory(self.config(bytes, &names))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn read(directory: &Directory, key: Key) -> Lease {
    directory.read(key, || false).unwrap()
}

fn tag(lease: &Lease) -> &str {
    lease.engine().network().note("id").unwrap()
}

fn free(d: &Directory) -> u64 {
    d.state.lock().unwrap().memory.available()
}

#[test]
fn the_only_cold_call_keeps_enough_room_to_finish() {
    let dir = Folder::new();
    let graphs = dir.graphs(RESIDENT + EXTRA);
    assert!(!graphs.ready(A));
    assert_eq!(graphs.key("one"), Some(A));
    assert_eq!(graphs.key("ONE"), None);
    let (Access::Load(owner, reservation), pending) = graphs.admit(A).unwrap() else {
        panic!()
    };
    assert_eq!(free(&graphs), 0);
    for key in [A, B, C] {
        assert_eq!(graphs.read(key, || false).err(), Some(Failure::Capacity));
    }
    let view = owner.run(reservation).unwrap();
    assert!(graphs.ready(A));
    assert_eq!(free(&graphs), LOAD);
    drop(pending);
    assert_eq!(graphs.read(B, || false).err(), Some(Failure::Capacity));
    drop(view);
    assert_eq!(tag(&read(&graphs, B)), "two");
    assert!(!graphs.ready(A));
    assert_eq!(free(&graphs), EXTRA);
}

#[test]
fn coalesce_cold_readers_and_release_cancelled_followers() {
    let dir = Folder::new();
    let graphs = dir.graphs(2 * RESIDENT + 2 * LOAD + QUERY * 20);
    let (Access::Load(owner, reservation), _first) = graphs.admit(A).unwrap() else {
        panic!()
    };
    let (Access::Join(cancelled), scratch) = graphs.admit(A).unwrap() else {
        panic!()
    };
    assert_eq!(cancelled.wait(|| true).err(), Some(Failure::Closed));
    drop(scratch);
    assert_eq!(graphs.read(A, || true).err(), Some(Failure::Closed));
    // Another graph is usable before the first loader even opens a file.
    assert_eq!(tag(&read(&graphs, B)), "two");
    std::thread::scope(|scope| {
        let joins: Vec<_> = (0..12)
            .map(|_| {
                let (Access::Join(flight), scratch) = graphs.admit(A).unwrap() else {
                    panic!()
                };
                scope.spawn(move || {
                    let view = flight.wait(|| false).unwrap();
                    drop(scratch);
                    view
                })
            })
            .collect();
        let first = owner.run(reservation).unwrap();
        for join in joins {
            assert!(Arc::ptr_eq(&first, &join.join().unwrap()));
        }
        let warm = read(&graphs, A);
        assert!(Arc::ptr_eq(&first, &warm.revision));
    });
    let _guard = graphs.state.lock().unwrap();
    assert!(!graphs.ready(A));
}

#[test]
fn failed_loads_and_abandoned_leaders_wake_all_followers() {
    let dir = Folder::new();
    let bytes = RESIDENT + EXTRA + QUERY;
    let graphs = dir.directory(dir.config(bytes, &["one"]));
    for abandoned in [true, false] {
        {
            let (Access::Load(owner, charge), _first) = graphs.admit(A).unwrap() else {
                panic!()
            };
            let (Access::Join(follower), _second) = graphs.admit(A).unwrap() else {
                panic!()
            };
            let expected = if abandoned {
                drop(owner);
                Failure::Unavailable
            } else {
                let reason = Failure::Open(crate::diagnostic::MISSING);
                assert_eq!(owner.run(charge).err(), Some(reason));
                reason
            };
            assert_eq!(follower.wait(|| false).err(), Some(expected));
        }
        assert_eq!(free(&graphs), bytes);
        assert!(!graphs.ready(A));
    }
    dir.save("one", "fixed");
    assert_eq!(tag(&read(&graphs, A)), "fixed");
}

#[test]
fn evict_by_last_request_only_and_read_the_current_file_on_reload() {
    let dir = Folder::new();
    let graphs = dir.graphs(2 * RESIDENT + EXTRA);
    for key in [A, B, A] {
        drop(read(&graphs, key));
    }
    assert!(graphs.ready(B));
    assert!(!graphs.refresh(B).unwrap());
    assert_eq!(tag(&read(&graphs, C)), "three");
    assert!(graphs.ready(A));
    assert!(!graphs.ready(B));
    assert!(graphs.ready(C));
    dir.save("two", "new");
    assert_eq!(tag(&read(&graphs, B)), "new");
    assert!(!graphs.ready(A));
    assert!(graphs.ready(B));
    assert!(graphs.ready(C));
    assert_eq!(free(&graphs), EXTRA);
}

#[test]
fn keep_spare_bytes_available_while_an_idle_graph_is_being_destroyed() {
    // Pause just after the directory unlocks, before dropping a large
    // graph. B must still be able to run a query in the spare space.
    for replacement in [RESIDENT + EXTRA, RESIDENT / 2] {
        let dir = Folder::new();
        let graphs = dir.graphs(2 * RESIDENT + EXTRA + QUERY);
        drop(read(&graphs, A));
        drop(read(&graphs, B));
        let mut retired = Vec::new();
        let mut grant = graphs
            .state
            .lock()
            .unwrap()
            .reserve(C, replacement, &mut retired)
            .unwrap();
        assert_eq!(retired.len(), 1);
        assert!(!graphs.ready(A));
        let before_drop = EXTRA + QUERY - replacement.saturating_sub(RESIDENT);
        assert_eq!(free(&graphs), before_drop);
        let other = read(&graphs, B);
        assert_eq!(free(&graphs), before_drop - QUERY);
        // No credit from the retired graph is reusable until it is gone.
        drop(retired);
        grant.retain(replacement);
        assert_eq!(free(&graphs), RESIDENT + EXTRA - replacement);
        drop(other);
        drop(grant);
        assert_eq!(free(&graphs), RESIDENT + EXTRA + QUERY);
    }
}

#[test]
fn transfer_charges_from_several_idle_graphs_without_losing_spare_bytes() {
    let dir = Folder::new();
    let graphs = dir.graphs(2 * RESIDENT + EXTRA);
    drop(read(&graphs, A));
    drop(read(&graphs, B));
    let mut retired = Vec::new();
    let grant = graphs
        .state
        .lock()
        .unwrap()
        .reserve(C, 2 * RESIDENT + LOAD, &mut retired)
        .unwrap();
    assert_eq!(retired.len(), 2);
    assert_eq!(free(&graphs), QUERY);
    drop(retired);
    drop(grant);
    assert_eq!(free(&graphs), 2 * RESIDENT + EXTRA);
}

#[test]
fn parallel_readers_return_all_temporary_capacity_after_eviction() {
    let dir = Folder::new();
    let bytes = 2 * RESIDENT + LOAD + 4 * QUERY;
    let graphs = dir.graphs(bytes);
    let start = std::sync::Barrier::new(8);
    let keys = [(A, "one"), (B, "two"), (C, "three")];
    std::thread::scope(|scope| {
        for worker in 0..8 {
            let start = &start;
            let graphs = &graphs;
            scope.spawn(move || {
                start.wait();
                for turn in 0..32 {
                    let (key, expected) = keys[(worker + turn) % keys.len()];
                    match graphs.read(key, || false) {
                        Ok(view) => {
                            std::thread::yield_now();
                            assert_eq!(tag(&view), expected);
                        }
                        Err(Failure::Capacity) => {}
                        Err(other) => panic!("unexpected admission failure {other:?}"),
                    }
                    assert!(free(graphs) <= bytes);
                }
            });
        }
    });
    let state = graphs.state.lock().unwrap();
    assert!(state.slots.iter().all(|slot| slot.loading.is_none()));
    let resident = state
        .slots
        .iter()
        .filter(|slot| slot.current.is_some())
        .count();
    assert!((1..=2).contains(&resident));
    assert_eq!(state.memory.available() + resident as u64 * RESIDENT, bytes);
}

#[test]
fn refuse_an_impossible_request_before_evicting_any_idle_entries() {
    let dir = Folder::new();
    let mut setup = dir.config(2 * RESIDENT + EXTRA, &["one", "two", "three"]);
    setup["graphs"][2]["resident_bytes"] = json!(2 * RESIDENT);
    for key in ["one", "two", "three"] {
        dir.save(key, key);
    }
    let graphs = dir.directory(setup);
    let pinned = read(&graphs, A).revision;
    drop(read(&graphs, B));
    assert_eq!(graphs.read(C, || false).err(), Some(Failure::Capacity));
    assert!(graphs.ready(B));
    assert_eq!(pinned.layers.active.network().note("id"), Some("one"));
    drop(pinned);
    assert_eq!(tag(&read(&graphs, C)), "three");
    assert!(!graphs.ready(A));
    assert!(!graphs.ready(B));
    assert!(graphs.ready(C));
    assert_eq!(free(&graphs), EXTRA);
}
