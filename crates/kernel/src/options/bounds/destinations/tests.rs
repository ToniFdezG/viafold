use super::*;

impl Entry {
    fn from_bounds(limits: Limits, egress: &[StopLeg], rows: &StopRows) -> Option<Self> {
        Self::encode(&Key::new(limits, egress), rows)
    }
}

pub(super) const LIMITS: Limits = Limits {
    max_t: 1800,
    max_rides: 3,
    board: 60,
    transfer: 90,
    walk: true,
};
pub(super) const END: StopLeg = StopLeg {
    stop: 0,
    secs: 45,
    walk: 45,
};

pub(super) fn zeros(n: usize) -> StopRows {
    StopRows {
        off: vec![[0; 3]; n],
        on: vec![[0; 3]; n],
    }
}

#[test]
fn only_exactly_representable_bounds_enter_the_store() {
    for x in [0, 1, 1800, 65_534, INF] {
        let triple = [x, 2, INF];
        assert_eq!(unpack(&pack(triple).unwrap()), triple);
    }
    for x in [-1, 65_535, 65_536, INF - 1] {
        assert!(pack([0, x, 0]).is_none());
    }
    let mut b = zeros(2);
    b.off[0][1] = 65_535;
    assert!(Entry::from_bounds(LIMITS, &[END], &b).is_none());
    let b = zeros(MAX_ENTRY / (2 * size_of::<Row>()));
    assert!(Entry::from_bounds(LIMITS, &[END], &b).is_none());
}

#[test]
fn lookup_checks_every_limit_and_every_charged_leg() {
    let mut store = Store::default();
    let b = StopRows {
        off: vec![[345, 1, 10]],
        on: vec![[INF, INF, 80]],
    };
    let e = || Entry::from_bounds(LIMITS, &[END], &b).unwrap();
    store.keep(e());
    store.keep(e());
    assert_eq!(store.entries.len(), 1);
    let hit = store.find(LIMITS, &[END]).unwrap().into_bounds();
    assert_eq!(hit.row(0, true), Some(b.off[0]));
    assert_eq!(hit.row(0, false), Some(b.on[0]));
    for change in [
        Limits {
            max_t: 1801,
            ..LIMITS
        },
        Limits {
            max_rides: 2,
            ..LIMITS
        },
        Limits { board: 0, ..LIMITS },
        Limits {
            transfer: 0,
            ..LIMITS
        },
        Limits {
            walk: false,
            ..LIMITS
        },
    ] {
        assert!(store.find(change, &[END]).is_none());
    }
    for alternative in [
        StopLeg { stop: 1, ..END },
        StopLeg { secs: 44, ..END },
        StopLeg { walk: 44, ..END },
    ] {
        assert!(store.find(LIMITS, &[alternative]).is_none());
    }
    assert!(store.find(LIMITS, &[END, END]).is_none());
}

#[test]
fn concurrent_readers_reuse_the_packed_payload_across_eviction() {
    for limits in [
        LIMITS,
        Limits {
            walk: false,
            ..LIMITS
        },
    ] {
        let mut store = Store::default();
        let mut rows = StopRows {
            off: vec![[345, 1, 10], [INF, 0, 0], [65_534, 1, 42]],
            on: vec![[INF, INF, 80], [10, 0, 0], [1, 2, INF]],
        };
        if !limits.walk {
            for state in rows.off.iter_mut().chain(&mut rows.on) {
                state[2] = 0;
            }
        }
        store.keep(Entry::from_bounds(limits, &[END], &rows).unwrap());
        let hit = store.find(limits, &[END]).unwrap();
        let readers: [Bounds; 8] =
            std::array::from_fn(|_| store.find(limits, &[END]).unwrap().into_bounds());
        let reference = Bounds(Storage::Computed(rows));
        assert_eq!(Arc::strong_count(&hit), readers.len() + 2);
        for stop in 1..=MAX_ENTRIES {
            let legs = [StopLeg {
                stop: stop as u32,
                ..END
            }];
            store.keep(Entry::from_bounds(limits, &legs, &zeros(3)).unwrap());
        }
        assert!(store.find(limits, &[END]).is_none());
        assert_eq!(Arc::strong_count(&hit), readers.len() + 1);
        std::thread::scope(|scope| {
            let expected = &reference;
            for bounds in readers {
                scope.spawn(move || {
                    bounds.assert_same_rows(expected, 3);
                    assert!(bounds.row(3, true).is_none());
                    assert!(bounds.row(3, false).is_none());
                });
            }
        });
        assert_eq!(Arc::strong_count(&hit), 1);
    }
}

#[test]
fn zero_and_timetable_bounds_keep_distinct_meanings() {
    let zero = Bounds::none(4);
    let live = Bounds::without_rows();
    assert!(!zero.uses_ceiling());
    assert!(live.uses_ceiling());
    for after in [true, false] {
        for stop in 0..4 {
            assert_eq!(zero.row(stop, after), Some([0; 3]));
            assert_eq!(live.row(stop, after), None);
        }
        assert!(zero.row(4, after).is_none());
    }
}

