use super::super::tests::{zeros, END, LIMITS};
use super::*;
use std::thread;
use std::time::{Duration, Instant};

fn reserve(cache: &Destinations, limits: Limits, leg: StopLeg) -> Reservation<'_> {
    let action = cache
        .lookup(limits, &[leg], 3, &CancelToken::new())
        .unwrap();
    let Lookup::Build(owner) = action else {
        panic!("expected an independent build")
    };
    owner
}

fn wait_for_readers(owner: &Reservation<'_>, n: usize) {
    let limit = Instant::now() + Duration::from_secs(5);
    // The reservation and the directory each own one reference.
    while Arc::strong_count(&owner.job) < 2 + n {
        assert!(
            Instant::now() < limit,
            "a reader did not join the pending search"
        );
        thread::yield_now();
    }
}

#[test]
fn readers_share_a_completed_entry_across_both_storage_formats() {
    for limits in [
        LIMITS,
        Limits {
            walk: false,
            ..LIMITS
        },
    ] {
        let cache = Destinations::default();
        let owner = reserve(&cache, limits, END);
        thread::scope(|scope| {
            let readers: Vec<_> = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        cache
                            .get_or_compute(limits, &[END], 3, &CancelToken::new(), || {
                                panic!("duplicate destination search")
                            })
                            .unwrap()
                    })
                })
                .collect();
            wait_for_readers(&owner, readers.len());

            let mut stop_rows = zeros(3);
            stop_rows.on[0] = [65_534, 254, 0];
            stop_rows.off[0] = [crate::options::bounds::INF, 0, 0];
            owner.publish(&stop_rows);
            let reference = Bounds(Storage::Computed(stop_rows));
            let saved = cache.lock().find(limits, &[END]).unwrap();
            for reader in readers {
                let actual = reader.join().unwrap();
                actual.assert_same_rows(&reference, 3);
                let Storage::Shared(entry) = actual.0 else {
                    panic!("expected shared rows");
                };
                assert!(Arc::ptr_eq(&saved, &entry));
            }
        });
        assert!(cache.lock().pending.is_empty());
    }
}

#[test]
fn unfinished_and_unrepresentable_results_release_the_readers() {
    for publish in [true, false] {
        let cache = Destinations::default();
        let owner = reserve(&cache, LIMITS, END);
        thread::scope(|scope| {
            let reader = scope.spawn(|| {
                cache.get_or_compute(LIMITS, &[END], 3, &CancelToken::new(), || {
                    let mut rows = zeros(3);
                    rows.on[0][0] = 65_535;
                    Bounds(Storage::Computed(rows))
                })
            });
            wait_for_readers(&owner, 1);
            if publish {
                let mut rows = zeros(3);
                rows.on[0][0] = 65_535;
                owner.publish(&rows);
            } else {
                drop(owner);
            }
            let actual = reader.join().unwrap().unwrap();
            assert_eq!(actual.row(0, false), Some([65_535, 0, 0]));
            assert!(matches!(actual.0, Storage::Computed(_)));
        });
        assert!(cache.lock().pending.is_empty());
        assert!(cache.lock().entries.is_empty());
        drop(reserve(&cache, LIMITS, END));
    }
}

#[test]
fn a_full_directory_does_not_block_independent_searches() {
    let cache = Destinations::default();
    let mut jobs: Vec<_> = (0..MAX_PENDING)
        .map(|i| {
            reserve(
                &cache,
                LIMITS,
                StopLeg {
                    stop: i as u32,
                    ..END
                },
            )
        })
        .collect();
    let cancel = CancelToken::new();
    let other = Limits {
        board: LIMITS.board + 1,
        ..LIMITS
    };
    assert!(matches!(
        cache.lookup(other, &[END], 3, &cancel).unwrap(),
        Lookup::Private
    ));
    assert_eq!(cache.lock().pending.len(), MAX_PENDING);
    thread::scope(|scope| {
        let reader = scope.spawn(|| cache.lookup(LIMITS, &[END], 3, &cancel));
        let owner = jobs.swap_remove(0);
        wait_for_readers(&owner, 1);
        owner.publish(&zeros(3));
        assert!(matches!(reader.join().unwrap(), Ok(Lookup::Hit(_))));
    });
    let owner = reserve(&cache, other, END);
    owner.publish(&zeros(3));
    drop(jobs);
    assert!(cache.lock().pending.is_empty());
    assert_eq!(cache.lock().entries.len(), 2);
}

#[test]
fn impossible_entries_skip_the_directory_before_copying_the_key() {
    let cache = Destinations::default();
    for limits in [
        LIMITS,
        Limits {
            walk: false,
            ..LIMITS
        },
    ] {
        for (stops, legs) in [(usize::MAX, 1), (0, MAX_ENTRY / size_of::<StopLeg>() + 1)] {
            let query = cache
                .lookup(limits, &vec![END; legs], stops, &CancelToken::new())
                .unwrap();
            assert!(matches!(query, Lookup::Private));
        }
    }
    assert!(cache.lock().pending.is_empty());
}
