//! U24. A skipped preview can refer only to work verified for this entry.
use super::*;
use cliploom::{
    model::Policy,
    rules::{Hook, Op, Pin, Sample, Spec, Step, book::Change},
    transform::Action as Transform,
};

fn install(f: &mut Fixture, spec: Spec) -> Pin {
    let s = f.shell.session.as_mut().unwrap();
    s.change_rule(Change::Draft { id: None, spec }).unwrap();
    let id = s.rules().entries.last().unwrap().id;
    let request = s
        .simulate_rule(
            Change::Publish(id),
            &Sample {
                text: ORIGINAL.into(),
                source: "Chrome".into(),
                target: "Obsidian".into(),
                ..Sample::default()
            },
        )
        .unwrap();
    f.wait(|s| {
        s.simulation()
            .is_some_and(|r| r.request == request && r.positive)
    });
    f.shell
        .session
        .as_mut()
        .unwrap()
        .publish_rule(request)
        .unwrap();
    f.wait(Session::primed);
    Pin { id, revision: 1 }
}

fn prior(masked: bool) -> Fixture {
    let mut f = Fixture::new(1312., 519.);
    f.click("开启本次记录");
    f.wait(Session::primed);
    let s = f.shell.session.as_mut().unwrap();
    s.set_send(true);
    if masked {
        s.set_policy(Policy {
            mask: Some("newsletter".into()),
            ..Policy::default()
        });
    }
    s.show_settings();
    if !masked {
        install(&mut f, Spec::default());
    }
    let flow = install(
        &mut f,
        Spec {
            save: Default::default(),
            hook: Hook::Flow,
            name: "清理并大写".into(),
            conditions: Default::default(),
            stop: false,
            steps: vec![
                Step::new(Op::Transform(Transform::Trim)),
                Step {
                    enabled: false,
                    ..Step::new(Op::Transform(Transform::Lower))
                },
                Step::new(Op::Transform(Transform::Upper)),
            ],
        },
    );
    let paste = install(
        &mut f,
        Spec {
            hook: Hook::Paste,
            name: "网页链接大写".into(),
            steps: vec![Step::new(Op::Workflow(flow))],
            ..Spec::default()
        },
    );
    f.toggle();
    offer(&mut f, "Chrome", Payload::plain(ORIGINAL));
    let generation = f.board.0.lock().unwrap().generation;
    (f.signal)(NativeEvent::Panel(Invocation {
        generation: Some(generation),
        target: Some(Target {
            token: 5,
            app: "Obsidian".into(),
        }),
    }));
    f.frame();
    f.click("预览粘贴规则");
    f.wait(|s| s.preview().is_some_and(|p| p.ready()));
    let p = f.state().preview().unwrap();
    assert_eq!(p.matched_pins, [paste]);
    assert!(p.steps.is_empty());
    f.click("跳过处理");
    f.frame();
    f
}

#[test]
fn history_preview_distinguishes_rule_review_from_a_paste_request() {
    let mut f = prior(false);
    f.key(InputKey::Escape);
    f.frame();
    f.key(InputKey::Space);
    f.frame();
    assert!(f.state().paste_review_required());
    assert!(f.exposed("粘贴需先预览规则结果，再确认发送"));
    assert!(!f.exposed("只有粘贴会尝试向原窗口发出请求"));
    f.click("预览粘贴规则");
    f.wait(|s| s.output_text() == Some(CLEAN.to_uppercase().as_str()));
    assert_eq!(f.state().stats(), (1, 0, 0));
    assert_eq!(f.state().sent_count, 0);
}

#[test]
fn t25_bypass_counts_executed_leaves_and_names_the_permitted_source() {
    for masked in [true, false] {
        let mut f = prior(masked);
        let prior = if masked {
            ORIGINAL.replace("newsletter", "•••")
        } else {
            CLEAN.to_owned()
        };
        assert_eq!(f.state().output_text(), Some(prior.as_str()));
        assert!(f.exposed("本次跳过 2 步") && f.exposed("规则仍启用"));
        assert!(f.exposed(if masked {
            "本次使用脱敏内容"
        } else {
            "本次使用历史副本"
        }));
        assert!(!f.exposed("本次使用原文") && !f.exposed("newsletter"));
        assert_eq!(f.state().preview().unwrap().bypassed_steps(), Some(2));
        let stale = f.button("复制纯文本");
        f.click("恢复处理");
        f.wait(|s| s.output_text() == Some(prior.to_uppercase().as_str()));
        assert!(!f.action(stale, Action::Click));
        f.click("动作");
        let s = f.shell.session.as_mut().unwrap();
        s.apply_step(Transform::Lower);
        f.wait(|s| s.preview().is_some_and(|p| p.ready()));
        f.click("跳过处理");
        f.frame();
        assert_eq!(f.state().preview().unwrap().bypassed_steps(), Some(3));
        assert!(f.exposed("本次跳过 3 步"));
        assert_eq!(f.state().output_text(), Some(prior.as_str()));
        assert_eq!(f.state().stats(), (1, 0, 0));
        assert_eq!(f.state().sent_count, 0);
    }
}

