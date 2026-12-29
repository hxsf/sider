//! The main thread owns focus transitions. A worker may only inspect or
//! revoke the same one-way latch. Kept free of AppKit for deterministic tests.
use std::cell::Cell;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Direct,
    Opening,
    Panel,
    Returning,
    VerifiedDirect,
    VerifiedReturn,
}

#[derive(Clone, Copy)]
pub(crate) enum Change {
    ToPanel,
    ToOriginal,
    Other,
}

#[derive(Clone)]
pub(crate) struct Latch(Arc<AtomicBool>);

impl Latch {
    pub(crate) fn active(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
    pub(crate) fn revoke(&self) {
        self.0.store(false, Ordering::Release);
    }
}

pub(crate) struct Guard {
    latch: Latch,
    phase: Cell<Phase>,
}

impl Guard {
    pub(crate) fn new(panel: bool) -> Self {
        Self {
            latch: Latch(Arc::new(AtomicBool::new(true))),
            phase: Cell::new(if panel { Phase::Opening } else { Phase::Direct }),
        }
    }

    pub(crate) fn latch(&self) -> Latch {
        self.latch.clone()
    }
    pub(crate) fn active(&self) -> bool {
        self.latch.active()
    }
    pub(crate) fn revoke(&self) {
        self.latch.revoke();
    }

    pub(crate) fn activate(&self, panel: bool, original: bool) {
        match self.phase.get() {
            Phase::Opening | Phase::Panel if panel => self.phase.set(Phase::Panel),
            Phase::Returning | Phase::VerifiedReturn if original => (),
            _ => self.revoke(),
        }
    }

    pub(crate) fn focus_change(&self, evidence: Change) {
        match (self.phase.get(), evidence) {
            (Phase::Opening | Phase::Panel, Change::ToPanel) => (),
            (Phase::Returning | Phase::VerifiedReturn, Change::ToOriginal) => (),
            _ => self.revoke(),
        }
    }

    pub(crate) fn begin_return(&self, panel_active: bool) -> bool {
        if !self.active()
            || !panel_active
            || !matches!(self.phase.get(), Phase::Opening | Phase::Panel)
        {
            self.revoke();
            return false;
        }
        self.phase.set(Phase::Returning);
        true
    }

    pub(crate) fn waiting_for_return(&self) -> bool {
        self.active() && self.phase.get() == Phase::Returning
    }

    // AppKit and AX can deliver the expected activation notifications after
    // a synchronous identity probe already observed the return. They do not
    // authorize a second transfer or excuse a different window or control.
    pub(crate) fn accepts_return_event(&self) -> bool {
        self.active() && matches!(self.phase.get(), Phase::Returning | Phase::VerifiedReturn)
    }

    pub(crate) fn verified(&self, same_window_and_control: bool) -> bool {
        let next = match self.phase.get() {
            Phase::Direct | Phase::VerifiedDirect if same_window_and_control => {
                Phase::VerifiedDirect
            }
            Phase::Returning | Phase::VerifiedReturn if same_window_and_control => {
                Phase::VerifiedReturn
            }
            _ => {
                self.revoke();
                return false;
            }
        };
        self.phase.set(next);
        self.active()
    }

    pub(crate) fn spend(&self) -> bool {
        matches!(
            self.phase.get(),
            Phase::VerifiedDirect | Phase::VerifiedReturn
        ) && self.latch.0.swap(false, Ordering::AcqRel)
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.revoke();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_needs_fresh_identity_verification() {
        let guard = Guard::new(false);
        assert!(!guard.spend());
        assert!(guard.verified(true));
        assert!(guard.spend());
        assert!(!guard.spend());
    }

    #[test]
    fn third_party_activation_during_return_is_terminal() {
        let guard = Guard::new(true);
        assert!(guard.begin_return(true));
        guard.activate(false, false);
        guard.activate(false, true);
        assert!(!guard.verified(true));
        assert!(!guard.spend());
    }

    #[test]
    fn panel_can_return_only_on_request_and_to_the_same_control() {
        let guard = Guard::new(true);
        guard.activate(true, false);
        guard.focus_change(Change::ToPanel);
        assert!(!guard.spend());
        assert!(guard.begin_return(true));
        assert!(guard.waiting_for_return());
        guard.activate(false, true);
        guard.focus_change(Change::ToOriginal);
        assert!(!guard.spend());
        assert!(guard.verified(true));
        assert!(!guard.waiting_for_return());
        assert!(guard.spend());
        assert!(!guard.spend());
    }

    #[test]
    fn delayed_original_activation_is_only_allowed_for_a_verified_panel_return() {
        let panel = Guard::new(true);
        assert!(panel.begin_return(true));
        assert!(panel.verified(true));
        assert!(panel.accepts_return_event());
        panel.activate(false, true);
        panel.focus_change(Change::ToOriginal);
        assert!(panel.spend());
        assert!(!panel.spend());
        let direct = Guard::new(false);
        assert!(direct.verified(true));
        assert!(!direct.accepts_return_event());
        direct.activate(false, true);
        assert!(!direct.spend());
    }

    #[test]
    fn different_control_while_returning_is_terminal_even_after_a_switch_back() {
        let guard = Guard::new(true);
        guard.activate(true, false);
        assert!(guard.begin_return(true));
        guard.focus_change(Change::Other);
        guard.focus_change(Change::ToOriginal);
        assert!(!guard.verified(true));
        assert!(!guard.spend());
    }

    #[test]
    fn same_app_different_window_cannot_revive_by_switching_back() {
        for panel in [true, false] {
            let guard = Guard::new(panel);
            if panel {
                guard.activate(true, false);
                assert!(guard.begin_return(true));
            }
            assert!(!guard.verified(false));
            assert!(!guard.verified(true));
            assert!(!guard.spend());
        }
    }

    #[test]
    fn external_activation_is_terminal_even_if_it_was_the_old_target() {
        for is_original in [true, false] {
            let guard = Guard::new(true);
            guard.activate(true, false);
            guard.activate(false, is_original);
            guard.activate(true, false);
            assert!(!guard.begin_return(true));
            assert!(!guard.spend());
        }
    }

    #[test]
    fn direct_cannot_claim_the_panel_exception() {
        let guard = Guard::new(false);
        assert!(guard.verified(true));
        guard.activate(true, false);
        assert!(!guard.begin_return(true));
        assert!(!guard.verified(true));
        assert!(!guard.spend());
    }

    #[test]
    fn late_ax_change_revokes_previously_verified_target() {
        for panel in [true, false] {
            let guard = Guard::new(panel);
            if panel {
                assert!(guard.begin_return(true));
            }
            assert!(guard.verified(true));
            guard.focus_change(Change::Other);
            assert!(!guard.spend());
        }
    }

    #[test]
    fn worker_revocation_and_ui_drop_latch_both_ways() {
        let guard = Guard::new(false);
        let worker = guard.latch();
        assert!(worker.active());
        worker.revoke();
        assert!(!guard.verified(true));
        assert!(!guard.spend());
        let new = Guard::new(false);
        let token = new.latch();
        drop(new);
        assert!(!token.active());
        assert!(!worker.active());
    }
}
