//! A local dry run. Its sample, any invocation answers and the reviewed
//! output never originate in a history row and never enter the rule book.
use super::*;
use crate::ui::cards::prefix;
use crate::ui::rule_editor::apps;
use cliploom::rules::{Execution, Missing, Report, Sample, SaveOptions, conditions::Field};
use zeroize::Zeroize;

mod cases;
mod desktop;
mod merge;

pub(super) const LINK: &str = "https://example.com/guide?id=42&utm_source=sample#install";
const RICH: (&str, &str) = ("阅读指南", "<p>阅读<strong>指南</strong></p>");

fn save_caption(options: &SaveOptions) -> String {
    match (options.group.is_empty(), options.plain_text) {
        (true, true) => "历史仅保留纯文本".to_owned(),
        (true, false) => String::new(),
        (false, true) => format!("仅保留纯文本 · 历史分组「{}」", options.group),
        (false, false) => format!("历史分组「{}」", options.group),
    }
}

fn destination(ui: &mut Ui<'_>, save: &SaveOptions) {
    if !save.is_empty() {
        let note = save_caption(save);
        ui.text(&note)
            .w_fill()
            .font_medium()
            .text_size(13)
            .text_color(TEAL)
            .truncate()
            .tooltip(&note);
    }
}

pub(super) struct Lab {
    change: Change,
    name: String,
    hook: Hook,
    version: u64,
    disabled: bool,
    current: bool,
    sample: Sample,
    missing: Option<Missing>,
    field_tag: u64,
    request: Option<u64>,
    received: Option<u64>,
    presented: Option<u64>,
    error: Option<&'static str>,
    outputs: bool,
    comparing: bool,
    expanded: Option<usize>,
    show_report: bool,
    pairing: Option<merge::Pair>,
}

impl Drop for Lab {
    fn drop(&mut self) {
        self.clear_answers();
        self.sample.text.zeroize();
        self.sample.source.zeroize();
        self.sample.target.zeroize();
        if let Some(html) = &mut self.sample.html {
            html.zeroize();
        }
    }
}

impl Lab {
    pub(super) fn new(r: &Record, spec: &Spec, change: Change) -> Self {
        let version = match change {
            Change::Publish(_) => r.versions.len() as u64 + 1,
            Change::Activate(pin) => pin.revision,
            _ => r.active.unwrap_or_default(),
        };
        Self {
            current: r.active == Some(version) && matches!(change, Change::Activate(_)),
            change,
            name: spec.name.clone(),
            hook: spec.hook,
            version,
            disabled: !r.enabled,
            sample: Sample {
                text: LINK.into(),
                ..Sample::default()
            },
            missing: None,
            field_tag: 137,
            request: None,
            received: None,
            presented: None,
            error: None,
            outputs: false,
            comparing: false,
            expanded: None,
            show_report: false,
            pairing: None,
        }
    }

    pub(super) fn tag(&self) -> u64 {
        if self.filling() {
            self.field_tag
        } else if self.merging() {
            139
        } else {
            136
        }
    }

    pub(super) fn seed_sample(&mut self, s: &State) {
        let spec = match self.change {
            Change::Publish(id) => s.rules().record(id).and_then(|r| r.draft.as_ref()),
            Change::Enable(id, true) => s.rules().record(id).and_then(Record::published),
            Change::Activate(pin) => s.rules().pinned(pin),
            _ => None,
        };
        let Some(spec) = spec else {
            return;
        };
        let rich_save = spec.hook == Hook::Save
            && spec
                .conditions
                .tests
                .iter()
                .any(|t| t.field == Field::Kind && t.value == "html" && !t.not);
        if rich_save
            || matches!(spec.hook, Hook::Copy | Hook::Flow)
                && spec
                    .steps
                    .iter()
                    .filter(|step| step.enabled)
                    .any(|step| rule_editor::inspect::requires_html(s, step.op))
        {
            self.sample.text = RICH.0.into();
            self.sample.html = Some(RICH.1.into());
        } else if let Some(input) = rule_editor::sample::trial_input(s, spec) {
            self.sample.text = input.to_owned();
        }
    }
    pub(super) fn filling(&self) -> bool {
        self.missing.is_some()
    }
    fn clear_answers(&mut self) {
        for answer in self.sample.answers.iter_mut().flatten().flatten() {
            answer.zeroize();
        }
        self.sample.answers.clear();
        self.sample.answer_paths.clear();
    }
    pub(super) fn reset_fields(&mut self) {
        self.clear_answers();
        self.missing = None;
        self.request = None;
        self.received = None;
        self.presented = None;
        self.comparing = false;
        self.expanded = None;
        self.error = None;
        self.show_report = false;
    }

