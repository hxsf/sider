//! One invocation owns its values. Replacing a selection or leaving the form
//! also changes the private CPUI scope, so field undo cannot cross templates.
use super::{cards::prefix, *};
use cliploom::{
    model::ViewKey,
    platform::Payload,
    template::{
        catalog::Definition,
        pattern::{Field, parse},
    },
    transform::Preview,
};
use std::sync::Arc;
use zeroize::Zeroize;

const FIELD_BYTES: usize = 4 * 1024;

#[derive(Clone, Copy, Eq, PartialEq, Hash)]
struct Presented {
    request: u64,
    revision: u64,
    complete: bool,
    copy: bool,
    empty: bool,
    paste: bool,
    review: bool,
}

enum Decision {
    Cancel,
    Continue,
    Copy,
    Empty,
    Paste,
    Review,
}

pub(super) struct Fill {
    scope: u64,
    source: ViewKey,
    upstream: Option<Arc<Payload>>,
    uses_input: bool,
    rule_field: bool,
    rule_steps: Option<usize>,
    choices: Vec<Arc<Definition>>,
    labels: Vec<(usize, String)>,
    choice: usize,
    fields: Vec<Field>,
    values: Vec<Option<String>>,
    request: Option<u64>,
    presented: Option<Presented>,
    error: Option<&'static str>,
    paste_blocked: bool,
}

impl Drop for Fill {
    fn drop(&mut self) {
        self.clear_values();
    }
}

impl Fill {
    pub(super) fn tag(&self) -> u64 {
        // 3 built-ins, up to 64 user definitions and one prior revision.
        // The last tag is 131, immediately before the rules page.
        64 + self.choice as u64
    }

    fn clear_values(&mut self) {
        for value in self.values.iter_mut().flatten() {
            value.zeroize();
        }
        self.values.clear();
    }

    fn select(&mut self, s: &mut State) {
        self.clear_values();
        self.fields.clear();
        self.request = None;
        self.presented = None;
        match parse(&self.choices[self.choice].body) {
            Ok(pattern) => {
                self.uses_input = pattern.needs_input();
                self.fields = pattern.fields().to_vec();
                self.values.resize(self.fields.len(), None);
                self.update(s);
            }
            Err(error) => self.error = Some(error),
        }
    }

    fn update(&mut self, s: &mut State) {
        self.presented = None;
        self.request = None;
        self.paste_blocked = false;
        if self.values.iter().flatten().any(|v| v.len() > FIELD_BYTES) {
            s.cancel_template();
            self.error = Some("单个字段不能超过 4 KiB，请缩短后重试");
            return;
        }
        let template = &self.choices[self.choice];
        self.error = s
            .try_template(template.id, template.revision, &self.values)
            .err();
        if self.error.is_none() && s.trying_template() {
            self.request = s.preview().map(|p| p.request);
        }
    }

