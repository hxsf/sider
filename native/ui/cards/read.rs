//! U23 shows a stored representation without applying an action. U04 and U26
//! may show only the previous authorized output, never the newer board body.
use super::*;
use cliploom::rules::{Op, Pin, Route};
use cliploom::transform::{Action, links, physical_lines};

const WARM: Color = Color::hex(0xfff0e7);
const SOFT: Color = Color::hex(0xeaf6f0);
const OUTLINE: Color = Color::hex(0xd7e1dd);
const LIMIT: usize = 16 * 1024;
// An externally triggered conflict exposes only the original short excerpt.
const CONFLICT_LIMIT: usize = 100;

fn heading(ui: &mut Ui<'_>, title: &str, context: &str, icon: Option<&Artwork>) {
    ui.row()
        .w_fill()
        .h(63)
        .px(22)
        .gap(11)
        .items_center()
        .children(|ui| {
            ui.image(logo()).size(30, 30);
            ui.text(title).font_bold().text_size(19);
            ui.row().w_fill().h(42).drag_window();
            if let Some(icon) = icon {
                ui.image(&icon.bitmap).size(25, 25);
            }
            ui.text(context)
                .font_medium()
                .text_size(14)
                .text_color(MUTED);
        });
    line(ui);
}

fn context(s: &State, row: &Entry, paste: bool) -> String {
    if s.demo {
        return "示例内容 · 不写入系统".to_owned();
    }
    let app = |name: &str| display_name(&application_label(name), 16);
    let origin = display_name(&source(row), 16);
    let target = s.target_name().filter(|_| paste).map_or_else(
        || "仅复制".to_owned(),
        |name| format!("目标  {}", app(name)),
    );
    format!("{origin}    /    {target}")
}

// Explain the current choice only. The stored version cannot prove what
// the clipboard held at capture time or whether the target will accept it.
pub(super) fn history_effect(s: &State, paste: bool, narrow: bool) -> &'static str {
    if narrow {
        return if !paste {
            "确认复制会尝试改写剪贴板，不发键。"
        } else if s.paste_review_required() {
            "复制会尝试改写剪贴板。粘贴须先预览规则结果。"
        } else {
            "复制和粘贴都可能改写剪贴板，仅粘贴会尝试发键。"
        };
    }
    if !paste {
        "确认复制会尝试改写系统剪贴板，不会向其他窗口发送按键。"
    } else if s.paste_review_required() {
        "复制会尝试改写系统剪贴板。粘贴需先预览规则结果，再确认发送。"
    } else {
        "复制和粘贴都可能改写系统剪贴板，只有粘贴会尝试向原窗口发出请求。"
    }
}

fn guidance(ui: &mut Ui<'_>, action: Action, text: &str, short: bool) {
    // Bounded syntax inspection only. No cleaned value or plan is produced
    // until the user explicitly selects an action.
    let (title, explanation, warn) = match action {
        Action::CleanLink => match links::inspect(text) {
            Ok(params) if !params.is_empty() => (
                format!("发现 {} 个常见跟踪参数", params.len()),
                "仅提示。你可以保留原链接，或选择动作后比较要删除的内容。",
                false,
            ),
            Ok(_) => (
                "未发现常见跟踪参数".to_owned(),
                "链接未改动。你仍可在动作页核对处理结果。",
                false,
            ),
            Err(reason) => ("已保留原链接".to_owned(), reason.message(), true),
        },
        Action::PrettyJson => (
            "可以排版 JSON".to_owned(),
            "选择动作后再检查格式。预览不会改动原文。",
            false,
        ),
        _ => return,
    };
    ui.column()
        .w_fill()
        .h(if short { 68 } else { 78 })
        .px(19)
        .py(if short { 8 } else { 10 })
        .gap(6)
        .bg(if warn { WARM } else { SOFT })
        .rounded(10)
        .children(|ui| {
            ui.text(title)
                .font_bold()
                .text_size(16)
                .text_color(if warn { WARN } else { TEAL });
            ui.text(explanation).text_size(15).w_fill();
        });
}

fn footer_theme(ui: &Ui<'_>) -> Theme {
    let mut theme = ui.theme();
    theme.control_height = 40.;
    theme.font_size = 15.;
    theme.border_strong = OUTLINE;
    theme
}

