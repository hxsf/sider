//! Management screens never inherit a paste target. Confirmations refer to
//! the exact selection revision that was visible when the screen opened.
use super::*;
use cliploom::model::ViewKey;

#[derive(Default, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Clear {
    #[default]
    Ordinary,
    All,
    Stop,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Page {
    Enable,
    Filters,
    Entry,
    Delete,
    Groups,
    Dissolve,
}

pub(super) struct Sheet {
    page: Page,
    screen: Screen,
    session: u64,
    key: Option<ViewKey>,
    group: Option<String>,
    name: String,
}

impl Panel {
    pub(super) fn entry_actions(&mut self, ui: &mut Ui<'_>, s: &mut State, w: f32) {
        if s.demo || s.library_blocked() {
            return;
        }
        let stamp = s.selected.ready().map(|v| (v.session, v.revision, v.entry));
        let disabled = stamp.is_none() || s.busy() || s.is_saving() || s.detail_loading();
        ui.key(("entry-actions", stamp), |ui| {
            if s.is_saved() {
                let action = if w > 745. {
                    "设置分组"
                } else {
                    "管理这条记录"
                };
                let b = ui
                    .button(action)
                    .icon(if w > 745. { I::Folder } else { I::More })
                    .ghost()
                    .small()
                    .aria_label(action)
                    .tooltip(action)
                    .disabled(disabled);
                if (if w >= 1100. { b } else { b.icon_only() }).clicked() {
                    self.open_library(ui, s, Page::Entry);
                    return;
                }
            }
            if (!s.is_saved() || w > 745.)
                && ui
                    .button("删除此条")
                    .icon(I::Trash)
                    .icon_only()
                    .ghost()
                    .small()
                    .aria_label("删除此条")
                    .tooltip("删除此条")
                    .disabled(disabled)
                    .clicked()
            {
                self.open_library(ui, s, Page::Delete);
            }
        });
    }

    pub(super) fn open_library(&mut self, ui: &mut Ui<'_>, s: &mut State, page: Page) {
        if !s.visible || s.quit || s.demo || s.busy() || s.library_blocked() {
            return;
        }
        s.release_target();
        self.field = None;
        self.editing = false;
        ui.clear_focus();
        let entry = matches!(page, Page::Entry | Page::Delete);
        let key = s.selected.ready().filter(|_| entry);
        if entry && key.is_none() {
            return;
        }
        let group = match page {
            Page::Entry => key
                .and_then(|v| s.row(v.entry))
                .and_then(|r| r.group.clone()),
            Page::Groups => s
                .current_group()
                .map(str::to_owned)
                .or_else(|| s.groups().into_iter().next()),
            _ => None,
        };
        let name = group.clone().unwrap_or_default();
        self.library = Some(Sheet {
            page,
            screen: s.screen,
            session: s.scope,
            key,
            group,
            name,
        });
    }

    pub(super) fn manage_library(&mut self, ui: &mut Ui<'_>, s: &mut State, w: f32) {
        let sheet = self.library.as_mut().unwrap();
        let before = sheet.tag();
        let key = sheet.key.map(|k| (k.session, k.revision, k.entry));
        let close = ui.key(key, |ui| sheet.draw(ui, s, w));
        if close || sheet.tag() != before {
            ui.clear_focus();
            self.editing = false;
        }
        if close {
            self.library = None;
        }
    }
}

impl Sheet {
    pub(super) fn tag(&self) -> u64 {
        16 + self.page as u64
    }

    pub(super) fn current(&self, s: &State) -> bool {
        s.visible
            && !s.quit
            && !s.demo
            && !s.library_blocked()
            && self.screen == s.screen
            && self.session == s.scope
            && self
                .key
                .is_none_or(|key| s.selected.ready() == Some(key) && s.row(key.entry).is_some())
            && match self.page {
                Page::Enable => s.library_available() && !s.is_saved(),
                Page::Entry | Page::Delete => self.key.is_some(),
                Page::Dissolve => self.group.as_ref().is_some_and(|g| s.groups().contains(g)),
                _ => s.is_saved(),
            }
    }

