//! T17. An input with an approved HTML representation has three distinct
//! outputs. Never offer the input format for a rule or a partial preview.
use super::*;

pub(super) fn choices(
    ui: &mut Ui<'_>,
    s: &State,
    p: &Preview,
    width: f32,
    locked: bool,
    edit: &mut Option<Edit>,
) -> bool {
    let choice = s.manual_output();
    let Some(current) = choice.or_else(|| s.rich_output().then_some(ManualOutput::Rich)) else {
        return false;
    };
    let compact = width < 580.;
    let disabled =
        choice.is_none() || locked || !ui.window_focused() || !ui.input().preedit.is_empty();
    let mut skin = ui.theme();
    skin.accent = Color::hex(0x153c38);
    skin.font_size_sm = if compact { 13. } else { 14. };
    ui.row()
        .h(32)
        .w_fill()
        .gap(if compact { 4 } else { 8 })
        .items_center()
        .children(|ui| {
            ui.key(("plan-output", p.request, p.view.revision, current), |ui| {
                ui.with_theme(skin, |ui| {
                    for (mode, caption, label, note) in [
                        (
                            ManualOutput::Rich,
                            "保留格式",
                            "保留格式",
                            "只复制原有 HTML 和纯文本，切换后释放粘贴目标",
                        ),
                        (
                            ManualOutput::Plain,
                            "纯文本",
                            "使用纯文本",
                            "仅使用处理前的纯文本，保留手动步骤",
                        ),
                        (
                            ManualOutput::Processed,
                            "处理结果",
                            "使用处理结果",
                            "按手动步骤重算，输出纯文本",
                        ),
                    ] {
                        let active = mode == current;
                        let desc = if active {
                            format!("当前输出 · {note}")
                        } else {
                            note.to_owned()
                        };
                        let b = ui
                            .button(caption)
                            .small()
                            .w(if compact { 88 } else { 106 })
                            .aria_label(label)
                            .aria_description(&desc)
                            .tooltip(&desc)
                            .disabled(disabled);
                        if (if active { b.primary() } else { b.ghost() }).clicked() && !active {
                            *edit = Some(Edit::Output(p.view, mode));
                        }
                    }
                });
            });
            if !compact {
                ui.spacer();
                hint(
                    ui,
                    match current {
                        ManualOutput::Rich => "原有 HTML 和纯文本 · 仅复制",
                        ManualOutput::Plain => "处理前的纯文本",
                        ManualOutput::Processed => "处理后输出纯文本",
                    },
                );
            }
        });
    true
}

/// The editable plan is still intact. Keep the column width and the output
/// tabs in place while showing exactly which steps are being bypassed.
pub(super) fn saved_steps(ui: &mut Ui<'_>, p: &Preview) {
    ui.text("已保留的手动步骤").font_semibold().text_color(INK);
    ui.scroll().fill().gap(6).pr(10).children(|ui| {
        for (i, step) in p.steps.iter().enumerate() {
            ui.row()
                .w_fill()
                .gap(8)
                .items_center()
                .h(34)
                .children(|ui| {
                    ui.text(format!("{:02}", i + 1))
                        .text_size(13)
                        .text_color(TEAL);
                    ui.text(step.title()).text_color(INK).w_fill().truncate();
                });
        }
        line(ui);
        ui.text("切回「处理结果」可继续调整步骤。")
            .text_size(13)
            .text_color(MUTED)
            .w_fill()
            .line_height(19);
    });
}

pub(super) fn stacked_html(ui: &mut Ui<'_>, text: &str, html: &str) {
    for (n, (label, value)) in [("纯文本", text), ("HTML 源码", html)]
        .into_iter()
        .enumerate()
    {
        if n > 0 {
            line(ui);
        }
        let shown = prefix(value, 16 * 1024);
        ui.row().w_fill().gap(5).pr(5).children(|ui| {
            ui.text(label)
                .w(72)
                .font_semibold()
                .text_color(TEAL)
                .line_height(18)
                .text_size(13);
            ui.text(shown).mono().text_size(13).line_height(18).w_fill();
        });
        if shown.len() < value.len() {
            hint(ui, "仅预览前 16 KiB，复制使用全文");
        }
    }
}
