//! U30 resolves the exact immutable version, never a working draft by name.
use super::*;
use crate::ui::rule_editor::save;
use cliploom::rules::{
    Op, Route, Step,
    conditions::{Field, MatchMode, Test, kind_label},
    plan,
};
use cliploom::transform::Action;

impl Panel {
    pub(in crate::ui) fn open_published_rule(&mut self, ui: &mut Ui<'_>, s: &mut State, pin: Pin) {
        if self.rules.is_some()
            || s.busy()
            || s.demo
            || s.library_blocked()
            || s.screen != Screen::Preview
            || s.editing_copy()
            || s.trying_template()
            || s.updating_rules()
            || !s.preview().is_some_and(|p| {
                !p.pending
                    && Some(p.view) == s.selected.ready()
                    && s.selected_row()
                        .is_some_and(|row| row.id == p.view.entry && row.applied.contains(&pin))
            })
        {
            return;
        }
        let Some(spec) = s.rules().pinned(pin) else {
            return;
        };
        let flow = spec.hook == Hook::Flow;
        s.show_settings();
        self.open_rules(ui, s, None);
        if let Some(m) = &mut self.rules {
            m.page = Page::Published(pin, false);
            self.workflows = flow;
        }
    }
}

// The current rule and its saved draft may both have different names from
// this version. Never infer the identity or availability of an action from
// the displayed name, position or the newest entry.
pub(super) fn detail(
    ui: &mut Ui<'_>,
    s: &State,
    pin: Pin,
    from_versions: bool,
    busy: bool,
    w: f32,
    reason: Option<matches::Reason>,
) -> Event {
    let book = s.rules();
    let (Some(r), Some(spec)) = (book.record(pin.id), book.pinned(pin)) else {
        return Event::Back;
    };
    let current = r.active == Some(pin.revision);
    let flow = spec.hook == Hook::Flow;
    let compact = w < 640.;
    let multiple = reason.is_some_and(|r| r.multiple);
    let back_label = if multiple {
        "返回命中列表"
    } else if from_versions {
        "返回版本列表"
    } else {
        "返回规则列表"
    };
    let name_in_body = compact || reason.is_some() && spec.name.chars().count() > 16;
    let cannot_test = save::issue(spec, s.is_saved(), true).is_some();
    let full = management::shows_rail(ui.window_size().0, ui.window_size().1);
    let (status, color, bg) = if !current {
        ("历史版", MUTED, WASH)
    } else if flow {
        ("供引用", TEAL, PALE)
    } else if !r.enabled {
        ("已停用", MUTED, WASH)
    } else if spec.hook == Hook::Block {
        ("保护中", WARN, Color::hex(0xffeee6))
    } else if book.paused {
        ("已暂停", WARN, Color::hex(0xffeee6))
    } else {
        ("已启用", TEAL, PALE)
    };
    let mut next = Event::Stay;
    ui.row()
        .w_fill()
        .h(if full { 60 } else { 37 })
        .gap(12)
        .items_center()
        .children(|ui| {
            if !full && icon_btn(ui, I::ArrowLeft, back_label) {
                next = Event::Back;
            }
            let title = ui
                .text(if !name_in_body {
                    spec.name.as_str()
                } else if spec.hook == Hook::Save {
                    "保存前整理 · 只读"
                } else if flow {
                    "工作流详情"
                } else {
                    "规则详情"
                })
                .font_bold()
                .text_size(if full { 23 } else { 16 })
                .truncate()
                .tooltip(&spec.name);
            if full {
                title.w((w * 0.40).floor());
            } else {
                title.w_fill();
            }
            chip(ui, &format!("{status} v{}", pin.revision), color, bg);
            if full {
                ui.spacer();
                ui.text(if spec.hook == Hook::Paste {
                    "增强粘贴前"
                } else {
                    spec.hook.label()
                })
                .text_size(15)
                .text_color(MUTED)
                .font_medium();
                if icon_btn(ui, I::ArrowLeft, back_label) {
                    next = Event::Back;
                }
            } else if !compact {
                hint(ui, spec.hook.label());
            }
        });
    if !matches!(next, Event::Stay) {
        return next;
    }
    line(ui);
    ui.key(("version-body", pin), |ui| {
        ui.scroll()
            .fill()
            .py(if full { 12 } else { 3 })
            .gap(if full { 10 } else { 3 })
            .children(|ui| {
                if name_in_body {
                    ui.text(&spec.name).w_fill().font_semibold();
                    if compact && spec.hook != Hook::Save && reason.is_none() {
                        hint(ui, format!("只读   /   {}", spec.hook.label()));
                    }
                }
                if let Some(why) = reason {
                    ui.text(format!("本次判定 · {}", why.label(spec)))
                        .w_fill()
                        .text_size(if full { 16 } else { 13 })
                        .font_semibold()
                        .text_color(TEAL);
                }
                if !current && let Some(active) = r.active {
                    ui.text(format!(
                        "当前版本为 v{active}。这里展示的是 v{} 的已发布配置。",
                        pin.revision
                    ))
                    .text_color(MUTED)
                    .w_fill()
                    .text_size(14);
                }
                if r.draft.is_some() && !multiple {
                    ui.text(if reason.is_some() {
                        "另有未发布草稿。继续编辑会打开草稿。"
                    } else {
                        "另有未发布草稿。继续编辑会打开已有草稿，不会覆盖它。"
                    })
                    .text_color(WARN)
                    .w_fill()
                    .text_size(14);
                }
                if flow {
                    hint(ui, "此工作流仅供规则或其他工作流按指定版本引用。");
                } else {
                    conditions(ui, spec, compact, full, reason.and_then(|r| r.at));
                }
                if spec.hook == Hook::Save {
                    save_policy(ui, spec, full);
                } else {
                    for (i, step) in spec.steps.iter().enumerate() {
                        operation(ui, s, i + 1, step, spec.hook, full);
                    }
                }
                if full {
                    ui.row().h(6);
                }
                explanation(ui, spec);
                if spec.hook == Hook::Copy
                    && spec
                        .steps
                        .iter()
                        .any(|t| t.enabled && t.route != Route::History)
                {
                    hint(
                        ui,
                        if !s.can_writeback() {
                            "当前设备或记录方式不支持自动回写。"
                        } else if !s.writeback_enabled() {
                            "本次未开启剪贴板回写。"
                        } else {
                            "本次允许回写，执行前仍需检查格式与剪贴板状态。"
                        },
                    );
                }
            });
    });
    line(ui);
    if multiple {
        hint(ui, "仅查看本次命中。粘贴需重新呼出面板。");
        return next;
    }
    ui.key(
        (
            "version-actions",
            pin,
            r.active,
            r.enabled,
            r.draft.is_some(),
        ),
        |ui| {
            ui.row()
                .w_fill()
                .h(if full { 64 } else { 38 })
                .gap(if compact { 5 } else { 12 })
                .items_center()
                .children(|ui| {
                    if spec.stop && spec.hook != Hook::Save {
                        let b = ui
                            .button(if compact {
                                "停止示例"
                            } else {
                                "查看冲突示例"
                            })
                            .aria_label("查看冲突示例")
                            .outline()
                            .disabled(busy);
                        if (if full { b.w(185) } else { b.small() }).clicked() {
                            next = Event::Open(Page::StopExample(pin, from_versions));
                            return;
                        }
                    } else if current {
                        let b = ui
                            .button(if compact { "联测" } else { "联测当前版" })
                            .aria_label("联测当前版")
                            .outline()
                            .disabled(busy || cannot_test);
                        if (if full { b.w(165) } else { b.small() }).clicked() {
                            next = Event::Open(Page::Simulate(Box::new(Lab::new(
                                r,
                                spec,
                                Change::Activate(pin),
                            ))));
                            return;
                        }
                    }
                    ui.spacer();
                    if !current || !flow {
                        let (label, short) = if !current {
                            ("联测切换", "切换")
                        } else if r.enabled {
                            ("停用规则", "停用")
                        } else {
                            ("联测启用", "启用")
                        };
                        let b = ui
                            .button(if compact { short } else { label })
                            .aria_label(label)
                            .outline()
                            .disabled(busy || cannot_test && (!current || !r.enabled));
                        if (if full { b.w(128) } else { b.small() }).clicked() {
                            next = if !current {
                                Event::Open(Page::Simulate(Box::new(Lab::new(
                                    r,
                                    spec,
                                    Change::Activate(pin),
                                ))))
                            } else if !r.enabled {
                                Event::Open(Page::Simulate(Box::new(Lab::new(
                                    r,
                                    spec,
                                    Change::Enable(r.id, true),
                                ))))
                            } else if spec.hook == Hook::Block {
                                Event::Open(Page::Confirm(Confirm::DisableBlock(r.id)))
                            } else {
                                Event::Change(
                                    Change::Enable(r.id, false),
                                    None,
                                    "已停用，原有版本保留",
                                )
                            };
                            return;
                        }
                    }
                    let (label, short) = if r.draft.is_some() {
                        ("继续编辑草稿", "继续编辑")
                    } else {
                        ("新建版本草稿", "新建草稿")
                    };
                    let b = ui
                        .button(if compact { short } else { label })
                        .aria_label(label)
                        .primary()
                        .tooltip(if r.draft.is_some() {
                            "打开原有草稿"
                        } else {
                            "以本页版本为起点，保存前不更改规则"
                        })
                        .disabled(busy);
                    if (if full { b.w(158) } else { b.small() }).clicked() {
                        next = Event::Open(Page::editor(
                            Some(r.id),
                            r.draft.as_ref().unwrap_or(spec).clone(),
                        ));
                    }
                });
        },
    );
    next
}

