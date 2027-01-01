//! The comparison only renders authorized preview bytes. Link annotations
//! refer to individual occurrences and must reproduce the reviewed result.
use super::*;

const RESULT: Color = Color::hex(0xeaf7f2);
const CODE: Color = Color::hex(0xeff4f8);
const ACTIVE: Color = Color::hex(0x153c38);
const LIMIT: usize = 16 * 1024;

pub(super) fn draw(
    ui: &mut Ui<'_>,
    s: &State,
    input: &str,
    source: &str,
    editable: bool,
    tall: bool,
    edit: &mut Option<Edit>,
) {
    let Some(p) = s.preview() else { return };
    let last = p.steps.last().copied();
    let json_check = p.checked_json();
    let upstream = auto_caption(p);
    let added_markdown = upstream.is_some() && markdown_title(s, p);
    let short = ui.window_size().1 < SHORT_DESKTOP;
    let json = matches!(last, Some(Action::PrettyJson | Action::CompactJson));
    let skipped = p.bypass.then(|| bypass_label(p));
    let title = if p.frozen {
        "仅复制当前结果"
    } else if p.automatic && !p.bypass {
        "将要粘贴的内容"
    } else if let Some(label) = skipped.as_deref() {
        label
    } else {
        last.map_or("选择动作", Action::title)
    };
    ui.row()
        .h(35)
        .w_fill()
        .items_center()
        .gap(16)
        .children(|ui| {
            ui.text(title)
                .text_size(if tall { 23 } else { 20 })
                .font_bold();
            if json_check.is_none() {
                ui.spacer();
            }
            chip(
                ui,
                if p.automatic {
                    "纯文本输出"
                } else {
                    "本地处理"
                },
                TEAL,
                PALE,
            );
            if json_check.is_some() {
                ui.spacer();
                ui.text("格式检查通过")
                    .text_color(TEAL)
                    .text_size(14)
                    .font_medium();
            }
            if p.has_steps() {
                let action = if p.bypass {
                    "恢复处理"
                } else {
                    "跳过处理"
                };
                if ui.key(("bypass", p.request, p.pending), |ui| {
                    ui.button(if p.bypass {
                        "恢复处理结果"
                    } else {
                        action
                    })
                    .aria_label(action)
                    .tooltip(format!("{action}  Shift+Enter"))
                    .small()
                    .ghost()
                    .disabled(!editable)
                    .clicked()
                }) {
                    *edit = Some(Edit::Bypass(!p.bypass));
                }
            }
        });
    let can_choose = output::choices(ui, s, p, ui.window_size().0 - 420., !editable, edit);
    if !can_choose && !p.automatic && !json && p.has_steps() {
        ui.row()
            .w_fill()
            .h(34)
            .gap(8)
            .items_center()
            .children(|ui| {
                let mut skin = ui.theme();
                skin.accent = ACTIVE;
                skin.font_size_sm = 14.;
                ui.with_theme(skin, |ui| {
                    ui.key(("output", p.request, p.view.revision, p.pending), |ui| {
                        for (text, original) in [(source, true), ("处理结果", false)] {
                            let on = p.bypass == original;
                            let empty = !original && p.empty_cleanup();
                            let b = ui
                                .button(if empty {
                                    "空结果预览".into()
                                } else {
                                    format!("使用{text}")
                                })
                                .aria_description(if empty {
                                    "当前结果为空，不能复制或粘贴"
                                } else if on {
                                    "当前输出，复制或粘贴需另行确认"
                                } else {
                                    "切换本次输出，复制或粘贴需另行确认"
                                })
                                .w(124)
                                .small()
                                .disabled(!editable);
                            if (if on { b.primary() } else { b.ghost() }).clicked() && !on {
                                *edit = Some(Edit::Bypass(original));
                            }
                        }
                    });
                });
                ui.spacer();
                hint(ui, "纯文本输出");
            });
    }
    if p.error.is_some() || p.pending || p.bypass && !s.rich_output() {
        status(ui, p);
    }
    if tall && (json_check.is_some() || upstream.is_some()) {
        ui.row().h(if upstream.is_some() { 16 } else { 6 });
    }
    let comparison = ("comparison", p.steps.len(), p.bypass, s.rich_output());
    ui.key(comparison, |ui| {
        ui.scroll()
            .fill()
            .gap(if tall && upstream.is_some() {
                19
            } else if tall {
                12
            } else if short {
                3
            } else {
                7
            })
            .children(|ui| {
                if s.rich_output() {
                    caption(ui, "纯文本备选");
                    block(ui, input, WASH, tall, None);
                    if let Some(html) = p.result.as_ref().and_then(|v| v.html.as_deref()) {
                        caption(ui, "HTML 源码");
                        block(ui, html, RESULT, tall, None);
                    }
                    return;
                }
                let result = p.result.as_ref().map(|d| d.text.as_str());
                let auto = p.automatic && !p.matched.is_empty() && !p.bypass;
                let mut exact_removals = false;
                if let Some(automatic) = &p.automatic_result {
                    if let Some(title) = &upstream {
                        step_label(ui, title, "规则处理结果");
                    } else {
                        caption(ui, "规则处理结果");
                    }
                    block(ui, &automatic.text, WASH, tall, None);
                } else if !auto || p.bypass {
                    let original_link = p.steps.as_slice() == [Action::CleanLink] && !p.automatic;
                    if p.empty_cleanup() && input.len() <= LIMIT && input.trim().is_empty() {
                        caption(ui, &format!("{source} · {} 字节空白字符", input.len()));
                    } else {
                        caption(
                            ui,
                            if original_link && source == "原文" {
                                "原链接"
                            } else {
                                source
                            },
                        );
                    }
                    let marks = original_link.then(|| deleted(input, result?, p)).flatten();
                    exact_removals = marks.is_some();
                    block(ui, input, if json { CODE } else { WASH }, tall, marks);
                }
                if p.has_steps()
                    && !p.bypass
                    && let Some(value) = result
                {
                    let label = if p.damaged_json_text() {
                        "遮盖后 · 纯文本"
                    } else if p.error.is_some() {
                        if value.is_empty() {
                            "结果为空"
                        } else {
                            "上一步内容"
                        }
                    } else if auto && !p.steps.is_empty() {
                        "手动追加结果"
                    } else if last == Some(Action::CleanLink) {
                        "处理结果 · 纯文本"
                    } else {
                        "处理结果"
                    };
                    if let Some(title) = &upstream {
                        if let Some(n) = p.last_manual_step() {
                            let what = if added_markdown {
                                "标题来自本次填写"
                            } else {
                                "手动追加结果"
                            };
                            step_label(ui, &format!("第 {n} 步  ·  {what}"), "手动追加结果");
                        } else if p.steps.is_empty() {
                            step_label(ui, title, "规则处理结果");
                        } else {
                            caption(ui, label);
                        }
                    } else {
                        caption(ui, label);
                    }
                    block(ui, value, if p.ready() { RESULT } else { WASH }, tall, None);
                }
                if !p.pending && p.error.is_none() && !p.bypass {
                    let link_note = (!p.params.is_empty()
                        && p.steps.as_slice() == [Action::CleanLink]
                        && !p.automatic)
                        .then(|| {
                            let removed = p.params.iter().filter(|v| !v.keep).count();
                            if removed == 0 {
                                "已保留全部跟踪参数".into()
                            } else if exact_removals {
                                format!("已移除 {removed} 个跟踪参数，其余参数和页面锚点保留。")
                            } else {
                                format!("已移除 {removed} 个跟踪参数，请核对处理结果。")
                            }
                        });
                    if let Some(check) = json_check {
                        let op = if last == Some(Action::CompactJson) {
                            "压缩"
                        } else {
                            "排版"
                        };
                        let note = format!(
                            "保留 {} 个字段，{} 行{op}为 {} 行。",
                            check.fields, check.before, check.after
                        );
                        ui.text(note)
                            .text_size(14)
                            .text_color(MUTED)
                            .w_fill()
                            .tooltip("统计所有对象字段，包含嵌套对象。数组中的独立值不单独计数。");
                    } else if added_markdown {
                        ui.text("保存配置时，标题仍是必填变量。")
                            .text_size(14)
                            .text_color(MUTED)
                            .w_fill();
                    } else if !(upstream.is_some() && p.steps.is_empty())
                        && let Some(note) = link_note.as_ref().or(p.notice.as_ref())
                    {
                        ui.row().w_fill().items_center().gap(8).children(|ui| {
                            glyph(ui, I::Check, 17., TEAL);
                            ui.text(note).w_fill().text_size(14).text_color(MUTED);
                        });
                    }
                    if auto && !added_markdown && upstream.is_some() {
                        if tall && p.steps.is_empty() {
                            ui.row().h(12);
                        }
                        ui.column()
                            .w_fill()
                            .rounded(10)
                            .p(if tall { 19 } else { 13 })
                            .gap(if tall { 11 } else { 7 })
                            .bg(RESULT)
                            .children(|ui| {
                                ui.text(if p.steps.is_empty() {
                                    "自动步骤只运行一次"
                                } else {
                                    "仅手动步骤可生成新规则"
                                })
                                .font_semibold()
                                .text_color(TEAL);
                                ui.text(if p.steps.is_empty() {
                                    "可以在上一步的结果上追加模板，也可以跳过本次转换。"
                                } else {
                                    "保存草稿时保留手动配置，不保存本次填写值。"
                                })
                                .w_fill()
                                .text_size(13);
                            });
                    }
                    if !p.params.is_empty() && last == Some(Action::CleanLink) {
                        ui.key((p.request, p.view.revision), |ui| {
                            for pair in p.params.chunks(2) {
                                ui.row().w_fill().gap(16).items_center().children(|ui| {
                                    for param in pair {
                                        ui.column().w_fill().children(|ui| {
                                            let full = format!(
                                                "{} · {}={}",
                                                param.index + 1,
                                                param.name,
                                                param.value
                                            );
                                            let mut text = full
                                                .chars()
                                                .take(if pair.len() == 1 { 48 } else { 23 })
                                                .collect::<String>();
                                            if text.len() != full.len() {
                                                text.push('…');
                                            }
                                            let mut keep = param.keep;
                                            if ui
                                                .checkbox(&mut keep, format!("保留 {text}"))
                                                .aria_label(format!("保留参数 {full}"))
                                                .tooltip(prefix(&full, 160))
                                                .disabled(!editable || !p.ready())
                                                .changed()
                                            {
                                                *edit = Some(Edit::Keep(param.index, keep));
                                            }
                                        });
                                    }
                                });
                            }
                        });
                    }
                }
            });
    });
}

