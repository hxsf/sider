//! The published version and an unapplied draft can exist side by side.
use super::*;
use crate::ui::rule_editor::save;
use cliploom::rules::{Op, Route};

pub(super) fn index(
    ui: &mut Ui<'_>,
    s: &State,
    w: f32,
    busy: bool,
    notice: Option<(&'static str, Color)>,
    filter: Option<bool>,
) -> Event {
    let book = s.rules();
    let flows = filter == Some(true);
    let narrow = w < 640.;
    let visible: Vec<usize> = book
        .entries
        .iter()
        .enumerate()
        .filter_map(|(i, r)| {
            let flow = r
                .draft
                .as_ref()
                .or_else(|| r.published())
                .is_some_and(|s| s.hook == Hook::Flow);
            filter.is_none_or(|f| f == flow).then_some(i)
        })
        .collect();
    let full = book.entries.len() >= 64;
    let new_save = |ui: &mut Ui<'_>| {
        !flows
            && s.is_saved()
            && ui
                .button("新建保存规则")
                .small()
                .outline()
                .tooltip("在本机历史中分组或仅保留纯文本，不改写剪贴板")
                .disabled(busy || full)
                .clicked()
    };
    let mut event = Event::Stay;
    ui.row()
        .w_fill()
        .h(36)
        .gap(if narrow { 4 } else { 8 })
        .items_center()
        .children(|ui| {
            if icon_btn(ui, I::ArrowLeft, "返回偏好设置") {
                event = Event::Back;
            }
            ui.text(match filter {
                Some(true) => "可复用流程",
                Some(false) => "我的规则",
                None => "规则与流程",
            })
            .font_semibold()
            .text_size(if narrow { 16 } else { 18 });
            if !narrow {
                chip(
                    ui,
                    if s.is_saved() {
                        "本机保存"
                    } else {
                        "仅本次"
                    },
                    TEAL,
                    PALE,
                );
                hint(ui, format!("{} / 64", book.entries.len()));
            }
            ui.row().w_fill().h(30).drag_window();
            if !flows && let Some(spec) = s.last_manual_rule() {
                let last = ui
                    .button(if narrow {
                        "上次动作"
                    } else {
                        "上次手动动作"
                    })
                    .aria_label("上次手动动作")
                    .small()
                    .outline()
                    .tooltip("用最近一次成功复制或粘贴的手动配置新建规则，不包含原文和填写值")
                    .disabled(busy || full);
                if last.clicked() {
                    event = Event::Open(Page::reuse(s, spec, true));
                }
            }
            let label = if book.paused {
                "恢复普通规则"
            } else {
                "暂停普通规则"
            };
            let toggle = ui.key(("rule-pause", book.revision), |ui| {
                let button = ui
                    .button(label)
                    .small()
                    .outline()
                    .aria_label(label)
                    .tooltip(label)
                    .icon(if book.paused { I::Play } else { I::Pause })
                    .disabled(busy);
                (if narrow { button.icon_only() } else { button }).clicked()
            });
            if toggle {
                event = Event::Change(
                    Change::Pause(!book.paused),
                    None,
                    if book.paused {
                        "普通规则已恢复"
                    } else {
                        "普通规则已暂停，禁止保存仍生效"
                    },
                );
            }
            if w >= 740. && new_save(ui) {
                event = save_editor();
            }
            if ui
                .button(if flows {
                    "新建工作流"
                } else {
                    "新建规则"
                })
                .small()
                .primary()
                .disabled(full || busy)
                .clicked()
            {
                let spec = if flows {
                    Spec {
                        save: Default::default(),
                        name: "我的工作流".into(),
                        hook: Hook::Flow,
                        conditions: Default::default(),
                        steps: vec![cliploom::rules::Step::new(Op::Transform(
                            cliploom::transform::Action::Trim,
                        ))],
                        stop: false,
                    }
                } else {
                    Spec::default()
                };
                event = Event::Open(Page::editor(None, spec));
            }
        });
    ui.row()
        .w_fill()
        .h(32)
        .items_center()
        .gap(6)
        .children(|ui| {
            let (msg, color) = if s.updating_rules() {
                ("正在更新规则…", MUTED)
            } else if let Some(status) = notice {
                status
            } else if full {
                ("最多保存 64 条，请先删除不用的规则", WARN)
            } else if book.paused {
                ("普通规则已暂停，禁止保存仍生效", WARN)
            } else if narrow {
                (
                    if s.is_saved() {
                        "本机保存 · 按顺序执行"
                    } else {
                        "仅本次 · 按顺序执行"
                    },
                    MUTED,
                )
            } else {
                ("普通规则从上到下执行。暂停不影响「禁止保存」。", MUTED)
            };
            ui.text(msg)
                .text_size(13)
                .text_color(color)
                .w_fill()
                .truncate()
                .tooltip(msg);
            if flows {
                return;
            }
            if w < 740. && new_save(ui) {
                event = save_editor();
            }
            if s.writeback_enabled() {
                if ui
                    .button("关闭剪贴板回写")
                    .small()
                    .outline()
                    .disabled(busy)
                    .clicked()
                {
                    event = Event::Writeback(false);
                }
            } else if s.can_writeback() {
                if ui
                    .button("开启剪贴板回写…")
                    .small()
                    .outline()
                    .disabled(busy)
                    .clicked()
                {
                    event = Event::Open(Page::Confirm(Confirm::Writeback));
                }
            } else {
                ui.text(if narrow {
                    "不回写"
                } else {
                    "剪贴板回写仅供模拟"
                })
                .tooltip("仅在 Windows 开启本机历史后才能另行允许回写")
                .text_size(13)
                .text_color(MUTED);
            }
        });
    ui.scroll().fill().gap(8).children(|ui| {
        if visible.is_empty() {
            ui.column().w_fill().p(16).gap(8).bg(WHITE).rounded(12).border(1, STROKE)
                .children(|ui| {
                    glyph(ui, I::ListOrdered, 22., TEAL);
                    ui.text(if flows {"创建可复用的顺序动作"} else {"先试一条链接清理规则"}).font_semibold().text_size(16);
                    ui.text(if flows {"点「新建工作流」添加步骤，用样本联测后发布。"} else {"点「新建规则」，保存默认草稿。用示例网址联测，核对历史与剪贴板的变化后再发布。"})
                        .text_color(MUTED).w_fill();
                    ui.text("可复用流程只在其他步骤引用时运行。")
                        .text_color(MUTED).text_size(13).w_fill();
                });
        }
        for (i,&index) in visible.iter().enumerate() {
            let record=&book.entries[index];
            let next = ui.key((book.revision, record.id), |ui| {
                row(ui, record, i, s, w, busy, &visible)
            });
            if !matches!(next, Event::Stay) {
                event = next;
            }
        }
    });
    event
}

