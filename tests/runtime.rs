//! Exercise the public queue and activation boundaries. The clipboard is synthetic,
//! including the deliberately blocked provider. No native host is constructed.
use cliploom::{
    engine::{Intent, Observation, Ticket, Verified},
    instance::Instance,
    model::{History, IO_LIMIT, Policy},
    platform::{Clipboard, Fault, Meta, NativeEvent, Origin, Payload, Permit, WriteMode, Written},
    runtime::{Events, Message, ReadCommand, Watch, Workers},
};
use std::{
    fs,
    process::Command,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, AtomicUsize, Ordering::SeqCst},
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

const WAIT: Duration = Duration::from_secs(3);
fn until(predicate: impl Fn() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !predicate() {
        assert!(
            Instant::now() < deadline,
            "worker did not reach the required state"
        );
        thread::sleep(Duration::from_millis(2));
    }
}

// Arm exactly one operation. The next operation on a different lane must not
// have to wait for the same gate. Dropping the sender also releases on failure.
#[derive(Default)]
struct Gate(Mutex<Option<(Sender<()>, Receiver<()>)>>);
impl Gate {
    fn arm(&self) -> (Receiver<()>, Sender<()>) {
        let (started, entered) = mpsc::channel();
        let (release, resume) = mpsc::channel();
        *self.0.lock().unwrap() = Some((started, resume));
        (entered, release)
    }
    fn pass(&self) {
        let armed = self.0.lock().unwrap().take();
        if let Some((started, resume)) = armed {
            let _ = started.send(());
            let _ = resume.recv_timeout(Duration::from_secs(10));
        }
    }
}
#[derive(Default)]
struct Board {
    generation: AtomicU64,
    own: AtomicU64,
    inspections: AtomicUsize,
    inspected: Mutex<Option<Sender<u64>>>,
    reads: AtomicUsize,
    writes: AtomicUsize,
    inspect_gate: Gate,
    write_gate: Gate,
}
impl Board {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            generation: AtomicU64::new(1),
            ..Self::default()
        })
    }
}
impl Clipboard for Board {
    fn metadata(&self) -> Result<Meta, Fault> {
        self.inspections.fetch_add(1, SeqCst);
        self.inspect_gate.pass();
        let generation = self.generation.load(SeqCst);
        if let Some(tx) = self.inspected.lock().unwrap().as_ref() {
            let _ = tx.send(generation);
        }
        Ok(Meta {
            image: None,
            generation,
            origin: Origin::Verified("Test".into()),
            own: self.own.load(SeqCst) == generation,
            sensitive: false,
            text: true,
            html: false,
            complete: true,
        })
    }
    fn read(&self, expected: &Meta, permit: &Permit) -> Result<Payload, Fault> {
        assert!(permit());
        if expected.generation != self.generation.load(SeqCst) {
            return Err(Fault::Changed);
        }
        self.reads.fetch_add(1, SeqCst);
        Ok(Payload::plain(" sample "))
    }
    fn write(&self, generation: u64, _: &Payload, _: WriteMode, permit: &Permit) -> Written {
        self.write_gate.pass();
        if !permit() {
            return Written::Rejected(Fault::Expired);
        }
        if self
            .generation
            .compare_exchange(generation, generation + 1, SeqCst, SeqCst)
            .is_err()
        {
            return Written::Rejected(Fault::Changed);
        }
        self.own.store(generation + 1, SeqCst);
        self.writes.fetch_add(1, SeqCst);
        Written::Complete(generation + 1)
    }
}

fn launch(board: Arc<Board>, instance: Option<Instance>) -> (Workers, Arc<AtomicUsize>) {
    let wakes = Arc::new(AtomicUsize::new(0));
    let count = wakes.clone();
    let events = Events::new(cpui::Waker::new(move || {
        count.fetch_add(1, SeqCst);
    }));
    (Workers::spawn(board, events, instance).unwrap(), wakes)
}
fn recv(w: &Workers) -> Message {
    w.messages.recv_timeout(WAIT).expect("missing worker reply")
}
fn copy(w: &Workers, id: u64) -> Result<(), Fault> {
    let ticket = Ticket::new(id, Intent::Copy, None, 1, w.signals.epoch.lease())?;
    w.write(
        &ticket,
        Some(Arc::new(Payload::plain("manual"))),
        ticket.permit(),
    )
}
fn watch(w: &Workers) {
    w.configure(Some(Watch {
        policy: Policy::default(),
        lease: w.signals.epoch.lease(),
    }))
}

