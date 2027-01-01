//! Never turn a friendly alias into a predicate. The picker shows the exact
//! value to be copied and updates it only after choosing that individual row.
use super::*;

pub(in crate::ui) fn pick(
    ui: &mut Ui<'_>,
    s: &State,
    field: Field,
    value: &mut String,
    label: &str,
    disabled: bool,
) -> bool {
    if !matches!(field, Field::Source | Field::Target) {
        return false;
    }
    let trigger = ui
        .button("选择应用标识")
        .icon(I::ChevronDown)
        .icon_only()
        .small()
        .ghost()
        .aria_label(format!("{label} · 选择应用标识"))
        .tooltip("选择完整应用标识，显示名仅用于辨认")
        .disabled(disabled)
        .response();
    let mut chosen = None;
    ui.dropdown_menu(&trigger)
        .align(cpui::Align::End)
        .children(|ui| {
            ui.menu_label(if field == Field::Source {
                "只填标识，来源仍须核实"
            } else {
                "按目标的完整标识匹配"
            });
            let mut choices = s.rule_app_choices(field);
            let typed = value.trim();
            if needs_exe(typed)
                && typed.len() <= 252
                && !typed.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|'])
            {
                let explicit = format!("{typed}.exe");
                if !choices
                    .iter()
                    .any(|(id, _)| id.eq_ignore_ascii_case(&explicit))
                {
                    choices.insert(0, (explicit, "补全 .exe，未核实安装"));
                }
            }
            if choices.is_empty() {
                ui.menu_label(if cfg!(windows) {
                    "请直接填写程序名，含 .exe"
                } else {
                    "暂无标识，请直接填写全名"
                });
            }
            let max = if ui.window_size().1 < 420. { 3 } else { 7 };
            for (id, kind) in choices.into_iter().take(max) {
                let name = cliploom::platform::application_name(&id);
                let picked = ui.key(("app", &id), |ui| {
                    ui.menu_item(&id)
                        .description(if name == id {
                            kind.to_owned()
                        } else {
                            format!("{name} · {kind}")
                        })
                        .disabled(disabled)
                        .clicked()
                });
                if picked {
                    chosen = Some(id);
                }
            }
        });
    if let Some(next) = chosen
        && next != *value
    {
        *value = next;
        ui.clear_focus();
        ui.request_repaint();
        return true;
    }
    false
}
