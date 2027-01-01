//! Editing changes only a local definition. Testing and publishing belong to
//! the parent page. No sample, invocation or destination is part of a draft.
use super::*;
use cliploom::{
    rules::{
        Hook, Op, Pin, Route, Spec, Step,
        conditions::{Conditions, Field, KINDS, MAX_TESTS, MatchMode, Test},
    },
    transform::{Action, MAX_STEPS},
};
use std::collections::VecDeque;

pub(super) mod apps;
mod desktop;
pub(super) mod inspect;
pub(super) mod sample;
pub(super) mod save;

const SOURCE_CHOICE: &str = "来源待选择。请填写来源应用，或移除此条件以不限来源。";
const PASTE_TARGET: &str = "目标条件仅适用于粘贴。请移除此条件，或切回粘贴规则。";
const TARGET_ROW: [(Field, &str); 1] = [(Field::Target, "目标应用（仅粘贴）")];
pub(super) const WINDOWS_NAME: &str = "Windows 按完整程序文件名匹配，如 Obsidian.exe。";

fn pending_source(test: &Test) -> bool {
    test.field == Field::Source && test.value.trim().is_empty()
}

pub(super) fn needs_exe(value: &str) -> bool {
    cfg!(windows)
        && !value.trim().is_empty()
        && !value
            .trim()
            .rsplit_once('.')
            .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("exe"))
}

fn name_warning(test: &Test) -> bool {
    matches!(test.field, Field::Source | Field::Target) && needs_exe(&test.value)
}

// Missing identity leaves that predicate unknown, even under negation.
// An Any group can still match, and a guard also blocks on group Unknown.
fn condition_hint(group: &Conditions, hook: Hook) -> Option<String> {
    if group.tests.is_empty() {
        let empty = match (hook, group.mode) {
            (Hook::Block, _) => "禁止保存至少需要一个条件",
            (_, MatchMode::All) => "没有条件时匹配全部内容",
            (_, MatchMode::Any) => "没有条件时不会命中",
        };
        return Some(empty.into());
    }
    let source = group.tests.iter().any(|t| t.field == Field::Source);
    let subject = match (source, group.has_target() && hook == Hook::Paste) {
        (true, true) => "来源或目标",
        (true, false) => "来源",
        (false, true) => "目标",
        (false, false) => return None,
    };
    let effect = match (hook, group.mode) {
        (Hook::Block, _) => "整组未知也禁止保存",
        (_, MatchMode::Any) if group.tests.len() > 1 => "须另有命中",
        _ => "跳过本规则",
    };
    Some(format!("{subject}未确认时，取反仍未知，{effect}。"))
}

fn placeholder(field: Field) -> &'static str {
    match field {
        Field::Regex => "输入正则表达式，最多 256 字节",
        Field::Source | Field::Target if cfg!(windows) => "完整文件名，含 .exe",
        Field::Source => "待填写来源应用全名",
        Field::Target => "待填写目标应用全名",
        _ => "输入要匹配的文字",
    }
}

pub(super) enum EditEvent {
    Stay,
    Cancel,
    Save(Option<u64>, Spec),
    Simulate(Option<u64>, Spec),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Reveal {
    Condition(usize),
    Action(usize),
}

pub(super) struct Editor {
    id: Option<u64>,
    spec: Spec,
    step_serial: u64,
    inspecting: bool,
    // An example uses the current draft without saving it, changing its
    // actual hook or granting any simulation proof.
    example: Option<Hook>,
    undo: VecDeque<Spec>,
    typing: Option<usize>,
    tag: u64,
    reveal: Option<Reveal>,
    error: Option<&'static str>,
}

impl Editor {
    pub(super) fn new(id: Option<u64>, spec: Spec) -> Self {
        let mut editor = Self {
            id,
            spec,
            step_serial: 0,
            inspecting: false,
            example: None,
            undo: VecDeque::new(),
            typing: None,
            tag: 0,
            reveal: None,
            error: None,
        };
        editor.ensure_guard();
        editor.reveal = editor
            .spec
            .conditions
            .tests
            .iter()
            .position(pending_source)
            .map(Reveal::Condition);
        editor
    }

