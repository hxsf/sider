//! Synthetic host and clipboard, with the real in-memory storage worker.
//! Withhold pump() to inspect the interval before the coordinator accepts a
//! storage reply. These checks do not depend on how quickly SQL finishes.
use cliploom::{
    engine::Intent,
    model::Policy,
    platform::*,
    session::{Recording, Screen, Session},
};
use std::{
    cell::RefCell,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

#[derive(Default)]
struct Board {
    generation: u64,
    occupied_key: Option<Key>,
    missing_tray: bool,
    unversioned: bool,
    vacant: bool,
    text: &'static str,
    watching: bool,
    starts: usize,
    reads: usize,
    #[cfg(windows)]
    capture_probe: Option<std::sync::mpsc::Sender<(u64, usize)>>,
    writes: usize,
    last: Option<(String, WriteMode)>,
}

#[derive(Clone, Default)]
struct Device(Arc<Mutex<Board>>);

thread_local! {
    static STARTED: RefCell<Option<(Device, Sink)>> = const { RefCell::new(None) };
}

impl Host for Device {
    fn start(signal: Sink) -> Result<Self, Fault> {
        let device = Self::default();
        device.0.lock().unwrap().generation = 1;
        STARTED.replace(Some((device.clone(), signal)));
        Ok(device)
    }
    fn clipboard(&self) -> Arc<dyn Clipboard> {
        Arc::new(self.clone())
    }
    fn bind(&mut self, _: Binding, key: Option<Key>) -> Result<(), Fault> {
        if key.is_some() && key == self.0.lock().unwrap().occupied_key {
            return Err(Fault::Conflict);
        }
        Ok(())
    }
    fn tray_available(&self) -> bool {
        !self.0.lock().unwrap().missing_tray
    }
    fn set_capture(&mut self, active: Option<bool>) {
        let mut board = self.0.lock().unwrap();
        board.watching = active == Some(true);
        if board.watching {
            board.starts += 1;
        }
    }
    fn current_generation(&self) -> Option<u64> {
        let b = self.0.lock().unwrap();
        (!b.unversioned).then_some(b.generation)
    }
    fn send_available(&self) -> bool {
        false
    }
    fn released(&self) -> bool {
        true
    }
    fn restore(&mut self, _: &Target) -> Result<(), Fault> {
        panic!("library action attempted focus transfer")
    }
    fn focused(&self, _: &Target) -> bool {
        false
    }
    fn focus_permit(&self, _: &Target) -> Permit {
        Arc::new(|| false)
    }
    fn send(&mut self, _: &Target, _: u64, _: &Permit) -> Sent {
        panic!("library action attempted dispatch")
    }
}

impl Clipboard for Device {
    fn inspect_empty_destination(&self, permit: &Permit) -> bool {
        let board = self.0.lock().unwrap();
        board.vacant && board.unversioned && permit()
    }
    fn fill_empty(&self, data: &Payload, permit: &Permit) -> Written {
        let mut board = self.0.lock().unwrap();
        if !permit() {
            return Written::Rejected(Fault::Expired);
        }
        if !board.vacant || !board.unversioned {
            return Written::Rejected(Fault::Changed);
        }
        board.vacant = false;
        board.unversioned = false;
        board.writes += 1;
        board.last = Some((data.text.clone(), WriteMode::User));
        board.generation += 1;
        Written::Complete(board.generation)
    }
    fn metadata(&self) -> Result<Meta, Fault> {
        Ok(Meta {
            image: None,
            generation: self.current_generation().ok_or(Fault::Unavailable)?,
            origin: Origin::Verified("Test editor".into()),
            sensitive: false,
            own: self.0.lock().unwrap().last.is_some(),
            text: true,
            html: false,
            complete: true,
        })
    }
    #[cfg(windows)]
    fn capture_metadata(&self) -> Result<Meta, Fault> {
        let meta = self.metadata()?;
        let board = self.0.lock().unwrap();
        if let Some(probe) = &board.capture_probe {
            let _ = probe.send((meta.generation, board.reads));
        }
        Ok(meta)
    }
    fn read(&self, expected: &Meta, permit: &Permit) -> Result<Payload, Fault> {
        let mut board = self.0.lock().unwrap();
        board.reads += 1;
        if !permit() {
            return Err(Fault::Expired);
        }
        if board.generation != expected.generation {
            return Err(Fault::Changed);
        }
        Ok(Payload::plain(board.text))
    }
    fn can_replace(&self) -> bool {
        true
    }
    fn write(&self, generation: u64, data: &Payload, mode: WriteMode, permit: &Permit) -> Written {
        let mut board = self.0.lock().unwrap();
        if !permit() {
            return Written::Rejected(Fault::Expired);
        }
        if generation != board.generation {
            return Written::Rejected(Fault::Changed);
        }
        assert!(data.html.is_none());
        board.writes += 1;
        board.last = Some((data.text.clone(), mode));
        board.generation += 1;
        Written::Complete(board.generation)
    }
}

struct Rig {
    app: Session<Device>,
    host: Device,
    signal: Sink,
}

impl Rig {
    fn new() -> Self {
        let ui = thread::current();
        let app = Session::start_library_fixture(cpui::Waker::new(move || ui.unpark())).unwrap();
        let (host, signal) = STARTED.take().unwrap();
        let mut r = Self { app, host, signal };
        r.settle();
        assert!(!r.app.is_saved());
        assert_eq!(r.app.recording, Recording::Off);
        r
    }
    fn until(&mut self, done: impl Fn(&Session<Device>) -> bool) {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            self.app.pump();
            assert!(!self.app.library_blocked(), "storage worker failed");
            if done(&self.app) {
                return;
            }
            let remaining = end
                .checked_duration_since(Instant::now())
                .expect("missing reply");
            thread::park_timeout(remaining);
        }
    }
    fn settle(&mut self) {
        self.until(|s| !s.is_saving());
    }
    fn watching(&self) -> bool {
        self.host.0.lock().unwrap().watching
    }
    fn ready(&mut self) {
        self.until(|s| s.is_saved() && !s.is_saving() && s.primed());
        assert!(self.watching());
    }
    fn enable(&mut self) {
        self.app.enable_library();
        assert!(self.app.is_saving() && !self.watching());
        self.ready();
    }
    fn change(&self, text: &'static str) {
        let mut board = self.host.0.lock().unwrap();
        board.generation += 1;
        board.unversioned = false;
        board.vacant = false;
        board.text = text;
        board.last = None;
        drop(board);
        (self.signal)(NativeEvent::Changed);
    }
    fn publish(&mut self, text: &'static str) {
        let before = self.app.count();
        self.change(text);
        self.until(|s| s.count() == before + 1 && !s.is_saving());
    }
}

