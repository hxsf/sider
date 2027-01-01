//! A thread-safe nudge for the coordinator. Payloads and ordering stay in
//! the queues. This handle never schedules, buffers or coalesces on its own.
use std::sync::Arc;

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
