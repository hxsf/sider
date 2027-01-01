//! One explicit read while collection is paused. The text reader is shared
//! with direct input, but no submission, rule job or history event is created.
use super::*;

pub(super) struct Pending {
    pub(super) id: u64,
    generation: u64,
    scope: u64,
    deadline: Instant,
    lease: Lease,
    // Dropping this single owner revokes the worker's weak permission even
    // when the view closes without changing the recording period.
    _active: Arc<()>,
}

impl<H: Host> Session<H> {
    pub fn can_use_once(&self) -> bool {
        self.visible
            && self.screen == Screen::Cards
            && !self.archive
            && !self.locked
            && !self.quit
            && !self.demo
            && self.recording == Recording::Paused
            && !self.busy()
            && !self.storage_busy()
            && !self.is_saving()
            && !self.searching()
            && !self.editing_copy()
            && !self.mask_reset_required
            && self.has_platform()
            && self.capture_issue.is_none()
            && self.epoch().pause_reason().is_none()
            && !self.workers.events.pending_panel_close()
    }

    pub fn request_once(&mut self) -> Result<(), Fault> {
        if !self.can_use_once() {
            return Err(Fault::Denied);
        }
        let lease = self.epoch().lease();
        let generation = self
            .host
            .as_ref()
            .and_then(Host::current_generation)
            .ok_or(Fault::Unavailable)?;
        if !lease.valid() || !self.can_use_once() {
            return Err(Fault::Expired);
        }
        self.release_target();
        self.selected.select(None);
        self.visible_serial = self.serial();
        self.anchor = None;
        self.empty_destination = false;
        self.deferred_destination = None;
        let id = self.serial();
        let started = Instant::now();
        let active = Arc::new(());
        let view = Arc::downgrade(&active);
        let permit = lease.permit(started + IO_LIMIT);
        let inbox = self.workers.events.clone();
        self.workers.read(ReadCommand::DirectInput(
            id,
            generation,
            self.policy.clone(),
            Arc::new(move || view.strong_count() != 0 && permit() && !inbox.pending_panel_close()),
        ))?;
        self.once = Some(Pending {
            id,
            generation,
            scope: self.scope,
            lease,
            deadline: self.clock.at(started) + IO_LIMIT,
            _active: active,
        });
        self.workers.pace(true);
        self.message = Some("仅读取这一次 · Esc 取消");
        self.wake();
        Ok(())
    }

    pub(super) fn cancel_once(&mut self) {
        if self.once.take().is_some() {
            self.workers.pace(false);
        }
    }

    pub(super) fn expire_once(&mut self) {
        if let Some(p) = &self.once
            && (self.clock.now() >= p.deadline || !p.lease.valid())
        {
            self.cancel_once();
            self.message = Some("本次读取已结束 · 没有新增记录");
        }
    }

    pub(super) fn finish_once(&mut self, snapshot: Result<Snapshot, Fault>) {
        self.expire_once();
        let Some(p) = self.once.take() else { return };
        self.workers.pace(false);
        if p.scope != self.scope || !self.can_use_once() || !p.lease.valid() {
            return;
        }
        let snapshot = match snapshot {
            Ok(snapshot) => snapshot,
            Err(e) => {
                self.message = Some(e.message());
                return;
            }
        };
        let current = self.host.as_ref().and_then(Host::current_generation);
        if current != Some(p.generation) {
            self.message = Some("剪贴板已变化 · 请重新选择是否读取");
            return;
        }
        if !self.can_use_once() || !p.lease.valid() || self.clock.now() >= p.deadline {
            self.message = Some(Fault::Expired.message());
            return;
        }
        self.anchor = current;
        self.preview_once(snapshot);
    }
}
