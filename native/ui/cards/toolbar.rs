//! Desktop layout from U01. A group tab represents an actual user group.
//! The recording indicator is also the pause/resume control.
use super::*;

fn tab(ui: &mut Ui<'_>, text: &str, chosen: bool, disabled: bool) -> bool {
    let mut theme = ui.theme();
    theme.accent = PINE;
    theme.accent_hover = Color::hex(0x214e47);
    theme.muted_foreground = MUTED;
    theme.control_height = 37.;
    theme.radius = 10.;
    ui.with_theme(theme, |ui| {
        let button = ui
            .button(text)
            .aria_label(text)
            .disabled(disabled)
            .w(if text.chars().count() > 3 { 100 } else { 74 });
        (if chosen {
            button.primary()
        } else {
            button.ghost()
        })
        .clicked()
    })
}

impl Panel {
    pub(super) fn desktop_tabs(&mut self, ui: &mut Ui<'_>, s: &mut State, w: f32) -> (bool, bool) {
        if s.demo {
            chip(ui, "示例", TEAL, PALE);
            let label = if s.recording == Recording::Off || s.library_blocked() {
                "返回首页"
            } else {
                "返回历史"
            };
            if ui.button(label).ghost().icon(I::ArrowLeft).clicked() {
                s.open(Invocation::default());
            }
            ui.row().w_fill().h(36).drag_window();
            self.top_buttons(ui, s);
            return (false, false);
        }
        let busy = s.busy();
        let mut changed = false;
        let mut editing = false;
        let n = s.new_items();
        ui.row().w(if w >= 1200. { 12 } else { 1 });
        if tab(
            ui,
            "历史",
            !s.favorites_only() && s.current_group().is_none(),
            busy,
        ) {
            if s.is_saved() {
                s.set_favorites_only(false);
            }
            changed = true;
        }
        if tab(
            ui,
            "收藏",
            s.favorites_only() && s.current_group().is_none(),
            busy || !s.library_available(),
        ) {
            if s.is_saved() {
                s.set_favorites_only(true);
                changed = true;
            } else if s.library_available() {
                self.open_library(ui, s, Page::Enable);
                return (false, false);
            }
        }
        if s.is_saved() {
            let groups = s.groups();
            if groups.len() > 1
                || s.favorites_only() && !groups.is_empty()
                || groups
                    .first()
                    .is_some_and(|name| matches!(name.as_str(), "历史" | "收藏" | "模板"))
            {
                let (filter, focus) =
                    library::filter(ui, s, if w < 1280. { 900. } else { w }, false);
                changed |= filter;
                editing |= focus;
            } else if let Some(group) = groups.into_iter().next() {
                let label = display_name(&group, 5);
                if tab(ui, &label, s.current_group() == Some(group.as_str()), busy) {
                    s.filter_group(Some(group));
                    changed = true;
                }
            }
        }
        if tab(
            ui,
            "模板",
            false,
            busy || s.library_blocked() || s.mask_reset_required(),
        ) {
            s.show_settings();
            self.open_templates(ui, s);
            return (true, false);
        }
        ui.row().w_fill().h(36).drag_window();
        if n > 0 {
            let full = format!("{n} 条新记录");
            let mut theme = ui.theme();
            theme.muted = Color::hex(0xd9f3e8);
            ui.with_theme(theme, |ui| {
                if ui
                    .button(if w >= 1200. {
                        full.clone()
                    } else {
                        format!("+{n}")
                    })
                    .aria_label(&full)
                    .tooltip("显示新记录，保留搜索词")
                    .icon(I::Refresh)
                    .small()
                    .disabled(busy || s.library_blocked())
                    .clicked()
                {
                    s.refresh();
                    self.first = 0;
                }
            });
        }
        if !s.query.is_empty() && s.results_ready() && n == 0 && w >= 1190. {
            hint(ui, format!("匹配 {} 条", s.matching().len()));
        }
        if s.library_blocked() {
            if ui
                .button("重试本机历史")
                .outline()
                .disabled(busy || s.is_saving())
                .clicked()
            {
                s.retry_library()
            }
        } else {
            let paused = s.recording == Recording::Paused;
            let label = if paused && s.is_saving() {
                "正在暂停"
            } else if paused {
                "继续记录"
            } else if !s.primed() {
                "准备中"
            } else {
                "正在记录"
            };
            let action = if paused {
                "从下一次复制继续记录"
            } else {
                "暂停记录"
            };
            ui.row().gap(0).items_center().children(|ui| {
                ui.row()
                    .size(7, 7)
                    .rounded(4)
                    .bg(if paused { WARN } else { TEAL });
                let mut theme = ui.theme();
                theme.foreground = MUTED;
                ui.with_theme(theme, |ui| {
                    if ui
                        .button(label)
                        .aria_label(action)
                        .tooltip(action)
                        .ghost()
                        .disabled(paused && s.is_saving())
                        .clicked()
                    {
                        s.toggle_pause()
                    }
                });
            });
            ui.row().w(1).h(26).bg(Color::hex(0xccdbd5));
            if ui
                .button("资料库")
                .outline()
                .w(if w >= 1200. { 104 } else { 86 })
                .tooltip("浏览和整理记录，复制后保持打开")
                .disabled(busy)
                .clicked()
            {
                ui.clear_focus();
                self.editing = false;
                if s.screen == Screen::Preview {
                    s.cards();
                }
                s.open_archive();
                ui.request_repaint();
                return (false, false);
            }
        }
        if ui
            .button("偏好设置")
            .w(if w >= 1200. { 122 } else { 95 })
            .outline()
            .disabled(busy)
            .clicked()
        {
            s.show_settings();
            ui.clear_focus();
        }
        (changed, editing)
    }
}

