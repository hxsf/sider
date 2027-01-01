mod read;
mod recovery;
mod review;
pub(super) mod search;
mod toolbar;
use super::*;
use super::{app_color::tint as blend, app_icons::Artwork, library::Page};
use cliploom::{model::Entry, session::CardPaste};
use cpui::{CursorIcon, KeyCode};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

// A number is local to the displayed page, never the index of a live query.
// Only an already displayed plain card with a stable identity and the
// same physical shortcut may upgrade this gesture from selection to paste.
#[derive(Default)]
pub(super) struct Digits {
    shown: Option<(u64, usize, [u64; 9])>,
    choices: [Option<CardPaste>; 9],
    held: u16,
    press: Option<usize>,
    mixed: bool,
}

impl Digits {
    pub(super) fn observe(&mut self, ui: &mut Ui<'_>, cards: bool) {
        let input = ui.input();
        let mut seen = 0;
        for shortcut in &input.shortcuts {
            if let KeyCode::Char(c @ '1'..='9') = shortcut.key
                && (shortcut.mods.cmd || shortcut.mods.ctrl)
            {
                seen |= 1u16 << (c as u8 - b'1');
            }
        }
        let eligible = cards && ui.window_focused() && !input.cancel;
        if !eligible {
            self.shown = None;
            self.choices = [None; 9];
        }
        self.press = match input.shortcuts.as_slice() {
            [key]
                if eligible
                    && seen != 0
                    && self.held & seen == 0
                    && input.keys.is_empty()
                    && input.text.is_empty()
                    && input.preedit.is_empty()
                    && !input.pressed
                    && !input.released
                    && !input.down
                    && !input.secondary
                    && *key == Shortcut::command(key.key) =>
            {
                Some(seen.trailing_zeros() as usize)
            }
            _ => None,
        };
        // CPUI only exposes key-downs here. A held chord must not select a
        // different event after a refresh, focus change, or page movement.
        self.held = if input.command { self.held | seen } else { 0 };
        if !cards {
            self.mixed = false;
            return;
        }
        if input
            .shortcuts
            .iter()
            .any(|k| matches!(k.key, KeyCode::Named(Key::Enter | Key::Space)))
        {
            self.mixed = seen != 0;
        }
        if seen != 0 || self.mixed {
            // Tab can defer an activation to a later layout pass without
            // its shortcut. A new physical activation has its own shortcut.
            ui.take_key(Key::Enter);
            ui.take_key(Key::Space);
        }
    }

    fn resolve(
        &mut self,
        ui: &Ui<'_>,
        s: &State,
        first: usize,
        columns: usize,
        active: bool,
    ) -> Option<(u64, Option<CardPaste>)> {
        let old = self.shown.take();
        let before = std::mem::take(&mut self.choices);
        let slot = self.press.take();
        if !active || s.searching() || s.busy() || s.library_blocked() && !s.demo {
            return None;
        }
        let page = &s.matching()[first..(first + columns).min(s.matching().len())];
        let mut ids = [0; 9];
        // Leave holes for global chords. Never move another event into a
        // reserved number or let a suppressed paste fall back to selection.
        for (slot, id) in page.iter().take(ids.len()).enumerate() {
            if s.card_digit_available((slot + 1) as u8) {
                ids[slot] = *id;
            }
        }
        self.shown = Some((s.scope, first, ids));
        if ui.panel_shortcut_focus() && ui.window_size().1 >= 300. && ui.input().preedit.is_empty()
        {
            self.choices = s.card_pastes(&ids);
        }
        let slot = slot?;
        let key = digit(slot);
        if ids[slot] == 0 || old != self.shown || !ui.shortcut_pressed(key) {
            return None;
        }
        let intent = before[slot].filter(|choice| {
            self.choices[slot] == Some(*choice)
                && ui.input().confirmed_digit() == Some((slot + 1) as u8)
        });
        Some((ids[slot], intent))
    }

    fn numbered(&self, slot: usize) -> bool {
        self.shown
            .is_some_and(|(_, _, ids)| ids.get(slot).is_some_and(|id| *id != 0))
    }
}

fn digit(slot: usize) -> Shortcut {
    Shortcut::command(char::from(b'1' + slot as u8))
}

fn card_position(slot: usize, selected: bool) -> String {
    format!(
        "本屏第 {} 张{}",
        slot + 1,
        if selected { "，已选中" } else { "" }
    )
}

fn card_source(ui: &mut Ui<'_>, row: &Entry, color: Color) {
    let label = source(row);
    ui.text(&label)
        .w_fill()
        .truncate()
        .font_semibold()
        .text_size(14)
        .text_color(color)
        .tooltip(&label);
}

// A click on the star takes focus out of Search. Keep the star under
// the pointer across that transition without advertising a dead chord.
fn reserve_digit(ui: &mut Ui<'_>, slot: usize, inset: f32) {
    let font = cpui::Font::ui(13. * ui.theme().text_scale);
    let font = if inset > 0. {
        font.weight(cpui::FontWeight::MEDIUM)
    } else {
        font
    };
    let width = ui
        .font_system()
        .measure(font, &format!("{} 选中", digit(slot)));
    ui.row().w(width + 2. * inset);
}

const ENTER_RESULTS: &str = "回车进入结果";

/// Retry the same frozen view. Refresh is a separate, explicit action.
pub(super) fn retry_search(ui: &mut Ui<'_>, s: &mut State, ime: bool) {
    let Some(attempt) = s.failed_search else {
        return;
    };
    // A queued click must never reach the next empty state's Clear button.
    if ui.key(("retry-search", s.scope, attempt), |ui| {
        ui.button("重试搜索")
            .small()
            .primary()
            .icon(I::Refresh)
            .disabled(ime || s.busy() || s.library_blocked())
            .clicked()
    }) {
        s.apply_filter();
        ui.request_repaint();
    }
}

/// U01 scrolls in complete card positions, keeping digit labels attached to
/// visible records. Accumulate precise trackpad motion only within a gesture.
#[derive(Default)]
pub(super) struct DeckScroll {
    delta: f32,
    last: Option<std::time::Instant>,
}

impl DeckScroll {
    fn steps(&mut self, ui: &Ui<'_>, over_cards: bool) -> isize {
        let input = ui.input();
        if !over_cards
            || input.down
            || input.released
            || input.command
            || input.cancel
            || input.pinch.is_some()
            || !input.keys.is_empty()
            || !input.shortcuts.is_empty()
            || !input.text.is_empty()
        {
            *self = Self::default();
            return 0;
        }
        let distance = if input.scroll_x.abs() >= input.scroll.abs() {
            input.scroll_x
        } else {
            input.scroll
        };
        if distance == 0. || !distance.is_finite() {
            return 0;
        }
        if input.scroll_notches {
            *self = Self::default();
            return distance.signum() as isize;
        }
        if input.scroll_began
            || self
                .last
                .is_none_or(|v| v.elapsed() > Duration::from_millis(250))
            || distance.signum() != self.delta.signum()
        {
            self.delta = 0.;
        }
        self.last = Some(std::time::Instant::now());
        self.delta += distance;
        const STEP: f32 = 84.;
        let steps = (self.delta / STEP).trunc() as isize;
        self.delta %= STEP;
        steps.clamp(-4, 4)
    }
}

impl Panel {
    // The full payload was not visible when this frame's keys were queued.
    // Include every CPUI layout pass, just like the Enter/Space guard.
    fn card_actions_shortcut(&self, ui: &Ui<'_>, s: &State) -> bool {
        self.detail_ready_frame != Some((s.scope, ui.elapsed())) && Self::actions_shortcut(ui)
    }