    /// State changes within this page cause a new CPUI scope. A held press
    /// on the initiating action cannot confirm the destructive operation.
    fn draw(&mut self, ui: &mut Ui<'_>, s: &mut State, w: f32) -> bool {
        let page = self.page;
        let title = match page {
            Page::Enable => "在本机保留历史",
            Page::Filters => "历史、收藏与分组",
            Page::Entry => "管理这条记录",
            Page::Delete => "删除这条记录？",
            Page::Groups => "管理分组",
            Page::Dissolve => "解散分组？",
        };
        let narrow = w < 550.;
        let mut close = false;
        ui.row()
            .w_fill()
            .h(34)
            .items_center()
            .gap(10)
            .children(|ui| {
                close = icon_btn(ui, I::ArrowLeft, "返回");
                ui.text(title).text_size(18).font_semibold();
                ui.row().w_fill().h(32).drag_window();
                if s.is_saving() {
                    hint(ui, "保存中")
                }
            });
        if close {
            return true;
        }
        let busy = s.busy() || s.is_saving();
        let mut apply = false;
        let mut enabled = !busy;
        let mut label = "完成";
        ui.scroll()
            .fill()
            .p(if narrow { 12 } else { 18 })
            .gap(10)
            .rounded(12)
            .bg(WHITE)
            .border(1, STROKE)
            .children(|ui| match page {
                Page::Enable => {
                    ui.text("从下一次复制开始保留").font_bold().text_size(18);
                    let templates = s.templates().current().len();
                    let rules = s.rules().entries.len();
                    if rules > 0 {
                        ui.text(format!("切换后会清除 {rules} 条临时规则与流程。"))
                            .w_fill()
                            .text_color(WARN);
                    }
                    if templates > 0 {
                        ui.text(format!(
                            "切换后会清除 {templates} 个临时模板，不会自动转存。"
                        ))
                        .w_fill()
                        .text_color(WARN);
                    }
                    if s.count() > 0 {
                        ui.text(format!(
                            "开启后清除本次的 {} 条临时记录。需要保留的内容请重新复制。",
                            s.count()
                        ))
                        .w_fill()
                        .text_color(WARN);
                    }
                    paragraph(
                        ui,
                        "只在本机保存。正常退出后下次继续记录，暂停状态也会保留。",
                    );
                    paragraph(
                        ui,
                        "普通记录最多 30 天或 1,000 条。收藏免于普通清理，内容合计最多 64 MiB。",
                    );
                    label = "确认开启本机历史";
                }
                Page::Filters => {
                    ui.row().w_fill().gap(8).children(|ui| {
                        if history_tabs(ui, s) {
                            close = true;
                        }
                    });
                    line(ui);
                    hint(ui, "分组包含未收藏和已收藏的记录");
                    if filter(ui, s, w, true).0 {
                        close = true;
                    }
                    if !s.groups().is_empty()
                        && ui
                            .button("管理分组")
                            .icon(I::Folders)
                            .outline()
                            .small()
                            .clicked()
                    {
                        self.page = Page::Groups;
                        self.group = s
                            .current_group()
                            .map(str::to_owned)
                            .or_else(|| s.groups().into_iter().next());
                        self.name = self.group.clone().unwrap_or_default();
                    }
                }
                Page::Entry | Page::Delete => {
                    let key = self.key.unwrap();
                    let Some(row) = s.row(key.entry) else {
                        close = true;
                        return;
                    };
                    ui.text(cards::entry_summary(row))
                        .w_fill()
                        .truncate()
                        .font_semibold()
                        .text_size(16);
                    if page == Page::Delete {
                        paragraph(
                            ui,
                            if s.repeat_count(key.entry) > 1 {
                                "这张卡片合并了多次复制。只删除当前这一次，其他记录仍会保留。"
                            } else if row.favorite {
                                "这条记录也会从收藏中移除。删除后无法撤销。"
                            } else {
                                "只删除当前选中的这一条，其他记录不变。删除后无法撤销。"
                            },
                        );
                        if let Some(group) = &row.group {
                            ui.text(format!("也将移出分组「{group}」"))
                                .w_fill()
                                .truncate()
                                .tooltip(group)
                                .text_color(MUTED);
                        }
                        paragraph(ui, "系统剪贴板保持不变。");
                        label = "确认删除";
                    } else if s.is_saved() {
                        let names = s.groups();
                        if !names.is_empty() {
                            let mut options = vec![(None, "新分组".to_owned())];
                            options.extend(names.into_iter().map(|n| (Some(n.clone()), n)));
                            if ui
                                .select(&mut self.group, &options)
                                .aria_label("已有分组")
                                .w(cpui::Sizing::FILL)
                                .small()
                                .disabled(busy)
                                .changed()
                            {
                                self.name = self.group.clone().unwrap_or_default();
                            }
                        }
                        group_field(ui, &mut self.name, busy);
                        paragraph(
                            ui,
                            if row.favorite {
                                "每条记录限一个分组。更换分组不影响收藏。"
                            } else if s.repeat_count(key.entry) > 1 {
                                "只整理当前这一次复制。加入分组不会自动收藏或延长保留期。"
                            } else {
                                "加入分组不会自动收藏。\n未收藏的记录仍按期限和容量清理。"
                            },
                        );
                        enabled &= valid_name(&self.name)
                            && row.group.as_deref() != Some(self.name.trim());
                        label = if row.group.is_some() {
                            "移动到分组"
                        } else {
                            "加入分组"
                        };
                    } else {
                        paragraph(ui, "仅本次记录可单独删除。收藏和分组需开启本机历史。");
                    }
                }
                Page::Groups => {
                    let names = s.group_counts();
                    if names.is_empty() {
                        close = true;
                        return;
                    }
                    let options: Vec<_> = names
                        .into_iter()
                        .map(|(name, count)| (Some(name.clone()), format!("{name} · {count} 条")))
                        .collect();
                    if ui
                        .select(&mut self.group, &options)
                        .aria_label("要管理的分组")
                        .w(cpui::Sizing::FILL)
                        .small()
                        .disabled(busy)
                        .changed()
                    {
                        self.name = self.group.clone().unwrap_or_default();
                    }
                    group_field(ui, &mut self.name, busy);
                    paragraph(ui, "重命名和解散分组都不会改变记录的星标。");
                    if self.group.as_deref().is_some_and(|name| s.group_has_rule(name)) {
                        paragraph(ui, "保存规则仍使用原组名。重命名后，新记录命中时会重新建立原组。");
                    }
                    enabled &=
                        valid_name(&self.name) && self.group.as_deref() != Some(self.name.trim());
                    label = "重命名";
                }
                Page::Dissolve => {
                    ui.text(self.group.as_deref().unwrap_or_default())
                        .w_fill()
                        .font_semibold()
                        .line_clamp(2);
                    let count = self
                        .group
                        .as_ref()
                        .and_then(|name| s.group_counts().get(name).copied())
                        .unwrap_or_default();
                    paragraph(
                        ui,
                        &format!("只解散分组，保留组内 {count} 条记录和原有星标。"),
                    );
                    if self.group.as_deref().is_some_and(|name| s.group_has_rule(name)) {
                        paragraph(ui, "该组有保存规则。新记录命中时会重新建组，若不需要，请先停用或修改规则。");
                    }
                    label = "确认解散";
                }
            });
        if close || page != self.page {
            return close;
        }
        ui.row()
            .w_fill()
            .items_center()
            .gap(if narrow { 6 } else { 10 })
            .h(36)
            .children(|ui| {
                if page == Page::Entry
                    && ui
                        .button("删除此条")
                        .icon(I::Trash)
                        .small()
                        .outline()
                        .disabled(busy)
                        .clicked()
                {
                    self.page = Page::Delete;
                    return;
                }
                if page == Page::Entry
                    && let Some(key) = self.key
                    && s.row(key.entry).is_some_and(|row| row.group.is_some())
                    && ui
                        .button("移出分组")
                        .small()
                        .outline()
                        .disabled(busy)
                        .clicked()
                {
                    s.set_entry_group(key.entry, None);
                    close = true;
                    return;
                }
                if page == Page::Groups
                    && ui
                        .button("解散分组")
                        .small()
                        .outline()
                        .disabled(busy)
                        .clicked()
                {
                    self.page = Page::Dissolve;
                    return;
                }
                if page != Page::Entry
                    && page != Page::Groups
                    && ui.button("取消").small().outline().clicked()
                {
                    close = true;
                    return;
                }
                ui.spacer();
                let count = (page == Page::Enable).then(|| (s.count(), s.new_items()));
                apply = ui.key((count, self.group.as_deref()), |ui| {
                    let b = ui.button(label).small().disabled(!enabled);
                    (if matches!(page, Page::Delete | Page::Dissolve) {
                        b.danger()
                    } else {
                        b.primary()
                    })
                    .clicked()
                });
            });
        if !apply || !enabled || !self.current(s) || page != self.page {
            return close;
        }
        match page {
            Page::Enable => s.enable_library(),
            Page::Delete => s.delete_entry(self.key.unwrap().entry),
            Page::Entry if s.is_saved() => {
                s.set_entry_group(self.key.unwrap().entry, Some(self.name.trim().to_string()))
            }
            Page::Groups => {
                if let Some(old) = &self.group {
                    s.rename_group(old, self.name.trim())
                }
            }
            Page::Dissolve => {
                if let Some(group) = &self.group {
                    s.dissolve_group(group)
                }
            }
            _ => (),
        }
        true
    }
}

