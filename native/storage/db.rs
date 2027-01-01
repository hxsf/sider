//! SQLCipher is the only backing store. The caller owns the sole connection
//! on the storage thread, including during initialisation and recovery.
mod reads;
mod recovery;
mod summary;
use super::{Error, Settings, State};
use crate::{
    model::{Entry, History, HistoryBody},
    platform::{Key, Origin, Payload},
    session::Recording,
};
use rusqlite::{Connection, OpenFlags, Transaction, TransactionBehavior, params};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

const BASE_SCHEMA: &str = "
CREATE TABLE profile (
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    identity TEXT NOT NULL,
    serial INTEGER NOT NULL,
    recording INTEGER NOT NULL CHECK (recording BETWEEN 0 AND 2),
    interrupted INTEGER NOT NULL CHECK (interrupted IN (0,1)),
    shortcut TEXT NOT NULL,
    strict_source INTEGER NOT NULL,
    mask_required INTEGER NOT NULL
);
CREATE TABLE exclusions (
    position INTEGER PRIMARY KEY, pattern TEXT NOT NULL
);
CREATE TABLE content (
    id INTEGER PRIMARY KEY, body TEXT NOT NULL, markup TEXT, protected INTEGER NOT NULL
);
CREATE TABLE events (
    id INTEGER PRIMARY KEY, created INTEGER NOT NULL, origin INTEGER NOT NULL,
    source TEXT NOT NULL, content_id INTEGER NOT NULL REFERENCES content(id),
    favorite INTEGER NOT NULL CHECK (favorite IN (0,1)), bucket TEXT,
    CHECK (bucket IS NULL OR favorite = 1)
);
CREATE INDEX content_links ON events(content_id);
PRAGMA user_version=1;
";

// Keep legacy FKs, including applied_rules and manual_entries, intact. The
// old bucket column stays NULL. Only this table now carries group membership.
const SCHEMA_V3: &str = "
CREATE TABLE event_meta (
    event_id INTEGER PRIMARY KEY REFERENCES events(id) ON DELETE CASCADE,
    committed INTEGER NOT NULL UNIQUE CHECK (committed > 0),
    bucket TEXT
);
INSERT INTO event_meta SELECT id, id, bucket FROM events;
UPDATE events SET bucket=NULL WHERE bucket IS NOT NULL;
CREATE TABLE IF NOT EXISTS pictures (
    content_id INTEGER PRIMARY KEY REFERENCES content(id) ON DELETE CASCADE,
    format INTEGER NOT NULL, encoded BLOB NOT NULL
);
PRAGMA user_version=3;
";

fn sql(x: u64) -> Result<i64, Error> {
    i64::try_from(x).map_err(|_| Error::Invalid)
}
fn unsigned(row: &rusqlite::Row<'_>, i: usize) -> rusqlite::Result<u64> {
    let value: i64 = row.get(i)?;
    u64::try_from(value).map_err(|_| rusqlite::Error::IntegralValueOutOfRange(i, value))
}
fn encode_key(key: Option<Key>) -> String {
    key.map(Key::encode).unwrap_or_default()
}
fn decode_key(value: &str) -> Result<Option<Key>, Error> {
    if value.is_empty() {
        Ok(None)
    } else {
        Key::decode(value).map(Some).ok_or(Error::Invalid)
    }
}

fn raw_recording(r: Recording) -> i64 {
    match r {
        Recording::Off => 0,
        Recording::On => 1,
        Recording::Paused | Recording::Stopped => 2,
    }
}

pub(super) struct Database {
    db: Connection,
    state: State,
}

/// Only the creator of this freshly keyed database can continue the same
/// run across the directory rename. Nothing on disk grants this exception.
pub(super) struct Staged<'a> {
    key: &'a [u8; 32],
    id: &'a str,
}

impl Staged<'_> {
    pub(super) fn reopen(self, file: &Path) -> Result<(Database, bool), Error> {
        Database::open(file, self.key, self.id, true)
    }
}