fn save_editor() -> Event {
    use cliploom::rules::conditions::{Conditions, Field, Test};
    let spec = Spec {
        name: "整理网页摘录".into(),
        hook: Hook::Save,
        conditions: Conditions {
            tests: vec![Test {
                field: Field::Kind,
                value: "html".into(),
                not: false,
            }],
            ..Default::default()
        },
        steps: vec![],
        stop: false,
        save: Default::default(),
    };
    Event::Open(Page::editor(None, spec))
}

fn description(ui: &mut Ui<'_>, r: &Record, spec: &Spec, paused: bool) {
    let live = r.published();
    // The live status belongs to the published name, even if its draft
    // has already been renamed. Draft actions below still name the draft.
    let title = &live.unwrap_or(spec).name;
    let (status, color) = match live.map(|v| v.hook) {
        None => ("草稿", MUTED),
        Some(Hook::Flow) => ("供引用", TEAL),
        _ if !r.enabled => ("已停用", MUTED),
        Some(Hook::Block) => ("保护中", WARN),
        _ if paused => ("已暂停", WARN),
        _ => ("已启用", TEAL),
    };
    ui.column().w_fill().gap(4).children(|ui| {
        ui.row().w_fill().gap(8).items_center().children(|ui| {
            ui.text(title)
                .w_fill()
                .truncate()
                .font_semibold()
                .tooltip(title);
            ui.text(status)
                .text_color(color)
                .font_medium()
                .text_size(13);
        });
        let info = if let (Some(active), Some(current)) = (r.active, live) {
            if let Some(draft) = &r.draft {
                let stage = if draft.hook == Hook::Save && draft.save.is_empty() {
                    "草稿待补充分组或格式"
                } else {
                    "草稿待发布"
                };
                format!(
                    "当前 v{active} · {}   /   {stage} · {}",
                    current.hook.label(),
                    draft.name
                )
            } else {
                format!("v{active} · {}", details(current))
            }
        } else {
            details(spec)
        };
        let wrap = ui.window_size().0 < 720. && spec.hook == Hook::Save;
        let summary = ui
            .text(&info)
            .w_fill()
            .tooltip(info)
            .text_color(MUTED)
            .text_size(13);
        if wrap {
            summary.line_height(17).line_clamp(2);
        } else {
            summary.truncate();
        }
    });
}