#[test]
fn monitoring_waits_for_committed_controls_and_resumes_from_a_fresh_baseline() {
    let mut r = Rig::new();
    r.change("before consent");
    r.enable();
    r.app.set_recording(Recording::Paused);
    assert!(r.app.is_saving() && !r.watching());
    r.settle();
    r.change("while paused");
    r.app.set_recording(Recording::On);
    assert!(r.app.is_saving() && !r.watching());
    // Older control replies queued ahead of the final resume must not start
    // an extra observation period.
    r.app.set_recording(Recording::Paused);
    r.app.set_recording(Recording::On);
    r.change("before resume acknowledgement");
    r.ready();
    assert_eq!(r.host.0.lock().unwrap().starts, 2);
    r.app.set_policy(Policy {
        strict: true,
        mask: Some("sample".into()),
        ..Policy::default()
    });
    assert!(r.app.is_saving() && !r.watching());
    r.change("before policy acknowledgement");
    r.ready();
    assert_eq!(r.host.0.lock().unwrap().reads, 0);
    r.publish("new sample");
    r.app.open(Invocation::default());
    let entry = r.app.selected_row().unwrap();
    assert!(entry.protected && entry.inline().unwrap().text == "new •••");
    assert_eq!(r.app.count(), 1);
    assert_eq!(r.host.0.lock().unwrap().reads, 1);
}

