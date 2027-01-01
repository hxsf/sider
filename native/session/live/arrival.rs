//! §19 / T09, T15. Use actual capture jobs and a real per-session SQL store,
//! with an in-memory source and a latch on the same single decoder as preview.
use super::*;
use crate::{
    picture,
    storage::{Effect, ReadResult, Response},
};
use std::{sync::Mutex, thread};
mod before_save;
mod expiry;

mod publication;
mod recovery;
mod refine;
mod save_pressure;
mod wake_handoff;

#[derive(Clone)]
struct Device(Arc<Mutex<(u64, Payload, Sink)>>);
impl Host for Device {
    fn start(sink: Sink) -> Result<Self, Fault> {
        Ok(Self(Arc::new(Mutex::new((
            1,
            Payload::plain("baseline"),
            sink,
        )))))
    }
    fn clipboard(&self) -> Arc<dyn Clipboard> {
        Arc::new(self.clone())
    }
    fn bind(&mut self, _: Binding, _: Option<Key>) -> Result<(), Fault> {
        Ok(())
    }
    fn tray_available(&self) -> bool {
        true
    }
    fn current_generation(&self) -> Option<u64> {
        Some(self.0.lock().unwrap().0)
    }
    fn send_available(&self) -> bool {
        false
    }
    fn released(&self) -> bool {
        true
    }
    fn restore(&mut self, _: &Target) -> Result<(), Fault> {
        unreachable!()
    }
    fn focused(&self, _: &Target) -> bool {
        false
    }
    fn focus_permit(&self, _: &Target) -> Permit {
        unreachable!()
    }
    fn send(&mut self, _: &Target, _: u64, _: &Permit) -> Sent {
        unreachable!()
    }
}

impl Clipboard for Device {
    fn metadata(&self) -> Result<Meta, Fault> {
        let b = self.0.lock().unwrap();
        Ok(Meta {
            origin: Origin::Verified("Fixture".into()),
            generation: b.0,
            sensitive: false,
            own: false,
            complete: false,
            html: b.1.html.is_some(),
            text: b.1.image.is_none(),
            image: b.1.image.as_ref().map(|p| p.kind),
        })
    }
    fn read(&self, meta: &Meta, permit: &Permit) -> Result<Payload, Fault> {
        let b = self.0.lock().unwrap();
        if !permit() || meta.generation != b.0 {
            return Err(Fault::Expired);
        }
        Ok(b.1.clone())
    }
    fn write(&self, _: u64, _: &Payload, _: WriteMode, _: &Permit) -> Written {
        unreachable!()
    }
}

fn publish(s: &Session<Device>, data: Payload) {
    let mut b = s.host.as_ref().unwrap().0.lock().unwrap();
    b.0 += 1;
    b.1 = data;
    // Two notifications for one generation still admit a single event.
    (b.2)(NativeEvent::Changed);
    (b.2)(NativeEvent::Changed);
}
fn until(s: &mut Session<Device>, done: impl Fn(&Session<Device>) -> bool) {
    let end = Instant::now() + Duration::from_secs(8);
    loop {
        s.pump();
        assert!(!s.library_blocked(), "{:?}", s.library_note());
        if done(s) {
            return;
        }
        assert!(
            Instant::now() < end,
            "expected the unblocked lane to make progress"
        );
        thread::park_timeout(end.saturating_duration_since(Instant::now()));
    }
}
fn started(persistent: bool) -> Session<Device> {
    let main = thread::current();
    let wake = Wake::new(move || main.unpark());
    let mut s = if persistent {
        let mut s = Session::start_library_fixture(wake).unwrap();
        until(&mut s, |s| !s.is_saving() && !s.library_loading());
        s.enable_library();
        s
    } else {
        let mut s = Session::start(wake, None).unwrap();
        s.set_recording(Recording::On);
        s
    };
    until(&mut s, |s| s.primed() && !s.is_saving());
    s.set_images(true);
    until(&mut s, |s| s.primed() && !s.is_saving());
    s.dismiss();
    s.live.next_observation = 40;
    s
}

