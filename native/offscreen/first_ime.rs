//! T10/T11. Drive the real card panel with an in-memory board. These checks
//! cover routing of preedit and committed text, not the OS candidate window.
use super::*;

const FIELD: &str = "搜索文字或来源";

fn opened(width: f32) -> Fixture {
    let mut f = Fixture::new(width, if width < 700. { 360. } else { 324. });
    f.click("开启本次记录");
    f.wait(Session::primed);
    f.shell.session.as_mut().unwrap().set_send(true);
    f.wait(Session::primed);
    f.toggle();
    for value in ["备份，行程资料", "项目交接", "周会笔记"] {
        f.publish(value);
    }
    f.toggle();
    f.frame();
    assert!(f.state().target_available() && f.state().anchor_ready());
    assert_eq!(f.state().selected.entry(), Some(f.state().matching()[0]));
    assert_ne!(
        f.ctx.accessibility().focus,
        f.control(Role::TextInput, FIELD)
    );
    f
}

fn untouched(f: &Fixture) {
    assert!(f.state().visible && !f.state().busy());
    assert_eq!(f.state().screen, Screen::Cards);
    assert_eq!(f.state().stats(), (3, 0, 0));
    assert_eq!((f.state().verified_writes(), f.state().sent_count), (0, 0));
    assert_eq!(f.board.0.lock().unwrap().generation, 4);
}

fn search_focus(f: &Fixture) {
    assert_eq!(
        f.ctx.accessibility().focus,
        f.control(Role::TextInput, FIELD)
    );
}

fn armed(f: &mut Fixture) {
    let out = f.ctx.frame(&mut f.surface, &mut f.shell);
    assert!(out.clipboard.is_none() && out.clipboard_image.is_none());
    assert!(out.ime);
    let area = out.ime_area.expect("candidate anchor");
    let input = f.control(Role::TextInput, FIELD);
    let tree = f.ctx.accessibility();
    let rect = tree
        .nodes
        .iter()
        .find(|(id, _)| *id == input)
        .unwrap()
        .1
        .bounds()
        .unwrap();
    assert!(
        area.h > 0.
            && f64::from(area.x) >= rect.x0
            && f64::from(area.x) <= rect.x1
            && f64::from(area.y) >= rect.y0
            && f64::from(area.y + area.h) <= rect.y1,
        "IME anchor {area:?} outside {rect:?}"
    );
}

fn start(f: &mut Fixture) {
    let selected = f.state().selected.ready();
    let input = f.control(Role::TextInput, FIELD);
    if cfg!(target_os = "macos") {
        armed(f);
        assert_ne!(f.ctx.accessibility().focus, input);
    } else {
        f.ctx.input.push_shortcut(Shortcut::command('f'));
        f.frame();
        search_focus(f);
    }
    for syllable in ["b", "bei", "beifen"] {
        f.ctx.input.preedit = syllable.into();
        f.frame();
        search_focus(f);
        armed(f);
        assert!(!f.state().searching() && f.state().query.is_empty());
        assert_eq!(f.state().selected.ready(), selected);
    }
    untouched(f);
}

#[test]
fn first_syllable_and_selection_keys_belong_to_the_search_field() {
    for (width, key) in [
        (1280., None),
        (768., Some(InputKey::Space)),
        (360., Some(InputKey::Enter)),
    ] {
        let mut f = opened(width);
        let result = f.state().matching()[2];
        start(&mut f);
        f.ctx.input.preedit.clear();
        // A consumed candidate key carries no additional text. Keep its
        // shortcut and key for the panel, and only the IME's actual commit.
        if let Some(key) = key {
            f.ctx.input.keys.push(key);
            f.ctx.input.shortcuts.push(Shortcut::new(key));
        } else {
            f.ctx.input.push_shortcut(Shortcut::new('1'));
        }
        f.ctx.input.text.push_str("备份");
        f.frame();
        assert_eq!(f.state().query, "备份");
        f.wait(|s| !s.searching());
        search_focus(&f);
        assert_eq!(f.state().matching(), &[result]);
        assert!(f.state().selected.ready().is_none());
        untouched(&f);
        f.key(InputKey::Enter);
        assert_eq!(f.state().selected.entry(), Some(result));
        assert_ne!(
            f.ctx.accessibility().focus,
            f.control(Role::TextInput, FIELD)
        );
        untouched(&f);
    }
}

