//! U22. Only this page holds the editable sample and trial answers.
use super::*;

impl Trial {
    pub(in crate::ui::templates) fn desktop(
        &mut self,
        ui: &mut Ui<'_>,
        w: f32,
        name: &str,
        ime: bool,
        error: &mut Option<&'static str>,
    ) -> bool {
        let h = ui.window_size().1;
        let scale = (h / 556.).min(1.);
        let space = |n: f32| (n * scale).round();
        let mut back = false;
        ui.with_theme(style(ui), |ui| {
            ui.row()
                .w_fill()
                .h(space(64.))
                .px(22)
                .items_center()
                .gap(11)
                .children(|ui| {
                    ui.image(logo()).size(29, 29);
                    ui.text("模板试填").font_bold().text_size(19);
                    ui.row().h_fill().w_fill().drag_window();
                    ui.text("资料库    /    仅使用样本")
                        .font_medium()
                        .text_color(MUTED);
                });
            line(ui);
            ui.row().h(space(20.));
            ui.row().fill().px(36).gap(space(38.)).children(|ui| {
                ui.column().w((w * 0.397).round()).h_fill().children(|ui| {
                    ui.row()
                        .w_fill()
                        .h(space(43.))
                        .gap(24)
                        .items_center()
                        .children(|ui| {
                            ui.text(if name.trim().is_empty() {
                                "未命名模板"
                            } else {
                                name
                            })
                            .font_bold()
                            .text_size(23)
                            .truncate()
                            .w((w * 0.397 - 104.).min(194.));
                            chip(ui, "模拟环境", TEAL, TINT);
                        });
                    ui.row().h(space(16.));
                    self.sample_fields(ui, scale, error);
                });
                ui.row().w(1).h_fill().bg(STROKE);
                ui.column().fill().children(|ui| {
                    ui.row()
                        .w_fill()
                        .h(space(43.))
                        .items_center()
                        .children(|ui| {
                            ui.text("输出预览").font_bold().text_size(21);
                            ui.spacer();
                            match &self.result {
                                Ok(t) if !t.is_empty() => chip(ui, "字段齐全", TEAL, TINT),
                                Ok(_) => chip(ui, "结果为空", MUTED, WASH),
                                Err(_) => chip(ui, "检查填写", WARN, Color::hex(0xffeadf)),
                            }
                        });
                    ui.row().h(space(21.));
                    ui.scroll()
                        .fill()
                        .p(space(24.))
                        .gap(space(18.))
                        .bg(Color::hex(0xf0f6f2))
                        .rounded(14)
                        .children(|ui| {
                            ui.row().h(space(2.));
                            match &self.result {
                                Ok(text) if text.is_empty() => hint(ui, "结果为空"),
                                Ok(text) => {
                                    let shown = cards::prefix(text, 4096);
                                    ui.text(shown)
                                        .w_fill()
                                        .text_size(15)
                                        .line_height(23)
                                        .font_medium()
                                        .text_color(TEAL);
                                    if text.len() > shown.len() {
                                        hint(ui, "内容较长，仅预览开头");
                                    }
                                }
                                Err(e) => {
                                    ui.text(*e).w_fill().text_color(WARN).line_height(22);
                                }
                            }
                            ui.text("这是样本生成的文本，仅供预览。")
                                .text_color(MUTED)
                                .text_size(14)
                                .w_fill();
                            line(ui);
                            ui.text("接收窗口    无").font_medium().text_color(MUTED);
                        });
                    ui.row()
                        .h(space(54.))
                        .w_fill()
                        .items_center()
                        .children(|ui| {
                            ui.text("退出试填后清除本次输入。")
                                .text_size(14)
                                .text_color(MUTED);
                        });
                });
            });
            ui.row().h(space(28.));
            ui.column().w_fill().px(32).children(|ui| {
                line(ui);
                ui.row().h(space(26.));
                ui.row().w_fill().gap(12).items_center().children(|ui| {
                    ui.text(error.unwrap_or("仅预览，不会触发真实工作流。"))
                        .w_fill()
                        .text_color(if error.is_some() { WARN } else { MUTED })
                        .line_clamp(2);
                    back = ui
                        .button("返回模板编辑")
                        .aria_label("结束试填")
                        .primary()
                        .w(196)
                        .disabled(ime)
                        .clicked();
                });
                ui.row().h(space(30.));
            });
        });
        back
    }

    fn sample_fields(&mut self, ui: &mut Ui<'_>, scale: f32, error: &mut Option<&'static str>) {
        let mut changed = false;
        let mut theme = ui.theme();
        theme.control_height = (46. * scale).round().max(40.);
        let compact = scale < 0.9;
        ui.with_theme(theme, |ui| {
            ui.scroll()
                .fill()
                .gap(if compact { 8 } else { 12 })
                .children(|ui| {
                    for (i, (field, value)) in self
                        .pattern
                        .fields()
                        .iter()
                        .zip(&mut self.values)
                        .enumerate()
                    {
                        let tag = if field.required {
                            "必填"
                        } else if field.default.is_some() {
                            "含默认值"
                        } else {
                            "选填"
                        };
                        ui.key(i, |ui| {
                            ui.text(format!("{}（{tag}）", field.name))
                                .font_medium()
                                .w_fill()
                                .truncate();
                            changed |= ui
                                .text_input(value.get_or_insert_with(String::new))
                                .aria_label(format!("{} · {tag}", field.name))
                                .placeholder(if field.required {
                                    "请填写"
                                } else {
                                    "可留空"
                                })
                                .max_length(4097)
                                .w_fill()
                                .changed();
                        });
                    }
                    if self.pattern.needs_input() {
                        if !self.values.is_empty() {
                            ui.row().h(if compact { 0 } else { 2 });
                        }
                        ui.row().w_fill().items_center().gap(22).children(|ui| {
                            ui.text("上一步内容").font_medium();
                            chip(ui, "测试样本", MUTED, Color::hex(0xebf0ed));
                        });
                        let sample_theme = Theme {
                            surface: WASH,
                            ..ui.theme()
                        };
                        ui.with_theme(sample_theme, |ui| {
                            changed |= ui
                                .textarea(&mut self.input)
                                .aria_label("示例内容")
                                .mono()
                                .max_length(4097)
                                .w_fill()
                                .h((89. * scale).round())
                                .changed();
                        });
                    } else if self.values.is_empty() {
                        hint(ui, "这个模板无需填写字段");
                    }
                    ui.text("此处仅使用样本，不读取真实记录。")
                        .w_fill()
                        .text_size(14)
                        .text_color(MUTED);
                });
        });
        if changed {
            self.recompute(error);
        }
        if ui.take_isolated_paste() {
            *error = Some("请直接输入，此处不读取系统剪贴板");
        }
    }
}