// The watcher retires its lease before the coordinator sees its notification.
// A concurrent user action can supersede that notification, even before quit.
fn reopen_after_read(
    fault: Option<Fault>,
    locking: bool,
    action: impl FnOnce(&mut Session<Device>),
) -> crate::storage::Settings {
    let main = thread::current();
    let wake = Wake::new(move || main.unpark());
    crate::storage::reopen_after(wake.clone(), locking, |port| {
        let mut s = Session::<Device>::start(wake, None).unwrap();
        s.local.worker = Some(port);
        s.enqueue(Command::Discover, true);
        until(&mut s, |s| s.is_saved() && s.primed() && !s.is_saving());
        let delayed = fault.map(|cause| {
            let token = s
                .watch_lease
                .as_ref()
                .unwrap()
                .revoke_current(cause)
                .unwrap();
            match cause {
                Fault::ReadDenied => Message::ReadDenied(token),
                Fault::ReadStalled => Message::ReadStalled(token),
                _ => unreachable!(),
            }
        });
        action(&mut s);
        if !s.quit {
            if let Some(message) = delayed {
                s.receive(message);
            }
            s.stop();
        }
        assert_eq!(s.stats(), (0, 0, 0));
    })
}

#[test]
fn t14_reader_pause_survives_a_send_change_and_a_clean_restart() {
    for (fault, expected) in [
        (None, Recording::On),
        (Some(Fault::ReadStalled), Recording::Paused),
        (Some(Fault::ReadDenied), Recording::Paused),
    ] {
        let saved = reopen_after_read(fault, false, |s| {
            s.set_send(true);
            s.set_send(false);
            assert_eq!(s.recording, expected);
            assert_eq!(s.is_saving(), fault.is_some());
        });
        assert_eq!(saved.recording, expected);
        assert_eq!(saved.panel_key, Some(Key::B));
    }
}

#[test]
fn t14_reader_pause_is_ordered_after_a_queued_change_to_image_settings() {
    let saved = reopen_after_read(Some(Fault::ReadDenied), false, |s| s.set_images(true));
    assert!(saved.images);
    assert_eq!(saved.recording, Recording::Paused);
}

#[test]
fn t14_reader_pause_before_quit_reaches_disk_without_a_ui_turn() {
    let saved = reopen_after_read(Some(Fault::ReadStalled), false, Session::stop);
    assert_eq!(saved.recording, Recording::Paused);
}

#[test]
fn t14_reader_pause_before_lock_reaches_disk_before_suspending_the_owner() {
    let saved = reopen_after_read(Some(Fault::ReadDenied), true, |s| {
        s.native_event(NativeEvent::Lock);
    });
    assert_eq!(saved.recording, Recording::Paused);
}

#[test]
fn t14_reader_pause_cannot_downgrade_a_full_stop_or_override_explicit_resume() {
    let stopped = reopen_after_read(Some(Fault::ReadStalled), false, |s| {
        (s.workers.signals.native)(NativeEvent::StopAll);
        s.stop();
    });
    assert_eq!(stopped.recording, Recording::Stopped);
    let resumed = reopen_after_read(Some(Fault::ReadDenied), false, |s| {
        s.set_send(false);
        assert!(s.is_saving() && s.recording == Recording::Paused);
        s.set_recording(Recording::On);
        until(s, |s| s.primed() && !s.is_saving());
    });
    assert_eq!(resumed.recording, Recording::On);
}

#[test]
fn t14_reader_pause_during_library_enable_precedes_an_immediate_quit() {
    let main = thread::current();
    let mut s = Session::<Device>::start_library_fixture(Wake::new(move || main.unpark())).unwrap();
    until(&mut s, |s| !s.library_loading() && !s.is_saving());
    s.set_recording(Recording::On);
    until(&mut s, |s| s.primed());
    s.watch_lease
        .as_ref()
        .unwrap()
        .revoke_current(Fault::ReadDenied)
        .unwrap();
    let (receipts, _hold) = s.local.worker.as_mut().unwrap().intercept_replies();
    s.enable_library();
    assert!(s.library_loading() && !s.primed());
    s.stop();
    let next = || {
        receipts
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .result
    };
    assert!(matches!(next(), Ok(Response::Loaded(..))));
    assert!(matches!(
        next(),
        Ok(Response::Committed(_, Effect::Control, _, _))
    ));
    assert!(matches!(
        receipts.recv_timeout(Duration::from_secs(5)),
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
    ));
}

