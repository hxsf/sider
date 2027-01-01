//! M0 T01/T02/T08: exercise real CPUI frames, with no live clipboard or OS permissions.
use cpui::{
    App, Bitmap, ClipboardImage, Context, Key, Offscreen, Shortcut, Theme, Ui,
    accesskit::{Action, ActionData, ActionRequest, NodeId, Role, TreeId},
    enable_input_isolation, isolation_stats,
};

const MARKER: &str = "synthetic-8361";

// The driver feature is a dev-dependency on these two desktop platforms.
#[cfg(any(target_os = "macos", windows))]
mod digits {
    use super::*;

    #[derive(Default)]
    struct Panel {
        scope: u64,
        seen: Vec<u8>,
        selected: usize,
        recording: bool,
        recorded: usize,
        miss: bool,
        focus: bool,
        unfocus: bool,
        owns_focus: bool,
        pending_passes: usize,
        layouts: usize,
    }
    impl App for Panel {
        fn private_scope(&self, _: cpui::Window) -> u64 {
            self.scope
        }
        fn skip_test_frame(&mut self) -> bool {
            std::mem::take(&mut self.miss)
        }
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.layouts += 1;
            self.pending_passes += usize::from(ui.pending_card_input());
            if self.recording
                && let Some((_, _, keys)) = ui.record_shortcut()
            {
                self.recorded += keys.len();
            }
            if let Some(n) = ui.input().confirmed_digit() {
                assert!(ui.pending_card_input() && ui.panel_shortcut_focus());
                assert!(ui.shortcut_pressed(Shortcut::command(char::from(b'0' + n))));
                self.seen.push(n);
            }
            if ui.shortcut_pressed(Shortcut::command('1')) {
                self.selected += 1;
            }
            let target = ui.button("select").response();
            if std::mem::take(&mut self.focus) {
                ui.focus(&target);
            }
            if std::mem::take(&mut self.unfocus) {
                ui.clear_focus();
            }
            self.owns_focus = ui.panel_shortcut_focus();
        }
    }
    fn fixture() -> (Context, Offscreen, Panel) {
        enable_input_isolation();
        let mut ctx = Context::new(Theme::light());
        let mut target = Offscreen::new(400., 140., 1.).unwrap();
        let mut app = Panel::default();
        frame(&mut ctx, &mut target, &mut app);
        (ctx, target, app)
    }

    #[test]
    fn selection_shortcuts_are_not_evidence_and_layout_replays_never_duplicate_it() {
        let (mut ctx, mut target, mut app) = fixture();
        ctx.input.push_shortcut(Shortcut::command('1'));
        frame(&mut ctx, &mut target, &mut app);
        assert!(app.seen.is_empty() && app.selected == 1);
        app.focus = true;
        app.layouts = 0;
        app.pending_passes = 0;
        ctx.input.push_test_digit(1);
        assert!(ctx.pending_card_input());
        assert!(ctx.input.confirmed_digit().is_none());
        frame(&mut ctx, &mut target, &mut app);
        assert!(app.layouts >= 2);
        assert_eq!(app.seen, [1]);
        assert_eq!(app.selected, 2);
        assert!(!ctx.pending_card_input() && ctx.input.confirmed_digit().is_none());
        assert_eq!(app.pending_passes, 1);
        assert!(!app.owns_focus);
        ctx.input.push_test_digit(2);
        frame(&mut ctx, &mut target, &mut app);
        assert_eq!(app.seen, [1]);
        app.unfocus = true;
        frame(&mut ctx, &mut target, &mut app);
        assert!(app.owns_focus);
        for n in 2..=9 {
            ctx.input.push_test_digit(n);
            frame(&mut ctx, &mut target, &mut app);
        }
        assert_eq!(app.seen, [1, 2, 3, 4, 5, 6, 7, 8, 9]);
    }

    #[test]
    fn assistive_focus_blocks_confirmation_until_the_panel_regains_its_keys() {
        let (mut ctx, mut target, mut app) = fixture();
        let id = ctx
            .accessibility()
            .nodes
            .into_iter()
            .find(|(_, n)| n.role() == Role::Button)
            .unwrap()
            .0;
        assert!(ctx.accessibility_action(ActionRequest {
            action: Action::Focus,
            target_tree: TreeId::ROOT,
            target_node: id,
            data: None
        }));
        frame(&mut ctx, &mut target, &mut app);
        assert_eq!(ctx.accessibility().focus, id);
        ctx.input.push_test_digit(2);
        frame(&mut ctx, &mut target, &mut app);
        assert!(app.seen.is_empty() && !app.owns_focus);
        app.unfocus = true;
        frame(&mut ctx, &mut target, &mut app);
        ctx.input.push_test_digit(2);
        frame(&mut ctx, &mut target, &mut app);
        assert_eq!(app.seen, [2]);
    }

    #[test]
    fn a_missed_unfocused_resized_or_replaced_page_must_first_present_again() {
        let (mut ctx, mut target, mut app) = fixture();
        ctx.reset_private_state();
        ctx.input.push_test_digit(1);
        frame(&mut ctx, &mut target, &mut app);
        ctx.input.push_test_digit(2);
        app.scope += 1;
        frame(&mut ctx, &mut target, &mut app);
        ctx.input.push_test_digit(3);
        ctx.set_window_focused(false);
        ctx.set_window_focused(true);
        frame(&mut ctx, &mut target, &mut app);
        ctx.input.push_test_digit(4);
        target = Offscreen::new(450., 140., 1.).unwrap();
        frame(&mut ctx, &mut target, &mut app);
        app.miss = true;
        assert!(!ctx.frame(&mut target, &mut app).drawn);
        ctx.input.push_test_digit(5);
        frame(&mut ctx, &mut target, &mut app);
        assert!(app.seen.is_empty());
        ctx.input.push_test_digit(6);
        frame(&mut ctx, &mut target, &mut app);
        assert_eq!(app.seen, [6]);
    }

    #[test]
    fn mixed_and_composing_or_recording_keys_never_gain_evidence() {
        for case in 0..13 {
            let (mut ctx, mut target, mut app) = fixture();
            if case == 0 {
                ctx.input.preedit.push('候');
                frame(&mut ctx, &mut target, &mut app);
                ctx.input.preedit.clear();
            }
            ctx.input.push_test_digit(1);
            match case {
                0 => (),
                1 => ctx.input.preedit.push('候'),
                2 => ctx.input.text.push('文'),
                3 => ctx.input.push_test_digit(1),
                4 => ctx.input.push_key(Key::Tab),
                5 => ctx.input.push_shortcut(Shortcut::command('v')),
                6 => ctx.input.push_primary_press(),
                7 => ctx.input.touch = true,
                8 => ctx.input.scroll = 1.,
                9 => ctx.input.cancel = true,
                10 => ctx.input.shift = true,
                11 => {
                    let id = ctx
                        .accessibility()
                        .nodes
                        .into_iter()
                        .find(|(_, n)| n.role() == Role::Button)
                        .unwrap()
                        .0;
                    assert!(ctx.accessibility_action(ActionRequest {
                        action: Action::Click,
                        target_tree: TreeId::ROOT,
                        target_node: id,
                        data: None
                    }));
                }
                _ => app.recording = true,
            }
            frame(&mut ctx, &mut target, &mut app);
            assert!(app.seen.is_empty(), "case {case}");
        }
        let (mut ctx, mut target, mut app) = fixture();
        app.recording = true;
        frame(&mut ctx, &mut target, &mut app);
        ctx.input.push_test_digit(1);
        frame(&mut ctx, &mut target, &mut app);
        assert_eq!(app.recorded, 1);
        assert!(app.seen.is_empty() && app.selected == 0);
    }
}

