//! U06/U13/U17. The editor occupies the body of the shared management rail.
//! Editing never activates a rule. Only the owner can store or stage a draft.
use super::*;

pub(super) enum Decision {
    Stay,
    Cancel,
    Save,
    Simulate,
}

impl Editor {
    pub(super) fn desktop_header(&mut self, ui: &mut Ui<'_>, s: &State, w: f32, ime: bool) -> bool {
        let existing = self.id.and_then(|id| s.rules().record(id));
        let flow = self.spec.hook == Hook::Flow;
        let mut undo = false;
        ui.row()
            .w_fill()
            .h(42)
            .items_center()
            .gap(12)
            .children(|ui| {
                let mut theme = ui.theme();
                theme.control_height = 37.;
                theme.font_size = 22.;
                ui.with_theme(theme, |ui| {
                    if ui
                        .text_input(&mut self.spec.name)
                        .w((w * 0.44).floor())
                        .unframed()
                        .placeholder("填写名称")
                        .aria_label("规则名称")
                        .max_length(41)
                        .changed()
                    {
                        self.typing = Some(0);
                    }
                });
                if flow
                    && let Some(record) = existing
                    && let Some(v) = record.active
                {
                    chip(
                        ui,
                        &format!("当前 v{v} · 拟发布 v{}", record.versions.len() + 1),
                        TEAL,
                        PALE,
                    );
                } else if flow {
                    let html = self
                        .spec
                        .steps
                        .iter()
                        .find(|step| step.enabled)
                        .is_some_and(|step| inspect::requires_html(s, step.op));
                    chip(
                        ui,
                        if html {
                            "需要 HTML"
                        } else {
                            "纯文本输入"
                        },
                        TEAL,
                        PALE,
                    );
                } else if let Some(r) = existing
                    && let Some(v) = r.active
                {
                    chip(ui, &format!("v{v} · 草稿未发布"), MUTED, WASH);
                } else {
                    chip(ui, "未启用", WARN, Color::hex(0xffeee6));
                }
                ui.spacer();
                self.inspect_button(ui, false, ime);
                undo = ui
                    .button("撤销修改")
                    .small()
                    .ghost()
                    .icon(I::Undo)
                    .disabled(ime || self.undo.is_empty())
                    .clicked();
            });
        let hooks = [
            (Hook::Copy, "复制时"),
            (Hook::Paste, "增强粘贴前"),
            (Hook::Flow, "可复用工作流"),
            (Hook::Block, "禁止保存"),
            (Hook::Save, "保存前整理"),
        ]
        .into_iter()
        .filter(|(h, _)| self.allows_hook(*h))
        .collect::<Vec<_>>();
        ui.row()
            .w_fill()
            .h(60)
            .gap(14)
            .items_center()
            .children(|ui| {
                if flow {
                    ui.text("按顺序执行以下步骤。可上移或下移调整顺序。")
                        .w_fill()
                        .text_color(MUTED);
                } else {
                    ui.text("触发时机").w(102).text_color(MUTED).font_medium();
                }
                ui.select(&mut self.spec.hook, &hooks)
                    .w(if flow { 170. } else { (w * 0.35).floor() })
                    .aria_label("规则类型")
                    .disabled(ime || hooks.len() == 1);
                if !flow {
                    ui.row().w(26);
                    ui.text("条件组合").w(88).text_color(MUTED).font_medium();
                    ui.select(
                        &mut self.spec.conditions.mode,
                        &[
                            (MatchMode::All, "满足以下全部条件"),
                            (MatchMode::Any, "满足任一条件"),
                        ],
                    )
                    .w_fill()
                    .aria_label("条件组合")
                    .disabled(ime);
                }
            });
        undo
    }

