//! One storage owner per profile. No clipboard or UI object is accessible to
//! this worker. Only final, policy-filtered payloads and metadata go in.
mod db;
#[cfg(all(test, target_os = "macos"))]
mod guest;
mod keys;
mod panel;
mod port;
mod read;
use crate::rules::{SaveOptions, book::Book};
use crate::{
    model::{History, HistoryBody, Lease, RecordStamp, now_ms},
    platform::{Fault, Key, Origin, Payload, Permit},
    session::Recording,
    wake::{QueueSignal, Wake},
};
use db::Database;
#[cfg(test)]
pub(crate) use db::tests::reopen_after;
use port::Job;
pub(crate) use port::{EXIT_GRACE, Port};
#[cfg(test)]
pub(crate) use read::{READ_BYTES, READ_ROWS};
pub(crate) use read::{Read, ReadResult};
use std::sync::{Arc, OnceLock, atomic::Ordering};
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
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

// One decision per reviewed snapshot. It carries no sample, input fields
// or output. The final transaction check and the first edit race for it.
#[derive(Clone, Default)]
pub(crate) struct RuleReview(Arc<OnceLock<Decision>>);
enum Decision {
    Withdrawn,
    Admitted,
}
impl RuleReview {
    /// True if the edit won. A later draft must otherwise be based on the
    /// frozen publication, even if its receipt is still in the queue.
    pub(crate) fn withdraw(&self) -> bool {
        matches!(
            self.0.get_or_init(|| Decision::Withdrawn),
            Decision::Withdrawn
        )
    }
    fn admit(&self) -> bool {
        self.0.set(Decision::Admitted).is_ok()
    }
}

// The evaluator owns the transformation. Never silently fix an inconsistent
// payload here: its original representation must not enter the content table.
fn approved_group(
    save: SaveOptions,
    data: &Payload,
    paused: bool,
) -> Result<Option<String>, Error> {
    if paused && !save.is_empty() {
        return Err(Error::Cancelled);
    }
    if save.plain_text && (data.html.is_some() || data.image.is_some()) {
        return Err(Error::Refused(Fault::Invalid));
    }
    // record_body validates the canonical group before retention or interning.
    Ok((!save.group.is_empty()).then_some(save.group))
}

pub(crate) enum Edit {
    Capture {
        stamp: RecordStamp,
        data: Payload,
        origin: Origin,
        applied: Vec<crate::rules::Pin>,
        save: SaveOptions,
        protected: bool,
        generation: u64,
        lease: Lease,
    },
    SaveCopy {
        stamp: RecordStamp,
        data: std::sync::Arc<Payload>,
        save: SaveOptions,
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
        review: Option<RuleReview>,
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
    Captured {
        generation: u64,
        id: u64,
        plain_text: bool,
    },
    SavedCopy {
        request: u64,
        id: u64,
    },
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
                save,
                protected,
                generation,
                ..
            } => {
                if state.settings.recording != Recording::On
                    || state.settings.mask && !protected
                    || data.image.is_some()
                        && (!state.settings.images || state.settings.mask || protected)
                {
                    return Err(Error::Cancelled);
                }
                let plain_text = save.plain_text;
                let group = approved_group(save, &data, state.rules.paused)?;
                let body = db
                    .existing(&data, protected)?
                    .unwrap_or_else(|| HistoryBody::resident(data));
                let id = h.record_body(stamp, body, origin, protected, applied, group)?;
                return Ok(Effect::Captured {
                    generation,
                    id,
                    plain_text,
                });
            }
            Self::SaveCopy {
                stamp,
                data,
                save,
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
                let group = approved_group(save, &data, state.rules.paused)?;
                let body = db
                    .existing(&data, protected)?
                    .unwrap_or_else(|| Arc::new(HistoryBody::Resident(data)));
                let id = h.record_body(stamp, body, Origin::Manual, protected, vec![], group)?;
                return Ok(Effect::SavedCopy { request, id });
            }
            Self::Rules { base, next, .. } => {
                if state.rules.revision != base
                    || next.revision != base.checked_add(1).ok_or(Error::Invalid)?
                {
                    return Err(Error::Refused(Fault::Expired));
                }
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
pub(crate) fn connect(dir: Option<PathBuf>, wake: Wake) -> Result<Port, Error> {
    Worker::new(dir).spawn(wake)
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
    fn spawn(mut self, wake: Wake) -> Result<Port, Error> {
        let replies = QueueSignal::default();
        Port::spawn(replies.clone(), move |rx, done, commits| {
            while let Ok(Job { number, command }) = rx.recv() {
                if matches!(command, Command::Finish) {
                    return self.finish();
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
                let result = match (copy, self.execute(command)) {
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
                    self.database = None;
                    self.last_error = Some(*e);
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
                replies.posted(&wake);
            }
            // Sender loss, including a shutdown with unsettled IO, must
            // leave the last transaction marked as interrupted.
            Err(Error::Cancelled)
        })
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
                let review = match &change {
                    Edit::Rules { review, .. } => review.clone(),
                    _ => None,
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
                db.save_reviewed(state, permit, review.as_ref())?;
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
