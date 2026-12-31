//! Only an explicit action changes the plan. Rendering the source, including
//! a link, never parses a document or makes a request to its owner.
use super::{cards::prefix, *};
use cliploom::transform::{Action, MAX_STEPS, Preview};

enum Edit {
    Add(Action),
    Keep(usize, bool),
    Undo,
    Reset,
    Bypass(bool),
}

impl Panel {
    pub(super) fn in_actions(&self, s: &State) -> bool {
        s.screen == Screen::Preview
            && !s.rich_output()
            && !s.picture_selected()
            && s.preview()
                .is_some_and(|p| p.automatic || self.actions_scope == Some(s.scope))
    }

    pub(super) fn actions_shortcut(ui: &Ui<'_>) -> bool {
        let input = ui.input();
        ui.window_focused()
            && input.shortcuts.as_slice() == [Shortcut::command('k')]
            && input.keys.is_empty()
            && input.text.is_empty()
            && !input.pressed
            && !input.released
            && !input.down
            && !input.cancel
    }

    pub(super) fn bypass_shortcut(&self, ui: &Ui<'_>, s: &State) -> bool {
        let input = ui.input();
        ui.window_focused()
            && !s.busy()
            && !self.preedit
            && input.preedit.is_empty()
            && input.shortcuts.as_slice() == [Shortcut::new(Key::Enter).shift()]
            && input.keys.as_slice() == [Key::Enter]
            && input.text.is_empty()
            && !input.pressed
            && !input.released
            && !input.down
            && !input.cancel
    }

    pub(super) fn suggestion(text: &str) -> Option<Action> {
        let start = prefix(text, 512).trim_start();
        if prefix(start, 8).eq_ignore_ascii_case("https://")
            || prefix(start, 7).eq_ignore_ascii_case("http://")
        {
            Some(Action::CleanLink)
        } else if start.starts_with(['{', '[']) {
            Some(Action::PrettyJson)
        } else {
            None
        }
    }

    pub(super) fn action_entry(&mut self, ui: &mut Ui<'_>, s: &mut State, w: f32) -> bool {
        if s.picture_selected() || s.rich_output() {
            return true;
        }
        let label = if cfg!(target_os = "macos") {
            "动作  ⌘K"
        } else {
            "动作  Ctrl+K"
        };
        let stamp = s.selected.ready().map(|k| (k.session, k.entry, k.revision));
        let button = ui.key(("action-entry", stamp), |ui| {
            let b = ui
                .button(if w >= 1100. { label } else { "动作" })
                .aria_label("动作")
                .tooltip(label)
                .outline()
                .disabled(stamp.is_none() || s.busy() || s.searching());
            if w <= 745. {
                b.small()
            } else if w >= 900. {
                b.icon(I::Layers)
            } else {
                b
            }
            .response()
        });
        if button.clicked() {
            self.open_actions(ui, s, None);
        }
        !button.focused()
    }

    pub(super) fn open_actions(&mut self, ui: &mut Ui<'_>, s: &mut State, first: Option<Action>) {
        if s.picture_selected() || s.rich_output() {
            return;
        }
        if s.screen != Screen::Preview {
            s.open_preview();
        }
        if s.screen == Screen::Preview && s.preview().is_some() && !s.busy() {
            self.actions_scope = Some(s.scope);
            ui.clear_focus();
            if let Some(step) = first {
                s.apply_step(step);
            }
        }
    }

