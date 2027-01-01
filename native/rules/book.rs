//! Ordered definitions only. The publisher is responsible for validating the
//! proposed execution plan and its evidence before admitting a change.
use super::{Hook, Op, Pin, Spec, Step, plan};
use crate::storage::Error;
use rusqlite::{Connection, Transaction};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, io};

const MAX_ENTRIES: usize = 64;
const MAX_VERSIONS: usize = 128;
const MAX_BYTES: usize = 2 * 1024 * 1024;
const STALE: &str = "规则已变化，请重新核对";
const INVALID: &str = "无法核对规则目录和版本";
const LARGE: &str = "规则、草稿与旧版本合计超过 2 MiB";
const INVALID_STEP: &str = "无法核对步骤编号或动作版本";

mod legacy;

#[derive(Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Book {
    pub revision: u64,
    pub paused: bool,
    pub entries: Vec<Record>,
    // Never derive a new ID from the remaining rows, even after deleting all.
    #[serde(rename = "s")]
    serial: u64,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    #[serde(rename = "i")]
    pub id: u64,
    #[serde(rename = "d", deserialize_with = "Deserialize::deserialize")]
    pub draft: Option<Spec>,
    /// Append-only. Revision numbers start at one and never shift.
    #[serde(rename = "v")]
    pub versions: Vec<Spec>,
    #[serde(rename = "a", deserialize_with = "Deserialize::deserialize")]
    pub active: Option<u64>,
    #[serde(rename = "e")]
    pub enabled: bool,
    #[serde(rename = "s")]
    step_serial: u64,
}

impl Record {
    pub fn step_serial(&self) -> u64 {
        self.step_serial
    }

    /// Number new steps only. Copying creates a new identity, moving,
    /// disabling or editing an existing step carries its identity along.
    fn numbered(&self, spec: &mut Spec) -> Result<u64, &'static str> {
        let mut serial = spec
            .steps
            .iter()
            .map(|s| s.id)
            .max()
            .unwrap_or(0)
            .max(self.step_serial);
        for step in &mut spec.steps {
            if step.id == 0 {
                serial = serial.checked_add(1).ok_or(INVALID_STEP)?;
                step.id = serial;
            } else if step.id <= self.step_serial
                && !self
                    .draft
                    .iter()
                    .chain(&self.versions)
                    .any(|spec| spec.steps.iter().any(|old| old.id == step.id))
            {
                return Err(INVALID_STEP);
            }
        }
        Ok(serial)
    }

    fn set_draft(&mut self, mut spec: Spec) -> Result<(), &'static str> {
        if spec.hook == Hook::Save && !spec.save.group.is_empty() {
            spec.save.group = crate::model::group_name(&spec.save.group)
                .map_err(|_| plan::GROUP_ERROR)?
                .to_owned();
        }
        self.step_serial = self.numbered(&mut spec)?;
        self.draft = Some(spec);
        Ok(())
    }

    fn version(&self, revision: u64) -> Option<&Spec> {
        self.versions
            .get(usize::try_from(revision.checked_sub(1)?).ok()?)
    }

    pub fn published(&self) -> Option<&Spec> {
        self.version(self.active?)
    }

    // Drafts, disabled steps, inactive versions and paused rules still own
    // their references. An older revision may become active again.
    fn operations(&self) -> impl Iterator<Item = &Op> {
        self.draft
            .iter()
            .chain(&self.versions)
            .flat_map(|s| &s.steps)
            .map(|step| &step.op)
    }
}

#[derive(Clone)]
pub enum Change {
    Draft { id: Option<u64>, spec: Spec },
    Publish(u64),
    Merge { parent: Pin, draft: u64 },
    Activate(Pin),
    Enable(u64, bool),
    Move(u64, isize),
    Delete(u64),
    Pause(bool),
}

impl Book {
    pub fn record(&self, id: u64) -> Option<&Record> {
        self.entries.iter().find(|r| r.id == id)
    }

