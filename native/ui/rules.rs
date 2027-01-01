//! Rule management never inherits a live target. A simulation owns synthetic
//! input and a review request; only an acknowledged book mutation is success.
use super::{
    rule_editor::{EditEvent, Editor},
    *,
};
use cliploom::rules::{
    Hook, Pin, Spec,
    book::{Book, Change, Record},
};

mod lab;
mod list;
mod matches;
mod published;

use lab::Lab;

pub(super) struct Manager {
    scope: u64,
    local: bool,
    revision: u64,
    page: Page,
    pending: Option<Pending>,
    notice: Option<(&'static str, Color)>,
}

struct Pending {
    expected: Book,
    notice: &'static str,
    open: Option<u64>,
    publication: bool,
    edited: bool,
}

enum Page {
    Index,
    Edit(Box<Editor>, Option<Reuse>),
    Versions(u64),
    Published(Pin, bool),
    Matches(matches::Matches),
    StopExample(Pin, bool),
    Confirm(Confirm),
    Simulate(Box<Lab>),
}

// A reusable plan may include a verified source or the former target. An
// unsaved editor must expire with its source, even after it has been opened.
struct Reuse {
    lease: cliploom::model::Lease,
    from_last: bool,
}

#[derive(Clone, Copy)]
enum Confirm {
    Delete(u64),
    DisableBlock(u64),
    Writeback,
}

enum Event {
    Stay,
    Back,
    Open(Page),
    Change(Change, Option<u64>, &'static str),
    KeepManual(u64),
    Simulate(Option<u64>, Spec),
    Writeback(bool),
}

impl Panel {
    pub(super) fn open_rules(&mut self, ui: &mut Ui<'_>, s: &mut State, initial: Option<Spec>) {
        if self.rules.is_some() || !available(s) || s.busy() {
            return;
        }
        self.workflows = false;
        s.release_target();
        s.discard_simulation();
        self.rules = Some(Manager {
            scope: s.scope,
            local: s.is_saved(),
            revision: s.rules().revision,
            page: initial.map_or(Page::Index, |spec| Page::reuse(s, spec, false)),
            pending: None,
            notice: None,
        });
        self.rule_transition(ui, s);
    }

    pub(super) fn open_last_rule(&mut self, ui: &mut Ui<'_>, s: &mut State) {
        if let Some(spec) = s.last_manual_rule()
            && self.rules.is_none()
        {
            self.open_rules(ui, s, None);
            if let Some(manager) = self.rules.as_mut() {
                manager.page = Page::reuse(s, spec, true);
            }
        }
    }

    pub(super) fn managing_rules(&self, s: &State) -> bool {
        self.rules
            .as_ref()
            .is_some_and(|m| available(s) && m.scope == s.scope && m.local == s.is_saved())
    }

    pub(super) fn pair_heading(&self, s: &State) -> Option<String> {
        let m = self.rules.as_ref()?;
        if !self.managing_rules(s) || m.pending.is_some() || m.revision != s.rules().revision {
            return None;
        }
        match &m.page {
            Page::Simulate(lab) => lab.pair_heading(s),
            _ => None,
        }
    }

    pub(super) fn rules_tag(&self) -> u64 {
        match self.rules.as_ref() {
            None => 0,
            Some(m)
                if m.pending
                    .as_ref()
                    .is_some_and(|p| !p.edited || !matches!(m.page, Page::Edit(..))) =>
            {
                135
            }
            Some(m) => match &m.page {
                Page::Index => 132,
                Page::Versions(_) => 133,
                Page::Published(..) => 140,
                Page::Matches(matches) => matches.tag(),
                Page::StopExample(..) => 141,
                Page::Confirm(_) => 134,
                Page::Simulate(lab) => lab.tag(),
                Page::Edit(editor, _) => 144 + editor.tag(),
            },
        }
    }

    fn rule_transition(&mut self, ui: &mut Ui<'_>, s: &mut State) {
        self.editing = false;
        self.field = None;
        self.presented_action = None;
        s.cancel_field_paste();
        ui.clear_focus();
        ui.request_repaint();
        s.wake();
    }

    pub(super) fn back_rules(&mut self, ui: &mut Ui<'_>, s: &mut State) {
        if let Some(m) = self.rules.as_mut() {
            if m.pending.is_some() {
                // Leaving after submitting a transaction cannot undo it.
                self.rules = None;
            } else if let Page::Edit(editor, _) = &mut m.page
                && editor.close_inspection(ui)
            {
                m.notice = None;
            } else if let Page::Simulate(lab) = &mut m.page
                && lab.filling()
            {
                s.reset_rule_sample();
                lab.reset_fields();
                m.notice = None;
            } else if let Page::Matches(matches) = &mut m.page
                && matches.back()
            {
                m.notice = None;
            } else {
                s.discard_simulation();
                m.notice = None;
                if matches!(m.page, Page::Index) {
                    self.rules = None;
                } else if let Page::StopExample(pin, from_versions) = m.page {
                    m.page = Page::Published(pin, from_versions);
                } else if let Page::Published(pin, true) = m.page {
                    m.page = Page::Versions(pin.id);
                } else {
                    m.page = Page::Index;
                }
            }
        }
        self.rule_transition(ui, s);
    }

