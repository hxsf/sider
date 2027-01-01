//! Policy, bounded history and single-use operation identity.
//! No CPUI objects, system handles or IO in this module.
mod body;
use crate::platform::{FORMAT_LIMIT, Fault, Meta, Origin, Payload, Permit};
pub(crate) use body::StoredSummary;
pub use body::{EXCERPT_BYTES, HistoryBody, PictureMeta};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// Revoke before notifying workers. Never re-enable an old capability.
#[derive(Clone, Default)]
pub struct Epoch(Arc<AtomicU64>);
// One atomic transition must revoke the operation and remember why the
// reader stopped. Settings and lock callbacks may advance the counter before
// the UI receives the notice. Only an explicit stop or resume clears the flag.
const COUNTER_STEP: u64 = 4;
const READ_FLAGS: u64 = COUNTER_STEP - 1;
const STALLED: u64 = 1;
const REFUSED: u64 = 2;
impl Epoch {
    pub fn current(&self) -> u64 {
        self.0.load(Ordering::Acquire)
    }
    pub fn revoke(&self) {
        self.0.fetch_add(COUNTER_STEP, Ordering::AcqRel);
    }
    pub(crate) fn pause_reason(&self) -> Option<Fault> {
        match self.current() & READ_FLAGS {
            STALLED => Some(Fault::ReadStalled),
            REFUSED => Some(Fault::ReadDenied),
            _ => None,
        }
    }
    pub(crate) fn acknowledge_pause(&self) {
        self.0.fetch_and(!READ_FLAGS, Ordering::AcqRel);
    }
    pub fn lease(&self) -> Lease {
        Lease {
            epoch: self.clone(),
            stamp: self.current(),
        }
    }
}

#[derive(Clone)]
pub struct Lease {
    epoch: Epoch,
    stamp: u64,
}
impl Lease {
    pub fn valid(&self) -> bool {
        self.epoch.current() == self.stamp
    }
    /// Retire only this observation period. A delayed provider cannot revoke
    /// consent that was granted again for a different observation period.
    pub(crate) fn revoke_current(&self, cause: Fault) -> Option<Self> {
        let flag = match cause {
            Fault::ReadDenied => REFUSED,
            Fault::ReadStalled => STALLED,
            _ => return None,
        };
        if self.stamp & READ_FLAGS != 0 {
            return None;
        }
        let next = self.stamp.wrapping_add(COUNTER_STEP) | flag;
        self.epoch
            .0
            .compare_exchange(self.stamp, next, Ordering::AcqRel, Ordering::Acquire)
            .ok()?;
        Some(Self {
            epoch: self.epoch.clone(),
            stamp: next,
        })
    }
    pub fn permit(&self, deadline: Instant) -> Permit {
        let lease = self.clone();
        Arc::new(move || lease.valid() && Instant::now() < deadline)
    }
}
pub const IO_LIMIT: Duration = Duration::from_millis(1500);
pub const OP_LIMIT: Duration = Duration::from_secs(3);
pub const HISTORY_LIMIT: usize = 24;
pub const HISTORY_BYTES: usize = 8 * 1024 * 1024;
pub const PERSISTENT_LIMIT: usize = 1_000;
pub const PERSISTENT_BYTES: usize = 64 * 1024 * 1024;
pub const RETENTION_MS: u64 = 30 * 24 * 60 * 60 * 1_000;

#[cfg(test)]
thread_local! {
    static TEST_WALL_MS: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

// Move only this test's coordinator across a retention deadline. A real
// SQL reply may still have been produced before that deadline.
#[cfg(test)]
pub(crate) fn at_wall_time<T>(ms: u64, f: impl FnOnce() -> T) -> T {
    struct Restore(Option<u64>);
    impl Drop for Restore {
        fn drop(&mut self) {
            TEST_WALL_MS.set(self.0);
        }
    }
    let _restore = Restore(TEST_WALL_MS.replace(Some(ms)));
    f()
}

pub fn now_ms() -> u64 {
    #[cfg(test)]
    if let Some(ms) = TEST_WALL_MS.get() {
        return ms;
    }
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| d.as_millis().try_into().ok())
        .unwrap_or_default()
}