    pub fn pinned(&self, pin: Pin) -> Option<&Spec> {
        self.record(pin.id)?.version(pin.revision)
    }

    pub fn uses_template(&self, id: u64) -> bool {
        self.entries
            .iter()
            .flat_map(Record::operations)
            .any(|op| matches!(op, Op::Template(pin) if pin.id == id))
    }

    /// Count the current published definitions that refer to this template,
    /// once per version category per rule. Follow the flow pin, not its
    /// latest publication. Drafts and archived revisions still block deletion.
    pub fn template_references(&self, pin: Pin) -> (usize, usize) {
        let (mut current, mut older) = (0, 0);
        for spec in self
            .entries
            .iter()
            .filter_map(Record::published)
            .filter(|s| s.hook != Hook::Flow)
        {
            let mut visited = BTreeSet::new();
            let mut pending = vec![spec];
            let (mut exact, mut prior) = (false, false);
            while let Some(part) = pending.pop() {
                for step in &part.steps {
                    match step.op {
                        Op::Template(p) if p.id == pin.id => {
                            exact |= p == pin;
                            prior |= p.id != 0 && p.revision < pin.revision;
                        }
                        Op::Workflow(p) if visited.insert((p.id, p.revision)) => {
                            if let Some(sub) = self.pinned(p) {
                                pending.push(sub);
                            }
                        }
                        _ => {}
                    }
                }
            }
            current += usize::from(exact);
            older += usize::from(prior);
        }
        (current, older)
    }

