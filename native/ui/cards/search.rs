//! Windows U12 → U25 → U37. The live query and the clipboard ticket stay
//! in Session. This page only remembers what has been shown to the user.
use super::*;
use cliploom::model::ViewKey;
use cpui::Response;

const BASE: Color = Color::hex(0x172625);
pub(super) const TILE: Color = Color::hex(0x263d39);
const FIELD: Color = Color::hex(0x223835);
pub(super) const BORDER: Color = Color::hex(0x526c68);
const FOCUS: Color = Color::hex(0xa1f1d2);
const SUB: Color = Color::hex(0xb0cdc6);
const LIGHT: Color = Color::hex(0xd5e4df);
const LIME: Color = Color::hex(0xd1f4a2);
const NOTICE: Color = Color::hex(0xffd09f);

#[derive(Default)]
pub(in crate::ui) struct Shelf {
    scope: u64,
    // Track the commit frontier of the entire frozen view. A newly arrived
    // image may have an earlier event ID than any of the text results.
    refreshed: Option<u64>,
    entered: Option<ViewKey>,
    presented: Option<ViewKey>,
    copy_focus: Option<ViewKey>,
    menu: bool,
    mixed_tab: bool,
}

impl Shelf {
    fn reset(&mut self, scope: u64) {
        *self = Self {
            scope,
            ..Self::default()
        };
    }

    fn batch(&mut self, ui: &mut Ui<'_>) {
        // A single batch can be split at Tab and replayed without its
        // shortcut. Require another real confirmation after a focus transfer.
        let activation = ui
            .input()
            .shortcuts
            .iter()
            .any(|s| matches!(s.key, KeyCode::Named(Key::Enter | Key::Space)));
        if activation {
            self.mixed_tab = ui.input().keys.contains(&Key::Tab);
        }
        if self.mixed_tab {
            ui.take_key(Key::Enter);
            ui.take_key(Key::Space);
        }
    }
}

fn theme_dark(ui: &Ui<'_>) -> Theme {
    Theme {
        foreground: WHITE,
        background: BASE,
        surface: FIELD,
        muted: TILE,
        muted_foreground: SUB,
        border: BORDER,
        border_strong: FOCUS,
        secondary: TILE,
        secondary_foreground: WHITE,
        accent: LIME,
        accent_foreground: PINE,
        accent_hover: Color::hex(0xe0fbc0),
        accent_active: Color::hex(0xbbe28d),
        ring: FOCUS,
        selection: Color::hex(0x375f58),
        font_size: 16.,
        control_height: 42.,
        font_size_sm: 14.,
        ..ui.theme()
    }
}

impl Panel {
    pub(in crate::ui) fn search_shelf(
        &mut self,
        ui: &mut Ui<'_>,
        s: &mut State,
        w: f32,
        ime: bool,
    ) {
        if self.search_state.scope != s.scope {
            self.search_state.reset(s.scope);
        }
        self.search_state.batch(ui);
        let compact = w < 1000.;
        ui.with_theme(theme_dark(ui), |ui| {
            ui.column()
                .fill()
                .bg(BASE)
                .border(1, Color::hex(0x5d7975))
                .rounded(WINDOW_RADIUS)
                .px(if compact { 14 } else { 22 })
                .pt(17)
                .pb(14)
                .gap(17)
                .overflow_hidden()
                .children(|ui| {
                    let mut query = None;
                    let mut keyboard = false;
                    ui.row()
                        .w_fill()
                        .h(42)
                        .gap(if compact { 5 } else { 12 })
                        .items_center()
                        .children(|ui| {
                            let field = self.dark_query(ui, s, w, ime);
                            keyboard = !ime
                                && !self.editing
                                && !field.focused()
                                && !s.busy()
                                && !self.search_state.menu
                                && ui.window_focused();
                            if !self.dark_toolbar(ui, s, w, ime, &field) {
                                query = Some(field);
                            }
                        });
                    let Some(field) = query else { return };
                    if !self.still_on_shelf(s) {
                        return;
                    }
                    self.dark_cards(ui, s, w, keyboard, ime);
                    if !self.still_on_shelf(s) {
                        return;
                    }
                    ui.row()
                        .w_fill()
                        .h(42)
                        .gap(if compact { 5 } else { 12 })
                        .items_center()
                        .children(|ui| {
                            self.dark_footer(ui, s, w, ime, &field);
                        });
                });
        });
    }

