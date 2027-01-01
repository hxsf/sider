//! U11 and U24 are presentations of a single coordinator-owned preview. The
//! strip never evaluates a rule or issues a second read to populate its label.
use super::*;
use crate::ui::actions::{bypass_label, source_label};
use cliploom::{
    rules::Op,
    transform::{Action, Preview, links},
};

enum Change {
    Skip(bool),
    Inspect,
    Expand,
}

fn source_name(s: &State) -> &'static str {
    s.selected_row()
        .map_or("获准内容", |row| source_label(s, row))
}

fn rule_action(s: &State, p: &Preview) -> Option<Op> {
    let [pin] = p.matched_pins.as_slice() else {
        return None;
    };
    let mut enabled = s
        .rules()
        .pinned(*pin)?
        .steps
        .iter()
        .filter(|step| step.enabled);
    let first = enabled.next()?.op;
    enabled.next().is_none().then_some(first)
}

fn removed(s: &State, p: &Preview) -> Option<usize> {
    if rule_action(s, p) != Some(Op::Transform(Action::CleanLink)) {
        return None;
    }
    let original = &s.selected_row()?.inline()?.text;
    let result = s.output_text()?;
    if original.len() <= result.len() {
        return None;
    }
    let params = links::inspect(original).ok()?;
    (!params.is_empty() && links::inspect(result).ok()?.is_empty()).then_some(params.len())
}

pub(super) fn badge(s: &State, p: &Preview) -> Option<String> {
    if p.bypass {
        return Some("已跳过".into());
    }
    if !p.processed() {
        return None;
    }
    Some(removed(s, p).map_or_else(|| "规则命中".into(), |n| format!("待移除 {n} 项")))
}

pub(super) fn effect(s: &State, p: &Preview) -> String {
    if p.pending {
        return "正在核对规则".into();
    }
    if p.bypass {
        return "仅此项跳过处理".into();
    }
    if !p.processed() {
        return format!("保留{}", source_name(s));
    }
    if let Some(data) = s.selected_row().and_then(|row| row.inline()) {
        let before = &data.text;
        if Some(before.as_str()) == s.output_text() {
            return format!("与{}相同", source_name(s));
        }
        if let Some(n) = removed(s, p) {
            return format!("将移除 {n} 个跟踪参数");
        }
    }
    format!("已应用 {} 条规则", p.matched.len())
}

impl Panel {
    pub(in crate::ui) fn wants_rule_shelf(&self, s: &State) -> bool {
        self.actions_scope != Some(s.scope)
            && self.in_actions(s)
            && !s.is_draft()
            && !s.in_archive()
            && !s.editing_copy()
            && !s.trying_template()
            && self.library.is_none()
            && s.target_available()
            && s.preview().is_some_and(|p| {
                p.automatic
                    && !p.frozen
                    && p.steps.is_empty()
                    && p.missing.is_none()
                    && p.error.is_none()
                    && !p.transient
                    && (p.ready() || p.pending)
            })
    }

    pub(in crate::ui) fn desktop_shelf(
        &mut self,
        ui: &mut Ui<'_>,
        s: &mut State,
        w: f32,
        ime: bool,
    ) {
        let mut style = ui.theme();
        style.control_height = 37.;
        style.font_size = 15.;
        style.radius = 10.;
        ui.with_theme(style, |ui| {
            ui.column()
                .fill()
                .px(20)
                .pt(13)
                .pb(9)
                .children(|ui| self.deck(ui, s, w, ime));
        });
    }

    pub(in crate::ui) fn rule_shelf(
        &mut self,
        ui: &mut Ui<'_>,
        s: &mut State,
        w: f32,
        ime: bool,
        bypass: bool,
    ) {
        let Some(p) = s.preview() else { return };
        let key = p.view;
        let request = p.request;
        let ready = p.ready() && !s.busy() && s.selected.ready() == Some(key);
        let can_toggle = ready && (p.bypass || p.processed());
        let skip = p.bypass;
        let mut next = None;
        let body = ui.column().fill();
        let body = if cfg!(target_os = "macos") {
            body
        } else {
            body.bg(WASH)
        };
        body.children(|ui| {
            ui.spacer();
            if let Some(p) = s.preview() {
                ui.key(
                    ("review", key.entry, key.revision, p.request, p.pending),
                    |ui| {
                        next = strip(ui, s, p, w, can_toggle, ready);
                    },
                );
            }
            ui.row().h(if skip { 21 } else { 25 });
            if next.is_none()
                && bypass
                && can_toggle
                && !self.editing
                && self.presented_action == Some(key)
            {
                next = Some(Change::Skip(!skip));
            }
            ui.column()
                .w_fill()
                .h(324)
                .bg(WASH)
                .border(1, WHITE)
                .rounded(WINDOW_RADIUS)
                .overflow_hidden()
                .children(|ui| {
                    self.desktop_shelf(ui, s, w, ime);
                });
        });
        if s.screen != Screen::Preview || !s.visible || s.editing_copy() || s.trying_template() {
            self.presented_action = None;
            return;
        }
        // Changing result, group, search, or card invalidates this preview.
        // Return to the same deck; do not evaluate the new row automatically.
        if s.preview().is_none() {
            s.cards();
            self.presented_action = None;
            ui.request_repaint();
            return;
        }
        if s.selected.ready() != Some(key) || !self.wants_rule_shelf(s) {
            self.presented_action = None;
            return;
        }
        self.presented_action = ready.then_some(key);
        if let Some(change) = next
            && !ime
            && ready
        {
            self.presented_action = None;
            match change {
                Change::Skip(skip) => s.set_bypass(skip),
                Change::Inspect => self.open_matched_rules(ui, s, key, request),
                Change::Expand => self.open_actions(ui, s, None),
            }
            ui.clear_focus();
            ui.request_repaint();
            s.wake();
        }
    }
}