    fn result<'a>(&self, s: &'a State) -> Option<&'a Preview> {
        s.preview().filter(|p| {
            s.trying_template()
                && self.error.is_none()
                && self.request == Some(p.request)
                && s.selected.ready() == Some(p.view)
        })
    }

    fn inputs(&mut self, ui: &mut Ui<'_>, ime: bool, narrow: bool) -> bool {
        let mut changed = false;
        if self.fields.is_empty() {
            ui.text("无需填写").font_medium();
            hint(ui, "直接核对本次结果");
        }
        let inline = narrow && self.fields.len() > 1;
        let template = &self.choices[self.choice];
        let link = template.id == 0 && template.revision == 1;
        for (i, (field, value)) in self.fields.iter().zip(&mut self.values).enumerate() {
            ui.key(i, |ui| {
                let group = if inline {
                    ui.row().h(36).items_center()
                } else {
                    ui.column()
                };
                group.w_fill().gap(6).children(|ui| {
                    let mut reset = false;
                    let caption = ui.row().h(28).gap(6).items_center();
                    let caption = if inline {
                        caption.w(if field.default.is_some() { 182 } else { 96 })
                    } else {
                        caption.w_fill()
                    };
                    caption.children(|ui| {
                        ui.text(&field.name).font_medium().w_fill().truncate();
                        if field.required {
                            ui.text("必填").text_size(13).text_color(WARN);
                        } else if field.default.is_some() {
                            let (kind, action) = match value {
                                None => ("默认值", "留空"),
                                Some(v) if v.is_empty() => ("已留空", "恢复默认"),
                                Some(_) => ("选填", "恢复默认"),
                            };
                            hint(ui, kind);
                            reset = ui
                                .button(action)
                                .small()
                                .ghost()
                                .aria_label(format!("{} · {action}", field.name))
                                .disabled(ime)
                                .clicked();
                        } else {
                            hint(ui, "选填");
                        }
                    });
                    if reset {
                        if let Some(mut old) = value.take() {
                            old.zeroize();
                        } else {
                            *value = Some(String::new());
                        }
                        ui.clear_focus();
                        changed = true;
                    }
                    let placeholder = match (field.default.as_deref(), value.is_some()) {
                        (Some(default), false) => prefix(default, 128),
                        (Some(_), true) => "已留空",
                        _ if field.required => "请输入内容",
                        _ => "选填",
                    };
                    // A placeholder is not an input value. Typing and then
                    // deleting text deliberately produces Some("").
                    let mut empty = String::new();
                    let using_default = field.default.is_some() && value.is_none();
                    let input = ui
                        .text_input(value.as_mut().unwrap_or(&mut empty))
                        .aria_label(&field.name)
                        .aria_description(if link && field.name == "标题" {
                            "链接标题，必填"
                        } else if field.required {
                            "必填"
                        } else if using_default {
                            "选填，使用默认值"
                        } else {
                            "选填"
                        })
                        .placeholder(placeholder)
                        .max_length(FIELD_BYTES + 1)
                        .w_fill();
                    let input = if inline { input.small() } else { input };
                    let response = if i == 0 { input.autofocus() } else { input }.response();
                    if response.changed() {
                        if value.is_none() {
                            *value = Some(empty);
                        }
                        changed = true;
                    }
                });
            });
        }
        changed
    }

    fn preview(&self, ui: &mut Ui<'_>, s: &State) {
        let tiny = ui.window_size().0 < 640. && ui.window_size().1 < 352.;
        let result = self.result(s);
        let text = result.filter(|p| p.ready()).and_then(|p| p.result.as_ref());
        ui.row()
            .w_fill()
            .h(if tiny { 19 } else { 28 })
            .items_center()
            .gap(8)
            .children(|ui| {
                ui.text("结果预览").text_color(TEAL).font_semibold();
                if let Some(n) = self.rule_steps {
                    hint(ui, format!("规则带入 {n} 步"));
                }
                ui.spacer();
                if let Some(data) = text {
                    hint(ui, format!("{} 字节", data.text.len()));
                }
            });
        let error = result.and_then(|p| p.error.as_deref()).or(self.error);
        let unfilled = self
            .fields
            .iter()
            .zip(&self.values)
            .any(|(field, value)| field.required && value.is_none());
        if unfilled && self.error.is_none() {
            hint(ui, "填写必填项后即可预览");
        } else if let Some(error) = error {
            ui.text(error).text_color(WARN).w_fill();
        } else if let Some(data) = text {
            let shown = prefix(&data.text, 16 * 1024);
            if shown.len() < data.text.len() {
                ui.text("仅预览前 16 KiB · 应用时使用全文")
                    .text_size(13)
                    .text_color(WARN)
                    .w_fill();
            }
            ui.text(shown)
                .text_size(if tiny { 13 } else { 15 })
                .line_height(if tiny { 18 } else { 22 })
                .w_fill();
        } else if result.is_some_and(|p| p.pending) {
            hint(ui, "正在生成预览…");
        } else {
            hint(ui, "请填写必填项并核对结果");
        }
    }
}

