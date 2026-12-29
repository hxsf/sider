//! M0 T01/T02/T08: exercise real CPUI frames, with no live clipboard or OS permissions.
use cpui::{
    App, Bitmap, ClipboardImage, Context, Key, Offscreen, Shortcut, Theme, Ui,
    accesskit::{Action, ActionData, ActionRequest, NodeId, Role, TreeId},
    enable_input_isolation, isolation_stats,
};

const MARKER: &str = "synthetic-8361";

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
