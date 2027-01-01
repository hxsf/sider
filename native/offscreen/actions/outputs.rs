//! T17: three distinct, live previews of the same synthetic clipboard event.
use super::*;

const BODY: &str = "  本周计划  ";
const MARKUP: &str = "<p>  <strong>本周计划</strong>  </p>";
const SIZES: [(&str, f32, f32); 4] = [
    ("wide", 1146., 586.),
    ("short", 880., 400.),
    ("compact", 768., 324.),
    ("narrow", 360., 300.),
];

fn rich() -> Payload {
    Payload {
        text: BODY.into(),
        html: Some(MARKUP.into()),
        image: None,
    }
}

fn processed(w: f32, h: f32) -> Fixture {
    let mut f = prepared_entry(w, h, BODY, rich(), None, None);
    f.shell.session.as_mut().unwrap().apply_step(Step::Trim);
    wait_preview(&mut f);
    assert_eq!(f.state().output_text(), Some(BODY.trim()));
    for label in ["保留格式", "使用纯文本", "使用处理结果"] {
        visible(&f, label);
    }
    f
}

#[test]
fn t17_three_output_choices_revoke_old_controls_and_only_copy_the_selected_formats() {
    for (_, w, h) in SIZES {
        for (choice, copy, data) in [
            ("保留格式", "复制富文本", rich()),
            ("使用纯文本", "复制纯文本", Payload::plain(BODY)),
            ("使用处理结果", "复制结果", Payload::plain(BODY.trim())),
        ] {
            let mut f = processed(w, h);
            let result = f.button("复制结果");
            f.click("使用纯文本");
            f.frame();
            assert_eq!(f.state().output_text(), Some(BODY));
            assert!(!f.action(result, Action::Click) && !f.exposed(MARKUP));
            let plain = f.button("复制纯文本");
            f.click("保留格式");
            f.frame();
            assert!(f.state().rich_output() && f.exposed(MARKUP));
            assert!(!f.state().target_available() && !f.action(plain, Action::Click));
            let both = f.button("复制富文本");
            f.key(InputKey::Enter);
            assert!(!f.state().busy());
            f.click("使用处理结果");
            wait_preview(&mut f);
            assert_eq!(f.state().output_text(), Some(BODY.trim()));
            assert_eq!(f.state().preview().unwrap().steps, [Step::Trim]);
            assert!(!f.action(both, Action::Click) && !f.state().target_available());
            f.click(choice);
            wait_preview(&mut f);
            assert!(f.board.0.lock().unwrap().data == rich());
            assert_eq!(f.state().stats(), (1, 0, 0));
            f.board.0.lock().unwrap().expected_representation = Some(data.clone());
            f.click(copy);
            f.wait(|s| !s.busy() && !s.visible);
            assert!(f.board.0.lock().unwrap().data == data);
            assert_eq!((f.state().verified_writes(), f.state().sent_count), (1, 0));
        }
    }
}

#[test]
fn editing_a_bypassed_format_cannot_discard_the_plan_at_any_width() {
    for (_, w, h) in SIZES {
        let mut f = processed(w, h);
        let before = f.button("编辑副本");
        f.click("使用纯文本");
        f.frame();
        assert!(
            f.ctx
                .accessibility()
                .nodes
                .iter()
                .any(|(_, n)| n.role() == Role::Button
                    && n.label() == Some("编辑副本")
                    && n.is_disabled()),
            "{w}x{h}"
        );
        assert!(!f.action(before, Action::Click));
        assert!(f.shell.session.as_mut().unwrap().begin_edit(true).is_err());
        f.click("保留格式");
        f.frame();
        assert!(f.shell.session.as_mut().unwrap().begin_edit(true).is_err());
        f.click("使用处理结果");
        wait_preview(&mut f);
        f.click("编辑副本");
        assert!(f.state().editing_copy());
        assert_eq!(f.state().stats(), (1, 0, 0));
    }
}

#[test]
fn the_three_tabs_stay_in_place_and_shift_return_restores_without_submitting() {
    fn positions(f: &Fixture) -> Vec<(i32, i32)> {
        let tree = f.ctx.accessibility();
        ["保留格式", "使用纯文本", "使用处理结果"]
            .iter()
            .map(|name| {
                let id = f.button(name);
                let b = tree
                    .nodes
                    .iter()
                    .find(|(i, _)| *i == id)
                    .unwrap()
                    .1
                    .bounds()
                    .unwrap();
                (b.x0 as i32, b.y0 as i32)
            })
            .collect()
    }
    for (_, w, h) in SIZES {
        let mut f = processed(w, h);
        let expected = positions(&f);
        f.click("保留格式");
        f.frame();
        assert_eq!(positions(&f), expected);
        let old = f.button("复制富文本");
        f.ctx
            .input
            .push_shortcut(Shortcut::new(InputKey::Enter).shift());
        f.frame();
        wait_preview(&mut f);
        assert!(!f.action(old, Action::Click));
        assert_eq!(f.state().output_text(), Some(BODY.trim()));
        assert!(!f.state().rich_output() && !f.state().target_available());
        assert_eq!(positions(&f), expected);
        assert_eq!(f.state().stats(), (1, 0, 0));
    }
}

#[test]
fn the_format_choice_is_unavailable_after_masking_or_an_ineligible_input() {
    for (body, mask) in [
        (rich(), Some("计划")),
        (Payload::plain(BODY), None),
        (
            Payload {
                html: Some("<p>unsafe<script>void(0)</script></p>".into()),
                ..rich()
            },
            None,
        ),
    ] {
        let mut f = prepared_entry(1146., 586., BODY, body, None, mask);
        f.shell.session.as_mut().unwrap().apply_step(Step::Trim);
        wait_preview(&mut f);
        assert!(!f.exposed("保留格式") && !f.exposed(MARKUP));
        if mask.is_some() {
            f.click("使用脱敏内容");
            assert!(!f.exposed(BODY) && !f.exposed("保留格式"));
        }
        assert_eq!(f.state().stats(), (1, 0, 0));
    }
}

#[test]
#[ignore = "export synthetic T17 comparisons to a new directory"]
fn export_three_outputs() {
    let dir = std::path::PathBuf::from(std::env::var_os("CLIPLOOM_OUTPUT_REVIEW").unwrap());
    std::fs::create_dir(&dir).unwrap();
    for (tag, w, h) in SIZES {
        let mut f = processed(w, h);
        for (label, mode) in [
            ("使用处理结果", "processed"),
            ("使用纯文本", "plain"),
            ("保留格式", "rich"),
        ] {
            f.click(label);
            wait_preview(&mut f);
            super::super::review::save(&mut f, &dir, &format!("{tag}-{mode}"));
            assert_eq!(f.state().stats(), (1, 0, 0));
        }
    }
}