impl Panel {
    pub(in crate::ui) fn read_original(
        &mut self,
        ui: &mut Ui<'_>,
        s: &mut State,
        w: f32,
        ime: bool,
    ) {
        let Some(row) = s.selected_row().cloned() else {
            s.cards();
            return;
        };
        let Some(data) = row.inline() else {
            s.cards();
            return;
        };
        let plain = data.text.as_str();
        let (kind, _, _, _) = classify(plain);
        let step = kind.suggestion();
        let title = if s.rich_output() {
            "富文本副本"
        } else if s.is_draft() {
            "临时副本"
        } else if s.demo {
            "示例预览"
        } else if !row.applied.is_empty() {
            "历史副本预览"
        } else if step == Some(Action::CleanLink) {
            "链接预览"
        } else if step == Some(Action::PrettyJson) || matches!(kind, Kind::Command) {
            "代码预览"
        } else if matches!(kind, Kind::Color(_)) {
            "颜色预览"
        } else {
            "纯文本预览"
        };
        let app = if s.demo {
            None
        } else {
            self.app_icons.source(ui, &row.origin)
        };
        let paste = s.target_available();
        heading(ui, title, &context(s, &row, paste), app.as_ref());
        let format = row.has_html() && !s.demo && !s.is_draft() && !row.protected;
        let short = ui.window_size().1 < 515. || format || !row.applied.is_empty();
        let narrow = w < 950.;
        let history = !row.applied.is_empty();
        ui.column()
            .fill()
            .px(if narrow { 25 } else { 33 })
            .children(|ui| {
                if format {
                    ui.row().h(12);
                    if Self::format_switch(ui, s, &row, w, ime) {
                        return;
                    }
                    if s.rich_output() {
                        ui.column().fill().py(18).gap(14).children(|ui| {
                            self.rich_preview(ui, s, w, ime, &row);
                        });
                        return;
                    }
                }
                let enabled = !s.busy()
                    && s.preview()
                        .is_some_and(|p| p.ready() && s.selected.ready() == Some(p.view));
                let mut show_actions = !ime && !s.busy() && Self::actions_shortcut(ui);
                ui.row()
                    .w_fill()
                    .h(if short { 60 } else { 94 })
                    .items_center()
                    .gap(if narrow { 8 } else { 12 })
                    .children(|ui| {
                        let label = if row.protected {
                            "脱敏内容"
                        } else if s.is_draft() {
                            "临时副本"
                        } else if !row.applied.is_empty() {
                            "历史副本"
                        } else if format {
                            "纯文本备选"
                        } else {
                            "原文"
                        };
                        chip(ui, label, TEAL, PALE);
                        if history && plain.len() <= LIMIT {
                            let lines = physical_lines(plain).count();
                            ui.text(format!("{lines} 行"))
                                .text_size(15)
                                .text_color(MUTED);
                        } else if !format {
                            ui.text(if row.protected {
                                "仅纯文本"
                            } else if matches!(kind, Kind::Markdown) {
                                "Markdown 源文本"
                            } else {
                                "纯文本"
                            })
                            .text_size(15)
                            .font_medium()
                            .text_color(MUTED);
                        }
                        ui.spacer();
                        if !s.demo {
                            self.compose_tools(ui, s);
                        }
                        if s.screen != Screen::Preview || s.editing_copy() || self.fill.is_some() {
                            return;
                        }
                        if ui
                            .button("动作")
                            .outline()
                            .small()
                            .disabled(s.busy() || ime)
                            .clicked()
                        {
                            show_actions = true;
                        }
                        if !narrow {
                            ui.row().w(8);
                        }
                        if !history {
                            ui.text("没有处理步骤")
                                .text_size(14)
                                .font_medium()
                                .text_color(MUTED);
                        }
                    });
                if s.screen != Screen::Preview
                    || s.editing_copy()
                    || self.fill.is_some()
                    || !s.visible
                {
                    return;
                }
                if show_actions {
                    self.open_actions(ui, s, None);
                    return;
                }
                let stamp = s.selected.ready().map(|v| (v.session, v.revision, v.entry));
                let inspect = ui.key(("original", stamp), |ui| {
                    if !history {
                        original_excerpt(ui, s, &row, step, kind, short);
                        return None;
                    }
                    let mut inspect = None;
                    ui.row()
                        .fill()
                        .gap(if narrow { 18 } else { 26 })
                        .children(|ui| {
                            ui.column().fill().children(|ui| {
                                original_excerpt(ui, s, &row, step, kind, short);
                                ui.row().h(36).w_fill().items_center().children(|ui| {
                                    ui.text(history_effect(s, paste, false))
                                        .w_fill()
                                        .text_size(if narrow { 13 } else { 14 })
                                        .text_color(MUTED);
                                });
                            });
                            ui.column().w(1).h_fill().bg(OUTLINE);
                            ui.column().w((w * 0.36).min(435.)).h_fill().children(|ui| {
                                inspect = history_notes(ui, s, &row, ime);
                            });
                        });
                    inspect
                });
                if let Some(pin) = inspect {
                    self.open_published_rule(ui, s, pin);
                    return;
                }
                if !history && let Some(action) = step {
                    ui.row().h(if short { 16 } else { 38 });
                    guidance(ui, action, plain, short);
                }
                ui.row().h(if short { 16 } else { 40 });
                line(ui);
                ui.with_theme(footer_theme(ui), |ui| {
                    ui.row()
                        .w_fill()
                        .h(if short { 72 } else { 100 })
                        .gap(if narrow { 10 } else { 15 })
                        .items_center()
                        .children(|ui| {
                            if ui
                                .button("收起预览   Space")
                                .aria_label("返回")
                                .outline()
                                .w(if narrow { 144 } else { 170 })
                                .clicked()
                            {
                                self.escape(ui, s);
                                return;
                            }
                            ui.spacer();
                            if let Some(action) = step {
                                let mut theme = ui.theme();
                                theme.secondary = Color::hex(0xdbf1e9);
                                theme.secondary_foreground = TEAL;
                                let choose = ui.with_theme(theme, |ui| {
                                    ui.key(("suggest", stamp, action), |ui| {
                                        ui.button(action.title())
                                            .w(if narrow { 154 } else { 203 })
                                            .disabled(!enabled || ime)
                                            .clicked()
                                    })
                                });
                                if choose {
                                    self.open_actions(ui, s, Some(action));
                                    return;
                                }
                            }
                            self.actions(ui, s, enabled, w);
                        });
                });
                if !self.in_actions(s) {
                    self.preview_keys(ui, s, ime, enabled);
                }
            });
    }