#[derive(Default)]
struct Field {
    value: String,
    focus: bool,
    pasted: bool,
    scope: u64,
    font_revision: Option<u64>,
}

impl App for Field {
    fn private_scope(&self, _: cpui::Window) -> u64 {
        self.scope
    }

    fn ui(&mut self, ui: &mut Ui<'_>) {
        assert_eq!(ui.monitor_at_physical(0., 0.), None);
        // Offscreen shortcuts are app events, never native paste grants.
        assert!(!ui.take_isolated_paste());
        let revision = ui.font_system().revision();
        assert_eq!(*self.font_revision.get_or_insert(revision), revision);
        let field = ui.text_input(&mut self.value).response();
        if self.focus {
            self.focus = false;
            ui.focus(&field);
        }
        self.pasted |= field.pasted();
    }
}

fn frame(ctx: &mut Context, target: &mut Offscreen, app: &mut impl App) {
    let output = ctx.frame(target, app);
    assert!(output.clipboard.is_none());
    assert!(output.clipboard_image.is_none());
    let counters = isolation_stats();
    assert_eq!(counters.system_reads, 0);
    assert_eq!(counters.system_writes, 0);
}

fn field() -> (Context, Offscreen, Field) {
    enable_input_isolation();
    let mut ctx = Context::new(Theme::light());
    let mut target = Offscreen::new(400.0, 280.0, 1.0).unwrap();
    let mut app = Field {
        focus: true,
        ..Field::default()
    };
    frame(&mut ctx, &mut target, &mut app);
    ctx.input.text.push_str(MARKER);
    frame(&mut ctx, &mut target, &mut app);
    assert_eq!(app.value, MARKER);
    (ctx, target, app)
}