    fn still_on_shelf(&self, s: &State) -> bool {
        s.visible
            && s.screen == Screen::Cards
            && self.library.is_none()
            && !s.in_archive()
            && !s.editing_copy()
            && !s.quit
    }

    fn dark_query(&mut self, ui: &mut Ui<'_>, s: &mut State, w: f32, ime: bool) -> Response {
        let busy = s.busy();
        let mut in_search = self.editing || ime;
        if ime && self.editing {
            ui.take_key(Key::Escape);
        }
        let query = ui
            .row()
            .w((w * 0.284).round().clamp(220., 420.))
            .h(42)
            .rounded(10)
            .bg(FIELD)
            .items_center()
            .pl(14)
            .pr(4)
            .border(
                if self.editing { 2 } else { 1 },
                if self.editing { FOCUS } else { BORDER },
            )
            .children(|ui| {
                let field = ui
                    .text_input(&mut s.query)
                    .unframed()
                    .type_to_search_ime()
                    .placeholder(if w < 1000. {
                        "搜索"
                    } else if cfg!(target_os = "macos") {
                        "搜索文字或来源   ⌘F"
                    } else {
                        "搜索文字或来源   Ctrl+F"
                    })
                    .w_fill()
                    .icon(I::Search)
                    .max_length(256)
                    .aria_label("搜索文字或来源")
                    .disabled(busy)
                    .response();
                if !s.query.is_empty() {
                    let count = if s.searching() {
                        "搜索中".to_owned()
                    } else if s.failed_search.is_some() {
                        "待重试".to_owned()
                    } else {
                        format!("匹配 {} 条", s.matching().len())
                    };
                    ui.text(count)
                        .text_color(SUB)
                        .font_medium()
                        .text_size(14)
                        .w(if w < 1000. { 75 } else { 104 });
                    if ui
                        .button("清除搜索")
                        .tooltip("清除搜索")
                        .icon(I::Close)
                        .icon_only()
                        .small()
                        .ghost()
                        .tab_stop(false)
                        .disabled(busy || ime)
                        .clicked()
                    {
                        s.query.clear();
                        s.apply_filter();
                        self.first = 0;
                        self.search_state.reset(s.scope);
                        ui.focus(&field);
                    }
                }
                field
            });
        self.editing = query.focused();
        in_search |= self.editing;
        if query.changed() {
            self.first = 0;
            self.search_state.reset(s.scope);
            s.apply_filter();
        }
        self.field_intent(ui, s, &query, ime);
        if !busy {
            if ui.shortcut_pressed(Shortcut::command('f')) {
                ui.focus(&query);
                self.editing = true;
            } else if query.submitted() && !ime {
                if s.failed_search.is_some() {
                    s.apply_filter();
                    ui.focus(&query);
                } else if !s.searching() && !s.matching().is_empty() && s.new_items() == 0 {
                    self.enter_results(ui, s);
                } else {
                    ui.focus(&query);
                }
            } else if !in_search && !ui.input().command && !ui.input().text.trim().is_empty() {
                let left = 256usize.saturating_sub(s.query.chars().count());
                s.query.extend(
                    ui.input()
                        .text
                        .chars()
                        .filter(|c| !c.is_control())
                        .take(left),
                );
                let end = s.query.len();
                ui.select_text(&query, end..end);
                s.apply_filter();
                ui.focus(&query);
                self.editing = true;
                self.first = 0;
                self.search_state.reset(s.scope);
            }
        }
        if self.editing {
            self.search_state.entered = None;
        }
        query
    }

    fn enter_results(&mut self, ui: &mut Ui<'_>, s: &mut State) {
        ui.clear_focus();
        s.move_selection(0);
        self.editing = false;
        self.search_state.entered = s.selected.ready();
        ui.request_repaint();
    }

