//! Distinguish content type from stored representations without consulting
//! the original application. Use the isolated host and real detail loader.
use super::*;
use cliploom::transform::KEEP_HTML_LIMIT;

const LINK: &str = "https://example.com/guide";
const JSON: &str = r#"{"version": 3}"#;
const COLOR: &str = "#006D60";
const LIMIT: &str = "HTML 超过 64 KiB 保留上限";
const UNSAFE: &str = "HTML 未通过静态检查";
const DEFAULT: &str = "含 HTML · 默认复制纯文本";
const DIMS: [(&str, f32, f32); 3] = [
    ("narrow", 360., 300.),
    ("compact", 768., 324.),
    ("wide", 1244., 627.),
];

fn dual(text: &str, html: String) -> Payload {
    Payload {
        text: text.into(),
        html: Some(html),
        image: None,
    }
}

// A multibyte character makes a scalar-count check fail the regression.
fn at_limit(size: usize) -> Payload {
    let html = format!("<p>样本{}</p>", " ".repeat(size - "<p>样本</p>".len()));
    assert_eq!(html.len(), size);
    dual(LINK, html)
}

fn blocked() -> Payload {
    dual(
        JSON,
        "<img src='https://example.invalid/blocked'><script>unexpected()</script>".into(),
    )
}

fn detail(w: f32, h: f32, data: Payload, kind: &str) -> Fixture {
    let mut f = started(w, h, true);
    let html = data.html.is_some();
    offer(&mut f, data);
    enter(&mut f);
    assert_eq!(f.exposed(&format!("{kind} · HTML")), html);
    if html {
        let metadata = f.state().row(f.state().matching()[0]).unwrap();
        assert!(metadata.has_html() && metadata.inline().is_none());
    }
    if w < 860. {
        f.click("查看第 1 条");
    }
    f.wait(|s| s.selected_row().is_some());
    assert!(!f.state().target_available() && !f.exposed("保存时已移除 HTML"));
    f
}

fn no_access(f: &Fixture) {
    assert_eq!(f.state().stats(), (1, 0, 0));
    assert_eq!(f.state().send_attempt_count, 0);
    assert!(!f.exposed("example.invalid") && !f.exposed("unexpected()"));
}

#[test]
fn html_badge_survives_content_classification_and_pure_text_never_implies_a_loss() {
    for (_, w, h) in DIMS {
        for (kind, text) in [
            ("链接", LINK),
            ("代码片段", JSON),
            ("代码片段", " \t[ [ \"x\" ] ]"),
            ("Markdown", "[说明](https://example.com/guide)"),
            ("颜色", COLOR),
        ] {
            let mut f = detail(w, h, dual(text, format!("<p>{text}</p>")), kind);
            assert!(f.exposed(DEFAULT) && f.exposed("预览时检查格式"));
            f.click("预览记录");
            assert!(f.exposed(DEFAULT) && f.state().can_keep_format() && !f.state().rich_output());
            f.button("保留格式");
            no_access(&f);
        }
        let mut f = detail(w, h, Payload::plain(LINK), "链接");
        assert!(!f.exposed("含 HTML") && !f.exposed("移除 HTML"));
        f.click("预览记录");
        assert!(!f.exposed("保留格式") && !f.exposed("HTML"));
        no_access(&f);
    }
}

#[test]
fn exact_byte_limit_and_unsupported_markup_have_distinct_notices_and_copy_paths() {
    for (_, w, h) in DIMS {
        let mut f = detail(w, h, at_limit(KEEP_HTML_LIMIT), "链接");
        assert!(f.exposed(DEFAULT) && !f.exposed(LIMIT));
        f.click("预览记录");
        assert!(f.state().can_keep_format() && !f.exposed(LIMIT));
        f.button("保留格式");
        no_access(&f);
        for (data, kind, note) in [
            (at_limit(KEEP_HTML_LIMIT + 1), "链接", LIMIT),
            (blocked(), "代码片段", UNSAFE),
        ] {
            let plain = Payload::plain(data.text.clone());
            let mut f = detail(w, h, data, kind);
            assert_eq!(f.exposed(LIMIT), note == LIMIT);
            assert_eq!(f.exposed(DEFAULT), note == UNSAFE);
            // An unopened preview cannot attest to an unsafe structure.
            assert!(!f.exposed(UNSAFE));
            no_access(&f);
            f.click("预览记录");
            assert!(f.exposed(note) && !f.state().can_keep_format());
            assert!(!f.exposed("复制富文本") && !f.exposed("移除 HTML"));
            no_access(&f);
            f.click("复制纯文本");
            f.wait(|s| s.verified_writes() == 1 && !s.busy());
            assert!(f.board.0.lock().unwrap().data == plain);
            assert!(f.state().in_archive() && f.state().visible);
            assert_eq!(f.state().send_attempt_count, 0);
        }
    }
}

