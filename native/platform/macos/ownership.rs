//! An ambiguous write must neither authorize a paste nor feed a new copy
//! event into history. Only a matching generation plus marker confirms it.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ownership {
    #[default]
    External,
    Pending,
    Unconfirmed(u64),
    Confirmed(u64),
}

impl Ownership {
    pub(crate) fn observe(&mut self, generation: u64) -> Self {
        *self = match *self {
            // If changeCount was unavailable immediately after writing,
            // quarantine the first generation that can be observed.
            Self::Pending => Self::Unconfirmed(generation),
            Self::Confirmed(g) | Self::Unconfirmed(g) if g == generation => *self,
            _ => Self::External,
        };
        *self
    }
}

#[cfg(test)]
#[allow(unused_imports, reason = "the harness-free test omits libtest cases")]
mod tests {
    use super::Ownership::*;

    #[test]
    fn a_missing_marker_blocks_only_the_unverified_generation() {
        let mut state = Unconfirmed(11);
        assert_eq!(state.observe(11), Unconfirmed(11));
        assert_eq!(state.observe(11), Unconfirmed(11));
        assert_eq!(state.observe(12), External);
    }

    #[test]
    fn unobservable_write_is_never_promoted_to_a_receipt() {
        let mut state = Pending;
        assert_eq!(state.observe(91), Unconfirmed(91));
        assert_eq!(state.observe(92), External);
    }

    #[test]
    fn an_old_verified_generation_cannot_regain_ownership_after_wrap() {
        let mut state = Confirmed(8);
        assert_eq!(state.observe(8), Confirmed(8));
        assert_eq!(state.observe(9), External);
        assert_eq!(state.observe(8), External);
    }
}