fn require_codec(db: &Connection) -> Result<(), Error> {
    let codec: String = db
        .query_row("PRAGMA cipher_version", [], |r| r.get(0))
        .map_err(|_| Error::Unavailable)?;
    if codec.trim().is_empty() {
        return Err(Error::Unavailable);
    }
    Ok(())
}

/// Check the linked codec before asking the OS for a real library key.
pub(super) fn preflight() -> Result<(), Error> {
    let probe = Connection::open_in_memory().map_err(|_| Error::Unavailable)?;
    require_codec(&probe)
}

pub(super) fn recovery_available(main: &Path) -> Result<bool, Error> {
    recovery::available(main)
}

fn connect(file: Option<&Path>, create: bool, key: &[u8; 32]) -> Result<Connection, Error> {
    let db = if let Some(file) = file {
        let mut flags = OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_PRIVATE_CACHE
            | OpenFlags::SQLITE_OPEN_NOFOLLOW;
        if create {
            flags |= OpenFlags::SQLITE_OPEN_CREATE;
        }
        Connection::open_with_flags(file, flags)?
    } else {
        Connection::open_in_memory()?
    };
    // Never interpolate secrets into SQL. Refuse a build without the codec
    // before creating a schema or attempting to read an existing library.
    db.key(Some("main"), key, false)
        .map_err(|_| Error::Invalid)?;
    require_codec(&db)?;
    db.busy_timeout(Duration::from_millis(350))?;
    db.execute_batch(
        "PRAGMA temp_store=MEMORY; PRAGMA trusted_schema=OFF; PRAGMA foreign_keys=ON;",
    )?;
    let _: i64 = db
        .query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get(0))
        .map_err(|_| Error::Invalid)?;
    db.execute_batch("PRAGMA journal_mode=DELETE; PRAGMA synchronous=FULL; PRAGMA secure_delete=ON; PRAGMA cache_size=-2048; PRAGMA mmap_size=0;")?;
    Ok(db)
}

impl Database {
    pub(super) fn create(
        file: Option<&Path>,
        key: &[u8; 32],
        id: &str,
        settings: Settings,
    ) -> Result<Self, Error> {
        let mut db = connect(file, true, key)?;
        let state = State {
            history: History::persistent(),
            templates: Default::default(),
            rules: Default::default(),
            settings,
        };
        let tx = db.transaction()?;
        tx.execute_batch(BASE_SCHEMA)?;
        tx.execute_batch(SCHEMA_V3)?;
        summary::install(&tx)?;
        tx.execute("INSERT INTO profile VALUES(1,?1,0,2,1,'V',0,0)", [id])?;
        settings_update(&tx, &state, true)?;
        tx.commit()?;
        Ok(Self { db, state })
    }

