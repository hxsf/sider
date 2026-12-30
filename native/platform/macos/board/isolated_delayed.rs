//! T08: drive the real reader and watchdog against a private AppKit owner.
//! No host, sender, window, general pasteboard, or external provider process.
use super::*;
use objc2::{AnyThread, DefinedClass, define_class, msg_send};
use objc2_app_kit::NSPasteboardItemDataProvider;
use objc2_foundation::{NSDate, NSObject, NSRunLoop};
use std::{
    sync::atomic::{AtomicUsize, Ordering::SeqCst},
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Format {
    Plain,
    Html,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Case {
    Normal,
    Revoke,
    Timeout,
}

impl Case {
    pub(super) fn delay(self) -> Duration {
        match self {
            Self::Timeout => Duration::from_secs(2),
            Self::Normal | Self::Revoke => Duration::from_millis(75),
        }
    }
}

pub(super) struct Plan {
    format: Format,
    case: Case,
    revoke: Box<dyn Fn() + Send + Sync>,
    plain: AtomicUsize,
    html: AtomicUsize,
    unexpected: AtomicBool,
    finished: AtomicBool,
}

define_class!(
    // SAFETY: the callback may run on a different thread. Its state contains
    // only immutable settings, an epoch invalidator and atomic counters.
    #[unsafe(super = NSObject)]
    #[name = "CliploomM0NamedDelayedProvider"]
    #[ivars = Plan]
    pub(super) struct Provider;

    unsafe impl NSObjectProtocol for Provider {}

    unsafe impl NSPasteboardItemDataProvider for Provider {
        #[unsafe(method(pasteboard:item:provideDataForType:))]
        fn provide(&self, _: Option<&NSPasteboard>, item: &NSPasteboardItem, ty: &NSString) {
            let plan = self.ivars();
            let (format, counter, data) = if ty == ns_string!("public.utf8-plain-text") {
                (Format::Plain, &plan.plain, "  synthetic 🧪  ")
            } else if ty == ns_string!("public.html") {
                (Format::Html, &plan.html, "<p>synthetic 🧪</p>")
            } else {
                plan.unexpected.store(true, SeqCst);
                return;
            };
            if counter.fetch_add(1, SeqCst) != 0 {
                plan.unexpected.store(true, SeqCst);
                return;
            }
            if format == plan.format {
                // Never wait for another operation on this pasteboard or
                // for a message on this thread. Only the first request stalls.
                thread::sleep(plan.case.delay());
                if plan.case == Case::Revoke {
                    (plan.revoke)();
                }
            }
            if !item.setData_forType(&NSData::with_bytes(data.as_bytes()), ty) {
                plan.unexpected.store(true, SeqCst);
            } else if format == plan.format {
                plan.finished.store(true, SeqCst);
            }
        }
    }
);

impl Provider {
    pub(super) fn publish(
        private: &Private,
        format: Format,
        case: Case,
        marker: &NSString,
        revoke: impl Fn() + Send + Sync + 'static,
    ) -> Retained<Self> {
        let this = Self::alloc().set_ivars(Plan {
            format,
            case,
            revoke: Box::new(revoke),
            plain: AtomicUsize::new(0),
            html: AtomicUsize::new(0),
            unexpected: AtomicBool::new(false),
            finished: AtomicBool::new(false),
        });
        // SAFETY: standard NSObject initialization.
        let provider: Retained<Self> = unsafe { msg_send![super(this), init] };
        let item = NSPasteboardItem::new();
        // The first type may be requested immediately on publication. Leave
        // both representations under test explicitly promised.
        assert!(item.setData_forType(&NSData::with_bytes(b"1"), marker));
        let types = NSArray::from_slice(&[
            ns_string!("public.utf8-plain-text"),
            ns_string!("public.html"),
        ]);
        assert!(item.setDataProvider_forTypes(ProtocolObject::from_ref(&*provider), &types));
        let writing: &ProtocolObject<dyn NSPasteboardWriting> = ProtocolObject::from_ref(&*item);
        let board = private.pasteboard();
        board.prepareForNewContentsWithOptions(NSPasteboardContentsOptions::CurrentHostOnly);
        assert!(board.writeObjects(&NSArray::from_slice(&[writing])));
        provider
    }

    pub(super) fn finished(&self) -> bool {
        self.ivars().finished.load(SeqCst)
    }

    pub(super) fn counts(&self) -> (usize, usize) {
        let plan = self.ivars();
        assert!(
            !plan.unexpected.load(SeqCst),
            "unexpected provider request or data failure"
        );
        (plan.plain.load(SeqCst), plan.html.load(SeqCst))
    }
}

pub(super) fn pump_until<T>(deadline: Instant, mut poll: impl FnMut() -> Option<T>) -> T {
    let owner = NSRunLoop::currentRunLoop();
    loop {
        assert!(
            Instant::now() < deadline,
            "private pasteboard owner timed out"
        );
        if let Some(value) = poll() {
            return value;
        }
        // The owner services AppKit while clip-read is in dataForType.
        // An empty run loop may return immediately.
        autoreleasepool(|_| owner.runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.005)));
        thread::sleep(Duration::from_millis(1));
    }
}