    pub(super) fn action_preview(
        &mut self,
        ui: &mut Ui<'_>,
        s: &mut State,
        w: f32,
        ime: bool,
        bypass: bool,
    ) {
        self.title(
            ui,
            s,
            if s.demo {
                "示例动作"
            } else if w < 410. {
                "处理预览"
            } else {
                "动作与预览"
            },
        );
        if s.editing_copy() || self.fill.is_some() || s.screen != Screen::Preview || !s.visible {
            return;
        }
        let (Some(p), Some(row)) = (s.preview(), s.selected_row()) else {
            return;
        };
        let editable = !p.frozen && !s.busy() && s.selected.ready() == Some(p.view);
        let mut edit = (editable && bypass && p.has_steps()).then_some(Edit::Bypass(!p.bypass));
        let input = &row.data.text;
        let source = if row.protected {
            "受保护文本"
        } else if s.is_draft() {
            "临时副本"
        } else if s.demo {
            "示例原文"
        } else {
            "历史副本"
        };
        let narrow = w < 640.;
        let compare = w >= 900. && p.has_steps() && !p.bypass;
        let short = ui.window_size().1 < 352.;
        let result = p.result.as_ref().map_or("", |d| d.text.as_str());
        let label = if !p.has_steps() {
            source
        } else if p.bypass {
            "已跳过处理"
        } else if p.pending {
            "正在处理…"
        } else if p.error.is_some() {
            if result.is_empty() {
                "结果为空"
            } else {
                "上一步内容"
            }
        } else {
            "处理结果"
        };

        // Leave scrolling attached to the list when an individual parameter
        // changes. Each control still belongs to exactly one displayed reply.
        let controls = |ui: &mut Ui<'_>, edit: &mut Option<Edit>| {
            ui.key((p.request, p.pending), |ui| {
                parameters(ui, p, editable, edit);
                if narrow && p.has_steps() {
                    body(ui, label, result, true);
                    line(ui);
                }
                tools(ui, p, editable, short, edit)
            });
        };
        if narrow {
            toolbar(ui, p, editable, true, &mut edit);
            status(ui, p);
            ui.key(("stack", p.steps.len()), |ui| {
                ui.scroll()
                    .fill()
                    .bg(WHITE)
                    .rounded(12)
                    .border(1, STROKE)
                    .p(10)
                    .gap(8)
                    .children(|ui| {
                        controls(ui, &mut edit);
                        if !p.has_steps() {
                            line(ui);
                            body(ui, source, input, false);
                        }
                    });
            });
        } else {
            let outer = if short {
                20.
            } else if w >= 850. {
                36.
            } else {
                24.
            };
            let tools_width = if w >= 900. { 266. } else { 230. };
            let content = w - outer - tools_width - 12.;
            let pane_width = if compare {
                ((content - 10.) / 2.).floor()
            } else {
                content
            };
            ui.row().fill().gap(12).children(|ui| {
                ui.key(("choices", p.steps.len(), p.bypass), |ui| {
                    ui.scroll()
                        .w(tools_width)
                        .h_fill()
                        .bg(WHITE)
                        .rounded(12)
                        .border(1, STROKE)
                        .p(if short { 8 } else { 12 })
                        .gap(if short { 5 } else { 8 })
                        .children(|ui| controls(ui, &mut edit));
                });
                ui.column().w(content).h_fill().gap(8).children(|ui| {
                    toolbar(ui, p, editable, false, &mut edit);
                    status(ui, p);
                    ui.row().fill().gap(10).children(|ui| {
                        if compare {
                            pane(ui, source, input, false, pane_width);
                        }
                        ui.key(p.request, |ui| {
                            pane(ui, label, result, p.has_steps() && !p.bypass, pane_width)
                        });
                    });
                });
            });
        }
        if let Some(change) = edit {
            // Do not also process a copy, paste or bare Enter in this pass.
            self.presented_action = None;
            match change {
                Edit::Add(step) => s.apply_step(step),
                Edit::Keep(index, keep) => s.set_link_keep(index, keep),
                Edit::Undo => s.undo_step(),
                Edit::Reset => s.reset_steps(),
                Edit::Bypass(skip) => s.set_bypass(skip),
            }
            ui.clear_focus();
            ui.request_repaint();
            s.wake();
            return;
        }
        let message = s.message.unwrap_or(if s.demo {
            "仅演示 · 不改动系统剪贴板"
        } else if s.transient_output() {
            "含模板填写内容 · 仅本次使用"
        } else if p.bypass {
            "仅跳过本次动作，隐私保护仍生效"
        } else if !p.has_steps() {
            "选择动作查看结果，历史内容保持不变"
        } else if w < 850. {
            "仅输出纯文本 · 历史不变"
        } else {
            "仅输出纯文本 · 历史内容保持不变"
        });
        let presented = (editable && p.ready()).then_some(p.view);
        self.preview_footer(ui, s, w, ime, message);
        self.presented_action = presented;
    }
}

fn pane(ui: &mut Ui<'_>, label: &str, text: &str, active: bool, width: f32) {
    ui.scroll()
        .w(width)
        .h_fill()
        .rounded(12)
        .p(12)
        .gap(9)
        .bg(WHITE)
        .border(1, if active { TEAL } else { STROKE })
        .children(|ui| body(ui, label, text, active));
}

fn body(ui: &mut Ui<'_>, label: &str, text: &str, active: bool) {
    let shown = prefix(text, 16 * 1024);
    ui.row().w_fill().items_center().gap(8).children(|ui| {
        ui.text(label)
            .font_semibold()
            .text_color(if active { TEAL } else { MUTED });
        ui.spacer();
        hint(ui, format!("{} 字节", text.len()));
    });
    if shown.len() < text.len() {
        ui.text("仅预览前 16 KiB · 操作使用全文")
            .w_fill()
            .text_size(13)
            .text_color(WARN);
    }
    ui.text(shown).mono().text_size(15).line_height(22).w_fill();
}

fn status(ui: &mut Ui<'_>, p: &Preview) {
    let (text, color) = if let Some(error) = &p.error {
        (error.as_str(), DANGER)
    } else if p.bypass {
        ("已跳过处理，恢复后可继续添加动作", WARN)
    } else if p.pending {
        ("正在生成预览…", MUTED)
    } else if let Some(note) = &p.notice {
        (note.as_str(), TEAL)
    } else {
        return;
    };
    ui.text(text)
        .w_fill()
        .text_size(13)
        .text_color(color)
        .truncate()
        .tooltip(text);
}

