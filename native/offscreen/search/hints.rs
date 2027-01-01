//! T10/T11. Type against the real search worker with synthetic, in-memory records.
use super::*;
mod dense;

const FIELD: &str = "搜索文字或来源";
const ENTER: &str = "回车进入结果";
const BODY: &str = "全文匹配";
const SOURCE: &str = "来源匹配";

fn long_note() -> String {
    format!("Long note\n{}finish-delta\n", "archive ".repeat(90))
}

fn sample(w: f32, h: f32, dark: bool) -> Fixture {
    let mut f = Fixture::new_library(w, h);
    f.click("在本机保留历史");
    f.wait(|s| s.primed() && !s.is_saving());
    f.toggle();
    offer(&mut f, "记事本", "Delta 清单\n先整理项目说明");
    offer(&mut f, "Delta.exe", "脚本输出\n今天的任务已完成");
    offer(&mut f, "PowerShell", &long_note());
    f.toggle();
    f.shell.panel.search_mode = dark;
    f.wait(|s| s.selected_row().is_some());
    f
}

fn type_query(f: &mut Fixture, query: &str) {
    f.ctx.input.push_shortcut(Shortcut::command('f'));
    f.frame();
    let field = f.control(Role::TextInput, FIELD);
    assert_eq!(f.ctx.accessibility().focus, field);
    f.ctx.input.text.push_str(query);
    f.wait(|s| s.results_ready() && s.query == query);
    assert_eq!(f.ctx.accessibility().focus, field);
    assert!(f.state().selected.entry().is_none());
}

fn numbers(f: &Fixture) -> bool {
    let key = Shortcut::command('1');
    f.exposed(&format!("{key} 选中")) || f.exposed(&format!("{key} 直贴"))
}

#[test]
fn focused_query_shows_the_available_command_and_enter_only_enters_results() {
    let mut f = sample(768., 324., false);
    assert!(numbers(&f));
    type_query(&mut f, "delta");
    f.ctx.input.push_shortcut(Shortcut::command('1'));
    f.frame();
    assert!(f.state().selected.entry().is_none());
    assert!(!numbers(&f) && !f.exposed("只选中，不复制或粘贴"));
    assert!(f.exposed(ENTER));
    f.ctx.input.preedit.push_str("de");
    f.key(InputKey::Enter);
    assert!(!f.exposed(ENTER) && f.state().selected.entry().is_none());
    f.ctx.input.preedit.clear();
    f.frame();
    f.key(InputKey::Enter);
    f.wait(|s| s.selected_row().is_some());
    assert!(numbers(&f) && !f.exposed(ENTER));
    assert_eq!(f.state().selected.entry(), Some(f.state().matching()[0]));
    f.ctx.input.push_shortcut(Shortcut::command('2'));
    f.frame();
    assert_eq!(f.state().selected.entry(), Some(f.state().matching()[1]));
    untouched(&f, 3);
}

#[test]
fn leaving_the_field_during_a_favorite_press_keeps_the_same_control_under_the_pointer() {
    for (w, dark) in [(410., false), (768., false), (768., true)] {
        let mut f = sample(w, 324., dark);
        type_query(&mut f, "delta");
        let first = f.state().matching()[0];
        let star = f.button("收藏第 1 条");
        let tree = f.ctx.accessibility();
        let rect = tree
            .nodes
            .iter()
            .find(|(id, _)| *id == star)
            .unwrap()
            .1
            .bounds()
            .unwrap();
        // Hover near the right edge, then hold long enough for focus to move.
        f.ctx.input.pointer = Some(((rect.x1 - 3.) as f32, ((rect.y0 + rect.y1) / 2.) as f32));
        f.frame();
        f.ctx.input.down = true;
        f.ctx.input.pressed = true;
        f.frame();
        f.frame();
        f.release();
        f.wait(|s| !s.is_saving() && !s.searching());
        assert!(f.state().row(first).unwrap().favorite, "{w} dark={dark}");
        assert_eq!(f.state().saved_count(), 1);
        assert!(f.state().selected.entry().is_none());
        untouched(&f, 3);
    }
}

#[test]
fn only_long_text_and_source_matches_need_a_reason_and_neither_exposes_the_tail() {
    for (w, dark) in [(768., false), (1312., false), (768., true), (1310., true)] {
        let mut f = sample(w, 324., dark);
        type_query(&mut f, "delta");
        assert_eq!(f.state().matching().len(), 3);
        for reason in [BODY, SOURCE] {
            assert_eq!(
                f.ctx
                    .accessibility()
                    .nodes
                    .iter()
                    .filter(|(_, n)| n.value() == Some(reason))
                    .count(),
                1,
                "{w} dark={dark}"
            );
        }
        assert!(!f.exposed("finish-"));
        f.ctx.input.text.push('x');
        f.wait(|s| s.results_ready() && s.query == "deltax");
        assert!(f.state().matching().is_empty() && f.exposed("没有匹配"));
        assert!(!f.exposed(BODY) && !f.exposed(SOURCE) && !f.exposed(ENTER));
        f.key(InputKey::Backspace);
        f.wait(|s| s.results_ready() && s.query == "delta");
        assert!(f.exposed(BODY) && f.exposed(SOURCE));
        untouched(&f, 3);
    }
}