    pub(super) fn stage<'a>(
        file: &Path,
        key: &'a [u8; 32],
        id: &'a str,
        settings: Settings,
    ) -> Result<Staged<'a>, Error> {
        let created = Self::create(Some(file), key, id, settings)?;
        // Close the handle for the rename without marking this as a clean
        // application exit. A cold open must see interrupted=1 even if the
        // creator died immediately after publication or could not reopen.
        created.db.close().map_err(|_| Error::Io)?;
        Ok(Staged { key, id })
    }

    pub(super) fn open(
        file: &Path,
        key: &[u8; 32],
        id: &str,
        same_run: bool,
    ) -> Result<(Self, bool), Error> {
        let recovery = recovery::Recovery::inspect(file)?;
        if recovery.interrupted {
            recovery.recover_missing(file, key, id)?;
        }
        let db = connect(Some(file), false, key)?;
        let (state, removed, version, interrupted) =
            Self::read_state(&db, id, same_run, recovery.interrupted)?;
        let serial = state.history.newest();
        let upgrading = version < 3 || recovery.interrupted;
        if upgrading {
            recovery.prepare(&db, version, serial, key, id)?;
        }
        let mut this = Self { db, state };
        let tx = this
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if version < 3 {
            tx.execute_batch(SCHEMA_V3)?;
        }
        summary::install(&tx)?;
        for id in removed {
            tx.execute("DELETE FROM events WHERE id=?1", [sql(id)?])?;
        }
        collect_unused(&tx)?;
        summary::backfill(&tx, &this.state.history)?;
        // A crash from here on will require deliberate resumption, even if
        // Windows/macOS never delivered an application quit event.
        settings_update(&tx, &this.state, true)?;
        tx.commit()?;
        if upgrading {
            recovery.complete(&this.db, &this.state.history, key)?;
        }
        Ok((this, interrupted))
    }

    // Loading is read-only. A lone recovery copy must pass exactly the same
    // record, settings, template and rule checks as a primary before use.
    fn read_state(
        db: &Connection,
        id: &str,
        same_run: bool,
        recovering: bool,
    ) -> Result<(State, Vec<u64>, i64, bool), Error> {
        let version: i64 = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if !matches!(version, 1..=3) {
            return Err(Error::Version);
        }
        let (saved_id,serial,mode,dirty,shortcut,strict,mask) = db.query_row(
            "SELECT identity,serial,recording,interrupted,shortcut,strict_source,mask_required FROM profile WHERE singleton=1", [],
            |r| Ok((r.get::<_,String>(0)?,unsigned(r,1)?,r.get::<_,i64>(2)?,
                    r.get::<_,bool>(3)?,r.get::<_,String>(4)?,r.get::<_,bool>(5)?,r.get::<_,bool>(6)?)))?;
        if saved_id != id {
            return Err(Error::Invalid);
        }
        let mut recording = match mode {
            0 => Recording::Off,
            1 => Recording::On,
            2 => Recording::Paused,
            _ => return Err(Error::Invalid),
        };
        // The v1..3 profile has a three-value CHECK. A full stop looks
        // paused to old readers. Its extra flag is encrypted and committed
        // in the same transaction, never in the startup preference file.
        if table(db, "full_stop")? {
            let stopped: i64 =
                db.query_row("SELECT stopped FROM full_stop WHERE singleton=1", [], |r| {
                    r.get(0)
                })?;
            match (stopped, recording) {
                (0, _) => (),
                (1, Recording::Paused) => recording = Recording::Stopped,
                _ => return Err(Error::Invalid),
            }
        }
        // Only a live owner's unlock or immediate post-rename reopen can
        // continue a dirty run. An interrupted migration always takes priority.
        let interrupted = (recovering || dirty && !same_run) && recording != Recording::Off;
        if (interrupted || mask) && recording == Recording::On {
            recording = Recording::Paused;
        }
        let excluded = db
            .prepare("SELECT pattern FROM exclusions ORDER BY position")?
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        let images = table(db, "image_capture")?
            && db.query_row("SELECT enabled FROM image_capture WHERE id=1", [], |r| {
                r.get::<_, bool>(0)
            })?;
        if version >= 2 && !table(db, "pictures")? || (version == 3) != table(db, "event_meta")? {
            return Err(Error::Invalid);
        }
        let settings = Settings {
            images,
            recording,
            panel_key: decode_key(&shortcut)?,
            strict,
            excluded,
            mask,
        };
        let (history, removed) = load_history(db, serial, version)?;
        if recording == Recording::Off && !history.is_empty() {
            return Err(Error::Invalid);
        }
        let templates = crate::template::catalog::load(db)?;
        let rules = Arc::new(crate::rules::book::load(db)?);
        crate::rules::plan::validate(&rules, &templates).map_err(|_| Error::Invalid)?;
        Ok((
            State {
                history,
                settings,
                templates,
                rules,
            },
            removed,
            version,
            interrupted,
        ))
    }

    pub(super) fn state(&self) -> &State {
        &self.state
    }

    pub(super) fn save(&mut self, next: State, permit: impl Fn() -> bool) -> Result<(), Error> {
        self.save_reviewed(next, permit, None)
    }

    pub(super) fn save_reviewed(
        &mut self,
        mut next: State,
        permit: impl Fn() -> bool,
        review: Option<&super::RuleReview>,
    ) -> Result<(), Error> {
        if !permit() {
            return Err(Error::Cancelled);
        }
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        update_history(&tx, &self.state.history, &mut next.history)?;
        crate::template::catalog::save(&tx, &self.state.templates, &next.templates)?;
        if !Arc::ptr_eq(&next.rules, &self.state.rules) {
            // book::save compares the entire prior order and definitions.
            // Recheck pins and the new plan inside this same transaction.
            if review.is_some() && crate::template::catalog::load(&tx)? != next.templates {
                return Err(Error::Invalid);
            }
            crate::rules::plan::validate(&next.rules, &next.templates)
                .map_err(|_| Error::Refused(crate::platform::Fault::Invalid))?;
            crate::rules::book::save(&tx, &self.state.rules, &next.rules)?;
        }
        if next.settings != self.state.settings {
            settings_update(&tx, &next, true)?;
        } else if next.history.newest() != self.state.history.newest() {
            tx.execute(
                "UPDATE profile SET serial=?1 WHERE singleton=1",
                [sql(next.history.newest())?],
            )?;
        }
        // The last permit check orders this transaction against revocation.
        // Once admitted, finish it before a queued pause, erasure or shutdown.
        if !permit() || review.is_some_and(|r| !r.admit()) {
            return Err(Error::Cancelled);
        }
        tx.commit()?;
        self.state = next;
        Ok(())
    }

    pub(super) fn finish(self) -> Result<(), Error> {
        if self
            .db
            .execute("UPDATE profile SET interrupted=0 WHERE singleton=1", [])?
            != 1
        {
            return Err(Error::Io);
        }
        if let Err((db, _)) = self.db.close() {
            // Failed close returns ownership of a live connection. Revoke
            // the clean marker before releasing it for a second close.
            db.execute("UPDATE profile SET interrupted=1 WHERE singleton=1", [])?;
            return Err(Error::Io);
        }
        Ok(())
    }
}