#[test]
fn blocked_shortcuts_and_raw_cut_never_delete_the_selection() {
    let (mut ctx, mut target, mut app) = field();
    ctx.input.push_shortcut(Shortcut::command('a'));
    frame(&mut ctx, &mut target, &mut app);
    let before = isolation_stats();
    for shortcut in [
        Shortcut::command('v'),
        Shortcut::command('c'),
        Shortcut::command('x'),
        #[cfg(not(target_vendor = "apple"))]
        Shortcut::new(Key::Insert).shift(),
        #[cfg(not(target_vendor = "apple"))]
        Shortcut::new(Key::Insert).ctrl(),
        #[cfg(not(target_vendor = "apple"))]
        Shortcut::new(Key::Delete).shift(),
    ] {
        ctx.input.push_shortcut(shortcut);
        assert!(ctx.input.keys.is_empty());
        assert!(ctx.input.shortcuts.is_empty());
        frame(&mut ctx, &mut target, &mut app);
        assert_eq!(app.value, MARKER);
        assert!(!app.pasted);
    }
    for key in [Key::Copy, Key::Cut] {
        ctx.input.push_key(key);
        frame(&mut ctx, &mut target, &mut app);
        assert_eq!(app.value, MARKER);
    }
    let after = isolation_stats();
    assert!(after.blocked_reads > before.blocked_reads);
    assert!(after.blocked_writes >= before.blocked_writes + 4);

    // A local keystroke still replaces the selection, and undo still works in this session.
    ctx.input.text.push_str("你好");
    frame(&mut ctx, &mut target, &mut app);
    assert_eq!(app.value, "你好");
    ctx.input.push_shortcut(Shortcut::command('z'));
    frame(&mut ctx, &mut target, &mut app);
    assert_eq!(app.value, MARKER);
}

