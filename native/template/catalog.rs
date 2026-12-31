//! Only explicitly saved template definitions live here. Runs, samples and
//! field values have no representation in the catalog or its SQL schema.
use super::pattern;
use crate::storage::Error;
use rusqlite::{Connection, Transaction, params};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

const MAX_TEMPLATES: usize = 64;
const MAX_BODY: usize = 16 * 1024;
const MAX_TOTAL: usize = 2 * 1024 * 1024;
const STALE: &str = "模板已删除或已更新，请重新选择";
const NAME: &str = "模板名称须为 1 至 40 个字，且不能含控制字符";

#[derive(Clone, PartialEq, Eq)]
pub struct Definition {
    pub id: u64,
    pub revision: u64,
    pub name: String,
    pub body: String,
}

impl Definition {
    fn bytes(&self) -> usize {
        self.name.len() + self.body.len()
    }
}

#[derive(Clone)]
pub enum Change {
    Create {
        name: String,
        body: String,
    },
    Update {
        id: u64,
        expected: u64,
        name: String,
        body: String,
    },
    Delete {
        id: u64,
        expected: u64,
    },
}

impl Change {
    /// The rule owner must check references to *any* revision of this ID
    /// before applying the deletion to its candidate state.
    pub fn delete_id(&self) -> Option<u64> {
        match self {
            Self::Delete { id, .. } => Some(*id),
            _ => None,
        }
    }
}

#[derive(Default, Clone, PartialEq, Eq)]
pub struct Catalog {
    // Never infer the high-water mark from the remaining rows after deletion.
    serial: u64,
    bytes: usize,
    versions: BTreeMap<u64, Arc<Vec<Arc<Definition>>>>,
}

impl Catalog {
    pub fn current(&self) -> Vec<Arc<Definition>> {
        self.versions
            .values()
            .filter_map(|v| v.last().cloned())
            .collect()
    }

    pub fn get(&self, id: u64, revision: u64) -> Option<Arc<Definition>> {
        let offset = usize::try_from(revision.checked_sub(1)?).ok()?;
        self.versions.get(&id)?.get(offset).cloned()
    }

    pub fn latest(&self, id: u64) -> Option<Arc<Definition>> {
        self.versions.get(&id)?.last().cloned()
    }

    fn expect_current(&self, id: u64, expected: u64) -> Result<(), &'static str> {
        if self.latest(id).is_some_and(|d| d.revision == expected) {
            Ok(())
        } else {
            Err(STALE)
        }
    }

    pub fn apply(&mut self, change: Change) -> Result<(), &'static str> {
        let (id, revision, name, body) = match change {
            Change::Create { name, body } => {
                if self.serial >= i64::MAX as u64 {
                    return Err("模板编号已用尽");
                }
                (self.serial + 1, 1, name, body)
            }
            Change::Update {
                id,
                expected,
                name,
                body,
            } => {
                self.expect_current(id, expected)?;
                (id, expected + 1, name, body)
            }
            Change::Delete { id, expected } => {
                self.expect_current(id, expected)?;
                let old = self.versions.remove(&id).ok_or(STALE)?;
                self.bytes -= old.iter().map(|d| d.bytes()).sum::<usize>();
                return Ok(());
            }
        };
        if name.chars().any(char::is_control) {
            return Err(NAME);
        }
        let name = name.trim();
        if self
            .versions
            .iter()
            .any(|(&other, rows)| other != id && rows.last().is_some_and(|d| d.name == name))
        {
            return Err("已有同名模板，请换个名称");
        }
        self.append(id, revision, name, &body)?;
        self.serial = self.serial.max(id);
        Ok(())
    }

    // Validate before mutating. On reload a historical name can legitimately
    // be another template's current name, so check uniqueness after all rows.
    fn append(
        &mut self,
        id: u64,
        revision: u64,
        name: &str,
        body: &str,
    ) -> Result<(), &'static str> {
        let count = self.versions.get(&id).map_or(0, |v| v.len());
        if id == 0 || revision != count as u64 + 1 {
            return Err("模板版本不连续");
        }
        if count == 0 && self.versions.len() >= MAX_TEMPLATES {
            return Err("最多保存 64 个模板");
        }
        if name.is_empty()
            || name.len() > 160
            || name != name.trim()
            || name.chars().count() > 40
            || name.chars().any(char::is_control)
        {
            return Err(NAME);
        }
        if body.len() > MAX_BODY {
            return Err("模板正文超过 16 KiB");
        }
        if self.bytes + name.len() + body.len() > MAX_TOTAL {
            return Err("模板及旧版本合计超过 2 MiB");
        }
        pattern::parse(body)?;
        let definition = Arc::new(Definition {
            id,
            revision,
            name: name.into(),
            body: body.into(),
        });
        self.bytes += definition.bytes();
        Arc::make_mut(self.versions.entry(id).or_default()).push(definition);
        Ok(())
    }
}

