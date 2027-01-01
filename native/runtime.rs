//! Bounded worker lanes. New work never waits for an unresponsive clipboard
//! owner, spare queue capacity, or the UI thread.
pub(crate) mod budget;
use crate::{
    engine::*,
    instance::Instance,
    model::*,
    platform::*,
    wake::{QueueSignal, Wake},
};
use budget::{Budget, Charge, Task};
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        mpsc::{self, Receiver, SyncSender, TrySendError},
    },
    thread,
    time::{Duration, Instant},
};

/// Non-critical OS artwork requests, included in the shared queue bound.
#[doc(hidden)]
pub const ICON_QUEUE: usize = 3;

#[derive(Default)]
pub struct Stats {
    pub reads: AtomicUsize,
    pub writes: AtomicUsize,
    pub verified_writes: AtomicUsize,
    pub missed: AtomicUsize,
    pub searches: AtomicUsize,
}
struct Counted {
    board: Arc<dyn Clipboard>,
    stats: Arc<Stats>,
}
impl Clipboard for Counted {
    fn confirms_empty_start(&self, permit: &Permit) -> bool {
        self.board.confirms_empty_start(permit)
    }
    fn inspect_empty_destination(&self, permit: &Permit) -> bool {
        self.board.inspect_empty_destination(permit)
    }
    fn fill_empty(&self, data: &Payload, permit: &Permit) -> Written {
        if !permit() {
            return Written::Rejected(Fault::Expired);
        }
        self.stats.writes.fetch_add(1, Ordering::Relaxed);
        self.board.fill_empty(data, permit)
    }
    fn metadata(&self) -> Result<Meta, Fault> {
        self.board.metadata()
    }
    fn capture_metadata(&self) -> Result<Meta, Fault> {
        self.board.capture_metadata()
    }
    fn can_replace(&self) -> bool {
        self.board.can_replace()
    }
    fn read(&self, meta: &Meta, permit: &Permit) -> Result<Payload, Fault> {
        if !permit() {
            return Err(Fault::Expired);
        }
        self.stats.reads.fetch_add(1, Ordering::Relaxed);
        self.board.read(meta, permit)
    }
    fn write(&self, expected: u64, data: &Payload, mode: WriteMode, permit: &Permit) -> Written {
        if !permit() {
            return Written::Rejected(Fault::Expired);
        }
        self.stats.writes.fetch_add(1, Ordering::Relaxed);
        self.board.write(expected, data, mode, permit)
    }
}

pub enum Message {
    Observed(Lease, Result<Observation, Fault>),
    ReadDenied(Lease),
    ReadStalled(Lease),
    Metadata(u64, Result<u64, Fault>),
    EmptyDestination(u64),
    FieldProof(u64, Result<Meta, Fault>),
    Direct(u64, Result<Option<Payload>, Fault>),
    DirectInput(u64, Result<Snapshot, Fault>),
    Processed(Box<crate::rules::Processed>),
    Wrote(u64, Verified),
    Results(u64, Vec<u64>),
    MaskChecked(u64, bool),
    Preview(Box<crate::transform::Preview>),
    Simulation(Box<crate::rules::Report>),
    Slow,
}

// Consumers continue to receive only the public payload. Queue credits
// cannot accidentally become part of a saved or retained history item.
struct Envelope(Message, Option<Charge>);
/// A UI wake represents a batch. Drain until Empty, or request another
/// update before yielding the current batch.
pub struct Messages(Receiver<Envelope>, QueueSignal);
impl Messages {
    pub fn try_recv(&self) -> Result<Message, mpsc::TryRecvError> {
        self.1
            .try_recv(|| self.0.try_recv())
            .map(|Envelope(m, _charge)| m)
    }
    pub fn recv_timeout(&self, timeout: Duration) -> Result<Message, mpsc::RecvTimeoutError> {
        match self.try_recv() {
            Ok(message) => Ok(message),
            Err(mpsc::TryRecvError::Disconnected) => Err(mpsc::RecvTimeoutError::Disconnected),
            Err(mpsc::TryRecvError::Empty) => {
                self.0.recv_timeout(timeout).map(|Envelope(m, _charge)| m)
            }
        }
    }
}

