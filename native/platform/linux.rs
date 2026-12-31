//! Experimental X11 adapter. CLIPBOARD only, no PRIMARY, focus restore or injection.
//! The event thread owns the selection and hotkeys. It never waits for another
//! application to convert data. Only an authorised worker can request UTF8_STRING.
use super::{Host, *};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use x11rb::protocol::xkb::{self, ConnectionExt as _};
use x11rb::{
    COPY_DEPTH_FROM_PARENT, CURRENT_TIME, NONE,
    connection::{Connection, RequestConnection},
    protocol::{
        Event,
        xfixes::{ConnectionExt as _, SelectionEventMask},
        xproto::*,
    },
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        CLIPBOARD, TARGETS, UTF8_STRING, CLIPLOOM_CONTROL, CLIPLOOM_RESULT,
        PASSWORD: b"x-kde-passwordManagerHint",
        KDE_PASSWORD: b"application/x-kde-passwordManagerHint",
        SECRET: b"application/x-keepassxc-password-hint",
    }
}

type Job = Box<dyn FnOnce(&mut Server, Timestamp) + Send>;
type Cache = Option<(Stamp, Result<Meta, Fault>)>;
#[derive(Default)]
struct Hotkeys {
    capture: AtomicBool,
    held: AtomicBool,
}

fn masks(key: Key) -> [ModMask; 4] {
    let mut base = ModMask::default();
    for (bit, native) in [
        (Key::CTRL, ModMask::CONTROL),
        (Key::ALT, ModMask::M1),
        (Key::SHIFT, ModMask::SHIFT),
        (Key::CMD, ModMask::M4),
    ] {
        if key.modifiers() & bit != 0 {
            base |= native;
        }
    }
    [
        base,
        base | ModMask::LOCK,
        base | ModMask::M2,
        base | ModMask::LOCK | ModMask::M2,
    ]
}

pub struct Desktop {
    client: Arc<Client>,
    generation: Arc<AtomicU64>,
    hotkeys: Arc<Hotkeys>,
    thread: Option<JoinHandle<()>>,
}
struct Client {
    wake: RustConnection,
    window: Window,
    atoms: Atoms,
    jobs: mpsc::SyncSender<Job>,
    cached: Mutex<Cache>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    generation: u64,
    owner: Window,
    time: Timestamp,
}
struct Server {
    x: RustConnection,
    window: Window,
    root: Window,
    atoms: Atoms,
    sink: Sink,
    generation: Arc<AtomicU64>,
    stamp: Stamp,
    data: Option<String>,
    key: Option<(Keycode, Key)>,
    hotkeys: Arc<Hotkeys>,
    stop: bool,
}

fn unavailable<T>(_: T) -> Fault {
    Fault::Unavailable
}

fn hidden_window(x: &RustConnection, screen: usize) -> Result<Window, Fault> {
    let window = x.generate_id().map_err(unavailable)?;
    x.create_window(
        COPY_DEPTH_FROM_PARENT,
        window,
        x.setup().roots[screen].root,
        0,
        0,
        1,
        1,
        0,
        WindowClass::INPUT_OUTPUT,
        0,
        &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE),
    )
    .map_err(unavailable)?
    .check()
    .map_err(unavailable)?;
    Ok(window)
}

