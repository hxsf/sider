//! Only the library owner reads SQL. A successful result can make a body
//! available to the selection. It must never replay a gesture.
use super::*;
use crate::storage::{Error, Read, ReadResult};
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

// Bind match labels to the current folded query on either search path.
// Only completed SQL slices can add a miss. A folded substring absent
// from both searchable fields cannot occur inside a longer match.
struct Refinement {
    scope: u64,
    lease: Lease,
    needle: String,
    misses: HashMap<u64, std::sync::Weak<Entry>>,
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
    refinement: Option<Refinement>,
}
impl Reads {
    pub(super) fn clear(&mut self) {
        *self = Self::default()
    }
    pub(super) fn cancel_field(&mut self) {
        self.field = None
    }
    pub(super) fn supersede_query(&mut self) {
        // Revoke a queued slice before gathering rows for the new input.
        self.scan = None;
    }
    pub(super) fn cancel_scan(&mut self) {
        self.supersede_query();
        self.refinement = None;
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
            && self.clock.now() < f.deadline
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

    /// Explain a confirmed match without asking for the full record. Only
    /// the representative of a visible run is in the descending result set.
    pub fn match_hint(&self, id: u64) -> Option<&'static str> {
        let active = self.reads.refinement.as_ref()?;
        if !self.visible
            || self.locked
            || self.quit
            || self.demo
            || self.screen != Screen::Cards
            || self.recording == Recording::Off
            || self.storage_busy()
            || !self.results_ready()
            || self.query.is_empty()
            || active.scope != self.scope
            || !active.lease.valid()
            || self.workers.events.pending_panel_close()
            || self.matches.binary_search_by(|n| id.cmp(n)).is_err()
        {
            return None;
        }
        let row = self.history.get(id)?;
        // Bound work per visible row. Oversized programmatic queries and
        // identifiers still search normally, without an inferred reason.
        if self.query.chars().nth(256).is_some()
            || matches!(&row.origin, Origin::Verified(v) | Origin::Inferred(v) if v.len() > 1024)
        {
            return None;
        }
        let needle = &active.needle;
        if needle.is_empty() || fold_search(&self.query) != *needle {
            return None;
        }
        if source_matches(&row.origin, needle) {
            return Some("来源匹配");
        }
        let excerpt = row.excerpt();
        (row.picture_meta().is_none()
            && row.text_bytes() > excerpt.len()
            && !fold_search(excerpt).contains(needle))
        .then_some("全文匹配")
    }

    pub(super) fn change_search_scope(&mut self) {
        // Switching between cards and archive preserves visible results, but
        // a pending narrowed scan must be reissued in the new scope.
        let Some(mut current) = self.reads.refinement.take() else {
            return;
        };
        if self.searching() && self.reads.scan.is_some() {
            self.apply_filter();
        } else {
            // Keep the current explanation, but not exclusions from another view.
            current.scope = self.scope;
            current.misses.clear();
            self.reads.refinement = Some(current);
        }
    }

    pub(super) fn start_scan(
        &mut self,
        query: String,
        mut rows: Vec<Arc<Entry>>,
        mask: bool,
    ) -> u64 {
        let previous = self.reads.refinement.take();
        self.reads.cancel_scan();
        let lease = self.epoch().lease();
        // Small plain entries and image-only source hits require no SQL.
        // Resident jobs retain the fast shared worker path.
        let resident = !self.is_saved()
            || self.demo
            || rows
                .iter()
                .all(|r| r.inline().is_some() || r.picture_meta().is_some());
        // Fold at most the editor's 256 characters on the UI thread.
        // Oversized requests still go through the SQL owner's normal limits.
        if !mask
            && !self.demo
            && self.visible
            && !self.locked
            && !self.quit
            && self.screen == Screen::Cards
            && (resident || self.reading_allowed())
            && query.chars().nth(256).is_none()
        {
            // Compare after normalization: appending a combining mark can
            // replace the previous final letter (e + acute becomes é).
            let needle = fold_search(&query);
            let mut misses = HashMap::new();
            if !resident
                && let Some(mut old) = previous
                && old.scope == self.scope
                && old.lease.valid()
                && needle.contains(&old.needle)
            {
                misses.reserve(old.misses.len());
                rows.retain(|row| {
                    if let Some(proof) = old.misses.remove(&row.id)
                        && proof.as_ptr() == Arc::as_ptr(row)
                    {
                        misses.insert(row.id, proof);
                        return false;
                    }
                    true
                });
            }
            self.reads.refinement = Some(Refinement {
                scope: self.scope,
                lease: lease.clone(),
                needle,
                misses,
            });
        }
        if resident {
            return if mask {
                self.workers.check_mask(query, rows)
            } else {
                self.workers.search(query, rows)
            };
        }
        let token = self.workers.reserve_scan();
        self.reads.scan = Some(Scan {
            token,
            lease,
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
            self.reads.refinement = None;
            self.filter = None;
            self.matches.clear();
            if self.visible && scan.lease.valid() && self.query == scan.query {
                self.failed_search = Some(scan.token);
                self.message = Some("在搜索框按回车可重试");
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
            if !scan.mask && scan.todo.is_empty() {
                // Even an all-miss refinement needs a fresh token and the
                // usual permit check before clearing the pending UI state.
                self.complete_search(scan);
                return;
            }
            let Ok((count @ 1.., _)) = Read::scan_prefix(scan.todo.iter(), scan.mask) else {
                self.reject_scan(scan);
                return;
            };
            let rows = scan.todo.iter().take(count).cloned().collect();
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
            Ok(ReadResult::Found { ids, misses, .. }) if !scan.mask => {
                scan.found.extend(ids);
                if let Some(current) = &mut self.reads.refinement {
                    current.misses.extend(misses);
                }
            }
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
            self.complete_search(scan);
        }
    }
    fn complete_search(&mut self, scan: Scan) {
        self.workers.stats.searches.fetch_add(1, Ordering::Relaxed);
        self.receive(Message::Results(scan.token, scan.found));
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