    pub(super) fn draw_rules(&mut self, ui: &mut Ui<'_>, s: &mut State, w: f32, ime: bool) {
        if !self.managing_rules(s) {
            self.rules = None;
            s.discard_simulation();
            self.rule_transition(ui, s);
            return;
        }
        if ime {
            ui.take_key(Key::Enter);
            ui.take_key(Key::Space);
        }
        let tag = self.rules_tag();
        let m = self.rules.as_mut().unwrap();
        let event = m.draw(ui, s, w, ime, self.workflows);
        match event {
            Event::Stay => (),
            Event::Back => {
                self.back_rules(ui, s);
                return;
            }
            Event::Open(mut next) => {
                s.discard_simulation();
                m.notice = m
                    .pending
                    .as_ref()
                    .map(|_| ("可继续编辑，确认发布状态后再保存草稿。", MUTED));
                if let Page::Simulate(lab) = &mut next {
                    lab.seed_sample(s);
                }
                if let Page::Published(pin, _) = &next
                    && let Some(spec) = s.rules().pinned(*pin)
                {
                    self.workflows = spec.hook == Hook::Flow;
                }
                m.page = next;
            }
            Event::Change(change, request, notice) if !ime => {
                if let Change::Draft { spec, .. } = &change {
                    self.workflows = spec.hook == Hook::Flow;
                }
                m.submit(s, change, request, notice, false);
                ui.request_repaint();
            }
            Event::Simulate(id, spec) if !ime => {
                self.workflows = spec.hook == Hook::Flow;
                m.submit(s, Change::Draft { id, spec }, None, "草稿已保存", true);
                ui.request_repaint();
            }
            Event::KeepManual(request) if !ime => {
                match s.keep_manual_template(request) {
                    Ok(()) => {
                        m.page = Page::Index;
                        m.notice =
                            Some(("已保留独立草稿。本次打开「套用模板」时预选此版本。", TEAL));
                    }
                    Err(error) => m.notice = Some((error, WARN)),
                }
                ui.request_repaint();
            }
            Event::Writeback(enable) if !ime => {
                let outcome = s.set_writeback(enable);
                if let Err(error) = outcome {
                    m.notice = Some((error, WARN));
                } else if s.writeback_enabled() == enable {
                    m.notice = Some((
                        if enable {
                            "本次运行已开启剪贴板回写"
                        } else {
                            "已关闭剪贴板回写"
                        },
                        TEAL,
                    ));
                    m.page = Page::Index;
                }
                ui.request_repaint();
            }
            _ => (),
        }
        if self.rules_tag() != tag {
            self.rule_transition(ui, s);
        }
    }
}

fn available(s: &State) -> bool {
    s.visible && !s.quit && !s.demo && s.screen == Screen::Settings && !s.library_blocked()
}

impl Page {
    fn editor(id: Option<u64>, spec: Spec) -> Self {
        Self::Edit(Box::new(Editor::new(id, spec)), None)
    }
    fn reuse(s: &State, spec: Spec, from_last: bool) -> Self {
        Self::Edit(
            Box::new(Editor::new(None, spec)),
            Some(Reuse {
                lease: s.epoch().lease(),
                from_last,
            }),
        )
    }
}

impl Manager {
    fn retire_expired_editor(&mut self, s: &State) -> bool {
        if let Page::Edit(_, Some(reuse)) = &self.page
            && (!reuse.lease.valid() || reuse.from_last && s.last_manual_rule().is_none())
        {
            self.page = Page::Index;
            self.notice = Some(("手动动作已过期，未保存草稿", WARN));
            s.wake();
            return true;
        }
        false
    }
    fn draw(&mut self, ui: &mut Ui<'_>, s: &mut State, w: f32, ime: bool, flow: bool) -> Event {
        if let Some(pending) = &mut self.pending {
            if !s.updating_rules() {
                let edited = pending.edited;
                self.settle(s);
                ui.request_repaint();
                if !edited {
                    return Event::Stay;
                }
            } else if pending.publication
                && let Page::Simulate(lab) = &mut self.page
            {
                return lab.publishing(ui, s, ime, &mut pending.edited);
            } else if !pending.edited {
                ui.spacer();
                ui.text("正在保存规则…").font_semibold();
                ui.spacer();
                return Event::Stay;
            }
        }
        if self.retire_expired_editor(s) {
            return Event::Stay;
        }
        if self.revision != s.rules().revision
            || matches!(&self.page, Page::Matches(matches) if !matches.valid(s))
        {
            s.discard_simulation();
            self.notice = match self.page {
                Page::Index => None,
                Page::Matches(_) => Some(("本次命中已过期，请重新预览", WARN)),
                _ => Some(("规则已变化，请重新选择", WARN)),
            };
            self.page = Page::Index;
            self.revision = s.rules().revision;
            ui.request_repaint();
            return Event::Stay;
        }
        let busy = ime || s.busy() || s.is_saving() || s.updating_rules() || s.updating_templates();
        if !matches!(self.page, Page::Index)
            && let Some((note, color)) = self.notice
        {
            ui.text(note).text_size(13).text_color(color).w_fill();
        }
        match &mut self.page {
            Page::Index => {
                let (ww, hh) = ui.window_size();
                let filter = management::shows_rail(ww, hh).then_some(flow);
                list::index(ui, s, w, busy, self.notice, filter)
            }
            Page::Versions(id) => list::versions(ui, s, *id, busy, w),
            Page::Published(pin, from_versions) => {
                published::detail(ui, s, *pin, *from_versions, busy, w, None)
            }
            Page::Matches(matches) => matches.draw(ui, s, busy, w),
            Page::StopExample(pin, _) => published::example(ui, s, *pin, w),
            Page::Confirm(action) => list::confirm(ui, s, *action, busy),
            Page::Edit(editor, _) => match editor.draw(ui, s, w, ime) {
                EditEvent::Stay => Event::Stay,
                EditEvent::Cancel => Event::Back,
                EditEvent::Save(id, spec) if !busy => Event::Change(
                    Change::Draft { id, spec },
                    None,
                    "已保存草稿，联测通过后可发布",
                ),
                EditEvent::Simulate(id, spec) if !busy => Event::Simulate(id, spec),
                EditEvent::Save(..) | EditEvent::Simulate(..) => {
                    self.notice = Some(("正在更新，请稍后再保存", WARN));
                    Event::Stay
                }
            },
            Page::Simulate(lab) => lab.draw(ui, s, w, busy),
        }
    }

