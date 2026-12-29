use super::*;
use tokio::runtime::Builder;

#[test]
fn abandoning_an_empty_body_signals_the_producer_before_the_first_write() {
    let (writer, reader) = mpsc::channel(4);
    let cancel = CancelToken::new();
    let body = Body::from_stream(Results {
        reader: ReceiverStream::new(reader),
        cancel: cancel.clone(),
    });
    assert!(!cancel.is_cancelled() && !writer.is_closed());
    drop(body);
    assert!(cancel.is_cancelled() && writer.is_closed());
}

#[test]
fn a_full_output_queue_cannot_outlive_the_request_deadline() {
    Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let (tx, mut rx) = mpsc::channel(1);
            tx.try_send(Ok(Bytes::from_static(b"first"))).unwrap();
            let start = Instant::now();
            let deadline = start + Duration::from_millis(50);
            let task = tokio::task::spawn_blocking(move || {
                let mut out = Channel {
                    sender: tx,
                    deadline: Some(deadline),
                };
                out.write_all(b"second")
            });
            let written = tokio::time::timeout(Duration::from_secs(2), task).await;
            // Avoid leaving a producer waiting on a failed assertion.
            rx.close();
            let error = written
                .expect("producer kept a busy slot")
                .unwrap()
                .unwrap_err();
            assert!(Instant::now() >= deadline);
            assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
            assert_eq!(rx.recv().await.unwrap().unwrap(), b"first".as_slice());
            assert!(rx.recv().await.is_none());
        })
}
