//! Serial coordinator. All fields are owned by the main event loop, except
//! revocable permits and immutable worker input. No system body reads here.
mod capabilities;
pub use capabilities::{Availability, Capabilities, Capability};
mod actions;
pub use actions::ManualOutput;
mod clock;
mod compose;
mod details;
mod digits;
mod exit;
pub use compose::EDIT_LIMIT;
pub use digits::CardPaste;
mod library;
mod live;
mod mask;
mod once;
mod pictures;
mod prompt;
mod rules;
mod shortcuts;
mod templates;
use crate::{engine::*, instance::Instance, model::*, platform::*, runtime::*, wake::Wake};
use library::Local;
use std::{
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Screen {
    Start,
    Demo,
    Cards,
    Preview,
    Settings,
    Conflict,
    ConfirmReplace,
    ConfirmOnce,
    Clear,
    Recovery,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Recording {
    Off,
    On,
    Paused,
    /// Keep the library, but grant no clipboard access until a deliberate
    /// transition to recording or paused manual use.
    Stopped,
}

#[derive(PartialEq, Eq)]
enum Baseline {
    Pending,
    Empty,
    Versioned,
}

#[derive(Clone, Copy)]
enum Destination {
    Version(u64),
    Empty,
}

enum Step {
    AwaitPanelRelease(Arc<Payload>),
    AwaitDirectRelease,
    AwaitOnceRelease,
    AwaitOnceReturn,
    Read,
    Focus(Option<Arc<Payload>>),
    Write,
}
struct Operation {
    ticket: Ticket,
    step: Step,
    source: Option<u64>,
    // Some(None) explicitly retires an older reusable command when an
    // occurrence-specific manual edit cannot be turned into a rule.
    reusable: Option<Option<crate::rules::Spec>>,
    detached: bool,
}
// A one-shot UI effect. Cancelling it never cancels, retries or changes a write.
enum CopyDismissal {
    Submitted { panel: u64, screen: Screen },
    Ready { generation: u64, valid: Permit },
    Feedback { generation: u64, valid: Permit },
}
struct FieldPaste {
    token: u64,
    generation: u64,
    entry: u64,
    deadline: Instant,
    lease: Lease,
    proof: Option<Meta>,
    text: Option<String>,
}
struct Conflict {
    key: ViewKey,
    observed: Option<u64>,
    deadline: Instant,
    recheck_at: Instant,
}

pub struct Session<H: Host> {
    host: Option<H>,
    workers: Workers,
    clock: clock::Clock,
    pub screen: Screen,
    pub visible: bool,
    pub quit: bool,
    pub recording: Recording,
    pub panel_key: Option<Key>,
    key_capture: Option<shortcuts::Capture>,
    pub direct_key: Option<Key>,
    pub send_enabled: bool,
    pub policy: Policy,
    mask_reset_required: bool,
    mask_check: Option<mask::Pending>,
    pub message: Option<&'static str>,
    pub last_receipt: Option<Receipt>,
    // Only a fact and the token needed to recheck a delayed "copied" result.
    pending_notice: Option<(Notice, Option<u64>)>,
    notice_board: Option<(u64, Instant)>,
    // Only counts are exported to diagnostics. These local event identities
    // are invalidated on session teardown and never enter logs or storage.
    temporary_inserts: u64,
    last_saved_event: Option<u64>,
    last_paste_operation: Option<u64>,
    pub send_attempt_count: u64,
    pub sent_count: u64,
    pub send_unknown_count: u64,
    pub query: String,
    /// A failed history scan is distinct from a completed, empty result.
    /// This state survives unrelated footer notices until a new search.
    pub failed_search: Option<u64>,
    pub examples: Vec<Arc<Entry>>,
    history: History,
    local: Local,
    closing: exit::Closing,
    reads: details::Reads,
    actions: actions::Actions,
    draft: compose::Draft,
    templates: crate::template::catalog::Catalog,
    date: String,
    automation: rules::Automation,
    live: live::Live,
    images: pictures::Pictures,
    archive: bool,
    /// Frozen ordered IDs. No retained references to erased archive bodies.
    ids: Vec<u64>,
    matches: Vec<u64>,
    filter: Option<u64>,
    latest: Option<(u64, u64)>,
    field: Option<FieldPaste>,
    once: Option<once::Pending>,
    prompt: Option<prompt::Request>,
    pub demo: bool,
    pub selected: Selection,
    committed_at_open: u64,
    next_id: u64,
    visible_serial: u64,
    pub scope: u64,
    anchor: Option<u64>,
    empty_destination: bool,
    deferred_destination: Option<Destination>,
    target: Option<Target>,
    conflict: Option<Conflict>,
    operation: Option<Operation>,
    copy_dismissal: Option<CopyDismissal>,
    // Last input snapshot belongs to the following UI pass as well as pump().
    // A confirmation created in that pass must yield to queued cancellations.
    pending_panel_input: bool,
    needs_reset: bool,
    yield_after_hide: bool,
    raise: bool,
    locked: bool,
    // This is the permission of the configured reader, never a fresh epoch
    // fetched during a paste. A watchdog may revoke it before the UI wakes.
    watch_lease: Option<Lease>,
    baseline: Baseline,
    last_block: Option<Fault>,
    pub capture_issue: Option<Fault>,
}
struct Offline;
impl Clipboard for Offline {
    fn metadata(&self) -> Result<Meta, Fault> {
        Err(Fault::Unavailable)
    }
    fn read(&self, _: &Meta, _: &Permit) -> Result<Payload, Fault> {
        Err(Fault::Unavailable)
    }
    fn write(&self, _: u64, _: &Payload, _: WriteMode, _: &Permit) -> Written {
        Written::Rejected(Fault::Unavailable)
    }
}
impl<H: Host> Session<H> {
    pub fn start(wake: impl Into<Wake>, instance: Option<Instance>) -> std::io::Result<Self> {
        let wake = wake.into();
        let profile = instance.as_ref().and_then(|i| i.library.clone());
        let events = Events::new(wake.clone());
        let host = H::start(events.signals.native.clone()).ok();
        let board = host
            .as_ref()
            .map(Host::clipboard)
            .unwrap_or_else(|| Arc::new(Offline));
        let workers = Workers::spawn(board, events, instance)?;
        let mut app = Self {
            host,
            workers,
            clock: clock::Clock::default(),
            screen: Screen::Start,
            visible: true,
            quit: false,
            recording: Recording::Off,
            panel_key: None,
            key_capture: None,
            direct_key: None,
            send_enabled: false,
            policy: Policy::default(),
            mask_reset_required: false,
            mask_check: None,
            message: None,
            last_receipt: None,
            pending_notice: None,
            notice_board: None,
            temporary_inserts: 0,
            last_saved_event: None,
            last_paste_operation: None,
            send_attempt_count: 0,
            sent_count: 0,
            send_unknown_count: 0,
            query: String::new(),
            failed_search: None,
            examples: examples(),
            history: History::default(),
            local: Local::default(),
            closing: Default::default(),
            reads: details::Reads::default(),
            actions: actions::Actions::default(),
            draft: compose::Draft::default(),
            templates: Default::default(),
            date: crate::template::local_date(),
            automation: Default::default(),
            live: Default::default(),
            images: Default::default(),
            archive: false,
            ids: vec![],
            matches: vec![],
            filter: None,
            latest: None,
            field: None,
            once: None,
            prompt: None,
            demo: false,
            selected: Selection::default(),
            committed_at_open: 0,
            next_id: 0,
            scope: 1,
            visible_serial: 0,
            anchor: None,
            empty_destination: false,
            deferred_destination: None,
            target: None,
            conflict: None,
            operation: None,
            copy_dismissal: None,
            pending_panel_input: false,
            needs_reset: false,
            yield_after_hide: false,
            raise: false,
            locked: false,
            watch_lease: None,
            baseline: Baseline::Pending,
            last_block: None,
            capture_issue: None,
        };
        if let Some(h) = app.host.as_mut() {
            h.set_capture(None);
            h.set_send_enabled(false)
        }
        if let Some(dir) = profile {
            // A saved choice can explicitly disable the panel key. Do not
            // intercept a default chord while discovery is still pending.
            app.connect_storage(Some(dir), wake);
        } else {
            app.bind_default_panel();
        }
        Ok(app)
    }
    pub fn take_reset(&mut self) -> bool {
        std::mem::take(&mut self.needs_reset)
    }
    pub fn take_raise(&mut self) -> bool {
        std::mem::take(&mut self.raise)
    }
    pub fn epoch(&self) -> Epoch {
        self.workers.signals.epoch.clone()
    }
    pub fn stats(&self) -> (usize, usize, usize) {
        let a = &self.workers.stats;
        (
            a.reads.load(Ordering::Relaxed),
            a.writes.load(Ordering::Relaxed),
            a.missed.load(Ordering::Relaxed),
        )
    }
    /// Sample before stats() so its request count includes each matched write.
    pub fn verified_writes(&self) -> usize {
        self.workers.stats.verified_writes.load(Ordering::Acquire)
    }
    pub fn wake(&self) {
        self.workers.signals.wake.wake()
    }
    fn serial(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }
    pub fn has_platform(&self) -> bool {
        self.host.is_some()
    }
    pub fn tray(&self) -> bool {
        self.host.as_ref().is_some_and(Host::tray_available)
    }
    pub fn can_send(&self) -> bool {
        self.host.as_ref().is_some_and(Host::send_available)
    }
    pub fn panel_point(&self) -> Option<(f32, f32)> {
        self.host.as_ref().and_then(Host::panel_point)
    }
    pub fn cancel_copy_dismissal(&mut self) {
        self.copy_dismissal = None;
    }
    /// Run after draining native and UI cancellations. An ordinary copy
    /// must not expose the receiver to a repeating Enter or Space.
    pub fn settle_copy_dismissal(&mut self, confirmation_down: bool) {
        let Some(CopyDismissal::Ready { generation, valid }) = &self.copy_dismissal else {
            return;
        };
        if !self.visible
            || self.locked
            || self.quit
            || self.busy()
            || self.screen != Screen::Cards
            || self.selected.entry().is_some()
            || self.anchor != Some(*generation)
            || !self.can_hide()
            || !valid()
            || self.workers.events.pending_panel_close()
        {
            self.cancel_copy_dismissal();
            return;
        }
        if confirmation_down {
            return;
        }
        // The clipboard may have changed while the confirmation key was down.
        // Check only its change token. Never recapture a body or a target.
        let current = self.host.as_ref().and_then(Host::current_generation);
        if current != Some(*generation) {
            self.cancel_copy_dismissal();
            self.anchor = None;
            self.message = Some(if current.is_some() {
                Receipt::Replaced.summary()
            } else {
                Receipt::Unknown.summary()
            });
            return;
        }
        if !valid() || !self.can_hide() || self.workers.events.pending_panel_close() {
            self.cancel_copy_dismissal();
            return;
        }
        let (generation, valid) = (*generation, valid.clone());
        self.dismiss();
        self.copy_dismissal = Some(CopyDismissal::Feedback { generation, valid });
    }
    /// The shell consumes this only after CPUI has actually hidden the window.
    pub fn take_copy_feedback(&mut self) -> bool {
        let Some(CopyDismissal::Feedback { generation, valid }) = &self.copy_dismissal else {
            return false;
        };
        // Yielding activation may have let another app claim the clipboard.
        // A native generation check can itself deliver a cancellation or reopen.
        let current = || valid() && !self.workers.events.pending_feedback_change();
        let show = !self.visible
            && !self.locked
            && !self.quit
            && !self.busy()
            && current()
            && self.host.as_ref().and_then(Host::current_generation) == Some(*generation)
            && current();
        if show {
            self.pending_notice = Some((Notice::Copied, Some(*generation)));
        }
        self.cancel_copy_dismissal();
        show
    }

    fn dismiss_notice(&mut self) {
        self.pending_notice = None;
        if self.notice_board.take().is_some() {
            self.workers.feedback_until(None);
        }
        if let Some(host) = self.host.as_mut() {
            host.dismiss_notice();
        }
    }

    /// The shell calls this once the old CPUI window has left the screen.
    /// The last receipt stays available separately for a deliberate reopen.
    pub fn show_pending_notice(&mut self) {
        let Some((mut notice, generation)) = self.pending_notice.take() else {
            return;
        };
        if self.visible
            || self.locked
            || self.quit
            || self.busy()
            || self.workers.events.pending_feedback_change()
        {
            return;
        }
        let Some(host) = self.host.as_mut() else {
            return;
        };
        if matches!(notice, Notice::Copied | Notice::CopiedNotSent) {
            notice = match host.current_generation() {
                Some(token) if Some(token) == generation => notice,
                _ if notice.is_copy() => return,
                Some(_) => Notice::Replaced,
                None => Notice::Unknown,
            };
        }
        if !self.workers.events.pending_feedback_change() {
            host.show_notice(notice);
            if matches!(notice, Notice::Copied | Notice::CopiedNotSent)
                && let Some(token) = generation
            {
                // Native expiry is 2.8 s. Give it one extra tick, at most.
                let until = Instant::now() + Duration::from_secs(3);
                self.notice_board = Some((token, until));
                self.workers.feedback_until(Some(until));
            }
        }
    }
    /// CPUI applies its visibility changes after update. Defer yielding
    /// activation until a later update observes that the panel is gone.
    pub fn settle_panel_activation(&mut self, showing: bool) {
        if !std::mem::take(&mut self.yield_after_hide)
            || self.visible
            || self.locked
            || self.quit
            || self.sending()
        {
            return;
        }
        if showing && self.needs_reset {
            self.yield_after_hide = true;
            self.wake();
        } else if !showing && let Some(host) = self.host.as_mut() {
            host.yield_panel_activation();
        }
    }
    fn sending(&self) -> bool {
        self.operation
            .as_ref()
            .is_some_and(|op| op.ticket.intent.sends())
    }
    pub fn prepare_show(&mut self) {
        if let Some(host) = self.host.as_mut() {
            host.prepare_show()
        }
    }
    pub fn display_changed(&mut self) {
        self.cancel_copy_dismissal();
        self.cancel_panel_wait();
        if self.target.is_some() {
            self.forget();
            self.cancel_conflict();
            self.selected.select(self.selected.entry());
            self.rebind_output();
            self.message = Some("显示器已变化 · 请在目标窗口重新呼出");
        }
        self.cancel_field_paste()
    }
    pub fn can_hide(&self) -> bool {
        self.panel_key.is_some() || self.tray()
    }
    pub fn busy(&self) -> bool {
        self.operation.is_some() || self.once.is_some() || self.checking_mask()
    }
    pub fn stalled(&self) -> bool {
        self.operation
            .as_ref()
            .is_some_and(|o| matches!(o.step, Step::Write) && !o.ticket.valid())
    }
    pub fn searching(&self) -> bool {
        self.filter.is_some()
    }
    /// Counts are meaningful only after the whole query has completed.
    pub fn results_ready(&self) -> bool {
        !self.searching() && self.failed_search.is_none()
    }
    pub fn count(&self) -> usize {
        self.history.len()
    }
    /// Preload the newest accepted application's artwork without giving the
    /// icon worker a clipboard snapshot or causing an additional board read.
    pub fn newest_origin(&self) -> Option<(u64, &Origin)> {
        if self.recording != Recording::On
            || self.locked
            || self.quit
            || self.demo
            || self.library_blocked()
        {
            return None;
        }
        let id = self.history.newest();
        self.history.get(id).map(|item| (id, &item.origin))
    }
    /// Cutoff for the entire frozen view, including hidden search results.
    pub fn commit_cutoff(&self) -> u64 {
        self.committed_at_open
    }
    pub fn new_items(&self) -> usize {
        if self.demo {
            return 0;
        }
        self.filtered_new_items()
    }
    pub fn target_name(&self) -> Option<&str> {
        self.target.as_ref().map(|t| t.app.as_str())
    }
    pub fn target_available(&self) -> bool {
        self.target.is_some()
            && self.send_enabled
            && self.can_send()
            && !self.demo
            && !self.picture_selected()
            && !self.rich_output()
    }
    pub fn mask_reset_required(&self) -> bool {
        self.mask_reset_required
    }
    pub fn primed(&self) -> bool {
        self.baseline != Baseline::Pending && self.watch_lease.as_ref().is_some_and(Lease::valid)
    }
    fn monitored_lease(&self) -> Result<Lease, Fault> {
        self.watch_lease
            .clone()
            .filter(Lease::valid)
            .ok_or(Fault::Expired)
    }
    pub fn may_fill_empty(&self) -> bool {
        self.empty_destination
            && self.anchor.is_none()
            && self.visible
            && !self.locked
            && !self.demo
            && !self.quit
            && self.target.is_none()
    }
    pub fn destination_pending(&self) -> bool {
        self.deferred_destination.is_some()
    }
    fn defer_for_draft(&mut self, base: Destination) -> bool {
        if self.editing_copy()
            || self.is_draft()
            || self.preview().is_some_and(|p| !p.steps.is_empty())
        {
            self.forget();
            self.deferred_destination = Some(base);
            self.message = Some("核对已完成，请重新确认副本");
            return true;
        }
        false
    }
    pub fn review_destination(&mut self, view: ViewKey) {
        if self.selected.ready() != Some(view)
            || self.busy()
            || !self.visible
            || self.locked
            || self.demo
            || self.quit
            || self.editing_copy()
            || !matches!(self.screen, Screen::Cards | Screen::Preview)
        {
            return;
        }
        let Some(base) = self.deferred_destination.take() else {
            return;
        };
        self.release_target();
        match base {
            Destination::Version(g) => {
                self.anchor = Some(g);
                self.empty_destination = false;
            }
            Destination::Empty => {
                self.anchor = None;
                self.empty_destination = true;
            }
        }
        self.message = Some("请核对内容后再次确认复制");
        self.wake();
    }
    pub fn anchor_ready(&self) -> bool {
        self.anchor.is_some()
    }
    pub fn matching(&self) -> &[u64] {
        &self.matches
    }
    pub fn row(&self, id: u64) -> Option<&Arc<Entry>> {
        if self.demo {
            self.examples.iter().find(|r| r.id == id)
        } else if id == 0 {
            self.draft_row()
        } else {
            self.history.get(id)
        }
    }
    pub fn can_replace(&self) -> bool {
        self.workers.replace
            && !self.picture_selected()
            && !self.rich_output()
            && self.conflict.as_ref().is_some_and(|c| {
                c.observed.is_some()
                    && Some(c.key) == self.selected.ready()
                    && self.clock.now() < c.deadline
            })
    }
    pub fn set_binding(&mut self, binding: Binding, key: Option<Key>) -> Result<(), Fault> {
        if self.quit || self.locked {
            return Err(Fault::Denied);
        }
        if binding == Binding::Panel && self.library_loading() {
            return Err(Fault::Busy);
        }
        if self.key_capture.is_some() && self.recording_key() != Some(binding) {
            return Err(Fault::Expired);
        }
        let other = match binding {
            Binding::Panel => self.direct_key,
            Binding::Direct => self.panel_key,
        };
        if key.is_some() && other == key {
            return Err(Fault::Conflict);
        }
        if binding == Binding::Panel && key.is_none() && !self.tray() {
            return Err(Fault::Denied);
        }
        if binding == Binding::Direct
            && key.is_some()
            && (!self.send_enabled || !self.can_configure_direct() || !self.can_send())
        {
            return Err(Fault::Denied);
        }
        if self.busy() {
            return Err(Fault::Busy);
        }
        self.host
            .as_mut()
            .ok_or(Fault::Unavailable)?
            .bind(binding, key)?;
        match binding {
            Binding::Panel => {
                self.panel_key = key;
                self.persist_shortcut();
            }
            Binding::Direct => self.direct_key = key,
        }
        Ok(())
    }
    fn forget(&mut self) {
        self.target = None;
        if let Some(h) = self.host.as_mut() {
            h.forget_target()
        }
    }
    fn reset_view(&mut self) {
        self.end_recording_key();
        self.cancel_once();
        self.prompt = None;
        self.cancel_mask_check();
        self.archive = false;
        self.images.clear();
        self.reads.clear();
        self.discard_simulation();
        self.discard_draft();
        self.discard_preview();
        self.cancel_copy_dismissal();
        self.yield_after_hide = false;
        self.scope = self.scope.wrapping_add(1);
        self.date = crate::template::local_date();
        self.selected.begin();
        self.query = String::new();
        self.failed_search = None;
        self.cancel_field_paste();
        self.filter = None;
        self.workers.cancel_search();
        self.visible_serial = self.serial();
        self.anchor = None;
        self.empty_destination = false;
        self.deferred_destination = None;
        self.conflict = None;
        self.target = None;
        self.demo = false;
        self.matches.clear();
        self.ids.clear();
        self.message = None;
    }
    fn waiting_for_panel_release(&self) -> bool {
        self.operation.as_ref().is_some_and(|op| {
            matches!(op.step, Step::AwaitPanelRelease(_) | Step::AwaitOnceRelease)
        })
    }
    /// The focus handoff has not been attempted yet. Dropping this ticket
    /// cannot race an I/O worker, and must not cancel independent monitoring.
    pub fn cancel_panel_wait(&mut self) -> bool {
        if !self.waiting_for_panel_release() {
            return false;
        }
        self.operation = None;
        self.workers.pace(false);
        self.forget();
        self.selected.select(None);
        self.message = Some("已取消 · 本次未写入");
        true
    }
    /// A close gesture may neither abandon a resident collector with no way
    /// back in nor turn Esc into a destructive exit. Lock and quit still force
    /// the private surface to be scrubbed regardless of entry availability.
    pub fn request_hide(&mut self) -> bool {
        if !self.can_hide() {
            self.cancel_panel_wait();
            if self.screen == Screen::ConfirmOnce {
                self.reset_view();
                self.forget();
                self.screen = Screen::Recovery;
            }
            self.message = Some("无托盘和面板快捷键 · 请先绑定快捷键或点电源图标退出");
            self.wake();
            return false;
        }
        self.dismiss();
        true
    }
    fn recover_access(&mut self) {
        if !self.quit
            && !self.visible
            && !self.locked
            && (!self.busy() || self.stalled())
            && !self.can_hide()
        {
            // Shell recovery is not an explicit request to reveal history.
            // Do not inspect the clipboard, a selection or the last receipt.
            if self.stalled() {
                self.retire_feedback();
            }
            self.dismiss_notice();
            self.reset_view();
            self.forget();
            self.visible = true;
            self.screen = Screen::Recovery;
            self.wake();
        }
    }
    pub fn dismiss(&mut self) {
        if self.visible && !self.quit && !self.locked {
            self.take_over_board(None);
        }
        let cancelled_wait = self.cancel_panel_wait();
        self.reset_view();
        self.needs_reset = true;
        // A pending plain copy holds no target. An explicit send owns its
        // separate return path and must not be interrupted by AppKit hide.
        if !self.sending() {
            self.forget();
            // A cancelled submission may still have Enter or Space held.
            self.yield_after_hide = self.visible
                && !cancelled_wait
                && !self.locked
                && !self.quit
                && self.host.as_ref().is_some_and(Host::panel_is_key);
        }
        self.visible = false;
        self.screen = Screen::Cards;
        self.wake()
    }
    pub fn stop(&mut self) {
        if self.quit {
            return;
        }
        self.quit = true;
        self.dismiss_notice();
        self.epoch().revoke();
        self.persist_pending_quit();
        self.recording = Recording::Off;
        self.watch_lease = None;
        self.baseline = Baseline::Pending;
        self.latest = None;
        self.policy = Policy::default();
        self.direct_key = None;
        self.send_enabled = false;
        if let Some(h) = self.host.as_mut() {
            h.set_send_enabled(false);
            h.set_capture(None);
            let _ = h.bind(Binding::Direct, None);
            let _ = h.bind(Binding::Panel, None);
        }
        self.panel_key = None;
        self.workers.pace(false);
        self.workers.configure(None);
        self.templates = Default::default();
        self.automation = Default::default();
        // An outstanding irreversible platform call can no longer be
        // settled in this event loop. Do not mark the profile clean.
        if !self
            .operation
            .as_ref()
            .is_some_and(|o| matches!(o.step, Step::Write))
            && !self.rewrite_in_flight()
        {
            self.close_storage();
        }
        self.operation = None;
        self.history.clear();
        self.dismiss();
    }
    fn resume_monitor(&mut self) {
        if self.quit {
            return;
        }
        self.latest = None;
        self.clear_capture_marker();
        self.cancel_field_paste();
        self.baseline = Baseline::Pending;
        self.capture_issue = self.epoch().pause_reason();
        if self.capture_issue.is_some() && self.recording == Recording::On {
            self.persist_reader_pause();
            self.recording = Recording::Paused;
            self.unbind_direct();
        }
        self.last_block = None;
        self.watch_lease = (self.recording == Recording::On && !self.locked && self.can_monitor())
            .then(|| self.epoch().lease());
        self.workers
            .configure(self.watch_lease.clone().map(|lease| Watch {
                policy: self.policy.clone(),
                lease,
            }));
        if let Some(host) = self.host.as_mut() {
            host.set_stopped(self.recording == Recording::Stopped);
            host.set_capture(match self.recording {
                _ if self.locked => None,
                Recording::Off | Recording::Stopped => None,
                Recording::Paused => Some(false),
                Recording::On => self.watch_lease.as_ref().map(|_| true),
            })
        }
    }
    fn invalidate(&mut self) {
        self.failed_search = None;
        self.end_recording_key();
        self.cancel_once();
        self.prompt = None;
        self.cancel_mask_check();
        self.images.clear();
        self.reads.clear();
        self.stop_active_rules();
        self.automation.last = None;
        self.discard_simulation();
        self.discard_draft();
        self.discard_preview();
        self.cancel_copy_dismissal();
        self.epoch().revoke();
        // A writer already inside an irreversible platform call must still report
        // its outcome. Keep the slot occupied and never grant it another send.
        if !self
            .operation
            .as_ref()
            .is_some_and(|o| matches!(o.step, Step::Write))
        {
            self.operation = None;
            self.workers.pace(false);
        }
        self.forget();
        self.conflict = None;
        self.selected.begin();
    }
    fn retire_feedback(&mut self) {
        self.last_saved_event = None;
        self.last_paste_operation = None;
        self.dismiss_notice();
        self.last_receipt = None;
        if let Some(op) = self.operation.as_mut() {
            op.detached = true;
            op.source = None;
        }
    }
    fn unbind_direct(&mut self) {
        if let Some(host) = self.host.as_mut() {
            let _ = host.bind(Binding::Direct, None);
        }
        self.direct_key = None;
    }
    pub fn settling_stop(&self) -> bool {
        self.recording == Recording::Stopped
            && (self.is_saving() || self.busy() || self.rewrite_in_flight())
    }
    pub fn set_recording(&mut self, state: Recording) {
        self.change_recording(state, true)
    }
    fn change_recording(&mut self, state: Recording, inspect: bool) {
        if self.quit
            || self.locked
            || self.storage_busy() && state != Recording::Stopped
            || state == self.recording
        {
            return;
        }
        let was_stopped = self.recording == Recording::Stopped;
        if state == Recording::Stopped
            && self.recording == Recording::Off
            && !self.library_loading()
        {
            return;
        }
        if self.settling_stop() {
            return;
        }
        if self.mask_reset_required
            && (state == Recording::On || was_stopped && state == Recording::Paused)
        {
            // A lock discarded the mask literal. Never silently resume without
            // the user's protection, even from the tray or an old UI callback.
            self.reset_view();
            self.forget();
            self.visible = true;
            self.screen = Screen::Settings;
            self.message = Some("请重新设置遮盖词或明确停用遮盖");
            self.wake();
            return;
        }
        let quiet = !self.busy()
            && self.field.is_none()
            && !self.rewrite_in_flight()
            && !self.workers.events.pending_panel_close();
        self.retire_feedback();
        self.invalidate();
        let previous = self.recording;
        self.recording = state;
        if state == Recording::On {
            self.local.ended_rules = false;
        }
        if state != Recording::Paused {
            self.epoch().acknowledge_pause();
        }
        // An intentional pause can retain an explicitly registered key
        // only as an entry to a one-use prompt. Never re-arm it on resume.
        let asks = quiet
            && previous == Recording::On
            && state == Recording::Paused
            && inspect
            && self.direct_key.is_some()
            && self.send_enabled
            && self.can_send()
            && self.capture_issue.is_none()
            && self.epoch().pause_reason().is_none();
        if !asks && (state != Recording::On || previous == Recording::Paused) {
            self.unbind_direct();
        }
        if state == Recording::Off {
            self.policy.images = false;
            self.history.clear();
        }
        if matches!(state, Recording::Off | Recording::Stopped) {
            self.automation.allow_writeback = false;
            self.send_enabled = false;
            if let Some(h) = self.host.as_mut() {
                h.set_send_enabled(false)
            }
        }
        if state == Recording::Stopped {
            // Retire even a visible editor and any pending focus return. An
            // already admitted platform write retains its detached receipt.
            self.reset_view();
            self.reset_filter();
            self.needs_reset = true;
            self.screen = if self.storage_busy() {
                Screen::Start
            } else {
                Screen::Cards
            };
            self.persist_full_stop();
        } else {
            self.persist_controls(state == Recording::Off);
        }
        self.resume_monitor();
        if state == Recording::Stopped {
            self.wake();
            return;
        }
        if self.visible && was_stopped && state == Recording::Paused {
            // No automatic read or anchor on this transition. An explicit
            // refresh, a new invocation or a one-shot gesture is required.
            self.reset_view();
            self.screen = Screen::Cards;
            self.freeze(false);
            self.message = Some("已切到暂停记录 · 刷新后可手动复制");
            self.wake();
            return;
        }
        if self.visible {
            if inspect && self.capture_issue != Some(Fault::ReadStalled) {
                self.open(Invocation::default())
            } else {
                // A provider timeout must not trigger another call just to
                // rebuild the visible panel. Refresh is an explicit action.
                self.reset_view();
                self.screen = Screen::Cards;
                self.freeze(false);
                self.wake()
            }
        }
    }
    pub fn toggle_pause(&mut self) {
        match self.recording {
            Recording::Off | Recording::Stopped => self.open(Invocation::default()),
            Recording::Paused => self.set_recording(Recording::On),
            Recording::On => self.set_recording(Recording::Paused),
        }
    }
    pub fn open_send_settings(&mut self) {
        if self.screen == Screen::Settings
            && self.visible
            && !self.busy()
            && self.send_enabled
            && self.can_configure_direct()
            && !self.can_send()
            && !self.workers.events.pending_panel_close()
        {
            let opened = self.host.as_ref().is_some_and(Host::open_send_settings);
            // The floating panel otherwise covers the system pane even after
            // Settings becomes active. Keep the last way back if both the
            // tray and the panel shortcut are unavailable.
            if opened && self.can_hide() {
                self.dismiss();
                return;
            }
            self.message = Some(if opened {
                "完成后请从目标窗口重新呼出"
            } else {
                "未能打开系统设置，请在「隐私与安全性」中核对 Cliploom"
            });
            self.wake();
        }
    }
    pub fn set_send(&mut self, enabled: bool) {
        if self.quit || self.locked || self.recording == Recording::Stopped {
            return;
        }
        self.invalidate();
        self.send_enabled = enabled && self.recording != Recording::Off;
        if let Some(h) = self.host.as_mut() {
            h.set_send_enabled(self.send_enabled);
            if self.send_enabled && !h.send_available() {
                h.request_send_access()
            }
            if !self.send_enabled {
                let _ = h.bind(Binding::Direct, None);
                self.direct_key = None;
            }
        }
        self.resume_monitor();
        self.message = Some(if self.send_enabled && !self.can_send() {
            "暂时无法发送按键，当前仅能复制"
        } else if self.send_enabled {
            "请在目标窗口用快捷键重新呼出"
        } else {
            "仅复制模式 · 不会发送按键"
        });
    }
    pub fn set_policy(&mut self, policy: Policy) {
        if self.quit || self.locked || self.storage_busy() {
            return;
        }
        if self.preserves_masked_history(&policy) {
            self.review_mask(policy.mask);
            return;
        }
        if self.policy != policy || self.mask_reset_required {
            self.mask_reset_required = false;
            self.policy = policy;
            // No historical data may leak through a stricter setting.
            self.clear();
        }
    }
    pub fn clear(&mut self) {
        if self.quit || self.locked || self.storage_busy() {
            return;
        }
        self.retire_feedback();
        self.invalidate();
        self.history.clear();
        self.reset_filter();
        self.persist_controls(true);
        self.resume_monitor();
        if self.capture_issue == Some(Fault::ReadStalled) {
            // The empty panel has nothing to submit. Do not touch a stalled
            // clipboard provider implicitly just to rebuild its anchor.
            self.reset_view();
            self.screen = Screen::Cards;
            self.message = Some(Fault::ReadStalled.message());
            self.freeze(false);
            self.wake();
        } else {
            self.open(Invocation::default());
        }
    }
    pub fn open(&mut self, inv: Invocation) {
        self.take_over_board(inv.generation);
        if self.quit || self.locked || self.busy() && !self.stalled() {
            return;
        }
        self.dismiss_notice();
        self.reset_view();
        self.reset_filter();
        self.visible = true;
        if self.storage_busy() {
            self.screen = Screen::Start;
            self.forget();
            self.wake();
            return;
        }
        self.message = self.recovery_note();
        if self.recording == Recording::Stopped {
            self.screen = Screen::Cards;
            self.forget();
            self.wake();
            return;
        }
        if self.stalled() {
            self.retire_feedback();
            self.screen = if self.recording == Recording::Off {
                Screen::Start
            } else {
                Screen::Cards
            };
            self.freeze(false);
            self.forget();
            self.message = Some("系统写入尚未返回 · 仅可查看或退出");
            self.wake();
            return;
        }
        if self.recording == Recording::Off {
            self.screen = Screen::Start;
            self.forget();
            self.wake();
            return;
        }
        self.screen = Screen::Cards;
        // A tray or second-instance activation has no target. Bind its copy
        // preview to the generation at opening, never to a future worker reply.
        self.anchor = inv
            .generation
            .or_else(|| self.host.as_ref().and_then(Host::current_generation));
        if self.send_enabled && self.can_send() && inv.generation.is_some() {
            self.target = inv.target
        }
        if self.target.is_none() {
            self.forget()
        }
        self.freeze(self.anchor.is_some());
        self.drive_detail();
        if self.anchor.is_none() {
            self.inspect()
        }
        if let Some(last) = self.last_receipt.take() {
            self.message = Some(match last {
                Receipt::Copied => "上次已复制 · 当前内容请重新核对",
                Receipt::CopiedNotSent => "上次已复制但未发送 · 当前内容请重新核对",
                Receipt::Dispatched => "上次已发出粘贴请求 · 请核对原窗口",
                _ => last.summary(),
            })
        }
        self.wake()
    }
    pub fn show_settings(&mut self) {
        if self.quit || self.locked || !self.visible || self.busy() {
            return;
        }
        self.reset_view();
        self.forget();
        self.screen = Screen::Settings;
    }
    pub fn show_demo(&mut self) {
        if self.quit || self.locked || !self.visible || self.busy() {
            return;
        }
        self.reset_view();
        self.forget();
        self.demo = true;
        self.screen = Screen::Demo;
        self.freeze(true);
    }
    fn cancel_conflict(&mut self) {
        if self.conflict.take().is_some() {
            self.selected.select(self.selected.entry());
        }
    }
    pub fn cards(&mut self) {
        if self.screen == Screen::ConfirmOnce {
            // The one-shot question carries no list snapshot or authority
            // to keep using its clipboard generation after a cancellation.
            self.cancel_panel_wait();
            self.prompt = None;
            self.forget();
            self.anchor = None;
            self.freeze(false);
        }
        if self.screen == Screen::Preview
            && self.picture_selected()
            && self.selected.ready().is_some()
        {
            self.selected.select(self.selected.entry());
        }
        self.discard_draft();
        self.discard_preview();
        if self.screen == Screen::Preview {
            self.cancel_panel_wait();
        }
        self.cancel_conflict();
        self.screen = if self.demo {
            Screen::Demo
        } else {
            Screen::Cards
        }
    }
    fn freeze(&mut self, select_first: bool) {
        self.committed_at_open = self.history.committed();
        self.ids = if self.demo {
            self.examples.iter().map(|e| e.id).collect()
        } else {
            self.visible_rows()
        };
        self.matches = self.ids.clone();
        self.selected.select(if select_first {
            self.matches.first().copied()
        } else {
            None
        });
    }
    fn inspect(&mut self) {
        let r = self.workers.read(ReadCommand::Inspect(
            self.visible_serial,
            self.epoch().lease(),
        ));
        if let Err(e) = r {
            self.inspection_hint(e.message())
        }
    }
    // A background inspection may invalidate a selection, but its hint
    // must not replace a submission receipt or the reason capture paused.
    fn inspection_hint(&mut self, hint: &'static str) {
        if self.message.is_some() {
            return;
        }
        self.message = Some(self.recovery_note().unwrap_or_else(|| {
            match (self.recording, self.capture_issue) {
                (Recording::Paused, Some(f @ (Fault::ReadDenied | Fault::ReadStalled))) => {
                    f.message()
                }
                _ => hint,
            }
        }));
    }
    pub fn refresh(&mut self) {
        if !self.visible || self.busy() || self.demo || self.recording == Recording::Off {
            return;
        }
        self.discard_draft();
        self.discard_preview();
        self.screen = Screen::Cards;
        self.cancel_field_paste();
        // Supersede *all* older inspections, even when the new gesture can
        // obtain its change token immediately and needs no worker reply.
        self.visible_serial = self.serial();
        self.empty_destination = false;
        self.deferred_destination = None;
        self.anchor = if self.recording == Recording::Stopped {
            None
        } else {
            self.host.as_ref().and_then(Host::current_generation)
        };
        self.conflict = None;
        self.reads.cancel_scan();
        self.freeze(false);
        self.apply_filter();
        // Reapplying a filter clears notices for the old list. A paused
        // profile still needs explicit recovery after that refresh.
        if self.message.is_none() {
            self.message = self.recovery_note();
        }
        if self.anchor.is_none() && self.recording != Recording::Stopped {
            self.inspect();
        }
    }
    fn field_allowed(&self) -> bool {
        self.visible
            && !self.locked
            && !self.quit
            && !self.demo
            && !self.busy()
            && self.screen == Screen::Cards
            && self.recording == Recording::On
            && self.primed()
            && !self.workers.events.pending_panel_close()
    }
    /// Authorised search is the only M0 editor accepting an external paste
    /// intent. It can reuse only the latest *observed* approved representation.
    pub fn request_field_paste(&mut self) -> Result<u64, Fault> {
        self.cancel_field_paste();
        if !self.field_allowed() {
            return Err(Fault::Denied);
        }
        let (generation, entry) = self.latest.ok_or(Fault::Unavailable)?;
        let lease = self.monitored_lease()?;
        let token = self.serial();
        self.workers
            .read(ReadCommand::CheckField(token, lease.clone()))?;
        self.field = Some(FieldPaste {
            token,
            generation,
            entry,
            lease,
            proof: None,
            text: None,
            deadline: self.clock.now() + IO_LIMIT,
        });
        Ok(token)
    }
    pub fn cancel_field_paste(&mut self) {
        self.field = None;
        self.reads.cancel_field();
    }
    pub fn field_pending(&self, token: u64) -> bool {
        self.field
            .as_ref()
            .is_some_and(|v| v.token == token && v.lease.valid() && self.clock.now() < v.deadline)
    }
    pub fn apply_filter(&mut self) {
        if self.checking_mask() {
            return;
        }
        self.failed_search = None;
        self.discard_simulation();
        self.discard_draft();
        self.discard_preview();
        self.cancel_copy_dismissal();
        self.cancel_field_paste();
        self.cancel_conflict();
        self.selected.select(None);
        self.reads.supersede_query();
        self.drive_detail();
        self.filter = None;
        self.message = None;
        if self.query.is_empty() {
            self.reads.cancel_scan();
            self.workers.cancel_search();
            self.matches = self.ids.clone();
            self.expire_visible_history();
            return;
        }
        self.matches.clear();
        let rows = self
            .ids
            .iter()
            .filter_map(|&id| self.row(id).cloned())
            .collect();
        self.filter = Some(self.start_scan(self.query.clone(), rows, false));
    }
    pub fn select(&mut self, id: u64) {
        self.cancel_copy_dismissal();
        self.cancel_field_paste();
        if self.matches.contains(&id) && self.row(id).is_some() && !self.busy() {
            self.cancel_conflict();
            self.discard_draft();
            self.discard_preview();
            self.selected.select(Some(id));
            self.drive_detail();
            self.message = None;
        }
    }
    pub fn move_selection(&mut self, by: isize) {
        if self.matches.is_empty() {
            return;
        }
        let idx = self
            .matches
            .iter()
            .position(|id| Some(*id) == self.selected.entry())
            .map(|i| i.saturating_add_signed(by).min(self.matches.len() - 1))
            .unwrap_or(0);
        self.select(self.matches[idx]);
    }
    pub fn show_conflict(&mut self) {
        if self.recording == Recording::Stopped
            || self.busy()
            || self.demo
            || !self.visible
            || self.output_text().is_none()
        {
            return;
        }
        let Some(old) = self.selected.ready() else {
            return;
        };
        // Replacement consent must not silently follow a newer clipboard.
        // Without a live token at conflict time, offer only keep or refresh.
        let observed = if self.workers.replace {
            self.host.as_ref().and_then(Host::current_generation)
        } else {
            None
        };
        self.enter_conflict(old, observed);
    }
    fn enter_conflict(&mut self, old: ViewKey, observed: Option<u64>) {
        self.visible_serial = self.serial();
        self.selected.select(Some(old.entry));
        self.rebind_output();
        let now = self.clock.now();
        // A later change, including one caught by the writer, retires the
        // button identity without renewing the original confirmation budget.
        let deadline = self
            .conflict
            .as_ref()
            .map_or(now + Duration::from_secs(20), |c| c.deadline);
        self.conflict = Some(Conflict {
            key: self.selected.ready().unwrap(),
            observed,
            deadline,
            recheck_at: now,
        });
        self.screen = Screen::Conflict;
    }
    pub fn arm_replace(&mut self) {
        if self.screen == Screen::Conflict && self.can_replace() {
            self.screen = Screen::ConfirmReplace;
            self.check_replace_confirmation();
        }
    }
    /// Paused recording has no capture stream. Use the confirmation page's
    /// existing one-second repaint to check the token without reading a body.
    pub fn poll_replace_confirmation(&mut self) {
        if self
            .conflict
            .as_ref()
            .is_some_and(|c| self.clock.now() >= c.recheck_at)
        {
            self.check_replace_confirmation();
        }
    }
    pub fn check_replace_confirmation(&mut self) -> bool {
        if self.screen != Screen::ConfirmReplace
            || !self.visible
            || self.busy()
            || !self.can_replace()
        {
            return false;
        }
        // Notifications can predate this confirmation. Only the current
        // platform token can invalidate it. A missing token disables Replace.
        let current = self.host.as_ref().and_then(Host::current_generation);
        let conflict = self.conflict.as_mut().unwrap();
        if current != conflict.observed {
            let old = conflict.key;
            self.enter_conflict(old, current);
            return false;
        }
        let now = self.clock.now();
        conflict.recheck_at = now + Duration::from_secs(1);
        now < conflict.deadline
    }

    pub fn submit(&mut self, intent: Intent, view: ViewKey) -> Result<(), Fault> {
        self.submit_selected(intent, view, false, None)
    }
    /// The dedicated empty-clipboard button is the only source of this intent.
    /// An old Copy or Paste action never becomes a different authorization.
    pub fn copy_to_empty(&mut self, view: ViewKey) -> Result<(), Fault> {
        self.submit_selected(Intent::Copy, view, true, None)
    }
    fn submit_selected(
        &mut self,
        intent: Intent,
        view: ViewKey,
        empty: bool,
        digit: Option<Permit>,
    ) -> Result<(), Fault> {
        self.submit_reviewed(intent, view, empty, digit, false)
    }
    /// This action is available only on the warning for a manual JSON
    /// conversion whose masked text is no longer valid JSON.
    pub fn copy_reviewed_text(&mut self, view: ViewKey, empty: bool) -> Result<(), Fault> {
        self.submit_reviewed(Intent::Copy, view, empty, None, true)
    }
    fn submit_reviewed(
        &mut self,
        intent: Intent,
        view: ViewKey,
        empty: bool,
        digit: Option<Permit>,
        reviewed_json_text: bool,
    ) -> Result<(), Fault> {
        if self.busy()
            || self.locked
            || !self.visible
            || self.editing_copy()
            || self.trying_template()
        {
            return Err(Fault::Busy);
        }
        if self.demo
            || matches!(self.recording, Recording::Off | Recording::Stopped)
            || matches!(intent, Intent::Direct | Intent::Rewrite)
        {
            return Err(Fault::Denied);
        }
        if self.selected.ready() != Some(view) {
            return Err(Fault::Expired);
        }
        if intent == Intent::Paste && (self.paste_rules_pending() || self.updating_rules()) {
            return Err(Fault::Denied);
        }
        let generation = if intent == Intent::Replace {
            if self.screen != Screen::ConfirmReplace || !self.can_replace() {
                return Err(Fault::Denied);
            }
            self.conflict.as_ref().unwrap().observed
        } else {
            if !matches!(self.screen, Screen::Cards | Screen::Preview) {
                return Err(Fault::Denied);
            }
            if empty {
                if !self.may_fill_empty() || intent != Intent::Copy {
                    return Err(Fault::Expired);
                }
                None
            } else {
                Some(self.anchor.ok_or(Fault::Unavailable)?)
            }
        };
        let entry = self.row(view.entry).ok_or(Fault::Expired)?;
        if self.selected_row().is_none() {
            return Err(Fault::Busy);
        }
        if entry.picture_meta().is_some() && (intent != Intent::Copy || !self.can_copy_image()) {
            return Err(Fault::Denied);
        }
        if self.rich_output() && (intent != Intent::Copy || !self.can_keep_format()) {
            return Err(Fault::Denied);
        }
        let expiry = if self.history.is_persistent() && !entry.favorite {
            let remaining = entry
                .created_ms
                .saturating_add(RETENTION_MS)
                .saturating_sub(now_ms());
            if remaining == 0 {
                return Err(Fault::Expired);
            }
            Some(Instant::now() + Duration::from_millis(remaining.min(RETENTION_MS)))
        } else {
            None
        };
        let data = if reviewed_json_text {
            if intent != Intent::Copy
                || self.screen != Screen::Preview
                || self.mask_reset_required
                || self.storage_busy()
            {
                return Err(Fault::Denied);
            }
            self.preview()
                .filter(|p| p.view == view && p.damaged_json_text())
                .and_then(|p| p.result.clone())
                .ok_or(Fault::Expired)?
        } else {
            self.output_payload(view)?
        };
        // Pausing disables monitoring, while deliberate use of a retained
        // card remains possible. Bind even that choice before the host call.
        let lease = match self.recording {
            Recording::On => self.monitored_lease()?,
            Recording::Paused => self.epoch().lease(),
            Recording::Off | Recording::Stopped => return Err(Fault::Denied),
        };
        if intent.sends() && !self.target_available() {
            return Err(Fault::Denied);
        }
        if self.workers.events.pending_panel_close() {
            return Err(Fault::Expired);
        }
        let mut ticket = match generation {
            Some(g) => Ticket::new(self.serial(), intent, self.target.clone(), g, lease)?,
            None if empty && intent == Intent::Copy => Ticket::empty_copy(self.serial(), lease)?,
            _ => return Err(Fault::Unavailable),
        };
        if let Some(release) = digit {
            ticket.wait_for_digit(release);
        }
        if let Some(deadline) = expiry {
            ticket.deadline = ticket.deadline.min(deadline);
        }
        if intent == Intent::Replace {
            // The last confirmation must not extend the original 20 seconds
            // while waiting for the worker or for the platform write lock.
            let conflict = self.conflict.as_ref().ok_or(Fault::Expired)?;
            ticket.deadline = ticket.deadline.min(conflict.deadline);
        }
        let reusable = self
            .preview()
            .filter(|p| !p.bypass && !p.steps.is_empty())
            .map(|_| self.manual_rule().ok());
        self.selected.claim(view)?;
        self.empty_destination = false;
        self.deferred_destination = None;
        self.cancel_field_paste();
        self.copy_dismissal =
            (intent == Intent::Copy && !self.archive).then_some(CopyDismissal::Submitted {
                panel: self.visible_serial,
                screen: self.screen,
            });
        // Do not return focus while Enter/Space is held. Repeated keydown
        // events would otherwise reach the receiver before the paste request.
        let step = if intent.sends() {
            self.message = Some("请松开按键 · Esc 取消");
            Step::AwaitPanelRelease(data)
        } else {
            self.message = Some("正在核对剪贴板…");
            Step::Focus(Some(data))
        };
        self.operation = Some(Operation {
            ticket,
            step,
            source: Some(view.entry),
            reusable,
            detached: false,
        });
        self.workers.pace(true);
        self.advance();
        Ok(())
    }
    fn enhance(&mut self, inv: Invocation) -> Result<(), Fault> {
        self.take_over_board(inv.generation);
        if self.direct_key.is_none()
            || self.visible
            || self.recording != Recording::On
            || !self.primed()
            || !self.can_send()
            || !self.send_enabled
            || self.locked
            || self.busy()
        {
            return Err(Fault::Denied);
        }
        let generation = inv.generation.ok_or(Fault::Unavailable)?;
        let lease = self.monitored_lease()?;
        if self.workers.events.pending_control() {
            return Err(Fault::Expired);
        }
        let ticket = Ticket::new(self.serial(), Intent::Direct, inv.target, generation, lease)?;
        self.cancel_copy_dismissal();
        self.operation = Some(Operation {
            ticket,
            step: Step::AwaitDirectRelease,
            source: None,
            reusable: None,
            detached: false,
        });
        self.workers.pace(true);
        self.advance();
        Ok(())
    }

    /// The storage owner sends one owned receipt per committed insert.
    /// Wakes may be coalesced, but neither the event nor its count is inferred
    /// from window draws, favorites or clipboard generations.
    fn on_saved(&mut self, id: u64) {
        if !self.is_saved() {
            self.temporary_inserts += 1;
        }
        self.last_saved_event = Some(id);
        self.wake();
    }
    pub fn save_count(&self) -> u64 {
        self.temporary_inserts
            + self
                .local
                .worker
                .as_ref()
                .map_or(0, crate::storage::Port::committed_inserts)
    }
    pub fn last_saved_event(&self) -> Option<u64> {
        self.last_saved_event
    }
    pub fn last_paste_operation(&self) -> Option<u64> {
        self.last_paste_operation
    }

    fn resolve(&mut self, verified: Verified) {
        let Some(op) = self.operation.take() else {
            return;
        };
        let copy = matches!(
            self.copy_dismissal.take(),
            Some(CopyDismissal::Submitted { panel, screen })
                if panel == self.visible_serial && screen == self.screen
                    && op.ticket.intent == Intent::Copy && self.selected.entry() == op.source
                    && self.selected.ready().is_none()
        )
        .then(|| op.ticket.permit());
        self.workers.pace(false);
        if self.recording == Recording::Stopped && op.detached {
            // An OS write may already have happened. There is nothing left
            // to authorize: even a generation probe would reopen the board.
            self.forget();
            if self.visible && !self.locked && !self.quit {
                self.message = Some(match verified {
                    Verified::Written(_) => "之前的写入已完成，未发送粘贴按键",
                    Verified::Failed(_) => "之前的写入已取消",
                    _ => "之前的写入结果未核实，未发送粘贴按键",
                });
            }
            self.wake();
            return;
        }
        let operation_id = op.ticket.id;
        let sending = op.ticket.intent.sends();
        let remember = op.ticket.permit();
        let (r, attempted) = if let Some(host) = self.host.as_mut() {
            finish_with_attempt(host, op.ticket, verified)
        } else {
            (Receipt::Rejected(Fault::Unavailable), false)
        };
        if !op.detached
            && matches!(r, Receipt::Copied | Receipt::Dispatched)
            && remember()
            && !self.locked
            && !self.quit
            && let Some(plan) = op.reusable
        {
            self.automation.last_entry = op.source.filter(|id| *id != 0);
            self.automation.last = plan;
        }
        // A rejected system call counts as an attempt, a failed preflight
        // does not. None of these counters measures actual insertion.
        self.send_attempt_count += u64::from(attempted);
        if r.after_paste() {
            self.sent_count += 1;
            if !self.quit && !self.locked && !op.detached {
                self.last_paste_operation = Some(operation_id);
                self.wake();
            }
        } else if r == Receipt::SendUnknown {
            self.send_unknown_count += 1;
        }
        self.forget();
        if self.locked || self.quit {
            return;
        }
        if op.detached {
            if self.visible
                && self.screen == Screen::Cards
                && self.anchor.is_none()
                && self.selected.ready().is_none()
            {
                self.message = Some("上次写入已结束 · 请刷新重选");
            }
            return;
        }
        if self.visible {
            self.message = Some(r.summary());
            if self.screen == Screen::ConfirmOnce {
                self.prompt = None;
                self.anchor = None;
                return;
            }
            if let Some(id) = self.selected.entry().filter(|&id| self.row(id).is_some()) {
                self.selected.select(Some(id));
                if r == Receipt::Rejected(Fault::Changed) {
                    self.show_conflict();
                    return;
                }
            }
            // A completed preview remains spent. A second click, even after a
            // very fast write receipt, cannot submit a freshly armed preview.
            self.selected.select(None);
            self.conflict = None;
            self.cards();
            self.anchor = match (r, verified) {
                (Receipt::Copied, Verified::Written(g)) => Some(g),
                (Receipt::Rejected(_), _) => self.anchor,
                _ => None,
            };
            if let (Some(valid), Receipt::Copied, Verified::Written(generation)) =
                (copy, r, verified)
                && valid()
                && self.can_hide()
            {
                self.copy_dismissal = Some(CopyDismissal::Ready { generation, valid });
            }
        } else {
            self.last_receipt = Some(r);
            if sending {
                let generation = match verified {
                    Verified::Written(g) => Some(g),
                    _ => None,
                };
                self.pending_notice = Some((r, generation));
            }
        }
    }
    fn advance(&mut self) {
        let Some(op) = self.operation.as_ref() else {
            return;
        };
        // Poll the same chord while awaiting the platform receipt too.
        // If it was pressed again, later release cannot revive the ticket.
        if matches!(op.step, Step::Write) {
            if op.ticket.numbered() && op.ticket.lease.valid() {
                let _ = op.ticket.digit_released();
            }
            if !op.ticket.valid() {
                self.message = Some("写入仍在等待 · 不会自动重试");
                self.workers.pace(false)
            }
            return;
        }
        if !op.ticket.valid() || op.source.is_some_and(|id| self.row(id).is_none()) {
            self.resolve(Verified::Failed(Fault::Expired));
            return;
        }
        if matches!(op.step, Step::AwaitPanelRelease(_) | Step::AwaitOnceRelease) {
            let Some(target) = op.ticket.target.as_ref() else {
                self.resolve(Verified::Failed(Fault::NoTarget));
                return;
            };
            if !self.visible
                || self.target.as_ref() != Some(target)
                || self.workers.events.pending_panel_close()
            {
                self.cancel_panel_wait();
                return;
            }
            if self.pending_panel_input {
                if op.ticket.numbered() {
                    self.cancel_panel_wait();
                }
                return;
            }
            let Some(host) = self.host.as_mut().filter(|h| h.send_available()) else {
                self.resolve(Verified::Failed(Fault::Denied));
                return;
            };
            if !op.ticket.digit_released() || !host.released() {
                return;
            }
            // Do not return focus for a choice whose destination has already
            // changed. The writer still verifies the generation after return.
            let current = host.current_generation();
            if current.is_none() || current != op.ticket.generation {
                self.resolve(Verified::Failed(if current.is_some() {
                    Fault::Changed
                } else {
                    Fault::Unavailable
                }));
                return;
            }
            // Native permission and release checks may run a nested event loop.
            if self.workers.events.pending_panel_close() {
                self.cancel_panel_wait();
                return;
            }
            if !op.ticket.valid() {
                self.resolve(Verified::Failed(Fault::Expired));
                return;
            }
            // restore() itself requires our panel to still be in the foreground.
            if let Err(e) = host.restore(target) {
                self.resolve(Verified::Failed(e));
                return;
            }
            // Returning focus can synchronously deliver a close. The request
            // cannot be undone, but no write or send has been handed off yet.
            if self.workers.events.pending_panel_close() {
                self.cancel_panel_wait();
                return;
            }
            self.operation.as_mut().unwrap().step = match &op.step {
                Step::AwaitPanelRelease(data) => Step::Focus(Some(data.clone())),
                Step::AwaitOnceRelease => Step::AwaitOnceReturn,
                _ => unreachable!(),
            };
            self.dismiss();
        }
        let Some(op) = self.operation.as_ref() else {
            return;
        };
        let Some(host) = self.host.as_ref() else {
            return;
        };
        if matches!(op.step, Step::Read) {
            return;
        }
        match op
            .ticket
            .ready_for_focus(host, matches!(op.step, Step::AwaitOnceReturn))
        {
            Err(e) => self.resolve(Verified::Failed(e)),
            Ok(false) => (),
            Ok(true) => {
                let permit = op.ticket.write_permit(host);
                if matches!(op.step, Step::AwaitDirectRelease | Step::AwaitOnceReturn) {
                    let Some(generation) = op.ticket.generation else {
                        self.resolve(Verified::Failed(Fault::Unavailable));
                        return;
                    };
                    let load = if self.has_paste_rules() {
                        ReadCommand::DirectInput
                    } else {
                        ReadCommand::Direct
                    };
                    let read = load(op.ticket.id, generation, self.policy.clone(), permit);
                    match self.workers.read(read) {
                        Ok(()) => self.operation.as_mut().unwrap().step = Step::Read,
                        Err(e) => self.resolve(Verified::Failed(e)),
                    }
                    return;
                }
                let Step::Focus(data) = &op.step else { return };
                match self.workers.write(&op.ticket, data.clone(), permit) {
                    Err(e) => self.resolve(Verified::Failed(e)),
                    Ok(()) => self.operation.as_mut().unwrap().step = Step::Write,
                }
            }
        }
    }
    fn observe(&mut self, result: Result<Observation, Fault>) {
        if !matches!(result, Ok(Observation::Unchanged)) {
            self.clear_capture_marker();
            self.latest = None;
            self.cancel_field_paste();
            self.check_replace_confirmation();
        }
        if self.baseline == Baseline::Empty
            && matches!(
                result,
                Ok(Observation::Captured(..) | Observation::Skipped(..))
            )
        {
            self.baseline = Baseline::Versioned;
        }
        match result {
            Ok(Observation::EmptyBaseline) => {
                // An empty start is ready to monitor, never ready to submit.
                self.retire_capture_notice();
                self.baseline = Baseline::Empty;
                self.capture_issue = None
            }
            Ok(Observation::Baseline(_)) => {
                self.retire_capture_notice();
                self.baseline = Baseline::Versioned;
                self.capture_issue = None
            }
            Ok(Observation::Captured(g, snap)) => {
                self.capture_issue = None;
                self.observed_copy(g, snap);
            }
            // Our own publication may be reported on either side of Wrote.
            // It ends the old capture, but owns no separate user notice.
            Ok(Observation::Skipped(_, Fault::Expired) | Observation::Unchanged) => (),
            Ok(Observation::Skipped(_, e)) | Err(e) => {
                self.retire_capture_notice();
                self.capture_issue = Some(e);
                self.last_block = Some(e)
            }
        }
    }

    fn reconcile_history(&mut self) {
        if self
            .operation
            .as_ref()
            .and_then(|op| op.source)
            .is_some_and(|id| self.row(id).is_none())
        {
            self.invalidate();
            self.resume_monitor();
            self.message = Some("原记录已移出历史 · 取消未完成的操作");
        }
        self.reconcile_visible_rows();
    }

    fn reconcile_visible_rows(&mut self) {
        self.images.prune(&self.history);
        if !self.demo {
            self.ids.retain(|&id| self.history.get(id).is_some());
            self.matches.retain(|&id| self.history.get(id).is_some());
            self.prune_repeats();
            if let Some(id) = self.selected.entry()
                && self.row(id).is_none()
            {
                self.reads.forget(id);
                self.cancel_conflict();
                self.selected.select(None);
                self.message = Some("已选记录不再可用");
                if matches!(
                    self.screen,
                    Screen::Preview | Screen::Conflict | Screen::ConfirmReplace
                ) {
                    self.cards()
                }
            }
        }
    }

    fn receive(&mut self, message: Message) {
        match message {
            Message::Observed(lease, result) if lease.valid() => self.observe(result),
            Message::ReadStalled(token) if token.valid() && self.recording == Recording::On => {
                self.change_recording(Recording::Paused, false);
                self.capture_issue = Some(Fault::ReadStalled);
                self.message = Some(Fault::ReadStalled.message());
            }
            Message::ReadDenied(token) if token.valid() && self.recording == Recording::On => {
                self.set_recording(Recording::Paused);
                self.capture_issue = Some(Fault::ReadDenied);
                self.message = Some(Fault::ReadDenied.message());
            }
            Message::EmptyDestination(seq)
                if seq == self.visible_serial
                    && self.visible
                    && self.anchor.is_none()
                    && !self.busy()
                    && !self.locked
                    && !self.demo =>
            {
                if self.defer_for_draft(Destination::Empty) {
                    return;
                }
                // A later proof of emptiness may not arm an earlier selection.
                self.forget();
                if self.selected.entry().is_some() {
                    self.selected.select(None);
                    if self.screen == Screen::Preview {
                        self.cards();
                    }
                }
                self.empty_destination = true;
                if !self.ids.is_empty() {
                    self.inspection_hint("剪贴板为空，请选一条记录后确认复制");
                }
            }
            Message::Metadata(seq, result)
                if seq == self.visible_serial && self.visible && self.anchor.is_none() =>
            {
                match result {
                    Ok(g) => {
                        if self.defer_for_draft(Destination::Version(g)) {
                            return;
                        }
                        // Browsing while a token is unavailable is safe.
                        // Never attach a later generation to an earlier choice.
                        if self.selected.entry().is_some() {
                            self.selected.select(None);
                            if self.screen == Screen::Preview {
                                self.cards();
                            }
                            self.inspection_hint("已核对剪贴板 · 请重新选择记录");
                        }
                        self.empty_destination = false;
                        self.deferred_destination = None;
                        self.anchor = Some(g);
                    }
                    // The separate capture result owns the empty panel's status.
                    // An inspection can precede its baseline or arrive just after.
                    Err(Fault::Unavailable)
                        if self.recording == Recording::On
                            && self.baseline != Baseline::Versioned
                            && self.ids.is_empty() => {}
                    Err(e) => self.inspection_hint(e.message()),
                }
            }
            Message::FieldProof(token, result) if self.field_pending(token) => match result {
                Ok(meta) => self.field.as_mut().unwrap().proof = Some(meta),
                Err(e) => {
                    self.cancel_field_paste();
                    self.message = Some(e.message())
                }
            },
            Message::Processed(reply) => self.accept_processed(*reply),
            Message::DirectInput(id, snap) if self.once.as_ref().is_some_and(|p| p.id == id) => {
                self.finish_once(snap);
            }
            Message::DirectInput(id, snap) => self.direct_rules(id, snap),
            Message::Wrote(id, status) if self.handles_rewrite(id) => self.rewrite_finished(status),
            Message::Preview(reply) => self.receive_preview(*reply),
            Message::Simulation(report) => self.receive_simulation(report),
            Message::MaskChecked(token, ok) => self.finish_mask_check(token, ok),
            Message::Results(token, ids) if self.filter == Some(token) => {
                self.matches = ids.into_iter().filter(|i| self.ids.contains(i)).collect();
                self.filter = None;
            }
            Message::Direct(id, result)
                if self
                    .operation
                    .as_ref()
                    .is_some_and(|o| o.ticket.id == id && matches!(o.step, Step::Read)) =>
            {
                match result {
                    Ok(data) => {
                        self.operation.as_mut().unwrap().step = Step::Focus(data.map(Arc::new))
                    }
                    Err(e) => self.resolve(Verified::Failed(e)),
                }
            }
            Message::Wrote(id, status)
                if self
                    .operation
                    .as_ref()
                    .is_some_and(|o| o.ticket.id == id && matches!(o.step, Step::Write)) =>
            {
                self.resolve(status);
            }
            Message::Slow if self.epoch().pause_reason().is_none() => {
                self.capture_issue = Some(Fault::Busy)
            }
            _ => (),
        }
    }

    pub fn native_event(&mut self, ev: NativeEvent) {
        if self.quit {
            return;
        }
        // A fresh invocation supersedes the old UI effect even while the
        // write itself still prevents the panel from being opened again.
        if matches!(ev, NativeEvent::Panel(_) | NativeEvent::Show) {
            self.cancel_copy_dismissal();
        }
        if self.capture_key_event(&ev) {
            return;
        }
        match ev {
            NativeEvent::Quit => self.stop(),
            NativeEvent::Lock if !self.locked => {
                self.locked = true;
                self.retire_feedback();
                self.invalidate();
                self.storage_lock();
                self.history.clear();
                if self.policy.mask.take().is_some() {
                    self.mask_reset_required = true;
                    if self.recording == Recording::On {
                        self.recording = Recording::Paused;
                    }
                }
                // The OS can deliver Lock + Unlock in the same frame. Do not
                // let timing determine whether a global direct key survives.
                self.unbind_direct();
                self.last_receipt = None;
                self.resume_monitor();
                self.dismiss()
            }
            NativeEvent::Unlock if self.locked => {
                self.locked = false;
                if !self.storage_unlock() {
                    self.resume_monitor()
                }
            }
            NativeEvent::StopAll => self.set_recording(Recording::Stopped),
            NativeEvent::TogglePause
                if !self.locked && self.workers.events.closing_or_locking() =>
            {
                self.pause_before_close();
            }
            NativeEvent::TogglePause if !self.locked => self.toggle_pause(),
            NativeEvent::Panel(inv)
                if !self.locked
                    && (!self.busy()
                        || self.once.is_some()
                        || self.checking_mask()
                        || self.stalled()
                        || self.waiting_for_panel_release()) =>
            {
                if self.visible {
                    self.dismiss()
                } else {
                    self.open(inv)
                }
            }
            NativeEvent::Hide if self.visible => self.dismiss(),
            NativeEvent::Show if (!self.busy() || self.stalled()) && !self.locked => {
                if !self.visible {
                    self.open(Invocation::default())
                } else {
                    self.raise = true
                }
            }
            NativeEvent::ConfirmDirect(inv)
                if !self.busy() && !self.visible && self.recording != Recording::Stopped =>
            {
                self.dismiss_notice();
                if let Err(fault) = self.paused_hotkey(inv) {
                    self.forget();
                    if !self.locked && !self.quit {
                        self.last_receipt = Some(Receipt::Rejected(fault));
                        self.pending_notice = Some((Notice::Rejected(fault), None));
                    }
                }
            }
            NativeEvent::Direct(inv) if !self.busy() && self.recording != Recording::Stopped => {
                self.dismiss_notice();
                if let Err(e) = self.enhance(inv) {
                    if self.target.is_none() {
                        self.forget()
                    }
                    if !self.visible && !self.locked && !self.quit {
                        self.last_receipt = Some(Receipt::Rejected(e));
                        self.pending_notice = Some((Notice::Rejected(e), None));
                    }
                }
            }
            _ => (),
        }
    }
    pub fn pump(&mut self) {
        self.pump_with_pending_input(false)
    }
    pub fn pump_with_escape(&mut self, pending_escape: bool) {
        self.pump_with_pending_input(pending_escape)
    }
    /// Let the panel resolve queued cancellations before returning focus.
    /// This does not extend the confirmation ticket or defer revocation.
    pub fn pump_with_pending_input(&mut self, pending_input: bool) {
        if self.quit {
            return;
        }
        self.pending_panel_input = pending_input;
        let start = Instant::now();
        if let Some(host) = self.host.as_mut() {
            host.tick()
        }
        if let Some((token, until)) = self.notice_board
            && (start >= until
                || self.host.as_ref().and_then(Host::current_generation) != Some(token))
        {
            self.dismiss_notice();
        }
        self.expire_prompt();
        self.expire_once();
        let sending = self
            .operation
            .as_ref()
            .is_some_and(|op| op.ticket.intent.sends() && op.ticket.lease.valid());
        // A transient failure in this pass retires every related capability,
        // even if a second system probe would already report success.
        let lost_send = (self.direct_key.is_some()
            || sending
            || self.target.is_some()
            || self.send_enabled && self.automation.last.is_some())
            && !self.can_send();
        if lost_send {
            self.automation.last = None;
        }
        if self.direct_key.is_some() && lost_send {
            // Never silently reactivate a global key on a later permission grant.
            self.unbind_direct();
            self.message = Some("发送权限已失效 · 直接增强已解绑");
        }
        if sending && lost_send {
            // Revocation is irreversible for this operation. Keep only the
            // write receipt slot, even if permission is granted again.
            self.invalidate();
            self.resume_monitor();
            if self.operation.is_none() {
                if self.visible {
                    self.message = Some("发送权限已失效 · 未发送，请重新选择");
                } else {
                    self.last_receipt = Some(Receipt::Rejected(Fault::Denied));
                    self.pending_notice = Some((Notice::Rejected(Fault::Denied), None));
                }
            }
        }
        if self
            .field
            .as_ref()
            .is_some_and(|f| self.clock.now() >= f.deadline)
        {
            self.cancel_field_paste();
            self.message = Some("读取超时 · 搜索内容未改动");
        }
        if self.target.is_some() && lost_send {
            self.forget();
            self.cancel_conflict();
            self.selected.select(self.selected.entry());
            self.rebind_output();
            self.message = Some("发送权限已失效 · 重新确认可仅复制");
        }
        for i in 0..16 {
            if let Ok(signal) = self.workers.events.try_recv() {
                self.native_event(signal);
                if self.quit {
                    return;
                }
            } else if let Some(reply) = self
                .local
                .worker
                .as_mut()
                .and_then(crate::storage::Port::receive)
            {
                self.receive_storage(reply);
            } else if let Ok(message) = self.workers.messages.try_recv() {
                self.receive(message);
            } else if !self.receive_picture() {
                break;
            }
            if i == 15 || start.elapsed() >= Duration::from_millis(2) {
                self.wake();
                break;
            }
        }
        self.prune_history();
        self.drive_reads();
        self.advance();
        self.recover_access()
    }
}

pub fn examples() -> Vec<Arc<Entry>> {
    [
        (
            "Safari",
            "https://example.com/guide?id=42&utm_source=newsletter#install",
        ),
        (
            "备忘录",
            "出发前的清单\n备份项目文件和文档\n导出常用快捷键\n整理设备安装笔记",
        ),
        (
            "VS Code",
            "{\n  \"theme\": \"forest\",\n  \"padding\": 16,\n  \"compact\": true\n}",
        ),
        ("设计稿", "#006D60"),
        ("终端", "cargo test --locked\ncargo build --release"),
        ("备忘录", "资料整理\n检查剩余空间\n归档本次测试结果"),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (app, text))| {
        Arc::new(Entry {
            id: i as u64 + 1,
            committed: i as u64 + 1,
            data: HistoryBody::resident(Payload::plain(text)),
            origin: Origin::Verified(app.into()),
            seen: Instant::now() - Duration::from_secs((i * i * 33) as u64),
            protected: false,
            created_ms: now_ms().saturating_sub((i * i * 33_000) as u64),
            favorite: false,
            group: None,
            applied: vec![],
        })
    })
    .collect()
}
