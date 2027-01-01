//! A preview holds one immutable input identity. Every change consumes the
//! previous presentation, including a no-op, undo and temporary bypass.
use super::*;
use crate::transform::{Action, Instruction, MAX_STEPS, Preview, Work};

/// The first two choices use the approved original. Processing always
/// starts there as well, and never carries its HTML into a changed result.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum ManualOutput {
    Rich,
    Plain,
    Processed,
}

#[derive(Default)]
pub(super) struct Actions {
    pub(super) plan: Vec<Instruction>,
    pub(super) trying: bool,
    pub(super) rich: bool,
    pub(super) rich_allowed: bool,
    pub(super) auto: Option<crate::transform::Automatic>,
    pub(super) filling_rule: Option<crate::rules::Missing>,
    pub(super) shown: Option<Preview>,
}

impl<H: Host> Session<H> {
    pub fn preview(&self) -> Option<&Preview> {
        let current = self.actions.shown.as_ref()?;
        (self.visible
            && !self.locked
            && !self.quit
            && matches!(
                self.screen,
                Screen::Preview | Screen::Conflict | Screen::ConfirmReplace
            )
            && self.selected.entry() == Some(current.view.entry)
            && self.row(current.view.entry).is_some())
        .then_some(current)
    }
    pub fn output_text(&self) -> Option<&str> {
        if self.picture_selected() {
            return None;
        }
        if self.actions.shown.is_some() {
            let p = self.preview()?;
            if !p.ready() {
                return None;
            }
            return p.result.as_ref().map(|v| v.text.as_str());
        }
        Some(self.selected_row()?.inline()?.text.as_str())
    }
    pub(super) fn output_payload(&self, view: ViewKey) -> Result<Arc<Payload>, Fault> {
        let data = if self.actions.shown.is_some() {
            let p = self
                .preview()
                .filter(|p| p.view == view && p.ready())
                .ok_or(Fault::Expired)?;
            p.result.as_ref().ok_or(Fault::Expired)?
        } else {
            self.selected_row()
                .filter(|r| r.id == view.entry && self.history.get(r.id).is_some())
                .and_then(|r| r.inline())
                .ok_or(Fault::Expired)?
        };
        Ok(if data.html.is_none() || self.rich_output() {
            data.clone()
        } else {
            Arc::new(Payload::plain(data.text.clone()))
        })
    }

    pub(super) fn discard_preview(&mut self) {
        self.actions.rich = false;
        self.actions.rich_allowed = false;
        self.actions.trying = false;
        self.actions.auto = None;
        self.actions.filling_rule = None;
        if let Some(p) = self.actions.shown.take() {
            if p.pending {
                self.workers.cancel_search();
            }
            self.actions.plan.clear();
            if self.selected.ready() == Some(p.view) {
                self.selected.select(Some(p.view.entry));
            }
        }
    }
    // A conflict is a new confirmation of the same output, never a new
    // transformation. A receipt cannot borrow an unrelated row's result.
    pub(super) fn rebind_output(&mut self) {
        if self.target.is_none() && self.actions.auto.take().is_some() {
            if self.trying_template() || self.actions.shown.as_ref().is_none_or(|p| !p.ready()) {
                self.selected.select(None);
                self.cards();
                return;
            }
            // U11 retains exactly the reviewed bytes for a deliberate copy.
            // No further computation may refer to the lost target or fields.
            self.actions.plan.clear();
            if let Some(p) = self.actions.shown.as_mut() {
                p.frozen = true;
                p.automatic_result = None;
                p.params.clear();
                p.notice = Some("目标已释放，只能复制当前结果或返回重选".into());
            }
        }
        if let Some(p) = self.actions.shown.as_mut()
            && let Some(key) = self.selected.ready()
            && p.view.entry == key.entry
            && p.view.session == key.session
        {
            if p.pending {
                self.rebuild_preview(false)
            } else {
                p.view = key;
            }
        }
    }
    pub fn open_preview(&mut self) {
        if !self.visible
            || self.busy()
            || self.locked
            || self.quit
            || !self.demo && self.recording == Recording::Stopped
            || !matches!(self.screen, Screen::Cards | Screen::Demo)
            || self.selected.ready().is_none()
            || self.selected_row().is_none()
            || self.searching()
        {
            return;
        }
        self.discard_preview();
        self.screen = Screen::Preview;
        if self.picture_selected() {
            self.release_target();
            self.wake();
            return;
        }
        self.actions.rich_allowed = cfg!(any(windows, target_os = "macos"))
            && self.selected_row().is_some_and(|e| {
                !e.protected
                    && e.inline()
                        .and_then(|d| d.html.as_deref())
                        .is_some_and(crate::transform::can_keep_markup)
            });
        self.rebuild_preview(false)
    }