#[derive(Clone)]
pub struct Signals {
    pub epoch: Epoch,
    pub wake: Wake,
    pub native: Sink,
    poll: SyncSender<ReadCommand>,
    pending: Arc<AtomicBool>,
}
/// Short critical section: the OS callback never waits for queue capacity.
/// A stop/lock invalidates all previous UI invocations, including a queued
/// activation arriving while the UI is busy. Unlock cannot erase that lock.
#[derive(Clone, Default)]
pub struct NativeInbox(Arc<Mutex<VecDeque<NativeEvent>>>, Arc<std::sync::Condvar>);
fn control(ev: &NativeEvent) -> bool {
    matches!(
        ev,
        NativeEvent::Lock
            | NativeEvent::Unlock
            | NativeEvent::Quit
            | NativeEvent::TogglePause
            | NativeEvent::StopAll
            | NativeEvent::Hide
    )
}
impl NativeInbox {
    fn push(&self, ev: NativeEvent, epoch: &Epoch) -> bool {
        let mut q = self.0.lock().unwrap();
        if q.iter().any(|e| matches!(e, NativeEvent::Quit)) {
            return false;
        }
        match ev {
            NativeEvent::Quit | NativeEvent::Lock => {
                epoch.revoke();
                // Settle the earlier pause before closing the library. While
                // the boundary remains queued the toggle can only pause.
                q.retain(|e| matches!(e, NativeEvent::StopAll | NativeEvent::TogglePause));
            }
            NativeEvent::Unlock => {
                if q.iter().any(|e| matches!(e, NativeEvent::Unlock)) {
                    return false;
                }
                q.retain(control);
            }
            NativeEvent::StopAll => {
                if q.iter().any(|e| matches!(e, NativeEvent::StopAll)) {
                    return false;
                }
                epoch.revoke();
                q.retain(|e| control(e) && !matches!(e, NativeEvent::TogglePause));
            }
            NativeEvent::TogglePause => {
                if q.iter()
                    .any(|e| matches!(e, NativeEvent::TogglePause | NativeEvent::StopAll))
                {
                    return false;
                }
                epoch.revoke();
                q.retain(control);
            }
            NativeEvent::Hide => {
                // Discard any earlier activations, even when the inbox was full.
                // A later Show may follow this reset, but must never erase it.
                q.retain(|e| control(e) && !matches!(e, NativeEvent::Hide));
            }
            // A toggle may be the user's cancellation of a held confirmation.
            // Keep one even under activation pressure, never evict a control.
            NativeEvent::Panel(_)
                if q.len() >= 4
                    && !q
                        .iter()
                        .any(|e| control(e) || matches!(e, NativeEvent::Panel(_))) =>
            {
                q.pop_back();
            }
            _ if q.len() >= 4
                || q.iter()
                    .any(|e| control(e) && !matches!(e, NativeEvent::Hide)) =>
            {
                return false;
            }
            _ => (),
        }
        q.push_back(ev);
        self.1.notify_one();
        true
    }
    pub fn try_recv(&self) -> Result<NativeEvent, mpsc::TryRecvError> {
        self.0
            .lock()
            .unwrap()
            .pop_front()
            .ok_or(mpsc::TryRecvError::Empty)
    }
    pub fn recv_timeout(&self, timeout: Duration) -> Result<NativeEvent, mpsc::RecvTimeoutError> {
        let q = self.0.lock().unwrap();
        let (mut ready, _) = self
            .1
            .wait_timeout_while(q, timeout, |events| events.is_empty())
            .unwrap();
        ready.pop_front().ok_or(mpsc::RecvTimeoutError::Timeout)
    }
    pub fn pending_control(&self) -> bool {
        self.0.lock().unwrap().front().is_some_and(control)
    }
    pub(crate) fn closing_or_locking(&self) -> bool {
        self.0.lock().unwrap().iter().any(|event| {
            matches!(
                event,
                NativeEvent::Quit | NativeEvent::Lock | NativeEvent::StopAll
            )
        })
    }
    /// A window quit can precede the next update. The queue coalesces
    /// these requests and a full stop has already displaced any toggle.
    pub(crate) fn take_quit_preference(&self) -> Option<NativeEvent> {
        let mut q = self.0.lock().unwrap();
        let index = q
            .iter()
            .position(|e| matches!(e, NativeEvent::TogglePause | NativeEvent::StopAll))?;
        q.remove(index)
    }
    /// Inspect without dequeuing. Returning activation on macOS can enqueue
    /// our own Hide. A new invocation or session transition supersedes a hint.
    pub(crate) fn pending_feedback_change(&self) -> bool {
        self.0.lock().unwrap().iter().any(|event| {
            !matches!(
                event,
                NativeEvent::Hide | NativeEvent::AccessChanged | NativeEvent::Changed
            )
        })
    }
    /// Only a visible panel treats the independent shortcut as a close.
    pub(crate) fn pending_panel_close(&self) -> bool {
        self.0
            .lock()
            .unwrap()
            .iter()
            .any(|e| control(e) || matches!(e, NativeEvent::Panel(_)))
    }
}
fn schedule_poll(tx: &SyncSender<ReadCommand>, pending: &AtomicBool) {
    if !pending.swap(true, Ordering::AcqRel) && tx.try_send(ReadCommand::Poll).is_err() {
        pending.store(false, Ordering::Release);
    }
}
pub struct Events {
    pub native: NativeInbox,
    pub signals: Signals,
    reader: Receiver<ReadCommand>,
}