fn conditions(ui: &mut Ui<'_>, spec: &Spec, compact: bool, full: bool, decisive: Option<usize>) {
    let conditions = &spec.conditions;
    if conditions.tests.is_empty() {
        hint(
            ui,
            if conditions.mode == MatchMode::All {
                "没有条件，匹配全部内容。"
            } else {
                "未设置条件，不会命中。"
            },
        );
        return;
    }
    for (i, test) in conditions.tests.iter().enumerate() {
        let (name, value, reason) = describe(test);
        let last = i + 1 == conditions.tests.len();
        let rule = if conditions.mode == MatchMode::All {
            "以上条件全部满足时执行"
        } else {
            "满足任一条件时执行"
        };
        let detail = match (reason, last) {
            ("", true) => rule.into(),
            (_, true) => format!("{reason}。{rule}"),
            _ => reason.into(),
        };
        let row = ui
            .row()
            .min_h(if full {
                39
            } else if compact {
                22
            } else {
                25
            })
            .items_center()
            .gap(if compact { 6 } else { 14 });
        row.w_fill().children(|ui| {
            ui.text(name)
                .w(if compact { 68 } else { 145 })
                .text_size(if compact { 13 } else { 15 })
                .font_medium()
                .text_color(MUTED);
            ui.rich_text::<()>(|t| {
                if Some(i) == decisive {
                    t.text("命中 · ").font_bold();
                }
                t.text(&value).font_bold();
                if !detail.is_empty() {
                    t.text(format!("    ·    {detail}"));
                }
            })
            .w_fill()
            .text_size(if full {
                16
            } else if compact {
                13
            } else {
                14
            })
            .line_height(if full { 22 } else { 18 });
        });
    }
}