#[test]
fn idle_notifications_do_not_poll_before_consent_or_wake_hidden_ui() {
    let board = Board::new();
    let (w, wakes) = launch(board.clone(), None);
    for _ in 0..1_000 {
        (w.signals.native)(NativeEvent::Changed)
    }
    assert!(w.messages.recv_timeout(Duration::from_millis(550)).is_err());
    assert_eq!(board.inspections.load(SeqCst), 0);
    assert_eq!(wakes.load(SeqCst), 0);
    watch(&w);
    assert!(matches!(
        recv(&w),
        Message::Observed(_, Ok(Observation::Baseline(1)))
    ));
    until(|| wakes.load(SeqCst) > 0);
    let before = board.inspections.load(SeqCst);
    until(|| board.inspections.load(SeqCst) > before);
    assert_eq!(board.reads.load(SeqCst), 0);
    assert_eq!(wakes.load(SeqCst), 1);
    w.pace(true);
    until(|| wakes.load(SeqCst) >= 3);
    w.pace(false);
    thread::sleep(Duration::from_millis(40));
    let total = wakes.load(SeqCst);
    thread::sleep(Duration::from_millis(120));
    assert_eq!(wakes.load(SeqCst), total);
}

#[test]
fn stop_and_reconfigure_must_establish_a_fresh_baseline() {
    let board = Board::new();
    let (w, _) = launch(board.clone(), None);
    watch(&w);
    assert!(matches!(
        recv(&w),
        Message::Observed(_, Ok(Observation::Baseline(1)))
    ));
    w.configure(None);
    board.generation.store(2, SeqCst);
    (w.signals.native)(NativeEvent::Changed);
    // An explicit inspection is a FIFO barrier, not a request to capture.
    w.read(ReadCommand::Inspect(20, w.signals.epoch.lease()))
        .unwrap();
    assert!(matches!(recv(&w), Message::Metadata(20, Ok(2))));
    watch(&w);
    assert!(matches!(
        recv(&w),
        Message::Observed(_, Ok(Observation::Baseline(2)))
    ));
    assert_eq!(board.reads.load(SeqCst), 0);
}

#[test]
fn notification_bursts_leave_room_for_explicit_reads() {
    let board = Board::new();
    let (w, _) = launch(board.clone(), None);
    let (entered, release) = board.inspect_gate.arm();
    let inspect = |id| ReadCommand::Inspect(id, w.signals.epoch.lease());
    w.read(inspect(1)).unwrap();
    entered.recv_timeout(WAIT).unwrap();
    for _ in 0..10_000 {
        (w.signals.native)(NativeEvent::Changed)
    }
    w.read(inspect(2))
        .expect("duplicate poll requests starved an explicit inspection");
    drop(release);
    for id in [1, 2] {
        assert!(matches!(recv(&w),Message::Metadata(n,Ok(1)) if n==id))
    }
    assert_eq!(board.inspections.load(SeqCst), 2);
}

#[test]
fn a_read_starting_just_after_a_control_tick_keeps_its_own_deadline() {
    let board = Board::new();
    let (w, wakes) = launch(board.clone(), None);
    // Observe that the control thread has started. Let it go back to
    // idle before entering a non-cancellable metadata operation.
    w.pace(true);
    until(|| wakes.load(SeqCst) > 0);
    w.pace(false);
    thread::sleep(Duration::from_millis(60));
    let (entered, release) = board.inspect_gate.arm();
    let before = Instant::now();
    let lease = w.signals.epoch.lease();
    watch(&w);
    entered.recv_timeout(WAIT).unwrap();
    // Leave scheduler slack, but not a second half-second idle tick.
    let reply = w
        .messages
        .recv_timeout(IO_LIMIT + Duration::from_millis(300));
    let elapsed = before.elapsed();
    drop(release);
    assert!(
        matches!(reply, Ok(Message::ReadStalled(ref token)) if token.valid()),
        "reader was not paused near its deadline: {elapsed:?}"
    );
    assert!(elapsed >= IO_LIMIT && !lease.valid());
    assert_eq!(board.reads.load(SeqCst), 0);
}