    pub(super) fn deck(&mut self, ui: &mut Ui<'_>, s: &mut State, w: f32, ime: bool) {
        let compact = w < 850.;
        let desktop = w >= 1000.;
        let search_w = if desktop {
            (w * 0.2265).round().min(360.)
        } else if w < 410. {
            116.
        } else {
            (w * 0.22).clamp(135., 260.)
        };
        let n = s.new_items();
        let mut in_search = self.editing || ime;
        let mut enter_results = false;
        let mut filtered = false;
        let original = s.screen;
        let reviewing = original == Screen::Preview;
        ui.row()
            .w_fill()
            .h(if desktop { 38 } else { 40 })
            .gap(if desktop {
                8
            } else if w < 410. {
                3
            } else if compact {
                6
            } else {
                10
            })
            .items_center()
            .children(|ui| {
                if !desktop && s.demo && w > 680. {
                    ui.image(logo()).size(34, 34);
                }
                let busy = s.busy();
                // AppKit can finish a preedit and report Escape together.
                // Only the candidate was cancelled. Keep search focused.
                if cfg!(target_os = "macos") && self.editing && ime {
                    ui.take_key(Key::Escape);
                }
                let search_label = if search_w < 154. {
                    "搜索"
                } else if s.demo {
                    "搜索示例"
                } else if compact {
                    "搜索历史"
                } else {
                    "搜索剪贴历史"
                };
                let query = ui
                    .text_input(&mut s.query)
                    .type_to_search_ime()
                    .placeholder(format_args!("{search_label} {}", Shortcut::command('f')))
                    .icon(I::Search)
                    .clearable()
                    .w(search_w)
                    .max_length(256)
                    .aria_label("搜索文字或来源")
                    .disabled(busy)
                    .response();
                self.editing = query.focused();
                if let Some((scope, start, end)) = self.resume_search.take()
                    && scope == s.scope
                    && s.screen == Screen::Cards
                    && !busy
                    && ui.window_focused()
                {
                    let range = if s.query.is_char_boundary(start) && s.query.is_char_boundary(end)
                    {
                        start..end
                    } else {
                        s.query.len()..s.query.len()
                    };
                    ui.focus(&query);
                    ui.select_text(&query, range);
                    self.editing = true;
                }
                in_search |= self.editing;
                if query.changed() {
                    self.first = 0;
                    s.apply_filter()
                }
                let find = ui.shortcut_pressed(Shortcut::command('f'));
                // Move to the ordinary search context before the next text
                // command. Let the input method finish a live composition.
                if reviewing
                    && !busy
                    && (query.changed() || !ime && (find || query.focused() && !ui.input().down))
                {
                    let range = ui
                        .text_selection(&query)
                        .map(|selection| selection.range())
                        .unwrap_or_else(|| s.query.len()..s.query.len());
                    self.resume_search = Some((s.scope, range.start, range.end));
                    s.cards();
                    ui.request_repaint();
                    return;
                }
                if !s.demo {
                    self.field_intent(ui, s, &query, ime)
                }
                if !s.busy() {
                    if find {
                        ui.focus(&query);
                        in_search = true;
                    } else if query.submitted() && !ime {
                        if s.failed_search.is_some() {
                            s.apply_filter();
                            ui.focus(&query);
                        } else if !s.searching() && !s.matching().is_empty() {
                            ui.clear_focus();
                            s.move_selection(0);
                            self.editing = false;
                        } else {
                            ui.focus(&query)
                        }
                        in_search = true;
                    } else if !in_search
                        && !ui.input().command
                        && !ui.input().text.trim().is_empty()
                    {
                        // Already committed characters only. In-progress composition
                        // is owned by the native editor, never interpreted as a command.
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
                        self.first = 0;
                        if reviewing {
                            self.resume_search = Some((s.scope, end, end));
                            s.cards();
                            ui.request_repaint();
                            return;
                        }
                        ui.focus(&query);
                        in_search = true;
                    }
                }
                // A focused filter menu also suppresses digits, but only the
                // actual search field can accept Enter to move into results.
                enter_results = query.focused()
                    && !query.submitted()
                    && !ime
                    && !busy
                    && !s.query.is_empty()
                    && s.results_ready()
                    && !s.matching().is_empty()
                    && s.selected.entry().is_none();
                if desktop {
                    let (changed, focused) = self.desktop_tabs(ui, s, w);
                    filtered = changed;
                    in_search |= focused;
                    self.editing |= focused;
                    return;
                }
                if s.demo {
                    if w > 715. {
                        chip(ui, "示例", TEAL, PALE)
                    }
                    if ui
                        .button(if s.recording == Recording::Off || s.library_blocked() {
                            "返回首页"
                        } else {
                            "返回历史"
                        })
                        .ghost()
                        .small()
                        .icon(I::ArrowLeft)
                        .clicked()
                    {
                        s.open(Invocation::default())
                    }
                } else {
                    if s.is_saved() && !s.library_blocked() {
                        if w > 745. {
                            filtered = library::history_tabs(ui, s);
                            let (changed, focused) = library::filter(ui, s, w, false);
                            filtered |= changed;
                            in_search |= focused;
                            self.editing |= focused;
                            if w >= 1100. && s.results_ready() {
                                let n = s.matching().len();
                                hint(
                                    ui,
                                    if s.query.is_empty() {
                                        format!("{n} 条")
                                    } else {
                                        format!("匹配 {n} 条")
                                    },
                                );
                            }
                        } else {
                            let (label, icon) = if s.current_group().is_some() {
                                ("分组", I::Folder)
                            } else if s.favorites_only() {
                                ("收藏", I::Star)
                            } else {
                                ("历史", I::Filter)
                            };
                            let switch = ui
                                .button(label)
                                .icon(icon)
                                .small()
                                .aria_label("历史、收藏与分组")
                                .tooltip("历史、收藏与分组")
                                .disabled(busy);
                            if (if w < 500. { switch.icon_only() } else { switch }).clicked() {
                                self.open_library(ui, s, Page::Filters);
                            }
                        }
                    } else if s.library_available() && !s.library_blocked() {
                        let button = ui
                            .button(if w > 745. {
                                "在本机保留历史"
                            } else {
                                "仅本次"
                            })
                            .icon(I::Database)
                            .small()
                            .outline()
                            .aria_label("在本机保留历史")
                            .tooltip("当前仅本次记录 · 改为在本机保留历史")
                            .disabled(busy || s.is_saving() || s.mask_reset_required());
                        if (if w < 500. { button.icon_only() } else { button }).clicked() {
                            self.open_library(ui, s, Page::Enable);
                        }
                    }
                    if n > 0 {
                        let full = format!("{n} 条新记录");
                        let text = if w < 500. {
                            if n > 99 {
                                "99+".into()
                            } else {
                                format!("+{n}")
                            }
                        } else if w < 850. {
                            format!("新增 {n}")
                        } else {
                            full.clone()
                        };
                        let refresh = ui
                            .button(text)
                            .aria_label(&full)
                            .tooltip(full)
                            .small()
                            .outline()
                            .disabled(s.busy() || s.library_blocked());
                        if (if w < 500. {
                            refresh.w(42)
                        } else {
                            refresh.icon(I::Refresh)
                        })
                        .clicked()
                        {
                            s.refresh();
                            self.first = 0;
                        }
                    } else if icon_btn(ui, I::Refresh, "刷新并重新选择") {
                        s.refresh();
                        self.first = 0
                    }
                }
                if !s.demo && !s.library_blocked() && w >= 520. {
                    self.archive_button(ui, s, w);
                    if s.in_archive() {
                        return;
                    }
                }
                if w >= 900. {
                    self.new_note(ui, s, w);
                }
                ui.row().w_fill().h(32).drag_window();
                if !s.demo {
                    if s.library_blocked() {
                        if ui
                            .button("重试")
                            .aria_label("重试本机历史")
                            .small()
                            .outline()
                            .disabled(s.is_saving() || busy)
                            .clicked()
                        {
                            s.retry_library();
                        }
                    } else {
                        if w >= 1200. && !s.target_available() {
                            chip(ui, "仅复制", TEAL, PALE);
                        }
                        let paused = s.recording == Recording::Paused;
                        let (label, icon) = if paused && s.is_saving() {
                            ("正在暂停", I::Hourglass)
                        } else if paused {
                            ("继续记录", I::Play)
                        } else if !s.primed() {
                            ("准备中", I::Hourglass)
                        } else {
                            ("正在记录", I::Pause)
                        };
                        let action = if paused {
                            "从下一次复制继续记录"
                        } else {
                            "暂停记录"
                        };
                        let pause = ui
                            .button(label)
                            .ghost()
                            .small()
                            .icon(icon)
                            .disabled(paused && s.is_saving())
                            .aria_label(action)
                            .tooltip(action);
                        if (if w > 745. { pause } else { pause.icon_only() }).clicked() {
                            s.toggle_pause()
                        }
                    }
                }
                self.top_buttons(ui, s);
            });
        if filtered {
            self.first = 0;
            self.editing = false;
            self.field = None;
            s.cancel_field_paste();
            ui.clear_focus();
            ui.request_repaint();
        }
        if original != s.screen
            || !s.visible
            || self.library.is_some()
            || s.editing_copy()
            || s.in_archive()
        {
            return;
        }
        if desktop {
            ui.row().h(16);
        }
        let margin = if desktop {
            42.
        } else if ui.window_size().1 < 352. {
            22.
        } else if compact {
            26.
        } else {
            38.
        };
        let usable = w - margin;
        let columns = ((usable + 12.) / 246.)
            .round()
            .max(1.)
            .min(((usable + 12.) / 196.).floor().max(1.)) as usize;
        let cw = (usable + 12.) / columns as f32 - 12.;
        let count = s.matching().len();
        let mut status = s
            .selected
            .entry()
            .and_then(|active| s.matching().iter().position(|id| *id == active));
        if let Some(i) = status {
            if i < self.first {
                self.first = i
            }
            if i >= self.first + columns {
                self.first = i + 1 - columns
            }
        }
        self.first = self.first.min(count.saturating_sub(columns));
        if let Some((id, instant)) = self.digits.resolve(
            ui,
            s,
            self.first,
            columns,
            !in_search && !filtered && ui.window_focused(),
        ) {
            if let Some(choice) = instant {
                ui.clear_focus();
                self.editing = false;
                if let Err(error) = s.paste_card(choice) {
                    s.message = Some(error.message())
                }
                ui.request_repaint();
                return;
            }
            if s.selected.entry() != Some(id) {
                s.select(id);
                status = s.matching().iter().position(|event| *event == id);
            }
            ui.clear_focus();
            self.editing = false;
        }
        // With a destination both footer rows carry actions. Reserve an
        // independent line so even a named paste cannot hide the reason.
        let note = recovery::active(s);
        let separate = note.filter(|_| s.target_name().is_some() && s.send_enabled);
        // Small panels reserve a second footer row for navigation.
        let stacked = count > 0
            && (w <= 745.
                || !desktop && separate.is_some()
                || w < 950. && s.recording == Recording::Paused && s.target_name().is_some());
        // Keep whole lines between the title and the result metadata. The
        // second navigation row costs two lines of a compact result card.
        let note_lines = match (s.query.is_empty(), stacked, ui.window_size().1 < 324.) {
            (true, _, _) => 5,
            (_, true, true) => 0,
            (_, true, false) => 1,
            (_, false, true) => 2,
            _ => 3,
        };
        let mut over_cards = false;
        if count == 0 {
            self.empty(ui, s, n, ime)
        } else {
            let mut picked = None;
            let mut starred = None;
            let star = (!s.demo && s.is_saved() && !s.library_blocked())
                .then_some(!s.busy() && !s.is_saving());
            let ((), strip) = ui.row().fill().gap(12).children_with_response(|ui| {
                for i in self.first..count.min(self.first + columns) {
                    let id = s.matching()[i];
                    if let Some(row) = s.row(id).cloned() {
                        let on = s.selected.entry() == Some(id);
                        let repeat = if s.demo { 1 } else { s.repeat_count(id) };
                        let bitmap = row
                            .picture_meta()
                            .and_then(|_| self.pictures.bitmap(s, id, false));
                        let result = ui.key(id, |ui| {
                            card(
                                ui,
                                &row,
                                cw,
                                on,
                                i + 1,
                                if on && reviewing && cw >= 210. && repeat == 1 {
                                    s.preview()
                                        .filter(|p| p.ready())
                                        .and_then(|p| review::badge(s, p))
                                } else {
                                    None
                                },
                                CardInfo {
                                    tight: separate.is_some()
                                        && !desktop
                                        && ui.window_size().1 < 325.,
                                    slot: i - self.first,
                                    numbered: self.digits.numbered(i - self.first),
                                    match_hint: s.match_hint(id),
                                    note_lines: if row.text_bytes() > row.excerpt().len() {
                                        note_lines
                                    } else {
                                        5
                                    },
                                    direct: self
                                        .digits
                                        .choices
                                        .get(i - self.first)
                                        .is_some_and(Option::is_some),
                                    demo: s.demo,
                                    star,
                                    repeat,
                                    bitmap,
                                    application: self.app_icons.source(ui, &row.origin),
                                },
                            )
                        });
                        if !result.visible
                            && let Some(stamp) = self.digits.choices.get_mut(i - self.first)
                        {
                            *stamp = None;
                        }
                        if result.star {
                            starred = Some(id);
                        } else if result.hit {
                            picked = Some(id)
                        }
                    }
                }
            });
            over_cards = ui
                .pointer()
                .is_some_and(|(x, y)| strip.rect().contains(x, y));
            if let Some(id) = starred {
                if reviewing {
                    s.cards();
                }
                s.toggle_favorite(id);
                ui.clear_focus();
                ui.request_repaint();
                return;
            } else if let Some(id) = picked {
                ui.clear_focus();
                self.editing = false;
                s.select(id);
            }
        }
        if desktop {
            ui.row().h(11);
        }
        if let Some(note) = separate {
            ui.text(note)
                .w_fill()
                .line_height(if desktop { 24 } else { 18 })
                .text_color(WARN)
                .text_size(if desktop { 14 } else { 13 });
        }
        let mut keyboard = !in_search && !filtered && !s.busy() && ui.window_focused();
        let enter_results = enter_results
            && !filtered
            && !s.is_saving()
            && s.library_note().is_none()
            && s.message.is_none()
            && s.capture_notice().is_none()
            && note.is_none()
            && ui.window_focused();
        if stacked {
            ui.row()
                .w_fill()
                .h(32)
                .gap(6)
                .items_center()
                .children(|ui| {
                    self.navigation(ui, s, w, status, note.is_some() || enter_results, false);
                    self.entry_actions(ui, s, w);
                    if self.library.is_none() {
                        keyboard &= self.action_entry(ui, s, w);
                    }
                });
        }
        if self.library.is_some() || s.screen != original {
            return;
        }
        let enabled = s.selected.ready().is_some()
            && detail_ready(s)
            && !s.busy()
            && (!reviewing
                || s.preview()
                    .is_some_and(|p| p.ready() && Some(p.view) == s.selected.ready()));
        ui.row()
            .w_fill()
            .h(if desktop { 37 } else { 40 })
            .gap(if desktop && w >= 1160. {
                16
            } else if compact {
                6
            } else {
                10
            })
            .items_center()
            .children(|ui| {
                if stacked {
                    if let Some(note) = note.filter(|_| separate.is_none()) {
                        recovery::show(ui, note, 13, WARN);
                    } else if enter_results {
                        ui.text(ENTER_RESULTS)
                            .w_fill()
                            .truncate()
                            .text_size(13)
                            .text_color(TEAL);
                    } else {
                        ui.spacer();
                    }
                } else {
                    self.navigation(ui, s, w, status, separate.is_some(), enter_results);
                    if s.screen != original {
                        return;
                    }
                    if desktop && count > 0 {
                        keyboard &= !self.shelf_menu(ui, s);
                        if s.editing_copy() || !s.visible || self.library.is_some() || s.busy() {
                            return;
                        }
                    } else if count > 0 {
                        self.entry_actions(ui, s, w);
                    }
                }
                if count > 0 && self.library.is_none() {
                    if awaiting_detail(s) {
                        detail_status(ui, s, ime, false);
                        return;
                    }
                    if !stacked {
                        if !desktop {
                            keyboard &= self.action_entry(ui, s, w);
                        }
                        if s.screen != original {
                            return;
                        }
                    }
                    let preview = ui
                        .button(if w >= 900. { "预览  Space" } else { "预览" })
                        .outline()
                        .disabled(!enabled);
                    let preview = if desktop {
                        preview.w(117)
                    } else {
                        preview.icon(I::Eye)
                    }
                    .response();
                    keyboard &= !preview.focused();
                    if preview.clicked() {
                        if reviewing {
                            s.cards();
                        }
                        s.open_preview();
                        return;
                    }
                    if desktop {
                        keyboard &= self.action_entry(ui, s, w);
                        if s.screen != original {
                            return;
                        }
                    }
                    self.actions(ui, s, enabled, w)
                }
            });
        if original != s.screen
            || !s.visible
            || self.library.is_some()
            || s.editing_copy()
            || s.in_archive()
        {
            return;
        }
        let by = self.scroll.steps(
            ui,
            over_cards && keyboard && !s.searching() && count > columns,
        );
        if by != 0 {
            let first = self.first.saturating_add_signed(by).min(count - columns);
            if first != self.first {
                self.first = first;
                // Preserve the selection while visible. A refresh deliberately
                // leaves no selection; scrolling cannot re-arm that result.
                if let Some(old) = status {
                    let keep = old.clamp(first, first + columns - 1);
                    if keep != old {
                        s.select(s.matching()[keep]);
                    }
                }
                self.digits.shown = None;
                ui.request_repaint();
            }
        } else if keyboard {
            if ui.key_pressed(Key::Left) {
                s.move_selection(-1)
            } else if ui.key_pressed(Key::Right) {
                s.move_selection(1)
            } else if ui.key_pressed(Key::Space) && enabled {
                if reviewing {
                    s.cards();
                }
                s.open_preview()
            } else if enabled && !s.picture_selected() && self.card_actions_shortcut(ui, s) {
                self.open_actions(ui, s, None);
            } else if ui.key_pressed(Key::Enter)
                && enabled
                && (!reviewing || self.presented_action == s.selected.ready())
                && !s.picture_selected()
                && s.target_available()
                && s.anchor_ready()
            {
                Self::submit(s, Intent::Paste)
            }
        }
    }

