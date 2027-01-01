//! Manual saves use the real writer. Only the provider and storage are fixtures.
use super::publication::hold_owner;
use super::*;
use crate::{
    rules::{Sample, Spec, book::Change, conditions::Field},
    runtime::budget::{Charge, THUMB, Task},
};
const MIB: usize = 1024 * 1024;
#[test]
fn full_render_and_stale_reads_cannot_drop_manual_entry() {
    fn sized_png(size: usize, marker: u8) -> Payload {
        let mut png = picture::fixture().image.unwrap().bytes.to_vec();
        let mut chunk = ((size - png.len() - 12) as u32).to_be_bytes().to_vec();
        chunk.extend_from_slice(b"npAg");
        chunk.resize(size - png.len() - 4, marker);
        chunk.extend(crc32fast::hash(&chunk[4..]).to_be_bytes());
        png.splice(33..33, chunk);
        assert_eq!(png.len(), size);
        Payload::picture(picture::ImageKind::Png, png).unwrap()
    }
    let mut s = started(true);
    for (n, size) in [11 * MIB, 11 * MIB, 7 * MIB - THUMB]
        .into_iter()
        .enumerate()
    {
        publish(&s, sized_png(size, n as u8));
        until(&mut s, |s| s.count() == n + 1 && !s.is_saving());
    }
    s.open(Invocation {
        generation: Some(4),
        target: None,
    });
    until(&mut s, |s| s.selected_row().is_some());
    assert_eq!(s.selected.entry(), Some(43));
    // Two worker latches only. All charges here come from stored pictures
    // and real Session paths, without a fabricated quota or permission.
    let decoder = picture::hold_decoder();
    assert!(s.picture(43, false).is_none());
    let release = hold_owner(&mut s);
    s.select(42);
    s.select(41);
    let held = s.workers.budget.levels().2;
    s.begin_edit(false).unwrap();
    s.accept_edit("unsaved draft").unwrap();
    assert!(s.can_save_copy() && s.is_draft());
    let put = s.save_copy(s.selected.ready().unwrap());
    release.send(()).unwrap();
    drop(decoder);
    assert_eq!(put, Ok(()));
    assert!(s.is_draft() && !s.library_blocked());
    // 7 MiB for the render and 22 MiB for one cold read. Previously both
    // reads consumed the full 51 MiB, sending even a short save to recovery.
    assert_eq!(held, 29 * MIB);
    until(&mut s, |s| !s.is_saving() && s.count() == 4);
    assert_eq!(s.history.get(44).unwrap().excerpt(), "unsaved draft");
    assert_eq!(s.save_count(), 4);
    assert_eq!(s.stats(), (3, 0, 0));
}

// In addition to the background allowance, occupy the foreground reserve
// to exercise rejection both before and after a real rules-worker roundtrip.
fn pressure(s: &Session<Device>) -> Vec<Charge> {
    [
        (Task::Read, 24),
        (Task::Read, 24),
        (Task::Selection, 1),
        (Task::Foreground, 2),
    ]
    .into_iter()
    .map(|(kind, n)| s.workers.budget.claim(kind, n * MIB).unwrap())
    .collect()
}

