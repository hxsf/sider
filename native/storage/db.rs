//! SQLCipher is the only backing store. The caller owns the sole connection
//! on the storage thread, including during initialisation and recovery.
use super::{Error, Settings, State};
use crate::{
    model::{Entry, History, PERSISTENT_BYTES},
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

const SCHEMA: &str = "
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

fn sql(x: u64) -> Result<i64, Error> {
    i64::try_from(x).map_err(|_| Error::Invalid)
}
fn unsigned(row: &rusqlite::Row<'_>, i: usize) -> rusqlite::Result<u64> {
    let value: i64 = row.get(i)?;
    u64::try_from(value).map_err(|_| rusqlite::Error::IntegralValueOutOfRange(i, value))
}
fn encode_key(key: Option<Key>) -> &'static str {
    match key {
        None => "",
        Some(Key::V) => "V",
        Some(Key::B) => "B",
        Some(Key::K) => "K",
        Some(Key::J) => "J",
        Some(Key::H) => "H",
        Some(Key::Y) => "Y",
    }
}
fn decode_key(s: &str) -> Result<Option<Key>, Error> {
    Ok(match s {
        "" => None,
        "V" => Some(Key::V),
        "B" => Some(Key::B),
        "K" => Some(Key::K),
        "J" => Some(Key::J),
        "H" => Some(Key::H),
        "Y" => Some(Key::Y),
        _ => return Err(Error::Invalid),
    })
}

fn raw_recording(r: Recording) -> i64 {
    match r {
        Recording::Off => 0,
        Recording::On => 1,
        Recording::Paused => 2,
    }
}