fn caption(ui: &mut Ui<'_>, text: &str) {
    ui.text(text).font_medium().text_color(MUTED).text_size(14);
}

fn step_label(ui: &mut Ui<'_>, text: &str, description: &str) {
    ui.text(text)
        .aria_description(description)
        .font_semibold()
        .text_size(14)
        .text_color(MUTED)
        .w_fill();
}

fn block(ui: &mut Ui<'_>, text: &str, bg: Color, tall: bool, marks: Option<Vec<(&str, bool)>>) {
    let color = if bg == RESULT { TEAL } else { INK };
    let shown = prefix(text, LIMIT);
    let short = ui.window_size().1 < SHORT_DESKTOP;
    ui.column()
        .w_fill()
        .px(16)
        .py(if tall {
            17
        } else if short {
            6
        } else {
            11
        })
        .rounded(10)
        .bg(bg)
        .children(|ui| {
            if text.is_empty() {
                ui.text("没有可复制的文字，可撤销上一步。")
                    .text_size(14)
                    .text_color(MUTED);
            } else if let Some(chunks) = marks {
                ui.rich_text::<()>(|t| {
                    for (part, gone) in chunks {
                        let run = t.text(part).mono();
                        if gone {
                            run.bg(Color::hex(0xffdfcd))
                                .text_color(Color::hex(0x943a24))
                                .line_through();
                        }
                    }
                })
                .w_fill()
                .line_height(22)
                .text_size(if tall { 16 } else { 14 });
            } else if bg == CODE && shown.len() <= 4096 && shown.lines().count() <= 48 {
                for (i, row) in shown.split('\n').enumerate() {
                    ui.row().w_fill().gap(10).children(|ui| {
                        ui.text(i + 1)
                            .mono()
                            .w(26)
                            .line_height(if tall { 26 } else { 23 })
                            .text_size(14)
                            .text_color(MUTED);
                        ui.rich_text::<()>(|t| {
                            if let Some((key, value)) = row.split_once(':') {
                                t.text(key).mono().text_color(TEAL);
                                t.text(":").mono().text_color(MUTED);
                                t.text(value).mono().text_color(
                                    if value.trim_start().starts_with('"') {
                                        TEAL
                                    } else {
                                        Color::hex(0x6753a2)
                                    },
                                );
                            } else {
                                t.text(row).mono().text_color(MUTED);
                            }
                        })
                        .w_fill()
                        .text_size(if tall { 16 } else { 14 })
                        .line_height(if tall { 26 } else { 23 });
                    });
                }
            } else {
                ui.text(shown)
                    .mono()
                    .text_size(if tall { 16 } else { 14 })
                    .line_height(23)
                    .text_color(color)
                    .w_fill();
            }
            if shown.len() != text.len() {
                ui.text("仅预览前 16 KiB · 操作使用全文")
                    .text_size(13)
                    .text_color(WARN)
                    .w_fill();
            }
        });
}