impl Panel {
    pub(super) fn open_fill(&mut self, ui: &mut Ui<'_>, s: &mut State) {
        if self.fill.is_some() || s.busy() || s.demo || s.editing_copy() || s.trying_template() {
            return;
        }
        let Some(source) = s
            .preview()
            .filter(|p| (p.ready() || p.missing.is_some()) && s.selected.ready() == Some(p.view))
            .map(|p| p.view)
        else {
            return;
        };
        let mut choices = s.template_choices();
        if choices.is_empty() {
            s.message = Some("暂无可用模板");
            return;
        }
        choices.sort_by_key(|d| d.id != 0);
        let preferred = s
            .manual_template_pin()
            .and_then(|pin| {
                choices
                    .iter()
                    .position(|d| d.id == pin.id && d.revision == pin.revision)
            })
            .filter(|_| s.preview().is_some_and(|p| p.missing.is_none()));
        let labels = choices
            .iter()
            .enumerate()
            .map(|(index, d)| {
                let label = if let Some(latest) = s.templates().latest(d.id)
                    && d.revision < latest.revision
                {
                    format!(
                        "已固定 v{} · 当前 v{} · {}",
                        d.revision, latest.revision, d.name
                    )
                } else if preferred == Some(index) {
                    format!("手动套用 · {} · v{}", d.name, d.revision)
                } else if d.id == 0 {
                    format!("{} · 内置 v{}", d.name, d.revision)
                } else {
                    format!("{} · v{}", d.name, d.revision)
                };
                (index, label)
            })
            .collect();
        let mut page = Fill {
            scope: s.scope,
            source,
            upstream: s
                .preview()
                .filter(|p| p.ready())
                .and_then(|p| p.result.clone()),
            uses_input: false,
            rule_field: s.preview().is_some_and(|p| p.missing.is_some()),
            rule_steps: s.preview().and_then(Preview::verified_rule_steps),
            choices,
            labels,
            choice: preferred.unwrap_or(0),
            fields: Vec::new(),
            values: Vec::new(),
            request: None,
            presented: None,
            error: None,
            paste_blocked: false,
        };
        self.field = None;
        self.editing = false;
        self.presented_action = None;
        s.cancel_field_paste();
        ui.clear_focus();
        page.select(s);
        self.fill = Some(page);
        ui.request_repaint();
        s.wake();
    }

    pub(super) fn filling(&self, s: &State) -> bool {
        self.fill.as_ref().is_some_and(|page| {
            s.visible
                && !s.quit
                && !s.demo
                && s.screen == Screen::Preview
                && page.scope == s.scope
                && s.preview().is_some_and(|p| {
                    p.view.session == page.source.session
                        && p.view.entry == page.source.entry
                        && s.selected.ready() == Some(p.view)
                        && page
                            .request
                            .is_none_or(|request| s.trying_template() && request == p.request)
                })
        })
    }

    pub(super) fn cancel_fill(&mut self, ui: &mut Ui<'_>, s: &mut State) {
        if let Some(page) = self.fill.take() {
            if page.scope == s.scope && s.trying_template() {
                s.cancel_template();
            }
            self.editing = false;
            self.presented_action = None;
            ui.clear_focus();
            ui.request_repaint();
            s.wake();
        }
    }

