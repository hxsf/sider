//! Drafts never enter the history collection. Event zero is reserved for one
//! ephemeral editor result, not allocated by the database or clipboard.
use super::*;
use crate::storage::{Command, Edit};

pub const EDIT_LIMIT: usize = 64 * 1024;
#[derive(Default)]
pub(super) struct Draft {
    editing: Option<Editor>,
    item: Option<Arc<Entry>>,
    parent: Option<u64>,
    saved: Option<u64>,
    transient: bool,
}
struct Editor {
    scope: u64,
    screen: Screen,
    original: Option<ViewKey>,
    empty: Option<Lease>,
}
impl<H: Host> Session<H> {
    pub(super) fn draft_row(&self) -> Option<&Arc<Entry>> {
        if let Some(parent) = self.draft.parent {
            self.history.get(parent)?;
        }
        self.draft.item.as_ref()
    }
    pub(super) fn discard_draft(&mut self) {
        self.draft = Draft::default();
        if self.selected.entry() == Some(0) {
            self.selected.select(None);
        }
    }
    pub fn editing_copy(&self) -> bool {
        self.draft.editing.as_ref().is_some_and(|e| {
            self.visible
                && !self.quit
                && !self.locked
                && !self.demo
                && e.scope == self.scope
                && e.screen == self.screen
                && e.empty
                    .as_ref()
                    .is_none_or(|lease| lease.valid() && !self.workers.events.pending_panel_close())
                && e.original.is_none_or(|key| {
                    self.selected.ready() == Some(key) && self.row(key.entry).is_some()
                })
        })
    }
    pub fn begin_edit(&mut self, edit: bool) -> Result<String, Fault> {
        if self.busy() || self.editing_copy() || self.searching() || self.trying_template() {
            return Err(Fault::Busy);
        }
        if !self.visible
            || self.locked
            || self.quit
            || self.demo
            || self.storage_busy()
            || !matches!(self.screen, Screen::Cards | Screen::Preview)
            || matches!(self.recording, Recording::Off | Recording::Stopped)
            || self.mask_reset_required
        {
            return Err(Fault::Denied);
        }
        let value = if edit {
            // Do not replace a suspended manual plan with an edit of its
            // input. A frozen result is reserved for an explicit copy.
            if self.rich_output() || self.preview().is_some_and(|p| p.bypass || p.frozen) {
                return Err(Fault::Denied);
            }
            let text = self.output_text().ok_or(Fault::Expired)?;
            if text.len() > EDIT_LIMIT {
                return Err(Fault::TooLarge);
            }
            text.to_owned()
        } else {
            String::new()
        };
        self.start_editor(edit, None)?;
        Ok(value)
    }

    /// A blank result cannot be submitted. Its dedicated editor retains the
    /// source restrictions and undo plan, never the target or output ticket.
    pub fn can_edit_empty(&self) -> bool {
        !self.demo
            && !self.storage_busy()
            && !self.mask_reset_required
            && !self.trying_template()
            && !self.searching()
            && !self.workers.events.pending_panel_close()
            && self.can_transform()
            && self.actions.auto.is_none()
            && self.selected_row().is_some()
            && self
                .preview()
                .is_some_and(|p| p.empty_cleanup() && !p.automatic && p.missing.is_none())
            && match self.recording {
                Recording::On => self.monitored_lease().is_ok(),
                Recording::Paused => true,
                Recording::Off | Recording::Stopped => false,
            }
    }

    pub fn begin_empty_edit(&mut self, view: ViewKey) -> Result<String, Fault> {
        if self.selected.ready() != Some(view) {
            return Err(Fault::Expired);
        }
        if !self.can_edit_empty() {
            return Err(Fault::Denied);
        }
        self.start_editor(true, Some(self.epoch().lease()))?;
        Ok(String::new())
    }

