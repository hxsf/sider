//! The panel sees committed history only. The storage worker, never a UI
//! callback, owns the database. No display index crosses this boundary.
use super::*;
use crate::storage::{Command, Edit, Effect, Error, Port, Reply, Response, Settings, State};
use std::collections::{BTreeMap, HashMap};

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Mode {
    #[default]
    Temporary,
    Opening,
    Saved,
    Failed(Error),
}
#[derive(Default)]
pub(super) struct Local {
    pub(super) worker: Option<Port>,
    pub(super) panel: shortcuts::PanelPreference,
    mode: Mode,
    floor: u64,
    // Only the last outstanding policy transition may rearm the watcher.
    control: Option<u64>,
    pub(super) template_change: Option<u64>,
    pub(super) rule_change: Option<u64>,
    pub(super) activating: bool,
    pub(super) ended_rules: bool,
    enabling: Option<u64>,
    reload_on_unlock: bool,
    interrupted: bool,
    favorites: bool,
    group: Option<String>,
    // Each visible representative owns only the other event IDs from its
    // frozen run. An eviction must never recruit a newer, identical copy.
    repeats: HashMap<u64, Vec<u64>>,
    pub(super) capture: Option<u64>,
    // A refusal carries only its command number, not its generation.
    // Bounded by the storage port's outstanding capture slots.
    capture_replies: HashMap<u64, u64>,
    next_expiry: Option<Instant>,
    // Wall time for the visible catalog, independent of SQL maintenance.
    visible_expiry: Option<u64>,
}

impl Local {
    fn include_expiry(&mut self, row: &Entry) {
        if let Some(at) = row.expires_ms() {
            self.visible_expiry = Some(self.visible_expiry.map_or(at, |old| old.min(at)));
        }
    }
}

impl<H: Host> Session<H> {
    pub(super) fn connect_storage(&mut self, root: Option<std::path::PathBuf>, wake: Wake) {
        match crate::storage::connect(root, wake) {
            Ok(mut worker) => {
                worker.budget = self.workers.budget.clone();
                self.local.worker = Some(worker);
                self.local.mode = Mode::Opening;
                self.enqueue(Command::Discover, true);
            }
            Err(e) => self.fail_library(e),
        }
    }

    /// Isolated UI harness with a fresh in-memory database. This entry point
    /// has no system path or key, and is not used by the shipping launcher.
    #[doc(hidden)]
    pub fn start_library_fixture(wake: impl Into<Wake>) -> std::io::Result<Self> {
        let wake = wake.into();
        let mut session = Self::start(wake.clone(), None)?;
        session.connect_storage(None, wake);
        Ok(session)
    }
    /// Replay a saved startup choice through the in-memory worker. No system
    /// profile, file or keychain is available to this fixture.
    #[doc(hidden)]
    pub fn start_panel_fixture(
        wake: impl Into<Wake>,
        choice: Option<Key>,
    ) -> std::io::Result<Self> {
        let mut session = Self::start_library_fixture(wake)?;
        // The profile-less harness starts with an immediate binding. Model
        // the deferred launch state before accepting any discovery result.
        if let Some(h) = session.host.as_mut()
            && h.bind(Binding::Panel, None).is_ok()
        {
            session.panel_key = None;
        }
        session.enqueue(Command::SavePanel(choice), false);
        session.enqueue(Command::Discover, true);
        Ok(session)
    }
    pub fn temporary_rules_ended(&self) -> bool {
        self.local.ended_rules
    }
    pub fn library_available(&self) -> bool {
        self.local.worker.is_some()
    }
    pub fn in_archive(&self) -> bool {
        self.archive
    }
    pub fn open_archive(&mut self) {
        if !self.can_manage()
            || self.recording == Recording::Off
            || self.screen != Screen::Cards
            || self.archive
            || self.editing_copy()
        {
            return;
        }
        self.release_target();
        self.discard_draft();
        self.discard_preview();
        self.scope = self.scope.wrapping_add(1);
        self.archive = true;
        self.change_search_scope();
        if self.recording == Recording::Stopped {
            self.freeze(false);
        }
        let selected = self.selected.entry().filter(|id| self.row(*id).is_some());
        self.selected.begin();
        self.selected.select(selected);
        self.message = None;
        self.wake()
    }
    pub fn close_archive(&mut self) {
        if !self.archive || !self.can_manage() {
            return;
        }
        if self.recording == Recording::Stopped {
            self.open(Invocation::default());
            return;
        }
        self.release_target();
        self.cards();
        self.archive = false;
        self.scope = self.scope.wrapping_add(1);
        self.change_search_scope();
        self.message = None;
        self.wake()
    }
    pub fn library_loading(&self) -> bool {
        self.local.mode == Mode::Opening
    }
    pub(super) fn can_monitor(&self) -> bool {
        self.local.control.is_none() && !self.local.activating && !self.storage_busy()
    }
    pub fn is_saved(&self) -> bool {
        self.local.mode == Mode::Saved
    }
    pub fn is_saving(&self) -> bool {
        self.checking_manual() || self.local.worker.as_ref().is_some_and(Port::pending)
    }
    pub fn library_blocked(&self) -> bool {
        matches!(self.local.mode, Mode::Failed(_))
    }
    // Keep a single, complete explanation for the panel and screen readers.
    pub const INTERRUPTED_PAUSE: &'static str = "上次未正常退出，记录已暂停。请核对后继续";
    pub const INTERRUPTED_MASK: &'static str = "上次未正常退出，已暂停。请先重新设置遮盖词";
    pub const RESET_MASK: &'static str = "请重新设置遮盖词，再继续记录";