// Additive schema for existing version-1 databases. The latest row for each
// ID is authoritative; revisions are contiguous and always start at one.
const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS main.template_catalog (
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    serial INTEGER NOT NULL CHECK (serial >= 0)
);
CREATE TABLE IF NOT EXISTS main.template_versions (
    id INTEGER NOT NULL CHECK (id > 0),
    revision INTEGER NOT NULL CHECK (revision > 0),
    name TEXT NOT NULL,
    body TEXT NOT NULL,
    PRIMARY KEY(id, revision)
) WITHOUT ROWID;
";

fn sql(n: u64) -> Result<i64, Error> {
    i64::try_from(n).map_err(|_| Error::Invalid)
}

fn number(n: i64) -> Result<u64, Error> {
    u64::try_from(n).map_err(|_| Error::Invalid)
}

pub(crate) fn load(db: &Connection) -> Result<Catalog, Error> {
    let tables = db.query_row(
        "SELECT count(*), count(*) FILTER (WHERE type='table') FROM main.sqlite_schema
         WHERE name IN ('template_catalog', 'template_versions')",
        [],
        |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
    )?;
    match tables {
        (0, 0) => return Ok(Catalog::default()),
        (2, 2) => (),
        _ => return Err(Error::Invalid),
    }
    let serial = db
        .query_row(
            "SELECT serial FROM main.template_catalog WHERE singleton=1",
            [],
            |row| row.get::<_, i64>(0),
        )
        .map_err(|_| Error::Invalid)?;
    let serial = number(serial)?;
    let mut catalog = Catalog {
        serial,
        ..Catalog::default()
    };
    let mut statement = db.prepare(
        "SELECT id, revision, name, body FROM main.template_versions ORDER BY id, revision",
    )?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let id = number(row.get(0).map_err(|_| Error::Invalid)?)?;
        if id > serial {
            return Err(Error::Invalid);
        }
        let revision = number(row.get(1).map_err(|_| Error::Invalid)?)?;
        let name = row.get_ref(2)?.as_str().map_err(|_| Error::Invalid)?;
        let body = row.get_ref(3)?.as_str().map_err(|_| Error::Invalid)?;
        catalog
            .append(id, revision, name, body)
            .map_err(|_| Error::Invalid)?;
    }
    let mut names = BTreeSet::new();
    if catalog
        .versions
        .values()
        .filter_map(|v| v.last())
        .any(|d| !names.insert(&d.name))
    {
        return Err(Error::Invalid);
    }
    Ok(catalog)
}

/// The caller commits the outer transaction and only then publishes 'after'.
pub(crate) fn save(tx: &Transaction<'_>, before: &Catalog, after: &Catalog) -> Result<(), Error> {
    if before == after {
        return Ok(());
    }
    if after.serial < before.serial || &load(tx)? != before {
        return Err(Error::Invalid);
    }
    tx.execute_batch("SAVEPOINT cliploom_template_edit")?;
    let result = write_changes(tx, before, after);
    if result.is_err() {
        tx.execute_batch("ROLLBACK TO cliploom_template_edit")?;
    }
    tx.execute_batch("RELEASE cliploom_template_edit")?;
    result
}