    pub(super) fn tag(&self) -> u64 {
        self.tag
    }

    // Keep fresh numbers across moves and undo, even for two visually
    // identical steps. The book revalidates ownership on the actual save.
    fn number_edits(&mut self, s: &State) {
        if let Some(record) = self.id.and_then(|id| s.rules().record(id)) {
            self.step_serial = self.step_serial.max(record.step_serial());
        }
        for step in &self.spec.steps {
            self.step_serial = self.step_serial.max(step.id);
        }
        for step in &mut self.spec.steps {
            if step.id == 0
                && let Some(next) = self.step_serial.checked_add(1)
            {
                step.id = next;
                self.step_serial = next;
            }
        }
    }

    // Removing a row can give another text field the same numeric position.
    // Retire CPUI's focus and text history before building the new structure.
    fn reset_fields(&mut self, ui: &mut Ui<'_>, reveal: Option<Reveal>) {
        self.tag = (self.tag + 1) % 32;
        self.reveal = reveal;
        self.typing = None;
        ui.clear_focus();
        ui.request_repaint();
    }

    pub(super) fn draw(&mut self, ui: &mut Ui<'_>, s: &mut State, w: f32, ime: bool) -> EditEvent {
        if ime {
            ui.take_key(Key::Enter);
            ui.take_key(Key::Space);
        }
        self.number_edits(s);
        if self.inspecting {
            self.inspect(ui, s, ime);
            return EditEvent::Stay;
        }
        if let Some(hook) = self.example {
            self.example_page(ui, s, hook, w, ime);
            return EditEvent::Stay;
        }
        let before = self.spec.clone();
        let typing = self.typing.take();
        let reveal = self.reveal.take();
        let (ww, hh) = ui.window_size();
        let wide = management::shows_rail(ww, hh);
        let undo = if wide {
            self.desktop_header(ui, s, w, ime)
        } else {
            self.header(ui, w, ime)
        };
        if undo && let Some(old) = self.undo.pop_back() {
            self.spec = old;
            self.error = None;
            self.reset_fields(ui, None);
            return EditEvent::Stay;
        }
        let hook_changed = self.spec.hook != before.hook;
        // Keep two complete steps and their controls visible on a 324 pt panel.
        let (padding, gap) = if hh < 352. { (8, 5) } else { (10, 8) };
        // The identity hint must not push the first app field below the
        // scroll viewport at 360 × 300. Keep the 32 pt controls intact.
        let (inset, spacing) = if hh < 352.
            && self.spec.hook != Hook::Flow
            && self
                .spec
                .conditions
                .tests
                .iter()
                .any(|t| matches!(t.field, Field::Source | Field::Target))
        {
            if w < 700. { (4, 2) } else { (8, 4) }
        } else {
            (padding, gap)
        };
        let mut decision = desktop::Decision::Stay;
        if hook_changed {
            self.inspecting = false;
            self.example = None;
            if before.hook == Hook::Save || self.spec.hook == Hook::Save {
                // Stopping at a different stage requires a fresh choice.
                self.spec.stop = false;
            }
            self.ensure_guard();
            self.reset_fields(ui, None);
        } else if wide {
            self.desktop_body(ui, s, w, ime, reveal);
            decision = self.desktop_footer(ui, s, ime);
        } else if w < 700. {
            ui.scroll()
                .fill()
                .px(padding)
                .py(inset)
                .gap(spacing)
                .rounded(12)
                .bg(WHITE)
                .children(|ui| {
                    if self.spec.hook == Hook::Save {
                        self.save_options(ui, s, ime, false);
                        line(ui);
                    }
                    if self.spec.hook != Hook::Flow {
                        self.conditions(ui, s, ime, reveal);
                    }
                    if !matches!(self.spec.hook, Hook::Block | Hook::Save) {
                        self.actions(ui, s, ime, reveal);
                    }
                });
        } else {
            ui.row().fill().gap(10).children(|ui| {
                if self.spec.hook != Hook::Flow {
                    let area = ui
                        .scroll()
                        .h_fill()
                        .gap(spacing)
                        .px(padding)
                        .py(inset)
                        .rounded(12)
                        .bg(WHITE);
                    let area = if self.spec.hook == Hook::Block {
                        area.w_fill()
                    } else {
                        area.w((w * 0.43).min(530.))
                    };
                    area.children(|ui| self.conditions(ui, s, ime, reveal));
                }
                if self.spec.hook != Hook::Block {
                    ui.scroll()
                        .fill()
                        .p(padding)
                        .gap(gap)
                        .rounded(12)
                        .bg(WHITE)
                        .children(|ui| {
                            if self.spec.hook == Hook::Save {
                                self.save_options(ui, s, ime, false);
                            } else {
                                self.actions(ui, s, ime, reveal);
                            }
                        });
                }
            });
        }
        self.number_edits(s);
        let changed = self.spec != before;
        if changed {
            // A run of typing in a single field is one form-level undo step.
            // CPUI's native text undo still works inside the field.
            if self.typing.is_none() || self.typing != typing {
                if self.undo.len() == 16 {
                    self.undo.pop_front();
                }
                self.undo.push_back(before);
            }
            self.error = None;
            ui.request_repaint();
        } else {
            self.typing = typing;
        }
        if ui.take_isolated_paste() {
            self.error = Some("请直接输入，此处不读取系统剪贴板");
        }
        if self.inspecting || self.example.is_some() {
            return EditEvent::Stay;
        }
        if wide {
            match decision {
                desktop::Decision::Cancel => EditEvent::Cancel,
                desktop::Decision::Stay => EditEvent::Stay,
                _ if changed || ime => EditEvent::Stay,
                _ => match self.draft(s, matches!(decision, desktop::Decision::Simulate)) {
                    Ok(spec) if matches!(decision, desktop::Decision::Simulate) => {
                        EditEvent::Simulate(self.id, spec)
                    }
                    Ok(spec) => EditEvent::Save(self.id, spec),
                    Err(error) => {
                        self.error = Some(error);
                        ui.request_repaint();
                        EditEvent::Stay
                    }
                },
            }
        } else {
            self.footer(ui, s, w, ime, changed)
        }
    }

