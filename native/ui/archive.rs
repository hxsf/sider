//! A target-free browser over the current frozen result set. Only window
//! geometry and a list offset survive navigation; payloads stay in Session.
use super::{app_icons::Artwork, library::Page, *};
use cliploom::{
    model::Entry,
    rules::{Op, Spec},
};
use cpui::{Bitmap, CursorIcon};

pub(super) const NAV_WIDTH: f32 = 201.;
const SELECTED: Color = Color::hex(0xdbf1e9);

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Section {
    History,
    Favorites,
    Templates,
    Rules,
    Workflows,
    Privacy,
    Settings,
    Groups,
    Group(String),
    Clear,
}

/// One frame for the library and settings pages. The caller owns the
/// transition, including any editor or focus target that needs retiring.
pub(super) fn navigation(ui: &mut Ui<'_>, s: &State, selected: Section) -> Option<Section> {
    use Section::*;
    let archive = matches!(selected, History | Favorites | Group(_));
    let groups = if archive && s.is_saved() {
        s.group_counts()
    } else {
        Default::default()
    };
    let footer = if groups.is_empty() && ui.window_size().1 >= 600. {
        88
    } else {
        62
    };
    let mut next = None;
    ui.row().w(NAV_WIDTH).h_fill().bg(WASH).children(|ui| {
        ui.column().fill().children(|ui| {
            let (padding, gap) = if groups.is_empty() { (24, 10) } else { (13, 5) };
            ui.scroll()
                .fill()
                .px(12)
                .py(padding)
                .gap(gap)
                .children(|ui| {
                    for (section, icon, title, ax) in [
                        (History, I::Clock, "剪贴历史", "剪贴历史"),
                        (Favorites, I::Star, "我的收藏", "我的收藏"),
                        (Templates, I::Layers, "常用模板", "管理模板"),
                        (Rules, I::Zap, "自动规则", "规则与流程"),
                        (Workflows, I::GitBranch, "工作流", "工作流"),
                        (Privacy, I::ShieldCheck, "隐私与权限", "隐私与权限"),
                        (Settings, I::Settings, "设置", "偏好设置"),
                    ] {
                        if matches!(section, Rules | Privacy) {
                            nav_line(ui);
                        }
                        let disabled = s.busy()
                            || section == Favorites && !s.is_saved()
                            || section == History && s.recording == Recording::Off;
                        if nav_item(ui, icon, title, ax, section == selected, disabled, None) {
                            next = Some(section);
                        }
                    }
                    if !groups.is_empty() {
                        nav_line(ui);
                        ui.row().w_fill().h(32).px(8).items_center().children(|ui| {
                            hint(ui, "我的分组");
                            ui.spacer();
                            if tool(ui, I::Folders, "管理分组", s.busy() || s.is_saving()) {
                                next = Some(Groups);
                            }
                        });
                        for (name, count) in groups {
                            let active = matches!(&selected, Group(group) if *group == name);
                            let ax = format!("筛选分组 · {name}");
                            if ui.key(&name, |ui| {
                                nav_item(ui, I::Folder, &name, &ax, active, s.busy(), Some(count))
                            }) {
                                next = Some(Group(name));
                            }
                        }
                    }
                });
            ui.row()
                .h(footer)
                .w_fill()
                .px(22)
                .items_center()
                .gap(8)
                .children(|ui| {
                    let status = match s.recording {
                        Recording::On if s.primed() => "正在记录",
                        Recording::On => "准备中",
                        Recording::Paused => "记录已暂停",
                        Recording::Off => "记录已关闭",
                        Recording::Stopped => "已全部停止",
                    };
                    ui.row()
                        .size(7, 7)
                        .rounded(4)
                        .bg(if s.primed() { TEAL } else { MUTED });
                    ui.text(status).text_size(14).text_color(MUTED);
                    ui.spacer();
                    if archive
                        && tool(
                            ui,
                            I::Trash,
                            "清理记录…",
                            s.busy() || s.count() == 0 || s.is_saving(),
                        )
                    {
                        next = Some(Clear);
                    }
                });
        });
        ui.column().w(1).h_fill().bg(STROKE);
    });
    next
}

fn nav_line(ui: &mut Ui<'_>) {
    ui.row().w_fill().h(7).px(10).items_center().children(line);
}

fn nav_item(
    ui: &mut Ui<'_>,
    icon: I,
    label: &str,
    ax: &str,
    active: bool,
    disabled: bool,
    count: Option<usize>,
) -> bool {
    let color = if active && !disabled { TEAL } else { MUTED };
    let (clicked, row) = ui
        .row()
        .h(40)
        .w_fill()
        .px(8)
        .gap(10)
        .items_center()
        .rounded(9)
        .bg(if active { SELECTED } else { WASH })
        .hover(|v| v.bg(if disabled { WASH } else { SELECTED }))
        .children_with_response(|ui| {
            let mut theme = ui.theme();
            theme.foreground = color;
            theme.font_size_sm = 18.;
            let mut click = false;
            ui.with_theme(theme, |ui| {
                click = ui
                    .button(label)
                    .icon(icon)
                    .small()
                    .icon_only()
                    .ghost()
                    .aria_label(ax)
                    .tooltip(label)
                    .disabled(disabled)
                    .clicked();
            });
            let text = ui
                .text(label)
                .text_size(16)
                .text_color(color)
                .w_fill()
                .truncate();
            if active {
                text.font_bold();
            } else {
                text.font_medium();
            }
            if let Some(count) = count {
                ui.text(count).text_size(13).text_color(color);
            }
            click
        });
    if !disabled && row.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    !disabled && (clicked || row.clicked())
}