    pub(super) fn draw_fill(&mut self, ui: &mut Ui<'_>, s: &mut State, w: f32, ime: bool) {
        if !self.filling(s) {
            self.cancel_fill(ui, s);
            return;
        }
        let Some(page) = &mut self.fill else { return };
        if ime {
            ui.take_key(Key::Enter);
            ui.take_key(Key::Space);
        }

        let h = ui.window_size().1;
        let large = w >= 840. && h >= 415.;
        let padding = if large {
            0
        } else if h < 352. {
            10
        } else {
            12
        };
        let decision = ui
            .column()
            .fill()
            .p(padding)
            .gap(if large { 0 } else { 8 })
            .children(|ui| {
                let changed = if large {
                    page.wide_form(ui, s, w, ime)?
                } else {
                    page.compact_form(ui, s, w, ime)?
                };
                if ui.take_isolated_paste() {
                    page.paste_blocked = true;
                }
                page.decide(ui, s, w, large, ime || changed)
            });
        let Some(decision) = decision else { return };
        if matches!(decision, Decision::Cancel) {
            self.cancel_fill(ui, s);
            return;
        }
        let previous = page.result(s).and_then(|p| p.result.clone());
        match s.confirm_template() {
            Ok(()) => {
                self.fill = None;
                self.actions_scope = Some(s.scope);
                self.presented_action = None;
                self.editing = false;
                ui.clear_focus();
                // Confirming a fill issues a new view key. An explicit output
                // button may use it only for the exact same rendered value.
                if let Some(value) = previous
                    && let Some(p) = s.preview()
                    && p.ready()
                    && p.result
                        .as_ref()
                        .is_some_and(|now| Arc::ptr_eq(now, &value))
                    && s.selected.ready() == Some(p.view)
                {
                    match decision {
                        Decision::Continue | Decision::Cancel => (),
                        Decision::Copy => Self::submit(s, Intent::Copy),
                        Decision::Empty => {
                            if let Err(e) = s.copy_to_empty(p.view) {
                                s.message = Some(e.message())
                            }
                        }
                        Decision::Paste => Self::submit(s, Intent::Paste),
                        Decision::Review => s.review_paste(),
                    }
                }
            }
            Err(error) => {
                page.presented = None;
                page.error = Some(error);
            }
        }
        ui.request_repaint();
        s.wake();
    }
}

impl Fill {
    fn compact_form(&mut self, ui: &mut Ui<'_>, s: &mut State, w: f32, ime: bool) -> Option<bool> {
        let narrow = w < 640.;
        let mut switched = false;
        ui.row()
            .w_fill()
            .h(38)
            .items_center()
            .gap(10)
            .children(|ui| {
                ui.text("套用模板").text_size(18).font_semibold();
                switched = ui
                    .select(&mut self.choice, &self.labels)
                    .w_fill()
                    .aria_label("选择模板")
                    .disabled(ime || self.rule_field)
                    .changed();
            });
        if switched {
            ui.clear_focus();
            self.select(s);
            ui.request_repaint();
            s.wake();
            return None;
        }

        let mut changed = false;
        let body = if narrow { ui.column() } else { ui.row() };
        body.fill().gap(10).children(|ui| {
            let form = ui
                .scroll()
                .bg(WHITE)
                .rounded(12)
                .border(1, STROKE)
                .p(10)
                .gap(6);
            let form = if narrow {
                form.w_fill().h(102)
            } else {
                form.w((w * 0.4).clamp(272., 420.)).h_fill()
            };
            form.children(|ui| {
                changed = self.inputs(ui, ime, narrow);
                if !narrow
                    && self.uses_input
                    && self.fields.len() <= 1
                    && let Some(data) = &self.upstream
                {
                    hint(ui, "上一步内容");
                    ui.text(prefix(&data.text, 1024))
                        .mono()
                        .text_size(13)
                        .line_height(18)
                        .text_color(MUTED)
                        .w_fill();
                }
            });
            if changed {
                self.update(s);
                ui.request_repaint();
            }
            ui.key(("template-result", self.request), |ui| {
                let tiny = narrow && ui.window_size().1 < 352.;
                ui.scroll()
                    .fill()
                    .bg(WHITE)
                    .rounded(12)
                    .border(1, STROKE)
                    .p(if tiny { 6 } else { 10 })
                    .gap(if tiny { 3 } else { 6 })
                    .children(|ui| self.preview(ui, s));
            });
        });
        Some(changed)
    }