fn group_field(ui: &mut Ui<'_>, name: &mut String, busy: bool) {
    ui.text_input(name)
        .aria_label("分组名称")
        .placeholder("输入分组名，最多 64 个字符")
        .max_length(64)
        .w_fill()
        .disabled(busy);
}

fn valid_name(name: &str) -> bool {
    let name = name.trim();
    !name.is_empty() && name.chars().count() <= 64 && !name.chars().any(char::is_control)
}

fn paragraph(ui: &mut Ui<'_>, text: &str) {
    ui.text(text)
        .text_size(14)
        .text_color(MUTED)
        .w_fill()
        .line_height(20);
}

pub(super) fn history_tabs(ui: &mut Ui<'_>, s: &mut State) -> bool {
    let favorites = s.favorites_only();
    for (label, selected) in [("历史", false), ("收藏", true)] {
        let active = s.current_group().is_none() && selected == favorites;
        let b = ui
            .button(label)
            .small()
            .w(58)
            .aria_label(label)
            .disabled(s.busy());
        if (if active { b.primary() } else { b.ghost() }).clicked() {
            if !active {
                s.set_favorites_only(selected);
            }
            ui.clear_focus();
            return true;
        }
    }
    false
}

pub(super) fn filter(ui: &mut Ui<'_>, s: &mut State, w: f32, full: bool) -> (bool, bool) {
    let mut selected = s.current_group().map(str::to_owned);
    let groups = s.group_counts();
    let all = if selected.is_some() {
        "全部历史"
    } else {
        "按组查看"
    };
    let mut options = vec![(None, all.to_owned())];
    options.extend(groups.into_iter().map(|(name, count)| {
        let label = if full || w >= 1000. {
            format!("{name} · {count}")
        } else {
            name.clone()
        };
        (Some(name), label)
    }));
    let picker = ui
        .select(&mut selected, &options)
        .small()
        .aria_label("按组筛选")
        .disabled(s.busy() || options.len() == 1);
    let response = if full {
        picker.w(cpui::Sizing::FILL)
    } else {
        picker.w(if w >= 1000. { 148 } else { 110 })
    }
    .response();
    if response.changed() {
        s.filter_group(selected);
        ui.clear_focus();
    }
    (response.changed(), response.focused())
}

pub(super) fn favorite_hint(row: &cliploom::model::Entry) -> &'static str {
    if !row.favorite {
        "收藏这条记录"
    } else if row.group.is_some() {
        "取消收藏后仍在组内。已到期或超量的记录将被清理。"
    } else {
        "取消收藏后，已到期或超量的记录将被清理。"
    }
}