#[test]
fn t09_t15_slow_image_41_cannot_block_or_retarget_visible_text_42() {
    for persistent in [false, true] {
        let mut s = started(persistent);
        let guard = picture::hold_decoder();
        publish(&s, picture::fixture());
        until(&mut s, |s| s.live.observations.contains_key(&41));
        publish(&s, Payload::plain("usable immediately"));
        until(&mut s, |s| s.count() == 1 && !s.is_saving());
        s.open(Invocation {
            generation: Some(3),
            target: None,
        });
        let selected = s
            .selected
            .ready()
            .expect("ready before releasing the decoder");
        assert_eq!(selected.entry, 42);
        assert_eq!(s.matching(), [42]);
        assert_eq!(s.last_saved_event(), Some(42));
        assert_eq!(s.new_items(), 0);
        assert_eq!(
            s.history.get(42).unwrap().inline().unwrap().text,
            "usable immediately"
        );
        drop(guard);
        until(&mut s, |s| s.count() == 2 && !s.is_saving());
        assert!(s.history.get(41).unwrap().picture_meta().is_some());
        assert!(s.history.get(41).unwrap().committed > s.history.get(42).unwrap().committed);
        assert_eq!(s.latest, Some((3, 42)));
        assert_eq!(s.last_saved_event(), Some(41));
        assert_eq!(s.save_count(), 2);
        assert_eq!(s.matching(), [42]);
        assert_eq!(s.selected.ready(), Some(selected));
        assert_eq!(s.new_items(), 1);
        s.refresh();
        assert_eq!(s.matching(), [42, 41]);
        assert_eq!(s.new_items(), 0);
        assert!(s.selected.entry().is_none());
        s.delete_entry(41);
        until(&mut s, |s| s.count() == 1 && !s.is_saving());
        s.refresh();
        assert_eq!(s.matching(), [42]);
        assert_eq!(s.save_count(), 2);
        assert_eq!(s.stats(), (2, 0, 0));
        assert_eq!(s.send_attempt_count, 0);
    }
}

#[test]
fn t04_t14_t15_clearing_during_admission_blocks_the_old_image_and_does_not_reuse_its_id() {
    let mut s = started(true);
    let guard = picture::hold_decoder();
    publish(&s, picture::fixture());
    until(&mut s, |s| s.live.observations.contains_key(&41));
    s.open(Invocation {
        generation: Some(2),
        target: None,
    });
    s.clear_unstarred();
    until(&mut s, |s| s.primed() && !s.is_saving());
    drop(guard);
    publish(&s, picture::fixture());
    until(&mut s, |s| s.count() == 1 && !s.is_saving());
    s.refresh();
    assert_eq!(s.matching(), [42]);
    assert_eq!(s.last_saved_event(), Some(42));
    assert_eq!(s.save_count(), 1);
    assert!(s.history.get(41).is_none());
    assert_eq!(s.stats(), (2, 0, 0));
}