fn write_changes(tx: &Transaction<'_>, before: &Catalog, after: &Catalog) -> Result<(), Error> {
    if before.serial == 0 {
        tx.execute_batch(SCHEMA)?;
    }
    for (&id, old) in &before.versions {
        if let Some(new) = after.versions.get(&id) {
            if !new.starts_with(old) {
                return Err(Error::Invalid);
            }
        } else if tx.execute("DELETE FROM main.template_versions WHERE id=?1", [sql(id)?])?
            != old.len()
        {
            return Err(Error::Invalid);
        }
    }
    let mut add = tx
        .prepare("INSERT INTO main.template_versions(id,revision,name,body) VALUES(?1,?2,?3,?4)")?;
    for (&id, rows) in &after.versions {
        let saved = before.versions.get(&id).map_or(0, |v| v.len());
        if saved == 0 && id <= before.serial {
            return Err(Error::Invalid);
        }
        for row in &rows[saved..] {
            if add.execute(params![
                sql(row.id)?,
                sql(row.revision)?,
                row.name,
                row.body
            ])? != 1
            {
                return Err(Error::Invalid);
            }
        }
    }
    if before.serial != after.serial {
        tx.execute(
            "INSERT INTO main.template_catalog(singleton,serial) VALUES(1,?1)
             ON CONFLICT(singleton) DO UPDATE SET serial=excluded.serial",
            [sql(after.serial)?],
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create(name: &str, body: &str) -> Change {
        Change::Create {
            name: name.into(),
            body: body.into(),
        }
    }

    fn update(id: u64, expected: u64, name: &str, body: &str) -> Change {
        Change::Update {
            id,
            expected,
            name: name.into(),
            body: body.into(),
        }
    }

    fn persist(db: &mut Connection, before: &Catalog, after: &Catalog) {
        let tx = db.transaction().unwrap();
        save(&tx, before, after).unwrap();
        tx.commit().unwrap();
        assert!(load(db).unwrap() == *after);
    }

    #[test]
    fn old_databases_gain_tables_only_when_the_outer_transaction_commits() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch("PRAGMA user_version=1; CREATE TABLE profile(serial INTEGER); INSERT INTO profile VALUES(42);").unwrap();
        let before = load(&db).unwrap();
        assert!(before == Catalog::default());
        let mut after = before.clone();
        after.apply(create("问候", "你好，{{姓名}}")).unwrap();
        {
            let tx = db.transaction().unwrap();
            save(&tx, &before, &after).unwrap();
            assert!(load(&tx).unwrap() == after);
            tx.rollback().unwrap();
        }
        let tables: i64 = db
            .query_row(
                "SELECT count(*) FROM sqlite_schema WHERE type='table'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(tables, 1);
        persist(&mut db, &before, &after);
        assert_eq!(
            db.query_row("SELECT serial FROM profile", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            42
        );
        assert_eq!(
            db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            1
        );
    }

    #[test]
    fn old_rule_targets_survive_rename_and_never_point_to_a_reused_id() {
        let mut db = Connection::open_in_memory().unwrap();
        let mut first = Catalog::default();
        first.apply(create(" 旧名 ", "{{姓名}}")).unwrap();
        persist(&mut db, &Catalog::default(), &first);
        let mut next = first.clone();
        next.apply(update(1, 1, "新名", "{{姓名}} · {{日期}}"))
            .unwrap();
        next.apply(create("旧名", "{{内容}}")).unwrap();
        persist(&mut db, &first, &next);
        let reloaded = load(&db).unwrap();
        assert_eq!(reloaded.get(1, 1).unwrap().body, "{{姓名}}");
        assert_eq!(reloaded.latest(1).unwrap().revision, 2);
        assert_eq!(first.latest(1).unwrap().name, "旧名");
        assert!(reloaded.get(1, 0).is_none() && reloaded.get(1, 3).is_none());
        let mut empty = reloaded.clone();
        for (id, expected) in [(1, 2), (2, 1)] {
            let deletion = Change::Delete { id, expected };
            assert_eq!(deletion.delete_id(), Some(id));
            empty.apply(deletion).unwrap();
        }
        persist(&mut db, &reloaded, &empty);
        let mut again = load(&db).unwrap();
        assert!(again.current().is_empty() && again.get(1, 1).is_none());
        again.apply(create("新名", "独立")).unwrap();
        assert_eq!(again.current()[0].id, 3);
        persist(&mut db, &empty, &again);
    }

    #[test]
    fn failed_append_rolls_back_prior_deletions_even_inside_a_larger_edit() {
        let mut db = Connection::open_in_memory().unwrap();
        let mut before = Catalog::default();
        before.apply(create("一", "A")).unwrap();
        before.apply(create("二", "B")).unwrap();
        persist(&mut db, &Catalog::default(), &before);
        let mut after = before.clone();
        after.apply(Change::Delete { id: 1, expected: 1 }).unwrap();
        after.apply(update(2, 1, "二", "C")).unwrap();
        let tx = db.transaction().unwrap();
        tx.execute_batch(
            "CREATE TEMP TRIGGER fail_insert BEFORE INSERT ON template_versions
                          BEGIN SELECT RAISE(ABORT, 'synthetic refusal'); END;",
        )
        .unwrap();
        assert!(save(&tx, &before, &after).is_err());
        assert!(load(&tx).unwrap() == before);
        tx.commit().unwrap();
        assert!(load(&db).unwrap() == before);
    }

    #[test]
    fn stale_candidates_and_invalid_changes_leave_the_published_version_untouched() {
        let mut db = Connection::open_in_memory().unwrap();
        let mut before = Catalog::default();
        before.apply(create("样例", "A")).unwrap();
        persist(&mut db, &Catalog::default(), &before);
        let mut next = before.clone();
        next.apply(update(1, 1, "样例", "B")).unwrap();
        persist(&mut db, &before, &next);
        let mut stale = before.clone();
        stale.apply(Change::Delete { id: 1, expected: 1 }).unwrap();
        let tx = db.transaction().unwrap();
        assert!(save(&tx, &before, &stale).is_err());
        tx.rollback().unwrap();
        for invalid in [
            create("　", "A"),
            create("样例 ", "A"),
            create("a\n", "A"),
            create(&"文".repeat(41), "A"),
            create("模板", &"a".repeat(MAX_BODY + 1)),
            create("无效", "{{"),
            update(1, 2, "样例", "{{姓名}} {{姓名?}}"),
            update(1, 1, "样例", "stale"),
            Change::Delete { id: 1, expected: 1 },
        ] {
            assert!(next.apply(invalid).is_err());
            assert!(load(&db).unwrap() == next);
        }
    }

    #[test]
    fn capacity_includes_old_versions_and_deletion_releases_it() {
        let mut many = Catalog::default();
        for i in 0..MAX_TEMPLATES {
            many.apply(create(&format!("模板{i}"), "x")).unwrap();
        }
        assert!(many.apply(create("多余", "x")).is_err());
        many.apply(update(1, 1, &"🧪".repeat(40), &"x".repeat(MAX_BODY)))
            .unwrap();
        let mut large = Catalog::default();
        let body = "x".repeat(MAX_BODY - 1);
        large.apply(create("a", &body)).unwrap();
        for rev in 1..(MAX_TOTAL / MAX_BODY) as u64 {
            large.apply(update(1, rev, "a", &body)).unwrap();
        }
        assert_eq!(large.bytes, MAX_TOTAL);
        assert!(large.apply(create("b", "b")).is_err());
        large
            .apply(Change::Delete {
                id: 1,
                expected: (MAX_TOTAL / MAX_BODY) as u64,
            })
            .unwrap();
        assert_eq!(large.bytes, 0);
        large.apply(create("b", "b")).unwrap();
    }

    #[test]
    fn malformed_persisted_versions_do_not_become_a_new_empty_catalog() {
        let mut db = Connection::open_in_memory().unwrap();
        let mut rows = Catalog::default();
        rows.apply(create("a", "A")).unwrap();
        rows.apply(update(1, 1, "b", "B")).unwrap();
        persist(&mut db, &Catalog::default(), &rows);
        for sql in [
            "DELETE FROM template_versions WHERE revision=1",
            "UPDATE template_versions SET body='{{' WHERE revision=1",
            "UPDATE template_catalog SET serial=0",
            "DROP TABLE template_versions",
        ] {
            let tx = db.transaction().unwrap();
            tx.execute(sql, []).unwrap();
            assert!(matches!(load(&tx), Err(Error::Invalid)));
            tx.rollback().unwrap();
        }
    }
}