    // New drafts share a type picker on compact screens. Once saved, a
    // workflow has no stored rule conditions to recover on a change back.
    fn allows_hook(&self, hook: Hook) -> bool {
        self.id.is_none() || (self.spec.hook == Hook::Flow) == (hook == Hook::Flow)
    }

    fn header(&mut self, ui: &mut Ui<'_>, w: f32, ime: bool) -> bool {
        let hooks = [Hook::Copy, Hook::Paste, Hook::Flow, Hook::Block, Hook::Save]
            .into_iter()
            .filter(|&h| self.allows_hook(h))
            .map(|h| (h, h.label()))
            .collect::<Vec<_>>();
        let mut undo = false;
        ui.row()
            .w_fill()
            .h(34)
            .gap(8)
            .items_center()
            .children(|ui| {
                ui.text(if self.id.is_some() {
                    "编辑草稿"
                } else {
                    "新建草稿"
                })
                .font_semibold()
                .text_size(17);
                if w >= 560. {
                    self.name(ui);
                }
                ui.select(&mut self.spec.hook, &hooks)
                    .small()
                    .w(144)
                    .aria_label("规则类型")
                    .disabled(ime || hooks.len() == 1);
                ui.row()
                    .w(if w >= 560. {
                        cpui::Sizing::Fixed(14.)
                    } else {
                        cpui::Sizing::FILL
                    })
                    .h(30)
                    .drag_window();
                self.inspect_button(ui, w < 850., ime);
                let b = ui
                    .button("撤销修改")
                    .small()
                    .outline()
                    .icon(I::Undo)
                    .aria_label("撤销修改")
                    .tooltip("撤销修改")
                    .disabled(ime || self.undo.is_empty());
                undo = if w >= 700. { b } else { b.icon_only() }.clicked();
            });
        if w < 560. {
            self.name(ui);
        }
        undo
    }

