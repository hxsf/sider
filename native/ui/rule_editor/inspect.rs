//! A draft readout. Follow immutable flow pins, not the newest publication.
//! Never execute the displayed actions or copy a referenced flow into a rule.
use super::*;
use cliploom::rules::{Call, plan};
use std::fmt::Write;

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
        if self.spec.hook == Hook::Block || self.spec.steps.is_empty() {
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
        if !self.inspecting {
            return false;
        }
        self.inspecting = false;
        self.reset_fields(ui, None);
        true
    }
    pub(super) fn inspect(&mut self, ui: &mut Ui<'_>, s: &State, ime: bool) {
        let mut spec = self.definition();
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
                    .button("返回编辑")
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