#[test]
fn deletion_freezes_the_exact_event_even_before_the_reply_and_across_reopen() {
    let mut r = Rig::new();
    r.enable();
    r.publish("repeat");
    r.app.open(Invocation::default());
    let first = r.app.selected.entry().unwrap();
    r.publish("repeat");
    assert_eq!(r.app.new_items(), 1);
    assert_eq!(r.app.selected.entry(), Some(first));
    r.app.open(Invocation::default());
    let key = r.app.selected.ready().unwrap();
    assert_ne!(key.entry, first);
    assert_eq!(r.app.repeat_count(key.entry), 2);
    assert_eq!(r.app.matching(), [key.entry]);
    r.app.delete_entry(key.entry);
    assert!(r.app.is_saving());
    assert!(r.app.selected.entry().is_none());
    assert!(r.app.row(key.entry).is_none());
    r.app.dismiss();
    r.app.open(Invocation::default());
    assert!(!r.app.matching().contains(&key.entry));
    assert_ne!(r.app.selected.entry(), Some(key.entry));
    assert!(r.app.submit(Intent::Copy, key).is_err());
    r.settle();
    assert_eq!(r.app.matching(), [first]);
    assert_eq!(r.app.repeat_count(first), 1);
    assert_eq!(r.app.history_bytes(), "repeat".len());
    assert!(r.app.submit(Intent::Copy, key).is_err());
    assert_eq!(r.host.0.lock().unwrap().writes, 0);
}

#[test]
fn frozen_repeats_shrink_on_eviction_without_counting_new_copies_or_retargeting() {
    use cliploom::model::PERSISTENT_LIMIT;

    let mut r = Rig::new();
    r.enable();
    for _ in 0..2 {
        r.publish("same");
    }
    for _ in 0..PERSISTENT_LIMIT - 4 {
        r.publish("separator");
    }
    for _ in 0..2 {
        r.publish("same");
    }
    r.app.open(Invocation::default());
    r.app.query = "same".into();
    r.app.apply_filter();
    r.until(|s| !s.searching());
    let [newer, older] = *r.app.matching() else {
        panic!("two separate runs expected")
    };
    r.app.select(older);
    r.app.open_preview();
    let key = r.app.selected.ready().unwrap();
    assert_eq!(key.entry, older);
    assert_eq!(r.app.repeat_count(older), 2);

    // Evict one hidden member, then its representative. The newest copies
    // belong exclusively to the new-items counter until explicit refresh.
    r.change("same");
    r.until(|s| s.new_items() == 1 && !s.is_saving());
    assert_eq!(r.app.count(), PERSISTENT_LIMIT);
    assert_eq!(r.app.matching(), [newer, older]);
    assert_eq!(r.app.repeat_count(older), 1);
    assert_eq!(r.app.repeat_count(newer), 2);
    assert_eq!(r.app.selected.ready(), Some(key));
    assert_eq!(r.app.preview().unwrap().view, key);

    r.change("same");
    r.until(|s| s.new_items() == 2 && !s.is_saving());
    assert!(r.app.row(older).is_none());
    assert_eq!(r.app.matching(), [newer]);
    assert_eq!(r.app.repeat_count(newer), 2);
    assert!(r.app.selected.entry().is_none() && r.app.preview().is_none());
    assert!(r.app.submit(Intent::Copy, key).is_err());

    r.app.refresh();
    r.until(|s| !s.searching());
    assert_eq!(r.app.query, "same");
    assert_eq!(r.app.new_items(), 0);
    assert_eq!(r.app.matching().len(), 1);
    let current = r.app.matching()[0];
    assert!(current > newer);
    assert_eq!(r.app.repeat_count(current), 4);
    assert!(r.app.selected.entry().is_none());
    assert_eq!(r.host.0.lock().unwrap().writes, 0);
}

#[test]
fn temporary_history_keeps_repeated_copies_separate_across_eviction() {
    use cliploom::model::HISTORY_LIMIT;

    let mut r = Rig::new();
    r.app.set_recording(Recording::On);
    r.until(Session::primed);
    assert!(!r.app.is_saved());
    for _ in 0..HISTORY_LIMIT {
        r.publish("same");
    }
    r.app.open(Invocation::default());
    assert_eq!(r.app.matching().len(), HISTORY_LIMIT);
    let oldest = *r.app.matching().last().unwrap();
    r.app.select(oldest);
    r.change("same");
    r.until(|s| s.new_items() == 1);
    assert_eq!(r.app.matching().len(), HISTORY_LIMIT - 1);
    assert!(r.app.selected.entry().is_none() && r.app.row(oldest).is_none());
    r.app.refresh();
    assert_eq!(r.app.matching().len(), HISTORY_LIMIT);
    assert!(
        r.app
            .matching()
            .iter()
            .all(|&id| r.app.repeat_count(id) == 1)
    );
    assert_eq!(r.host.0.lock().unwrap().writes, 0);
}