#[test]
fn cancelling_a_candidate_keeps_the_card_and_hiding_drops_composition() {
    let mut f = opened(768.);
    f.key(InputKey::Right);
    let original = f.state().selected.ready();
    start(&mut f);
    f.key(InputKey::Right);
    f.ctx.input.push_shortcut(Shortcut::command('3'));
    f.frame();
    f.ctx.input.push_shortcut(Shortcut::command('k'));
    f.frame();
    f.ctx.input.preedit.clear();
    if cfg!(target_os = "macos") {
        f.key(InputKey::Escape);
    } else {
        f.frame();
    }
    assert!(f.state().query.is_empty() && !f.state().searching());
    assert_eq!(f.state().selected.ready(), original);
    search_focus(&f);
    untouched(&f);
    f.ctx.input.preedit.push_str("bei");
    f.frame();
    f.toggle();
    assert!(!f.state().visible && f.ctx.input.preedit.is_empty());
    f.toggle();
    f.frame();
    assert_ne!(
        f.ctx.accessibility().focus,
        f.control(Role::TextInput, FIELD)
    );
    assert!(f.state().query.is_empty());
    f.key(InputKey::Right);
    assert_eq!(f.state().selected.entry(), Some(f.state().matching()[1]));
    untouched(&f);
}

#[test]
fn card_shortcuts_tab_and_explicit_search_keep_their_own_focus() {
    for width in [360., 640., 768., 1280.] {
        let mut f = opened(width);
        let field = f.control(Role::TextInput, FIELD);
        let shortcut = Shortcut::command('f');
        assert!(f.ctx.accessibility().nodes.iter().any(|(id, n)| {
            *id == field
                && n.placeholder()
                    .is_some_and(|v| v.contains(&shortcut.to_string()))
        }));
        let ids = f.state().matching().to_vec();
        f.key(InputKey::Right);
        assert_eq!(f.state().selected.entry(), Some(ids[1]));
        f.key(InputKey::Left);
        assert_eq!(f.state().selected.entry(), Some(ids[0]));
        if width >= 640. {
            f.ctx.input.push_shortcut(Shortcut::command('2'));
            f.frame();
            assert_eq!(f.state().selected.entry(), Some(ids[1]));
        }
        let selected = f.state().selected.ready();
        f.key(InputKey::Tab);
        search_focus(&f);
        f.key(InputKey::Tab);
        assert_ne!(f.ctx.accessibility().focus, field);
        let out = f.ctx.frame(&mut f.surface, &mut f.shell);
        assert!(!out.ime && out.ime_area.is_none());
        f.ctx.input.shift = true;
        f.ctx
            .input
            .push_shortcut(Shortcut::new(InputKey::Tab).shift());
        f.frame();
        f.ctx.input.shift = false;
        search_focus(&f);
        f.key(InputKey::Tab);
        f.ctx.input.push_shortcut(shortcut);
        f.frame();
        search_focus(&f);
        f.key(InputKey::Left);
        f.key(InputKey::Right);
        assert_eq!(f.state().selected.ready(), selected);
        f.ctx.input.text.push_str("备份，");
        f.wait(|s| !s.searching() && s.query == "备份，");
        assert_eq!(f.state().matching(), &[ids[2]]);
        f.key(InputKey::Enter);
        assert_eq!(f.state().selected.entry(), Some(ids[2]));
        untouched(&f);
    }
}

#[test]
fn ordinary_committed_text_and_numbers_still_start_search_once() {
    for text in ["b", "1", "备份，"] {
        let mut f = opened(768.);
        if !cfg!(target_os = "macos") {
            let out = f.ctx.frame(&mut f.surface, &mut f.shell);
            assert!(!out.ime && out.ime_area.is_none());
        }
        f.ctx.input.text.push_str(text);
        f.frame();
        f.wait(|s| !s.searching());
        search_focus(&f);
        assert_eq!(f.state().query, text);
        assert!(f.state().selected.ready().is_none());
        untouched(&f);
    }
}