impl Host for Desktop {
    fn start(sink: Sink) -> Result<Self, Fault> {
        // XWayland only sees part of the session and has different ownership semantics.
        if std::env::var_os("WAYLAND_DISPLAY").is_some()
            || !std::env::var("DISPLAY").is_ok_and(|d| d.starts_with(':'))
        {
            return Err(Fault::Unsupported);
        }
        let (x, screen) = x11rb::connect(None).map_err(unavailable)?;
        let root = x.setup().roots[screen].root;
        let window = hidden_window(&x, screen)?;
        let atoms = Atoms::new(&x)
            .map_err(unavailable)?
            .reply()
            .map_err(unavailable)?;
        x.xfixes_query_version(5, 0)
            .map_err(unavailable)?
            .reply()
            .map_err(unavailable)?;
        let changes = SelectionEventMask::SET_SELECTION_OWNER
            | SelectionEventMask::SELECTION_WINDOW_DESTROY
            | SelectionEventMask::SELECTION_CLIENT_CLOSE;
        x.xfixes_select_selection_input(window, atoms.CLIPBOARD, changes)
            .map_err(unavailable)?
            .check()
            .map_err(unavailable)?;
        // A change baseline contains IDs only. Starting does not request even TARGETS.
        let owner = x
            .get_selection_owner(atoms.CLIPBOARD)
            .map_err(unavailable)?
            .reply()
            .map_err(unavailable)?
            .owner;
        let generation = Arc::new(AtomicU64::new(1));
        let hotkeys = Arc::new(Hotkeys::default());
        let server = Server {
            x,
            generation: generation.clone(),
            window,
            root,
            atoms,
            sink,
            stamp: Stamp {
                generation: 1,
                owner,
                time: CURRENT_TIME,
            },
            data: None,
            key: None,
            hotkeys: hotkeys.clone(),
            stop: false,
        };
        let (jobs, rx) = mpsc::sync_channel(8);
        let (wake, _) = x11rb::connect(None).map_err(unavailable)?;
        let client = Arc::new(Client {
            wake,
            window,
            atoms,
            jobs,
            cached: Mutex::new(None),
        });
        let thread = thread::Builder::new()
            .name("cliploom-x11".into())
            .spawn(move || server.run(rx))
            .map_err(unavailable)?;
        Ok(Self {
            client,
            generation,
            hotkeys,
            thread: Some(thread),
        })
    }

    fn clipboard(&self) -> Arc<dyn Clipboard> {
        self.client.clone()
    }
    // Last XFixes event processed here. Never request data or wait on the UI
    // thread. A worker still has to recheck ordered metadata at the X server.
    fn current_generation(&self) -> Option<u64> {
        match self.generation.load(Ordering::Acquire) {
            0 => None,
            generation => Some(generation),
        }
    }

    fn bind(&mut self, binding: Binding, key: Option<Key>) -> Result<(), Fault> {
        if binding == Binding::Direct {
            return if key.is_none() {
                Ok(())
            } else {
                Err(Fault::Unsupported)
            };
        }
        self.client.call(move |s, _| s.bind(key))?
    }
    fn set_binding_capture(&mut self, active: bool) {
        self.hotkeys.capture.store(active, Ordering::Release);
    }
    fn binding_released(&self, _: Key) -> bool {
        // The grab owns the registered trigger. Other key-ups and modifiers
        // belong to the local CPUI recorder. Never poll the whole X keymap.
        self.generation.load(Ordering::Acquire) != 0 && !self.hotkeys.held.load(Ordering::Acquire)
    }
    fn tray_available(&self) -> bool {
        false
    }
    fn send_available(&self) -> bool {
        false
    }
    fn released(&self) -> bool {
        false
    }
    fn restore(&mut self, _: &Target) -> Result<(), Fault> {
        Err(Fault::Unsupported)
    }
    fn focused(&self, _: &Target) -> bool {
        false
    }
    fn focus_permit(&self, _: &Target) -> Permit {
        Arc::new(|| false)
    }
    fn send(&mut self, _: &Target, _: u64, _: &Permit) -> Sent {
        Sent::None
    }
}

impl Drop for Desktop {
    fn drop(&mut self) {
        if self.client.call(|s, _| s.stop = true).is_ok()
            && let Some(thread) = self.thread.take()
        {
            let _ = thread.join();
        }
    }
}

