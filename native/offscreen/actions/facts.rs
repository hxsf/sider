//! U19, U28 and U31. Statistics must come from a completed, approved step.
use super::*;
use cliploom::{
    rules::{Op, Pin},
    transform::JsonCheck,
};

const MARKDOWN: &str = "套用 Markdown 链接模板";
const SAMPLE: &str = "{\n  \"theme\": \"forest\",\n  \"padding\": 16,\n  \"compact\": true\n}";
const SIZES: [(&str, f32, f32); 4] = [
    ("wide", 1170., 610.),
    ("short", 880., 400.),
    ("compact", 768., 324.),
    ("narrow", 360., 300.),
];

pub(super) fn automatic(w: f32, h: f32) -> Fixture {
    // Start with the actual U11 fixture, including its verified Chrome source
    // and active pinned rule. Do not replace an unknown source in the UI.
    let mut f = crate::offscreen::artboard::review(1312., 519., 1.);
    f.click("动作");
    f.ctx.input.pointer = None;
    f.surface = Offscreen::new(w, h, 1.).unwrap().with_buffers(3);
    f.frame();
    f.frame();
    assert_eq!(f.state().output_text(), Some(FINAL));
    assert_eq!(f.state().preview().unwrap().removed_tracking(), Some(1));
    assert_eq!(
        f.state().selected_row().unwrap().origin.application_name(),
        "Chrome"
    );
    f
}

#[test]
fn t21_checked_count_is_per_member_and_only_for_the_current_json_output() {
    let input = r#"{ "a": [ {"n":9007199254740993}, {"n":1.2300e+40} ], "x": "a b", "b":true }"#;
    let expected = r#"{"a":[{"n":9007199254740993},{"n":1.2300e+40}],"x":"a b","b":true}"#;
    for (_, w, h) in SIZES {
        let mut f = targeted(w, h, input, false);
        step(&mut f, Step::CompactJson);
        assert_eq!(f.state().output_text(), Some(expected));
        assert_eq!(
            f.state().preview().unwrap().checked_json(),
            Some(JsonCheck {
                fields: 5,
                before: 1,
                after: 1
            })
        );
        assert!(f.exposed("格式检查通过") && f.exposed("保留 5 个字段"));
        f.click("跳过处理");
        f.frame();
        assert!(!f.exposed("格式检查通过"));
        assert!(f.state().preview().unwrap().checked_json().is_none());
        assert_eq!(f.state().output_text(), Some(input));
        f.click("恢复处理");
        wait_preview(&mut f);
        f.click("撤销一步");
        wait_preview(&mut f);
        assert!(f.state().preview().unwrap().checked_json().is_none());
        assert_eq!(f.state().output_text(), Some(input));
        assert_eq!(f.state().stats(), (1, 0, 0));
    }
}

