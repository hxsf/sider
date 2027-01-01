//! A thread-safe nudge for the coordinator. Payloads and ordering stay in
//! the queues. This handle never schedules, buffers or coalesces on its own.
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::TryRecvError,
};

#[derive(Clone)]
pub struct Wake(pub(crate) Arc<dyn Fn() + Send + Sync>);

impl Wake {
    pub fn new(callback: impl Fn() + Send + Sync + 'static) -> Self {
        Self(Arc::new(callback))
    }

    pub fn wake(&self) {
        (self.0)()
    }
}

/// One outstanding notification per ordinary result queue. Producers only
/// call posted after a successful send. The single consumer drains to Empty
/// or schedules another pass when it yields. Payloads stay in the channel.
#[derive(Clone, Default)]
pub(crate) struct QueueSignal(Arc<AtomicBool>);

impl QueueSignal {
    pub(crate) fn posted(&self, wake: &Wake) {
        if !self.0.swap(true, Ordering::AcqRel) {
            wake.wake();
        }
    }

    pub(crate) fn try_recv<T>(
        &self,
        mut receive: impl FnMut() -> Result<T, TryRecvError>,
    ) -> Result<T, TryRecvError> {
        match receive() {
            // A producer publishing before the exchange may have seen an
            // outstanding wake and omitted its own. Acquire that publication
            // and check once more. A later producer will post a fresh wake.
            Err(TryRecvError::Empty) if self.0.swap(false, Ordering::AcqRel) => receive(),
            other => other,
        }
    }
}

#[cfg(test)]
mod tests;