/// Unknown is not a positive match. An inferred deny is still sufficient to refuse.
#[derive(Default, Clone, PartialEq, Eq)]
pub struct Policy {
    pub images: bool,
    pub strict: bool,
    pub excluded: Vec<String>,
    pub mask: Option<String>,
}
impl Policy {
    pub fn allows(&self, meta: &Meta) -> Result<(), Fault> {
        if meta.sensitive {
            return Err(Fault::Sensitive);
        }
        if self.strict && !matches!(meta.origin, Origin::Verified(_)) {
            return Err(Fault::Denied);
        }
        if !self.excluded.is_empty()
            && let Origin::Verified(name) | Origin::Inferred(name) = &meta.origin
        {
            // A visible name can cover several identifiers. Exclude them all
            // without promoting a display alias to evidence for a source rule.
            let raw = name.to_lowercase();
            let display = meta.origin.application_name().to_lowercase();
            if self.excluded.iter().any(|pattern| {
                let needle = pattern.trim().to_lowercase();
                !needle.is_empty() && (raw.contains(&needle) || display.contains(&needle))
            }) {
                return Err(Fault::Denied);
            }
        }
        if meta.image.is_some() {
            if meta.text || meta.html {
                return Err(Fault::Invalid);
            }
            if !self.images {
                return Err(Fault::Unsupported);
            }
            if self.mask.is_some() {
                return Err(Fault::Sensitive);
            }
        } else if !meta.text {
            return Err(Fault::Unsupported);
        }
        Ok(())
    }

    pub fn protect(&self, mut data: Payload) -> Result<Payload, Fault> {
        data.validate()?;
        if data.image.is_some() && (!self.images || self.mask.is_some()) {
            return Err(Fault::Sensitive);
        }
        if let Some(pattern) = self.mask.as_deref() {
            // A protected representation must not retain unfiltered markup, or a
            // secondary representation from which the original can be recovered.
            if pattern.is_empty() {
                return Err(Fault::Sensitive);
            }
            data.html = None;
            let count = data.text.matches(pattern).count();
            let size = data.text.len() - count * pattern.len() + count * "•••".len();
            if size > FORMAT_LIMIT {
                return Err(Fault::TooLarge);
            }
            data.text = data.text.replace(pattern, "•••");
            if data.text.contains(pattern) {
                return Err(Fault::Sensitive);
            }
        }
        Ok(data)
    }
}
impl Payload {
    pub(crate) fn validate(&self) -> Result<(), Fault> {
        if let Some(pic) = &self.image {
            if !self.text.is_empty() || self.html.is_some() {
                return Err(Fault::Invalid);
            }
            return pic.validate();
        }
        if self.text.len() > FORMAT_LIMIT
            || self.html.as_ref().is_some_and(|s| s.len() > FORMAT_LIMIT)
        {
            return Err(Fault::TooLarge);
        }
        if self.text.is_empty()
            || self.text.contains('\0')
            || self.html.as_ref().is_some_and(|s| s.contains('\0'))
        {
            return Err(Fault::Invalid);
        }
        Ok(())
    }
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            html: None,
            image: None,
        }
    }
    pub fn size(&self) -> usize {
        self.text.len()
            + self.html.as_ref().map_or(0, String::len)
            + self.image.as_ref().map_or(0, |pic| pic.bytes.len())
    }
}

/// Each row refers to a specific observation. Never look up the same visible index
/// after an insertion, deletion or a filter change.
#[derive(Clone)]
pub struct Entry {
    /// Monotonic observation order. Never reassign an ID when a job finishes.
    pub id: u64,
    /// Publication order is independent of observation order.
    pub committed: u64,
    pub data: Arc<HistoryBody>,
    pub origin: Origin,
    pub seen: Instant,
    pub protected: bool,
    pub created_ms: u64,
    pub favorite: bool,
    pub group: Option<String>,
    /// Ordered history transformations, with no sample or intermediate text.
    pub applied: Vec<crate::rules::Pin>,
}

