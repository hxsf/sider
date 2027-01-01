//! Only the library owner reads SQL. A successful result can make a body
//! available to the selection. It must never replay a gesture.
use super::*;
use crate::storage::{Error, READ_BYTES, READ_ROWS, Read, ReadResult};
use std::{
    collections::{HashMap, VecDeque},
    sync::atomic::AtomicBool,
};

#[derive(PartialEq, Eq, Clone, Copy)]
struct Member {
    id: u64,
    committed: u64,
    key: u64,
    protected: bool,
}
impl Member {
    fn of(row: &Entry) -> Option<Self> {
        Some(Self {
            id: row.id,
            committed: row.committed,
            key: row.content_key()?,
            protected: row.protected,
        })
    }
}

struct Pending {
    number: u64,
    valid: Arc<AtomicBool>,
    lease: Lease,
}
impl Drop for Pending {
    fn drop(&mut self) {
        self.valid.store(false, Ordering::Release);
    }
}

struct SelectionRead {
    scope: u64,
    view: ViewKey,
    member: Member,
    job: Pending,
}

struct Selected {
    scope: u64,
    row: Arc<Entry>,
    lease: Lease,
}
struct Miniature {
    scope: u64,
    member: Member,
    job: Pending,
}

struct Scan {
    token: u64,
    lease: Lease,
    mask: bool,
    query: String,
    todo: VecDeque<Arc<Entry>>,
    found: Vec<u64>,
    request: Option<Pending>,
}
#[derive(Default)]
pub(super) struct Reads {
    selection: Option<SelectionRead>,
    selected: Option<Selected>,
    failed: Option<(u64, ViewKey)>,
    field: Option<(u64, Pending)>,
    thumbs: HashMap<u64, Miniature>,
    scan: Option<Scan>,
}
impl Reads {
    pub(super) fn clear(&mut self) {
        *self = Self::default()
    }
    pub(super) fn cancel_field(&mut self) {
        self.field = None
    }
    pub(super) fn cancel_scan(&mut self) {
        self.scan = None
    }
    pub(super) fn forget(&mut self, id: u64) {
        if self.selected.as_ref().is_some_and(|s| s.row.id == id) {
            self.selected = None;
        }
        if self.selection.as_ref().is_some_and(|s| s.member.id == id) {
            self.selection = None;
        }
        self.thumbs.remove(&id);
    }
}

impl<H: Host> Session<H> {
    fn read_job(&mut self, request: Read) -> Result<Option<Pending>, Fault> {
        let valid = Arc::new(AtomicBool::new(true));
        let flag = valid.clone();
        let lease = self.epoch().lease();
        let guard = lease.clone();
        let permit: Permit = Arc::new(move || flag.load(Ordering::Acquire) && guard.valid());
        let owner = self.local.worker.as_mut().ok_or(Fault::Unavailable)?;
        match owner.try_read(request, permit) {
            Ok(number) => Ok(Some(Pending {
                number,
                valid,
                lease,
            })),
            Err(Error::Overloaded) => Ok(None),
            Err(Error::Refused(fault)) => Err(fault),
            Err(_) => Err(Fault::Unavailable),
        }
    }

    fn reading_allowed(&self) -> bool {
        self.visible
            && !self.locked
            && !self.quit
            && self.is_saved()
            && !self.demo
            && self.recording != Recording::Off
            && !self.storage_busy()
            && !self.workers.events.pending_panel_close()
    }

    fn detail_entry(&self) -> Option<(ViewKey, Member)> {
        if !self.reading_allowed()
            || !matches!(
                self.screen,
                Screen::Cards | Screen::Preview | Screen::Conflict | Screen::ConfirmReplace
            )
        {
            return None;
        }
        let view = self.selected.ready()?;
        let row = self.history.get(view.entry)?;
        if row.inline().is_some() || !self.matches.contains(&row.id) {
            return None;
        }
        Some((view, Member::of(row)?))
    }