#[test]
fn ui_clipboard_calls_are_inert_even_with_an_optimistic_same_frame_read() {
    struct Attempts;
    impl App for Attempts {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            assert!(!ui.take_isolated_paste());
            ui.copy_text(MARKER);
            assert!(ui.clipboard_text().is_none());
            let pixel = Bitmap::from_rgba(1, 1, vec![1, 2, 3, 255]).unwrap();
            ui.copy_image(ClipboardImage::from_bitmap(&pixel).unwrap());
            assert!(ui.clipboard_image().is_none());
            assert!(!ui.take_isolated_paste());
        }
    }

    enable_input_isolation();
    let before = isolation_stats();
    let mut ctx = Context::new(Theme::light());
    let mut output = Offscreen::new(200.0, 120.0, 1.0).unwrap();
    frame(&mut ctx, &mut output, &mut Attempts);
    let after = isolation_stats();
    assert!(after.blocked_reads >= before.blocked_reads + 2);
    assert!(after.blocked_writes >= before.blocked_writes + 2);
}

#[test]
fn right_click_menu_disallows_system_actions() {
    let (mut ctx, mut target, mut app) = field();
    ctx.input.push_key(Key::SelectAll);
    frame(&mut ctx, &mut target, &mut app);
    ctx.input.pointer = Some((16.0, 14.0));
    ctx.input.secondary = true;
    frame(&mut ctx, &mut target, &mut app);
    frame(&mut ctx, &mut target, &mut app);
    let tree = ctx.accessibility();
    for label in ["Cut", "Copy", "Paste"] {
        let (_, node) = tree
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some(label))
            .unwrap_or_else(|| panic!("{label} missing from input menu"));
        assert!(node.is_disabled(), "{label} was enabled");
    }
    assert_eq!(app.value, MARKER);
}

fn input_node(ctx: &Context) -> NodeId {
    ctx.accessibility()
        .nodes
        .into_iter()
        .find(|(_, node)| node.role() == Role::TextInput)
        .unwrap()
        .0
}

#[derive(Default)]
struct Search {
    query: String,
    keys: Vec<Key>,
    submitted: bool,
    number: u64,
    dialog: bool,
    disabled: bool,
}

impl App for Search {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        if std::mem::take(&mut self.dialog) {
            ui.open_dialog("overlay");
        }
        ui.key(self.number, |ui| {
            let field = ui
                .text_input(&mut self.query)
                .icon(cpui::IconName::Search)
                .clearable()
                .type_to_search_ime()
                .disabled(self.disabled)
                .response();
            self.submitted |= field.submitted();
        });
        ui.button("Preview");
        for key in [Key::Left, Key::Right, Key::Space, Key::Enter] {
            if ui.key_pressed(key) {
                self.keys.push(key);
            }
        }
        ui.dialog("overlay").children(|ui| {
            ui.button("Dismiss");
        });
    }
}

fn idle_search() -> (Context, Offscreen, Search) {
    enable_input_isolation();
    let mut ctx = Context::new(Theme::light());
    let mut surface = Offscreen::new(400., 280., 1.).unwrap();
    let mut app = Search::default();
    let output = ctx.frame(&mut surface, &mut app);
    assert_eq!(output.ime, cfg!(target_os = "macos"));
    assert_eq!(output.ime_area.is_some(), cfg!(target_os = "macos"));
    assert_ne!(ctx.accessibility().focus, input_node(&ctx));
    (ctx, surface, app)
}

#[test]
fn preparing_search_preserves_panel_keys_and_the_regular_tab_order() {
    let (mut ctx, mut surface, mut app) = idle_search();
    for key in [Key::Left, Key::Right, Key::Space, Key::Enter] {
        ctx.input.push_shortcut(Shortcut::new(key));
        frame(&mut ctx, &mut surface, &mut app);
        assert_eq!(app.keys.pop(), Some(key));
        assert!(app.query.is_empty() && !app.submitted);
        assert_ne!(ctx.accessibility().focus, input_node(&ctx));
    }
    ctx.input.push_key(Key::Tab);
    frame(&mut ctx, &mut surface, &mut app);
    assert_eq!(ctx.accessibility().focus, input_node(&ctx));
    ctx.input.push_key(Key::Tab);
    let output = ctx.frame(&mut surface, &mut app);
    let button = ctx.accessibility().focus;
    assert_ne!(button, input_node(&ctx));
    assert!(!output.ime);
    ctx.input.preedit.push_str("bei");
    frame(&mut ctx, &mut surface, &mut app);
    assert_eq!(ctx.accessibility().focus, button);
}