    // Rule eligibility is independent of the host's current send permission.
    // Losing a target must never turn an unreviewed paste into a raw paste.
    pub(super) fn paste_rules_pending(&self) -> bool {
        self.has_paste_rules() && self.actions.auto.is_none()
    }
    pub fn paste_review_required(&self) -> bool {
        self.paste_rules_pending()
            && self.target_available()
            && !self.demo
            && !self.is_draft()
            && matches!(self.screen, Screen::Cards | Screen::Preview)
    }
    pub fn review_paste(&mut self) {
        if !self.paste_review_required()
            || self.busy()
            || self.editing_copy()
            || self.trying_template()
            || self.updating_rules()
            || self.mask_reset_required
        {
            return;
        }
        if self.screen == Screen::Cards {
            self.open_preview();
        }
        if !self.can_transform() || self.preview().is_none_or(|p| !p.ready()) {
            return;
        }
        let Some(row) = self.selected_row().cloned() else {
            return;
        };
        let Some(name) = self.target_name().map(str::to_owned) else {
            return;
        };
        let bypass = self.preview().is_some_and(|p| p.bypass);
        self.actions.auto = Some(crate::transform::Automatic {
            env: self.environment(),
            input: crate::rules::execute::Input {
                data: row
                    .inline()
                    .expect("selected_row requires a complete representation")
                    .clone(),
                source: row.origin.clone(),
                target: Some(name),
                answers: vec![],
            },
        });
        self.rebuild_preview(bypass);
    }
    pub(super) fn can_transform(&self) -> bool {
        self.screen == Screen::Preview
            && !self.rich_output()
            && !self.editing_copy()
            && !self.busy()
            && self
                .preview()
                .is_some_and(|p| !p.frozen && Some(p.view) == self.selected.ready())
    }
    pub fn apply_step(&mut self, action: Action) {
        if self.trying_template() || action == Action::Template {
            return;
        }
        if !self.can_transform() || self.preview().is_none_or(|p| !p.ready()) {
            return;
        }
        if self.mask_reset_required && !self.demo {
            self.message = Some("请在设置中重新确认遮盖词后再处理");
            return;
        }
        if self.actions.plan.len() >= MAX_STEPS {
            self.message = Some("本次最多 16 个动作，请先撤销一步");
            return;
        }
        if self.preview().is_some_and(|p| p.bypass) {
            self.message = Some("当前已跳过处理，请先恢复或清空步骤");
            return;
        }
        self.actions.plan.push(Instruction {
            action,
            keep: Vec::new(),
            template: None,
        });
        self.rebuild_preview(false);
    }
    pub fn set_link_keep(&mut self, index: usize, keep: bool) {
        if self.trying_template() {
            return;
        }
        if !self.can_transform()
            || !self.preview().is_some_and(|p| {
                p.ready()
                    && !p.bypass
                    && p.params.iter().any(|v| v.index == index && v.keep != keep)
            })
        {
            return;
        }
        let Some(param) = self
            .preview()
            .and_then(|p| p.params.iter().find(|f| f.index == index))
            .cloned()
        else {
            return;
        };
        let Some(last) = self.actions.plan.last_mut() else {
            return;
        };
        if last.action != Action::CleanLink {
            return;
        }
        last.keep.retain(|i| i.index != index);
        if keep {
            last.keep.push(crate::transform::links::Parameter {
                index,
                name: param.name,
                value: param.value,
            })
        }
        self.rebuild_preview(false);
    }
    pub fn undo_step(&mut self) {
        if self.trying_template() {
            return;
        }
        if self.can_transform() && self.actions.plan.pop().is_some() {
            self.rebuild_preview(false)
        }
    }
    /// Reorder or remove manual instructions by their positions in this
    /// exact view. Keep the invocation's own fields and per-link choices.
    /// Recompute from the approved input, never from the displayed output.
    pub fn revise_manual_steps(&mut self, view: ViewKey, order: &[usize]) -> Result<(), Fault> {
        let p = self
            .preview()
            .filter(|p| p.view == view)
            .ok_or(Fault::Expired)?;
        if self.selected.ready() != Some(view)
            || self.selected_row().is_none()
            || self.workers.events.pending_panel_close()
        {
            return Err(Fault::Expired);
        }
        if p.pending || self.busy() || self.trying_template() || self.editing_copy() {
            return Err(Fault::Busy);
        }
        if !self.can_transform()
            || p.bypass
            || p.missing.is_some()
            || !self.demo && (self.mask_reset_required || self.storage_busy())
        {
            return Err(Fault::Denied);
        }
        let n = self.actions.plan.len();
        if p.steps.len() != n
            || order.len() > n
            || order
                .iter()
                .enumerate()
                .any(|(pos, &i)| i >= n || order[..pos].contains(&i))
        {
            return Err(Fault::Invalid);
        }
        self.actions.plan = order
            .iter()
            .map(|&i| self.actions.plan[i].clone())
            .collect();
        self.rebuild_preview(false);
        Ok(())
    }
    pub fn reset_steps(&mut self) {
        if self.trying_template() {
            return;
        }
        if !self.can_transform() {
            return;
        }
        self.actions.plan.clear();
        self.rebuild_preview(false)
    }