#[derive(Clone, Copy)]
enum More {
    Enable,
    New,
    Group,
    Delete,
    Refresh,
    Quit,
    Hide,
}

impl Panel {
    /// Keep the primary row in U01 focused on output. Opening a secondary
    /// action never doubles as confirmation for a different selected record.
    pub(super) fn shelf_menu(&mut self, ui: &mut Ui<'_>, s: &mut State) -> bool {
        if s.demo || s.library_blocked() {
            return false;
        }
        let selected = s.selected.ready();
        let stamp = selected.map(|v| (v.session, v.revision, v.entry));
        let mut next = None;
        let open = ui.key(("shelf-tools", stamp), |ui| {
            let trigger = ui
                .button("更多操作")
                .aria_label("更多操作")
                .icon(I::More)
                .icon_only()
                .small()
                .ghost()
                .disabled(s.busy())
                .tooltip("手动录入、整理和更多操作")
                .response();
            let shown = ui
                .dropdown_menu(&trigger)
                .side(cpui::Side::Top)
                .align(cpui::Align::End)
                .children(|ui| {
                    if ui
                        .menu_item("手动录入")
                        .icon(I::FilePlus)
                        .disabled(s.searching() || s.mask_reset_required())
                        .clicked()
                    {
                        next = Some(More::New);
                    }
                    if s.is_saved() {
                        if ui
                            .menu_item("设置分组")
                            .icon(I::Folder)
                            .disabled(selected.is_none() || s.is_saving() || s.detail_loading())
                            .clicked()
                        {
                            next = Some(More::Group);
                        }
                    } else if s.library_available()
                        && ui
                            .menu_item("在本机保留历史")
                            .icon(I::Database)
                            .disabled(s.is_saving() || s.mask_reset_required())
                            .clicked()
                    {
                        next = Some(More::Enable);
                    }
                    if ui.menu_item("刷新并重新选择").icon(I::Refresh).clicked() {
                        next = Some(More::Refresh);
                    }
                    if ui
                        .menu_item("删除此条")
                        .icon(I::Trash)
                        .danger()
                        .disabled(selected.is_none() || s.is_saving() || s.detail_loading())
                        .clicked()
                    {
                        next = Some(More::Delete);
                    }
                    ui.menu_separator();
                    if s.can_hide() && ui.menu_item("收起面板").icon(I::ChevronDown).clicked() {
                        next = Some(More::Hide);
                    }
                    if ui.menu_item("退出 Cliploom").icon(I::Power).clicked() {
                        next = Some(More::Quit);
                    }
                });
            trigger.focused() || shown.is_some()
        });
        if let Some(next) = next {
            if s.screen == Screen::Preview && !matches!(next, More::Quit | More::Hide) {
                s.cards();
            }
            match next {
                More::New => self.begin_compose(ui, s, false),
                More::Group => self.open_library(ui, s, Page::Entry),
                More::Delete => self.open_library(ui, s, Page::Delete),
                More::Enable => self.open_library(ui, s, Page::Enable),
                More::Refresh => {
                    s.refresh();
                    self.first = 0;
                }
                More::Quit => s.stop(),
                More::Hide => self.hide(s),
            }
            ui.request_repaint();
            return true;
        }
        open
    }
}