#[test]
fn only_hits_extending_beyond_the_512_byte_excerpt_get_a_full_text_marker() {
    let mut f = Fixture::new_library(768., 324.);
    f.click("在本机保留历史");
    f.wait(|s| s.primed() && !s.is_saving());
    f.toggle();
    for length in [512, 511, 510] {
        offer(&mut f, "记事本", &format!("{}ok", "x".repeat(length)));
    }
    f.toggle();
    type_query(&mut f, "ok");
    assert_eq!(f.state().matching().len(), 3);
    let markers: Vec<_> = f
        .ctx
        .accessibility()
        .nodes
        .iter()
        .filter(|(_, n)| n.value() == Some(BODY))
        .map(|(_, n)| n.bounds().unwrap().x0)
        .collect();
    assert_eq!(markers.len(), 2);
    assert!(markers.iter().all(|x| *x > 252.));
    f.key(InputKey::Escape);
    f.wait(|s| s.results_ready() && s.query.is_empty());
    assert!(!f.exposed(BODY) && !f.exposed(SOURCE));
    untouched(&f, 3);
}

#[test]
fn archive_keeps_the_explanation_but_search_does_not_open_a_detail() {
    for (w, h) in [(360., 425.), (1244., 627.)] {
        let mut f = sample(w, h, false);
        type_query(&mut f, "delta");
        f.click("资料库");
        f.wait(|s| s.in_archive() && s.results_ready());
        assert!(f.exposed(BODY) && f.exposed(SOURCE));
        assert!(f.exposed("PowerShell") && !f.exposed("finish-"));
        assert!(f.state().selected.entry().is_none() && !numbers(&f));
        f.click("查看第 1 条");
        f.wait(|s| s.selected_row().is_some());
        assert!(f.exposed("finish-"));
        f.click(COPY);
        f.wait(|s| s.verified_writes() == 1);
        assert_eq!(f.board.0.lock().unwrap().data.text, long_note());
        assert_eq!(f.state().stats(), (3, 1, 0));
    }
}

#[test]
fn dark_refresh_preserves_the_new_marker_and_recomputes_reasons_without_selecting() {
    let mut f = sample(1310., 330., true);
    type_query(&mut f, "delta");
    offer(&mut f, "Delta.exe", "新建文档");
    assert!(!f.exposed(ENTER) && !f.exposed("新建文档"));
    f.key(InputKey::Enter);
    assert!(f.state().selected.entry().is_none() && !numbers(&f));
    f.click("显示 1 条新记录");
    f.wait(|s| s.results_ready() && s.matching().len() == 4);
    assert!(f.exposed("新增") && f.exposed("新建文档"));
    assert!(f.exposed(BODY) && f.exposed(SOURCE) && f.exposed(ENTER));
    assert!(f.state().selected.entry().is_none());
    untouched(&f, 4);
}

#[test]
fn attested_digits_are_only_selection_after_leaving_a_nonempty_query() {
    let mut f = sample(768., 324., false);
    f.shell.session.as_mut().unwrap().set_send(true);
    f.wait(|s| s.primed() && !s.is_saving());
    if f.state().visible {
        f.toggle();
    }
    f.board.0.lock().unwrap().held = true;
    f.toggle();
    f.frame();
    assert!(f.exposed(&format!("{} 直贴", Shortcut::command('2'))));
    type_query(&mut f, "delta");
    assert!(!numbers(&f) && !f.exposed("松开后粘贴到原窗口"));
    f.ctx.input.push_test_digit(2);
    f.frame();
    assert!(f.state().selected.entry().is_none() && !f.state().busy());
    f.key(InputKey::Enter);
    f.wait(|s| s.selected_row().is_some());
    assert!(numbers(&f) && !f.exposed("直贴"));
    f.ctx.input.push_test_digit(2);
    f.frame();
    assert_eq!(f.state().selected.entry(), Some(f.state().matching()[1]));
    assert!(!f.state().busy() && f.state().target_available());
    assert_eq!(f.state().stats(), (3, 0, 0));
    assert_eq!(f.state().send_attempt_count, 0);
}