    fn name(&mut self, ui: &mut Ui<'_>) {
        if ui
            .text_input(&mut self.spec.name)
            .small()
            .w_fill()
            .aria_label("规则名称")
            .placeholder("规则名称，最多 40 个字")
            .max_length(41)
            .changed()
        {
            self.typing = Some(0);
        }
    }

    fn ensure_guard(&mut self) {
        if self.spec.hook == Hook::Block && self.spec.conditions.tests.is_empty() {
            self.spec.conditions.tests.push(empty_test());
        }
    }

    fn conversion_note(&self) -> Option<&'static str> {
        let spec = &self.spec;
        match spec.hook {
            Hook::Flow if spec.stop || !spec.conditions.tests.is_empty() => {
                Some("工作流只保存动作。要保留条件，请切回规则。")
            }
            Hook::Block if spec.stop || !spec.steps.is_empty() => {
                Some("禁止保存只保留条件。要保留动作，请切回原类型。")
            }
            _ => None,
        }
    }

    // Keep inactive fields in this editor and its undo stack. Only a local
    // action sample or an explicit save needs a type-specific definition.
    fn definition(&self) -> Spec {
        let mut spec = self.spec.clone();
        if spec.hook != Hook::Save {
            spec.save = Default::default();
        }
        if spec.hook != Hook::Copy {
            for step in &mut spec.steps {
                step.route = Route::History;
            }
        }
        match spec.hook {
            Hook::Flow => {
                spec.conditions = Default::default();
                spec.stop = false;
            }
            Hook::Block => {
                spec.steps.clear();
                spec.stop = false;
            }
            Hook::Save => spec.steps.clear(),
            _ => (),
        }
        spec
    }

    fn conditions(&mut self, ui: &mut Ui<'_>, s: &State, ime: bool, reveal: Option<Reveal>) {
        if self.spec.hook == Hook::Save && self.spec.conditions.has_target() {
            note(ui, save::TARGET);
            return;
        }
        let group = &mut self.spec.conditions;
        let count = group.tests.len();
        let modes = [MatchMode::All, MatchMode::Any].map(|m| (m, m.label()));
        let mut add = false;
        let mut remove = None;
        let mut reset = None;
        ui.row()
            .w_fill()
            .h(32)
            .gap(6)
            .items_center()
            .children(|ui| {
                ui.text("条件").font_semibold();
                ui.select(&mut group.mode, &modes)
                    .small()
                    .w(115)
                    .aria_label("条件组合")
                    .disabled(ime);
                ui.spacer();
                add = ui
                    .button("添加条件")
                    .icon(I::Plus)
                    .small()
                    .outline()
                    .disabled(ime || count >= MAX_TESTS)
                    .clicked();
            });
        let summary = condition_hint(group, self.spec.hook);
        if let Some(help) = &summary {
            note(ui, help);
        }
        let fields = [
            Field::Source,
            Field::Target,
            Field::Kind,
            Field::Contains,
            Field::Regex,
        ]
        .into_iter()
        .filter(|&f| f != Field::Target || self.spec.hook == Hook::Paste)
        .map(|f| (f, f.label()))
        .collect::<Vec<_>>();
        for (i, t) in group.tests.iter_mut().enumerate() {
            let inactive = t.field == Field::Target && self.spec.hook != Hook::Paste;
            ui.key(("condition", i), |ui| {
                let label = format!("条件 {}", i + 1);
                if i > 0 || summary.is_none() {
                    line(ui);
                }
                ui.row()
                    .w_fill()
                    .gap(6)
                    .h(32)
                    .items_center()
                    .children(|ui| {
                        hint(ui, i + 1);
                        if ui
                            .select(
                                &mut t.field,
                                if inactive { &TARGET_ROW[..] } else { &fields },
                            )
                            .small()
                            .w_fill()
                            .disabled(ime || inactive)
                            .aria_label(format!("{label} · 字段"))
                            .changed()
                        {
                            t.value = if t.field == Field::Kind {
                                "text".into()
                            } else {
                                String::new()
                            };
                            reset = Some(i);
                        }
                        ui.checkbox(&mut t.not, "取反")
                            .aria_label(format!("{label} · 取反"))
                            .disabled(ime || inactive);
                        if tool(ui, I::Trash, &label, "移除", ime) {
                            remove = Some(i);
                        }
                    });
                let response = if t.field == Field::Kind {
                    let mut value = t.value.as_str();
                    let r = ui
                        .select(&mut value, &KINDS)
                        .small()
                        .w_fill()
                        .disabled(ime)
                        .aria_label(format!("{label} · 内容类型"))
                        .response();
                    if r.changed() {
                        t.value = value.to_owned();
                    }
                    r
                } else {
                    ui.row().w_fill().gap(4).items_center().children(|ui| {
                        let r = ui
                            .text_input(&mut t.value)
                            .small()
                            .w_fill()
                            .disabled(inactive)
                            .placeholder(placeholder(t.field))
                            .aria_description(t.field.hint())
                            .max_length(4097)
                            .aria_label(format!("{label} · 值"))
                            .response();
                        if r.changed() {
                            self.typing = Some(i + 1);
                        }
                        if apps::pick(ui, s, t.field, &mut t.value, &label, ime || inactive) {
                            reset = Some(i);
                        }
                        r
                    })
                };
                if reveal == Some(Reveal::Condition(i)) {
                    ui.scroll_into_view(&response);
                }
                if name_warning(t) {
                    note(ui, WINDOWS_NAME);
                } else if !matches!(t.field, Field::Source | Field::Target)
                    && (response.focused() || count == 1)
                {
                    note(ui, t.field.hint());
                }
            });
        }
        if add {
            group.tests.push(empty_test());
            reset = Some(count);
        } else if let Some(i) = remove {
            group.tests.remove(i);
            reset = Some(i.saturating_sub(1));
        }
        if let Some(i) = reset {
            self.reset_fields(ui, Some(Reveal::Condition(i)));
        }
    }