impl Events {
    pub fn new(wake: impl Into<Wake>) -> Self {
        let wake = wake.into();
        let native = NativeInbox::default();
        let pending = Arc::new(AtomicBool::new(false));
        let (poll, reader) = mpsc::sync_channel(budget::READ);
        let epoch = Epoch::default();
        let sink = {
            let tx = native.clone();
            let pending = pending.clone();
            let (epoch, wake, poll) = (epoch.clone(), wake.clone(), poll.clone());
            Arc::new(move |ev| {
                // Never queue a storm of duplicate clipboard notifications on the UI.
                if matches!(ev, NativeEvent::Changed) {
                    schedule_poll(&poll, &pending);
                    return;
                }
                if tx.push(ev, &epoch) {
                    wake.wake()
                }
            })
        };
        Self {
            native,
            reader,
            signals: Signals {
                epoch,
                wake,
                native: sink,
                poll,
                pending,
            },
        }
    }
}

#[derive(Clone)]
pub struct Watch {
    pub policy: Policy,
    pub lease: Lease,
}
#[derive(Default)]
struct Config {
    revision: u64,
    active: Option<Watch>,
    initial: Monitor,
}
pub enum ReadCommand {
    Poll,
    Inspect(u64, Lease),
    CheckField(u64, Lease),
    Direct(u64, u64, Policy, Permit),
    DirectInput(u64, u64, Policy, Permit),
}
struct IoOrder {
    id: u64,
    generation: Option<u64>,
    intent: Intent,
    permit: Permit,
    data: Option<Arc<Payload>>,
    _charge: Charge,
}

enum Compute {
    Simulate(u64, Box<crate::rules::Simulation>),
    Search(Query),
    CheckMask(Query),
    Transform(u64, Box<crate::transform::Work>),
}
struct Query {
    token: u64,
    text: String,
    rows: Vec<Arc<Entry>>,
}

pub(crate) fn fold_search(value: &str) -> String {
    use caseless::Caseless;
    use unicode_normalization::UnicodeNormalization;

    // In common mixed text, only the ASCII letters in these ranges can
    // change. A single combining mark, width variant or other script sends
    // the entire string through normalization so boundaries remain intact.
    if value.is_ascii()
        || value.chars().all(|c| {
            matches!(
                c,
                '\0'..='\x7f' | '\u{3400}'..='\u{9fff}' | '\u{1f300}'..='\u{1faff}'
            )
        })
    {
        return value.to_ascii_lowercase();
    }
    value.nfkc().default_case_fold().collect()
}

/// Both the stored identifier and its display name are searchable. The
/// origin belongs to this event, even when other rows share its payload.
pub(crate) fn source_matches(origin: &Origin, needle: &str) -> bool {
    let name = match origin {
        Origin::Inferred(s) | Origin::Verified(s) => s.as_str(),
        Origin::Manual => "手动录入",
        Origin::Unknown => "",
    };
    let label = origin.application_name();
    fold_search(name).contains(needle) || label != name && fold_search(label).contains(needle)
}

pub struct Workers {
    pub events: NativeInbox,
    pub messages: Messages,
    pub(crate) budget: Budget,
    pub signals: Signals,
    pub stats: Arc<Stats>,
    pub replace: bool,
    board: Arc<dyn Clipboard>,
    writer: SyncSender<IoOrder>,
    rules: SyncSender<Evaluation>,
    image_admission: Option<ImageAdmission>,
    results: Results,
    watch: Arc<Mutex<Config>>,
    search: Arc<Mutex<Option<Compute>>>,
    query_number: Arc<AtomicU64>,
    query_wake: SyncSender<()>,
    fast: Arc<AtomicBool>,
    feedback_until: Arc<Mutex<Option<Instant>>>,
    clock: thread::Thread,
    stop: Arc<AtomicBool>,
}
#[derive(Clone)]
struct Results {
    channel: SyncSender<Envelope>,
    signal: QueueSignal,
    budget: Budget,
    wake: Wake,
    stats: Arc<Stats>,
}
impl Results {
    fn post(&self, msg: Message) {
        self.post_reserved(msg, None)
    }
    fn post_reserved(&self, msg: Message, charge: Option<Charge>) {
        // Only worker threads can wait here. Control events have their own lane.
        if self.channel.send(Envelope(msg, charge)).is_ok() {
            self.signal.posted(&self.wake)
        }
    }
    fn sample(&self, mut msg: Message) {
        let mut charge = None;
        if let Message::Observed(_, Ok(item)) = &mut msg
            && let Observation::Captured(g, snap) = item
        {
            charge = self.budget.claim(Task::Sample, snap.data.size());
            if charge.is_none() {
                *item = Observation::Skipped(*g, Fault::Busy);
            }
        }
        match self.channel.try_send(Envelope(msg, charge)) {
            Ok(()) => self.signal.posted(&self.wake),
            Err(TrySendError::Full(_)) => {
                self.stats.missed.fetch_add(1, Ordering::Relaxed);
            }
            Err(_) => (),
        }
    }
}
type Evaluation = (crate::rules::live::Job, Charge);
fn evaluation_lane(
    name: &str,
    capacity: usize,
    output: Results,
) -> std::io::Result<SyncSender<Evaluation>> {
    let (sender, incoming) = mpsc::sync_channel::<Evaluation>(capacity);
    thread::Builder::new().name(name.into()).spawn(move || {
        for job in incoming {
            evaluate(job, &output);
        }
    })?;
    Ok(sender)
}

