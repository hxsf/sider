//! Policy, bounded volatile history and single-use operation identity.
//! No CPUI objects, system handles or IO in this module.
use crate::platform::{FORMAT_LIMIT, Fault, Meta, Origin, Payload, Permit};
use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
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

/// Unknown is not a positive match. An inferred deny is still sufficient to refuse.
#[derive(Default, Clone, PartialEq, Eq)]
pub struct Policy {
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
        if let Origin::Verified(name) | Origin::Inferred(name) = &meta.origin {
            let norm = name.to_lowercase();
            if self
                .excluded
                .iter()
                .any(|p| !p.trim().is_empty() && norm.contains(&p.trim().to_lowercase()))
            {
                return Err(Fault::Denied);
            }
        }
        if !meta.text {
            return Err(Fault::Unsupported);
        }
        Ok(())
    }

    pub fn protect(&self, mut data: Payload) -> Result<Payload, Fault> {
        if data.text.len() > FORMAT_LIMIT
            || data.html.as_ref().is_some_and(|s| s.len() > FORMAT_LIMIT)
        {
            return Err(Fault::TooLarge);
        }
        if data.text.is_empty()
            || data.text.contains('\0')
            || data.html.as_ref().is_some_and(|s| s.contains('\0'))
        {
            return Err(Fault::Invalid);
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
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            html: None,
        }
    }
    pub fn size(&self) -> usize {
        self.text.len() + self.html.as_ref().map_or(0, String::len)
    }
}

/// Each row refers to a specific observation. Never look up the same visible index
/// after an insertion, deletion or a filter change.
pub struct Entry {
    pub id: u64,
    pub data: Arc<Payload>,
    pub origin: Origin,
    pub seen: Instant,
    pub protected: bool,
}
#[derive(Default)]
pub struct History {
    rows: VecDeque<Arc<Entry>>,
    size: usize,
    serial: u64,
}
impl History {
    pub fn insert(&mut self, data: Payload, origin: Origin, protected: bool) -> Result<u64, Fault> {
        let bytes = data.size();
        if bytes > HISTORY_BYTES {
            return Err(Fault::TooLarge);
        }
        while self.rows.len() >= HISTORY_LIMIT || self.size + bytes > HISTORY_BYTES {
            if let Some(old) = self.rows.pop_back() {
                self.size -= old.data.size();
            } else {
                break;
            }
        }
        self.serial += 1;
        self.rows.push_front(Arc::new(Entry {
            id: self.serial,
            data: Arc::new(data),
            origin,
            protected,
            seen: Instant::now(),
        }));
        self.size += bytes;
        Ok(self.serial)
    }
    pub fn count_after(&self, id: u64) -> usize {
        self.rows.iter().take_while(|r| r.id > id).count()
    }
    pub fn newest(&self) -> u64 {
        self.serial
    }
    pub fn get(&self, id: u64) -> Option<&Arc<Entry>> {
        self.rows.iter().find(|r| r.id == id)
    }
    pub fn snapshot(&self) -> Vec<Arc<Entry>> {
        self.rows.iter().cloned().collect()
    }
    pub fn len(&self) -> usize {
        self.rows.len()
    }
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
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