fn table(db: &Connection, name: &str) -> Result<bool, Error> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM main.sqlite_schema WHERE type='table' AND name=?1)",
        [name],
        |r| r.get(0),
    )?)
}
fn settings_update(tx: &Transaction<'_>, state: &State, dirty: bool) -> Result<(), Error> {
    let s = &state.settings;
    let stopped = s.recording == Recording::Stopped;
    if stopped || table(tx, "full_stop")? {
        tx.execute_batch("CREATE TABLE IF NOT EXISTS full_stop(singleton INTEGER PRIMARY KEY CHECK (singleton=1),stopped INTEGER NOT NULL CHECK (stopped IN (0,1)))")?;
        tx.execute("INSERT INTO full_stop VALUES(1,?1) ON CONFLICT(singleton) DO UPDATE SET stopped=excluded.stopped", [stopped])?;
    }
    if s.images || table(tx, "image_capture")? {
        tx.execute_batch("CREATE TABLE IF NOT EXISTS image_capture(id INTEGER PRIMARY KEY CHECK (id=1),enabled INTEGER NOT NULL CHECK (enabled IN (0,1)))")?;
        tx.execute("INSERT INTO image_capture VALUES(1,?1) ON CONFLICT(id) DO UPDATE SET enabled=excluded.enabled",[s.images])?;
    }
    if tx.execute("UPDATE profile SET serial=?1,recording=?2,interrupted=?3,shortcut=?4,strict_source=?5,mask_required=?6 WHERE singleton=1",
        params![sql(state.history.newest())?,raw_recording(s.recording),dirty,encode_key(s.panel_key),s.strict,s.mask])? !=1 {
        return Err(Error::Invalid)
    }
    tx.execute("DELETE FROM exclusions", [])?;
    let mut add = tx.prepare_cached("INSERT INTO exclusions VALUES (?1,?2)")?;
    for (i, excluded) in s.excluded.iter().enumerate() {
        add.execute(params![i as i64, excluded])?;
    }
    Ok(())
}