#[test]
fn t04_t14_t15_clear_before_first_image_dequeue_reuses_only_the_revoked_slot() {
    let mut s = started(true);
    // The first request is queued, but the new thread has not yet run.
    // Unlike holding the decoder, this also fixes the first dequeue order.
    let start = s.workers.defer_image_worker();
    publish(&s, picture::fixture());
    until(&mut s, |s| s.live.observations.contains_key(&41));
    assert!(s.workers.budget.levels().2 > 0);
    s.open(Invocation::default());
    s.clear_unstarred();
    until(&mut s, |s| s.primed() && !s.is_saving());
    assert!(s.live.observations.is_empty());
    assert_eq!(s.workers.budget.levels(), (0, 0, 0));
    publish(&s, picture::fixture());
    until(&mut s, |s| s.live.next_observation == 42);
    assert_eq!(s.capture_issue, None);
    assert!(s.live.observations.contains_key(&42));

    // Rebuilding the baseline alone does not revoke this second admission.
    // No replacement, extra waiter or delayed retry is allowed for 43.
    let charge = s.workers.budget.levels();
    s.resume_monitor();
    until(&mut s, |s| s.primed());
    assert_eq!(s.workers.budget.levels(), charge);
    publish(&s, picture::fixture());
    until(&mut s, |s| s.live.next_observation == 43);
    assert_eq!(s.capture_issue, Some(Fault::Busy));
    assert_eq!(s.live.observations.len(), 1);
    assert!(s.live.observations.contains_key(&42));
    let worker = thread::spawn(start);
    until(&mut s, |s| s.count() == 1 && !s.is_saving());
    assert_eq!(s.capture_issue, Some(Fault::Busy));
    assert_eq!(s.workers.budget.levels(), (0, 0, 0));
    s.refresh();
    assert_eq!(s.matching(), [42]);
    assert_eq!(s.last_saved_event(), Some(42));
    assert_eq!(s.save_count(), 1);
    assert_eq!(s.stats(), (3, 0, 0));
    drop(s);
    worker.join().unwrap();
}

#[test]
fn t14_t15_an_already_committed_event_is_counted_but_never_redisplayed_after_clear() {
    let mut s = started(true);
    let (receipts, deliver) = s.local.worker.as_mut().unwrap().intercept_replies();
    s.observed_copy(
        19,
        Snapshot {
            data: Payload::plain("do not restore"),
            origin: Origin::Verified("Example".into()),
            protected: false,
            complete: false,
        },
    );
    let receipt = receipts.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(matches!(
        receipt.result,
        Ok(Response::Committed(
            _,
            Effect::Captured { generation: 19, .. },
            _,
            _
        ))
    ));
    assert_eq!(s.save_count(), 1);
    assert_eq!(s.count(), 0);
    assert!(s.is_saving());
    s.clear();
    let cleared = receipts.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(matches!(
        cleared.result,
        Ok(Response::Committed(_, Effect::Control, _, _))
    ));
    // Even when both transactions have completed, the old receipt must
    // not flash the cleared entry for one frame before the second arrives.
    deliver.send(receipt).unwrap();
    s.pump();
    assert!(s.is_saving() && s.count() == 0 && s.matching().is_empty());
    assert_eq!(s.last_saved_event(), None);
    assert!(s.selected.ready().is_none());
    deliver.send(cleared).unwrap();
    until(&mut s, |s| s.primed() && !s.is_saving());
    s.refresh();
    assert_eq!(s.save_count(), 1);
    assert_eq!(s.count(), 0);
    assert_eq!(s.new_items(), 0);
}

#[test]
fn a_stale_or_future_observation_cannot_emit_a_phantom_commit() {
    for invalid in [
        now_ms().saturating_sub(RETENTION_MS),
        now_ms().saturating_add(86_400_000),
    ] {
        let mut h = History::persistent();
        let mut stamp = RecordStamp::new(1);
        stamp.created_ms = invalid;
        assert_eq!(
            h.record_at(
                stamp,
                Payload::plain("discard"),
                Origin::Unknown,
                false,
                vec![]
            ),
            Err(Fault::Expired)
        );
        assert_eq!(
            (h.newest(), h.committed(), h.len(), h.total_bytes()),
            (0, 0, 0, 0)
        );
        assert_eq!(
            h.insert(Payload::plain("received"), Origin::Unknown, false),
            Ok(1)
        );
    }
}

