//! Immediate-mode surface for the active session. Only explicit buttons
//! cross into the coordinator. A card is a selection, never a paste gesture.
mod actions;
mod activation;
mod app_color;
mod app_icons;
mod archive;
mod cards;
mod compose;
mod fill;
mod library;
mod management;
mod pictures;
mod preferences;
mod recorder;
mod rule_editor;
mod rules;
mod stopped;
mod templates;
mod welcome;

use crate::Desktop;
use cliploom::{
    engine::Intent,
    platform::{Invocation, Key as Hotkey},
    session::{Recording, Screen, Session},
};
use cpui::{Color, IconName as I, Key, Shortcut, Theme, Ui};

type State = Session<Desktop>;
const WINDOW_RADIUS: f32 = if cfg!(target_os = "macos") { 19. } else { 0. };
const INK: Color = Color::hex(0x182e2d);
const PINE: Color = Color::hex(0x153c38);
const MUTED: Color = Color::hex(0x526665);
const STROKE: Color = Color::hex(0xd9e2df);
const PALE: Color = Color::hex(0xdef3ec);
const WASH: Color = Color::hex(0xf5f8f5);
const TEAL: Color = Color::hex(0x006d60);
const WHITE: Color = Color::hex(0xffffff);
const WARN: Color = Color::hex(0xac4a2b);
const DANGER: Color = Color::hex(0xa13229);

pub fn theme() -> Theme {
    Theme {
        foreground: INK,
        background: WASH,
        surface: WHITE,
        muted: Color::hex(0xeaf0ed),
        muted_foreground: MUTED,
        border: STROKE,
        border_strong: Color::hex(0xc5d7d1),
        accent: TEAL,
        accent_hover: Color::hex(0x00584d),
        accent_active: Color::hex(0x06483f),
        accent_foreground: WHITE,
        success: TEAL,
        danger: DANGER,
        ring: TEAL,
        selection: Color::hex(0xc7e6dd),
        control_height: 38.,
        control_height_sm: 32.,
        control_height_lg: 44.,
        font_size: 14.,
        font_size_sm: 13.,
        radius: 9.,
        radius_lg: 14.,
        motion: 0.,
        ..Theme::light()
    }
}

fn chord(key: Option<Hotkey>) -> String {
    match key {
        None => "未绑定".into(),
        Some(k) => k.label(),
    }
}

fn icon_btn(ui: &mut Ui<'_>, icon: I, label: &str) -> bool {
    ui.button(label)
        .icon(icon)
        .icon_only()
        .ghost()
        .small()
        .tooltip(label)
        .aria_label(label)
        .clicked()
}
fn glyph(ui: &mut Ui<'_>, icon: I, size: f32, color: Color) {
    ui.icon(icon).size(size).text_color(color);
}
pub fn logo() -> &'static cpui::Bitmap {
    static MARK: std::sync::OnceLock<cpui::Bitmap> = std::sync::OnceLock::new();
    MARK.get_or_init(|| cpui::Bitmap::from_rgba(64, 64, crate::brand::rgba(64, false)).unwrap())
}
fn mark(ui: &mut Ui<'_>) {
    ui.image(logo()).size(32, 32);
    ui.text("Cliploom")
        .text_size(19)
        .font_bold()
        .text_color(INK);
}
fn line(ui: &mut Ui<'_>) {
    ui.row().w_fill().h(1).bg(STROKE);
}
fn hint(ui: &mut Ui<'_>, text: impl std::fmt::Display) {
    ui.text(text).text_size(13).text_color(MUTED);
}
fn chip(ui: &mut Ui<'_>, text: &str, color: Color, bg: Color) {
    ui.row()
        .h(26)
        .rounded(7)
        .px(10)
        .bg(bg)
        .items_center()
        .children(|ui| {
            ui.text(text).font_medium().text_size(13).text_color(color);
        });
}

