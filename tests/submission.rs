//! T02/T06/T07/T25. Real coordinator and worker queues, isolated synthetic I/O.
//! No native host, input events, timers used as ordering barriers, or system data.
use cliploom::{
    engine::{Intent, Receipt},
    model::{OP_LIMIT, ViewKey},
    platform::*,
    session::{Recording, Screen, Session},
};
use std::{
    cell::RefCell,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicU64, Ordering::SeqCst},
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

const WAIT: Duration = Duration::from_secs(5);
const WINDOW: u64 = 41;

#[derive(Clone, Copy, Default)]
enum WriteResult {
    #[default]
    Complete,
    Partial,
    Unknown,
    Superseded,
    OwnerLost,
}

#[derive(Default)]
struct Trace {
    generation: u64,
    text: String,
    html: Option<String>,
    own: bool,
    unexpected_html: bool,
    reads: usize,
    writes: Vec<(u64, WriteMode)>,
    restores: usize,
    feedback: usize,
    notices: Vec<Notice>,
    sends: Vec<u64>,
    reply: Option<Sent>,
    write_result: WriteResult,
    before_commit: Option<(Sender<()>, Receiver<()>)>,
    during_restore: Option<(Sink, NativeEvent)>,
}

#[derive(Clone, Default)]
struct Fake {
    trace: Arc<Mutex<Trace>>,
    // A different focused control in the same application gets a new token.
    focus: Arc<AtomicU64>,
    released: Arc<AtomicBool>,
    missing_generation: Arc<AtomicBool>,
    incomplete_formats: Arc<AtomicBool>,
    deny_send_once: Arc<AtomicBool>,
    held_digit: Arc<AtomicU64>,
    awaiting_return: Arc<AtomicBool>,
    missing_tray: Arc<AtomicBool>,
    notice_visible: Arc<AtomicBool>,
}

impl Fake {
    fn state(&self) -> MutexGuard<'_, Trace> {
        self.trace.lock().unwrap()
    }

    fn publish(&self, text: &str) -> u64 {
        self.publish_formats(text, None)
    }
    fn publish_formats(&self, text: &str, html: Option<&str>) -> u64 {
        let mut s = self.state();
        s.generation += 1;
        s.text = text.into();
        s.html = html.map(str::to_owned);
        s.own = false;
        s.generation
    }

    fn invocation(&self) -> Invocation {
        Invocation {
            target: Some(Target {
                token: WINDOW,
                app: "Editor".into(),
            }),
            generation: Some(self.state().generation),
        }
    }
}

impl Clipboard for Fake {
    fn metadata(&self) -> Result<Meta, Fault> {
        let s = self.state();
        Ok(Meta {
            image: None,
            generation: s.generation,
            origin: Origin::Verified("Fixture".into()),
            sensitive: false,
            own: s.own,
            text: true,
            html: s.html.is_some() || s.own && s.unexpected_html,
            complete: !self.incomplete_formats.load(SeqCst),
        })
    }

    fn read(&self, meta: &Meta, permit: &Permit) -> Result<Payload, Fault> {
        let mut s = self.state();
        if !permit() {
            return Err(Fault::Expired);
        }
        if s.generation != meta.generation {
            return Err(Fault::Changed);
        }
        s.reads += 1;
        Ok(Payload {
            text: s.text.clone(),
            html: s.html.clone(),
            image: None,
        })
    }

    fn can_replace(&self) -> bool {
        true
    }

    fn write(&self, expected: u64, data: &Payload, mode: WriteMode, permit: &Permit) -> Written {
        // Split delivery to the platform from the first irreversible operation.
        let gate = self.state().before_commit.take();
        if let Some((entered, resume)) = gate {
            entered.send(()).unwrap();
            resume.recv_timeout(WAIT).unwrap();
        }
        let mut s = self.state();
        if !permit() {
            return Written::Rejected(Fault::Expired);
        }
        if s.generation != expected {
            return Written::Rejected(Fault::Changed);
        }
        s.writes.push((expected, mode));
        s.generation += 1;
        s.text.clone_from(&data.text);
        s.html.clone_from(&data.html);
        s.own = true;
        let written = s.generation;
        match s.write_result {
            WriteResult::Partial => return Written::Partial,
            WriteResult::Unknown => return Written::Unknown,
            WriteResult::OwnerLost => s.own = false,
            WriteResult::Superseded => {
                s.generation += 1;
                s.own = false;
                s.text = "newer".into();
            }
            WriteResult::Complete => (),
        }
        Written::Complete(written)
    }
}

// Host::start is a factory. Hand the test its own instance, even in parallel.
thread_local! {
    static STARTED: RefCell<Option<(Fake, Sink)>> = const { RefCell::new(None) };
}

impl Host for Fake {
    fn start(sink: Sink) -> Result<Self, Fault> {
        let host = Self::default();
        host.focus.store(WINDOW, SeqCst);
        host.released.store(true, SeqCst);
        host.publish("before consent");
        STARTED.replace(Some((host.clone(), sink)));
        Ok(host)
    }
    fn clipboard(&self) -> Arc<dyn Clipboard> {
        Arc::new(self.clone())
    }
    fn bind(&mut self, _: Binding, _: Option<Key>) -> Result<(), Fault> {
        Ok(())
    }
    fn tray_available(&self) -> bool {
        !self.missing_tray.load(SeqCst)
    }
    fn show_notice(&mut self, notice: Notice) {
        self.notice_visible.store(true, SeqCst);
        self.state().notices.push(notice);
        if notice.is_copy() {
            self.copy_feedback();
        }
    }
    fn dismiss_notice(&mut self) {
        self.notice_visible.store(false, SeqCst);
    }
    fn copy_feedback(&mut self) {
        self.state().feedback += 1;
    }
    fn current_generation(&self) -> Option<u64> {
        (!self.missing_generation.load(SeqCst)).then(|| self.state().generation)
    }
    fn send_available(&self) -> bool {
        !self.deny_send_once.swap(false, SeqCst)
    }
    fn can_check_digits(&self) -> bool {
        true
    }
    fn digit_release(&self, key: Key) -> Option<Permit> {
        let digit = key.primary().to_digit(10)? as u64;
        let held = self.held_digit.clone();
        Some(Arc::new(move || held.load(SeqCst) != digit))
    }
    fn released(&self) -> bool {
        self.released.load(SeqCst)
    }
    fn restore(&mut self, t: &Target) -> Result<(), Fault> {
        let mut state = self.state();
        state.restores += 1;
        if let Some((sink, event)) = state.during_restore.take() {
            sink(event);
        }
        if self.awaiting_return.load(SeqCst) {
            return Ok(());
        }
        self.focused(t).then_some(()).ok_or(Fault::NoTarget)
    }
    fn focused(&self, t: &Target) -> bool {
        !self.awaiting_return.load(SeqCst) && self.focus.load(SeqCst) == t.token
    }
    fn focus_permit(&self, target: &Target) -> Permit {
        let (focus, token) = (self.focus.clone(), target.token);
        // A worker may run immediately at key-down. An already invalid grant
        // must never become valid just because the trigger is later released.
        let (ready, released) = (self.released(), self.released.clone());
        Arc::new(move || ready && released.load(SeqCst) && focus.load(SeqCst) == token)
    }
    fn send(&mut self, t: &Target, generation: u64, permit: &Permit) -> Sent {
        let mut s = self.state();
        s.sends.push(generation);
        if !(permit() && self.released() && self.focused(t) && s.generation == generation) {
            return Sent::None;
        }
        s.reply.unwrap_or(Sent::Dispatched)
    }
}

struct Rig {
    app: Session<Fake>,
    host: Fake,
    notify: Sink,
}