#[cfg(target_os = "macos")]
#[test]
fn the_first_search_preedit_takes_focus_but_only_the_commit_edits_the_query() {
    let (mut ctx, mut surface, mut app) = idle_search();
    let field = input_node(&ctx);
    ctx.input.preedit.push('b');
    frame(&mut ctx, &mut surface, &mut app);
    assert_eq!(ctx.accessibility().focus, field);
    assert!(app.query.is_empty());
    ctx.input.preedit.clear();
    frame(&mut ctx, &mut surface, &mut app);
    assert!(app.query.is_empty() && !app.submitted);
    ctx.input.preedit.push_str("beifen");
    frame(&mut ctx, &mut surface, &mut app);
    ctx.input.preedit.clear();
    ctx.input.text.push_str("备份");
    ctx.input.push_key(Key::Enter);
    frame(&mut ctx, &mut surface, &mut app);
    assert!(app.query == "备份" && !app.submitted && app.keys.is_empty());
    ctx.input.push_key(Key::Enter);
    frame(&mut ctx, &mut surface, &mut app);
    assert!(app.submitted);
    ctx.input.push_shortcut(Shortcut::new(Key::Space));
    frame(&mut ctx, &mut surface, &mut app);
    assert!(app.query == "备份 " && app.keys.is_empty());
}

#[cfg(target_os = "macos")]
#[test]
fn a_search_click_followed_by_the_first_preedit_in_one_frame_preserves_that_preedit() {
    let (mut ctx, mut surface, mut app) = idle_search();
    let field = input_node(&ctx);
    let bounds = ctx
        .accessibility()
        .nodes
        .into_iter()
        .find(|(id, _)| *id == field)
        .unwrap()
        .1
        .bounds()
        .unwrap();
    ctx.input.pointer = Some((
        ((bounds.x0 + bounds.x1) / 2.) as f32,
        ((bounds.y0 + bounds.y1) / 2.) as f32,
    ));
    ctx.input.push_primary_press();
    // The input method starts *after* the mouse was pressed, before redraw.
    ctx.input.preedit.push('h');
    ctx.input.preedit_cursor = Some((1, 1));
    frame(&mut ctx, &mut surface, &mut app);
    assert_eq!(ctx.accessibility().focus, field);
    assert!(!app.submitted && app.query.is_empty());
    assert!(
        !ctx.input.preedit.is_empty(),
        "new composition was discarded"
    );
    assert_eq!(ctx.input.preedit_cursor, Some((1, 1)));
    ctx.input.down = false;
    ctx.input.released = true;
    frame(&mut ctx, &mut surface, &mut app);
    assert!(ctx.input.preedit == "h");
    // Reversed order, also without an intermediate redraw: abandon an
    // existing composition when moving the caret in this very same field.
    ctx.input.preedit.push_str("ui");
    ctx.input.preedit_cursor = Some((3, 3));
    ctx.input.push_primary_press();
    frame(&mut ctx, &mut surface, &mut app);
    assert!(ctx.input.preedit.is_empty() && ctx.input.preedit_cursor.is_none());
    assert!(app.query.is_empty() && !app.submitted);
    ctx.input.down = false;
    ctx.input.released = true;
    frame(&mut ctx, &mut surface, &mut app);

    // The release may arrive before the same redraw as well.
    ctx.input.push_primary_press();
    ctx.input.down = false;
    ctx.input.released = true;
    ctx.input.preedit.push_str("bei");
    frame(&mut ctx, &mut surface, &mut app);
    assert!(ctx.input.preedit == "bei" && app.query.is_empty());
    ctx.input.preedit.clear();
    ctx.input.text.push('备');
    ctx.input.push_key(Key::Enter);
    frame(&mut ctx, &mut surface, &mut app);
    assert!(app.query == "备" && !app.submitted && app.keys.is_empty());
}

