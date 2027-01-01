//! One storage owner per profile. No clipboard or UI object is accessible to
//! this worker. Only final, policy-filtered payloads and metadata go in.
mod db;
#[cfg(all(test, target_os = "macos"))]
mod guest;
mod keys;
mod panel;
mod read;
use crate::rules::{book::Book, plan};
use crate::{
    model::{History, HistoryBody, Lease, RecordStamp, now_ms},
    platform::{Fault, Key, Origin, Payload, Permit},
    session::Recording,
};
use db::Database;
pub(crate) use read::{READ_BYTES, READ_ROWS, Read, ReadResult};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, SyncSender, TryRecvError},
    thread::{self, JoinHandle},
};
use zeroize::Zeroizing;

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Settings {
    pub recording: Recording,
    pub panel_key: Option<Key>,
    pub strict: bool,
    pub excluded: Vec<String>,
    // Do not store the user's masking literal. On a later launch require
    // renewed configuration before any capture can resume.
    pub mask: bool,
    pub images: bool,
}
#[derive(Clone)]
pub(crate) struct State {
    pub history: History,
    pub settings: Settings,
    pub templates: crate::template::catalog::Catalog,
    pub rules: Arc<Book>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Error {
    Locked,
    Missing,
    Invalid,
    Version,
    Recovery,
    InUse,
    Io,
    Unavailable,
    Cancelled,
    Refused(Fault),
    Overloaded,
}
impl From<keys::KeyError> for Error {
    fn from(value: keys::KeyError) -> Self {
        use keys::KeyError as K;
        match value {
            K::Locked => Self::Locked,
            K::Missing => Self::Missing,
            K::Invalid | K::Exists => Self::Invalid,
            K::Unavailable => Self::Unavailable,
        }
    }
}
impl From<std::io::Error> for Error {
    fn from(_: std::io::Error) -> Self {
        Self::Io
    }
}
impl From<rusqlite::Error> for Error {
    fn from(_: rusqlite::Error) -> Self {
        Self::Io
    }
}
impl From<Fault> for Error {
    fn from(e: Fault) -> Self {
        Self::Refused(e)
    }
}
impl Error {
    pub fn message(self) -> &'static str {
        match self {
            Self::Locked => "本机历史尚未解锁。解锁后点重试。",
            Self::Missing => "找不到本机历史的钥匙。原库已保留，请先恢复原钥匙。",
            Self::Invalid => "本机历史不完整或无法核对，原库已保留。请检查原有文件后重试。",
            Self::Version => "资料库版本不兼容，请使用对应版本的 Cliploom。",
            Self::Recovery => "本机历史升级未完成，原有文件已保留。请检查存储空间后重试。",
            Self::InUse => "本机历史正在另一个桌面中使用，请先退出另一份应用。",
            Self::Io => "本机历史读写失败，记录已暂停。请检查文件和剩余空间后重试。",
            Self::Unavailable => "暂时无法打开本机历史。请检查系统状态后重试。",
            Self::Cancelled => "操作已取消。",
            Self::Refused(Fault::TooLarge) => "历史容量已满，请先清理部分收藏。",
            Self::Refused(_) => "记录已变化，请重新选择。",
            Self::Overloaded => "待保存内容过多，已暂停记录。请稍后重试。",
        }
    }
}