impl Rig {
    fn open(text: &str) -> Self {
        let main = thread::current();
        let app = Session::start(cpui::Waker::new(move || main.unpark()), None).unwrap();
        let (host, notify) = STARTED.take().unwrap();
        let mut r = Self { app, host, notify };
        r.app.set_recording(Recording::On);
        r.wait(|app| app.primed() && app.anchor_ready());
        r.app.set_send(true);
        r.wait(Session::primed);
        r.app.set_binding(Binding::Direct, Some(Key::B)).unwrap();
        assert_eq!(r.host.state().reads, 0);
        r.host.publish(text);
        (r.notify)(NativeEvent::Changed);
        r.wait(|app| app.count() == 1);
        r.app.dismiss();
        r.app.open(r.host.invocation());
        r
    }

    fn wait(&mut self, ready: impl Fn(&Session<Fake>) -> bool) {
        let deadline = Instant::now() + WAIT;
        loop {
            self.app.pump();
            if ready(&self.app) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "timed out on {:?}",
                self.app.screen
            );
            thread::park_timeout(Duration::from_millis(20));
        }
    }
    fn key(&self) -> ViewKey {
        self.app.selected.ready().unwrap()
    }
    fn submit(&mut self, intent: Intent) {
        self.app.submit(intent, self.key()).unwrap();
    }
    fn settled(&mut self) {
        self.wait(|app| !app.busy());
    }
    fn conflict(&mut self) {
        self.wait(|app| app.screen == Screen::Conflict && app.can_replace());
        self.app.arm_replace();
        assert_eq!(self.app.screen, Screen::ConfirmReplace);
    }
    fn no_commit(&self) {
        let s = self.host.state();
        assert!(s.writes.is_empty() && s.sends.is_empty());
        assert_eq!(self.app.send_attempt_count, 0);
        assert_eq!(self.app.sent_count, 0);
    }
}

#[path = "submission/digits.rs"]
mod digits;
#[path = "submission/manual_steps.rs"]
mod manual_steps;
#[cfg(any(windows, target_os = "macos"))]
#[path = "submission/outputs.rs"]
mod outputs;
#[test]
fn duplicate_confirmations_and_shortcuts_spend_one_preview_once() {
    let mut r = Rig::open("first");
    let key = r.key();
    r.submit(Intent::Paste);
    assert_eq!(r.app.submit(Intent::Paste, key), Err(Fault::Busy));
    r.app.native_event(NativeEvent::Direct(r.host.invocation()));
    r.app.native_event(NativeEvent::Panel(r.host.invocation()));
    r.settled();
    assert!(!r.app.visible);
    assert_eq!(r.app.last_receipt, Some(Receipt::Dispatched));
    assert_eq!(r.app.send_attempt_count, 1);
    assert_eq!(r.app.sent_count, 1);
    let operation = r.app.last_paste_operation().expect("one afterPaste");
    r.app.show_pending_notice();
    r.app.show_pending_notice();
    assert_eq!(r.host.state().notices, [Notice::Dispatched]);
    r.app.open(r.host.invocation());
    assert_eq!(r.app.submit(Intent::Copy, key), Err(Fault::Expired));
    assert_eq!(r.app.last_paste_operation(), Some(operation));
    let s = r.host.state();
    assert_eq!(s.reads, 1);
    assert_eq!(s.restores, 1);
    assert_eq!(s.writes, [(2, WriteMode::User)]);
    assert_eq!(s.sends, [3]);
}

#[test]
fn held_panel_confirmation_keeps_focus_until_release_and_spends_once() {
    let mut r = Rig::open("first");
    let key = r.key();
    r.host.released.store(false, SeqCst);
    r.submit(Intent::Paste);
    // Simulate repeated activation of the same focused keyboard button.
    for _ in 0..32 {
        r.app.pump();
        assert!(r.app.visible && r.app.busy());
        assert_eq!(r.app.submit(Intent::Paste, key), Err(Fault::Busy));
        assert_eq!(r.host.state().restores, 0);
        r.no_commit();
    }
    r.host.released.store(true, SeqCst);
    r.settled();
    assert!(!r.app.visible);
    assert_eq!(r.app.last_receipt, Some(Receipt::Dispatched));
    assert!(r.app.submit(Intent::Paste, key).is_err());
    r.app.open(r.host.invocation());
    assert_eq!(r.app.submit(Intent::Paste, key), Err(Fault::Expired));
    let s = r.host.state();
    assert_eq!(s.restores, 1);
    assert_eq!(s.writes, [(2, WriteMode::User)]);
    assert_eq!(s.sends, [3]);
}

#[test]
fn closing_while_confirmation_is_held_cancels_the_pending_return() {
    let mut r = Rig::open("first");
    r.host.released.store(false, SeqCst);
    r.submit(Intent::Paste);
    r.app.native_event(NativeEvent::Hide);
    assert!(!r.app.visible);
    r.host.released.store(true, SeqCst);
    r.settled();
    assert_eq!(r.host.state().restores, 0);
    r.no_commit();
}

#[test]
fn panel_toggle_before_release_cancels_even_behind_pending_wakeups() {
    for queued in [0, 4] {
        let mut r = Rig::open("first");
        r.host.released.store(false, SeqCst);
        r.submit(Intent::Paste);
        for _ in 0..queued {
            (r.notify)(NativeEvent::AccessChanged);
        }
        (r.notify)(NativeEvent::Panel(Invocation::default()));
        r.host.released.store(true, SeqCst);
        r.wait(|app| !app.visible && !app.busy());
        assert_eq!(r.host.state().restores, 0);
        assert_eq!(r.app.stats().1, 0);
        assert!(r.app.primed());
        r.no_commit();
    }
}

#[test]
fn a_queued_panel_toggle_preempts_confirmation_in_the_current_frame() {
    let mut r = Rig::open("first");
    (r.notify)(NativeEvent::Show);
    (r.notify)(NativeEvent::Panel(Invocation::default()));
    assert_eq!(r.app.submit(Intent::Paste, r.key()), Err(Fault::Expired));
    r.wait(|app| !app.visible);
    assert_eq!(r.host.state().restores, 0);
    assert_eq!(r.app.stats().1, 0);
    r.no_commit();
}

#[test]
fn a_close_received_inside_restore_cannot_proceed_to_write() {
    for event in [NativeEvent::Hide, NativeEvent::Panel(Invocation::default())] {
        let mut r = Rig::open("first");
        r.host.state().during_restore = Some((r.notify.clone(), event));
        r.submit(Intent::Paste);
        r.settled();
        assert!(!r.app.visible);
        assert_eq!(r.host.state().restores, 1);
        assert_eq!(r.app.stats().1, 0);
        r.no_commit();
    }
}

#[test]
fn escape_while_held_retires_the_ticket_and_leaves_recording_active() {
    let mut r = Rig::open("first");
    let key = r.key();
    r.host.released.store(false, SeqCst);
    r.submit(Intent::Paste);
    assert!(r.app.cancel_panel_wait());
    assert!(!r.app.cancel_panel_wait());
    assert!(r.app.visible && !r.app.busy());
    assert!(r.app.selected.ready().is_none() && !r.app.target_available());
    r.host.released.store(true, SeqCst);
    assert_eq!(r.app.submit(Intent::Paste, key), Err(Fault::Expired));
    r.host.publish("next");
    (r.notify)(NativeEvent::Changed);
    r.wait(|app| app.count() == 2);
    assert_eq!(r.host.state().restores, 0);
    r.no_commit();
}

#[test]
fn queued_escape_blocks_focus_return_even_after_the_confirm_key_is_up() {
    let mut r = Rig::open("first");
    let key = r.key();
    r.host.released.store(false, SeqCst);
    r.submit(Intent::Paste);
    r.host.released.store(true, SeqCst);
    // A worker can wake the shell several times before the next UI pass.
    for _ in 0..3 {
        r.app.pump_with_escape(true);
        assert!(r.app.visible && r.app.busy());
        assert_eq!(r.host.state().restores, 0);
        r.no_commit();
    }
    assert!(r.app.cancel_panel_wait());
    r.app.pump_with_escape(false);
    assert!(r.app.visible && !r.app.busy());
    assert!(!r.app.target_available());
    assert_eq!(r.app.submit(Intent::Paste, key), Err(Fault::Expired));
    assert_eq!(r.host.state().restores, 0);
    assert_eq!(r.app.stats().1, 0);
    r.no_commit();
}