#[test]
fn group_edits_keep_event_ids_and_unstarred_cleanup_respects_favorites() {
    let mut r = Rig::new();
    r.enable();
    for text in ["ordinary", "star", "first member", "second member"] {
        r.publish(text);
    }
    r.app.open(Invocation::default());
    let [b, a, star, ordinary] = *r.app.matching() else {
        panic!("missing observations")
    };
    r.app.toggle_favorite(star);
    assert!(r.app.is_saving());
    assert_eq!(r.app.saved_count(), 0);
    r.settle();
    r.app.toggle_favorite(a);
    r.settle();
    for id in [a, b] {
        r.app.set_entry_group(id, Some(" 项目 ".into()));
        r.settle();
    }
    assert_eq!(r.app.saved_count(), 2);
    r.app.set_favorites_only(true);
    assert_eq!(r.app.matching(), [a, star]);
    r.app.filter_group(Some("项目".into()));
    assert!(!r.app.favorites_only());
    assert_eq!(r.app.matching(), [b, a]);
    r.app.rename_group("项目", "归档");
    r.settle();
    assert_eq!(r.app.groups(), ["归档"]);
    assert_eq!(r.app.current_group(), Some("归档"));
    assert_eq!(r.app.matching(), [b, a]);
    assert!(!r.app.row(b).unwrap().favorite && r.app.row(a).unwrap().favorite);
    r.app.toggle_favorite(a);
    r.settle();
    assert_eq!(r.app.matching(), [b, a]);
    assert_eq!(r.app.row(a).unwrap().group.as_deref(), Some("归档"));
    r.app.toggle_favorite(a);
    r.settle();
    r.app.dissolve_group("归档");
    r.settle();
    assert!(r.app.groups().is_empty());
    assert_eq!(r.app.current_group(), None);
    assert_eq!(r.app.matching(), [b, a, star, ordinary]);
    assert!(!r.app.row(b).unwrap().favorite && r.app.row(a).unwrap().favorite);
    r.app.set_entry_group(b, Some("临时".into()));
    r.settle();
    r.app.set_entry_group(a, Some("保留".into()));
    r.settle();
    r.app.clear_unstarred();
    r.ready();
    assert!(r.app.row(ordinary).is_none() && r.app.row(b).is_none());
    assert_eq!(r.app.saved_count(), 2);
    assert_eq!(r.app.count(), 2);
    assert_eq!(r.app.groups(), ["保留"]);
    assert_eq!(r.app.row(a).unwrap().group.as_deref(), Some("保留"));
    r.app.set_recording(Recording::Off);
    r.settle();
    assert_eq!(r.app.screen, Screen::Start);
    assert!(!r.app.is_saved() && !r.watching());
    r.enable();
    assert_eq!(r.app.count(), 0);
    assert_eq!(r.app.history_bytes(), 0);
    assert_eq!(r.app.stats(), (4, 0, 0));
}

#[test]
fn ordinary_groups_do_not_absorb_ungrouped_copies_or_change_other_events() {
    let mut r = Rig::new();
    r.enable();
    r.publish("same");
    r.publish("same");
    r.app.open(Invocation::default());
    let grouped = r.app.selected.ready().unwrap();
    assert_eq!(r.app.repeat_count(grouped.entry), 2);
    r.app.set_entry_group(grouped.entry, Some("甲".into()));
    r.settle();
    assert_eq!(r.app.saved_count(), 0);
    assert_eq!(r.app.matching().len(), 2);
    let ungrouped = r.app.matching()[1];
    assert!(r.app.row(ungrouped).unwrap().group.is_none());
    assert!(r.app.submit(Intent::Copy, grouped).is_err());
    r.app.filter_group(Some("甲".into()));
    r.publish("same");
    assert_eq!(r.app.new_items(), 0);
    assert_eq!(r.app.matching(), [grouped.entry]);
    r.app.set_entry_group(grouped.entry, Some("乙".into()));
    r.settle();
    assert_eq!(r.app.groups(), ["乙"]);
    assert_eq!(r.app.current_group(), None);
    assert_eq!(r.app.new_items(), 1);
    assert_eq!(r.app.saved_count(), 0);
    r.app.filter_group(Some("乙".into()));
    r.app.delete_entry(grouped.entry);
    r.settle();
    assert!(r.app.groups().is_empty());
    assert!(r.app.row(ungrouped).is_some());
    assert!(r.app.selected.entry().is_none());
    assert_eq!(r.app.stats(), (3, 0, 0));
}