#[derive(Default)]
pub(super) struct Archive {
    scope: Option<u64>,
    detail: bool,
    offset: usize,
    rows: usize,
    focus_search: bool,
}

#[derive(Clone, Copy)]
struct Layout {
    w: f32,
    height: f32,
    header: f32,
    filters: f32,
    sidebar: bool,
    split: bool,
    compact: bool,
}

impl Layout {
    fn new(w: f32, h: f32, detail: bool) -> Self {
        let compact = w < 640. || h < 400.;
        let sidebar = w >= 1100.;
        let split = w >= 860.;
        let header = if compact { 48. } else { 63. };
        let filters = if sidebar || detail {
            0.
        } else if compact {
            42.
        } else {
            50.
        };
        let height = h - header - filters - 3.;
        Self {
            w,
            height,
            header,
            filters,
            sidebar,
            split,
            compact,
        }
    }
    fn list_width(self) -> f32 {
        if self.split {
            (self.w * 0.332).round().clamp(334., 416.)
        } else {
            self.w - 2.
        }
    }
    fn detail_width(self) -> f32 {
        self.w
            - 2.
            - if self.sidebar { NAV_WIDTH } else { 0. }
            - if self.split {
                self.list_width() + 1.
            } else {
                0.
            }
    }
    fn row_height(self) -> f32 {
        if self.compact {
            62.
        } else if self.split {
            78.
        } else {
            66.
        }
    }
    fn list_header(self) -> f32 {
        if self.compact {
            38.
        } else if self.split {
            78.
        } else {
            50.
        }
    }
    fn capacity(self) -> usize {
        let chrome = self.list_header() + if self.compact { 32. + 10. } else { 44. + 17. } + 32.;
        (((self.height - chrome) / self.row_height()).floor() as usize).clamp(1, 12)
    }
}

impl Panel {
    pub(super) fn archive_tag(&self) -> u64 {
        if self.archive.detail { 212 } else { 211 }
    }

    pub(super) fn back_archive(&mut self, ui: &mut Ui<'_>, s: &mut State) {
        if self.archive.detail {
            self.archive.detail = false;
        } else if self.editing || !s.query.is_empty() {
            s.query.clear();
            s.apply_filter();
            self.archive.offset = 0;
        } else {
            self.archive = Archive::default();
            s.close_archive();
        }
        self.archive_transition(ui, s);
    }

    fn archive_transition(&mut self, ui: &mut Ui<'_>, s: &mut State) {
        self.editing = false;
        self.field = None;
        s.cancel_field_paste();
        ui.clear_focus();
        ui.request_repaint();
        s.wake();
    }

    pub(super) fn draw_archive(&mut self, ui: &mut Ui<'_>, s: &mut State, w: f32, ime: bool) {
        if self.archive.scope != Some(s.scope) {
            self.archive = Archive {
                scope: Some(s.scope),
                ..Default::default()
            };
            self.editing = false;
            self.field = None;
            s.cancel_field_paste();
        }
        if w >= 860. || s.selected.entry().is_none() {
            self.archive.detail = false;
        }
        let layout = Layout::new(w, ui.window_size().1, self.archive.detail);
        let find = !ime && ui.shortcut_pressed(Shortcut::command('f'));
        if self.archive.detail && find {
            self.archive.focus_search = true;
            self.back_archive(ui, s);
            return;
        }
        let mut keyboard = !ime && !self.editing && !s.busy() && ui.window_focused();
        ui.column().fill().bg(WHITE).children(|ui| {
            self.archive_header(ui, s, layout);
            if !on_archive(s) || self.library.is_some() {
                return;
            }
            line(ui);
            if layout.filters > 0. {
                self.archive_filters(ui, s, layout, &mut keyboard);
            }
            if !on_archive(s) || self.library.is_some() {
                return;
            }
            ui.row().fill().children(|ui| {
                if layout.sidebar {
                    let selected = if let Some(group) = s.current_group() {
                        Section::Group(group.to_owned())
                    } else if s.favorites_only() {
                        Section::Favorites
                    } else {
                        Section::History
                    };
                    if let Some(section) = navigation(ui, s, selected) {
                        self.navigate_archive(ui, s, section);
                        keyboard = false;
                        return;
                    }
                }
                if !self.archive.detail
                    && self.archive_list(ui, s, layout, find, ime, &mut keyboard)
                {
                    keyboard = false;
                    return;
                }
                if layout.split {
                    ui.column().w(1).h_fill().bg(STROKE);
                }
                if (layout.split || self.archive.detail) && on_archive(s) && self.library.is_none()
                {
                    self.archive_detail(ui, s, layout, ime);
                }
            });
        });
        let count = s.matching().len();
        if !on_archive(s)
            || self.library.is_some()
            || !keyboard
            || self.editing
            || s.busy()
            || s.searching()
            || count == 0
        {
            return;
        }
        if ui.key_pressed(Key::Up) {
            s.move_selection(-1);
        } else if ui.key_pressed(Key::Down) {
            s.move_selection(1);
        } else if ui.key_pressed(Key::Space) && s.selected.ready().is_some() {
            if layout.split || self.archive.detail {
                if !cards::detail_ready(s) {
                    return;
                }
                s.open_preview();
            } else {
                self.archive.detail = true;
            }
        } else {
            return;
        }
        self.archive_transition(ui, s);
    }