    fn actions(&mut self, ui: &mut Ui<'_>, s: &State, ime: bool, reveal: Option<Reveal>) {
        let count = self.spec.steps.len();
        let hook = self.spec.hook;
        let full = count >= MAX_STEPS;
        let mut edit = None;
        ui.row()
            .w_fill()
            .h(32)
            .gap(6)
            .items_center()
            .children(|ui| {
                ui.text("顺序动作").font_semibold();
                if hook != Hook::Flow {
                    ui.checkbox(&mut self.spec.stop, "命中后停止")
                        .aria_label("命中后停止")
                        .tooltip("停止后续普通规则，当前规则内的动作仍依次执行")
                        .disabled(ime);
                }
                ui.spacer();
                if ui
                    .button("添加动作")
                    .small()
                    .outline()
                    .icon(I::Plus)
                    .disabled(ime || full)
                    .clicked()
                {
                    edit = Some(Edit::Add);
                }
            });
        let routes = [Route::History, Route::System, Route::Both].map(|r| (r, r.label()));
        let options = operations(s, self.id, &self.spec.steps);
        for (i, step) in self.spec.steps.iter_mut().enumerate() {
            ui.key(("operation", i), |ui| {
                let label = format!("动作 {}", i + 1);
                line(ui);
                ui.row()
                    .w_fill()
                    .h(32)
                    .items_center()
                    .gap(6)
                    .children(|ui| {
                        hint(ui, i + 1);
                        ui.select(&mut step.op, &options)
                            .w_fill()
                            .small()
                            .aria_label(format!("{label} · 操作"))
                            .disabled(ime);
                        if hook == Hook::Copy {
                            ui.select(&mut step.route, &routes)
                                .w(106)
                                .small()
                                .aria_label(format!("{label} · 去向"))
                                .disabled(ime);
                        }
                    });
                ui.row()
                    .w_fill()
                    .h(32)
                    .items_center()
                    .gap(6)
                    .children(|ui| {
                        let toggle = ui
                            .checkbox(&mut step.enabled, "启用")
                            .aria_label(format!("{label} · 启用"))
                            .disabled(ime)
                            .response();
                        if reveal == Some(Reveal::Action(i)) {
                            ui.scroll_into_view(&toggle);
                        }
                        ui.spacer();
                        if tool(ui, I::ArrowUp, &label, "上移", ime || i == 0) {
                            edit = Some(Edit::Swap(i, i - 1));
                        }
                        if tool(ui, I::ArrowDown, &label, "下移", ime || i + 1 == count) {
                            edit = Some(Edit::Swap(i, i + 1));
                        }
                        if tool(ui, I::Copy, &label, "复制", ime || full) {
                            edit = Some(Edit::Copy(i));
                        }
                        if tool(ui, I::Trash, &label, "移除", ime) {
                            edit = Some(Edit::Remove(i));
                        }
                    });
                if let Some(change) = upgrade_choice(ui, s, step, i, ime) {
                    edit = Some(change);
                }
            });
        }
        if count == 0 {
            note(ui, "添加动作后，下一步会接收上一步的结果。");
        }
        if let Some(edit) = edit {
            let i = edit.apply(&mut self.spec.steps);
            self.reset_fields(ui, Some(Reveal::Action(i)));
        }
    }