fn evaluate((item, charge): Evaluation, output: &Results) {
    if let Some(done) = item.process() {
        output.post_reserved(Message::Processed(Box::new(done)), Some(charge));
    }
}

// One pending image, independently revocable even if the decoder thread
// has not started yet. The channel carries only a notification, not a body.
struct ImageAdmission {
    pending: Arc<Mutex<Option<Evaluation>>>,
    ready: SyncSender<()>,
}

impl ImageAdmission {
    fn prepare(output: Results) -> (Self, impl FnOnce() + Send + 'static) {
        let (ready, incoming) = mpsc::sync_channel(budget::CHECK);
        let pending = Arc::new(Mutex::new(None));
        let slot = pending.clone();
        let start = move || {
            for () in incoming {
                // Release the slot before decoding or posting a receipt. An
                // already dequeued image retains its charge and lease checks.
                let next = slot.lock().unwrap().take();
                if let Some(job) = next {
                    evaluate(job, &output);
                }
            }
        };
        (Self { pending, ready }, start)
    }

    fn discard_revoked(&self) {
        let retired = self
            .pending
            .lock()
            .unwrap()
            .take_if(|(job, _)| !job.lease.valid());
        // Returning the byte charge can wake the UI. Do it outside the lock.
        drop(retired);
    }

    fn submit(&self, job: Evaluation) -> Result<(), Fault> {
        let mut slot = self.pending.lock().unwrap();
        if slot.is_some() {
            return Err(Fault::Busy);
        }
        // A cancelled slot may already have a notification pending. Its
        // consumer must acquire the same lock before taking this new job.
        match self.ready.try_send(()) {
            Ok(()) | Err(TrySendError::Full(())) => {
                *slot = Some(job);
                Ok(())
            }
            Err(TrySendError::Disconnected(())) => Err(Fault::Unavailable),
        }
    }
}

