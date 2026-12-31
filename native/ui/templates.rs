//! Template definitions and isolated examples never share an input scope.
//! Only a deliberate Save can send the name and source to the session.
use super::*;
use cliploom::template::{
    catalog::{Catalog, Change, Definition},
    pattern::{self, Pattern},
};
use std::sync::Arc;
use zeroize::Zeroize;

mod desktop;
const SAMPLE: &str = "https://example.com/guide?id=42#install";

pub(super) struct Manager {
    scope: u64,
    local: bool,
    page: Page,
    pending: Option<Catalog>,
    error: Option<&'static str>,
    notice: Option<&'static str>,
}

enum Page {
    Index,
    Edit(Draft),
    Delete(Arc<Definition>),
}

#[derive(Default)]
struct Draft {
    original: Option<Arc<Definition>>,
    name: String,
    body: String,
    guide: bool,
    trial: Option<Box<Trial>>,
    editor: desktop::Editor,
}

impl Drop for Draft {
    fn drop(&mut self) {
        self.name.zeroize();
        self.body.zeroize();
    }
}

impl Panel {
    pub(super) fn open_templates(&mut self, ui: &mut Ui<'_>, s: &mut State) {
        if self.templates.is_some() || !available(s) || s.busy() {
            return;
        }
        s.release_target();
        self.templates = Some(Manager {
            scope: s.scope,
            local: s.is_saved(),
            page: Page::Index,
            pending: None,
            error: None,
            notice: None,
        });
        self.template_transition(ui, s);
    }

    pub(super) fn managing_templates(&self, s: &State) -> bool {
        self.templates
            .as_ref()
            .is_some_and(|m| m.scope == s.scope && m.local == s.is_saved() && available(s))
    }

    pub(super) fn template_tag(&self) -> u64 {
        match self.templates.as_ref() {
            None => 0,
            Some(m) if m.pending.is_some() => 45,
            Some(m) => match &m.page {
                Page::Index => 40,
                Page::Edit(d) if d.trial.is_some() => 42,
                Page::Edit(d) if d.guide => 43,
                Page::Edit(_) => 41,
                Page::Delete(_) => 44,
            },
        }
    }

    fn template_transition(&mut self, ui: &mut Ui<'_>, s: &mut State) {
        self.field = None;
        self.editing = false;
        s.cancel_field_paste();
        ui.clear_focus();
        ui.request_repaint();
        s.wake();
    }

    pub(super) fn back_templates(&mut self, ui: &mut Ui<'_>, s: &mut State) {
        if let Some(m) = &mut self.templates {
            m.error = None;
            // Leaving while a transaction is in flight abandons only its UI.
            m.pending = None;
            match &mut m.page {
                Page::Index => self.templates = None,
                Page::Edit(d) if d.trial.is_some() || d.guide => {
                    d.trial = None;
                    d.guide = false;
                }
                _ => m.page = Page::Index,
            }
        }
        self.template_transition(ui, s);
    }

    pub(super) fn draw_templates(&mut self, ui: &mut Ui<'_>, s: &mut State, w: f32, ime: bool) {
        let tag = self.template_tag();
        if !self.managing_templates(s) {
            self.templates = None;
            self.template_transition(ui, s);
            return;
        }
        if ime {
            ui.take_key(Key::Enter);
            ui.take_key(Key::Space);
        }
        let Some(m) = &mut self.templates else { return };
        if m.draw(ui, s, w, ime) {
            self.back_templates(ui, s);
        } else if self.template_tag() != tag {
            self.template_transition(ui, s);
        }
    }
}

fn available(s: &State) -> bool {
    s.visible && !s.quit && s.screen == Screen::Settings && !s.demo && !s.library_blocked()
}