    fn footer(
        &mut self,
        ui: &mut Ui<'_>,
        s: &State,
        w: f32,
        ime: bool,
        changed: bool,
    ) -> EditEvent {
        let mut save = false;
        let mut simulate = false;
        let mut cancel = false;
        let block = save::issue(&self.spec, s.is_saved(), false);
        let trial = save::issue(&self.spec, s.is_saved(), true);
        let choice = block.or(match self.spec.hook {
            Hook::Flow => self.conversion_note(),
            Hook::Copy | Hook::Block if self.spec.conditions.has_target() => Some(PASTE_TARGET),
            _ if self.spec.conditions.tests.iter().any(pending_source) => Some(SOURCE_CHOICE),
            _ => trial.or_else(|| self.conversion_note()),
        });
        let text = self.error.or(choice).unwrap_or(match self.spec.hook {
            Hook::Copy if w < 550. => "联测后发布。仅 Windows 可另开剪贴板回写。",
            Hook::Paste if w < 550. => "仅复制模式不套用粘贴规则。联测后发布。",
            Hook::Flow if w < 550. => "流程只保留动作，按版本调用。联测后发布。",
            Hook::Block if w < 550. => "命中或无法判定时禁止保存。联测后发布。",
            Hook::Copy => "草稿需联测发布。仅 Windows 保留本机历史时可另行开启剪贴板回写。",
            Hook::Paste => "仅复制模式不套用粘贴规则。保存草稿后需联测发布。",
            Hook::Flow => "流程只保留动作，调用时固定版本。保存草稿后需联测发布。",
            Hook::Save => "只处理待存副本，不改系统剪贴板。联测后发布。",
            Hook::Block => "命中或无法判定时禁止保存。保存草稿后需联测发布。",
        });
        let warn = self.error.is_some() || choice.is_some();
        let status = |ui: &mut Ui<'_>| {
            ui.text(text)
                .w_fill()
                .text_size(13)
                .line_height(17)
                .line_clamp(2)
                .text_color(if warn { WARN } else { MUTED });
        };
        if w < 550. {
            status(ui);
        }
        ui.row()
            .w_fill()
            .h(38)
            .items_center()
            .gap(8)
            .children(|ui| {
                self.example_button(ui, w < 850., ime || changed);
                if w < 550. {
                    ui.spacer();
                } else {
                    status(ui);
                }
                cancel = ui.button("取消").small().outline().disabled(ime).clicked();
                save = ui
                    .button("保存草稿")
                    .small()
                    .outline()
                    .disabled(ime || block.is_some() || s.busy() || s.is_saving())
                    .clicked();
                let pending = self.spec.hook != Hook::Flow
                    && self.spec.conditions.tests.iter().any(pending_source);
                simulate = ui
                    .button("模拟运行")
                    .small()
                    .primary()
                    .tooltip(trial.unwrap_or(if pending {
                        SOURCE_CHOICE
                    } else {
                        "先保存草稿，再用独立样本联测。不会直接启用。"
                    }))
                    .disabled(
                        ime || changed || pending || trial.is_some() || s.busy() || s.is_saving(),
                    )
                    .clicked();
            });
        if self.example.is_some() {
            return EditEvent::Stay;
        }
        if cancel {
            return EditEvent::Cancel;
        }
        if (save || simulate) && !changed {
            match self.draft(s, simulate) {
                Ok(spec) if simulate => return EditEvent::Simulate(self.id, spec),
                Ok(spec) => return EditEvent::Save(self.id, spec),
                Err(error) => {
                    self.error = Some(error);
                    ui.request_repaint();
                }
            }
        }
        EditEvent::Stay
    }

    fn draft(&self, s: &State, trial: bool) -> Result<Spec, &'static str> {
        let mut spec = self.definition();
        if let Some(issue) = save::issue(&spec, s.is_saved(), trial) {
            return Err(issue);
        }
        if spec.hook == Hook::Save {
            spec.save.group = spec.save.group.trim().to_owned();
        }
        if spec.name.trim().is_empty()
            || spec.name.chars().count() > 40
            || spec.name.chars().any(char::is_control)
        {
            return Err("规则名称须为 1 至 40 个字，不能含控制字符");
        }
        spec.name = spec.name.trim().to_owned();
        if spec.hook != Hook::Paste && spec.conditions.has_target() {
            return Err(PASTE_TARGET);
        }
        if spec.hook == Hook::Block
            && (spec.conditions.tests.is_empty()
                || spec.conditions.tests.iter().any(|t| t.value.is_empty()))
        {
            return Err("禁止保存需要填写有效条件");
        }
        spec.conditions.validate_draft(spec.hook == Hook::Paste)?;
        Ok(spec)
    }
}