#[test]
fn queued_escape_does_not_extend_the_panel_ticket_deadline() {
    let mut r = Rig::open("first");
    r.host.released.store(false, SeqCst);
    r.submit(Intent::Paste);
    r.host.released.store(true, SeqCst);
    // Use the real public deadline. Never pump with a cleared Escape flag
    // or cancel from the test, even when the next UI frame never arrives.
    let stop = Instant::now() + OP_LIMIT + Duration::from_secs(1);
    loop {
        r.app.pump_with_escape(true);
        if !r.app.busy() {
            break;
        }
        assert!(Instant::now() < stop, "pending Escape prevented expiry");
        thread::park_timeout(Duration::from_millis(20));
    }
    assert_eq!(
        r.app.message,
        Some(Receipt::Rejected(Fault::Expired).summary())
    );
    assert!(r.app.visible && !r.app.target_available());
    assert!(!r.app.cancel_panel_wait());
    assert_eq!(r.host.state().restores, 0);
    assert_eq!(r.app.stats().1, 0);
    r.no_commit();
}

#[test]
fn pending_escape_does_not_block_lock_and_history_revocation() {
    let mut r = Rig::open("first");
    r.host.released.store(false, SeqCst);
    r.submit(Intent::Paste);
    r.host.released.store(true, SeqCst);
    (r.notify)(NativeEvent::Lock);
    r.app.pump_with_escape(true);
    assert!(!r.app.busy() && !r.app.visible);
    assert_eq!(r.app.count(), 0);
    assert_eq!(r.host.state().restores, 0);
    assert_eq!(r.app.stats().1, 0);
    r.no_commit();
}

#[test]
fn a_retired_target_cannot_recover_after_panel_confirmation() {
    let mut r = Rig::open("first");
    let key = r.key();
    r.host.released.store(false, SeqCst);
    r.submit(Intent::Paste);
    r.host.focus.store(WINDOW + 1, SeqCst);
    r.app.pump();
    assert_eq!(r.host.state().restores, 0);
    r.host.released.store(true, SeqCst);
    r.settled();
    assert!(r.host.state().restores <= 1);
    r.host.focus.store(WINDOW, SeqCst);
    r.app.pump();
    assert!(r.app.submit(Intent::Paste, key).is_err());
    r.no_commit();
}

#[test]
fn completed_copy_button_cannot_be_reused_by_a_late_second_click() {
    let mut r = Rig::open("first");
    let key = r.key();
    r.submit(Intent::Copy);
    r.settled();
    assert!(r.app.visible && r.app.selected.ready().is_none());
    r.app.settle_copy_dismissal(false);
    assert!(!r.app.visible && r.app.take_copy_feedback());
    assert_eq!(r.host.state().feedback, 0);
    r.app.show_pending_notice();
    assert!(!r.app.take_copy_feedback());
    assert_eq!(r.app.submit(Intent::Copy, key), Err(Fault::Busy));
    r.app.open(r.host.invocation());
    assert!(r.app.visible && r.app.last_receipt.is_none());
    for _ in 0..2 {
        assert_eq!(r.app.submit(Intent::Copy, key), Err(Fault::Expired));
        r.app.pump();
    }
    let s = r.host.state();
    assert_eq!(s.restores, 0);
    assert_eq!(s.feedback, 1);
    assert_eq!(s.notices, [Notice::Copied]);
    assert_eq!(s.writes, [(2, WriteMode::User)]);
    assert!(s.sends.is_empty());
}

#[test]
fn ordinary_copy_from_preview_hides_only_after_confirm_is_released() {
    let mut r = Rig::open("first");
    r.app.set_send(false);
    r.wait(Session::primed);
    r.app.open(Invocation::default());
    r.app.screen = Screen::Preview;
    r.submit(Intent::Copy);
    r.app.settle_copy_dismissal(false);
    assert!(r.app.visible && !r.app.take_copy_feedback());
    r.settled();
    r.app.settle_copy_dismissal(true);
    assert!(r.app.visible && !r.app.take_copy_feedback());
    assert_eq!(r.app.message, Some(Receipt::Copied.summary()));
    r.app.settle_copy_dismissal(false);
    assert!(!r.app.visible && r.app.take_copy_feedback());
    assert_eq!(r.app.verified_writes(), 1);
    assert_eq!(r.app.send_attempt_count, 0);
    let s = r.host.state();
    assert!(s.sends.is_empty() && s.restores == 0);
}

#[test]
fn cancelling_before_or_after_the_copy_receipt_keeps_the_write_and_panel() {
    for action in ["before", "after", "reopen", "toggle"] {
        let mut r = Rig::open("first");
        r.submit(Intent::Copy);
        match action {
            "before" => r.app.cancel_copy_dismissal(),
            "reopen" => r.app.native_event(NativeEvent::Show),
            "toggle" => r
                .app
                .native_event(NativeEvent::Panel(Invocation::default())),
            _ => (),
        }
        r.settled();
        r.app.settle_copy_dismissal(true);
        if action == "after" {
            r.app.cancel_copy_dismissal();
        }
        r.app.settle_copy_dismissal(false);
        assert!(r.app.visible && !r.app.take_copy_feedback());
        assert_eq!(r.app.message, Some(Receipt::Copied.summary()));
        assert_eq!(r.host.state().writes.len(), 1);
    }
}

#[test]
fn newer_clipboard_selection_or_permission_change_cancels_delayed_hide() {
    for change in 0..3 {
        let mut r = Rig::open("first");
        let row = r.key().entry;
        r.submit(Intent::Copy);
        r.settled();
        r.app.settle_copy_dismissal(true);
        match change {
            0 => {
                r.host.publish("newer");
            }
            1 => r.app.select(row),
            _ => r.app.epoch().revoke(),
        }
        r.app.settle_copy_dismissal(false);
        assert!(r.app.visible && !r.app.take_copy_feedback());
        if change == 0 {
            assert_eq!(r.app.message, Some(Receipt::Replaced.summary()));
        } else if change == 1 {
            assert_eq!(r.key().entry, row);
        }
    }
}

#[test]
fn copy_without_a_way_back_stays_visible_with_success_message() {
    let mut r = Rig::open("first");
    r.app.set_binding(Binding::Panel, None).unwrap();
    r.host.missing_tray.store(true, SeqCst);
    assert!(!r.app.can_hide());
    r.submit(Intent::Copy);
    r.settled();
    r.app.settle_copy_dismissal(false);
    assert!(r.app.visible && !r.app.take_copy_feedback());
    assert_eq!(r.app.message, Some(Receipt::Copied.summary()));
}

#[test]
fn a_verified_but_retired_write_never_closes_a_reopened_panel() {
    let mut r = Rig::open("first");
    r.submit(Intent::Copy);
    // Let the worker finish, but leave the receipt in the event queue.
    let deadline = Instant::now() + WAIT;
    while r.app.verified_writes() == 0 {
        assert!(Instant::now() < deadline);
        thread::park_timeout(Duration::from_millis(20));
    }
    r.app.epoch().revoke();
    assert!(r.app.stalled());
    r.app.dismiss();
    r.app.open(Invocation::default());
    r.settled();
    r.app.settle_copy_dismissal(false);
    assert!(r.app.visible && !r.app.anchor_ready() && !r.app.take_copy_feedback());
    assert_ne!(r.app.message, Some(Receipt::Copied.summary()));
    assert_eq!(r.host.state().writes.len(), 1);
}

