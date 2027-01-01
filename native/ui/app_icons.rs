//! Small application artwork is shared between the shelf and the library.
//! The worker gets a source identifier only, never a history payload or title.
use super::{app_color, logo};
use cliploom::{model::Lease, platform::Origin};
use cpui::{Bitmap, Color, Ui, Waker};
use std::{
    collections::VecDeque,
    hash::{BuildHasher, RandomState},
    sync::mpsc::{self, Receiver, SyncSender},
    time::{Duration, Instant},
};

const SIDE: u32 = 64;
const CAPACITY: usize = 64;
const QUEUE: usize = cliploom::runtime::ICON_QUEUE;
const RETRY: Duration = Duration::from_secs(30);
type Loader = fn(&str, u32) -> Option<Vec<u8>>;

#[derive(Clone)]
pub(super) struct Artwork {
    pub(super) bitmap: Bitmap,
    pub(super) accent: Color,
}

impl Artwork {
    fn new(pixels: Vec<u8>) -> Option<Self> {
        let bitmap = Bitmap::from_rgba(SIDE, SIDE, pixels)?;
        if !bitmap.rgba().as_chunks::<4>().0.iter().any(|p| p[3] >= 64) {
            return None;
        }
        let accent = app_color::dominant(bitmap.rgba());
        Some(Self { bitmap, accent })
    }
}

struct Request {
    name: String,
    key: u64,
    lease: Lease,
    wake: Waker,
}

struct ResultIcon {
    key: u64,
    lease: Lease,
    image: Option<Artwork>,
}

struct Worker {
    requests: SyncSender<Request>,
    results: Receiver<ResultIcon>,
}

impl Worker {
    fn start(load: Loader) -> Option<Self> {
        let (requests, jobs) = mpsc::sync_channel::<Request>(QUEUE);
        let (send, results) = mpsc::sync_channel(QUEUE);
        std::thread::Builder::new()
            .name("cliploom-icons".into())
            .spawn(move || {
                while let Ok(request) = jobs.recv() {
                    if !request.lease.valid() {
                        continue;
                    }
                    let image = load(&request.name, SIDE).and_then(Artwork::new);
                    if request.lease.valid() {
                        let ready = ResultIcon {
                            key: request.key,
                            lease: request.lease,
                            image,
                        };
                        if send.send(ready).is_err() {
                            break;
                        }
                        request.wake.wake();
                    }
                }
            })
            .ok()?;
        Some(Self { requests, results })
    }
}

enum State {
    Pending,
    Missing(Instant),
    Loaded(Artwork),
}

pub(crate) struct Icons {
    load: Option<Loader>,
    worker: Option<Worker>,
    keys: RandomState,
    // One 64x64 RGBA bitmap per app, at most 1 MiB retained. No raw source
    // name, event identifier, user document or OS image handle in the cache.
    entries: VecDeque<(u64, State)>,
    lease: Option<Lease>,
    latest: u64,
}

impl Default for Icons {
    fn default() -> Self {
        Self {
            load: cfg!(all(not(test), any(target_os = "macos", windows)))
                .then_some(cliploom::platform::load_app_icon as Loader),
            worker: None,
            keys: RandomState::new(),
            entries: VecDeque::new(),
            lease: None,
            latest: 0,
        }
    }
}

impl Icons {
    pub(super) fn begin(&mut self, s: &super::State) {
        if self.lease.as_ref().is_none_or(|l| !l.valid()) {
            self.entries.clear();
            self.latest = 0;
            self.lease = Some(s.epoch().lease());
        }
        let Some(worker) = &self.worker else { return };
        while let Ok(reply) = worker.results.try_recv() {
            if !reply.lease.valid() {
                continue;
            }
            if let Some((_, slot)) = self.entries.iter_mut().find(|(key, _)| *key == reply.key) {
                *slot = reply
                    .image
                    .map_or_else(|| State::Missing(Instant::now()), State::Loaded);
            }
        }
    }

    pub(super) fn prepare(&mut self, s: &super::State, wake: impl FnOnce() -> Waker) {
        self.begin(s);
        if let Some((id, origin)) = s.newest_origin()
            && id != self.latest
        {
            self.latest = id;
            if let Origin::Verified(name) | Origin::Inferred(name) = origin {
                self.get(name, wake);
            }
        }
    }

    pub(super) fn source(&mut self, ui: &Ui<'_>, origin: &Origin) -> Option<Artwork> {
        match origin {
            Origin::Verified(name) | Origin::Inferred(name) => self.get(name, || ui.waker()),
            Origin::Manual => {
                static ACCENT: std::sync::OnceLock<Color> = std::sync::OnceLock::new();
                Some(Artwork {
                    bitmap: logo().clone(),
                    accent: *ACCENT.get_or_init(|| app_color::dominant(logo().rgba())),
                })
            }
            Origin::Unknown => None,
        }
    }

    pub(super) fn target(&mut self, ui: &Ui<'_>, name: &str) -> Option<Artwork> {
        self.get(name, || ui.waker())
    }

    fn get(&mut self, name: &str, wake: impl FnOnce() -> Waker) -> Option<Artwork> {
        if name.trim().is_empty() || name.len() > 512 || name.chars().any(char::is_control) {
            return None;
        }
        let key = self.keys.hash_one(name);
        if let Some(pos) = self.entries.iter().position(|(k, _)| *k == key) {
            match &self.entries[pos].1 {
                State::Loaded(art) => {
                    let art = art.clone();
                    if let Some(entry) = self.entries.remove(pos) {
                        self.entries.push_back(entry);
                    }
                    return Some(art);
                }
                State::Pending => return None,
                State::Missing(t) if t.elapsed() < RETRY => return None,
                State::Missing(_) => {
                    self.entries.remove(pos);
                }
            }
        }
        let load = self.load?;
        let lease = self.lease.as_ref()?.clone();
        if self.worker.is_none() {
            self.worker = Worker::start(load);
            if self.worker.is_none() {
                self.load = None;
                return None;
            }
        }
        let req = Request {
            name: name.to_owned(),
            key,
            lease,
            wake: wake(),
        };
        let worker = self.worker.as_ref()?;
        if let Err(err) = worker.requests.try_send(req) {
            if matches!(err, mpsc::TrySendError::Disconnected(_)) {
                self.worker = None;
                self.entries
                    .retain(|(_, state)| !matches!(state, State::Pending));
                self.load = None;
            }
            return None;
        }
        if self.entries.len() >= CAPACITY
            && let Some(index) = self
                .entries
                .iter()
                .position(|(_, state)| !matches!(state, State::Pending))
        {
            self.entries.remove(index);
        }
        self.entries.push_back((key, State::Pending));
        None
    }
}

#[cfg(test)]
#[allow(
    dead_code,
    reason = "The AppKit driver does not install an offscreen fixture."
)]
impl Icons {
    pub(crate) fn loaded(&self, id: &str) -> bool {
        let key = self.keys.hash_one(id);
        self.entries
            .iter()
            .any(|(k, e)| *k == key && matches!(e, State::Loaded(_)))
    }
    pub(crate) fn fixture(&mut self, load: Loader) {
        self.load = Some(load);
    }
}