    // Do not latch an interrupted startup into the clipboard receipt. The
    // first panel invocation may occur long after the profile was opened.
    pub(super) fn recovery_note(&self) -> Option<&'static str> {
        if !self.is_saved() || self.demo {
            return None;
        }
        match self.recording {
            Recording::Stopped if self.local.interrupted => Some("上次未正常退出，仍为全部停止"),
            Recording::Paused if self.local.interrupted && self.mask_reset_required => {
                Some(Self::INTERRUPTED_MASK)
            }
            Recording::Paused if self.local.interrupted => Some(Self::INTERRUPTED_PAUSE),
            Recording::Paused | Recording::Stopped if self.mask_reset_required => {
                Some(Self::RESET_MASK)
            }
            _ => None,
        }
    }
    /// A rejected capture must supersede the previous generation's rule
    /// note. A Busy submission has its own message and is not handled here.
    pub fn capture_notice(&self) -> Option<(&'static str, bool)> {
        if let Some(fault @ (Fault::ReadDenied | Fault::ReadStalled)) = self.capture_issue {
            Some((fault.message(), true))
        } else if self.capture_issue == Some(Fault::Busy) {
            Some(("处理繁忙，这一条未保存", true))
        } else if let Some(note) = self.rule_note() {
            Some((note, self.capture_issue.is_some()))
        } else {
            self.capture_issue.map(|fault| (fault.message(), true))
        }
    }
    pub fn library_note(&self) -> Option<&'static str> {
        if self.demo {
            return None;
        }
        match self.local.mode {
            Mode::Opening => Some(if self.local.enabling.is_some() {
                "正在启用本机历史…"
            } else {
                "正在打开本机历史…"
            }),
            Mode::Failed(e) => Some(e.message()),
            _ if self.saving_panel_shortcut() => Some("正在保存面板快捷键…"),
            Mode::Saved if self.is_saving() => Some(if self.recording == Recording::Stopped {
                "正在保存全部停止状态…"
            } else if self.recording == Recording::Paused {
                "正在暂停并保存…"
            } else {
                "正在保存到本机…"
            }),
            Mode::Temporary if self.is_saving() => Some("正在清理本机历史…"),
            _ => None,
        }
    }
    pub fn history_bytes(&self) -> usize {
        self.history.total_bytes()
    }
    pub fn saved_count(&self) -> usize {
        self.history
            .snapshot()
            .iter()
            .filter(|e| e.favorite)
            .count()
    }
    pub fn groups(&self) -> Vec<String> {
        self.group_counts().into_keys().collect()
    }
    /// Counts refer to live events, including repeats and ordinary members.
    pub fn group_counts(&self) -> BTreeMap<String, usize> {
        let mut groups = BTreeMap::new();
        for row in self.history.snapshot() {
            if let Some(name) = &row.group {
                *groups.entry(name.clone()).or_default() += 1;
            }
        }
        groups
    }
    pub fn current_group(&self) -> Option<&str> {
        self.local.group.as_deref()
    }
    pub fn favorites_only(&self) -> bool {
        self.local.favorites
    }
    pub fn repeat_count(&self, id: u64) -> usize {
        1 + self.local.repeats.get(&id).map_or(0, Vec::len)
    }
    pub(super) fn prune_repeats(&mut self) {
        if self.ids.is_empty() {
            self.local.repeats.clear();
            return;
        }
        self.local.repeats.retain(|&head, members| {
            if self.history.get(head).is_none() {
                return false;
            }
            members.retain(|&id| self.history.get(id).is_some());
            !members.is_empty()
        });
    }
    pub fn release_target(&mut self) {
        self.cancel_copy_dismissal();
        self.cancel_field_paste();
        self.cancel_conflict();
        self.forget();
        self.selected.select(self.selected.entry());
        self.rebind_output();
    }

    fn settings(&self) -> Settings {
        Settings {
            images: self.policy.images,
            recording: self.recording,
            panel_key: self.preferred_panel_key(),
            strict: self.policy.strict,
            excluded: self.policy.excluded.clone(),
            mask: self.policy.mask.is_some() || self.mask_reset_required,
        }
    }
    pub(super) fn storage_busy(&self) -> bool {
        self.library_blocked() || self.local.mode == Mode::Opening
    }
    pub(super) fn pause_before_close(&mut self) {
        if self.library_loading() {
            // The opener may have committed but not delivered its settings.
            // Order the pause after that open and before Lock or Finish.
            self.enqueue(Command::Edit(Edit::PauseIfRecording), false);
        } else if self.recording == Recording::On {
            self.change_recording(Recording::Paused, false);
        }
    }

    // A control event can invalidate the reader's notice before pump sees it.
    // Queue only the pause, after any pending settings edit and before Lock or
    // Finish. During Enable the UI is already paused but the new store may be On.
    pub(super) fn persist_reader_pause(&mut self) {
        if self.epoch().pause_reason().is_some()
            && (self.is_saved() && self.recording == Recording::On
                || self.library_loading()
                    && self.local.enabling.is_some()
                    && !self.local.reload_on_unlock)
        {
            self.enqueue(Command::Edit(Edit::PauseIfRecording), false);
        }
    }

    pub(super) fn persist_pending_quit(&mut self) {
        if self.is_saved() || self.library_loading() {
            let edit = match self.workers.events.take_quit_preference() {
                Some(NativeEvent::StopAll) => Edit::StopAll,
                Some(NativeEvent::TogglePause) => Edit::PauseIfRecording,
                _ => return self.persist_reader_pause(),
            };
            self.enqueue(Command::Edit(edit), false);
        }
    }
    pub(super) fn persist_full_stop(&mut self) {
        // Queue before a possible lock or quit. Never replace an opening
        // library's unknown policy, exclusions or shortcut with UI defaults.
        if self.is_saved() || self.library_loading() {
            self.enqueue(Command::Edit(Edit::StopAll), false);
        }
    }
    pub fn enable_library(&mut self) {
        if !self.library_available()
            || self.storage_busy()
            || self.is_saved()
            || self.recording == Recording::Stopped
            || self.is_saving()
            || self.quit
            || self.locked
            || self.demo
            || self.busy()
            || self.mask_reset_required
            || !self.has_platform()
        {
            return;
        }
        let mut settings = self.settings();
        settings.recording = Recording::On;
        self.retire_feedback();
        self.invalidate();
        if self.recording != Recording::Off {
            self.recording = Recording::Paused;
        }
        self.unbind_direct();
        self.resume_monitor();
        self.local.enabling = Some(self.scope);
        self.local.mode = Mode::Opening;
        self.enqueue(Command::Enable(settings), true);
        self.wake();
    }
    pub fn retry_library(&mut self) {
        if self.quit || self.locked || self.busy() || self.is_saving() || !self.library_blocked() {
            return;
        }
        if self.local.worker.is_none() {
            return;
        }
        let command = if self.local.enabling.is_some() {
            let mut settings = self.settings();
            if self.recording != Recording::Stopped {
                settings.recording = Recording::On;
            }
            Command::Enable(settings)
        } else {
            Command::Retry
        };
        self.local.mode = Mode::Opening;
        self.enqueue(command, true);
        if self.recording == Recording::Stopped {
            self.persist_full_stop();
        }
        self.wake();
    }
    pub(super) fn enqueue(&mut self, cmd: Command, barrier: bool) {
        let _ = self.try_enqueue(cmd, barrier);
    }
    pub(super) fn try_enqueue(&mut self, cmd: Command, barrier: bool) -> Result<(), Fault> {
        let capture = match &cmd {
            Command::Edit(Edit::Capture { generation, .. }) => Some(*generation),
            _ => None,
        };
        let controls = matches!(
            &cmd,
            Command::Edit(Edit::Configure(..) | Edit::PauseIfRecording | Edit::StopAll)
        );
        let rule_change = matches!(&cmd, Command::Edit(Edit::Rules { .. }));
        let template_change = matches!(&cmd, Command::Edit(Edit::Template(..)));
        let Some(lib) = self.local.worker.as_mut() else {
            return Err(Fault::Unavailable);
        };
        match lib.submit(cmd) {
            Ok(number) => {
                if let Some(generation) = capture {
                    self.local.capture_replies.insert(number, generation);
                }
                if barrier {
                    self.local.floor = number;
                    // Reads below this barrier will not reach the coordinator.
                    self.reads.clear();
                }
                if rule_change {
                    self.local.rule_change = Some(number);
                }
                if template_change {
                    self.local.template_change = Some(number);
                }
                if controls {
                    self.local.control = Some(number);
                }
            }
            Err(Error::Refused(Fault::Busy)) if capture.is_some() => {
                if capture == self.local.capture {
                    self.clear_capture_marker();
                    self.retire_capture_notice();
                    self.capture_issue = Some(Fault::Busy);
                    self.wake();
                }
                return Err(Fault::Busy);
            }
            Err(Error::Refused(Fault::Busy)) => return Err(Fault::Busy),
            Err(error) => {
                self.fail_library(error);
                return Err(Fault::Unavailable);
            }
        }
        Ok(())
    }
    fn fail_library(&mut self, error: Error) {
        self.local.mode = Mode::Failed(error);
        if !self.tray() && !self.locked && !self.quit {
            self.bind_default_panel();
        }
        self.local.activating = false;
        self.templates = Default::default();
        self.automation = Default::default();
        self.local.control = None;
        self.retire_feedback();
        self.invalidate();
        if self.recording == Recording::On {
            self.recording = Recording::Paused;
        }
        self.send_enabled = false;
        self.unbind_direct();
        if let Some(host) = self.host.as_mut() {
            host.set_send_enabled(false)
        }
        self.resume_monitor();
        if self.local.enabling.is_none() {
            self.history.clear();
        }
        if !self.demo {
            self.reset_view();
            self.screen = Screen::Start;
        }
        self.message = Some(error.message());
        self.wake();
    }
    pub(super) fn persist_controls(&mut self, clear: bool) {
        if !self.is_saved() {
            return;
        }
        let settings = self.settings();
        self.enqueue(Command::Edit(Edit::Configure(settings, clear)), clear);
        if self.recording == Recording::Off && self.is_saved() {
            self.local.interrupted = false;
            self.history = History::default();
            self.templates = Default::default();
            self.automation = Default::default();
            self.local.mode = Mode::Temporary;
            self.reset_filter();
            self.save_startup_shortcut();
        }
    }
    pub(super) fn clear_capture_marker(&mut self) {
        self.cancel_rewrite();
        self.local.capture = None;
    }
    pub(super) fn persist_capture(
        &mut self,
        stamp: RecordStamp,
        generation: u64,
        snap: Snapshot,
        applied: Vec<crate::rules::Pin>,
        save: crate::rules::SaveOptions,
    ) {
        let Ok(lease) = self.monitored_lease() else {
            return;
        };
        self.enqueue(
            Command::Edit(Edit::Capture {
                stamp,
                data: snap.data,
                origin: snap.origin,
                applied,
                save,
                protected: snap.protected,
                generation,
                lease,
            }),
            false,
        );
    }
    pub(super) fn storage_lock(&mut self) {
        self.persist_reader_pause();
        if self.local.mode == Mode::Temporary && !self.rules().entries.is_empty() {
            // An ephemeral exclusion must never silently disappear while
            // recording continues. A new session requires explicit consent.
            self.local.ended_rules = true;
            self.recording = Recording::Off;
            self.send_enabled = false;
            if let Some(h) = self.host.as_mut() {
                h.set_send_enabled(false)
            }
        }
        self.templates = Default::default();
        self.automation = Default::default();
        self.local.capture = None;
        self.local.control = None;
        self.local.reload_on_unlock = self.is_saved() || self.library_loading();
        if self.local.reload_on_unlock {
            self.local.mode = Mode::Opening;
            self.policy = Policy::default();
            self.enqueue(Command::Lock, true);
        }
        self.reset_filter();
    }
    pub(super) fn storage_unlock(&mut self) -> bool {
        if !std::mem::take(&mut self.local.reload_on_unlock) {
            return false;
        }
        self.local.mode = Mode::Opening;
        self.enqueue(Command::Unlock, true);
        true
    }
    pub(super) fn close_storage(&mut self) {
        if !self.library_blocked()
            && let Some(worker) = self.local.worker.as_mut()
        {
            worker.close()
        }
    }
    pub(super) fn receive_storage(&mut self, reply: Reply) {
        let capture = self.local.capture_replies.remove(&reply.number);
        // Even a reply superseded by a control barrier settles the gate.
        let rule_ack = self.local.rule_change == Some(reply.number);
        let resume_rules = rule_ack && std::mem::take(&mut self.local.activating);
        if rule_ack {
            self.local.rule_change = None;
            self.automation.publication = None;
        }
        if self.local.template_change == Some(reply.number) {
            self.local.template_change = None;
        }
        if self.quit
            || (self.locked || reply.number < self.local.floor)
                && !matches!(reply.result, Ok(Response::PanelSaved(_)))
        {
            return;
        }
        match reply.result {
            Ok(Response::Read(reply_data)) => self.receive_read(reply.number, reply_data),
            Ok(Response::PanelSaved(ok)) => self.panel_saved(reply.number, ok),
            Ok(Response::Locked | Response::NoChange) | Err(Error::Cancelled) => (),
            Ok(Response::CopyRefused(request, error)) => {
                if self.preview().is_some_and(|p| p.request == request) && !self.busy() {
                    self.message = Some(match error {
                        Error::Cancelled => "这份副本已过期，未保存",
                        other => other.message(),
                    });
                    self.wake();
                }
            }
            Err(Error::Refused(f)) if capture.is_some() => {
                if capture == self.local.capture && self.monitored_lease().is_ok() {
                    self.capture_refused(f);
                    self.wake();
                }
            }
            Err(Error::Refused(f)) => {
                self.capture_issue = Some(f);
                self.message = Some(Error::Refused(f).message());
            }
            Err(err) => self.fail_library(err),
            Ok(Response::Inactive {
                panel_key,
                unreadable,
            }) => {
                self.local.control = None;
                self.local.interrupted = false;
                self.local.mode = Mode::Temporary;
                self.local.enabling = None;
                self.recording = Recording::Off;
                self.restore_panel_shortcut(panel_key, unreadable);
                if let Some(note) = self.panel_shortcut_note() {
                    self.message = Some(note);
                }
                self.wake();
            }
            Ok(Response::Loaded(
                State {
                    history,
                    settings,
                    templates,
                    rules,
                },
                interrupted,
            )) => {
                self.templates = templates;
                self.automation = Default::default();
                self.automation.book = rules;
                self.local.control = self.local.control.filter(|n| *n > reply.number);
                self.retire_feedback();
                self.invalidate();
                self.reset_filter();
                let initial_enable = self.local.enabling.take();
                self.local.ended_rules = false;
                self.local.mode = Mode::Saved;
                self.local.interrupted =
                    interrupted || (self.local.interrupted && settings.recording != Recording::On);
                self.local.next_expiry = Some(Instant::now() + Duration::from_secs(60));
                self.history = history;
                self.policy.images = settings.images;
                self.policy.strict = settings.strict;
                self.policy.excluded = settings.excluded;
                if initial_enable.is_none() {
                    self.policy.mask = None;
                }
                self.mask_reset_required = settings.mask && self.policy.mask.is_none();
                // A failed save must not silently downgrade a requested stop
                // to ordinary pause on a subsequent successful open.
                let retry_stop = self.recording == Recording::Stopped
                    && settings.recording != Recording::Stopped;
                self.recording = if retry_stop || settings.recording == Recording::Stopped {
                    Recording::Stopped
                } else if self.mask_reset_required {
                    Recording::Paused
                } else {
                    settings.recording
                };
                self.send_enabled = false;
                self.unbind_direct();
                if let Some(host) = self.host.as_mut() {
                    host.set_send_enabled(false)
                }
                self.restore_panel_shortcut(settings.panel_key, false);
                if retry_stop && self.local.control.is_none() {
                    self.persist_full_stop();
                }
                self.resume_monitor();
                if self.visible
                    && !self.demo
                    && (self.screen == Screen::Start || initial_enable == Some(self.scope))
                {
                    self.open(Invocation::default())
                }
                self.message = self.recovery_note().or_else(|| self.panel_shortcut_note());
                self.wake();
            }
            Ok(Response::Committed(history, effect, templates, rules)) => {
                if effect == Effect::Control && self.local.control == Some(reply.number) {
                    self.local.control = None;
                    if self.recording == Recording::On {
                        self.local.interrupted = false;
                        self.resume_monitor();
                    }
                    self.wake();
                }
                if !self.is_saved() {
                    return;
                }
                // Only committed membership changes invalidate a grouping
                // receipt. Edits to another event, even a repeat, leave it alone.
                if let Some(id) = self.live.saved_notice
                    && self
                        .history
                        .get(id)
                        .zip(history.get(id))
                        .is_none_or(|(before, after)| before.group != after.group)
                {
                    self.retire_capture_notice();
                }
                self.history = history;
                self.automation.book = rules;
                self.templates = templates;
                if let Effect::Captured { id, .. } | Effect::SavedCopy { id, .. } = effect {
                    if self.visible
                        && !self.demo
                        && let Some(row) = self.history.get(id)
                    {
                        self.local.include_expiry(row);
                    }
                    self.on_saved(id);
                }
                if let Effect::SavedCopy { request, id } = effect {
                    self.copy_saved(request, id);
                }
                if let Effect::Captured {
                    generation,
                    id,
                    plain_text,
                } = effect
                    && self.local.capture == Some(generation)
                    && self.recording == Recording::On
                {
                    self.latest = Some((generation, id));
                    self.note_saved_format(id, plain_text);
                    self.dispatch_rewrite(generation);
                }
                if let Effect::Changed = effect {
                    self.refresh_existing();
                }
                self.reconcile_history();
                self.leave_expired_group();
                self.wake();
            }
        }
        if resume_rules && self.recording == Recording::On && self.can_monitor() {
            self.resume_monitor();
        }
    }

    // Reconcile an expired preview before falling back to history.
    fn leave_expired_group(&mut self) {
        if self.visible
            && self.screen == Screen::Cards
            && self.ids.is_empty()
            && self.group_disappeared()
        {
            self.refresh_existing();
        }
    }

    /// A scheduled redraw may precede the next coordinator update. Retire
    /// stale IDs in either path, without polling the provider or moving the
    /// frozen commit cutoff. Physical pruning keeps its normal schedule.
    pub fn expire_visible_history(&mut self) -> Option<Duration> {
        if !self.visible
            || self.demo
            || self.locked
            || self.quit
            || !self.is_saved()
            || self.recording == Recording::Stopped && !self.archive
            || !matches!(
                self.screen,
                Screen::Cards | Screen::Preview | Screen::Conflict | Screen::ConfirmReplace
            )
        {
            return None;
        }
        let at = self.local.visible_expiry?;
        let now = now_ms();
        if now >= at {
            self.local.visible_expiry = self.history.next_expiry_after(now);
            self.reconcile_visible_rows();
            self.leave_expired_group();
        }
        let next = self.local.visible_expiry?;
        Some(Duration::from_millis(next.saturating_sub(now).max(1)))
    }

    pub(super) fn prune_history(&mut self) {
        self.expire_visible_history();
        if !self.is_saved() || self.locked || self.quit || self.is_saving() {
            return;
        }
        if self.local.next_expiry.is_none_or(|at| Instant::now() >= at) {
            self.local.next_expiry = Some(Instant::now() + Duration::from_secs(60));
            self.reconcile_history();
            self.enqueue(Command::Edit(Edit::Prune), false);
        }
    }

    fn active_filter(&self, id: u64) -> bool {
        self.history.get(id).is_some_and(|e| {
            (!self.local.favorites || e.favorite)
                && self
                    .local
                    .group
                    .as_ref()
                    .is_none_or(|g| e.group.as_ref() == Some(g))
        })
    }
    pub(super) fn reset_filter(&mut self) {
        self.local.group = None;
        self.local.favorites = false;
        self.local.repeats.clear();
    }
    pub(super) fn visible_rows(&mut self) -> Vec<u64> {
        let mut ids = Vec::new();
        let mut previous: Option<Arc<Entry>> = None;
        self.local.repeats.clear();
        self.local.visible_expiry = None;
        for e in self.history.snapshot() {
            if self.is_saved() {
                self.local.include_expiry(&e);
            }
            if e.committed > self.committed_at_open {
                continue;
            }
            if !self.active_filter(e.id) {
                previous = None;
                continue;
            }
            if self.is_saved()
                && !e.favorite
                && previous
                    .as_ref()
                    .is_some_and(|p| !p.favorite && p.same_run(&e))
            {
                let first = *ids.last().unwrap();
                self.local.repeats.entry(first).or_default().push(e.id);
            } else {
                ids.push(e.id);
            }
            previous = Some(e);
        }
        ids
    }
    pub(super) fn filtered_new_items(&self) -> usize {
        if !self.local.favorites && self.local.group.is_none() {
            return self.history.count_after(self.committed_at_open);
        }
        self.history
            .snapshot()
            .iter()
            .filter(|e| e.committed > self.committed_at_open)
            .filter(|e| self.active_filter(e.id))
            .count()
    }
    fn group_disappeared(&self) -> bool {
        self.current_group().is_some_and(|name| {
            !self
                .history
                .snapshot()
                .iter()
                .any(|row| row.group.as_deref() == Some(name))
        })
    }
    fn refresh_existing(&mut self) {
        if self.demo || !self.visible || self.screen == Screen::Start {
            return;
        }
        // An empty group has no independent record. Go back to history
        // without selecting the former member, or a different row in its place.
        let active = if self.group_disappeared() {
            self.local.group = None;
            None
        } else {
            self.selected.entry()
        };
        self.ids = self.visible_rows();
        if self.query.is_empty() {
            self.matches = self.ids.clone();
            self.selected
                .select(active.filter(|id| self.ids.contains(id)));
        } else {
            self.reads.cancel_scan();
            self.apply_filter();
        }
    }
    pub fn set_favorites_only(&mut self, only: bool) {
        if !self.can_manage() || !self.is_saved() {
            return;
        }
        self.release_target();
        self.local.favorites = only;
        self.local.group = None;
        self.committed_at_open = self.history.committed();
        self.selected.select(None);
        self.screen = Screen::Cards;
        self.refresh_existing();
        self.wake();
    }
    pub fn filter_group(&mut self, group: Option<String>) {
        if !self.can_manage() || !self.is_saved() {
            return;
        }
        if group.as_ref().is_some_and(|g| !self.groups().contains(g)) {
            return;
        }
        self.release_target();
        self.local.favorites = false;
        self.local.group = group;
        self.committed_at_open = self.history.committed();
        self.selected.select(None);
        self.screen = Screen::Cards;
        self.refresh_existing();
        self.wake();
    }
    fn can_manage(&self) -> bool {
        self.visible
            && !self.demo
            && !self.locked
            && !self.quit
            && !self.busy()
            && !self.storage_busy()
    }
    fn edit_library(&mut self, edit: Edit) {
        if !self.is_saved() || !self.can_manage() || self.is_saving() {
            return;
        }
        self.release_target();
        self.message = None;
        self.enqueue(Command::Edit(edit), false);
        self.wake();
    }
    pub fn toggle_favorite(&mut self, id: u64) {
        if !self.matches.contains(&id) {
            return;
        }
        if let Some(e) = self.history.get(id) {
            self.edit_library(Edit::Favorite(id, !e.favorite));
        }
    }
    pub fn set_entry_group(&mut self, id: u64, group: Option<String>) {
        if self.matches.contains(&id) && self.history.get(id).is_some() {
            self.edit_library(Edit::Group(id, group));
        }
    }
    pub fn rename_group(&mut self, old: &str, new: &str) {
        if group_name(new).is_err() || !self.groups().iter().any(|g| g == old) {
            self.message = Some("请检查分组名称");
            return;
        }
        if self.groups().iter().any(|g| g != old && g == new.trim()) {
            self.message = Some("已有同名分组，请换个名称");
            return;
        }
        if self.current_group() == Some(old) && self.can_manage() && !self.is_saving() {
            self.local.group = Some(new.trim().to_owned());
        }
        self.edit_library(Edit::ChangeGroup(old.into(), Some(new.into())));
    }
    pub fn dissolve_group(&mut self, name: &str) {
        self.edit_library(Edit::ChangeGroup(name.into(), None));
    }
    pub fn delete_entry(&mut self, id: u64) {
        if !self.can_manage()
            || self.is_saving()
            || !self.matches.contains(&id)
            || self.history.get(id).is_none()
        {
            return;
        }
        self.release_target();
        self.discard_preview();
        self.selected.select(None);
        self.ids.retain(|i| *i != id);
        self.matches.retain(|i| *i != id);
        self.local.repeats.remove(&id);
        if self.live.saved_notice == Some(id) {
            self.retire_capture_notice();
        }
        if self.latest.is_some_and(|(_, e)| e == id) {
            self.latest = None
        }
        if self.screen == Screen::Preview {
            self.screen = Screen::Cards;
        }
        self.workers.cancel_search();
        self.filter = None;
        self.reads.cancel_scan();
        // Retire the row from this view immediately, including re-open and
        // callbacks queued before the command. The worker still owns the
        // last committed state and reports any failure to persist the edit.
        self.reads.forget(id);
        self.history.remove(id);
        self.images.prune(&self.history);
        if self.is_saved() {
            self.edit_library(Edit::Delete(id))
        } else {
            self.refresh_existing();
            self.wake();
        }
    }
    pub fn clear_unstarred(&mut self) {
        if !self.can_manage() || self.is_saving() || !self.is_saved() {
            return;
        }
        self.retire_feedback();
        self.invalidate();
        self.history.clear_unstarred();
        self.enqueue(Command::Edit(Edit::ClearUnstarred), true);
        self.resume_monitor();
        self.open(Invocation::default());
    }
}