    fn paused(&self, s: &State) -> bool {
        s.rules().paused && matches!(self.hook, Hook::Copy | Hook::Save | Hook::Paste)
    }

    fn action(&self, s: &State) -> (&'static str, &'static str) {
        let paused = self.paused(s);
        match self.change {
            Change::Publish(_) if self.hook == Hook::Flow => {
                ("发布流程", "已发布流程，原有引用保持不变")
            }
            Change::Publish(_) if paused => ("发布并保持暂停", "已发布，恢复普通规则后生效"),
            Change::Publish(_) => ("发布并启用", "已发布并启用"),
            Change::Merge { .. } if paused => ("发布合并版本", "已合并，恢复普通规则后生效"),
            Change::Merge { .. } => ("发布合并版本", "已原位发布新版，独立草稿未启用"),
            Change::Activate(_) if self.disabled => ("确认切换", "已切换版本，仍保持停用"),
            Change::Activate(_) if paused => ("确认切换", "已切换版本，恢复普通规则后生效"),
            Change::Activate(_) => ("确认切换", "已切换版本，其他规则的引用保持不变"),
            _ if paused => ("启用并保持暂停", "恢复普通规则后生效"),
            _ => ("确认启用", "已启用规则"),
        }
    }

    fn status(&self, s: &State) -> &'static str {
        if self.filling() {
            "实填值仅用于本次联测"
        } else if self.current {
            if self.disabled {
                "只读试算，仍保持停用"
            } else if self.paused(s) {
                "普通规则已暂停，按恢复后的顺序试算"
            } else {
                "只读试算，当前版本保持不变"
            }
        } else if matches!(self.change, Change::Activate(_)) && self.disabled {
            "切换版本后仍保持停用"
        } else if self.hook == Hook::Flow {
            "独立试算，仅引用时运行"
        } else if super::rule_editor::needs_exe(&self.sample.source)
            || self.hook == Hook::Paste && super::rule_editor::needs_exe(&self.sample.target)
        {
            super::rule_editor::WINDOWS_NAME
        } else if self.hook == Hook::Block {
            "暂停普通规则时保护仍生效"
        } else if s.rules().paused {
            "按恢复后的顺序联测，保留暂停状态"
        } else if self.hook == Hook::Save {
            "只预览入库结果，分组不改变收藏和保留期限"
        } else if self.hook == Hook::Copy && !s.writeback_enabled() {
            "未开启回写，剪贴板输出仅供模拟"
        } else {
            "联测不写历史或剪贴板，不发按键"
        }
    }

    fn report<'a>(&self, s: &'a State) -> Option<&'a Report> {
        s.simulation().filter(|r| self.request == Some(r.request))
    }

    // Never derive answers for a new invocation from the prior field name.
    fn receive(&mut self, s: &State, narrow: bool, desktop: bool) {
        let Some(report) = self.report(s) else { return };
        if self.received == self.request {
            return;
        }
        self.received = self.request;
        if !self.merging() {
            self.pairing = merge::Pair::reviewed(s, report.request);
        }
        self.outputs = self.merging() && report.positive;
        self.expanded = None;
        self.show_report = narrow && report.missing.is_none();
        if let Some(need) = &report.missing {
            if need.slot >= 128 || need.fields.len() > 12 {
                self.error = Some("模板调用次数或字段数超出上限");
                return;
            }
            if self
                .sample
                .answer_paths
                .get(need.slot)
                .and_then(Option::as_ref)
                .is_some_and(|path| *path != need.invocation)
            {
                self.clear_answers();
            }
            self.sample.answer_paths.resize(need.slot + 1, None);
            self.sample.answer_paths[need.slot] = Some(need.invocation.clone());
            self.sample.answers.resize_with(need.slot + 1, Vec::new);
            self.sample.answers[need.slot].resize(need.fields.len(), None);
            self.field_tag = if self.field_tag == 137 { 138 } else { 137 };
            self.missing = Some(need.clone());
        } else {
            self.missing = None;
        }
        self.comparing = desktop && self.comparison_available(report);
    }

    fn invalidate(&mut self, s: &mut State) {
        s.reset_rule_sample();
        self.show_report = false;
        self.request = None;
        self.received = None;
        self.presented = None;
        self.comparing = false;
        self.expanded = None;
        self.error = None;
        if self.missing.is_none() {
            self.clear_answers();
        }
        if !self.merging() {
            self.pairing = None;
        }
    }

    /// The snapshot no longer takes input. Editing only revokes it if the
    /// owner has not yet admitted it. Never offer the old button again.
    pub(super) fn publishing(
        &mut self,
        ui: &mut Ui<'_>,
        s: &mut State,
        ime: bool,
        edited: &mut bool,
    ) -> Event {
        let short = ui.window_size().1 < 400.;
        let mut edit = None;
        ui.row()
            .w_fill()
            .h(36)
            .items_center()
            .gap(8)
            .children(|ui| {
                ui.text("正在确认规则变更…").font_semibold().w_fill();
                let edit_draft = match self.change {
                    Change::Publish(id) => Some((id, "返回编辑")),
                    Change::Merge { draft, .. } => Some((draft, "编辑独立草稿")),
                    _ => None,
                };
                if let Some((id, label)) = edit_draft
                    && let Some(spec) = s.rules().record(id).and_then(|r| r.draft.as_ref())
                    && ui.button(label).small().outline().disabled(ime).clicked()
                {
                    edit = Some(Page::editor(Some(id), spec.clone()));
                }
            });
        ui.text("提交前修改会撤回本次申请。已提交的版本不会随之改变。")
            .w_fill()
            .text_size(13)
            .text_color(MUTED);
        let mut changed = false;
        ui.scroll().fill().gap(7).children(|ui| {
            changed = self.inputs(ui, s, short, ime);
        });
        if changed || edit.is_some() || ui.take_isolated_paste() {
            self.invalidate(s);
            *edited = true;
        }
        edit.map_or(Event::Stay, Event::Open)
    }

    pub(super) fn after_edit(&mut self, s: &State, committed: bool) {
        // Publication consumes the draft. A changed sample can subsequently
        // exercise the active version, but cannot publish it a second time.
        let id = match self.change {
            Change::Publish(id) | Change::Enable(id, _) => id,
            Change::Activate(pin) => pin.id,
            Change::Merge { parent, draft } => {
                if committed {
                    parent.id
                } else {
                    draft
                }
            }
            _ => return,
        };
        let Some(r) = s.rules().record(id) else {
            return;
        };
        let (spec, change) = if committed
            && let Some(revision) = r.active
            && let Some(spec) = r.published()
        {
            (spec, Change::Activate(Pin { id, revision }))
        } else if self.merging()
            && let Some(spec) = r.draft.as_ref()
        {
            (spec, Change::Publish(id))
        } else {
            self.error = Some("尚未提交，请用新样本重新联测。");
            return;
        };
        let mut new = Self::new(r, spec, change);
        new.sample = std::mem::take(&mut self.sample);
        new.error = Some(if committed {
            "已提交核对过的版本。新样本仅用于重新试算。"
        } else {
            "合并未发布，请从独立草稿重新联测。"
        });
        *self = new;
    }

    fn run(&mut self, s: &mut State) {
        if self.merging() && !self.filling() {
            self.clear_answers();
        }
        self.presented = None;
        self.received = None;
        self.request = None;
        self.error = None;
        s.reset_rule_sample();
        if self.sample.text.is_empty() || self.sample.text.len() > 64 * 1024 {
            self.error = Some("请输入样本文字，最多 64 KiB");
        } else if self.sample.source.len() > 256 || self.sample.target.len() > 256 {
            self.error = Some("来源和目标各限 256 字节");
        } else if self
            .sample
            .answers
            .iter()
            .flatten()
            .flatten()
            .any(|v| v.len() > 4096)
        {
            self.error = Some("每个模板字段最多 4 KiB");
        } else {
            match s.simulate_rule(self.change.clone(), &self.sample) {
                Ok(request) => self.request = Some(request),
                Err(e) => self.error = Some(e),
            }
        }
    }

    pub(super) fn draw(&mut self, ui: &mut Ui<'_>, s: &mut State, w: f32, busy: bool) -> Event {
        let narrow = w < 640.;
        let short = ui.window_size().1 < 352.;
        let tag = self.tag();
        let (ww, hh) = ui.window_size();
        let desktop = management::shows_rail(ww, hh);
        self.receive(s, narrow, desktop);
        if tag != self.tag() {
            // The new invocation must start in a fresh private scope. Input
            // intended for the previous slot must not reach a new field.
            ui.request_repaint();
            return Event::Stay;
        }
        if desktop
            && self.pairing.is_some()
            && (self.merging() || self.report(s).is_some_and(|r| r.stopped_by.is_some()))
        {
            let changed = self.desktop_pair(ui, s, w, busy);
            return self.finish(ui, s, busy, changed, false, true);
        }
        if desktop && !self.filling() && !self.merging() {
            let Some(changed) = self.desktop(ui, s, w, busy) else {
                return Event::Back;
            };
            return self.finish(ui, s, busy, changed, false, true);
        }
        let explaining = self.merging() && self.request.is_none() && !self.filling();
        let mut back = false;
        ui.row()
            .w_fill()
            .h(34)
            .gap(8)
            .items_center()
            .children(|ui| {
                back = icon_btn(
                    ui,
                    I::ArrowLeft,
                    if self.filling() {
                        "返回联测样本"
                    } else {
                        "返回规则列表"
                    },
                );
                ui.text(if self.merging() {
                    "原位合并"
                } else {
                    "隔离联测"
                })
                .font_semibold()
                .text_size(17);
                let title = self.title();
                if narrow && let Change::Merge { parent, .. } = self.change {
                    ui.text(format!(
                        "v{} → v{} · {}",
                        parent.revision, self.version, self.name
                    ))
                    .truncate()
                    .w_fill()
                    .tooltip(&title);
                } else {
                    ui.text(&title).truncate().w_fill().tooltip(&title);
                }
                if self.merging()
                    && !self.sample.answers.is_empty()
                    && !self.filling()
                    && ui
                        .button("清空补填")
                        .small()
                        .outline()
                        .disabled(busy)
                        .clicked()
                {
                    self.reset_fields();
                    self.invalidate(s);
                    ui.request_repaint();
                }
                if !narrow {
                    chip(ui, self.hook.label(), TEAL, PALE);
                } else if ui
                    .button(if self.show_report {
                        "样本"
                    } else if explaining {
                        "合并说明"
                    } else {
                        "报告"
                    })
                    .small()
                    .outline()
                    .disabled(busy || self.request.is_none() && !explaining)
                    .clicked()
                {
                    self.show_report = !self.show_report;
                }
            });
        if back {
            return Event::Back;
        }

        if self.merging() {
            ui.text(if s.rules().paused {
                "保留原顺位、命中后停止和暂停，独立草稿不启用"
            } else if narrow {
                "保留原顺位和命中后停止，独立草稿不启用"
            } else {
                "保留原顺位和命中后停止，独立草稿不启用。重新联测通过后，须单独确认发布。"
            })
            .text_size(13)
            .text_color(TEAL)
            .w_fill();
        }
        let mut changed = false;
        ui.row().fill().gap(10).children(|ui| {
            if !narrow || !self.show_report {
                let inputs = ui
                    .scroll()
                    .h_fill()
                    .p(if short { 8 } else { 12 })
                    .gap(7)
                    .bg(WHITE)
                    .rounded(12)
                    .border(1, STROKE);
                let inputs = if narrow {
                    inputs.w_fill()
                } else {
                    inputs.w((w * 0.40).clamp(306., 420.))
                };
                inputs.children(|ui| {
                    changed = if let Some(need) = &self.missing {
                        fields(ui, need, &mut self.sample.answers[need.slot], busy)
                    } else {
                        self.inputs(ui, s, short, busy)
                    };
                });
                if changed {
                    self.invalidate(s);
                    ui.request_repaint();
                }
            }
            if !narrow || self.show_report {
                let report = self.report(s);
                let margin = if short {
                    20.
                } else if w >= 850. {
                    36.
                } else {
                    24.
                };
                let width = if narrow {
                    w - margin
                } else {
                    w - margin - 10. - (w * 0.40).clamp(306., 420.)
                };
                ui.column().w(width).h_fill().gap(6).children(|ui| {
                    if explaining {
                        ui.scroll()
                            .fill()
                            .bg(WHITE)
                            .rounded(12)
                            .border(1, STROKE)
                            .p(10)
                            .gap(7)
                            .children(|ui| Self::describe_merge(ui, s, &self.name, &self.change));
                        return;
                    }
                    ui.row()
                        .w_fill()
                        .h(32)
                        .gap(6)
                        .items_center()
                        .children(|ui| {
                            self.tabs(ui,report,busy,width<365.);
                            ui.spacer();
                            if let Some(r) = report {
                                let (label, color) = if r.positive && r.source_check.is_some() {
                                    ("样本通过", TEAL)
                                } else if r.positive {
                                    ("联测通过", TEAL)
                                } else if r.missing.is_some() {
                                    ("待补填", WARN)
                                } else {
                                    ("未通过", WARN)
                                };
                                ui.text(label).font_medium().text_color(color);
                            }
                        });
                    ui.key((self.request, self.outputs,self.comparing,self.expanded), |ui| {
                        ui.scroll()
                            .fill()
                            .bg(WHITE)
                            .rounded(12)
                            .border(1, STROKE)
                            .p(10)
                            .gap(if self.comparing && short { 2 } else { 7 })
                            .children(|ui| {
                                if let Some(report) = report {
                                    if self.comparing && self.comparison_available(report){
                                        self.matrix(ui,report,false,busy);
                                    }else{
                                        render_report(ui, report, self.outputs, self.current, s.rules());
                                    }
                                } else if self.request.is_some() {
                                    hint(ui, "正在试算…");
                                } else if self.filling() {
                                    hint(ui, "实填值只用于本轮，点「继续联测」查看结果。");
                                } else {
                                    ui.text("核对命中顺序与每一步的结果").font_medium().w_fill();
                                    ui.text("来源和目标留空表示未知。填写的来源只在联测样本中视作已核实。")
                                        .w_fill()
                                        .text_color(MUTED);
                                    if self.hook == Hook::Block {
                                        ui.text(
                                            "无法判定时仍会阻止保存，发布前需有明确命中的样本。",
                                        )
                                        .w_fill()
                                        .text_color(WARN);
                                    } else if self.hook == Hook::Save {
                                        ui.text("先执行复制规则，再用待存副本核对分组和保留格式。")
                                            .w_fill()
                                            .text_color(TEAL);
                                    }
                                    ui.text("联测不会读取系统剪贴板、保存样本或发送粘贴按键。")
                                        .w_fill()
                                        .text_color(MUTED);
                                }
                            });
                    });
                });
            }
        });
        self.finish(ui, s, busy, changed, narrow, false)
    }

    fn finish(
        &mut self,
        ui: &mut Ui<'_>,
        s: &mut State,
        busy: bool,
        changed: bool,
        narrow: bool,
        desktop: bool,
    ) -> Event {
        if ui.take_isolated_paste() {
            self.invalidate(s);
            self.error = Some("请直接输入样本，此处不读取系统剪贴板");
        }
        let (action, success) = self.action(s);
        let alternate = self.comparing && self.expanded.is_some_and(|i| i != 0);
        let ready = self
            .report(s)
            .filter(|r| !self.current && !alternate && r.positive && r.missing.is_none())
            .map(|r| r.request);
        let offer = self
            .report(s)
            .filter(|r| {
                matches!(self.change, Change::Publish(_)) && s.merge_candidate(r.request).is_some()
            })
            .map(|r| r.request);
        let seen = self.presented == ready.or(offer);
        self.presented = ready.or(offer);
        if self.merging() || offer.is_some() {
            return self.pair_controls(ui, s, busy || changed, seen, ready.or(offer));
        }
        let mut rerun = false;
        let mut commit = false;
        let mut back_to_edit = None;
        if desktop {
            line(ui);
        }
        let note = self.error.unwrap_or_else(|| {
            if alternate {
                "对照仅供查看，收起后再核对主样本。"
            } else {
                self.status(s)
            }
        });
        if narrow {
            ui.text(note)
                .w_fill()
                .text_size(13)
                .text_color(if self.error.is_some() { WARN } else { MUTED });
        }
        ui.row()
            .w_fill()
            .gap(8)
            .h(if desktop { 60 } else { 36 })
            .items_center()
            .children(|ui| {
                if !narrow {
                    ui.text(note)
                        .w_fill()
                        .truncate()
                        .tooltip(note)
                        .text_size(13)
                        .text_color(if self.error.is_some() { WARN } else { MUTED });
                } else {
                    ui.spacer();
                }
                if self.missing.is_none()
                    && !self.sample.answers.is_empty()
                    && ui
                        .button("清空补填")
                        .small()
                        .outline()
                        .disabled(busy)
                        .clicked()
                {
                    self.reset_fields();
                    self.invalidate(s);
                    ui.request_repaint();
                    return;
                }
                if let Change::Publish(id) = self.change
                    && {
                        let button = ui
                            .button(if narrow { "编辑" } else { "返回编辑" })
                            .aria_label("返回编辑")
                            .outline()
                            .disabled(busy || changed);
                        (if desktop { button } else { button.small() }).clicked()
                    }
                    && let Some(spec) = s.rules().record(id).and_then(|r| r.draft.as_ref())
                {
                    back_to_edit = Some(Page::editor(Some(id), spec.clone()));
                    return;
                }
                rerun = ui
                    .button(if self.filling() {
                        "继续联测"
                    } else {
                        "运行联测"
                    })
                    .small()
                    .outline()
                    .disabled(busy || changed)
                    .clicked();
                if self.current {
                    return;
                }
                commit = ui.key(("publish", ready), |ui| {
                    let caption = if desktop && matches!(self.change, Change::Publish(_)) {
                        format!("{action} v{}", self.version)
                    } else {
                        action.into()
                    };
                    let button = ui
                        .button(caption)
                        .aria_label(action)
                        .primary()
                        .disabled(busy || changed || ready.is_none());
                    (if desktop {
                        button.w(182)
                    } else {
                        button.small()
                    })
                    .clicked()
                });
            });
        if let Some(page) = back_to_edit {
            return Event::Open(page);
        }
        if rerun {
            self.run(s);
            ui.request_repaint();
            s.wake();
        } else if commit
            && seen
            && !busy
            && !changed
            && let Some(request) = ready
        {
            return Event::Change(self.change.clone(), Some(request), success);
        }
        Event::Stay
    }

    fn presets(&mut self, ui: &mut Ui<'_>, busy: bool) -> bool {
        let mut changed = false;
        ui.row().w_fill().items_center().gap(4).children(|ui| {
            for (label, text, html) in [
                ("网址", LINK, None),
                ("名单", "  One \n\n Two \n One", None),
                ("JSON", r#"{"name":"Cliploom","count":2}"#, None),
                ("富文本", RICH.0, Some(RICH.1)),
            ] {
                if ui
                    .button(label)
                    .aria_label(format!("{label}样本"))
                    .small()
                    .outline()
                    .w_fill()
                    .disabled(busy)
                    .clicked()
                {
                    self.sample.text.zeroize();
                    self.sample.text = text.into();
                    self.sample.html = html.map(str::to_owned);
                    changed = true;
                    ui.clear_focus();
                }
            }
        });
        changed
    }

    fn inputs(&mut self, ui: &mut Ui<'_>, s: &State, short: bool, busy: bool) -> bool {
        let mut changed = self.presets(ui, busy);
        if ui
            .textarea(&mut self.sample.text)
            .aria_label("联测样本")
            .placeholder("输入独立测试文字")
            .max_length(65537)
            .w_fill()
            .h(if short { 68 } else { 110 })
            .changed()
        {
            self.sample.html = None;
            changed = true;
        }
        if self.sample.html.is_some() {
            hint(ui, "含示例 HTML，修改文字后仅测纯文本");
        }
        if self.hook != Hook::Flow {
            ui.row().w_fill().gap(6).children(|ui| {
                changed |= ui
                    .text_input(&mut self.sample.source)
                    .placeholder("来源 · 留空未知")
                    .aria_label("模拟来源")
                    .small()
                    .max_length(257)
                    .w_fill()
                    .changed();
                changed |= apps::pick(
                    ui,
                    s,
                    Field::Source,
                    &mut self.sample.source,
                    "模拟来源",
                    busy,
                );
                if self.hook == Hook::Paste {
                    changed |= ui
                        .text_input(&mut self.sample.target)
                        .placeholder("目标 · 留空未知")
                        .aria_label("模拟目标")
                        .small()
                        .max_length(257)
                        .w_fill()
                        .changed();
                    changed |= apps::pick(
                        ui,
                        s,
                        Field::Target,
                        &mut self.sample.target,
                        "模拟目标",
                        busy,
                    );
                }
            });
        }
        if !short {
            hint(ui, "样本只在本页使用，可直接输入");
        }
        changed
    }
}

