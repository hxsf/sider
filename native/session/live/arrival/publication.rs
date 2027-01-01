//! T31/T32. Force both sides of a publication using the real storage queue.
use super::*;
use crate::{
    rules::{Sample, Spec, book::Change},
    storage::Read,
};
use std::sync::mpsc;

const LIMIT: Duration = Duration::from_secs(5);

fn reviewed() -> (Session<Device>, u64, Spec) {
    let mut s = started(true);
    s.open(Invocation::default());
    s.show_settings();
    s.change_rule(Change::Draft {
        id: None,
        spec: Spec::default(),
    })
    .unwrap();
    until(&mut s, |s| !s.is_saving());
    let spec = s.rules().record(1).unwrap().draft.clone().unwrap();
    let request = s
        .simulate_rule(
            Change::Publish(1),
            &Sample {
                text: "https://example.com/?utm_source=isolated".into(),
                ..Sample::default()
            },
        )
        .unwrap();
    until(&mut s, |s| s.simulation().is_some_and(|r| r.positive));
    (s, request, spec)
}

// The owner's first permit check on this empty, independent read holds
// later edits outside the transaction. It does not delay the coordinator.
pub(super) fn hold_owner(s: &mut Session<Device>) -> mpsc::Sender<()> {
    let main = thread::current().id();
    let (entered, waiting) = mpsc::channel();
    let (release, go) = mpsc::channel();
    let once = Mutex::new(Some(go));
    s.local
        .worker
        .as_mut()
        .unwrap()
        .try_read(
            Read::Search(vec![], String::new()),
            Arc::new(move || {
                if thread::current().id() != main
                    && let Some(go) = once.lock().unwrap().take()
                {
                    entered.send(()).unwrap();
                    return go.recv_timeout(LIMIT).is_ok();
                }
                true
            }),
        )
        .unwrap();
    waiting.recv_timeout(LIMIT).unwrap();
    release
}

#[test]
fn t32_sample_edited_after_submission_but_before_permission_retires_publication() {
    let (mut s, request, draft) = reviewed();
    let release = hold_owner(&mut s);
    let old = s.epoch().lease();
    s.publish_rule(request).unwrap();
    assert!(s.updating_rules() && !s.primed() && !old.valid());
    s.reset_rule_sample();
    release.send(()).unwrap();
    until(&mut s, |s| !s.is_saving() && s.primed());
    let record = s.rules().record(1).unwrap();
    assert!(record.published().is_none() && !record.enabled);
    assert!(record.draft.as_ref() == Some(&draft));
    assert!(s.publish_rule(request).is_err() && !old.valid());
    assert_eq!(s.stats(), (0, 0, 0));
}

#[test]
fn t31_new_draft_before_permission_replaces_only_the_unpublished_draft() {
    let (mut s, request, mut draft) = reviewed();
    let release = hold_owner(&mut s);
    s.publish_rule(request).unwrap();
    draft.name = "edited before permission".into();
    let result = s.change_rule(Change::Draft {
        id: Some(1),
        spec: draft.clone(),
    });
    release.send(()).unwrap();
    result.unwrap();
    until(&mut s, |s| !s.is_saving() && s.primed());
    let record = s.rules().record(1).unwrap();
    assert!(record.published().is_none() && !record.enabled);
    assert!(record.draft.as_ref() == Some(&draft));
    assert!(s.publish_rule(request).is_err());
    assert_eq!(s.stats(), (0, 0, 0));
}

#[test]
fn t31_after_permission_keep_the_new_draft_and_publish_only_the_reviewed_version() {
    let (mut s, request, reviewed) = reviewed();
    let (held, deliver) = s.local.worker.as_mut().unwrap().intercept_replies();
    let old = s.epoch().lease();
    s.publish_rule(request).unwrap();
    let committed = held.recv_timeout(LIMIT).unwrap();
    assert!(matches!(
        committed.result,
        Ok(Response::Committed(_, Effect::Rules, ..))
    ));
    assert!(s.rules().record(1).unwrap().published().is_none());
    assert!(!old.valid() && !s.primed());
    s.reset_rule_sample();
    let mut draft = reviewed.clone();
    draft.name = "edited after permission".into();
    s.change_rule(Change::Draft {
        id: Some(1),
        spec: draft.clone(),
    })
    .unwrap();
    let saved = held.recv_timeout(LIMIT).unwrap();
    assert!(matches!(
        saved.result,
        Ok(Response::Committed(_, Effect::Rules, ..))
    ));
    deliver.send(committed).unwrap();
    s.pump();
    assert!(s.updating_rules() && !s.primed() && !old.valid());
    deliver.send(saved).unwrap();
    until(&mut s, |s| !s.is_saving() && s.primed());
    let record = s.rules().record(1).unwrap();
    assert!(record.published() == Some(&reviewed) && record.enabled);
    assert!(record.draft.as_ref() == Some(&draft));
    assert!(s.publish_rule(request).is_err() && !old.valid());
    assert_eq!(s.stats(), (0, 0, 0));
}
