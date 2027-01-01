//! The rail shows the eligible actions for the available value. An automatic
//! prefix is read-only. Undo and draft creation apply to manual steps alone.
use super::*;
use cliploom::rules::Op;
use cpui::CursorIcon;

fn action_row(
    ui: &mut Ui<'_>,
    label: &str,
    selected: bool,
    enabled: bool,
    note: Option<&str>,
    blocked: Option<&str>,
) -> bool {
    let shade = if selected { PALE } else { WHITE };
    let h = if ui.window_size().1 >= 525. {
        42
    } else if ui.window_size().1 < SHORT_DESKTOP {
        32
    } else {
        34
    };
    let (click, row) = ui
        .row()
        .h(h)
        .w_fill()
        .rounded(9)
        .items_center()
        .pl(5)
        // Keep a selected row's checkmark clear of the overlay scrollbar.
        .pr(if selected { 14 } else { 5 })
        .bg(shade)
        .hover(|v| v.bg(if selected || !enabled { shade } else { WASH }))
        .children_with_response(|ui| {
            let mut skin = ui.theme();
            skin.font_size_sm = if h >= 40 { 16. } else { 14. };
            skin.control_height_sm = (h - 2).max(32) as f32;
            if selected {
                skin.foreground = TEAL;
            }
            if selected && !enabled {
                ui.text(label)
                    .text_size(skin.font_size_sm)
                    .font_bold()
                    .text_color(TEAL);
                ui.spacer();
                glyph(ui, I::Check, 18., TEAL);
                return false;
            }
            let mut clicked = false;
            ui.with_theme(skin, |ui| {
                let button = ui.button(label).small().ghost().disabled(!enabled);
                clicked = if let Some(reason) = blocked.or(note) {
                    button.aria_description(reason).tooltip(reason)
                } else {
                    button
                }
                .clicked();
            });
            if selected {
                ui.spacer();
                glyph(ui, I::Check, 18., TEAL);
            }
            clicked
        });
    if let Some(note) = note {
        ui.row().w_fill().px(10).children(|ui| {
            ui.text(note).w_fill().text_size(12).text_color(MUTED);
        });
    }
    if row.hovered() && enabled {
        ui.set_cursor(CursorIcon::Pointer);
    }
    enabled && (click || row.clicked())
}

fn rule_prefix(ui: &mut Ui<'_>, s: &State, p: &Preview, edit: &mut Option<Edit>) {
    if !p.automatic {
        return;
    }
    let roomy = ui.window_size().1 >= 580. && p.matched.len() == 1;
    ui.row().w_fill().items_center().gap(5).children(|ui| {
        ui.text("规则带入")
            .font_bold()
            .text_size(if roomy { 17 } else { 16 });
        ui.spacer();
        if let [pin] = p.matched_pins.as_slice() {
            chip(ui, &format!("已启用 v{}", pin.revision), TEAL, PALE);
        }
        inspect_matches(ui, s, p, edit);
    });
    if p.matched.is_empty() {
        hint(
            ui,
            if p.bypass {
                "本次已跳过"
            } else if p.pending {
                "正在核对…"
            } else {
                "本次没有命中规则"
            },
        );
        return;
    }
    for (i, name) in p.matched.iter().enumerate() {
        let pin = p.matched_pins.get(i).copied();
        let executed = p
            .paste_actions()
            .iter()
            .enumerate()
            .filter(|(_, step)| Some(step.rule) == pin)
            .map(|(index, step)| format!("{:02}    {}", index + 1, step.action.title()))
            .collect::<Vec<_>>();
        let title = if !executed.is_empty() {
            executed.join("\n")
        } else if p.ready() && !p.frozen {
            "本次未执行转换".into()
        } else {
            pin.and_then(|pin| s.rules().pinned(pin))
                .map(|spec| {
                    spec.steps
                        .iter()
                        .filter(|step| step.enabled)
                        .map(|step| match step.op {
                            Op::Transform(action) => action.title(),
                            Op::Template(_) => "套用模板",
                            Op::Workflow(_) => "调用流程",
                        })
                        .collect::<Vec<_>>()
                        .join(" → ")
                })
                .unwrap_or_else(|| "自动处理".into())
        };
        ui.column()
            .w_fill()
            .p(if roomy { 18 } else { 12 })
            .gap(if roomy { 13 } else { 7 })
            .bg(Color::hex(0xedf7f3))
            .rounded(10)
            .children(|ui| {
                ui.row().w_fill().items_center().gap(6).children(|ui| {
                    ui.text(&title)
                        .text_size(if roomy { 16 } else { 15 })
                        .font_bold()
                        .text_color(TEAL)
                        .w_fill()
                        .line_height(21);
                    if let Some(pin) = pin
                        && p.matched_pins.len() > 1
                    {
                        chip(ui, &format!("已启用 v{}", pin.revision), TEAL, PALE);
                    }
                });
                ui.text(format!("来自「{name}」"))
                    .text_size(if roomy { 15 } else { 13 })
                    .text_color(MUTED)
                    .w_fill()
                    .line_height(18);
            });
    }
    ui.text("自动步骤只可在规则管理中修改。")
        .text_size(13)
        .text_color(MUTED)
        .w_fill();
    if roomy && p.steps.is_empty() {
        ui.row().h(22);
    } else {
        line(ui);
    }
}