#[test]
fn copy_feedback_is_retired_on_reopen_or_lock_before_presentation() {
    for event in [NativeEvent::Show, NativeEvent::Lock] {
        let mut r = Rig::open("first");
        r.submit(Intent::Copy);
        r.settled();
        r.app.settle_copy_dismissal(false);
        assert!(!r.app.visible);
        r.app.native_event(event);
        assert!(!r.app.take_copy_feedback());
    }
}

#[test]
fn copy_feedback_rechecks_the_generation_and_pending_reopen_after_hide() {
    for change in ["newer", "unknown", "reopen", "hide-notification"] {
        let mut r = Rig::open("first");
        r.submit(Intent::Copy);
        r.settled();
        r.app.settle_copy_dismissal(false);
        assert!(!r.app.visible);
        match change {
            "newer" => {
                r.host.publish("second");
            }
            "unknown" => r.host.missing_generation.store(true, SeqCst),
            "reopen" => (r.notify)(NativeEvent::Show),
            _ => (r.notify)(NativeEvent::Hide),
        }
        assert_eq!(r.app.take_copy_feedback(), change == "hide-notification");
        r.host.missing_generation.store(false, SeqCst);
        r.app.pump();
        assert_eq!(r.app.visible, change == "reopen");
        assert!(!r.app.take_copy_feedback());
        let state = r.host.state();
        assert_eq!(state.writes.len(), 1);
        assert!(state.sends.is_empty() && state.restores == 0);
    }
}

#[test]
fn unverified_copies_keep_their_feedback_on_screen() {
    for (fault, expected) in [
        (WriteResult::Partial, Receipt::Partial),
        (WriteResult::Unknown, Receipt::Unknown),
        (WriteResult::OwnerLost, Receipt::Unknown),
        (WriteResult::Superseded, Receipt::Replaced),
    ] {
        let mut r = Rig::open("first");
        r.host.state().write_result = fault;
        r.submit(Intent::Copy);
        r.settled();
        r.app.settle_copy_dismissal(false);
        assert!(r.app.visible && !r.app.take_copy_feedback());
        assert_eq!(r.app.message, Some(expected.summary()));
    }
}

#[test]
fn revoking_before_key_release_cannot_downgrade_paste_to_copy() {
    let mut r = Rig::open("first");
    r.host.released.store(false, SeqCst);
    r.submit(Intent::Paste);
    assert!(r.app.busy());
    assert_eq!(r.host.state().restores, 0);
    r.app.set_send(false);
    r.host.released.store(true, SeqCst);
    r.settled();
    assert_eq!(r.app.stats().1, 0);
    assert_eq!(r.host.state().restores, 0);
    r.no_commit();
}

#[test]
fn pending_platform_work_rechecks_revocation_and_focus_before_commit() {
    for revoke in [true, false] {
        let mut r = Rig::open("first");
        let (enter, entered) = mpsc::channel();
        let (resume, resumed) = mpsc::channel();
        r.host.state().before_commit = Some((enter, resumed));
        r.submit(Intent::Paste);
        entered.recv_timeout(WAIT).unwrap();
        if revoke {
            r.app.set_send(false);
        } else {
            r.host.focus.store(WINDOW + 1, SeqCst);
        }
        resume.send(()).unwrap();
        r.settled();
        assert_eq!(r.app.stats().1, 1);
        assert_eq!(r.app.last_receipt, Some(Receipt::Rejected(Fault::Expired)));
        r.no_commit();
    }
}

#[test]
fn t07_verified_paste_rechecks_the_board_before_dispatch() {
    for replaced in [false, true] {
        let mut r = Rig::open("A");
        let first = r.key().entry;
        let before = r.host.publish("B");
        (r.notify)(NativeEvent::Changed);
        r.wait(|s| s.count() == 2);
        r.app.open(r.host.invocation());
        r.app.select(first);
        let view = r.key();
        let deadline = Instant::now() + OP_LIMIT;
        r.submit(Intent::Paste);
        // No pump until the real writer has verified both the generation and
        // ownership. An actual write alone is too early for this interleaving.
        while r.app.verified_writes() == 0 {
            assert!(Instant::now() < deadline);
            thread::park_timeout(Duration::from_millis(20));
        }
        assert!(r.app.busy() && !r.app.visible && !r.app.stalled());
        let written = {
            let b = r.host.state();
            assert!(b.own && b.text == "A" && b.sends.is_empty());
            assert_eq!(b.writes, [(before, WriteMode::User)]);
            b.generation
        };
        // Withhold the change notification too: the coordinator must use
        // the live board at settlement, not its previous observation.
        let current = if replaced {
            r.host.publish_formats("C", Some("<b>C</b>"))
        } else {
            written
        };
        r.settled();
        assert!(Instant::now() < deadline);
        let expected = if replaced {
            Receipt::Replaced
        } else {
            Receipt::Dispatched
        };
        assert_eq!(r.app.last_receipt, Some(expected));
        r.app.show_pending_notice();
        r.app.show_pending_notice();
        if replaced {
            (r.notify)(NativeEvent::Changed);
            r.wait(|s| s.count() == 3);
        }
        r.app.open(r.host.invocation());
        assert_eq!(r.app.submit(Intent::Paste, view), Err(Fault::Expired));
        r.app.pump();
        assert!(!r.app.busy());
        assert_eq!((r.app.verified_writes(), r.app.stats().1), (1, 1));
        assert_eq!(r.app.send_attempt_count, u64::from(!replaced));
        assert_eq!(r.app.sent_count, u64::from(!replaced));
        assert_eq!(r.app.send_unknown_count, 0);
        assert_eq!(r.app.last_paste_operation().is_some(), !replaced);
        let b = r.host.state();
        assert_eq!(b.restores, 1);
        assert_eq!(b.notices, [expected]);
        assert_eq!(b.writes, [(before, WriteMode::User)]);
        assert_eq!(b.generation, current);
        if replaced {
            assert!(b.sends.is_empty());
            assert!(!b.own && b.text == "C" && b.html.as_deref() == Some("<b>C</b>"));
        } else {
            assert_eq!(b.sends, [written]);
            assert!(b.own && b.text == "A" && b.html.is_none());
        }
    }
    println!(
        "\nT07_VERIFIED controls=1 replaced=1 writes=2 verified=2 dispatch_calls=1 replacement_calls=0 retries=0"
    );
}

#[test]
fn losing_focus_after_a_write_never_retries_restore_or_dispatch() {
    let mut r = Rig::open("first");
    r.submit(Intent::Paste);
    // Hold the UI queue until the worker has performed the write.
    let deadline = Instant::now() + WAIT;
    while r.host.state().writes.is_empty() {
        assert!(Instant::now() < deadline);
        thread::park_timeout(Duration::from_millis(20));
    }
    r.host.focus.store(WINDOW + 1, SeqCst);
    r.settled();
    assert_eq!(r.app.last_receipt, Some(Receipt::CopiedNotSent));
    r.app.show_pending_notice();
    let s = r.host.state();
    assert_eq!(s.notices, [Notice::CopiedNotSent]);
    assert_eq!(s.restores, 1);
    assert_eq!(s.writes.len(), 1);
    assert!(s.sends.is_empty());
    assert_eq!(r.app.send_attempt_count, 0);
    assert_eq!(r.app.sent_count, 0);
}

#[test]
fn incomplete_or_unverifiable_writes_are_terminal() {
    for (fault, expected) in [
        (WriteResult::Partial, Receipt::Partial),
        (WriteResult::Unknown, Receipt::Unknown),
        (WriteResult::OwnerLost, Receipt::Unknown),
        (WriteResult::Superseded, Receipt::Replaced),
    ] {
        let mut r = Rig::open("first");
        r.host.state().write_result = fault;
        r.submit(Intent::Paste);
        r.settled();
        assert_eq!(r.app.last_receipt, Some(expected));
        assert_eq!(r.app.send_attempt_count, 0);
        assert_eq!(r.app.sent_count, 0);
        assert_eq!(r.app.send_unknown_count, 0);
        assert_eq!((r.app.stats().1, r.app.verified_writes()), (1, 0));
        let s = r.host.state();
        assert_eq!(s.writes.len(), 1);
        assert!(s.sends.is_empty());
    }
}