    fn navigation(
        &mut self,
        ui: &mut Ui<'_>,
        s: &mut State,
        w: f32,
        status: Option<usize>,
        note_elsewhere: bool,
        enter_results: bool,
    ) {
        let desktop = w >= 1000.;
        let count = s.matching().len();
        let many = count > ((w - 30.) / 246.).round() as usize;
        if (!desktop && (count > 1 || count == 1 && w > 745.))
            || desktop && (many || count > 0 && status.is_none())
        {
            if ui
                .button("上一条")
                .aria_label("上一条")
                .tooltip("上一条")
                .icon(I::ChevronLeft)
                .icon_only()
                .small()
                .outline()
                .disabled(s.busy() || status == Some(0))
                .clicked()
            {
                s.move_selection(-1);
                ui.clear_focus()
            }
            match status {
                Some(i) if w < 520. && note_elsewhere && s.target_name().is_some() => {
                    ui.text(format!("{}/{count}", i + 1))
                        .text_size(12)
                        .line_height(15)
                        .text_color(MUTED);
                }
                Some(i) => hint(ui, format!("{} / {count}", i + 1)),
                None if s.current_group().is_some() => hint(ui, format!("共 {count} 张")),
                None => hint(ui, format!("共 {count} 条")),
            }
            if ui
                .button("下一条")
                .aria_label("下一条")
                .tooltip("下一条")
                .icon(I::ChevronRight)
                .icon_only()
                .small()
                .outline()
                .disabled(s.busy() || status == Some(count - 1))
                .clicked()
            {
                s.move_selection(1);
                ui.clear_focus()
            }
            if w > 800. {
                ui.vertical_separator()
            }
        }
        let (msg, color) = if !s.demo
            && let Some(note) = s.library_note()
        {
            (
                note.to_owned(),
                if s.library_blocked() { WARN } else { MUTED },
            )
        } else if !s.demo && s.is_saving() {
            (
                if s.recording == Recording::Paused {
                    "正在暂停…"
                } else {
                    "正在保存到本机…"
                }
                .into(),
                MUTED,
            )
        } else if let Some(m) = s.message {
            (m.to_string(), TEAL)
        } else if s.demo {
            ("示例操作不会读写系统剪贴板".into(), MUTED)
        } else if let Some((note, warning)) = s.capture_notice() {
            (note.into(), if warning { WARN } else { MUTED })
        } else if w <= 745.
            && s.results_ready()
            && let Some(group) = s.current_group()
        {
            (
                format!("分组 · {} · {count} 张", display_name(group, 9)),
                TEAL,
            )
        } else if enter_results {
            (ENTER_RESULTS.into(), TEAL)
        } else if count > 0 && s.selected.entry().is_none() && !s.searching() {
            ("请重新选择要使用的记录".into(), MUTED)
        } else if awaiting_detail(s) {
            (selected_size(s), MUTED)
        } else if s.picture_selected() && s.may_fill_empty() {
            (pictures::copy_note(s).into(), MUTED)
        } else if s.recording == Recording::Paused {
            ("记录已暂停".into(), WARN)
        } else if w <= 745. && s.results_ready() && s.favorites_only() {
            (format!("收藏 · {count} 条"), TEAL)
        } else if count == 0 && !s.query.is_empty() {
            ("可按文字或来源搜索".into(), MUTED)
        } else if count == 0 && s.primed() && s.query.is_empty() && !s.anchor_ready() {
            ("正在记录 · 等待新复制".into(), MUTED)
        } else if count == 0 && s.primed() && s.query.is_empty() {
            (
                if s.is_saved() {
                    "新复制的内容会保存在本机"
                } else {
                    "新复制的内容会保留在本次记录中"
                }
                .into(),
                MUTED,
            )
        } else if s.picture_selected() {
            (pictures::copy_note(s).into(), MUTED)
        } else if s.target_available() && (746.0..1100.0).contains(&w) {
            ("纯文本".into(), INK)
        } else if s.target_available() {
            ("纯文本 · 确认后返回原窗口".into(), INK)
        } else if s.may_fill_empty() {
            ("仅在剪贴板仍为空时复制".into(), MUTED)
        } else if s.destination_pending() {
            ("请重新确认要复制的内容".into(), MUTED)
        } else if !s.anchor_ready() {
            ("等待系统校验 · 可刷新重试".into(), WARN)
        } else {
            let key = if cfg!(target_os = "macos") {
                "⌘V"
            } else {
                "Ctrl+V"
            };
            if !s.can_hide() {
                ("仅复制纯文本，不发送按键".into(), MUTED)
            } else if w < 640. {
                (format!("复制后按 {key} 粘贴"), MUTED)
            } else {
                (format!("复制后面板收起，按 {key} 粘贴"), MUTED)
            }
        };
        if !s.demo && s.recording == Recording::Paused && !s.library_blocked() {
            if s.target_name().is_some() && s.send_enabled {
                let direct = ui
                    .button("增强一次…")
                    .small()
                    .outline()
                    .icon(I::Zap)
                    .tooltip("仅这一次，确认后读取当前文字并粘贴到原窗口")
                    .aria_label("直接增强一次")
                    .disabled(!s.can_ask_direct_once());
                if (if w < 1070. {
                    direct.icon_only()
                } else {
                    direct
                })
                .clicked()
                {
                    ui.clear_focus();
                    self.editing = false;
                    if let Err(e) = s.ask_direct_once() {
                        s.message = Some(e.message());
                    }
                    ui.request_repaint();
                    return;
                }
            }
            let once = ui
                .button(if w >= 900. {
                    "仅用一次剪贴板文字"
                } else {
                    "仅用一次"
                })
                .aria_label("仅用一次剪贴板文字")
                .icon(I::Clipboard)
                .small()
                .outline()
                .tooltip("只读取当前文字，预览后可手动复制。保持暂停，不加入历史")
                .disabled(!s.can_use_once());
            if (if count > 0
                && (w < 500. || s.target_name().is_some() && (746.0..1070.).contains(&w))
            {
                once.icon_only()
            } else {
                once
            })
            .clicked()
            {
                ui.clear_focus();
                self.editing = false;
                if let Err(e) = s.request_once() {
                    s.message = Some(e.message());
                }
                ui.request_repaint();
            }
        }
        let normal = s.message.is_none()
            && s.rule_note().is_none()
            && s.library_note().is_none()
            && s.capture_issue.is_none()
            && !s.demo
            && s.recording == Recording::On
            && s.selected.ready().is_some()
            && detail_ready(s)
            && s.anchor_ready();
        if desktop
            && normal
            && s.target_available()
            && let Some(app) = s.target_name()
        {
            ui.row().gap(9).w_fill().items_center().children(|ui| {
                ui.text("粘贴到").text_size(14).text_color(MUTED);
                let name = target_caption(app, if w < 1200. { 8 } else { 18 });
                let artwork = self.app_icons.target(ui, app);
                let background = artwork
                    .as_ref()
                    .map_or(WHITE, |a| blend(WHITE, a.accent, 0.14));
                ui.row()
                    .gap(6)
                    .h(32)
                    .px(7)
                    .rounded(9)
                    .items_center()
                    .bg(background)
                    .children(|ui| {
                        if let Some(art) = &artwork {
                            ui.image(&art.bitmap).size(26, 26);
                        } else {
                            ui.row()
                                .size(26, 26)
                                .center()
                                .children(|ui| glyph(ui, I::Monitor, 18., MUTED));
                        }
                        ui.text(name)
                            .truncate()
                            .font_bold()
                            .text_size(16)
                            .tooltip(app_caption(app, 80));
                    });
                if w >= 1210. {
                    ui.row().w(12);
                    if let Some(p) = s.preview().filter(|p| p.automatic) {
                        chip(ui, &review::effect(s, p), TEAL, PALE);
                    } else {
                        ui.text("纯文本").text_size(14).text_color(MUTED);
                    }
                }
            });
        } else if note_elsewhere {
            ui.spacer();
        } else if let Some(note) = recovery::active(s) {
            recovery::show(ui, note, if desktop { 14 } else { 13 }, WARN);
        } else {
            ui.text(msg)
                .w_fill()
                .truncate()
                .text_size(if desktop { 14 } else { 13 })
                .text_color(color);
        }
        if desktop && count == 0 && !s.demo && !s.library_blocked() {
            ui.row().gap(2).items_center().children(|ui| {
                if !s.is_saved()
                    && s.library_available()
                    && ui
                        .button("在本机保留历史")
                        .small()
                        .ghost()
                        .icon(I::Database)
                        .icon_only()
                        .aria_label("在本机保留历史")
                        .tooltip("在本机保留历史")
                        .disabled(s.busy() || s.is_saving() || s.mask_reset_required())
                        .clicked()
                {
                    self.open_library(ui, s, Page::Enable);
                }
                if s.new_items() == 0
                    && (!s.anchor_ready() || count == 0 || s.capture_issue.is_some())
                    && icon_btn(ui, I::Refresh, "刷新并重新选择")
                {
                    s.refresh();
                    self.first = 0;
                }
                self.new_note(ui, s, 950.);
            });
        }
        if w < 520. && !s.demo && !s.library_blocked() {
            self.archive_button(ui, s, w);
            if s.in_archive() {
                return;
            }
        }
        if w < 900. {
            self.new_note(ui, s, w);
        }
    }

    fn archive_button(&mut self, ui: &mut Ui<'_>, s: &mut State, w: f32) {
        let button = ui
            .button("资料库")
            .aria_label("资料库")
            .small()
            .icon(I::Folders)
            .outline()
            .tooltip("浏览和整理记录，复制后保持打开")
            .disabled(s.busy() || s.editing_copy());
        if (if w >= 1000. {
            button
        } else {
            button.icon_only()
        })
        .clicked()
        {
            ui.clear_focus();
            self.editing = false;
            s.open_archive();
            ui.request_repaint();
        }
    }
    fn new_note(&mut self, ui: &mut Ui<'_>, s: &mut State, w: f32) {
        if s.demo || s.library_blocked() || s.recording == Recording::Off {
            return;
        }
        let input = ui
            .button("手动录入")
            .aria_label("手动录入")
            .small()
            .ghost()
            .icon(I::FilePlus)
            .tooltip(if s.mask_reset_required() {
                "请先重新设置遮盖词"
            } else {
                "手动录入一段文字"
            })
            .disabled(s.busy() || s.searching() || s.mask_reset_required());
        if (if w >= 1100. || s.matching().is_empty() {
            input
        } else {
            input.icon_only()
        })
        .clicked()
        {
            self.begin_compose(ui, s, false)
        }
    }

