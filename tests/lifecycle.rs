//! M0 lifecycle regressions at the coordinator/platform boundary. No real
//! windows, input devices, application permissions or clipboard handles.
use cliploom::{
    engine::{Intent, Receipt, Ticket, Verified, execute_io, finish},
    model::{Epoch, IO_LIMIT, Lease, OP_LIMIT, Policy},
    platform::*,
    session::{Recording, Screen, Session},
};
use std::{
    cell::RefCell,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

const WAIT: Duration = Duration::from_secs(10);
const WINDOW: u64 = 17;

#[path = "lifecycle/silent.rs"]
mod silent;
#[path = "lifecycle/stopped.rs"]
mod stopped;

fn wait_out_io_limit() {
    let until = Instant::now() + IO_LIMIT;
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        thread::park_timeout(left);
    }
}

#[derive(Default)]
struct State {
    contents: Mutex<(u64, bool)>,
    source: Mutex<Option<Origin>>,
    text: Mutex<Option<String>>,
    sensitive: AtomicBool,
    change_at_use: AtomicBool,
    delay_generation: AtomicBool,
    generation_unavailable: AtomicBool,
    close_during_generation: Mutex<Option<Sink>>,
    hold_metadata: Mutex<Option<(Sender<()>, Receiver<()>)>>,
    hold_body: Mutex<Option<(Sender<()>, Receiver<()>)>>,
    silent: AtomicBool,
    hold_receipt: Mutex<Option<(Sender<()>, Receiver<()>)>>,
    authorized: AtomicBool,
    settings_opened: AtomicUsize,
    settings_unavailable: AtomicBool,
    deny_send_once: AtomicBool,
    revoke_at_send_check: Mutex<Option<Epoch>>,
    direct_bound: AtomicBool,
    tray_missing: AtomicBool,
    key_panel: AtomicBool,
    yielded: AtomicUsize,
    allow_target_inspection: AtomicBool,
    confirmation_held: AtomicBool,
    restores: AtomicUsize,
    capture_fault: Mutex<Option<Fault>>,
    generation_checks: AtomicUsize,
    headers: AtomicUsize,
    reads: AtomicUsize,
    writes: AtomicUsize,
    sends: AtomicUsize,
}

#[derive(Clone, Default)]
struct Device(Arc<State>);

impl Device {
    fn invocation(&self) -> Invocation {
        Invocation {
            generation: Some(self.0.contents.lock().unwrap().0),
            target: Some(Target {
                token: WINDOW,
                app: "Test editor".into(),
            }),
        }
    }
}

impl Clipboard for Device {
    fn metadata(&self) -> Result<Meta, Fault> {
        self.0.headers.fetch_add(1, SeqCst);
        let (generation, own) = *self.0.contents.lock().unwrap();
        Ok(Meta {
            image: None,
            generation,
            own,
            text: true,
            html: false,
            complete: false,
            sensitive: self.0.sensitive.load(SeqCst),
            origin: self
                .0
                .source
                .lock()
                .unwrap()
                .clone()
                .unwrap_or_else(|| Origin::Verified("Test editor".into())),
        })
    }
    fn capture_metadata(&self) -> Result<Meta, Fault> {
        if let Some(e) = *self.0.capture_fault.lock().unwrap() {
            return Err(e);
        }
        let header = self.metadata();
        if let Some((ready, release)) = self.0.hold_metadata.lock().unwrap().take() {
            let _ = ready.send(());
            let _ = release.recv_timeout(WAIT);
        }
        header
    }
    fn read(&self, _: &Meta, permit: &Permit) -> Result<Payload, Fault> {
        self.0.reads.fetch_add(1, SeqCst);
        if !permit() {
            return Err(Fault::Expired);
        }
        let snapshot = Payload::plain(
            self.0
                .text
                .lock()
                .unwrap()
                .as_deref()
                .unwrap_or("  synthetic only  "),
        );
        // A provider has entered a non-cancellable call. Even if the lease is
        // revoked, the caller still receives the previously prepared bytes.
        let gate = self.0.hold_body.lock().unwrap().take();
        if let Some((entered, release)) = gate {
            let _ = entered.send(());
            if self.0.silent.load(SeqCst) {
                // Only the isolated child in silent.rs sets this flag.
                loop {
                    thread::park()
                }
            }
            let _ = release.recv_timeout(WAIT);
        }
        Ok(snapshot)
    }
    fn write(&self, expected: u64, _: &Payload, _: WriteMode, permit: &Permit) -> Written {
        let generation = {
            let mut current = self.0.contents.lock().unwrap();
            if !permit() {
                return Written::Rejected(Fault::Expired);
            }
            if current.0 != expected {
                return Written::Rejected(Fault::Changed);
            }
            *current = (expected + 1, true);
            self.0.writes.fetch_add(1, SeqCst);
            current.0
        };
        // Publication is irreversible. Only the platform receipt is late.
        if let Some((committed, deliver)) = self.0.hold_receipt.lock().unwrap().take() {
            committed.send(()).unwrap();
            let _ = deliver.recv_timeout(WAIT);
        }
        Written::Complete(generation)
    }
}

thread_local! {
    static STARTED: RefCell<Option<(Device, Sink)>> = const { RefCell::new(None) };
}

impl Host for Device {
    fn start(sink: Sink) -> Result<Self, Fault> {
        let device = Self::default();
        device.0.authorized.store(true, SeqCst);
        *device.0.contents.lock().unwrap() = (1, false);
        STARTED.replace(Some((device.clone(), sink)));
        Ok(device)
    }
    fn clipboard(&self) -> Arc<dyn Clipboard> {
        Arc::new(self.clone())
    }
    fn bind(&mut self, binding: Binding, key: Option<Key>) -> Result<(), Fault> {
        if binding == Binding::Direct {
            self.0.direct_bound.store(key.is_some(), SeqCst);
        }
        Ok(())
    }
    fn panel_is_key(&self) -> bool {
        self.0.key_panel.load(SeqCst)
    }
    fn yield_panel_activation(&mut self) {
        self.0.yielded.fetch_add(1, SeqCst);
    }
    fn tray_available(&self) -> bool {
        !self.0.tray_missing.load(SeqCst)
    }
    fn current_generation(&self) -> Option<u64> {
        self.0.generation_checks.fetch_add(1, SeqCst);
        if let Some(close) = self.0.close_during_generation.lock().unwrap().take() {
            close(NativeEvent::Panel(Invocation::default()));
        }
        if self.0.delay_generation.swap(false, SeqCst) {
            wait_out_io_limit();
        }
        if self.0.generation_unavailable.load(SeqCst) {
            return None;
        }
        let mut state = self.0.contents.lock().unwrap();
        if self.0.change_at_use.swap(false, SeqCst) {
            // The worker already delivered valid metadata. The system
            // generation changed just before the UI consumed its proof.
            *state = (state.0 + 1, true);
        }
        Some(state.0)
    }
    fn send_available(&self) -> bool {
        if let Some(epoch) = self.0.revoke_at_send_check.lock().unwrap().take() {
            epoch.revoke();
        }
        !self.0.deny_send_once.swap(false, SeqCst) && self.0.authorized.load(SeqCst)
    }
    fn open_send_settings(&self) -> bool {
        self.0.settings_opened.fetch_add(1, SeqCst);
        !self.0.settings_unavailable.load(SeqCst)
    }
    fn set_send_enabled(&mut self, enabled: bool) {
        self.0.allow_target_inspection.store(enabled, SeqCst);
    }
    fn released(&self) -> bool {
        !self.0.confirmation_held.load(SeqCst)
    }
    fn restore(&mut self, target: &Target) -> Result<(), Fault> {
        self.0.restores.fetch_add(1, SeqCst);
        self.focused(target).then_some(()).ok_or(Fault::NoTarget)
    }
    fn focused(&self, target: &Target) -> bool {
        target.token == WINDOW && self.send_available()
    }
    fn focus_permit(&self, target: &Target) -> Permit {
        let (d, target) = (self.clone(), target.clone());
        Arc::new(move || d.focused(&target))
    }
    fn send(&mut self, _: &Target, _: u64, _: &Permit) -> Sent {
        self.0.sends.fetch_add(1, SeqCst);
        Sent::Dispatched
    }
}

struct Rig {
    app: Session<Device>,
    host: Device,
    signal: Sink,
}

impl Rig {
    fn ready() -> Self {
        let ui = thread::current();
        let app = Session::start(cpui::Waker::new(move || ui.unpark()), None).unwrap();
        let (host, signal) = STARTED.take().unwrap();
        let mut rig = Self { app, host, signal };
        rig.app.set_recording(Recording::On);
        rig.until(|a| a.primed() && a.anchor_ready());
        rig.app.set_send(true);
        rig.until(Session::primed);
        rig.app.set_binding(Binding::Direct, Some(Key::B)).unwrap();
        *rig.host.0.contents.lock().unwrap() = (2, false);
        (rig.signal)(NativeEvent::Changed);
        rig.until(|a| a.count() == 1);
        rig.app.dismiss();
        rig.app.open(rig.host.invocation());
        assert!(rig.app.target_available());
        rig
    }

    fn until(&mut self, done: impl Fn(&Session<Device>) -> bool) {
        let end = Instant::now() + WAIT;
        loop {
            self.app.pump();
            if done(&self.app) {
                return;
            }
            let now = Instant::now();
            assert!(now < end, "timed out on {:?}", self.app.screen);
            thread::park_timeout(end - now);
        }
    }

