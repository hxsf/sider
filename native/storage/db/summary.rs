//! The optional v3 index lives in the protected database. Each version of
//! the application can still write the immutable source rows. Missing entries
//! (including rows added by an older build) are backfilled one at a time.
use super::{Error, History, Payload, sql, table, unsigned};
use crate::{
    model::{EXCERPT_BYTES, HistoryBody, PERSISTENT_BYTES, PictureMeta, StoredSummary},
    picture::{IMAGE_BYTES, ImageKind, Picture},
    platform::FORMAT_LIMIT,
};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use std::{collections::HashMap, sync::Arc};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS content_summary (
    content_id INTEGER PRIMARY KEY REFERENCES content(id) ON DELETE CASCADE,
    protected INTEGER NOT NULL CHECK(protected IN (0,1)),
    prefix TEXT NOT NULL CHECK(length(CAST(prefix AS BLOB)) <= 512),
    text_bytes INTEGER NOT NULL,
    html_bytes INTEGER,
    image_kind INTEGER, width INTEGER, height INTEGER, encoded_bytes INTEGER,
    candidate_crc INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS body_candidates
    ON content_summary(protected,candidate_crc,text_bytes,html_bytes,image_kind,encoded_bytes);
CREATE TRIGGER IF NOT EXISTS invalidate_content_summary AFTER UPDATE ON content
    BEGIN DELETE FROM content_summary WHERE content_id=OLD.id; END;
CREATE TRIGGER IF NOT EXISTS invalidate_picture_summary AFTER UPDATE ON pictures
    BEGIN DELETE FROM content_summary WHERE content_id=OLD.content_id; END;
CREATE TRIGGER IF NOT EXISTS invalidate_removed_picture AFTER DELETE ON pictures
    BEGIN DELETE FROM content_summary WHERE content_id=OLD.content_id; END;
CREATE TRIGGER IF NOT EXISTS invalidate_added_picture AFTER INSERT ON pictures
    BEGIN DELETE FROM content_summary WHERE content_id=NEW.content_id; END;";

#[cfg(test)]
thread_local! {
    // Counts all materialized columns, including a one-off backfill. Tests
    // reset the counters on the database thread before each cold open.
    static FIELDS: std::cell::Cell<[usize; 3]> = const { std::cell::Cell::new([0; 3]) };
}

#[cfg(test)]
pub(super) fn reads() -> [usize; 3] {
    FIELDS.get()
}

#[cfg(test)]
pub(super) fn take_reads() -> [usize; 3] {
    FIELDS.replace([0; 3])
}

fn counted(_column: usize) {
    #[cfg(test)]
    {
        let mut counts = FIELDS.get();
        counts[_column] += 1;
        FIELDS.set(counts);
    }
}

fn string(row: &rusqlite::Row<'_>, col: usize, limit: usize) -> Result<String, Error> {
    let value = row.get_ref(col)?.as_str().map_err(|_| Error::Invalid)?;
    if value.len() > limit || value.contains('\0') {
        return Err(Error::Invalid);
    }
    Ok(value.to_owned())
}

pub(super) fn picture(db: &Connection, key: u64) -> Result<Option<Arc<Picture>>, Error> {
    let mut stmt = db.prepare_cached("SELECT format,encoded FROM pictures WHERE content_id=?1")?;
    let mut query = stmt.query([sql(key)?])?;
    let Some(row) = query.next()? else {
        return Ok(None);
    };
    counted(2);
    let raw = row.get_ref(1)?.as_blob().map_err(|_| Error::Invalid)?;
    if raw.len() > IMAGE_BYTES {
        return Err(Error::Invalid);
    }
    let kind = ImageKind::from_code(row.get(0)?).map_err(|_| Error::Invalid)?;
    let pic = Picture::new(kind, raw.to_vec()).map_err(|_| Error::Invalid)?;
    if pic.bytes.len() != raw.len() {
        return Err(Error::Invalid);
    }
    Ok(Some(pic))
}

pub(super) fn payload(db: &Connection, key: u64, pictures: bool) -> Result<(Payload, bool), Error> {
    let mut stmt = db.prepare_cached("SELECT body,markup,protected FROM content WHERE id=?1")?;
    let mut query = stmt.query([sql(key)?])?;
    let row = query.next()?.ok_or(Error::Invalid)?;
    counted(0);
    let text = string(row, 0, FORMAT_LIMIT)?;
    let html = if row.get_ref(1)? == rusqlite::types::ValueRef::Null {
        None
    } else {
        counted(1);
        Some(string(row, 1, FORMAT_LIMIT)?)
    };
    let protected = row.get::<_, bool>(2)?;
    let image = if pictures { picture(db, key)? } else { None };
    let data = Payload { text, html, image };
    data.validate().map_err(|_| Error::Invalid)?;
    if protected && (data.image.is_some() || data.html.is_some()) {
        return Err(Error::Invalid);
    }
    Ok((data, protected))
}

pub(super) fn plain(db: &Connection, meta: &StoredSummary, short: bool) -> Result<String, Error> {
    let sql_text = if short {
        "SELECT substr(body,1,256),protected FROM content WHERE id=?1"
    } else {
        "SELECT body,protected FROM content WHERE id=?1"
    };
    let mut stmt = db.prepare_cached(sql_text)?;
    let mut query = stmt.query([sql(meta.key)?])?;
    let row = query.next()?.ok_or(Error::Invalid)?;
    counted(0);
    let text = string(row, 0, if short { 256 * 4 } else { FORMAT_LIMIT })?;
    if row.get::<_, bool>(1)? != meta.protected
        || !short && (text.len() != meta.text_bytes || !text.starts_with(&meta.prefix))
        || short
            && (text.len() > meta.text_bytes
                || !text.starts_with(&meta.prefix.chars().take(256).collect::<String>()))
    {
        return Err(Error::Invalid);
    }
    Ok(text)
}

fn write(tx: &Transaction<'_>, meta: &StoredSummary) -> Result<(), Error> {
    let p = meta.picture;
    tx.prepare_cached(
        "INSERT INTO content_summary(content_id,protected,prefix,text_bytes,html_bytes,image_kind,width,height,encoded_bytes,candidate_crc)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)"
    )?.execute(params![sql(meta.key)?,meta.protected,meta.prefix,meta.text_bytes as u32,meta.html_bytes.map(|n|n as u32),
        p.map(|p| p.kind as u8),p.map(|p|p.width),p.map(|p|p.height),p.map(|p|p.encoded_bytes as u32),meta.candidate_crc])?;
    Ok(())
}

pub(super) fn install(tx: &Transaction<'_>) -> Result<(), Error> {
    tx.execute_batch(SCHEMA)?;
    Ok(())
}

pub(super) fn backfill(tx: &Transaction<'_>, history: &History) -> Result<(), Error> {
    let mut missing=tx.prepare(
        "SELECT DISTINCT e.content_id FROM events e LEFT JOIN content_summary s ON s.content_id=e.content_id
         WHERE s.content_id IS NULL")?;
    let ids = missing
        .query_map([], |r| unsigned(r, 0))?
        .collect::<Result<Vec<_>, _>>()?;
    if ids.is_empty() {
        return Ok(());
    }
    let known: HashMap<_, _> = history
        .stored_rows()
        .into_iter()
        .filter_map(|r| r.content_key().map(|id| (id, r)))
        .collect();
    for id in ids {
        let row = known.get(&id).ok_or(Error::Invalid)?;
        let HistoryBody::Stored(meta) = row.data.as_ref() else {
            return Err(Error::Invalid);
        };
        write(tx, meta)?;
    }
    Ok(())
}

fn decode(row: &rusqlite::Row<'_>, key: u64) -> Result<Arc<HistoryBody>, Error> {
    let kind = row.get::<_, Option<u8>>(6)?;
    let picture = if let Some(kind) = kind {
        Some(PictureMeta {
            kind: ImageKind::from_code(kind).map_err(|_| Error::Invalid)?,
            width: row.get(7)?,
            height: row.get(8)?,
            encoded_bytes: row.get::<_, u32>(9)? as usize,
        })
    } else {
        for n in 7..=9 {
            if row.get_ref(n)? != rusqlite::types::ValueRef::Null {
                return Err(Error::Invalid);
            }
        }
        None
    };
    StoredSummary::from_columns(
        key,
        row.get(2)?,
        string(row, 3, EXCERPT_BYTES)?,
        row.get::<_, u32>(4)? as usize,
        row.get::<_, Option<u32>>(5)?.map(|n| n as usize),
        picture,
        row.get(10)?,
    )
    .map_err(|_| Error::Invalid)
}

pub(super) fn load(db: &Connection) -> Result<HashMap<u64, (Arc<HistoryBody>, bool)>, Error> {
    let indexed = table(db, "content_summary")?;
    let images = table(db, "pictures")?;
    if indexed && !images || images && db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pictures p LEFT JOIN content c ON c.id=p.content_id WHERE c.id IS NULL)",
        [], |r| r.get::<_,bool>(0))? {
        return Err(Error::Invalid);
    }
    let mut remaining = PERSISTENT_BYTES;
    let mut stored = HashMap::new();
    let mut stmt=db.prepare(if indexed {
        "SELECT c.id,s.content_id,s.protected,s.prefix,s.text_bytes,s.html_bytes,s.image_kind,s.width,s.height,s.encoded_bytes,s.candidate_crc,
                c.protected,p.format
         FROM content c
         LEFT JOIN content_summary s ON s.content_id=c.id
         LEFT JOIN pictures p ON p.content_id=c.id"
    } else {
        "SELECT id,NULL FROM content"
    })?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let key = unsigned(row, 0)?;
        let body = if row.get_ref(1)? == rusqlite::types::ValueRef::Null {
            let (full, protected) = payload(db, key, images)?;
            Arc::new(HistoryBody::Stored(StoredSummary::new(
                key, protected, &full,
            )))
        } else {
            if row.get::<_, i64>(11)? != row.get::<_, i64>(2)?
                || row.get::<_, Option<u8>>(12)? != row.get::<_, Option<u8>>(6)?
            {
                return Err(Error::Invalid);
            }
            decode(row, key)?
        };
        let HistoryBody::Stored(meta) = body.as_ref() else {
            return Err(Error::Invalid);
        };
        remaining = remaining.checked_sub(body.size()).ok_or(Error::Invalid)?;
        let protected = meta.protected;
        stored.insert(key, (body, protected));
    }
    Ok(stored)
}