impl Workers {
    #[cfg(all(test, any(windows, target_os = "macos")))]
    pub(crate) fn defer_image_worker(&mut self) -> impl FnOnce() + Send + 'static {
        let (lane, start) = ImageAdmission::prepare(self.results.clone());
        assert!(self.image_admission.replace(lane).is_none());
        start
    }

    pub fn spawn(
        board: Arc<dyn Clipboard>,
        events: Events,
        instance: Option<Instance>,
    ) -> std::io::Result<Self> {
        let Events {
            native,
            signals,
            reader,
        } = events;
        let (tx, messages) = mpsc::sync_channel(8);
        let (writer, orders) = mpsc::sync_channel::<IoOrder>(budget::WRITE);
        let (query_wake, query_rx) = mpsc::sync_channel::<()>(budget::LATEST);
        let budget = Budget::new(signals.wake.clone());
        let stats = Arc::new(Stats::default());
        let board: Arc<dyn Clipboard> = Arc::new(Counted {
            board,
            stats: stats.clone(),
        });
        let results = Results {
            channel: tx,
            signal: QueueSignal::default(),
            budget: budget.clone(),
            wake: signals.wake.clone(),
            stats: stats.clone(),
        };
        let rules = evaluation_lane("clip-rules", budget::RULES, results.clone())?;
        let stop = Arc::new(AtomicBool::new(false));
        let watch = Arc::new(Mutex::new(Config::default()));
        let start_read = Arc::new(ReadTimer::default());
        let search = Arc::new(Mutex::new(None::<Compute>));
        let query_number = Arc::new(AtomicU64::new(0));
        let fast = Arc::new(AtomicBool::new(false));
        let feedback_until = Arc::new(Mutex::new(None::<Instant>));

        {
            let pending = signals.pending.clone();
            let stop = stop.clone();
            let (board, out, config, busy) = (
                board.clone(),
                results.clone(),
                watch.clone(),
                start_read.clone(),
            );
            thread::Builder::new()
                .name("clip-read".into())
                .spawn(move || {
                    read_loop(
                        board.as_ref(),
                        &reader,
                        &config,
                        &out,
                        &busy,
                        &pending,
                        &stop,
                    )
                })?;
        }
        {
            let (board, out) = (board.clone(), results.clone());
            thread::Builder::new()
                .name("clip-write".into())
                .spawn(move || {
                    for cmd in orders {
                        let state = match cmd.generation {
                            Some(g) => {
                                execute_io(&*board, g, cmd.intent, cmd.data.as_deref(), &cmd.permit)
                            }
                            None => execute_empty_copy(
                                &*board,
                                cmd.intent,
                                cmd.data.as_deref(),
                                &cmd.permit,
                            ),
                        };
                        // Record the worker's metadata check even if a lock or
                        // reset detaches its UI receipt. Never read a body back.
                        if matches!(state, Verified::Written(_)) {
                            out.stats.verified_writes.fetch_add(1, Ordering::Release);
                        }
                        out.post(Message::Wrote(cmd.id, state));
                    }
                })?;
        }
        {
            let (pending, out, latest) = (search.clone(), results.clone(), query_number.clone());
            thread::Builder::new()
                .name("clip-compute".into())
                .spawn(move || {
                    while query_rx.recv().is_ok() {
                        let job = pending.lock().unwrap().take();
                        let q = match job {
                            Some(Compute::Search(q)) => q,
                            Some(Compute::CheckMask(q)) => {
                                // The stored, already protected payloads must be
                                // unchanged by the replacement mask. Check a
                                // shared payload only once, without re-encoding it.
                                let mut checked = std::collections::HashSet::new();
                                let ok = q.rows.iter().all(|r| {
                                    latest.load(Ordering::Acquire) == q.token
                                        && r.protected
                                        && !r.has_html()
                                        && r.picture_meta().is_none()
                                        && (!checked.insert(Arc::as_ptr(&r.data))
                                            || r.inline()
                                                .is_some_and(|data| !data.text.contains(&q.text)))
                                });
                                let token = q.token;
                                drop(q);
                                if latest.load(Ordering::Acquire) == token {
                                    out.post(Message::MaskChecked(token, ok));
                                }
                                continue;
                            }
                            Some(Compute::Simulate(token, query)) => {
                                if let Some(report) = query.env.simulate(
                                    query.request,
                                    query.selected,
                                    &query.sample,
                                    || latest.load(Ordering::Acquire) == token,
                                ) {
                                    out.post(Message::Simulation(Box::new(report)));
                                }
                                continue;
                            }
                            Some(Compute::Transform(token, work)) => {
                                if let Some(reply) =
                                    work.compute(|| latest.load(Ordering::Acquire) == token)
                                {
                                    out.post(Message::Preview(Box::new(reply)));
                                }
                                continue;
                            }
                            None => continue,
                        };
                        let needle = fold_search(&q.text);
                        let mut ids = Vec::new();
                        // Cache only a match bit per shared payload for this
                        // query. Origin is an event property and can differ.
                        let mut matches = std::collections::HashMap::new();
                        for row in &q.rows {
                            if latest.load(Ordering::Acquire) != q.token {
                                break;
                            }
                            if source_matches(&row.origin, &needle)
                                || *matches
                                    .entry((row.protected, Arc::as_ptr(&row.data)))
                                    .or_insert_with(|| {
                                        row.inline().is_some_and(|data| {
                                            fold_search(&data.text).contains(&needle)
                                        })
                                    })
                            {
                                ids.push(row.id)
                            }
                        }
                        drop(matches);
                        if latest.load(Ordering::Acquire) == q.token {
                            let token = q.token;
                            drop(q);
                            drop(needle);
                            out.stats.searches.fetch_add(1, Ordering::Relaxed);
                            out.post(Message::Results(token, ids))
                        }
                    }
                })?;
        }
        // A clock, not an animation loop. A hidden idle window is never woken
        // just to poll the clipboard or check a second-instance activation.
        let clock = {
            let results = results.clone();
            let feedback_until = feedback_until.clone();
            let (stop, fast, sink, wake) = (
                stop.clone(),
                fast.clone(),
                signals.native.clone(),
                signals.wake.clone(),
            );
            thread::Builder::new()
                .name("clip-control".into())
                .spawn(move || {
                    let mut check_at = Instant::now();
                    let mut activation_at = check_at;
                    let idle = Duration::from_millis(500);
                    while !stop.load(Ordering::Acquire) {
                        let now = Instant::now();
                        if now >= check_at {
                            // A new read has a 1.5s budget, longer than an idle
                            // tick. Wake at its deadline, then rejoin the same
                            // idle cadence instead of running a second timer.
                            let due = start_read.check(&results, false);
                            if now >= activation_at {
                                if instance.as_ref().is_some_and(Instance::activation) {
                                    sink(NativeEvent::Show)
                                }
                                activation_at = now + idle;
                            }
                            check_at = due.map_or(activation_at, |at| activation_at.min(at));
                        }
                        let spin = fast.load(Ordering::Acquire);
                        // A visible copy receipt is a short exception to
                        // idle sleep. Recheck only its token on the owning
                        // thread. No new timer thread or hidden panel draw.
                        let feedback = feedback_until.lock().unwrap().is_some_and(|t| now < t);
                        if spin || feedback {
                            wake.wake()
                        }
                        let wait = check_at.saturating_duration_since(Instant::now());
                        thread::park_timeout(if spin {
                            wait.min(Duration::from_millis(10))
                        } else if feedback {
                            wait.min(Duration::from_millis(150))
                        } else {
                            wait
                        });
                    }
                })?
                .thread()
                .clone()
        };
        Ok(Self {
            events: native,
            messages: Messages(messages, results.signal.clone()),
            budget,
            signals,
            writer,
            rules,
            image_admission: None,
            results,
            watch,
            search,
            query_wake,
            query_number,
            stats,
            clock,
            stop,
            fast,
            feedback_until,
            replace: board.can_replace(),
            board,
        })
    }
    pub(crate) fn feedback_until(&self, until: Option<Instant>) {
        *self.feedback_until.lock().unwrap() = until;
        self.clock.unpark();
    }
    pub fn pace(&self, active: bool) {
        if self.fast.swap(active, Ordering::AcqRel) != active {
            self.clock.unpark()
        }
    }
    fn set_watch(&self, active: Option<Watch>) {
        if let Some(lane) = &self.image_admission {
            lane.discard_revoked();
        }
        // Before waking the reader, give the platform one nonblocking chance
        // to establish an empty start. Never hold the config lock across it.
        let initial = active.as_ref().map_or_else(Monitor::default, |watch| {
            Monitor::at_consent(self.board.as_ref(), &watch.lease)
        });
        let mut config = self.watch.lock().unwrap();
        config.revision = config.revision.wrapping_add(1);
        config.active = active;
        config.initial = initial;
    }
    pub fn configure(&self, active: Option<Watch>) {
        self.set_watch(active);
        schedule_poll(&self.signals.poll, &self.signals.pending);
    }
    pub fn read(&self, cmd: ReadCommand) -> Result<(), Fault> {
        self.signals.poll.try_send(cmd).map_err(|_| Fault::Busy)
    }
    pub fn write(
        &self,
        ticket: &Ticket,
        data: Option<Arc<Payload>>,
        permit: Permit,
    ) -> Result<(), Fault> {
        let bytes = data.as_ref().map_or(0, |d| d.size());
        let charge = self
            .budget
            .claim(Task::Foreground, bytes)
            .ok_or(Fault::Busy)?;
        self.writer
            .try_send(IoOrder {
                id: ticket.id,
                generation: ticket.generation,
                intent: ticket.intent,
                permit,
                data,
                _charge: charge,
            })
            .map_err(|_| Fault::Busy)
    }
    pub fn search(&self, text: String, rows: Vec<Arc<Entry>>) -> u64 {
        self.query(text, rows, Compute::Search)
    }
    pub(crate) fn check_mask(&self, text: String, rows: Vec<Arc<Entry>>) -> u64 {
        self.query(text, rows, Compute::CheckMask)
    }
    fn query(&self, text: String, rows: Vec<Arc<Entry>>, job: fn(Query) -> Compute) -> u64 {
        let token = self.query_number.fetch_add(1, Ordering::AcqRel) + 1;
        *self.search.lock().unwrap() = Some(job(Query { token, text, rows }));
        let _ = self.query_wake.try_send(());
        token
    }
    pub(crate) fn process(&mut self, job: crate::rules::live::Job) -> Result<(), Fault> {
        let bytes = job.input.data.size()
            + if job.input.data.image.is_some() {
                budget::THUMB
            } else if matches!(job.purpose, crate::rules::live::Purpose::Save { .. }) {
                // A manual save checks exclusions only. Its successful
                // output is the same Arc, with no transformed copy.
                0
            } else {
                2 * FORMAT_LIMIT
            };
        let class = match job.purpose {
            crate::rules::live::Purpose::Capture { .. } => Task::Rule,
            _ => Task::Foreground,
        };
        let charge = self.budget.claim(class, bytes).ok_or(Fault::Busy)?;
        if job.input.data.image.is_some() {
            // Only one admission decode and one waiter. Picture::render also
            // serializes these with preview decodes; text has its own queue.
            if self.image_admission.is_none() {
                let (lane, start) = ImageAdmission::prepare(self.results.clone());
                thread::Builder::new()
                    .name("clip-image-check".into())
                    .spawn(start)
                    .map_err(|_| Fault::Unavailable)?;
                self.image_admission = Some(lane);
            }
            return self.image_admission.as_ref().unwrap().submit((job, charge));
        }
        self.rules.try_send((job, charge)).map_err(|_| Fault::Busy)
    }
    pub(crate) fn simulate(&self, query: crate::rules::Simulation) {
        let token = self.query_number.fetch_add(1, Ordering::AcqRel) + 1;
        *self.search.lock().unwrap() = Some(Compute::Simulate(token, Box::new(query)));
        let _ = self.query_wake.try_send(());
    }
    pub(crate) fn transform(&self, work: crate::transform::Work) {
        let token = self.query_number.fetch_add(1, Ordering::AcqRel) + 1;
        *self.search.lock().unwrap() = Some(Compute::Transform(token, Box::new(work)));
        let _ = self.query_wake.try_send(());
    }
    pub(crate) fn reserve_scan(&self) -> u64 {
        *self.search.lock().unwrap() = None;
        self.query_number.fetch_add(1, Ordering::AcqRel) + 1
    }
    pub fn cancel_search(&self) {
        self.query_number.fetch_add(1, Ordering::AcqRel);
        *self.search.lock().unwrap() = None;
    }
}
impl Drop for Workers {
    fn drop(&mut self) {
        self.signals.epoch.revoke();
        self.stop.store(true, Ordering::Release);
        self.set_watch(None);
        // A native callback can outlive us and keep the sender open. The
        // coalescing flag can still be set for an already dequeued Poll.
        // Wake unconditionally. A full queue already has work to wake on.
        let _ = self.signals.poll.try_send(ReadCommand::Poll);
        self.cancel_search();
        self.clock.unpark();
    }
}