fn contains(query: &str, label: &str) -> bool {
    query.is_empty() || label.to_ascii_lowercase().contains(query)
}

pub(super) fn draw(ui: &mut Ui<'_>, s: &State, query: &str, tall: bool, edit: &mut Option<Edit>) {
    let Some(p) = s.preview() else { return };
    let q = query.trim().to_ascii_lowercase();
    let selected = p.steps.last().copied();
    let kind = p
        .result
        .as_ref()
        .and_then(|data| Panel::suggestion(&data.text));
    let actionable = !s.busy() && s.selected.ready() == Some(p.view) && !p.frozen;
    let blocked = preview_block(s, p, actionable);
    let append = append_block(p, blocked);
    let allowed = blocked.is_none();
    let add = append.is_none();
    let fields = p.missing.is_some();
    let long = p
        .result
        .as_ref()
        .is_some_and(|v| v.text.len() > cliploom::session::EDIT_LIMIT);
    let stamp = (p.request, p.view.revision, p.pending);
    let stacked =
        p.automatic && !p.steps.is_empty() && !p.paste_actions().is_empty() && q.is_empty();
    let controls = |ui: &mut Ui<'_>, edit: &mut Option<Edit>| {
        if !stacked {
            ui.text(if !q.is_empty() {
                "搜索结果"
            } else if p.automatic && !p.steps.is_empty() {
                "继续添加"
            } else if p.automatic {
                "手动追加"
            } else {
                match kind {
                    Some(Action::CleanLink) => "链接动作",
                    Some(Action::PrettyJson) => "JSON 动作",
                    _ => "文本动作",
                }
            })
            .text_size(if p.automatic { 16 } else { 13 })
            .font_semibold()
            .text_color(if p.automatic { INK } else { MUTED });
        }
        let quick =
            offer_link_template(s, p) && (contains(&q, LINK_TEMPLATE) || contains(&q, "套用模板"));
        if quick {
            if link_template_button(ui, p, append, tall) {
                *edit = Some(Edit::Template);
            }
            if q.is_empty() {
                ui.text("没有手动步骤，暂时不能创建新规则。")
                    .text_size(13)
                    .text_color(MUTED)
                    .w_fill();
            }
        }
        let mut found = quick;
        let mut item = |title: &str, active: bool, enabled: bool, event: Edit| {
            let alias = matches!(event, Edit::Compose) && contains(&q, "临时编辑");
            if !contains(&q, title) && !alias {
                return;
            }
            found = true;
            let note = match event {
                Edit::Compose if long => Some("超过 64 KiB，暂不支持编辑副本"),
                Edit::Add(Action::Markdown) => Some(MARKDOWN_NOTE),
                Edit::Template if s.updating_templates() => Some("正在更新模板，请稍后再试"),
                Edit::SaveCopy if !enabled && blocked.is_none() => {
                    Some(if s.recording != Recording::On {
                        "请先继续记录，再另存到历史"
                    } else if s.is_saving() || !s.primed() {
                        "本机历史尚未就绪，请稍后再试"
                    } else {
                        "当前结果已另存"
                    })
                }
                _ => None,
            };
            let reason = if enabled {
                None
            } else if matches!(event, Edit::SaveCopy | Edit::Compose) {
                note.or(blocked)
            } else {
                append.or(note)
            };
            if ui.key((title, stamp), |ui| {
                action_row(ui, title, active, enabled, note, reason)
            }) {
                *edit = Some(event);
            }
        };
        use Action::*;
        let json = kind == Some(PrettyJson) && selected != Some(Template);
        let link = kind == Some(CleanLink);
        if link && !p.automatic {
            item(
                CleanLink.title(),
                selected == Some(CleanLink),
                add && selected != Some(CleanLink),
                Edit::Add(CleanLink),
            );
        }
        if json {
            for op in [CompactJson, PrettyJson] {
                item(op.title(), selected == Some(op), add, Edit::Add(op));
            }
        }
        if !s.demo {
            let template = if fields {
                "填写必填项"
            } else {
                "套用模板"
            };
            if !quick {
                item(
                    template,
                    selected == Some(Template) && !p.automatic,
                    actionable
                        && (add || fields && !s.mask_reset_required())
                        && !s.updating_templates(),
                    Edit::Template,
                );
            }
            item("编辑副本", false, allowed && !long, Edit::Compose);
            if s.is_saved()
                && !s.transient_output()
                && (s.is_draft() || !p.steps.is_empty() && !p.bypass)
            {
                item("另存到历史", false, s.can_save_copy(), Edit::SaveCopy);
            }
        }
        if link && p.automatic && !q.is_empty() {
            item(
                CleanLink.title(),
                selected == Some(CleanLink),
                add && selected != Some(CleanLink),
                Edit::Add(CleanLink),
            );
        }
        if p.steps.is_empty() && p.result.as_ref().is_some_and(|data| data.html.is_some()) {
            item(Markdown.title(), false, add, Edit::Add(Markdown));
        }
        let mut extra = |ui: &mut Ui<'_>| {
            for op in [
                Trim,
                TrimLines,
                RemoveEmpty,
                Deduplicate,
                JoinLines,
                Upper,
                Lower,
                PrettyJson,
                CompactJson,
            ] {
                if json && matches!(op, PrettyJson | CompactJson) || !contains(&q, op.title()) {
                    continue;
                }
                found = true;
                if ui.key((op, stamp), |ui| {
                    action_row(ui, op.title(), selected == Some(op), add, None, append)
                }) {
                    *edit = Some(Edit::Add(op));
                }
            }
        };
        if q.is_empty() && (link || json || p.automatic) {
            ui.collapsible("更多文字动作").children(extra);
        } else {
            extra(ui);
        }
        if !found {
            ui.text("没有匹配的动作").w_fill().text_color(MUTED);
        }
    };
    ui.key(("choices", &q, p.steps.len()), |ui| {
        ui.scroll()
            .fill()
            .gap(if tall && p.automatic && p.steps.is_empty() {
                11
            } else if tall && !p.automatic && kind.is_none() && !p.steps.is_empty() {
                // The ungrouped text menu scrolls above the fixed step
                // controls. Give the last visible row breathing room too.
                9
            } else if tall {
                5
            } else {
                3
            })
            .children(|ui| {
                // The comparison pane already shows pending and bypass
                // status beside the recovery action.
                if let Some(reason) = append
                    && (!p.bypass || p.frozen)
                    && !p.pending
                {
                    action_hint(ui, reason);
                }
                if q.is_empty() {
                    rule_prefix(ui, s, p, edit);
                }
                if stacked {
                    ui.collapsible("继续添加动作")
                        .children(|ui| controls(ui, edit));
                } else {
                    controls(ui, edit);
                }
            });
    });
    if !p.steps.is_empty() {
        line(ui);
        let manual_number = p
            .last_manual_step()
            .filter(|_| !p.paste_actions().is_empty());
        let manual = if p.steps.len() >= MAX_STEPS {
            "已达上限"
        } else {
            "手动追加"
        };
        ui.row().w_fill().h(32).items_center().children(|ui| {
            ui.text(if p.bypass {
                "已选手动步骤".into()
            } else if !p.automatic
                && matches!(selected, Some(Action::PrettyJson | Action::CompactJson))
            {
                format!("本次处理   {} 步", p.steps.len())
            } else {
                format!("{manual}   {} 步", p.steps.len())
            })
            .text_color(MUTED)
            .text_size(13)
            .font_medium();
            ui.spacer();
            order::entry(ui, s, p, false, edit);
            if ui.key(("reset", stamp), |ui| {
                ui.button("清空步骤")
                    .small()
                    .icon(I::RotateCcw)
                    .aria_label("清空步骤")
                    .tooltip("清空手动步骤")
                    .ghost()
                    .icon_only()
                    .disabled(!actionable)
                    .clicked()
            }) {
                *edit = Some(Edit::Reset);
            }
        });
        let step = ui
            .row()
            .w_fill()
            .h(if manual_number.is_some() && tall {
                52
            } else {
                32
            })
            .items_center()
            .gap(4);
        let step = if manual_number.is_some() && tall {
            step.bg(WASH).rounded(10).border(1, STROKE).px(12)
        } else {
            step
        };
        step.children(|ui| {
            if let Some(n) = manual_number {
                ui.text(format!("{n:02}  "))
                    .font_semibold()
                    .text_color(TEAL);
            }
            let text = p
                .steps
                .iter()
                .map(|a| a.title())
                .collect::<Vec<_>>()
                .join(" → ");
            let template = (selected == Some(Action::Template))
                .then(|| {
                    let spec = s.manual_rule().ok()?;
                    let Op::Template(pin) = spec.steps.last()?.op else {
                        return None;
                    };
                    cliploom::rules::plan::definition(pin, s.templates())
                })
                .flatten();
            ui.text(
                template
                    .as_ref()
                    .map_or_else(|| selected.unwrap().title(), |d| d.name.as_str()),
            )
            .font_medium()
            .w_fill()
            .truncate()
            .tooltip(text);
            if ui.key(("undo", stamp), |ui| {
                ui.button(if p.empty_cleanup() {
                    "撤销一步"
                } else {
                    "移除"
                })
                .aria_label("撤销一步")
                .tooltip("仅移除最后一个手动步骤")
                .link()
                .small()
                .disabled(!actionable)
                .clicked()
            }) {
                *edit = Some(Edit::Undo);
            }
        });
        if let Some(n) = manual_number
            && tall
        {
            let note = if p.steps.len() == 1 {
                format!("只保存第 {n} 步配置，不保存本次填写值。")
            } else {
                format!(
                    "只保存手动追加的 {} 步配置，不保存本次填写值。",
                    p.steps.len()
                )
            };
            ui.text(note).w_fill().text_size(13).text_color(MUTED);
        }
        if !s.demo && !p.frozen && !p.bypass {
            let mut skin = ui.theme();
            skin.accent = PALE;
            skin.accent_foreground = TEAL;
            skin.accent_hover = Color::hex(0xc9eae0);
            skin.accent_active = Color::hex(0xb9e4d7);
            ui.with_theme(skin, |ui| {
                if ui.key(("rule", stamp), |ui| {
                    ui.button("用手动步骤建规则")
                        .aria_label("存为规则")
                        .aria_description(blocked.unwrap_or("仅带入动作配置，不保存样本和填写值"))
                        .w_fill()
                        .primary()
                        .tooltip(blocked.unwrap_or("仅带入动作配置，不保存样本和填写值"))
                        .disabled(!allowed)
                        .clicked()
                }) {
                    *edit = Some(Edit::Rule);
                }
            });
        }
    }
    if ui
        .button("返回卡片")
        .aria_label("返回")
        .tooltip("返回卡片，放弃本次预览")
        .outline()
        .w_fill()
        .clicked()
    {
        *edit = Some(Edit::Back);
    }
}

