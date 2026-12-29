//! The panel registers Enter and Space as unclaimed shortcuts. A focused button
//! must get the event exclusively, including when the handler clears focus.
#[path = "../native/ui/activation.rs"]
mod activation;
use cpui::{App, Context, Key, Offscreen, Shortcut, Theme, Ui};

#[derive(Default)]
struct Actions {
    set_focus: bool,
    button_count: usize,
    panel_count: usize,
}

impl App for Actions {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        activation::guard(ui);
        let previous = ui.button("上一条").response();
        if self.set_focus {
            ui.focus(&previous);
            self.set_focus = false;
        }
        if previous.clicked() {
            self.button_count += 1;
            ui.clear_focus();
        }
        if ui.key_pressed(Key::Enter) || ui.key_pressed(Key::Space) {
            self.panel_count += 1;
        }
    }
}

#[test]
fn activating_navigation_must_not_also_activate_a_paste() {
    cpui::enable_input_isolation();
    for key in [Key::Enter, Key::Space] {
        let mut ctx = Context::new(Theme::light());
        let mut target = Offscreen::new(350., 140., 1.).unwrap();
        let mut actions = Actions {
            set_focus: true,
            ..Default::default()
        };
        ctx.frame(&mut target, &mut actions);
        ctx.input.push_key(key);
        ctx.frame(&mut target, &mut actions);
        assert_eq!(actions.button_count, 1);
        assert_eq!(actions.panel_count, 0);
        ctx.input.push_key(key);
        ctx.frame(&mut target, &mut actions);
        assert_eq!(actions.button_count, 1);
        assert_eq!(actions.panel_count, 1);
    }
}

#[test]
fn modified_enter_never_confirms_a_button_or_a_paste() {
    cpui::enable_input_isolation();
    let enter = Shortcut::new(Key::Enter);
    for focused in [true, false] {
        let mut ctx = Context::new(Theme::light());
        let mut target = Offscreen::new(350., 140., 1.).unwrap();
        let mut actions = Actions {
            set_focus: focused,
            ..Default::default()
        };
        ctx.frame(&mut target, &mut actions);
        for key in [
            enter.shift(),
            enter.ctrl(),
            enter.alt(),
            Shortcut::command(Key::Enter),
        ] {
            ctx.input.push_shortcut(key);
            ctx.frame(&mut target, &mut actions);
            assert_eq!((actions.button_count, actions.panel_count), (0, 0));
        }
        ctx.input.push_shortcut(enter);
        ctx.frame(&mut target, &mut actions);
        assert_eq!(actions.button_count, usize::from(focused));
        assert_eq!(actions.panel_count, usize::from(!focused));
    }
}

#[test]
fn modified_enter_cannot_replay_as_a_plain_press_after_tab() {
    cpui::enable_input_isolation();
    let enter = Shortcut::new(Key::Enter);
    for batch in [
        &[enter.shift()][..],
        &[enter.ctrl()],
        &[enter.alt()],
        &[Shortcut::command(Key::Enter)],
        &[enter, enter.shift()],
        &[enter.shift(), enter],
    ] {
        let mut ctx = Context::new(Theme::light());
        let mut target = Offscreen::new(350., 140., 1.).unwrap();
        let mut actions = Actions::default();
        ctx.frame(&mut target, &mut actions);

        // CPUI splits a batch after Tab so the next key reaches the new focus.
        ctx.input.push_shortcut(Shortcut::new(Key::Tab));
        for &key in batch {
            ctx.input.push_shortcut(key);
        }
        ctx.frame(&mut target, &mut actions);
        assert_eq!((actions.button_count, actions.panel_count), (0, 0));

        // Tab must still have moved focus. Only this fresh press may activate.
        ctx.input.push_shortcut(enter);
        ctx.frame(&mut target, &mut actions);
        assert_eq!((actions.button_count, actions.panel_count), (1, 0));
    }
}

#[test]
fn split_batches_preserve_committed_text_and_plain_return() {
    #[derive(Default)]
    struct Search {
        query: String,
        submissions: usize,
    }
    impl App for Search {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            activation::guard(ui);
            if ui.text_input(&mut self.query).response().submitted() {
                self.submissions += 1;
            }
        }
    }
    cpui::enable_input_isolation();
    let mut ctx = Context::new(Theme::light());
    let mut target = Offscreen::new(350., 140., 1.).unwrap();
    let mut search = Search::default();
    ctx.frame(&mut target, &mut search);
    let tab = Shortcut::new(Key::Tab);
    let enter = Shortcut::new(Key::Enter);
    ctx.input.push_shortcut(tab);
    ctx.input.push_shortcut(enter.ctrl());
    ctx.input.text.push_str("合成输入🧪");
    ctx.frame(&mut target, &mut search);
    assert_eq!(search.query, "合成输入🧪");
    assert_eq!(search.submissions, 0);

    // Text after an editing key splits the input even with no focus change.
    ctx.input.push_key(Key::Backspace);
    ctx.input.text.push_str("追加");
    ctx.input.push_shortcut(enter.shift());
    ctx.frame(&mut target, &mut search);
    assert_eq!(search.query, "合成输入追加");
    assert_eq!(search.submissions, 0);

    let mut ctx = Context::new(Theme::light());
    let mut actions = Actions::default();
    ctx.frame(&mut target, &mut actions);
    ctx.input.push_shortcut(tab);
    ctx.input.push_shortcut(enter);
    ctx.frame(&mut target, &mut actions);
    assert_eq!((actions.button_count, actions.panel_count), (1, 0));
}