pub(super) fn existing(
    db: &Connection,
    data: &Payload,
    protected: bool,
) -> Result<Option<u64>, Error> {
    // The cheap index disqualifies most rows. The digest is not identity:
    // compare the full bytes of every candidate in the protected store.
    let p = data.image.as_deref();
    let crc = StoredSummary::candidate(data);
    let mut stmt = db.prepare_cached(
        "SELECT content_id FROM content_summary
         WHERE protected=?1 AND candidate_crc=?2 AND text_bytes=?3
         AND html_bytes IS ?4 AND image_kind IS ?5 AND encoded_bytes IS ?6",
    )?;
    let mut candidates = stmt.query(params![
        protected,
        crc,
        data.text.len() as u32,
        data.html.as_ref().map(|s| s.len() as u32),
        p.map(|pic| pic.kind as u8),
        p.map(|pic| pic.bytes.len() as u32)
    ])?;
    while let Some(row) = candidates.next()? {
        // Do not bind a 12 MiB image on the usual no-candidate path.
        let key = unsigned(row, 0)?;
        let mut check=db.prepare_cached(
            "SELECT c.id FROM content c LEFT JOIN pictures p ON p.content_id=c.id
             WHERE c.id=?1 AND c.protected=?2 AND CAST(c.body AS BLOB)=?3 AND CAST(c.markup AS BLOB) IS ?4
             AND p.format IS ?5 AND p.encoded IS ?6")?;
        if check
            .query_row(
                params![
                    sql(key)?,
                    protected,
                    data.text.as_bytes(),
                    data.html.as_ref().map(|h| h.as_bytes()),
                    p.map(|pic| pic.kind as u8),
                    p.map(|pic| pic.bytes.as_ref())
                ],
                |r| unsigned(r, 0),
            )
            .optional()?
            .is_some()
        {
            return Ok(Some(key));
        }
    }
    Ok(None)
}

pub(super) fn insert(
    tx: &Transaction<'_>,
    id: u64,
    data: &Payload,
    protected: bool,
) -> Result<Arc<HistoryBody>, Error> {
    let key = sql(id)?;
    tx.execute(
        "INSERT INTO content(id,body,markup,protected) VALUES (?1,?2,?3,?4)",
        params![key, data.text, data.html, protected],
    )?;
    if let Some(pic) = &data.image {
        tx.execute(
            "INSERT INTO pictures VALUES(?1,?2,?3)",
            params![key, pic.kind as u8, pic.bytes.as_ref()],
        )?;
    }
    let summary = StoredSummary::new(id, protected, data);
    write(tx, &summary)?;
    Ok(Arc::new(HistoryBody::Stored(summary)))
}