// Do not infer edits from similar-looking URL substrings or another step.
// Every unmarked byte, including all delimiters, must match the actual output.
fn deleted<'a>(input: &'a str, result: &str, p: &Preview) -> Option<Vec<(&'a str, bool)>> {
    if p.params.is_empty() || input.len() > LIMIT || !p.ready() || input == result {
        return None;
    }
    let (base, query) = input.split_once('?')?;
    let fragment = query.find('#').unwrap_or(query.len());
    let (query, fragment) = query.split_at(fragment);
    let mut chunks = vec![(base, false)];
    let count = query.split('&').count();
    let removed = p.params.iter().filter(|v| !v.keep).count();
    let mut first = true;
    let mut params = p.params.iter().peekable();
    for (i, field) in query.split('&').enumerate() {
        let gone = if params.peek().is_some_and(|p| p.index == i) {
            let param = params.next()?;
            let (name, value) = field.split_once('=').unwrap_or((field, ""));
            if name != param.name || value != param.value {
                return None;
            }
            !param.keep
        } else {
            false
        };
        if i == 0 {
            chunks.push(("?", removed == count));
        } else {
            chunks.push(("&", gone || first));
        }
        chunks.push((field, gone));
        first &= gone;
    }
    chunks.push((fragment, false));
    if params.next().is_some() {
        return None;
    }
    let mut rest = result;
    for (part, gone) in &chunks {
        if !gone {
            rest = rest.strip_prefix(*part)?;
        }
    }
    rest.is_empty().then_some(chunks)
}