    // Both U26 layouts must distinguish a spent confirmation from an
    // expired one. Until the receipt arrives the write may already be done.
    pub(super) fn waiting_for_replacement(ui: &mut Ui<'_>, s: &State) -> bool {
        if s.screen != Screen::ConfirmReplace || !s.busy() {
            return false;
        }
        heading(ui, "仅复制", "不发送粘贴指令", None);
        ui.column().fill().center().children(|ui| {
            ui.text(s.message.unwrap_or("正在核对剪贴板…"))
                .text_size(17)
                .font_medium();
        });
        true
    }

    pub(in crate::ui) fn read_conflict(
        &mut self,
        ui: &mut Ui<'_>,
        s: &mut State,
        w: f32,
        ime: bool,
    ) {
        s.poll_replace_confirmation();
        if Self::waiting_for_replacement(ui, s) {
            return;
        }
        let armed = s.screen == Screen::ConfirmReplace;
        let can = s.can_replace() && s.output_text().is_some();
        if can {
            ui.request_repaint_after(Duration::from_secs(1));
        }
        let title = if armed && !can {
            "确认已失效"
        } else if armed {
            "要替换当前剪贴板吗？"
        } else {
            "未发送"
        };
        let target = if !armed && s.target_available() {
            s.target_name()
                .map(|name| format!("当前目标  {}", application_label(name)))
        } else {
            None
        };
        heading(ui, title, target.as_deref().unwrap_or("仅复制"), None);
        let short = ui.window_size().1 < 506.;
        let stamp = s.selected.ready().map(|k| (k.session, k.revision, k.entry));
        ui.key(("read-conflict", stamp, armed, can), |ui| {
            ui.column()
                .fill()
                .px(if w < 950. { 28 } else { 36 })
                .children(|ui| {
                    if armed {
                        ui.row()
                            .w_fill()
                            .h(if short { 65 } else { 94 })
                            .items_center()
                            .children(|ui| {
                                ui.text(if can {
                                    "当前内容将被替换。不会向任何窗口发送粘贴指令。"
                                } else {
                                    "当前内容已保留。请返回历史重新选择。"
                                })
                                .text_size(20)
                                .font_bold();
                            });
                    } else {
                        ui.row().h(if short { 16 } else { 26 });
                        ui.row()
                            .w_fill()
                            .h(if short { 88 } else { 106 })
                            .px(18)
                            .gap(18)
                            .rounded(12)
                            .items_center()
                            .bg(WARM)
                            .children(|ui| {
                                ui.row()
                                    .size(36, 36)
                                    .rounded(18)
                                    .bg(WARN)
                                    .center()
                                    .children(|ui| {
                                        ui.text("!").text_size(22).font_bold().text_color(WHITE);
                                    });
                                ui.column().w_fill().gap(12).children(|ui| {
                                    ui.text("剪贴板已更新，未覆盖新内容")
                                        .font_bold()
                                        .text_size(21)
                                        .text_color(Color::hex(0x81321c));
                                    ui.text(
                                        "检测到剪贴板内容变化。本次没有写入，也没有发送粘贴指令。",
                                    )
                                    .text_size(16)
                                    .text_color(Color::hex(0x783f2b));
                                });
                            });
                        ui.row().h(if short { 12 } else { 24 });
                    }
                    old_result(ui, s, armed, short);
                    if armed {
                        ui.row().h(if short { 18 } else { 32 });
                        ui.column()
                            .w_fill()
                            .h(if short { 68 } else { 80 })
                            .px(18)
                            .py(if short { 8 } else { 10 })
                            .gap(7)
                            .rounded(10)
                            .bg(WARM)
                            .children(|ui| {
                                ui.text("新内容保持隐藏")
                                    .text_size(16)
                                    .font_bold()
                                    .text_color(WARN);
                                ui.text(if can {
                                    "再次检测到变化时，这次确认失效。请返回重新选择。"
                                } else {
                                    "确认已失效。此次操作没有写入剪贴板。"
                                })
                                .text_size(15);
                            });
                        ui.row().h(if short { 19 } else { 32 });
                        line(ui);
                    } else {
                        ui.row()
                            .w_fill()
                            .h(if short { 55 } else { 74 })
                            .items_center()
                            .children(|ui| {
                                ui.text(if can {
                                    "如果仍需使用旧结果，请先确认覆盖当前剪贴板。"
                                } else {
                                    "请保留新内容，或返回历史刷新后重新选择。"
                                })
                                .text_size(15)
                                .text_color(MUTED);
                            });
                    }
                    self.conflict_controls(ui, s, ime, armed, can, short);
                });
        });
    }