    pub(super) fn desktop_body(
        &mut self,
        ui: &mut Ui<'_>,
        s: &State,
        w: f32,
        ime: bool,
        reveal: Option<Reveal>,
    ) {
        if self.spec.hook == Hook::Flow {
            ui.row().fill().py(10).gap(22).children(|ui| {
                ui.scroll()
                    .w((w * 0.53).floor())
                    .h_fill()
                    .gap(11)
                    .children(|ui| {
                        self.desktop_steps(ui, s, ime, reveal);
                    });
                ui.column().w(1).h_fill().bg(STROKE);
                ui.scroll()
                    .fill()
                    .gap(10)
                    .children(|ui| sample::flow(ui, s, &self.definition()));
            });
            return;
        }
        line(ui);
        let copy = self.spec.hook == Hook::Copy;
        let short = copy || self.spec.hook == Hook::Save && ui.window_size().1 < 590.;
        ui.scroll()
            .fill()
            .gap(if short { 2 } else { 8 })
            .py(if short { 2 } else { 12 })
            .children(|ui| {
                self.desktop_conditions(ui, s, ime, reveal);
                line(ui);
                if self.spec.hook == Hook::Save {
                    self.save_options(ui, s, ime, true);
                    return;
                }
                if self.spec.hook == Hook::Block {
                    ui.column()
                        .w_fill()
                        .rounded(9)
                        .bg(WASH)
                        .p(15)
                        .gap(6)
                        .children(|ui| {
                            ui.text("命中时禁止保存").font_semibold();
                            note(ui, "无法判定时仍会阻止保存，暂停普通规则不会停用这项保护。");
                        });
                    return;
                }
                ui.row().w_fill().gap(12).items_start().children(|ui| {
                    ui.column().w(106).children(|ui| {
                        ui.row().h(14);
                        ui.text("顺序动作").text_size(16).font_bold();
                    });
                    ui.column()
                        .w_fill()
                        .gap(4)
                        .children(|ui| self.desktop_steps(ui, s, ime, reveal));
                });
                if self.spec.hook == Hook::Copy {
                    sample::copy(ui, s, &self.spec);
                }
            });
    }

    fn desktop_conditions(
        &mut self,
        ui: &mut Ui<'_>,
        s: &State,
        ime: bool,
        reveal: Option<Reveal>,
    ) {
        let paste = self.spec.hook == Hook::Paste;
        if self.spec.hook == Hook::Save && self.spec.conditions.has_target() {
            note(ui, "已保留粘贴规则的条件，不能将目标应用用作保存条件。");
            return;
        }
        let group = &mut self.spec.conditions;
        let choices = [
            Field::Source,
            Field::Target,
            Field::Kind,
            Field::Contains,
            Field::Regex,
        ]
        .into_iter()
        .filter(|f| *f != Field::Target || paste)
        .map(|f| (f, f.label()))
        .collect::<Vec<_>>();
        let mut remove = None;
        let mut reset = None;
        let mut focused = None;
        for (i, test) in group.tests.iter_mut().enumerate() {
            let label = format!("条件 {}", i + 1);
            let inactive = !paste && test.field == Field::Target;
            ui.key(("condition", i), |ui| {
                ui.row()
                    .w_fill()
                    .h(45)
                    .gap(10)
                    .items_center()
                    .children(|ui| {
                        ui.text(i + 1)
                            .w(35)
                            .text_color(MUTED)
                            .text_align(cpui::Align::Center);
                        if ui
                            .select(
                                &mut test.field,
                                if inactive { &TARGET_ROW[..] } else { &choices },
                            )
                            .w(205)
                            .aria_label(format!("{label} · 字段"))
                            .disabled(ime || inactive)
                            .changed()
                        {
                            test.value = if test.field == Field::Kind {
                                "text".into()
                            } else {
                                String::new()
                            };
                            reset = Some(i);
                        }
                        let (yes, no) = match test.field {
                            Field::Kind => ("属于", "不属于"),
                            Field::Contains => ("包含", "不包含"),
                            Field::Regex => ("匹配", "不匹配"),
                            _ => ("等于", "不等于"),
                        };
                        ui.select(&mut test.not, &[(false, yes), (true, no)])
                            .w(150)
                            .aria_label(format!("{label} · 取反"))
                            .disabled(ime || inactive);
                        let value = if test.field == Field::Kind {
                            let mut kind = test.value.as_str();
                            let v = ui
                                .select(&mut kind, &KINDS)
                                .w_fill()
                                .disabled(ime)
                                .aria_label(format!("{label} · 内容类型"))
                                .response();
                            if v.changed() {
                                test.value = kind.into();
                            }
                            v
                        } else {
                            let v = ui
                                .text_input(&mut test.value)
                                .w_fill()
                                .disabled(inactive)
                                .aria_label(format!("{label} · 值"))
                                .placeholder(placeholder(test.field))
                                .aria_description(test.field.hint())
                                .max_length(4097)
                                .response();
                            if v.changed() {
                                self.typing = Some(i + 1);
                            }
                            v
                        };
                        if apps::pick(ui, s, test.field, &mut test.value, &label, ime || inactive) {
                            reset = Some(i);
                        }
                        if reveal == Some(Reveal::Condition(i)) {
                            ui.scroll_into_view(&value);
                        }
                        if value.focused() && !matches!(test.field, Field::Target | Field::Source) {
                            focused = Some(test.field.hint());
                        }
                        if tool(ui, I::Minus, &label, "移除", ime) {
                            remove = Some(i);
                        }
                    });
            });
        }
        ui.row()
            .w_fill()
            .h(34)
            .gap(15)
            .items_center()
            .children(|ui| {
                ui.row().w(23);
                if ui
                    .button("添加条件")
                    .small()
                    .link()
                    .icon(I::Plus)
                    .disabled(ime || group.tests.len() >= MAX_TESTS)
                    .clicked()
                {
                    reset = Some(group.tests.len());
                    group.tests.push(empty_test());
                }
                ui.spacer();
                let prompt = if !paste && group.has_target() {
                    Some(PASTE_TARGET)
                } else if group.tests.iter().any(pending_source) {
                    Some(SOURCE_CHOICE)
                } else if group.tests.iter().any(name_warning) {
                    Some(WINDOWS_NAME)
                } else {
                    None
                };
                let summary = condition_hint(group, self.spec.hook);
                let help = prompt.or(focused).or(summary.as_deref()).unwrap_or(
                    if self.spec.hook == Hook::Save {
                        "条件按待存副本判断。"
                    } else {
                        "条件始终根据原始内容判断。"
                    },
                );
                ui.text(help)
                    .text_size(13)
                    .text_color(if prompt.is_some() { WARN } else { MUTED });
            });
        if let Some(i) = remove {
            group.tests.remove(i);
            reset = Some(i.saturating_sub(1));
        }
        if let Some(i) = reset {
            self.reset_fields(ui, Some(Reveal::Condition(i)));
        }
    }

