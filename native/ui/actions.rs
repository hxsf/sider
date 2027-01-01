//! Only an explicit action changes the plan. Rendering the source, including
//! a link, never parses a document or makes a request to its owner.
use super::{cards::prefix, *};
use cliploom::session::ManualOutput;
use cliploom::transform::{Action, MAX_STEPS, Preview};

mod desktop;
mod document;
mod menu;
mod order;
mod output;
pub(super) use order::Order;

const MARKDOWN_NOTE: &str = "转换会忽略样式及链接地址";
const LINK_TEMPLATE: &str = "套用 Markdown 链接模板";
const SHORT_DESKTOP: f32 = 430.;
const RESTORE_FIRST: &str = "已跳过处理，恢复后可继续添加动作";

// Keep narrow, filtered and full-size action lists on the same gate. Undo
// and clearing the plan remain available when only appending is blocked.
fn preview_block(s: &State, p: &Preview, editable: bool) -> Option<&'static str> {
    if p.frozen {
        Some("目标已释放，仅可复制")
    } else if !editable || p.pending {
        Some("请等当前处理完成")
    } else if s.mask_reset_required() && !s.demo {
        Some("请先在设置中核对遮盖词")
    } else if p.bypass {
        Some(RESTORE_FIRST)
    } else if p.missing.is_some() {
        Some("请先填写必填项")
    } else if !p.ready() {
        Some("上一步未完成，请先核对结果")
    } else {
        None
    }
}
fn append_block(p: &Preview, blocked: Option<&'static str>) -> Option<&'static str> {
    blocked.or((p.steps.len() >= MAX_STEPS).then_some("已达 16 步上限，请先撤销一步"))
}
fn action_hint(ui: &mut Ui<'_>, reason: &'static str) {
    ui.text(reason).w_fill().text_size(13).text_color(WARN);
}

fn offer_link_template(s: &State, p: &Preview) -> bool {
    // The fill page opens its preferred manual pin, otherwise the first
    // built-in. Never promise Markdown if another pin has been requested.
    p.steps.is_empty()
        && p.paste_actions()
            .last()
            .is_some_and(|step| step.action == Action::CleanLink)
        && p.result
            .as_ref()
            .is_some_and(|data| Panel::suggestion(&data.text) == Some(Action::CleanLink))
        && s.manual_template_pin()
            .is_none_or(|pin| pin.id == 0 && pin.revision == 1)
        && !s.demo
        && !s.trying_template()
        && !s.mask_reset_required()
        && !s.updating_templates()
}

fn link_template_button(ui: &mut Ui<'_>, p: &Preview, blocked: Option<&str>, tall: bool) -> bool {
    let mut theme = ui.theme();
    theme.accent = PALE;
    theme.accent_foreground = TEAL;
    theme.accent_hover = Color::hex(0xc9eae0);
    theme.accent_active = Color::hex(0xb9e4d7);
    theme.control_height = if tall { 48. } else { 36. };
    theme.font_size = if tall { 16. } else { 13. };
    ui.with_theme(theme, |ui| {
        ui.key(("link-template", p.request, p.view.revision), |ui| {
            ui.button(LINK_TEMPLATE)
                .icon(I::Plus)
                .primary()
                .w_fill()
                .aria_description(blocked.unwrap_or("使用清理后的链接，填写标题并核对后再确认"))
                .disabled(blocked.is_some())
                .clicked()
        })
    })
}

fn auto_caption(p: &Preview) -> Option<String> {
    let count = p.paste_actions().len();
    if count == 0 {
        return None;
    }
    let title = if count == 1 {
        "第 1 步".to_owned()
    } else {
        format!("自动处理 {count} 步")
    };
    let effect = match p.removed_tracking() {
        Some(0) => "未发现跟踪参数".to_owned(),
        Some(n) => format!("已移除 {n} 个跟踪参数"),
        None => "规则处理结果".to_owned(),
    };
    Some(format!("{title}  ·  {effect}"))
}

fn markdown_title(s: &State, p: &Preview) -> bool {
    p.steps.last() == Some(&Action::Template)
        && s.manual_rule()
            .ok()
            .and_then(|spec| spec.steps.last().map(|step| step.op))
            == Some(cliploom::rules::Op::Template(cliploom::rules::Pin {
                id: 0,
                revision: 1,
            }))
}

pub(super) fn source_label(s: &State, row: &cliploom::model::Entry) -> &'static str {
    if row.protected {
        "脱敏内容"
    } else if s.is_draft() {
        "临时副本"
    } else if s.demo {
        "示例原文"
    } else if !row.applied.is_empty() {
        "历史副本"
    } else if row.has_html() {
        "纯文本备选"
    } else {
        "原文"
    }
}