#[cfg(target_os = "macos")]
#[test]
fn a_replaced_search_or_dialog_cannot_take_another_targets_preedit() {
    let (mut ctx, mut surface, mut app) = idle_search();
    app.number += 1;
    ctx.input.preedit.push_str("bei");
    let output = ctx.frame(&mut surface, &mut app);
    assert!(!output.ime && app.query.is_empty());
    assert_ne!(ctx.accessibility().focus, input_node(&ctx));
    ctx.input.preedit.clear();
    app.disabled = true;
    assert!(!ctx.frame(&mut surface, &mut app).ime);
    app.disabled = false;
    assert!(ctx.frame(&mut surface, &mut app).ime);
    app.dialog = true;
    assert!(!ctx.frame(&mut surface, &mut app).ime);
    ctx.input.preedit.push_str("bei");
    assert!(!ctx.frame(&mut surface, &mut app).ime);
    ctx.reset_private_state();
    surface.invalidate();
    assert!(ctx.input.preedit.is_empty());
    assert!(ctx.frame(&mut surface, &mut app).ime);
    assert!(app.query.is_empty());
}

fn replace_value(node: NodeId) -> ActionRequest {
    ActionRequest {
        action: Action::SetValue,
        target_tree: TreeId::ROOT,
        target_node: node,
        data: Some(ActionData::Value(MARKER.into())),
    }
}

#[test]
fn private_reset_rejects_queued_and_late_accessibility_actions() {
    let (mut ctx, mut target, mut app) = field();
    let old = input_node(&ctx);
    assert!(ctx.accessibility_action(replace_value(old)));
    ctx.input.preedit.push_str("候选");
    ctx.input.text.push_str("pending");
    ctx.input.push_key(Key::Undo);
    ctx.set_zoom(1.25);
    let before = isolation_stats();
    app.value.clear();
    app.focus = true;
    ctx.reset_private_state();
    assert_eq!(ctx.zoom(), 1.25);
    assert!(ctx.input.text.is_empty() && ctx.input.preedit.is_empty() && ctx.input.keys.is_empty());
    let tree = ctx.accessibility();
    assert_eq!(tree.nodes.len(), 1);
    assert_eq!(tree.nodes[0].1.role(), Role::Window);
    assert!(!ctx.accessibility_action(replace_value(old)));
    target.invalidate();
    frame(&mut ctx, &mut target, &mut app);
    assert_ne!(input_node(&ctx), old);
    assert!(!ctx.accessibility_action(replace_value(old)));
    ctx.input.push_key(Key::Undo);
    frame(&mut ctx, &mut target, &mut app);
    assert!(app.value.is_empty());
    assert!(isolation_stats().resets > before.resets);
}

#[test]
fn switching_screens_rejects_previous_actions_even_for_the_same_widget() {
    let (mut ctx, mut target, mut app) = field();
    let initial = input_node(&ctx);
    ctx.input.push_key(Key::SelectAll);
    frame(&mut ctx, &mut target, &mut app);
    ctx.input.text.push_str("locally typed");
    frame(&mut ctx, &mut target, &mut app);
    assert_eq!(app.value, "locally typed");
    assert_eq!(
        initial,
        input_node(&ctx),
        "typing unexpectedly reset the scope"
    );
    assert!(ctx.accessibility_action(replace_value(initial)));

    for scope in [1, 0, 1, 0] {
        let previous = input_node(&ctx);
        app.scope = scope;
        app.value = String::new();
        app.focus = true;
        ctx.input.text.push_str("delayed");
        ctx.input.preedit.push_str("候选");
        ctx.input.push_key(Key::Undo);
        frame(&mut ctx, &mut target, &mut app);
        assert_ne!(previous, input_node(&ctx));
        assert!(app.value.is_empty() && ctx.input.preedit.is_empty());
        assert!(!ctx.accessibility_action(replace_value(initial)));
        ctx.input.push_key(Key::Undo);
        frame(&mut ctx, &mut target, &mut app);
        assert!(app.value.is_empty());
        ctx.input.text.push_str("新页面");
        frame(&mut ctx, &mut target, &mut app);
        assert_eq!(app.value, "新页面");
    }
}