pub(crate) enum Edit {
    Capture {
        stamp: RecordStamp,
        data: Payload,
        origin: Origin,
        applied: Vec<crate::rules::Pin>,
        protected: bool,
        generation: u64,
        lease: Lease,
    },
    SaveCopy {
        stamp: RecordStamp,
        data: std::sync::Arc<Payload>,
        protected: bool,
        source: Option<u64>,
        expires: Option<u64>,
        lease: Lease,
        request: u64,
    },
    Template(crate::template::catalog::Change, Lease),
    Rules {
        base: u64,
        next: Arc<Book>,
        lease: Lease,
    },
    Favorite(u64, bool),
    Group(u64, Option<String>),
    ChangeGroup(String, Option<String>),
    Delete(u64),
    ClearUnstarred,
    Configure(Settings, bool),
    // May follow an open whose settings have not reached the UI yet.
    PauseIfRecording,
    StopAll,
    Shortcut(Option<Key>),
    Prune,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Effect {
    Captured { generation: u64, id: u64 },
    SavedCopy { request: u64, id: u64 },
    Changed,
    Template,
    Rules,
    Control,
    Expired,
}
impl Edit {
    fn size(&self) -> usize {
        match self {
            Self::Capture { data, .. } => data.size(),
            Self::SaveCopy { data, .. } => data.size(),
            _ => 0,
        }
    }
    fn apply(self, state: &mut State, db: &Database) -> Result<Effect, Error> {
        let h = &mut state.history;
        h.prune(now_ms());
        match self {
            Self::Capture {
                stamp,
                data,
                origin,
                applied,
                protected,
                generation,
                ..
            } => {
                if state.settings.recording != Recording::On
                    || data.image.is_some()
                        && (!state.settings.images || state.settings.mask || protected)
                {
                    return Err(Error::Cancelled);
                }
                let body = db
                    .existing(&data, protected)?
                    .unwrap_or_else(|| HistoryBody::resident(data));
                let id = h.record_body(stamp, body, origin, protected, applied)?;
                return Ok(Effect::Captured { generation, id });
            }
            Self::SaveCopy {
                stamp,
                data,
                protected,
                source,
                request,
                ..
            } => {
                if state.settings.recording != Recording::On
                    || source.is_some_and(|id| h.get(id).is_none())
                    || state.settings.mask && !protected
                    || data.html.is_some()
                    || data.image.is_some()
                {
                    return Err(Error::Refused(Fault::Expired));
                }
                let body = db
                    .existing(&data, protected)?
                    .unwrap_or_else(|| Arc::new(HistoryBody::Resident(data)));
                let id = h.record_body(stamp, body, Origin::Manual, protected, vec![])?;
                return Ok(Effect::SavedCopy { request, id });
            }
            Self::Rules { base, next, .. } => {
                if state.rules.revision != base
                    || next.revision != base.checked_add(1).ok_or(Error::Invalid)?
                {
                    return Err(Error::Refused(Fault::Expired));
                }
                plan::validate(&next, &state.templates)
                    .map_err(|_| Error::Refused(Fault::Invalid))?;
                state.rules = next;
                return Ok(Effect::Rules);
            }
            Self::Template(change, _) => {
                if change
                    .delete_id()
                    .is_some_and(|id| state.rules.uses_template(id))
                {
                    return Err(Error::Refused(Fault::Denied));
                }
                state
                    .templates
                    .apply(change)
                    .map_err(|_| Error::Refused(Fault::Expired))?;
                return Ok(Effect::Template);
            }
            Self::Favorite(id, on) => h.set_favorite(id, on)?,
            Self::Group(id, name) => h.set_group(id, name)?,
            Self::ChangeGroup(old, name) => {
                let mut changed = false;
                for entry in h
                    .snapshot()
                    .iter()
                    .filter(|v| v.group.as_ref() == Some(&old))
                {
                    h.set_group(entry.id, name.clone())?;
                    changed = true;
                }
                if !changed {
                    return Err(Error::Refused(Fault::Expired));
                }
            }
            Self::Delete(id) => {
                if !h.remove(id) {
                    return Err(Error::Refused(Fault::Expired));
                }
            }
            Self::ClearUnstarred => h.clear_unstarred(),
            Self::Shortcut(key) => {
                state.settings.panel_key = key;
                return Ok(Effect::Control);
            }
            Self::PauseIfRecording => {
                if state.settings.recording == Recording::On {
                    state.settings.recording = Recording::Paused;
                }
                return Ok(Effect::Control);
            }
            Self::StopAll => {
                state.settings.recording = Recording::Stopped;
                return Ok(Effect::Control);
            }
            Self::Configure(settings, clear) => {
                if clear || settings.recording == Recording::Off {
                    h.clear()
                }
                state.settings = settings;
                return Ok(Effect::Control);
            }
            Self::Prune => return Ok(Effect::Expired),
        }
        Ok(Effect::Changed)
    }
}

pub(crate) enum Command {
    Discover,
    SavePanel(Option<Key>),
    Enable(Settings),
    Retry,
    Unlock,
    Lock,
    Edit(Edit),
    Read(Read, Permit),
    Finish,
}
pub(crate) enum Response {
    Inactive {
        panel_key: Option<Key>,
        unreadable: bool,
    },
    PanelSaved(bool),
    Loaded(State, bool),
    Committed(
        History,
        Effect,
        crate::template::catalog::Catalog,
        Arc<Book>,
    ),
    CopyRefused(u64, Error),
    Read(Result<ReadResult, Fault>),
    Locked,
    NoChange,
}
pub(crate) struct Reply {
    pub number: u64,
    pub result: Result<Response, Error>,
    size: usize,
}
struct Job {
    number: u64,
    command: Command,
}
const MAX_PENDING: usize = 16;
const IN_FLIGHT: usize = 24 * 1024 * 1024;
pub(crate) struct Library {
    sender: Option<SyncSender<Job>>,
    replies: Receiver<Reply>,
    committed_inserts: Arc<AtomicU64>,
    join: Option<JoinHandle<Result<(), Error>>>,
    count: usize,
    bytes: usize,
    number: u64,
    reads: std::collections::HashMap<u64, usize>,
}

impl Library {
    pub fn start(dir: Option<PathBuf>, wake: cpui::Waker) -> Result<Self, Error> {
        Self::own(Worker::new(dir), wake)
    }