#[test]
fn u29_counts_only_verified_automatic_workflow_leaves_before_template_entry() {
    let mut f = prior(false);
    assert_eq!(f.state().preview().unwrap().verified_rule_steps(), None);
    f.click("恢复处理");
    f.wait(|s| s.preview().is_some_and(|p| p.ready()));
    assert_eq!(f.state().preview().unwrap().verified_rule_steps(), Some(2));
    f.click("动作");
    let s = f.shell.session.as_mut().unwrap();
    s.apply_step(Transform::Lower);
    assert!(s.preview().unwrap().pending);
    assert_eq!(s.preview().unwrap().verified_rule_steps(), None);
    f.wait(|s| s.preview().is_some_and(|p| p.ready()));
    let p = f.state().preview().unwrap();
    assert_eq!(p.matched.len(), 1);
    assert_eq!(p.steps, [Transform::Lower]);
    assert_eq!(p.verified_rule_steps(), Some(2));
    let input = f.state().output_text().unwrap().to_owned();
    f.click("继续添加动作");
    f.click("套用模板");
    assert!(f.exposed("规则带入 2 步") && !f.exposed("规则带入 1 条"));
    assert!(f.exposed("继续处理") && f.exposed(&input));
    f.key(InputKey::Escape);
    f.wait(|s| !s.trying_template() && s.preview().is_some_and(|p| p.ready()));
    assert_eq!(f.state().output_text(), Some(input.as_str()));
    assert_eq!(f.state().stats(), (1, 0, 0));
    assert_eq!(f.state().send_attempt_count, 0);
}

#[test]
fn t25_pending_or_failed_steps_do_not_claim_a_verified_count() {
    let mut f = review(1312., 519., 1.);
    f.click("动作");
    let s = f.shell.session.as_mut().unwrap();
    s.apply_step(Transform::PrettyJson);
    assert!(s.preview().unwrap().pending);
    s.set_bypass(true);
    assert_eq!(s.preview().unwrap().bypassed_steps(), None);
    f.frame();
    assert!(f.exposed("步数未核对"));
    f.click("恢复处理");
    f.wait(|s| s.preview().is_some_and(|p| p.error.is_some()));
    f.click("跳过处理");
    f.frame();
    assert!(f.exposed("步数未核对"));
    assert_eq!(f.state().output_text(), Some(ORIGINAL));
    assert_eq!(f.state().stats(), (5, 0, 0));
}

fn compact(w: f32, h: f32, fail: bool) -> Fixture {
    let mut f = crate::offscreen::actions::targeted(w, h, "  备份文件  ", false);
    f.shell.session.as_mut().unwrap().apply_step(if fail {
        Transform::PrettyJson
    } else {
        Transform::Trim
    });
    f.wait(|s| s.preview().is_some_and(|p| !p.pending));
    f.click("跳过处理");
    f.frame();
    f
}

#[test]
fn t25_compact_restore_is_reachable_for_both_known_and_unknown_counts() {
    for (w, h) in [(360., 300.), (768., 324.), (880., 400.)] {
        for fail in [false, true] {
            let mut f = compact(w, h, fail);
            assert!(f.exposed(if fail {
                "步数未核对"
            } else {
                "本次跳过 1 步"
            }));
            assert_eq!(f.state().output_text(), Some("  备份文件  "));
            f.click("恢复处理");
            f.wait(|s| s.preview().is_some_and(|p| !p.pending && !p.bypass));
            assert_eq!(f.state().output_text(), (!fail).then_some("备份文件"));
            assert_eq!(f.state().stats(), (1, 0, 0));
        }
    }
}

#[test]
#[ignore = "exports protected and previously cleaned U24 states to a fresh CLIPLOOM_BYPASS_REVIEW directory"]
fn export_sources() {
    let path = std::path::PathBuf::from(std::env::var_os("CLIPLOOM_BYPASS_REVIEW").unwrap());
    std::fs::create_dir(&path).unwrap();
    for (name, masked) in [("masked", true), ("history", false)] {
        let mut f = prior(masked);
        save(&mut f, &path, name);
        f.click("动作");
        save(&mut f, &path, &format!("{name}-actions"));
    }
    for (name, w, h) in [
        ("narrow", 360., 300.),
        ("compact", 768., 324.),
        ("short", 880., 400.),
    ] {
        for (suffix, fail) in [("known", false), ("unverified", true)] {
            let mut f = compact(w, h, fail);
            save(&mut f, &path, &format!("{name}-{suffix}"));
        }
    }
}