    fn index(&self, id: u64) -> Result<usize, &'static str> {
        self.entries.iter().position(|r| r.id == id).ok_or(STALE)
    }

    fn edit(&mut self, id: u64) -> Result<&mut Record, &'static str> {
        let index = self.index(id)?;
        Ok(&mut self.entries[index])
    }

    /// U33. Build an immutable proposal from the *current* parent, preserving
    /// every workflow pin. The session must still validate all references and
    /// trial the replacement in its original position before publication.
    pub fn merge_candidate(&self, parent: Pin, draft: u64) -> Result<Spec, &'static str> {
        let first = self.index(parent.id)?;
        let last = self.index(draft)?;
        if first >= last {
            return Err("只能合并排在停止规则之后的草稿");
        }
        let a = &self.entries[first];
        let b = &self.entries[last];
        if !a.enabled || a.active != Some(parent.revision) {
            return Err(STALE);
        }
        if a.draft.is_some() {
            return Err("前面的规则已有草稿，请先处理该草稿");
        }
        if a.versions.len() >= MAX_VERSIONS {
            return Err("每条规则或工作流最多保留 128 个版本");
        }
        if b.enabled || b.active.is_some() || !b.versions.is_empty() {
            return Err("只能合并尚未发布的独立草稿");
        }
        let original = a.published().ok_or(STALE)?;
        let tail = b.draft.as_ref().ok_or(STALE)?;
        if original.hook != Hook::Paste || !original.stop || tail.hook != Hook::Paste {
            return Err("只可追加到命中后停止的粘贴规则");
        }
        if original.conditions.tests.is_empty() || original.conditions != tail.conditions {
            return Err("两条规则需要相同的明确条件和匹配方式");
        }
        let mut merged = plan::merge(self, original, tail)?;
        // The appended steps still belong to B in its independent draft.
        // They receive new identities in A even when their numbers coincide.
        for step in &mut merged.steps[original.steps.len()..] {
            step.id = 0;
        }
        a.numbered(&mut merged)?;
        Ok(merged)
    }

    /// Publish a new value only after checking the whole candidate, including
    /// its encoded size. Never roll the book generation back with a rule.
    pub fn apply(&mut self, expected: u64, change: Change) -> Result<(), &'static str> {
        if self.revision != expected {
            return Err(STALE);
        }
        let mut next = self.clone();
        next.revision = expected.checked_add(1).ok_or("规则变更次数已达上限")?;
        match change {
            Change::Draft { id: Some(id), spec } => next.edit(id)?.set_draft(spec)?,
            Change::Draft { id: None, spec } => {
                next.serial = next.serial.checked_add(1).ok_or("规则编号已用尽")?;
                let mut record = Record {
                    id: next.serial,
                    draft: None,
                    versions: Vec::new(),
                    active: None,
                    enabled: false,
                    step_serial: 0,
                };
                record.set_draft(spec)?;
                next.entries.push(record);
            }
            Change::Publish(id) => {
                let r = next.edit(id)?;
                r.versions.push(r.draft.take().ok_or("请先保存草稿")?);
                r.active = Some(r.versions.len() as u64);
                r.enabled = true;
            }
            Change::Merge { parent, draft } => {
                let mut replacement = self.merge_candidate(parent, draft)?;
                let r = next.edit(parent.id)?;
                r.step_serial = r.numbered(&mut replacement)?;
                r.versions.push(replacement);
                r.active = Some(r.versions.len() as u64);
            }
            Change::Activate(pin) => {
                let r = next.edit(pin.id)?;
                r.version(pin.revision).ok_or("没有这个已发布版本")?;
                r.active = Some(pin.revision);
            }
            Change::Enable(id, enabled) => {
                let r = next.edit(id)?;
                r.published().ok_or("请先发布草稿")?;
                r.enabled = enabled;
            }
            Change::Move(id, offset) => {
                let from = next.index(id)?;
                let to = from
                    .checked_add_signed(offset)
                    .filter(|&i| i < next.entries.len() && i != from)
                    .ok_or("无法移动到这个位置")?;
                let item = next.entries.remove(from);
                next.entries.insert(to, item);
            }
            Change::Delete(id) => {
                let index = next.index(id)?;
                if next
                    .entries
                    .iter()
                    .filter(|r| r.id != id)
                    .flat_map(Record::operations)
                    .any(|op| matches!(op, Op::Workflow(pin) if pin.id == id))
                {
                    return Err("其他草稿或已发布版本仍引用这个工作流，无法删除");
                }
                next.entries.remove(index);
            }
            Change::Pause(paused) => next.paused = paused,
        }
        next.encode()?;
        *self = next;
        Ok(())
    }

    pub(super) fn validate(&self) -> Result<(), &'static str> {
        if self.entries.len() > MAX_ENTRIES {
            return Err("规则和工作流合计最多 64 条");
        }
        if self.serial > self.revision || self.revision == 0 && self.paused {
            return Err(INVALID);
        }
        let mut ids = BTreeSet::new();
        for r in &self.entries {
            if r.versions.len() > MAX_VERSIONS {
                return Err("每条规则或工作流最多保留 128 个版本");
            }
            if r.id == 0 || r.id > self.serial || !ids.insert(r.id) {
                return Err(INVALID);
            }
            if r.versions.is_empty() {
                if r.draft.is_none() || r.enabled || r.active.is_some() {
                    return Err(INVALID);
                }
            } else if r.published().is_none() {
                return Err(INVALID);
            }
            for (index, spec) in r.versions.iter().chain(&r.draft).enumerate() {
                plan::check_save(spec, index == r.versions.len())?;
                let mut numbers = BTreeSet::new();
                for step in &spec.steps {
                    if step.id == 0
                        || step.id > r.step_serial
                        || !numbers.insert(step.id)
                        || step.action_version != Step::VERSION
                    {
                        return Err(INVALID_STEP);
                    }
                }
            }
        }
        Ok(())
    }

    fn encode(&self) -> Result<Vec<u8>, &'static str> {
        self.validate()?;
        let mut json = Bounded(Vec::new());
        serde_json::to_writer(&mut json, self).map_err(|_| LARGE)?;
        Ok(json.0)
    }
}

