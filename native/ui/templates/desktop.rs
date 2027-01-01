//! U18 and U22 use the real draft and disposable trial data. The sample
//! preview never consults the selection or the system clipboard.
use super::*;
use std::ops::Range;

#[derive(Default)]
pub(super) struct Editor {
    source: bool,
    select: Option<Range<usize>>,
    insert: Option<&'static str>,
    usage: Option<(u64, String)>,
}

pub(super) enum Action {
    Stay,
    Back,
    Save,
}

pub(super) fn in_management(ui: &Ui<'_>, w: f32) -> bool {
    let (outer, h) = ui.window_size();
    management::shows_rail(outer, h) && w < outer - 200.
}

fn style(ui: &Ui<'_>) -> Theme {
    Theme {
        font_size: 15.,
        control_height: 40.,
        border_strong: Color::hex(0xccd8d5),
        ..ui.theme()
    }
}

const TINT: Color = Color::hex(0xdbf1e9);

mod trial;
mod variables;
use variables::{inline_fits, sample_result, variables};

impl Draft {
    pub(super) fn edit_desktop(
        &mut self,
        ui: &mut Ui<'_>,
        s: &State,
        w: f32,
        ime: bool,
        error: &mut Option<&'static str>,
    ) -> Action {
        let busy = ime || s.is_saving() || s.busy();
        let compact = ui.window_size().1 < 590.;
        let mut action = Action::Stay;
        let mut changed = false;
        ui.with_theme(style(ui), |ui| {
            ui.column().fill().children(|ui| {
                ui.row()
                    .w_fill()
                    .h(38)
                    .gap(14)
                    .items_center()
                    .children(|ui| {
                        let name_style = Theme {
                            control_height: 36.,
                            font_size: 22.,
                            border: WHITE,
                            border_strong: WHITE,
                            ..ui.theme()
                        };
                        ui.with_theme(name_style, |ui| {
                            changed |= ui
                                .text_input(&mut self.name)
                                .aria_label("模板名称")
                                .placeholder("输入模板名称")
                                .w((w * 0.21).max(202.))
                                .max_length(41)
                                .changed();
                        });
                        chip(
                            ui,
                            if self.original.is_some() {
                                "新版本草稿"
                            } else {
                                "新模板草稿"
                            },
                            TEAL,
                            TINT,
                        );
                        ui.spacer();
                        let version = if let Some(v) = &self.original {
                            let rules = s.rules();
                            if self
                                .editor
                                .usage
                                .as_ref()
                                .is_none_or(|(revision, _)| *revision != rules.revision)
                            {
                                let (count, old) =
                                    rules.template_references(cliploom::rules::Pin {
                                        id: v.id,
                                        revision: v.revision,
                                    });
                                let summary = if old > 0 {
                                    format!(
                                        "当前 v{} · {old} 条规则仍固定旧版，可编辑草稿升级",
                                        v.revision
                                    )
                                } else if count > 0 {
                                    format!("已有 {count} 条规则使用 v{}", v.revision)
                                } else {
                                    format!("当前版本 v{} · 旧版本保留", v.revision)
                                };
                                self.editor.usage = Some((rules.revision, summary));
                            }
                            self.editor.usage.as_ref().unwrap().1.clone()
                        } else if s.is_saved() {
                            "仅在本机保存".into()
                        } else {
                            "仅本次有效".into()
                        };
                        ui.text(version)
                            .text_color(MUTED)
                            .text_size(14)
                            .font_medium();
                    });
                ui.row().h(if compact { 6 } else { 13 });
                changed |= self.definition(ui, w, ime, compact);
                // Shift+Enter is reserved for the source editor. Remove it
                // before the remaining buttons can process a Return.
                activation::guard(ui);
                let mut parsed = pattern::parse(&self.body);
                let rows = parsed
                    .as_ref()
                    .map(|pattern| variables(&self.body, pattern, s.session_date()))
                    .unwrap_or_default();
                ui.row().h(if compact { 6 } else { 12 });
                let widths = [(w * 0.23).round(), (w * 0.27).round(), (w * 0.18).round()];
                ui.row()
                    .h(if compact { 28 } else { 46 })
                    .w_fill()
                    .items_center()
                    .children(|ui| {
                        for (label, width) in
                            ["变量", "取值方式", "是否必填"].into_iter().zip(widths)
                        {
                            ui.text(label)
                                .text_color(MUTED)
                                .font_medium()
                                .text_size(14)
                                .w(width);
                        }
                        ui.text("本次样本")
                            .text_color(MUTED)
                            .font_medium()
                            .text_size(14);
                    });
                line(ui);
                let mut replacement = None;
                ui.scroll().fill().children(|ui| {
                    if rows.is_empty() {
                        ui.row().w_fill().h(45).items_center().children(|ui| {
                            hint(
                                ui,
                                if parsed.is_ok() {
                                    "此模板只包含固定文字"
                                } else {
                                    "可插入变量，或直接输入模板正文"
                                },
                            );
                        });
                    }
                    for row in &rows {
                        ui.key(row.raw, |ui| {
                            if let Some(value) = row.draw(ui, widths, compact, busy) {
                                replacement = Some((row.raw, value));
                            }
                        });
                    }
                });
                if let Some((from, to)) = replacement
                    && !changed
                {
                    let next = self.body.replace(from, &to);
                    self.body.zeroize();
                    self.body = next;
                    parsed = pattern::parse(&self.body);
                    changed = true;
                    ui.request_repaint();
                }
                if changed {
                    *error = None;
                }
                if ui.take_isolated_paste() {
                    *error = Some("请直接输入，此处不读取系统剪贴板");
                }
                let preview = parsed
                    .as_ref()
                    .map_err(|e| *e)
                    .and_then(|p| sample_result(p, s.session_date(), &self.body));
                let box_height = if compact { 66 } else { 86 };
                ui.column()
                    .w_fill()
                    .h(box_height)
                    .px(20)
                    .bg(WASH)
                    .rounded(10)
                    .children(|ui| {
                        ui.row().h(if compact { 5 } else { 7 });
                        ui.text("输出预览")
                            .font_medium()
                            .text_size(14)
                            .line_height(20)
                            .text_color(MUTED);
                        ui.row().h(if compact { 3 } else { 10 });
                        let (message, color) = match &preview {
                            Ok(value) if value.is_empty() => ("输出为空", MUTED),
                            Ok(value) => (value.as_str(), TEAL),
                            Err(_) if self.body.is_empty() => ("输入正文后在此预览", MUTED),
                            Err(reason) => (*reason, WARN),
                        };
                        ui.text(cards::prefix(message, 1024))
                            .w_fill()
                            .truncate()
                            .text_size(if compact { 15 } else { 17 })
                            .font_medium()
                            .text_color(color);
                    });
                ui.row().h(if compact { 9 } else { 15 });
                line(ui);
                ui.row().h(if compact { 10 } else { 14 });
                ui.row().w_fill().items_center().gap(12).children(|ui| {
                    status(
                        ui,
                        *error,
                        if s.is_saved() {
                            "样本只用于预览，不会保存进模板。"
                        } else {
                            "临时模板会在锁屏、退出或开启本机历史时清除。"
                        },
                    );
                    if ui.button("取消").ghost().disabled(ime).clicked() {
                        action = Action::Back;
                        return;
                    }
                    if ui
                        .button("用样本试填")
                        .aria_label("试填")
                        .outline()
                        .w((w * 0.174).round())
                        .disabled(ime || changed)
                        .clicked()
                    {
                        match parsed {
                            Ok(p) => {
                                *error = None;
                                self.trial = Some(Box::new(Trial::new(p, s.session_date())));
                            }
                            Err(e) => {
                                *error = Some(e);
                                ui.request_repaint();
                            }
                        }
                        return;
                    }
                    let same = self
                        .original
                        .as_ref()
                        .is_some_and(|d| d.name == self.name.trim() && d.body == self.body);
                    if ui
                        .button(if self.original.is_some() {
                            "保存为新版本"
                        } else {
                            "保存模板"
                        })
                        .aria_label("保存模板")
                        .primary()
                        .w((w * 0.197).round())
                        .disabled(busy || changed || same)
                        .clicked()
                    {
                        action = Action::Save;
                    }
                });
            });
        });
        action
    }