#[test]
fn privacy_boundaries_repaint_all_rotated_buffers() {
    struct Page(bool);
    impl App for Page {
        fn private_scope(&self, _: cpui::Window) -> u64 {
            u64::from(self.0)
        }
        fn ui(&mut self, ui: &mut Ui<'_>) {
            if self.0 {
                ui.text("合成样本 abc العربية mixed");
            }
        }
    }
    enable_input_isolation();
    let mut ctx = Context::new(Theme::light());
    let mut target = Offscreen::new(360., 160., 1.).unwrap().with_buffers(3);
    frame(&mut ctx, &mut target, &mut Page(false));
    let blank = target.snapshot().pixels.clone();
    for _ in 0..6 {
        frame(&mut ctx, &mut target, &mut Page(true));
        assert!(target.snapshot().pixels != blank);
        frame(&mut ctx, &mut target, &mut Page(false));
        assert!(
            target.snapshot().pixels == blank,
            "stale pixels returned on a fresh page"
        );
        assert_eq!(ctx.accessibility().nodes.len(), 1);
    }
}

#[test]
fn screen_changes_during_a_pass_settle_before_paint() {
    struct Page {
        old: bool,
        leave: bool,
    }
    impl App for Page {
        fn private_scope(&self, _: cpui::Window) -> u64 {
            u64::from(self.old)
        }
        fn ui(&mut self, ui: &mut Ui<'_>) {
            if self.old {
                ui.text(MARKER);
                if self.leave {
                    self.old = false
                }
            }
        }
    }
    enable_input_isolation();
    let mut ctx = Context::new(Theme::light());
    let mut target = Offscreen::new(320., 140., 1.).unwrap();
    let mut app = Page {
        old: true,
        leave: false,
    };
    frame(&mut ctx, &mut target, &mut app);
    let old = target.snapshot().pixels.clone();
    app.leave = true;
    frame(&mut ctx, &mut target, &mut app);
    assert_eq!(ctx.accessibility().nodes.len(), 1);
    assert!(target.snapshot().pixels != old);
}

#[test]
fn held_press_cannot_activate_replacement_or_next_page() {
    #[derive(Default)]
    struct Choice {
        revision: u64,
        page: u64,
        clicks: usize,
    }
    impl App for Choice {
        fn private_scope(&self, _: cpui::Window) -> u64 {
            self.page
        }
        fn ui(&mut self, ui: &mut Ui<'_>) {
            if ui.key(self.revision, |ui| ui.button("Copy").clicked()) {
                self.clicks += 1
            }
        }
    }
    enable_input_isolation();
    let mut ctx = Context::new(Theme::light());
    let mut target = Offscreen::new(320., 140., 1.).unwrap();
    let mut app = Choice::default();
    frame(&mut ctx, &mut target, &mut app);
    for (revision, page, expected) in [(1, 0, 0), (1, 1, 0), (1, 1, 1)] {
        ctx.input.pointer = Some((10., 10.));
        ctx.input.pressed = true;
        ctx.input.down = true;
        frame(&mut ctx, &mut target, &mut app);
        app.revision = revision;
        app.page = page;
        ctx.input.down = false;
        ctx.input.released = true;
        frame(&mut ctx, &mut target, &mut app);
        assert_eq!(app.clicks, expected);
    }
}
