//! §15. The editor can name only positions in a reviewed manual plan.
use super::*;
use cliploom::{
    rules::{Op, Pin},
    template::catalog::Change,
    transform::Action,
};

fn add(r: &mut Rig, action: Action) -> ViewKey {
    r.app.apply_step(action);
    r.computed()
}

#[test]
fn reordering_restarts_at_the_source_and_retires_both_the_result_and_pending_view() {
    let mut r = Rig::previewing(" A \nA\n B ");
    add(&mut r, TrimLines);
    let old = add(&mut r, Deduplicate);
    let request = r.app.preview().unwrap().request;
    assert_eq!(r.app.output_text(), Some("A\nB"));
    for order in [&[0, 0][..], &[2], &[usize::MAX], &[1, 0, 1]] {
        assert_eq!(r.app.revise_manual_steps(old, order), Err(Fault::Invalid));
        assert_eq!(r.app.preview().unwrap().request, request);
        assert_eq!(r.app.selected.ready(), Some(old));
        assert_eq!(r.app.output_text(), Some("A\nB"));
    }
    r.app.revise_manual_steps(old, &[1, 0]).unwrap();
    let pending = r.app.selected.ready().unwrap();
    assert_ne!(old, pending);
    assert!(r.app.output_text().is_none() && !r.app.can_save_copy());
    assert_eq!(r.app.revise_manual_steps(old, &[]), Err(Fault::Expired));
    assert_eq!(r.app.revise_manual_steps(pending, &[]), Err(Fault::Busy));
    let current = r.computed();
    assert_ne!(pending, current);
    assert_eq!(r.app.output_text(), Some("A\nA\nB"));
    for stale in [old, pending] {
        assert!(r.app.submit(Intent::Copy, stale).is_err());
        assert!(r.app.save_copy(stale).is_err());
        assert!(r.app.revise_manual_steps(stale, &[]).is_err());
    }
    let spec = r.app.manual_rule().unwrap();
    assert_eq!(spec.steps[0].op, Op::Transform(Deduplicate));
    assert_eq!(spec.steps[1].op, Op::Transform(TrimLines));
    r.app.revise_manual_steps(current, &[0, 1]).unwrap();
    let same = r.computed();
    assert_ne!(current, same);
    assert_eq!(r.app.output_text(), Some("A\nA\nB"));
    r.app.revise_manual_steps(same, &[]).unwrap();
    let p = r.app.preview().unwrap();
    assert!(p.steps.is_empty() && p.ready() && p.view != same);
    assert_eq!(r.app.output_text(), Some(" A \nA\n B "));
    assert!(!r.app.can_save_copy() && r.app.manual_rule().is_err());
    assert_eq!(r.app.count(), 1);
    assert_eq!(r.app.stats(), (1, 0, 0));
}

#[test]
fn each_moved_template_keeps_its_own_fill_and_removal_never_reuses_it() {
    let mut r = Rig::previewing(" core ");
    r.app.show_settings();
    r.app
        .change_template(Change::Create {
            name: "引用".into(),
            body: "{{标题}} / {{内容}}".into(),
        })
        .unwrap();
    r.settle();
    let d = r.app.templates().current()[0].clone();
    let pin = Pin {
        id: d.id,
        revision: d.revision,
    };
    r.app.open(Invocation::default());
    r.app.open_preview();
    add(&mut r, Trim);
    for value in ["first value", "second value"] {
        r.app
            .try_template(pin.id, pin.revision, &[Some(value.into())])
            .unwrap();
        let trial = r.computed();
        assert_eq!(r.app.revise_manual_steps(trial, &[]), Err(Fault::Busy));
        r.app.confirm_template().unwrap();
    }
    assert_eq!(
        r.app.output_text(),
        Some("second value / first value / core")
    );
    let previous = r.app.selected.ready().unwrap();
    r.app.revise_manual_steps(previous, &[0, 2, 1]).unwrap();
    let reversed = r.computed();
    assert_eq!(
        r.app.output_text(),
        Some("first value / second value / core")
    );
    assert!(r.app.transient_output() && !r.app.can_save_copy());
    let config = r.app.manual_rule().unwrap();
    assert!(
        config.steps[1..]
            .iter()
            .all(|step| step.op == Op::Template(pin))
    );
    let encoded = serde_json::to_string(&config).unwrap();
    assert!(!encoded.contains("first value") && !encoded.contains("second value"));
    r.app.revise_manual_steps(reversed, &[0, 1]).unwrap();
    let one = r.computed();
    assert_eq!(r.app.output_text(), Some("second value / core"));
    assert!(r.app.save_copy(one).is_err());
    r.app.revise_manual_steps(one, &[0]).unwrap();
    r.computed();
    assert!(r.app.can_save_copy() && !r.app.transient_output());
    assert_eq!(r.app.output_text(), Some("core"));
    r.app.try_template(pin.id, pin.revision, &[None]).unwrap();
    r.computed();
    assert!(r.app.output_text().is_none() && r.app.confirm_template().is_err());
    r.app.cancel_template();
    r.computed();
    assert_eq!(r.app.output_text(), Some("core"));
    assert_eq!(r.app.stats(), (1, 0, 0));
    assert_eq!(r.app.count(), 1);
}

