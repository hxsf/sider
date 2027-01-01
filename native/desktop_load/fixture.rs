//! The only input to the real capture worker is this private memory slot.
//! Neither the producer nor the consumer has access to the platform board.
use cliploom::platform::*;
use std::{
    cell::RefCell,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

pub(super) struct Source {
    slot: Mutex<Slot>,
    signal: Sink,
}
struct Slot {
    generation: u64,
    data: Payload,
    slow: Option<(cpui::Waker, Duration)>,
    started: Option<Instant>,
    returned: Option<Instant>,
    unconfirmed: bool,
}

impl Source {
    pub(super) fn take() -> Arc<Self> {
        STARTED.take().expect("fixture host was not initialized")
    }
    pub(super) fn offer(&self, data: Payload, slow: Option<(cpui::Waker, Duration)>) {
        {
            let mut slot = self.slot.lock().unwrap();
            slot.generation += 1;
            slot.data = data;
            if slow.is_some() {
                slot.started = None;
                slot.returned = None;
            }
            slot.slow = slow;
        }
        (self.signal)(NativeEvent::Changed);
    }
    pub(super) fn timing(&self) -> (Option<Instant>, Option<Instant>) {
        let slot = self.slot.lock().unwrap();
        (slot.started, slot.returned)
    }
    pub(super) fn toggle(&self) {
        let generation = self.slot.lock().unwrap().generation;
        (self.signal)(NativeEvent::Panel(Invocation {
            target: None,
            generation: Some(generation),
        }));
    }
    pub(super) fn quit(&self) {
        (self.signal)(NativeEvent::Quit);
    }
    pub(super) fn unconfirmed(&self) -> bool {
        self.slot.lock().unwrap().unconfirmed
    }
}

impl Clipboard for Source {
    fn metadata(&self) -> Result<Meta, Fault> {
        let s = self.slot.lock().unwrap();
        Ok(Meta {
            generation: s.generation,
            origin: Origin::Unknown,
            text: s.data.image.is_none(),
            html: false,
            image: s.data.image.as_ref().map(|p| p.kind),
            sensitive: false,
            own: false,
            complete: false,
        })
    }
    fn read(&self, meta: &Meta, permit: &Permit) -> Result<Payload, Fault> {
        let (data, slow) = {
            let mut s = self.slot.lock().unwrap();
            assert!(permit() && s.generation == meta.generation);
            let slow = s.slow.take();
            if slow.is_some() {
                s.started = Some(Instant::now());
            }
            (s.data.clone(), slow)
        };
        if let Some((wake, delay)) = slow {
            // Model a slow provider, including delivery of untrusted late
            // bytes. Never hold the slot while the reader is blocked.
            wake.wake();
            thread::sleep(delay);
            self.slot.lock().unwrap().returned = Some(Instant::now());
            wake.wake();
        }
        Ok(data)
    }
    fn write(&self, _: u64, _: &Payload, _: WriteMode, _: &Permit) -> Written {
        panic!("unexpected write in read-only workload")
    }
}

thread_local! {
    static STARTED: RefCell<Option<Arc<Source>>> = const { RefCell::new(None) };
}

pub(crate) struct Desktop(Arc<Source>);

impl Host for Desktop {
    fn start(signal: Sink) -> Result<Self, Fault> {
        let source = Arc::new(Source {
            slot: Mutex::new(Slot {
                generation: 1,
                data: Payload::plain("fixture baseline"),
                slow: None,
                started: None,
                returned: None,
                unconfirmed: false,
            }),
            signal,
        });
        assert!(STARTED.replace(Some(source.clone())).is_none());
        Ok(Self(source))
    }
    fn clipboard(&self) -> Arc<dyn Clipboard> {
        self.0.clone()
    }
    fn current_generation(&self) -> Option<u64> {
        Some(self.0.slot.lock().unwrap().generation)
    }
    fn bind(&mut self, binding: Binding, key: Option<Key>) -> Result<(), Fault> {
        if key.is_none() || (binding == Binding::Panel && key == Some(Key::DEFAULT_PANEL)) {
            Ok(())
        } else {
            Err(Fault::Denied)
        }
    }
    fn tray_available(&self) -> bool {
        false
    }
    fn show_notice(&mut self, notice: Notice) {
        if matches!(notice, Notice::HistoryUnconfirmed) {
            self.0.slot.lock().unwrap().unconfirmed = true;
        }
    }
    fn send_available(&self) -> bool {
        false
    }
    fn released(&self) -> bool {
        false
    }
    fn request_send_access(&mut self) {
        panic!("unexpected permission prompt")
    }
    fn restore(&mut self, _: &Target) -> Result<(), Fault> {
        panic!("unexpected focus transfer")
    }
    fn focused(&self, _: &Target) -> bool {
        panic!("unexpected target inspection")
    }
    fn focus_permit(&self, _: &Target) -> Permit {
        panic!("unexpected focus permit")
    }
    fn send(&mut self, _: &Target, _: u64, _: &Permit) -> Sent {
        panic!("unexpected key dispatch")
    }
}
