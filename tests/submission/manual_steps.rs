//! A manual reorder must never index into the upstream automatic chain.
use super::*;
use cliploom::{
    rules::{Hook, Op, Pin, Spec, Step},
    template::catalog::Change,
    transform::Action::{Lower, Trim, Upper},
};

#[test]
fn reordering_changes_only_the_manual_suffix_and_cannot_thaw_a_lost_target() {
    let mut r = rule_library();
    r.app
        .change_template(Change::Create {
            name: "heading".into(),
            body: "{{标题}} / {{内容}}".into(),
        })
        .unwrap();
    r.wait(|s| !s.is_saving());
    let d = r.app.templates().current().pop().unwrap();
    let pin = Pin {
        id: d.id,
        revision: d.revision,
    };
    let rule = publish_library_rule(
        &mut r,
        Spec {
            hook: Hook::Paste,
            conditions: Default::default(),
            steps: vec![
                Step::new(Op::Transform(Upper)),
                Step::new(Op::Template(pin)),
            ],
            ..Spec::default()
        },
        1,
    );
    r.app.dismiss();
    r.host.publish("alpha");
    (r.notify)(NativeEvent::Changed);
    r.wait(|s| s.count() == 1 && !s.is_saving());
    r.app.open(r.host.invocation());
    r.app.review_paste();
    r.wait(|s| s.preview().is_some_and(|p| p.missing.is_some()));
    assert!(r.app.revise_manual_steps(r.key(), &[]).is_err());
    r.app
        .try_template(pin.id, pin.revision, &[Some("prefix".into())])
        .unwrap();
    r.wait(|s| s.preview().is_some_and(|p| p.ready()));
    assert!(r.app.revise_manual_steps(r.key(), &[]).is_err());
    r.app.confirm_template().unwrap();
    assert_eq!(r.app.output_text(), Some("prefix / ALPHA"));
    for action in [Trim, Lower, Upper] {
        r.app.apply_step(action);
        r.wait(|s| s.preview().is_some_and(|p| p.ready()));
    }
    let old = r.key();
    assert_eq!(r.app.output_text(), Some("PREFIX / ALPHA"));
    assert_eq!(r.app.revise_manual_steps(old, &[3]), Err(Fault::Invalid));
    r.app.revise_manual_steps(old, &[2, 1]).unwrap();
    let pending = r.key();
    assert!(r.app.submit(Intent::Paste, old).is_err());
    assert!(r.app.submit(Intent::Paste, pending).is_err());
    r.wait(|s| s.preview().is_some_and(|p| p.ready()));
    assert!(r.app.submit(Intent::Paste, pending).is_err());
    let p = r.app.preview().unwrap();
    assert_eq!(p.steps, [Upper, Lower]);
    assert_eq!(p.matched_pins, [rule]);
    assert_eq!(p.verified_rule_steps(), Some(2));
    assert_eq!(p.last_manual_step(), Some(4));
    assert_eq!(p.automatic_result.as_ref().unwrap().text, "prefix / ALPHA");
    assert_eq!(r.app.output_text(), Some("prefix / alpha"));
    assert!(r.app.transient_output() && !r.app.can_save_copy());
    let config = r.app.manual_rule().unwrap();
    assert_eq!(config.steps.len(), 2);
    assert_eq!(config.steps[0].op, Op::Transform(Upper));
    assert_eq!(config.steps[1].op, Op::Transform(Lower));
    assert!(!serde_json::to_string(&config).unwrap().contains("prefix"));
    r.app.revise_manual_steps(r.key(), &[]).unwrap();
    r.wait(|s| s.preview().is_some_and(|p| p.ready()));
    assert_eq!(r.app.output_text(), Some("prefix / ALPHA"));
    assert_eq!(r.app.preview().unwrap().matched_pins, [rule]);
    assert!(!r.app.can_save_copy() && r.app.manual_rule().is_err());
    r.app.apply_step(Lower);
    r.wait(|s| s.preview().is_some_and(|p| p.ready()));
    r.host.deny_send_once.store(true, SeqCst);
    r.app.pump();
    assert!(r.app.preview().unwrap().frozen);
    assert!(r.app.revise_manual_steps(r.key(), &[]).is_err());
    assert_eq!(r.app.output_text(), Some("prefix / alpha"));
    assert_eq!(r.host.state().restores, 0);
    assert_eq!(r.app.stats(), (1, 0, 0));
    r.no_commit();
}