impl Manager {
    fn draw(&mut self, ui: &mut Ui<'_>, s: &mut State, w: f32, ime: bool) -> bool {
        if self.pending.is_some() {
            if !s.is_saving() {
                self.settle(s);
                return false;
            }
            ui.spacer();
            ui.text("正在保存模板到本机…").font_semibold();
            ui.spacer();
            return ui.button("返回模板列表").outline().small().clicked();
        }
        let busy = ime || s.busy() || s.is_saving();
        let mut back = false;
        let change = match &mut self.page {
            Page::Index => return self.index(ui, s, w, busy),
            Page::Edit(d) if d.trial.is_some() || d.guide => {
                return d.inspect(ui, w, ime, &mut self.error);
            }
            Page::Edit(d) if desktop::in_management(ui, w) => {
                match d.edit_desktop(ui, s, w, ime, &mut self.error) {
                    desktop::Action::Back => {
                        back = true;
                        None
                    }
                    desktop::Action::Save => Some(d.change()),
                    desktop::Action::Stay => None,
                }
            }
            Page::Edit(d) => {
                let mut change = None;
                let title = d.original.as_ref().map_or_else(
                    || "新建模板".to_owned(),
                    |v| format!("修改模板 · v{}", v.revision),
                );
                heading(
                    ui,
                    &title,
                    if self.local {
                        "本机保存"
                    } else {
                        "仅本次"
                    },
                );
                d.inputs(ui, w, &mut self.error);
                // The global guard lets Shift+Enter reach the textarea only.
                // Never turn a modified Return into a button activation.
                activation::guard(ui);
                let note = if d.original.is_some() {
                    "保存会新增版本，旧版本保持不变"
                } else if self.local {
                    "仅保存名称和模板正文"
                } else {
                    "锁屏、退出或开启本机历史时清除"
                };
                if w < 670. {
                    status(ui, self.error, note);
                }
                ui.row()
                    .w_fill()
                    .h(36)
                    .gap(8)
                    .items_center()
                    .children(|ui| {
                        if w < 670. {
                            d.guide = ui.button("写法").small().ghost().disabled(ime).clicked();
                            ui.spacer();
                        } else {
                            status(ui, self.error, note);
                        }
                        back = ui.button("取消").outline().small().disabled(ime).clicked();
                        if ui.button("试填").outline().small().disabled(ime).clicked() {
                            match pattern::parse(&d.body) {
                                Ok(p) => {
                                    self.error = None;
                                    d.trial = Some(Box::new(Trial::new(p, s.session_date())));
                                }
                                Err(e) => {
                                    self.error = Some(e);
                                    ui.request_repaint();
                                }
                            }
                        }
                        let same = d
                            .original
                            .as_ref()
                            .is_some_and(|v| v.name == d.name.trim() && v.body == d.body);
                        if ui
                            .button("保存模板")
                            .small()
                            .primary()
                            .disabled(busy || same)
                            .clicked()
                        {
                            change = Some(d.change());
                        }
                    });
                change
            }
            Page::Delete(d) => {
                let mut change = None;
                heading(ui, "删除模板？", &format!("v{}", d.revision));
                ui.scroll()
                    .fill()
                    .rounded(12)
                    .bg(WHITE)
                    .p(14)
                    .gap(10)
                    .children(|ui| {
                        ui.text(&d.name).w_fill().font_semibold().text_size(16);
                        ui.text("将同时删除这个模板的全部版本，无法撤销。仍有规则引用时不能删除。")
                            .w_fill();
                        if let Some(e) = self.error {
                            ui.text(e).w_fill().text_color(WARN);
                        }
                    });
                ui.row()
                    .w_fill()
                    .gap(8)
                    .h(36)
                    .items_center()
                    .children(|ui| {
                        ui.spacer();
                        back = ui.button("取消").small().outline().disabled(ime).clicked();
                        if ui
                            .button("确认删除")
                            .small()
                            .danger()
                            .disabled(busy)
                            .clicked()
                        {
                            change = Some(Change::Delete {
                                id: d.id,
                                expected: d.revision,
                            });
                        }
                    });
                change
            }
        };
        if !back
            && !busy
            && let Some(change) = change
        {
            self.submit(s, change);
            ui.request_repaint();
        }
        back
    }