#[test]
fn large_time_only_destinations_fit_without_rounding_or_changing_the_budget() {
    let limits = Limits {
        walk: false,
        ..LIMITS
    };
    let mut b = zeros(22_000);
    for (i, (off, on)) in b.off.iter_mut().zip(&mut b.on).enumerate() {
        *off = [i as i32, (i % 255) as i32, 0];
        *on = [65_534 - i as i32, INF, 0];
    }
    b.off[0] = [INF, 254, 0];
    let packed = Entry::from_bounds(limits, &[END], &b).unwrap();
    assert_eq!(packed.bytes(), size_of::<StopLeg>() + 6 * b.off.len());
    for stop in 0..b.off.len() {
        assert_eq!(packed.row(stop, true), Some(b.off[stop]));
        assert_eq!(packed.row(stop, false), Some(b.on[stop]));
    }
    assert!(Entry::from_bounds(LIMITS, &[END], &b).is_none());
    for overflow in [
        [65_535, 1, 0],
        [-1, 0, 0],
        [5, -1, 0],
        [1, 255, 0],
        [1, 1, 1],
    ] {
        b.on[10] = overflow;
        assert!(Entry::from_bounds(limits, &[END], &b).is_none());
    }
}

#[test]
fn ordinary_rows_still_cover_finite_ride_counts_above_the_compact_limit() {
    let limits = Limits {
        walk: false,
        ..LIMITS
    };
    let b = StopRows {
        off: vec![[345, 255, 0], [100, 65_534, 0]],
        on: vec![[INF, INF, 0], [1, 0, 0]],
    };
    let packed = Entry::from_bounds(limits, &[END], &b).unwrap();
    assert!(matches!(packed.rows, Rows::Full(_)));
    for stop in 0..b.off.len() {
        assert_eq!(packed.row(stop, true), Some(b.off[stop]));
        assert_eq!(packed.row(stop, false), Some(b.on[stop]));
    }
}

#[test]
fn the_egress_key_and_both_states_count_toward_the_entry_limit() {
    let limits = Limits {
        walk: false,
        ..LIMITS
    };
    let count = (MAX_ENTRY - size_of::<StopLeg>()) / size_of::<TimeBounds>();
    let rows = zeros(count);
    let entry = Entry::from_bounds(limits, &[END], &rows).unwrap();
    assert!(entry.bytes() <= MAX_ENTRY);
    assert!(Entry::from_bounds(limits, &[END, END], &rows).is_none());
    assert!(Entry::from_bounds(limits, &[END], &zeros(count + 1)).is_none());
}

#[test]
fn capacity_and_payload_have_independent_limits() {
    for n in [1, 20_000] {
        let b = zeros(n);
        let mut store = Store::default();
        let bytes = Entry::from_bounds(LIMITS, &[END], &b).unwrap().bytes();
        let fits = (MAX_PAYLOAD / bytes).min(MAX_ENTRIES);
        for stop in 0..=fits {
            let legs = [StopLeg {
                stop: stop as u32,
                ..END
            }];
            store.keep(Entry::from_bounds(LIMITS, &legs, &b).unwrap());
        }
        assert_eq!(store.entries.len(), fits);
        assert!(store.find(LIMITS, &[END]).is_none());
        assert!(store.bytes <= MAX_PAYLOAD);
    }
}

#[test]
fn a_reader_with_its_own_deadline_does_not_duplicate_a_pending_build() {
    use crate::{CancelToken, RouteError};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc::channel;
    use std::time::{Duration, Instant};

    let cache = Destinations::default();
    let builds = AtomicUsize::new(0);
    let make = || {
        builds.fetch_add(1, Ordering::SeqCst);
        Bounds(Storage::Computed(zeros(3)))
    };
    let (start, started) = channel();
    let (resume, release) = channel();
    std::thread::scope(|scope| {
        let request = &cache;
        let owner = scope.spawn(move || {
            request.get_or_compute(LIMITS, &[END], 3, &CancelToken::new(), || {
                start.send(()).unwrap();
                release.recv_timeout(Duration::from_secs(5)).unwrap();
                make()
            })
        });
        started.recv_timeout(Duration::from_secs(5)).unwrap();
        let other = CancelToken::with_deadline(Instant::now() + Duration::from_millis(30));
        let result = cache.get_or_compute(LIMITS, &[END], 3, &other, make);
        resume.send(()).unwrap();
        let first = owner.join().unwrap().unwrap();
        let next = cache
            .get_or_compute(LIMITS, &[END], 3, &CancelToken::new(), make)
            .unwrap();
        first.assert_same_rows(&next, 3);
        assert_eq!(builds.load(Ordering::SeqCst), 1);
        assert!(matches!(result, Err(RouteError::Cancelled)));
    });
}

#[test]
fn the_producer_token_does_not_cancel_or_poison_a_complete_result() {
    use crate::{CancelToken, RouteError};
    let cache = Destinations::default();
    let owner = CancelToken::new();
    let result = cache.get_or_compute(LIMITS, &[END], 3, &owner, || {
        let mut rows = zeros(3);
        rows.on[1] = [333, 2, 75];
        owner.cancel();
        Bounds(Storage::Computed(rows))
    });
    assert!(matches!(result, Err(RouteError::Cancelled)));
    let reader = cache
        .get_or_compute(LIMITS, &[END], 3, &CancelToken::new(), || {
            panic!("a completed result was lost")
        })
        .unwrap();
    assert_eq!(reader.row(1, false), Some([333, 2, 75]));
    let cancelled =
        cache.get_or_compute(LIMITS, &[END], 3, &owner, || panic!("expired caller ran"));
    assert!(matches!(cancelled, Err(RouteError::Cancelled)));
}