    fn submit_and_hold(&mut self, intent: Intent) -> Sender<()> {
        let (published, committed) = mpsc::channel();
        let (release, deliver) = mpsc::channel();
        *self.host.0.hold_receipt.lock().unwrap() = Some((published, deliver));
        let key = self.app.selected.ready().unwrap();
        self.app.submit(intent, key).unwrap();
        committed.recv_timeout(WAIT).unwrap();
        release
    }

    fn settle_without_dispatch(&mut self, release: Sender<()>) {
        release.send(()).unwrap();
        self.until(|a| !a.busy());
        assert_eq!(self.host.0.writes.load(SeqCst), 1);
        assert_eq!(self.host.0.sends.load(SeqCst), 0);
        assert_eq!(self.app.sent_count, 0);
        assert!(self.app.target_name().is_none());
    }

    fn external(&mut self, text: String) {
        let count = self.app.count();
        *self.host.0.text.lock().unwrap() = Some(text);
        let mut current = self.host.0.contents.lock().unwrap();
        *current = (current.0 + 1, false);
        drop(current);
        (self.signal)(NativeEvent::Changed);
        self.until(|a| a.count() == count + 1);
    }

    fn block_capture(&mut self, metadata: bool) -> Sender<()> {
        let (entered, waiting) = mpsc::channel();
        let (release, resume) = mpsc::channel();
        let gate = if metadata {
            &self.host.0.hold_metadata
        } else {
            &self.host.0.hold_body
        };
        *gate.lock().unwrap() = Some((entered, resume));
        *self.host.0.contents.lock().unwrap() = (3, false);
        (self.signal)(NativeEvent::Changed);
        waiting.recv_timeout(WAIT).unwrap();
        release
    }

    fn field_result(&mut self, token: u64) -> Option<String> {
        let end = Instant::now() + WAIT;
        loop {
            self.app.pump();
            let result = self.app.take_field_paste(token);
            if result.is_some() || !self.app.field_pending(token) {
                return result;
            }
            let now = Instant::now();
            assert!(now < end, "timed out awaiting field proof");
            thread::park_timeout((end - now).min(IO_LIMIT));
        }
    }
}

#[test]
fn quit_is_terminal_even_if_the_next_frame_receives_more_hotkeys() {
    let mut r = Rig::ready();
    r.app.stop();
    (r.signal)(NativeEvent::Direct(r.host.invocation()));
    (r.signal)(NativeEvent::Show);
    r.app.pump();
    assert!(r.app.quit && !r.app.visible && !r.app.busy());
    assert_eq!(r.host.0.reads.load(SeqCst), 1);
    assert_eq!(r.host.0.writes.load(SeqCst), 0);
    assert_eq!(r.host.0.sends.load(SeqCst), 0);
}

#[test]
fn restored_permission_cannot_reactivate_a_preview_from_before_revocation() {
    let mut r = Rig::ready();
    let key = r.app.selected.ready().unwrap();
    r.host.0.authorized.store(false, SeqCst);
    r.app.pump();
    assert!(!r.app.target_available());
    r.host.0.authorized.store(true, SeqCst);
    r.app.pump();
    assert!(!r.app.target_available());
    assert!(r.app.submit(Intent::Paste, key).is_err());
    assert_eq!(r.host.0.writes.load(SeqCst), 0);
}

#[test]
fn late_write_after_stopping_recording_cannot_reopen_the_cards() {
    let mut r = Rig::ready();
    let release = r.submit_and_hold(Intent::Copy);
    r.app.set_recording(Recording::Off);
    assert_eq!(r.app.screen, Screen::Start);
    r.settle_without_dispatch(release);
    assert_eq!(r.app.screen, Screen::Start);
    assert_eq!(r.app.count(), 0);
    assert!(!r.app.anchor_ready());
}

#[test]
fn locking_discards_the_mask_and_requires_a_new_privacy_choice_before_resume() {
    let mut r = Rig::ready();
    assert!(!r.app.mask_reset_required());
    r.app.set_policy(Policy {
        mask: Some("private-marker".into()),
        ..Default::default()
    });
    r.until(Session::primed);
    r.external("prefix private-marker".into());
    assert!(r.app.policy.mask.is_some() && r.app.count() == 1);
    let reads = r.host.0.reads.load(SeqCst);
    r.app.native_event(NativeEvent::Lock);
    assert!(r.app.policy.mask.is_none());
    assert!(!r.app.visible && r.app.count() == 0);
    r.app.native_event(NativeEvent::Unlock);
    assert_eq!(r.app.recording, Recording::Paused);
    assert!(r.app.mask_reset_required() && r.app.policy.mask.is_none());
    assert!(!r.app.primed() && r.app.direct_key.is_none());
    r.app.set_recording(Recording::On);
    assert_eq!(r.app.recording, Recording::Paused);
    assert!(r.app.mask_reset_required());
    assert_eq!(r.app.screen, Screen::Settings);
    *r.host.0.contents.lock().unwrap() = (4, false);
    (r.signal)(NativeEvent::Changed);
    // This equals the policy left after the wipe, but applying the choice
    // explicitly matters. It still must not start recording by itself.
    r.app.set_policy(Policy::default());
    assert_eq!(r.app.recording, Recording::Paused);
    assert!(!r.app.mask_reset_required());
    r.app.set_recording(Recording::On);
    r.until(Session::primed);
    assert_eq!(r.app.count(), 0);
    assert_eq!(r.host.0.reads.load(SeqCst), reads);
    r.external("newly authorised text".into());
    assert_eq!(r.host.0.reads.load(SeqCst), reads + 1);
    assert_eq!(r.host.0.writes.load(SeqCst), 0);
    assert_eq!(r.host.0.sends.load(SeqCst), 0);
}

#[test]
fn late_write_after_lock_and_unlock_cannot_restore_a_receipt_or_target() {
    let mut r = Rig::ready();
    let release = r.submit_and_hold(Intent::Paste);
    (r.signal)(NativeEvent::Lock);
    (r.signal)(NativeEvent::Unlock);
    r.until(|s| s.primed() && !s.visible && s.count() == 0);
    assert!(!r.app.mask_reset_required());
    r.settle_without_dispatch(release);
    assert_eq!(r.app.verified_writes(), 1);
    assert_eq!(r.app.send_unknown_count, 0);
    assert_eq!(r.app.last_receipt, None);
    assert_eq!(r.app.count(), 0);
    assert!(r.app.selected.ready().is_none());
}

#[test]
fn clear_cannot_be_undone_by_a_delayed_paste_completion() {
    let mut r = Rig::ready();
    let release = r.submit_and_hold(Intent::Paste);
    r.app.clear();
    r.settle_without_dispatch(release);
    r.until(Session::primed);
    assert_eq!(r.app.count(), 0);
    assert!(r.app.selected.ready().is_none() && r.app.matching().is_empty());
}

#[test]
fn pausing_during_a_delayed_write_keeps_history_and_revokes_the_send() {
    let mut r = Rig::ready();
    let release = r.submit_and_hold(Intent::Paste);
    (r.signal)(NativeEvent::TogglePause);
    r.until(|s| s.recording == Recording::Paused);
    r.settle_without_dispatch(release);
    assert_eq!(r.app.count(), 1);
    assert_eq!(r.app.direct_key, None);
    assert!(!r.app.primed());
}

#[test]
fn revocation_inside_a_successful_platform_probe_blocks_write_and_readiness() {
    let host = Device::default();
    host.0.authorized.store(true, SeqCst);
    *host.0.contents.lock().unwrap() = (2, false);
    let arm = |id| {
        let epoch = Epoch::default();
        let ticket = Ticket::new(
            id,
            Intent::Paste,
            host.invocation().target,
            2,
            epoch.lease(),
        )
        .unwrap();
        // The OS still reports the expected editor and permission. Only the
        // operation lease changes during the platform query.
        *host.0.revoke_at_send_check.lock().unwrap() = Some(epoch);
        ticket
    };
    let ticket = arm(1);
    let written = host.write(
        2,
        &Payload::plain("synthetic"),
        WriteMode::User,
        &ticket.write_permit(&host),
    );
    assert!(!ticket.valid());
    let ticket = arm(2);
    let ready = ticket.ready(&host);
    assert!(!ticket.valid());
    assert_eq!(
        (written, ready),
        (Written::Rejected(Fault::Expired), Err(Fault::Expired))
    );
    assert_eq!(host.0.writes.load(SeqCst), 0);
    assert_eq!(*host.0.contents.lock().unwrap(), (2, false));
}

#[test]
fn expired_deadlines_block_platform_entry_and_post_write_dispatch() {
    let mut r = Rig::ready();
    let mut ticket = Ticket::new(
        1,
        Intent::Paste,
        r.host.invocation().target,
        2,
        Epoch::default().lease(),
    )
    .unwrap();
    ticket.deadline -= OP_LIMIT;
    assert_eq!(ticket.ready(&r.host), Err(Fault::Expired));
    let data = Payload::plain("synthetic");
    assert_eq!(
        execute_io(&r.host, 2, Intent::Paste, Some(&data), &ticket.permit()),
        Verified::Failed(Fault::Expired)
    );
    assert_eq!(r.host.0.writes.load(SeqCst), 0);
    // Model a write which had already succeeded before the ticket expired.
    *r.host.0.contents.lock().unwrap() = (3, true);
    assert_eq!(
        finish(&mut r.host, ticket, Verified::Written(3)),
        Receipt::CopiedNotSent
    );
    assert_eq!(r.host.0.sends.load(SeqCst), 0);
}