    fn own(mut worker: Worker, wake: cpui::Waker) -> Result<Self, Error> {
        // submit() caps ordinary and control jobs at MAX_PENDING + 8.
        // Keep the last slot for an ordered, nonblocking Finish.
        let (tx, rx) = mpsc::sync_channel::<Job>(MAX_PENDING + 8 + read::READ_PENDING + 1);
        let (done, replies) = mpsc::channel();
        let committed_inserts = Arc::new(AtomicU64::new(0));
        let commits = committed_inserts.clone();
        let join = thread::Builder::new()
            .name("clip-library".into())
            .spawn(move || {
                while let Ok(Job { number, command }) = rx.recv() {
                    if matches!(command, Command::Finish) {
                        return worker.finish();
                    }
                    let size = if let Command::Edit(ref edit) = command {
                        edit.size()
                    } else {
                        0
                    };
                    let copy = if let Command::Edit(Edit::SaveCopy { request, .. }) = &command {
                        Some(*request)
                    } else {
                        None
                    };
                    let result = match (copy, worker.execute(command)) {
                        (Some(request), Err(error @ (Error::Refused(_) | Error::Cancelled))) => {
                            Ok(Response::CopyRefused(request, error))
                        }
                        (_, other) => other,
                    };
                    // A later clear or lock can retire the UI receipt. Count
                    // actual inserts at the owner, independently of delivery.
                    if matches!(
                        &result,
                        Ok(Response::Committed(
                            _,
                            Effect::Captured { .. } | Effect::SavedCopy { .. },
                            _,
                            _
                        ))
                    ) {
                        commits.fetch_add(1, Ordering::Release);
                    }
                    if let Err(e) = &result
                        && !matches!(e, Error::Cancelled | Error::Refused(_))
                    {
                        worker.database = None;
                        worker.last_error = Some(*e);
                    }
                    if done
                        .send(Reply {
                            number,
                            result,
                            size,
                        })
                        .is_err()
                    {
                        break;
                    }
                    wake.wake();
                }
                // Sender loss, including a shutdown with unsettled IO, must
                // leave the last transaction marked as interrupted.
                Ok(())
            })?;
        Ok(Self {
            sender: Some(tx),
            replies,
            committed_inserts,
            join: Some(join),
            count: 0,
            bytes: 0,
            number: 0,
            reads: Default::default(),
        })
    }
    pub fn submit(&mut self, command: Command) -> Result<u64, Error> {
        if let Command::Read(read, valid) = command {
            return self.try_read(read, valid);
        }
        let size = if let Command::Edit(ref e) = command {
            e.size()
        } else {
            0
        };
        let control = matches!(
            command,
            Command::Edit(Edit::Configure(..) | Edit::PauseIfRecording | Edit::StopAll)
                | Command::Lock
                | Command::Unlock
        );
        if self.count >= MAX_PENDING + if control { 8 } else { 0 } || self.bytes + size > IN_FLIGHT
        {
            return Err(Error::Overloaded);
        }
        self.number += 1;
        self.sender
            .as_ref()
            .ok_or(Error::Io)?
            .try_send(Job {
                number: self.number,
                command,
            })
            .map_err(|_| Error::Overloaded)?;
        self.bytes += size;
        self.count += 1;
        Ok(self.number)
    }
    pub fn try_read(&mut self, read: Read, valid: Permit) -> Result<u64, Error> {
        let cost = read.cost()?;
        if self.reads.len() >= read::READ_PENDING
            || self.reads.values().sum::<usize>() + cost > IN_FLIGHT
        {
            return Err(Error::Overloaded);
        }
        if !valid() {
            return Err(Error::Cancelled);
        }
        self.number += 1;
        self.sender
            .as_ref()
            .ok_or(Error::Io)?
            .try_send(Job {
                number: self.number,
                command: Command::Read(read, valid),
            })
            .map_err(|e| match e {
                mpsc::TrySendError::Full(_) => Error::Overloaded,
                mpsc::TrySendError::Disconnected(_) => Error::Io,
            })?;
        self.reads.insert(self.number, cost);
        Ok(self.number)
    }
    pub fn receive(&mut self) -> Option<Reply> {
        let r = match self.replies.try_recv() {
            Ok(r) => r,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) if self.count > 0 || !self.reads.is_empty() => {
                self.reads.clear();
                self.count = 1;
                Reply {
                    number: self.number,
                    result: Err(Error::Io),
                    size: self.bytes,
                }
            }
            _ => return None,
        };
        if self.reads.remove(&r.number).is_none() {
            self.count -= 1;
            self.bytes -= r.size;
        }
        Some(r)
    }
    pub fn committed_inserts(&self) -> u64 {
        self.committed_inserts.load(Ordering::Acquire)
    }
    pub fn pending(&self) -> bool {
        self.count != 0
    }

