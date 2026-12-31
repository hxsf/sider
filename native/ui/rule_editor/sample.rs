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

fn build(s: &State, spec: &Spec) -> Result<Sample, &'static str> {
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
                    example.history.lines().count()
                ),
                &example.history,
                true,
                false,
            );
        }
        Err(reason) => note(ui, reason),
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
