//! Fixed action examples do not evaluate conditions or authorize publication.
use super::*;
use cliploom::{
    rules::plan,
    transform::{json, links, text},
};

struct Sample {
    input: &'static str,
    history: String,
    system: String,
    writes: bool,
}

/// Start a workflow trial with the same public fixture as the draft readout.
/// Never carry an observed payload, condition value or answer to a new trial.
pub(in crate::ui) fn trial_input(s: &State, spec: &Spec) -> Option<&'static str> {
    let linked = spec.hook == Hook::Copy
        && spec
            .steps
            .iter()
            .any(|p| p.enabled && matches!(p.op, Op::Workflow(_)))
        && !spec
            .conditions
            .tests
            .iter()
            .any(|t| t.field == Field::Kind && t.value != "text");
    if spec.hook != Hook::Flow && !linked {
        return None;
    }
    Some(build(s, spec).ok()?.input)
}

fn build(s: &State, spec: &Spec) -> Result<Sample, &'static str> {
    build_sample(s, spec, false)
}

fn build_sample(s: &State, spec: &Spec, compare: bool) -> Result<Sample, &'static str> {
    let actions = Spec {
        hook: spec.hook,
        conditions: Default::default(),
        stop: false,
        steps: spec.steps.clone(),
        ..Spec::default()
    };
    let steps = plan::expand(&actions, s.rules(), s.templates())?;
    // Keep the sample constant across moves so the comparison shows only
    // the effect of the new step order.
    let has = |action| steps.iter().any(|step| step.op == Op::Transform(action));
    let input = if has(Action::CleanLink) {
        "https://example.com/guide?id=42&utm_source=sample#install"
    } else if has(Action::PrettyJson) || has(Action::CompactJson) {
        "{ \"theme\": \"forest\", \"padding\": 16 }"
    } else if has(Action::Upper) || has(Action::Lower) {
        "Cliploom\nPreview"
    } else if compare {
        "会议要点\n  更新安装指南\n\n整理会议记录\n更新安装指南  "
    } else if spec.hook == Hook::Copy {
        "会议要点\n更新安装指南\n整理会议记录\n更新安装指南"
    } else {
        "  更新安装指南\n\n整理会议记录\n更新安装指南  "
    };
    let mut history = input.to_owned();
    let mut system = input.to_owned();
    let mut writes = false;
    for step in steps {
        let Op::Transform(action) = step.op else {
            return Err("模板参数请在模拟运行中核对");
        };
        let run = |v: &str| match action {
            Action::CleanLink => links::clean(v, &[]).map_err(|e| e.message()),
            Action::PrettyJson | Action::CompactJson => {
                json::format(v, action == Action::PrettyJson)
                    .map_err(|_| "此样本无法应用 JSON 动作，请模拟运行")
            }
            Action::Markdown => Err("此步骤需要 HTML，请使用模拟运行中的富文本样本"),
            _ => text::apply(v, action),
        };
        if step.route != Route::System {
            history = run(&history)?;
        }
        if step.route != Route::History {
            system = run(&system)?;
            writes = true;
        }
    }
    Ok(Sample {
        input,
        history,
        system,
        writes,
    })
}

pub(super) fn flow(ui: &mut Ui<'_>, s: &State, spec: &Spec) {
    ui.text("独立步骤样本").font_semibold().text_size(16);
    match build(s, spec) {
        Ok(example) => {
            block(
                ui,
                if example.input.trim() != example.input {
                    "原始样本    ·    首尾行带空格"
                } else {
                    "原始样本"
                },
                example.input,
                false,
                false,
            );
            block(
                ui,
                &format!(
                    "预期输出    ·    保留 {} 行",
                    cliploom::transform::physical_lines(&example.history).count()
                ),
                &example.history,
                true,
                false,
            );
        }
        Err(reason) => note(ui, reason),
    }
}

impl Editor {
    pub(super) fn example_button(&mut self, ui: &mut Ui<'_>, short: bool, disabled: bool) {
        let (hook, label, compact) = match self.example.unwrap_or(self.spec.hook) {
            Hook::Flow | Hook::Paste => (Hook::Copy, "回看复制规则示例", "复制示例"),
            Hook::Copy => (Hook::Paste, "粘贴前规则示例", "粘贴示例"),
            Hook::Block | Hook::Save => return,
        };
        let button = ui
            .button(if short { compact } else { label })
            .aria_label(label)
            .tooltip(label)
            .outline()
            .disabled(disabled);
        if (if short { button.small() } else { button }).clicked() {
            self.example = Some(hook);
            self.reset_fields(ui, None);
        }
    }

    pub(super) fn example_spec(&self, hook: Hook) -> Spec {
        let mut spec = self.definition();
        spec.hook = hook;
        spec.stop = false;
        spec.conditions = Default::default();
        // The example is a single lane. A workflow call supplies its own
        // route to every leaf, even if an inner definition used another.
        for step in &mut spec.steps {
            step.route = Route::History;
        }
        spec
    }