impl Entry {
    /// Only adjacent rows in the frozen display order may be grouped.
    pub fn same_run(&self, other: &Self) -> bool {
        self.protected == other.protected
            && self.origin == other.origin
            && self.group == other.group
            && self.applied == other.applied
            && match (self.content_key(), other.content_key()) {
                // Hydration changes only the selected copy, never the run.
                (Some(left), Some(right)) => left == right,
                _ => self.data == other.data,
            }
    }

    pub(crate) fn expires_ms(&self) -> Option<u64> {
        if self.favorite {
            return None;
        }
        self.created_ms.checked_add(RETENTION_MS)
    }

    fn expired(&self, now: u64) -> bool {
        self.expires_ms().is_some_and(|at| now >= at)
    }

    fn validate_metadata(&self) -> Result<(), Fault> {
        if self.applied.len() > 64 || self.applied.iter().any(|p| p.id == 0 || p.revision == 0) {
            return Err(Fault::Invalid);
        }
        if matches!(self.data.as_ref(), HistoryBody::Stored(s) if self.protected != s.protected)
            || self.protected && (self.has_html() || self.picture_meta().is_some())
        {
            return Err(Fault::Sensitive);
        }
        if let Origin::Verified(s) | Origin::Inferred(s) = &self.origin
            && (s.trim().is_empty() || s.contains('\0'))
        {
            return Err(Fault::Invalid);
        }
        if let Some(group) = &self.group
            && group_name(group)? != group
        {
            return Err(Fault::Invalid);
        }
        Ok(())
    }

    // Interning already compared all formats. Snapshots outside this history
    // may also hold the Arc, so Arc::strong_count cannot measure live storage.
    fn content_id(&self) -> (bool, *const HistoryBody) {
        (self.protected, Arc::as_ptr(&self.data))
    }
}

pub(crate) fn group_name(input: &str) -> Result<&str, Fault> {
    let name = input.trim();
    if name.is_empty() || name.chars().count() > 64 || input.chars().any(char::is_control) {
        return Err(Fault::Invalid);
    }
    Ok(name)
}

/// Issued once before asynchronous processing. Omitted observations may
/// leave gaps. No payload, permission or system generation lives in this value.
#[derive(Clone, Copy)]
pub(crate) struct RecordStamp {
    pub id: u64,
    pub created_ms: u64,
    pub seen: Instant,
}

impl RecordStamp {
    pub fn new(id: u64) -> Self {
        Self {
            id,
            created_ms: now_ms(),
            seen: Instant::now(),
        }
    }
}

#[derive(Default, Clone)]
pub struct History {
    rows: VecDeque<Arc<Entry>>,
    size: usize,
    serial: u64,
    committed: u64,
    persistent: bool,
}

impl History {
    pub fn persistent() -> Self {
        Self {
            persistent: true,
            ..Self::default()
        }
    }

    pub fn is_persistent(&self) -> bool {
        self.persistent
    }

    /// Charge the current stored rows, including any awaiting an expiry commit.
    pub fn total_bytes(&self) -> usize {
        self.size
    }