    pub(super) fn conflict_controls(
        &mut self,
        ui: &mut Ui<'_>,
        s: &mut State,
        ime: bool,
        armed: bool,
        can: bool,
        short: bool,
    ) {
        let (w, h) = ui.window_size();
        let compact = w < 850. || h < 440. || s.picture_selected();
        ui.with_theme(footer_theme(ui), |ui| {
            ui.row()
                .w_fill()
                .h(if compact {
                    40
                } else if short {
                    76
                } else {
                    96
                })
                .gap(if compact { 5 } else { 14 })
                .items_center()
                .children(|ui| {
                    // Show the default even after a pointer opened the
                    // confirmation. Tab must move both focus and ring.
                    let keep = ui
                        .row()
                        .p(if armed { 3 } else { 0 })
                        .rounded(11)
                        .focus_within(|v| v.ring(2, TEAL))
                        .children(|ui| {
                            let keep = ui
                                .button(if armed {
                                    "返回并保留当前内容"
                                } else {
                                    "保留当前内容"
                                })
                                .outline()
                                .disabled(s.busy());
                            let keep = (if compact {
                                keep.small()
                            } else {
                                keep.w(if armed { 212 } else { 152 })
                            })
                            .response();
                            if armed && std::mem::take(&mut self.focus_keep) {
                                ui.focus(&keep);
                            }
                            keep
                        });
                    if keep.clicked() {
                        if armed || !s.can_hide() {
                            s.cards();
                        } else {
                            self.hide(s);
                        }
                        return;
                    }
                    ui.spacer();
                    if armed && can {
                        let mut theme = ui.theme();
                        theme.secondary = WARM;
                        theme.secondary_foreground = WARN;
                        ui.with_theme(theme, |ui| {
                            let replace = ui
                                .button("覆盖并仅复制")
                                .aria_description("用旧结果的纯文本替换当前剪贴板，不发送粘贴按键")
                                .disabled(ime || s.busy());
                            if (if compact {
                                replace.small()
                            } else {
                                replace.w(210)
                            })
                            .clicked()
                                && s.check_replace_confirmation()
                            {
                                Self::submit(s, Intent::Replace);
                            }
                        });
                    } else {
                        if can {
                            let review = ui
                                .button("仅复制旧结果…")
                                .outline()
                                .aria_description("下一步确认是否覆盖当前剪贴板，此处不会写入")
                                .disabled(ime || s.busy());
                            if (if compact {
                                review.small()
                            } else {
                                review.w(192)
                            })
                            .clicked()
                            {
                                s.arm_replace();
                                return;
                            }
                        }
                        let refresh = ui.button("返回历史并刷新").primary().disabled(s.busy());
                        if (if compact {
                            refresh.small()
                        } else {
                            refresh.w(204)
                        })
                        .clicked()
                        {
                            s.refresh();
                        }
                    }
                });
        });
    }
}