    pub fn manual_output(&self) -> Option<ManualOutput> {
        self.checked_manual_output(self.selected.ready()?).ok()
    }

    fn checked_manual_output(&self, view: ViewKey) -> Result<ManualOutput, Fault> {
        let p = self
            .preview()
            .filter(|p| p.view == view)
            .ok_or(Fault::Expired)?;
        if self.selected.ready() != Some(view) || self.workers.events.pending_panel_close() {
            return Err(Fault::Expired);
        }
        if p.pending
            || self.busy()
            || self.trying_template()
            || self.editing_copy()
            || self.searching()
            || self.storage_busy()
        {
            return Err(Fault::Busy);
        }
        let row = self.selected_row().ok_or(Fault::Expired)?;
        // Bypassing an error or a pending job must not make it eligible.
        if self.screen != Screen::Preview
            || self.demo
            || self.is_draft()
            || self.mask_reset_required
            || row.protected
            || !self.actions.rich_allowed
            || !row.has_html()
            || self.actions.auto.is_some()
            || p.automatic
            || p.frozen
            || p.steps.is_empty()
            || p.steps.len() != self.actions.plan.len()
            || !p.ready()
            || p.missing.is_some()
            || p.verified_steps.is_none()
        {
            return Err(Fault::Denied);
        }
        match self.recording {
            Recording::On => {
                self.monitored_lease()?;
            }
            Recording::Paused => (),
            Recording::Off | Recording::Stopped => return Err(Fault::Denied),
        }
        if !p.bypass {
            return Ok(ManualOutput::Processed);
        }
        // Only the exact original pair may be published with formatting.
        let input = row.inline().ok_or(Fault::Expired)?;
        if !p
            .result
            .as_ref()
            .is_some_and(|data| Arc::ptr_eq(input, data))
        {
            return Err(Fault::Expired);
        }
        Ok(if self.actions.rich {
            ManualOutput::Rich
        } else {
            ManualOutput::Plain
        })
    }

    pub fn choose_manual_output(&mut self, view: ViewKey, mode: ManualOutput) -> Result<(), Fault> {
        if self.checked_manual_output(view)? == mode {
            return Ok(());
        }
        let skip = mode != ManualOutput::Processed;
        self.rebuild_output(skip);
        if self
            .preview()
            .is_none_or(|p| p.view == view || p.bypass != skip)
        {
            return Err(Fault::Expired);
        }
        if mode == ManualOutput::Rich {
            // Rebuilding retired the presentation. Also drop the receiver:
            // changing back cannot restore a focus grant.
            self.forget();
        }
        self.actions.rich = mode == ManualOutput::Rich;
        Ok(())
    }

    pub fn set_bypass(&mut self, skip: bool) {
        if self.trying_template() {
            return;
        }
        if !self.can_transform()
            || (self.actions.plan.is_empty() && self.actions.auto.is_none())
            || self.preview().is_none_or(|p| p.bypass == skip)
        {
            return;
        }
        self.rebuild_output(skip);
    }
    fn rebuild_output(&mut self, skip: bool) {
        // Retain only the count of this particular, verified result. A new
        // plan, failed step or unresolved rule must never inherit this count.
        let count = self
            .preview()
            .filter(|p| skip && p.ready())
            .and_then(|p| p.verified_steps);
        self.rebuild_preview(skip);
        if let Some(bypass) = self.actions.shown.as_mut().filter(|p| p.bypass) {
            bypass.verified_steps = count;
        }
    }
    pub(super) fn rebuild_preview(&mut self, bypass: bool) {
        let Some(row) = self.selected_row().cloned() else {
            return;
        };
        self.cancel_copy_dismissal();
        self.cancel_field_paste();
        self.cancel_conflict();
        self.workers.cancel_search();
        self.selected.select(Some(row.id));
        let Some(view) = self.selected.ready() else {
            return;
        };
        self.message = None;
        let job = Work {
            automatic: self.actions.auto.clone(),
            request: self.serial(),
            view,
            protected: row.protected,
            input: row
                .inline()
                .expect("selected_row requires a complete representation")
                .clone(),
            plan: self.actions.plan.clone(),
            bypass,
            policy: if self.demo {
                Policy::default()
            } else {
                self.policy.clone()
            },
        };
        let shown = job.initial();
        if shown.pending {
            self.workers.transform(job);
        }
        self.actions.shown = Some(shown);
        self.wake();
    }
    pub(super) fn receive_preview(&mut self, mut reply: Preview) {
        if self.can_transform()
            && self
                .preview()
                .is_some_and(|p| p.pending && p.request == reply.request && p.view == reply.view)
        {
            // Input observed while a job was pending cannot become a fresh
            // confirmation just because the worker won a race with key-up.
            self.selected.select(Some(reply.view.entry));
            reply.view = self.selected.ready().unwrap();
            self.actions.shown = Some(reply);
            self.wake()
        }
    }
}