    pub fn selected_row(&self) -> Option<&Arc<Entry>> {
        let row = self.row(self.selected.entry()?)?;
        if row.inline().is_some() {
            return Some(row);
        }
        let saved = self.reads.selected.as_ref()?;
        if !self.reading_allowed()
            || saved.scope != self.scope
            || !saved.lease.valid()
            || Member::of(&saved.row) != Member::of(row)
            || !self.matches.contains(&row.id)
        {
            return None;
        }
        Some(&saved.row)
    }

    pub fn detail_failed(&self) -> bool {
        self.reads
            .failed
            .is_some_and(|(scope, key)| scope == self.scope && self.selected.ready() == Some(key))
    }
    pub fn detail_loading(&self) -> bool {
        self.detail_entry().is_some() && self.selected_row().is_none() && !self.detail_failed()
    }
    pub fn retry_detail(&mut self) {
        if !self.busy()
            && self.detail_failed()
            && let Some((key, _)) = self.detail_entry()
        {
            self.selected.select(Some(key.entry));
            self.reads.failed = None;
            self.message = None;
            self.drive_detail();
            self.wake();
        }
    }

    pub(super) fn drive_detail(&mut self) {
        let selected = self.selected.entry();
        if self.reads.selected.as_ref().is_some_and(|s| {
            Some(s.row.id) != selected
                || s.scope != self.scope
                || !s.lease.valid()
                || !self.reading_allowed()
                || !self.matches.contains(&s.row.id)
                || self.history.get(s.row.id).and_then(|row| Member::of(row)) != Member::of(&s.row)
        }) {
            self.reads.selected = None;
        }
        let Some((view, member)) = self.detail_entry() else {
            self.reads.selection = None;
            self.reads.failed = None;
            return;
        };
        if let Some(selected) = self.reads.selected.as_mut() {
            if let Some(row) = self.history.get(member.id)
                && (selected.row.favorite != row.favorite || selected.row.group != row.group)
            {
                selected.row = Arc::new(Entry {
                    data: selected.row.data.clone(),
                    ..(**row).clone()
                });
            }
            return;
        }
        if self.detail_failed() {
            return;
        }
        self.reads.failed = None;
        if self.reads.selection.as_ref().is_some_and(|p| {
            p.member == member && p.view == view && p.scope == self.scope && p.job.lease.valid()
        }) {
            return;
        }
        self.reads.selection = None;
        if let Some(row) = self.history.get(member.id).cloned() {
            match self.read_job(Read::Detail(row)) {
                Ok(Some(job)) => {
                    self.reads.selection = Some(SelectionRead {
                        scope: self.scope,
                        view,
                        member,
                        job,
                    })
                }
                Ok(None) => (),
                Err(_) => self.reads.failed = Some((self.scope, view)),
            }
        }
    }

    fn finish_detail(&mut self, p: SelectionRead, result: Result<ReadResult, Fault>) {
        if p.scope != self.scope
            || !p.job.lease.valid()
            || self.detail_entry() != Some((p.view, p.member))
        {
            return;
        }
        let Ok(ReadResult::Detail(row)) = result else {
            self.reads.failed = Some((self.scope, p.view));
            return;
        };
        if Member::of(&row) != Some(p.member) || row.inline().is_none() {
            self.reads.failed = Some((self.scope, p.view));
            return;
        }
        self.reads.selected = Some(Selected {
            scope: self.scope,
            row,
            lease: p.job.lease.clone(),
        });
        // A button pressed on an unloaded card must not become actionable later.
        self.selected.select(Some(p.view.entry));
        self.reads.failed = None;
    }
    pub(super) fn queue_thumbnail(&mut self, row: Arc<Entry>) -> Result<(), Fault> {
        if self.reads.thumbs.contains_key(&row.id) || !self.reading_allowed() {
            return Ok(());
        }
        let member = Member::of(&row).ok_or(Fault::Invalid)?;
        if let Some(job) = self.read_job(Read::Thumbnail(row))? {
            self.reads.thumbs.insert(
                member.id,
                Miniature {
                    scope: self.scope,
                    member,
                    job,
                },
            );
        }
        Ok(())
    }

