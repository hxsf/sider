use super::*;
use std::{sync::mpsc, thread, time::Duration};

#[test]
fn a_result_between_empty_and_clear_is_delivered_without_a_later_event() {
    let gate = QueueSignal::default();
    let (send, receive) = mpsc::channel();
    let (tx, rx) = mpsc::channel();
    let wake = Wake::new(move || tx.send(()).unwrap());
    let post = |n| {
        send.send(n).unwrap();
        gate.posted(&wake);
    };
    post(1);
    rx.try_recv().unwrap();
    assert_eq!(gate.try_recv(|| receive.try_recv()), Ok(1));
    let mut once = true;
    let next = gate.try_recv(|| {
        let item = receive.try_recv();
        if std::mem::take(&mut once) {
            assert_eq!(item, Err(TryRecvError::Empty));
            post(2);
            assert!(rx.try_recv().is_err());
        }
        item
    });
    assert_eq!(next, Ok(2));
    assert_eq!(
        gate.try_recv(|| receive.try_recv()),
        Err(TryRecvError::Empty)
    );
    post(3);
    rx.try_recv().unwrap();
    assert_eq!(gate.try_recv(|| receive.try_recv()), Ok(3));
}

#[test]
fn concurrent_producers_and_a_yielding_consumer_do_not_lose_the_last_result() {
    let gate = QueueSignal::default();
    let (send, receive) = mpsc::sync_channel(8);
    // Represent a desktop event loop that coalesces redundant update requests.
    let (tx, events) = mpsc::sync_channel(1);
    let wake = Wake::new(move || {
        let _ = tx.try_send(());
    });
    let workers: Vec<_> = (0..4)
        .map(|lane| {
            let (send, gate, wake) = (send.clone(), gate.clone(), wake.clone());
            thread::spawn(move || {
                for seq in 0..512 {
                    send.send((lane, seq)).unwrap();
                    gate.posted(&wake);
                }
            })
        })
        .collect();
    let mut counts = [0; 4];
    while counts != [512; 4] {
        events
            .recv_timeout(Duration::from_secs(3))
            .expect("stranded result");
        for i in 0..16 {
            let Ok((lane, seq)) = gate.try_recv(|| receive.try_recv()) else {
                break;
            };
            assert_eq!(counts[lane], seq);
            counts[lane] += 1;
            if i == 15 {
                wake.wake();
            }
        }
    }
    for worker in workers {
        worker.join().unwrap();
    }
    assert!(matches!(
        gate.try_recv(|| receive.try_recv()),
        Err(TryRecvError::Empty)
    ));
}

#[test]
fn storage_batches_replies_without_consuming_or_delaying_the_exit_receipt() {
    use crate::storage::{Command, Response, connect};
    let (tx, rx) = mpsc::channel();
    let mut port = connect(None, Wake::new(move || tx.send(()).unwrap())).unwrap();
    for _ in 0..8 {
        port.submit(Command::SavePanel(None)).unwrap();
    }
    port.close();
    let result = port
        .take_close()
        .unwrap()
        .recv_timeout(Duration::from_secs(4))
        .unwrap();
    assert_eq!(result, Ok(()));
    assert_eq!(rx.try_iter().count(), 1);
    for number in 1..=8 {
        let reply = port.receive().unwrap();
        assert_eq!(reply.number, number);
        assert!(matches!(reply.result, Ok(Response::PanelSaved(true))));
    }
    assert!(!port.pending() && port.receive().is_none());
}