fn details(spec: &Spec) -> String {
    let mut steps = spec.steps.iter().filter(|step| step.enabled);
    let hook = spec.hook.label();
    let count = spec.conditions.tests.len();
    if spec.hook == Hook::Save {
        let mut summary = hook.to_owned();
        if spec.save.is_empty() {
            summary.push_str(" · 待补充分组或格式");
        }
        if !spec.save.group.is_empty() {
            summary.push_str(&format!(" · 分组「{}」", spec.save.group));
        }
        if spec.save.plain_text {
            summary.push_str(" · 仅纯文本");
        }
        if spec.stop {
            summary.push_str(" · 停止后续保存规则");
        }
        return summary;
    }
    let Some(first) = steps.next() else {
        return format!("{hook} · {count} 个条件");
    };
    let mut route = first.route;
    let mut n = 1;
    for step in steps {
        if step.route != route {
            route = Route::Both;
        }
        n += 1;
    }
    let summary = match first.op {
        Op::Transform(action) => action.title().to_owned(),
        Op::Template(pin) => format!("模板 v{}", pin.revision),
        Op::Workflow(pin) => format!("流程 v{}", pin.revision),
    };
    let mut detail = format!("{hook} · {summary}");
    if n > 1 {
        detail.push_str(&format!("等 {n} 步"));
    }
    if spec.hook == Hook::Copy {
        detail.push_str(&format!(" · {}", route.label()));
    }
    if spec.stop {
        detail.push_str(" · 命中后停止");
    }
    detail
}

fn tool(ui: &mut Ui<'_>, label: &str, name: &str, icon: I, disabled: bool) -> bool {
    ui.button(label)
        .aria_label(format!("{label} · {name}"))
        .tooltip(label)
        .small()
        .icon(icon)
        .icon_only()
        .ghost()
        .disabled(disabled)
        .clicked()
}