    fn start_editor(&mut self, edit: bool, empty: Option<Lease>) -> Result<(), Fault> {
        self.release_target();
        self.message = None;
        self.draft.editing = Some(Editor {
            scope: self.scope,
            screen: self.screen,
            original: if edit {
                Some(self.selected.ready().ok_or(Fault::Expired)?)
            } else {
                None
            },
            empty,
        });
        Ok(())
    }
    pub fn cancel_edit(&mut self) {
        self.draft.editing = None;
    }
    pub fn accept_edit(&mut self, text: &str) -> Result<(), Fault> {
        if !self.editing_copy() || self.busy() || self.mask_reset_required || self.storage_busy() {
            return Err(Fault::Expired);
        }
        if text.len() > EDIT_LIMIT {
            return Err(Fault::TooLarge);
        }
        if self
            .draft
            .editing
            .as_ref()
            .is_some_and(|e| e.empty.is_some())
            && text.trim().is_empty()
        {
            return Err(Fault::Invalid);
        }
        let data = self.policy.protect(Payload::plain(text))?;
        let from = self.draft.editing.as_ref().and_then(|e| e.original);
        let parent = match from.map(|key| key.entry) {
            Some(0) => self.draft.parent,
            other => other,
        };
        let original = parent
            .map(|id| self.history.get(id).ok_or(Fault::Expired))
            .transpose()?;
        let item = Entry {
            id: 0,
            committed: 0,
            data: HistoryBody::resident(data),
            origin: Origin::Manual,
            protected: self.policy.mask.is_some() || original.is_some_and(|v| v.protected),
            seen: Instant::now(),
            created_ms: original.map_or_else(now_ms, |v| v.created_ms),
            favorite: original.is_some_and(|v| v.favorite),
            group: None,
            applied: vec![],
        };
        let transient = from.is_some() && self.transient_output();
        self.preview_draft(item, parent, transient);
        Ok(())
    }
    pub(super) fn preview_once(&mut self, snapshot: Snapshot) {
        // A single-use request promises only plain text. It must not also
        // enable the original rich representation or retain a history ID.
        let item = Entry {
            id: 0,
            committed: 0,
            data: HistoryBody::resident(Payload::plain(snapshot.data.text)),
            origin: snapshot.origin,
            protected: snapshot.protected,
            seen: Instant::now(),
            created_ms: now_ms(),
            favorite: false,
            group: None,
            applied: vec![],
        };
        self.preview_draft(item, None, true);
    }
    fn preview_draft(&mut self, item: Entry, parent: Option<u64>, transient: bool) {
        self.discard_preview();
        self.draft = Draft {
            transient,
            editing: None,
            item: Some(Arc::new(item)),
            parent,
            saved: None,
        };
        self.selected.select(Some(0));
        self.screen = Screen::Preview;
        self.rebuild_preview(false);
    }
    pub fn is_draft(&self) -> bool {
        self.selected.entry() == Some(0) && self.draft_row().is_some()
    }

    pub fn transient_output(&self) -> bool {
        self.draft.transient
            || self.preview().is_some_and(|p| {
                !p.bypass && (p.transient || p.steps.contains(&crate::transform::Action::Template))
            })
    }
    pub fn can_save_copy(&self) -> bool {
        if self.trying_template() || self.transient_output() {
            return false;
        }
        self.screen == Screen::Preview
            && !self.busy()
            && !self.editing_copy()
            && !self.demo
            && self.is_saved()
            && !self.is_saving()
            && self.recording == Recording::On
            && !self.mask_reset_required
            && self.primed()
            && self.preview().is_some_and(|p| {
                p.ready()
                    && !p.frozen
                    && Some(p.view) == self.selected.ready()
                    && self.draft.saved != Some(p.request)
                    && (self.is_draft() || !p.steps.is_empty() && !p.bypass)
            })
    }
    pub fn save_copy(&mut self, view: ViewKey) -> Result<(), Fault> {
        // Releasing a target refreshes the view key, but keeps the reviewed
        // request. Only that same preview may receive the save failure.
        let request = self.preview().filter(|p| p.view == view).map(|p| p.request);
        let result = self.request_save(view);
        if let Err(fault) = result
            && self.visible
            && self.screen == Screen::Preview
            && self.preview().is_some_and(|p| Some(p.request) == request)
            && !self.busy()
        {
            self.report_save_failure(fault);
        }
        result
    }
    pub(super) fn report_save_failure(&mut self, fault: Fault) {
        self.message = Some(match fault {
            Fault::Busy if self.preview().is_some_and(|p| p.frozen) => {
                "队列繁忙，副本未保存。目标已释放，请重新选择"
            }
            Fault::Busy => "队列繁忙，副本未保存，请稍后重试",
            _ => fault.message(),
        });
        self.wake();
    }
    fn request_save(&mut self, view: ViewKey) -> Result<(), Fault> {
        if !self.can_save_copy() {
            return Err(Fault::Denied);
        }
        let preview = self
            .preview()
            .filter(|p| p.view == view)
            .ok_or(Fault::Expired)?;
        let request = preview.request;
        let data = self.output_payload(view)?;
        let parent = if view.entry == 0 {
            self.draft.parent
        } else {
            Some(view.entry)
        };
        let entry = self.row(view.entry).ok_or(Fault::Expired)?;
        let protected = entry.protected || self.policy.mask.is_some();
        let expires = (!entry.favorite).then(|| entry.created_ms.saturating_add(RETENTION_MS));
        let lease = self.monitored_lease()?;
        self.release_target();
        if self.check_manual(
            request,
            data.clone(),
            parent,
            protected,
            expires,
            lease.clone(),
        )? {
            self.message = None;
            self.wake();
            return Ok(());
        }
        let stamp = self.reserve_entry()?;
        self.try_enqueue(
            Command::Edit(Edit::SaveCopy {
                stamp,
                data,
                save: Default::default(),
                source: parent,
                protected,
                expires,
                lease,
                request,
            }),
            false,
        )?;
        self.message = None;
        self.wake();
        Ok(())
    }
    pub(super) fn copy_saved(&mut self, request: u64, id: u64) {
        if self.preview().is_some_and(|p| p.request == request) {
            self.draft.saved = Some(request);
            if !self.busy() {
                self.message = Some(
                    if self.history.get(id).is_some_and(|row| row.group.is_some()) {
                        "已另存到历史并归组 · 系统剪贴板未改变"
                    } else {
                        "已另存到历史 · 系统剪贴板未改变"
                    },
                );
            }
        }
    }
}