#[test]
fn link_choices_are_bound_to_the_step_and_the_exact_upstream_occurrence() {
    let mut r = Rig::previewing(LINK);
    add(&mut r, CleanLink);
    r.app.set_link_keep(3, true);
    r.computed();
    let old = add(&mut r, Trim);
    r.app.revise_manual_steps(old, &[1, 0]).unwrap();
    r.computed();
    assert_eq!(r.app.output_text(), Some(KEPT));
    assert!(r.app.manual_rule().is_err());
    let view = add(&mut r, Upper);
    r.app.revise_manual_steps(view, &[0, 2, 1]).unwrap();
    let failed = r.computed();
    assert!(r.app.output_text().is_none() && !r.app.can_save_copy());
    assert!(
        r.app
            .preview()
            .unwrap()
            .error
            .as_ref()
            .unwrap()
            .contains("链接参数已变化")
    );
    assert!(r.app.submit(Intent::Copy, failed).is_err());
    r.app.revise_manual_steps(failed, &[0, 2]).unwrap();
    let recovered = r.computed();
    assert_eq!(r.app.output_text(), Some(KEPT));
    assert!(r.app.manual_rule().is_err());
    r.app.revise_manual_steps(recovered, &[0]).unwrap();
    r.computed();
    add(&mut r, CleanLink);
    assert_eq!(r.app.output_text(), Some(CLEAN));
    assert!(r.app.manual_rule().is_ok());
    assert_eq!(r.app.stats(), (1, 0, 0));
}

#[test]
fn bypass_editor_control_and_late_replies_cannot_rebind_a_revised_plan() {
    let mut r = Rig::previewing("  MiX ");
    add(&mut r, Trim);
    add(&mut r, Upper);
    r.app.set_bypass(true);
    let skipped = r.computed();
    assert_eq!(r.app.revise_manual_steps(skipped, &[]), Err(Fault::Denied));
    r.app.set_bypass(false);
    r.computed();
    r.app.begin_edit(true).unwrap();
    let editor = r.app.selected.ready().unwrap();
    assert_eq!(r.app.revise_manual_steps(editor, &[]), Err(Fault::Busy));
    r.app.cancel_edit();
    let active = r.app.selected.ready().unwrap();
    r.app.revise_manual_steps(active, &[1]).unwrap();
    let stale = r.app.selected.ready().unwrap();
    // Withhold the coordinator pump until another plan has taken over.
    r.app.reset_steps();
    let fresh = add(&mut r, Lower);
    assert!(r.app.submit(Intent::Copy, stale).is_err());
    assert_eq!(r.app.output_text(), Some("  mix "));
    assert_eq!(r.app.preview().unwrap().steps, [Lower]);
    (r.signal)(NativeEvent::Lock);
    assert_eq!(r.app.revise_manual_steps(fresh, &[]), Err(Fault::Expired));
    r.app.pump();
    assert!(r.app.preview().is_none());
    assert_eq!(r.app.stats(), (1, 0, 0));
}