    /// Observation order survives gaps, even if deletion removed the newest
    /// event. Wall time determines expiry and never determines order.
    pub fn from_parts(serial: u64, rows: Vec<Arc<Entry>>) -> Result<Self, Fault> {
        // No uncommitted job can survive a restart. Advance both frontiers
        // past all old events, including any observations that were skipped.
        let mut history = Self {
            serial,
            committed: serial,
            ..Self::persistent()
        };
        let mut commits = HashSet::new();
        let (now, seen) = (now_ms(), Instant::now());
        let mut previous = None;
        let mut contents = HashMap::new();
        // A thousand events can reference one large physical representation.
        // Validate and compare each immutable allocation only once.
        let mut checked = HashMap::<_, (bool, Arc<HistoryBody>)>::new();
        for row in &rows {
            if row.id == 0
                || row.committed == 0
                || row.committed > serial
                || !commits.insert(row.committed)
                || row.id > serial
                || previous.is_some_and(|p| row.id >= p)
                || row.created_ms == 0
                || row.created_ms > now
            {
                return Err(Fault::Invalid);
            }
            previous = Some(row.id);
            row.validate_metadata()?;
            let ptr = Arc::as_ptr(&row.data);
            let shared = if let Some((protected, data)) = checked.get(&ptr) {
                if row.protected != *protected {
                    return Err(Fault::Invalid);
                }
                data.clone()
            } else {
                row.data.validate()?;
                let key = (
                    row.protected,
                    row.content_key(),
                    row.inline()
                        .map(|d| (d.text.as_str(), d.html.as_deref(), d.image.as_deref())),
                );
                let data = contents
                    .entry(key)
                    .or_insert_with(|| row.data.clone())
                    .clone();
                if data != row.data {
                    return Err(Fault::Invalid);
                }
                checked.insert(ptr, (row.protected, data.clone()));
                data
            };
            if row.expired(now) {
                continue;
            }
            let mut restored = (**row).clone();
            restored.data = shared;
            restored.seen = seen
                .checked_sub(Duration::from_millis(now - row.created_ms))
                .unwrap_or(seen);
            history.rows.push_back(Arc::new(restored));
        }
        history.prune(now);
        if history.size > PERSISTENT_BYTES {
            return Err(Fault::TooLarge);
        }
        Ok(history)
    }

    pub fn insert(&mut self, data: Payload, origin: Origin, protected: bool) -> Result<u64, Fault> {
        self.record(data, origin, protected, vec![])
    }
    pub(crate) fn record(
        &mut self,
        data: Payload,
        origin: Origin,
        protected: bool,
        applied: Vec<crate::rules::Pin>,
    ) -> Result<u64, Fault> {
        let id = self.serial.checked_add(1).ok_or(Fault::TooLarge)?;
        self.record_at(RecordStamp::new(id), data, origin, protected, applied)
    }

    pub(crate) fn record_at(
        &mut self,
        stamp: RecordStamp,
        data: Payload,
        origin: Origin,
        protected: bool,
        applied: Vec<crate::rules::Pin>,
    ) -> Result<u64, Fault> {
        self.record_body(
            stamp,
            HistoryBody::resident(data),
            origin,
            protected,
            applied,
            None,
        )
    }

    pub(crate) fn record_body(
        &mut self,
        stamp: RecordStamp,
        data: Arc<HistoryBody>,
        origin: Origin,
        protected: bool,
        applied: Vec<crate::rules::Pin>,
        group: Option<String>,
    ) -> Result<u64, Fault> {
        if group.is_some() && !self.persistent {
            return Err(Fault::Denied);
        }
        let id = stamp.id;
        let committed = self.committed.checked_add(1).ok_or(Fault::TooLarge)?;
        let high = self.serial.max(id);
        if id == 0 || committed > high || self.index(id).is_some() {
            return Err(Fault::Expired);
        }
        let mut row = Entry {
            id,
            committed,
            data,
            origin,
            protected,
            seen: stamp.seen,
            created_ms: stamp.created_ms,
            favorite: false,
            group,
            applied,
        };
        row.data.validate()?;
        row.validate_metadata()?;
        if self.persistent && row.created_ms == 0 {
            return Err(Fault::Unavailable);
        }
        if let Some(peer) = self
            .rows
            .iter()
            .find(|e| e.protected == protected && e.data == row.data)
        {
            row.data = peer.data.clone();
        }
        let bytes = row.data.size();
        let now = now_ms();
        let pos = self.rows.partition_point(|e| e.id > id);
        if self.persistent {
            // An observation may have waited through suspension or a clock
            // change. A record purged on insertion is not a successful save.
            if row.created_ms > now || row.expired(now) {
                return Err(Fault::Expired);
            }
            // Reject before evicting anything or spending a serial.
            if self.size + bytes > PERSISTENT_BYTES {
                let mut charged = HashSet::new();
                let pinned = self.favorite_bytes(&mut charged);
                if pinned >= PERSISTENT_BYTES
                    || (pinned + bytes > PERSISTENT_BYTES && !charged.contains(&row.content_id()))
                {
                    return Err(Fault::TooLarge);
                }
            }
        } else {
            // Check single-item admission before evicting any previous record.
            if bytes > HISTORY_BYTES {
                return Err(Fault::TooLarge);
            }
            // Never evict a newer entry to make room for a stale slow image.
            if pos >= HISTORY_LIMIT
                || pos > 0
                    && self
                        .rows
                        .iter()
                        .take(pos)
                        .map(|e| e.data.size())
                        .sum::<usize>()
                        + bytes
                        > HISTORY_BYTES
            {
                return Err(Fault::Expired);
            }
            // The session-only budget is per observation, including repeats.
            while self.rows.len() >= HISTORY_LIMIT || self.size + bytes > HISTORY_BYTES {
                if let Some(old) = self.rows.pop_back() {
                    self.size -= old.data.size();
                } else {
                    return Err(Fault::TooLarge);
                }
            }
            self.size += bytes;
        }
        if pos > 0 && self.persistent {
            // Test retention before publishing a late insert. A rejected
            // observation must not spend a commit or prune unrelated rows.
            let mut candidate = self.clone();
            candidate.rows.insert(pos, Arc::new(row));
            candidate.prune(now);
            if candidate.get(id).is_none() {
                return Err(Fault::Expired);
            }
            *self = candidate;
        } else {
            self.rows.insert(pos, Arc::new(row));
            self.prune(now);
        }
        self.serial = high;
        self.committed = committed;
        Ok(id)
    }