#[test]
fn evicting_the_last_ordinary_group_member_clears_its_filter_and_preview() {
    let mut r = Rig::new();
    r.enable();
    r.publish("first member");
    r.app.open(Invocation::default());
    let first = r.app.selected.entry().unwrap();
    r.app.set_entry_group(first, Some("一次性".into()));
    r.settle();
    r.app.dismiss();
    for _ in 1..cliploom::model::PERSISTENT_LIMIT {
        r.publish("another event");
    }
    r.app.open(Invocation::default());
    r.app.filter_group(Some("一次性".into()));
    r.app.select(first);
    r.app.open_preview();
    let old = r.app.selected.ready().unwrap();
    r.change("latest");
    r.until(|s| s.row(first).is_none() && !s.is_saving());
    assert_eq!(r.app.screen, Screen::Cards);
    assert!(r.app.current_group().is_none() && !r.app.favorites_only());
    assert!(r.app.selected.entry().is_none() && r.app.preview().is_none());
    assert_eq!(r.app.new_items(), 1);
    assert!(r.app.submit(Intent::Copy, old).is_err());
    assert_eq!(r.host.0.lock().unwrap().writes, 0);
}

#[test]
fn a_late_load_preserves_the_screen_chosen_while_opening() {
    // Initiating a switch from settings is different from navigating into
    // settings after the request.
    let mut original = Rig::new();
    original.app.show_settings();
    original.enable();
    assert_eq!(original.app.screen, Screen::Cards);
    for screen in [Screen::Demo, Screen::Settings] {
        let mut r = Rig::new();
        r.app.enable_library();
        assert!(r.app.is_saving());
        match screen {
            Screen::Demo => r.app.show_demo(),
            Screen::Settings => r.app.show_settings(),
            _ => unreachable!(),
        }
        assert_eq!(r.app.screen, screen);
        let visible = r.app.matching().to_vec();
        r.ready();
        assert_eq!(r.app.screen, screen);
        assert_eq!(r.app.demo, screen == Screen::Demo);
        assert_eq!(r.app.matching(), visible);
        assert_eq!(r.app.stats(), (0, 0, 0));
    }
}

#[path = "library/actions.rs"]
mod actions;
#[path = "library/details.rs"]
mod details;
#[path = "library/mask.rs"]
mod mask;
#[path = "library/once.rs"]
mod once;
#[path = "library/shortcuts.rs"]
mod shortcuts;
#[path = "library/stopped.rs"]
mod stopped;

#[test]
fn a_missing_version_is_not_an_authorization_to_use_an_empty_destination() {
    let mut r = Rig::new();
    r.enable();
    r.publish("old history");
    r.app.set_recording(Recording::Paused);
    r.settle();
    r.host.0.lock().unwrap().unversioned = true;
    r.app.open(Invocation::default());
    r.until(|s| s.message == Some(Fault::Unavailable.message()));
    assert!(!r.app.may_fill_empty() && !r.app.anchor_ready());
    r.app.select(r.app.matching()[0]);
    assert!(
        r.app
            .copy_to_empty(r.app.selected.ready().unwrap())
            .is_err()
    );
    assert_eq!(r.app.stats(), (1, 0, 0));
}