    fn archive_header(&mut self, ui: &mut Ui<'_>, s: &mut State, l: Layout) {
        let detail = self.archive.detail;
        ui.row()
            .w_fill()
            .h(l.header)
            .px(if l.compact { 12 } else { 22 })
            .gap(if l.compact { 7 } else { 12 })
            .items_center()
            .children(|ui| {
                let side = if l.compact { 26 } else { 30 };
                ui.image(logo()).size(side, side);
                ui.text(if detail { "记录详情" } else { "资料库" })
                    .font_bold()
                    .text_size(if l.compact { 17 } else { 19 });
                ui.row().w_fill().h(38).drag_window();
                let paused = s.recording == Recording::Paused;
                let stopped = s.recording == Recording::Stopped;
                if !l.compact || (paused || stopped) && (!detail || l.w >= 400.) {
                    ui.text(if stopped {
                        "已全部停止"
                    } else if paused {
                        "记录已暂停"
                    } else if s.is_saved() {
                        "此设备的记录"
                    } else {
                        "仅本次记录"
                    })
                    .text_size(14)
                    .text_color(MUTED);
                }
                if !l.sidebar
                    && !detail
                    && s.is_saved()
                    && !s.groups().is_empty()
                    && tool(ui, I::Folders, "管理分组", s.busy() || s.is_saving())
                {
                    self.open_library(ui, s, Page::Groups);
                    return;
                }
                if !l.sidebar && icon_btn(ui, I::Settings, "偏好设置") {
                    self.open_preferences(ui, s, 0);
                    return;
                }
                if detail && icon_btn(ui, I::ArrowLeft, "返回列表") {
                    self.back_archive(ui, s);
                    return;
                }
                if icon_btn(
                    ui,
                    if detail { I::Layers } else { I::ArrowLeft },
                    "返回快捷面板",
                ) {
                    self.archive = Archive::default();
                    s.close_archive();
                    self.archive_transition(ui, s);
                    return;
                }
                if s.can_hide() && icon_btn(ui, I::Close, "收起资料库") {
                    self.hide(s);
                }
            });
    }

    fn archive_search(
        &mut self,
        ui: &mut Ui<'_>,
        s: &mut State,
        l: Layout,
        find: bool,
        ime: bool,
        keyboard: &mut bool,
    ) {
        let mut theme = ui.theme();
        theme.surface = WASH;
        theme.font_size = 15.;
        theme.control_height = 44.;
        ui.with_theme(theme, |ui| {
            let busy = s.busy();
            let field = ui
                .text_input(&mut s.query)
                .aria_label("搜索文字或来源")
                .icon(I::Search)
                .clearable()
                .w_fill()
                .placeholder("按内容或来源搜索")
                .max_length(256)
                .disabled(busy);
            let query = (if l.compact { field.small() } else { field }).response();
            self.editing = query.focused();
            *keyboard &= !query.focused();
            if query.changed() {
                self.archive.offset = 0;
                s.apply_filter();
                *keyboard = false;
            }
            if ui.take_isolated_paste() {
                s.message = Some("请直接输入搜索词，不读取系统剪贴板");
            }
            if !s.busy() && (find || std::mem::take(&mut self.archive.focus_search)) {
                ui.focus(&query);
                *keyboard = false;
            } else if query.submitted() && !ime && !s.busy() {
                if s.failed_search.is_some() {
                    s.apply_filter();
                    ui.focus(&query);
                } else if !s.searching()
                    && let Some(&first) = s.matching().first()
                {
                    s.select(first);
                    self.archive.offset = 0;
                    self.archive_transition(ui, s);
                }
                *keyboard = false;
            }
        });
    }

    fn archive_filters(&mut self, ui: &mut Ui<'_>, s: &mut State, l: Layout, keyboard: &mut bool) {
        ui.row()
            .w_fill()
            .px(if l.compact { 12 } else { 20 })
            .h(l.filters)
            .items_center()
            .gap(6)
            .children(|ui| {
                if s.is_saved() {
                    if library::history_tabs(ui, s) {
                        self.archive.offset = 0;
                        self.archive_transition(ui, s);
                        *keyboard = false;
                    }
                    let (changed, focus) = library::filter(ui, s, l.w, l.compact);
                    *keyboard &= !focus && !changed;
                    if changed {
                        self.archive.offset = 0;
                        self.archive_transition(ui, s);
                    }
                } else {
                    hint(ui, "仅本次记录");
                }
                if !l.compact {
                    ui.spacer();
                    self.archive_tools(ui, s);
                } else {
                    if !s.is_saved() {
                        ui.spacer();
                    }
                    if tool(
                        ui,
                        I::Trash,
                        "清理记录…",
                        s.busy() || s.count() == 0 || s.is_saving(),
                    ) {
                        clear(s);
                    }
                }
            });
    }

    fn archive_tools(&mut self, ui: &mut Ui<'_>, s: &mut State) {
        for (label, icon) in [
            ("管理模板", I::FileText),
            ("规则与流程", I::ListTree),
            ("清理记录…", I::Trash),
        ] {
            let clear_history = icon == I::Trash;
            let b = ui
                .button(label)
                .small()
                .icon(icon)
                .ghost()
                .disabled(s.busy() || clear_history && (s.count() == 0 || s.is_saving()));
            if b.clicked() {
                if clear_history {
                    clear(s);
                } else {
                    self.open_preferences(ui, s, 0);
                    if icon == I::FileText {
                        self.open_templates(ui, s);
                    } else {
                        self.open_rules(ui, s, None);
                    }
                }
                return;
            }
        }
    }