#[test]
fn hung_provider_does_not_block_compute_copy_control_or_shutdown() {
    let board = Board::new();
    let (w, _) = launch(board.clone(), None);
    let (entered, release) = board.inspect_gate.arm();
    let lease = w.signals.epoch.lease();
    w.read(ReadCommand::Inspect(11, lease.clone())).unwrap();
    entered.recv_timeout(WAIT).unwrap();
    let mut history = History::default();
    let id = history
        .insert(Payload::plain("Example"), Origin::Unknown, false)
        .unwrap();
    let token = w.search("EXAMPLE".into(), history.snapshot());
    assert!(matches!(recv(&w),Message::Results(t,ids) if t==token && ids==[id]));
    copy(&w, 12).unwrap();
    assert!(matches!(recv(&w), Message::Wrote(12, Verified::Written(2))));
    assert_eq!(board.writes.load(SeqCst), 1);
    assert!(matches!(
        w.messages.recv_timeout(IO_LIMIT + WAIT),
        Ok(Message::Slow)
    ));
    assert!(
        w.messages.recv_timeout(Duration::from_millis(550)).is_err(),
        "duplicate slow notice"
    );
    let stale_sink = w.signals.native.clone();
    stale_sink(NativeEvent::Lock);
    assert!(!lease.valid());
    assert!(matches!(w.events.recv_timeout(WAIT), Ok(NativeEvent::Lock)));
    let start = Instant::now();
    let weak = Arc::downgrade(&board);
    drop(board);
    drop(w);
    assert!(
        start.elapsed() < Duration::from_secs(1),
        "drop waited for a stuck provider"
    );
    drop(release);
    // A callback retained by the OS must not keep the read loop and adapter alive.
    until(|| weak.upgrade().is_none());
    drop(stale_sink);
}

#[test]
fn writer_is_bounded_and_queued_writes_cannot_outlive_the_lease() {
    let board = Board::new();
    let (w, _) = launch(board.clone(), None);
    let (entered, release) = board.write_gate.arm();
    copy(&w, 1).unwrap();
    entered.recv_timeout(WAIT).unwrap();
    copy(&w, 2).unwrap();
    assert_eq!(copy(&w, 3), Err(Fault::Busy));
    let lease = w.signals.epoch.lease();
    (w.signals.native)(NativeEvent::TogglePause);
    assert!(!lease.valid());
    drop(release);
    for id in [1, 2] {
        assert!(matches!(recv(&w),Message::Wrote(n,Verified::Failed(Fault::Expired)) if n==id));
    }
    assert_eq!(board.writes.load(SeqCst), 0);
}

#[test]
fn sample_overflow_is_counted_and_resume_barrier_is_never_dropped() {
    let board = Board::new();
    let (w, wakes) = launch(board.clone(), None);
    watch(&w);
    assert!(matches!(
        recv(&w),
        Message::Observed(_, Ok(Observation::Baseline(1)))
    ));
    until(|| wakes.load(SeqCst) == 1);
    assert!(matches!(
        w.messages.try_recv(),
        Err(mpsc::TryRecvError::Empty)
    ));
    let (tx, inspected) = mpsc::channel();
    *board.inspected.lock().unwrap() = Some(tx);
    for generation in 2..=21 {
        board.generation.store(generation, SeqCst);
        (w.signals.native)(NativeEvent::Changed);
        // Each snapshot reads its generation before and after the body.
        // Advance the fixture only once the second probe has sampled it.
        let deadline = Instant::now() + WAIT;
        for _ in 0..2 {
            loop {
                let wait = deadline
                    .checked_duration_since(Instant::now())
                    .expect("missing snapshot");
                if inspected.recv_timeout(wait).unwrap() == generation {
                    break;
                }
            }
        }
    }
    *board.inspected.lock().unwrap() = None;
    assert_eq!(board.reads.load(SeqCst), 20);
    until(|| w.stats.missed.load(SeqCst) == 12);
    assert_eq!(
        wakes.load(SeqCst),
        2,
        "baseline, then one wake for eight pending samples"
    );
    // A full result channel cannot keep a private row snapshot alive.
    let mut history = History::default();
    let id = history
        .insert(Payload::plain("test marker"), Origin::Unknown, false)
        .unwrap();
    let weak = Arc::downgrade(history.get(id).unwrap());
    let token = w.search("marker".into(), history.snapshot());
    history.clear();
    until(|| w.stats.searches.load(SeqCst) > 0);
    w.cancel_search();
    until(|| weak.upgrade().is_none());
    w.signals.epoch.revoke();
    let before = board.inspections.load(SeqCst);
    watch(&w);
    until(|| board.inspections.load(SeqCst) > before);
    let mut delivered = 0;
    loop {
        match recv(&w) {
            Message::Observed(lease, Ok(Observation::Baseline(21))) => {
                assert!(lease.valid());
                break;
            }
            Message::Observed(lease, Ok(Observation::Captured(..))) => {
                assert!(!lease.valid());
                delivered += 1
            }
            Message::Results(t, _) if t == token => (),
            _ => panic!("unexpected sample"),
        }
    }
    assert_eq!(delivered + w.stats.missed.load(SeqCst), 20);
}

