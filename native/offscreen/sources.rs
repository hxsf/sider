//! Exercise real capture, search and display over a private fixture board.
//! Presentation names must not promote an inferred source to verified.
use super::*;
use cliploom::rules::conditions::{Field, Test, Truth};

const TERMINAL: &str = "com.apple.Terminal";

fn panel() -> Fixture {
    let mut f = Fixture::new_library(1312., 324.);
    f.click("在本机保留历史");
    f.wait(|s| s.primed() && !s.is_saving());
    // Manual origin can only come from Cliploom's editor, never the board.
    let s = f.shell.session.as_mut().unwrap();
    s.begin_edit(false).unwrap();
    s.accept_edit("周五行程\n下午三点从车站出发，周日返程。")
        .unwrap();
    s.save_copy(s.selected.ready().unwrap()).unwrap();
    f.wait(|s| s.count() == 1 && !s.is_saving());
    f.toggle();
    for (origin, body) in [
        (
            Origin::Verified("chrome.exe".into()),
            "https://example.com/guide?id=42#install",
        ),
        (Origin::Unknown, "会议清单\n整理项目进度，核对本周交付。"),
        (Origin::Inferred("Sketchpad.exe".into()), "#006D60"),
        (
            Origin::Inferred(TERMINAL.into()),
            "备份完成\n已归档 24 份文档。",
        ),
    ] {
        let count = f.state().count();
        let mut board = f.board.0.lock().unwrap();
        board.generation += 1;
        board.origin = origin;
        board.data = Payload::plain(body);
        drop(board);
        (f.signal)(NativeEvent::Changed);
        f.wait(|s| s.count() == count + 1 && !s.is_saving());
    }
    f.toggle();
    assert_eq!(f.state().matching().len(), 5);
    f
}

fn labels(f: &Fixture, names: &[&str]) {
    for name in names {
        assert!(f.exposed(name), "missing {name} on {:?}", f.state().screen);
    }
    // Fixture::exposed also checks the accessibility description and tooltip.
    for unwanted in [
        "推测",
        "来源已确认",
        "来源未知",
        "未知来源",
        TERMINAL,
        "Sketchpad.exe",
        "chrome.exe",
    ] {
        assert!(
            !f.exposed(unwanted),
            "unexpected {unwanted} on {:?}",
            f.state().screen
        );
    }
}

#[test]
fn panels_original_preview_and_archive_show_only_short_names_or_unknown() {
    let mut f = panel();
    let names = ["终端", "Sketchpad", "未知", "Chrome"];
    labels(&f, &names);
    assert!(f.exposed("Cliploom"));
    f.shell.panel.search_mode = true;
    f.frame();
    labels(&f, &names);
    f.shell.panel.search_mode = false;
    f.frame();
    f.key(InputKey::Space);
    f.surface = Offscreen::new(1026., 519., 1.).unwrap().with_buffers(3);
    f.frame();
    assert_eq!(f.state().screen, Screen::Preview);
    labels(&f, &["终端"]);
    f.key(InputKey::Escape);
    f.click("资料库");
    f.surface = Offscreen::new(1244., 627., 1.).unwrap().with_buffers(3);
    f.frame();
    assert!(f.state().in_archive());
    labels(&f, &names);
    f.click("查看第 4 条");
    assert!(matches!(
        f.state().selected_row().unwrap().origin,
        Origin::Verified(_)
    ));
    labels(&f, &names);
    assert_eq!(f.state().stats(), (4, 0, 0));
}

#[test]
fn excluding_a_display_name_from_preferences_stops_the_reader_before_capture() {
    let mut f = Fixture::new(1120., 460.);
    f.click("偏好设置");
    f.click("隐私与历史");
    f.press(f.control(Role::TextInput, "排除应用"));
    f.release();
    f.ctx.input.text.push_str("终端， notepad.exe");
    f.frame();
    f.click("应用保护");
    assert_eq!(f.state().policy.excluded, ["终端", "notepad.exe"]);
    f.click("开启本次记录");
    f.wait(Session::primed);
    f.toggle();
    {
        let mut board = f.board.0.lock().unwrap();
        board.generation += 1;
        board.origin = Origin::Inferred(TERMINAL.into());
        board.data = Payload::plain("禁止读取的合成标记");
    }
    (f.signal)(NativeEvent::Changed);
    f.wait(|s| s.capture_issue == Some(Fault::Denied));
    assert_eq!(f.state().stats(), (0, 0, 0));
    assert_eq!(f.state().count(), 0);

    f.board.0.lock().unwrap().origin = Origin::Inferred("com.apple.TextEdit".into());
    f.publish("允许的下一条");
    f.toggle();
    assert_eq!(f.state().stats(), (1, 0, 0));
    assert!(f.exposed("允许的下一条") && !f.exposed("禁止读取的合成标记"));
}

#[test]
fn original_and_display_names_find_the_same_event_without_changing_source_evidence() {
    let mut f = panel();
    let ids = f.state().matching().to_vec();
    f.ctx.input.push_shortcut(Shortcut::command('f'));
    f.frame();
    for (query, index) in [
        ("终端", 0),
        (TERMINAL, 0),
        ("sketchpad", 1),
        ("Chrome", 3),
        ("Cliploom", 4),
    ] {
        f.ctx.input.push_shortcut(Shortcut::command('a'));
        f.frame();
        f.ctx.input.text.push_str(query);
        f.wait(|s| !s.searching());
        assert_eq!(f.state().query, query);
        assert_eq!(f.state().matching(), &[ids[index]]);
    }
    let row = f.state().row(ids[0]).unwrap();
    assert_eq!(row.origin, Origin::Inferred(TERMINAL.into()));
    for not in [false, true] {
        let condition = Test {
            field: Field::Source,
            value: TERMINAL.into(),
            not,
        };
        assert_eq!(
            condition.evaluate(row.inline().unwrap(), &row.origin, None),
            Truth::Unknown
        );
    }
    assert_eq!(f.state().stats(), (4, 0, 0));
}

#[test]
#[ignore = "export synthetic source labels to a new CLIPLOOM_SOURCES_REVIEW directory"]
fn export_sources() {
    let dir = std::path::PathBuf::from(
        std::env::var_os("CLIPLOOM_SOURCES_REVIEW").expect("new directory"),
    );
    std::fs::create_dir(&dir).unwrap();
    let mut f = panel();
    super::review::save(&mut f, &dir, "panel");
    f.shell.panel.search_mode = true;
    super::review::save(&mut f, &dir, "windows-dark");
    assert_eq!(f.state().stats(), (4, 0, 0));
}