    fn dark_toolbar(
        &mut self,
        ui: &mut Ui<'_>,
        s: &mut State,
        w: f32,
        ime: bool,
        field: &Response,
    ) -> bool {
        let compact = w < 1000.;
        let n = s.new_items();
        let busy = s.busy() || ime;
        let selected = s.favorites_only();
        for (title, favorite) in [("历史记录", false), ("收藏", true)] {
            let mut style = ui.theme();
            style.foreground = if s.current_group().is_none() && selected == favorite {
                WHITE
            } else {
                SUB
            };
            let hit = ui.with_theme(style, |ui| {
                let button = ui
                    .button(title)
                    .ghost()
                    .aria_label(if favorite { "收藏" } else { "历史" })
                    .disabled(busy || favorite && !s.library_available());
                (if compact { button.small() } else { button }).clicked()
            });
            if hit {
                if !s.is_saved() && favorite {
                    self.open_library(ui, s, Page::Enable);
                } else {
                    s.set_favorites_only(favorite);
                }
                self.search_state.reset(s.scope);
                self.first = 0;
                self.editing = false;
                ui.clear_focus();
                ui.request_repaint();
                return true;
            }
        }
        let ordinary = s.query.is_empty();
        if s.is_saved()
            && (ordinary || s.current_group().is_some())
            && (n == 0 || w >= 1140.)
            && !s.groups().is_empty()
        {
            let (changed, focused) =
                library::filter(ui, s, if w < 1280. { 900. } else { w }, false);
            if changed {
                self.first = 0;
                self.search_state.reset(s.scope);
                ui.clear_focus();
                ui.request_repaint();
                return true;
            }
            self.editing |= focused;
        }
        if ordinary
            && ui
                .button("模板")
                .ghost()
                .small()
                .disabled(busy || s.mask_reset_required())
                .clicked()
        {
            s.show_settings();
            self.open_templates(ui, s);
            return true;
        }
        let tools_as_text = ordinary && w >= 1100. && n == 0;
        let archive = ui
            .button("资料库")
            .icon(I::Folder)
            .tooltip("资料库")
            .ghost()
            .small()
            .disabled(busy);
        if (if tools_as_text {
            archive
        } else {
            archive.icon_only()
        })
        .clicked()
        {
            s.open_archive();
            return true;
        }
        let settings = ui
            .button("偏好设置")
            .icon(I::Settings)
            .tooltip("偏好设置")
            .small()
            .ghost()
            .disabled(busy);
        if (if tools_as_text {
            settings
        } else {
            settings.icon_only()
        })
        .clicked()
        {
            s.show_settings();
            return true;
        }
        ui.row().w_fill().h(40).drag_window();
        let paused = s.recording == Recording::Paused;
        let record = if paused {
            "继续记录"
        } else if !s.primed() {
            "准备中"
        } else {
            "正在记录"
        };
        let pause = ui
            .button(record)
            .small()
            .ghost()
            .aria_label(if paused {
                "从下一次复制继续记录"
            } else {
                "暂停记录"
            })
            .tooltip(if paused {
                "继续记录"
            } else {
                "暂停记录"
            })
            .disabled(busy || paused && s.is_saving());
        if (if compact {
            pause
                .icon(if paused { I::Play } else { I::Pause })
                .icon_only()
        } else {
            pause
        })
        .clicked()
        {
            s.toggle_pause();
            return true;
        }
        if n > 0 {
            let ready = !busy && !s.searching() && !field.changed();
            let refresh = ui.key(("refresh", s.scope, n), |ui| {
                let b = ui
                    .button(format!("新增 {n} 条    刷新"))
                    .primary()
                    .aria_label(format!("显示 {n} 条新记录"))
                    .disabled(!ready);
                (if compact {
                    b.small().w(130)
                } else {
                    b.w((w * 0.17).round().min(224.))
                })
                .response()
            });
            if ready && field.focused() && !ui.input().shift && ui.key_pressed(Key::Tab) {
                ui.focus(&refresh);
                ui.take_key(Key::Tab);
            }
            if ready && refresh.clicked() {
                let high = s.commit_cutoff();
                s.refresh();
                self.first = 0;
                self.search_state.reset(s.scope);
                self.search_state.refreshed = Some(high);
                ui.focus(field);
                self.editing = true;
                ui.request_repaint();
                return true;
            }
        } else if !s.query.is_empty() {
            let refreshed = s.results_ready()
                && self.search_state.refreshed.is_some()
                && s.selected.entry().is_none();
            ui.text(if refreshed {
                if compact {
                    "已刷新"
                } else {
                    "已刷新    ·    已清除原选择"
                }
            } else {
                "当前只可复制"
            })
            .text_size(14)
            .font_medium()
            .text_color(if refreshed { FOCUS } else { NOTICE });
        }
        false
    }
}

