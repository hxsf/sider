//! Restore a paused masked library without persisting a literal, matching it
//! against an old secret or discarding favorites. Old bodies never change.
use super::*;

pub(super) struct Pending {
    token: u64,
    scope: u64,
    lease: Lease,
    mask: String,
}

impl<H: Host> Session<H> {
    pub fn checking_mask(&self) -> bool {
        self.mask_check.is_some()
    }

    // Only restoring or explicitly disabling a mask qualifies. Changes to
    // source eligibility retain the existing separate clear-history flow.
    pub fn preserves_masked_history(&self, next: &Policy) -> bool {
        self.is_saved()
            && matches!(self.recording, Recording::Paused | Recording::Stopped)
            && (self.mask_reset_required || self.policy.mask.is_some())
            && next.strict == self.policy.strict
            && next.excluded == self.policy.excluded
            && next.images == self.policy.images
    }

    pub(super) fn cancel_mask_check(&mut self) {
        if self.mask_check.take().is_some() {
            self.workers.cancel_search();
            self.reads.cancel_scan();
        }
    }

    pub(super) fn review_mask(&mut self, mask: Option<String>) {
        if !self.visible
            || self.screen != Screen::Settings
            || self.demo
            || self.busy()
            || self.is_saving()
            || self.workers.events.pending_panel_close()
        {
            return;
        }
        let Some(mask) = mask else {
            // Explicit opt-out only. Historical substitutions stay irreversible.
            self.keep_masked_history(None);
            return;
        };
        if mask.is_empty() || mask.chars().count() > 128 {
            self.message = Some("请填写 1 到 128 个字符的遮盖词");
            return;
        }
        self.discard_simulation();
        let lease = self.epoch().lease();
        let token = self.start_scan(mask.clone(), self.history.stored_rows(), true);
        self.mask_check = Some(Pending {
            token,
            scope: self.scope,
            lease,
            mask,
        });
        self.message = Some("正在核对历史与收藏…");
        self.wake();
    }

    pub(super) fn finish_mask_check(&mut self, token: u64, compatible: bool) {
        if !self.mask_check.as_ref().is_some_and(|p| p.token == token) {
            return;
        }
        let p = self.mask_check.take().unwrap();
        if p.scope != self.scope
            || self.screen != Screen::Settings
            || !self.visible
            || self.locked
            || self.quit
            || self.demo
            || !p.lease.valid()
            || !self.preserves_masked_history(&self.policy)
            || self.workers.events.pending_panel_close()
        {
            return;
        }
        if !compatible {
            self.message = Some("已有记录与此遮盖词不兼容，未作更改。可换词或先清理相应记录。");
            self.wake();
            return;
        }
        self.keep_masked_history(Some(p.mask));
    }

    fn keep_masked_history(&mut self, mask: Option<String>) {
        self.retire_feedback();
        self.invalidate();
        self.policy.mask = mask;
        self.mask_reset_required = false;
        self.persist_controls(false);
        if self.library_blocked() {
            return;
        }
        self.resume_monitor();
        self.open(Invocation::default());
        self.message = Some(if self.recording == Recording::Stopped {
            "已保留历史和收藏 · 仍为全部停止"
        } else {
            "已保留历史和收藏 · 点「继续记录」后才开始记录"
        });
        self.wake();
    }
}