// The quick shelf follows the usable display width. A focused task such as
// editing a rule has its own readable measure, even on an ultrawide display.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Surface {
    Shelf,
    SearchShelf,
    Stopped,
    RuleShelf,
    Setup,
    Example,
    Preferences,
    Preview,
    HistoryPreview,
    Conflict,
    ConfirmReplace,
    OnePaste,
    Actions,
    RuleActions,
    ManualOrder(usize),
    Fill,
    Library,
}

impl Surface {
    fn size(self, work_w: f32, work_h: f32) -> (f32, f32) {
        let available = (work_w - 32.).max(360.);
        let (width, height) = match self {
            Self::Shelf | Self::SearchShelf => {
                let h = if available < 746. {
                    360.
                } else if self == Self::SearchShelf {
                    330.
                } else {
                    324.
                };
                (available, h)
            }
            Self::RuleShelf if available >= 1000. && work_h >= 530. => (available, 519.),
            Self::RuleShelf => (available.min(1146.), 586.),
            Self::Stopped => (available.min(580.), 360.),
            Self::Setup => (available.min(1044.), 610.),
            Self::Example => (available.min(1030.), 576.),
            Self::Preferences => (available.min(1112.), 598.),
            Self::Preview => (available.min(1026.), 519.),
            Self::HistoryPreview => (available.min(1070.), 581.),
            Self::OnePaste => (available.min(630.), 300.),
            Self::Conflict => (available.min(932.), 471.),
            Self::ConfirmReplace => (available.min(920.), 507.),
            Self::Actions => (available.min(1146.), 586.),
            Self::RuleActions => (available.min(1170.), 610.),
            // Use the original count so removing one item does not move a
            // pending confirmation under the pointer.
            Self::ManualOrder(count) => (
                available.min(690.),
                (206. + 54. * count.min(7) as f32).min(576.),
            ),
            Self::Fill => (available.min(1044.), 556.),
            Self::Library => (available.min(1244.), 627.),
        };
        (width, (work_h - 24.).clamp(300., height))
    }
}

#[derive(Default)]
pub struct Panel {
    last: Option<Screen>,
    screens: Vec<cpui::Monitor>,
    layout: Option<Surface>,
    expanding_shelf: bool,
    recorder: Option<recorder::Recorder>,
    archive: archive::Archive,
    focused: bool,
    focus_keep: bool,
    // Carry only caret offsets between the expanded rule strip and the
    // regular shelf. Both editors are backed by this same session query.
    resume_search: Option<(u64, usize, usize)>,
    editing: bool,
    preedit: bool,
    field: Option<(u64, usize, usize)>,
    first: usize,
    digits: cards::Digits,
    detail_waiting: Option<(u64, u64)>,
    detail_ready_frame: Option<(u64, std::time::Duration)>,
    scroll: cards::DeckScroll,
    search_state: cards::search::Shelf,
    #[cfg(test)]
    pub(crate) search_mode: bool,
    pictures: pictures::Visible,
    pub(crate) app_icons: app_icons::Icons,
    first_example_scope: Option<u64>,
    actions_scope: Option<u64>,
    action_query: String,
    order: Option<actions::Order>,
    next_pref: Option<u8>,
    workflows: bool,
    presented_action: Option<cliploom::model::ViewKey>,
    compose: Option<compose::Compose>,
    fill: Option<fill::Fill>,
    templates: Option<templates::Manager>,
    rules: Option<rules::Manager>,
    prefs: preferences::Draft,
    library: Option<library::Sheet>,
    clearing: library::Clear,
}