impl Panel {
    fn dark_cards(&mut self, ui: &mut Ui<'_>, s: &mut State, w: f32, keyboard: bool, ime: bool) {
        let compact = w < 1000.;
        let columns = ((w / 315.).round() as usize).clamp(3, 9);
        let gap = if compact { 10. } else { 13. };
        let width =
            ((w - if compact { 28. } else { 54. }) - gap * (columns - 1) as f32) / columns as f32;
        let count = s.matching().len();
        let pos = s
            .selected
            .entry()
            .and_then(|id| s.matching().iter().position(|&row| row == id));
        if let Some(i) = pos {
            self.first = self.first.clamp(i.saturating_sub(columns - 1), i);
        }
        self.first = self.first.min(count.saturating_sub(columns));
        let ordinary = s.query.is_empty();
        if let Some((id, _)) = self
            .digits
            .resolve(ui, s, self.first, columns, keyboard && ordinary)
        {
            s.select(id);
            self.search_state.entered = s.selected.ready();
            ui.clear_focus();
        }
        if count == 0 {
            ui.column().fill().center().gap(12).children(|ui| {
                if s.failed_search.is_some() {
                    ui.text("搜索未完成").text_size(19).font_semibold();
                    retry_search(ui, s, ime);
                    return;
                }
                let hint = if s.searching() {
                    "正在搜索…"
                } else if !s.query.is_empty() {
                    "没有匹配的记录"
                } else if s.current_group().is_some() {
                    "这个分组没有记录"
                } else if s.favorites_only() {
                    "还没有收藏"
                } else if s.mask_reset_required() {
                    "请先核对遮盖词"
                } else if s.recording == Recording::Paused {
                    "记录已暂停"
                } else if !s.primed() {
                    "正在准备剪贴板"
                } else {
                    "下一次复制的内容会出现在这里"
                };
                ui.text(hint).text_size(19).font_semibold();
                if !s.searching()
                    && !s.favorites_only()
                    && s.query.is_empty()
                    && ui.button("试用示例").outline().small().clicked()
                {
                    s.show_demo();
                }
            });
            return;
        }
        let mut hit = None;
        let mut starred = None;
        let ((), strip) = ui.row().fill().gap(gap).children_with_response(|ui| {
            for i in self.first..count.min(self.first + columns) {
                let id = s.matching()[i];
                let Some(row) = s.row(id).cloned() else {
                    continue;
                };
                let info = CardInfo {
                    tight: false,
                    direct: false,
                    numbered: self.digits.numbered(i - self.first),
                    match_hint: s.match_hint(id),
                    note_lines: 0,
                    application: self.app_icons.source(ui, &row.origin),
                    slot: i - self.first,
                    demo: false,
                    star: s.is_saved().then_some(!s.busy() && !s.is_saving() && !ime),
                    repeat: s.repeat_count(id),
                    bitmap: row
                        .picture_meta()
                        .and_then(|_| self.pictures.bitmap(s, id, false)),
                };
                let new = self
                    .search_state
                    .refreshed
                    .is_some_and(|old| row.committed > old);
                let result = ui.key((id, s.scope), |ui| {
                    dark_card(
                        ui,
                        &row,
                        width,
                        s.selected.entry() == Some(id),
                        new,
                        ordinary,
                        info,
                    )
                });
                if result.star {
                    starred = Some(id);
                } else if result.hit {
                    hit = Some(id);
                }
            }
            if !ordinary && s.new_items() > 0 && count < columns && width > 220. {
                ui.column()
                    .w_fill()
                    .h_fill()
                    .pt(17)
                    .px(20)
                    .gap(15)
                    .children(|ui| {
                        ui.text(if self.editing {
                            "搜索框内"
                        } else {
                            "搜索与选择"
                        })
                        .font_semibold()
                        .text_color(FOCUS);
                        ui.text(if self.editing {
                            "左右键移动光标"
                        } else {
                            "左右键选择卡片"
                        })
                        .font_medium();
                        ui.text("Tab 移到刷新按钮").font_medium();
                        ui.text("回车刷新，保留搜索词").font_medium().w_fill();
                    });
            }
        });
        if ime || s.busy() {
            return;
        }
        if let Some(id) = starred {
            s.toggle_favorite(id);
            ui.clear_focus();
            self.editing = false;
            return;
        }
        if let Some(id) = hit {
            s.select(id);
            self.editing = false;
            self.search_state.entered = s.selected.ready();
            ui.clear_focus();
            ui.request_repaint();
            return;
        }
        let over = ui
            .pointer()
            .is_some_and(|(x, y)| strip.rect().contains(x, y));
        let by = self.scroll.steps(ui, over && count > columns);
        if by != 0 {
            let first = self.first.saturating_add_signed(by).min(count - columns);
            if first != self.first {
                self.first = first;
                if let Some(i) = pos {
                    let next = i.clamp(first, first + columns - 1);
                    if next != i {
                        s.select(s.matching()[next]);
                        self.search_state.entered = s.selected.ready();
                    }
                }
                self.digits.shown = None;
                ui.request_repaint();
            }
        } else if keyboard {
            let left = ui.key_pressed(Key::Left);
            if left || ui.key_pressed(Key::Right) {
                s.move_selection(if left { -1 } else { 1 });
                self.search_state.entered = s.selected.ready();
                ui.clear_focus();
                ui.request_repaint();
            } else if ui.key_pressed(Key::Space) && s.selected.ready().is_some() && detail_ready(s)
            {
                s.open_preview();
            } else if self.card_actions_shortcut(ui, s)
                && detail_ready(s)
                && !s.picture_selected()
                && s.selected.ready().is_some()
            {
                self.open_actions(ui, s, None);
            }
        }
    }

