//! beforeSave edits only the group and format of an eligible history copy. No
//! clipboard route, sample input, or executable step is part of this form.
use super::*;

pub(super) const STOP: &str = "命中后停止后续保存规则";
pub(super) const TARGET: &str = "请切回粘贴规则，移除目标条件后再转换。";
const LOCAL: &str = "保存前整理仅适用于本机历史。请先开启「在本机保留历史」。";
const EMPTY: &str = "可先存草稿。联测前请指定分组或勾选纯文本。";
const GROUP: &str = "分组名不能只有空白、包含控制字符或超过 64 个字。";

pub(in crate::ui) fn issue(spec: &Spec, local: bool, trial: bool) -> Option<&'static str> {
    if spec.hook != Hook::Save {
        return None;
    }
    let name = &spec.save.group;
    if !local {
        Some(LOCAL)
    } else if spec.conditions.has_target() {
        Some(TARGET)
    } else if !name.is_empty()
        && (name.chars().any(char::is_control)
            || name.trim().is_empty()
            || name.trim().chars().count() > 64)
    {
        Some(GROUP)
    } else if trial && spec.save.is_empty() {
        Some(EMPTY)
    } else if trial && spec.conditions.tests.iter().any(pending_source) {
        Some(SOURCE_CHOICE)
    } else if trial && spec.conditions.mode == MatchMode::Any && spec.conditions.tests.is_empty() {
        Some("联测前请为「满足任一」添加条件。")
    } else {
        None
    }
}

impl Editor {
    pub(super) fn save_options(&mut self, ui: &mut Ui<'_>, s: &State, ime: bool, full: bool) {
        if full {
            ui.row()
                .w_fill()
                .items_start()
                .gap(12)
                .py(8)
                .children(|ui| {
                    ui.column().w(106).children(|ui| {
                        ui.row().h(14);
                        ui.text("保存方式").font_bold().text_size(16);
                    });
                    ui.column().w_fill().gap(12).children(|ui| {
                        ui.column()
                            .w_fill()
                            .rounded(10)
                            .border(1, STROKE)
                            .bg(WASH)
                            .p(16)
                            .gap(12)
                            .children(|ui| {
                                self.save_group(ui, s, ime, true);
                                line(ui);
                                self.save_format(ui, ime);
                            });
                        note(
                            ui,
                            "只处理待存副本，不改系统剪贴板。分组不会自动收藏或延长保留期。",
                        );
                    });
                });
        } else {
            let (w, h) = ui.window_size();
            if w >= 700. || h >= 352. {
                ui.text("保存方式").font_semibold();
            }
            self.save_group(ui, s, ime, false);
            self.save_format(ui, ime);
            ui.row().h(32).items_center().children(|ui| {
                ui.checkbox(&mut self.spec.stop, STOP).disabled(ime);
            });
            if w < 700. && h < 352. {
                ui.row().h(8);
            }
            note(ui, "按待存副本判断。分组不会自动收藏，也不延长保留期。");
        }
    }

    fn save_format(&mut self, ui: &mut Ui<'_>, ime: bool) {
        ui.row().w_fill().h(32).items_center().children(|ui| {
            ui.checkbox(&mut self.spec.save.plain_text, "富文本只保留纯文本")
                .aria_description("保存时移除这份副本的 HTML 格式")
                .disabled(ime);
        });
    }

    fn save_group(&mut self, ui: &mut Ui<'_>, s: &State, ime: bool, full: bool) {
        let group = &mut self.spec.save.group;
        let mut picked = None;
        ui.row().w_fill().gap(8).items_center().children(|ui| {
            if full {
                ui.text("加入分组").font_medium().w(94);
            }
            let field = ui
                .text_input(group)
                .aria_label("保存分组名")
                .aria_description("最多 64 个字。留空表示本规则不指定分组。")
                .placeholder(if full {
                    "输入分组名，留空则不指定分组"
                } else {
                    "分组名，最多 64 字"
                })
                .max_length(256)
                .w_fill();
            if (if full { field } else { field.small() }).changed() {
                self.typing = Some(MAX_TESTS + 1);
            }
            if !s.is_saved() {
                return;
            }
            let button = ui
                .button(if full {
                    "选择已有分组"
                } else {
                    "已有分组"
                })
                .aria_label("选择已有分组")
                .outline()
                .icon(I::ChevronDown)
                .disabled(ime);
            let trigger = (if full { button } else { button.small() }).response();
            ui.dropdown_menu(&trigger)
                .align(cpui::Align::End)
                .children(|ui| {
                    let names = s.groups();
                    if names.is_empty() {
                        ui.menu_label("还没有分组，可直接输入");
                        return;
                    }
                    let limit = if ui.window_size().1 < 420. { 3 } else { 7 };
                    let filter =
                        names.len() > limit && names.iter().any(|n| n.contains(group.trim()));
                    if names.len() > limit {
                        ui.menu_label(if filter {
                            "输入部分名称可缩小范围"
                        } else {
                            "没有匹配项，显示部分分组"
                        });
                    }
                    for name in names
                        .iter()
                        .filter(|n| !filter || n.contains(group.trim()))
                        .take(limit)
                    {
                        let clicked = ui.key(name, |ui| {
                            ui.menu_item(cards::display_name(name, 16))
                                .aria_label(name)
                                .tooltip(name)
                                .disabled(ime)
                                .clicked()
                        });
                        if clicked {
                            picked = Some(name.clone());
                        }
                    }
                });
        });
        if let Some(name) = picked
            && *group != name
        {
            *group = name;
            self.reset_fields(ui, None);
        }
    }
}