pub(super) fn draw_filtered(
    ui: &mut Ui<'_>,
    p: &Preview,
    query: &str,
    blocked: Option<&str>,
    edit: &mut Option<Edit>,
) {
    use Action::*;
    let q = query.trim().to_ascii_lowercase();
    let add = blocked.is_none();
    let mut found = false;
    for step in [
        CleanLink,
        CompactJson,
        PrettyJson,
        Markdown,
        Trim,
        TrimLines,
        RemoveEmpty,
        Deduplicate,
        Upper,
        Lower,
        JoinLines,
    ] {
        if !contains(&q, step.title())
            || step == CleanLink
                && (p.steps.last() == Some(&CleanLink)
                    || !p
                        .result
                        .as_ref()
                        .is_some_and(|data| Panel::suggestion(&data.text) == Some(CleanLink)))
            || step == Markdown
                && !(p.steps.is_empty()
                    && p.result.as_ref().is_some_and(|data| data.html.is_some()))
        {
            continue;
        }
        found = true;
        let button = ui
            .button(step.title())
            .w_fill()
            .small()
            .outline()
            .disabled(!add);
        if (if let Some(reason) = blocked {
            button.aria_description(reason)
        } else if step == Markdown {
            button.aria_description(MARKDOWN_NOTE)
        } else {
            button
        })
        .clicked()
        {
            *edit = Some(Edit::Add(step));
        }
    }
    if !found {
        hint(ui, "没有匹配的动作");
    }
}