fn describe(test: &Test) -> (&'static str, String, &'static str) {
    let (name, positive, negative, note) = match test.field {
        Field::Source => ("复制来源", "", "不等于 ", "需要已确认的应用身份"),
        Field::Target => ("目标应用", "", "不等于 ", "每次增强粘贴前核对目标应用"),
        Field::Kind => ("内容类型", "", "不属于 ", ""),
        Field::Contains => ("文字内容", "包含 ", "不包含 ", "区分大小写"),
        Field::Regex => ("正则表达式", "", "不匹配 ", ""),
    };
    let value = if test.field == Field::Kind {
        kind_label(&test.value).unwrap_or(&test.value)
    } else {
        &test.value
    };
    (
        name,
        format!("{}{value}", if test.not { negative } else { positive }),
        note,
    )
}

fn operation(ui: &mut Ui<'_>, s: &State, i: usize, step: &Step, hook: Hook, full: bool) {
    let (title, details) = match step.op {
        Op::Transform(action) => (
            action.title().to_owned(),
            match action {
                Action::CleanLink => "保留其他字段、原始编码与锚点，疑似签名链接跳过清理。",
                Action::Trim => "只移除整段首尾空白。",
                Action::TrimLines => "逐行清理行首和行尾，保留换行。",
                Action::RemoveEmpty => "移除空行与只含空白的行。",
                Action::Deduplicate => "按首次出现的顺序保留。",
                Action::JoinLines => "合并断行。",
                Action::PrettyJson | Action::CompactJson => "只调整结构空白，保留原始数字精度。",
                Action::Markdown => "保留常用排版和链接文字，忽略样式与链接地址。",
                Action::Upper | Action::Lower => "按纯文本处理字母大小写。",
                Action::Template => "套用指定模板。",
            }
            .to_owned(),
        ),
        Op::Template(pin) => {
            let name = plan::definition(pin, s.templates())
                .map_or_else(|| "未找到指定版本".into(), |def| def.name.clone());
            (
                format!("模板 · {name}"),
                format!(
                    "固定引用模板 #{} · v{}{}",
                    pin.id,
                    pin.revision,
                    rule_editor::pin_hint(s, step.op)
                ),
            )
        }
        Op::Workflow(pin) => {
            let name = s
                .rules()
                .pinned(pin)
                .map_or("未找到指定版本", |spec| spec.name.as_str());
            (
                format!("工作流 · {name}"),
                format!(
                    "固定引用工作流 #{} · v{}{}",
                    pin.id,
                    pin.revision,
                    rule_editor::pin_hint(s, step.op)
                ),
            )
        }
    };
    let badge = if !step.enabled {
        "已停用"
    } else if hook == Hook::Copy {
        step.route.label()
    } else {
        "本地动作"
    };
    ui.row()
        .w_fill()
        .min_h(if full { 78 } else { 52 })
        .gap(12)
        .p(if full { 14 } else { 6 })
        .rounded(11)
        .border(1, STROKE)
        .bg(WASH)
        .items_center()
        .children(|ui| {
            ui.row()
                .size(34, 34)
                .rounded(17)
                .center()
                .bg(PALE)
                .children(|ui| {
                    ui.text(format!("{i:02}"))
                        .font_bold()
                        .text_size(14)
                        .text_color(TEAL);
                });
            ui.column()
                .w_fill()
                .gap(if full { 6 } else { 3 })
                .children(|ui| {
                    ui.row().w_fill().gap(10).items_center().children(|ui| {
                        ui.text(&title)
                            .w_fill()
                            .font_bold()
                            .text_size(if full { 17 } else { 14 });
                        ui.text(badge)
                            .text_size(13)
                            .text_color(if step.enabled { TEAL } else { MUTED })
                            .font_medium();
                    });
                    ui.text(format!(
                        "步骤 #{} · 动作 v{} · {details}",
                        step.id, step.action_version
                    ))
                    .w_fill()
                    .text_color(MUTED)
                    .text_size(if full { 14 } else { 13 });
                });
        });
}