    fn drive_field(&mut self) {
        let Some(f) = self
            .field
            .as_ref()
            .filter(|f| f.text.is_none() && f.proof.is_some() && self.field_pending(f.token))
        else {
            self.reads.field = None;
            return;
        };
        if self.reads.field.is_some() {
            return;
        }
        let token = f.token;
        let Some(row) = self.history.get(f.entry).cloned() else {
            self.cancel_field_paste();
            return;
        };
        if row.inline().is_some() {
            return;
        }
        if !self.field_valid(f, &row) {
            self.cancel_field_paste();
            self.message = Some("剪贴板或授权已变化 · 未填入");
            return;
        }
        match self.read_job(Read::Field(row)) {
            Ok(Some(job)) => self.reads.field = Some((token, job)),
            Ok(None) => (),
            Err(_) => self.cancel_field_paste(),
        }
    }

    fn field_valid(&self, f: &FieldPaste, row: &Entry) -> bool {
        let Some(proof) = &f.proof else { return false };
        if !self.field_allowed()
            || !self.field_pending(f.token)
            || self.latest != Some((f.generation, f.entry))
            || row.picture_meta().is_some()
            || proof.generation != f.generation
            || proof.own
            || self.policy.allows(proof).is_err()
            || matches!(row.origin, Origin::Verified(_)) && proof.origin != row.origin
            || self.host.as_ref().and_then(Host::current_generation) != Some(f.generation)
        {
            return false;
        }
        let original = Meta {
            origin: row.origin.clone(),
            ..proof.clone()
        };
        self.policy.allows(&original).is_ok()
            && f.lease.valid()
            && Instant::now() < f.deadline
            && self.field_allowed()
    }

    pub fn take_field_paste(&mut self, token: u64) -> Option<String> {
        let p = self.field.as_ref().filter(|p| p.token == token)?;
        if !self.field_allowed()
            || !self.field_pending(token)
            || self.latest != Some((p.generation, p.entry))
        {
            self.cancel_field_paste();
            return None;
        }
        p.proof.as_ref()?;
        let Some(row) = self.history.get(p.entry) else {
            self.cancel_field_paste();
            return None;
        };
        if !self.field_valid(p, row) {
            self.cancel_field_paste();
            self.message = Some("剪贴板或授权已变化 · 未填入");
            return None;
        }
        let text = if let Some(data) = row.inline() {
            data.text
                .chars()
                .take(256)
                .map(|c| if c.is_control() { ' ' } else { c })
                .collect()
        } else {
            p.text.clone()?
        };
        self.cancel_field_paste();
        Some(text)
    }

    pub(super) fn start_scan(&mut self, query: String, rows: Vec<Arc<Entry>>, mask: bool) -> u64 {
        self.reads.cancel_scan();
        // Small plain entries and image-only source hits require no SQL.
        // Resident jobs retain the fast shared worker path.
        if !self.is_saved()
            || self.demo
            || rows
                .iter()
                .all(|r| r.inline().is_some() || r.picture_meta().is_some())
        {
            return if mask {
                self.workers.check_mask(query, rows)
            } else {
                self.workers.search(query, rows)
            };
        }
        let token = self.workers.reserve_scan();
        self.reads.scan = Some(Scan {
            token,
            lease: self.epoch().lease(),
            mask,
            query,
            todo: rows.into(),
            found: Vec::new(),
            request: None,
        });
        self.wake();
        token
    }