/// One slot for the single reader. Time only the provider transaction, never
/// time spent waiting on a result queue. The clock handles a hung call, while
/// the reader also checks the deadline before publishing a late return.
#[derive(Default)]
struct ReadTimer(Mutex<Option<(Instant, Option<Lease>)>>);

impl ReadTimer {
    fn measure<T>(&self, out: &Results, active: Option<&Watch>, read: impl FnOnce() -> T) -> T {
        *self.0.lock().unwrap() = Some((Instant::now(), active.map(|a| a.lease.clone())));
        let value = read();
        self.check(out, true);
        value
    }
    fn check(&self, out: &Results, completed: bool) -> Option<Instant> {
        let message = {
            let mut slot = self.0.lock().unwrap();
            let due = slot.as_ref()?.0 + IO_LIMIT;
            if Instant::now() < due {
                if completed {
                    *slot = None;
                    return None;
                }
                return Some(due);
            }
            // Invalidate before letting the reader publish. A completion,
            // a second timer tick and a replacement lease cannot re-arm it.
            match slot.take().unwrap().1 {
                Some(lease) => lease
                    .revoke_current(Fault::ReadStalled)
                    .map(Message::ReadStalled),
                None => Some(Message::Slow),
            }
        };
        if let Some(m) = message {
            if matches!(m, Message::Slow) {
                out.sample(m)
            } else {
                out.post(m)
            }
        }
        None
    }
}

