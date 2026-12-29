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
