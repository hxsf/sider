//! Actual worker results and the in-memory synthetic panel. A click must
//! retire the preview rather than holding the original paste destination.
use super::*;
use cliploom::engine::Intent;

const MATCH: &str = "Obsidian 清理链接";
const NEXT: &str = "跟踪链接转大写";
const FIRST_BUTTON: &str = "查看条件 · 01 Obsidian 清理链接 v2";
const NEXT_BUTTON: &str = "查看条件 · 02 跟踪链接转大写 v1";
const CLEAN: &str = "https://example.com/guide?id=42#install";
const DRAFT: &str = "尚未发布的替代配置";

fn prepare(w: f32, h: f32, multiple: bool) -> Fixture {
    // The first predicate is unknown even when negated. The third
    // predicate matches only the original, not the cleaned link.
    let f = preview(
        w,
        h,
        multiple.then_some([
            (Field::Source, "Chrome", true),
            (Field::Contains, "utm_campaign=", false),
            (Field::Contains, "utm_source=", false),
        ]),
    );
    if multiple {
        assert_eq!(
            f.state()
                .preview()
                .unwrap()
                .paste_conditions(f.state().rules()),
            [None, Some(2)]
        );
    }
    f
}

fn preview(w: f32, h: f32, any: Option<[(Field, &str, bool); 3]>) -> Fixture {
    let mut f = Fixture::new(w, h);
    f.click("开启本次记录");
    f.wait(Session::primed);
    let app = f.shell.session.as_mut().unwrap();
    app.set_send(true);
    app.show_settings();
    let mut rule = paste();
    rule.conditions.tests.remove(0);
    rule.stop = false;
    let first = publish(&mut f, None, rule.clone());
    rule.name = MATCH.into();
    publish(&mut f, Some(first), rule.clone());
    rule.name = DRAFT.into();
    stage(&mut f, Some(first), rule);
    if let Some(predicates) = any {
        let rule = Spec {
            name: NEXT.into(),
            hook: Hook::Paste,
            conditions: Conditions {
                mode: MatchMode::Any,
                tests: predicates
                    .into_iter()
                    .map(|(field, value, not)| Test {
                        field,
                        value: value.into(),
                        not,
                    })
                    .collect(),
            },
            steps: vec![
                Step::new(Op::Transform(Transform::Trim)),
                Step::new(Op::Transform(Transform::Upper)),
            ],
            ..Spec::default()
        };
        publish(&mut f, None, rule);
    }
    f.wait(Session::primed);
    f.toggle();
    f.publish(LINK);
    let generation = f.board.0.lock().unwrap().generation;
    (f.signal)(NativeEvent::Panel(Invocation {
        generation: Some(generation),
        target: Some(Target {
            token: 1,
            app: "Obsidian".into(),
        }),
    }));
    f.frame();
    f.click("预览粘贴规则");
    let result = if any.is_some() {
        CLEAN.to_uppercase()
    } else {
        CLEAN.into()
    };
    f.wait(|s| s.output_text() == Some(&result));
    f.frame();
    assert!(f.state().target_available());
    let p = f.state().preview().unwrap();
    assert_eq!(p.matched_pins[0].revision, 2);
    assert_eq!(p.paste_conditions(f.state().rules()).first(), Some(&None));
    if any.is_some() {
        assert_eq!(p.verified_rule_steps(), Some(3));
        assert!(f.exposed("自动处理 3 步"));
    }
    f
}

fn inspect(f: &mut Fixture) {
    let old = f.state().selected.ready().unwrap();
    let stale = f.button("复制结果");
    f.click("查看规则");
    assert_eq!(f.state().screen, Screen::Settings);
    assert!(f.state().target_name().is_none() && f.state().preview().is_none());
    assert!(!f.action(stale, Action::Click));
    assert!(
        f.shell
            .session
            .as_mut()
            .unwrap()
            .submit(Intent::Paste, old)
            .is_err()
    );
    assert!(!f.exposed("utm_source=sample") && !f.exposed(DRAFT));
}

fn no_io(f: &Fixture) {
    assert_eq!(f.state().stats(), (1, 0, 0));
    assert_eq!(f.state().sent_count, 0);
    assert_eq!(f.board.0.lock().unwrap().data.text, LINK);
}

fn append(f: &mut Fixture) {
    for step in [Transform::Lower, Transform::Trim] {
        f.shell.session.as_mut().unwrap().apply_step(step);
        f.wait(|s| s.preview().is_some_and(|p| p.ready()));
    }
    f.frame();
    assert_eq!(f.state().preview().unwrap().steps.len(), 2);
}

#[test]
fn manual_steps_and_pausing_rules_cannot_reuse_an_earlier_match() {
    let mut f = prepare(360., 300., true);
    let old = f.button("查看规则");
    append(&mut f);
    assert!(!f.action(old, Action::Click));
    f.button("调整手动步骤");
    f.button("跳过处理");
    inspect(&mut f);
    let stale = f.button(NEXT_BUTTON);
    f.shell
        .session
        .as_mut()
        .unwrap()
        .change_rule(Change::Pause(true))
        .unwrap();
    settled(&mut f);
    assert!(f.state().rules().paused);
    assert!(!f.exposed("按命中顺序") && !f.action(stale, Action::Click));
    no_io(&f);
}