    pub(super) fn compose_tools(&mut self, ui: &mut Ui<'_>, s: &mut State) {
        let Some(p) = s.preview() else { return };
        let enabled = p.ready()
            && !s.busy()
            && Some(p.view) == s.selected.ready()
            && !s.mask_reset_required();
        let missing = p.missing.is_some();
        let frozen = p.frozen;
        let long = p
            .result
            .as_ref()
            .is_some_and(|v| v.text.len() > cliploom::session::EDIT_LIMIT);
        let save = s.is_saved()
            && !s.transient_output()
            && (s.is_draft() || !p.steps.is_empty() && !p.bypass);
        let bypass = p.bypass;
        let reusable = !frozen && !p.steps.is_empty() && !p.bypass;
        let key = p.view;
        let stamp = (key.session, key.revision, p.request);
        let narrow = ui.window_size().0 < 680.;
        ui.key(("draft-tools", stamp), |ui| {
            if reusable {
                let b = ui
                    .button("存为规则")
                    .aria_label("存为规则")
                    .tooltip("将手动步骤存为草稿，不带入样本和填写值")
                    .icon(I::ListTree)
                    .small()
                    .outline()
                    .disabled(!enabled);
                if (if narrow { b.icon_only() } else { b }).clicked() {
                    match s.manual_rule() {
                        Ok(spec) => {
                            s.show_settings();
                            self.open_rules(ui, s, Some(spec));
                        }
                        Err(e) => s.message = Some(e),
                    }
                    return;
                }
            }
            let template_label = if missing {
                "填写必填项"
            } else {
                "套用模板"
            };
            let template = ui
                .button(template_label)
                .aria_label(template_label)
                .icon(I::FileText)
                .small()
                .outline()
                .tooltip(if bypass {
                    "恢复处理后可套用模板"
                } else {
                    template_label
                })
                .disabled(
                    frozen
                        || (!enabled && !missing)
                        || s.busy()
                        || bypass
                        || s.updating_templates(),
                );
            if (if narrow {
                template.icon_only()
            } else {
                template
            })
            .clicked()
            {
                self.open_fill(ui, s);
                return;
            }
            let reason = if frozen {
                "目标已释放，仅可复制"
            } else if bypass {
                "恢复处理后可编辑副本"
            } else if long {
                "超过 64 KiB，暂不支持编辑副本"
            } else {
                "编辑一份临时副本"
            };
            let b = ui
                .button("编辑副本")
                .aria_label("编辑副本")
                .aria_description(reason)
                .icon(I::Edit)
                .small()
                .outline()
                .tooltip(reason)
                .disabled(!enabled || long || bypass || frozen);
            if (if narrow { b.icon_only() } else { b }).clicked() {
                self.begin_compose(ui, s, true);
                return;
            }
            if save {
                let b = ui
                    .button("另存到历史")
                    .aria_label("另存到历史")
                    .icon(I::Save)
                    .small()
                    .outline()
                    .tooltip(if s.recording == Recording::Paused {
                        "记录已暂停"
                    } else {
                        "新增一条手动记录，不改剪贴板"
                    })
                    .disabled(!s.can_save_copy());
                if (if narrow { b.icon_only() } else { b }).clicked() {
                    let _ = s.save_copy(key);
                }
            }
        });
    }

    fn field_intent(&mut self, ui: &mut Ui<'_>, s: &mut State, input: &cpui::Response, ime: bool) {
        let Some(selection) = ui.text_selection(input).filter(|_| {
            input.focused()
                && ui.window_focused()
                && !ime
                && !input.submitted()
                && !input.changed()
                && s.screen == Screen::Cards
        }) else {
            s.cancel_field_paste();
            self.field = None;
            return;
        };
        let (anchor, caret) = (selection.anchor, selection.caret);
        if ui.take_isolated_paste() {
            self.field = None;
            match s.request_field_paste() {
                Ok(token) => {
                    self.field = Some((token, anchor, caret));
                    ui.request_repaint_after(cliploom::model::IO_LIMIT);
                }
                Err(_) => s.message = Some("只可粘贴当前已记录的纯文本"),
            }
        }
        if let Some((token, a, c)) = self.field {
            if (anchor, caret) != (a, c) || ui.input().pressed {
                s.cancel_field_paste();
                self.field = None
            } else if let Some(text) = s.take_field_paste(token) {
                let range = selection.range();
                let remaining = 256usize.saturating_sub(
                    s.query
                        .chars()
                        .count()
                        .saturating_sub(s.query[range.clone()].chars().count()),
                );
                let value: String = text.chars().take(remaining).collect();
                if !value.is_empty() {
                    ui.replace_text(input, range, &value)
                }
                self.field = None
            } else if !s.field_pending(token) {
                self.field = None
            }
        }
    }

    fn empty(&mut self, ui: &mut Ui<'_>, s: &mut State, n: usize, ime: bool) {
        let filtered = !s.demo && (s.current_group().is_some() || s.favorites_only());
        let (icon, title, caption) = if !s.demo && s.library_blocked() {
            (
                I::Database,
                "本机历史暂不可用",
                s.library_note().unwrap_or("请检查后重试。"),
            )
        } else if s.searching() {
            (I::Search, "正在搜索", "")
        } else if s.failed_search.is_some() {
            (
                I::FileSearch,
                "搜索未完成",
                "关键词已保留，可以重试或修改。",
            )
        } else if n > 0 && s.query.is_empty() {
            (
                I::Inbox,
                "有新的剪贴记录",
                "刷新后选择一条记录，当前剪贴板不会改变。",
            )
        } else if !s.query.is_empty() {
            (I::Search, "没有匹配的记录", "换个关键词，或清除搜索条件。")
        } else if s.current_group().is_some() {
            (I::Folder, "这个分组没有记录", "可返回历史或查看其他分组。")
        } else if filtered {
            (I::Star, "还没有收藏", "在历史或分组里点星标收藏。")
        } else if s.mask_reset_required() {
            (
                I::ShieldCheck,
                "需重新设置遮盖词",
                "点击继续，重新设置或明确停用遮盖。",
            )
        } else if s.recording == Recording::Paused {
            (I::Pause, "记录已暂停", "继续后，只记录新复制的文字。")
        } else if !s.primed() {
            (I::Hourglass, "正在准备剪贴板", "不会读取开启记录前的内容。")
        } else {
            (
                I::Clipboard,
                "下一次复制的文字会出现在这里",
                if s.can_hide() {
                    "可先收起面板，在其他应用中复制文字后再呼出。"
                } else {
                    "请先在偏好设置中绑定面板快捷键。"
                },
            )
        };
        ui.column()
            .fill()
            .center()
            .gap(10)
            .bg(WHITE)
            .border(1, STROKE)
            .rounded(13)
            .children(|ui| {
                glyph(ui, icon, 27., TEAL);
                ui.text(title).text_size(18).font_semibold();
                hint(ui, caption);
                if s.library_blocked() && !s.demo {
                    if ui.button("试用示例").outline().small().clicked() {
                        s.show_demo()
                    }
                } else if s.failed_search.is_some() {
                    retry_search(ui, s, ime);
                } else if n > 0 && s.query.is_empty() {
                    if ui
                        .button(format!("显示 {n} 条新记录"))
                        .primary()
                        .small()
                        .icon(I::Refresh)
                        .clicked()
                    {
                        s.refresh()
                    }
                } else if !s.query.is_empty() {
                    if ui.button("清除搜索").small().outline().clicked() {
                        s.query.clear();
                        s.apply_filter();
                        ui.clear_focus()
                    }
                } else if filtered {
                    if ui.button("查看全部历史").small().outline().clicked() {
                        s.set_favorites_only(false);
                        self.first = 0;
                    }
                } else if !s.demo
                    && ui
                        .button("试用示例")
                        .small()
                        .outline()
                        .icon(I::Layers)
                        .clicked()
                {
                    s.show_demo()
                }
            });
    }

    pub(super) fn actions(&mut self, ui: &mut Ui<'_>, s: &mut State, enabled: bool, w: f32) {
        let enabled = enabled && detail_ready(s);
        if s.picture_selected() || s.rich_output() {
            Self::copy_representation(ui, s, enabled);
            return;
        }
        if s.demo {
            if ui
                .button("模拟复制")
                .primary()
                .icon(I::Copy)
                .disabled(!enabled)
                .clicked()
            {
                s.message = Some("模拟完成 · 未改动系统剪贴板")
            }
        } else {
            // Never transfer a press, focus, or pending accessibility activation
            // to another selection or a newly available permission.
            let stamp = s.selected.ready().map(|k| (k.session, k.revision, k.entry));
            let paste = s.target_available();
            let processed = s.preview().is_some_and(|p| p.processed());
            let review = s.paste_review_required();
            let request = s.preview().map(|p| (p.request, p.ready()));
            let empty = s.may_fill_empty();
            let pending = s.destination_pending();
            ui.key((stamp, paste, request, empty, pending, review), |ui| {
                if pending {
                    if ui
                        .button("重新确认副本")
                        .outline()
                        .disabled(!enabled)
                        .clicked()
                        && let Some(view) = s.selected.ready()
                    {
                        s.review_destination(view);
                    }
                    return;
                }
                if empty {
                    if ui
                        .button("替换剪贴板并复制")
                        .primary()
                        .aria_label("替换剪贴板并复制")
                        .tooltip("仅在剪贴板仍为空时复制，不发送粘贴按键")
                        .disabled(!enabled)
                        .clicked()
                        && let Some(view) = s.selected.ready()
                        && let Err(e) = s.copy_to_empty(view)
                    {
                        s.message = Some(e.message());
                    }
                    return;
                }
                let overlay = w >= 1000. && ui.window_size().1 >= 506. && self.wants_rule_shelf(s);
                let desktop = overlay || w >= 1000. && s.screen == Screen::Cards && !s.in_archive();
                let archive = s.in_archive() && s.screen == Screen::Cards && w >= 860.;
                let plain_only = s
                    .selected_row()
                    .is_some_and(|row| row.protected || row.has_html() || !row.applied.is_empty());
                let original = s.screen == Screen::Preview
                    && !self.in_actions(s)
                    && w >= 850.
                    && ui.window_size().1 >= 440.;
                let history_copy = original
                    && !processed
                    && s.selected_row()
                        .is_some_and(|row| !row.protected && !row.applied.is_empty());
                let document =
                    !overlay && self.in_actions(s) && w >= 880. && ui.window_size().1 >= 400.;
                // The HTML and image paths have separate explicit actions.
                // Use the same verb for the visible and spoken confirmation.
                let label = if history_copy {
                    "复制历史副本"
                } else if processed {
                    "复制结果"
                } else {
                    "复制纯文本"
                };
                let note = if s.in_archive() {
                    "只复制已选记录的纯文本，资料库保持打开"
                } else if s.can_hide() {
                    "复制当前结果的纯文本并收起面板，不发送粘贴按键"
                } else {
                    "只复制当前结果的纯文本，不发送粘贴按键"
                };
                let copy = ui
                    .button(label)
                    .aria_description(note)
                    .tooltip(note)
                    .disabled(!enabled || !s.anchor_ready());
                let copy = if original {
                    copy.w(if w >= 950. { 147 } else { 120 })
                } else if document {
                    copy.w(140)
                } else if desktop {
                    copy.w(if paste { 117 } else { 178 })
                } else if archive {
                    copy.w(123)
                } else if w < 630. || (paste && w < 850.) {
                    copy.small()
                } else {
                    copy.icon(I::Copy)
                };
                if (if paste || archive {
                    copy.outline()
                } else {
                    copy.primary()
                })
                .clicked()
                {
                    Self::submit(s, Intent::Copy);
                    return;
                }
                if document && self.action_template_button(ui, s, enabled) {
                    return;
                }
                if paste {
                    if review {
                        if ui
                            .button("预览粘贴规则")
                            .primary()
                            .aria_label("预览粘贴规则")
                            .tooltip("核对结果后再确认粘贴")
                            .disabled(!enabled || !s.anchor_ready() || s.updating_rules())
                            .clicked()
                        {
                            s.review_paste()
                        }
                        return;
                    }
                    let app = s.target_name().unwrap_or("原窗口");
                    let max = if w < 410. {
                        4
                    } else if w < 500. {
                        7
                    } else if w >= 1100. {
                        16
                    } else if w >= 900. {
                        10
                    } else {
                        7
                    };
                    let target = target_caption(app, max);
                    let verb = if processed && w >= 640. {
                        "粘贴结果到"
                    } else {
                        "粘贴到"
                    };
                    let label = if original {
                        format!(
                            "{} {}",
                            if history_copy {
                                "粘贴历史副本至"
                            } else if plain_only {
                                "粘贴文本至"
                            } else {
                                "粘贴原文至"
                            },
                            target_caption(app, if w >= 950. { 8 } else { 5 })
                        )
                    } else if document {
                        // The full destination is in the preview header and
                        // accessible label. Don't turn a partial name into
                        // an ambiguous destination on the button.
                        let destination = target_caption(app, 10);
                        if destination.ends_with('…') {
                            if processed {
                                "粘贴处理结果"
                            } else {
                                "粘贴到原窗口"
                            }
                            .into()
                        } else {
                            format!("粘贴至 {destination}")
                        }
                    } else if desktop {
                        if processed {
                            "粘贴处理结果   Enter".to_owned()
                        } else if plain_only {
                            "粘贴文本   Enter".to_owned()
                        } else {
                            "粘贴原文   Enter".to_owned()
                        }
                    } else if w >= 850. {
                        format!("{verb} {target}  Enter")
                    } else {
                        format!("{verb} {target}")
                    };
                    let action = if history_copy {
                        format!(
                            "粘贴历史副本至 {}",
                            display_name(&application_label(app), 80)
                        )
                    } else if processed {
                        format!("将处理结果粘贴到 {}", app_caption(app, 80))
                    } else {
                        format!("以纯文本粘贴到 {}", app_caption(app, 80))
                    };
                    let paste = ui
                        .button(label)
                        .primary()
                        .aria_label(&action)
                        .tooltip(action)
                        .disabled(!enabled || !s.anchor_ready());
                    if (if original {
                        paste.w(if history_copy {
                            if w >= 950. { 266 } else { 228 }
                        } else if w >= 950. {
                            244
                        } else {
                            184
                        })
                    } else if document {
                        paste.w(228)
                    } else if desktop {
                        paste.w(if w >= 1200. { 260 } else { 174 })
                    } else if w < 410. {
                        paste
                    } else {
                        paste.icon(I::Clipboard)
                    })
                    .clicked()
                    {
                        Self::submit(s, Intent::Paste)
                    }
                }
            });
        }
    }