// Native providers can return a timeout before the watchdog ticks. Both
// paths retire the same lease. Exactly one can publish the pause notice.
fn retire_read(out: &Results, lease: &Lease, fault: Option<Fault>) {
    let Some(fault) = fault else { return };
    let message = match fault {
        Fault::ReadDenied => Message::ReadDenied,
        Fault::ReadStalled => Message::ReadStalled,
        _ => return,
    };
    if let Some(token) = lease.revoke_current(fault) {
        out.post(message(token))
    }
}

fn read_loop(
    board: &dyn Clipboard,
    reader: &Receiver<ReadCommand>,
    config: &Mutex<Config>,
    out: &Results,
    busy: &ReadTimer,
    pending: &AtomicBool,
    stop: &AtomicBool,
) {
    let mut revision = 0;
    let mut active: Option<Watch> = None;
    let mut monitor = Monitor::default();
    let mut last_failure = None;
    loop {
        let cmd = if active.is_some() {
            match reader.recv_timeout(Duration::from_millis(350)) {
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
                Err(mpsc::RecvTimeoutError::Timeout) => ReadCommand::Poll,
                Ok(c) => c,
            }
        } else {
            match reader.recv() {
                Ok(c) => c,
                Err(_) => return,
            }
        };
        if matches!(cmd, ReadCommand::Poll) {
            pending.store(false, Ordering::Release)
        }
        let mut empty_start = None;
        {
            let mut cfg = config.lock().unwrap();
            if stop.load(Ordering::Acquire) {
                return;
            }
            if cfg.revision != revision || active.as_ref().is_some_and(|c| !c.lease.valid()) {
                revision = cfg.revision;
                active = cfg.active.clone().filter(|v| v.lease.valid());
                monitor = std::mem::take(&mut cfg.initial);
                if monitor.starts_empty() {
                    empty_start = active.as_ref().map(|watch| watch.lease.clone());
                }
                last_failure = None;
            }
        }
        if let Some(lease) = empty_start {
            // A copy might already be waiting. Announce the baseline first,
            // then inspect the current generation in this same pass.
            out.post(Message::Observed(lease, Ok(Observation::EmptyBaseline)));
        }
        let proof_only = matches!(cmd, ReadCommand::CheckField(..));
        match cmd {
            ReadCommand::Inspect(id, lease) if lease.valid() => {
                let reply = busy.measure(out, active.as_ref(), || {
                    let permit = lease.permit(Instant::now() + IO_LIMIT);
                    match board.metadata() {
                        Err(Fault::Unavailable)
                            if board.inspect_empty_destination(&permit) && permit() =>
                        {
                            Message::EmptyDestination(id)
                        }
                        result => Message::Metadata(id, result.map(|m| m.generation)),
                    }
                });
                if lease.valid() {
                    out.post(reply)
                }
            }
            ReadCommand::CheckField(id, lease) if lease.valid() => {
                // A field paste must be backed by an existing approved row.
                // Never fetch data on behalf of a control, even on a cache miss.
                let result = busy.measure(out, active.as_ref(), || board.capture_metadata());
                retire_read(out, &lease, result.as_ref().err().copied());
                if lease.valid() {
                    out.post(Message::FieldProof(id, result))
                }
            }
            ReadCommand::DirectInput(id, generation, policy, permit) => {
                let result = busy.measure(out, active.as_ref(), || {
                    direct_input(board, generation, &policy, &permit)
                });
                if let Some(c) = &active {
                    retire_read(out, &c.lease, result.as_ref().err().copied());
                }
                out.post(Message::DirectInput(id, result));
            }
            ReadCommand::Direct(id, generation, policy, permit) => {
                let result = busy.measure(out, active.as_ref(), || {
                    direct(board, generation, &policy, &permit)
                });
                if let Some(c) = &active {
                    retire_read(out, &c.lease, result.as_ref().err().copied());
                }
                out.post(Message::Direct(id, result));
            }
            _ => {}
        }
        if !proof_only
            && let Some(c) = &active
            && config.lock().unwrap().revision == revision
            && !stop.load(Ordering::Acquire)
        {
            let result = busy.measure(out, active.as_ref(), || {
                monitor.observe(board, &c.policy, &c.lease)
            });
            let fault = match &result {
                Err(e) | Ok(Observation::Skipped(_, e)) => Some(*e),
                _ => None,
            };
            retire_read(out, &c.lease, fault);
            let error = result.as_ref().err().copied();
            if c.lease.valid()
                && config.lock().unwrap().revision == revision
                && !matches!(result, Ok(Observation::Unchanged))
                && (error.is_none() || error != last_failure)
            {
                let barrier = matches!(
                    result,
                    Ok(Observation::Baseline(_) | Observation::EmptyBaseline)
                );
                let msg = Message::Observed(c.lease.clone(), result);
                if barrier {
                    out.post(msg)
                } else {
                    out.sample(msg)
                }
            }
            last_failure = error;
        }
    }
}