fn original_excerpt(
    ui: &mut Ui<'_>,
    s: &State,
    row: &Entry,
    step: Option<Action>,
    kind: Kind,
    short: bool,
) {
    let Some(data) = row.inline() else {
        return;
    };
    let plain = data.text.as_str();
    let shown = prefix(plain, LIMIT);
    let default = if s.demo {
        Some("示例内容 · 不写入系统")
    } else if s.transient_output() {
        Some("仅本次使用 · 不会另存到历史")
    } else if s.is_draft() {
        Some("临时副本 · 返回时丢弃")
    } else if row.protected {
        Some("已应用保护 · 仅纯文本")
    } else {
        None
    };
    let status = s.message.or_else(|| s.library_note()).or(default);
    ui.row()
        .w_fill()
        .h(if short { 32 } else { 38 })
        .items_center()
        .gap(12)
        .children(|ui| {
            let heading = match step {
                _ if !row.applied.is_empty() => "本次将使用已保存的副本",
                Some(Action::CleanLink) => "这次将使用的链接",
                Some(Action::PrettyJson) => "这次将使用的代码",
                _ => "这次将使用的文字",
            };
            ui.text(heading)
                .text_size(15)
                .font_medium()
                .text_color(MUTED);
            if shown.len() < plain.len() {
                ui.text(format!(
                    "仅预览前 16 KiB · 操作使用全文（{} 字节）",
                    plain.len()
                ))
                .text_size(13)
                .text_color(WARN);
            }
            if let Some(note) = status {
                ui.text(note)
                    .w_fill()
                    .truncate()
                    .tooltip(note)
                    .text_size(13)
                    .text_color(TEAL);
            }
        });
    ui.scroll()
        .fill()
        .bg(if row.applied.is_empty() {
            WASH
        } else {
            Color::hex(0xe8f5ef)
        })
        .border(1, OUTLINE)
        .rounded(11)
        .px(18)
        .py(if !row.applied.is_empty() {
            18
        } else if short {
            10
        } else {
            16
        })
        .gap(8)
        .children(|ui| {
            if let Kind::Color(color) = kind {
                ui.row().w_fill().h(35).rounded(6).bg(color);
            }
            // Keep a bounded number of line rows. Large excerpts still use
            // one text node and the same byte limit as the ordinary preview.
            if !row.applied.is_empty()
                && shown.len() <= 4096
                && (2..=32).contains(&physical_lines(shown).take(33).count())
            {
                for (index, (text, _)) in physical_lines(shown).enumerate() {
                    ui.row().w_fill().gap(10).children(|ui| {
                        ui.text(format!("{}", index + 1))
                            .w(26)
                            .mono()
                            .text_size(14)
                            .line_height(25)
                            .text_color(MUTED);
                        ui.text(text).text_size(16).line_height(25).w_fill();
                    });
                }
                return;
            }
            let body = ui.text(shown).text_size(16).line_height(25).w_fill();
            if step.is_some() || matches!(kind, Kind::Command) {
                body.mono();
            }
        });
}

// The history row retains only the approved result and the exact rule
// revisions. It cannot attest to a past system write or any discarded bytes.
pub(super) fn history_button(
    ui: &mut Ui<'_>,
    s: &State,
    pin: Pin,
    ime: bool,
    compact: bool,
) -> bool {
    let Some(spec) = s.rules().pinned(pin) else {
        return false;
    };
    let stamp = s.selected.ready().map(|v| (v.session, v.revision, v.entry));
    let label = if spec.hook == cliploom::rules::Hook::Save {
        "查看保存规则"
    } else {
        "查看复制规则"
    };
    let disabled = ime
        || !ui.window_focused()
        || stamp.is_none()
        || s.busy()
        || s.updating_rules()
        || s.library_blocked();
    ui.key(("inspect-history", stamp, pin), |ui| {
        let button = ui
            .button(label)
            .aria_description(format!("{} v{}", spec.name, pin.revision))
            .outline()
            .disabled(disabled);
        (if compact { button.small() } else { button }).clicked()
    })
}