pub(super) struct Database {
    db: Connection,
    state: State,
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
    let codec: String = db
        .query_row("PRAGMA cipher_version", [], |r| r.get(0))
        .map_err(|_| Error::Unavailable)?;
    if codec.is_empty() {
        return Err(Error::Unavailable);
    }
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
        tx.execute_batch(SCHEMA)?;
        tx.execute("INSERT INTO profile VALUES(1,?1,0,2,1,'V',0,0)", [id])?;
        settings_update(&tx, &state, true)?;
        tx.commit()?;
        Ok(Self { db, state })
    }

    pub(super) fn open(
        file: &Path,
        key: &[u8; 32],
        id: &str,
        resume_after_lock: bool,
    ) -> Result<(Self, bool), Error> {
        let db = connect(Some(file), false, key)?;
        let version: i64 = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if !matches!(version, 1 | 2) {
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
        let interrupted = dirty && !resume_after_lock && recording != Recording::Off;
        if (interrupted || mask) && recording == Recording::On {
            recording = Recording::Paused;
        }
        let excluded = db
            .prepare("SELECT pattern FROM exclusions ORDER BY position")?
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        let images = table(&db, "image_capture")?
            && db.query_row("SELECT enabled FROM image_capture WHERE id=1", [], |r| {
                r.get::<_, bool>(0)
            })?;
        if version == 2 && !table(&db, "pictures")? {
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
        let (history, removed) = load_history(&db, serial)?;
        if recording == Recording::Off && !history.is_empty() {
            return Err(Error::Invalid);
        }
        let templates = crate::template::catalog::load(&db)?;
        let rules = Arc::new(crate::rules::book::load(&db)?);
        crate::rules::plan::validate(&rules, &templates).map_err(|_| Error::Invalid)?;
        let mut this = Self {
            db,
            state: State {
                history,
                settings,
                templates,
                rules,
            },
        };
        let tx = this
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        for id in removed {
            tx.execute("DELETE FROM events WHERE id=?1", [sql(id)?])?;
        }
        collect_unused(&tx)?;
        // A crash from here on will require deliberate resumption, even if
        // Windows/macOS never delivered an application quit event.
        settings_update(&tx, &this.state, true)?;
        tx.commit()?;
        Ok((this, interrupted))
    }

    pub(super) fn state(&self) -> &State {
        &self.state
    }

    pub(super) fn save(&mut self, next: State, permit: impl Fn() -> bool) -> Result<(), Error> {
        if !permit() {
            return Err(Error::Cancelled);
        }
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        update_history(&tx, &self.state.history, &next.history)?;
        crate::template::catalog::save(&tx, &self.state.templates, &next.templates)?;
        if !Arc::ptr_eq(&next.rules, &self.state.rules) {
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
        if !permit() {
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
        self.db.close().map_err(|_| Error::Io)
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
    if table(tx, "pictures")?
        && !tx.query_row("SELECT EXISTS(SELECT 1 FROM pictures)", [], |r| {
            r.get::<_, bool>(0)
        })?
    {
        tx.execute_batch("PRAGMA user_version=1;")?;
    }
    Ok(())
}

fn update_history(tx: &Transaction<'_>, before: &History, after: &History) -> Result<(), Error> {
    let old = before.stored_rows();
    let old_by_id: HashMap<_, _> = old.iter().map(|e| (e.id, e)).collect();
    let current = after.stored_rows();
    let kept: HashSet<_> = current.iter().map(|e| e.id).collect();
    for entry in &current {
        if let Some(prev) = old_by_id.get(&entry.id) {
            if prev.favorite != entry.favorite || prev.group != entry.group {
                let n = tx.execute(
                    "UPDATE events SET favorite=?1,bucket=?2 WHERE id=?3",
                    params![entry.favorite, entry.group, sql(entry.id)?],
                )?;
                if n != 1 {
                    return Err(Error::Invalid);
                }
            }
            continue;
        }
        // Only share a physical representation after an exact match. Origin
        // and timestamp belong to the event, never to the shared body.
        let same = old.iter().find(|o| {
            o.protected == entry.protected
                && (Arc::ptr_eq(&o.data, &entry.data) || o.data == entry.data)
        });
        let content = if let Some(prev) = same {
            tx.query_row(
                "SELECT content_id FROM events WHERE id=?1",
                [sql(prev.id)?],
                |r| r.get::<_, i64>(0),
            )?
        } else {
            tx.execute(
                "INSERT INTO content(id,body,markup,protected) VALUES (?1,?2,?3,?4)",
                params![
                    sql(entry.id)?,
                    entry.data.text,
                    entry.data.html,
                    entry.protected
                ],
            )?;
            if let Some(pic) = &entry.data.image {
                // The old text-only app would not understand an empty text
                // representation. Mark this database in the same transaction.
                tx.execute_batch(
                    "CREATE TABLE IF NOT EXISTS pictures(
                     content_id INTEGER PRIMARY KEY REFERENCES content(id) ON DELETE CASCADE,
                     format INTEGER NOT NULL, encoded BLOB NOT NULL);PRAGMA user_version=2;",
                )?;
                tx.execute(
                    "INSERT INTO pictures VALUES(?1,?2,?3)",
                    params![sql(entry.id)?, pic.kind as u8, pic.bytes.as_ref()],
                )?;
            }
            sql(entry.id)?
        };
        let (source_type, label) = match &entry.origin {
            Origin::Unknown | Origin::Manual => (0, ""),
            Origin::Inferred(s) => (1, s.as_str()),
            Origin::Verified(s) => (2, s.as_str()),
        };
        tx.execute(
            "INSERT INTO events VALUES(?1,?2,?3,?4,?5,?6,?7)",
            params![
                sql(entry.id)?,
                sql(entry.created_ms)?,
                source_type,
                label,
                content,
                entry.favorite,
                entry.group
            ],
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
            // Additive metadata keeps B10 readable. Old builds show an
            // unknown source and still cascade deletion of this reference.
            tx.execute_batch(
                "CREATE TABLE IF NOT EXISTS manual_entries (
                event_id INTEGER PRIMARY KEY REFERENCES events(id) ON DELETE CASCADE
            )",
            )?;
            tx.execute("INSERT INTO manual_entries VALUES(?1)", [sql(entry.id)?])?;
        }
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

fn load_history(db: &Connection, serial: u64) -> Result<(History, Vec<u64>), Error> {
    let size:i64=db.query_row("SELECT coalesce(sum(length(cast(body AS blob))+coalesce(length(cast(markup AS blob)),0)),0) FROM content",[],|r|r.get(0))?;
    if size < 0 || size as usize > PERSISTENT_BYTES {
        return Err(Error::Invalid);
    }
    let mut pictures = HashMap::new();
    if table(db, "pictures")? {
        let mut remaining = PERSISTENT_BYTES - size as usize;
        let mut stmt = db.prepare("SELECT content_id,format,encoded FROM pictures")?;
        let mut q = stmt.query([])?;
        while let Some(row) = q.next()? {
            let raw = row.get_ref(2)?.as_blob().map_err(|_| Error::Invalid)?;
            if raw.len() > crate::picture::IMAGE_BYTES {
                return Err(Error::Invalid);
            }
            remaining = remaining.checked_sub(raw.len()).ok_or(Error::Invalid)?;
            let kind =
                crate::picture::ImageKind::from_code(row.get(1)?).map_err(|_| Error::Invalid)?;
            let item =
                crate::picture::Picture::new(kind, raw.to_vec()).map_err(|_| Error::Invalid)?;
            if item.bytes.len() != raw.len() {
                return Err(Error::Invalid);
            }
            pictures.insert(unsigned(row, 0)?, item);
        }
    }
    let mut content = HashMap::new();
    let mut stmt = db.prepare("SELECT id,body,markup,protected FROM content")?;
    let rows = stmt.query_map([], |r| {
        Ok((
            unsigned(r, 0)?,
            r.get::<_, String>(1)?,
            r.get::<_, Option<String>>(2)?,
            r.get::<_, bool>(3)?,
        ))
    })?;
    for row in rows {
        let (id, text, html, protected) = row?;
        let data = Payload {
            text,
            html,
            image: pictures.remove(&id),
        };
        data.validate().map_err(|_| Error::Invalid)?;
        if protected && (data.html.is_some() || data.image.is_some()) {
            return Err(Error::Invalid);
        }
        content.insert(id, (Arc::new(data), protected));
    }
    if !pictures.is_empty() {
        return Err(Error::Invalid);
    }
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
    let mut stmt = db.prepare(
        "SELECT id,created,origin,source,content_id,favorite,bucket FROM events ORDER BY id DESC",
    )?;
    let mut rs = stmt.query([])?;
    let mut entries = Vec::new();
    let mut ids = Vec::new();
    while let Some(row) = rs.next()? {
        let (data, protected) = content.get(&unsigned(row, 4)?).ok_or(Error::Invalid)?;
        let id = unsigned(row, 0)?;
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
mod tests;