    pub fn close(&mut self) {
        // Explicit exit is distinct from a dropped or interrupted owner.
        // Drop joins only after CPUI has left the active application loop.
        if let Some(tx) = self.sender.take()
            && tx
                .try_send(Job {
                    number: 0,
                    command: Command::Finish,
                })
                .is_err()
        {
            eprintln!("Cliploom: history shutdown request unavailable");
        }
    }
}
impl Drop for Library {
    fn drop(&mut self) {
        self.sender.take();
        if let Some(j) = self.join.take()
            && !matches!(j.join(), Ok(Ok(())))
        {
            eprintln!("Cliploom: history shutdown not confirmed");
        }
    }
}

struct Worker {
    directory: Option<PathBuf>,
    guard: Option<File>,
    database: Option<Database>,
    last_error: Option<Error>,
    suspended: bool,
    // Memory-only equivalent for the isolated UI harness.
    fixture_panel: Option<Option<Key>>,
}
impl Worker {
    fn new(directory: Option<PathBuf>) -> Self {
        Self {
            directory,
            guard: None,
            database: None,
            last_error: None,
            suspended: false,
            fixture_panel: None,
        }
    }
    fn execute(&mut self, command: Command) -> Result<Response, Error> {
        match command {
            // A preference failure is independent of library health. Never
            // close an active database or change capture settings for it.
            Command::SavePanel(key) => Ok(Response::PanelSaved(self.save_panel(key))),
            Command::Discover | Command::Enable(_) | Command::Retry | Command::Unlock => {
                self.open(command)
            }
            Command::Lock => {
                self.suspended |= self.database.take().is_some();
                Ok(Response::Locked)
            }
            Command::Finish => unreachable!(),
            Command::Read(read, valid) => Ok(Response::Read(
                self.database
                    .as_ref()
                    .ok_or(Fault::Unavailable)
                    .and_then(|db| db.read(read, &valid)),
            )),
            // Discovery may have returned Inactive. A queued shutdown must
            // never create a profile or convert an absent profile to an error.
            Command::Edit(Edit::StopAll | Edit::PauseIfRecording)
                if self.database.is_none() && self.last_error.is_none() =>
            {
                Ok(Response::NoChange)
            }
            Command::Edit(change) => {
                let db = self
                    .database
                    .as_mut()
                    .ok_or(self.last_error.unwrap_or(Error::Unavailable))?;
                let (lease, expires) = match &change {
                    Edit::Capture { lease, .. }
                    | Edit::Template(_, lease)
                    | Edit::Rules { lease, .. } => (Some(lease.clone()), None),
                    Edit::SaveCopy { lease, expires, .. } => (Some(lease.clone()), *expires),
                    _ => (None, None),
                };
                let permit = || {
                    lease.as_ref().is_none_or(Lease::valid) && expires.is_none_or(|t| now_ms() < t)
                };
                if !permit() {
                    return Err(Error::Cancelled);
                }
                let mut state = db.state().clone();
                if matches!(change, Edit::Prune) && !state.history.prune(now_ms()) {
                    return Ok(Response::NoChange);
                }
                let effect = change.apply(&mut state, db)?;
                db.save(state, permit)?;
                let history = db.state().history.clone();
                let templates = db.state().templates.clone();
                let rules = db.state().rules.clone();
                if db.state().settings.recording == Recording::Off {
                    self.deactivate()?;
                }
                Ok(Response::Committed(history, effect, templates, rules))
            }
        }
    }