#[test]
fn zero_or_ambiguous_sends_do_not_emit_after_paste() {
    // All three reach Host::send once. Only the latter two enter the OS.
    for (reply, expected, attempts) in [
        (Sent::None, Receipt::CopiedNotSent, 0),
        (Sent::Zero, Receipt::CopiedNotSent, 1),
        (Sent::Unknown, Receipt::SendUnknown, 1),
    ] {
        let mut r = Rig::open("first");
        r.host.state().reply = Some(reply);
        r.submit(Intent::Paste);
        r.settled();
        assert_eq!(r.app.last_receipt, Some(expected));
        assert_eq!(r.app.send_attempt_count, attempts);
        assert!(r.app.last_paste_operation().is_none());
        assert_eq!(r.app.sent_count, 0);
        assert_eq!(r.app.send_unknown_count, u64::from(reply == Sent::Unknown));
        assert_eq!((r.app.stats().1, r.app.verified_writes()), (1, 1));
        let s = r.host.state();
        assert_eq!(s.writes.len(), 1);
        assert_eq!(s.sends, [3]);
    }
}

#[test]
fn replacement_consent_for_b_never_overwrites_c() {
    let mut r = Rig::open("A");
    r.host.publish("B");
    r.submit(Intent::Copy);
    r.conflict();
    let old = r.key();
    let c = r.host.publish("C");
    r.submit(Intent::Replace);
    r.conflict();
    r.no_commit();
    assert_eq!(r.host.state().text, "C");
    assert_eq!(r.app.submit(Intent::Replace, old), Err(Fault::Expired));
    r.submit(Intent::Replace);
    r.settled();
    r.app.settle_copy_dismissal(false);
    assert!(r.app.visible && !r.app.take_copy_feedback());
    let s = r.host.state();
    assert_eq!(s.writes, [(c, WriteMode::ReplaceOld)]);
    assert_eq!(s.text, "A");
    assert!(s.sends.is_empty());
}

#[test]
#[ignore = "20-second wall-clock check, synthetic clipboard only"]
fn replacement_expires_while_waiting_to_write() {
    let mut r = Rig::open("A");
    r.host.publish("B");
    r.app.show_conflict();
    let latest_expiry = Instant::now() + Duration::from_secs(20);
    r.conflict();
    let (enter, entered) = mpsc::channel();
    let (resume, resumed) = mpsc::channel();
    r.host.state().before_commit = Some((enter, resumed));
    // Confirm near the end of the 20-second window. The ordinary 3-second
    // operation budget would outlive it if the original deadline were lost.
    thread::sleep(
        (latest_expiry - Duration::from_secs(1)).saturating_duration_since(Instant::now()),
    );
    let confirmed = Instant::now();
    r.submit(Intent::Replace);
    entered.recv_timeout(WAIT).unwrap();
    thread::sleep(latest_expiry.saturating_duration_since(Instant::now()));
    resume.send(()).unwrap();
    r.settled();
    assert!(
        confirmed.elapsed() < OP_LIMIT,
        "test missed the intended interval"
    );
    assert_eq!(r.host.state().text, "B");
    assert_eq!(r.app.stats().1, 1);
    r.no_commit();
}

#[test]
fn abandoning_a_confirmation_retires_its_button_identity() {
    let mut r = Rig::open("A");
    r.host.publish("B");
    r.submit(Intent::Copy);
    r.conflict();
    let old = r.key();
    r.app.cards();
    assert!(!r.app.can_replace());
    r.app.arm_replace();
    assert_eq!(r.app.screen, Screen::Cards);
    r.host.publish("C");
    r.app.show_conflict();
    r.conflict();
    assert_eq!(r.app.submit(Intent::Replace, old), Err(Fault::Expired));
    r.no_commit();
}

#[test]
fn abandoning_conflict_never_reanchors_the_original_panel() {
    let mut r = Rig::open("A");
    let row = r.key().entry;
    r.host.publish("B");
    r.app.show_conflict();
    r.app.select(row);
    r.app.cards();
    (r.notify)(NativeEvent::Changed);
    r.wait(|app| app.count() == 2);
    r.submit(Intent::Copy);
    r.settled();
    assert_eq!(r.app.screen, Screen::Conflict);
    assert_eq!(r.host.state().text, "B");
    r.no_commit();
}

#[test]
fn missing_conflict_generation_cannot_be_filled_by_a_later_copy() {
    let mut r = Rig::open("A");
    r.host.publish("B");
    r.host.missing_generation.store(true, SeqCst);
    r.submit(Intent::Copy);
    r.settled();
    assert_eq!(r.app.screen, Screen::Conflict);
    assert!(!r.app.can_replace());
    r.host.missing_generation.store(false, SeqCst);
    r.host.publish("C");
    (r.notify)(NativeEvent::Changed);
    r.wait(|app| app.count() >= 2);
    r.app.arm_replace();
    assert_eq!(r.app.screen, Screen::Conflict);
    assert_eq!(r.app.submit(Intent::Replace, r.key()), Err(Fault::Denied));
    assert_eq!(r.host.state().text, "C");
    r.no_commit();
}

#[test]
fn refresh_rebinds_the_generation_and_requires_a_fresh_selection() {
    let mut r = Rig::open("A");
    let old = r.key();
    let b = r.host.publish("B");
    (r.notify)(NativeEvent::Changed);
    r.wait(|app| app.count() == 2);
    assert_eq!(r.key(), old);
    r.app.refresh();
    r.wait(Session::anchor_ready);
    assert!(r.app.selected.ready().is_none());
    r.app.select(old.entry);
    assert_eq!(r.app.submit(Intent::Copy, old), Err(Fault::Expired));
    r.submit(Intent::Copy);
    r.settled();
    let s = r.host.state();
    assert_eq!(s.writes, [(b, WriteMode::User)]);
    assert_eq!(s.text, "A");
    assert!(s.sends.is_empty());
}

#[test]
fn direct_without_a_target_or_while_visible_never_reads_a_body() {
    let mut r = Rig::open("  A  ");
    let mut inv = r.host.invocation();
    r.app.native_event(NativeEvent::Direct(inv.clone()));
    assert!(!r.app.busy());
    r.app.dismiss();
    inv.target = None;
    r.app.native_event(NativeEvent::Direct(inv));
    r.settled();
    assert_eq!(r.app.last_receipt, Some(Receipt::Rejected(Fault::NoTarget)));
    assert_eq!(r.host.state().reads, 1);
    r.no_commit();
}

#[test]
fn direct_keydown_waits_for_release_before_issuing_a_worker_permit() {
    let mut r = Rig::open("  A  ");
    r.app.dismiss();
    r.host.released.store(false, SeqCst);
    r.app.native_event(NativeEvent::Direct(r.host.invocation()));
    assert!(r.app.busy());
    r.host.released.store(true, SeqCst);
    r.settled();
    assert_eq!(r.app.last_receipt, Some(Receipt::Dispatched));
    let s = r.host.state();
    assert_eq!(s.reads, 2);
    assert_eq!(s.writes, [(2, WriteMode::User)]);
    assert_eq!(s.sends, [3]);
}

#[test]
fn direct_cannot_follow_a_changed_foreground_while_keys_are_down() {
    let mut r = Rig::open("  A  ");
    r.app.dismiss();
    r.host.released.store(false, SeqCst);
    r.app.native_event(NativeEvent::Direct(r.host.invocation()));
    r.host.focus.store(WINDOW + 1, SeqCst);
    r.host.released.store(true, SeqCst);
    r.settled();
    assert_eq!(r.app.last_receipt, Some(Receipt::Rejected(Fault::NoTarget)));
    assert_eq!(r.host.state().reads, 1);
    r.no_commit();
}