fn collect_unused(tx: &Transaction<'_>) -> Result<(), Error> {
    tx.execute(
        "DELETE FROM content WHERE NOT EXISTS (SELECT 1 FROM events WHERE content_id=content.id)",
        [],
    )?;
    Ok(())
}

fn update_history(
    tx: &Transaction<'_>,
    before: &History,
    after: &mut History,
) -> Result<(), Error> {
    let old = before.stored_rows();
    let old_by_id: HashMap<_, _> = old.iter().map(|e| (e.id, e)).collect();
    let mut canonical: HashMap<_, _> = old
        .iter()
        .filter_map(|row| row.content_key().map(|id| (id, row.data.clone())))
        .collect();
    let current = after.stored_rows();
    let mut rebound = false;
    let kept: HashSet<_> = current.iter().map(|e| e.id).collect();
    for entry in &current {
        if let Some(prev) = old_by_id.get(&entry.id) {
            if prev.favorite != entry.favorite {
                let n = tx.execute(
                    "UPDATE events SET favorite=?1 WHERE id=?2",
                    params![entry.favorite, sql(entry.id)?],
                )?;
                if n != 1 {
                    return Err(Error::Invalid);
                }
            }
            if prev.group != entry.group
                && tx.execute(
                    "UPDATE event_meta SET bucket=?1 WHERE event_id=?2",
                    params![entry.group, sql(entry.id)?],
                )? != 1
            {
                return Err(Error::Invalid);
            }
            continue;
        }
        // The write path checks candidates before admission. Also handle
        // directly built states (including imports) here, transactionally.
        let key = match entry.data.as_ref() {
            HistoryBody::Stored(meta) => {
                if canonical.get(&meta.key) != Some(&entry.data) {
                    return Err(Error::Invalid);
                }
                meta.key
            }
            HistoryBody::Resident(data) => {
                let (key, body) = if let Some(key) = summary::existing(tx, data, entry.protected)? {
                    rebound = true;
                    (key, canonical.get(&key).cloned().ok_or(Error::Invalid)?)
                } else {
                    let stored = summary::insert(tx, entry.id, data, entry.protected)?;
                    canonical.insert(entry.id, stored.clone());
                    (entry.id, stored)
                };
                after.compact(entry.id, body).map_err(|_| Error::Invalid)?;
                key
            }
        };
        let content = sql(key)?;
        let (source_type, label) = match &entry.origin {
            Origin::Unknown | Origin::Manual => (0, ""),
            Origin::Inferred(s) => (1, s.as_str()),
            Origin::Verified(s) => (2, s.as_str()),
        };
        tx.execute(
            "INSERT INTO events VALUES(?1,?2,?3,?4,?5,?6,NULL)",
            params![
                sql(entry.id)?,
                sql(entry.created_ms)?,
                source_type,
                label,
                content,
                entry.favorite
            ],
        )?;
        tx.execute(
            "INSERT INTO event_meta(event_id,committed,bucket) VALUES(?1,?2,?3)",
            params![sql(entry.id)?, sql(entry.committed)?, entry.group],
        )?;
        if !entry.applied.is_empty() {
            tx.execute_batch(
                "CREATE TABLE IF NOT EXISTS applied_rules(
                event_id INTEGER NOT NULL REFERENCES events(id) ON DELETE CASCADE,
                ordinal INTEGER NOT NULL, rule_id INTEGER NOT NULL, revision INTEGER NOT NULL,
                PRIMARY KEY(event_id,ordinal)) WITHOUT ROWID",
            )?;
            let mut save = tx.prepare_cached("INSERT INTO applied_rules VALUES(?1,?2,?3,?4)")?;
            for (position, pin) in entry.applied.iter().enumerate() {
                save.execute(params![
                    sql(entry.id)?,
                    position as i64,
                    sql(pin.id)?,
                    sql(pin.revision)?
                ])?;
            }
        }
        if entry.origin == Origin::Manual {
            // Preserve the manual marker introduced after the initial schema.
            tx.execute_batch(
                "CREATE TABLE IF NOT EXISTS manual_entries (
                event_id INTEGER PRIMARY KEY REFERENCES events(id) ON DELETE CASCADE
            )",
            )?;
            tx.execute("INSERT INTO manual_entries VALUES(?1)", [sql(entry.id)?])?;
        }
    }
    if rebound {
        after.recount_compacted();
    }
    let mut removed = false;
    for entry in old.iter().filter(|e| !kept.contains(&e.id)) {
        removed = true;
        tx.execute("DELETE FROM events WHERE id=?1", [sql(entry.id)?])?;
    }
    if removed {
        collect_unused(tx)?;
    }
    Ok(())
}