    fn open(&mut self, command: Command) -> Result<Response, Error> {
        let retry = matches!(command, Command::Retry);
        let unlock = matches!(command, Command::Unlock) && self.suspended;
        let enable = if let Command::Enable(s) = command {
            Some(s)
        } else {
            None
        };
        let mut interrupted = false;
        if self.database.is_none() {
            let Some(dir) = self.directory.clone() else {
                // Synthetic, explicitly constructed offscreen fixtures only.
                let Some(settings) = enable.clone() else {
                    return Ok(self.inactive(Some(Key::DEFAULT_PANEL)));
                };
                self.database = Some(Database::create(
                    None,
                    &*random::<32>()?,
                    "fixture",
                    settings,
                )?);
                return self.loaded(false);
            };
            let live = dir.join("library");
            if !live.try_exists()? && enable.is_none() {
                if self.last_error.is_some() || unlock {
                    return Err(Error::Missing);
                }
                return Ok(self.inactive(Some(Key::DEFAULT_PANEL)));
            }
            if self.guard.is_none() {
                private_directory(&dir)?;
                let lock = dir.join("library.lock");
                if lock.try_exists()? && !fs::symlink_metadata(&lock)?.is_file() {
                    return Err(Error::Invalid);
                }
                let f = OpenOptions::new()
                    .read(true)
                    .write(true)
                    .create(true)
                    .truncate(false)
                    .open(lock)?;
                f.try_lock().map_err(|_| Error::InUse)?;
                self.guard = Some(f);
            }
            let (db, dirty) = if live.try_exists()? {
                let idfile = live.join("key.id");
                let file = live.join("history.db");
                if !fs::symlink_metadata(&live)?.is_dir() {
                    return Err(Error::Invalid);
                }
                // Missing pieces of an existing library require recovery,
                // not a retry with a new empty database.
                let required = |e: std::io::Error| match e.kind() {
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::InvalidData => {
                        Error::Invalid
                    }
                    _ => Error::Io,
                };
                let id_meta = fs::symlink_metadata(&idfile).map_err(required)?;
                if !id_meta.is_file() || id_meta.len() != 32 {
                    return Err(Error::Invalid);
                }
                match fs::symlink_metadata(&file) {
                    Ok(meta) if meta.is_file() && meta.len() != 0 => {}
                    Ok(_) => return Err(Error::Invalid),
                    Err(e)
                        if e.kind() == std::io::ErrorKind::NotFound
                            && db::recovery_available(&file)? => {}
                    Err(e) => return Err(required(e)),
                }
                let id = fs::read_to_string(idfile).map_err(required)?;
                db::preflight()?;
                let key = if retry {
                    keys::load_interactive(&live, &id)
                } else {
                    keys::load(&live, &id)
                }?;
                Database::open(&file, &key, &id, unlock)?
            } else {
                let settings = enable.clone().ok_or(Error::Missing)?;
                provision(&dir, &live, settings)?
            };
            interrupted = dirty;
            self.database = Some(db);
        }
        self.last_error = None;
        self.suspended = false;
        let db = self.database.as_mut().ok_or(Error::Unavailable)?;
        if db.state().settings.recording == Recording::Off {
            let Some(settings) = enable else {
                let fallback = db.state().settings.panel_key;
                self.deactivate()?;
                return Ok(self.inactive(fallback));
            };
            let mut next = db.state().clone();
            next.settings = settings;
            db.save(next, || true)?;
        }
        if retry && db.state().settings.recording == Recording::On {
            let mut next = db.state().clone();
            next.settings.recording = Recording::Paused;
            db.save(next, || true)?;
        }
        self.loaded(interrupted)
    }

