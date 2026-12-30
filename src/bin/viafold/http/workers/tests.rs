use super::{Work, Workers};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

const LIMIT: Duration = Duration::from_secs(5);

/// Keep the shutdown signal outside the pool being observed.
fn observe_exit(workers: &Workers, task: Work) -> Receiver<()> {
    let (closed, stopped) = channel();
    workers
        .schedule(task, |shared| {
            std::thread::Builder::new().spawn(move || {
                shared.run();
                closed.send(()).unwrap();
            })?;
            Ok(())
        })
        .unwrap();
    stopped
}

/// Start one job and prevent it from returning a worker to the pool.
/// Dropping the sender also releases the worker during unwinding.
fn occupy(workers: &Workers) -> Sender<()> {
    let (active, started) = channel();
    let (release, wait) = channel::<()>();
    workers
        .submit(move || {
            active.send(()).unwrap();
            let _ = wait.recv_timeout(LIMIT);
        })
        .unwrap();
    started.recv_timeout(LIMIT).unwrap();
    release
}

#[tokio::test]
async fn a_refresh_cannot_take_the_place_of_an_admitted_job() {
    let workers = Workers::new(1);
    let release = occupy(&workers);
    let (tx, rx) = channel();
    let update = tx.clone();
    workers
        .refresh(move || update.send("refresh").unwrap())
        .unwrap();
    workers.submit(move || tx.send("query").unwrap()).unwrap();
    assert!(workers.submit(|| panic!("second query")).is_err());
    assert!(workers.refresh(|| panic!("second refresh")).is_err());
    drop(release);
    assert_eq!(rx.recv_timeout(LIMIT).unwrap(), "query");
    assert_eq!(rx.recv_timeout(LIMIT).unwrap(), "refresh");
}

#[tokio::test]
async fn refused_starts_release_inputs_and_leave_the_other_workers_running() {
    for started in 0..=1 {
        let workers = Workers::new(2);
        let hold = (started == 1).then(|| occupy(&workers));
        let (input, dropped) = channel::<()>();
        let task = Work::Query(Box::new(move || input.send(()).unwrap()));
        assert!(
            workers
                .schedule(task, |_| Err(std::io::ErrorKind::WouldBlock.into()))
                .is_err()
        );
        assert_eq!(
            dropped.recv_timeout(LIMIT),
            Err(RecvTimeoutError::Disconnected)
        );
        {
            let state = workers.shared.state.lock().unwrap();
            assert_eq!(state.pending(), 0);
            assert_eq!(state.running, started);
            assert_eq!(state.threads, started);
        }
        let next = occupy(&workers);
        drop(next);
        drop(hold);
    }
}

#[tokio::test]
async fn a_panicking_job_drops_its_channel_and_the_worker_accepts_another() {
    let workers = Workers::new(1);
    let (begin, started) = channel();
    let (reply, result) = channel::<()>();
    workers
        .submit(move || {
            let _owned = reply;
            begin.send(std::thread::current().id()).unwrap();
            panic!("test job");
        })
        .unwrap();
    let first = started.recv_timeout(LIMIT).unwrap();
    assert_eq!(
        result.recv_timeout(LIMIT),
        Err(RecvTimeoutError::Disconnected)
    );
    let (tx, rx) = channel();
    workers
        .submit(move || tx.send(std::thread::current().id()).unwrap())
        .unwrap();
    assert_eq!(rx.recv_timeout(LIMIT).unwrap(), first);
}

#[test]
fn an_expired_worker_never_receives_an_unserviceable_assignment() {
    let mut workers = Workers::new(1);
    std::sync::Arc::get_mut(&mut workers.shared).unwrap().idle = Duration::ZERO;
    for _ in 0..8 {
        let (published, received) = channel();
        let task = Work::Query(Box::new(move || published.send(()).unwrap()));
        let stopped = observe_exit(&workers, task);
        received.recv_timeout(LIMIT).unwrap();
        stopped.recv_timeout(LIMIT).unwrap();
        let state = workers.shared.state.lock().unwrap();
        assert_eq!((state.threads, state.running, state.pending()), (0, 0, 0));
    }
}

#[test]
fn shutting_down_drains_the_last_assigned_request() {
    let workers = Workers::new(1);
    let (release, wait) = channel::<()>();
    let (active, started) = channel();
    let task = Work::Query(Box::new(move || {
        active.send(()).unwrap();
        let _ = wait.recv_timeout(LIMIT);
    }));
    let stopped = observe_exit(&workers, task);
    started.recv_timeout(LIMIT).unwrap();
    let (tx, rx) = channel();
    workers.submit(move || tx.send(()).unwrap()).unwrap();
    drop(workers);
    drop(release);
    rx.recv_timeout(LIMIT).unwrap();
    stopped.recv_timeout(LIMIT).unwrap();
}

#[test]
fn closing_the_pool_wakes_an_idle_worker_before_its_timeout() {
    let workers = Workers::new(1);
    let (published, received) = channel();
    let job = Work::Query(Box::new(move || published.send(()).unwrap()));
    let stopped = observe_exit(&workers, job);
    received.recv_timeout(LIMIT).unwrap();
    let deadline = std::time::Instant::now() + LIMIT;
    while workers.shared.state.lock().unwrap().running != 0 {
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    drop(workers);
    stopped.recv_timeout(LIMIT).unwrap();
}

#[tokio::test]
async fn handoffs_are_bounded_and_each_worker_takes_an_assignment_once() {
    let workers = Workers::new(4);
    for _ in 0..32 {
        let held = (0..4).map(|_| occupy(&workers)).collect::<Vec<_>>();
        let (record, log) = channel();
        for index in 0..4 {
            let item = record.clone();
            workers.submit(move || item.send(index).unwrap()).unwrap();
        }
        assert!(workers.submit(|| panic!("over limit")).is_err());
        {
            let state = workers.shared.state.lock().unwrap();
            assert_eq!((state.threads, state.running, state.pending()), (4, 4, 4));
        }
        drop(record);
        drop(held);
        let mut completed = (0..4)
            .map(|_| log.recv_timeout(LIMIT).unwrap())
            .collect::<Vec<_>>();
        completed.sort_unstable();
        assert_eq!(completed, [0, 1, 2, 3]);
        assert_eq!(log.recv_timeout(LIMIT), Err(RecvTimeoutError::Disconnected));
    }
}