fn strip(
    ui: &mut Ui<'_>,
    s: &State,
    p: &Preview,
    w: f32,
    can_toggle: bool,
    ready: bool,
) -> Option<Change> {
    let mut next = None;
    let matched = !p.matched_pins.is_empty();
    let skip = p.bypass;
    let width = if skip { 892. } else { 663. };
    let gap: f32 = if skip { 77. } else { 161. };
    let label = if p.pending {
        "正在核对粘贴规则".to_owned()
    } else if skip {
        bypass_label(p)
    } else {
        match p.matched.as_slice() {
            [] => "没有匹配的粘贴规则".to_owned(),
            [name] => name.clone(),
            [first, second] => format!("{first} → {second}"),
            [first, second, ..] => format!("{first} → {second} → …"),
        }
    };
    let version = if skip {
        "规则仍启用".to_owned()
    } else if let [pin] = p.matched_pins.as_slice() {
        format!("已启用 v{}", pin.revision)
    } else if matched {
        format!("命中 {} 条", p.matched_pins.len())
    } else if p.pending {
        "处理中".into()
    } else {
        source_name(s).into()
    };
    let explain = if skip && ready {
        format!(
            "本次使用{}。可确认复制或粘贴，恢复后可调整步骤。切换卡片后恢复处理。",
            source_name(s)
        )
    } else if skip {
        format!("本次使用{}。切换卡片后恢复正常处理。", source_name(s))
    } else if p.pending {
        "核对完成后再选择动作".into()
    } else if !p.processed() {
        "未改动所选内容".into()
    } else if let Some(op) = rule_action(s, p) {
        match op {
            Op::Transform(action) => format!("动作   {}", action.title()),
            Op::Template(_) => "动作   套用模板".into(),
            Op::Workflow(_) => "动作   执行工作流".into(),
        }
    } else if p.matched.len() > 1 {
        match p.verified_rule_steps() {
            Some(0) => "本次未执行转换".into(),
            Some(n) => format!("自动处理 {n} 步"),
            None => "可逐条查看命中条件".into(),
        }
    } else {
        format!("已应用 {} 条规则", p.matched.len())
    };
    let mut theme = ui.theme();
    theme.control_height = 40.;
    theme.font_size = 15.;
    theme.radius = 10.;
    let height = if skip {
        (ui.window_size().1 - 345.).min(174.)
    } else {
        157.
    };
    ui.with_theme(theme, |ui| {
        ui.row().w_fill().h(height).children(|ui| {
            ui.spacer();
            ui.column()
                .w(width)
                .h_fill()
                .px(25)
                .py(16)
                .bg(WHITE)
                .border(1, Color::hex(0xd7e1dd))
                .rounded(14)
                .children(|ui| {
                    ui.row()
                        .h(27)
                        .w_fill()
                        .items_center()
                        .gap(18)
                        .children(|ui| {
                            ui.row().max_w(width - 189.).children(|ui| {
                                ui.text(&label)
                                    .text_size(17)
                                    .font_bold()
                                    .truncate()
                                    .tooltip(&label);
                            });
                            chip(ui, &version, TEAL, PALE);
                            ui.spacer();
                        });
                    ui.column().fill().justify_center().children(|ui| {
                        if let Some(value) = s.output_text() {
                            ui.text(prefix(value, 1024))
                                .w_fill()
                                .mono()
                                .line_height(22)
                                .text_color(if skip { INK } else { TEAL })
                                .text_size(if skip { 16 } else { 17 })
                                .line_clamp(if skip { 3 } else { 2 });
                        } else {
                            hint(ui, "正在准备预览…");
                        }
                    });
                    ui.row()
                        .h(40)
                        .w_fill()
                        .items_center()
                        .gap(12)
                        .children(|ui| {
                            ui.text(explain)
                                .text_size(14)
                                .text_color(MUTED)
                                .w_fill()
                                .truncate();
                            if skip || can_toggle {
                                let label = if skip {
                                    "恢复处理结果   Shift+Enter"
                                } else {
                                    "本次跳过   Shift+Enter"
                                };
                                let ax = if skip { "恢复处理" } else { "跳过处理" };
                                if ui
                                    .button(label)
                                    .w(if skip { 246 } else { 232 })
                                    .aria_label(ax)
                                    .outline()
                                    .disabled(!can_toggle)
                                    .clicked()
                                {
                                    next = Some(Change::Skip(!skip));
                                }
                            }
                            if !skip {
                                let show = if matched {
                                    "查看规则"
                                } else {
                                    "查看详情"
                                };
                                let mut style = ui.theme();
                                style.accent = PALE;
                                style.accent_hover = Color::hex(0xc8e8de);
                                style.accent_foreground = TEAL;
                                if ui.with_theme(style, |ui| {
                                    ui.button(show)
                                        .w(116)
                                        .primary()
                                        .disabled(
                                            !ready
                                                || s.updating_rules()
                                                || matched
                                                    && p.paste_conditions(s.rules()).is_empty(),
                                        )
                                        .clicked()
                                }) {
                                    next = Some(if matched {
                                        Change::Inspect
                                    } else {
                                        Change::Expand
                                    });
                                }
                            }
                        });
                });
            ui.row().w(gap.min(w - width - 12.));
        });
    });
    next
}
