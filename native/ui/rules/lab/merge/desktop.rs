//! U32/U33. The sequence describes the selected plan. Only the primary
//! report can supply a status or a simulated output.
use super::*;

const WARM: Color = Color::hex(0xffefe6);
const MINT: Color = Color::hex(0xeaf6f0);

fn stage(
    ui: &mut Ui<'_>,
    i: usize,
    title: &str,
    detail: &str,
    badge: &str,
    skipped: bool,
    dense: bool,
) {
    let color = if skipped { WARN } else { TEAL };
    ui.row()
        .w_fill()
        .h(if dense { 60 } else { 77 })
        .px(16)
        .gap(15)
        .bg(WASH)
        .border(1, STROKE)
        .rounded(12)
        .items_center()
        .children(|ui| {
            ui.column()
                .size(35, 35)
                .center()
                .rounded(18)
                .bg(if skipped { WARM } else { PALE })
                .children(|ui| {
                    ui.text(format!("{i:02}"))
                        .text_color(color)
                        .font_bold()
                        .text_size(13);
                });
            ui.column()
                .w_fill()
                .gap(if dense { 4 } else { 8 })
                .children(|ui| {
                    ui.text(title)
                        .text_size(17)
                        .font_bold()
                        .w_fill()
                        .truncate()
                        .tooltip(title);
                    ui.text(detail)
                        .text_color(MUTED)
                        .text_size(14)
                        .w_fill()
                        .truncate()
                        .tooltip(detail);
                });
            ui.text(badge)
                .text_color(color)
                .font_semibold()
                .text_size(14);
        });
}

fn notice(ui: &mut Ui<'_>, title: &str, detail: &str, warning: bool, dense: bool) {
    ui.column()
        .w_fill()
        .px(18)
        .py(if dense { 10 } else { 15 })
        .gap(7)
        .bg(if warning { WARM } else { MINT })
        .rounded(11)
        .children(|ui| {
            ui.text(title)
                .text_color(if warning { WARN } else { TEAL })
                .font_bold()
                .w_fill();
            ui.text(detail).w_fill().text_size(14).line_height(20);
        });
}