fn row(
    ui: &mut Ui<'_>,
    r: &Record,
    i: usize,
    s: &State,
    w: f32,
    busy: bool,
    visible: &[usize],
) -> Event {
    let book = s.rules();
    let Some(spec) = r.draft.as_ref().or_else(|| r.published()) else {
        return Event::Stay;
    };
    let name = &spec.name;
    let narrow = w < 700.;
    let mut next = Event::Stay;
    let body = if narrow { ui.column() } else { ui.row() };
    body.w_fill()
        .p(10)
        .gap(8)
        .rounded(12)
        .bg(WHITE)
        .border(1, STROKE)
        .children(|ui| {
            ui.row().w_fill().gap(10).items_center().children(|ui| {
                ui.text(format!("{:02}", i + 1))
                    .text_color(MUTED)
                    .text_size(13);
                description(ui, r, spec, book.paused);
            });
            let tools = |ui: &mut Ui<'_>, next: &mut Event| {
                if tool(ui, "上移规则", name, I::ArrowUp, busy || i == 0) && i > 0 {
                    *next = Event::Change(
                        Change::Move(r.id, visible[i - 1] as isize - visible[i] as isize),
                        None,
                        "已上移",
                    );
                }
                if tool(
                    ui,
                    "下移规则",
                    name,
                    I::ArrowDown,
                    busy || i + 1 == visible.len(),
                ) && i + 1 < visible.len()
                {
                    *next = Event::Change(
                        Change::Move(r.id, visible[i + 1] as isize - visible[i] as isize),
                        None,
                        "已下移",
                    );
                }
                if tool(
                    ui,
                    "复制为新草稿",
                    name,
                    I::Copy,
                    busy || book.entries.len() >= 64,
                ) {
                    let mut copy = spec.clone();
                    copy.name = format!("{} 副本", name.chars().take(37).collect::<String>());
                    *next = Event::Open(Page::editor(None, copy));
                }
                if r.active.is_some() && tool(ui, "查看版本", name, I::Clock, busy) {
                    *next = Event::Open(Page::Versions(r.id));
                }
                if let (Some(revision), Some(current)) = (r.active, r.published()) {
                    let button = ui
                        .button("查看详情")
                        .small()
                        .ghost()
                        .icon(I::Eye)
                        .aria_label(format!("查看详情 · {}", current.name))
                        .tooltip(format!("查看已发布版本 v{revision} · {}", current.name))
                        .disabled(busy);
                    if (if w >= 820. || narrow {
                        button
                    } else {
                        button.icon_only()
                    })
                    .clicked()
                    {
                        *next = Event::Open(Page::Published(Pin { id: r.id, revision }, false));
                    }
                }
                if tool(ui, "删除规则", name, I::Trash, busy) {
                    *next = Event::Open(Page::Confirm(Confirm::Delete(r.id)));
                }
            };
            if narrow {
                ui.row()
                    .w_fill()
                    .gap(4)
                    .items_center()
                    .children(|ui| tools(ui, &mut next));
            } else {
                ui.row()
                    .gap(2)
                    .items_center()
                    .children(|ui| tools(ui, &mut next));
            }
            ui.row().gap(6).items_center().children(|ui| {
                if ui
                    .button("编辑草稿")
                    .aria_label(format!("编辑草稿 · {name}"))
                    .small()
                    .outline()
                    .disabled(busy)
                    .clicked()
                {
                    next = Event::Open(Page::editor(Some(r.id), spec.clone()));
                }
                if let Some(current) = r.published().filter(|v| v.hook != Hook::Flow) {
                    let label = if r.enabled { "停用" } else { "联测启用" };
                    if ui
                        .button(label)
                        .aria_label(format!("{label} · {}", current.name))
                        .small()
                        .outline()
                        .disabled(
                            busy || !r.enabled
                                && save::issue(current, s.is_saved(), true).is_some(),
                        )
                        .clicked()
                    {
                        next = if !r.enabled {
                            simulation(r, current, Change::Enable(r.id, true))
                        } else if current.hook == Hook::Block {
                            Event::Open(Page::Confirm(Confirm::DisableBlock(r.id)))
                        } else {
                            Event::Change(Change::Enable(r.id, false), None, "已停用，原有版本保留")
                        };
                    }
                }
                let issue = save::issue(spec, s.is_saved(), true);
                if r.draft.is_some()
                    && ui
                        .button("联测发布")
                        .aria_label(format!("联测发布 · {name}"))
                        .small()
                        .primary()
                        .tooltip(issue.unwrap_or("先用样本联测，再确认发布"))
                        .disabled(busy || issue.is_some())
                        .clicked()
                {
                    next = simulation(r, spec, Change::Publish(r.id));
                }
            });
        });
    next
}

fn simulation(r: &Record, spec: &Spec, change: Change) -> Event {
    Event::Open(Page::Simulate(Box::new(Lab::new(r, spec, change))))
}