#[test]
fn a_saved_item_can_fill_a_proven_empty_clipboard_only_if_it_is_still_empty() {
    for changed in [false, true] {
        let mut r = Rig::new();
        r.enable();
        r.publish("restored");
        r.app.set_recording(Recording::Paused);
        r.settle();
        {
            let mut b = r.host.0.lock().unwrap();
            b.unversioned = true;
            b.vacant = true;
            b.text = "";
        }
        r.app.open(Invocation::default());
        r.until(Session::may_fill_empty);
        assert!(!r.app.anchor_ready() && r.app.selected.ready().is_none());
        r.app.select(r.app.matching()[0]);
        let key = r.app.selected.ready().unwrap();
        for mode in [Intent::Copy, Intent::Paste, Intent::Replace] {
            assert!(r.app.submit(mode, key).is_err());
        }
        assert_eq!(r.app.stats().1, 0);
        if changed {
            r.change("new content");
        }
        r.app.copy_to_empty(key).unwrap();
        r.until(|s| !s.busy());
        assert!(!r.app.may_fill_empty());
        assert!(r.app.copy_to_empty(key).is_err());
        assert_eq!(r.app.sent_count, 0);
        let board = r.host.0.lock().unwrap();
        if changed {
            assert_eq!(r.app.screen, Screen::Conflict);
            assert_eq!(board.writes, 0);
            assert_eq!(board.text, "new content");
        } else {
            assert_eq!(board.writes, 1);
            assert_eq!(r.app.verified_writes(), 1);
            assert_eq!(board.last, Some(("restored".to_owned(), WriteMode::User)));
        }
    }
}

#[test]
fn an_empty_destination_reply_preserves_an_edit_and_requires_new_confirmation() {
    for entered in [false, true] {
        let mut r = Rig::new();
        r.enable();
        r.publish("original");
        r.app.set_recording(Recording::Paused);
        r.settle();
        {
            let mut board = r.host.0.lock().unwrap();
            board.unversioned = true;
            board.vacant = true;
            board.text = "";
        }
        r.app.open(Invocation::default());
        r.app.select(r.app.matching()[0]);
        r.app.open_preview();
        assert_eq!(r.app.begin_edit(true).unwrap(), "original");
        if entered {
            r.app.accept_edit("a private draft").unwrap();
        }
        r.until(Session::destination_pending);
        if !entered {
            assert!(r.app.editing_copy());
            r.app.accept_edit("a private draft").unwrap();
        }
        let key = r.app.selected.ready().unwrap();
        assert_eq!(r.app.output_text(), Some("a private draft"));
        assert!(r.app.copy_to_empty(key).is_err());
        r.app.review_destination(key);
        assert!(r.app.copy_to_empty(key).is_err());
        assert_eq!(r.app.stats().1, 0);
        r.app
            .copy_to_empty(r.app.selected.ready().unwrap())
            .unwrap();
        r.until(|s| !s.busy());
        assert_eq!(
            r.host.0.lock().unwrap().last,
            Some(("a private draft".to_string(), WriteMode::User))
        );
    }
}

#[path = "library/rules.rs"]
mod rules;

#[cfg(windows)]
#[path = "library/writeback.rs"]
mod writeback;

#[test]
fn a_lock_cannot_drop_temporary_exclusions_and_silently_resume_monitoring() {
    use cliploom::rules::{
        Hook, Sample, Spec,
        book::Change,
        conditions::{Conditions, Field, Test},
    };
    let mut r = Rig::new();
    r.app.set_recording(Recording::On);
    r.until(Session::primed);
    r.app.show_settings();
    let spec = Spec {
        save: Default::default(),
        name: "skip".into(),
        hook: Hook::Block,
        conditions: Conditions {
            tests: vec![Test {
                field: Field::Contains,
                value: "trade".into(),
                not: false,
            }],
            ..Default::default()
        },
        stop: false,
        steps: vec![],
    };
    r.app.change_rule(Change::Draft { id: None, spec }).unwrap();
    let request = r
        .app
        .simulate_rule(
            Change::Publish(1),
            &Sample {
                text: "trade".into(),
                ..Default::default()
            },
        )
        .unwrap();
    r.until(|s| s.simulation().is_some_and(|v| v.positive));
    r.app.publish_rule(request).unwrap();
    r.until(Session::primed);
    r.app.native_event(NativeEvent::Lock);
    r.app.native_event(NativeEvent::Unlock);
    r.app.open(Invocation::default());
    assert_eq!(r.app.screen, Screen::Start);
    assert!(r.app.temporary_rules_ended() && !r.watching());
    assert_eq!(r.app.recording, Recording::Off);
    assert!(r.app.rules().entries.is_empty());
    r.change("trade");
    r.app.pump();
    assert_eq!(r.app.stats(), (0, 0, 0));
}
