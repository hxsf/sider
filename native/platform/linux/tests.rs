//! Run with xvfb-run -a cargo test --lib platform::linux -- --ignored --test-threads=1.
//! xclip and xdotool are external peers in the test, never runtime dependencies.
use super::*;
use crate::{
    engine::{Monitor, Observation},
    model::{Epoch, Policy},
};
use std::{
    io::Write,
    process::{Child, Command, Stdio},
};

static DISPLAY_GUARD: Mutex<()> = Mutex::new(());
fn isolated() -> std::sync::MutexGuard<'static, ()> {
    let auth = std::env::var("XAUTHORITY").unwrap_or_default();
    let display = std::env::var("DISPLAY").unwrap_or_default();
    assert!(
        auth.contains("/xvfb-run.") && auth.ends_with("/Xauthority") && display.starts_with(':'),
        "Only run this test under an isolated xvfb-run session"
    );
    DISPLAY_GUARD.lock().unwrap()
}

struct Peer(Child);
impl Peer {
    fn new(selection: &str, body: &str) -> Self {
        let mut child = Command::new("xclip")
            .args(["-selection", selection, "-quiet"])
            .stdin(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(body.as_bytes())
            .unwrap();
        Self(child)
    }
}
impl Drop for Peer {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn pasted(selection: &str) -> String {
    let out = Command::new("timeout")
        .args(["2", "xclip", "-selection", selection, "-out"])
        .output()
        .unwrap();
    assert!(out.status.success());
    String::from_utf8(out.stdout).unwrap()
}

#[test]
#[ignore = "uses xclip and xdotool in an isolated xvfb-run display"]
fn x11_round_trip() {
    let _lock = isolated();
    let (tx, rx) = mpsc::channel();
    let mut desktop = Desktop::start(Arc::new(move |ev| {
        let _ = tx.send(ev);
    }))
    .unwrap();
    let board = desktop.clipboard();
    let changed = || {
        let until = Instant::now() + Duration::from_secs(2);
        while !matches!(
            rx.recv_timeout(until.saturating_duration_since(Instant::now()))
                .unwrap(),
            NativeEvent::Changed
        ) {}
    };
    assert_eq!(desktop.current_generation(), Some(1));
    let _old = Peer::new("clipboard", "before consent");
    changed();
    let mut monitor = Monitor::default();
    let lease = Epoch::default().lease();
    let policy = Policy::default();
    let Observation::Baseline(baseline) = monitor.observe(&*board, &policy, &lease).unwrap() else {
        panic!()
    };
    let _primary = Peer::new("primary", "private primary");
    assert!(rx.recv_timeout(Duration::from_millis(100)).is_err());
    assert_eq!(board.metadata().unwrap().generation, baseline);
    assert_eq!(desktop.current_generation(), Some(baseline));
    let _new = Peer::new("clipboard", "这一次 · 新文本");
    changed();
    let meta = board.metadata().unwrap();
    assert_ne!(meta.generation, baseline);
    assert_eq!(desktop.current_generation(), Some(meta.generation));
    let deny: Permit = Arc::new(|| false);
    let allow: Permit = Arc::new(|| true);
    assert!(matches!(board.read(&meta, &deny), Err(Fault::Expired)));
    let Observation::Captured(_, snap) = monitor.observe(&*board, &policy, &lease).unwrap() else {
        panic!()
    };
    assert_eq!(snap.data.text, "这一次 · 新文本");
    assert!(matches!(
        monitor.observe(&*board, &policy, &lease),
        Ok(Observation::Unchanged)
    ));
    let copy = Payload::plain("explicit copy · 已复制");
    assert_eq!(
        board.write(baseline, &copy, WriteMode::User, &allow),
        Written::Rejected(Fault::Changed)
    );
    assert_eq!(
        board.write(meta.generation, &copy, WriteMode::ReplaceOld, &allow),
        Written::Rejected(Fault::Unsupported)
    );
    assert_eq!(
        board.write(meta.generation, &copy, WriteMode::User, &deny),
        Written::Rejected(Fault::Expired)
    );
    assert_eq!(pasted("clipboard"), "这一次 · 新文本");
    let Written::Complete(own) = board.write(meta.generation, &copy, WriteMode::User, &allow)
    else {
        panic!()
    };
    changed();
    assert_eq!(desktop.current_generation(), Some(own));
    assert!(
        matches!(monitor.observe(&*board,&policy,&lease),Ok(Observation::Skipped(g,_)) if g==own)
    );
    assert!(matches!(board.read(&meta, &allow), Err(Fault::Changed)));
    assert_eq!(pasted("clipboard"), copy.text);
    assert_eq!(pasted("primary"), "private primary");
    assert!(!desktop.send_available() && !board.can_replace() && !desktop.tray_available());
    assert_eq!(
        desktop.bind(Binding::Direct, Some(Key::V)),
        Err(Fault::Unsupported)
    );
    desktop.bind(Binding::Panel, Some(Key::V)).unwrap();
    let mut other = Desktop::start(Arc::new(|_| {})).unwrap();
    other.bind(Binding::Panel, Some(Key::B)).unwrap();
    assert_eq!(
        desktop.bind(Binding::Panel, Some(Key::B)),
        Err(Fault::Conflict)
    );
    let panel = |keys| {
        assert!(
            Command::new("xdotool")
                .args(["key", keys])
                .status()
                .unwrap()
                .success()
        );
        assert!(matches!(
            rx.recv_timeout(Duration::from_secs(2)),
            Ok(NativeEvent::Panel(_))
        ));
    };
    panel("ctrl+alt+v");
    assert!(
        Command::new("xset")
            .args(["r", "rate", "125", "30"])
            .status()
            .unwrap()
            .success()
    );
    let press = |action: &str| {
        assert!(
            Command::new("xdotool")
                .args([action, "ctrl+alt+v"])
                .status()
                .unwrap()
                .success()
        )
    };
    press("keydown");
    assert!(matches!(
        rx.recv_timeout(Duration::from_secs(2)),
        Ok(NativeEvent::Panel(_))
    ));
    assert!(
        rx.recv_timeout(Duration::from_millis(420)).is_err(),
        "held hotkey toggled the panel twice"
    );
    press("keyup");
    panel("ctrl+alt+v");
    drop(other);
    desktop.bind(Binding::Panel, Some(Key::B)).unwrap();
    panel("ctrl+alt+b");
    desktop.bind(Binding::Panel, None).unwrap();
    drop(desktop);
    assert!(board.metadata().is_err());
}

// A controlled peer lets us inspect which formats were requested, refuse replies,
// and renew ownership without changing the owner's window ID.
#[test]
#[ignore = "needs an isolated xvfb-run display"]
fn x11_guards() {
    let _lock = isolated();
    let (x, screen) = x11rb::connect(None).unwrap();
    let window = hidden_window(&x, screen).unwrap();
    let a = Atoms::new(&x).unwrap().reply().unwrap();
    let renew = || {
        x.set_selection_owner(window, a.CLIPBOARD, CURRENT_TIME)
            .unwrap()
            .check()
            .unwrap()
    };
    renew();
    let mut desktop = Desktop::start(Arc::new(|_| {})).unwrap();
    let board = desktop.clipboard();
    let request = |target| {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            assert!(
                Instant::now() < deadline,
                "did not receive conversion request"
            );
            if let Some(Event::SelectionRequest(e)) = x.poll_for_event().unwrap() {
                assert_eq!(e.selection, a.CLIPBOARD);
                assert_eq!(e.target, target);
                break e;
            }
            thread::sleep(Duration::from_millis(2));
        }
    };
    let inspect = || {
        let board = board.clone();
        thread::spawn(move || board.metadata())
    };
    let reply = |types: &[Atom]| {
        let worker = inspect();
        let e = request(a.TARGETS);
        x.change_property32(
            PropMode::REPLACE,
            e.requestor,
            e.property,
            AtomEnum::ATOM,
            types,
        )
        .unwrap();
        let event = SelectionNotifyEvent {
            response_type: SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: e.time,
            requestor: e.requestor,
            selection: e.selection,
            target: e.target,
            property: e.property,
        };
        x.send_event(false, e.requestor, EventMask::NO_EVENT, event)
            .unwrap();
        x.flush().unwrap();
        worker.join().unwrap().unwrap()
    };
    assert!(x.poll_for_event().unwrap().is_none());
    assert_eq!(desktop.current_generation(), Some(1));
    assert!(x.poll_for_event().unwrap().is_none());
    let sensitive = reply(&[a.TARGETS, a.UTF8_STRING, a.PASSWORD]);
    assert!(sensitive.sensitive && sensitive.text);
    let allow: Permit = Arc::new(|| true);
    assert!(matches!(
        board.read(&sensitive, &allow),
        Err(Fault::Sensitive)
    ));
    assert_eq!(board.metadata().unwrap(), sensitive);
    assert!(x.poll_for_event().unwrap().is_none());
    renew();
    let current = reply(&[a.TARGETS, a.UTF8_STRING]);
    assert_ne!(current.generation, sensitive.generation);
    assert_eq!(desktop.current_generation(), Some(current.generation));
    let strict = Policy {
        strict: true,
        ..Policy::default()
    };
    assert!(matches!(
        crate::engine::read_allowed(&*board, &current, &strict, &allow),
        Err(Fault::Denied)
    ));
    assert!(x.poll_for_event().unwrap().is_none());