#[test]
fn observed_revocation_during_a_hidden_write_stays_revoked_after_regrant() {
    let mut r = Rig::ready();
    let release = r.submit_and_hold(Intent::Paste);
    assert!(!r.app.visible && r.app.busy());
    r.host.0.authorized.store(false, SeqCst);
    r.app.pump();
    r.host.0.authorized.store(true, SeqCst);
    r.app.pump();
    r.settle_without_dispatch(release);
}

#[test]
fn quit_preempts_a_pending_activation_and_any_late_session_notifications() {
    let mut r = Rig::ready();
    let lease = r.app.epoch().lease();
    (r.signal)(NativeEvent::Panel(r.host.invocation()));
    (r.signal)(NativeEvent::Show);
    (r.signal)(NativeEvent::TogglePause);
    (r.signal)(NativeEvent::Quit);
    assert!(!lease.valid());
    r.app.pump();
    for ev in [
        NativeEvent::Unlock,
        NativeEvent::TogglePause,
        NativeEvent::Panel(r.host.invocation()),
        NativeEvent::Direct(r.host.invocation()),
        NativeEvent::Show,
        NativeEvent::Changed,
    ] {
        r.app.native_event(ev.clone());
        (r.signal)(ev);
    }
    r.app.pump();
    assert!(r.app.quit && !r.app.visible && !r.app.busy());
    assert!(!r.app.take_raise());
    assert_eq!(r.app.count(), 0);
    assert!(r.app.selected.ready().is_none());
    assert_eq!(r.host.0.reads.load(SeqCst), 1);
    assert_eq!(r.host.0.writes.load(SeqCst), 0);
    assert_eq!(r.host.0.sends.load(SeqCst), 0);
}

#[test]
fn os_read_denial_pauses_recording_but_allows_a_new_explicit_copy() {
    let mut r = Rig::ready();
    let before = r.app.selected.ready().unwrap();
    *r.host.0.capture_fault.lock().unwrap() = Some(Fault::ReadDenied);
    (r.signal)(NativeEvent::Changed);
    r.until(|s| s.recording == Recording::Paused && s.anchor_ready());
    assert_eq!(r.app.capture_issue, Some(Fault::ReadDenied));
    assert_eq!(r.host.0.reads.load(SeqCst), 1);
    assert_eq!(r.app.direct_key, None);
    assert!(!r.app.target_available());
    assert!(r.app.submit(Intent::Copy, before).is_err());
    r.app.select(before.entry);
    r.app
        .submit(Intent::Copy, r.app.selected.ready().unwrap())
        .unwrap();
    r.until(|s| !s.busy());
    assert_eq!(r.host.0.writes.load(SeqCst), 1);
    assert_eq!(r.host.0.sends.load(SeqCst), 0);
    assert_eq!(r.app.count(), 1);
    assert_eq!(r.app.recording, Recording::Paused);
}

