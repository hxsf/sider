//! U07/U21. The selected sample alone supplies the reviewed proof.
use super::*;
use std::ops::Range;

const SAMPLE: Color = Color::hex(0xedf7f2);

impl Lab {
    pub(super) fn desktop(
        &mut self,
        ui: &mut Ui<'_>,
        s: &mut State,
        w: f32,
        busy: bool,
    ) -> Option<bool> {
        let dense = ui.window_size().1 < 595.;
        let mut back = false;
        ui.row()
            .w_fill()
            .h(if dense { 38 } else { 44 })
            .items_center()
            .gap(12)
            .children(|ui| {
                ui.text(&self.name)
                    .text_size(if dense { 20 } else { 23 })
                    .font_bold()
                    .truncate()
                    .tooltip(&self.name)
                    .w((w * 0.41).floor());
                chip(ui, "模拟环境", TEAL, PALE);
                ui.spacer();
                ui.text(format!("{}   /   v{}", self.hook.label(), self.version))
                    .text_color(MUTED);
                back = icon_btn(ui, I::ArrowLeft, "返回规则列表");
            });
        if back {
            return None;
        }
        let mut changed = false;
        ui.row()
            .w_fill()
            .h(if dense { 43 } else { 49 })
            .gap(10)
            .px(13)
            .rounded(10)
            .bg(SAMPLE)
            .items_center()
            .children(|ui| {
                ui.text("样本").font_bold().text_color(TEAL);
                ui.column()
                    .w(280)
                    .children(|ui| changed |= self.presets(ui, busy));
                if self.hook != Hook::Flow {
                    let mut field =
                        |ui: &mut Ui<'_>, label: &str, value: &mut String, field: Field| {
                            ui.text(label).font_medium().text_color(TEAL).text_size(13);
                            changed |= ui
                                .text_input(value)
                                .aria_label(label)
                                .placeholder("留空为未知")
                                .small()
                                .w_fill()
                                .max_length(257)
                                .changed();
                            changed |= apps::pick(ui, s, field, value, label, busy);
                        };
                    field(ui, "模拟来源", &mut self.sample.source, Field::Source);
                    if self.hook == Hook::Paste {
                        field(ui, "模拟目标", &mut self.sample.target, Field::Target);
                    }
                } else {
                    ui.spacer();
                    hint(ui, "只运行这个工作流");
                }
            });

        let difference = self.report(s).and_then(|r| {
            if hidden(r) || changed {
                return None;
            }
            deletion(&self.sample.text, r.output.as_deref()?)
        });
        let sample_height = match (dense, self.hook) {
            (_, Hook::Copy) => 88,
            (true, _) => 40,
            (false, _) => 50,
        };
        ui.row()
            .w_fill()
            .gap(8)
            .h(sample_height + 10)
            .items_center()
            .children(|ui| {
                ui.text(match (self.comparing, difference.is_some()) {
                    (true, true) => "主样本差异",
                    (true, false) => "主样本输入",
                    (false, true) => "输入差异",
                    (false, false) => "输入",
                })
                .w(96)
                .text_color(MUTED)
                .font_medium();
                let field = ui
                    .textarea(&mut self.sample.text)
                    .aria_label("联测样本")
                    .placeholder("输入独立测试文字")
                    .max_length(65537)
                    .mono()
                    .w_fill()
                    .h(sample_height);
                let field = if self.hook == Hook::Copy {
                    field.small()
                } else {
                    field
                };
                let field = if let Some(range) = difference {
                    field.highlight(range, Color::hex(0xffdfcd))
                } else {
                    field
                };
                if field.changed() {
                    self.sample.html = None;
                    changed = true;
                }
            });
        if changed {
            self.invalidate(s);
            ui.request_repaint();
        }
        if self.sample.html.is_some() {
            ui.row()
                .h(if dense { 20 } else { 24 })
                .w_fill()
                .items_center()
                .children(|ui| {
                    ui.row().w(104);
                    hint(ui, "含示例 HTML，修改文字后仅测纯文本");
                });
        }
        let Some(report) = self.report(s) else {
            ui.column().fill().center().gap(12).children(|ui| {
                glyph(ui, I::ListOrdered, 26., TEAL);
                if self.request.is_some() {
                    ui.text("正在按实际顺序联测…").font_semibold();
                } else {
                    ui.text("运行联测，核对条件与每一步结果")
                        .font_bold()
                        .text_size(18);
                    hint(ui, "只使用本页样本，不读写系统剪贴板，不保存样本或发键。");
                    if self.hook != Hook::Flow {
                        hint(
                            ui,
                            "来源与目标留空表示未知。填写的来源仅在模拟中视为已确认。",
                        );
                    }
                    if self.hook == Hook::Block {
                        ui.text("无法判定时仍会阻止保存。发布需要明确命中的样本。")
                            .text_color(WARN);
                    } else if self.hook == Hook::Save {
                        hint(ui, "先执行复制规则，再用待存副本核对分组和保留格式。");
                    }
                }
            });
            return Some(changed);
        };
        summary(ui, report, self.current, s.rules(), dense, self.comparing);
        line(ui);
        ui.row()
            .w_fill()
            .h(if dense { 37 } else { 43 })
            .gap(8)
            .items_center()
            .children(|ui| {
                ui.text("校验摘要").font_semibold().text_size(16);
                let (status, color) = if report.positive {
                    (
                        if self.comparing {
                            "主样本通过"
                        } else if report.source_check.is_some() {
                            "样本通过"
                        } else {
                            "联测通过"
                        },
                        TEAL,
                    )
                } else if self.comparing {
                    ("主样本未通过", WARN)
                } else {
                    ("未通过", WARN)
                };
                ui.text(status).text_size(13).text_color(color);
                if self.comparing {
                    let advisory = if self.hook == Hook::Save {
                        "按待存副本匹配。对照样本不会写入历史。"
                    } else if self.hook == Hook::Copy && report.source_check.is_some() {
                        "仅主样本用于发布。实际来源可能未核实，请查看轨迹。"
                    } else if self.hook == Hook::Copy {
                        "仅主样本用于发布。对照不读写系统。"
                    } else {
                        "仅主样本用于发布。按确认粘贴估算，模拟身份不作凭据。"
                    };
                    ui.text(advisory)
                        .text_color(MUTED)
                        .text_size(13)
                        .w_fill()
                        .truncate()
                        .tooltip(advisory);
                } else {
                    ui.spacer();
                }
                self.tabs(ui, Some(report), busy, false);
            });
        ui.key(
            (
                "desktop-trial",
                report.request,
                self.outputs,
                self.comparing,
                self.expanded,
            ),
            |ui| {
                ui.scroll()
                    .fill()
                    .gap(if self.comparing { 0 } else { 4 })
                    .children(|ui| {
                        if self.comparing && self.comparison_available(report) {
                            self.matrix(ui, report, true, busy);
                        } else if self.outputs {
                            output_details(ui, report);
                        } else {
                            trace(ui, report);
                        }
                    });
            },
        );
        Some(changed)
    }
}