pub(super) fn versions(ui: &mut Ui<'_>, s: &State, id: u64, busy: bool, w: f32) -> Event {
    let Some(r) = s.rules().record(id) else {
        return Event::Back;
    };
    let mut event = Event::Stay;
    ui.row()
        .w_fill()
        .gap(8)
        .h(34)
        .items_center()
        .children(|ui| {
            if icon_btn(ui, I::ArrowLeft, "返回规则列表") {
                event = Event::Back;
            }
            ui.text("已发布版本").text_size(17).font_semibold();
            if w >= 650. {
                hint(ui, "切换前须重新联测，其他规则的固定引用保持不变");
            }
        });
    ui.scroll().fill().gap(8).children(|ui| {
        for (idx, spec) in r.versions.iter().enumerate().rev() {
            let revision = idx as u64 + 1;
            ui.key((id, revision), |ui| {
                ui.row()
                    .w_fill()
                    .p(10)
                    .gap(8)
                    .bg(WHITE)
                    .rounded(12)
                    .border(1, STROKE)
                    .items_center()
                    .children(|ui| {
                        chip(ui, &format!("v{revision}"), TEAL, PALE);
                        ui.column().w_fill().gap(4).children(|ui| {
                            ui.text(&spec.name).truncate().w_fill().font_semibold();
                            ui.text(details(spec))
                                .w_fill()
                                .truncate()
                                .text_size(13)
                                .text_color(MUTED);
                        });
                        let current = r.active == Some(revision);
                        let button = ui
                            .button("查看详情")
                            .small()
                            .ghost()
                            .icon(I::Eye)
                            .aria_label(format!("查看 v{revision} 详情"))
                            .tooltip(format!("只读查看 v{revision}"))
                            .disabled(busy);
                        if (if w < 600. { button.icon_only() } else { button }).clicked() {
                            event = Event::Open(Page::Published(Pin { id, revision }, true));
                        }
                        if ui
                            .button(if current {
                                "联测当前版"
                            } else {
                                "联测切换"
                            })
                            .aria_label(if current {
                                "联测当前版".into()
                            } else {
                                format!("联测切换到 v{revision}")
                            })
                            .outline()
                            .small()
                            .disabled(busy || save::issue(spec, s.is_saved(), true).is_some())
                            .clicked()
                        {
                            event = simulation(r, spec, Change::Activate(Pin { id, revision }));
                        }
                    });
            });
        }
    });
    event
}

pub(super) fn confirm(ui: &mut Ui<'_>, s: &State, action: Confirm, busy: bool) -> Event {
    let (title, explanation, label) = match action {
        Confirm::Writeback => (
            "开启本次剪贴板回写？",
            "处理成功并保存后，符合规则的复制会改系统剪贴板。只在本次运行生效，可随时关闭。",
            "确认开启回写",
        ),
        Confirm::Delete(_) => (
            "删除规则或流程？",
            "会删除草稿和全部已发布版本，无法撤销。其他草稿或版本仍引用的流程不能删除。",
            "确认删除规则",
        ),
        Confirm::DisableBlock(_) => (
            "停用禁止保存规则？",
            "停用后，这条规则将不再阻止新内容进入历史。暂停普通规则也不会恢复这项保护。",
            "确认停用保护",
        ),
    };
    ui.scroll()
        .fill()
        .p(16)
        .gap(12)
        .bg(WHITE)
        .rounded(12)
        .border(1, STROKE)
        .children(|ui| {
            ui.text(title).font_semibold().text_size(18);
            if let Confirm::Delete(id) | Confirm::DisableBlock(id) = action
                && let Some(r) = s.rules().record(id)
            {
                if let Some(spec) = r.published() {
                    ui.text(format!("{} · {}", spec.name, details(spec)))
                        .w_fill()
                        .font_medium();
                }
                if matches!(action, Confirm::Delete(_))
                    && let Some(d) = &r.draft
                {
                    ui.text(format!("草稿 · {}", d.name)).w_fill();
                }
            }
            ui.text(explanation).w_fill().text_color(MUTED);
        });
    let mut event = Event::Stay;
    ui.row()
        .w_fill()
        .h(38)
        .gap(10)
        .items_center()
        .children(|ui| {
            ui.spacer();
            if ui.button("取消").outline().disabled(busy).clicked() {
                event = Event::Back;
            }
            if ui
                .button(label)
                .danger()
                .disabled(busy || matches!(action, Confirm::Writeback) && !s.can_writeback())
                .clicked()
            {
                event = match action {
                    Confirm::Delete(id) => {
                        Event::Change(Change::Delete(id), None, "已删除规则及全部版本")
                    }
                    Confirm::DisableBlock(id) => {
                        Event::Change(Change::Enable(id, false), None, "禁止保存规则已停用")
                    }
                    Confirm::Writeback => Event::Writeback(true),
                };
            }
        });
    event
}