    pub(super) fn preview(&mut self, ui: &mut Ui<'_>, s: &mut State, w: f32, ime: bool) {
        let Some(row) = s.selected_row().cloned() else {
            s.cards();
            return;
        };
        let Some(data) = row.inline() else {
            s.cards();
            return;
        };
        let plain = &data.text;
        let (kind, _, label, _) = classify(plain);
        let title = match (s.demo, kind) {
            _ if s.rich_output() => "富文本副本",
            _ if s.is_draft() => "临时副本",
            (true, _) => "示例预览",
            _ if !row.applied.is_empty() => "历史副本预览",
            (_, Kind::Link) => "链接预览",
            (_, Kind::Json | Kind::Command) => "代码预览",
            (_, Kind::Color(_)) => "颜色预览",
            _ => "纯文本预览",
        };
        self.title(ui, s, title);
        if s.screen != Screen::Preview || !s.visible || s.editing_copy() || self.fill.is_some() {
            return;
        }
        if row.has_html() && !s.demo && !s.is_draft() && !row.protected {
            if Self::format_switch(ui, s, &row, w, ime) {
                return;
            }
            if s.rich_output() {
                self.rich_preview(ui, s, w, ime, &row);
                return;
            }
        }
        let target = s.target_name().filter(|_| s.target_available());
        let mut enter_actions = !ime && !s.busy() && Self::actions_shortcut(ui);
        let mut quick = None;
        ui.row().w_fill().items_center().gap(10).children(|ui| {
            chip(ui, label, TEAL, PALE);
            let app = source(&row);
            let full = format!("{app}  ·  {}  ·  {} 字节", age(&row), plain.len());
            let short =
                (row.has_html() && w < 500.).then(|| format!("{app} · {} 字节", plain.len()));
            ui.text(short.as_deref().unwrap_or(&full))
                .text_size(13)
                .text_color(MUTED)
                .w_fill()
                .truncate()
                .tooltip(full);
            if let Some(name) = target.filter(|_| w >= 660.) {
                hint(ui, format!("目标  {}", app_caption(name, 22)));
            } else if w > 540. && !s.demo {
                hint(ui, "仅复制");
            }
            if let Some(step) = kind.suggestion()
                && ui
                    .button(step.title())
                    .small()
                    .outline()
                    .disabled(s.busy())
                    .clicked()
            {
                quick = Some(step);
                enter_actions = true;
            }
            if ui
                .button("动作")
                .small()
                .outline()
                .disabled(s.busy())
                .clicked()
            {
                enter_actions = true;
            }
        });
        if enter_actions {
            self.open_actions(ui, s, quick);
            return;
        }
        let end = plain.floor_char_boundary(16384.min(plain.len()));
        if end < plain.len() {
            ui.text(format!(
                "仅预览前 16 KiB · 操作使用全文（{} 字节）",
                plain.len()
            ))
            .w_fill()
            .text_size(13)
            .text_color(WARN);
        }
        let mut inspect = None;
        let history = !row.applied.is_empty();
        let compact = history && ui.window_size().1 < 380.;
        ui.scroll()
            .fill()
            .p(if compact { 6 } else { 17 })
            .gap(if compact {
                3
            } else if history {
                5
            } else {
                0
            })
            .border(1, STROKE)
            .rounded(12)
            .bg(WHITE)
            .children(|ui| {
                if history {
                    ui.text(match history_stage(s, &row) {
                        HistoryStage::Plain => "保存时已移除 HTML · 原格式无法恢复",
                        HistoryStage::Copy => "复制时已整理 · 仅保留历史副本，无法恢复处理前的内容",
                        HistoryStage::Missing => "历史副本 · 无法恢复处理前的内容",
                    })
                    .w_fill()
                    .font_medium()
                    .text_size(14);
                    for &pin in &row.applied {
                        let Some(spec) = s.rules().pinned(pin) else {
                            ui.text(deleted_rule(pin))
                                .w_fill()
                                .text_color(MUTED)
                                .text_size(13);
                            continue;
                        };
                        ui.row()
                            .w_fill()
                            .h(34)
                            .items_center()
                            .gap(6)
                            .children(|ui| {
                                let name = format!("{} v{}", spec.name, pin.revision);
                                ui.text(&name)
                                    .w_fill()
                                    .text_color(TEAL)
                                    .text_size(13)
                                    .truncate()
                                    .tooltip(name);
                                if read::history_button(ui, s, pin, ime, true) {
                                    inspect = Some(pin);
                                }
                            });
                    }
                    ui.text(read::history_effect(s, target.is_some(), w < 480.))
                        .w_fill()
                        .text_color(MUTED)
                        .text_size(13);
                    line(ui);
                }
                let text = ui
                    .text(&plain[..end])
                    .text_size(16)
                    .line_height(24)
                    .w_fill();
                if matches!(kind, Kind::Json | Kind::Command | Kind::Link) {
                    text.mono();
                }
            });
        if let Some(pin) = inspect {
            self.open_published_rule(ui, s, pin);
            return;
        }
        let msg = if let Some(m) = s.message {
            m
        } else if s.demo {
            "示例内容 · 不写入系统"
        } else if s.transient_output() {
            "仅本次使用 · 不会另存到历史"
        } else if s.is_draft() {
            "临时副本 · 返回时丢弃"
        } else if row.protected {
            "已应用保护 · 仅纯文本"
        } else if s.can_keep_format() {
            "当前选择纯文本"
        } else {
            "仅纯文本"
        };
        self.preview_footer(ui, s, w, ime, msg);
    }

    pub(super) fn preview_footer(
        &mut self,
        ui: &mut Ui<'_>,
        s: &mut State,
        w: f32,
        ime: bool,
        msg: &str,
    ) {
        let enabled = !s.busy()
            && detail_ready(s)
            && if s.picture_selected() {
                s.selected.ready().is_some()
            } else {
                s.preview()
                    .is_some_and(|p| p.ready() && s.selected.ready() == Some(p.view))
            };
        let stacked = w < 640.;
        let msg = if s.demo || s.busy() {
            msg
        } else {
            s.library_note().unwrap_or(msg)
        };
        if stacked {
            ui.text(msg)
                .text_size(13)
                .text_color(MUTED)
                .w_fill()
                .truncate();
        }
        ui.row()
            .w_fill()
            .items_center()
            .h(40)
            .gap(if stacked { 6 } else { 12 })
            .children(|ui| {
                if stacked {
                    ui.spacer()
                } else {
                    ui.text(msg).w_fill().text_color(MUTED).truncate();
                }
                if ui
                    .button(if stacked {
                        "返回"
                    } else {
                        "收起预览  Space"
                    })
                    .aria_label("返回")
                    .outline()
                    .clicked()
                {
                    self.escape(ui, s);
                    return;
                }
                self.actions(ui, s, enabled, w);
            });
        self.preview_keys(ui, s, ime, enabled);
    }

    fn preview_keys(&mut self, ui: &mut Ui<'_>, s: &mut State, ime: bool, enabled: bool) {
        if s.screen == Screen::Preview && !s.busy() && ui.window_focused() && !ime {
            if ui.key_pressed(Key::Space) {
                s.cards()
            } else if enabled
                && !s.picture_selected() && !s.rich_output()
                && ui.key_pressed(Key::Enter)
                // A worker reply can arrive between collecting input and
                // drawing this frame. Require the previous visible result.
                && (!self.in_actions(s) || self.presented_action == s.selected.ready())
                && s.target_available()
                && s.anchor_ready()
            {
                Self::submit(s, Intent::Paste)
            }
        }
    }

    pub(super) fn ask_once_page(&mut self, ui: &mut Ui<'_>, s: &mut State, w: f32, ime: bool) {
        let id = s.direct_once_prompt();
        let narrow = w < 540. || ui.window_size().1 < 340.;
        // A short prompt can still be wide. Let the text control truncate
        // only when the rendered name really reaches the right edge.
        let name = s.target_name().map(|t| app_caption(t, 80));
        let panel = if narrow { 12 } else { 19 };
        ui.row()
            .w_fill()
            .h(36)
            .items_center()
            .gap(9)
            .children(|ui| {
                ui.image(logo()).size(28, 28);
                ui.text("直接增强一次")
                    .text_size(if narrow { 17 } else { 19 })
                    .font_bold();
                ui.spacer();
                chip(ui, "记录已暂停", MUTED, WHITE);
            });
        ui.column()
            .fill()
            .p(panel)
            .gap(if narrow { 8 } else { 13 })
            .bg(WHITE)
            .border(1, STROKE)
            .rounded(14)
            .children(|ui| {
                if let Some(app) = name {
                    ui.row()
                        .w_fill()
                        .h(30)
                        .gap(7)
                        .items_center()
                        .children(|ui| {
                            glyph(ui, I::Zap, 20., TEAL);
                            ui.text(format!("粘贴到 {app}"))
                                .w_fill()
                                .font_bold()
                                .text_size(if narrow { 16 } else { 19 })
                                .truncate();
                        });
                } else {
                    ui.text("未发送").text_size(18).font_semibold();
                }
                if id.is_some() {
                    ui.text("仅读取当前剪贴板文字，按粘贴规则处理。没有匹配时，尝试去掉首尾空白。")
                        .w_fill()
                        .text_size(14)
                        .text_color(INK);
                    ui.text("结果可能替换剪贴板。本次不加入历史，缺少必填内容时停止。")
                        .w_fill()
                        .text_size(13)
                        .text_color(MUTED);
                    ui.request_repaint_after(Duration::from_secs(1));
                } else {
                    ui.text(s.message.unwrap_or("请返回目标窗口后重新唤出"))
                        .w_fill()
                        .text_color(WARN);
                }
            });
        ui.row()
            .w_fill()
            .h(40)
            .items_center()
            .gap(8)
            .children(|ui| {
                if ui
                    .button(if id.is_none() && !s.busy() {
                        "关闭"
                    } else {
                        "取消"
                    })
                    .outline()
                    .clicked()
                {
                    self.hide(s);
                    return;
                }
                ui.spacer();
                if let Some(token) = id {
                    ui.key(("grant-once", token), |ui| {
                        let blocked = ime || !ui.window_focused();
                        if ui
                            .button("仅读取并粘贴这一次")
                            .primary()
                            .disabled(blocked)
                            .clicked()
                        {
                            if let Err(e) = s.confirm_direct_once(token) {
                                s.message = Some(e.message())
                            }
                            ui.request_repaint();
                        }
                    })
                }
            });
    }