impl Client {
    // Wake through the X server. Its event queue orders the job behind preceding
    // ownership changes, including a new copy by the same owner. No idle polling.
    fn call<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Server, Timestamp) -> T + Send + 'static,
    ) -> Result<T, Fault> {
        let (tx, rx) = mpsc::channel();
        let deadline = Instant::now() + Duration::from_millis(400);
        self.jobs
            .try_send(Box::new(move |s, time| {
                if Instant::now() < deadline {
                    let _ = tx.send(f(s, time));
                }
            }))
            .map_err(|_| Fault::Busy)?;
        self.wake
            .change_property8(
                PropMode::REPLACE,
                self.window,
                self.atoms.CLIPLOOM_CONTROL,
                AtomEnum::INTEGER,
                &[0],
            )
            .map_err(unavailable)?;
        self.wake.flush().map_err(unavailable)?;
        rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .map_err(unavailable)
    }

    fn stamp(&self) -> Result<Stamp, Fault> {
        self.call(|s, _| s.stamp)
    }

    // Fresh requestor per conversion. Late notifications and INCR transfers
    // cannot cross into the next operation. Dropping the socket cancels the request.
    fn convert(&self, stamp: Stamp, permit: Option<&Permit>) -> Result<GetPropertyReply, Fault> {
        let a = self.atoms;
        let (target, ty, max) = if permit.is_some() {
            (a.UTF8_STRING, a.UTF8_STRING, FORMAT_LIMIT)
        } else {
            (a.TARGETS, AtomEnum::ATOM.into(), 4096)
        };
        let valid = || {
            if self.stamp()? != stamp {
                return Err(Fault::Changed);
            }
            if permit.is_some_and(|allowed| !allowed()) {
                return Err(Fault::Expired);
            }
            Ok(())
        };
        let (x, screen) = x11rb::connect(None).map_err(unavailable)?;
        let window = hidden_window(&x, screen)?;
        valid()?;
        x.convert_selection(window, a.CLIPBOARD, target, a.CLIPLOOM_RESULT, stamp.time)
            .map_err(unavailable)?;
        x.flush().map_err(unavailable)?;
        let deadline = Instant::now() + Duration::from_millis(350);
        loop {
            if Instant::now() >= deadline {
                return Err(Fault::Busy);
            }
            if permit.is_some_and(|allowed| !allowed()) {
                return Err(Fault::Expired);
            }
            match x.poll_for_event().map_err(unavailable)? {
                Some(Event::SelectionNotify(e))
                    if e.requestor == window
                        && e.selection == a.CLIPBOARD
                        && e.target == target =>
                {
                    if e.property != a.CLIPLOOM_RESULT {
                        return Err(Fault::Unsupported);
                    }
                    valid()?;
                    let reply = x
                        .get_property(true, window, e.property, ty, 0, (max / 4) as u32)
                        .map_err(unavailable)?
                        .reply()
                        .map_err(unavailable)?;
                    valid()?;
                    if reply.type_ != ty {
                        return Err(Fault::Unsupported);
                    }
                    if reply.bytes_after != 0 {
                        return Err(Fault::TooLarge);
                    }
                    return Ok(reply);
                }
                None => thread::sleep(Duration::from_millis(2)),
                _ => (),
            }
        }
    }
    fn inspect(&self, stamp: Stamp) -> Result<Meta, Fault> {
        let own = stamp.owner == self.window;
        let mut meta = Meta {
            image: None,
            generation: stamp.generation,
            origin: Origin::Unknown,
            sensitive: false,
            own,
            text: own,
            html: false,
            complete: false,
        };
        if stamp.owner != NONE && !own {
            let a = self.atoms;
            let reply = self.convert(stamp, None)?;
            for ty in reply.value32().ok_or(Fault::Invalid)? {
                meta.text |= ty == a.UTF8_STRING;
                meta.sensitive |= [a.PASSWORD, a.KDE_PASSWORD, a.SECRET].contains(&ty);
            }
        }
        Ok(meta)
    }
}
impl Clipboard for Client {
    fn metadata(&self) -> Result<Meta, Fault> {
        // Cache negative replies, too. Repeated polls must not wake a stalled owner.
        let mut cached = self.cached.lock().map_err(unavailable)?;
        let stamp = self.stamp()?;
        if let Some((_, reply)) = cached.as_ref().filter(|(s, _)| *s == stamp) {
            return reply.clone();
        }
        let reply = self.inspect(stamp);
        *cached = Some((stamp, reply.clone()));
        reply
    }

    fn read(&self, expected: &Meta, permit: &Permit) -> Result<Payload, Fault> {
        if !permit() {
            return Err(Fault::Expired);
        }
        let stamp = self.stamp()?;
        if stamp.generation != expected.generation
            || !matches!(self.cached.lock().map_err(unavailable)?.as_ref(),Some((s,Ok(meta))) if *s==stamp && meta==expected)
        {
            return Err(Fault::Changed);
        }
        if expected.sensitive {
            return Err(Fault::Sensitive);
        }
        if !expected.text || expected.own {
            return Err(Fault::Unsupported);
        }
        let reply = self.convert(stamp, Some(permit))?;
        if reply.format != 8 {
            return Err(Fault::Invalid);
        }
        let text = String::from_utf8(reply.value).map_err(|_| Fault::Invalid)?;
        if text.is_empty() || text.contains('\0') {
            return Err(Fault::Invalid);
        }
        Ok(Payload {
            text,
            html: None,
            image: None,
        })
    }