    fn favorite_bytes(&self, charged: &mut HashSet<(bool, *const HistoryBody)>) -> usize {
        self.rows
            .iter()
            .filter(|e| e.favorite && charged.insert(e.content_id()))
            .map(|e| e.data.size())
            .sum()
    }

    pub fn prune(&mut self, now_ms: u64) -> bool {
        if !self.persistent {
            return false;
        }
        let before = self.rows.len();
        let mut charged = HashSet::with_capacity(before);
        let mut bytes = self.favorite_bytes(&mut charged);
        let mut remaining = PERSISTENT_LIMIT;
        self.rows.retain(|row| {
            if row.favorite {
                return true;
            }
            if remaining == 0 || row.expired(now_ms) {
                return false;
            }
            if charged.insert(row.content_id()) {
                if bytes + row.data.size() > PERSISTENT_BYTES {
                    remaining = 0;
                    return false;
                }
                bytes += row.data.size();
            }
            remaining -= 1;
            true
        });
        self.size = bytes;
        self.rows.len() != before
    }

    fn index(&self, id: u64) -> Option<usize> {
        self.rows.binary_search_by(|e| id.cmp(&e.id)).ok()
    }

    fn edit(&mut self, id: u64, now: u64) -> Result<&mut Entry, Fault> {
        if !self.persistent {
            return Err(Fault::Denied);
        }
        let index = self.index(id).ok_or(Fault::Expired)?;
        let row = &mut self.rows[index];
        if row.expired(now) {
            return Err(Fault::Expired);
        }
        Ok(Arc::make_mut(row))
    }

    pub fn set_favorite(&mut self, id: u64, on: bool) -> Result<(), Fault> {
        let now = now_ms();
        let row = self.edit(id, now)?;
        row.favorite = on;
        if !on {
            self.prune(now);
        }
        Ok(())
    }

    pub fn set_group(&mut self, id: u64, group: Option<String>) -> Result<(), Fault> {
        let group = group
            .as_deref()
            .map(group_name)
            .transpose()?
            .map(str::to_owned);
        self.edit(id, now_ms())?.group = group;
        Ok(())
    }

    pub fn remove(&mut self, id: u64) -> bool {
        let Some(index) = self.index(id) else {
            return false;
        };
        let removed = self.rows.remove(index).unwrap();
        if self.persistent {
            self.prune(now_ms());
        } else {
            self.size -= removed.data.size();
        }
        true
    }