    fn wide_form(&mut self, ui: &mut Ui<'_>, s: &mut State, w: f32, ime: bool) -> Option<bool> {
        let tall = ui.window_size().1 >= 512.;
        let label = if self.rule_field {
            "规则带入    /    补填必填项".to_string()
        } else if let Some(steps) = self.rule_steps {
            format!("规则带入 {steps} 步    /    手动追加")
        } else {
            "来源为本次处理结果".to_string()
        };
        ui.row()
            .h(if tall { 64 } else { 52 })
            .w_fill()
            .px(22)
            .items_center()
            .gap(10)
            .children(|ui| {
                ui.image(logo()).size(30, 30);
                ui.text("套用模板").font_bold().text_size(19);
                ui.row().w_fill().h(32).drag_window();
                ui.text(label).text_size(14).text_color(MUTED);
            });
        line(ui);
        let margin = if tall { 34 } else { 22 };
        let mut switched = false;
        let mut changed = false;
        ui.row()
            .fill()
            .py(if tall { 21 } else { 12 })
            .children(|ui| {
                ui.column()
                    .w((w * 0.469).floor())
                    .h_fill()
                    .px(margin)
                    .gap(if tall { 16 } else { 9 })
                    .children(|ui| {
                        let mut theme = ui.theme();
                        theme.font_size = if tall { 20. } else { 17. };
                        theme.control_height = if tall { 42. } else { 36. };
                        ui.with_theme(theme, |ui| {
                            switched = ui
                                .select(&mut self.choice, &self.labels)
                                .w_fill()
                                .aria_label("选择模板")
                                .disabled(ime || self.rule_field)
                                .changed();
                        });
                        if switched {
                            return;
                        }
                        ui.scroll()
                            .fill()
                            .gap(if tall { 14 } else { 9 })
                            .children(|ui| {
                                changed = self.inputs(ui, ime, false);
                                if self.uses_input {
                                    ui.row().w_fill().gap(13).items_center().children(|ui| {
                                        ui.text("内容").font_semibold().text_size(15);
                                        chip(ui, "沿用上一步", TEAL, PALE);
                                    });
                                    if let Some(upstream) = &self.upstream {
                                        ui.column()
                                            .w_fill()
                                            .rounded(9)
                                            .border(1, STROKE)
                                            .p(16)
                                            .bg(WASH)
                                            .children(|ui| {
                                                let shown = prefix(&upstream.text, 4096);
                                                ui.text(shown)
                                                    .w_fill()
                                                    .mono()
                                                    .line_height(24)
                                                    .text_size(15);
                                                if shown.len() < upstream.text.len() {
                                                    hint(ui, "仅展示前 4 KiB");
                                                }
                                            });
                                    } else {
                                        ui.text("由规则提供上一步内容，补齐字段后核对完整结果。")
                                            .text_color(MUTED)
                                            .w_fill();
                                    }
                                }
                                ui.text(if self.rule_field {
                                    "取消后回到待填状态。"
                                } else {
                                    "取消会清除本次填写的内容。"
                                })
                                .text_size(14)
                                .text_color(MUTED)
                                .w_fill();
                            });
                    });
                if switched {
                    return;
                }
                if changed {
                    self.update(s);
                    ui.request_repaint();
                }
                ui.column().w(1).h_fill().bg(STROKE);
                ui.column()
                    .fill()
                    .px(margin)
                    .gap(if tall { 18 } else { 10 })
                    .children(|ui| {
                        let result = self.result(s);
                        let complete = result.is_some_and(Preview::ready);
                        ui.row().w_fill().h(42).items_center().children(|ui| {
                            ui.text("实时预览")
                                .font_bold()
                                .text_size(if tall { 21 } else { 18 });
                            ui.spacer();
                            let pending = result.is_some_and(|p| p.pending);
                            let state = if pending {
                                "生成中"
                            } else if complete {
                                "字段齐全"
                            } else if s.next_rule_field() {
                                "还有待填项"
                            } else {
                                "待填写"
                            };
                            chip(
                                ui,
                                state,
                                if complete { TEAL } else { MUTED },
                                if complete { PALE } else { WASH },
                            );
                        });
                        ui.key(("filled", self.request), |ui| {
                            ui.scroll()
                                .fill()
                                .bg(Color::hex(0xeff6f2))
                                .rounded(13)
                                .p(if tall { 23 } else { 16 })
                                .gap(if tall { 17 } else { 11 })
                                .children(|ui| {
                                    if let Some(value) =
                                        result.filter(|p| p.ready()).and_then(|p| p.result.as_ref())
                                    {
                                        let shown = prefix(&value.text, 16 * 1024);
                                        ui.text(shown)
                                            .w_fill()
                                            .text_size(16)
                                            .line_height(24)
                                            .text_color(TEAL);
                                        if value.text.len() > shown.len() {
                                            ui.text("仅预览前 16 KiB，操作使用全文。")
                                                .text_color(WARN)
                                                .w_fill();
                                        } else {
                                            let definition = &self.choices[self.choice];
                                            let note = if definition.id == 0
                                                && definition.revision == 1
                                                && !self.rule_field
                                            {
                                                "输出为 Markdown 源文本。"
                                            } else {
                                                "预览与复制内容一致。"
                                            };
                                            ui.text(note).w_fill().text_color(MUTED).text_size(14);
                                        }
                                    } else if s.next_rule_field() {
                                        ui.text("还有未填写的步骤，点「继续处理」回到动作页。")
                                            .w_fill()
                                            .text_color(WARN);
                                    } else if result.is_some_and(|p| p.pending) {
                                        hint(ui, "正在生成预览…");
                                    } else {
                                        let missing = self
                                            .fields
                                            .iter()
                                            .zip(&self.values)
                                            .any(|(field, v)| field.required && v.is_none());
                                        let error = self
                                            .error
                                            .or_else(|| result.and_then(|p| p.error.as_deref()));
                                        let note = if missing && self.error.is_none() {
                                            "请填写必填项并核对结果"
                                        } else {
                                            error.unwrap_or("请先核对输入内容")
                                        };
                                        ui.text(note).w_fill().text_color(if missing {
                                            MUTED
                                        } else {
                                            WARN
                                        });
                                    }
                                    line(ui);
                                    ui.row().w_fill().gap(16).items_center().children(|ui| {
                                        hint(ui, "目标");
                                        ui.text(s.target_name().map_or_else(
                                            || "仅复制".into(),
                                            |name| cards::app_caption(name, 32),
                                        ))
                                        .font_medium()
                                        .w_fill()
                                        .truncate()
                                        .text_color(MUTED);
                                    });
                                });
                        });
                        let warning = if self.paste_blocked {
                            "请直接输入，此处不读取系统剪贴板。"
                        } else {
                            "本次填写值不会自动写入模板或规则。"
                        };
                        ui.text(warning).text_size(14).text_color(MUTED).w_fill();
                    });
            });
        if switched {
            ui.clear_focus();
            self.select(s);
            ui.request_repaint();
            s.wake();
            return None;
        }
        Some(changed)
    }