impl Panel {
    pub fn scope(&self, s: &State) -> u64 {
        let tab = if s.library_loading() && !s.demo {
            255
        } else if self.recorder.is_some() {
            self.recorder_tag()
        } else if let Some(page) = &self.fill {
            page.tag()
        } else if self.managing_rules(s) {
            self.rules_tag()
        } else if self.managing_templates(s) {
            self.template_tag()
        } else if self.composing(s) {
            // A distinct private scope also clears CPUI's undo and
            // accessibility state when we return to the same source page.
            32
        } else if let Some(sheet) = &self.library {
            sheet.tag()
        } else if s.in_archive() && s.screen == Screen::Cards {
            self.archive_tag()
        } else if s.recording == Recording::Stopped && s.screen == Screen::Cards {
            12
        } else if s.screen == Screen::Settings {
            self.prefs.tab as u64
        } else if self.is_first_example(s) {
            1
        } else if s.screen == Screen::Preview && s.picture_selected() {
            3
        } else if s.screen == Screen::Preview && s.rich_output() {
            4
        } else if self.order.is_some() && self.in_actions(s) {
            6
        } else if self.wants_rule_shelf(s) {
            5
        } else if self.in_actions(s) {
            2
        } else {
            0
        };
        (s.scope << 16) | ((s.screen as u64) << 8) | tab
    }
    pub(crate) fn prepare_icons(&mut self, s: &State, wake: impl FnOnce() -> cpui::Waker) {
        self.app_icons.prepare(s, wake);
    }
    pub fn clear(&mut self) {
        if self.last.is_some() {
            // Keep the bounded application icon worker warm between invocations.
            let app_icons = std::mem::take(&mut self.app_icons);
            *self = Self {
                app_icons,
                ..Self::default()
            }
        }
    }
    fn hide(&mut self, s: &mut State) {
        if s.request_hide() {
            self.clear()
        }
    }
    fn escape(&mut self, ui: &mut Ui<'_>, s: &mut State) {
        if self.order.take().is_some() {
            self.presented_action = None;
            self.editing = false;
            ui.clear_focus();
            ui.request_repaint();
            s.wake();
            return;
        }
        if self.fill.is_some() {
            self.cancel_fill(ui, s);
            return;
        }
        if self.rules.is_some() {
            self.back_rules(ui, s);
            return;
        }
        if self.templates.is_some() {
            self.back_templates(ui, s);
            return;
        }
        if self.compose.is_some() {
            s.cancel_edit();
            self.cancel_compose(ui);
            return;
        }
        if self.library.take().is_some() {
            self.editing = false;
            ui.clear_focus();
            return;
        }
        if s.screen == Screen::ConfirmOnce {
            self.hide(s);
            return;
        }
        if s.cancel_panel_wait() {
            s.cards();
            return;
        }
        if s.busy() {
            self.hide(s);
            return;
        }
        if s.in_archive() && s.screen == Screen::Cards {
            self.back_archive(ui, s);
            return;
        }
        match s.screen {
            Screen::Preview | Screen::ConfirmReplace | Screen::Conflict => s.cards(),
            Screen::Settings | Screen::Demo if self.editing => {
                ui.clear_focus();
                self.editing = false
            }
            Screen::Settings | Screen::Demo => s.open(Invocation::default()),
            Screen::Clear => s.show_settings(),
            Screen::Cards if self.editing || !s.query.is_empty() => {
                ui.clear_focus();
                self.editing = false;
                s.query.clear();
                s.apply_filter()
            }
            _ => self.hide(s),
        }
    }
    fn open_preferences(&mut self, ui: &mut Ui<'_>, s: &mut State, tab: u8) {
        if s.busy() || s.quit || !s.visible {
            return;
        }
        self.next_pref = Some(tab);
        self.last = None;
        self.rules = None;
        self.templates = None;
        self.workflows = false;
        s.show_settings();
        ui.clear_focus();
        ui.request_repaint();
    }
    fn open_workflows(&mut self, ui: &mut Ui<'_>, s: &mut State) {
        self.open_preferences(ui, s, 0);
        self.open_rules(ui, s, None);
        self.workflows = true;
    }
    fn top_buttons(&mut self, ui: &mut Ui<'_>, s: &mut State) {
        if s.screen != Screen::Settings && !s.busy() && icon_btn(ui, I::Settings, "偏好设置") {
            s.show_settings()
        }
        if icon_btn(ui, I::Power, "退出 Cliploom") {
            s.stop()
        }
        if s.can_hide() && icon_btn(ui, I::Close, "收起面板  Esc") {
            self.hide(s)
        }
    }
    fn title(&mut self, ui: &mut Ui<'_>, s: &mut State, title: &str) {
        let narrow = ui.window_size().0 < 500.;
        ui.row()
            .w_fill()
            .h(38)
            .items_center()
            .gap(if narrow { 2 } else { 10 })
            .children(|ui| {
                if icon_btn(ui, I::ArrowLeft, "返回") {
                    self.escape(ui, s)
                }
                ui.text(title)
                    .text_size(if narrow { 15 } else { 18 })
                    .font_semibold();
                ui.row().w_fill().h(32).drag_window();
                if s.screen == Screen::Preview
                    && !s.demo
                    && !s.rich_output()
                    && !s.picture_selected()
                    && s.preview().is_some()
                {
                    self.compose_tools(ui, s);
                }
                self.top_buttons(ui, s);
            });
    }
    fn submit(s: &mut State, intent: Intent) {
        if intent != Intent::Copy && (s.picture_selected() || s.rich_output()) {
            return;
        }
        if intent == Intent::Paste && s.paste_review_required() {
            s.review_paste();
            return;
        }
        if let Some(key) = s.selected.ready()
            && let Err(error) = s.submit(intent, key)
        {
            s.message = Some(error.message());
        }
    }
    pub(crate) fn placed_size(&self, work_w: f32, work_h: f32) -> (f32, f32) {
        self.layout
            .expect("choose a window layout before sizing it")
            .size(work_w, work_h)
    }
    fn use_search_shelf(&self, ui: &Ui<'_>, s: &State) -> bool {
        let dark = crate::shell::dark_shelf(ui);
        #[cfg(test)]
        let dark = dark || self.search_mode;
        dark && s.screen == Screen::Cards
            && !s.demo
            && s.target_name().is_none()
            && !s.library_blocked()
    }
    fn place(&mut self, ui: &mut Ui<'_>, s: &mut State) {
        let displays = ui.monitors();
        let layout = if self.filling(s) || self.template_tag() == 42 {
            Surface::Fill
        } else if s.screen == Screen::ConfirmOnce {
            Surface::OnePaste
        } else if s.screen == Screen::Conflict {
            Surface::Conflict
        } else if s.screen == Screen::ConfirmReplace {
            Surface::ConfirmReplace
        } else if let Some(order) = self.order.as_ref().filter(|o| o.current(s)) {
            Surface::ManualOrder(order.original)
        } else if self.wants_rule_shelf(s) {
            Surface::RuleShelf
        } else if self.in_actions(s) && s.preview().is_some_and(|p| p.automatic) {
            Surface::RuleActions
        } else if self.in_actions(s) {
            Surface::Actions
        } else if self.managing_rules(s)
            || self.managing_templates(s)
            || s.in_archive() && s.screen == Screen::Cards && self.library.is_none()
        {
            Surface::Library
        } else if s.recording == Recording::Stopped
            && s.screen == Screen::Cards
            && self.library.is_none()
        {
            Surface::Stopped
        } else if self.is_first_example(s) {
            Surface::Example
        } else if s.screen == Screen::Start {
            Surface::Setup
        } else if matches!(
            s.screen,
            Screen::Settings | Screen::Clear | Screen::Recovery
        ) {
            Surface::Preferences
        } else if s.screen == Screen::Preview
            && !self.composing(s)
            && self.library.is_none()
            && s.selected_row().is_some_and(|row| !row.applied.is_empty())
        {
            Surface::HistoryPreview
        } else if !matches!(s.screen, Screen::Cards | Screen::Demo)
            || self.composing(s)
            || self.library.is_some()
        {
            Surface::Preview
        } else if self.use_search_shelf(ui, s) {
            Surface::SearchShelf
        } else {
            Surface::Shelf
        };
        if !self.screens.is_empty() {
            if displays != self.screens {
                s.display_changed();
            } else if self.layout == Some(layout) {
                return;
            }
        }
        self.layout = Some(layout);
        self.screens = displays.to_vec();
        let target = s.panel_point().and_then(|(x, y)| {
            #[cfg(target_os = "windows")]
            {
                ui.monitor_at_physical(x, y)
            }
            #[cfg(not(target_os = "windows"))]
            {
                displays.iter().find(|m| m.bounds.contains(x, y)).copied()
            }
        });
        if let Some(m) = target
            .or_else(|| ui.window_monitor())
            .or_else(|| displays.first().copied())
        {
            let r = m.work_area;
            let (w, h) = self.placed_size(r.w, r.h);
            let (ww, wh) = ui.window_size();
            self.expanding_shelf =
                layout == Surface::RuleShelf && w >= 1000. && h >= 506. && wh < 506.;
            if (w - ww).abs() >= 1. || (h - wh).abs() >= 1. {
                ui.set_window_size(w, h)
            }
            ui.set_window_position_on_monitor(
                m,
                (r.x + (r.w - w) / 2.).round(),
                (r.y + if matches!(layout, Surface::Shelf | Surface::SearchShelf)
                    || layout == Surface::RuleShelf && w >= 1000. && h >= 506.
                {
                    r.h - h - 12.
                } else {
                    (r.h - h) / 2.
                })
                .round(),
            );
        }
    }
    pub fn draw(&mut self, ui: &mut Ui<'_>, s: &mut State) {
        let screen = s.screen;
        if let Some(delay) = s.expire_visible_history() {
            ui.request_repaint_after(delay);
        }
        if s.screen != screen {
            // An expired preview changed scope. Let CPUI discard its input
            // before declaring any controls on the underlying shelf.
            return;
        }
        let scope = self.scope(s);
        self.app_icons.begin(s);
        self.pictures.begin();
        // A key queued against a placeholder must not activate the fresh
        // payload in the same frame. CPUI replays keys after Tab in later
        // layout passes. Its elapsed time stays fixed across those passes.
        if let Some((scope, id)) = self.detail_waiting.take()
            && scope == s.scope
            && s.selected.entry() == Some(id)
            && cards::detail_ready(s)
        {
            self.detail_ready_frame = Some((scope, ui.elapsed()));
        }
        if self.detail_ready_frame == Some((s.scope, ui.elapsed()))
            && s.screen == Screen::Cards
            && !self.editing
            && self.library.is_none()
            && !s.editing_copy()
        {
            ui.take_key(Key::Enter);
            ui.take_key(Key::Space);
        }
        self.draw_page(ui, s);
        if s.visible && s.screen == Screen::Cards && cards::awaiting_detail(s) {
            self.detail_waiting = s.selected.entry().map(|id| (s.scope, id));
        }
        self.pictures.finish(s.visible && self.scope(s) == scope);
    }