    fn definition(&mut self, ui: &mut Ui<'_>, w: f32, ime: bool, compact: bool) -> bool {
        let valid = pattern::parse(&self.body).is_ok();
        let can_show_tokens = valid && inline_fits(&self.body, w);
        let mut changed = false;
        ui.row()
            .w_fill()
            .h(if compact { 34 } else { 40 })
            .gap(10)
            .items_center()
            .children(|ui| {
                ui.text("模板正文").text_size(16).font_bold();
                if can_show_tokens
                    && ui
                        .button(if self.editor.source {
                            "显示变量"
                        } else {
                            "编辑正文"
                        })
                        .small()
                        .ghost()
                        .disabled(ime)
                        .clicked()
                {
                    self.editor.source = !self.editor.source;
                    ui.clear_focus();
                }
                if ui.button("写法").small().ghost().disabled(ime).clicked() {
                    self.guide = true;
                }
                ui.spacer();
                let add = ui
                    .button("＋ 插入变量")
                    .aria_label("插入变量")
                    .small()
                    .ghost()
                    .disabled(ime)
                    .response();
                ui.popover(&add).w(202).children(|ui| {
                    for (title, variable) in [
                        ("运行时填写", "{{新字段}}"),
                        ("可选字段", "{{备注?}}"),
                        ("带默认值的字段", "{{称呼=朋友}}"),
                        ("上一步内容", "{{内容}}"),
                        ("今天的日期", "{{日期}}"),
                        ("Markdown 标题", "{{链接标题|md}}"),
                        ("上一步的网址", "{{内容|url}}"),
                    ] {
                        if ui.menu_item(title).clicked() {
                            self.editor.insert = Some(variable);
                            self.editor.source = true;
                            ui.close_popover();
                        }
                    }
                });
            });
        ui.row().h(if compact { 4 } else { 9 });
        let height = if compact { 65 } else { 72 };
        if self.editor.source || !can_show_tokens {
            let enter = Shortcut::new(Key::Enter);
            if ui
                .input()
                .shortcuts
                .iter()
                .any(|s| s.key == enter.key && *s != enter && *s != enter.shift())
            {
                ui.take_key(Key::Enter);
            }
            let body = ui
                .textarea(&mut self.body)
                .w_fill()
                .h(height)
                .max_length(16 * 1024 + 1)
                .aria_label("模板正文")
                .placeholder("输入文字，或点「插入变量」加入字段")
                .response();
            changed = body.changed();
            self.editor.source |= body.focused() || changed;
            if let Some(value) = self.editor.insert.take() {
                let at = ui
                    .text_selection(&body)
                    .map_or(self.body.len()..self.body.len(), |t| t.range());
                ui.replace_text(&body, at, value);
                ui.focus(&body);
                changed = true;
            } else if let Some(range) = self.editor.select.take() {
                ui.select_text(&body, range);
                ui.focus(&body);
            }
        } else {
            ui.row()
                .w_fill()
                .h(height)
                .rounded(10)
                .px(20)
                .gap(6)
                .items_center()
                .bg(Color::hex(0xfbfcfc))
                .border(1, Color::hex(0xa5c4c0))
                .children(|ui| {
                    let mut rest = self.body.as_str();
                    while let Some((text, after)) = rest.split_once("{{") {
                        if !text.is_empty() {
                            ui.text(text).mono().text_size(20);
                        }
                        let Some((decl, end)) = after.split_once("}}") else {
                            break;
                        };
                        let name = decl.split(['?', '=', '|']).next().unwrap_or_default();
                        let label = if name == "内容" {
                            "上一步内容"
                        } else {
                            name
                        };
                        let input = matches!(name, "内容" | "日期");
                        let theme = Theme {
                            accent: if input { Color::hex(0xe7eef9) } else { TINT },
                            accent_foreground: if input { Color::hex(0x3d5cb7) } else { TEAL },
                            accent_active: Color::hex(0xc2e4dc),
                            accent_hover: Color::hex(0xd1e7e4),
                            control_height: 36.,
                            font_size: 16.,
                            ..ui.theme()
                        };
                        ui.with_theme(theme, |ui| {
                            if ui
                                .button(label)
                                .aria_label(format!("编辑变量 · {label}"))
                                .primary()
                                .w(if name == "内容" {
                                    148.
                                } else {
                                    48. + 16. * label.chars().count() as f32
                                })
                                .disabled(ime)
                                .clicked()
                            {
                                self.editor.source = true;
                                let begin = self.body.len() - after.len();
                                self.editor.select = Some(begin..begin + name.len());
                                ui.request_repaint();
                            }
                        });
                        rest = end;
                    }
                    if !rest.is_empty() {
                        ui.text(rest).mono().text_size(20);
                    }
                });
        }
        changed
    }
}
