//! One ordered, bounded lane for real approved events. A search or a form
//! redraw may supersede a preview, never a pending history observation.
use super::{
    Hook,
    execute::{Environment, Input, Outcome},
};
use crate::{
    model::Lease,
    platform::{Origin, Payload},
};
use std::{sync::Arc, time::Instant};

pub(crate) enum Purpose {
    Capture {
        generation: u64,
        protected: bool,
        deadline: Instant,
    },
    Save {
        request: u64,
        parent: Option<u64>,
        protected: bool,
        expires: Option<u64>,
    },
    Direct {
        id: u64,
        complete: bool,
        protected: bool,
    },
}
pub(crate) struct Job {
    pub lease: Lease,
    pub env: Environment,
    pub input: Input,
    pub purpose: Purpose,
}
pub struct Processed {
    pub(crate) lease: Lease,
    pub(crate) purpose: Purpose,
    pub(crate) origin: Origin,
    pub(crate) original: Option<Arc<Payload>>,
    pub(crate) outcome: Outcome,
}
impl Job {
    pub fn process(self) -> Option<Processed> {
        let hook = match self.purpose {
            Purpose::Capture { .. } => Hook::Copy,
            Purpose::Save { .. } => Hook::Block,
            Purpose::Direct { .. } => Hook::Paste,
        };
        if !self.lease.valid() {
            return None;
        }
        let outcome = self
            .env
            .run(hook, &self.input, None, || self.lease.valid())?;
        Some(Processed {
            lease: self.lease,
            purpose: self.purpose,
            origin: self.input.source,
            original: (hook == Hook::Paste).then_some(self.input.data),
            outcome,
        })
    }
}