enum Edit {
    Add,
    Copy(usize),
    Remove(usize),
    Swap(usize, usize),
    Upgrade(usize, Op),
}

impl Edit {
    fn apply(self, steps: &mut Vec<Step>) -> usize {
        match self {
            Self::Add => {
                steps.push(Step::new(Op::Transform(Action::Trim)));
                steps.len() - 1
            }
            Self::Copy(i) => {
                steps.insert(i + 1, Step { id: 0, ..steps[i] });
                i + 1
            }
            Self::Remove(i) => {
                steps.remove(i);
                i.saturating_sub(1)
            }
            Self::Swap(i, j) => {
                steps.swap(i, j);
                j
            }
            Self::Upgrade(i, op) => {
                steps[i].op = op;
                i
            }
        }
    }
}

fn empty_test() -> Test {
    Test {
        field: Field::Contains,
        value: String::new(),
        not: false,
    }
}

fn tool(ui: &mut Ui<'_>, icon: I, group: &str, label: &str, disabled: bool) -> bool {
    ui.button(label)
        .icon(icon)
        .small()
        .icon_only()
        .ghost()
        .tooltip(label)
        .aria_label(format!("{group} · {label}"))
        .disabled(disabled)
        .clicked()
}

fn note(ui: &mut Ui<'_>, message: &str) {
    ui.text(message)
        .w_fill()
        .text_color(MUTED)
        .text_size(13)
        .line_height(17);
}

/// An upgrade is an explicit selection in a draft. Flow rollback can put
/// the current version *behind* the pinned one. Built-ins are distinct.
fn reference(s: &State, op: Op) -> Option<(Pin, u64)> {
    match op {
        Op::Template(pin) if pin.id != 0 => Some((pin, s.templates().latest(pin.id)?.revision)),
        Op::Workflow(pin) => Some((pin, s.rules().record(pin.id)?.active?)),
        _ => None,
    }
}

pub(super) fn pin_hint(s: &State, op: Op) -> String {
    match reference(s, op) {
        Some((pin, v)) if v > pin.revision => format!(" · 可升级至 v{v}"),
        Some((pin, v)) if v < pin.revision => format!(" · 当前 v{v}"),
        _ => String::new(),
    }
}