fn save_policy(ui: &mut Ui<'_>, spec: &Spec, full: bool) {
    ui.column()
        .w_fill()
        .bg(WASH)
        .rounded(10)
        .border(1, STROKE)
        .p(if full { 16 } else { 8 })
        .gap(if full { 12 } else { 4 })
        .children(|ui| {
            for (label, value) in [
                (
                    "加入分组",
                    if spec.save.group.is_empty() {
                        "本规则不指定分组"
                    } else {
                        spec.save.group.as_str()
                    },
                ),
                (
                    "富文本",
                    if spec.save.plain_text {
                        "只保留纯文本"
                    } else {
                        "本规则不限制格式"
                    },
                ),
            ] {
                ui.row().w_fill().gap(10).items_start().children(|ui| {
                    ui.text(label)
                        .w(if full { 130 } else { 76 })
                        .text_color(MUTED);
                    ui.text(value).w_fill().font_semibold();
                });
            }
        });
}

fn explanation(ui: &mut Ui<'_>, spec: &Spec) {
    let (title, note) = match spec.hook {
        Hook::Block => (
            "禁止保存",
            "命中或无法判定时，不保存、不回写。已启用的保护不随普通规则暂停。",
        ),
        Hook::Flow => (
            "按版本调用",
            "发布新版本不会改变旧引用。已停用的步骤仍保留在定义中。",
        ),
        Hook::Save => (
            if spec.stop {
                "命中后停止后续保存规则"
            } else {
                "命中后继续检查保存规则"
            },
            "按待存副本判断。不改系统剪贴板，不自动收藏。禁止保存仍生效。",
        ),
        _ if spec.stop => (
            "命中后停止其他普通规则",
            "本规则内的动作继续执行。同一时机的后续普通规则将停止，隐私保护仍生效。",
        ),
        _ => (
            "命中后继续",
            "继续检查同一时机的后续规则。各项条件仍依据初始内容判断。",
        ),
    };
    callout(ui, title, note);
}