#[test]
fn search_folds_width_and_case_but_only_matches_approved_text_and_sources() {
    let (w, _) = launch(Board::new(), None);
    let mut h = History::persistent();
    let data = Payload {
        image: None,
        text: "ＡＢＣ　中文 Straße ｶﾞ cafe\u{301}".into(),
        html: Some("<i>markup</i>".into()),
    };
    let first = h
        .insert(data.clone(), Origin::Verified("ＥＤＩＴＯＲ".into()), false)
        .unwrap();
    let second = h
        .insert(data, Origin::Inferred("笔记".into()), false)
        .unwrap();
    h.set_group(first, Some("group".into())).unwrap();
    let third = h
        .insert(Payload::plain("样本 ABC 🧪"), Origin::Unknown, false)
        .unwrap();
    for (term, expected) in [
        ("abc 中", vec![second, first]),
        ("ａＢc", vec![third, second, first]),
        ("É", vec![second, first]),
        ("文", vec![second, first]),
        ("ＳＴＲＡＳＳＥ", vec![second, first]),
        ("ガ", vec![second, first]),
        ("editor", vec![first]),
        ("记", vec![second]),
        ("markup", vec![]),
        ("group", vec![]),
    ] {
        let token = w.search(term.into(), h.snapshot());
        assert!(matches!(recv(&w), Message::Results(t, ids) if t == token && ids == expected));
    }
}

#[test]
fn repeated_large_text_restores_and_matches_each_event_in_frozen_order() {
    use cliploom::model::{Entry, PERSISTENT_LIMIT, now_ms};

    let (w, _) = launch(Board::new(), None);
    let data = cliploom::model::HistoryBody::resident(Payload::plain(format!(
        "{}末尾 ＡＢＣ",
        "中文 sample 1234 🧪 ".repeat(14_000)
    )));
    let count = PERSISTENT_LIMIT as u64;
    let created_ms = now_ms();
    let rows = (1..=count)
        .rev()
        .map(|id| {
            Arc::new(Entry {
                id,
                committed: id,
                data: data.clone(),
                origin: Origin::Unknown,
                seen: Instant::now(),
                protected: false,
                created_ms,
                favorite: false,
                group: None,
                applied: vec![],
            })
        })
        .collect();
    let h = History::from_parts(count, rows).unwrap();
    assert_eq!(h.total_bytes(), data.size());
    let token = w.search("末尾 abc".into(), h.snapshot());
    assert!(
        matches!(recv(&w), Message::Results(t, ids) if t == token && ids.iter().copied().eq((1..=count).rev()))
    );
}

#[test]
fn latest_query_wins_and_cancellation_releases_rows() {
    let (w, _) = launch(Board::new(), None);
    let mut h = History::default();
    let id = h
        .insert(
            Payload::plain("visible"),
            Origin::Verified("Editor".into()),
            false,
        )
        .unwrap();
    h.insert(Payload::plain("unrelated"), Origin::Unknown, false)
        .unwrap();
    let weak = Arc::downgrade(h.get(id).unwrap());
    for _ in 0..1000 {
        w.search("unrelated".into(), h.snapshot());
    }
    let latest = w.search("eDiToR".into(), h.snapshot());
    h.clear();
    loop {
        if let Message::Results(token, ids) = recv(&w)
            && token == latest
        {
            assert_eq!(ids, [id]);
            break;
        }
    }
    w.cancel_search();
    until(|| weak.upgrade().is_none());
    assert_eq!(w.stats.reads.load(SeqCst), 0);
    assert_eq!(w.stats.writes.load(SeqCst), 0);
}