pub(super) fn bypass_label(p: &Preview) -> String {
    match p.bypassed_steps() {
        Some(0) => "本次未执行转换".into(),
        Some(n) => format!("本次跳过 {n} 步"),
        None => "本次跳过处理 · 步数未核对".into(),
    }
}

enum Edit {
    Output(cliploom::model::ViewKey, ManualOutput),
    Order(cliploom::model::ViewKey),
    Inspect(cliploom::model::ViewKey, u64),
    Add(Action),
    Keep(usize, bool),
    Undo,
    Reset,
    Bypass(bool),
    Back,
    Template,
    Compose,
    SaveCopy,
    Rule,
}

impl Panel {
    pub(super) fn in_actions(&self, s: &State) -> bool {
        s.screen == Screen::Preview
            && !s.picture_selected()
            && s.preview().is_some_and(|p| {
                (p.automatic || self.actions_scope == Some(s.scope))
                    && (!s.rich_output() || p.bypass && !p.steps.is_empty())
            })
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
        cards::classify(text).0.suggestion()
    }

    pub(super) fn action_entry(&mut self, ui: &mut Ui<'_>, s: &mut State, w: f32) -> bool {
        if s.picture_selected() || s.rich_output() || cards::awaiting_detail(s) {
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
            } else if w >= 1100. {
                b.w(116)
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
        if s.picture_selected() || s.rich_output() || cards::awaiting_detail(s) {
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
        if self.order.is_some() {
            ui.key("manual-order", |ui| self.arrange_steps(ui, s, ime));
        } else if w >= 880. && ui.window_size().1 >= 400. {
            self.desktop_actions(ui, s, w, ime, bypass);
        } else {
            let short = ui.window_size().1 < 352.;
            ui.column()
                .fill()
                .p(if short {
                    10
                } else if w >= 850. {
                    18
                } else {
                    12
                })
                .gap(if short { 8 } else { 12 })
                .children(|ui| self.compact_actions(ui, s, w, ime, bypass));
        }
    }

    fn apply_edit(&mut self, ui: &mut Ui<'_>, s: &mut State, change: Edit) {
        self.presented_action = None;
        let change = match change {
            Edit::Bypass(false) if s.rich_output() => {
                let Some(p) = s.preview() else { return };
                Edit::Output(p.view, ManualOutput::Processed)
            }
            other => other,
        };
        match change {
            Edit::Output(view, output) => {
                ui.take_key(Key::Enter);
                ui.take_key(Key::Space);
                if let Err(fault) = s.choose_manual_output(view, output) {
                    s.message = Some(fault.message());
                }
            }
            Edit::Order(key) => self.order = Order::new(s, key),
            Edit::Inspect(key, request) => self.open_matched_rules(ui, s, key, request),
            Edit::Add(step) => s.apply_step(step),
            Edit::Keep(index, keep) => s.set_link_keep(index, keep),
            Edit::Undo => s.undo_step(),
            Edit::Reset => s.reset_steps(),
            Edit::Bypass(skip) => s.set_bypass(skip),
            Edit::Back => self.escape(ui, s),
            Edit::Template => self.open_fill(ui, s),
            Edit::Compose => self.begin_compose(ui, s, true),
            Edit::SaveCopy => {
                if let Some(key) = s.selected.ready() {
                    let _ = s.save_copy(key);
                }
            }
            Edit::Rule => match s.manual_rule() {
                Ok(spec) => {
                    s.show_settings();
                    self.open_rules(ui, s, Some(spec));
                }
                Err(error) => s.message = Some(error),
            },
        }
        self.editing = false;
        ui.clear_focus();
        ui.request_repaint();
        s.wake();
    }

    fn compact_actions(&mut self, ui: &mut Ui<'_>, s: &mut State, w: f32, ime: bool, bypass: bool) {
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
        let blocked = preview_block(s, p, editable);
        let append = append_block(p, blocked);
        let mut edit = None;
        let mut typing = self.editing || ime;
        let Some(data) = row.inline() else {
            return;
        };
        let input = &data.text;
        let source = source_label(s, row);
        let narrow = w < 640.;
        let compare =
            p.has_steps() && !p.bypass && (p.paste_actions().is_empty() || !p.steps.is_empty());
        let shortcut = offer_link_template(s, p);
        let short = ui.window_size().1 < 352.;
        let result = p.result.as_ref().map_or("", |d| d.text.as_str());
        let appended;
        let label = if !p.has_steps() || p.bypass {
            source
        } else if p.pending {
            "正在处理…"
        } else if p.damaged_json_text() {
            "遮盖后 · 纯文本"
        } else if p.error.is_some() {
            if result.is_empty() {
                "结果为空"
            } else {
                "上一步内容"
            }
        } else if !p.paste_actions().is_empty()
            && let Some(n) = p.last_manual_step()
        {
            let name = if markdown_title(s, p) {
                "标题来自本次填写"
            } else {
                "手动追加结果"
            };
            appended = format!("第 {n} 步 · {name}");
            &appended
        } else {
            "处理结果"
        };

        // Leave scrolling attached to the list when an individual parameter
        // changes. Each control still belongs to exactly one displayed reply.
        let controls = |ui: &mut Ui<'_>, query: &str, edit: &mut Option<Edit>| {
            ui.key((p.request, p.pending), |ui| {
                if let Some(reason) = append
                    && !(narrow && p.bypass && s.manual_output().is_some())
                {
                    action_hint(ui, reason);
                }
                if shortcut && query.trim().is_empty() && link_template_button(ui, p, append, false)
                {
                    *edit = Some(Edit::Template);
                }
                if query.trim().is_empty() {
                    parameters(ui, p, blocked.is_none(), edit);
                }
                if narrow && p.has_steps() {
                    body(ui, label, result, true);
                    if p.bypass && s.manual_output().is_some() {
                        return;
                    }
                    line(ui);
                }
                if !query.trim().is_empty() {
                    menu::draw_filtered(ui, p, query, append, edit);
                } else if narrow
                    && p.steps.last() == Some(&Action::Template)
                    && Self::suggestion(result).is_none()
                {
                    ui.collapsible("更多文字动作")
                        .children(|ui| tools(ui, p, append, true, edit));
                } else {
                    tools(ui, p, append, short, edit)
                }
            });
        };
        if narrow {
            toolbar(ui, s, p, row, editable, true, &mut edit);
            output::choices(ui, s, p, w, ime, &mut edit);
            if !s.rich_output() {
                compact_status(ui, p);
            }
            ui.key(("stack", p.steps.len(), s.rich_output(), p.bypass), |ui| {
                ui.scroll()
                    .fill()
                    .bg(WHITE)
                    .rounded(12)
                    .border(1, STROKE)
                    .px(8)
                    .py(5)
                    .gap(3)
                    .children(|ui| {
                        if s.rich_output() {
                            if let Some(html) = data.html.as_deref() {
                                output::stacked_html(ui, input, html);
                            }
                            return;
                        }
                        controls(ui, "", &mut edit);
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
            ui.row().fill().gap(12).children(|ui| {
                ui.column().w(tools_width).h_fill().gap(5).children(|ui| {
                    if s.rich_output() {
                        output::saved_steps(ui, p);
                        return;
                    }
                    let q = ui
                        .text_input(&mut self.action_query)
                        .icon(I::Search)
                        .aria_label("搜索动作")
                        .placeholder("搜索动作")
                        .clearable()
                        .w_fill()
                        .small()
                        .max_length(80)
                        .disabled(s.busy())
                        .response();
                    self.editing = q.focused();
                    typing |= self.editing || q.changed() || q.submitted();
                    if !ime && !s.busy() && ui.shortcut_pressed(Shortcut::command('f')) {
                        ui.focus(&q);
                        typing = true;
                    }
                    let mut skin = ui.theme();
                    skin.font_size_sm = 12.;
                    ui.with_theme(skin, |ui| {
                        ui.key(
                            ("choices", p.steps.len(), p.bypass, &self.action_query),
                            |ui| {
                                ui.scroll()
                                    .fill()
                                    .px(3)
                                    .gap(if short { 3 } else { 4 })
                                    .children(|ui| controls(ui, &self.action_query, &mut edit));
                            },
                        );
                    });
                });
                ui.column().w(content).h_fill().gap(8).children(|ui| {
                    toolbar(ui, s, p, row, editable, false, &mut edit);
                    output::choices(ui, s, p, content, ime, &mut edit);
                    compact_status(ui, p);
                    ui.column().fill().gap(6).children(|ui| {
                        if s.rich_output() {
                            pane(ui, "纯文本备选", input, false);
                            if let Some(html) = data.html.as_deref() {
                                pane(ui, "HTML 源码", html, true);
                            }
                            return;
                        }
                        if compare {
                            if let Some(upstream) = p
                                .automatic_result
                                .as_ref()
                                .filter(|_| !p.paste_actions().is_empty())
                            {
                                pane(ui, "规则处理结果", &upstream.text, false);
                            } else {
                                pane(ui, source, input, false);
                            }
                        }
                        ui.key(p.request, |ui| {
                            pane(ui, label, result, p.has_steps() && !p.bypass)
                        });
                    });
                });
            });
        }
        if editable && bypass && !typing && p.has_steps() {
            edit = Some(Edit::Bypass(!p.bypass));
        }
        if let Some(change) = edit {
            // Do not also process a copy, paste or bare Enter in this pass.
            self.apply_edit(ui, s, change);
            return;
        }
        let message = s.message.unwrap_or(if s.demo {
            "仅演示 · 不改动系统剪贴板"
        } else if s.rich_output() {
            "复制 HTML 和纯文本，不发送按键"
        } else if s.transient_output() {
            "仅本次使用 · 不会另存到历史"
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
        if self.review_footer(ui, s, true, typing) {
            return;
        }
        self.preview_footer(ui, s, w, typing, message);
        self.presented_action = presented;
    }

    /// A blank cleanup can open a private editor. Invalid JSON due to a
    /// later mask has a separate, deliberate plain-text-only confirmation.
    fn review_footer(
        &mut self,
        ui: &mut Ui<'_>,
        s: &mut State,
        compact: bool,
        typing: bool,
    ) -> bool {
        let Some(p) = s
            .preview()
            .filter(|p| s.can_edit_empty() || p.damaged_json_text())
        else {
            return false;
        };
        let view = p.view;
        let request = p.request;
        let (w, h) = ui.window_size();
        let stacked = w < 640.;
        let damaged = p.damaged_json_text();
        let empty = s.may_fill_empty();
        let pending = s.destination_pending();
        let stale = s.selected.ready() != Some(view);
        let (note, caption) = if !damaged {
            (
                "保留原内容，只编辑空白副本，不清空剪贴板",
                "确认空结果并编辑",
            )
        } else if pending {
            ("剪贴板状态已变化，请先核对副本", "重新确认副本")
        } else if empty {
            ("仅在剪贴板仍为空时复制脱敏文字", "替换剪贴板并复制纯文本")
        } else {
            (
                s.message.unwrap_or("仅复制当前脱敏文字，不会粘贴或另存"),
                "核对后复制纯文本",
            )
        };
        let describe = |ui: &mut Ui<'_>| {
            ui.text(note)
                .w_fill()
                .text_size(if compact { 13 } else { 14 })
                .text_color(MUTED);
        };
        self.presented_action = None;
        if stacked {
            describe(ui);
        }
        let mut start = false;
        let mut back = false;
        let blocked = !ui.window_focused() || self.preedit || !ui.input().preedit.is_empty();
        ui.row()
            .w_fill()
            .h(if compact {
                40
            } else if h >= 525. {
                64
            } else {
                49
            })
            .items_center()
            .gap(10)
            .children(|ui| {
                if stacked {
                    ui.spacer();
                } else {
                    describe(ui);
                }
                if compact {
                    back = ui.button("返回").outline().disabled(blocked).clicked();
                }
                start = ui.key(
                    ("review-only", request, view.session, view.revision, caption),
                    |ui| {
                        ui.button(caption)
                            .aria_description(note)
                            .primary()
                            .disabled(
                                blocked
                                    || s.busy()
                                    || stale
                                    || damaged && !empty && !pending && !s.anchor_ready(),
                            )
                            .clicked()
                    },
                );
            });
        if back || !blocked && !typing && !start && ui.key_pressed(Key::Space) {
            self.escape(ui, s);
        } else if start && !blocked {
            if !damaged {
                self.begin_empty_compose(ui, s, view);
            } else if pending {
                s.review_destination(view);
            } else if let Err(error) = s.copy_reviewed_text(view, empty) {
                s.message = Some(error.message());
            }
        }
        true
    }
}

fn pane(ui: &mut Ui<'_>, label: &str, text: &str, active: bool) {
    ui.scroll()
        .fill()
        .rounded(10)
        .px(10)
        .py(6)
        .gap(3)
        .bg(if active { PALE } else { WASH })
        .children(|ui| body(ui, label, text, active));
}

fn body(ui: &mut Ui<'_>, label: &str, text: &str, active: bool) {
    let shown = prefix(text, 16 * 1024);
    ui.row().w_fill().items_center().gap(8).children(|ui| {
        ui.text(label)
            .font_semibold()
            .text_size(13)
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
    ui.text(shown)
        .mono()
        .text_size(13)
        .line_height(18)
        .text_color(if active { TEAL } else { INK })
        .w_fill();
}

fn compact_status(ui: &mut Ui<'_>, p: &Preview) {
    if p.bypass && !p.frozen {
        ui.text(bypass_label(p))
            .w_fill()
            .text_size(13)
            .text_color(WARN);
        return;
    }
    if let Some(check) = p.checked_json() {
        ui.text(format!(
            "格式检查通过 · 保留 {} 个字段 · {} 行 → {} 行",
            check.fields, check.before, check.after
        ))
        .w_fill()
        .text_size(13)
        .text_color(TEAL);
        return;
    }
    // An upstream success must not hide a skipped or masked manual step.
    if !p.steps.is_empty()
        && (p.last_manual_step().is_none()
            || matches!(
                p.steps.last(),
                Some(Action::CompactJson | Action::PrettyJson)
            ))
    {
        status(ui, p);
        return;
    }
    if let Some(caption) = auto_caption(p) {
        ui.text(caption).w_fill().text_size(13).text_color(TEAL);
        return;
    }
    status(ui, p);
    // An unmatched paste rule can leave the original HTML available.
    // Its rule notice must never suppress the conversion warning.
    if p.ready()
        && !p.bypass
        && p.steps.is_empty()
        && p.result.as_ref().is_some_and(|data| data.html.is_some())
    {
        ui.text("转 Markdown 会忽略样式及链接地址")
            .w_fill()
            .text_size(13)
            .text_color(MUTED);
    }
}

fn status(ui: &mut Ui<'_>, p: &Preview) {
    let (text, color) = if let Some(error) = &p.error {
        (
            error.as_str(),
            if p.empty_cleanup() { WARN } else { DANGER },
        )
    } else if p.bypass && !p.frozen {
        (RESTORE_FIRST, WARN)
    } else if p.pending {
        ("正在生成预览…", MUTED)
    } else if !p.params.is_empty() && p.steps.as_slice() == [Action::CleanLink] && !p.automatic {
        let removed = p.params.iter().filter(|v| !v.keep).count();
        ui.text(format!("移除 {removed} 个跟踪参数 · 勾选可保留"))
            .text_size(13)
            .text_color(TEAL)
            .w_fill();
        return;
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

fn inspect_matches(ui: &mut Ui<'_>, s: &State, p: &Preview, edit: &mut Option<Edit>) {
    if p.paste_conditions(s.rules()).is_empty() {
        return;
    }
    let note = "按命中顺序查看条件和版本，查看后释放粘贴目标";
    let blocked = !ui.window_focused()
        || !ui.input().preedit.is_empty()
        || s.busy()
        || s.updating_rules()
        || s.selected.ready() != Some(p.view)
        || !s.target_available();
    if ui.key(
        ("inspect", p.request, p.view.session, p.view.revision),
        |ui| {
            ui.button("查看规则")
                .small()
                .outline()
                .aria_description(note)
                .tooltip(note)
                .disabled(blocked)
                .clicked()
        },
    ) {
        *edit = Some(Edit::Inspect(p.view, p.request));
    }
}

fn toolbar(
    ui: &mut Ui<'_>,
    s: &State,
    p: &Preview,
    row: &cliploom::model::Entry,
    editable: bool,
    narrow: bool,
    edit: &mut Option<Edit>,
) {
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
                _ if narrow && s.rich_output() => bypass_label(p),
                Some(step) if p.bypass || p.automatic => format!("手动 · {}", step.title()),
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
            let compact;
            let inspect = !p.paste_conditions(s.rules()).is_empty();
            ui.text(if inspect {
                let name = cards::source(row);
                compact = match (p.matched_pins.as_slice(), p.matched.as_slice()) {
                    _ if !p.steps.is_empty() && narrow => format!("追加 {} 步", p.steps.len()),
                    _ if !p.steps.is_empty() => format!("{name} · 手动追加 {} 步", p.steps.len()),
                    ([pin], [rule]) if narrow => format!("{rule} v{}", pin.revision),
                    ([pin], [rule]) => format!("{name} · {rule} v{}", pin.revision),
                    _ => format!("命中 {} 条规则", p.matched_pins.len()),
                };
                &compact
            } else if (p.steps.len() == 1 && !p.automatic) || narrow {
                &title
            } else {
                &steps
            })
            .w_fill()
            .font_semibold()
            .truncate()
            .tooltip(&steps);
            ui.key((p.request, p.pending), |ui| {
                inspect_matches(ui, s, p, edit);
                order::entry(ui, s, p, true, edit);
                if !s.rich_output() && (!inspect || !p.steps.is_empty()) {
                    let undo = ui
                        .button("撤销一步")
                        .small()
                        .ghost()
                        .icon(I::Undo)
                        .aria_label("撤销一步")
                        .tooltip("撤销一步")
                        .disabled(!editable || p.steps.is_empty());
                    if (if narrow || inspect {
                        undo.icon_only()
                    } else {
                        undo
                    })
                    .clicked()
                    {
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
                }
                let label = if p.bypass {
                    "恢复处理"
                } else {
                    "跳过处理"
                };
                if ui
                    .button(if p.bypass {
                        "恢复处理结果"
                    } else {
                        label
                    })
                    .aria_label(label)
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

fn tools(
    ui: &mut Ui<'_>,
    p: &Preview,
    blocked: Option<&str>,
    short: bool,
    edit: &mut Option<Edit>,
) {
    use Action::*;
    let add = blocked.is_none();
    let help = blocked.unwrap_or("追加到当前步骤，仅更改预览");
    let suggestion = p.result.as_ref().and_then(|d| Panel::suggestion(&d.text));
    let selected = p.steps.last().copied();
    let json = suggestion == Some(PrettyJson);
    if suggestion == Some(CleanLink)
        && selected != Some(CleanLink)
        && p.paste_actions()
            .last()
            .is_none_or(|step| step.action != CleanLink)
        && ui
            .button(CleanLink.title())
            .aria_description(help)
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
            .aria_description(blocked.unwrap_or(MARKDOWN_NOTE))
            .icon(I::FileText)
            .small()
            .w_fill()
            .outline()
            .disabled(!add)
            .clicked()
    {
        *edit = Some(Edit::Add(Markdown));
    }
    if !short && add {
        hint(ui, "添加动作");
    }
    let mut pair = |ui: &mut Ui<'_>, left: Action, right: Action| {
        ui.row().w_fill().gap(6).children(|ui| {
            for step in [left, right] {
                if ui
                    .button(step.title())
                    .aria_description(help)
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
        .aria_description(help)
        .w_fill()
        .small()
        .outline()
        .disabled(!add)
        .clicked()
    {
        *edit = Some(Edit::Add(JoinLines));
    }
}