#[test]
#[ignore = "requires macOS and CLIPLOOM_TEST_MACOS_PASTEBOARD=named-only"]
fn named_pasteboard_delayed_read() {
    use crate::{
        engine::Observation,
        model::{IO_LIMIT, OP_LIMIT, Policy},
        runtime::{Events, Message, ReadCommand, Watch, Workers},
    };
    assert!(
        std::env::var("CLIPLOOM_TEST_MACOS_PASTEBOARD").as_deref() == Ok("named-only"),
        "set CLIPLOOM_TEST_MACOS_PASTEBOARD=named-only to opt in"
    );
    for format in [Format::Plain, Format::Html] {
        for case in [Case::Normal, Case::Revoke, Case::Timeout] {
            autoreleasepool(|_| {
                let deadline = Instant::now() + Duration::from_secs(8);
                let private = Private::new().expect("unique private pasteboard");
                let board = private.adapter();
                let holders = Arc::strong_count(&board);
                let events = Events::new(cpui::Waker::new(|| {}));
                let epoch = events.signals.epoch.clone();
                let provider = Provider::publish(
                    &private,
                    format,
                    case,
                    ns_string!("org.cliploom.test.seed"),
                    move || epoch.revoke(),
                );
                let metadata = board.capture_metadata().expect("private metadata");
                let generation = metadata.generation;
                assert!(metadata.text && metadata.html && !metadata.sensitive);
                assert_eq!(provider.counts(), (0, 0), "publication must be lazy");

                let workers = Workers::spawn(board.clone(), events, None).unwrap();
                let epoch = &workers.signals.epoch;
                let receive = || pump_until(deadline, || workers.messages.try_recv().ok());
                let baseline = || {
                    workers.configure(Some(Watch {
                        policy: Policy::default(),
                        lease: epoch.lease(),
                    }));
                    assert!(
                        matches!(receive(), Message::Observed(_, Ok(Observation::Baseline(g))) if g == generation)
                    );
                };
                baseline();
                let lease = epoch.lease();
                let read = |id, version| {
                    workers
                        .read(ReadCommand::Direct(
                            id,
                            version,
                            Policy::default(),
                            lease.permit(Instant::now() + OP_LIMIT),
                        ))
                        .unwrap();
                };
                // A stale generation must not invoke either promised format.
                read(1, generation.wrapping_sub(1));
                assert!(matches!(receive(), Message::Direct(1, Err(Fault::Changed))));
                assert_eq!(provider.counts(), (0, 0));
                assert_eq!(workers.stats.reads.load(SeqCst), 0);

                let started = Instant::now();
                read(2, generation);
                let mut stalled = false;
                let mut result = None;
                while result.is_none() || (case == Case::Timeout && !stalled) {
                    match receive() {
                        Message::ReadStalled(token) if !stalled && token.valid() => stalled = true,
                        Message::Direct(2, reply) if result.is_none() => result = Some(reply),
                        _ => panic!("duplicate or unexpected reader response"),
                    }
                }
                let elapsed = started.elapsed();
                assert_eq!(stalled, case == Case::Timeout);
                assert_eq!(lease.valid(), case == Case::Normal);
                assert!(provider.finished(), "delayed callback was not exercised");
                match (case, result.unwrap()) {
                    (Case::Normal, Ok(Some(data))) => {
                        assert!(data.text == "synthetic 🧪" && data.html.is_none());
                    }
                    (Case::Revoke | Case::Timeout, Err(Fault::Expired)) => {}
                    (_, reply) => panic!("unexpected {format:?} {case:?} read: {:?}", reply.err()),
                }
                if case == Case::Timeout {
                    assert!(elapsed >= IO_LIMIT);
                    assert_eq!(epoch.pause_reason(), Some(Fault::ReadStalled));
                }
                // A fresh consent period skips this same generation. A FIFO
                // metadata barrier drains coalesced notifications before checks.
                epoch.revoke();
                epoch.acknowledge_pause();
                baseline();
                for _ in 0..4 {
                    (workers.signals.native)(NativeEvent::Changed);
                }
                workers
                    .read(ReadCommand::CheckField(3, epoch.lease()))
                    .unwrap();
                assert!(
                    matches!(receive(), Message::FieldProof(3, Ok(meta)) if meta.generation == generation)
                );
                assert_eq!(workers.stats.reads.load(SeqCst), 1);
                assert_eq!(workers.stats.writes.load(SeqCst), 0);
                assert_eq!(workers.stats.missed.load(SeqCst), 0);
                let html = usize::from(case == Case::Normal || format == Format::Html);
                assert_eq!(provider.counts(), (1, html));
                drop(workers);
                pump_until(deadline, || {
                    (Arc::strong_count(&board) == holders).then_some(())
                });
                // Keep the provider alive through owner cleanup and reject
                // any last-minute materialization of the unrequested format.
                drop(board);
                drop(private);
                assert_eq!(provider.counts(), (1, html));
                println!(
                    "M0_NAMED_DELAY,{format:?},{case:?},{},1,{html}",
                    elapsed.as_millis()
                );
            });
        }
    }
}