    fn loaded(&self, interrupted: bool) -> Result<Response, Error> {
        Ok(Response::Loaded(
            self.database
                .as_ref()
                .ok_or(Error::Unavailable)?
                .state()
                .clone(),
            interrupted,
        ))
    }

    fn deactivate(&mut self) -> Result<(), Error> {
        if let Some(db) = self.database.take() {
            db.finish()?;
        }
        self.guard = None;
        Ok(())
    }

    fn finish(&mut self) -> Result<(), Error> {
        if let Some(error) = self.last_error {
            return Err(error);
        }
        self.deactivate()
    }
}

fn private_directory(path: &Path) -> Result<(), Error> {
    let mut options = fs::DirBuilder::new();
    options.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        options.mode(0o700);
    }
    options.create(path)?;
    if !fs::symlink_metadata(path)?.is_dir() {
        return Err(Error::Invalid);
    }
    Ok(())
}
fn random<const N: usize>() -> Result<Zeroizing<[u8; N]>, Error> {
    let mut data = Zeroizing::new([0; N]);
    getrandom::fill(data.as_mut()).map_err(|_| Error::Unavailable)?;
    Ok(data)
}
fn provision(dir: &Path, live: &Path, settings: Settings) -> Result<(Database, bool), Error> {
    use std::fmt::Write as _;
    db::preflight()?;
    let mut id = String::with_capacity(32);
    for b in random::<16>()?.iter() {
        write!(id, "{b:02x}").unwrap()
    }
    let stage = dir.join(format!("new-{id}"));
    let create = fs::DirBuilder::new();
    #[cfg(unix)]
    let mut create = create;
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        create.mode(0o700);
    }
    create.create(&stage)?;
    let result = (|| {
        let key = random()?;
        let staged = Database::stage(&stage.join("history.db"), &key, &id, settings)?;
        let mut file = File::create_new(stage.join("key.id"))?;
        file.write_all(id.as_bytes())?;
        file.sync_all()?;
        drop(file);
        keys::create(&stage, &id, &key)?;
        if live.try_exists()? {
            return Err(Error::InUse);
        }
        fs::rename(&stage, live)?;
        staged.reopen(&live.join("history.db"))
    })();
    if result.is_err() && !live.exists() {
        // Only our unique, never-published staging directory.
        let _ = fs::remove_dir_all(&stage);
    }
    result
}