    fn index(&mut self, ui: &mut Ui<'_>, s: &State, w: f32, busy: bool) -> bool {
        let mut back = false;
        let mut choices = s.template_choices();
        let total = choices.iter().filter(|d| d.id != 0).count();
        let full = total >= 64;
        let mut next = None;
        ui.row()
            .w_fill()
            .h(34)
            .items_center()
            .gap(8)
            .children(|ui| {
                back = icon_btn(ui, I::ArrowLeft, "返回偏好设置");
                ui.text("管理模板").font_semibold().text_size(18);
                if w >= 480. {
                    hint(ui, format!("自建 {total} / 64"));
                }
                ui.row().w_fill().h(30).drag_window();
                if ui
                    .button("新建模板")
                    .primary()
                    .small()
                    .disabled(busy || full)
                    .clicked()
                {
                    next = Some(Page::Edit(Draft::default()));
                }
            });
        // Custom records stay reachable at the top on a short panel.
        choices.sort_by_key(|d| d.id == 0);
        ui.scroll()
            .fill()
            .p(10)
            .gap(7)
            .rounded(12)
            .border(1, STROKE)
            .bg(WHITE)
            .children(|ui| {
                for d in &choices {
                    ui.key((d.id, d.revision), |ui| {
                        if let Some(page) = row(ui, d, &choices, busy, full) {
                            next = Some(page);
                        }
                    });
                }
            });
        let note = if s.is_saving() {
            "正在保存到本机…"
        } else if let Some(note) = self.notice {
            note
        } else if full {
            "已达 64 个自建模板上限，删除后可继续新建。"
        } else if self.local {
            "自建模板保存在本机。预设可另建副本后修改。"
        } else {
            "临时模板会在锁屏、退出或开启本机历史时清除。"
        };
        status(ui, None, note);
        if let Some(next) = next {
            self.page = next;
            self.notice = None;
        }
        back
    }

    fn submit(&mut self, s: &mut State, change: Change) {
        // Compare against the full candidate after the storage worker finishes.
        // A refusal or a revision change must leave the editable source intact.
        let mut expected = s.templates().clone();
        match expected
            .apply(change.clone())
            .and_then(|()| s.change_template(change))
        {
            Ok(()) => {
                self.pending = Some(expected);
                if !s.is_saving() {
                    self.settle(s);
                }
            }
            Err(e) => self.error = Some(e),
        }
    }

    fn settle(&mut self, s: &State) {
        if self.pending.take().as_ref() != Some(s.templates()) || self.local != s.is_saved() {
            self.error = Some("未保存，请检查本机历史状态后重试");
            return;
        }
        self.notice = Some(if matches!(self.page, Page::Delete(_)) {
            "已删除模板及其全部版本"
        } else if self.local {
            "模板已保存到本机"
        } else {
            "仅本次有效 · 锁屏、退出或开启本机历史时清除"
        });
        self.page = Page::Index;
        self.error = None;
    }
}

fn row(
    ui: &mut Ui<'_>,
    d: &Arc<Definition>,
    all: &[Arc<Definition>],
    busy: bool,
    full: bool,
) -> Option<Page> {
    let mut next = None;
    let preset = d.id == 0;
    ui.row()
        .w_fill()
        .min_h(44)
        .gap(6)
        .items_center()
        .children(|ui| {
            ui.column().w_fill().gap(2).children(|ui| {
                ui.text(&d.name).w_fill().truncate().font_semibold();
                let version = if preset {
                    "预设".into()
                } else {
                    format!("v{}", d.revision)
                };
                ui.text(format!("{version}  ·  {}", cards::summary(&d.body)))
                    .w_fill()
                    .truncate()
                    .text_size(12)
                    .text_color(MUTED);
            });
            if !preset
                && ui
                    .button("修改")
                    .aria_label(format!("修改模板 · {}", d.name))
                    .outline()
                    .small()
                    .disabled(busy)
                    .clicked()
            {
                next = Some(Page::Edit(Draft {
                    original: Some(d.clone()),
                    name: d.name.clone(),
                    body: d.body.clone(),
                    guide: false,
                    trial: None,
                    editor: desktop::Editor::default(),
                }));
            }
            let label = if preset {
                "复制预设"
            } else {
                "复制模板"
            };
            if ui
                .button("另建副本")
                .aria_label(format!("{label} · {}", d.name))
                .outline()
                .small()
                .disabled(busy || full)
                .clicked()
            {
                next = Some(Page::Edit(Draft {
                    original: None,
                    name: copy_name(&d.name, all),
                    body: d.body.clone(),
                    guide: false,
                    trial: None,
                    editor: desktop::Editor::default(),
                }));
            }
            if !preset
                && ui
                    .button("删除")
                    .icon(I::Trash)
                    .icon_only()
                    .tooltip("删除模板")
                    .aria_label(format!("删除模板 · {}", d.name))
                    .ghost()
                    .small()
                    .disabled(busy)
                    .clicked()
            {
                next = Some(Page::Delete(d.clone()));
            }
        });
    next
}