#[test]
fn direct_only_skips_the_write_for_a_proven_unchanged_payload() {
    for (text, writes, sent) in [("  A  ", 1, 3), ("A", 0, 2)] {
        let mut r = Rig::open(text);
        r.app.dismiss();
        r.app.native_event(NativeEvent::Direct(r.host.invocation()));
        r.settled();
        assert_eq!(r.app.last_receipt, Some(Receipt::Dispatched));
        assert_eq!(r.app.send_attempt_count, 1);
        assert_eq!((r.app.sent_count, r.app.send_unknown_count), (1, 0));
        assert_eq!(r.app.verified_writes(), writes);
        let s = r.host.state();
        assert_eq!(s.restores, 0);
        assert_eq!(s.reads, 2);
        assert_eq!(s.text, "A");
        assert_eq!(s.writes.len(), writes);
        assert_eq!(s.sends, [sent]);
    }
}

fn rule_library() -> Rig {
    let main = thread::current();
    let app = Session::start_library_fixture(cpui::Waker::new(move || main.unpark())).unwrap();
    let (host, notify) = STARTED.take().unwrap();
    let mut r = Rig { app, host, notify };
    r.wait(|s| !s.library_loading() && !s.is_saving());
    r.app.enable_library();
    r.wait(|s| s.is_saved() && s.primed() && !s.is_saving());
    r.app.set_send(true);
    r.wait(Session::primed);
    r.app.show_settings();
    r
}

fn publish_library_rule(
    r: &mut Rig,
    spec: cliploom::rules::Spec,
    titles: usize,
) -> cliploom::rules::Pin {
    use cliploom::rules::{Pin, Sample, book::Change};
    r.app.change_rule(Change::Draft { id: None, spec }).unwrap();
    r.wait(|s| !s.is_saving());
    let id = r.app.rules().entries.last().unwrap().id;
    let request = r
        .app
        .simulate_rule(
            Change::Publish(id),
            &Sample {
                text: "abc".into(),
                answers: vec![vec![Some("trial".into())]; titles],
                ..Default::default()
            },
        )
        .unwrap();
    r.wait(|s| s.simulation().is_some_and(|trial| trial.positive));
    r.app.publish_rule(request).unwrap();
    r.wait(|s| s.primed() && !s.is_saving());
    Pin {
        id,
        revision: r.app.rules().record(id).unwrap().active.unwrap(),
    }
}

fn select_unloaded(r: &mut Rig) -> String {
    r.app.dismiss();
    let text = "fixture ".repeat(300);
    r.host.publish(&text);
    (r.notify)(NativeEvent::Changed);
    r.wait(|s| s.count() == 1 && !s.is_saving());
    r.app.open(r.host.invocation());
    assert!(r.app.detail_loading());
    text
}

#[test]
fn transient_send_denial_cannot_let_an_unreviewed_loaded_card_skip_paste_rules() {
    use cliploom::{
        rules::{Hook, Op, Spec, Step, conditions::Conditions},
        transform::Action,
    };
    let mut r = rule_library();
    publish_library_rule(
        &mut r,
        Spec {
            hook: Hook::Paste,
            conditions: Conditions::default(),
            steps: vec![Step::new(Op::Transform(Action::Upper))],
            ..Default::default()
        },
        0,
    );
    let text = select_unloaded(&mut r);
    let placeholder = r.key();
    r.wait(|s| s.selected_row().is_some());
    assert!(r.app.target_available() && r.app.paste_review_required());
    assert_eq!(
        r.app.submit(Intent::Paste, placeholder),
        Err(Fault::Expired)
    );

    // The same submission must not interpret a failed permission probe
    // as "no rules" and then accept the raw text on the next probe.
    r.host.deny_send_once.store(true, SeqCst);
    assert_eq!(r.app.submit(Intent::Paste, r.key()), Err(Fault::Denied));
    r.no_commit();
    assert_eq!(r.host.state().restores, 0);
    r.host.deny_send_once.store(false, SeqCst);
    r.app.review_paste();
    r.wait(|s| s.preview().is_some_and(|p| p.ready()));
    assert!(r.app.output_text() == Some(text.to_uppercase().as_str()));
    r.submit(Intent::Paste);
    r.settled();
    let state = r.host.state();
    assert!(state.text == text.to_uppercase());
    assert_eq!(
        (state.restores, state.writes.len(), state.sends.len()),
        (1, 1, 1)
    );
}

#[test]
fn cancelled_detail_and_nested_template_replies_never_authorize_a_new_paste() {
    use cliploom::{
        rules::{Hook, Op, Pin, Spec, Step},
        template::catalog::Change,
    };
    let mut r = rule_library();
    r.app
        .change_template(Change::Create {
            name: "heading".into(),
            body: "{{标题}} · {{内容}}".into(),
        })
        .unwrap();
    r.wait(|s| !s.is_saving());
    let d = r.app.templates().current().pop().unwrap();
    let pin = Pin {
        id: d.id,
        revision: d.revision,
    };
    let flow = publish_library_rule(
        &mut r,
        Spec {
            save: Default::default(),
            name: "nested".into(),
            hook: Hook::Flow,
            conditions: Default::default(),
            stop: false,
            steps: vec![Step::new(Op::Template(pin))],
        },
        1,
    );
    let rule = publish_library_rule(
        &mut r,
        Spec {
            save: Default::default(),
            name: "twice".into(),
            hook: Hook::Paste,
            conditions: Default::default(),
            stop: false,
            steps: vec![Step::new(Op::Workflow(flow)); 2],
        },
        2,
    );
    let text = select_unloaded(&mut r);
    let old = r.key();
    r.app.review_paste();
    assert!(r.app.preview().is_none());
    // Avoid pumping between the old request and dismissal. An early worker
    // completion still reaches the coordinator only after the next open.
    r.app.dismiss();
    r.app.open(r.host.invocation());
    r.wait(|s| s.selected_row().is_some());
    assert!(r.app.preview().is_none() && r.app.paste_review_required());
    assert_eq!(r.app.submit(Intent::Paste, old), Err(Fault::Expired));
    r.app.review_paste();
    r.wait(|s| s.preview().is_some_and(|p| p.missing.is_some()));
    let missing = r.app.preview().unwrap().missing.clone().unwrap();
    assert_eq!(missing.invocation.root, rule);
    assert_eq!(missing.invocation.calls[0].flow, flow);
    r.app
        .try_template(pin.id, pin.revision, &[Some("cancelled".into())])
        .unwrap();
    let stale = r.key();
    r.app.cancel_template();
    r.wait(|s| s.preview().is_some_and(|p| p.missing.is_some()));
    assert!(!r.app.trying_template() && r.app.output_text().is_none());
    assert_eq!(
        r.app
            .preview()
            .unwrap()
            .missing
            .as_ref()
            .unwrap()
            .invocation,
        missing.invocation
    );
    assert!(r.app.submit(Intent::Paste, stale).is_err());
    r.app
        .try_template(pin.id, pin.revision, &[Some("first".into())])
        .unwrap();
    r.wait(Session::next_rule_field);
    r.app.confirm_template().unwrap();
    let second = r.app.preview().unwrap().missing.as_ref().unwrap();
    assert_ne!(second.invocation, missing.invocation);
    assert_eq!(second.pin, missing.pin);
    assert!(r.app.output_text().is_none());
    r.app
        .try_template(pin.id, pin.revision, &[Some("second".into())])
        .unwrap();
    r.wait(|s| s.preview().is_some_and(|p| p.ready()));
    r.app.confirm_template().unwrap();
    let ready = r.key();
    let expected = format!("second · first · {text}");
    assert!(r.app.output_text() == Some(expected.as_str()) && !r.app.can_save_copy());
    r.host.deny_send_once.store(true, SeqCst);
    r.app.pump();
    assert!(!r.app.target_available() && r.app.preview().is_some_and(|p| p.frozen));
    assert!(r.app.output_text() == Some(expected.as_str()));
    assert!(r.app.submit(Intent::Paste, ready).is_err());
    assert!(r.app.submit(Intent::Paste, r.key()).is_err());
    assert_eq!(r.host.state().restores, 0);
    assert_eq!(r.app.count(), 1);
    r.no_commit();
}