    fn navigate_archive(&mut self, ui: &mut Ui<'_>, s: &mut State, section: Section) {
        match section {
            Section::History | Section::Favorites => {
                s.set_favorites_only(section == Section::Favorites)
            }
            Section::Group(name) => s.filter_group(Some(name)),
            Section::Groups => self.open_library(ui, s, Page::Groups),
            Section::Templates => {
                self.open_preferences(ui, s, 0);
                self.open_templates(ui, s);
                return;
            }
            Section::Rules => {
                self.open_preferences(ui, s, 0);
                self.open_rules(ui, s, None);
                return;
            }
            Section::Workflows => return self.open_workflows(ui, s),
            Section::Privacy => return self.open_preferences(ui, s, 1),
            Section::Settings => return self.open_preferences(ui, s, 0),
            Section::Clear => clear(s),
        }
        self.archive.offset = 0;
        self.archive_transition(ui, s);
    }
}

fn on_archive(s: &State) -> bool {
    s.visible && !s.quit && s.screen == Screen::Cards && s.in_archive()
}

fn clear(s: &mut State) {
    s.show_settings();
    if s.screen == Screen::Settings {
        s.screen = Screen::Clear;
    }
}

fn tool(ui: &mut Ui<'_>, icon: I, label: &str, disabled: bool) -> bool {
    ui.button(label)
        .small()
        .ghost()
        .icon(icon)
        .icon_only()
        .aria_label(label)
        .tooltip(label)
        .disabled(disabled)
        .clicked()
}

impl Panel {
    fn archive_list(
        &mut self,
        ui: &mut Ui<'_>,
        s: &mut State,
        l: Layout,
        find: bool,
        ime: bool,
        keyboard: &mut bool,
    ) -> bool {
        let mut choose = None;
        let mut star = None;
        let mut change_page = None;
        let mut refresh = false;
        let new = s.new_items();
        ui.column()
            .w(l.list_width())
            .h_fill()
            .px(if l.compact { 10 } else { 16 })
            .children(|ui| {
                ui.row()
                    .w_fill()
                    .h(l.list_header())
                    .px(8)
                    .gap(6)
                    .items_center()
                    .children(|ui| {
                        let label = if let Some(group) = s.current_group() {
                            format!("分组 · {group}")
                        } else if s.favorites_only() {
                            "我的收藏".to_owned()
                        } else if !s.query.is_empty() {
                            "搜索结果".to_owned()
                        } else {
                            "剪贴历史".to_owned()
                        };
                        ui.text(&label)
                            .w_fill()
                            .font_bold()
                            .text_size(if l.compact { 17 } else { 23 })
                            .tooltip(&label)
                            .truncate();
                        if s.results_ready() && (s.current_group().is_some() || s.favorites_only())
                        {
                            let total = s
                                .matching()
                                .iter()
                                .map(|&id| s.repeat_count(id))
                                .sum::<usize>();
                            let prefix = if s.query.is_empty() { "" } else { "匹配 " };
                            hint(ui, format!("{prefix}{total} 条"));
                        }
                        if l.sidebar
                            && s.is_saved()
                            && ui
                                .button("筛选")
                                .outline()
                                .w(104)
                                .disabled(s.busy())
                                .clicked()
                        {
                            self.open_library(ui, s, Page::Filters);
                        }
                    });
                if self.library.is_some() {
                    return;
                }
                ui.row()
                    .w_fill()
                    .px(if l.compact { 0 } else { 8 })
                    .children(|ui| self.archive_search(ui, s, l, find, ime, keyboard));
                ui.row().h(if l.compact { 10 } else { 17 });
                // Search can synchronously replace the frozen IDs. Page only the resulting snapshot.
                let count = s.matching().len();
                let rows = l.capacity();
                if let Some(i) = s
                    .selected
                    .entry()
                    .and_then(|id| s.matching().iter().position(|&n| n == id))
                    && (self.archive.rows != rows
                        || i < self.archive.offset
                        || i >= self.archive.offset + rows)
                {
                    self.archive.offset = i / rows * rows;
                }
                if !s.searching() {
                    self.archive.offset = self
                        .archive
                        .offset
                        .min(count.saturating_sub(1) / rows * rows);
                }
                self.archive.rows = rows;
                let offset = self.archive.offset;
                let last = (offset + rows).min(count);
                let busy = s.busy() || s.searching();
                ui.column().fill().overflow_hidden().children(|ui| {
                    if count == 0 {
                        if s.failed_search.is_some() {
                            ui.column().fill().center().gap(6).children(|ui| {
                                ui.text("搜索未完成").font_semibold();
                                cards::retry_search(ui, s, ime);
                            });
                            return;
                        }
                        ui.spacer();
                        let note = if s.searching() {
                            "正在搜索…"
                        } else if !s.query.is_empty() {
                            "没有匹配项，请换个关键词"
                        } else if s.current_group().is_some() {
                            "这个分组没有记录"
                        } else if s.favorites_only() {
                            "没有匹配的收藏"
                        } else {
                            "还没有记录"
                        };
                        ui.text(note).w_fill().text_color(MUTED);
                        ui.spacer();
                        return;
                    }
                    for i in offset..last {
                        let id = s.matching()[i];
                        let Some(row) = s.row(id).cloned() else {
                            continue;
                        };
                        let image = row
                            .picture_meta()
                            .and_then(|_| self.pictures.bitmap(s, id, false));
                        let app = self.app_icons.source(ui, &row.origin);
                        let hit = ui.key(("archive-event", id), |ui| {
                            entry(ui, &row, i, l, image.as_ref(), app.as_ref(), s)
                        });
                        match hit {
                            Some(EntryHit::Star) => star = Some(id),
                            Some(EntryHit::Open) => choose = Some(id),
                            None => (),
                        }
                    }
                });
                ui.row()
                    .w_fill()
                    .h(32)
                    .px(6)
                    .gap(4)
                    .items_center()
                    .children(|ui| {
                        let b = ui
                            .button(format!("新增 {new} 条"))
                            .small()
                            .ghost()
                            .icon(I::Refresh)
                            .aria_label("刷新资料库")
                            .tooltip("刷新记录，保留搜索并清除选择")
                            .disabled(s.busy());
                        refresh = (if new > 0 { b } else { b.icon_only() }).clicked();
                        if let Some(note) = s.library_note().or(s.message) {
                            ui.text(note)
                                .w_fill()
                                .truncate()
                                .tooltip(note)
                                .text_size(12)
                                .text_color(TEAL);
                        } else if count > rows {
                            ui.text(format!("{}–{last} / {count}", offset + 1))
                                .w_fill()
                                .text_size(13)
                                .text_color(MUTED)
                                .truncate();
                        } else {
                            ui.spacer();
                        }
                        if count > rows {
                            if tool(ui, I::ChevronLeft, "上一页", busy || offset == 0) {
                                change_page = Some(offset.saturating_sub(rows));
                            }
                            hint(
                                ui,
                                format!("{} / {}", offset / rows + 1, count.div_ceil(rows).max(1)),
                            );
                            if tool(ui, I::ChevronRight, "下一页", busy || last >= count) {
                                change_page = Some(last);
                            }
                        }
                    });
            });
        if refresh {
            s.refresh();
            self.archive.offset = 0;
        } else if let Some(id) = star {
            s.toggle_favorite(id);
        } else if let Some(id) = choose {
            s.select(id);
            self.archive.detail = !l.split;
        } else if let Some(start) = change_page {
            if let Some(&id) = s.matching().get(start) {
                self.archive.offset = start;
                s.select(id);
            }
        } else {
            return false;
        }
        self.archive_transition(ui, s);
        true
    }