fn upgrade_choice(ui: &mut Ui<'_>, s: &State, step: &Step, i: usize, ime: bool) -> Option<Edit> {
    let (pin, revision) = reference(s, step.op)?;
    if revision <= pin.revision {
        return None;
    }
    let current = Pin {
        id: pin.id,
        revision,
    };
    let (op, name) = match step.op {
        Op::Template(_) => (
            Op::Template(current),
            s.templates().get(pin.id, revision)?.name.clone(),
        ),
        Op::Workflow(_) => (
            Op::Workflow(current),
            s.rules().pinned(current)?.name.clone(),
        ),
        _ => return None,
    };
    let (w, h) = ui.window_size();
    let inline = management::shows_rail(w, h);
    let label = format!("v{} 已固定 · 当前 v{revision} · {name}", pin.revision);
    ui.key(("upgrade", step.id, step.op, op), |ui| {
        let switch = |ui: &mut Ui<'_>| {
            ui.button(format!("改用 v{revision}"))
                .aria_label(format!("动作 {} · 改用 v{revision}", i + 1))
                .tooltip(if inline {
                    format!("{label}。只修改当前草稿，重新联测后才能发布。")
                } else {
                    "只改草稿，需重新联测".to_owned()
                })
                .small()
                .outline()
                .disabled(ime || s.busy() || s.updating_rules() || s.updating_templates())
                .clicked()
                .then_some(Edit::Upgrade(i, op))
        };
        if inline {
            return switch(ui);
        }
        ui.row()
            .w_fill()
            .h(34)
            .gap(7)
            .items_center()
            .children(|ui| {
                ui.text(&label)
                    .w_fill()
                    .truncate()
                    .tooltip(&label)
                    .text_size(13)
                    .text_color(MUTED);
                switch(ui)
            })
    })
}

fn operations(s: &State, id: Option<u64>, steps: &[Step]) -> Vec<(Op, String)> {
    let mut options: Vec<_> = [
        Action::CleanLink,
        Action::Trim,
        Action::TrimLines,
        Action::RemoveEmpty,
        Action::Deduplicate,
        Action::JoinLines,
        Action::Upper,
        Action::Lower,
        Action::PrettyJson,
        Action::CompactJson,
        Action::Markdown,
    ]
    .into_iter()
    .map(|a| (Op::Transform(a), a.title().to_owned()))
    .collect();
    for d in s.template_choices() {
        let pin = Pin {
            id: d.id,
            revision: d.revision,
        };
        let kind = if d.id == 0 { "内置" } else { "模板" };
        options.push((
            Op::Template(pin),
            format!("{kind} · v{} · {}", pin.revision, d.name),
        ));
    }
    for r in &s.rules().entries {
        if Some(r.id) != id
            && let (Some(active), Some(spec)) = (r.active, r.published())
            && spec.hook == Hook::Flow
        {
            let pin = Pin {
                id: r.id,
                revision: active,
            };
            options.push((
                Op::Workflow(pin),
                format!("流程 #{} · v{active} · {}", r.id, spec.name),
            ));
        }
    }
    // A selection can refer to an older immutable revision. Give that exact
    // pin a visible label even if it is no longer a default menu choice.
    for step in steps {
        if options.iter().any(|(op, _)| *op == step.op) {
            continue;
        }
        let (kind, pin, name) = match step.op {
            Op::Template(pin) => (
                "模板",
                pin,
                s.templates()
                    .get(pin.id, pin.revision)
                    .map(|d| d.name.clone()),
            ),
            Op::Workflow(pin) => ("流程", pin, s.rules().pinned(pin).map(|d| d.name.clone())),
            Op::Transform(_) => continue,
        };
        let label = name.map_or_else(
            || format!("{kind} #{} · v{} 不可用", pin.id, pin.revision),
            |name| {
                format!(
                    "{kind} #{} · v{} 已固定{} · {name}",
                    pin.id,
                    pin.revision,
                    pin_hint(s, step.op)
                )
            },
        );
        options.push((step.op, label));
    }
    options
}