#[test]
fn t21_bad_keys_and_post_format_masking_never_claim_validation() {
    let input = r#"{"a":1,"\u0061":2}"#;
    let mut f = targeted(1146., 586., input, false);
    step(&mut f, Step::CompactJson);
    assert!(f.exposed("重复键会产生歧义") && !f.exposed("格式检查通过"));
    assert!(
        f.state().preview().unwrap().checked_json().is_none() && f.state().output_text().is_none()
    );
    assert_eq!(
        f.state().selected_row().unwrap().inline().unwrap().text,
        input
    );
    f.key(InputKey::Enter);
    assert_eq!(f.state().stats(), (1, 0, 0));
    for (_, w, h) in SIZES {
        let mut f = prepared(w, h, r#"{"a":1}"#, None, Some(": "));
        step(&mut f, Step::PrettyJson);
        assert!(!f.exposed("格式检查通过") && f.exposed("遮盖改变了 JSON 结构"));
        let p = f.state().preview().unwrap();
        assert!(p.damaged_json_text() && !p.ready() && p.checked_json().is_none());
        let safe = p.result.as_ref().unwrap().clone();
        assert_eq!(safe.text, "{\n  \"a\"•••1\n}");
        assert!(safe.html.is_none() && safe.image.is_none());
        visible(&f, "核对后复制纯文本");
        assert!(!f.exposed("复制结果"));
        f.key(InputKey::Enter);
        assert_eq!(f.state().stats(), (1, 0, 0));
        f.click("核对后复制纯文本");
        f.wait(|s| !s.busy() && !s.visible);
        assert!(f.board.0.lock().unwrap().data == *safe);
        assert_eq!((f.state().stats(), f.state().sent_count), ((1, 1, 0), 0));
    }
}

#[test]
fn t21_masked_values_are_not_a_claim_of_field_preservation() {
    for (input, mask, expected) in [
        (r#"{ "id" : "private" }"#, "private", r#"{"id":"•••"}"#),
        (
            r#"{ "a" : "x", "b" : "y" }"#,
            r#"x","b":"y"#,
            r#"{"a":"•••"}"#,
        ),
    ] {
        let mut f = prepared(1146., 586., input, None, Some(mask));
        step(&mut f, Step::CompactJson);
        assert_eq!(f.state().output_text(), Some(expected));
        assert!(f.state().preview().unwrap().checked_json().is_none());
        assert!(!f.exposed("格式检查通过") && !f.exposed("个字段"));
        assert!(f.exposed("已检查脱敏后的 JSON"));
        assert_eq!(f.state().stats(), (1, 0, 0));
    }
}

#[test]
fn t27_automatic_cleanup_counts_occurrences_and_skips_protected_urls() {
    let mut f = targeted(1146., 586., LINK, true);
    assert!(f.exposed("未知") && f.exposed("已移除 2 个跟踪参数"));
    assert_eq!(f.state().preview().unwrap().removed_tracking(), Some(2));
    assert_eq!(f.state().output_text(), Some(CLEAN));
    let old = f.button(MARKDOWN);
    f.click("跳过处理");
    f.frame();
    assert!(!f.exposed(MARKDOWN) && !f.action(old, Action::Click));
    assert!(f.state().preview().unwrap().removed_tracking().is_none());
    assert_eq!(f.state().stats(), (1, 0, 0));
    let signed = "https://example.com/?utm_source=a&sig=example";
    let f = prepared_entry(
        1146.,
        586.,
        GUIDE,
        Payload::plain(signed),
        Some(Hook::Paste),
        None,
    );
    assert_eq!(f.state().output_text(), Some(signed));
    assert!(f.state().preview().unwrap().removed_tracking().is_none());
    assert!(!f.exposed("已移除") && !f.exposed(MARKDOWN));
}

#[test]
fn t27_append_opens_a_fresh_fill_then_numbers_only_the_user_step_for_reuse() {
    for (_, w, h) in SIZES {
        let mut f = automatic(w, h);
        visible(&f, MARKDOWN);
        assert!(f.exposed("已移除 1 个跟踪参数"));
        assert!(!f.exposed("存为规则"));
        let old = f.button("复制结果");
        f.click(MARKDOWN);
        f.wait(|s| s.trying_template() && s.preview().is_some_and(|p| !p.pending));
        f.control(Role::TextInput, "标题");
        assert!(f.state().output_text().is_none() && !f.state().can_save_copy());
        assert!(!f.action(old, Action::Click));
        f.click("取消");
        f.wait(|s| !s.trying_template() && s.output_text() == Some(FINAL));
        append_template(&mut f);
        let p = f.state().preview().unwrap();
        assert_eq!(p.last_manual_step(), Some(2));
        assert_eq!(p.removed_tracking(), Some(1));
        assert!(f.exposed("第 2 步") && f.exposed("标题来自本次填写"));
        let spec = f.state().manual_rule().unwrap();
        assert_eq!(spec.steps.len(), 1);
        assert_eq!(spec.steps[0].op, Op::Template(Pin { id: 0, revision: 1 }));
        assert!(f.state().transient_output() && !f.state().can_save_copy());
        f.click("撤销一步");
        f.wait(|s| s.output_text() == Some(FINAL));
        assert!(!f.exposed("设备安装指南") && !f.exposed("存为规则"));
        assert_eq!(f.state().stats(), (5, 0, 0));
    }
}

#[test]
#[ignore = "exports synthetic checked actions in a new CLIPLOOM_ACTION_FACTS directory"]
fn export_checked_actions() {
    let dir = std::path::PathBuf::from(std::env::var_os("CLIPLOOM_ACTION_FACTS").unwrap());
    std::fs::create_dir(&dir).unwrap();
    for (label, w, h) in SIZES {
        let shot = |f: &mut Fixture, page: &str| {
            crate::offscreen::review::save(f, &dir, &format!("{label}-{page}"))
        };
        let mut j = targeted(
            if label == "wide" { 1146. } else { w },
            if label == "wide" { 586. } else { h },
            SAMPLE,
            false,
        );
        step(&mut j, Step::CompactJson);
        shot(&mut j, "u19");
        let mut rule = automatic(w, h);
        shot(&mut rule, "u28");
        append_template(&mut rule);
        shot(&mut rule, "u31");
        let mut masked = prepared(w, h, r#"{"a":1}"#, None, Some(": "));
        step(&mut masked, Step::PrettyJson);
        shot(&mut masked, "masked");
    }
}
