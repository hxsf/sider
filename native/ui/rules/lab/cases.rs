//! Alternate rows are read-only. Expanding one never changes the editable
//! sample, answer slots, controlling request or selected rule.
use super::*;
use cliploom::rules::{TrialRow, TrialValue};

impl Lab {
    pub(super) fn comparison_available(&self, r: &Report) -> bool {
        !self.merging() && !self.filling() && r.stopped_by.is_none() && !r.cases.is_empty()
    }

    pub(super) fn tabs(
        &mut self,
        ui: &mut Ui<'_>,
        report: Option<&Report>,
        busy: bool,
        short: bool,
    ) {
        let available = report.is_some_and(|r| self.comparison_available(r));
        for (name, small, matrix, output) in [
            ("验证样本", "样本表", true, false),
            ("执行轨迹", "轨迹", false, false),
            ("输出对照", "输出", false, true),
        ] {
            if matrix && !available {
                continue;
            }
            let b = ui
                .button(if short && available { small } else { name })
                .aria_label(name)
                .small()
                .disabled(busy || report.is_none());
            let active = matrix == self.comparing && output == self.outputs;
            if (if active { b.primary() } else { b.outline() }).clicked() {
                self.outputs = output;
                self.comparing = matrix;
                self.expanded = None;
                self.presented = None;
                ui.request_repaint();
            }
        }
    }

    pub(super) fn matrix(&mut self, ui: &mut Ui<'_>, r: &Report, wide: bool, busy: bool) {
        let copy = matches!(self.hook, Hook::Copy | Hook::Save | Hook::Block);
        let expanded = self.expanded;
        if wide {
            ui.row()
                .w_fill()
                .h(21)
                .px(8)
                .gap(10)
                .items_center()
                .children(|ui| {
                    ui.text("验证样本").w(174).text_color(MUTED).text_size(13);
                    ui.text("条件").w(76).text_color(MUTED).text_size(13);
                    ui.text("运行结果").w_fill().text_color(MUTED).text_size(13);
                    if copy {
                        ui.text("历史结果").w(90).text_color(MUTED).text_size(13);
                    }
                    ui.text(if copy { "系统输出" } else { "粘贴候选" })
                        .w(90)
                        .text_color(MUTED)
                        .text_size(13);
                    ui.text("拟存 / 写 / 发")
                        .w(98)
                        .text_color(MUTED)
                        .text_size(13);
                });
        } else {
            ui.row()
                .w_fill()
                .items_center()
                .gap(4)
                .px(5)
                .children(|ui| {
                    ui.text("仅主样本用于发布")
                        .text_color(MUTED)
                        .text_size(13)
                        .w_fill()
                        .truncate();
                    ui.text("拟存 / 写 / 发").text_color(MUTED).text_size(13);
                });
        }
        for (i, row) in r.cases.iter().enumerate() {
            if expanded.is_some_and(|selected| selected != i) {
                continue;
            }
            let open = expanded == Some(i);
            let tone = if row.caution {
                WARN
            } else if row.condition == "命中" {
                TEAL
            } else {
                INK
            };
            let bg = if i == 0 {
                PALE
            } else if open {
                WASH
            } else {
                WHITE
            };
            let [saves, writes, sends] = row.planned;
            let totals = format!("{saves}  /  {writes}  /  {sends}");
            let choose = ui
                .row()
                .w_fill()
                .h(32)
                .px(if wide { 8 } else { 5 })
                .gap(if wide { 10 } else { 4 })
                .items_center()
                .bg(bg)
                .rounded(7)
                .children(|ui| {
                    let title = format!("{:02}  {}", i + 1, row.label);
                    let b = ui
                        .button(&title)
                        .aria_label(if open {
                            "收起样本候选".into()
                        } else {
                            format!("查看{title}候选")
                        })
                        .icon(if open {
                            I::ChevronDown
                        } else {
                            I::ChevronRight
                        })
                        .small()
                        .ghost()
                        .disabled(busy);
                    let clicked = (if wide { b.w(174) } else { b }).clicked();
                    if !wide {
                        ui.spacer();
                    }
                    ui.text(row.condition)
                        .w(if wide { 76 } else { 66 })
                        .text_color(tone)
                        .text_size(14)
                        .font_medium();
                    if wide {
                        ui.text(&row.reason)
                            .text_size(13)
                            .text_color(INK)
                            .truncate()
                            .tooltip(&row.reason)
                            .w_fill();
                        let hidden = r.source_check.as_ref().is_some_and(|c| c.hide_outputs);
                        if copy && hidden {
                            ui.text("已隐藏").w(90).text_size(13).text_color(MUTED);
                            ui.text("已隐藏").w(90).text_size(13).text_color(MUTED);
                        } else if copy {
                            value(ui, &row.history, "不保存");
                            if row.system.is_some() && writes == 0 {
                                ui.text("仅模拟").w(90).text_size(13);
                            } else {
                                value(ui, &row.system, "不回写");
                            }
                        } else {
                            value(ui, &row.output, "无输出");
                        }
                        ui.text(&totals).text_size(13).w(98);
                    } else {
                        ui.text(&totals).text_size(13).w(69);
                    }
                    clicked
                });
            if choose {
                self.expanded = (!open).then_some(i);
                self.presented = None;
                ui.request_repaint();
            }
            if open {
                ui.column()
                    .w_fill()
                    .p(9)
                    .gap(5)
                    .bg(WASH)
                    .rounded(8)
                    .children(|ui| {
                        ui.text(&row.reason)
                            .text_size(if wide { 14 } else { 13 })
                            .w_fill();
                        note(
                            ui,
                            format!(
                                "本链已执行 {} 次动作，跳过 {} 次。{}",
                                row.completed,
                                row.skipped,
                                match (copy, saves, writes) {
                                    (false, _, _) => "按确认粘贴估算，实际仍须核对目标。",
                                    (true, 0, _) => "本次不保存，也不回写剪贴板。",
                                    (true, _, 0) if row.system.is_some() =>
                                        "剪贴板候选仅供模拟，不回写。",
                                    (true, _, 0) => "按此结果只存历史，不回写剪贴板。",
                                    (true, _, _) => "保存成功且获准才可回写。",
                                }
                            ),
                        );
                        if !r.source_check.as_ref().is_some_and(|c| c.hide_outputs)
                            && row.history.is_some()
                        {
                            destination(ui, &row.save);
                        }
                        details(ui, row);
                    });
            }
        }
    }
}

fn value(ui: &mut Ui<'_>, v: &Option<TrialValue>, absent: &str) {
    let text = match v {
        Some(value) if value.changed => format!("处理后 {} 行", value.lines),
        Some(_) => "保留原样".into(),
        None => absent.to_owned(),
    };
    ui.text(text).text_size(13).w(90).truncate();
}

fn note(ui: &mut Ui<'_>, text: impl std::fmt::Display) {
    ui.text(text)
        .w_fill()
        .text_color(MUTED)
        .line_height(17)
        .text_size(13);
}

fn details(ui: &mut Ui<'_>, r: &TrialRow) {
    for (label, value) in [
        ("历史候选", &r.history),
        ("剪贴板候选", &r.system),
        ("粘贴候选", &r.output),
    ] {
        if let Some(v) = value {
            ui.text(format!("{label} · {} 行", v.lines))
                .text_size(13)
                .font_medium()
                .text_color(TEAL);
            ui.text(&v.excerpt)
                .mono()
                .w_fill()
                .line_height(18)
                .text_size(13);
        }
    }
}