    fn desktop_steps(&mut self, ui: &mut Ui<'_>, s: &State, ime: bool, reveal: Option<Reveal>) {
        let count = self.spec.steps.len();
        let opts = operations(s, self.id, &self.spec.steps);
        let flow = self.spec.hook == Hook::Flow;
        let copy = self.spec.hook == Hook::Copy;
        let mut requested = None;
        for (i, step) in self.spec.steps.iter_mut().enumerate() {
            let label = format!("动作 {}", i + 1);
            ui.key(("step", i), |ui| {
                ui.row()
                    .w_fill()
                    .h(if flow { 78 } else { 54 })
                    .px(10)
                    .items_center()
                    .gap(5)
                    .rounded(10)
                    .border(
                        1,
                        if flow && i == 0 && step.enabled {
                            TEAL
                        } else {
                            STROKE
                        },
                    )
                    .bg(if flow && i != 0 { WHITE } else { WASH })
                    .children(|ui| {
                        ui.text(format!("{:02}", i + 1))
                            .font_semibold()
                            .w(24)
                            .text_color(TEAL);
                        ui.column().w_fill().gap(4).children(|ui| {
                            ui.select(&mut step.op, &opts)
                                .w_fill()
                                .small()
                                .aria_label(format!("{label} · 操作"))
                                .disabled(ime);
                            if flow {
                                ui.text(description(step.op))
                                    .text_color(MUTED)
                                    .text_size(13)
                                    .w_fill()
                                    .truncate();
                            }
                        });
                        if let Some(change) = upgrade_choice(ui, s, step, i, ime) {
                            requested = Some(change);
                        }
                        if copy {
                            let routes = [
                                (Route::History, "仅历史"),
                                (Route::System, "仅剪贴板"),
                                (Route::Both, "两处"),
                            ];
                            ui.select(&mut step.route, &routes)
                                .w(118)
                                .small()
                                .aria_label(format!("{label} · 去向"))
                                .disabled(ime);
                        } else if !flow {
                            ui.text(description(step.op))
                                .w(188)
                                .truncate()
                                .tooltip(description(step.op))
                                .text_size(13)
                                .text_color(MUTED);
                        }
                        if tool(ui, I::ArrowUp, &label, "上移", ime || i == 0) {
                            requested = Some(Edit::Swap(i, i - 1));
                        }
                        if tool(ui, I::ArrowDown, &label, "下移", ime || i + 1 == count) {
                            requested = Some(Edit::Swap(i, i + 1));
                        }
                        if tool(ui, I::Copy, &label, "复制", ime || count >= MAX_STEPS) {
                            requested = Some(Edit::Copy(i));
                        }
                        if tool(ui, I::Trash, &label, "移除", ime) {
                            requested = Some(Edit::Remove(i));
                        }
                        let toggle = ui
                            .switch(&mut step.enabled, "")
                            .aria_label(format!("{label} · 启用"))
                            .min_h(32)
                            .disabled(ime)
                            .response();
                        if reveal == Some(Reveal::Action(i)) {
                            ui.scroll_into_view(&toggle);
                        }
                    });
            });
        }
        ui.row()
            .w_fill()
            .h(34)
            .gap(12)
            .items_center()
            .children(|ui| {
                let add = ui
                    .button("添加动作")
                    .icon(I::Plus)
                    .small()
                    .disabled(ime || count >= MAX_STEPS);
                if (if flow { add.outline() } else { add.link() }).clicked() {
                    requested = Some(Edit::Add);
                }
                if !flow {
                    hint(
                        ui,
                        if copy {
                            "历史与剪贴板按各自步骤处理。"
                        } else {
                            "仅影响本次粘贴，历史原文保持不变。"
                        },
                    );
                }
            });
        if let Some(edit) = requested {
            let i = edit.apply(&mut self.spec.steps);
            self.reset_fields(ui, Some(Reveal::Action(i)));
        }
    }