    fn archive_detail(&mut self, ui: &mut Ui<'_>, s: &mut State, l: Layout, ime: bool) {
        let width = l.detail_width();
        let Some(row) = s
            .selected_row()
            .filter(|row| row.inline().is_some())
            .cloned()
        else {
            ui.column()
                .w(width)
                .h_fill()
                .p(16)
                .center()
                .gap(8)
                .bg(WHITE)
                .children(|ui| {
                    if cards::awaiting_detail(s) {
                        glyph(
                            ui,
                            if s.detail_loading() {
                                I::Hourglass
                            } else {
                                I::FileSearch
                            },
                            28.,
                            TEAL,
                        );
                        cards::detail_status(ui, s, ime, false);
                        hint(ui, cards::selected_size(s));
                        return;
                    }
                    glyph(ui, I::FileSearch, 28., TEAL);
                    ui.text(if s.searching() {
                        "正在搜索…"
                    } else if s.failed_search.is_some() {
                        "重试搜索后可查看匹配项"
                    } else {
                        "选中记录查看详情"
                    })
                    .font_medium();
                    hint(ui, "资料库只复制，不向原窗口发送按键");
                });
            return;
        };
        let app = self.app_icons.source(ui, &row.origin);
        let stamp = s.selected.ready().map(|v| (v.session, v.revision, v.entry));
        let ready = stamp.is_some() && !s.busy() && !s.searching();
        let short = l.height < 395.;
        let pad = if l.compact {
            12.
        } else if l.split {
            32.
        } else {
            20.
        };
        let inner = width - 2. * pad;
        let head = if short { 52. } else { 78. };
        let bar = if short { 34. } else { 38. };
        let gap = if short { 6. } else { 14. };
        let meta = if short {
            36.
        } else if l.height < 490. {
            48.
        } else {
            70.
        };
        let body = l.height - head - bar - gap - meta;
        ui.column().w(width).h_fill().px(pad).children(|ui| {
            ui.row()
                .w_fill()
                .h(head)
                .gap(8)
                .items_center()
                .children(|ui| {
                    ui.text(heading(&row, true))
                        .w_fill()
                        .font_bold()
                        .text_size(if short { 18 } else { 23 })
                        .truncate();
                    // Keep the exact format and empty-board safeguards of the quick panel.
                    if s.recording == Recording::Stopped {
                        chip(ui, "仅管理", TEAL, PALE);
                    } else if s.target_name().is_none() {
                        self.actions(ui, s, ready, l.w);
                    }
                });
            ui.row()
                .w_fill()
                .h(bar)
                .gap(5)
                .items_center()
                .children(|ui| {
                    let label = if row.protected {
                        "脱敏内容"
                    } else if kind(&row).1 == I::Globe && row.applied.is_empty() {
                        "原始链接"
                    } else {
                        "历史副本"
                    };
                    chip(ui, label, MUTED, Color::hex(0xeaf0ed));
                    ui.spacer();
                    ui.key(("archive-entry", stamp, row.favorite), |ui| {
                        if s.recording != Recording::Stopped && tool(ui, I::Eye, "预览记录", !ready)
                        {
                            s.open_preview();
                            return;
                        }
                        let disabled = !ready || s.is_saving();
                        if s.is_saved() {
                            let label = if row.favorite {
                                "取消收藏"
                            } else {
                                "收藏此条"
                            };
                            let b = ui
                                .button(label)
                                .small()
                                .icon(I::Star)
                                .icon_only()
                                .aria_label(label)
                                .tooltip(library::favorite_hint(&row))
                                .disabled(disabled);
                            if (if row.favorite { b.primary() } else { b.ghost() }).clicked() {
                                s.toggle_favorite(row.id);
                                ui.clear_focus();
                                return;
                            }
                            if tool(ui, I::Folder, "设置分组", disabled) {
                                self.open_library(ui, s, Page::Entry);
                                return;
                            }
                        }
                        if tool(ui, I::Trash, "删除此条", disabled) {
                            self.open_library(ui, s, Page::Delete);
                        }
                    });
                });
            if !on_archive(s) || self.library.is_some() {
                return;
            }
            ui.row().h(gap);
            ui.key(("archive-view", stamp), |ui| {
                if let Some(pic) = row.picture_meta() {
                    let raster = self.pictures.bitmap(s, row.id, true);
                    ui.column()
                        .fill()
                        .bg(WASH)
                        .rounded(10)
                        .center()
                        .gap(6)
                        .overflow_hidden()
                        .children(|ui| {
                            pictures::image(ui, pic, raster.as_ref(), inner - 16., body - 36.);
                            hint(ui, pictures::description(pic));
                        });
                    metadata(ui, &row, s, meta, inner, app.as_ref());
                    return;
                }
                let manual = s.last_manual_rule();
                if let Some(spec) = manual.as_ref()
                    && body < 338.
                {
                    // In compact windows only the contents scroll. The visible
                    // entry, exact-copy action and preview remain anchored.
                    ui.scroll().fill().children(|ui| {
                        ui.column()
                            .w_fill()
                            .bg(WASH)
                            .rounded(10)
                            .p(12)
                            .gap(9)
                            .children(|ui| text_detail(ui, &row, s));
                        metadata(ui, &row, s, meta, inner, app.as_ref());
                        self.manual_actions(ui, s, spec, ready, true);
                    });
                    return;
                }
                ui.scroll()
                    .fill()
                    .bg(WASH)
                    .rounded(10)
                    .p(if short { 12 } else { 20 })
                    .gap(9)
                    .children(|ui| text_detail(ui, &row, s));
                metadata(ui, &row, s, meta, inner, app.as_ref());
                if let Some(spec) = &manual {
                    self.manual_actions(ui, s, spec, ready, false);
                }
            });
        });
    }