    pub fn clear_unstarred(&mut self) {
        self.rows.retain(|e| e.favorite);
        if self.persistent {
            self.prune(now_ms());
        } else {
            self.size = 0;
        }
    }

    fn live(&self) -> impl Iterator<Item = &Arc<Entry>> {
        let now = self.persistent.then(now_ms);
        self.rows
            .iter()
            .filter(move |e| !now.is_some_and(|t| e.expired(t)))
    }

    // Observation order need not be wall-clock order. Consult this only
    // when a visible deadline has actually passed, not on every frame.
    pub(crate) fn next_expiry_after(&self, now: u64) -> Option<u64> {
        self.rows
            .iter()
            .filter_map(|row| row.expires_ms())
            .filter(|&at| at > now)
            .min()
    }

    pub fn count_after(&self, sequence: u64) -> usize {
        if sequence >= self.committed {
            return 0;
        }
        self.live().filter(|r| r.committed > sequence).count()
    }
    pub fn committed(&self) -> u64 {
        self.committed
    }

    pub fn newest(&self) -> u64 {
        self.serial
    }

    pub fn get(&self, id: u64) -> Option<&Arc<Entry>> {
        let i = self.index(id)?;
        self.rows
            .get(i)
            .filter(|e| !self.persistent || !e.expired(now_ms()))
    }

    pub fn snapshot(&self) -> Vec<Arc<Entry>> {
        self.live().cloned().collect()
    }

    /// Storage diffs must see rows whose deadline passed since the last commit.
    pub(crate) fn stored_rows(&self) -> Vec<Arc<Entry>> {
        self.rows.iter().cloned().collect()
    }

    /// Before publishing a database receipt, replace this write's sole
    /// resident payload with its verified, canonical storage reference.
    pub(crate) fn compact(&mut self, id: u64, content: Arc<HistoryBody>) -> Result<(), Fault> {
        let index = self.index(id).ok_or(Fault::Expired)?;
        let row = &mut self.rows[index];
        let HistoryBody::Stored(summary) = content.as_ref() else {
            return Err(Fault::Invalid);
        };
        if summary.protected != row.protected || row.size() != content.size() {
            return Err(Fault::Invalid);
        }
        Arc::make_mut(row).data = content;
        Ok(())
    }

    /// Directly constructed imports can contain a resident and a previously
    /// stored copy of identical data. Charge the canonical set once.
    pub(crate) fn recount_compacted(&mut self) {
        let mut charged = HashSet::with_capacity(self.rows.len());
        self.size = self
            .rows
            .iter()
            .filter(|row| charged.insert(row.content_id()))
            .map(|row| row.size())
            .sum();
    }

    pub fn len(&self) -> usize {
        self.live().count()
    }

    pub fn is_empty(&self) -> bool {
        self.live().next().is_none()
    }

    pub fn clear(&mut self) {
        self.rows.clear();
        self.size = 0;
    }
}

/// Press and release must resolve to the same ready output. Independent request
/// IDs (mouse, keyboard, accessibility) cannot spend a preview twice.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ViewKey {
    pub session: u64,
    pub revision: u64,
    pub entry: u64,
}
#[derive(Default)]
pub struct Selection {
    session: u64,
    revision: u64,
    entry: Option<u64>,
    consumed: bool,
}
impl Selection {
    pub fn begin(&mut self) {
        self.session += 1;
        self.select(None)
    }
    pub fn select(&mut self, entry: Option<u64>) {
        self.revision += 1;
        self.entry = entry;
        self.consumed = false;
    }
    pub fn entry(&self) -> Option<u64> {
        self.entry
    }
    pub fn ready(&self) -> Option<ViewKey> {
        if self.consumed {
            return None;
        }
        Some(ViewKey {
            session: self.session,
            revision: self.revision,
            entry: self.entry?,
        })
    }
    pub fn claim(&mut self, result: ViewKey) -> Result<(), Fault> {
        if self.ready() != Some(result) {
            return Err(Fault::Expired);
        }
        self.consumed = true;
        Ok(())
    }
}