fn hidden(r: &Report) -> bool {
    r.source_check.as_ref().is_some_and(|c| c.hide_outputs)
}

// Highlight only an exact, contiguous deletion; never run a second transform.
fn deletion(input: &str, output: &str) -> Option<Range<usize>> {
    if input.len() <= output.len() || input.len() > 16 * 1024 {
        return None;
    }
    let start = input
        .chars()
        .zip(output.chars())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum::<usize>();
    let end = start + input.len() - output.len();
    (input.get(end..) == output.get(start..)).then_some(start..end)
}

fn summary(ui: &mut Ui<'_>, r: &Report, current: bool, book: &Book, dense: bool, comparing: bool) {
    if hidden(r) {
        ui.text("有禁止保存的情况，已隐藏输出正文")
            .font_medium()
            .text_color(WARN)
            .w_fill();
    } else if let Some(output) = &r.output {
        ui.row()
            .w_fill()
            .gap(8)
            .items_center()
            .h(33)
            .children(|ui| {
                ui.text(if comparing {
                    "主样本输出"
                } else {
                    "输出"
                })
                .w(96)
                .text_color(MUTED);
                ui.text(prefix(output, 2048))
                    .mono()
                    .text_color(TEAL)
                    .w_fill()
                    .truncate()
                    .tooltip("在「输出对照」核对完整预览");
            });
    } else if dense && comparing && r.history.is_some() {
        ui.row()
            .w_fill()
            .h(32)
            .items_center()
            .rounded(7)
            .bg(PALE)
            .gap(18)
            .px(12)
            .children(|ui| {
                ui.text(format!(
                    "主样本历史候选 · {} 行",
                    r.cases
                        .first()
                        .and_then(|row| row.history.as_ref())
                        .map_or(0, |v| v.lines)
                ))
                .text_color(TEAL)
                .font_medium();
                ui.text(if r.system.is_some() {
                    "主样本剪贴板候选 · 仅供模拟"
                } else {
                    "主样本剪贴板候选 · 不回写"
                })
                .text_color(INK);
                if r.save.is_empty() {
                    ui.spacer();
                    ui.text("点样本名查看候选").text_color(MUTED).text_size(13);
                } else {
                    destination(ui, &r.save);
                }
            });
    } else if r.history.is_some() || r.system.is_some() {
        ui.row()
            .w_fill()
            .gap(12)
            .h(if dense { 68 } else { 85 })
            .children(|ui| {
                for (i, (label, data, absent)) in [
                    (
                        if comparing {
                            "主样本历史候选"
                        } else {
                            "历史候选"
                        },
                        &r.history,
                        "无历史输出",
                    ),
                    (
                        if comparing {
                            "主样本剪贴板候选"
                        } else {
                            "剪贴板候选"
                        },
                        &r.system,
                        "不回写",
                    ),
                ]
                .into_iter()
                .enumerate()
                {
                    ui.column()
                        .fill()
                        .rounded(9)
                        .px(14)
                        .py(7)
                        .bg(if i == 0 { SAMPLE } else { WASH })
                        .gap(4)
                        .children(|ui| {
                            if i == 0 && data.is_some() && !r.save.is_empty() {
                                ui.row().w_fill().gap(12).items_center().children(|ui| {
                                    ui.text(label).text_size(13).text_color(MUTED).font_medium();
                                    destination(ui, &r.save);
                                });
                            } else {
                                ui.text(label).text_size(13).text_color(MUTED).font_medium();
                            }
                            let value = data.as_deref().unwrap_or(absent);
                            ui.text(prefix(value, 2048))
                                .text_color(if i == 0 { TEAL } else { INK })
                                .text_size(14)
                                .w_fill()
                                .line_height(17)
                                .line_clamp(if dense { 2 } else { 3 });
                        });
                }
            });
    }
    if comparing {
        return;
    }
    let stopped = r.stopped_by.and_then(|pin| {
        Some(format!(
            "「{}」v{} 命中后停止，独立草稿未到达",
            book.pinned(pin)?.name,
            pin.revision
        ))
    });
    let text = if current && r.positive {
        "已完成当前版本试算"
    } else {
        stopped.as_deref().unwrap_or(&r.summary)
    };
    ui.row()
        .w_fill()
        .h(if dense { 23 } else { 30 })
        .items_center()
        .gap(7)
        .children(|ui| {
            ui.text(text)
                .text_size(14)
                .font_medium()
                .text_color(if r.positive { TEAL } else { WARN })
                .w_fill()
                .truncate()
                .tooltip(text);
        });
    if let Some(check) = &r.source_check {
        ui.row().w_fill().gap(16).items_center().children(|ui| {
            ui.text(format!("按样本 · {}", check.sample))
                .w_fill()
                .text_size(13)
                .font_medium();
            ui.text(format!("来源未核实时 · {}", check.unverified))
                .text_size(13)
                .w_fill()
                .text_color(if check.caution { WARN } else { INK });
        });
        ui.text(check.reason)
            .w_fill()
            .line_height(18)
            .text_size(13)
            .text_color(MUTED);
    }
}