impl Lab {
    pub(in crate::ui::rules::lab) fn desktop_pair(
        &mut self,
        ui: &mut Ui<'_>,
        s: &mut State,
        w: f32,
        busy: bool,
    ) -> bool {
        let dense = ui.window_size().1 < 595.;
        let report = self.report(s);
        let merge = self.merging();
        let parent = match self.change {
            Change::Merge { parent, .. } => parent,
            _ => match report.and_then(|r| r.stopped_by) {
                Some(parent) => parent,
                None => return false,
            },
        };
        let pair = self.pairing.as_ref().unwrap();
        let editing = pair.editing;
        let trace = pair.trace && report.is_some();
        let title = if merge && pair.clean_markdown {
            "清理后套用 Markdown 链接".into()
        } else if merge {
            format!("{}   →   {}", pair.name, pair.tail)
        } else if pair.manual.is_some() {
            "模板未执行".into()
        } else {
            "独立草稿未执行".into()
        };
        let positive = report.is_some_and(|r| r.positive);
        let status = if !merge {
            "前序已停止".into()
        } else if positive {
            format!("{} 步均已执行", pair.steps.len())
        } else if self.filling() {
            "待补填".into()
        } else if report.is_some() {
            "未通过".into()
        } else {
            format!("拟发布 v{}", self.version)
        };
        let mut edit = false;
        let mut inspect = false;
        let mut clear = false;
        ui.row()
            .w_fill()
            .h(if dense { 44 } else { 56 })
            .gap(12)
            .items_center()
            .children(|ui| {
                ui.text(&title)
                    .text_size(if dense { 20 } else { 22 })
                    .font_bold()
                    .w(if merge {
                        (w * 0.34).floor()
                    } else if pair.manual.is_some() {
                        144.
                    } else {
                        185.
                    })
                    .truncate()
                    .tooltip(&title);
                if merge && (positive || report.is_none()) {
                    chip(ui, &status, TEAL, PALE);
                } else {
                    chip(ui, &status, WARN, WARM);
                }
                let app = |name: &str| {
                    if name.trim().is_empty() {
                        "未知".to_owned()
                    } else {
                        name.to_owned()
                    }
                };
                let scope = format!(
                    "模拟   {}  到  {}",
                    app(&self.sample.source),
                    app(&self.sample.target)
                );
                ui.text(&scope)
                    .w_fill()
                    .truncate()
                    .tooltip(&scope)
                    .text_size(14)
                    .text_color(MUTED);
                if !self.filling() && !editing {
                    if report.is_some() {
                        inspect = ui
                            .button(if trace {
                                "返回结果"
                            } else {
                                "执行轨迹"
                            })
                            .small()
                            .outline()
                            .disabled(busy)
                            .clicked();
                    }
                    if !self.sample.answers.is_empty() {
                        clear = ui
                            .button("清空补填")
                            .small()
                            .outline()
                            .disabled(busy)
                            .clicked();
                    } else {
                        edit = ui
                            .button("修改样本")
                            .small()
                            .outline()
                            .disabled(busy)
                            .clicked();
                    }
                }
            });
        if edit || clear || inspect {
            if inspect {
                self.pairing.as_mut().unwrap().trace = !trace;
                self.presented = None;
            } else {
                self.reset_fields();
                self.invalidate(s);
                if let Some(pair) = self.pairing.as_mut() {
                    pair.editing = edit;
                    pair.trace = false;
                }
            }
            ui.clear_focus();
            ui.request_repaint();
            return true;
        }
        let mut changed = false;
        if editing {
            ui.scroll()
                .fill()
                .gap(10)
                .children(|ui| changed = self.inputs(ui, s, false, busy));
        } else if let Some(r) = report.filter(|_| trace) {
            ui.scroll()
                .fill()
                .gap(8)
                .children(|ui| render_report(ui, r, false, false, s.rules()));
        } else if !merge {
            ui.scroll()
                .fill()
                .py(if dense { 6 } else { 15 })
                .gap(if dense { 14 } else { 24 })
                .children(|ui| {
                    stage(
                        ui,
                        1,
                        &format!("{}   v{}", pair.name, parent.revision),
                        if pair.clean_markdown {
                            "匹配原始链接，移除跟踪参数。命中后停止，独立草稿未到达。"
                        } else {
                            "已完整执行。命中后停止，独立草稿未到达。"
                        },
                        "已执行",
                        false,
                        dense,
                    );
                    stage(
                        ui,
                        2,
                        &format!("{}   草稿", pair.tail),
                        "没有进入这一步。当前样本无法验证独立草稿。",
                        "未到达",
                        true,
                        dense,
                    );
                    if pair.manual.is_some() {
                        let note = pair
                            .old_version
                            .as_deref()
                            .unwrap_or("可保留模板供手动套用。");
                        notice(
                            ui,
                            "两种做法",
                            &format!("{note}也可以追加到前一条规则的新版本，保留停止设置。"),
                            false,
                            dense,
                        );
                    } else {
                        notice(
                            ui,
                            "原位试算",
                            "可将这些步骤追加到前一条规则的新版本。保留原来的顺位和停止设置。",
                            false,
                            dense,
                        );
                    }
                    hint(
                        ui,
                        "两条规则的触发时机和适用范围一致。原位联测通过后，仍须单独确认发布。",
                    );
                });
        } else {
            ui.key(("pair", self.field_tag, self.filling()), |ui| {
                ui.scroll().fill().py(if dense { 5 } else { 12 }).gap(if dense { 9 } else { 14 }).children(|ui| {
                    let inherited = format!("沿用 v{}", parent.revision);
                    let visible = report.filter(|r| r.positive && r.output.is_some()
                        && !r.source_check.as_ref().is_some_and(|c| c.hide_outputs));
                    let first = visible.and_then(|r| r.first_output.as_deref()).map(|value| format!("输出为 {value}"));
                    // Only the exact built-in has this output syntax. Use
                    // the approved result, never the entered answer.
                    let heading = visible.filter(|_| pair.clean_markdown)
                        .and_then(|r| r.output.as_deref()?.strip_prefix('[')?.split_once("]("))
                        .filter(|(title,_)| title.len() <= 96)
                        .map(|(title,_)| format!("本次模拟标题为「{title}」。实际使用时需重新填写。"));
                    for (i, (title, detail, added)) in pair.steps.iter().enumerate() {
                        let detail = match i {
                            0 if report.is_some() && first.is_none() => "联测未完整通过或结果受保护，不展示中间内容。",
                            0 => first.as_deref().unwrap_or(detail),
                            1 => heading.as_deref().unwrap_or(detail),
                            _ => detail,
                        };
                        stage(ui, i + 1, title, detail, if *added { "新增步骤" } else { &inherited }, false, dense);
                    }
                    if let Some(need) = &self.missing {
                        ui.column().w_fill().gap(2).children(|ui| {
                            changed = fields(ui, need, &mut self.sample.answers[need.slot], busy);
                        });
                    } else if positive && let Some(report) = report {
                        if report.source_check.as_ref().is_some_and(|c| c.hide_outputs) {
                            hint(ui, "有禁止保存的情况，已隐藏输出正文");
                        } else if let Some(value) = &report.output {
                            ui.row().w_fill().min_h(40).gap(18).items_center().children(|ui| {
                                ui.text("模拟输出").text_color(MUTED).font_medium().w(111);
                                ui.text(prefix(value, 16 * 1024)).w_fill().text_color(TEAL).font_semibold().line_height(22);
                            });
                            if value.len() > 16 * 1024 {
                                hint(ui, "仅展示前 16 KiB");
                            }
                        }
                    } else if let Some(r) = report {
                        ui.text(&r.summary).text_color(WARN).w_fill();
                    } else if self.request.is_some() {
                        hint(ui, "正在按原顺位联测…");
                    } else {
                        Self::describe_merge(ui, s, &self.name, &self.change);
                    }
                    notice(ui, pair.warning.unwrap_or("发布后只更新前一条规则"), if s.rules().paused {
                        "保留暂停状态、原顺位和命中后停止，独立草稿不启用。"
                    } else {
                        "保留原顺位和命中后停止，独立草稿不启用。只保存草稿时，原版继续生效。"
                    }, pair.warning.is_some(), dense);
                });
            });
        }
        if changed {
            self.invalidate(s);
            ui.request_repaint();
        }
        changed
    }
}