    fn manual_actions(
        &mut self,
        ui: &mut Ui<'_>,
        s: &mut State,
        spec: &Spec,
        ready: bool,
        short: bool,
    ) {
        let steps = spec
            .steps
            .iter()
            .map(|step| match step.op {
                Op::Transform(action) => action.title().to_owned(),
                Op::Template(pin) => format!("套用模板 v{}", pin.revision),
                Op::Workflow(pin) => format!("工作流 v{}", pin.revision),
            })
            .collect::<Vec<_>>()
            .join(" → ");
        let disabled = !ready || s.is_saving();
        let full = s.rules().entries.len() >= 64;
        line(ui);
        ui.column()
            .w_fill()
            .h(if short { 198 } else { 238 })
            .py(if short { 10 } else { 24 })
            .gap(if short { 10 } else { 14 })
            .children(|ui| {
                ui.row()
                    .w_fill()
                    .h(32)
                    .gap(16)
                    .items_center()
                    .children(|ui| {
                        ui.text("上次手动动作").font_bold().text_size(19);
                        chip(ui, "仅本次运行", TEAL, SELECTED);
                    });
                ui.text(&steps)
                    .text_size(16)
                    .font_medium()
                    .w_fill()
                    .truncate()
                    .tooltip(&steps);
                ui.text(if full {
                    "已有 64 条规则，请先删除不用的规则。"
                } else {
                    "只复用处理配置。请核对来源和目标。"
                })
                .text_size(if short { 13 } else { 15 })
                .text_color(if full { WARN } else { MUTED })
                .w_fill();
                ui.spacer();
                ui.row()
                    .w_fill()
                    .h(42)
                    .gap(14)
                    .items_center()
                    .children(|ui| {
                        let create = ui
                            .button("从动作创建规则")
                            .primary()
                            .disabled(disabled || full);
                        if (if short { create } else { create.w(156) }).clicked() {
                            self.open_preferences(ui, s, 0);
                            self.open_last_rule(ui, s);
                            return;
                        }
                        let clear = ui.button("清除动作").outline().disabled(disabled);
                        if (if short { clear } else { clear.w(120) }).clicked() {
                            s.forget_last_manual_rule();
                            ui.clear_focus();
                            ui.request_repaint();
                        }
                    });
            });
    }
}

fn metadata(
    ui: &mut Ui<'_>,
    row: &Entry,
    s: &State,
    height: f32,
    width: f32,
    app: Option<&Artwork>,
) {
    ui.row()
        .w_fill()
        .h(height)
        .gap(12)
        .px(4)
        .items_center()
        .children(|ui| {
            let note = s.message.or_else(|| s.library_note()).or_else(|| {
                if s.recording == Recording::Stopped {
                    Some("已全部停止 · 只可浏览和管理历史")
                } else if row.picture_meta().is_some() {
                    Some(pictures::copy_note(s))
                } else if s.may_fill_empty() {
                    Some("仅在剪贴板仍为空时复制")
                } else if !s.anchor_ready() {
                    Some("请刷新后重新选择记录")
                } else {
                    None
                }
            });
            if let Some(note) = note {
                ui.text(note)
                    .w_fill()
                    .truncate()
                    .tooltip(note)
                    .text_size(13)
                    .text_color(TEAL);
                return;
            }
            if let Some(app) = app {
                ui.image(&app.bitmap).size(23, 23);
            }
            let source = cards::source(row);
            let text = format!("{source}     /     {}", kind(row).0);
            ui.text(&text)
                .w_fill()
                .truncate()
                .tooltip(&text)
                .text_size(14)
                .text_color(MUTED);
            if let Some(group) = &row.group {
                ui.text(group)
                    .w(width * 0.28)
                    .truncate()
                    .tooltip(group)
                    .text_size(13)
                    .text_color(TEAL);
            }
            hint(ui, cards::age(row));
        });
}