    fn scan_current(&self, scan: &Scan) -> bool {
        self.reading_allowed()
            && scan.lease.valid()
            && if scan.mask {
                self.checking_mask() && self.screen == Screen::Settings
            } else {
                self.filter == Some(scan.token) && self.query == scan.query
            }
    }
    fn reject_scan(&mut self, scan: Scan) {
        if scan.mask {
            self.finish_mask_check(scan.token, false);
        } else if self.filter == Some(scan.token) {
            self.filter = None;
            self.matches.clear();
            if self.visible && scan.lease.valid() {
                self.message = Some("未能完成检索，请重新搜索");
            }
        }
    }
    fn drive_scan(&mut self) {
        let Some(mut scan) = self.reads.scan.take() else {
            return;
        };
        if !self.scan_current(&scan) {
            self.reject_scan(scan);
            return;
        }
        if scan.request.is_none() {
            let mut bytes = 0;
            let rows: Vec<_> = scan
                .todo
                .iter()
                .take(READ_ROWS)
                .take_while(|r| {
                    bytes += r.text_bytes();
                    bytes <= READ_BYTES
                })
                .cloned()
                .collect();
            let count = rows.len();
            if count == 0 {
                self.reject_scan(scan);
                return;
            }
            let read = if scan.mask {
                Read::Mask(rows, scan.query.clone())
            } else {
                Read::Search(rows, scan.query.clone())
            };
            match self.read_job(read) {
                Ok(Some(job)) => {
                    scan.request = Some(job);
                    scan.todo.drain(..count);
                }
                Ok(None) => (),
                Err(_) => {
                    self.reject_scan(scan);
                    return;
                }
            }
        }
        self.reads.scan = Some(scan);
    }
    fn finish_scan(&mut self, result: Result<ReadResult, Fault>) {
        let mut scan = self.reads.scan.take().unwrap();
        scan.request = None;
        if !self.scan_current(&scan) {
            self.reject_scan(scan);
            return;
        }
        match result {
            Ok(ReadResult::Compatible(true)) if scan.mask => (),
            Ok(ReadResult::Found(ids)) if !scan.mask => scan.found.extend(ids),
            _ => {
                self.reject_scan(scan);
                return;
            }
        }
        if !scan.todo.is_empty() {
            self.reads.scan = Some(scan);
        } else if scan.mask {
            self.finish_mask_check(scan.token, true)
        } else {
            self.workers.stats.searches.fetch_add(1, Ordering::Relaxed);
            self.receive(Message::Results(scan.token, scan.found));
        }
    }
    pub(super) fn receive_read(&mut self, number: u64, result: Result<ReadResult, Fault>) {
        if self
            .reads
            .selection
            .as_ref()
            .is_some_and(|item| item.job.number == number)
        {
            let job = self.reads.selection.take().unwrap();
            self.finish_detail(job, result);
        } else if self
            .reads
            .field
            .as_ref()
            .is_some_and(|(_, p)| p.number == number)
        {
            let (token, job) = self.reads.field.take().unwrap();
            if self.field_pending(token) && job.lease.valid() {
                if let Ok(ReadResult::Field(text)) = result {
                    self.field.as_mut().unwrap().text = Some(text);
                } else {
                    self.cancel_field_paste();
                    self.message = Some("未能读取这条记录 · 搜索内容未改动");
                }
            }
        } else if self
            .reads
            .scan
            .as_ref()
            .and_then(|s| s.request.as_ref())
            .is_some_and(|j| j.number == number)
        {
            self.finish_scan(result);
        } else if let Some(id) = self
            .reads
            .thumbs
            .iter()
            .find_map(|(id, t)| (t.job.number == number).then_some(*id))
        {
            let p = self.reads.thumbs.remove(&id).unwrap();
            if self.reading_allowed()
                && p.scope == self.scope
                && p.job.lease.valid()
                && self.matches.contains(&id)
                && self.history.get(id).and_then(|r| Member::of(r)) == Some(p.member)
            {
                self.finish_thumbnail(id, result);
            }
        }
    }

    #[cfg(test)]
    pub(super) fn fail_pending_detail(&mut self) {
        let number = self
            .reads
            .selection
            .as_ref()
            .expect("a detail must already be in flight")
            .job
            .number;
        self.receive_read(number, Err(Fault::Unavailable));
    }

    pub(super) fn drive_reads(&mut self) {
        self.drive_field();
        self.drive_detail();
        self.drive_scan();
        self.reads.thumbs.retain(|id, p| {
            p.scope == self.scope
                && p.job.lease.valid()
                && self.matches.contains(id)
                && self.history.get(*id).is_some()
        });
    }
}
