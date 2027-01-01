//! Admission for one session. Count pending work, not control events, UI
//! receipts or a retained history/cache. The receipt keeps its body's charge
//! until delivery. Cancellation never frees a worker's input prematurely.
use crate::{picture::IMAGE_BYTES, platform::FORMAT_LIMIT, wake::Wake};
use std::sync::{Arc, Mutex};

pub(super) const READ: usize = 4;
pub(super) const WRITE: usize = 1;
pub(super) const LATEST: usize = 1;
pub(super) const RULES: usize = 3;
pub(super) const CHECK: usize = 1;
pub(crate) const RENDER: usize = 8;
const FIXED: usize = READ + WRITE + LATEST + RULES + CHECK + super::ICON_QUEUE;
const SHARED: usize = 32 - FIXED;
const MIB: usize = 1024 * 1024;

// One system read at a time (temporary buffer + owned bytes); one decoder
// at a time. Allow 20 MiB for decoder scratch beyond the charged output:
// TIFF has a CFData copy and up to two additional 960² RGBA buffers. PNG
// streams even Adam7 and has a 6 MiB decoder limit. Fixed icon slots retain
// small 64² RGBA outputs. These are admission estimates, not an RSS limit.
const AVAILABLE: usize = 96 * MIB - 2 * IMAGE_BYTES - 20 * MIB - MIB;
// SaveCopy is plain text only. Even superseded reads can occupy their
// slots until the storage owner replies. Leave one full copy available.
const BACKGROUND: usize = AVAILABLE - FORMAT_LIMIT;
pub(crate) const THUMB: usize = 320 * 320 * 4;
pub(crate) const LARGE: usize = 960 * 960 * 4;

#[derive(Clone, Copy)]
pub(crate) enum Task {
    // Their command queue slots are already counted in FIXED.
    Sample,
    Rule,
    Foreground,
    // Ordinary database requests and renders share the remaining slots.
    Capture,
    Edit,
    Read,
    Thumbnail,
    Render,
    Selection,
}

#[derive(Default)]
struct InUse {
    jobs: usize,
    renders: usize,
    bytes: usize,
    waiting: bool,
}

#[derive(Clone, Default)]
pub(crate) struct Budget {
    usage: Arc<Mutex<InUse>>,
    wake: Option<Wake>,
}

pub(crate) struct Charge {
    owner: Budget,
    jobs: usize,
    renders: usize,
    bytes: usize,
}

impl Budget {
    pub(super) fn new(wake: Wake) -> Self {
        Self {
            wake: Some(wake),
            ..Self::default()
        }
    }

    pub(crate) fn claim(&self, kind: Task, bytes: usize) -> Option<Charge> {
        use Task::*;
        let jobs = usize::from(!matches!(kind, Sample | Rule | Foreground));
        let renders = usize::from(matches!(kind, Thumbnail | Render | Selection));
        // A speculative SQL thumbnail includes its eventual render slot.
        // Handoff runs serially on the UI thread and is never re-read just
        // because the decode queue is full. Keep room for an explicit read.
        let (job_limit, byte_limit) = match kind {
            // Keep small copying responsive even with a large thumbnail
            // pending. Preserve an entire encoded-to-render handoff.
            Sample if bytes <= 2 * FORMAT_LIMIT => (SHARED, BACKGROUND - IMAGE_BYTES - THUMB),
            Thumbnail | Sample => (SHARED - 3, BACKGROUND - 2 * IMAGE_BYTES),
            Capture | Rule => (SHARED - 2, AVAILABLE - IMAGE_BYTES),
            Read | Selection => (SHARED - 1, BACKGROUND),
            // Render replaces an existing thumbnail reservation on the
            // same UI turn, even if another explicit operation is pending.
            Render | Edit | Foreground => (SHARED, AVAILABLE),
        };
        let mut s = self.usage.lock().unwrap();
        if s.jobs + jobs > job_limit
            || s.renders + renders > RENDER - usize::from(matches!(kind, Thumbnail))
            || bytes > byte_limit.saturating_sub(s.bytes)
        {
            if matches!(kind, Read | Thumbnail | Render | Selection) {
                s.waiting = true;
            }
            return None;
        }
        s.jobs += jobs;
        s.renders += renders;
        s.bytes += bytes;
        Some(Charge {
            owner: self.clone(),
            jobs,
            renders,
            bytes,
        })
    }
}

impl Drop for Charge {
    fn drop(&mut self) {
        let should_wake = {
            let mut s = self.owner.usage.lock().unwrap();
            s.jobs -= self.jobs;
            s.renders -= self.renders;
            s.bytes -= self.bytes;
            std::mem::take(&mut s.waiting)
        };
        if should_wake && let Some(wake) = &self.owner.wake {
            wake.wake();
        }
    }
}

#[cfg(test)]
impl Budget {
    pub(crate) fn levels(&self) -> (usize, usize, usize) {
        let state = self.usage.lock().unwrap();
        (state.jobs, state.renders, state.bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn full_input_and_explicit_output_fit_but_prefetch_waits_for_release() {
        let wakes = Arc::new(AtomicUsize::new(0));
        let seen = wakes.clone();
        let budget = Budget::new(Wake::new(move || {
            seen.fetch_add(1, Ordering::Relaxed);
        }));
        let input = budget
            .claim(Task::Thumbnail, 2 * IMAGE_BYTES + THUMB)
            .unwrap();
        assert!(
            budget
                .claim(Task::Thumbnail, 2 * IMAGE_BYTES + THUMB)
                .is_none()
        );
        let text = budget.claim(Task::Sample, 4 * MIB).unwrap();
        let output = budget.claim(Task::Foreground, IMAGE_BYTES).unwrap();
        let (_, _, used) = budget.levels();
        let rest = budget.claim(Task::Read, BACKGROUND - used).unwrap();
        assert!(budget.claim(Task::Read, 1).is_none());
        let manual = budget.claim(Task::Edit, FORMAT_LIMIT).unwrap();
        assert_eq!(budget.levels().2, AVAILABLE);
        assert!(budget.claim(Task::Selection, 1).is_none());
        assert_eq!(wakes.load(Ordering::Relaxed), 0);
        drop((input, text, output, rest, manual));
        assert_eq!(wakes.load(Ordering::Relaxed), 1);
        assert_eq!(budget.levels(), (0, 0, 0));
    }

    #[test]
    fn render_handoff_replaces_an_sql_job_and_leaves_room_for_selection_and_edits() {
        let budget = Budget::default();
        let mut pending: Vec<_> = (0..RENDER - 1)
            .map(|_| budget.claim(Task::Thumbnail, 200 + THUMB).unwrap())
            .collect();
        assert!(budget.claim(Task::Thumbnail, 1).is_none());
        let selected = budget.claim(Task::Selection, IMAGE_BYTES + LARGE).unwrap();
        drop(pending.pop());
        pending.push(budget.claim(Task::Render, 100 + THUMB).unwrap());
        assert_eq!(budget.levels().1, RENDER);
        let mut edits = Vec::new();
        while let Some(job) = budget.claim(Task::Edit, 0) {
            edits.push(job);
        }
        assert_eq!(budget.levels().0 + FIXED, 32);
        assert!(budget.claim(Task::Capture, 0).is_none());
        assert!(budget.claim(Task::Foreground, IMAGE_BYTES).is_some());
        drop((selected, pending, edits));
        assert_eq!(budget.levels(), (0, 0, 0));
    }
}