    pub(super) fn example_page(
        &mut self,
        ui: &mut Ui<'_>,
        s: &State,
        hook: Hook,
        w: f32,
        ime: bool,
    ) {
        let narrow = w < 620.;
        let copy = hook == Hook::Copy;
        let spec = self.example_spec(hook);
        ui.row()
            .w_fill()
            .h(40)
            .gap(12)
            .items_center()
            .children(|ui| {
                ui.text(if copy {
                    "复制规则示例"
                } else {
                    "粘贴前规则示例"
                })
                .font_bold()
                .text_size(18);
                ui.text(&spec.name).w_fill().truncate().text_color(MUTED);
                self.inspect_button(ui, narrow, ime);
            });
        let sample = build_sample(s, &spec, true);
        ui.scroll().fill().gap(10).py(8).children(|ui| {
            note(
                ui,
                "用固定样本演示当前草稿中的启用步骤。不会保存草稿或改动剪贴板，示例结果不能用于发布。",
            );
            ui.column()
                .w_fill()
                .bg(WASH)
                .rounded(10)
                .p(12)
                .gap(7)
                .children(|ui| {
                    ui.text(if copy {
                        "假设复制时命中 · 仅整理历史副本"
                    } else {
                        "假设增强粘贴前命中 · 仅处理本次粘贴"
                    })
                    .font_semibold()
                    .w_fill();
                    let mut labels = Vec::new();
                    for step in spec.steps.iter().filter(|s| s.enabled) {
                        labels.push(match step.op {
                            Op::Transform(a) => a.title().to_owned(),
                            Op::Template(pin) => format!("模板 #{} v{}", pin.id, pin.revision),
                            Op::Workflow(pin) => format!("流程 #{} v{}", pin.id, pin.revision),
                        });
                    }
                    if !labels.is_empty() {
                        ui.text(labels.join("  →  ")).w_fill().text_color(TEAL);
                    }
                });
            match &sample {
                Ok(example) => {
                    let layout = if narrow {
                        ui.column()
                    } else {
                        ui.row().items_start()
                    };
                    layout.w_fill().gap(12).children(|ui| {
                        let count = cliploom::transform::physical_lines(&example.history).count();
                        let name = if copy {
                            "历史副本"
                        } else {
                            "模拟粘贴结果"
                        };
                        block(
                            ui,
                            &format!("{name} · 保留 {count} 行"),
                            &example.history,
                            true,
                            false,
                        );
                        block(
                            ui,
                            if copy {
                                "系统剪贴板 · 不回写"
                            } else {
                                "历史原文 · 不改动"
                            },
                            example.input,
                            false,
                            false,
                        );
                    });
                    note(
                        ui,
                        if copy {
                            "系统粘贴仍使用原文。要用整理后的文字，请从历史中手动复制。"
                        } else {
                            "这里只显示粘贴候选。实际粘贴前还需核对目标、权限和处理结果。"
                        },
                    );
                }
                Err(reason) => {
                    ui.text(*reason).w_fill().text_color(WARN);
                }
            }
            note(
                ui,
                "返回编辑后可继续调整顺序。要核对真实条件和已有规则，请保存草稿并重新联测。",
            );
        });
        line(ui);
        ui.row()
            .w_fill()
            .h(if narrow { 36 } else { 50 })
            .items_center()
            .gap(8)
            .children(|ui| {
                self.example_button(ui, narrow, ime);
                ui.spacer();
                if ui.button("返回编辑").primary().disabled(ime).clicked() {
                    self.close_inspection(ui);
                }
            });
    }
}

pub(super) fn copy(ui: &mut Ui<'_>, s: &State, spec: &Spec) {
    line(ui);
    ui.row().w_fill().h(27).items_center().children(|ui| {
        ui.text("动作试算").font_semibold().text_size(16);
        ui.spacer();
        hint(ui, "仅用固定样本，不判断命中或写入");
    });
    match build(s, spec) {
        Ok(example) => {
            ui.row().w_fill().gap(15).children(|ui| {
                block(ui, "历史副本", &example.history, true, true);
                block(
                    ui,
                    if example.writes {
                        "剪贴板候选 · 仅模拟"
                    } else {
                        "系统剪贴板 · 不回写"
                    },
                    &example.system,
                    false,
                    true,
                );
            });
            if !s.can_writeback() {
                note(ui, "当前无法自动回写，需要新文本时可从历史手动复制。");
            } else if !s.writeback_enabled() {
                note(ui, "本次未开启剪贴板回写。");
            }
        }
        Err(reason) => note(ui, reason),
    }
}

fn block(ui: &mut Ui<'_>, label: &str, value: &str, active: bool, paired: bool) {
    ui.column()
        .w_fill()
        .rounded(10)
        .bg(if active { PALE } else { WASH })
        .px(15)
        .min_h(if paired { 100 } else { 0 })
        .py(if paired { 6 } else { 10 })
        .gap(if paired { 4 } else { 6 })
        .children(|ui| {
            ui.text(label).font_semibold().text_size(14);
            ui.text(value)
                .w_fill()
                .line_height(if paired { 16 } else { 19 })
                .text_size(14)
                .text_color(if active { TEAL } else { INK });
        });
}