#[test]
fn dark_unfocused_results_after_starring_do_not_offer_enter_or_commit_a_selection() {
    let mut f = sample(768., 324., true);
    type_query(&mut f, "delta");
    let first = f.state().matching()[0];
    f.click("收藏第 1 条");
    f.wait(|s| s.saved_count() == 1 && !s.is_saving() && s.results_ready());
    assert_ne!(
        f.ctx.accessibility().focus,
        f.control(Role::TextInput, FIELD)
    );
    f.key(InputKey::Enter);
    assert!(f.state().selected.entry().is_none());
    assert!(!f.exposed(ENTER) && !f.exposed("进入结果   Enter"));
    f.click("进入结果");
    f.wait(|s| s.selected_row().is_some());
    assert_eq!(f.state().selected.entry(), Some(first));
    f.key(InputKey::Right);
    assert_eq!(f.state().selected.entry(), Some(f.state().matching()[1]));
    f.key(InputKey::Left);
    assert_eq!(f.state().selected.entry(), Some(first));
    f.click("清除搜索");
    f.wait(|s| s.query.is_empty() && s.results_ready());
    assert!(f.state().selected.entry().is_none() && !numbers(&f));
    assert!(!f.exposed(BODY) && !f.exposed(SOURCE));
    f.key(InputKey::Escape);
    f.frame();
    assert!(numbers(&f));
    untouched(&f, 3);
}

#[test]
fn reserved_global_digit_never_selects_a_local_card_or_renumbers_its_neighbors() {
    let modifiers = if cfg!(target_os = "macos") {
        Key::CMD
    } else {
        Key::CTRL
    };
    let reserved = Key::new(modifiers, '2').unwrap();
    for dark in [false, true] {
        for binding in [Binding::Panel, Binding::Direct] {
            let mut f = sample(768., 324., dark);
            if binding == Binding::Direct {
                f.shell.session.as_mut().unwrap().set_send(true);
                f.wait(Session::primed);
            }
            let s = f.shell.session.as_mut().unwrap();
            s.set_binding(binding, Some(reserved)).unwrap();
            s.open(Invocation::default());
            f.wait(|s| s.selected_row().is_some() && !s.is_saving());
            let first = f.state().selected.ready();
            f.ctx.input.push_test_digit(2);
            f.frame();
            assert_eq!(
                f.state().selected.ready(),
                first,
                "dark={dark} binding={binding:?}"
            );
            for (slot, visible) in [('1', true), ('2', false), ('3', true)] {
                assert_eq!(
                    f.exposed(&format!("{} 选中", Shortcut::command(slot))),
                    visible
                );
            }
            f.ctx.input.push_shortcut(Shortcut::command('3'));
            f.frame();
            assert_eq!(f.state().selected.entry(), Some(f.state().matching()[2]));
            f.shell
                .session
                .as_mut()
                .unwrap()
                .set_binding(binding, None)
                .unwrap();
            // A chord arriving before the newly available number was shown
            // still belongs to the old snapshot.
            f.ctx.input.push_shortcut(Shortcut::command('2'));
            f.frame();
            assert_eq!(f.state().selected.entry(), Some(f.state().matching()[2]));
            f.wait(|s| !s.is_saving());
            assert!(f.exposed(&format!("{} 选中", Shortcut::command('2'))));
            f.ctx.input.push_shortcut(Shortcut::command('2'));
            f.frame();
            assert_eq!(f.state().selected.entry(), Some(f.state().matching()[1]));
            untouched(&f, 3);
        }
    }
}

#[test]
#[ignore = "exports synthetic match reasons to a new CLIPLOOM_HINT_REVIEW directory"]
fn export_match_ui() {
    use crate::offscreen::review::save;
    let dir = std::path::PathBuf::from(std::env::var_os("CLIPLOOM_HINT_REVIEW").unwrap());
    std::fs::create_dir(&dir).unwrap();
    for (name, w, h) in [
        ("light", 1312., 324.),
        ("compact", 768., 324.),
        ("narrow", 360., 300.),
        ("dark", 1310., 330.),
        ("dark-compact", 768., 324.),
        ("dense", 410., 324.),
        ("archive", 1244., 627.),
        ("archive-small", 360., 425.),
    ] {
        let mut f = sample(w, h, name.starts_with("dark"));
        if name.starts_with("archive") {
            f.click("资料库");
        }
        if name == "dense" {
            f.toggle();
            offer(&mut f, "PowerShell", &long_note());
            f.toggle();
        }
        type_query(&mut f, "delta");
        save(&mut f, &dir, name);
        if name == "dark" {
            offer(&mut f, "Delta.exe", "新建文档");
            f.click("显示 1 条新记录");
            f.wait(Session::results_ready);
            save(&mut f, &dir, "refresh");
        }
        if name == "dark-compact" {
            f.click("收藏第 1 条");
            f.wait(|s| s.saved_count() == 1 && !s.is_saving() && s.results_ready());
            save(&mut f, &dir, "starred");
        }
        if name == "compact" {
            f.ctx.input.text.push('x');
            f.wait(|s| s.results_ready() && s.query == "deltax");
            save(&mut f, &dir, "empty");
            f.key(InputKey::Backspace);
            f.wait(|s| s.results_ready() && s.query == "delta");
            f.key(InputKey::Enter);
            f.wait(|s| s.selected_row().is_some());
            save(&mut f, &dir, "selected");
        }
    }
}