#[test]
fn direct_never_skips_a_write_for_a_rule_round_trip_to_the_original_text() {
    use cliploom::{
        rules::{
            Hook, Op, Spec, Step,
            conditions::{Conditions, Field, Test},
        },
        transform::Action,
    };
    for (input, complete, expected, receipt, writes) in [
        ("z", true, "z", Receipt::Dispatched, 0), // No match, all formats proven.
        ("Abc", true, "ABC", Receipt::Dispatched, 1),
        ("ABC", true, "ABC", Receipt::Rejected(Fault::RuleStopped), 0),
        (
            "ABC",
            false,
            "ABC",
            Receipt::Rejected(Fault::UnverifiedOriginal),
            0,
        ),
    ] {
        let mut r = Rig::open(input);
        r.host.incomplete_formats.store(!complete, SeqCst);
        r.app.show_settings();
        let mut conditions = Conditions::default();
        conditions.tests.push(Test {
            field: Field::Contains,
            value: "z".into(),
            not: true,
        });
        publish_library_rule(
            &mut r,
            Spec {
                hook: Hook::Paste,
                conditions,
                steps: vec![
                    Step::new(Op::Transform(Action::Lower)),
                    Step::new(Op::Transform(Action::Upper)),
                ],
                ..Spec::default()
            },
            0,
        );
        r.app.dismiss();
        let before = r.host.state().generation;
        r.app.native_event(NativeEvent::Direct(r.host.invocation()));
        r.settled();
        assert_eq!(r.app.last_receipt, Some(receipt), "{input}");
        assert_eq!(r.app.verified_writes(), writes);
        let expected_generation = before + writes as u64;
        if receipt == Receipt::Dispatched {
            assert_eq!(r.host.state().sends, [expected_generation]);
        } else {
            r.no_commit();
        }
        let state = r.host.state();
        assert_eq!(state.text, expected);
        assert_eq!(state.generation, expected_generation);
    }
}

#[test]
fn a_paste_rule_takes_a_fresh_current_item_on_direct_and_stops_when_a_value_is_missing() {
    use cliploom::rules::{
        Hook, Op, Pin, Sample, Spec, Step, book::Change, conditions::Conditions,
    };
    for (paused, missing) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut r = Rig::open("stale history");
        r.app.show_settings();
        let text = "https://example.com/?id=9&utm_source=sample#section";
        let mut spec = Spec {
            hook: Hook::Paste,
            conditions: Conditions::default(),
            ..Spec::default()
        };
        if missing {
            spec.steps
                .push(Step::new(Op::Template(Pin { id: 0, revision: 1 })));
        }
        r.app.change_rule(Change::Draft { id: None, spec }).unwrap();
        let request = r
            .app
            .simulate_rule(
                Change::Publish(1),
                &Sample {
                    text: text.into(),
                    answers: vec![vec![Some("test only".into())]],
                    ..Sample::default()
                },
            )
            .unwrap();
        r.wait(|app| app.simulation().is_some_and(|rep| rep.positive));
        r.app.publish_rule(request).unwrap();
        r.wait(Session::primed);
        if paused {
            r.app.set_recording(Recording::Paused);
        }
        r.app.dismiss();
        r.host.publish(text);
        if paused {
            r.app
                .native_event(NativeEvent::ConfirmDirect(r.host.invocation()));
            let token = r.app.direct_once_prompt().unwrap();
            assert_eq!(r.host.state().reads, 1);
            r.app.confirm_direct_once(token).unwrap();
        } else {
            r.app.native_event(NativeEvent::Direct(r.host.invocation()));
        }
        r.settled();
        let state = r.host.state();
        assert_eq!(state.restores, usize::from(paused));
        // With recording enabled the independent observer may also accept
        // this external copy. A paused one-use grant must not do so.
        if paused {
            assert_eq!(state.reads, 2);
            assert_eq!(r.app.count(), 1);
            assert_eq!(r.app.save_count(), 1);
            assert_eq!(r.app.recording, Recording::Paused);
        }
        if missing {
            assert!(state.writes.is_empty() && state.sends.is_empty());
            assert_eq!(state.text, text);
            assert_eq!(r.app.send_attempt_count, 0);
            assert_eq!(r.app.sent_count, 0);
            drop(state);
            assert!(!r.app.visible);
            r.app.show_pending_notice();
            r.app.show_pending_notice();
            assert_eq!(
                r.host.state().notices,
                [Notice::Rejected(Fault::MissingLinkTitle)]
            );
            r.app.open(Invocation::default());
            let message = r.app.message.unwrap();
            assert!(message.contains("缺少链接标题") && message.contains("手动录入"));
            assert!(!message.contains("test only") && !message.contains(text));
            assert_eq!(r.app.screen, Screen::Cards);
            assert!(r.app.last_receipt.is_none());
            r.no_commit();
        } else {
            assert_eq!(state.text, "https://example.com/?id=9#section");
            assert_eq!(
                (state.writes.len(), state.sends.len(), r.app.sent_count),
                (1, 1, 1)
            );
        }
    }
}

#[test]
fn same_generation_with_unexpected_markup_cannot_confirm_a_plain_write_or_dispatch() {
    let mut r = Rig::open("one");
    r.host.state().unexpected_html = true;
    r.submit(Intent::Paste);
    r.settled();
    assert_eq!(r.app.last_receipt, Some(Receipt::Unknown));
    assert_eq!(r.app.verified_writes(), 0);
    assert!(r.host.state().sends.is_empty());
}

#[test]
fn queued_hidden_feedback_respects_later_board_changes_and_session_boundaries() {
    for change in [
        "replaced",
        "unknown",
        "reopen",
        "queued-reopen",
        "locked",
        "quit",
    ] {
        let mut r = Rig::open("approved");
        r.host.state().reply = Some(Sent::Zero);
        r.submit(Intent::Paste);
        r.settled();
        assert_eq!(r.app.last_receipt, Some(Receipt::CopiedNotSent));
        match change {
            "replaced" => {
                r.host.publish("new external text");
            }
            "unknown" => r.host.missing_generation.store(true, SeqCst),
            "reopen" => r.app.open(r.host.invocation()),
            "queued-reopen" => (r.notify)(NativeEvent::Show),
            "locked" => r.app.native_event(NativeEvent::Lock),
            "quit" => r.app.stop(),
            _ => unreachable!(),
        }
        r.app.show_pending_notice();
        r.app.show_pending_notice();
        let s = r.host.state();
        match change {
            "replaced" => assert_eq!(s.notices, [Notice::Replaced]),
            "unknown" => assert_eq!(s.notices, [Notice::Unknown]),
            _ => assert!(s.notices.is_empty()),
        }
        assert_eq!(s.writes.len(), 1);
        assert_eq!(s.sends.len(), 1);
        assert_eq!(r.app.sent_count, 0);
    }
}

#[test]
fn visible_copy_notices_retire_on_a_changed_or_unknown_generation_without_reading_bodies() {
    for plain in [true, false] {
        for event in ["changed", "missing", "lock", "reopen"] {
            let mut r = Rig::open("approved");
            if !plain {
                r.host.state().reply = Some(Sent::Zero);
            }
            r.submit(if plain { Intent::Copy } else { Intent::Paste });
            r.settled();
            if plain {
                r.app.settle_copy_dismissal(false);
                assert!(r.app.take_copy_feedback());
            }
            r.app.show_pending_notice();
            assert!(r.host.notice_visible.load(SeqCst));
            r.app.pump();
            assert!(r.host.notice_visible.load(SeqCst));
            match event {
                // Change the token only. No external read notification.
                "changed" => r.host.state().generation += 1,
                "missing" => r.host.missing_generation.store(true, SeqCst),
                "lock" => r.app.native_event(NativeEvent::Lock),
                "reopen" => r.app.open(r.host.invocation()),
                _ => unreachable!(),
            }
            r.app.pump();
            r.app.show_pending_notice();
            assert!(!r.host.notice_visible.load(SeqCst), "{event}");
            let s = r.host.state();
            assert_eq!(s.notices.len(), 1);
            assert_eq!(s.writes.len(), 1);
            assert_eq!(s.reads, 1);
            assert_eq!(s.sends.len(), usize::from(!plain));
        }
    }
}

