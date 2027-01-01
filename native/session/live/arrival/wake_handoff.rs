//! Exercise the real pump with a single coalesced UI wake, not a polling loop.
use super::*;
use std::sync::mpsc;

const LIMIT: Duration = Duration::from_secs(8);

fn drive(
    s: &mut Session<Device>,
    events: &mpsc::Receiver<()>,
    done: impl Fn(&Session<Device>) -> bool,
) {
    let end = Instant::now() + LIMIT;
    while !done(s) {
        let left = end
            .checked_duration_since(Instant::now())
            .expect("pump never settled");
        events
            .recv_timeout(left)
            .expect("queued work stranded without a wake");
        s.pump();
        assert!(!s.library_blocked());
    }
}

#[test]
fn yielding_to_sixteen_storage_receipts_rearms_a_full_result_queue() {
    let (tx, events) = mpsc::sync_channel(1);
    let mut s = Session::start_library_fixture(Wake::new(move || {
        let _ = tx.try_send(());
    }))
    .unwrap();
    drive(&mut s, &events, |s| !s.library_loading() && !s.is_saving());
    s.enable_library();
    drive(&mut s, &events, |s| s.primed() && !s.is_saving());

    // Queue a full pump batch of inert acknowledgements. The storage owner
    // reaches the next read only after posting all 16, then waits for us.
    for _ in 0..16 {
        s.try_enqueue(Command::SavePanel(None), false).unwrap();
    }
    let release = publication::hold_owner(&mut s);

    // A denied command never reads a body. Each permit proves the preceding
    // reply was enqueued by the serial reader. The ninth reply cannot fit in
    // eight slots, so the tenth command cannot start before a second pump.
    let (entered, reader) = mpsc::channel();
    for id in 1..=10 {
        let probe = entered.clone();
        let reject = Arc::new(move || {
            let _ = probe.send(id);
            false
        });
        s.workers
            .read(ReadCommand::Direct(id, 1, Policy::default(), reject))
            .unwrap();
        if id <= 9 {
            assert_eq!(reader.recv_timeout(LIMIT), Ok(id));
        }
    }
    events.recv_timeout(LIMIT).unwrap();
    s.pump();
    assert_eq!(reader.try_recv(), Err(mpsc::TryRecvError::Empty));
    drive(&mut s, &events, |s| {
        !s.is_saving() && reader.try_recv() == Ok(10)
    });
    release.send(()).unwrap();
    drive(&mut s, &events, |s| s.workers.budget.levels() == (0, 0, 0));
    assert_eq!(s.stats(), (0, 0, 0));
}