    pub(super) fn desktop_footer(&mut self, ui: &mut Ui<'_>, s: &State, ime: bool) -> Decision {
        let mut next = Decision::Stay;
        line(ui);
        if let Some(error) = self.error {
            ui.text(error).text_color(WARN).text_size(13).w_fill();
        }
        let disabled =
            ime || s.is_saving() || s.busy() || s.updating_rules() || s.updating_templates();
        let block = save::issue(&self.spec, s.is_saved(), false);
        let trial = save::issue(&self.spec, s.is_saved(), true);
        ui.row()
            .w_fill()
            .h(60)
            .gap(12)
            .items_center()
            .children(|ui| {
                self.example_button(ui, false, disabled);
                if self.spec.hook == Hook::Save {
                    ui.text(save::STOP).font_medium().text_color(MUTED);
                    ui.switch(&mut self.spec.stop, "")
                        .aria_label(save::STOP)
                        .min_h(32)
                        .disabled(ime);
                    if let Some(issue) = trial {
                        ui.text(issue)
                            .text_size(13)
                            .line_height(17)
                            .text_color(WARN)
                            .w_fill();
                    } else {
                        hint(ui, "联测通过后才可发布");
                    }
                } else if matches!(self.spec.hook, Hook::Copy | Hook::Paste) {
                    ui.text("命中后停止其他普通规则")
                        .font_medium()
                        .text_color(MUTED);
                    ui.switch(&mut self.spec.stop, "")
                        .aria_label("命中后停止")
                        .min_h(32)
                        .disabled(ime);
                } else if let Some(note) = self.conversion_note() {
                    ui.text(note).text_size(13).w_fill().text_color(WARN);
                } else {
                    hint(
                        ui,
                        if self.spec.hook == Hook::Block {
                            "禁止保存不随普通规则暂停"
                        } else {
                            "已发布的引用保持原版本"
                        },
                    );
                }
                if trial.is_none() {
                    ui.spacer();
                }
                if ui.button("取消").ghost().disabled(ime).clicked() {
                    next = Decision::Cancel;
                }
                if ui
                    .button("保存草稿")
                    .w(131)
                    .outline()
                    .disabled(disabled || block.is_some())
                    .clicked()
                {
                    next = Decision::Save;
                }
                let pending = self.spec.hook != Hook::Flow
                    && self.spec.conditions.tests.iter().any(pending_source);
                if ui
                    .button("模拟运行")
                    .w(178)
                    .primary()
                    .disabled(disabled || pending || trial.is_some())
                    .tooltip(trial.unwrap_or(if pending {
                        SOURCE_CHOICE
                    } else {
                        "先保存草稿，再用独立样本联测。不会直接启用。"
                    }))
                    .clicked()
                {
                    next = Decision::Simulate;
                }
            });
        next
    }
}

fn description(op: Op) -> &'static str {
    match op {
        Op::Workflow(_) => "按固定版本执行",
        Op::Template(_) => "套用指定版本的模板",
        Op::Transform(action) => match action {
            Action::Trim => "仅去掉整段首尾空白",
            Action::TrimLines => "逐行处理，保留换行",
            Action::RemoveEmpty => "跳过只含空格的行",
            Action::Deduplicate => "按首次出现的顺序保留",
            Action::CleanLink => "保留疑似签名链接",
            Action::PrettyJson | Action::CompactJson => "仅调整结构空白",
            Action::Markdown => "忽略样式和链接地址",
            Action::Upper | Action::Lower => "转换字母大小写",
            Action::JoinLines => "合并文字中的断行",
            Action::Template => "使用已发布的模板",
        },
    }
}