fn toolbar(ui: &mut Ui<'_>, p: &Preview, editable: bool, narrow: bool, edit: &mut Option<Edit>) {
    let steps = p
        .steps
        .iter()
        .map(|a| a.title())
        .collect::<Vec<_>>()
        .join(" → ");
    ui.row()
        .w_fill()
        .h(32)
        .items_center()
        .gap(6)
        .children(|ui| {
            if !p.has_steps() {
                ui.text("预览").text_size(16).font_semibold();
                hint(ui, "还没有添加动作");
                return;
            }
            let title = match p.steps.last() {
                Some(step) => format!("{} 步 · {}", p.steps.len(), step.title()),
                None => "粘贴规则".to_owned(),
            };
            let steps = if p.automatic {
                if steps.is_empty() {
                    "粘贴规则".to_owned()
                } else {
                    format!("自动处理 → {steps}")
                }
            } else {
                steps
            };
            ui.text(if (p.steps.len() == 1 && !p.automatic) || narrow {
                &title
            } else {
                &steps
            })
            .w_fill()
            .font_semibold()
            .truncate()
            .tooltip(&steps);
            ui.key((p.request, p.pending), |ui| {
                let undo = ui
                    .button("撤销一步")
                    .small()
                    .ghost()
                    .icon(I::Undo)
                    .aria_label("撤销一步")
                    .tooltip("撤销一步")
                    .disabled(!editable || p.steps.is_empty());
                if (if narrow { undo.icon_only() } else { undo }).clicked() {
                    *edit = Some(Edit::Undo);
                }
                if ui
                    .button("清空步骤")
                    .small()
                    .ghost()
                    .icon(I::RotateCcw)
                    .icon_only()
                    .aria_label("清空步骤")
                    .tooltip("清空步骤")
                    .disabled(!editable || p.steps.is_empty())
                    .clicked()
                {
                    *edit = Some(Edit::Reset);
                }
                let label = if p.bypass {
                    "恢复处理"
                } else {
                    "跳过处理"
                };
                if ui
                    .button(label)
                    .outline()
                    .small()
                    .tooltip(format!("{label}  Shift+Enter"))
                    .disabled(!editable)
                    .clicked()
                {
                    *edit = Some(Edit::Bypass(!p.bypass));
                }
            });
        });
}

fn parameters(ui: &mut Ui<'_>, p: &Preview, editable: bool, edit: &mut Option<Edit>) {
    let enabled = editable && p.ready() && !p.bypass;
    if p.steps.last() == Some(&Action::CleanLink) && !p.params.is_empty() {
        ui.text("勾选要保留的参数").font_semibold().text_color(TEAL);
        for param in &p.params {
            let mut keep = param.keep;
            let text = format!("{} · {}={}", param.index + 1, param.name, param.value);
            let mut label: String = text.chars().take(21).collect();
            if label.len() < text.len() {
                label.push('…');
            }
            ui.key(param.index, |ui| {
                if ui
                    .checkbox(&mut keep, &label)
                    .aria_label(format!("保留参数 {text}"))
                    .tooltip(prefix(&text, 160))
                    .disabled(!enabled)
                    .changed()
                {
                    *edit = Some(Edit::Keep(param.index, keep));
                }
            });
        }
        line(ui);
    }
}

fn tools(ui: &mut Ui<'_>, p: &Preview, editable: bool, short: bool, edit: &mut Option<Edit>) {
    use Action::*;
    let add = editable && p.ready() && !p.bypass && p.steps.len() < MAX_STEPS;
    let suggestion = p.result.as_ref().and_then(|d| Panel::suggestion(&d.text));
    let selected = p.steps.last().copied();
    let json = suggestion == Some(PrettyJson);
    if suggestion == Some(CleanLink)
        && selected != Some(CleanLink)
        && ui
            .button(CleanLink.title())
            .icon(I::Link)
            .small()
            .w_fill()
            .outline()
            .disabled(!add)
            .clicked()
    {
        *edit = Some(Edit::Add(CleanLink));
    }
    if p.steps.is_empty()
        && p.result
            .as_ref()
            .is_some_and(|source| source.html.is_some())
        && ui
            .button(Markdown.title())
            .icon(I::FileText)
            .small()
            .w_fill()
            .outline()
            .disabled(!add)
            .clicked()
    {
        *edit = Some(Edit::Add(Markdown));
    }
    if !short {
        hint(
            ui,
            if add {
                "添加动作"
            } else if p.steps.len() >= MAX_STEPS {
                "已达 16 步上限"
            } else {
                "可用动作"
            },
        );
    }
    let mut pair = |ui: &mut Ui<'_>, left: Action, right: Action| {
        ui.row().w_fill().gap(6).children(|ui| {
            for step in [left, right] {
                if ui
                    .button(step.title())
                    .small()
                    .outline()
                    .w_fill()
                    .disabled(!add)
                    .clicked()
                {
                    *edit = Some(Edit::Add(step));
                }
            }
        });
    };
    if json {
        pair(ui, PrettyJson, CompactJson);
    }
    pair(ui, Trim, TrimLines);
    pair(ui, RemoveEmpty, Deduplicate);
    pair(ui, Upper, Lower);
    if !json {
        pair(ui, PrettyJson, CompactJson);
    }
    if ui
        .button(JoinLines.title())
        .w_fill()
        .small()
        .outline()
        .disabled(!add)
        .clicked()
    {
        *edit = Some(Edit::Add(JoinLines));
    }
}