fn kind(row: &Entry) -> (&'static str, I) {
    if let Some(pic) = row.picture_meta() {
        return (pic.kind.label(), I::Image);
    }
    if row.text_bytes() > row.excerpt().len() {
        return if row.has_html() {
            ("富文本", I::FileText)
        } else {
            ("文本", I::AlignLeft)
        };
    }
    let sample = row.excerpt().trim_start();
    let (kind, icon, label, _) = cards::classify(sample);
    if matches!(
        kind,
        cards::Kind::Link | cards::Kind::Json | cards::Kind::Markdown | cards::Kind::Color(_)
    ) {
        (label, icon)
    } else if row.has_html() {
        ("富文本", I::FileText)
    } else {
        ("文本", I::AlignLeft)
    }
}

enum EntryHit {
    Open,
    Star,
}

fn heading(row: &Entry, detail: bool) -> String {
    let title = cards::entry_summary(row);
    let trimmed = title.trim_start();
    // A pretty-printed object often starts with just "{" or "[\n  {".
    // Use a line already in the excerpt, without parsing or fetching a body.
    if matches!(trimmed.trim_end(), "{" | "[")
        && let Some(line) = row
            .excerpt()
            .lines()
            .map(str::trim)
            .find(|line| !matches!(*line, "" | "{" | "["))
        && !line.starts_with(['}', ']'])
    {
        return line.strip_suffix(',').unwrap_or(line).to_owned();
    }
    if let Some(link) = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
    {
        let host = link.split(['/', '?', '#']).next().unwrap_or_default();
        // Keep ambiguous or truncated authorities visible verbatim.
        if !host.is_empty()
            && !host.contains(['@', '\\'])
            && !host.chars().any(char::is_whitespace)
            && (host.len() < link.len() || title.len() == row.text_bytes())
        {
            return if detail {
                host.to_owned()
            } else {
                link.split(['?', '#']).next().unwrap_or(link).to_owned()
            };
        }
    }
    title
}

// This is a line break hint for a bounded excerpt, not a validity check.
// Leave commas and escaped quotes inside string literals together.
fn code_break(title: &str) -> Option<(&str, &str)> {
    let mut quoted = false;
    let mut chars = title.char_indices();
    while let Some((at, ch)) = chars.next() {
        match ch {
            '\\' if quoted => {
                chars.next();
            }
            '"' => quoted = !quoted,
            ',' if !quoted => {
                let (a, b) = title.split_at(at + 1);
                let b = b.trim_start();
                return (!b.is_empty()).then_some((a, b));
            }
            _ => {}
        }
    }
    None
}

fn entry_title(ui: &mut Ui<'_>, row: &Entry, l: Layout, code: bool) {
    let title = heading(row, false);
    let size = if l.compact { 15 } else { 16 };
    // A wrapped label in CPUI cannot shrink below the longest token.
    // Keep snippets in independently truncatable lines so an unbroken
    // value can never move the selection mark or the favorite button.
    if code
        && l.list_width() < 480.
        && title.len() > 24
        && let Some((a, b)) = code_break(&title)
    {
        ui.column().w_fill().gap(0).children(|ui| {
            for line in [a, b] {
                ui.text(line)
                    .w_fill()
                    .font_bold()
                    .text_size(size)
                    .line_height(if l.compact { 17 } else { 19 })
                    .truncate();
            }
        });
    } else {
        ui.text(title)
            .text_size(size)
            .font_bold()
            .w_fill()
            .truncate();
    }
}

