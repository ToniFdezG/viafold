use super::*;

#[test]
fn refresh_is_atomic_and_charges_old_readers_until_their_last_release() {
    let dir = Folder::new();
    let bytes = 2 * RESIDENT + EXTRA;
    let graphs = dir.graphs(bytes);
    assert!(!graphs.refresh(A).unwrap());
    assert_eq!(free(&graphs), bytes);
    let pinned = read(&graphs, A);
    assert!(!graphs.refresh(A).unwrap());
    fs::write(dir.path("one"), b"damaged").unwrap();
    let unreadable = Err(Failure::Open(crate::diagnostic::UNREADABLE));
    assert_eq!(graphs.refresh(A), unreadable);
    let before = read(&graphs, A);
    assert!(Arc::ptr_eq(&before.revision, &pinned.revision));
    let mut invalid = pinned.engine().network().to_bytes();
    *invalid.last_mut().unwrap() ^= 1;
    invalid[56] ^= 1;
    fs::write(dir.path("one"), &invalid).unwrap();
    assert_eq!(graphs.refresh(A), Err(Failure::Capacity));
    drop(before);
    assert_eq!(graphs.refresh(A), unreadable);
    assert_eq!(free(&graphs), RESIDENT + LOAD);
    dir.save("one", "new");
    assert!(graphs.refresh(A).unwrap());
    assert_eq!(tag(&pinned), "one");
    assert_eq!(tag(&read(&graphs, A)), "new");
    assert_eq!(free(&graphs), LOAD);
    assert_eq!(graphs.read(B, || false).err(), Some(Failure::Capacity));
    assert!(graphs.ready(A));
    drop(pinned);
    assert_eq!(free(&graphs), RESIDENT + EXTRA);
    assert_eq!(tag(&read(&graphs, B)), "two");
    assert!(graphs.ready(A));
}

#[test]
fn a_refresh_never_discards_the_only_usable_revision_to_make_space() {
    let dir = Folder::new();
    let graphs = dir.graphs(RESIDENT + EXTRA);
    drop(read(&graphs, A));
    dir.save("one", "replacement");
    assert_eq!(graphs.refresh(A), Err(Failure::Capacity));
    assert_eq!(tag(&read(&graphs, A)), "one");
    assert_eq!(free(&graphs), EXTRA);
}

fn live(dir: &Folder, bytes: u64) -> Value {
    dir.save("one", "first");
    dir.save("two", "second");
    fs::write(dir.path("updates"), fixture!("delayed.pb")).unwrap();
    let mut config = dir.config(bytes, &["one", "two"]);
    config["graphs"][0]["updates"] = json!([{"feed":"city","date":20260715,"file":"updates"}]);
    config
}

#[test]
fn reuse_a_static_base_for_predictions_but_keep_readers_and_other_graphs_independent() {
    let dir = Folder::new();
    let bytes = 3 * RESIDENT + LOAD + 4 * QUERY;
    let graphs = dir.directory(live(&dir, bytes));
    let prior = read(&graphs, A);
    let other = read(&graphs, B);
    assert_eq!(prior.engine().snapshots()[0].cancelled, 0);
    assert!(other.engine().snapshots().is_empty());
    assert!(!graphs.refresh(A).unwrap());
    for bytes in [
        fixture!("older.pb").as_slice(),
        fixture!("mixed.pb"),
        b"invalid",
    ] {
        fs::write(dir.path("updates"), bytes).unwrap();
        assert_eq!(graphs.refresh(A), Err(Failure::Unavailable));
        assert!(Arc::ptr_eq(&prior.revision, &read(&graphs, A).revision));
    }
    fs::write(dir.path("updates"), fixture!("cancel.pb")).unwrap();
    assert!(graphs.refresh(A).unwrap());
    let active = read(&graphs, A);
    assert_eq!(active.engine().snapshots()[0].cancelled, 1);
    assert_eq!(prior.engine().snapshots()[0].cancelled, 0);
    assert!(Arc::ptr_eq(
        &prior.revision.layers.base,
        &active.revision.layers.base
    ));
    assert!(Arc::ptr_eq(&other.revision, &read(&graphs, B).revision));
    drop(prior);
    dir.save("one", "second");
    assert!(graphs.refresh(A).unwrap());
    let latest = read(&graphs, A);
    assert_eq!(tag(&latest), "second");
    assert_eq!(tag(&active), "first");
    assert!(!Arc::ptr_eq(
        &active.revision.layers.base,
        &latest.revision.layers.base
    ));
    assert_eq!(latest.engine().snapshots()[0].cancelled, 1);
    assert!(other.engine().snapshots().is_empty());
}