fn history_notes(ui: &mut Ui<'_>, s: &State, row: &Entry, ime: bool) -> Option<Pin> {
    let mut inspect = None;
    ui.scroll().fill().gap(11).py(4).children(|ui| {
        ui.text(match history_stage(s, row) {
            HistoryStage::Plain => "保存时已移除 HTML",
            HistoryStage::Copy => "复制时已整理",
            HistoryStage::Missing => "历史副本",
        })
        .font_bold()
        .text_size(18);
        ui.text("只保留整理结果，无法恢复处理前的内容。")
            .w_fill()
            .text_size(14)
            .line_height(21)
            .text_color(MUTED);
        ui.text("预览不会改写系统剪贴板。")
            .w_fill()
            .text_size(14)
            .text_color(TEAL);
        line(ui);
        for &pin in &row.applied {
            let Some(spec) = s.rules().pinned(pin) else {
                ui.text(deleted_rule(pin))
                    .w_fill()
                    .text_size(14)
                    .text_color(MUTED);
                continue;
            };
            ui.text(format!("{} v{}", spec.name, pin.revision))
                .w_fill()
                .font_semibold()
                .text_size(15);
            // Describe the recorded version's configuration only. Never run
            // its conditions, reprocess a body or infer a deletion count.
            let actions = spec
                .steps
                .iter()
                .filter(|step| step.enabled && step.route != Route::System)
                .map(|step| match step.op {
                    Op::Transform(action) => action.title().to_owned(),
                    Op::Template(pin) => format!("模板 v{}", pin.revision),
                    Op::Workflow(pin) => {
                        let name = s
                            .rules()
                            .pinned(pin)
                            .map_or("引用流程", |flow| flow.name.as_str());
                        format!("{name} v{}", pin.revision)
                    }
                })
                .collect::<Vec<_>>();
            let save = spec.hook == cliploom::rules::Hook::Save;
            if save {
                ui.text("该版本仅保留历史纯文本，原格式无法从这条记录恢复。")
                    .w_fill()
                    .text_size(14)
                    .line_height(21)
                    .text_color(MUTED);
            } else if !actions.is_empty() {
                ui.text(format!("该版本的历史配置　{}", actions.join(" → ")))
                    .w_fill()
                    .text_size(14)
                    .line_height(21)
                    .text_color(MUTED);
            }
            if history_button(ui, s, pin, ime, false) {
                inspect = Some(pin);
            }
        }
    });
    inspect
}

fn old_result(ui: &mut Ui<'_>, s: &State, armed: bool, short: bool) {
    // Never inspect the new board or resubmit a source in place of the exact
    // preview. The replacement path must bind to this result's view ticket.
    let output = s.output_text();
    ui.row()
        .w_fill()
        .h(if short { 32 } else { 44 })
        .items_center()
        .gap(12)
        .children(|ui| {
            ui.text(if armed {
                "准备复制的旧结果"
            } else if s.rich_output() {
                "上一次的纯文本备选"
            } else {
                "上一次的处理结果"
            })
            .font_medium()
            .text_size(15)
            .text_color(MUTED);
            if output.is_some_and(|v| v.len() > CONFLICT_LIMIT) {
                ui.text(if s.can_replace() {
                    "仅显示前 100 字节 · 复制使用完整结果"
                } else {
                    "仅显示前 100 字节"
                })
                .text_size(13)
                .text_color(WARN);
            }
        });
    ui.scroll()
        .fill()
        .px(18)
        .py(14)
        .rounded(10)
        .bg(WASH)
        .children(|ui| {
            if let Some(text) = output {
                ui.text(prefix(text, CONFLICT_LIMIT))
                    .mono()
                    .text_size(16)
                    .line_height(24)
                    .w_fill();
            } else if let Some(row) = s.selected_row().filter(|r| r.picture_meta().is_some()) {
                ui.text(entry_summary(row)).w_fill().truncate();
            } else {
                hint(ui, "旧结果已不可用");
            }
        });
}