fn entry(
    ui: &mut Ui<'_>,
    row: &Entry,
    index: usize,
    l: Layout,
    bitmap: Option<&Bitmap>,
    app: Option<&Artwork>,
    s: &State,
) -> Option<EntryHit> {
    let (label, icon) = kind(row);
    let selected = s.selected.entry() == Some(row.id);
    let busy = s.busy() || s.searching();
    let target = format!("查看第 {} 条", index + 1);
    let mut open = false;
    let mut star = false;
    let ((), hit) = ui
        .row()
        .h(l.row_height() - 5.)
        .w_fill()
        .px(if l.compact { 9 } else { 18 })
        .gap(if l.compact { 10 } else { 18 })
        .items_center()
        .rounded(10)
        .bg(if selected { SELECTED } else { WHITE })
        .hover(|v| v.bg(if selected { SELECTED } else { PALE }))
        .children_with_response(|ui| {
            if let Some(pic) = row.picture_meta() {
                ui.column()
                    .size(34, 34)
                    .center()
                    .rounded(7)
                    .bg(WASH)
                    .overflow_hidden()
                    .children(|ui| {
                        if bitmap.is_some() {
                            pictures::image(ui, pic, bitmap, 34., 34.);
                        } else {
                            glyph(ui, I::Image, 18., MUTED);
                        }
                    });
            } else {
                let mut theme = ui.theme();
                theme.control_height_sm = 34.;
                theme.radius = 8.;
                theme.font_size_sm = if app.is_some() { 26. } else { 18. };
                theme.accent = app.map_or(WASH, |a| app_color::tint(WHITE, a.accent, 0.18));
                theme.accent_hover = app_color::tint(theme.accent, TEAL, 0.12);
                theme.accent_foreground = PINE;
                let pictogram = app.map_or_else(
                    || cpui::IconSource::from(icon),
                    |art| cpui::IconSource::from(&art.bitmap),
                );
                ui.with_theme(theme, |ui| {
                    open = ui
                        .button(&target)
                        .small()
                        .primary()
                        .icon(pictogram)
                        .icon_only()
                        .aria_label(&target)
                        .aria_description(if selected {
                            "已选中"
                        } else {
                            "查看详情"
                        })
                        .tooltip("查看详情")
                        .disabled(busy)
                        .clicked();
                });
            }
            ui.column().w_fill().gap(5).children(|ui| {
                ui.row().w_fill().gap(6).items_center().children(|ui| {
                    entry_title(ui, row, l, matches!(icon, I::Braces));
                    if selected {
                        ui.row()
                            .size(18, 18)
                            .rounded(9)
                            .bg(TEAL)
                            .center()
                            .children(|ui| {
                                ui.icon(I::Check)
                                    .size(14)
                                    .text_color(WHITE)
                                    .aria_label("已选中");
                            });
                    }
                });
                let repeat = s.repeat_count(row.id);
                let repeated = if repeat > 1 {
                    format!(" ×{repeat}")
                } else {
                    String::new()
                };
                let source = cards::source(row);
                let age = cards::age(row);
                let size = row.size();
                let mut description = if row.has_html() {
                    format!("{label} · HTML{repeated}  {source}  {age}  {size} 字节")
                } else if l.list_width() < 360. {
                    format!("{label}{repeated} {source} {age} {size} 字节")
                } else {
                    format!("{label}{repeated}   {source}   {age}   {size} 字节")
                };
                if s.current_group().is_none()
                    && let Some(group) = &row.group
                {
                    description.push_str("   ·   ");
                    description.push_str(group);
                }
                let caption = ui
                    .text(&description)
                    .text_color(MUTED)
                    .text_size(13)
                    .w_fill()
                    .truncate();
                if row.has_html() {
                    caption.tooltip(format!("{description}\n{}", cards::size_label(row)));
                } else {
                    caption.tooltip(&description);
                }
            });
            if row.picture_meta().is_some() {
                open = tool(ui, I::ChevronRight, &target, busy);
            }
            if s.is_saved() {
                let text = if row.favorite {
                    "取消收藏"
                } else {
                    "收藏"
                };
                star = ui.key(("archive-star", row.favorite), |ui| {
                    let b = ui
                        .button(text)
                        .small()
                        .icon(I::Star)
                        .icon_only()
                        .aria_label(format!("{text}第 {} 条", index + 1))
                        .tooltip(library::favorite_hint(row))
                        .disabled(busy || s.is_saving());
                    (if row.favorite { b.primary() } else { b.ghost() }).clicked()
                });
            }
        });
    ui.row().w_fill().h(5).items_center().px(13).children(|ui| {
        if !selected {
            line(ui);
        }
    });
    if !busy && hit.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    if star {
        Some(EntryHit::Star)
    } else if !busy && (open || hit.clicked()) {
        Some(EntryHit::Open)
    } else {
        None
    }
}

fn swatch(text: &str) -> Option<Color> {
    let code = text.strip_prefix('#')?;
    if code.len() != 6 || !code.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(code, 16).ok().map(Color::hex)
}

fn text_detail(ui: &mut Ui<'_>, row: &Entry, s: &State) {
    let Some(data) = row.inline() else {
        return;
    };
    if row.has_html() {
        let stopped = s.recording == Recording::Stopped;
        let limit = pictures::html_limit_note(row).map(|limit| {
            let action = if stopped {
                "已全部停止"
            } else {
                "仅可复制纯文本"
            };
            format!("{limit}，{action}")
        });
        let (note, color) = if let Some(limit) = limit.as_deref() {
            (limit, WARN)
        } else if stopped {
            ("含 HTML · 已全部停止，仅可查看", MUTED)
        } else {
            ("含 HTML · 默认复制纯文本，预览时检查格式", MUTED)
        };
        ui.text(note)
            .w_fill()
            .text_size(13)
            .line_height(18)
            .text_color(color);
    }
    if let Some(rgb) = swatch(&data.text) {
        let short = row.has_html() && ui.window_size().1 < 400.;
        ui.row()
            .h(if short { 26 } else { 46 })
            .w_fill()
            .rounded(7)
            .bg(rgb);
    }
    if !row.applied.is_empty() {
        let names = row
            .applied
            .iter()
            .map(|pin| {
                s.rules().pinned(*pin).map_or_else(
                    || cards::deleted_rule(*pin),
                    |spec| format!("{} v{}", spec.name, pin.revision),
                )
            })
            .collect::<Vec<_>>()
            .join(" → ");
        let stage = match cards::history_stage(s, row) {
            cards::HistoryStage::Plain => "保存时已移除 HTML",
            cards::HistoryStage::Copy => "复制时整理",
            cards::HistoryStage::Missing => "历史副本",
        };
        ui.text(format!("{stage} · {names}"))
            .text_color(MUTED)
            .w_fill()
            .text_size(13);
        line(ui);
    }
    let shown = cards::prefix(&data.text, 16 * 1024);
    if shown.len() < row.text_bytes() {
        ui.text("仅显示前 16 KiB · 复制使用全文")
            .text_size(13)
            .text_color(WARN)
            .w_fill();
    }
    let text = ui.text(shown).text_size(16).line_height(27).w_fill();
    if matches!(kind(row).1, I::Braces | I::Globe) {
        text.mono();
    }
}
