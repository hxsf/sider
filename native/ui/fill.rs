//! One invocation owns its values. Replacing a selection or leaving the form
//! also changes the private CPUI scope, so field undo cannot cross templates.
use super::{cards::prefix, *};
use cliploom::{
    model::ViewKey,
    template::{
        catalog::Definition,
        pattern::{Field, parse},
    },
    transform::Preview,
};
use std::sync::Arc;
use zeroize::Zeroize;

const FIELD_BYTES: usize = 4 * 1024;

pub(super) struct Fill {
    scope: u64,
    source: ViewKey,
    choices: Vec<Arc<Definition>>,
    labels: Vec<(usize, String)>,
    choice: usize,
    fields: Vec<Field>,
    values: Vec<Option<String>>,
    request: Option<u64>,
    presented: Option<u64>,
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
        // 3 built-ins, up to 64 user definitions. Keep this range distinct
        // from both the definition editor and the library loading screen.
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
                    let input = ui
                        .text_input(value.as_mut().unwrap_or(&mut empty))
                        .aria_label(&field.name)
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
        let result = self.result(s);
        let text = result.filter(|p| p.ready()).and_then(|p| p.result.as_ref());
        ui.row()
            .w_fill()
            .h(28)
            .items_center()
            .gap(8)
            .children(|ui| {
                ui.text("结果预览").text_color(TEAL).font_semibold();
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
            ui.text(shown).text_size(15).line_height(22).w_fill();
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
        let labels = choices
            .iter()
            .enumerate()
            .map(|(index, d)| {
                let label = if d.id == 0 {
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
            choices,
            labels,
            choice: 0,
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
                    .select(&mut page.choice, &page.labels)
                    .w_fill()
                    .aria_label("选择模板")
                    .disabled(ime)
                    .changed();
            });
        if switched {
            ui.clear_focus();
            page.select(s);
            ui.request_repaint();
            s.wake();
            return;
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
            form.children(|ui| changed = page.inputs(ui, ime, narrow));
            if changed {
                page.update(s);
                ui.request_repaint();
            }
            ui.key(("template-result", page.request), |ui| {
                ui.scroll()
                    .fill()
                    .bg(WHITE)
                    .rounded(12)
                    .border(1, STROKE)
                    .p(10)
                    .gap(6)
                    .children(|ui| page.preview(ui, s));
            });
        });
        if ui.take_isolated_paste() {
            page.paste_blocked = true;
        }
        let ready = page
            .result(s)
            .filter(|p| p.ready() || s.next_rule_field())
            .map(|p| p.request);
        let enabled = !changed && !ime && !s.busy() && ready.is_some();
        let mut cancel = false;
        let mut confirm = false;
        ui.row()
            .w_fill()
            .h(40)
            .items_center()
            .gap(10)
            .children(|ui| {
                ui.text(if page.paste_blocked {
                    if narrow {
                        "请直接输入"
                    } else {
                        "请直接输入，此处不读取系统剪贴板"
                    }
                } else if narrow {
                    "仅本次填写"
                } else {
                    "仅本次使用，应用模板不会复制或粘贴"
                })
                .w_fill()
                .truncate()
                .text_size(13)
                .text_color(MUTED);
                cancel = ui.button("取消").outline().disabled(ime).clicked();
                confirm = ui.key(("accept-template", ready), |ui| {
                    ui.button("应用模板").primary().disabled(!enabled).clicked()
                });
            });

        // A queued press from an earlier result cannot confirm the output
        // that has only just become ready in this pass.
        let seen = page.presented == ready;
        page.presented = ready;
        if cancel {
            self.cancel_fill(ui, s);
        } else if confirm && enabled && seen {
            match s.confirm_template() {
                Ok(()) => {
                    self.fill = None;
                    self.actions_scope = Some(s.scope);
                    self.presented_action = None;
                    self.editing = false;
                    ui.clear_focus();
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
}
