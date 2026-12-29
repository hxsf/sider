// Cliploom desktop extension. No application data goes into these counters.
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

static ISOLATED: AtomicBool = AtomicBool::new(false);
static BLOCKED_READS: AtomicUsize = AtomicUsize::new(0);
static BLOCKED_WRITES: AtomicUsize = AtomicUsize::new(0);
static SYSTEM_READS: AtomicUsize = AtomicUsize::new(0);
static SYSTEM_WRITES: AtomicUsize = AtomicUsize::new(0);
static RESETS: AtomicUsize = AtomicUsize::new(0);

/// Process-wide counters for CPUI only. They do not include explicit app adapters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IsolationStats {
    /// Attempts blocked before asking for clipboard contents.
    pub blocked_reads: usize,
    /// Attempts blocked before scheduling a copy or changing the field on cut.
    pub blocked_writes: usize,
    /// Requests that reached CPUI's native read boundary.
    pub system_reads: usize,
    /// Requests that reached CPUI's native write boundary.
    pub system_writes: usize,
    /// Private contexts reset during this process.
    pub resets: usize,
}

/// Permanently disable CPUI clipboard access and discard private UI state on hide.
///
/// Call before constructing any windows or offscreen contexts. This only controls
/// CPUI. It cannot prevent system services or other libraries from accessing the
/// clipboard, and the app must clear its own inputs on hide as well.
pub fn enable_input_isolation() {
    ISOLATED.store(true, Ordering::Release);
}

/// Counts since process start. Individual counters can advance during a snapshot.
pub fn isolation_stats() -> IsolationStats {
    IsolationStats {
        blocked_reads: BLOCKED_READS.load(Ordering::Relaxed),
        blocked_writes: BLOCKED_WRITES.load(Ordering::Relaxed),
        system_reads: SYSTEM_READS.load(Ordering::Relaxed),
        system_writes: SYSTEM_WRITES.load(Ordering::Relaxed),
        resets: RESETS.load(Ordering::Relaxed),
    }
}

pub(crate) fn enabled() -> bool {
    ISOLATED.load(Ordering::Acquire)
}

fn blocked(counter: &AtomicUsize) -> bool {
    if !enabled() {
        return false;
    }
    counter.fetch_add(1, Ordering::Relaxed);
    true
}

pub(crate) fn block_read() -> bool {
    blocked(&BLOCKED_READS)
}

pub(crate) fn block_write() -> bool {
    blocked(&BLOCKED_WRITES)
}

pub(crate) fn allow_system_read() -> bool {
    if block_read() {
        return false;
    }
    SYSTEM_READS.fetch_add(1, Ordering::Relaxed);
    true
}

pub(crate) fn allow_system_write() -> bool {
    if block_write() {
        return false;
    }
    SYSTEM_WRITES.fetch_add(1, Ordering::Relaxed);
    true
}

pub(crate) fn reset() {
    RESETS.fetch_add(1, Ordering::Relaxed);
}

// AppKit can bring a previous frame forward before an async Hide reaches the
// app. An isolated app with a reopen handler owns the full visibility change.
#[cfg(any(test, target_os = "macos"))]
pub(crate) fn standard_reopen(registered: bool, isolated: bool) -> bool {
    !registered || !isolated
}

#[cfg(test)]
#[test]
fn only_an_installed_isolated_handler_suppresses_appkit_reopen() {
    assert!(standard_reopen(false, false));
    assert!(standard_reopen(true, false));
    assert!(standard_reopen(false, true));
    assert!(!standard_reopen(true, true));
}