fn copy_name(name: &str, all: &[Arc<Definition>]) -> String {
    for n in 1..=all.len() + 1 {
        let suffix = if n == 1 {
            " 副本".into()
        } else {
            format!(" 副本 {n}")
        };
        let mut copy: String = name.chars().take(40 - suffix.chars().count()).collect();
        copy.push_str(&suffix);
        if all.iter().all(|d| d.name != copy) {
            return copy;
        }
    }
    unreachable!()
}

fn heading(ui: &mut Ui<'_>, title: &str, label: &str) {
    ui.row()
        .w_fill()
        .h(32)
        .gap(8)
        .items_center()
        .children(|ui| {
            ui.text(title).font_semibold().text_size(18);
            ui.row().w_fill().h(30).drag_window();
            if !label.is_empty() {
                chip(ui, label, TEAL, PALE);
            }
        });
}

fn status(ui: &mut Ui<'_>, error: Option<&str>, note: &str) {
    ui.text(error.unwrap_or(note))
        .w_fill()
        .text_size(13)
        .line_height(17)
        .line_clamp(2)
        .text_color(if error.is_some() { WARN } else { MUTED });
}

fn guide(ui: &mut Ui<'_>) {
    ui.text("模板写法").font_semibold();
    for line in [
        "{{内容}} 使用上一步结果，{{日期}} 使用本次日期",
        "{{姓名}} 必填，{{备注?}} 选填",
        "{{称呼=朋友}} 提供默认值，重复字段只填一次",
        "{{标题|md}} 转义标题，{{内容|url}} 检查网页链接",
        "最多 12 个字段、128 个占位符，正文限 16 KiB。全部模板及旧版合计限 2 MiB。",
    ] {
        ui.text(line)
            .w_fill()
            .text_size(13)
            .line_height(18)
            .text_color(MUTED);
    }
}

impl Draft {
    fn inspect(
        &mut self,
        ui: &mut Ui<'_>,
        w: f32,
        ime: bool,
        error: &mut Option<&'static str>,
    ) -> bool {
        let mut back = false;
        if let Some(trial) = &mut self.trial {
            if w >= 860. && ui.window_size().1 >= 450. {
                return trial.desktop(ui, w, &self.name, ime, error);
            }
            heading(ui, "试填预览", "只用示例");
            trial.draw(ui, w, error);
        } else {
            heading(ui, "写法说明", "");
            ui.scroll()
                .fill()
                .bg(WHITE)
                .rounded(12)
                .p(12)
                .gap(8)
                .children(guide);
        }
        let label = if self.guide {
            "返回编辑"
        } else {
            "结束试填"
        };
        ui.row()
            .w_fill()
            .h(36)
            .gap(8)
            .items_center()
            .children(|ui| {
                status(
                    ui,
                    *error,
                    if self.guide {
                        "返回后可继续编辑"
                    } else {
                        "返回后清除试填值"
                    },
                );
                back = ui.button(label).small().outline().disabled(ime).clicked();
            });
        back
    }

    fn inputs(&mut self, ui: &mut Ui<'_>, w: f32, error: &mut Option<&'static str>) {
        let enter = Shortcut::new(Key::Enter);
        if ui
            .input()
            .shortcuts
            .iter()
            .any(|s| s.key == enter.key && *s != enter && *s != enter.shift())
        {
            ui.take_key(Key::Enter);
        }
        ui.row().fill().gap(10).children(|ui| {
            ui.column().fill().gap(8).children(|ui| {
                let name = ui
                    .text_input(&mut self.name)
                    .aria_label("模板名称")
                    .placeholder("模板名称，最多 40 个字")
                    .small()
                    .max_length(41)
                    .w_fill()
                    .autofocus()
                    .response();
                let body = ui
                    .textarea(&mut self.body)
                    .aria_label("模板正文")
                    .placeholder("输入模板正文，如 你好，{{姓名}}！")
                    .max_length(16 * 1024 + 1)
                    .w_fill()
                    .h_fill()
                    .response();
                if name.changed() || body.changed() {
                    *error = None;
                }
                if ui.take_isolated_paste() {
                    *error = Some("请直接输入，此处不读取系统剪贴板");
                }
            });
            if w >= 670. {
                ui.scroll()
                    .w((w * 0.41).min(396.))
                    .h_fill()
                    .rounded(10)
                    .bg(WHITE)
                    .p(10)
                    .gap(6)
                    .children(guide);
            }
        });
    }