    fn draw_page(&mut self, ui: &mut Ui<'_>, s: &mut State) {
        if s.awaiting_card_release() && ui.pending_card_input() {
            s.cancel_panel_wait();
            self.digits = cards::Digits::default();
            ui.request_repaint();
            return;
        }
        #[cfg(target_os = "macos")]
        if ui.input().cancel {
            // A click discarded across a missed frame may have been Back.
            // Do not resume the pending handoff when the key is released.
            s.cancel_panel_wait();
        }
        // A new action can reach a layout before App::update. Retire the
        // previous copy's auto-close before a control can submit a new one.
        let input = ui.input();
        if input.pressed
            || !input.keys.is_empty()
            || !input.text.is_empty()
            || !input.shortcuts.is_empty()
            || !input.preedit.is_empty()
        {
            s.cancel_copy_dismissal();
        }
        self.place(ui, s);
        if s.library_loading() && !s.demo {
            // Never expose controls from the previous library, even for
            // one frame while mounting a different store or unlocking.
            if self.last.is_some() {
                self.clear();
                ui.clear_focus();
                s.cancel_field_paste();
            }
            ui.key("library-opening", |ui| Self::loading(ui, s));
            return;
        }
        let focused = ui.window_focused();
        if !focused
            && self.focused
            && s.can_hide()
            && !matches!(s.screen, Screen::Settings | Screen::Start)
        {
            self.hide(s);
            return;
        }
        self.focused = focused;
        if self.recorder.is_some() {
            if !focused || s.recording_key().is_none() {
                s.end_recording_key();
                self.recorder = None;
                ui.clear_focus();
                ui.request_repaint();
                return;
            }
            let (w, h) = ui.window_size();
            ui.column()
                .fill()
                .bg(WASH)
                .border(1, STROKE)
                .rounded(WINDOW_RADIUS)
                .p(if w < 540. || h < 352. { 10 } else { 18 })
                .gap(8)
                .overflow_hidden()
                .children(|ui| self.draw_recorder(ui, s, w));
            return;
        }
        let screen = s.screen;
        let archive = s.in_archive();
        let archive_tag = self.archive_tag();
        let filling = self.filling(s);
        if self.fill.is_some() && !filling {
            self.cancel_fill(ui, s);
            return;
        }
        let rules = self.managing_rules(s);
        if self.rules.is_some() && !rules {
            s.discard_simulation();
            self.rules = None;
            ui.clear_focus();
            ui.request_repaint();
            s.wake();
            return;
        }
        let templates = self.managing_templates(s);
        if self.templates.is_some() && !templates {
            self.templates = None;
            ui.clear_focus();
            ui.request_repaint();
            s.wake();
            return;
        }
        let editor = self.composing(s);
        if self.compose.is_some() && !editor {
            s.cancel_edit();
            self.cancel_compose(ui);
            s.wake();
            return;
        }
        let sheet = self.library.as_ref().map(library::Sheet::tag);
        if self.library.as_ref().is_some_and(|page| !page.current(s)) {
            self.library = None;
            self.editing = false;
            ui.clear_focus();
            ui.request_repaint();
            s.wake();
            return;
        }
        let first_example = self.is_first_example(s);
        if !first_example {
            self.first_example_scope = None;
        }
        if self.last != Some(screen) {
            self.focus_keep = screen == Screen::ConfirmReplace;
            ui.clear_focus();
            self.clearing = library::Clear::default();
            self.editing = false;
            self.field = None;
            s.cancel_field_paste();
            if !matches!(
                (self.last, screen),
                (
                    Some(Screen::Preview | Screen::ConfirmReplace | Screen::Conflict),
                    _
                )
            ) {
                self.first = 0;
            }
            self.prefs = if screen == Screen::Settings {
                let mut prefs = preferences::Draft::for_session(s);
                if let Some(tab) = self.next_pref.take() {
                    prefs.tab = tab;
                }
                prefs
            } else {
                Default::default()
            };
            self.last = Some(screen)
        }
        let actions = self.in_actions(s);
        if self.order.as_ref().is_some_and(|order| {
            !actions || filling || editor || sheet.is_some() || !order.current(s)
        }) {
            self.order = None;
            self.presented_action = None;
            ui.clear_focus();
            ui.take_key(Key::Enter);
            ui.take_key(Key::Space);
            ui.request_repaint();
            s.wake();
            return;
        }
        if !actions {
            self.action_query.clear();
            self.actions_scope = None;
        }
        // Read the exact chord before the activation guard removes modified
        // Enter. A mixed batch must never turn a bypass into a submission.
        let bypass =
            !editor && !filling && actions && self.order.is_none() && self.bypass_shortcut(ui, s);
        let (w, h) = ui.window_size();
        let reviewing = self.wants_rule_shelf(s)
            && !editor
            && sheet.is_none()
            && !filling
            && w >= 1000.
            && h >= 506.;
        let cards = matches!(screen, Screen::Cards | Screen::Demo)
            && !archive
            && !editor
            && sheet.is_none()
            && !first_example;
        self.digits.observe(ui, cards || reviewing);
        if self.template_tag() != 41 {
            activation::guard(ui);
        }

        let composing = !ui.input().preedit.is_empty();
        let ime = composing || self.preedit;
        self.preedit = composing;
        // Drain a queued cancellation before any button activation or panel
        // shortcut. Open pickers have first claim on Escape.
        if !ime
            && (!(filling || templates || rules) || ui.key_pressed(Key::Escape))
            && (screen != Screen::Settings
                || self.prefs.tab == 1
                || sheet.is_some()
                || templates
                || rules)
            && (editor
                || sheet.is_none()
                    && !matches!(screen, Screen::Start | Screen::Cards | Screen::Clear)
                || ui.key_pressed(Key::Escape))
            && ui.take_key(Key::Escape)
        {
            ui.take_key(Key::Enter);
            ui.take_key(Key::Space);
            self.escape(ui, s);
            ui.request_repaint();
            s.wake();
            return;
        }
        if cards && s.recording == Recording::Stopped {
            ui.key("stopped", |ui| self.stopped(ui, s, w, h));
            if !s.visible
                || s.in_archive()
                || s.screen != screen
                || s.recording != Recording::Stopped
            {
                ui.clear_focus();
                ui.request_repaint();
                s.wake();
            }
            return;
        }
        // While AppKit is resizing from 324pt, keep the existing card strip
        // in place. Do not flash the compact action editor or accept a click
        // on the old geometry.
        if self.wants_rule_shelf(s) && self.expanding_shelf && w >= 1000. && (h - 324.).abs() < 1. {
            ui.column()
                .fill()
                .bg(WASH)
                .border(1, WHITE)
                .rounded(WINDOW_RADIUS)
                .overflow_hidden()
                .disabled(true)
                .children(|ui| self.desktop_shelf(ui, s, w, true));
            self.presented_action = None;
            ui.request_repaint();
            return;
        }
        if reviewing {
            ui.key("active-rule-shelf", |ui| {
                self.rule_shelf(ui, s, w, ime, bypass)
            });
            if !self.wants_rule_shelf(s)
                || s.screen != screen
                || !s.visible
                || s.in_archive()
                || self.library.is_some()
                || self.composing(s)
            {
                ui.request_repaint();
                s.wake();
            }
            return;
        }
        if self.use_search_shelf(ui, s) && cards && w >= 746. && !filling && !templates && !rules {
            ui.key("dark-shelf", |ui| self.search_shelf(ui, s, w, ime));
            if !s.visible
                || s.screen != screen
                || s.in_archive()
                || self.library.is_some()
                || self.composing(s)
            {
                ui.request_repaint();
                s.wake();
            }
            return;
        }
        let short = h < 352.;
        let shelf = cards && w >= 1000.;
        let management = (rules || templates && matches!(self.template_tag(), 40 | 41))
            && management::shows_rail(w, h);
        let read = !actions
            && !s.picture_selected()
            && w >= 850.
            && h >= 440.
            && matches!(
                screen,
                Screen::Preview | Screen::ConfirmReplace | Screen::Conflict
            );
        let template_trial = templates && self.template_tag() == 42 && w >= 860. && h >= 450.;
        let full_page = filling
            || management
            || template_trial
            || sheet.is_none()
                && !editor
                && !filling
                && !rules
                && !templates
                && (read
                    || actions
                    || archive && screen == Screen::Cards
                    || (screen == Screen::Start || first_example) && w >= 900. && h >= 490.
                    || screen == Screen::Settings
                        && preferences::hotkeys::full(w, h, self.prefs.tab));
        ui.column()
            .fill()
            .p(if full_page || shelf {
                0
            } else if short {
                10
            } else if w >= 850. {
                18
            } else {
                12
            })
            .gap(if full_page || shelf {
                0
            } else if short {
                8
            } else {
                12
            })
            .bg(if full_page || screen == Screen::Start || first_example {
                WHITE
            } else {
                WASH
            })
            .border(1, if shelf { WHITE } else { STROKE })
            .rounded(WINDOW_RADIUS)
            .overflow_hidden()
            .children(|ui| {
                if filling {
                    let tag = self.fill.as_ref().unwrap().tag();
                    ui.key(("fill", tag), |ui| self.draw_fill(ui, s, w, ime));
                    return;
                }
                if management {
                    self.management(ui, s, w, ime);
                    return;
                }
                if rules {
                    ui.key(("rules", self.rules_tag()), |ui| {
                        self.draw_rules(ui, s, w, ime)
                    });
                    return;
                }
                if templates {
                    ui.key(("templates", self.template_tag()), |ui| {
                        self.draw_templates(ui, s, w, ime)
                    });
                    return;
                }
                if editor {
                    ui.key("compose", |ui| self.draw_compose(ui, s, w, ime));
                    return;
                }
                if let Some(tag) = sheet {
                    ui.key(("library", tag), |ui| self.manage_library(ui, s, w));
                    return;
                }
                ui.key(screen as u8, |ui| match screen {
                    Screen::Start => self.welcome(ui, s, w),
                    Screen::Recovery => self.recovery(ui, s),
                    Screen::Demo if first_example => {
                        ui.key("first-example", |ui| self.first_example(ui, s, w))
                    }
                    Screen::Cards if archive => ui.key(("archive", archive_tag), |ui| {
                        self.draw_archive(ui, s, w, ime)
                    }),
                    Screen::Demo | Screen::Cards if shelf => self.desktop_shelf(ui, s, w, ime),
                    Screen::Demo | Screen::Cards => self.deck(ui, s, w, ime),
                    Screen::Preview if s.picture_selected() => self.picture_preview(ui, s, w, ime),
                    Screen::Preview if actions => {
                        ui.key("actions", |ui| self.action_preview(ui, s, w, ime, bypass))
                    }
                    Screen::Preview if read => self.read_original(ui, s, w, ime),
                    Screen::Preview => self.preview(ui, s, w, ime),
                    Screen::Settings => self.settings(ui, s, w, ime),
                    Screen::Conflict | Screen::ConfirmReplace if read => {
                        self.read_conflict(ui, s, w, ime)
                    }
                    Screen::Conflict | Screen::ConfirmReplace => self.conflict(ui, s, ime),
                    Screen::ConfirmOnce => self.ask_once_page(ui, s, w, ime),
                    Screen::Clear => self.clear_history(ui, s),
                });
            });
        if !ime
            && screen == Screen::Settings
            && !templates
            && !rules
            && sheet.is_none()
            && s.screen == screen
            && s.visible
            && ui.key_pressed(Key::Escape)
        {
            self.escape(ui, s)
        }
        if self.recorder.is_some()
            || s.screen != screen
            || !s.visible
            || first_example != self.is_first_example(s)
            || editor != self.composing(s)
            || filling != self.filling(s)
            || archive != s.in_archive()
            || archive_tag != self.archive_tag()
            || rules != self.managing_rules(s)
            || templates != self.managing_templates(s)
            || actions != self.in_actions(s)
            || sheet != self.library.as_ref().map(library::Sheet::tag)
        {
            ui.request_repaint();
            s.wake()
        }
    }
}

#[cfg(test)]
mod geometry {
    use super::Surface;

    #[test]
    fn only_the_shelf_spans_the_display_and_the_work_area_limits_all_windows() {
        for w in [800., 1344., 1920., 2560., 3440.] {
            assert_eq!(Surface::Shelf.size(w, 1080.), (w - 32., 324.));
            assert_eq!(
                Surface::Actions.size(w, 1080.),
                ((w - 32.).min(1146.), 586.)
            );
            assert_eq!(
                Surface::Library.size(w, 1080.),
                ((w - 32.).min(1244.), 627.)
            );
        }
        assert_eq!(Surface::Setup.size(800., 552.), (768., 528.));
        assert_eq!(Surface::Shelf.size(392., 460.), (360., 360.));
    }
}
