//! Synthetic provider intentionally stalls a real UTF8_STRING request. At the
//! same time a bounded disk writer runs outside the app, in the test directory.
//! No real desktop connection is accepted by the parent harness.
use super::*;
use std::io::{Seek, SeekFrom};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread;
use x11rb::{COPY_DEPTH_FROM_PARENT, CURRENT_TIME, protocol::Event, wrapper::ConnectionExt as _};

const TEXT_BADGE: u32 = 0x976227;

impl Desktop {
    fn atom(&self, name: &[u8]) -> Atom {
        self.x
            .intern_atom(false, name)
            .unwrap()
            .reply()
            .unwrap()
            .atom
    }
    fn code(&self, symbol: u32) -> u8 {
        let start = self.x.setup().min_keycode;
        let keys = self
            .x
            .get_keyboard_mapping(start, self.x.setup().max_keycode - start + 1)
            .unwrap()
            .reply()
            .unwrap();
        start
            + keys
                .keysyms
                .chunks(keys.keysyms_per_keycode as usize)
                .position(|syms| syms[0] == symbol)
                .unwrap() as u8
    }
    fn tap_code(&self, code: u8) {
        self.key(code, true);
        self.key(code, false);
        self.x.flush().unwrap()
    }

    // Advertise one good format, then leave its data request unanswered. The
    // owner remains available to observe cancellation and late requests.
    fn stall(&self) -> SelectionRequestEvent {
        let board = self.atom(b"CLIPBOARD");
        let targets = self.atom(b"TARGETS");
        let text = self.atom(b"UTF8_STRING");
        let owner = self.x.generate_id().unwrap();
        self.x
            .create_window(
                COPY_DEPTH_FROM_PARENT,
                owner,
                self.root,
                0,
                0,
                1,
                1,
                0,
                WindowClass::INPUT_OUTPUT,
                0,
                &CreateWindowAux::new(),
            )
            .unwrap()
            .check()
            .unwrap();
        self.x
            .set_selection_owner(owner, board, CURRENT_TIME)
            .unwrap()
            .check()
            .unwrap();
        let start = Instant::now();
        loop {
            assert!(start.elapsed() < WAIT, "reader did not request test data");
            let Some(Event::SelectionRequest(req)) = self.x.poll_for_event().unwrap() else {
                sleep(Duration::from_millis(1));
                continue;
            };
            assert_eq!(req.owner, owner);
            assert_eq!(req.selection, board);
            if req.target == text {
                return req;
            }
            assert_eq!(req.target, targets);
            self.x
                .change_property32(
                    PropMode::REPLACE,
                    req.requestor,
                    req.property,
                    AtomEnum::ATOM,
                    &[targets, text],
                )
                .unwrap()
                .check()
                .unwrap();
            let response = SelectionNotifyEvent {
                response_type: SELECTION_NOTIFY_EVENT,
                sequence: 0,
                time: req.time,
                requestor: req.requestor,
                selection: board,
                target: targets,
                property: req.property,
            };
            self.x
                .send_event(false, req.requestor, EventMask::NO_EVENT, response)
                .unwrap()
                .check()
                .unwrap();
        }
    }

    fn two_cards(&self) -> bool {
        self.pixel(39, 88) == Some(TEXT_BADGE) && self.pixel(260, 88) == Some(TEXT_BADGE)
    }

    fn pressure(&mut self, round: usize) {
        let (app, _) = self.cold();
        let a = self.copy(&format!("zulu 合成输入 {}", "a".repeat(16 * 1024)));
        sleep(Duration::from_millis(300));
        let b = self.copy(&format!("alpha 合成输入 {}", "b".repeat(16 * 1024)));
        drop(a);
        sleep(Duration::from_millis(350));
        self.hide();
        self.show();
        self.wait("two text cards", || self.two_cards());
        let z = self.code('z' as u32);
        let esc = self.code(0xff1b);
        let busy = Arc::new(AtomicBool::new(true));
        let active = busy.clone();
        let path = self.dir.0.join("synthetic-pressure.tmp");
        let load = thread::spawn(move || {
            let mut out = fs::File::create(path).unwrap();
            let mut bytes = vec![0x58; 128 * 1024];
            let mut writes = 0;
            while active.load(Ordering::Acquire) {
                bytes[0] = writes as u8;
                out.seek(SeekFrom::Start((writes % 8) * bytes.len() as u64))
                    .unwrap();
                out.write_all(&bytes).unwrap();
                out.sync_data().unwrap();
                writes += 1;
                sleep(Duration::from_millis(15));
            }
            writes
        });
        let req = self.stall();
        let since = Instant::now();
        drop(b);
        let mut search = vec![];
        let mut cancel = vec![];
        for _ in 0..100 {
            let start = Instant::now();
            self.tap_code(z);
            self.wait("a single match after typing", || {
                self.pixel(39, 88) == Some(TEXT_BADGE)
                    && self.pixel(260, 88).is_some_and(|p| p != TEXT_BADGE)
            });
            search.push(ms(start));
            let start = Instant::now();
            self.tap_code(esc);
            self.wait("cancel returns both cards", || self.two_cards());
            cancel.push(ms(start));
            sleep(Duration::from_millis(8));
        }
        busy.store(false, Ordering::Release);
        let writes = load.join().unwrap();
        assert!(writes > 0);
        sleep(Duration::from_secs(2).saturating_sub(since.elapsed()));
        // Late delivery must not have a live receiver. No second request
        // may be made during this generation, even by the fallback poll.
        assert!(
            self.x
                .get_window_attributes(req.requestor)
                .unwrap()
                .reply()
                .is_err()
        );
        while let Some(event) = self.x.poll_for_event().unwrap() {
            assert!(
                !matches!(event, Event::SelectionRequest(_)),
                "repeated provider read"
            );
        }
        let stalled_ms = since.elapsed().as_millis();
        let recovery = Instant::now();
        let c = self.copy("new owner");
        assert_eq!(self.read(), "new owner");
        let replacement = ms(recovery);
        sleep(Duration::from_millis(350));
        self.hide();
        self.show();
        self.wait("third text card after recovery", || {
            self.pixel(478, 88) == Some(TEXT_BADGE)
        });
        drop(c);
        let forever = self.stall();
        let exit = Instant::now();
        let stats = self.quit(app);
        let end = ms(exit);
        assert!(
            self.x
                .get_window_attributes(forever.requestor)
                .unwrap()
                .reply()
                .is_err()
        );
        // Do not leak the deliberately hung selection into the next round's
        // consent baseline. Destroy only windows created by this test client.
        for id in [req.owner, forever.owner] {
            self.x.destroy_window(id).unwrap().check().unwrap();
        }
        for token in ["adapter_reads=5", "adapter_writes=0"] {
            assert!(stats.split_whitespace().any(|w| w == token), "{stats}");
        }
        println!(
            "pressure round={round} n=100 search_p95_ms={:.3} cancel_p95_ms={:.3} fsyncs={writes} stalled_ms={stalled_ms} new_owner_ms={:.3} quit_ms={:.3} {stats}",
            quantile(&search, 95),
            quantile(&cancel, 95),
            replacement as f64 / 1000.,
            end as f64 / 1000.
        );
        println!("pressure round={round} search_us={search:?} cancel_us={cancel:?}");
    }
}

pub(crate) fn run() {
    let mut d = Desktop::new();
    for round in 1..=3 {
        d.pressure(round)
    }
}