    fn change(&self) -> Change {
        let name = self.name.clone();
        let body = self.body.clone();
        match &self.original {
            Some(d) => Change::Update {
                id: d.id,
                expected: d.revision,
                name,
                body,
            },
            None => Change::Create { name, body },
        }
    }
}

struct Trial {
    pattern: Pattern,
    date: String,
    input: String,
    values: Vec<Option<String>>,
    result: Result<String, &'static str>,
}

impl Trial {
    fn new(pattern: Pattern, date: &str) -> Self {
        let values: Vec<_> = pattern
            .fields()
            .iter()
            .map(|f| Some(f.default.clone().unwrap_or_default()))
            .collect();
        let input = if pattern.needs_input() { SAMPLE } else { "" };
        let result = pattern.render(input, date, &values);
        Self {
            pattern,
            date: date.to_owned(),
            input: input.to_owned(),
            values,
            result,
        }
    }

    fn recompute(&mut self, error: &mut Option<&'static str>) {
        *error = None;
        if let Ok(old) = &mut self.result {
            old.zeroize();
        }
        self.result = if self.input.len() > 4096 {
            Err("试填的示例内容最多 4 KiB")
        } else {
            self.pattern.render(&self.input, &self.date, &self.values)
        };
    }

    fn draw(&mut self, ui: &mut Ui<'_>, w: f32, error: &mut Option<&'static str>) {
        let narrow = w < 620.;
        ui.row().fill().gap(10).children(|ui| {
            ui.scroll()
                .w(if narrow {
                    cpui::Sizing::FILL
                } else {
                    cpui::Sizing::Fixed((w * 0.44).min(480.))
                })
                .h_fill()
                .p(if narrow { 8 } else { 10 })
                .gap(if narrow { 3 } else { 6 })
                .bg(WHITE)
                .rounded(10)
                .children(|ui| {
                    let mut changed = false;
                    if self.pattern.needs_input() {
                        hint(ui, "示例内容");
                        changed |= ui
                            .text_input(&mut self.input)
                            .aria_label("示例内容")
                            .small()
                            .w_fill()
                            .max_length(4097)
                            .changed();
                    }
                    for (i, (f, v)) in self
                        .pattern
                        .fields()
                        .iter()
                        .zip(&mut self.values)
                        .enumerate()
                    {
                        let kind = if f.required {
                            "必填"
                        } else if f.default.is_some() {
                            "含默认值"
                        } else {
                            "选填"
                        };
                        let label = format!("{} · {kind}", f.name);
                        ui.text(&label).w_fill().text_size(13).text_color(MUTED);
                        changed |= ui.key(i, |ui| {
                            ui.text_input(v.get_or_insert_with(String::new))
                                .aria_label(label)
                                .max_length(4097)
                                .small()
                                .w_fill()
                                .changed()
                        });
                    }
                    if !self.pattern.needs_input() && self.values.is_empty() {
                        hint(ui, "这个模板无需填写字段");
                    }
                    if changed {
                        self.recompute(error);
                    }
                    if ui.take_isolated_paste() {
                        *error = Some("请直接输入，此处不读取系统剪贴板");
                    }
                    if narrow {
                        line(ui);
                        self.preview(ui);
                    }
                });
            if !narrow {
                ui.scroll()
                    .fill()
                    .p(12)
                    .gap(8)
                    .bg(WHITE)
                    .rounded(10)
                    .children(|ui| self.preview(ui));
            }
        });
    }

    fn preview(&self, ui: &mut Ui<'_>) {
        ui.text("试填结果").font_semibold();
        match &self.result {
            Err(e) => {
                ui.text(e).w_fill().text_color(WARN);
            }
            Ok(text) if text.is_empty() => hint(ui, "结果为空"),
            Ok(text) => {
                let prefix = cards::prefix(text, 4096);
                if prefix.len() != text.len() {
                    hint(ui, "内容较长，仅预览开头");
                }
                ui.text(prefix).w_fill().line_height(21);
            }
        }
    }
}

impl Drop for Trial {
    fn drop(&mut self) {
        self.input.zeroize();
        for value in self.values.iter_mut().flatten() {
            value.zeroize();
        }
        if let Ok(output) = &mut self.result {
            output.zeroize();
        }
    }
}