    fn write(&self, expected: u64, payload: &Payload, mode: WriteMode, permit: &Permit) -> Written {
        if mode != WriteMode::User || payload.html.is_some() {
            return Written::Rejected(Fault::Unsupported);
        }
        if payload.text.len() > FORMAT_LIMIT {
            return Written::Rejected(Fault::TooLarge);
        }
        if payload.text.is_empty() || payload.text.contains('\0') {
            return Written::Rejected(Fault::Invalid);
        }
        if !permit() {
            return Written::Rejected(Fault::Expired);
        }
        let (data, permit) = (payload.text.clone(), permit.clone());
        match self.call(move |s, time| s.claim(expected, data, permit, time)) {
            Ok(Ok(())) => match self.stamp() {
                Ok(after)
                    if after.owner == self.window
                        && expected.checked_add(1) == Some(after.generation) =>
                {
                    Written::Complete(after.generation)
                }
                _ => Written::Unknown,
            },
            Ok(Err(Fault::Unknown)) | Err(_) => Written::Unknown,
            Ok(Err(e)) => Written::Rejected(e),
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // A disconnected or stopped event loop can no longer vouch for its stamp.
        self.generation.store(0, Ordering::Release);
    }
}

impl Server {
    fn run(mut self, jobs: mpsc::Receiver<Job>) {
        while !self.stop {
            let Ok(event) = self.x.wait_for_event() else {
                break;
            };
            match event {
                Event::PropertyNotify(e)
                    if e.response_type & 128 == 0
                        && e.window == self.window
                        && e.atom == self.atoms.CLIPLOOM_CONTROL =>
                {
                    if let Ok(job) = jobs.try_recv() {
                        job(&mut self, e.time)
                    }
                }
                Event::XfixesSelectionNotify(e)
                    if e.response_type & 128 == 0 && e.selection == self.atoms.CLIPBOARD =>
                {
                    let Some(generation) = self.stamp.generation.checked_add(1) else {
                        break;
                    };
                    self.stamp = Stamp {
                        generation,
                        owner: e.owner,
                        time: e.timestamp,
                    };
                    self.generation.store(generation, Ordering::Release);
                    if e.owner != self.window {
                        self.data = None
                    }
                    (self.sink)(NativeEvent::Changed);
                }
                Event::SelectionRequest(e) if e.response_type & 128 == 0 => self.serve(e),
                Event::KeyRelease(e)
                    if e.response_type & 128 == 0
                        && self.key.is_some_and(|(k, _)| e.detail == k) =>
                {
                    self.hotkeys.held.store(false, Ordering::Release);
                }
                Event::KeyPress(e) if e.response_type & 128 == 0 => {
                    let Some((code, key)) = self.key else {
                        continue;
                    };
                    // Low eight bits are the X modifier mask; higher bits are
                    // mouse buttons. Recheck queued events after rebinding.
                    if e.detail != code
                        || !masks(key)
                            .into_iter()
                            .any(|m| u16::from(m) == (u16::from(e.state) & 0xff))
                        || self.hotkeys.held.swap(true, Ordering::AcqRel)
                    {
                        continue;
                    }
                    if self.hotkeys.capture.load(Ordering::Acquire) {
                        (self.sink)(NativeEvent::Recorded(key));
                    } else {
                        (self.sink)(NativeEvent::Panel(Invocation {
                            generation: Some(self.stamp.generation),
                            target: None,
                        }))
                    }
                }
                _ => (),
            }
        }
    }