#[test]
fn t35_shared_text_fits_one_receipt_but_source_and_query_stay_independent() {
    let mut s = started(true);
    let text = format!("{}TAIL", "x".repeat(FORMAT_LIMIT / 2));
    for (generation, app) in [(2, "Notes"), (3, "Editor"), (4, "Notes")] {
        s.observed_copy(
            generation,
            Snapshot {
                data: Payload::plain(&text),
                origin: Origin::Inferred(app.into()),
                protected: false,
                complete: false,
            },
        );
        until(&mut s, |s| !s.is_saving());
    }
    s.open(Invocation::default());
    until(&mut s, |s| s.selected_row().is_some());
    assert_eq!(s.matching(), [43, 42, 41]);
    assert_eq!(s.history.total_bytes(), text.len());
    let (receipts, deliver) = s.local.worker.as_mut().unwrap().intercept_replies();
    let start = |s: &mut Session<Device>, query: &str, ids: &[u64]| {
        s.query = query.into();
        s.apply_filter();
        s.pump();
        let reply = receipts.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(
            matches!(&reply.result, Ok(Response::Read(Ok(ReadResult::Found { ids: found, .. }))) if found == ids)
        );
        reply
    };
    let old = start(&mut s, "tail", &[43, 42, 41]);
    let current = start(&mut s, "editor", &[42]);
    deliver.send(old).unwrap();
    s.pump();
    assert!(s.searching() && s.matching().is_empty());
    deliver.send(current).unwrap();
    s.pump();
    assert!(!s.searching() && s.selected.entry().is_none());
    assert_eq!(s.matching(), [42]);
    assert_eq!(s.workers.budget.levels(), (0, 0, 0));
    assert_eq!(s.stats(), (0, 0, 0));
}

#[test]
fn t35_a_completed_detail_cannot_unlock_the_same_card_after_reopening() {
    let mut s = started(true);
    let body = "合成内容".repeat(150);
    publish(&s, Payload::plain(body.clone()));
    until(&mut s, |s| s.count() == 1 && !s.is_saving());
    let (receipts, deliver) = s.local.worker.as_mut().unwrap().intercept_replies();
    s.open(Invocation::default());
    let before = s.selected.ready().unwrap();
    let old = receipts.recv_timeout(Duration::from_secs(5)).unwrap();
    let Ok(Response::Read(Ok(ReadResult::Detail(row)))) = &old.result else {
        panic!("expected a complete detail before cancellation");
    };
    let discarded = Arc::downgrade(row.inline().unwrap());
    s.dismiss();
    s.open(Invocation::default());
    let waiting = s.selected.ready().unwrap();
    assert_eq!(before.entry, waiting.entry);
    assert_ne!(before, waiting);
    let fresh = receipts.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(fresh.number > old.number);
    deliver.send(old).unwrap();
    s.pump();
    assert!(discarded.upgrade().is_none());
    assert!(s.detail_loading() && s.selected_row().is_none());
    assert_eq!(s.selected.ready(), Some(waiting));
    assert_eq!(s.submit(Intent::Copy, before), Err(Fault::Expired));
    assert_eq!(s.submit(Intent::Copy, waiting), Err(Fault::Busy));
    deliver.send(fresh).unwrap();
    until(&mut s, |s| !s.detail_loading());
    assert_eq!(s.output_text(), Some(body.as_str()));
    assert_eq!(s.submit(Intent::Copy, waiting), Err(Fault::Expired));
    assert_eq!(s.stats(), (1, 0, 0));
}

// Inject a failure through the same port. An explicit retry must issue
// another detail request without repeating the user's copy gesture.
#[test]
fn t35_failed_detail_waits_for_explicit_retry_and_retires_the_old_reply() {
    let mut s = started(true);
    let body = "样本".repeat(270);
    publish(&s, Payload::plain(body.clone()));
    until(&mut s, |s| s.count() == 1 && !s.is_saving());
    let (receipts, deliver) = s.local.worker.as_mut().unwrap().intercept_replies();
    s.open(Invocation::default());
    assert!(s.detail_loading() && s.selected_row().is_none() && !s.is_saving());
    let old = s.selected.ready().unwrap();
    let mut failed = receipts.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(matches!(
        failed.result,
        Ok(Response::Read(Ok(ReadResult::Detail(_))))
    ));
    let number = failed.number;
    failed.result = Ok(Response::Read(Err(Fault::Unavailable)));
    deliver.send(failed).unwrap();
    s.pump();
    assert!(s.detail_failed() && !s.detail_loading());
    assert!(s.submit(Intent::Copy, old).is_err());
    s.open_preview();
    assert_eq!(s.screen, Screen::Cards);
    assert!(s.begin_edit(true).is_err());
    assert_eq!(s.stats(), (1, 0, 0));
    s.retry_detail();
    let retried = s.selected.ready().unwrap();
    assert!(s.detail_loading() && old != retried);
    let success = receipts.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(success.number > number);
    deliver.send(success).unwrap();
    until(&mut s, |s| !s.detail_loading());
    assert!(!s.detail_failed());
    assert_eq!(s.output_text(), Some(body.as_str()));
    assert_eq!(s.submit(Intent::Copy, retried), Err(Fault::Expired));
    assert_eq!(s.stats(), (1, 0, 0));
    assert!(s.row(old.entry).unwrap().inline().is_none());
    let weak = Arc::downgrade(s.selected_row().unwrap().inline().unwrap());
    s.dismiss();
    assert!(weak.upgrade().is_none());
    assert_eq!(s.stats(), (1, 0, 0));
}

