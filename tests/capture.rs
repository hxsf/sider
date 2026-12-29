//! M0 capture-side fault injection. All inputs are synthetic. No native host,
//! pasteboard, accessibility service, UI loop or elapsed-time sleeps are used.
use cliploom::{
    engine::{self, Intent, Monitor, Observation, Receipt},
    model::{Epoch, Policy},
    platform::*,
    runtime::{Events, Message, ReadCommand, Watch, Workers},
    session::{Recording, Session},
};
use std::{
    cell::RefCell,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(5);
type Hook = Box<dyn FnOnce(&Board) + Send>;

fn metadata(generation: u64) -> Meta {
    Meta {
        generation,
        origin: Origin::Verified("example.editor".into()),
        sensitive: false,
        own: false,
        text: true,
        html: true,
        complete: true,
    }
}

#[derive(Default)]
struct Board {
    state: Mutex<Option<Meta>>,
    metadata_seen: Mutex<Option<Sender<()>>>,
    reads: Mutex<Vec<u64>>,
    writes: AtomicUsize,
    sends: AtomicUsize,
    wrong_formats: AtomicBool,
    on_read: Mutex<Option<Hook>>,
}

impl Board {
    fn set(&self, meta: Meta) {
        *self.state.lock().unwrap() = Some(meta);
    }
    fn reads(&self) -> Vec<u64> {
        self.reads.lock().unwrap().clone()
    }
    fn on_read(&self, f: impl FnOnce(&Board) + Send + 'static) {
        *self.on_read.lock().unwrap() = Some(Box::new(f));
    }
    fn block_next(&self) -> (Receiver<()>, Sender<()>) {
        let (entered, start) = mpsc::channel();
        let (release, resume) = mpsc::channel();
        self.on_read(move |_| {
            entered.send(()).unwrap();
            let _ = resume.recv_timeout(TIMEOUT);
        });
        (start, release)
    }
    fn assert_no_output(&self) {
        assert_eq!(self.writes.load(Ordering::SeqCst), 0);
        assert_eq!(self.sends.load(Ordering::SeqCst), 0);
    }
}

impl Clipboard for Board {
    fn metadata(&self) -> Result<Meta, Fault> {
        if let Some(tx) = self.metadata_seen.lock().unwrap().take() {
            tx.send(()).unwrap();
        }
        self.state.lock().unwrap().clone().ok_or(Fault::Unavailable)
    }

    fn read(&self, expected: &Meta, _: &Permit) -> Result<Payload, Fault> {
        self.reads.lock().unwrap().push(expected.generation);
        // Deliberately return bytes even after a mid-read change or revocation.
        // The coordinator must independently reject this stale completion.
        if let Some(hook) = self.on_read.lock().unwrap().take() {
            hook(self);
        }
        Ok(Payload {
            text: "demo-marker".into(),
            html: (expected.html != self.wrong_formats.load(Ordering::SeqCst))
                .then(|| "<b>demo-marker</b>".into()),
        })
    }

    fn write(&self, _: u64, _: &Payload, _: WriteMode, _: &Permit) -> Written {
        self.writes.fetch_add(1, Ordering::SeqCst);
        Written::Unknown
    }
}

#[test]
fn t04_t12_baseline_echo_and_external_identical_copy() {
    let board = Board::default();
    let lease = Epoch::default().lease();
    let mut monitor = Monitor::default();
    let mut observe = |meta| {
        board.set(meta);
        monitor.observe(&board, &Policy::default(), &lease).unwrap()
    };
    assert!(matches!(observe(metadata(1)), Observation::Baseline(1)));
    assert!(matches!(observe(metadata(2)), Observation::Captured(2, _)));
    let mut echo = metadata(3);
    echo.own = true;
    assert!(matches!(observe(echo), Observation::Skipped(3, _)));
    // Even after the temporary ownership marker expires, a delayed notification
    // is not a new copy. A proven external new generation with the same bytes is.
    assert!(matches!(observe(metadata(3)), Observation::Unchanged));
    assert!(matches!(observe(metadata(4)), Observation::Captured(4, _)));
    assert!(matches!(observe(metadata(4)), Observation::Unchanged));
    assert_eq!(board.reads(), [2, 4]);
    board.assert_no_output();
}

#[test]
fn t04_sequence_wrap_requires_a_new_baseline() {
    let board = Board::default();
    let lease = Epoch::default().lease();
    let mut monitor = Monitor::default();
    let mut observe = |generation| {
        board.set(metadata(generation));
        monitor.observe(&board, &Policy::default(), &lease).unwrap()
    };
    assert!(matches!(observe(u32::MAX as u64), Observation::Baseline(_)));
    assert!(matches!(observe(1), Observation::Baseline(1)));
    assert!(matches!(observe(2), Observation::Captured(2, _)));
    assert_eq!(board.reads(), [2]);
}

#[test]
fn t05_rejections_precede_all_body_access_even_for_direct() {
    let board = Board::default();
    let mut monitor = Monitor::default();
    let lease = Epoch::default().lease();
    let permit = lease.permit(Instant::now() + TIMEOUT);
    board.set(metadata(1));
    monitor.observe(&board, &Policy::default(), &lease).unwrap();
    for (i, (strict, origin, sensitive, error)) in [
        (true, Origin::Unknown, false, Fault::Denied),
        (
            true,
            Origin::Inferred("example.editor".into()),
            false,
            Fault::Denied,
        ),
        (
            false,
            Origin::Inferred("Example.Vault".into()),
            false,
            Fault::Denied,
        ),
        (
            false,
            Origin::Verified("example.vault".into()),
            false,
            Fault::Denied,
        ),
        (false, Origin::Unknown, true, Fault::Sensitive),
    ]
    .into_iter()
    .enumerate()
    {
        let policy = Policy {
            strict,
            excluded: vec!["  VAULT ".into()],
            mask: None,
        };
        let g = i as u64 + 2;
        board.set(Meta {
            origin,
            sensitive,
            ..metadata(g)
        });
        assert!(matches!(
            monitor.observe(&board, &policy, &lease),
            Ok(Observation::Skipped(id, e)) if id == g && e == error
        ));
        assert_eq!(
            engine::direct(&board, g, &policy, &permit).err(),
            Some(error)
        );
        assert!(matches!(
            monitor.observe(&board, &Policy::default(), &lease),
            Ok(Observation::Unchanged)
        ));
    }
    assert!(board.reads().is_empty());
    board.assert_no_output();
}

#[test]
fn t04_t05_recheck_each_snapshot_before_exposing_either_format() {
    for (after, fault) in [
        (metadata(3), Fault::Changed),
        (
            Meta {
                html: false,
                ..metadata(2)
            },
            Fault::Changed,
        ),
        (
            Meta {
                own: true,
                ..metadata(2)
            },
            Fault::Changed,
        ),
        (
            Meta {
                sensitive: true,
                ..metadata(2)
            },
            Fault::Sensitive,
        ),
        (
            Meta {
                origin: Origin::Verified("other.editor".into()),
                ..metadata(2)
            },
            Fault::Changed,
        ),
    ] {
        let board = Board::default();
        let lease = Epoch::default().lease();
        let mut monitor = Monitor::default();
        let policy = Policy::default();
        board.set(metadata(1));
        monitor.observe(&board, &policy, &lease).unwrap();
        board.set(metadata(2));
        board.on_read(move |b| b.set(after));
        assert!(matches!(
            monitor.observe(&board, &policy, &lease),
            Ok(Observation::Skipped(2, e)) if e == fault
        ));
        assert_eq!(board.reads(), [2]);
        board.assert_no_output();
    }
}

#[test]
fn t04_missing_or_unsolicited_html_cannot_be_hidden_by_masking() {
    let board = Board::default();
    board.wrong_formats.store(true, Ordering::SeqCst);
    let permit = Epoch::default().lease().permit(Instant::now() + TIMEOUT);
    let policy = Policy {
        mask: Some("marker".into()),
        ..Policy::default()
    };
    for html in [true, false] {
        let meta = Meta {
            html,
            ..metadata(4)
        };
        board.set(meta.clone());
        assert!(matches!(
            engine::read_allowed(&board, &meta, &policy, &permit),
            Err(Fault::Changed)
        ));
    }
    board.assert_no_output();
}

#[test]
fn t05_masked_capture_cannot_reveal_unfiltered_html() {
    let board = Board::default();
    board.set(metadata(1));
    let policy = Policy {
        strict: true,
        mask: Some("marker".into()),
        ..Policy::default()
    };
    let permit = Epoch::default().lease().permit(Instant::now() + TIMEOUT);
    let snap = engine::read_allowed(&board, &metadata(1), &policy, &permit).unwrap();
    assert!(snap.protected && !snap.complete);
    assert!(!snap.data.text.contains("marker"));
    assert!(snap.data.html.is_none());
    assert_eq!(
        policy
            .protect(Payload::plain("x".repeat(FORMAT_LIMIT + 1)))
            .err(),
        Some(Fault::TooLarge)
    );
    assert_eq!(
        policy.protect(Payload::plain("\0")).err(),
        Some(Fault::Invalid)
    );
}

// Session::start constructs the host synchronously. Use thread-local handoff
// so parallel tests never share a clipboard or a native event channel.
thread_local! {
    static CONNECTED: RefCell<Option<(Arc<Board>, Sink)>> = const { RefCell::new(None) };
}

struct TestHost(Arc<Board>);

impl Host for TestHost {
    fn start(sink: Sink) -> Result<Self, Fault> {
        let board = Arc::new(Board::default());
        board.set(metadata(1));
        CONNECTED.with(|slot| slot.replace(Some((board.clone(), sink))));
        Ok(Self(board))
    }
    fn clipboard(&self) -> Arc<dyn Clipboard> {
        self.0.clone()
    }
    fn bind(&mut self, _: Binding, _: Option<Key>) -> Result<(), Fault> {
        Ok(())
    }
    fn tray_available(&self) -> bool {
        true
    }
    fn send_available(&self) -> bool {
        true
    }
    fn released(&self) -> bool {
        true
    }
    fn restore(&mut self, _: &Target) -> Result<(), Fault> {
        Ok(())
    }
    fn focused(&self, _: &Target) -> bool {
        true
    }
    fn focus_permit(&self, _: &Target) -> Permit {
        Arc::new(|| true)
    }
    fn send(&mut self, _: &Target, _: u64, _: &Permit) -> Sent {
        self.0.sends.fetch_add(1, Ordering::SeqCst);
        Sent::Unknown
    }
}

struct Fixture {
    app: Session<TestHost>,
    board: Arc<Board>,
    signal: Sink,
    wake: Receiver<()>,
}

fn waker() -> (cpui::Waker, Receiver<()>) {
    let (tx, rx) = mpsc::channel();
    (
        cpui::Waker::new(move || {
            let _ = tx.send(());
        }),
        rx,
    )
}

impl Fixture {
    fn new() -> Self {
        let (waker, wake) = waker();
        let app = Session::start(waker, None).unwrap();
        let (board, signal) = CONNECTED.with(|slot| slot.take().unwrap());
        Self {
            app,
            board,
            signal,
            wake,
        }
    }
    fn until(&mut self, done: impl Fn(&Session<TestHost>) -> bool) {
        let end = Instant::now() + TIMEOUT;
        loop {
            self.app.pump();
            if done(&self.app) {
                return;
            }
            self.wake
                .recv_timeout(end.saturating_duration_since(Instant::now()))
                .unwrap();
        }
    }
    fn start(&mut self) {
        self.app.set_recording(Recording::On);
        self.until(|a| a.primed() && a.anchor_ready());
    }
    fn notify(&self, generation: u64) {
        self.board.set(metadata(generation));
        (self.signal)(NativeEvent::Changed);
    }
    fn search(&mut self, query: &str) {
        self.app.query = query.into();
        self.app.apply_filter();
    }
}

#[test]
fn t01_demo_and_late_search_cannot_escape_their_view() {
    let mut f = Fixture::new();
    f.app.show_demo();
    let all = f.app.matching().to_vec();
    let view = f.app.selected.ready().unwrap();
    assert_eq!(f.app.submit(Intent::Copy, view), Err(Fault::Denied));
    f.search("Safari");
    // This is the only active worker. The wake proves that the old result
    // was already queued, so this tests delivery after cancellation.
    f.wake.recv_timeout(TIMEOUT).unwrap();
    f.search("");
    f.app.pump();
    assert_eq!(f.app.matching(), all);
    f.search("Safari");
    f.wake.recv_timeout(TIMEOUT).unwrap();
    f.app.dismiss();
    f.app.pump();
    assert!(f.app.matching().is_empty());
    assert!(f.app.selected.ready().is_none());
    assert!(f.board.reads().is_empty());
    f.board.assert_no_output();
}

#[test]
fn t01_background_capture_must_not_remove_unrelated_demo_search_rows() {
    let mut f = Fixture::new();
    f.start();
    f.app.show_demo();
    let id = f.app.examples.last().unwrap().id;
    let text = f.app.examples.last().unwrap().data.text.clone();
    f.notify(2);
    f.until(|a| a.count() == 1);
    f.search(&text);
    f.until(|a| !a.searching());
    assert_eq!(f.app.matching(), [id]);
    assert_eq!(f.board.reads(), [2]);
    f.board.assert_no_output();
}

#[test]
fn t04_t14_slow_capture_does_not_block_search_or_borrow_new_consent() {
    let mut f = Fixture::new();
    f.start();
    f.app.show_demo();
    let (entered, release) = f.board.block_next();
    f.notify(2);
    entered.recv_timeout(TIMEOUT).unwrap();
    f.search("Safari");
    f.until(|a| !a.searching());
    assert_eq!(f.app.matching().len(), 1);
    let lease = f.app.epoch().lease();
    (f.signal)(NativeEvent::Lock);
    assert!(!lease.valid(), "revocation must precede the next UI frame");
    f.app.pump();
    assert!(!f.app.visible && !f.app.primed());
    f.notify(3);
    f.notify(3);
    (f.signal)(NativeEvent::Unlock);
    f.app.pump();
    release.send(()).unwrap();
    f.until(Session::primed);
    assert_eq!(f.app.count(), 0);
    f.notify(4);
    f.until(|a| a.count() == 1);
    assert_eq!(f.board.reads(), [2, 4]);
    f.board.assert_no_output();
}

#[test]
fn t14_late_completion_does_not_resurrect_cleared_history() {
    let mut f = Fixture::new();
    f.start();
    let (entered, release) = f.board.block_next();
    f.notify(2);
    entered.recv_timeout(TIMEOUT).unwrap();
    while f.wake.try_recv().is_ok() {}
    release.send(()).unwrap();
    f.wake.recv_timeout(TIMEOUT).unwrap();
    // A complete capture result is in flight, but has not crossed the UI gate.
    f.app.clear();
    f.until(|a| a.primed() && a.anchor_ready());
    assert_eq!(f.app.count(), 0);
    assert!(f.app.matching().is_empty());
    assert_eq!(f.board.reads(), [2]);
    f.board.assert_no_output();
}

#[test]
fn t14_pause_rejects_a_queued_direct_shortcut_and_skips_the_pause_interval() {
    let mut f = Fixture::new();
    f.start();
    f.app.set_send(true);
    f.app.set_binding(Binding::Direct, Some(Key::B)).unwrap();
    f.until(Session::primed);
    f.app.dismiss();
    f.app.set_recording(Recording::Paused);
    f.notify(2);
    f.app.native_event(NativeEvent::Direct(Invocation {
        generation: Some(2),
        target: Some(Target {
            token: 7,
            app: "example.editor".into(),
        }),
    }));
    assert_eq!(f.app.last_receipt, Some(Receipt::Rejected(Fault::Denied)));
    f.app.set_recording(Recording::On);
    f.until(Session::primed);
    assert!(f.board.reads().is_empty());
    assert_eq!(f.app.count(), 0);
    f.notify(3);
    f.until(|a| a.count() == 1);
    assert_eq!(f.board.reads(), [3]);
    f.board.assert_no_output();
}

#[test]
fn t04_full_results_lane_does_not_discard_the_only_baseline() {
    let (waker, wake) = waker();
    let board = Arc::new(Board::default());
    board.set(metadata(10));
    let workers = Workers::spawn(board.clone(), Events::new(waker), None).unwrap();
    let lease = workers.signals.epoch.lease();
    // Do not pump the UI. A worker wake acknowledges each queued result.
    const CAPACITY: u64 = 8;
    for id in 0..CAPACITY {
        workers
            .read(ReadCommand::Inspect(id, lease.clone()))
            .unwrap();
        wake.recv_timeout(TIMEOUT).unwrap();
    }
    let (tx, rx) = mpsc::channel();
    *board.metadata_seen.lock().unwrap() = Some(tx);
    workers.configure(Some(Watch {
        policy: Policy::default(),
        lease: lease.clone(),
    }));
    rx.recv_timeout(TIMEOUT).unwrap();
    // Queue a fence. Once the UI resumes, the baseline must arrive before
    // the fence, even though the result lane was full at consent time.
    workers.read(ReadCommand::Inspect(CAPACITY, lease)).unwrap();
    let message = || workers.messages.recv_timeout(TIMEOUT).unwrap();
    for id in 0..CAPACITY {
        assert!(matches!(message(), Message::Metadata(n, Ok(10)) if id == n));
    }
    assert!(matches!(
        message(),
        Message::Observed(_, Ok(Observation::Baseline(10)))
    ));
    assert!(matches!(message(), Message::Metadata(CAPACITY, Ok(10))));
    assert!(board.reads().is_empty());
}

#[test]
fn t04_relaxing_policy_cannot_backfill_a_queued_unverified_copy() {
    let mut f = Fixture::new();
    f.app.set_policy(Policy {
        strict: true,
        ..Policy::default()
    });
    f.start();
    let (entered, release) = f.board.block_next();
    f.notify(2);
    entered.recv_timeout(TIMEOUT).unwrap();
    let unverified = |generation| Meta {
        origin: Origin::Unknown,
        ..metadata(generation)
    };
    f.board.set(unverified(3));
    (f.signal)(NativeEvent::Changed);
    (f.signal)(NativeEvent::Changed);
    f.app.set_policy(Policy::default());
    release.send(()).unwrap();
    f.until(|a| a.primed() && a.anchor_ready());
    assert_eq!(f.app.count(), 0);
    assert_eq!(f.board.reads(), [2]);
    f.board.set(unverified(4));
    (f.signal)(NativeEvent::Changed);
    f.until(|a| a.count() == 1);
    assert_eq!(f.board.reads(), [2, 4]);
    f.board.assert_no_output();
}