#[test]
fn eviction_does_not_forget_the_last_published_prediction_clock() {
    let dir = Folder::new();
    let bytes = RESIDENT + EXTRA;
    let graphs = dir.directory(live(&dir, bytes));
    drop(read(&graphs, A));
    drop(read(&graphs, B));
    assert!(!graphs.ready(A));
    fs::write(dir.path("updates"), fixture!("older.pb")).unwrap();
    assert_eq!(graphs.read(A, || false).err(), Some(Failure::Unavailable));
    assert_eq!(free(&graphs), bytes);
    assert!(!graphs.ready(A));
    fs::write(dir.path("updates"), fixture!("cancel.pb")).unwrap();
    assert_eq!(read(&graphs, A).engine().snapshots()[0].cancelled, 1);
}

#[test]
fn bad_scratch_or_stale_predictions_leave_unrelated_graphs_ready() {
    let dir = Folder::new();
    let bytes = 2 * RESIDENT + EXTRA;
    let mut setup = live(&dir, bytes);
    for failure in ["age", "load", "size"] {
        let mut bad = setup.clone();
        let graph = &mut bad["graphs"][0];
        match failure {
            "age" => graph["max_age_s"] = json!(0),
            "load" => graph["load_bytes"] = json!(1),
            _ => graph["resident_bytes"] = json!(64),
        }
        let graphs = dir.directory(bad);
        drop(read(&graphs, B));
        let why = if failure == "size" {
            Failure::Open(crate::diagnostic::UNREADABLE)
        } else {
            Failure::Unavailable
        };
        assert_eq!(graphs.read(A, || false).err(), Some(why));
        assert!(!graphs.ready(A));
        assert!(graphs.ready(B));
        assert_eq!(free(&graphs), bytes - RESIDENT);
    }
    setup["graphs"][0]["load_bytes"] = json!(fixture!("delayed.pb").len());
    drop(read(&dir.directory(setup), A));
}

#[test]
fn refresh_yields_to_callers_and_stops_before_starting_another_graph() {
    use crate::http::{Admission, refresh::sweep};
    use std::cell::Cell;

    let dir = Folder::new();
    let graphs = dir.graphs(4 * RESIDENT + EXTRA);
    let pool = Admission::new(1, None);
    for (i, key) in ["one", "two", "three"].iter().enumerate() {
        drop(read(&graphs, Key(i)));
        dir.save(key, "updated");
    }

    let caller = pool.try_enter(None).unwrap();
    assert_eq!(sweep(&graphs, &pool, 1, || false), 1);
    assert_eq!(tag(&read(&graphs, B)), "two");
    drop(caller);
    let attempts = Cell::new(0);
    let stopped = || attempts.replace(attempts.get() + 1) > 0;
    assert_eq!(sweep(&graphs, &pool, 1, stopped), 2);
    assert_eq!(tag(&read(&graphs, A)), "one");
    assert_eq!(tag(&read(&graphs, B)), "updated");
    assert_eq!(tag(&read(&graphs, C)), "three");
    assert_eq!(sweep(&graphs, &pool, 2, || false), 0);
    for key in [A, B, C] {
        assert_eq!(tag(&read(&graphs, key)), "updated");
    }
    assert!(pool.try_enter(None).is_ok());
}

#[test]
fn a_busy_graph_does_not_prevent_refresh_of_the_next_graph() {
    use crate::http::{Admission, refresh::sweep};

    let folder = Folder::new();
    let mut setup = folder.config(3 * RESIDENT + EXTRA, &["one", "two"]);
    setup["graphs"][0]["admission"] = json!({"workers":1,"max_queued":0});
    let graphs = folder.directory(setup);
    for (name, key) in [("one", A), ("two", B)] {
        folder.save(name, name);
        drop(read(&graphs, key));
        folder.save(name, "updated");
    }
    let pool = Admission::new(2, None);
    let held = pool.try_enter(graphs.group(A)).unwrap();
    assert_eq!(sweep(&graphs, &pool, 0, || false), 0);
    assert_eq!(tag(&read(&graphs, A)), "one");
    assert_eq!(tag(&read(&graphs, B)), "updated");
    drop(held);
    assert_eq!(sweep(&graphs, &pool, 0, || false), 0);
    assert_eq!(tag(&read(&graphs, A)), "updated");
}