#[test]
fn pressure_skips_only_one_capture_and_never_arms_a_writeback() {
    use crate::runtime::budget::Task;
    let mut s = started(true);
    // A detail read, an already accepted render, and a rule evaluation
    // occupy the background allowance. No fabricated database failure.
    let held: Vec<_> = [(Task::Read, 24), (Task::Render, 12), (Task::Rule, 3)]
        .into_iter()
        .map(|(task, mib)| s.workers.budget.claim(task, mib * 1024 * 1024).unwrap())
        .collect();
    let stamp = s.reserve_entry().unwrap();
    s.local.capture = Some(1);
    s.live.note = Some("已按复制规则处理");
    s.live.pending = Some(Rewrite {
        generation: 1,
        data: Arc::new(Payload::plain("must not write")),
        lease: s.epoch().lease(),
        deadline: Instant::now() + OP_LIMIT,
    });
    s.persist_capture(
        stamp,
        1,
        Snapshot {
            data: Payload::plain("skipped"),
            origin: Origin::Unknown,
            protected: false,
            complete: false,
        },
        vec![],
        Default::default(),
    );
    assert!(s.live.pending.is_none() && s.local.capture.is_none());
    assert_eq!(s.capture_notice(), Some(("处理繁忙，这一条未保存", true)));
    assert!(s.primed() && !s.library_blocked() && !s.is_saving());
    assert_eq!((s.count(), s.save_count()), (0, 0));
    drop(held);
    publish(&s, Payload::plain("next"));
    until(&mut s, |s| s.count() == 1 && !s.is_saving());
    assert_eq!(s.capture_notice(), None);
    assert!(s.history.get(41).is_none());
    assert_eq!(s.history.get(42).unwrap().excerpt(), "next");
    assert_eq!(s.save_count(), 1);
    assert_eq!(s.stats(), (1, 0, 0));
    assert_eq!(s.send_attempt_count, 0);
}

#[test]
fn stalled_previews_bound_sql_readback_and_do_not_starve_a_selection_or_pause() {
    use crate::runtime::budget::RENDER;
    let mut s = started(true);
    for n in 0..RENDER + 3 {
        s.observed_copy(
            n as u64 + 2,
            Snapshot {
                data: picture::fixture(),
                origin: Origin::Verified(format!("Synthetic {n}")),
                protected: false,
                complete: false,
            },
        );
        until(&mut s, |s| s.count() == n + 1 && !s.is_saving());
    }
    s.open(Invocation::default());
    until(&mut s, |s| s.selected_row().is_some());
    let ids = s.matching().to_vec();
    assert_eq!(ids.len(), RENDER + 3);
    let decoder = picture::hold_decoder();
    // The same visible cards are requested every frame. Dirty/cold SQL
    // replies have to retain their queue position through the handoff.
    let until_at = Instant::now() + Duration::from_secs(5);
    while s.workers.budget.levels().1 < RENDER - 1 {
        for &id in &ids[1..] {
            assert!(s.picture(id, false).is_none());
        }
        s.pump();
        assert!(Instant::now() < until_at);
        thread::park_timeout(Duration::from_millis(1));
    }
    assert!(s.picture(ids[0], true).is_none());
    assert_eq!(s.workers.budget.levels().1, RENDER);
    // A second request at shelf size is the same work for a tiny source.
    assert!(s.picture(ids[0], false).is_none());
    assert_eq!(s.workers.budget.levels().1, RENDER);
    s.set_recording(Recording::Paused);
    until(&mut s, |s| {
        !s.is_saving() && s.recording == Recording::Paused
    });
    assert_eq!(s.stats(), (0, 0, 0));
    drop(decoder);
    // Cancelled work deliberately does not send a UI receipt per drop.
    while s.workers.budget.levels() != (0, 0, 0) {
        assert!(Instant::now() < until_at);
        s.pump();
        thread::park_timeout(Duration::from_millis(1));
    }
    assert_eq!(s.save_count(), (RENDER + 3) as u64);
}