    fn claim(
        &mut self,
        expected: u64,
        data: String,
        permit: Permit,
        time: Timestamp,
    ) -> Result<(), Fault> {
        if self.stamp.generation != expected {
            return Err(Fault::Changed);
        }
        if data.len() + 64 > self.x.maximum_request_bytes() {
            return Err(Fault::TooLarge);
        }
        let a = self.atoms.CLIPBOARD;
        let owner = || {
            self.x
                .get_selection_owner(a)
                .map_err(unavailable)?
                .reply()
                .map(|r| r.owner)
                .map_err(unavailable)
        };
        if self.stamp.owner != owner()? {
            return Err(Fault::Changed);
        }
        if !permit() {
            return Err(Fault::Expired);
        }
        // Until XFixes confirms ownership, don't validate a stale field paste.
        self.generation.store(0, Ordering::Release);
        // A later ownership change can invalidate the request at the server too.
        self.x
            .set_selection_owner(self.window, a, time)
            .map_err(|_| Fault::Unknown)?;
        if owner().map_err(|_| Fault::Unknown)? != self.window {
            return Err(Fault::Unknown);
        }
        self.data = Some(data);
        Ok(())
    }

    fn serve(&self, req: SelectionRequestEvent) {
        let a = self.atoms;
        if req.selection != a.CLIPBOARD || req.owner != self.window {
            return;
        }
        let p = if req.property == NONE {
            req.target
        } else {
            req.property
        };
        let ok = if let Some(data) = &self.data {
            if req.target == a.TARGETS {
                self.x
                    .change_property32(
                        PropMode::REPLACE,
                        req.requestor,
                        p,
                        AtomEnum::ATOM,
                        &[a.TARGETS, a.UTF8_STRING],
                    )
                    .is_ok()
            } else if req.target == a.UTF8_STRING {
                self.x
                    .change_property8(
                        PropMode::REPLACE,
                        req.requestor,
                        p,
                        a.UTF8_STRING,
                        data.as_bytes(),
                    )
                    .is_ok()
            } else {
                false
            }
        } else {
            false
        };
        let event = SelectionNotifyEvent {
            response_type: SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: req.time,
            requestor: req.requestor,
            selection: req.selection,
            target: req.target,
            property: if ok { p } else { NONE },
        };
        let _ = self
            .x
            .send_event(false, req.requestor, EventMask::NO_EVENT, event);
        let _ = self.x.flush();
    }

    fn bind(&mut self, key: Option<Key>) -> Result<(), Fault> {
        let code = if let Some(k) = key {
            let symbol = k.registration()?.primary().to_ascii_lowercase();
            let setup = self.x.setup();
            let first = setup.min_keycode;
            let map = self
                .x
                .get_keyboard_mapping(first, setup.max_keycode - first + 1)
                .map_err(unavailable)?
                .reply()
                .map_err(unavailable)?;
            let idx = map
                .keysyms
                .chunks(usize::from(map.keysyms_per_keycode).max(1))
                .position(|syms| syms.first() == Some(&u32::from(symbol)))
                .ok_or(Fault::Unsupported)?;
            Some((first + idx as u8, k))
        } else {
            None
        };
        if code == self.key {
            return Ok(());
        }
        if code.is_some() && self.hotkeys.held.load(Ordering::Acquire) {
            return Err(Fault::Busy);
        }
        let release = |(k, key)| {
            for m in masks(key) {
                let _ = self.x.ungrab_key(k, self.root, m);
            }
            let _ = self.x.flush();
        };
        if let Some((k, key)) = code {
            // Per-client only. Ignore OS repeats until the physical key-up.
            if self.key.is_none() {
                let repeat = xkb::PerClientFlag::DETECTABLE_AUTO_REPEAT;
                let none = xkb::BoolCtrl::default();
                if !self
                    .x
                    .xkb_use_extension(1, 0)
                    .map_err(unavailable)?
                    .reply()
                    .map_err(unavailable)?
                    .supported
                    || !self
                        .x
                        .xkb_per_client_flags(
                            xkb::ID::USE_CORE_KBD.into(),
                            repeat,
                            repeat,
                            none,
                            none,
                            none,
                        )
                        .map_err(unavailable)?
                        .reply()
                        .map_err(unavailable)?
                        .value
                        .contains(repeat)
                {
                    return Err(Fault::Unsupported);
                }
            }
            for m in masks(key) {
                if !self
                    .x
                    .grab_key(false, self.root, m, k, GrabMode::ASYNC, GrabMode::ASYNC)
                    .is_ok_and(|request| request.check().is_ok())
                {
                    release((k, key));
                    return Err(Fault::Conflict);
                }
            }
        }
        if let Some(old) = self.key {
            release(old)
        }
        self.key = code;
        self.hotkeys.held.store(false, Ordering::Release);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