    fn dark_footer(&mut self, ui: &mut Ui<'_>, s: &mut State, w: f32, ime: bool, field: &Response) {
        let compact = w < 1000.;
        let selected = s.selected.ready();
        // Loading replaces the ViewKey. Keep only the user's Tab destination
        // for the same result. Permission to copy still needs a fresh frame
        // and an explicit activation of the newly stamped button.
        if self.detail_ready_frame == Some((s.scope, ui.elapsed()))
            && let (Some(old), Some(now)) = (self.search_state.entered, selected)
            && old.entry == now.entry
            && old.session == now.session
        {
            self.search_state.entered = Some(now);
        }
        let pending = s.new_items() > 0;
        let busy = ime || s.busy() || s.searching();
        let enter = !pending && selected.is_none() && !s.matching().is_empty() && !busy;
        let enter_key = enter && field.focused() && self.editing;
        let enabled = selected.is_some() && detail_ready(s) && !busy && !pending;
        let (note, color) = if let Some(note) = s.library_note().or(s.message) {
            (note.to_owned(), LIGHT)
        } else if let Some((note, warning)) = s.capture_notice() {
            (note.to_owned(), if warning { NOTICE } else { LIGHT })
        } else if pending {
            ("剪贴板已更新。刷新后重新选卡，只能复制。".into(), NOTICE)
        } else if s.searching() {
            ("等待搜索结果…".into(), SUB)
        } else if awaiting_detail(s) {
            (selected_size(s), SUB)
        } else if let Some(row) = s.selected_row() {
            let title = display_name(&entry_summary(row), if compact { 10 } else { 22 });
            (
                if compact {
                    format!("已选择「{title}」· 仅复制")
                } else {
                    format!("已选择「{title}」。确认后复制，不发送粘贴指令。")
                },
                LIGHT,
            )
        } else if enter_key {
            (
                if compact {
                    "回车进入结果，再按 Tab 到复制按钮。"
                } else {
                    "只能复制。回车进入结果，选好后按 Tab 到复制按钮。"
                }
                .into(),
                NOTICE,
            )
        } else if enter {
            ("用方向键选卡，或点击「进入结果」。".into(), LIGHT)
        } else {
            ("仅复制，不发送粘贴指令。".into(), SUB)
        };
        let size = if compact { 14 } else { 16 };
        if let Some(message) = recovery::active(s) {
            recovery::show(ui, message, size, NOTICE);
        } else {
            ui.text(&note)
                .w_fill()
                .truncate()
                .tooltip(&note)
                .text_size(size)
                .text_color(color);
        }
        if !self.editing && !s.query.is_empty() {
            if ui
                .button("返回搜索")
                .ghost()
                .small()
                .disabled(busy)
                .clicked()
            {
                ui.focus(field);
                self.editing = true;
                return;
            }
        } else if self.editing && pending && !compact {
            ui.text("搜索框有焦点").text_size(14).text_color(SUB);
        }
        if s.recording == Recording::Paused
            && ui
                .button("仅用一次")
                .aria_label("仅用一次剪贴板文字")
                .outline()
                .small()
                .disabled(!s.can_use_once() || ime)
                .clicked()
        {
            if let Err(e) = s.request_once() {
                s.message = Some(e.message());
            }
            return;
        }
        let menu = self.shelf_menu(ui, s);
        self.search_state.menu = menu;
        if !self.still_on_shelf(s) {
            return;
        }
        if !pending && awaiting_detail(s) {
            self.search_state.presented = None;
            self.search_state.copy_focus = None;
            detail_status(ui, s, ime, true);
            return;
        }
        if selected.is_some() && !pending {
            if ui.button("预览").small().ghost().disabled(busy).clicked() {
                s.open_preview();
                return;
            }
            if !s.picture_selected() {
                self.action_entry(ui, s, w.min(1000.));
                if s.screen != Screen::Cards {
                    return;
                }
            }
        }
        let seen = selected.is_some() && selected == self.search_state.presented;
        self.search_state.presented = if enabled { selected } else { None };
        let width = if compact { 169. } else { 239. };
        if pending || selected.is_none() {
            self.search_state.copy_focus = None;
            let label = if enter_key {
                "进入结果   Enter"
            } else if enter {
                "进入结果"
            } else {
                "先选择一项"
            };
            let style = if enter {
                ui.theme()
            } else {
                Theme {
                    accent: Color::hex(0x354e49),
                    accent_foreground: Color::hex(0xd7e7e5),
                    disabled_opacity: 1.,
                    ..ui.theme()
                }
            };
            if ui.key(("enter", s.scope, enter), |ui| {
                ui.with_theme(style, |ui| {
                    ui.button(label)
                        .aria_label(if enter { "进入结果" } else { label })
                        .w(width)
                        .primary()
                        .disabled(!enter)
                        .clicked()
                })
            }) && enter
            {
                self.enter_results(ui, s);
            }
            return;
        }
        if s.picture_selected() || s.may_fill_empty() || s.destination_pending() || s.rich_output()
        {
            self.actions(ui, s, enabled, w);
            return;
        }
        let stamp = selected.map(|v| (v.session, v.revision, v.entry));
        let ready = enabled && s.anchor_ready() && !s.target_available();
        let show_key = ready && self.search_state.copy_focus == selected;
        let copy = ui.key(("only-copy", stamp, ready), |ui| {
            let title = if show_key {
                "复制纯文本   Enter"
            } else {
                "复制纯文本"
            };
            ui.row()
                .w(width + 8.)
                .h(50)
                .p(4)
                .rounded(13)
                .ring(if show_key { 2 } else { 0 }, FOCUS)
                .children(|ui| {
                    let style = Theme {
                        ring: BASE.alpha(0.),
                        ..ui.theme()
                    };
                    ui.with_theme(style, |ui| {
                        ui.button(title)
                            .aria_label("复制纯文本")
                            .aria_description(if show_key {
                                "按回车键复制已选记录的纯文本，不发送粘贴按键"
                            } else {
                                "只复制已选记录的纯文本，不发送粘贴按键"
                            })
                            .disabled(!ready)
                            .primary()
                            .w_fill()
                            .response()
                    })
                })
        });
        self.search_state.copy_focus = if copy.focused() { selected } else { None };
        if ready
            && seen
            && self.search_state.entered == selected
            && !menu
            && !self.editing
            && !ui.input().shift
            && ui.key_pressed(Key::Tab)
        {
            ui.focus(&copy);
            ui.take_key(Key::Tab);
            self.search_state.copy_focus = selected;
            self.search_state.entered = None;
            return;
        }
        if ready && seen && copy.clicked() && ui.window_focused() {
            Self::submit(s, Intent::Copy);
        }
    }
}