#[test]
fn t14_t26_paused_key_is_only_a_question_until_an_explicit_one_use_choice() {
    let mut r = Rig::open("old");
    r.app.set_recording(Recording::Paused);
    assert!(r.app.direct_key.is_some());
    r.app.dismiss();
    let generation = r.host.publish("  actual current  ");
    let ask = || NativeEvent::ConfirmDirect(r.host.invocation());
    r.app.native_event(ask());
    let first = r.app.direct_once_prompt().unwrap();
    assert_eq!(r.app.screen, Screen::ConfirmOnce);
    assert_eq!(r.host.state().reads, 1);
    assert!(r.app.selected.entry().is_none() && r.app.matching().is_empty());
    r.app.dismiss();
    assert_eq!(r.app.confirm_direct_once(first), Err(Fault::Expired));
    r.app.native_event(ask());
    let current = r.app.direct_once_prompt().unwrap();
    assert_ne!(first, current);
    assert_eq!(r.app.confirm_direct_once(first), Err(Fault::Expired));
    assert_eq!(r.host.state().reads, 1);
    r.host.released.store(false, SeqCst);
    r.app.confirm_direct_once(current).unwrap();
    assert!(r.app.visible && r.app.busy());
    assert!(r.app.confirm_direct_once(current).is_err());
    assert_eq!(r.host.state().reads, 1);
    assert_eq!(r.host.state().restores, 0);
    r.host.released.store(true, SeqCst);
    r.settled();
    assert_eq!(r.app.last_receipt, Some(Receipt::Dispatched));
    assert_eq!(r.app.count(), 1);
    assert_eq!(r.app.save_count(), 1);
    assert_eq!(r.app.recording, Recording::Paused);
    assert_eq!(r.app.send_attempt_count, 1);
    assert!(!r.app.visible);
    let state = r.host.state();
    assert_eq!(state.restores, 1);
    assert_eq!(state.reads, 2);
    assert_eq!(state.text, "actual current");
    assert_eq!(state.writes, [(generation, WriteMode::User)]);
    assert_eq!(state.sends, [generation + 1]);
    drop(state);
    r.app.set_recording(Recording::On);
    r.wait(Session::primed);
    assert!(r.app.direct_key.is_none());
}

#[test]
fn t14_t26_approval_cannot_follow_a_new_board_a_lost_target_or_an_old_invocation() {
    for case in 0..6 {
        let mut r = Rig::open("old");
        let original = r.host.invocation();
        r.app.set_recording(Recording::Paused);
        r.app.dismiss();
        r.host.publish("  current  ");
        r.app.native_event(NativeEvent::Direct(original));
        assert_eq!(r.host.state().reads, 1);
        assert!(r.app.direct_once_prompt().is_none());
        let inv = r.host.invocation();
        r.app.open(inv.clone());
        r.app.ask_direct_once().unwrap();
        let stamp = r.app.direct_once_prompt().unwrap();
        match case {
            0 => {
                r.host.publish("other");
                assert_eq!(r.app.confirm_direct_once(stamp), Err(Fault::Expired));
            }
            1 => {
                r.host.focus.store(WINDOW + 1, SeqCst);
                r.app.confirm_direct_once(stamp).unwrap();
            }
            2 => {
                r.app.native_event(NativeEvent::Lock);
                r.app.native_event(NativeEvent::Unlock);
            }
            3 => {
                r.app.set_send(false);
            }
            4 => {
                r.host.released.store(false, SeqCst);
                r.app.confirm_direct_once(stamp).unwrap();
                r.app.native_event(NativeEvent::Hide);
                r.host.released.store(true, SeqCst);
            }
            _ => {
                r.app.set_recording(Recording::On);
                r.app.dismiss();
                r.app.native_event(NativeEvent::ConfirmDirect(inv));
            }
        }
        r.settled();
        assert!(r.app.confirm_direct_once(stamp).is_err());
        assert_eq!(r.host.state().reads, 1);
        r.no_commit();
    }
}

#[test]
fn a_paused_one_use_question_must_not_return_focus_if_the_board_changes_while_held() {
    for missing in [false, true] {
        let mut r = Rig::open("prior");
        r.app.set_recording(Recording::Paused);
        r.app.dismiss();
        r.host.publish("  first  ");
        r.app
            .native_event(NativeEvent::ConfirmDirect(r.host.invocation()));
        let question = r.app.direct_once_prompt().unwrap();
        r.host.released.store(false, SeqCst);
        r.app.confirm_direct_once(question).unwrap();
        if missing {
            r.host.missing_generation.store(true, SeqCst);
        } else {
            r.host.publish("replacement");
        }
        r.host.released.store(true, SeqCst);
        r.settled();
        assert_eq!(r.host.state().restores, 0);
        assert_eq!(r.host.state().reads, 1);
        assert!(r.app.visible && r.app.direct_once_prompt().is_none());
        assert_eq!(r.app.screen, Screen::ConfirmOnce);
        assert!(!r.app.anchor_ready() && r.app.target_name().is_none());
        r.no_commit();
    }
}

#[test]
fn losing_the_last_entry_during_one_use_consent_revokes_it_and_keeps_recovery_visible() {
    for accepted in [false, true] {
        let mut r = Rig::open("prior");
        r.app.set_binding(Binding::Panel, None).unwrap();
        r.app.set_recording(Recording::Paused);
        r.app.dismiss();
        r.app
            .native_event(NativeEvent::ConfirmDirect(r.host.invocation()));
        let question = r.app.direct_once_prompt().unwrap();
        if accepted {
            r.host.released.store(false, SeqCst);
            r.app.confirm_direct_once(question).unwrap();
        }
        r.host.missing_tray.store(true, SeqCst);
        assert!(!r.app.request_hide());
        assert!(r.app.visible && !r.app.busy());
        assert_eq!(r.app.screen, Screen::Recovery);
        assert!(r.app.target_name().is_none() && r.app.direct_once_prompt().is_none());
        assert_eq!(r.app.confirm_direct_once(question), Err(Fault::Expired));
        assert_eq!(r.host.state().reads, 1);
        assert_eq!(r.host.state().restores, 0);
        r.no_commit();
    }
}

#[test]
fn unverifiable_unchanged_text_explains_the_manual_fallback_without_rewriting() {
    for paused in [false, true] {
        let mut r = Rig::open("already trimmed");
        r.host.incomplete_formats.store(true, SeqCst);
        if paused {
            r.app.set_recording(Recording::Paused);
        }
        r.app.dismiss();
        if paused {
            r.app
                .native_event(NativeEvent::ConfirmDirect(r.host.invocation()));
            let grant = r.app.direct_once_prompt().unwrap();
            r.app.confirm_direct_once(grant).unwrap();
        } else {
            r.app.native_event(NativeEvent::Direct(r.host.invocation()));
        }
        r.settled();
        assert_eq!(
            r.app.last_receipt,
            Some(Receipt::Rejected(Fault::UnverifiedOriginal))
        );
        r.app.show_pending_notice();
        let notice = r.host.state().notices[0];
        assert!(notice.detail().contains("手动粘贴") && notice.title().contains("未粘贴"));
        assert_eq!(r.host.state().text, "already trimmed");
        r.no_commit();
    }
}