    fn decide(
        &mut self,
        ui: &mut Ui<'_>,
        s: &State,
        w: f32,
        large: bool,
        blocked: bool,
    ) -> Option<Decision> {
        let ready = self
            .result(s)
            .filter(|p| p.ready() || s.next_rule_field())
            .map(|p| Presented {
                request: p.request,
                revision: p.view.revision,
                complete: p.ready(),
                copy: s.anchor_ready() && !s.destination_pending(),
                empty: s.may_fill_empty() && !s.destination_pending(),
                paste: s.target_available() && !s.updating_rules(),
                review: s.paste_review_required(),
            });
        let seen = self.presented == ready;
        self.presented = ready;
        let enabled = !blocked && !s.busy() && ready.is_some();
        let complete = enabled && ready.is_some_and(|r| r.complete) && ui.window_focused();
        let narrow = w < 600.;
        let tall = large && ui.window_size().1 >= 512.;
        let left = if large { if tall { 34 } else { 22 } } else { 0 };
        let mut decision = None;
        if large {
            ui.row().w_fill().px(left).children(line);
        }
        ui.row()
            .w_fill()
            .px(left)
            .h(if tall {
                94
            } else if large {
                70
            } else {
                40
            })
            .gap(if narrow { 5 } else { 12 })
            .items_center()
            .children(|ui| {
                let cancel = ui.button("取消").outline().disabled(blocked);
                if (if large {
                    cancel.w(105)
                } else if narrow {
                    cancel.small()
                } else {
                    cancel
                })
                .clicked()
                {
                    decision = Some(Decision::Cancel);
                    return;
                }
                if !large && !narrow {
                    ui.text(if self.paste_blocked {
                        "请直接输入，不读系统剪贴板"
                    } else {
                        "仅本次填写"
                    })
                    .text_color(MUTED)
                    .w_fill()
                    .truncate()
                    .text_size(13);
                } else {
                    ui.spacer();
                }
                ui.key(("template-choice", ready), |ui| {
                    let note = if self.rule_field {
                        "补齐这一步并返回处理预览，不复制或粘贴"
                    } else {
                        "仅追加这一步，不复制或粘贴"
                    };
                    let apply = ui
                        .button("继续处理")
                        .aria_description(note)
                        .tooltip(note)
                        .outline()
                        .disabled(!enabled);
                    if (if large {
                        apply.w(164)
                    } else if narrow {
                        apply.small()
                    } else {
                        apply
                    })
                    .clicked()
                    {
                        decision = Some(Decision::Continue);
                        return;
                    }
                    if s.next_rule_field() || s.destination_pending() {
                        return;
                    }
                    let empty = s.may_fill_empty();
                    let copy_label = if empty {
                        "替换剪贴板并复制"
                    } else {
                        "复制到剪贴板"
                    };
                    let note = if empty {
                        "仅在剪贴板仍为空时复制完整结果的纯文本，不发送粘贴按键"
                    } else {
                        "复制本次完整结果的纯文本，不发送粘贴按键"
                    };
                    let copy = ui
                        .button(copy_label)
                        .aria_description(note)
                        .tooltip(note)
                        .disabled(!complete || !(empty || s.anchor_ready()));
                    let can_paste = s.target_available() && !empty;
                    let copy = if can_paste {
                        copy.outline()
                    } else {
                        copy.primary()
                    };
                    if (if large {
                        copy.w(170)
                    } else if narrow {
                        copy.small()
                    } else {
                        copy
                    })
                    .clicked()
                    {
                        decision = Some(if empty {
                            Decision::Empty
                        } else {
                            Decision::Copy
                        });
                        return;
                    }
                    if can_paste {
                        let review = s.paste_review_required();
                        let target = s.target_name().unwrap_or("原窗口");
                        let name = |limit| {
                            if review {
                                "预览粘贴规则".to_owned()
                            } else {
                                format!("粘贴至 {}", cards::app_caption(target, limit))
                            }
                        };
                        let label = name(if large || w >= 720. { 9 } else { 5 });
                        let full = name(80);
                        let short = if review { "预览规则" } else { "粘贴" };
                        let paste = ui
                            .button(if narrow { short } else { label.as_str() })
                            .aria_label(&full)
                            .tooltip(&full)
                            .primary()
                            .disabled(!complete || !s.anchor_ready() || s.updating_rules());
                        if (if large {
                            paste.w(204)
                        } else if narrow {
                            paste.small()
                        } else {
                            paste
                        })
                        .clicked()
                        {
                            decision = Some(if review {
                                Decision::Review
                            } else {
                                Decision::Paste
                            });
                        }
                    }
                });
            });
        match decision {
            Some(Decision::Cancel) => decision,
            _ if enabled && seen => decision,
            _ => None,
        }
    }
}