fn output_details(ui: &mut Ui<'_>, r: &Report) {
    if hidden(r) {
        return;
    }
    for (label, data) in [
        ("处理结果", &r.output),
        ("历史候选", &r.history),
        ("剪贴板候选", &r.system),
    ] {
        if let Some(text) = data {
            ui.row().w_fill().items_center().gap(16).children(|ui| {
                ui.text(format!("{label} · {} 字节", text.len()))
                    .font_semibold()
                    .text_color(TEAL);
                if label == "历史候选" && r.system.is_none() {
                    hint(ui, "没有剪贴板改动");
                }
            });
            ui.text(prefix(text, 16 * 1024))
                .mono()
                .line_height(19)
                .w_fill();
            if text.len() > 16 * 1024 {
                hint(ui, "仅展示前 16 KiB");
            }
        }
    }
    if r.output.is_none() && r.history.is_none() && r.system.is_none() {
        hint(ui, "本次没有输出");
    }
}

fn trace(ui: &mut Ui<'_>, r: &Report) {
    ui.row()
        .w_fill()
        .h(20)
        .px(12)
        .items_center()
        .gap(14)
        .children(|ui| {
            ui.text("执行顺序").text_color(MUTED).text_size(13).w(130);
            ui.text("规则或动作")
                .text_color(MUTED)
                .text_size(13)
                .w_fill();
            ui.text("运行结果").text_color(MUTED).text_size(13).w(185);
        });
    for (i, row) in r.trace.iter().enumerate() {
        let (item, outcome) = row.rsplit_once(" · ").unwrap_or((row, ""));
        let details = step_detail(r, i);
        let applied = details.is_some();
        let (lane, title) = if applied {
            item.split_once(" · ").unwrap_or(("动作", item))
        } else if item.ends_with(" · 禁止保存") {
            ("保存保护", item)
        } else if outcome.is_empty() {
            ("提示", item)
        } else {
            ("条件", item)
        };
        let tone = match outcome {
            "命中" | "命中（仅目标命中）" | "已执行" => TEAL,
            "已跳过" | "未到达" | "无法判定" | "待补填" | "失败" => WARN,
            _ => INK,
        };
        let order = format!("{:02}", i + 1);
        ui.row()
            .w_fill()
            .min_h(30)
            .items_center()
            .gap(14)
            .px(12)
            .rounded(8)
            .bg(if i == 0 { PALE } else { WHITE })
            .children(|ui| {
                ui.text(format!("{order}   {lane}"))
                    .w(130)
                    .font_medium()
                    .text_size(13);
                ui.column().w_fill().gap(2).children(|ui| {
                    ui.text(title)
                        .w_fill()
                        .text_size(14)
                        .font_medium()
                        .truncate()
                        .tooltip(title);
                    if let Some(details) = details {
                        ui.text(details)
                            .w_fill()
                            .text_size(13)
                            .line_height(18)
                            .text_color(MUTED);
                    }
                });
                ui.text(outcome).w(185).text_color(tone).text_size(14);
            });
    }
}
