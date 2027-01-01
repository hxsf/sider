use super::*;

const BLANK: &str = "　\r\n \n\t";

#[test]
fn t20_empty_confirmation_opens_only_an_editor_and_cancel_keeps_undo() {
    let mut r = Rig::previewing(BLANK);
    let source = r.app.selected.ready().unwrap();
    r.app.apply_step(Trim);
    let pending = r.app.selected.ready().unwrap();
    assert!(!r.app.can_edit_empty());
    assert!(r.app.begin_empty_edit(pending).is_err());
    let empty = r.computed();
    assert!(r.app.can_edit_empty());
    assert!(
        r.app
            .preview()
            .unwrap()
            .error
            .as_deref()
            .unwrap()
            .contains("3 行 → 0 行")
    );
    assert!(r.app.begin_edit(true).is_err());
    for invalid in [source, pending] {
        assert_eq!(r.app.begin_empty_edit(invalid), Err(Fault::Expired));
    }
    assert!(r.app.output_text().is_none() && !r.app.can_save_copy());
    assert!(r.app.save_copy(empty).is_err() && r.app.manual_rule().is_err());
    for intent in [Intent::Copy, Intent::Paste, Intent::Replace] {
        assert!(r.app.submit(intent, empty).is_err());
    }
    assert!(r.app.copy_to_empty(empty).is_err());
    assert!(r.app.try_template(0, 1, &[Some("title".into())]).is_err());
    assert!(r.app.begin_empty_edit(empty).unwrap().is_empty());
    assert!(r.app.editing_copy() && !r.app.can_edit_empty());
    assert_eq!(r.app.accept_edit(""), Err(Fault::Invalid));
    assert_eq!(r.app.accept_edit(" \t\n　"), Err(Fault::Invalid));
    r.app.cancel_edit();
    assert!(r.app.can_edit_empty() && r.app.output_text().is_none());
    assert!(r.app.begin_empty_edit(empty).is_err());
    r.app.undo_step();
    assert_eq!(r.app.output_text(), Some(BLANK));
    assert_eq!(r.app.stats(), (1, 0, 0));
    assert_eq!(r.app.save_count(), 1);

    r.app.apply_step(RemoveEmpty);
    let empty = r.computed();
    r.app.begin_empty_edit(empty).unwrap();
    let editor = r.app.selected.ready().unwrap();
    r.app.accept_edit("新副本").unwrap();
    let draft = r.app.selected.ready().unwrap();
    assert_eq!(r.app.output_text(), Some("新副本"));
    assert!(r.app.is_draft() && r.app.can_save_copy());
    for invalid in [empty, editor] {
        assert!(r.app.submit(Intent::Copy, invalid).is_err());
    }
    assert_eq!(r.app.stats(), (1, 0, 0));
    assert_eq!(r.app.count(), 1);
    r.app.submit(Intent::Copy, draft).unwrap();
    r.accepted();
    assert_eq!(
        r.host.0.lock().unwrap().last,
        Some(("新副本".into(), WriteMode::User))
    );
    assert_eq!(
        r.app.row(source.entry).unwrap().inline().unwrap().text,
        BLANK
    );
    assert_eq!(r.app.save_count(), 1);
}

#[test]
fn t20_a_line_ending_is_not_empty_and_revocation_retires_the_whole_edit() {
    let mut r = Rig::previewing(" \r\n \t");
    r.app.apply_step(TrimLines);
    let prior = r.computed();
    assert_eq!(r.app.output_text(), Some("\r\n"));
    assert!(!r.app.can_edit_empty() && r.app.begin_empty_edit(prior).is_err());
    r.app.apply_step(RemoveEmpty);
    let empty = r.computed();
    assert!(
        r.app
            .preview()
            .unwrap()
            .error
            .as_deref()
            .unwrap()
            .contains("1 行 → 0 行")
    );
    r.app.set_bypass(true);
    assert!(!r.app.can_edit_empty());
    r.app.set_bypass(false);
    let later = r.computed();
    assert!(r.app.begin_empty_edit(empty).is_err());
    r.app.begin_empty_edit(later).unwrap();
    r.app.cancel_edit();
    r.app.undo_step();
    r.computed();
    assert_eq!(r.app.output_text(), Some("\r\n"));
    r.app.apply_step(RemoveEmpty);
    let latest = r.computed();
    r.app.begin_empty_edit(latest).unwrap();
    (r.signal)(NativeEvent::Lock);
    assert!(r.app.accept_edit("late").is_err());
    r.app.pump();
    assert!(!r.app.editing_copy() && r.app.preview().is_none());
    assert_eq!(r.app.stats(), (1, 0, 0));
}

#[test]
fn t20_a_failure_or_empty_template_is_not_a_cleanup_and_confirmed_fills_remain_private() {
    use cliploom::template::catalog::Change;
    let mut r = Rig::previewing("{broken");
    r.app.apply_step(PrettyJson);
    let fail = r.computed();
    assert!(!r.app.can_edit_empty() && r.app.begin_empty_edit(fail).is_err());
    r.app.show_settings();
    r.app
        .change_template(Change::Create {
            name: "可选字段".into(),
            body: "{{备注?}}".into(),
        })
        .unwrap();
    r.settle();
    let def = r.app.templates().current()[0].clone();
    r.app.open(Invocation::default());
    r.app.open_preview();
    r.app
        .try_template(def.id, def.revision, &[Some("".into())])
        .unwrap();
    let trial = r.computed();
    assert!(!r.app.can_edit_empty() && r.app.begin_empty_edit(trial).is_err());
    assert!(r.app.confirm_template().is_err());
    r.app
        .try_template(def.id, def.revision, &[Some("　".into())])
        .unwrap();
    r.computed();
    r.app.confirm_template().unwrap();
    r.app.apply_step(Trim);
    let key = r.computed();
    r.app.begin_empty_edit(key).unwrap();
    r.app.accept_edit("仍受限").unwrap();
    assert!(r.app.transient_output() && !r.app.can_save_copy());
    assert!(r.app.save_copy(r.app.selected.ready().unwrap()).is_err());
    assert_eq!(r.app.stats(), (1, 0, 0));
    assert_eq!(r.app.count(), 1);
}