fn load_history(db: &Connection, serial: u64, version: i64) -> Result<(History, Vec<u64>), Error> {
    let content = summary::load(db)?;
    let mut sources = HashMap::<u64, Vec<crate::rules::Pin>>::new();
    if db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='applied_rules' AND type='table')",
        [],
        |r| r.get::<_, bool>(0),
    )? {
        let mut sql = db.prepare(
            "SELECT event_id,ordinal,rule_id,revision FROM applied_rules ORDER BY event_id,ordinal",
        )?;
        let mut rows = sql.query([])?;
        while let Some(row) = rows.next()? {
            let entries = sources.entry(unsigned(row, 0)?).or_default();
            if unsigned(row, 1)? != entries.len() as u64 || entries.len() >= 64 {
                return Err(Error::Invalid);
            }
            entries.push(crate::rules::Pin {
                id: unsigned(row, 2)?,
                revision: unsigned(row, 3)?,
            });
        }
    }
    let mut manual = HashSet::new();
    if db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='manual_entries')",
        [],
        |r| r.get::<_, bool>(0),
    )? {
        let mut stmt = db.prepare("SELECT event_id FROM manual_entries")?;
        for id in stmt.query_map([], |r| unsigned(r, 0))? {
            manual.insert(id?);
        }
    }
    let mut stmt = db.prepare(if version == 3 {
        "SELECT e.id,e.created,e.origin,e.source,e.content_id,e.favorite,m.bucket,m.committed,
                e.bucket IS NULL AND m.committed IS NOT NULL
         FROM events e LEFT JOIN event_meta m ON m.event_id=e.id ORDER BY e.id DESC"
    } else {
        "SELECT id,created,origin,source,content_id,favorite,bucket,id,bucket IS NULL OR favorite=1
         FROM events ORDER BY id DESC"
    })?;
    let mut rs = stmt.query([])?;
    let mut entries = Vec::new();
    let mut ids = Vec::new();
    while let Some(row) = rs.next()? {
        let (data, protected) = content.get(&unsigned(row, 4)?).ok_or(Error::Invalid)?;
        let id = unsigned(row, 0)?;
        if !row.get::<_, bool>(8)? {
            return Err(Error::Invalid);
        }
        let label: String = row.get(3)?;
        let origin = match row.get::<_, i64>(2)? {
            0 if label.is_empty() && manual.remove(&id) => Origin::Manual,
            0 if label.is_empty() => Origin::Unknown,
            1 => Origin::Inferred(label),
            2 => Origin::Verified(label),
            _ => return Err(Error::Invalid),
        };
        ids.push(id);
        entries.push(Arc::new(Entry {
            id,
            committed: unsigned(row, 7)?,
            data: data.clone(),
            origin,
            seen: Instant::now(),
            protected: *protected,
            created_ms: unsigned(row, 1)?,
            favorite: row.get(5)?,
            group: row.get(6)?,
            applied: sources.remove(&id).unwrap_or_default(),
        }));
    }
    if !manual.is_empty() || !sources.is_empty() {
        return Err(Error::Invalid);
    }
    let history = History::from_parts(serial, entries).map_err(|_| Error::Invalid)?;
    let kept: HashSet<_> = history.stored_rows().iter().map(|e| e.id).collect();
    ids.retain(|id| !kept.contains(id));
    Ok((history, ids))
}

#[cfg(test)]
pub(super) mod tests;