#[test]
fn compact_single_hit_opens_its_exact_version_and_invalidates_bypassed_controls() {
    for (w, h) in [(360., 300.), (768., 324.), (880., 400.)] {
        let mut f = prepare(w, h, false);
        let stale = f.button("查看规则");
        f.click("跳过处理");
        assert!(!f.action(stale, Action::Click));
        assert_eq!(f.state().output_text(), Some(LINK));
        f.click("恢复处理");
        f.wait(|s| s.output_text() == Some(CLEAN));
        assert!(!f.action(stale, Action::Click));
        inspect(&mut f);
        assert!(f.exposed(MATCH) && f.exposed("已启用 v2") && f.exposed("2 项条件全部满足"));
        assert!(!f.exposed("返回命中列表"));
        f.click("返回规则列表");
        f.button("新建规则");
        no_io(&f);
    }
}

#[test]
fn every_matched_rule_is_inspectable_in_order_and_unknown_does_not_win_any() {
    for (w, h) in [
        (360., 300.),
        (768., 324.),
        (1000., 460.),
        (1312., 519.),
        (1244., 627.),
    ] {
        let mut f = prepare(w, h, true);
        let book = f.state().rules().clone();
        inspect(&mut f);
        assert!(f.exposed("按命中顺序") && f.exposed("第 3 项命中"));
        let stale = f.button(FIRST_BUTTON);
        f.click(NEXT_BUTTON);
        assert!(f.exposed(NEXT) && f.exposed("已启用 v1") && f.exposed("第 3 项命中"));
        assert!(
            !f.exposed("停用规则") && !f.exposed("新建版本草稿") && !f.action(stale, Action::Click)
        );
        f.key(InputKey::Escape);
        f.click(FIRST_BUTTON);
        assert!(f.exposed(MATCH) && f.exposed("已启用 v2") && f.exposed("2 项条件全部满足"));
        f.click("返回命中列表");
        f.click("返回规则列表");
        f.button("新建规则");
        assert!(f.state().rules() == &book);
        no_io(&f);
    }
}

#[test]
fn only_a_decisive_target_counts_as_a_target_only_match() {
    for (w, h) in [(360., 300.), (1244., 627.)] {
        for also_text in [false, true] {
            let mut f = target_match(w, h, also_text);
            inspect(&mut f);
            let check = |f: &Fixture| {
                assert_eq!(f.exposed("仅目标命中"), !also_text);
                assert!(f.exposed(if also_text {
                    "第 3 项命中"
                } else {
                    "仅目标命中 · 第 2 项"
                }));
            };
            check(&f);
            f.click(NEXT_BUTTON);
            check(&f);
            f.click("返回命中列表");
            f.click(FIRST_BUTTON);
            assert!(f.exposed("2 项条件全部满足") && !f.exposed("仅目标命中"));
            no_io(&f);
        }
    }
}

fn target_match(w: f32, h: f32, also_text: bool) -> Fixture {
    let expected = if also_text {
        "utm_source="
    } else {
        "utm_campaign="
    };
    preview(
        w,
        h,
        Some([
            (Field::Source, "Chrome", true),
            (Field::Target, "Obsidian", false),
            (Field::Contains, expected, false),
        ]),
    )
}

#[test]
fn losing_the_destination_or_revoking_while_reviewing_retires_the_match() {
    let mut f = prepare(360., 300., true);
    let stale = f.button("查看规则");
    f.press(stale);
    f.shell.session.as_mut().unwrap().release_target();
    f.release();
    assert_eq!(f.state().screen, Screen::Preview);
    assert!(
        f.state()
            .preview()
            .unwrap()
            .paste_conditions(f.state().rules())
            .is_empty()
    );
    assert!(!f.exposed("查看规则") && !f.action(stale, Action::Click));
    no_io(&f);

    let mut f = prepare(768., 324., true);
    inspect(&mut f);
    let stale = f.button(NEXT_BUTTON);
    f.state().epoch().revoke();
    f.frame();
    f.frame();
    assert!(!f.exposed("按命中顺序") && !f.action(stale, Action::Click));
    no_io(&f);
}

#[test]
#[ignore = "export synthetic paste previews and matching conditions to CLIPLOOM_MATCH_REVIEW"]
fn export_match_review() {
    let path = std::path::PathBuf::from(std::env::var_os("CLIPLOOM_MATCH_REVIEW").unwrap());
    std::fs::create_dir(&path).unwrap();
    let save = |f: &mut Fixture, name: &str| crate::offscreen::review::save(f, &path, name);
    let mut f = prepare(360., 300., false);
    save(&mut f, "single");
    inspect(&mut f);
    save(&mut f, "single-detail");
    let mut f = prepare(360., 300., true);
    append(&mut f);
    save(&mut f, "narrow-manual");
    f.click("跳过处理");
    save(&mut f, "narrow-skip");
    for (name, also_text) in [("target-only", false), ("target-and-text", true)] {
        let mut f = target_match(360., 300., also_text);
        inspect(&mut f);
        save(&mut f, &format!("{name}-hits"));
        f.click(NEXT_BUTTON);
        save(&mut f, &format!("{name}-detail"));
    }
    for (name, w, h) in [
        ("narrow", 360., 300.),
        ("compact", 768., 324.),
        ("actions", 880., 400.),
        ("shelf", 1312., 519.),
        ("wide", 1244., 627.),
    ] {
        let mut f = prepare(w, h, true);
        save(&mut f, &format!("{name}-preview"));
        inspect(&mut f);
        save(&mut f, &format!("{name}-hits"));
        f.click(NEXT_BUTTON);
        save(&mut f, &format!("{name}-detail"));
    }
}