    // A stalled owner must neither block hotkeys nor retain a revoked permit.
    let epoch = Epoch::default();
    let permit = epoch
        .lease()
        .permit(Instant::now() + Duration::from_secs(2));
    let client = board.clone();
    let reader = thread::spawn(move || client.read(&current, &permit));
    request(a.UTF8_STRING);
    desktop.bind(Binding::Panel, Some(Key::K)).unwrap();
    epoch.revoke();
    assert!(matches!(reader.join().unwrap(), Err(Fault::Expired)));

    renew();
    let worker = inspect();
    request(a.TARGETS);
    assert_eq!(desktop.current_generation(), Some(sensitive.generation + 2));
    assert_eq!(worker.join().unwrap(), Err(Fault::Busy));
    assert_eq!(board.metadata(), Err(Fault::Busy));
    assert!(x.poll_for_event().unwrap().is_none());
}

#[test]
#[ignore = "needs an isolated xvfb-run display"]
fn generation_never_waits_for_the_event_loop_and_expires_when_it_stops() {
    let _lock = isolated();
    let mut desktop = Desktop::start(Arc::new(|_| {})).unwrap();
    let client = desktop.client.clone();
    let (entered, waiting) = mpsc::channel();
    let (release, blocked) = mpsc::channel();
    let event = thread::spawn(move || {
        client.call(move |s, _| {
            entered.send(s.stamp.generation).unwrap();
            let released = blocked.recv_timeout(Duration::from_secs(1)).is_ok();
            s.stop = true;
            released
        })
    });
    let generation = waiting.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(desktop.current_generation(), Some(generation));
    release.send(()).unwrap();
    assert_eq!(event.join().unwrap(), Ok(true));
    desktop.thread.take().unwrap().join().unwrap();
    assert_eq!(desktop.current_generation(), None);
}
