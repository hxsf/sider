//! External owner for the named-board test only. The child mints the board.
//! Its name travels only over a fresh, unnamed socketpair, never via argv,
//! environment, a file, libtest output or a terminal.
use super::super::isolated_delayed::{Case, Format, Provider, pump_until};
use super::*;
use std::{
    io::{self, Read, Write},
    net::Shutdown,
    os::{
        fd::{AsFd, OwnedFd},
        unix::net::UnixStream,
    },
    process::{self, Child, Command, ExitStatus, Stdio},
    sync::{Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};

const CHILD: &str = "CLIPLOOM_M0_PRIVATE_OWNER";
const TEST: &str = "--named-external";
const RECEIVER: &str = "--named-receiver";
// The six delayed cases use indexes 0 through 5 on the same private pipe.
const MANUAL: usize = 0xf0;
const COPIED: usize = 0xf1;
const CASES: [(Format, Case); 6] = [
    (Format::Plain, Case::Normal),
    (Format::Html, Case::Normal),
    (Format::Plain, Case::Timeout),
    (Format::Html, Case::Timeout),
    (Format::Plain, Case::Revoke),
    (Format::Html, Case::Revoke),
];

fn take<const N: usize>(pipe: &mut UnixStream) -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    pipe.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn marker(pid: u32, nonce: u64) -> String {
    format!("org.cliploom.test.seed.p{pid}.n{nonce:016x}")
}

fn publication_marker(index: usize, pid: u32, nonce: u64) -> String {
    if index == COPIED {
        // First write of a fresh Board. Adding another type to the adapter's
        // actual output before reading it would change its generation.
        format!("org.cliploom.write.p{pid}.n0")
    } else {
        marker(pid, nonce)
    }
}

fn wait_for(signal: &mpsc::Receiver<()>, deadline: Instant) -> bool {
    pump_until(deadline, || match signal.try_recv() {
        Ok(()) => Some(true),
        Err(mpsc::TryRecvError::Disconnected) => Some(false),
        Err(mpsc::TryRecvError::Empty) => None,
    })
}

fn handshake() -> (UnixStream, u64, usize) {
    let mut pipe = UnixStream::from(io::stdin().as_fd().try_clone_to_owned().unwrap());
    assert!(pipe.local_addr().unwrap().is_unnamed() && pipe.peer_addr().unwrap().is_unnamed());
    pipe.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    pipe.set_write_timeout(Some(Duration::from_secs(1)))
        .unwrap();
    assert!(take::<4>(&mut pipe).unwrap() == *b"M0P1");
    // SAFETY: no arguments, only the PID of the process that launched this test.
    assert!(u32::from_le_bytes(take(&mut pipe).unwrap()) == unsafe { libc::getppid() } as u32);
    assert!(u32::from_le_bytes(take(&mut pipe).unwrap()) == process::id());
    let nonce = u64::from_le_bytes(take(&mut pipe).unwrap());
    let index = usize::from(take::<1>(&mut pipe).unwrap()[0]);
    (pipe, nonce, index)
}

fn announce(pipe: &mut UnixStream, nonce: u64, private: &Private) -> u64 {
    let name = validate(&private.pasteboard().name()).expect("private owner name");
    let version = private.generation().expect("private owner generation");
    pipe.write_all(&process::id().to_le_bytes()).unwrap();
    pipe.write_all(&nonce.to_le_bytes()).unwrap();
    pipe.write_all(&version.to_le_bytes()).unwrap();
    pipe.write_all(&u16::try_from(name.len()).unwrap().to_le_bytes())
        .unwrap();
    pipe.write_all(name.as_bytes()).unwrap();
    version
}

fn serve() {
    let (mut pipe, nonce, index) = handshake();
    let (format, case) = CASES[index];
    let private = Private::new().expect("unique provider board");
    let label = NSString::from_str(&marker(process::id(), nonce));

    // Only this control reader waits for parent messages. It touches no AppKit
    // objects. EOF also releases the owner if the parent exits unexpectedly.
    let (baseline, ready) = mpsc::channel();
    let (ack, received) = mpsc::channel();
    let received = Mutex::new(received);
    let (finish, stop) = mpsc::channel();
    let mut reader = pipe.try_clone().unwrap();
    reader
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    thread::spawn(move || {
        if !matches!(take::<1>(&mut reader), Ok([b'B'])) || baseline.send(()).is_err() {
            return;
        }
        if case == Case::Revoke {
            if !matches!(take::<1>(&mut reader), Ok([b'K'])) {
                return;
            }
            let _ = ack.send(());
        }
        if matches!(take::<1>(&mut reader), Ok([b'Q'])) {
            let _ = finish.send(());
        }
    });
    let notify = pipe.try_clone().unwrap();
    let acknowledged = Arc::new(AtomicBool::new(false));
    let signal = acknowledged.clone();
    let provider = Provider::publish(&private, format, case, &label, move || {
        if (&notify).write_all(b"R").is_ok()
            && received
                .try_lock()
                .is_ok_and(|rx| rx.recv_timeout(Duration::from_millis(500)).is_ok())
        {
            signal.store(true, Ordering::Release);
        }
    });
    assert_eq!(provider.counts(), (0, 0), "provider eagerly rendered");
    announce(&mut pipe, nonce, &private);
    let deadline = Instant::now() + Duration::from_secs(11);
    if !wait_for(&ready, deadline) {
        return; // Parent disconnected. Private still clears and releases the board.
    }
    // The reader has now inspected the publication and established its
    // baseline. Do not permit the direct read until both counts are zero.
    assert_eq!(
        provider.counts(),
        (0, 0),
        "metadata rendered a promised format"
    );
    pipe.write_all(b"Z").unwrap();
    let orderly = wait_for(&stop, deadline);
    // The parent has stopped reading. Only this process releases the board.
    drop(private);
    if !orderly {
        return;
    }
    assert!(provider.finished());
    assert_eq!(acknowledged.load(Ordering::Acquire), case == Case::Revoke);
    let (plain, html) = provider.counts();
    pipe.write_all(&[plain as u8, html as u8]).unwrap();
}

struct ReadOnly(Board);

impl Clipboard for ReadOnly {
    fn metadata(&self) -> Result<Meta, Fault> {
        self.0.metadata()
    }
    fn capture_metadata(&self) -> Result<Meta, Fault> {
        self.0.capture_metadata()
    }
    fn read(&self, expected: &Meta, permit: &Permit) -> Result<Payload, Fault> {
        self.0.read(expected, permit)
    }
    fn write(&self, _: u64, _: &Payload, _: WriteMode, _: &Permit) -> Written {
        Written::Rejected(Fault::Denied)
    }
}

struct Owner {
    child: Child,
    pipe: UnixStream,
    board: Option<Arc<ReadOnly>>,
    diagnostics: mpsc::Receiver<Diagnostics>,
}

#[derive(Default)]
struct Diagnostics {
    warnings: usize,
    lines: usize,
    truncated: bool,
}

// Drain to EOF even beyond the accounting limit. Only aggregate counters
// leave this thread. Keep a short overlap for warnings split across reads.
fn drain_stderr(mut input: impl Read) -> io::Result<Diagnostics> {
    const WARNING: &[u8] = b"synchronous promise fulfillment requested from a background thread";
    let mut report = Diagnostics::default();
    let mut remaining = 64 * 1024;
    let mut buffer = [0; 4096];
    let mut overlap = 0;
    let mut partial_line = false;
    loop {
        let n = match input.read(&mut buffer[overlap..]) {
            Ok(0) => break,
            Ok(n) => n,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        let used = n.min(remaining);
        report.truncated |= n > used;
        if used == 0 {
            continue;
        }
        remaining -= used;
        let end = overlap + used;
        report.lines += buffer[overlap..end].iter().filter(|&&b| b == b'\n').count();
        partial_line = buffer[end - 1] != b'\n';
        report.warnings += buffer[..end]
            .windows(WARNING.len())
            .filter(|&w| w == WARNING)
            .count();
        overlap = end.min(WARNING.len() - 1);
        buffer.copy_within(end - overlap..end, 0);
    }
    report.lines += usize::from(partial_line);
    Ok(report)
}

#[test]
fn diagnostics_recognize_a_split_warning_and_keep_draining_past_the_limit() {
    let mut sample = vec![b' '; 4090];
    sample.extend_from_slice(
        b"synchronous promise fulfillment requested from a background thread!\n",
    );
    sample.extend_from_slice(b"last line");
    let report = drain_stderr(sample.as_slice()).unwrap();
    assert_eq!(
        (report.warnings, report.lines, report.truncated),
        (1, 2, false)
    );

    let mut noisy = io::repeat(b'\n').take(80 * 1024);
    let report = drain_stderr(&mut noisy).unwrap();
    assert!(report.truncated && report.lines == 64 * 1024);
    assert_eq!(noisy.limit(), 0, "the writer must not block on a full pipe");
}

impl Owner {
    fn launch(index: usize) -> Self {
        let mode = match index {
            MANUAL | COPIED => RECEIVER,
            _ if index < CASES.len() => TEST,
            _ => panic!("invalid private test case"),
        };
        let (pipe, child_pipe) = UnixStream::pair().unwrap();
        pipe.set_read_timeout(Some(Duration::from_secs(4))).unwrap();
        pipe.set_write_timeout(Some(Duration::from_secs(1)))
            .unwrap();
        let child = Command::new(std::env::current_exe().unwrap())
            .arg(mode)
            .env(CHILD, "1")
            .stdin(Stdio::from(OwnedFd::from(child_pipe)))
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start private provider test");
        let (report, diagnostics) = mpsc::sync_channel(1);
        let mut owner = Self {
            child,
            pipe,
            board: None,
            diagnostics,
        };
        let stderr = owner.child.stderr.take().unwrap();
        thread::spawn(move || {
            if let Ok(counts) = drain_stderr(stderr) {
                let _ = report.send(counts);
            }
        });
        let pipe = &mut owner.pipe;
        let pid = owner.child.id();
        let mut bytes = [0u8; 8];
        // SAFETY: the entire destination is writable. This tag identifies
        // the test publication without requesting the body of any format.
        unsafe { libc::arc4random_buf(bytes.as_mut_ptr().cast(), bytes.len()) };
        pipe.write_all(b"M0P1").unwrap();
        pipe.write_all(&process::id().to_le_bytes()).unwrap();
        pipe.write_all(&pid.to_le_bytes()).unwrap();
        pipe.write_all(&bytes).unwrap();
        pipe.write_all(&[index as u8]).unwrap();
        assert!(u32::from_le_bytes(take(pipe).unwrap()) == pid);
        assert!(take::<8>(pipe).unwrap() == bytes);
        let version = u64::from_le_bytes(take(pipe).unwrap());
        let len = usize::from(u16::from_le_bytes(take(pipe).unwrap()));
        assert!((1..=512).contains(&len));
        let mut name = vec![0; len];
        pipe.read_exact(&mut name).unwrap();
        let name = std::str::from_utf8(&name).expect("invalid provider name encoding");
        let value = validate(&NSString::from_str(name)).expect("invalid provider board");
        assert!(value == name && owner.child.try_wait().unwrap().is_none());
        // No API accepts a board name. This is the sole borrowing site, after
        // validating the child and its private response. Name::open verifies
        // the owner-specific marker and generation before each interaction.
        let label = publication_marker(index, pid, u64::from_le_bytes(bytes));
        owner.board = Some(Arc::new(ReadOnly(Board {
            test_name: Some(Name {
                value,
                active: AtomicBool::new(true),
                borrowed: Some((version, label)),
            }),
            ..Board::default()
        })));
        owner
    }

    fn retire(&mut self) {
        if let Some(board) = self.board.take()
            && let Some(name) = &board.0.test_name
        {
            name.active.store(false, Ordering::Release);
        }
    }

    fn wait(&mut self, limit: Duration) -> Option<ExitStatus> {
        let end = Instant::now() + limit;
        loop {
            match self.child.try_wait() {
                Ok(None) if Instant::now() < end => thread::sleep(Duration::from_millis(10)),
                Ok(status) => return status,
                Err(_) => return None,
            }
        }
    }

    fn finish<const N: usize>(mut self) -> ([u8; N], Diagnostics) {
        self.retire();
        self.pipe.write_all(b"Q").unwrap();
        let counts = take(&mut self.pipe).expect("missing provider report");
        assert!(
            self.wait(Duration::from_secs(2))
                .is_some_and(|s| s.success())
        );
        let report = self
            .diagnostics
            .recv_timeout(Duration::from_secs(1))
            .expect("missing provider diagnostics");
        (counts, report)
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        self.retire();
        let _ = self.pipe.shutdown(Shutdown::Both);
        if self.wait(Duration::from_secs(3)).is_none() {
            let _ = self.child.kill();
            let _ = self.wait(Duration::from_secs(1));
        }
    }
}

// Both the manual control and the adapter case publish eagerly. Only the
// child owns a writable board. No payload travels through the control pipe.
fn publish_copy(sample: &str) {
    let (mut pipe, nonce, index) = handshake();
    let private = Private::new().expect("unique writer board");
    let label = publication_marker(index, process::id(), nonce);
    match index {
        MANUAL => {
            private.publish(sample.as_bytes(), Some((&label, b"1")));
        }
        COPIED => {
            let board = private.adapter();
            let before = private.generation().unwrap();
            let data = Payload {
                text: sample.into(),
                html: None,
                image: None,
            };
            let allow: Permit = Arc::new(|| true);
            let Written::Complete(written) = board.write(before, &data, WriteMode::User, &allow)
            else {
                panic!("writer did not complete")
            };
            let meta = board.metadata().unwrap();
            assert!(written != before && written == meta.generation);
            assert!(meta.own && meta.text && !meta.html && !meta.sensitive);
        }
        _ => panic!("invalid writer test case"),
    }
    let first = announce(&mut pipe, nonce, &private);
    if !matches!(take::<1>(&mut pipe), Ok([b'X'])) {
        return;
    }
    // Vary only the generation. Dropping the marker would make the stale
    // test pass even if the generation check were missing.
    let formats = names(private.pasteboard()).unwrap();
    assert!(formats.contains(&label));
    private.publish(sample.as_bytes(), Some((&label, b"1")));
    assert!(names(private.pasteboard()).unwrap() == formats);
    let next = private.generation().unwrap();
    assert_ne!(first, next);
    pipe.write_all(&next.to_le_bytes()).unwrap();
    assert!(matches!(take::<1>(&mut pipe), Ok([b'Q'])));
}

type OpenPasteboard<'a> = dyn Fn() -> Result<Retained<NSPasteboard>, Fault> + 'a;

impl Private {
    pub(crate) fn verify_receiver(sample: &str, receive: impl Fn(&OpenPasteboard<'_>, bool)) {
        let _main = objc2::MainThreadMarker::new().expect("main thread required");
        assert!(std::env::var("CLIPLOOM_TEST_MACOS_PASTEBOARD").as_deref() == Ok("named-only"));
        if std::env::var_os(CHILD).is_some() {
            assert!(std::env::var(CHILD).as_deref() == Ok("1"));
            return autoreleasepool(|_| publish_copy(sample));
        }
        for (index, source) in [(MANUAL, "AppKit"), (COPIED, "Cliploom")] {
            autoreleasepool(|_| {
                let mut owner = Owner::launch(index);
                let reader = owner.board.as_ref().unwrap();
                let meta = reader.metadata().expect("missing publication");
                assert!(meta.text && !meta.html && !meta.own && !meta.sensitive);
                let open = || reader.0.open();
                receive(&open, false);
                assert_eq!(reader.metadata().unwrap().generation, meta.generation);
                owner.pipe.write_all(b"X").unwrap();
                let next = u64::from_le_bytes(take(&mut owner.pipe).unwrap());
                assert_ne!(next, meta.generation);
                receive(&open, true);
                let (_, report) = owner.finish::<0>();
                assert!(!report.truncated && report.lines == 0);
                println!("M0_RECEIVER source={source} edits=1 other=0 stale_edits=0");
            });
        }
        println!("PASS desktop_macos receiver");
    }

    // A harness-free executable gives the external AppKit owner the process
    // main loop. A regular libtest worker did not receive cross-process requests.
    pub(crate) fn verify_external() {
        let _main = objc2::MainThreadMarker::new().expect("main run loop required");
        use crate::{
            engine::Observation,
            model::{IO_LIMIT, OP_LIMIT, Policy},
            runtime::{Events, Message, ReadCommand, Watch, Workers},
        };
        assert!(std::env::var("CLIPLOOM_TEST_MACOS_PASTEBOARD").as_deref() == Ok("named-only"));
        if std::env::var_os(CHILD).is_some() {
            assert!(std::env::var(CHILD).as_deref() == Ok("1"));
            return autoreleasepool(|_| serve());
        }
        for (index, (format, case)) in CASES.into_iter().enumerate() {
            autoreleasepool(|_| {
                let mut owner = Owner::launch(index);
                let board = owner.board.as_ref().unwrap();
                let meta = board
                    .capture_metadata()
                    .expect("provider identity or metadata mismatch");
                assert!(meta.text && meta.html && !meta.own && !meta.sensitive);
                let deadline = Instant::now() + Duration::from_secs(8);
                let workers =
                    Workers::spawn(board.clone(), Events::new(cpui::Waker::new(|| {})), None)
                        .unwrap();
                let receive = || pump_until(deadline, || workers.messages.try_recv().ok());
                let epoch = &workers.signals.epoch;
                let lease = epoch.lease();
                workers.configure(Some(Watch {
                    policy: Policy::default(),
                    lease: lease.clone(),
                }));
                assert!(
                    matches!(receive(), Message::Observed(_, Ok(Observation::Baseline(g))) if g == meta.generation)
                );
                assert_eq!(workers.stats.reads.load(Ordering::SeqCst), 0);
                owner.pipe.write_all(b"B").unwrap();
                assert!(take::<1>(&mut owner.pipe).unwrap() == *b"Z");
                let started = Instant::now();
                workers
                    .read(ReadCommand::Direct(
                        1,
                        meta.generation,
                        Policy::default(),
                        lease.permit(started + OP_LIMIT),
                    ))
                    .unwrap();
                if case == Case::Revoke {
                    assert!(take::<1>(&mut owner.pipe).unwrap() == *b"R");
                    epoch.revoke();
                    owner.pipe.write_all(b"K").unwrap();
                }
                let mut stalled_at = None;
                let mut reply = None;
                while reply.is_none() || (case == Case::Timeout && stalled_at.is_none()) {
                    match receive() {
                        Message::ReadStalled(token) if stalled_at.is_none() && token.valid() => {
                            stalled_at = Some(started.elapsed());
                        }
                        Message::Direct(1, result) if reply.is_none() => {
                            reply = Some((started.elapsed(), result));
                        }
                        _ => panic!("unexpected provider reply"),
                    }
                }
                let (elapsed, result) = reply.unwrap();
                assert!(
                    elapsed >= case.delay(),
                    "reader returned before the promised delay"
                );
                assert_eq!(stalled_at.is_some(), case == Case::Timeout);
                assert_eq!(lease.valid(), case == Case::Normal);
                if let Some(stalled) = stalled_at {
                    assert!(stalled >= IO_LIMIT);
                }
                match (case, result) {
                    (Case::Normal, Ok(Some(data))) => {
                        assert!(data.text == "synthetic 🧪" && data.html.is_none())
                    }
                    (Case::Revoke | Case::Timeout, Err(Fault::Expired)) => {}
                    (_, result) => panic!(
                        "unexpected external {format:?} {case:?} outcome: {:?}",
                        result.err()
                    ),
                }
                (workers.signals.native)(NativeEvent::Changed);
                workers
                    .read(ReadCommand::Inspect(2, epoch.lease()))
                    .unwrap();
                assert!(matches!(receive(), Message::Metadata(2, Ok(g)) if g == meta.generation));
                assert_eq!(workers.stats.reads.load(Ordering::SeqCst), 1);
                assert_eq!(workers.stats.writes.load(Ordering::SeqCst), 0);
                assert_eq!(workers.stats.missed.load(Ordering::SeqCst), 0);
                drop(workers);
                pump_until(deadline, || (Arc::strong_count(board) == 1).then_some(()));
                let (counts, report) = owner.finish::<2>();
                assert_eq!(
                    counts,
                    [1, u8::from(case == Case::Normal || format == Format::Html)]
                );
                println!(
                    "M0_EXTERNAL_DELAY,{format:?},{case:?},{},{},{},{},{},{},{}",
                    elapsed.as_millis(),
                    counts[0],
                    counts[1],
                    report.warnings,
                    report.lines,
                    u8::from(report.truncated),
                    stalled_at.map_or(0, |d| d.as_millis()),
                );
                assert!(!report.truncated, "incomplete provider diagnostics");
            });
        }
        println!("PASS desktop_macos external");
    }
}