#[test]
fn deleted_rules_at_the_same_version_keep_distinct_ids_without_guessing_a_lost_format() {
    use cliploom::rules::{Op, Sample, Spec, Step, book::Change};
    use cliploom::transform::Action as Transform;
    let mut f = started(768., 324., true);
    f.toggle();
    f.shell.session.as_mut().unwrap().show_settings();
    let link = "https://example.com/guide?utm_source=sample";
    for (id, op) in [(1, Transform::CleanLink), (2, Transform::Upper)] {
        let spec = Spec {
            name: format!("链接整理 {id}"),
            steps: vec![Step::new(Op::Transform(op))],
            ..Spec::default()
        };
        f.shell
            .session
            .as_mut()
            .unwrap()
            .change_rule(Change::Draft { id: None, spec })
            .unwrap();
        f.wait(|s| !s.updating_rules() && !s.is_saving());
        let req = f
            .shell
            .session
            .as_mut()
            .unwrap()
            .simulate_rule(
                Change::Publish(id),
                &Sample {
                    text: link.into(),
                    ..Sample::default()
                },
            )
            .unwrap();
        f.wait(|s| s.simulation().is_some_and(|r| r.positive));
        f.shell.session.as_mut().unwrap().publish_rule(req).unwrap();
        f.wait(|s| s.primed() && !s.updating_rules() && !s.is_saving());
    }
    f.toggle();
    offer(&mut f, Payload::plain(link));
    f.toggle();
    f.wait(|s| s.selected_row().is_some());
    assert_eq!(f.state().selected_row().unwrap().applied.len(), 2);
    f.shell.session.as_mut().unwrap().show_settings();
    for id in [1, 2] {
        f.shell
            .session
            .as_mut()
            .unwrap()
            .change_rule(Change::Delete(id))
            .unwrap();
        f.wait(|s| s.primed() && !s.updating_rules() && !s.is_saving());
    }
    f.toggle();
    enter(&mut f);
    f.click("查看第 1 条");
    let check = |f: &Fixture| {
        for id in [1, 2] {
            assert!(f.exposed(&format!("原规则已删除 · v1 · #{id}")));
        }
        assert!(!f.exposed("移除 HTML") && !f.exposed("查看复制规则"));
    };
    check(&f);
    f.click("预览记录");
    check(&f);
    assert_eq!(f.state().output_text(), Some("HTTPS://EXAMPLE.COM/GUIDE"));
    no_access(&f);
}

#[test]
#[ignore = "exports only isolated synthetic text and markup notices"]
fn export_archive_formats() {
    let dir = std::path::PathBuf::from(std::env::var_os("CLIPLOOM_FORMAT_REVIEW").unwrap());
    std::fs::create_dir(&dir).unwrap();
    for (tag, w, h) in DIMS {
        let mut f = started(w, h, true);
        for text in [COLOR, JSON, LINK] {
            offer(&mut f, dual(text, format!("<p>{text}</p>")));
        }
        enter(&mut f);
        if w >= 860. {
            f.wait(|s| s.selected_row().is_some());
        }
        crate::offscreen::review::save(&mut f, &dir, &format!("{tag}-list"));
        for (name, data, kind) in [
            ("link", dual(LINK, format!("<p>{LINK}</p>")), "链接"),
            ("color", dual(COLOR, format!("<b>{COLOR}</b>")), "颜色"),
            ("limit", at_limit(KEEP_HTML_LIMIT + 1), "链接"),
            ("static", blocked(), "代码片段"),
        ] {
            let mut f = detail(w, h, data, kind);
            crate::offscreen::review::save(&mut f, &dir, &format!("{tag}-{name}"));
            f.click("预览记录");
            crate::offscreen::review::save(&mut f, &dir, &format!("{tag}-{name}-preview"));
            no_access(&f);
        }
    }
}
