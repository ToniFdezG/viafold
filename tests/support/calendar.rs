//! Deterministic cache interleavings. Only the test controls a builder.
use super::*;
use crate::{CancelToken, kernel};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Barrier, mpsc};
use std::thread;
use std::time::{Duration, Instant};

const DAY: u32 = 20260715;
const END: u32 = 28 * 3600;

fn graph() -> Network {
    kernel::build_from_bytes(
        include_bytes!("../fixtures/grid.osm.pbf"),
        &[("line.zip", include_bytes!("../fixtures/fixture.zip"))],
        &Default::default(),
    )
    .unwrap()
}

fn window(net: &Network, date: u32, through: u32) -> Result<CalendarWindow, String> {
    kernel::calendar_window(net, date, &[(date + 1, 86_400)], through as i32)
        .map_err(|error| error.to_string())
}

#[test]
fn ready_dates_and_cancelled_waiters_can_leave_before_another_date_finishes() {
    let net = graph();
    let cache = Cache::default();
    let token = CancelToken::new();
    let previous = cache
        .get_or_build(DAY, END, &token, || window(&net, DAY, END))
        .unwrap();
    let (started, entered) = mpsc::channel();
    let (release, resume) = mpsc::channel();
    let (tx, rx) = mpsc::channel();
    thread::scope(|scope| {
        let start = &cache;
        let base = &net;
        let cancel = &token;
        let building = scope.spawn(move || {
            start.get_or_build(DAY + 1, END, cancel, || {
                started.send(()).unwrap();
                resume.recv().unwrap();
                window(base, DAY + 1, END)
            })
        });
        entered.recv_timeout(Duration::from_secs(5)).unwrap();
        let other = tx.clone();
        let prev = &previous;
        scope.spawn(move || {
            let hit = start.get_or_build(DAY, END - 1, cancel, || window(base, DAY, END));
            other
                .send(hit.is_ok_and(|w| Arc::ptr_eq(&w, prev)))
                .unwrap();
        });
        scope.spawn(move || {
            let short = CancelToken::with_deadline(Instant::now() + Duration::from_millis(25));
            let result = start.get_or_build(DAY + 1, END, &short, || window(base, DAY + 1, END));
            tx.send(result.is_err_and(|e| e.contains("cancelled")))
                .unwrap();
        });
        let timely = (0..2).all(|_| rx.recv_timeout(Duration::from_secs(2)) == Ok(true));
        release.send(()).unwrap();
        let next = building.join().unwrap().unwrap();
        assert!(timely, "unrelated readers waited behind a window rebuild");
        assert_eq!(previous.source(0).0, DAY);
        assert_eq!(next.source(0).0, DAY + 1);
    });
}

#[test]
fn identical_misses_publish_one_complete_window_and_longer_horizons_replace_it() {
    let net = graph();
    let cache = Cache::default();
    let count = AtomicUsize::new(0);
    let start = Barrier::new(16);
    let token = CancelToken::new();
    let batch = |through| {
        cache
            .get_or_build(DAY, through, &token, || {
                count.fetch_add(1, Ordering::Relaxed);
                window(&net, DAY, through)
            })
            .unwrap()
    };
    let prior = thread::scope(|scope| {
        let jobs = std::array::from_fn::<_, 16, _>(|_| {
            scope.spawn(|| {
                start.wait();
                batch(END)
            })
        });
        let views = jobs.map(|job| job.join().unwrap());
        assert!(views.iter().all(|w| Arc::ptr_eq(w, &views[0])));
        views[0].clone()
    });
    let extended = batch(END + 4 * 3600);
    assert!(!Arc::ptr_eq(&prior, &extended));
    assert!(Arc::ptr_eq(&extended, &batch(END)));
    assert_eq!(count.load(Ordering::Relaxed), 2);
}

#[test]
fn failed_cancelled_and_panicking_replacements_leave_the_previous_window() {
    let net = graph();
    let cache = Cache::default();
    let token = CancelToken::new();
    let old = cache
        .get_or_build(DAY, END, &token, || window(&net, DAY, END))
        .unwrap();
    let date = DAY + 1;
    let failed = cache.get_or_build(date, END, &token, || Err("bad replacement".into()));
    assert!(failed.is_err_and(|e| e == "bad replacement"));
    let cancelled = CancelToken::new();
    let result = cache.get_or_build(date, END, &cancelled, || {
        cancelled.cancel();
        window(&net, date, END)
    });
    assert!(result.is_err_and(|e| e.contains("cancelled")));
    let unwind = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = cache.get_or_build(date, END, &token, || panic!("builder failed"));
    }));
    assert!(unwind.is_err());
    let retained = cache
        .get_or_build(DAY, END, &token, || panic!("discarded reader"))
        .unwrap();
    assert!(Arc::ptr_eq(&old, &retained));
    assert!(
        cache
            .get_or_build(date, END, &token, || window(&net, date, END))
            .is_ok()
    );
}
#[test]
fn public_window_preparation_checks_its_own_token() {
    let net = graph();
    let base = net.to_bytes();
    let days = [(DAY + 1, 86_400)];
    let cancel = CancelToken::new();
    cancel.cancel();
    let project = |token: &CancelToken| {
        kernel::calendar_window_with_cancel(&net, DAY, &days, END as i32, token)
    };
    assert!(matches!(
        project(&cancel),
        Err(kernel::RouteError::Cancelled)
    ));
    let success = project(&CancelToken::new()).unwrap();
    let expected = window(&net, DAY, END).unwrap();
    let patterns = expected.network().transit().unwrap().n_patterns();
    assert_eq!(patterns, success.network().transit().unwrap().n_patterns());
    for idx in 0..patterns as u32 {
        assert_eq!(expected.source(idx), success.source(idx));
    }
    assert_eq!(net.to_bytes(), base);
}