#[cfg(test)]
mod shutdown {
    use super::*;

    // Report activity to the test thread. A detached worker's panic alone
    // would not fail this test, and unwinding could release the board.
    struct IdleBoard(mpsc::Sender<&'static str>);
    impl Drop for IdleBoard {
        fn drop(&mut self) {
            let _ = self.0.send("released");
        }
    }
    impl Clipboard for IdleBoard {
        fn metadata(&self) -> Result<Meta, Fault> {
            let _ = self.0.send("metadata");
            Err(Fault::Denied)
        }
        fn read(&self, _: &Meta, _: &Permit) -> Result<Payload, Fault> {
            let _ = self.0.send("read");
            Err(Fault::Denied)
        }
        fn write(&self, _: u64, _: &Payload, _: WriteMode, _: &Permit) -> Written {
            let _ = self.0.send("write");
            Written::Rejected(Fault::Denied)
        }
    }

    #[test]
    fn a_retained_callback_cannot_swallow_the_final_reader_wakeup() {
        let (report, activity) = mpsc::channel();
        let events = Events::new(Wake::new(|| {}));
        let callback = events.signals.native.clone();
        // Model the instant between dequeuing a Poll and clearing the flag.
        // A failed try_send on a previously full queue can leave the same state.
        callback(NativeEvent::Changed);
        assert!(matches!(events.reader.try_recv(), Ok(ReadCommand::Poll)));
        assert!(events.signals.pending.load(Ordering::Acquire));
        let workers = Workers::spawn(Arc::new(IdleBoard(report)), events, None).unwrap();
        drop(workers);
        let first = activity
            .recv_timeout(Duration::from_secs(2))
            .expect("reader retained its board");
        assert_eq!(first, "released", "idle shutdown accessed the board");
        drop(callback);
    }
}