#[test]
fn instance_activation_is_coalesced_and_wakes_the_existing_process() {
    const CHILD: &str = "CLIPLOOM_RUNTIME_TEST_PARENT";
    let parent = std::env::var(CHILD).ok().map(|s| s.parse::<u32>().unwrap());
    let dir = std::env::temp_dir().join(format!(
        "cliploom-test-{}",
        parent.unwrap_or_else(std::process::id)
    ));
    let enter = || Instance::at(dir.clone()).unwrap();
    if parent.is_some() {
        assert!(enter().is_none());
        return;
    }
    let instance = enter().expect("test directory already in use");
    for _ in 0..3 {
        assert!(enter().is_none())
    }
    assert_eq!(fs::metadata(dir.join("activate")).unwrap().len(), 0);
    assert!(instance.activation());
    assert!(!instance.activation());
    let (w, _) = launch(Board::new(), Some(instance));
    let child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "instance_activation_is_coalesced_and_wakes_the_existing_process",
        ])
        .env(CHILD, std::process::id().to_string())
        .output()
        .unwrap();
    assert!(child.status.success());
    assert!(matches!(w.events.recv_timeout(WAIT), Ok(NativeEvent::Show)));
    assert!(!dir.join("activate").exists());
    drop(w);
    until(|| enter().is_some());
    let _ = fs::remove_file(dir.join("activate"));
    fs::remove_file(dir.join("instance.lock")).unwrap();
    fs::remove_dir(dir).unwrap();
}

#[test]
fn controls_preempt_an_invocation_storm_and_keep_lock_before_unlock() {
    let wakes = Arc::new(AtomicUsize::new(0));
    let count = wakes.clone();
    let events = Events::new(cpui::Waker::new(move || {
        count.fetch_add(1, SeqCst);
    }));
    let sink = events.signals.native;
    let lease = events.signals.epoch.lease();
    for _ in 0..2000 {
        sink(NativeEvent::Panel(Default::default()));
        sink(NativeEvent::Direct(Default::default()));
    }
    assert!(wakes.load(SeqCst) < 20);
    sink(NativeEvent::Lock);
    sink(NativeEvent::Unlock);
    sink(NativeEvent::Show);
    assert!(!lease.valid() && events.native.pending_control());
    assert!(matches!(events.native.try_recv(), Ok(NativeEvent::Lock)));
    assert!(matches!(events.native.try_recv(), Ok(NativeEvent::Unlock)));
    assert!(events.native.try_recv().is_err());
    let new = events.signals.epoch.lease();
    sink(NativeEvent::TogglePause);
    sink(NativeEvent::Quit);
    sink(NativeEvent::Panel(Default::default()));
    assert!(!new.valid());
    assert!(matches!(
        events.native.try_recv(),
        Ok(NativeEvent::TogglePause)
    ));
    assert!(matches!(events.native.try_recv(), Ok(NativeEvent::Quit)));
    assert!(events.native.try_recv().is_err());
}

#[test]
fn full_stop_survives_lock_or_quit_and_displaces_queued_resume_and_enhancement() {
    for quit in [false, true] {
        let events = Events::new(cpui::Waker::new(|| {}));
        let sink = events.signals.native;
        sink(NativeEvent::TogglePause);
        let pending = events.signals.epoch.lease();
        sink(NativeEvent::StopAll);
        assert!(!pending.valid());
        sink(NativeEvent::TogglePause);
        sink(NativeEvent::StopAll);
        sink(NativeEvent::Direct(Default::default()));
        sink(NativeEvent::Lock);
        sink(NativeEvent::Unlock);
        if quit {
            sink(NativeEvent::Quit);
        }
        sink(NativeEvent::Show);
        assert!(matches!(events.native.try_recv(), Ok(NativeEvent::StopAll)));
        if quit {
            assert!(matches!(events.native.try_recv(), Ok(NativeEvent::Quit)));
        } else {
            assert!(matches!(events.native.try_recv(), Ok(NativeEvent::Lock)));
            assert!(matches!(events.native.try_recv(), Ok(NativeEvent::Unlock)));
        }
        assert!(events.native.try_recv().is_err());
    }
}