    pub(super) fn conflict(&mut self, ui: &mut Ui<'_>, s: &mut State, ime: bool) {
        s.poll_replace_confirmation();
        if Self::waiting_for_replacement(ui, s) {
            return;
        }
        let armed = s.screen == Screen::ConfirmReplace;
        let (width, height) = ui.window_size();
        let compact = width < 540. || height < 352.;
        let can = s.can_replace() && s.output_text().is_some();
        self.title(
            ui,
            s,
            if armed && !can {
                "确认已失效"
            } else if armed {
                "要替换当前剪贴板吗？"
            } else {
                "剪贴板已更新"
            },
        );
        if !matches!(s.screen, Screen::Conflict | Screen::ConfirmReplace) {
            return;
        }
        if can {
            ui.request_repaint_after(Duration::from_secs(1))
        }
        ui.column()
            .fill()
            .p(if compact { 14 } else { 25 })
            .gap(if compact { 8 } else { 14 })
            .bg(WHITE)
            .border(1, STROKE)
            .rounded(14)
            .children(|ui| {
                ui.row().items_center().gap(8).w_fill().children(|ui| {
                    glyph(ui, I::Alert, 23., WARN);
                    ui.text(if armed && can {
                        "当前内容将被替换"
                    } else {
                        "已保留当前内容，本次没有写入"
                    })
                    .font_bold()
                    .text_size(if compact { 16 } else { 20 });
                });
                ui.text(if armed && can {
                    "只复制旧结果的纯文本，不会发送粘贴按键。剪贴板再次变化时，本次确认失效。"
                } else if armed {
                    "此次确认已失效。请返回历史刷新后重新选择。"
                } else if !can {
                    "未发送粘贴指令。可保留当前内容，或返回历史刷新后重新选择。"
                } else {
                    "未发送粘贴指令。如需使用旧结果，请先确认覆盖当前剪贴板。"
                })
                .w_fill()
                .text_color(MUTED);
                hint(
                    ui,
                    if armed {
                        "准备复制的旧结果"
                    } else {
                        "上一次的处理结果"
                    },
                );
                if let Some(row) = s.selected_row().filter(|row| row.picture_meta().is_some()) {
                    ui.text(entry_summary(row))
                        .w_fill()
                        .truncate()
                        .font_medium();
                } else if let Some(output) = s.output_text() {
                    ui.text(prefix(output, 100))
                        .w_fill()
                        .truncate()
                        .font_medium();
                }
            });
        let stamp = s.selected.ready().map(|k| (k.session, k.revision, k.entry));
        ui.key(("compact-conflict", stamp, armed, can), |ui| {
            self.conflict_controls(ui, s, ime, armed, can, true)
        });
    }
}

pub(super) fn prefix(text: &str, max: usize) -> &str {
    &text[..text.floor_char_boundary(max.min(text.len()))]
}

#[derive(Clone, Copy)]
pub(super) enum Kind {
    Picture,
    Link,
    Json,
    Markdown,
    Color(Color),
    Command,
    Text,
}

impl Kind {
    pub(super) fn suggestion(self) -> Option<cliploom::transform::Action> {
        use cliploom::transform::Action;
        match self {
            Self::Link => Some(Action::CleanLink),
            Self::Json => Some(Action::PrettyJson),
            _ => None,
        }
    }
}

// A selection survives asynchronous loading. Only the full payload can
// enable preview, transformations or output. Never use an excerpt as input.
pub(super) fn detail_ready(s: &State) -> bool {
    s.selected_row().is_some_and(|row| row.inline().is_some())
}

pub(super) fn awaiting_detail(s: &State) -> bool {
    s.selected.entry().is_some() && !detail_ready(s)
}

pub(super) fn selected_size(s: &State) -> String {
    let Some(row) = s.selected.entry().and_then(|id| s.row(id)) else {
        return String::new();
    };
    size_label(row)
}

pub(super) fn size_label(row: &Entry) -> String {
    if let Some(html) = row.html_bytes() {
        format!("文字 {} 字节 · HTML {} 字节", row.text_bytes(), html)
    } else {
        format!("{} 字节", row.size())
    }
}

pub(super) fn detail_status(ui: &mut Ui<'_>, s: &mut State, ime: bool, dark: bool) {
    let failed = s.detail_failed();
    let status = if failed {
        "正文读取失败"
    } else if s.detail_loading() {
        "正在读取正文…"
    } else {
        "正文暂不可用"
    };
    let color = if dark {
        ui.theme().foreground
    } else if failed {
        WARN
    } else {
        MUTED
    };
    ui.text(status)
        .text_size(14)
        .font_medium()
        .text_color(color);
    if failed {
        let stamp = s.selected.ready().map(|v| (v.session, v.entry, v.revision));
        if ui.key(("detail-retry", stamp), |ui| {
            ui.button("重试读取")
                .outline()
                .small()
                .icon(I::Refresh)
                .disabled(ime || s.busy() || s.searching() || stamp.is_none())
                .clicked()
        }) {
            s.retry_detail();
            ui.request_repaint();
        }
    }
}

// A prefix can be displayed as a title, but cannot establish the format
// of the whole value. Defer special formatting to complete text.
fn card_kind(row: &Entry) -> (Kind, I, &'static str, Color) {
    let sample = row.excerpt();
    classify(if row.text_bytes() == sample.len() {
        sample
    } else {
        ""
    })
}

// A hint for rendering only. Peek at the first array member without parsing
// the document, reading an uncached body or interpreting a Markdown target.
fn array_hint(sample: &str) -> bool {
    // The sample is a trimmed, bounded prefix starting with '['. A completed
    // outer array followed by more text is a note such as "[1] … [2]".
    // A nested close, or a ']' in a quoted string, is not that boundary.
    let mut depth = 0;
    let mut quoted = false;
    let mut bytes = sample.bytes();
    while let Some(byte) = bytes.next() {
        match byte {
            b'\\' if quoted => {
                bytes.next();
            }
            b'"' => quoted = !quoted,
            b'[' if !quoted => depth += 1,
            b']' if !quoted => {
                depth -= 1;
                if depth == 0 && bytes.len() != 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    let first = sample.trim_start_matches(|c: char| c == '[' || c.is_whitespace());
    if first.starts_with(['"', '{', ']']) {
        return true;
    }
    let token = first
        .split([',', ']'])
        .next()
        .unwrap_or_default()
        .trim_end();
    if matches!(token, "true" | "false" | "null") {
        return true;
    }
    let number = token.strip_prefix('-').unwrap_or(token);
    let tail = number.trim_start_matches(|c: char| c.is_ascii_digit());
    tail.len() < number.len()
        && (tail.is_empty()
            || tail.starts_with(['.', 'e', 'E'])
                && tail
                    .bytes()
                    .all(|c| matches!(c, b'0'..=b'9' | b'e' | b'E' | b'+' | b'-' | b'.')))
}

pub(super) fn classify(text: &str) -> (Kind, I, &'static str, Color) {
    use cliploom::model::EXCERPT_BYTES;
    let sample = prefix(text, EXCERPT_BYTES);
    let complete = sample.len() == text.len();
    let start = sample.trim();
    // A long URL may extend beyond the excerpt. Check its closing delimiter
    // in a bounded tail, never by scanning the whole value for a link.
    let markdown = || {
        let at = text.ceil_char_boundary(text.len().saturating_sub(EXCERPT_BYTES));
        let end = text[at..].trim_end();
        end.ends_with(')') && (start.contains("](") || !complete && end.contains("]("))
    };
    if prefix(start, 8).eq_ignore_ascii_case("https://")
        || prefix(start, 7).eq_ignore_ascii_case("http://")
    {
        (Kind::Link, I::Globe, "链接", Color::hex(0x3569b0))
    } else if start.starts_with('[') && markdown() {
        (
            Kind::Markdown,
            I::FileText,
            "Markdown",
            Color::hex(0x976227),
        )
    } else if start.starts_with('{') || start.starts_with('[') && array_hint(start) {
        (Kind::Json, I::Braces, "代码片段", Color::hex(0x376c9d))
    } else if let Some(code) = text.strip_prefix('#')
        && code.len() == 6
        && code.as_bytes().iter().all(u8::is_ascii_hexdigit)
        && let Ok(n) = u32::from_str_radix(code, 16)
    {
        (
            Kind::Color(Color::hex(n)),
            I::Palette,
            "颜色",
            Color::hex(0x7051a4),
        )
    } else if text.starts_with("cargo ") || text.starts_with("git ") {
        (Kind::Command, I::Terminal, "命令行", Color::hex(0x36584c))
    } else {
        (Kind::Text, I::FileText, "文本", Color::hex(0x976227))
    }
}
pub(super) fn display_name(name: &str, max: usize) -> String {
    short_name(name, max, "未知")
}

fn short_name(name: &str, max: usize, fallback: &str) -> String {
    // Do not allow control or bidi override characters in an OS-supplied label.
    let mut printable = name.chars().filter(|c| {
        !c.is_control() && !matches!(*c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
    });
    let mut label: String = printable.by_ref().take(max).collect();
    if printable.next().is_some() {
        label.push('…')
    }
    if label.trim().is_empty() {
        fallback.to_string()
    } else {
        label
    }
}

pub(super) fn age(row: &Entry) -> String {
    let age = if row.created_ms == 0 {
        row.seen.elapsed().as_secs()
    } else {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        (now.as_millis() as u64).saturating_sub(row.created_ms) / 1000
    };
    if age < 60 {
        "刚刚".into()
    } else if age < 3600 {
        format!("{} 分钟前", age / 60)
    } else if age < 86400 {
        format!("{} 小时前", age / 3600)
    } else {
        format!("{} 天前", age / 86400)
    }
}
pub(super) fn summary(text: &str) -> &str {
    prefix(text, 256)
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("空白文字")
}

// Use the first useful line of the existing excerpt for both the shelf
// and confirmations. Don't show the same field again as the subtitle.
fn summary_parts(text: &str) -> (&str, &str) {
    let title = summary(text);
    let detail = text.trim().split_once('\n').map_or("", |(_, s)| s.trim());
    let opener = |s: &str| {
        s.chars()
            .all(|c| c.is_whitespace() || matches!(c, '{' | '['))
    };
    if opener(title) {
        let mut rest = detail;
        while !rest.is_empty() {
            let (line, tail) = rest.split_once('\n').unwrap_or((rest, ""));
            rest = tail.trim_start();
            let line = line.trim();
            if line.starts_with(['}', ']']) {
                break;
            }
            if !opener(line) {
                // Drop standalone closing lines from the subtitle, never
                // brackets that are part of a value on the same line.
                while !rest.is_empty() {
                    let (head, end) = rest.rsplit_once('\n').unwrap_or(("", rest));
                    if !matches!(end.trim(), "}" | "]") {
                        break;
                    }
                    rest = head.trim_end();
                }
                return (line.strip_suffix(',').unwrap_or(line), rest);
            }
        }
    }
    (title, detail)
}

pub(super) fn entry_summary(row: &Entry) -> String {
    row.picture_meta().map_or_else(
        || summary_parts(row.excerpt()).0.to_owned(),
        pictures::description,
    )
}
pub(super) fn source(row: &Entry) -> String {
    short_name(row.origin.application_name(), 24, "未知")
}

pub(super) enum HistoryStage {
    Copy,
    Plain,
    Missing,
}

pub(super) fn deleted_rule(pin: cliploom::rules::Pin) -> String {
    format!("原规则已删除 · v{} · #{}", pin.revision, pin.id)
}

/// Only a pinned save rule that really removed HTML is attached to the
/// event. A missing version cannot tell us which stage transformed it.
pub(super) fn history_stage(s: &State, row: &Entry) -> HistoryStage {
    let mut stage = HistoryStage::Copy;
    for &pin in &row.applied {
        let Some(spec) = s.rules().pinned(pin) else {
            return HistoryStage::Missing;
        };
        if spec.hook == cliploom::rules::Hook::Save && spec.save.plain_text {
            stage = HistoryStage::Plain;
        }
    }
    stage
}

pub(super) fn application_label(original: &str) -> String {
    app_caption(original, 24)
}

// OS identifiers still go to icon lookup and exact rule matching.
pub(super) fn app_caption(original: &str, max: usize) -> String {
    display_name(cliploom::platform::application_name(original), max)
}

// This label is measured in full-width glyphs. Short ASCII application
// names can fit even on small panels; the tooltip keeps the precise target.
fn target_caption(app: &str, max: usize) -> String {
    let name = application_label(app);
    if name.is_ascii()
        && name.len() <= max.max(5) * 8 / 5
        && !name.chars().all(|c| c.is_ascii_uppercase())
    {
        return name;
    }
    display_name(&name, max)
}

// The app icon is independent of the copied representation. Missing icons
// use a type glyph with the same footprint, so late arrivals never shift text.
fn app_mark(ui: &mut Ui<'_>, art: Option<&Artwork>, fallback: I, color: Color, position: &str) {
    // Announce the card's position on its visible leading mark. A label's
    // name can override its text on macOS, so keep the application name
    // and any current shortcut in separate, independently readable nodes.
    if let Some(art) = art {
        // A small translucent backing separates an icon from its own hue,
        // particularly for monochrome artwork on a matching dark bar.
        ui.row()
            .size(30, 30)
            .center()
            .rounded(9)
            .bg(WHITE.alpha(if brightness(art.accent) < 0.08 {
                0.36
            } else {
                0.24
            }))
            .children(|ui| {
                ui.image(&art.bitmap)
                    .size(30, 30)
                    .aria_role(cpui::accesskit::Role::Label)
                    .aria_label(position)
                    .aria_value(position);
            });
    } else {
        ui.row().size(30, 30).center().children(|ui| {
            ui.icon(fallback)
                .size(20)
                .text_color(color)
                .aria_role(cpui::accesskit::Role::Label)
                .aria_label(position)
                .aria_value(position);
        });
    }
}

#[derive(Clone, Copy)]
struct CardPaint {
    bar: Color,
    text: Color,
    body: Color,
    edge: Color,
    hover: Color,
}

fn brightness(c: Color) -> f32 {
    fn linear(v: f32) -> f32 {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    }
    0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b)
}

fn swatch_ink(background: Color) -> Color {
    // The swatch is the user's color. Only the lettering may change.
    let level = brightness(background) + 0.05;
    if 1.05 / level >= 4.5 {
        WHITE
    } else if level / (brightness(INK) + 0.05) >= 4.5 {
        INK
    } else {
        // If white fails, black is guaranteed at least 4.66:1.
        Color::hex(0)
    }
}

impl CardPaint {
    fn for_icon(art: Option<&Artwork>, dark: bool) -> Self {
        let (base, border, hover) = if dark {
            (search::TILE, search::BORDER, Color::hex(0x304c47))
        } else {
            (WHITE, STROKE, Color::hex(0xf7fcfa))
        };
        let Some(art) = art else {
            return Self {
                bar: if dark {
                    Color::hex(0x324c47)
                } else {
                    Color::hex(0xeaf0ed)
                },
                text: if dark { WHITE } else { INK },
                body: base,
                edge: border,
                hover,
            };
        };
        let accent = art.accent;
        // Preserve the icon's hue. Choose light or dark lettering from
        // relative luminance, including for saturated yellow and black icons.
        let mut bar = if dark {
            blend(accent, Color::hex(0x101719), 0.25)
        } else {
            accent
        };
        let text = if brightness(bar) > 0.183 {
            if brightness(bar) < 0.25 {
                bar = blend(bar, WHITE, 0.22);
            }
            Color::hex(0x0b1719)
        } else {
            WHITE
        };
        Self {
            bar,
            text,
            body: blend(base, accent, if dark { 0.17 } else { 0.075 }),
            edge: blend(border, bar, 0.30),
            hover: blend(hover, bar, if dark { 0.23 } else { 0.115 }),
        }
    }
}

// Prefer whole parameters to hard wrapping in the middle of a word.
// The extra line breaks belong only to the excerpt, never to the payload.
fn link_lines(path: &str, width: f32) -> std::borrow::Cow<'_, str> {
    let cells = ((width - 28.) / 8.6) as usize;
    if path.chars().count() <= cells {
        return path.into();
    }
    let (query, fragment) = path
        .split_once('#')
        .map_or((path, ""), |(q, _)| (q, &path[q.len()..]));
    let mut out = String::new();
    let mut used = 0;
    for token in query
        .split_inclusive('&')
        .chain([fragment])
        .filter(|t| !t.is_empty())
    {
        let len = token.chars().count();
        if used > 0 && used + len > cells {
            out.push('\n');
            used = 0;
        }
        out.push_str(token);
        used += len;
    }
    out.into()
}

fn note_excerpt(ui: &mut Ui<'_>, body: &str, width: f32, limit: u32) {
    if limit == 0 {
        return;
    }
    let lines: Vec<_> = body.lines().take(5).collect();
    // Do not give paragraphs, existing lists, or source code a second marker.
    if (2..=4).contains(&lines.len())
        && lines.len() <= limit as usize
        && lines.iter().all(|line| {
            line.chars().next().is_some_and(char::is_alphabetic)
                && line.chars().count() as f32 * 14. <= width - 42.
                && !line.ends_with(['。', '！', '？', '.', ':', '：', ';', '；'])
        })
    {
        ui.column().w_fill().gap(0).children(|ui| {
            for line in lines {
                ui.row()
                    .w_fill()
                    .h(23)
                    .gap(9)
                    .items_center()
                    .px(2)
                    .children(|ui| {
                        ui.row().size(4, 4).rounded(2).bg(TEAL);
                        ui.text(line)
                            .w_fill()
                            .truncate()
                            .text_size(14)
                            .text_color(MUTED);
                    });
            }
        });
    } else {
        ui.text(body)
            .w_fill()
            .line_height(22)
            .text_size(14)
            .text_color(MUTED)
            .line_clamp(limit);
    }
}

// A line break hint for the bounded excerpt, not another JSON parser.
// Keep the delimiter and never split quoted commas or escaped quotes.
fn code_fields(text: &str) -> impl Iterator<Item = &str> {
    let mut quoted = false;
    let mut escaped = false;
    text.split_inclusive(move |ch| {
        if escaped {
            escaped = false;
        } else if quoted && ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            quoted = !quoted;
        }
        !quoted && ch == ','
    })
}

pub(super) fn code_break(text: &str) -> Option<(&str, &str)> {
    let first = code_fields(text).next()?;
    let rest = text[first.len()..].trim_start();
    (!rest.is_empty()).then_some((first, rest))
}

fn code_lines(text: &str, width: f32, measure: impl Fn(&str) -> f32) -> std::borrow::Cow<'_, str> {
    if text.contains(['\r', '\n']) || !text.contains(',') || measure(text) <= width {
        return text.into();
    }
    let mut out = String::with_capacity(text.len() + 5);
    let mut used = 0.;
    let mut breaks = 0;
    for part in code_fields(text) {
        // Preserve the remaining excerpt for accessibility without measuring
        // any more fields once the visible five lines are full.
        if breaks == 5 {
            out.push_str(part);
            continue;
        }
        let size = measure(part);
        if used > 0. && used + size > width {
            out.push('\n');
            breaks += 1;
            used = 0.;
        }
        out.push_str(part);
        used += size;
    }
    out.into()
}

