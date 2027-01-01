//! Coordinator deadlines only. Native permits, worker timeouts and the pump
//! budget use real monotonic time. A fixed instant belongs to one unit test
//! session and is never compiled into the application.
use std::time::Instant;

#[derive(Default)]
pub(super) struct Clock {
    #[cfg(test)]
    fixed: Option<Instant>,
}

impl Clock {
    pub(super) fn now(&self) -> Instant {
        self.at(Instant::now())
    }

    /// A request can start the UI wait and an independent platform permit
    /// from the same sample without substituting the latter's clock.
    pub(super) fn at(&self, sample: Instant) -> Instant {
        #[cfg(test)]
        if let Some(now) = self.fixed {
            return now;
        }
        sample
    }

    #[cfg(test)]
    pub(super) fn set(&mut self, now: Instant) {
        assert!(self.fixed.is_none_or(|previous| previous <= now));
        self.fixed = Some(now);
    }
}

#[cfg(test)]
mod tests;