fn callout(ui: &mut Ui<'_>, title: &str, body: &str) {
    let full = management::shows_rail(ui.window_size().0, ui.window_size().1);
    ui.column()
        .w_fill()
        .p(if full { 15 } else { 7 })
        .gap(if full { 7 } else { 3 })
        .bg(Color::hex(0xeaf6f1))
        .rounded(10)
        .children(|ui| {
            ui.text(title)
                .w_fill()
                .text_size(if full { 16 } else { 14 })
                .font_bold()
                .text_color(TEAL);
            ui.text(body)
                .w_fill()
                .text_size(if full { 14 } else { 13 })
                .line_height(if full { 20 } else { 17 });
        });
}

pub(super) fn example(ui: &mut Ui<'_>, s: &State, pin: Pin, w: f32) -> Event {
    let Some(spec) = s.rules().pinned(pin).filter(|spec| spec.stop) else {
        return Event::Back;
    };
    ui.row()
        .w_fill()
        .h(40)
        .items_center()
        .gap(8)
        .children(|ui| {
            ui.text("停止规则与后续步骤")
                .font_bold()
                .text_size(if w < 640. { 16 } else { 21 });
            ui.spacer();
            chip(ui, "示例", TEAL, PALE);
        });
    ui.scroll().fill().gap(12).children(|ui| {
        ui.text("假设同一内容同时满足两条已启用的普通规则。以下只说明顺序，不会运行或修改规则。")
            .text_color(MUTED)
            .w_fill();
        callout(
            ui,
            &format!("01    「{}」v{} 先命中", spec.name, pin.revision),
            "执行完这条规则内的步骤后，停止同一时机的后续普通规则。",
        );
        callout(
            ui,
            "02    后面的规则未到达",
            "即使后面的条件也满足，后续规则仍不会执行。可以在联测页核对实际顺序。",
        );
    });
    if ui.button("返回版本详情").outline().clicked() {
        Event::Back
    } else {
        Event::Stay
    }
}