fn entry(check: bool) -> Session<Device> {
    let mut s = started(true);
    s.open(Invocation::default());
    if check {
        s.show_settings();
        let mut spec = Spec {
            hook: Hook::Block,
            steps: vec![],
            stop: false,
            ..Default::default()
        };
        spec.conditions.tests[0].field = Field::Contains;
        spec.conditions.tests[0].value = "deny".into();
        s.change_rule(Change::Draft { id: None, spec }).unwrap();
        until(&mut s, |s| !s.is_saving());
        let request = s
            .simulate_rule(
                Change::Publish(1),
                &Sample {
                    text: "deny".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        until(&mut s, |s| s.simulation().is_some_and(|r| r.positive));
        s.publish_rule(request).unwrap();
        until(&mut s, |s| s.primed() && !s.is_saving());
        s.open(Invocation::default());
    }
    s.begin_edit(false).unwrap();
    s.accept_edit("retain me").unwrap();
    assert!(s.can_save_copy());
    s
}

#[test]
fn a_busy_save_before_or_after_policy_checks_preserves_the_same_draft_for_retry() {
    for (check, after_check) in [(false, false), (true, false), (true, true)] {
        let mut s = entry(check);
        let view = s.selected.ready().unwrap();
        let assessed = if after_check {
            s.save_copy(view).unwrap();
            assert!(s.checking_manual());
            let checked = s
                .workers
                .messages
                .recv_timeout(Duration::from_secs(5))
                .unwrap();
            assert!(matches!(checked, Message::Processed(_)));
            Some(checked)
        } else {
            None
        };
        let held = pressure(&s);
        if let Some(msg) = assessed {
            s.receive(msg);
        } else {
            assert_eq!(s.save_copy(view), Err(Fault::Busy));
        }
        assert!(s.message.is_some_and(|m| m.contains("稍后重试")));
        assert!(s.is_draft() && s.can_save_copy() && s.primed() && !s.library_blocked());
        assert_eq!(s.output_text(), Some("retain me"));
        assert_eq!((s.count(), s.save_count()), (0, 0));
        drop(held);
        assert_eq!(s.save_copy(view), Err(Fault::Expired));
        assert!(s.message.is_some_and(|note| note.contains("稍后重试")));
        s.save_copy(s.selected.ready().unwrap()).unwrap();
        until(&mut s, |s| !s.is_saving() && s.count() == 1);
        assert_eq!(s.save_count(), 1);
        assert_eq!(s.history.snapshot()[0].excerpt(), "retain me");
        assert_eq!(s.stats(), (0, 0, 0));
    }
}

#[test]
fn a_guarded_save_fits_the_same_single_copy_reserve() {
    let mut s = entry(true);
    let mut held = pressure(&s);
    drop(held.pop());
    assert_eq!(s.workers.budget.levels().2, 49 * MIB);
    s.save_copy(s.selected.ready().unwrap()).unwrap();
    assert!(s.checking_manual());
    until(&mut s, |s| !s.is_saving() && s.count() == 1);
    assert_eq!(s.save_count(), 1);
    assert_eq!(s.history.snapshot()[0].excerpt(), "retain me");
    assert_eq!(s.stats(), (0, 0, 0));
}

#[test]
fn late_queue_pressure_cannot_overwrite_the_next_edit() {
    let mut s = entry(true);
    s.save_copy(s.selected.ready().unwrap()).unwrap();
    let checked = s
        .workers
        .messages
        .recv_timeout(Duration::from_secs(5))
        .unwrap();
    assert!(matches!(checked, Message::Processed(_)));
    s.begin_edit(true).unwrap();
    s.accept_edit("different draft").unwrap();
    let _pressure = pressure(&s);
    s.receive(checked);
    assert_eq!(s.output_text(), Some("different draft"));
    assert!(s.is_draft() && s.can_save_copy());
    assert_eq!(s.message, None);
    assert_eq!((s.count(), s.save_count()), (0, 0));
}

#[test]
fn a_missing_storage_owner_remains_a_real_error() {
    let mut s = entry(false);
    s.local.worker.as_mut().unwrap().close();
    assert_eq!(
        s.save_copy(s.selected.ready().unwrap()),
        Err(Fault::Unavailable)
    );
    assert!(s.library_blocked() && s.library_note().unwrap().contains("读写失败"));
}

#[test]
fn full_body_budget_does_not_evict_the_template_or_next_rule_draft() {
    use crate::template::catalog::Change as TemplateChange;
    let mut s = started(true);
    s.open(Invocation::default());
    s.show_settings();
    let _held = pressure(&s);
    s.change_template(TemplateChange::Create {
        name: "独立模板".into(),
        body: "{{内容}}".into(),
    })
    .unwrap();
    until(&mut s, |s| !s.is_saving());
    s.change_rule(Change::Draft {
        id: None,
        spec: Spec::default(),
    })
    .unwrap();
    until(&mut s, |s| !s.is_saving());
    let request = s
        .simulate_rule(
            Change::Publish(1),
            &Sample {
                text: "https://example.com/?utm_source=isolated".into(),
                ..Default::default()
            },
        )
        .unwrap();
    until(&mut s, |s| s.simulation().is_some_and(|r| r.positive));
    let (held, deliver) = s.local.worker.as_mut().unwrap().intercept_replies();
    s.publish_rule(request).unwrap();
    let committed = held.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(matches!(
        committed.result,
        Ok(Response::Committed(_, Effect::Rules, ..))
    ));
    let mut next = s.rules().record(1).unwrap().draft.clone().unwrap();
    next.name = "下一份草稿".into();
    s.change_rule(Change::Draft {
        id: Some(1),
        spec: next.clone(),
    })
    .unwrap();
    let saved = held.recv_timeout(Duration::from_secs(5)).unwrap();
    deliver.send(committed).unwrap();
    deliver.send(saved).unwrap();
    until(&mut s, |s| !s.is_saving() && s.primed());
    let item = s.rules().record(1).unwrap();
    assert!(item.published().is_some_and(|p| p.name != next.name));
    assert!(item.draft.as_ref() == Some(&next));
    assert_eq!(s.templates().current()[0].name, "独立模板");
}