fn code_excerpt(ui: &mut Ui<'_>, text: &str, width: f32) {
    let font = cpui::Font::mono(13.4 * ui.theme().text_scale);
    let text = code_lines(text, width - 2. * (12. + 9.), |part| {
        ui.font_system().measure(font, part)
    });
    let accents = [TEAL, Color::hex(0x3d5cb7), Color::hex(0x79509f)];
    ui.rich_text::<()>(|t| {
        for (i, line) in text.split_inclusive('\n').take(6).enumerate() {
            let color = if line.contains(':') {
                accents[(i + 2) % 3]
            } else {
                MUTED
            };
            t.text(line).mono().text_color(color);
        }
    })
    .text_size(13.4)
    .line_height(19)
    .line_clamp(5)
    .w_fill();
}

struct CardInfo {
    tight: bool,
    slot: usize,
    numbered: bool,
    match_hint: Option<&'static str>,
    note_lines: u32,
    direct: bool,
    demo: bool,
    star: Option<bool>,
    repeat: usize,
    bitmap: Option<cpui::Bitmap>,
    application: Option<Artwork>,
}
struct CardHit {
    visible: bool,
    hit: bool,
    star: bool,
}

fn card(
    ui: &mut Ui<'_>,
    row: &Entry,
    width: f32,
    on: bool,
    index: usize,
    badge: Option<String>,
    info: CardInfo,
) -> CardHit {
    let CardInfo {
        tight,
        slot,
        numbered,
        match_hint,
        note_lines,
        direct,
        demo,
        star,
        repeat,
        bitmap,
        application,
    } = info;
    let paint = CardPaint::for_icon(application.as_ref(), false);
    let mut toggle = false;
    let text = row.excerpt();
    let (kind, icon, label, tint) = if let Some(picture) = row.picture_meta() {
        (
            Kind::Picture,
            I::Image,
            picture.kind.label(),
            Color::hex(0x7051a4),
        )
    } else {
        card_kind(row)
    };
    // U01 keeps a visible strip of the shelf between the card and outline.
    // Reserve the same geometry for every card so selection never moves text.
    let ((), response) = ui
        .row()
        .w(width + 5.)
        .h_fill()
        .m(-2.5)
        .p(2.5)
        .rounded(15)
        .ring(if on { 2.5 } else { 0. }, TEAL)
        .children(|ui| {
            ui.column()
                .w(width)
                .h_fill()
                .bg(paint.body)
                .rounded(12)
                .border(1, paint.edge)
                .hover(|style| style.bg(paint.hover))
                .children_with_response(|ui| {
                    ui.row()
                        .w_fill()
                        .gap(7)
                        .px(10)
                        .items_center()
                        .h(if tight { 36 } else { 44 })
                        .bg(paint.bar)
                        .rounded_t(11)
                        .children(|ui| {
                            app_mark(
                                ui,
                                application.as_ref(),
                                icon,
                                tint,
                                &card_position(slot, on),
                            );
                            card_source(ui, row, paint.text);
                            if row.protected {
                                glyph(ui, I::ShieldCheck, 16., paint.text);
                            }
                            if on {
                                ui.row()
                                    .size(21, 21)
                                    .rounded(11)
                                    .bg(if paint.text == WHITE { WHITE } else { TEAL })
                                    .center()
                                    .children(|ui| {
                                        glyph(
                                            ui,
                                            I::Check,
                                            14.,
                                            if paint.text == WHITE { TEAL } else { WHITE },
                                        )
                                    });
                            } else {
                                ui.text(age(row))
                                    .font_medium()
                                    .text_color(paint.text)
                                    .text_size(13);
                            }
                        });
                    ui.column()
                        .fill()
                        .gap(if tight { 3 } else { 8 })
                        .px(12)
                        .pt(if tight { 4 } else { 8 })
                        .pb(if tight { 4 } else { 10 })
                        .children(|ui| {
                            match kind {
                                Kind::Picture => {
                                    if let Some(picture) = row.picture_meta() {
                                        pictures::thumbnail(ui, picture, bitmap.as_ref(), width);
                                    }
                                }
                                Kind::Color(c) => {
                                    ui.column()
                                        .fill()
                                        .bg(c)
                                        .rounded(8)
                                        .p(if tight { 4 } else { 13 })
                                        .children(|ui| {
                                            ui.spacer();
                                            ui.text(text)
                                                .text_size(23)
                                                .font_medium()
                                                .text_color(swatch_ink(c));
                                        });
                                }
                                Kind::Link => {
                                    let clean = text.split_once("://").map_or(text, |(_, v)| v);
                                    let idx = clean.find(['/', '?', '#']).unwrap_or(clean.len());
                                    ui.column().fill().pt(5).gap(9).overflow_hidden().children(
                                        |ui| {
                                            ui.text(&clean[..idx])
                                                .w_fill()
                                                .truncate()
                                                .text_size(19)
                                                .font_bold();
                                            ui.text(link_lines(&clean[idx..], width))
                                                .w_fill()
                                                .text_size(14)
                                                .line_height(22)
                                                .text_color(MUTED)
                                                .mono()
                                                .line_clamp(5);
                                        },
                                    );
                                }
                                Kind::Json | Kind::Command => {
                                    ui.column()
                                        .fill()
                                        .bg(Color::hex(0xf1f5f9))
                                        .px(9)
                                        .py(6)
                                        .rounded(8)
                                        .overflow_hidden()
                                        .children(|ui| {
                                            if matches!(kind, Kind::Json) {
                                                code_excerpt(ui, text, width);
                                            } else {
                                                ui.text(text)
                                                    .w_fill()
                                                    .mono()
                                                    .line_clamp(5)
                                                    .line_height(20)
                                                    .text_size(14)
                                                    .text_color(Color::hex(0x22506a));
                                            }
                                        });
                                }
                                Kind::Text | Kind::Markdown => {
                                    ui.column().fill().pt(4).gap(6).overflow_hidden().children(
                                        |ui| {
                                            if let Some((first, rest)) = text.split_once('\n')
                                                && first.len() <= 60
                                                && !first.trim().is_empty()
                                            {
                                                ui.text(first)
                                                    .w_fill()
                                                    .truncate()
                                                    .font_bold()
                                                    .text_size(18);
                                                note_excerpt(ui, rest, width, note_lines);
                                            } else {
                                                let compact = text.chars().take(49).count() > 48;
                                                let body = ui
                                                    .text(text)
                                                    .w_fill()
                                                    .text_size(if compact { 15 } else { 17 })
                                                    .line_height(24)
                                                    .line_clamp((note_lines + 1).min(5));
                                                if !compact {
                                                    body.font_semibold();
                                                }
                                            }
                                        },
                                    );
                                }
                            }
                            // Leave the same space for the chord while search owns focus.
                            // On a narrow card the count can use a second line in the
                            // existing footer instead of squeezing the match to an ellipsis.
                            let dense = width < 235. && (match_hint.is_some() || repeat > 1);
                            let key_inset = if dense { 4. } else { 8. };
                            let stack_count = dense && repeat > 1;
                            ui.row()
                                .w_fill()
                                .h(32)
                                .items_center()
                                .gap(if dense { 3 } else { 5 })
                                .children(|ui| {
                                    let label = match kind {
                                        Kind::Json => "JSON",
                                        Kind::Picture => "图片",
                                        Kind::Text if row.has_html() && !demo => "富文本",
                                        _ => label,
                                    };
                                    let info = if let Some(group) = &row.group {
                                        format!("{label} · {}", display_name(group, 16))
                                    } else if let Some(image) = row.picture_meta() {
                                        pictures::description(image)
                                    } else {
                                        label.into()
                                    };
                                    let info = format!("{info} · {}", size_label(row));
                                    if stack_count {
                                        let title = match_hint.unwrap_or(label);
                                        let short = title.strip_suffix("匹配").unwrap_or(title);
                                        let info = if match_hint.is_some() {
                                            format!("{title} · {info}")
                                        } else {
                                            info
                                        };
                                        ui.column().w_fill().gap(0).children(|ui| {
                                            ui.text(short)
                                                .w_fill()
                                                .truncate()
                                                .aria_label(title)
                                                .text_size(12)
                                                .line_height(15)
                                                .text_color(if match_hint.is_some() {
                                                    TEAL
                                                } else {
                                                    MUTED
                                                })
                                                .font_medium()
                                                .tooltip(info);
                                            ui.text(format!("×{repeat}"))
                                                .w_fill()
                                                .line_height(15)
                                                .text_size(12)
                                                .text_color(TEAL);
                                        });
                                    } else if let Some(reason) = match_hint
                                        && badge.is_none()
                                        && (dense || repeat > 1)
                                    {
                                        let short = if dense {
                                            reason.strip_suffix("匹配").unwrap_or(reason)
                                        } else {
                                            reason
                                        };
                                        ui.text(short)
                                            .w_fill()
                                            .truncate()
                                            .aria_label(reason)
                                            .text_size(12)
                                            .text_color(TEAL)
                                            .font_medium()
                                            .tooltip(format!("{reason} · {info}"));
                                    } else if let Some(note) = badge.as_deref().or(match_hint) {
                                        ui.text(label)
                                            .text_size(14)
                                            .font_medium()
                                            .text_color(MUTED)
                                            .tooltip(info);
                                        ui.text(note)
                                            .w_fill()
                                            .truncate()
                                            .text_size(12)
                                            .text_color(TEAL)
                                            .font_medium()
                                            .tooltip(note);
                                    } else {
                                        ui.text(label)
                                            .w_fill()
                                            .truncate()
                                            .text_size(14)
                                            .font_medium()
                                            .text_color(MUTED)
                                            .tooltip(info);
                                    }
                                    if repeat > 1 && !stack_count {
                                        ui.text(format!("×{repeat}"))
                                            .text_color(TEAL)
                                            .text_size(12);
                                    }
                                    if let Some(enabled) = star {
                                        let action = if row.favorite {
                                            "取消收藏"
                                        } else {
                                            "收藏"
                                        };
                                        let mut favorite_theme = ui.theme();
                                        favorite_theme.foreground = if row.favorite {
                                            TEAL
                                        } else {
                                            Color::hex(0x687d79)
                                        };
                                        favorite_theme.accent = Color::hex(0xdaf1e9);
                                        favorite_theme.accent_foreground = TEAL;
                                        favorite_theme.accent_hover = Color::hex(0xccece2);
                                        toggle = ui.key(("star", row.favorite), |ui| {
                                            ui.with_theme(favorite_theme, |ui| {
                                                let b = ui
                                                    .button(action)
                                                    .icon(I::Star)
                                                    .icon_only()
                                                    .small()
                                                    .aria_label(format!("{action}第 {index} 条"))
                                                    .tooltip(library::favorite_hint(row))
                                                    .disabled(!enabled);
                                                if row.favorite {
                                                    b.primary().clicked()
                                                } else {
                                                    b.ghost().clicked()
                                                }
                                            })
                                        });
                                    }
                                    if slot >= 9 {
                                        return;
                                    }
                                    if !numbered {
                                        if star.is_some() {
                                            reserve_digit(ui, slot, key_inset);
                                        }
                                        return;
                                    }
                                    ui.row()
                                        .rounded(6)
                                        .px(key_inset)
                                        .py(3)
                                        .border(1, Color::hex(0xc5d1ce))
                                        .bg(Color::hex(0xfcfdfc))
                                        .children(|ui| {
                                            let shortcut = digit(slot);
                                            let label = if direct { "直贴" } else { "选中" };
                                            ui.text(format!("{shortcut} {label}"))
                                                .aria_description(if direct {
                                                    format!("{shortcut} 松开后粘贴到原窗口")
                                                } else {
                                                    format!("{shortcut} 只选中，不复制或粘贴")
                                                })
                                                .text_size(13)
                                                .text_color(if on { TEAL } else { MUTED })
                                                .font_medium();
                                        });
                                });
                        });
                })
        });
    if response.hovered() {
        ui.set_cursor(CursorIcon::Pointer)
    }
    let r = response.rect();
    let (w, h) = ui.window_size();
    CardHit {
        visible: r.w > 0.
            && r.h > 0.
            && r.x >= 0.
            && r.y >= 0.
            && r.right() <= w
            && r.bottom() <= h,
        hit: response.clicked(),
        star: toggle,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn summary_skips_standalone_brackets_but_keeps_inline_values_and_note_titles() {
        assert_eq!(
            summary_parts("[{\r\n \"a\": [1,2],\r\n \"b\": {}\r\n }\r\n]"),
            (r#""a": [1,2]"#, r#""b": {}"#)
        );
        assert_eq!(summary_parts("{\n}\n别的段落"), ("{", "}\n别的段落"));
        assert_eq!(summary_parts("标题,\n正文"), ("标题,", "正文"));
    }

    #[test]
    fn code_wrap_preserves_escaped_commas_spacing_and_already_formatted_text() {
        let width = |s: &str| s.chars().count() as f32;
        let input = r#"{"v":"a,\"b,c\"","n":2, "m":3}"#;
        assert_eq!(
            code_lines(input, 17., width),
            "{\"v\":\"a,\\\"b,c\\\"\",\n\"n\":2, \"m\":3}"
        );
        for unchanged in [r#"["a,b"]"#, "[1,\r\n 2]", "{\"x\":1,\n \"y\":2}"] {
            assert_eq!(code_lines(unchanged, 2., width), unchanged);
        }
        assert_eq!(code_lines(input, width(input), width), input);
        let many = "[1,2,3,4,5,6,7,8,9]";
        let wrapped = code_lines(many, 3., width);
        assert_eq!(wrapped.replace('\n', ""), many);
        assert_eq!(wrapped.lines().count(), 6);
    }

    #[test]
    fn array_hints_are_bounded_and_never_treat_json_string_data_as_markup() {
        for input in [
            r#"["x"]"#,
            " \n [\t\r [  ]  \n] ",
            "[true, false]",
            "[null]",
            "[ -2.50e+32 ]",
            r#"[{"name": "示例"}]"#,
            r#"["[Draft](url)"]"#,
            r#"["]("]"#,
            "[1,]",
        ] {
            assert!(matches!(classify(input).0, Kind::Json), "{input}");
        }
        for input in [
            "[标签]",
            "[注意] 正文",
            "[1] 说明",
            "[1. 说明]",
            "[2027-01-01]",
            "[[链接]]",
            "[x]",
        ] {
            assert!(matches!(classify(input).0, Kind::Text), "{input}");
        }
        let long = "🌱".repeat(4096);
        let markdown = format!("[42](https://example.com/{long})    ");
        assert!(matches!(classify(&markdown).0, Kind::Markdown));
        let array = format!(r#"["[42](https://example.com/{long})"]"#);
        assert!(matches!(classify(&array).0, Kind::Json));
    }

    #[test]
    fn a_closed_marker_before_notes_is_not_the_start_of_an_array() {
        let long = "说明　".repeat(300);
        for marker in [
            "[1]",
            "[true]",
            "[false]",
            "[null]",
            "[ ]",
            "[ \n -1.25e3 ]",
        ] {
            for suffix in [" 说明 [2]", "\t说明\n[下一步]", long.as_str()] {
                let note = format!("{marker}{suffix}");
                assert!(matches!(classify(&note).0, Kind::Text), "{marker}");
            }
        }
        for array in [
            format!(r#"[[1], ["{long}"]]"#),
            format!(r#"["he said: \"] [2]\"{long}", 3]"#),
            format!(r#"[{{"a":"[1] 说明 [2]"}}, "{long}"]"#),
            format!("[1]{}", " ".repeat(700)),
        ] {
            assert!(matches!(classify(&array).0, Kind::Json));
        }
    }

    #[test]
    fn multibyte_displays_never_break_utf8() {
        let text = "🗒 事务性写入".repeat(5000);
        for n in 0..540 {
            assert!(text.starts_with(prefix(&text, n)));
            assert!(prefix(&text, n).len() <= n)
        }
    }
    #[test]
    fn app_label_cannot_hide_or_reverse_its_action() {
        assert_eq!(display_name("A\nB\u{202e}cd", 5), "ABcd");
        assert_eq!(display_name(" \n\r", 4), "未知");
        assert_eq!(display_name("甲乙丙", 2), "甲乙…");
        assert_eq!(app_caption("diagnostic.exe", 14), "diagnostic");
        assert_eq!(app_caption("com.apple.TextEdit", 14), "文本编辑");
        assert_eq!(app_caption("  ", 14), "未知");
        assert_eq!(display_name("work.log.txt", 24), "work.log.txt");
    }
    #[test]
    fn title_ink_is_readable_on_bright_dark_and_mid_tone_icon_colors() {
        use super::Artwork;
        for r in (0..=255u32).step_by(17) {
            for g in (0..=255u32).step_by(17) {
                for b in (0..=255u32).step_by(17) {
                    let rgb = (r << 16) | (g << 8) | b;
                    let art = Artwork {
                        bitmap: logo().clone(),
                        accent: Color::hex(rgb),
                    };
                    for dark in [false, true] {
                        let paint = CardPaint::for_icon(Some(&art), dark);
                        let a = brightness(paint.bar) + 0.05;
                        let b = brightness(paint.text) + 0.05;
                        assert!(
                            a.max(b) / a.min(b) >= 4.5,
                            "contrast for #{rgb:06x} (dark={dark})"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn mid_gray_swatches_keep_the_exact_sample_and_change_only_the_ink() {
        for (text, rgb) in [("#888888", 0x888888), ("#898989", 0x898989)] {
            let Kind::Color(sample) = classify(text).0 else {
                panic!("missing color for {text}")
            };
            assert_eq!(sample, Color::hex(rgb));
            assert_eq!(swatch_ink(sample), Color::hex(0));
        }
        assert_eq!(swatch_ink(TEAL), WHITE);
        assert_eq!(swatch_ink(WHITE), INK);
    }

    #[test]
    fn swatch_text_meets_contrast_on_every_gray_and_a_color_grid() {
        let check = |rgb| {
            let sample = Color::hex(rgb);
            let a = brightness(sample) + 0.05;
            let b = brightness(swatch_ink(sample)) + 0.05;
            let contrast = a.max(b) / a.min(b);
            assert!(contrast >= 4.5, "#{rgb:06x} contrast {contrast}");
        };
        for gray in 0..=255 {
            check(gray * 0x010101);
        }
        for r in (0..=255).step_by(17) {
            for g in (0..=255).step_by(17) {
                for b in (0..=255).step_by(17) {
                    check((r << 16) | (g << 8) | b);
                }
            }
        }
    }

    #[test]
    fn color_does_not_accept_malformed_swatch() {
        assert!(matches!(classify("#006D60").0, Kind::Color(_)));
        assert!(matches!(classify("#ABCDEF-extra").0, Kind::Text));
        assert!(matches!(classify("#非法").0, Kind::Text));
    }
}
