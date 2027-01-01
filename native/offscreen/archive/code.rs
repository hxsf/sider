//! The same three synthetic records on the shelf and in the confirmation sheets.
use super::*;

const FOREST: &str = r#"{"theme":"forest","padding":16}"#;
const CEDAR: &str = "{\n  \"主题\": \"雪松\",\n  \"间距\": 12\n}";
const SALT: &str = "[\r\n  {\r\n    \"主题\": \"海盐\",\r\n    \"间距\": 18\r\n  }\r\n]";

pub(super) fn offer_examples(f: &mut Fixture) {
    for text in [FOREST, CEDAR, SALT] {
        offer_from(f, Payload::plain(text), Origin::Verified("VS Code".into()));
    }
}

fn shelf(w: f32, dark: bool) -> Fixture {
    let mut f = Fixture::new_library(w, 324.);
    f.click("在本机保留历史");
    f.wait(|s| s.primed() && !s.is_saving());
    f.toggle();
    offer_examples(&mut f);
    f.toggle();
    f.shell.panel.search_mode = dark;
    f.wait(|s| s.selected_row().is_some());
    f
}

#[test]
fn group_and_delete_identify_the_selected_record_and_cancel_invalidates_delete() {
    for (w, h) in [(360., 360.), (768., 525.), (1244., 627.)] {
        let mut f = code_rows(w, h);
        f.click("查看第 2 条");
        f.wait(|s| s.selected_row().is_some());
        let id = f.state().selected.entry().unwrap();
        f.click("设置分组");
        assert!(f.exposed("雪松") && !f.exposed("海盐"), "{w} group");
        f.click("删除此条");
        let stale = f.button("确认删除");
        assert!(f.exposed("雪松") && !f.exposed("海盐"), "{w} delete");
        f.key(InputKey::Escape);
        assert!(!f.action(stale, Action::Click));
        f.click("删除此条");
        assert!(f.exposed("雪松") && !f.exposed("海盐"), "{w} direct delete");
        f.click("取消");
        assert_eq!(f.state().selected.entry(), Some(id));
        assert_eq!(f.state().stats(), (3, 0, 0));
        f.click("复制纯文本");
        f.wait(|s| s.verified_writes() == 1);
        assert_eq!(f.board.0.lock().unwrap().data.text, CEDAR);
    }
}

#[test]
fn dark_card_and_footer_name_the_same_field_and_preserve_original_line_endings() {
    let mut f = shelf(1244., true);
    let tree = f.ctx.accessibility();
    for field in [r#""主题": "海盐""#, r#""主题": "雪松""#, r#""padding":16}"#] {
        assert!(
            tree.nodes
                .iter()
                .any(|(_, node)| node.value() == Some(field))
        );
    }
    assert!(f.exposed("已选择「\"主题\": \"海盐\"」"));
    assert!(f.exposed("\"间距\": 18"));
    f.key(InputKey::Right);
    assert!(f.exposed("已选择「\"主题\": \"雪松\"」"));
    f.key(InputKey::Left);
    assert_eq!(f.state().stats(), (3, 0, 0));
    f.click("复制纯文本");
    f.wait(|s| s.verified_writes() == 1);
    assert_eq!(f.board.0.lock().unwrap().data.text, SALT);
}

#[test]
fn summary_hides_fields_beyond_the_excerpt_even_with_detail_loaded() {
    let mut f = Fixture::new_library(768., 324.);
    f.click("在本机保留历史");
    f.wait(|s| s.primed() && !s.is_saving());
    f.toggle();
    let long = format!("{{\n{}\"正文末尾\": 16\n}}", " ".repeat(512));
    offer(&mut f, Payload::plain(&long));
    f.toggle();
    f.shell.panel.search_mode = true;
    f.wait(|s| s.selected_row().is_some());
    assert_eq!(
        f.state().selected_row().unwrap().inline().unwrap().text,
        long
    );
    assert!(!f.exposed("正文末尾"));
    assert_eq!(f.state().stats(), (1, 0, 0));
}

#[test]
fn shelf_wraps_between_fields_but_copies_the_unbroken_line() {
    let mut f = shelf(1888., false);
    assert!(f.exposed("{\"theme\":\"forest\",\n\"padding\":16}"));
    f.key(InputKey::Right);
    f.key(InputKey::Right);
    assert_eq!(f.state().stats(), (3, 0, 0));
    f.click("复制纯文本");
    f.wait(|s| s.verified_writes() == 1);
    assert_eq!(f.board.0.lock().unwrap().data.text, FOREST);
}

#[test]
#[ignore = "exports synthetic code cards and confirmations into a new CLIPLOOM_CODE_REVIEW directory"]
fn export_code_ui() {
    use crate::offscreen::review::save;
    let dir = std::path::PathBuf::from(std::env::var_os("CLIPLOOM_CODE_REVIEW").unwrap());
    std::fs::create_dir(&dir).unwrap();
    for (name, w, dark) in [
        ("light", 1888., false),
        ("compact", 768., false),
        ("dark", 1244., true),
        ("dark-compact", 768., true),
    ] {
        save(&mut shelf(w, dark), &dir, name);
    }
    for (name, w, h) in [("", 768., 525.), ("narrow-", 360., 360.)] {
        let mut f = code_rows(w, h);
        f.click("查看第 2 条");
        f.wait(|s| s.selected_row().is_some());
        f.click("设置分组");
        save(&mut f, &dir, &format!("{name}group"));
        f.click("删除此条");
        save(&mut f, &dir, &format!("{name}delete"));
    }
    save(&mut code_rows(1244., 627.), &dir, "archive");
}