#[test]
fn instance_lock_lasts_until_the_controller_is_dropped() {
    use cliploom::instance::Instance;
    use std::fs;
    use std::time::SystemTime;
    let nonce = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("cliploom-session-{}-{nonce}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let enter = || Instance::at(dir.clone()).unwrap();
    let instance = enter().unwrap();
    let mut session = Session::<Device>::start(cpui::Waker::new(|| {}), Some(instance)).unwrap();
    let (_, signal) = STARTED.take().unwrap();
    session.stop();
    assert!(enter().is_none(), "instance lock released during shutdown");
    signal(NativeEvent::Show);
    session.pump();
    assert!(session.quit && !session.visible && !session.take_raise());
    drop(session);
    let deadline = Instant::now() + WAIT;
    let next = loop {
        if let Some(next) = enter() {
            break next;
        }
        assert!(
            Instant::now() < deadline,
            "instance lock survived controller drop"
        );
        thread::yield_now();
    };
    next.activation();
    drop(next);
    fs::remove_file(dir.join("instance.lock")).unwrap();
    fs::remove_dir(dir).unwrap();
}

#[test]
fn clipboard_replaced_between_worker_receipt_and_ui_settlement_never_dispatches() {
    let mut r = Rig::ready();
    for (intent, verified) in [
        (Intent::Paste, Verified::Written(3)),
        (Intent::Copy, Verified::Written(3)),
        (Intent::Direct, Verified::Untouched(2)),
    ] {
        let ticket = Ticket::new(
            1,
            intent,
            r.host.invocation().target,
            2,
            Epoch::default().lease(),
        )
        .unwrap();
        *r.host.0.contents.lock().unwrap() = (4, false);
        assert_eq!(finish(&mut r.host, ticket, verified), Receipt::Replaced);
    }
    assert_eq!(r.host.0.sends.load(SeqCst), 0);
}

#[test]
fn losing_the_live_generation_after_a_worker_receipt_never_claims_copy_or_dispatches() {
    let mut r = Rig::ready();
    r.host.0.generation_unavailable.store(true, SeqCst);
    for (intent, verified) in [
        (Intent::Copy, Verified::Written(3)),
        (Intent::Paste, Verified::Written(3)),
        (Intent::Direct, Verified::Untouched(2)),
    ] {
        let ticket = Ticket::new(
            1,
            intent,
            r.host.invocation().target,
            2,
            Epoch::default().lease(),
        )
        .unwrap();
        assert_eq!(finish(&mut r.host, ticket, verified), Receipt::Unknown);
    }
    assert_eq!(r.host.0.sends.load(SeqCst), 0);
}

#[test]
fn refresh_binds_before_a_busy_reader_can_observe_a_newer_copy() {
    let mut r = Rig::ready();
    let row = r.app.selected.ready().unwrap().entry;
    let release = r.block_capture(true);
    r.app.refresh();
    r.app.select(row);
    let key = r.app.selected.ready().unwrap();
    *r.host.0.contents.lock().unwrap() = (4, false);
    release.send(()).unwrap();
    r.until(Session::anchor_ready);
    r.app.submit(Intent::Copy, key).unwrap();
    r.until(|app| !app.busy());
    assert_eq!(r.app.screen, Screen::Conflict);
    assert_eq!(*r.host.0.contents.lock().unwrap(), (4, false));
    assert_eq!(r.app.stats().1, 0);
    assert_eq!(r.host.0.sends.load(SeqCst), 0);
}

#[test]
fn delayed_generation_cannot_enable_a_preview_made_before_the_check() {
    for refresh in [false, true] {
        let mut r = Rig::ready();
        let row = r.app.selected.ready().unwrap().entry;
        let release = r.block_capture(true);
        r.host.0.generation_unavailable.store(true, SeqCst);
        if refresh {
            r.app.refresh();
        } else {
            r.app.open(Invocation::default());
        }
        r.app.select(row);
        let preview = r.app.selected.ready().unwrap();
        r.app.screen = Screen::Preview;
        assert!(!r.app.anchor_ready());
        *r.host.0.contents.lock().unwrap() = (4, false);
        r.host.0.generation_unavailable.store(false, SeqCst);
        release.send(()).unwrap();
        r.until(Session::anchor_ready);
        assert_eq!(r.app.submit(Intent::Copy, preview), Err(Fault::Expired));
        assert_eq!(r.app.screen, Screen::Cards);
        assert!(r.app.selected.ready().is_none());
        assert_eq!(r.app.stats().1, 0);
        assert_eq!(r.host.0.sends.load(SeqCst), 0);

        // The user can still copy after a fresh, deliberate selection.
        r.app.select(row);
        r.app
            .submit(Intent::Copy, r.app.selected.ready().unwrap())
            .unwrap();
        r.until(|app| !app.busy());
        assert_eq!(*r.host.0.contents.lock().unwrap(), (5, true));
        assert_eq!(r.host.0.writes.load(SeqCst), 1);
    }
}

#[test]
fn late_copy_clears_a_stalled_view_without_reusing_its_old_selection() {
    let mut r = Rig::ready();
    let release = r.submit_and_hold(Intent::Copy);
    r.app.set_recording(Recording::Paused);
    assert!(r.app.visible && r.app.stalled());
    let waiting = r.app.message;
    r.settle_without_dispatch(release);
    assert_ne!(r.app.message, waiting);
    assert!(r.app.selected.ready().is_none());
    r.app.refresh();
    r.until(Session::anchor_ready);
    assert!(r.app.selected.ready().is_none());
    assert_eq!(r.app.count(), 1);
}

#[test]
fn tray_open_from_off_needs_an_explicit_consent_action() {
    let mut app = Session::<Device>::start(cpui::Waker::new(|| {}), None).unwrap();
    let (host, signal) = STARTED.take().unwrap();
    app.dismiss();
    signal(NativeEvent::TogglePause);
    app.pump();
    assert!(app.visible && app.screen == Screen::Start);
    assert_eq!(app.recording, Recording::Off);
    assert!(!app.primed());
    assert_eq!(host.0.reads.load(SeqCst), 0);
}

#[test]
fn field_paste_reuses_only_protected_bounded_text_and_consumes_the_token_once() {
    let mut r = Rig::ready();
    r.app.set_policy(Policy {
        mask: Some("SYNTH".into()),
        ..Policy::default()
    });
    r.until(|s| s.primed() && s.anchor_ready());
    r.external(format!("SYNTH\n\t{}", "🌿".repeat(300)));
    r.app.refresh();
    r.until(Session::anchor_ready);
    let reads = r.host.0.reads.load(SeqCst);
    let token = r.app.request_field_paste().unwrap();
    let text = r.field_result(token).unwrap();
    assert!(text == format!("•••  {}", "🌿".repeat(251)));
    assert_eq!(text.chars().count(), 256);
    assert!(!r.app.field_pending(token));
    assert!(r.app.take_field_paste(token).is_none());
    assert!(r.app.query.is_empty());
    assert_eq!(r.host.0.reads.load(SeqCst), reads);
    assert_eq!(r.host.0.writes.load(SeqCst), 0);
    assert_eq!(r.host.0.sends.load(SeqCst), 0);
}

#[test]
fn field_paste_uses_the_latest_approved_generation_even_when_the_selection_is_older() {
    let mut r = Rig::ready();
    let old = r.app.selected.ready().unwrap();
    r.external("second".into());
    assert!(r.app.selected.ready() == Some(old));
    let token = r.app.request_field_paste().unwrap();
    assert!(r.field_result(token).as_deref() == Some("second"));
    assert!(r.app.selected.ready() == Some(old));
    assert_eq!(r.host.0.reads.load(SeqCst), 2);
}

#[test]
fn field_paste_cannot_leave_a_pending_editor_or_cross_a_scope_change() {
    let mut r = Rig::ready();
    let cancelled = r.app.request_field_paste().unwrap();
    r.app.cancel_field_paste(); // editor selection or IME changed
    let superseded = r.app.request_field_paste().unwrap();
    let latest = r.app.request_field_paste().unwrap();
    for old in [cancelled, superseded] {
        assert!(!r.app.field_pending(old));
        assert!(r.app.take_field_paste(old).is_none());
        assert!(r.app.field_pending(latest));
    }
    assert!(r.field_result(latest).is_some());

    let typed = r.app.request_field_paste().unwrap();
    r.app.query = "manual".into();
    r.app.apply_filter();
    r.until(|s| !s.searching());
    assert!(r.app.take_field_paste(typed).is_none());
    assert!(r.app.query == "manual");

    let hidden = r.app.request_field_paste().unwrap();
    r.app.dismiss();
    r.app.open(r.host.invocation());
    assert!(r.app.take_field_paste(hidden).is_none());
    let selected = r.app.request_field_paste().unwrap();
    r.app.select(r.app.matching()[0]);
    assert!(!r.app.field_pending(selected));
    let cleared = r.app.request_field_paste().unwrap();
    r.app.clear();
    r.until(Session::primed);
    assert!(r.app.take_field_paste(cleared).is_none());
    assert!(r.app.request_field_paste().is_err());
    assert_eq!(r.host.0.reads.load(SeqCst), 1);
}

#[test]
fn panel_toggle_during_search_verification_does_not_fill_the_old_field() {
    let mut r = Rig::ready();
    let token = r.app.request_field_paste().unwrap();
    *r.host.0.close_during_generation.lock().unwrap() = Some(r.signal.clone());
    assert!(r.field_result(token).is_none());
    r.until(|a| !a.visible);
    assert!(r.app.query.is_empty());
    assert_eq!(r.host.0.reads.load(SeqCst), 1);
    assert_eq!(r.host.0.writes.load(SeqCst), 0);
}

#[test]
fn field_paste_is_rejected_outside_authorised_visible_history_search() {
    let mut r = Rig::ready();
    for screen in [
        Screen::Preview,
        Screen::Clear,
        Screen::Conflict,
        Screen::ConfirmReplace,
        Screen::Settings,
        Screen::Demo,
        Screen::Start,
    ] {
        r.app.screen = screen;
        assert!(r.app.request_field_paste().is_err());
    }
    r.app.show_demo();
    assert!(r.app.request_field_paste().is_err());
    r.app.dismiss();
    assert!(r.app.request_field_paste().is_err());
    r.app.open(r.host.invocation());
    r.app.set_recording(Recording::Paused);
    assert!(r.app.request_field_paste().is_err());
    r.app.set_recording(Recording::On);
    r.until(Session::primed);
    assert_eq!(r.app.count(), 1);
    // Resuming built a baseline without capturing anything. It does not
    // grant permission to reuse a row from a previous consent interval.
    assert!(r.app.request_field_paste().is_err());
    r.app.set_recording(Recording::Off);
    assert!(r.app.request_field_paste().is_err());
    assert_eq!(r.host.0.reads.load(SeqCst), 1);
}

#[test]
fn field_paste_checks_metadata_again_without_reopening_the_body() {
    let mut r = Rig::ready();
    for source in [Origin::Verified("Other".into()), Origin::Unknown] {
        *r.host.0.source.lock().unwrap() = Some(source);
        let token = r.app.request_field_paste().unwrap();
        assert!(r.field_result(token).is_none());
    }
    *r.host.0.source.lock().unwrap() = None;
    r.host.0.sensitive.store(true, SeqCst);
    let sensitive = r.app.request_field_paste().unwrap();
    assert!(r.field_result(sensitive).is_none());
    r.host.0.sensitive.store(false, SeqCst);
    r.host.0.contents.lock().unwrap().1 = true;
    let own = r.app.request_field_paste().unwrap();
    assert!(r.field_result(own).is_none());
    assert_eq!(r.host.0.reads.load(SeqCst), 1);
    assert_eq!(r.host.0.writes.load(SeqCst), 0);
}

#[test]
fn field_paste_accepts_a_foreground_hint_change_but_honours_inferred_exclusions() {
    let mut r = Rig::ready();
    r.app.set_policy(Policy {
        excluded: vec!["Vault".into()],
        ..Policy::default()
    });
    r.until(Session::primed);
    *r.host.0.source.lock().unwrap() = Some(Origin::Inferred("Editor".into()));
    r.external("new".into());
    // The panel is now frontmost. A different hint alone does not change
    // the approved generation, but a newly denied app must still block it.
    *r.host.0.source.lock().unwrap() = Some(Origin::Inferred("Cliploom".into()));
    let token = r.app.request_field_paste().unwrap();
    assert!(r.field_result(token).as_deref() == Some("new"));
    *r.host.0.source.lock().unwrap() = Some(Origin::Inferred("Test Vault".into()));
    let token = r.app.request_field_paste().unwrap();
    assert!(r.field_result(token).is_none());
    assert_eq!(r.host.0.reads.load(SeqCst), 2);
}

#[test]
fn field_paste_rechecks_generation_at_the_instant_of_use() {
    let mut r = Rig::ready();
    let token = r.app.request_field_paste().unwrap();
    r.host.0.change_at_use.store(true, SeqCst);
    assert!(r.field_result(token).is_none());
    assert!(!r.host.0.change_at_use.load(SeqCst));
    assert!(!r.app.field_pending(token));
    assert_eq!(r.host.0.reads.load(SeqCst), 1);
}

#[test]
fn field_paste_cannot_outrun_a_pending_stop_signal_or_os_revocation() {
    for ev in [
        NativeEvent::Lock,
        NativeEvent::TogglePause,
        NativeEvent::Quit,
    ] {
        let mut r = Rig::ready();
        let token = r.app.request_field_paste().unwrap();
        (r.signal)(ev);
        assert!(!r.app.field_pending(token));
        assert!(r.app.take_field_paste(token).is_none());
        assert!(r.app.request_field_paste().is_err());
        r.app.pump();
        assert!(r.app.take_field_paste(token).is_none());
        assert_eq!(r.host.0.reads.load(SeqCst), 1);
    }
    let mut r = Rig::ready();
    *r.host.0.capture_fault.lock().unwrap() = Some(Fault::ReadDenied);
    if let Ok(token) = r.app.request_field_paste() {
        assert!(r.field_result(token).is_none());
    }
    r.until(|s| s.recording == Recording::Paused);
    assert_eq!(r.app.capture_issue, Some(Fault::ReadDenied));
    assert_eq!(r.host.0.reads.load(SeqCst), 1);
}

#[test]
fn field_paste_expires_even_if_the_ui_could_not_consume_the_wakeup() {
    let mut r = Rig::ready();
    let token = r.app.request_field_paste().unwrap();
    // Let the real ticket deadline pass. Do not assume a particular
    // ordering between the wakeup, the clock and the worker.
    wait_out_io_limit();
    assert!(!r.app.field_pending(token));
    assert!(r.app.take_field_paste(token).is_none());
    r.app.pump();
    assert!(r.app.take_field_paste(token).is_none());
    assert_eq!(r.host.0.reads.load(SeqCst), 1);
}

#[test]
fn field_paste_expires_inside_the_final_system_generation_check() {
    let mut r = Rig::ready();
    let token = r.app.request_field_paste().unwrap();
    // The proof arrives in time, but the system's synchronous generation
    // query returns the same value only after the field ticket has expired.
    r.host.0.delay_generation.store(true, SeqCst);
    let result = r.field_result(token);
    assert!(!r.host.0.delay_generation.load(SeqCst));
    assert!(
        result.is_none(),
        "late system proof filled the search field"
    );
    assert!(!r.app.field_pending(token));
    assert_eq!(r.host.0.reads.load(SeqCst), 1);
    assert_eq!(r.host.0.writes.load(SeqCst), 0);
    assert_eq!(r.host.0.sends.load(SeqCst), 0);
}

#[test]
fn field_paste_requires_a_live_platform_generation() {
    let mut r = Rig::ready();
    let token = r.app.request_field_paste().unwrap();
    r.host.0.generation_unavailable.store(true, SeqCst);
    assert!(r.field_result(token).is_none());
    assert_eq!(r.host.0.reads.load(SeqCst), 1);
}

#[test]
fn field_checks_do_not_trigger_an_early_capture_on_a_cache_miss() {
    use cliploom::{
        engine::Observation,
        runtime::{Events, Message, ReadCommand, Watch, Workers},
    };
    let d = Device::default();
    *d.0.contents.lock().unwrap() = (1, false);
    let (ready, held) = mpsc::channel();
    let (release, resume) = mpsc::channel();
    *d.0.hold_metadata.lock().unwrap() = Some((ready, resume));
    let events = Events::new(cpui::Waker::new(|| {}));
    let lease = events.signals.epoch.lease();
    let w = Workers::spawn(d.clipboard(), events, None).unwrap();
    let recv = || w.messages.recv_timeout(WAIT).unwrap();
    w.configure(Some(Watch {
        policy: Policy::default(),
        lease: lease.clone(),
    }));
    // Freeze the baseline after generation 1 has been observed. Put two
    // field requests ahead of the next notification or periodic poll.
    held.recv_timeout(WAIT).unwrap();
    *d.0.contents.lock().unwrap() = (2, false);
    for token in [61, 62] {
        w.read(ReadCommand::CheckField(token, lease.clone()))
            .unwrap();
    }
    release.send(()).unwrap();
    assert!(matches!(
        recv(),
        Message::Observed(_, Ok(Observation::Baseline(1)))
    ));
    for token in [61, 62] {
        // The second proof is a FIFO barrier. A read induced by the first
        // request would have put a Captured result between the two proofs.
        assert!(matches!(recv(), Message::FieldProof(id, Ok(header))
            if id == token && header.generation == 2));
    }
    (w.signals.native)(NativeEvent::Changed);
    assert!(matches!(
        recv(),
        Message::Observed(_, Ok(Observation::Captured(2, _)))
    ));
    assert_eq!(d.0.reads.load(SeqCst), 1);
    assert_eq!(d.0.writes.load(SeqCst), 0);
}

#[test]
fn system_send_permission_does_not_opt_the_app_in_to_target_capture() {
    let mut app = Session::<Device>::start(cpui::Waker::new(|| {}), None).unwrap();
    let (host, _) = STARTED.take().unwrap();
    assert!(host.send_available());
    let inspecting = || host.0.allow_target_inspection.load(SeqCst);
    assert!(!inspecting());
    app.set_recording(Recording::On);
    assert!(!inspecting());
    app.set_send(true);
    assert!(inspecting());
    app.set_send(false);
    assert!(!inspecting());
    app.set_send(true);
    app.set_recording(Recording::Off);
    assert!(!inspecting());
}

#[test]
fn losing_the_last_entry_point_while_locked_only_reopens_after_unlock() {
    let mut r = Rig::ready();
    r.app.set_binding(Binding::Panel, None).unwrap();
    assert!(r.app.can_hide());
    r.app.query = "before lock".into();
    r.host.0.tray_missing.store(true, SeqCst);
    assert!(!r.app.can_hide());
    (r.signal)(NativeEvent::Lock);
    r.app.pump();
    assert!(!r.app.visible && !r.app.quit);
    assert_eq!(r.app.count(), 0);

    (r.signal)(NativeEvent::Unlock);
    r.app.pump();
    assert!(r.app.visible && !r.app.quit);
    assert!(!r.app.can_hide() && r.app.target_name().is_none());
    assert_eq!(r.app.screen, Screen::Recovery);
    assert!(r.app.matching().is_empty() && r.app.selected.ready().is_none());
    assert!(r.app.query.is_empty() && r.app.selected.ready().is_none());
    assert!(!r.app.request_hide());
    assert!(r.app.visible && !r.app.quit);
    assert_eq!(r.host.0.writes.load(SeqCst), 0);
    assert_eq!(r.host.0.sends.load(SeqCst), 0);
}

#[test]
fn only_a_dismissed_key_panel_yields_once_after_the_native_hide() {
    let mut r = Rig::ready();
    r.host.0.key_panel.store(true, SeqCst);
    r.app.settle_panel_activation(true);
    assert!(r.app.request_hide());
    r.app.settle_panel_activation(true);
    assert_eq!(r.host.0.yielded.load(SeqCst), 0);
    r.app.settle_panel_activation(false);
    r.app.settle_panel_activation(false);
    assert_eq!(r.host.0.yielded.load(SeqCst), 1);
    assert_eq!(r.host.0.restores.load(SeqCst), 0);
    assert_eq!(r.host.0.sends.load(SeqCst), 0);
    assert_eq!(r.host.0.writes.load(SeqCst), 0);
}

#[test]
fn unfocused_reopened_and_locked_panels_leave_activation_alone() {
    let mut r = Rig::ready();
    assert!(r.app.request_hide());
    r.app.settle_panel_activation(true);
    r.app.settle_panel_activation(false);
    r.host.0.key_panel.store(true, SeqCst);
    r.app.open(Invocation::default());
    assert!(r.app.request_hide());
    r.app.settle_panel_activation(true);
    r.app.native_event(NativeEvent::Show);
    r.app.settle_panel_activation(false);
    assert!(r.app.visible);
    assert!(r.app.request_hide());
    r.app.settle_panel_activation(true);
    r.app.native_event(NativeEvent::Lock);
    r.app.native_event(NativeEvent::Unlock);
    r.app.settle_panel_activation(false);
    assert_eq!(r.host.0.yielded.load(SeqCst), 0);
}

#[test]
fn a_slow_copy_yields_but_a_paste_keeps_its_own_handoff() {
    for intent in [Intent::Copy, Intent::Paste] {
        let mut r = Rig::ready();
        r.host.0.key_panel.store(true, SeqCst);
        let release = r.submit_and_hold(intent);
        if intent == Intent::Copy {
            assert!(r.app.request_hide());
        }
        assert!(r.app.busy() && !r.app.visible);
        r.app.settle_panel_activation(true);
        assert!(r.app.take_reset());
        r.app.settle_panel_activation(false);
        let expected = usize::from(intent == Intent::Copy);
        assert_eq!(r.host.0.yielded.load(SeqCst), expected);
        release.send(()).unwrap();
        r.until(|app| !app.busy());
        r.app.settle_panel_activation(false);
        assert_eq!(r.host.0.yielded.load(SeqCst), expected);
        assert_eq!(r.host.0.sends.load(SeqCst), usize::from(intent.sends()));
    }
}

#[test]
fn dismiss_while_confirmation_is_held_never_yields_to_the_previous_app() {
    for by_panel_key in [false, true] {
        let mut r = Rig::ready();
        r.host.0.key_panel.store(true, SeqCst);
        r.host.0.confirmation_held.store(true, SeqCst);
        let key = r.app.selected.ready().unwrap();
        r.app.submit(Intent::Paste, key).unwrap();
        assert!(r.app.busy() && r.app.visible);
        if by_panel_key {
            r.app
                .native_event(NativeEvent::Panel(Invocation::default()));
        } else {
            assert!(r.app.request_hide());
        }
        assert!(!r.app.visible && !r.app.busy());
        r.app.settle_panel_activation(true);
        r.app.take_reset();
        r.app.settle_panel_activation(false);
        r.host.0.confirmation_held.store(false, SeqCst);
        r.app.pump();
        r.app.settle_panel_activation(false);
        assert_eq!(r.host.0.yielded.load(SeqCst), 0);
        assert_eq!(r.host.0.restores.load(SeqCst), 0);
        assert_eq!(r.host.0.writes.load(SeqCst), 0);
        assert_eq!(r.host.0.sends.load(SeqCst), 0);
    }
}

#[test]
fn lock_and_unlock_before_the_native_hide_do_not_yield() {
    let mut r = Rig::ready();
    r.host.0.key_panel.store(true, SeqCst);
    r.app.native_event(NativeEvent::Lock);
    r.app.native_event(NativeEvent::Unlock);
    r.app.settle_panel_activation(true);
    r.app.take_reset();
    r.app.settle_panel_activation(false);
    assert_eq!(r.host.0.yielded.load(SeqCst), 0);
}

#[test]
fn losing_the_last_entry_point_while_hidden_raises_a_fresh_targetless_panel() {
    let mut r = Rig::ready();
    r.app.set_binding(Binding::Panel, None).unwrap();
    assert!(r.app.can_hide());
    r.app.query = "before hide".into();
    assert!(r.app.request_hide());
    assert!(!r.app.visible);
    r.host.0.tray_missing.store(true, SeqCst);
    r.app.pump();
    assert!(r.app.visible && !r.app.quit);
    assert!(!r.app.can_hide() && r.app.target_name().is_none());
    assert_eq!(r.app.screen, Screen::Recovery);
    assert!(r.app.matching().is_empty() && r.app.selected.ready().is_none());
    assert!(r.app.query.is_empty());
    assert_eq!(r.app.count(), 1);
    assert!(!r.app.request_hide());
    assert!(r.app.visible && !r.app.quit);
    r.app.set_binding(Binding::Panel, Some(Key::V)).unwrap();
    assert!(r.app.request_hide());
    r.app.pump();
    assert!(!r.app.visible && !r.app.quit);
    assert_eq!(r.host.0.reads.load(SeqCst), 1);
    assert_eq!(r.host.0.writes.load(SeqCst), 0);
    assert_eq!(r.host.0.sends.load(SeqCst), 0);
}

#[test]
fn native_hide_is_idempotent_and_reopen_never_restores_a_target_or_search() {
    let mut r = Rig::ready();
    r.app.query = "synthetic".into();
    r.app.apply_filter();
    let token = r.app.request_field_paste().unwrap();
    (r.signal)(NativeEvent::Hide);
    (r.signal)(NativeEvent::Hide);
    r.until(|a| !a.visible);
    assert!(r.app.query.is_empty() && r.app.selected.ready().is_none());
    assert!(r.app.take_field_paste(token).is_none());
    (r.signal)(NativeEvent::Show);
    r.until(|a| a.visible && a.anchor_ready());
    assert!(r.app.target_name().is_none());
    assert!(r.app.query.is_empty());
    assert_eq!(r.app.count(), 1);
    assert!(r.app.primed());
    assert_eq!(r.host.0.reads.load(SeqCst), 1);
}

#[test]
fn an_external_hide_must_not_be_lost_behind_duplicate_show_requests() {
    let mut r = Rig::ready();
    r.app.query = "synthetic".into();
    for _ in 0..10 {
        (r.signal)(NativeEvent::Show);
    }
    (r.signal)(NativeEvent::Hide);
    r.app.pump();
    assert!(!r.app.visible && r.app.query.is_empty());
    assert!(r.app.primed());
}

#[test]
fn display_reconfiguration_revokes_the_old_target_selection_and_field_proof() {
    let mut r = Rig::ready();
    let selection = r.app.selected.ready().unwrap();
    let paste = r.app.request_field_paste().unwrap();
    r.app.display_changed();
    assert!(!r.app.target_available());
    assert!(!r.app.field_pending(paste));
    assert!(r.app.take_field_paste(paste).is_none());
    assert!(r.app.submit(Intent::Paste, selection).is_err());
    assert!(r.app.submit(Intent::Copy, selection).is_err());
    assert_eq!(r.host.0.writes.load(SeqCst), 0);
    assert_eq!(r.host.0.sends.load(SeqCst), 0);
    assert_eq!(r.app.count(), 1);
}

#[test]
fn same_batch_hide_and_show_still_require_scrubbing_before_raising_the_window() {
    let mut r = Rig::ready();
    let _ = r.app.take_reset();
    r.app.query = "synthetic".into();
    r.app.apply_filter();
    let token = r.app.request_field_paste().unwrap();
    let scope = r.app.scope;
    (r.signal)(NativeEvent::Hide);
    (r.signal)(NativeEvent::Show);
    assert!(r.app.take_field_paste(token).is_none());
    assert!(r.app.request_field_paste().is_err());
    r.until(|s| s.scope != scope && s.visible && s.anchor_ready());
    assert!(r.app.take_reset());
    assert!(!r.app.take_reset());
    assert!(r.app.query.is_empty() && r.app.target_name().is_none());
    assert!(!r.app.field_pending(token));
    assert!(r.app.primed());
    assert_eq!(r.app.count(), 1);
    assert_eq!(r.host.0.reads.load(SeqCst), 1);
}

#[test]
fn a_pause_and_unlock_in_the_same_batch_cannot_displace_hide() {
    let mut r = Rig::ready();
    let _ = r.app.take_reset();
    r.app.query = "synthetic".into();
    r.app.apply_filter();
    let token = r.app.request_field_paste().unwrap();
    for ev in [
        NativeEvent::Hide,
        NativeEvent::TogglePause,
        NativeEvent::Unlock,
    ] {
        (r.signal)(ev);
    }
    r.until(|s| s.recording == Recording::Paused && !s.visible);
    assert!(r.app.take_reset());
    assert!(!r.app.primed() && r.app.direct_key.is_none());
    assert!(r.app.query.is_empty() && r.app.target_name().is_none());
    assert!(r.app.take_field_paste(token).is_none());
    r.app.native_event(NativeEvent::Show);
    assert!(r.app.visible && r.app.query.is_empty());
    assert_eq!(r.app.count(), 1);
    assert!(r.app.request_field_paste().is_err());
    assert_eq!(r.host.0.reads.load(SeqCst), 1);
}

#[test]
fn menu_quit_and_system_quit_both_preempt_a_delayed_dispatch() {
    for via_menu in [true, false] {
        let mut r = Rig::ready();
        let release = r.submit_and_hold(Intent::Paste);
        let lease = r.app.epoch().lease();
        (r.signal)(NativeEvent::Hide);
        (r.signal)(NativeEvent::Show);
        if via_menu {
            (r.signal)(NativeEvent::Quit);
        } else {
            // The system-quit delegate calls Session::stop directly.
            r.app.stop();
        }
        assert!(!lease.valid());
        r.app.pump();
        assert!(r.app.quit && !r.app.visible && !r.app.busy());
        assert!(!r.host.0.allow_target_inspection.load(SeqCst));
        release.send(()).unwrap();
        r.app.native_event(NativeEvent::Show);
        r.app.pump();
        assert!(r.app.quit && !r.app.visible && r.app.target_name().is_none());
        assert_eq!(r.host.0.sends.load(SeqCst), 0);
        assert_eq!(r.host.0.writes.load(SeqCst), 1);
    }
}

#[test]
fn stale_settings_callbacks_cannot_restart_platform_access_after_quit() {
    let mut r = Rig::ready();
    r.app.stop();
    r.app.set_send(true);
    r.app.open(r.host.invocation());
    assert!(!r.host.0.allow_target_inspection.load(SeqCst));
    assert!(r.app.set_binding(Binding::Panel, Some(Key::J)).is_err());
    assert!(r.app.quit && !r.app.visible && !r.app.send_enabled);
    assert!(r.app.target_name().is_none());
}

#[test]
fn idle_send_permission_loss_unbinds_direct_until_the_user_binds_it_again() {
    let mut r = Rig::ready();
    let choice = r.app.selected.ready().unwrap();
    assert!(r.app.visible && !r.app.busy());
    assert!(r.host.0.direct_bound.load(SeqCst));
    r.host.0.authorized.store(false, SeqCst);
    r.app.pump();
    assert!(!r.host.0.direct_bound.load(SeqCst));
    assert!(r.app.direct_key.is_none() && r.app.target_name().is_none());
    assert!(r.app.message.is_some_and(|m| m.contains("权限")));
    assert!(r.app.set_binding(Binding::Direct, Some(Key::B)).is_err());
    assert!(r.app.primed() && r.app.count() == 1);

    r.host.0.authorized.store(true, SeqCst);
    r.app.pump();
    assert!(r.app.direct_key.is_none() && r.app.target_name().is_none());
    assert!(!r.host.0.direct_bound.load(SeqCst));
    assert!(r.app.submit(Intent::Paste, choice).is_err());
    r.app.dismiss();
    r.app.native_event(NativeEvent::Direct(r.host.invocation()));
    assert!(!r.app.busy());
    assert_eq!(r.host.0.reads.load(SeqCst), 1);
    assert_eq!(r.host.0.writes.load(SeqCst), 0);
    assert_eq!(r.host.0.sends.load(SeqCst), 0);

    r.app.set_binding(Binding::Direct, Some(Key::J)).unwrap();
    assert!(r.host.0.direct_bound.load(SeqCst));
    assert_eq!(r.app.direct_key, Some(Key::J));
}

#[test]
fn a_single_observed_permission_loss_unbinds_and_retires_the_pending_paste_together() {
    let mut r = Rig::ready();
    let old = r.app.selected.ready().unwrap();
    r.host.0.confirmation_held.store(true, SeqCst);
    r.app.submit(Intent::Paste, old).unwrap();
    assert!(r.app.busy() && r.app.target_available());
    assert!(r.host.0.direct_bound.load(SeqCst));
    // The first check in pump sees a denial. Every subsequent check would
    // already succeed, including another check in this very same frame.
    r.host.0.deny_send_once.store(true, SeqCst);
    r.app.pump();
    assert!(!r.host.0.deny_send_once.load(SeqCst));
    assert!(!r.host.0.direct_bound.load(SeqCst));
    assert!(r.app.direct_key.is_none() && r.app.target_name().is_none());
    assert!(r.app.visible && !r.app.busy());
    r.host.0.confirmation_held.store(false, SeqCst);
    r.app.pump();
    assert!(r.app.submit(Intent::Paste, old).is_err());
    assert_eq!(r.host.0.restores.load(SeqCst), 0);
    assert_eq!(r.host.0.writes.load(SeqCst), 0);
    assert_eq!(r.host.0.sends.load(SeqCst), 0);
}

#[test]
fn returning_from_preview_while_confirm_is_held_cancels_even_after_release() {
    let mut r = Rig::ready();
    r.app.screen = Screen::Preview;
    let old = r.app.selected.ready().unwrap();
    r.host.0.confirmation_held.store(true, SeqCst);
    r.app.submit(Intent::Paste, old).unwrap();
    assert!(r.app.busy() && r.app.visible);
    // The lower Back button navigates straight to cards, without Escape.
    r.app.cards();
    assert_eq!(r.app.screen, Screen::Cards);
    assert!(!r.app.busy() && !r.app.target_available());
    r.host.0.confirmation_held.store(false, SeqCst);
    r.app.pump();
    assert!(r.app.visible && r.app.primed());
    assert!(r.app.submit(Intent::Paste, old).is_err());
    assert_eq!(r.host.0.restores.load(SeqCst), 0);
    assert_eq!(r.host.0.writes.load(SeqCst), 0);
    assert_eq!(r.host.0.sends.load(SeqCst), 0);
}

#[test]
fn permission_loss_while_holding_confirm_is_reported_in_the_visible_panel() {
    let mut r = Rig::ready();
    let selection = r.app.selected.ready().unwrap();
    r.host.0.confirmation_held.store(true, SeqCst);
    r.app.submit(Intent::Paste, selection).unwrap();
    assert!(r.app.visible && r.app.busy());
    let waiting = r.app.message;
    assert_eq!(r.host.0.restores.load(SeqCst), 0);

    r.host.0.authorized.store(false, SeqCst);
    r.app.pump();
    assert!(r.app.visible && !r.app.busy());
    assert_eq!(r.app.last_receipt, None);
    assert_ne!(r.app.message, waiting);
    assert!(r.app.message.is_some_and(|m| m.contains("权限")));
    assert!(r.app.target_name().is_none());

    r.host.0.authorized.store(true, SeqCst);
    r.host.0.confirmation_held.store(false, SeqCst);
    r.app.pump();
    assert!(r.app.submit(Intent::Paste, selection).is_err());
    assert_eq!(r.host.0.restores.load(SeqCst), 0);
    assert_eq!(r.host.0.writes.load(SeqCst), 0);
    assert_eq!(r.host.0.sends.load(SeqCst), 0);
}

#[test]
fn slow_provider_pauses_before_return_and_resume_skips_the_blocked_copy() {
    let mut r = Rig::ready();
    let old = r.app.epoch().lease();
    let selected = r.app.selected.ready().unwrap();
    let since = Instant::now();
    let release = r.block_capture(false);
    r.until(|s| s.recording == Recording::Paused);
    assert!(since.elapsed() >= IO_LIMIT);
    assert!(!old.valid() && !r.app.primed());
    assert_eq!(r.app.capture_issue, Some(Fault::ReadStalled));
    assert_eq!(r.app.message, Some(Fault::ReadStalled.message()));
    assert!(r.app.direct_key.is_none() && r.app.target_name().is_none());
    assert!(r.app.submit(Intent::Paste, selected).is_err());
    assert_eq!(r.app.count(), 1);
    assert_eq!(r.host.0.reads.load(SeqCst), 2);

    // The provider is still inside read(). Resume cannot reuse its bytes,
    // even when several notifications have queued for the same generation.
    for _ in 0..6 {
        (r.signal)(NativeEvent::Changed);
    }
    r.app.set_recording(Recording::On);
    assert!(!r.app.primed());
    release.send(()).unwrap();
    r.until(Session::primed);
    assert_eq!(r.app.count(), 1);
    assert_eq!(r.app.capture_issue, None);
    assert!(r.app.target_name().is_none());
    assert_eq!(r.host.0.reads.load(SeqCst), 2);
    r.external("after manual resume".into());
    assert_eq!(r.app.count(), 2);
    assert_eq!(r.host.0.reads.load(SeqCst), 3);
    assert_eq!(r.host.0.writes.load(SeqCst), 0);
    assert_eq!(r.host.0.sends.load(SeqCst), 0);
}

#[test]
fn slow_provider_metadata_is_stopped_before_fetching_the_first_format() {
    let mut r = Rig::ready();
    r.host.0.generation_unavailable.store(true, SeqCst);
    let release = r.block_capture(true);
    let checks = r.host.0.generation_checks.load(SeqCst);
    let headers = r.host.0.headers.load(SeqCst);
    r.until(|s| s.recording == Recording::Paused);
    assert_eq!(r.app.capture_issue, Some(Fault::ReadStalled));
    assert_eq!(r.app.message, Some(Fault::ReadStalled.message()));
    assert!(r.app.direct_key.is_none() && r.app.target_name().is_none());
    assert!(!r.app.anchor_ready() && r.app.selected.ready().is_none());
    assert_eq!(r.host.0.generation_checks.load(SeqCst), checks);
    // The explicit refresh is a FIFO barrier. Neither the pause nor the
    // delayed reply may queue an automatic inspection ahead of this one.
    r.app.refresh();
    release.send(()).unwrap();
    r.until(Session::anchor_ready);
    assert_eq!(r.host.0.headers.load(SeqCst), headers + 1);
    assert_eq!(r.app.recording, Recording::Paused);
    assert_eq!(r.app.capture_issue, Some(Fault::ReadStalled));
    r.host.0.generation_unavailable.store(false, SeqCst);
    r.app.set_recording(Recording::On);
    r.until(Session::primed);
    assert_eq!(r.app.count(), 1);
    assert_eq!(r.host.0.reads.load(SeqCst), 1);
}

#[test]
fn slow_provider_hidden_direct_cannot_write_or_send_after_a_manual_resume() {
    let mut r = Rig::ready();
    r.app.dismiss();
    let (entered, waiting) = mpsc::channel();
    let (release, resume) = mpsc::channel();
    *r.host.0.hold_body.lock().unwrap() = Some((entered, resume));
    // The monitor has already observed this generation. Only the explicit
    // direct command can enter another body read.
    r.app.native_event(NativeEvent::Direct(r.host.invocation()));
    waiting.recv_timeout(WAIT).unwrap();
    assert!(!r.app.visible && r.app.busy());
    r.until(|s| s.recording == Recording::Paused);
    assert!(!r.app.visible && !r.app.busy());
    assert_eq!(r.app.capture_issue, Some(Fault::ReadStalled));
    assert_eq!(r.app.message, Some(Fault::ReadStalled.message()));
    assert!(r.app.direct_key.is_none() && r.app.target_name().is_none());
    r.app.set_recording(Recording::On);
    release.send(()).unwrap();
    r.until(Session::primed);
    assert!(!r.app.visible && !r.app.busy());
    assert_eq!(r.app.capture_issue, None);
    assert_eq!(r.app.count(), 1);
    assert_eq!(r.host.0.reads.load(SeqCst), 2);
    assert_eq!(r.host.0.writes.load(SeqCst), 0);
    assert_eq!(r.host.0.sends.load(SeqCst), 0);
}

fn wait_for_revocation(old: &Lease) {
    // Leave the UI queue untouched. The watchdog must revoke its own lease
    // while the provider and the main event loop are both unavailable.
    let end = Instant::now() + WAIT;
    while old.valid() {
        let now = Instant::now();
        assert!(now < end, "reader did not invalidate the old permission");
        thread::park_timeout(end - now);
    }
}

fn queued_pause(fault: Fault) -> Rig {
    let r = Rig::ready();
    let old = r.app.epoch().lease();
    *r.host.0.capture_fault.lock().unwrap() = Some(fault);
    (r.signal)(NativeEvent::Changed);
    wait_for_revocation(&old);
    // Remove the external condition before the UI wakes. A mistaken restart
    // will now succeed, so a second fault cannot conceal a missed pause.
    *r.host.0.capture_fault.lock().unwrap() = None;
    assert_eq!(r.app.recording, Recording::On);
    assert!(!r.app.primed());
    r
}

fn verify_pause(r: &mut Rig, fault: Fault) {
    r.until(|s| s.primed() || s.recording == Recording::Paused);
    assert_eq!(r.app.recording, Recording::Paused);
    assert_eq!(r.app.capture_issue, Some(fault));
    assert!(r.app.direct_key.is_none() && r.app.target_name().is_none());
    assert_eq!(r.host.0.reads.load(SeqCst), 1);
    assert_eq!(r.host.0.writes.load(SeqCst), 0);
    assert_eq!(r.host.0.sends.load(SeqCst), 0);
}

#[test]
fn queued_pause_survives_switching_send_permissions() {
    let mut r = queued_pause(Fault::ReadStalled);
    r.app.set_send(false);
    verify_pause(&mut r, Fault::ReadStalled);
    assert!(!r.app.send_enabled);
    assert_eq!(r.app.count(), 1);
}

#[test]
fn queued_pause_survives_a_new_privacy_policy_and_generation() {
    let mut r = queued_pause(Fault::ReadDenied);
    *r.host.0.contents.lock().unwrap() = (3, false);
    (r.signal)(NativeEvent::Changed);
    r.app.set_policy(Policy {
        mask: Some("synthetic".into()),
        ..Default::default()
    });
    verify_pause(&mut r, Fault::ReadDenied);
    assert_eq!(r.app.count(), 0);
    r.app.set_recording(Recording::On);
    r.until(Session::primed);
    assert_eq!(r.app.count(), 0);
    r.external("synthetic next".into());
    assert_eq!(r.host.0.reads.load(SeqCst), 2);
}

#[test]
fn queued_pause_survives_lock_and_unlock_before_the_ui_wakes() {
    let mut r = queued_pause(Fault::ReadStalled);
    (r.signal)(NativeEvent::Lock);
    (r.signal)(NativeEvent::Unlock);
    verify_pause(&mut r, Fault::ReadStalled);
    // On a loaded machine the first pump may have yielded after Lock.
    r.app.pump();
    assert_eq!(r.app.recording, Recording::Paused);
    assert!(r.app.count() == 0 && !r.app.visible);
    r.app.set_recording(Recording::On);
    r.until(Session::primed);
    assert_eq!(r.app.capture_issue, None);
    assert_eq!(r.app.count(), 0);
}

#[test]
fn queued_pause_is_not_inverted_by_a_tray_pause_already_in_flight() {
    let mut r = queued_pause(Fault::ReadDenied);
    (r.signal)(NativeEvent::TogglePause);
    r.app.pump();
    assert_eq!(r.app.recording, Recording::Paused);
    assert!(!r.app.primed() && r.app.direct_key.is_none());
    assert_eq!(r.host.0.reads.load(SeqCst), 1);
}

#[test]
fn revocation_during_direct_preflight_cannot_rebind_to_a_later_epoch() {
    let mut r = Rig::ready();
    r.app.dismiss();
    let epoch = r.app.epoch();
    let initial = epoch.lease();
    // Simulate the reader revoking its watch between the UI's baseline
    // check and the actual ticket construction. OS send permission remains.
    *r.host.0.revoke_at_send_check.lock().unwrap() = Some(epoch);
    r.app.native_event(NativeEvent::Direct(r.host.invocation()));
    assert!(!initial.valid());
    assert!(!r.app.busy(), "direct picked up an unprimed replacement");
    assert!(!r.app.primed());
    assert_eq!(r.host.0.reads.load(SeqCst), 1);
    assert_eq!(r.host.0.writes.load(SeqCst), 0);
    assert_eq!(r.host.0.sends.load(SeqCst), 0);
}

#[test]
fn revocation_during_panel_preflight_cannot_restore_or_issue_a_fresh_paste() {
    let mut r = Rig::ready();
    let selected = r.app.selected.ready().unwrap();
    let epoch = r.app.epoch();
    let initial = epoch.lease();
    *r.host.0.revoke_at_send_check.lock().unwrap() = Some(epoch);
    let _ = r.app.submit(Intent::Paste, selected);
    assert!(!initial.valid());
    assert_eq!(r.host.0.restores.load(SeqCst), 0);
    assert!(!r.app.busy() && r.app.visible);
    assert_eq!(r.host.0.writes.load(SeqCst), 0);
    assert_eq!(r.host.0.sends.load(SeqCst), 0);
}

#[test]
fn slow_provider_revocation_blocks_a_new_direct_before_the_ui_pumps_the_pause() {
    let mut r = Rig::ready();
    r.app.dismiss();
    let old = r.app.epoch().lease();
    let release = r.block_capture(false);
    wait_for_revocation(&old);

    // The native inbox runs before worker messages. Stop between the direct
    // event and the pending pause to model a frame yielding at its UI budget.
    assert_eq!(r.app.recording, Recording::On);
    assert!(r.app.direct_key.is_some() && !r.app.visible);
    r.app.native_event(NativeEvent::Direct(r.host.invocation()));
    release.send(()).unwrap();
    assert!(
        !r.app.busy(),
        "a revoked watch issued a fresh direct ticket"
    );
    assert!(!r.app.primed());
    r.until(|s| s.recording == Recording::Paused);
    assert_eq!(r.app.capture_issue, Some(Fault::ReadStalled));
    r.app.set_recording(Recording::On);
    r.until(Session::primed);
    assert_eq!(r.host.0.reads.load(SeqCst), 2);
    assert_eq!(r.host.0.writes.load(SeqCst), 0);
    assert_eq!(r.host.0.sends.load(SeqCst), 0);
}

#[test]
fn slow_provider_clearing_history_before_the_pause_is_pumped_cannot_resume_recording() {
    let mut r = Rig::ready();
    let old = r.app.epoch().lease();
    let release = r.block_capture(false);
    wait_for_revocation(&old);
    // Changing the historical data must not grant fresh monitoring consent.
    r.app.clear();
    release.send(()).unwrap();
    r.until(|s| s.primed() || s.recording == Recording::Paused);
    assert_eq!(r.app.recording, Recording::Paused);
    assert_eq!(r.app.capture_issue, Some(Fault::ReadStalled));
    assert!(r.app.direct_key.is_none() && r.app.target_name().is_none());
    assert_eq!(r.app.count(), 0);
    r.app.set_send(false);
    assert_eq!(r.app.recording, Recording::Paused);
    r.app.set_recording(Recording::On);
    r.until(Session::primed);
    assert_eq!(r.host.0.reads.load(SeqCst), 2);
    assert_eq!(r.app.count(), 0);
}

#[test]
fn slow_provider_timeout_queued_before_regrant_cannot_pause_the_new_lease() {
    let mut r = Rig::ready();
    let old = r.app.epoch().lease();
    let release = r.block_capture(false);
    wait_for_revocation(&old);
    assert!(r.app.request_field_paste().is_err());
    r.app.set_recording(Recording::Off);
    r.app.set_recording(Recording::On);
    let new = r.app.epoch().lease();
    r.app.pump();
    assert!(new.valid() && r.app.recording == Recording::On);
    release.send(()).unwrap();
    r.until(Session::primed);
    assert!(new.valid());
    assert_eq!(r.app.capture_issue, None);
    assert_eq!(r.app.count(), 0);
    r.external("fresh grant".into());
    assert_eq!(r.app.count(), 1);
    assert_eq!(r.host.0.reads.load(SeqCst), 3);
}

#[test]
fn slow_provider_revoked_before_the_deadline_cannot_borrow_a_replacement_lease() {
    let mut r = Rig::ready();
    let old = r.app.epoch().lease();
    let release = r.block_capture(false);
    r.app.set_recording(Recording::Off);
    r.app.set_recording(Recording::On);
    let new = r.app.epoch().lease();
    assert!(!old.valid() && new.valid());
    // The provider returns only after its real IO deadline. Both the clock
    // and the reader's completion check must ignore the superseded lease.
    wait_out_io_limit();
    release.send(()).unwrap();
    r.until(|s| s.primed() || s.recording == Recording::Paused);
    assert!(new.valid() && r.app.recording == Recording::On);
    assert_eq!(r.app.capture_issue, None);
    assert_eq!(r.app.count(), 0);
    r.external("current copy".into());
    assert_eq!(r.app.count(), 1);
    assert_eq!(r.host.0.reads.load(SeqCst), 3);
}

// Hold the first provider call for the full budget without a watchdog thread.
// This models a return between timer ticks. A later timer can discard the
// result but cannot undo a second provider call that has already begun.
fn after_metadata_deadline(read: impl FnOnce(Device) -> bool + Send + 'static) {
    let d = Device::default();
    *d.0.contents.lock().unwrap() = (2, false);
    let (entered, waiting) = mpsc::channel();
    let (release, resume) = mpsc::channel();
    *d.0.hold_metadata.lock().unwrap() = Some((entered, resume));
    let board = d.clone();
    let worker = thread::spawn(move || read(board));
    waiting.recv_timeout(WAIT).unwrap();
    wait_out_io_limit();
    release.send(()).unwrap();
    let refused = worker.join().unwrap();
    assert_eq!(
        d.0.reads.load(SeqCst),
        0,
        "late metadata started a body read"
    );
    assert!(refused, "late metadata was accepted");
}

#[test]
fn slow_provider_cannot_restart_the_capture_budget_after_metadata_returns() {
    use cliploom::engine::{Monitor, Observation};
    let seed = Device::default();
    *seed.0.contents.lock().unwrap() = (1, false);
    let mut monitor = Monitor::default();
    let lease = Epoch::default().lease();
    let policy = Policy::default();
    assert!(matches!(
        monitor.observe(&seed, &policy, &lease),
        Ok(Observation::Baseline(1))
    ));
    after_metadata_deadline(move |d| {
        matches!(
            monitor.observe(&d, &policy, &lease),
            Err(_) | Ok(Observation::Skipped(_, _))
        )
    });
}

#[test]
fn slow_provider_cannot_spend_the_remaining_paste_ticket_on_a_new_direct_read() {
    after_metadata_deadline(|d| {
        let permit: Permit = Arc::new(|| true);
        cliploom::engine::direct(&d, 2, &Policy::default(), &permit).is_err()
    });
}

#[test]
fn send_settings_require_an_explicit_visible_action_and_never_resume_recording() {
    let mut r = Rig::ready();
    let opened = || r.host.0.settings_opened.load(SeqCst);
    r.app.open_send_settings();
    r.app.set_recording(Recording::Paused);
    r.app.show_settings();
    r.app.open_send_settings();
    assert_eq!(opened(), 0);
    r.host.0.authorized.store(false, SeqCst);
    r.app.pump();
    let calls = r.host.0.reads.load(SeqCst);
    assert_eq!(opened(), 0);
    r.app.open_send_settings();
    assert_eq!(opened(), 1);
    assert!(!r.app.visible);
    assert!(r.app.direct_key.is_none());
    assert_eq!(r.app.recording, Recording::Paused);
    r.app.set_send(false);
    r.app.open_send_settings();
    r.app.dismiss();
    r.app.open_send_settings();
    assert_eq!(opened(), 1);
    assert_eq!(r.host.0.reads.load(SeqCst), calls);
    assert_eq!(r.host.0.writes.load(SeqCst), 0);
    assert_eq!(r.host.0.sends.load(SeqCst), 0);
}

#[test]
fn keep_the_settings_panel_when_launch_fails_or_there_is_no_way_back() {
    for launch_fails in [true, false] {
        let mut r = Rig::ready();
        r.app.show_settings();
        r.host.0.authorized.store(false, SeqCst);
        r.host.0.settings_unavailable.store(launch_fails, SeqCst);
        if !launch_fails {
            r.host.0.tray_missing.store(true, SeqCst);
            r.app.panel_key = None;
            assert!(!r.app.can_hide());
        }
        r.app.open_send_settings();
        assert_eq!(r.host.0.settings_opened.load(SeqCst), 1);
        assert!(r.app.visible);
        assert_eq!(r.app.screen, Screen::Settings);
        assert!(r.app.message.is_some());
    }
}
