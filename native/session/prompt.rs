//! A paused direct shortcut opens this question only. The token binds
//! the original target, clipboard generation and policy before any body is
//! requested. Approval can be consumed once, never carried across a reopen.
use super::*;

pub(super) struct Request {
    token: u64,
    scope: u64,
    target: Target,
    generation: u64,
    lease: Lease,
    deadline: Instant,
}

impl<H: Host> Session<H> {
    pub fn can_configure_direct(&self) -> bool {
        !self.locked
            && !self.quit
            && !self.demo
            && !self.storage_busy()
            && (self.recording == Recording::On
                || self.recording == Recording::Paused
                    && self.capture_issue.is_none()
                    && self.epoch().pause_reason().is_none()
                    && !self.mask_reset_required)
    }

    fn allow_question(&self) -> bool {
        !self.locked
            && !self.quit
            && !self.demo
            && !self.busy()
            && self.recording == Recording::Paused
            && !self.is_saving()
            && !self.storage_busy()
            && !self.updating_templates()
            && !self.updating_rules()
            && self.capture_issue.is_none()
            && self.epoch().pause_reason().is_none()
            && !self.mask_reset_required
            && self.send_enabled
            && self.can_send()
            && !self.workers.events.pending_panel_close()
    }

    /// Independent of the highlighted history card, including an image or
    /// an empty list. This consent is solely for the current system item.
    pub fn can_ask_direct_once(&self) -> bool {
        self.can_use_once()
            && self.target.is_some()
            && self.anchor.is_some()
            && self.allow_question()
    }
    pub fn ask_direct_once(&mut self) -> Result<(), Fault> {
        if !self.can_ask_direct_once() {
            return Err(Fault::Denied);
        }
        self.start_question(Invocation {
            generation: self.anchor,
            target: self.target.clone(),
        })
    }
    pub(super) fn paused_hotkey(&mut self, inv: Invocation) -> Result<(), Fault> {
        if self.direct_key.is_none() || self.visible {
            return Err(Fault::Denied);
        }
        self.start_question(inv)
    }
    fn start_question(&mut self, inv: Invocation) -> Result<(), Fault> {
        if !self.allow_question() {
            return Err(Fault::Denied);
        }
        let lease = self.epoch().lease();
        let target = inv.target.ok_or(Fault::NoTarget)?;
        let generation = inv.generation.ok_or(Fault::Unavailable)?;
        if self.host.as_ref().and_then(Host::current_generation) != Some(generation) {
            return Err(Fault::Changed);
        }
        self.take_over_board(Some(generation));
        self.dismiss_notice();
        self.reset_view();
        self.reset_filter();
        self.anchor = Some(generation);
        self.target = Some(target.clone());
        self.screen = Screen::ConfirmOnce;
        self.visible = true;
        self.prompt = Some(Request {
            token: self.serial(),
            scope: self.scope,
            target,
            generation,
            lease,
            deadline: self.clock.now() + Duration::from_secs(30),
        });
        self.wake();
        Ok(())
    }

    /// Presentation may read only the change token. Never revive this
    /// question if access or the original context is lost.
    pub fn direct_once_prompt(&mut self) -> Option<u64> {
        self.expire_prompt();
        let p = self.prompt.as_ref()?;
        let id = p.token;
        if self.visible
            && self.screen == Screen::ConfirmOnce
            && self.scope == p.scope
            && self.target.as_ref() == Some(&p.target)
            && self.anchor == Some(p.generation)
            && self.allow_question()
            && self.host.as_ref().and_then(Host::current_generation) == Some(p.generation)
            && p.lease.valid()
            && self.clock.now() < p.deadline
        {
            return Some(id);
        }
        self.retire_prompt();
        None
    }

    // A queued callback and the next paint may arrive in either order.
    // Expiry alone never requires another platform generation probe.
    pub(super) fn expire_prompt(&mut self) {
        if self
            .prompt
            .as_ref()
            .is_some_and(|p| !p.lease.valid() || self.clock.now() >= p.deadline)
        {
            self.retire_prompt();
        }
    }

    fn retire_prompt(&mut self) {
        self.prompt = None;
        self.anchor = None;
        self.forget();
        self.message = Some("这次确认已失效 · 请回到目标窗口重新唤出");
    }

    pub fn confirm_direct_once(&mut self, token: u64) -> Result<(), Fault> {
        if self.direct_once_prompt() != Some(token) {
            return Err(Fault::Expired);
        }
        let p = self.prompt.take().ok_or(Fault::Expired)?;
        let mut ticket = Ticket::new(
            self.serial(),
            Intent::Direct,
            Some(p.target),
            p.generation,
            p.lease,
        )?;
        // A held key, delayed return or worker receipt must not buy a fresh
        // three seconds beyond the original one-use confirmation window.
        ticket.deadline = ticket.deadline.min(p.deadline);
        self.operation = Some(Operation {
            ticket,
            step: Step::AwaitOnceRelease,
            source: None,
            reusable: None,
            detached: false,
        });
        self.message = Some("松开按键后返回原窗口 · Esc 取消");
        self.workers.pace(true);
        self.advance();
        Ok(())
    }
}