fn fields(ui: &mut Ui<'_>, need: &Missing, answers: &mut [Option<String>], busy: bool) -> bool {
    let mut changed = false;
    ui.text(format!("补填 {} · v{}", need.name, need.pin.revision))
        .font_semibold()
        .w_fill();
    let call = &need.invocation;
    let label = format!(
        "第 {} 次模板调用 · {}",
        need.slot + 1,
        rule_editor::inspect::path(Some(call.root), &call.calls, &call.step)
    );
    ui.text(&label)
        .w_fill()
        .truncate()
        .tooltip(&label)
        .text_size(13)
        .text_color(MUTED);
    for (i, (field, value)) in need.fields.iter().zip(answers).enumerate() {
        ui.key(i, |ui| {
            ui.row()
                .w_fill()
                .h(30)
                .gap(6)
                .items_center()
                .children(|ui| {
                    ui.text(&field.name).font_medium().w_fill().truncate();
                    hint(ui, if field.required { "必填" } else { "选填" });
                    if field.default.is_some() {
                        let label = if value.is_none() {
                            "留空"
                        } else {
                            "恢复默认"
                        };
                        if ui
                            .button(label)
                            .aria_label(format!("{} · {label}", field.name))
                            .small()
                            .ghost()
                            .disabled(busy)
                            .clicked()
                        {
                            if let Some(mut old) = value.take() {
                                old.zeroize();
                            } else {
                                *value = Some(String::new());
                            }
                            ui.clear_focus();
                            changed = true;
                        }
                    }
                });
            let mut empty = String::new();
            let placeholder = if value.is_none() {
                field.default.as_deref().unwrap_or_default()
            } else {
                "已留空"
            };
            let input = ui
                .text_input(value.as_mut().unwrap_or(&mut empty))
                .aria_label(&field.name)
                .placeholder(prefix(placeholder, 128))
                .max_length(4097)
                .small()
                .w_fill();
            if (if i == 0 { input.autofocus() } else { input }).changed() {
                if value.is_none() {
                    *value = Some(empty);
                }
                changed = true;
            }
        });
    }
    changed
}