    fn submit(
        &mut self,
        s: &mut State,
        change: Change,
        request: Option<u64>,
        notice: &'static str,
        simulate: bool,
    ) {
        if self.retire_expired_editor(s) {
            return;
        }
        let draft = if let Change::Draft { id, .. } = &change {
            *id
        } else {
            None
        };
        let mut expected = s.rules().clone();
        let result = expected
            .apply(self.revision, change.clone())
            .and_then(|()| match request {
                Some(id) => s.publish_rule(id),
                None => s.change_rule(change),
            });
        if let Err(error) = result {
            self.notice = Some((error, WARN));
            return;
        }
        // Bind the preview page to the record in the exact expected commit.
        // Saving may allocate a fresh id; don't guess one from the UI's order.
        let open = if simulate {
            draft.or_else(|| expected.entries.last().map(|r| r.id))
        } else {
            None
        };
        self.pending = Some(Pending {
            expected,
            notice,
            open,
            publication: request.is_some(),
            edited: false,
        });
        self.notice = None;
        if !s.updating_rules() {
            self.settle(s);
        }
    }

    fn settle(&mut self, s: &mut State) {
        let Some(Pending {
            expected,
            notice,
            open,
            edited,
            ..
        }) = self.pending.take()
        else {
            return;
        };
        if edited && (expected == *s.rules() || self.revision == s.rules().revision) {
            // Do not replace the user's in-progress form with the list just
            // because the immutable snapshot received its acknowledgement.
            let committed = expected == *s.rules();
            self.revision = s.rules().revision;
            self.notice = if let Page::Simulate(lab) = &mut self.page {
                lab.after_edit(s, committed);
                None
            } else if committed {
                Some(("已发布核对过的版本，当前修改可另存为新草稿。", TEAL))
            } else {
                Some(("尚未发布，当前修改可保存为草稿。", WARN))
            };
            return;
        }
        if expected == *s.rules() {
            self.revision = expected.revision;
            self.page = Page::Index;
            self.notice = Some((notice, TEAL));
            s.discard_simulation();
            if let Some(id) = open
                && let Some(record) = expected.record(id)
                && let Some(spec) = record.draft.as_ref()
            {
                let mut lab = Lab::new(record, spec, Change::Publish(id));
                lab.seed_sample(s);
                self.page = Page::Simulate(Box::new(lab));
                self.notice = None;
            }
        } else {
            self.notice = Some(("规则变更未保存，请核对目录后重试", WARN));
        }
    }
}