#[test]
fn small_selected_picture_shares_one_render_between_the_shelf_and_detail() {
    let mut s = started(true);
    publish(&s, picture::fixture());
    until(&mut s, |s| s.count() == 1 && !s.is_saving());
    s.open(Invocation::default());
    until(&mut s, |s| s.selected_row().is_some());
    let id = s.selected.entry().unwrap();
    assert!(s.picture(id, true).is_none());
    until(&mut s, |s| s.can_copy_image());
    let shelf = s.picture(id, false).unwrap();
    let detail = s.picture(id, true).unwrap();
    assert!(Arc::ptr_eq(&shelf, &detail));
    assert_eq!(s.workers.budget.levels(), (0, 0, 0));
}

#[test]
fn full_capture_inbox_drops_the_body_but_reports_its_generation_and_recovers() {
    use crate::runtime::budget::Task;
    let mut s = started(true);
    let reading = s
        .workers
        .budget
        .claim(Task::Read, 24 * 1024 * 1024)
        .unwrap();
    let working = s
        .workers
        .budget
        .claim(Task::Selection, 15 * 1024 * 1024)
        .unwrap();
    publish(&s, picture::fixture());
    until(&mut s, |s| s.capture_issue == Some(Fault::Busy));
    assert_eq!(s.capture_notice(), Some(("处理繁忙，这一条未保存", true)));
    assert_eq!((s.count(), s.save_count()), (0, 0));
    drop((reading, working));
    publish(&s, Payload::plain("following event"));
    until(&mut s, |s| s.count() == 1 && !s.is_saving());
    assert_eq!(s.history.get(41).unwrap().excerpt(), "following event");
    assert_eq!(s.latest, Some((3, 41)));
    assert_eq!(s.capture_notice(), None);
    assert_eq!(s.stats(), (2, 0, 0));
}

#[test]
fn a_full_writer_rejects_one_background_body_without_failing_the_library() {
    let mut s = started(true);
    let offer = |s: &mut Session<Device>, generation| {
        s.observe(Ok(Observation::Captured(
            generation,
            Snapshot {
                data: Payload::plain(format!("item {generation}")),
                origin: Origin::Unknown,
                protected: false,
                complete: false,
            },
        )));
    };
    // Keep the first 16 receipts unconsumed. The real owner may already
    // have committed, but this never releases a slot before delivery.
    for generation in 2..=17 {
        offer(&mut s, generation);
        assert!(s.capture_issue.is_none());
    }
    offer(&mut s, 18);
    assert_eq!(s.capture_issue, Some(Fault::Busy));
    assert!(s.is_saved() && s.primed());
    until(&mut s, |s| s.count() == 16 && !s.is_saving());
    assert!(s.history.get(57).is_none());
    offer(&mut s, 19);
    until(&mut s, |s| s.count() == 17 && !s.is_saving());
    assert_eq!(s.save_count(), 17);
    assert_eq!(s.capture_notice(), None);
    assert_eq!(s.history.get(58).unwrap().excerpt(), "item 19");
    assert_eq!(s.latest, Some((19, 58)));
    assert_eq!(s.stats(), (0, 0, 0));
}