fn step_detail(report: &Report, index: usize) -> Option<String> {
    let i = report
        .steps
        .binary_search_by_key(&index, |s| s.trace_index)
        .ok()?;
    let event = &report.steps[i];
    let call = &event.invocation;
    let path = rule_editor::inspect::path(Some(call.root), &call.calls, &call.step);
    let input = event.input.label();
    Some(match event.status {
        Execution::Done { output, changed } => format!(
            "{path}   ·   {input} → {}   ·   {}",
            output.label(),
            if report.source_check.as_ref().is_some_and(|c| c.hide_outputs) {
                "结果已隐藏"
            } else if report.output.is_none() && report.history.is_none() && report.system.is_none()
            {
                "本次未输出"
            } else if changed {
                "有变化"
            } else {
                "无变化"
            }
        ),
        Execution::Skipped => format!("{path}   ·   {input} · 保护跳过"),
        Execution::Missing => format!("{path}   ·   {input} · 待补填"),
        Execution::Failed => format!("{path}   ·   {input} · 处理失败"),
    })
}

fn render_report(ui: &mut Ui<'_>, r: &Report, outputs: bool, current: bool, book: &Book) {
    if let Some(check) = &r.source_check {
        ui.column().w_fill().gap(3).children(|ui| {
            ui.text(format!("按样本 · {}", check.sample))
                .font_medium()
                .text_size(13)
                .w_fill();
            ui.text(format!("来源未核实时 · {}", check.unverified))
                .font_medium()
                .text_size(13)
                .text_color(if check.caution { WARN } else { INK })
                .w_fill();
            ui.text(check.reason)
                .text_size(13)
                .line_height(18)
                .text_color(MUTED)
                .w_fill();
        });
        line(ui);
    }
    let stopped = r.stopped_by.and_then(|pin| {
        let a = book.pinned(pin)?;
        Some(format!(
            "「{}」v{} 命中后停止，独立草稿未到达",
            a.name, pin.revision
        ))
    });
    ui.text(if current && r.positive {
        "已完成当前版本试算"
    } else {
        stopped.as_deref().unwrap_or(&r.summary)
    })
    .font_medium()
    .text_size(13)
    .line_height(18)
    .w_fill()
    .text_color(if r.positive { TEAL } else { WARN });
    if r.history.is_some()
        && !r
            .source_check
            .as_ref()
            .is_some_and(|check| check.hide_outputs)
    {
        destination(ui, &r.save);
    }
    if outputs {
        if r.source_check.as_ref().is_some_and(|c| c.hide_outputs) {
            hint(ui, "有禁止保存的情况，已隐藏输出正文");
            return;
        }
        for (label, text) in [
            ("历史候选", &r.history),
            ("剪贴板候选", &r.system),
            ("处理结果", &r.output),
        ] {
            if let Some(value) = text {
                line(ui);
                ui.text(format!("{label} · {} 字节", value.len()))
                    .font_medium()
                    .text_color(TEAL);
                ui.text(prefix(value, 16 * 1024))
                    .mono()
                    .text_size(13)
                    .line_height(19)
                    .w_fill();
                if value.len() > 16 * 1024 {
                    hint(ui, "仅展示前 16 KiB");
                }
            }
        }
        if r.history.is_none() && r.system.is_none() && r.output.is_none() {
            hint(ui, "本次没有输出");
        } else if r.history.is_some() && r.system.is_none() {
            hint(ui, "没有剪贴板改动");
        }
    } else {
        for (index, row) in r.trace.iter().enumerate() {
            let skipped =
                row.contains("未到达") || row.contains("无法判定") || row.contains("已跳过");
            ui.text(row)
                .text_size(13)
                .w_fill()
                .text_color(if skipped { WARN } else { INK });
            if let Some(detail) = step_detail(r, index) {
                ui.text(detail)
                    .text_size(13)
                    .text_color(MUTED)
                    .line_height(18)
                    .w_fill();
            }
        }
    }
}
