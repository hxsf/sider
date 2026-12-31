//! A target-free browser over the current frozen result set. Only window
//! geometry and a list offset survive navigation; payloads stay in Session.
use super::{library::Page, *};
use cliploom::model::Entry;
use cpui::{Bitmap, CursorIcon};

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
    margin: f32,
    gap: f32,
    sidebar: bool,
    split: bool,
    compact: bool,
}

impl Layout {
    fn new(w: f32, h: f32, detail: bool) -> Self {
        let short = h < 352.;
        let margin = if short {
            20.
        } else if w >= 850. {
            36.
        } else {
            24.
        };
        let gap = if short { 8. } else { 12. };
        let sidebar = w >= 1100.;
        let split = w >= 860.;
        let filters = !sidebar && (split || !detail);
        let height = h - margin - 40. - gap - if filters { 32. + gap } else { 0. };
        Self {
            w,
            height,
            margin,
            gap,
            sidebar,
            split,
            compact: w < 640.,
        }
    }

    fn available(self) -> f32 {
        self.w - self.margin - if self.sidebar { 184. + self.gap } else { 0. }
    }

    fn list_width(self) -> f32 {
        if self.split {
            (self.available() * 0.395).round().clamp(320., 400.)
        } else {
            self.available()
        }
    }

    fn capacity(self) -> usize {
        // Subtract title, pager, padding and gaps. Never build invisible
        // event rows merely to find the current page.
        (((self.height - 96.) / 60.).floor() as usize).clamp(1, 12)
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
        if w >= 860. || s.selected_row().is_none() {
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
        self.archive_header(ui, s, layout, ime, find, &mut keyboard);
        if !on_archive(s) || self.library.is_some() {
            return;
        }
        if !layout.sidebar && !self.archive.detail {
            self.archive_filters(ui, s, layout, &mut keyboard);
        }
        if !on_archive(s) || self.library.is_some() {
            return;
        }
        let count = s.matching().len();
        let rows = layout.capacity();
        let selected = s
            .selected
            .entry()
            .and_then(|id| s.matching().iter().position(|&n| n == id));
        if !self.archive.detail {
            if let Some(i) = selected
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
        }
        ui.row().fill().gap(layout.gap).children(|ui| {
            if layout.sidebar && self.archive_sidebar(ui, s, layout) {
                keyboard = false;
                return;
            }
            if !self.archive.detail && self.archive_list(ui, s, layout) {
                keyboard = false;
                return;
            }
            if (layout.split || self.archive.detail) && on_archive(s) && self.library.is_none() {
                self.archive_detail(ui, s, layout);
            }
        });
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
                s.open_preview();
            } else {
                self.archive.detail = true;
            }
        } else {
            return;
        }
        self.archive_transition(ui, s);
    }

    fn archive_header(
        &mut self,
        ui: &mut Ui<'_>,
        s: &mut State,
        l: Layout,
        ime: bool,
        find: bool,
        keyboard: &mut bool,
    ) {
        let detail = self.archive.detail;
        ui.row()
            .w_fill()
            .h(40)
            .gap(if l.compact { 5 } else { 10 })
            .items_center()
            .children(|ui| {
                let back = if detail {
                    "返回列表"
                } else {
                    "返回快捷面板"
                };
                if icon_btn(ui, I::ArrowLeft, back) {
                    if detail {
                        self.back_archive(ui, s);
                    } else {
                        self.archive = Archive::default();
                        s.close_archive();
                        self.archive_transition(ui, s);
                    }
                    *keyboard = false;
                    return;
                }
                if !l.compact {
                    ui.image(logo()).size(30, 30);
                }
                ui.text(if detail { "记录详情" } else { "资料库" })
                    .font_semibold()
                    .text_size(if l.compact { 16 } else { 19 });
                if !l.compact || detail {
                    chip(ui, "仅复制", TEAL, PALE);
                }
                if !detail {
                    let busy = s.busy();
                    let field = ui
                        .text_input(&mut s.query)
                        .aria_label("搜索文字或来源")
                        .icon(I::Search)
                        .clearable()
                        .placeholder(if l.compact {
                            "搜索记录"
                        } else {
                            "按内容或来源搜索"
                        })
                        .max_length(256)
                        .disabled(busy);
                    let query = (if l.compact {
                        field.w_fill().small()
                    } else {
                        field.w((l.w * 0.36).clamp(210., 420.))
                    })
                    .response();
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
                        if !s.searching()
                            && let Some(&first) = s.matching().first()
                        {
                            s.select(first);
                            self.archive.offset = 0;
                            self.archive_transition(ui, s);
                        }
                        *keyboard = false;
                    }
                }
                if !l.compact || detail {
                    ui.row().w_fill().h(30).drag_window();
                }
                if l.w >= 810. {
                    hint(
                        ui,
                        if s.recording == Recording::Paused {
                            "记录已暂停"
                        } else if s.is_saved() {
                            "本机历史"
                        } else {
                            "仅本次记录"
                        },
                    );
                }
                if !s.busy() && icon_btn(ui, I::Settings, "偏好设置") {
                    s.show_settings();
                    return;
                }
                if s.can_hide() && icon_btn(ui, I::Close, "收起资料库") {
                    self.hide(s);
                }
            });
    }

    fn archive_filters(&mut self, ui: &mut Ui<'_>, s: &mut State, l: Layout, keyboard: &mut bool) {
        ui.row()
            .w_fill()
            .h(32)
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
                    self.archive_tools(ui, s, false);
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

    fn archive_tools(&mut self, ui: &mut Ui<'_>, s: &mut State, vertical: bool) {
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
            if (if vertical { b.w_fill() } else { b }).clicked() {
                if clear_history {
                    clear(s);
                } else {
                    s.show_settings();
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

    fn archive_sidebar(&mut self, ui: &mut Ui<'_>, s: &mut State, l: Layout) -> bool {
        let mut picked = None;
        let groups = s.groups();
        let mut selected_group = None;
        let mut manage = false;
        ui.column().w(184).h_fill().gap(8).children(|ui| {
            ui.text("此设备的记录")
                .text_color(MUTED)
                .text_size(13)
                .font_medium();
            for (favorite, title, icon, count) in [
                (false, "剪贴历史", I::History, s.count()),
                (true, "我的收藏", I::Star, s.saved_count()),
            ] {
                let on = s.current_group().is_none() && favorite == s.favorites_only();
                let b = ui
                    .button(format!("{title}  {count}"))
                    .icon(icon)
                    .aria_label(title)
                    .disabled(s.busy() || favorite && !s.is_saved())
                    .w_fill();
                if (if on { b.primary() } else { b.ghost() }).clicked() {
                    picked = Some(favorite);
                }
            }
            line(ui);
            if l.height >= 410. && s.is_saved() {
                ui.row().w_fill().h(32).items_center().children(|ui| {
                    hint(ui, "收藏分组");
                    ui.spacer();
                    manage = tool(
                        ui,
                        I::Folders,
                        "管理分组",
                        s.busy() || s.is_saving() || groups.is_empty(),
                    );
                });
                if groups.is_empty() {
                    ui.text("选中记录后可设置分组")
                        .w_fill()
                        .text_color(MUTED)
                        .text_size(12);
                    ui.spacer();
                } else {
                    ui.list(groups.len())
                        .fill()
                        .row_height(36)
                        .row_key(|i| &groups[i])
                        .show(|ui, i| {
                            let name = &groups[i];
                            let mut label: String = name.chars().take(9).collect();
                            if label.len() < name.len() {
                                label.push('…');
                            }
                            let b = ui
                                .button(label)
                                .aria_label(format!("筛选分组 · {name}"))
                                .icon(I::Folder)
                                .w_fill()
                                .small()
                                .tooltip(name)
                                .disabled(s.busy());
                            if (if s.current_group() == Some(name.as_str()) {
                                b.primary()
                            } else {
                                b.ghost()
                            })
                            .clicked()
                            {
                                selected_group = Some(name.clone());
                            }
                        });
                }
            } else {
                if s.is_saved() && library::filter(ui, s, l.w, true).0 {
                    self.archive.offset = 0;
                }
                ui.spacer();
            }
            line(ui);
            if l.height >= 330. {
                self.archive_tools(ui, s, true);
            } else if tool(
                ui,
                I::Trash,
                "清理记录…",
                s.busy() || s.count() == 0 || s.is_saving(),
            ) {
                clear(s);
            }
        });
        if !on_archive(s) {
            return true;
        }
        if manage {
            self.open_library(ui, s, Page::Groups);
            return true;
        }
        if let Some(favorite) = picked {
            s.set_favorites_only(favorite);
        } else if let Some(name) = selected_group {
            s.filter_group(Some(name));
        } else {
            return false;
        }
        self.archive.offset = 0;
        self.archive_transition(ui, s);
        true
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
    fn archive_list(&mut self, ui: &mut Ui<'_>, s: &mut State, l: Layout) -> bool {
        let count = s.matching().len();
        let offset = self.archive.offset;
        let rows = self.archive.rows;
        let last = (offset + rows).min(count);
        let mut choose = None;
        let mut change_page = None;
        let mut refresh = false;
        let new = s.new_items();
        let busy = s.busy() || s.searching();
        ui.column()
            .w(l.list_width())
            .h_fill()
            .gap(8)
            .p(10)
            .bg(WHITE)
            .rounded(12)
            .border(1, STROKE)
            .children(|ui| {
                ui.row()
                    .w_fill()
                    .h(32)
                    .gap(6)
                    .items_center()
                    .children(|ui| {
                        let label = if !s.query.is_empty() {
                            "搜索结果"
                        } else if let Some(group) = s.current_group() {
                            group
                        } else if s.favorites_only() {
                            "我的收藏"
                        } else {
                            "剪贴历史"
                        };
                        ui.text(label)
                            .w_fill()
                            .font_semibold()
                            .text_size(16)
                            .truncate();
                        hint(ui, format!("{count} 条"));
                        let b = ui
                            .button(format!("新增 {new} 条"))
                            .small()
                            .outline()
                            .icon(I::Refresh)
                            .aria_label("刷新资料库")
                            .tooltip("刷新记录，保留搜索并清除选择")
                            .disabled(s.busy());
                        refresh = (if new > 0 { b } else { b.icon_only() }).clicked();
                    });
                ui.column().fill().gap(4).overflow_hidden().children(|ui| {
                    if count == 0 {
                        ui.spacer();
                        let note = if s.searching() {
                            "正在搜索…"
                        } else if !s.query.is_empty() {
                            "没有匹配项，请换个关键词"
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
                            .data
                            .image
                            .as_ref()
                            .and_then(|_| self.pictures.bitmap(s, id, false));
                        let selected = s.selected.entry() == Some(id);
                        if ui.key(("archive-event", id), |ui| {
                            entry(
                                ui,
                                &row,
                                i,
                                selected,
                                image.as_ref(),
                                s.repeat_count(id),
                                busy,
                            )
                        }) {
                            choose = Some(id);
                        }
                    }
                });
                ui.row()
                    .w_fill()
                    .h(32)
                    .gap(4)
                    .items_center()
                    .children(|ui| {
                        let status = s.library_note().or(s.message);
                        if let Some(note) = status {
                            ui.text(note)
                                .w_fill()
                                .truncate()
                                .tooltip(note)
                                .text_size(12)
                                .text_color(TEAL);
                        } else if count > 0 {
                            ui.text(format!("{}–{last} / {count}", offset + 1))
                                .w_fill()
                                .text_size(13)
                                .text_color(MUTED)
                                .truncate();
                        } else {
                            ui.spacer();
                        }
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
                    });
            });
        if refresh {
            s.refresh();
            self.archive.offset = 0;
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

    fn archive_detail(&mut self, ui: &mut Ui<'_>, s: &mut State, l: Layout) {
        let width = if l.split {
            l.available() - l.list_width() - l.gap
        } else {
            l.available()
        };
        let Some(row) = s.selected_row().cloned() else {
            ui.column()
                .w(width)
                .h_fill()
                .p(16)
                .center()
                .gap(8)
                .bg(WHITE)
                .border(1, STROKE)
                .rounded(12)
                .children(|ui| {
                    glyph(ui, I::FileSearch, 28., TEAL);
                    ui.text(if s.searching() {
                        "正在搜索…"
                    } else {
                        "选中记录查看详情"
                    })
                    .font_medium();
                    hint(ui, "资料库只复制，不向原窗口发送按键");
                });
            return;
        };
        let stamp = s.selected.ready().map(|v| (v.session, v.revision, v.entry));
        let manage = s.busy() || s.is_saving() || stamp.is_none();
        let short = l.height < 330.;
        let pad = if short { 10. } else { 14. };
        let gap = if short { 6. } else { 10. };
        let width_inner = width - 2. * pad;
        let (kind, icon) = kind(&row);
        ui.column()
            .w(width)
            .h_fill()
            .p(pad)
            .gap(gap)
            .bg(WHITE)
            .rounded(12)
            .border(1, STROKE)
            .children(|ui| {
                ui.row()
                    .w_fill()
                    .h(32)
                    .gap(6)
                    .items_center()
                    .children(|ui| {
                        glyph(ui, icon, 18., TEAL);
                        ui.text(kind).w_fill().font_semibold().truncate();
                        ui.key(("archive-entry", stamp, row.favorite), |ui| {
                            if s.is_saved() {
                                let label = if row.favorite {
                                    "取消收藏"
                                } else {
                                    "收藏此条"
                                };
                                let star = ui
                                    .button(label)
                                    .small()
                                    .icon(I::Star)
                                    .aria_label(label)
                                    .tooltip(if row.favorite {
                                        "取消收藏会移出分组，过期记录将被清理"
                                    } else {
                                        "收藏这条记录"
                                    })
                                    .disabled(manage);
                                let star = if width_inner < 400. {
                                    star.icon_only()
                                } else {
                                    star
                                };
                                if (if row.favorite {
                                    star.primary()
                                } else {
                                    star.outline()
                                })
                                .clicked()
                                {
                                    s.toggle_favorite(row.id);
                                    ui.clear_focus();
                                    return;
                                }
                                let b = ui
                                    .button("设置分组")
                                    .small()
                                    .icon(I::Folder)
                                    .outline()
                                    .aria_label("设置分组")
                                    .tooltip("设置分组")
                                    .disabled(manage);
                                if (if width_inner < 330. { b.icon_only() } else { b }).clicked() {
                                    self.open_library(ui, s, Page::Entry);
                                    return;
                                }
                            }
                            if tool(ui, I::Trash, "删除此条", manage) {
                                self.open_library(ui, s, Page::Delete);
                            }
                        });
                    });
                if self.library.is_some() {
                    return;
                }
                ui.row()
                    .w_fill()
                    .h(22)
                    .gap(6)
                    .items_center()
                    .children(|ui| {
                        let source = cards::source(&row);
                        ui.text(&source)
                            .w_fill()
                            .text_color(MUTED)
                            .text_size(13)
                            .truncate()
                            .tooltip(&source);
                        if let Some(group) = &row.group {
                            ui.text(group)
                                .w(width_inner * 0.30)
                                .truncate()
                                .tooltip(group)
                                .text_size(13)
                                .text_color(TEAL);
                        }
                        hint(ui, cards::age(&row));
                    });
                ui.key(("archive-view", row.id), |ui| {
                    if let Some(pic) = &row.data.image {
                        let raster = self.pictures.bitmap(s, row.id, true);
                        let height = l.height - 2. * pad - 3. * gap - 94.;
                        ui.column()
                            .fill()
                            .bg(WASH)
                            .rounded(10)
                            .center()
                            .gap(6)
                            .overflow_hidden()
                            .children(|ui| {
                                pictures::image(
                                    ui,
                                    pic,
                                    raster.as_ref(),
                                    width_inner - 16.,
                                    height - 36.,
                                );
                                hint(ui, pictures::description(pic));
                            });
                    } else {
                        ui.scroll()
                            .fill()
                            .bg(WASH)
                            .rounded(10)
                            .p(if short { 9 } else { 14 })
                            .gap(9)
                            .children(|ui| text_detail(ui, &row, s));
                    }
                });
                let ready = stamp.is_some() && !s.busy() && !s.searching();
                ui.row()
                    .w_fill()
                    .h(40)
                    .gap(6)
                    .items_center()
                    .children(|ui| {
                        let note = s.message.or_else(|| s.library_note()).unwrap_or_else(|| {
                            if row.data.image.is_some() {
                                pictures::copy_note(s)
                            } else if s.may_fill_empty() {
                                "仅在剪贴板仍为空时复制"
                            } else if !s.anchor_ready() {
                                "请刷新后重新选择记录"
                            } else if row.data.html.is_some() {
                                "预览中可核对格式"
                            } else {
                                "复制后留在资料库"
                            }
                        });
                        ui.text(note)
                            .w_fill()
                            .truncate()
                            .tooltip(note)
                            .text_size(12)
                            .text_color(MUTED);
                        if ui.key(("preview-record", stamp), |ui| {
                            let b = ui
                                .button("预览")
                                .icon(I::Eye)
                                .outline()
                                .aria_label("预览记录")
                                .tooltip("预览内容和可用格式")
                                .disabled(!ready);
                            (if width_inner < 350. { b.icon_only() } else { b }).clicked()
                        }) {
                            s.open_preview();
                            return;
                        }
                        // Retain the exact format and empty-board safeguards used
                        // by the quick panel. A browser never owns a paste target.
                        if s.target_name().is_none() {
                            self.actions(ui, s, ready, l.w);
                        }
                    });
            });
    }
}

fn kind(row: &Entry) -> (&'static str, I) {
    if let Some(pic) = &row.data.image {
        return (pic.kind.label(), I::Image);
    }
    let sample = cards::prefix(&row.data.text, 128).trim_start();
    if sample.starts_with("https://") || sample.starts_with("http://") {
        ("链接", I::Globe)
    } else if sample.starts_with(['[', '{']) {
        ("代码片段", I::Braces)
    } else if sample.len() == 7
        && sample.starts_with('#')
        && sample.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit)
    {
        ("颜色", I::Palette)
    } else if row.data.html.is_some() {
        ("富文本", I::FileText)
    } else {
        ("文本", I::AlignLeft)
    }
}

fn entry(
    ui: &mut Ui<'_>,
    row: &Entry,
    index: usize,
    selected: bool,
    bitmap: Option<&Bitmap>,
    repeat: usize,
    busy: bool,
) -> bool {
    let (label, icon) = kind(row);
    let title = cards::entry_summary(row);
    let mut open = false;
    let ((), hit) = ui
        .row()
        .w_fill()
        .h(56)
        .gap(8)
        .px(8)
        .items_center()
        .rounded(9)
        .bg(if selected { PALE } else { WHITE })
        .border(1, if selected { TEAL } else { STROKE })
        .hover(|v| v.bg(PALE))
        .children_with_response(|ui| {
            ui.column()
                .size(36, 36)
                .center()
                .rounded(7)
                .overflow_hidden()
                .bg(if selected { WHITE } else { WASH })
                .children(|ui| {
                    if let Some(pic) = &row.data.image {
                        if bitmap.is_some() {
                            pictures::image(ui, pic, bitmap, 34., 34.);
                        } else {
                            glyph(ui, I::Image, 18., MUTED);
                        }
                    } else if let Some(rgb) = swatch(&row.data.text) {
                        ui.row().size(24, 24).rounded(6).bg(rgb);
                    } else {
                        let tint = match icon {
                            I::Globe => Color::hex(0x3569b0),
                            I::Braces => Color::hex(0x7051a4),
                            I::FileText => Color::hex(0x976227),
                            _ => TEAL,
                        };
                        glyph(ui, icon, 18., tint);
                    }
                });
            ui.column().w_fill().gap(4).children(|ui| {
                ui.text(&title).font_medium().w_fill().truncate();
                let repeated = if repeat > 1 {
                    format!(" ×{repeat}")
                } else {
                    String::new()
                };
                ui.text(format!(
                    "{label}{repeated} · {} · {}",
                    cards::source(row),
                    cards::age(row)
                ))
                .text_color(MUTED)
                .text_size(12)
                .w_fill()
                .truncate();
            });
            if row.favorite {
                glyph(ui, I::Star, 15., TEAL);
            }
            let target = format!("查看第 {} 条", index + 1);
            open = ui
                .button(&target)
                .aria_label(&target)
                .tooltip("查看详情")
                .small()
                .ghost()
                .icon_only()
                .icon(if selected {
                    I::Success
                } else {
                    I::ChevronRight
                })
                .disabled(busy)
                .clicked();
        });
    if !busy && hit.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    !busy && (open || hit.clicked())
}

fn swatch(text: &str) -> Option<Color> {
    let code = text.strip_prefix('#')?;
    if code.len() != 6 || !code.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(code, 16).ok().map(Color::hex)
}

fn text_detail(ui: &mut Ui<'_>, row: &Entry, s: &State) {
    let title = if row.protected {
        "脱敏内容"
    } else {
        "历史副本"
    };
    ui.text(title).text_color(TEAL).font_medium().text_size(13);
    if let Some(rgb) = swatch(&row.data.text) {
        ui.row().h(46).w_fill().rounded(7).bg(rgb);
    }
    if !row.applied.is_empty() {
        let names = row
            .applied
            .iter()
            .map(|pin| {
                let name = s
                    .rules()
                    .pinned(*pin)
                    .map_or("已删除的规则", |spec| spec.name.as_str());
                format!("{name} v{}", pin.revision)
            })
            .collect::<Vec<_>>()
            .join(" → ");
        ui.text(format!("复制时整理 · {names}"))
            .text_color(MUTED)
            .w_fill()
            .text_size(13);
        line(ui);
    }
    let shown = cards::prefix(&row.data.text, 16 * 1024);
    if shown.len() < row.data.text.len() {
        ui.text("仅显示前 16 KiB · 复制使用全文")
            .text_size(13)
            .text_color(WARN)
            .w_fill();
    }
    let text = ui.text(shown).text_size(15).line_height(23).w_fill();
    if matches!(kind(row).1, I::Braces | I::Globe) {
        text.mono();
    }
}
