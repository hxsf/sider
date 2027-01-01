//! Fixed coordinator time, real worker queue, no desktop or profile.
use super::super::*;
use std::{cell::Cell, sync::atomic::AtomicU64};

struct Board(AtomicU64);
impl Clipboard for Board {
    fn can_replace(&self) -> bool {
        true
    }
    fn metadata(&self) -> Result<Meta, Fault> {
        Ok(Meta {
            generation: self.0.load(Ordering::Acquire),
            origin: Origin::Verified("Fixture".into()),
            text: true,
            html: false,
            image: None,
            own: false,
            sensitive: false,
            complete: true,
        })
    }
    fn read(&self, _: &Meta, permit: &Permit) -> Result<Payload, Fault> {
        assert!(permit());
        Ok(Payload::plain("temporary"))
    }
    fn write(&self, _: u64, _: &Payload, _: WriteMode, _: &Permit) -> Written {
        unreachable!()
    }
}

struct Device {
    board: Arc<Board>,
    probes: Cell<usize>,
}
impl Host for Device {
    fn start(_: Sink) -> Result<Self, Fault> {
        Ok(Self {
            board: Arc::new(Board(AtomicU64::new(1))),
            probes: Cell::new(0),
        })
    }
    fn clipboard(&self) -> Arc<dyn Clipboard> {
        self.board.clone()
    }
    fn bind(&mut self, _: Binding, _: Option<Key>) -> Result<(), Fault> {
        Ok(())
    }
    fn tray_available(&self) -> bool {
        true
    }
    fn current_generation(&self) -> Option<u64> {
        self.probes.set(self.probes.get() + 1);
        Some(self.board.0.load(Ordering::Acquire))
    }
    fn send_available(&self) -> bool {
        true
    }
    fn released(&self) -> bool {
        false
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

fn paused(now: Instant) -> Session<Device> {
    let mut s = Session::<Device>::start(Wake::new(|| {}), None).unwrap();
    s.clock.set(now);
    s.set_recording(Recording::Paused);
    s.set_send(true);
    s.history
        .insert(Payload::plain("retained"), Origin::Unknown, false)
        .unwrap();
    s.open(Invocation {
        generation: Some(1),
        target: Some(Target {
            token: 1,
            app: "Fixture".into(),
        }),
    });
    s
}

#[test]
fn t07_rechecking_a_new_generation_does_not_renew_the_original_twenty_seconds() {
    let start = Instant::now();
    let mut s = paused(start);
    let board = s.host.as_ref().unwrap().board.clone();
    board.0.store(2, Ordering::Release);
    s.show_conflict();
    s.arm_replace();
    let old = s.selected.ready().unwrap();
    board.0.store(3, Ordering::Release);
    s.clock.set(start + Duration::from_millis(999));
    s.poll_replace_confirmation();
    assert_eq!(s.screen, Screen::ConfirmReplace);
    s.clock.set(start + Duration::from_secs(1));
    s.poll_replace_confirmation();
    assert_eq!(s.screen, Screen::Conflict);
    s.arm_replace();
    let current = s.selected.ready().unwrap();
    assert_ne!(old, current);
    let end = start + Duration::from_secs(20);
    s.clock.set(end - Duration::from_nanos(1));
    assert!(s.can_replace());
    assert_eq!(s.submit(Intent::Replace, old), Err(Fault::Expired));
    s.clock.set(end);
    assert!(!s.can_replace() && !s.check_replace_confirmation());
    assert!(s.submit(Intent::Replace, current).is_err());
    assert_eq!(s.stats(), (0, 0, 0));
}

#[test]
fn t26_expiry_revokes_the_question_before_another_target_probe() {
    let start = Instant::now();
    let mut s = paused(start);
    let mut idle = paused(start);
    s.ask_direct_once().unwrap();
    idle.ask_direct_once().unwrap();
    let id = s.direct_once_prompt().unwrap();
    let end = start + Duration::from_secs(30);
    s.clock.set(end - Duration::from_nanos(1));
    assert_eq!(s.direct_once_prompt(), Some(id));
    let probes = s.host.as_ref().unwrap().probes.get();
    s.clock.set(end);
    assert_eq!(s.confirm_direct_once(id), Err(Fault::Expired));
    assert_eq!(s.host.as_ref().unwrap().probes.get(), probes);
    assert!(s.target_name().is_none() && !s.anchor_ready());
    assert!(!s.busy() && s.stats() == (0, 0, 0));
    // A second session keeps its own time. Its pump must also retire
    // expired permission when no paint or click asks for the prompt.
    assert!(idle.direct_once_prompt().is_some());
    idle.clock.set(end);
    idle.pump();
    assert!(idle.target_name().is_none() && !idle.anchor_ready());
    assert_eq!(idle.stats(), (0, 0, 0));
}

#[test]
fn t26_a_last_instant_approval_cannot_extend_consent_into_a_fresh_ticket() {
    // The question was still valid at the UI's final sample. The platform
    // clock is already at the absolute cutoff when the held key is checked.
    let cutoff = Instant::now();
    let mut s = paused(cutoff - Duration::from_secs(30));
    s.ask_direct_once().unwrap();
    s.clock.set(cutoff - Duration::from_nanos(1));
    let id = s.direct_once_prompt().unwrap();
    s.confirm_direct_once(id).unwrap();
    assert!(!s.busy() && s.target_name().is_none() && !s.anchor_ready());
    assert_eq!(s.stats(), (0, 0, 0));
    assert_eq!(s.send_attempt_count, 0);
}

#[test]
fn t14_a_completed_one_use_read_waiting_in_the_queue_expires_at_the_cutoff() {
    let start = Instant::now();
    let mut s = paused(start);
    s.request_once().unwrap();
    let answer = s
        .workers
        .messages
        .recv_timeout(Duration::from_secs(4))
        .unwrap();
    assert!(matches!(answer, Message::DirectInput(_, Ok(_))));
    let probes = s.host.as_ref().unwrap().probes.get();
    s.clock.set(start + IO_LIMIT);
    s.receive(answer);
    assert_eq!(s.host.as_ref().unwrap().probes.get(), probes);
    assert_eq!(s.screen, Screen::Cards);
    assert!(!s.busy() && s.preview().is_none() && !s.anchor_ready());
    assert_eq!(s.stats(), (1, 0, 0));
    assert_eq!(s.count(), 1);
}

#[test]
fn t10_late_proof_never_fills_a_search_or_consumes_a_newer_request() {
    let start = Instant::now();
    let mut s = paused(start);
    let receive = |app: &Session<Device>| {
        app.workers
            .messages
            .recv_timeout(Duration::from_secs(4))
            .unwrap()
    };
    s.set_recording(Recording::On);
    s.receive(receive(&s));
    assert!(s.primed());
    s.host.as_ref().unwrap().board.0.store(2, Ordering::Release);
    (s.workers.signals.native)(NativeEvent::Changed);
    s.receive(receive(&s));
    let old = s.request_field_paste().unwrap();
    let proof = receive(&s);
    assert!(matches!(proof, Message::FieldProof(id, Ok(_)) if id == old));
    s.clock.set(start + IO_LIMIT);
    s.receive(proof);
    assert!(s.take_field_paste(old).is_none());
    let fresh = s.request_field_paste().unwrap();
    s.receive(receive(&s));
    assert!(s.take_field_paste(old).is_none());
    s.clock.set(start + IO_LIMIT * 2 - Duration::from_nanos(1));
    assert_eq!(s.take_field_paste(fresh).as_deref(), Some("temporary"));
    assert!(s.take_field_paste(fresh).is_none());
    assert_eq!(s.stats(), (1, 0, 0));
}