// Stop at the bound while encoding, including escaped characters in literals.
struct Bounded(Vec<u8>);
impl io::Write for Bounded {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if data.len() > MAX_BYTES - self.0.len() {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        self.0.extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Existing stores have user_version 1 and no rule table. Only an absent
/// table represents a fresh book. Never silently discard an unreadable row.
pub(crate) fn load(db: &Connection) -> Result<Book, Error> {
    Ok(read(db)?.1)
}

fn read(db: &Connection) -> Result<(i64, Book), Error> {
    let objects = db.query_row(
        "SELECT count(*), count(*) FILTER (WHERE type='table') FROM main.sqlite_schema
         WHERE name='rule_book' COLLATE NOCASE",
        [],
        |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
    )?;
    match objects {
        (0, 0) => return Ok((0, Book::default())),
        (1, 1) => (),
        _ => return Err(Error::Invalid),
    }
    let mut stmt = db.prepare("SELECT singleton,format,body FROM main.rule_book LIMIT 2")?;
    let mut rows = stmt.query([])?;
    let row = rows.next()?.ok_or(Error::Invalid)?;
    if row.get::<_, i64>(0).map_err(|_| Error::Invalid)? != 1 {
        return Err(Error::Invalid);
    }
    let format = row.get::<_, i64>(1).map_err(|_| Error::Invalid)?;
    let data = row.get_ref(2)?.as_blob().map_err(|_| Error::Invalid)?;
    if data.len() > MAX_BYTES {
        return Err(Error::Invalid);
    }
    let book: Book = match format {
        1 => legacy::decode(data)?,
        2 => serde_json::from_slice(data).map_err(|_| Error::Invalid)?,
        _ => return Err(Error::Version),
    };
    if book.revision == 0 || rows.next()?.is_some() {
        return Err(Error::Invalid);
    }
    book.validate().map_err(|_| Error::Invalid)?;
    Ok((format, book))
}

/// The storage owner commits the enclosing transaction and publishes the
/// resulting state. This function never opens a connection or commits it.
pub(crate) fn save(tx: &Transaction<'_>, before: &Book, after: &Book) -> Result<(), Error> {
    if before == after {
        return Ok(());
    }
    let (format, stored) = read(tx)?;
    if after.revision <= before.revision || after.serial < before.serial || &stored != before {
        return Err(Error::Invalid);
    }
    for r in &after.entries {
        if r.id <= before.serial
            && before.record(r.id).is_none_or(|old| {
                r.step_serial < old.step_serial || !r.versions.starts_with(&old.versions)
            })
        {
            return Err(Error::Invalid);
        }
    }
    let bytes = after.encode().map_err(|_| Error::Invalid)?;
    tx.execute_batch("SAVEPOINT cliploom_book_edit")?;
    let result = write(tx, format, &bytes);
    if result.is_err() {
        tx.execute_batch("ROLLBACK TO cliploom_book_edit")?;
    }
    tx.execute_batch("RELEASE cliploom_book_edit")?;
    result
}

fn write(tx: &Transaction<'_>, format: i64, data: &[u8]) -> Result<(), Error> {
    let changed = if format == 0 {
        tx.execute_batch(
            "CREATE TABLE main.rule_book (
               singleton INTEGER PRIMARY KEY CHECK(singleton=1),
               format INTEGER NOT NULL,
               body BLOB NOT NULL CHECK(typeof(body)='blob' AND length(body) BETWEEN 1 AND 2097152)
             );",
        )?;
        tx.execute(
            "INSERT INTO main.rule_book(singleton,format,body) VALUES(1,2,?1)",
            [data],
        )?
    } else {
        tx.execute(
            "UPDATE main.rule_book SET format=2,body=?1 WHERE singleton=1 AND format=?2",
            (data, format),
        )?
    };
    if changed != 1 || !tx.query_row(
        "SELECT count(*)=1 AND count(*) FILTER (WHERE singleton=1 AND format=2 AND body=?1)=1 FROM main.rule_book",
        [data], |row| row.get::<_,bool>(0)
    )? {
        return Err(Error::Invalid);
    }
    Ok(())
}

#[cfg(test)]
#[path = "book/tests.rs"]
mod tests;

#[cfg(test)]
#[path = "book/migration.rs"]
mod migration;
