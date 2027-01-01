//! Migration only, inside the existing per-profile exclusive worker lock.
//! Never copy a live SQLite file with filesystem reads. SQLCipher keys BOTH
//! connections before sqlite3_backup writes the first page to the private copy.
use super::{Database, Error, History, connect, sql, unsigned};
use rusqlite::{
    Connection,
    backup::{Backup, StepResult},
};
use std::{
    fs::{self, File, OpenOptions},
    io::ErrorKind,
    path::{Path, PathBuf},
};

pub(super) struct Recovery {
    stage: PathBuf,
    saved: PathBuf,
    pub(super) interrupted: bool,
}

fn regular(path: &Path) -> Result<bool, Error> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => Ok(true),
        Ok(_) => Err(Error::Recovery),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

fn saved_path(main: &Path) -> PathBuf {
    main.with_extension("v3-recovery")
}

pub(super) fn available(main: &Path) -> Result<bool, Error> {
    regular(&saved_path(main))
}

// The parent directory is private. Use create_new for the file as well, and
// never turn an unrelated name or a pre-existing database into a destination.
fn reserve(path: &Path) -> Result<File, Error> {
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    Ok(opts.open(path)?)
}

fn sync_directory(file: &Path) -> Result<(), Error> {
    #[cfg(unix)]
    File::open(file.parent().ok_or(Error::Recovery)?)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = file; // File data is flushed before publication on both platforms.
    Ok(())
}

fn integrity(db: &Connection) -> Result<(), Error> {
    let status: String = db.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
    if status != "ok" || db.prepare("PRAGMA foreign_key_check")?.exists([])? {
        return Err(Error::Recovery);
    }
    Ok(())
}

fn verify_legacy(file: &Path, key: &[u8; 32], id: &str) -> Result<(i64, u64), Error> {
    let db = connect(Some(file), false, key)?;
    let version: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if !matches!(version, 1 | 2) {
        return Err(Error::Version);
    }
    let (identity, serial): (String, u64) = db.query_row(
        "SELECT identity,serial FROM profile WHERE singleton=1",
        [],
        |r| Ok((r.get(0)?, unsigned(r, 1)?)),
    )?;
    if identity != id || (version == 2 && !super::table(&db, "pictures")?) {
        return Err(Error::Recovery);
    }
    integrity(&db)?;
    db.close().map_err(|_| Error::Io)?;
    Ok((version, serial))
}

impl Recovery {
    pub(super) fn inspect(main: &Path) -> Result<Self, Error> {
        let stage = main.with_extension("v3-pending");
        let saved = saved_path(main);
        let interrupted = regular(&stage)?
            | regular(&stage.with_extension("v3-pending-journal"))?
            | regular(&saved)?;
        Ok(Self {
            stage,
            saved,
            interrupted,
        })
    }

    // Only discard an unfinished scratch copy once another complete file has
    // been verified. The rollback journal, if present, belongs to this scratch.
    fn remove_stage(&self) -> Result<(), Error> {
        for path in [
            self.stage.with_extension("v3-pending-journal"),
            self.stage.clone(),
        ] {
            if regular(&path)? {
                fs::remove_file(path)?;
            }
        }
        Ok(())
    }

    pub(super) fn recover_missing(
        &self,
        main: &Path,
        key: &[u8; 32],
        id: &str,
    ) -> Result<(), Error> {
        if regular(main)? {
            return Ok(());
        }
        if !regular(&self.saved)? || regular(&main.with_extension("db-journal"))? {
            return Err(Error::Recovery);
        }
        // Never overwrite a damaged, newer or merely inaccessible main file.
        // The sealed source is closed and remains intact until v3 is verified.
        let recovery = connect(Some(&self.saved), false, key)?;
        let (_, _, version, _) = Database::read_state(&recovery, id, false, true)?;
        if version == 3 {
            return Err(Error::Recovery);
        }
        integrity(&recovery)?;
        recovery.close().map_err(|_| Error::Io)?;
        self.remove_stage()?;
        {
            let mut source = File::open(&self.saved)?;
            let mut target = reserve(&self.stage)?;
            if std::io::copy(&mut source, &mut target)? != source.metadata()?.len() {
                return Err(Error::Recovery);
            }
            target.sync_all()?;
        }
        fs::hard_link(&self.stage, main)?;
        fs::remove_file(&self.stage)?;
        sync_directory(main)
    }