fn dark_card(
    ui: &mut Ui<'_>,
    row: &Entry,
    w: f32,
    on: bool,
    new: bool,
    ordinary: bool,
    info: CardInfo,
) -> CardHit {
    let mut star = false;
    let wide = w >= 266.;
    let horizontal_padding = if wide { 19. } else { 13. };
    let paint = CardPaint::for_icon(info.application.as_ref(), true);
    let (kind, icon, kind_label, _) = card_kind(row);
    let ((), tile) = ui
        .column()
        .w(w)
        .h_fill()
        .rounded(12)
        .bg(paint.body)
        .border(if on { 2 } else { 1 }, if on { FOCUS } else { paint.edge })
        .hover(|style| style.bg(paint.hover))
        .children_with_response(|ui| {
            ui.row()
                .w_fill()
                .items_center()
                .h(41)
                .mt(2)
                .mx(2)
                .px(if wide { 12 } else { 8 })
                .gap(6)
                .bg(paint.bar)
                .rounded_t(10)
                .children(|ui| {
                    let fallback = if row.picture_meta().is_some() {
                        I::Image
                    } else {
                        icon
                    };
                    app_mark(ui, info.application.as_ref(), fallback, paint.text);
                    let label = source(row);
                    ui.text(&label)
                        .w_fill()
                        .truncate()
                        .text_color(paint.text)
                        .text_size(14)
                        .font_semibold()
                        .tooltip(&label);
                    if row.protected {
                        glyph(ui, I::ShieldCheck, 16., paint.text);
                    }
                    if new {
                        chip(ui, "新增", PINE, LIME);
                    }
                    if on {
                        ui.row()
                            .size(20, 20)
                            .center()
                            .rounded(10)
                            .bg(FOCUS)
                            .children(|ui| glyph(ui, I::Check, 15., PINE));
                    }
                });
            ui.column()
                .fill()
                .px(horizontal_padding)
                .pt(7)
                .pb(10)
                .children(|ui| {
                    if let Some(pic) = row.picture_meta() {
                        pictures::thumbnail(ui, pic, info.bitmap.as_ref(), w - 10.);
                    } else {
                        ui.column()
                            .fill()
                            .pt(if wide { 11 } else { 5 })
                            .gap(11)
                            .overflow_hidden()
                            .children(|ui| {
                                let text = row.excerpt();
                                let size = if wide { 20. } else { 18. };
                                let (title, detail) = if matches!(kind, Kind::Json)
                                    && !text.contains(['\r', '\n'])
                                    && let Some(parts) = code_break(text)
                                    && ui.font_system().measure(
                                        cpui::Font::ui(size * ui.theme().text_scale).bold(),
                                        text,
                                    ) > w - 2. * horizontal_padding
                                {
                                    parts
                                } else {
                                    summary_parts(text)
                                };
                                ui.text(title)
                                    .w_fill()
                                    .truncate()
                                    .font_bold()
                                    .text_size(size);
                                if !detail.is_empty() {
                                    ui.text(detail)
                                        .w_fill()
                                        .text_size(15)
                                        .line_height(21)
                                        .line_clamp(2)
                                        .text_color(LIGHT);
                                }
                            });
                    }
                    ui.row()
                        .h(26)
                        .gap(6)
                        .w_fill()
                        .items_center()
                        .children(|ui| {
                            let label = if row.picture_meta().is_some() {
                                "图片"
                            } else if row.has_html() {
                                "富文本"
                            } else {
                                kind_label
                            };
                            let kind = ui.text(label).text_size(14).text_color(LIGHT);
                            (if info.match_hint.is_some() {
                                kind
                            } else {
                                kind.w_fill()
                            })
                            .tooltip(size_label(row));
                            if let Some(hint) = info.match_hint {
                                ui.text(hint)
                                    .w_fill()
                                    .truncate()
                                    .text_size(13)
                                    .text_color(FOCUS);
                            }
                            if info.repeat > 1 {
                                ui.text(format!("×{}", info.repeat))
                                    .text_color(LIGHT)
                                    .text_size(13);
                            }
                            if let Some(enabled) = info.star {
                                let action = if row.favorite {
                                    "取消收藏"
                                } else {
                                    "收藏"
                                };
                                let button = ui
                                    .button("收藏")
                                    .icon(I::Star)
                                    .aria_label(format!("{action}第 {} 条", info.slot + 1))
                                    .tooltip(library::favorite_hint(row))
                                    .icon_only()
                                    .small()
                                    .disabled(!enabled);
                                star = (if row.favorite {
                                    button.primary()
                                } else {
                                    button.ghost()
                                })
                                .clicked();
                            }
                            if info.numbered {
                                ui.text(format!("{} 选中", digit(info.slot)))
                                    .text_size(13)
                                    .text_color(LIGHT);
                            } else if ordinary && info.star.is_some() {
                                reserve_digit(ui, info.slot, false);
                            }
                        });
                });
        });
    if tile.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    CardHit {
        visible: false,
        hit: tile.clicked(),
        star,
    }
}
