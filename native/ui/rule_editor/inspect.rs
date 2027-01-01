//! A draft readout. Follow immutable flow pins, not the newest publication.
//! Never execute the displayed actions or copy a referenced flow into a rule.
use super::*;
use cliploom::rules::{Call, plan};
use std::fmt::Write;

// Published flows have already passed the planner's own type checks. Only
// their first active input can conflict with an earlier step in the caller.
pub(in crate::ui) fn requires_html(s: &State, op: Op) -> bool {
    match op {
        Op::Transform(Action::Markdown) => true,
        Op::Workflow(pin) => s
            .rules()
            .pinned(pin)
            .and_then(|flow| plan::resolve(flow, s.rules(), s.templates()).ok())
            .is_some_and(|steps| {
                steps
                    .first()
                    .is_some_and(|p| p.step.op == Op::Transform(Action::Markdown))
            }),
        _ => false,
    }
}

// Explain a rejected plan using the original UI positions. Two steps on
// independent copy lanes are never adjacent, even when drawn side by side.
fn html_conflict(s: &State, spec: &Spec) -> Option<(usize, usize)> {
    for (i, step) in spec.steps.iter().enumerate() {
        if step.enabled
            && requires_html(s, step.op)
            && let Some(prior) = spec.steps[..i].iter().rposition(|p| {
                p.enabled
                    && p.lanes(spec.hook)
                        .iter()
                        .any(|lane| step.lanes(spec.hook).contains(lane))
            })
        {
            return Some((prior, i));
        }
    }
    None
}

pub(in crate::ui) fn path(root: Option<Pin>, calls: &[Call], leaf: &Step) -> String {
    let mut out = String::new();
    if let Some(root) = root {
        let _ = write!(out, "#{} v{} / ", root.id, root.revision);
    }
    for c in calls {
        let _ = write!(
            out,
            "步骤 #{} v{} → 流程 #{} v{} / ",
            c.step, c.action_version, c.flow.id, c.flow.revision
        );
    }
    let _ = write!(out, "步骤 #{} · 动作 v{}", leaf.id, leaf.action_version);
    if let Op::Template(pin) = leaf.op
        && pin.id != 0
    {
        let _ = write!(out, " · 模板 #{} v{}", pin.id, pin.revision);
    }
    out
}

impl Editor {
    pub(super) fn inspect_button(&mut self, ui: &mut Ui<'_>, short: bool, ime: bool) {
        if matches!(self.spec.hook, Hook::Block | Hook::Save) || self.spec.steps.is_empty() {
            return;
        }
        let b = ui
            .button("查看步骤")
            .outline()
            .small()
            .icon(I::ListOrdered)
            .aria_label("查看步骤")
            .tooltip("查看步骤与固定版本")
            .disabled(ime);
        if (if short { b.icon_only() } else { b }).clicked() {
            self.inspecting = true;
            self.reset_fields(ui, None);
        }
    }
    pub(in crate::ui) fn close_inspection(&mut self, ui: &mut Ui<'_>) -> bool {
        if self.inspecting {
            self.inspecting = false;
        } else if self.example.take().is_none() {
            return false;
        }
        self.reset_fields(ui, None);
        true
    }
    pub(super) fn inspect(&mut self, ui: &mut Ui<'_>, s: &State, ime: bool) {
        let mut spec = self
            .example
            .map_or_else(|| self.definition(), |hook| self.example_spec(hook));
        // An incomplete draft's conditions cannot determine whether an
        // action exists. Only the ordered operations are checked here.
        spec.conditions = Default::default();
        let items = plan::resolve(&spec, s.rules(), s.templates());
        let mut back = false;
        ui.row()
            .w_fill()
            .h(42)
            .gap(12)
            .items_center()
            .children(|ui| {
                ui.text("步骤与引用").font_bold().text_size(18);
                ui.text(&spec.name).w_fill().truncate().text_color(MUTED);
                back = ui
                    .button(if self.example.is_some() {
                        "返回示例"
                    } else {
                        "返回编辑"
                    })
                    .small()
                    .outline()
                    .disabled(ime)
                    .clicked();
            });
        if back {
            self.close_inspection(ui);
            return;
        }
        ui.scroll().fill().gap(10).py(10).children(|ui| {
            note(
                ui,
                "按固定版本展开启用的步骤。这里只核对顺序与输入要求，实际结果请在联测中确认。",
            );
            if let Ok(items) = items {
                for (i, p) in items.iter().enumerate() {
                    let step = p.step;
                    let (name, source) = match step.op {
                        Op::Transform(action) => (
                            action.title().to_owned(),
                            match action {
                                Action::Markdown => "原始 HTML → 纯文本 · HTML 最多 2 MiB",
                                Action::CleanLink => {
                                    "上一步的网页链接 → 纯文本 · 最多 16 KiB，签名链接跳过"
                                }
                                Action::CompactJson | Action::PrettyJson => {
                                    "上一步的 JSON → 纯文本 · 最多 2 MiB"
                                }
                                _ => "上一步的文本 → 纯文本 · 最多 2 MiB",
                            },
                        ),
                        Op::Template(pin) => {
                            let Some(d) = plan::definition(pin, s.templates()) else {
                                continue;
                            };
                            let source = if spec.hook == Hook::Copy {
                                "上一步文本、日期或默认值 → 纯文本 · 最多 2 MiB"
                            } else {
                                "按模板取用上一步文本、日期、默认值或本次填写 → 纯文本 · 最多 2 MiB"
                            };
                            (
                                format!(
                                    "模板「{}」v{}{}",
                                    d.name,
                                    pin.revision,
                                    pin_hint(s, step.op)
                                ),
                                source,
                            )
                        }
                        Op::Workflow(_) => unreachable!("expanded to leaves"),
                    };
                    ui.column()
                        .w_fill()
                        .gap(5)
                        .bg(WASH)
                        .rounded(10)
                        .p(12)
                        .children(|ui| {
                            ui.row().w_fill().gap(10).items_center().children(|ui| {
                                ui.text(format!("{:02}    {name}", i + 1))
                                    .font_semibold()
                                    .w_fill();
                                chip(
                                    ui,
                                    if spec.hook == Hook::Copy {
                                        step.route.label()
                                    } else {
                                        spec.hook.label()
                                    },
                                    TEAL,
                                    PALE,
                                );
                            });
                            ui.text(path(None, &p.calls, &step))
                                .w_fill()
                                .text_size(13)
                                .text_color(TEAL);
                            note(ui, source);
                        });
                }
            } else if let Err(error) = items {
                ui.text(error).text_color(WARN).w_fill();
                if let Some((prior, step)) = html_conflict(s, &spec) {
                    ui.text(format!(
                        "第 {} 步已输出纯文本，第 {} 步需要原始 HTML。请调整顺序或去向。",
                        prior + 1,
                        step + 1
                    ))
                    .w_fill()
                    .text_size(14);
                    if ui
                        .button(format!("定位第 {} 步", step + 1))
                        .outline()
                        .small()
                        .disabled(ime)
                        .clicked()
                    {
                        self.inspecting = false;
                        self.example = None;
                        self.reset_fields(ui, Some(Reveal::Action(step)));
                    }
                }
            }
            for step in spec.steps.iter().filter(|p| !p.enabled) {
                note(
                    ui,
                    &format!("{} · 已停用，不参与执行", path(None, &[], step)),
                );
            }
            note(
                ui,
                "每次执行累计输入上限 32 MiB。两个通道分别处理，工作流沿用调用方指定的通道。",
            );
        });
    }
}