    pub(super) fn prepare(
        &self,
        db: &Connection,
        version: i64,
        serial: u64,
        key: &[u8; 32],
        id: &str,
    ) -> Result<(), Error> {
        // A migrated main can coexist with the prior copy only between
        // commit and cleanup. Accept neither a different key nor a stale copy.
        if regular(&self.saved)? {
            let (older, last) = verify_legacy(&self.saved, key, id)?;
            if last != serial || version < 3 && older != version {
                return Err(Error::Recovery);
            }
            integrity(db)?;
            self.remove_stage()?;
            return Ok(());
        }
        if version == 3 {
            return Err(Error::Recovery);
        }
        if self.interrupted {
            integrity(db)?;
            self.remove_stage()?;
        }
        let stage = reserve(&self.stage)?;
        let mut target = connect(Some(&self.stage), false, key)?;
        if Backup::new(db, &mut target)?.step(-1)? != StepResult::Done {
            return Err(Error::Recovery);
        }
        target.close().map_err(|_| Error::Io)?;
        stage.sync_all()?;
        drop(stage);
        // Reopen from disk, not from the destination connection's page cache.
        if verify_legacy(&self.stage, key, id)? != (version, serial) {
            return Err(Error::Recovery);
        }
        // Atomic no-replace publication on the same volume. Interrupted
        // between link and unlink is harmless: both names are the same copy.
        fs::hard_link(&self.stage, &self.saved)?;
        fs::remove_file(&self.stage)?;
        sync_directory(&self.saved)
    }

    pub(super) fn complete(&self, db: &Connection, history: &History) -> Result<(), Error> {
        integrity(db)?;
        let version: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version != 3 {
            return Err(Error::Recovery);
        }
        // Recheck the migrated fields and a sample payload after commit.
        // Reuse the loaded history rather than loading all images twice.
        let expected = history.stored_rows();
        let mut check = db.prepare(
            "SELECT e.id,e.favorite,m.bucket,m.committed,e.bucket IS NULL
             FROM events e LEFT JOIN event_meta m ON m.event_id=e.id ORDER BY e.id DESC",
        )?;
        let mut rows = check.query([])?;
        for entry in &expected {
            let row = rows.next()?.ok_or(Error::Recovery)?;
            if unsigned(row, 0)? != entry.id
                || row.get::<_, bool>(1)? != entry.favorite
                || row.get::<_, Option<String>>(2)? != entry.group
                || unsigned(row, 3)? != entry.id
                || !row.get::<_, bool>(4)?
            {
                return Err(Error::Recovery);
            }
        }
        if rows.next()?.is_some() {
            return Err(Error::Recovery);
        }
        if let Some(entry) = expected.first() {
            let matches = db.query_row(
                "SELECT c.body,c.markup,p.encoded FROM events e JOIN content c ON c.id=e.content_id
                 LEFT JOIN pictures p ON p.content_id=c.id WHERE e.id=?1",
                [sql(entry.id)?],
                |row| {
                    Ok(row.get::<_, String>(0)? == entry.data.text
                        && row.get::<_, Option<String>>(1)? == entry.data.html
                        && row.get_ref(2)?.as_blob_or_null().ok()
                            == Some(entry.data.image.as_ref().map(|i| i.bytes.as_ref())))
                },
            )?;
            if !matches {
                return Err(Error::Recovery);
            }
        }
        fs::remove_file(&self.saved)?;
        sync_directory(&self.saved)
    }
}
