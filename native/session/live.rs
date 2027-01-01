//! The evaluator returns candidates only. History is authoritative after the
//! storage receipt. The system candidate is optional, single-use and never sent.
use super::*;
use crate::{
    rules::{
        Hook, Processed, SaveOptions,
        execute::Input,
        live::{Job, Purpose},
    },
    storage::{Command, Edit},
};
use std::sync::atomic::AtomicBool;

#[derive(Default)]
pub(super) struct Live {
    checking: Option<(u64, Lease)>,
    pending: Option<Rewrite>,
    next_observation: u64,
    observations: std::collections::HashMap<u64, usize>,
    user_generation: Option<u64>,
    ongoing: Option<InFlight>,
    note: Option<&'static str>,
    // Only an acknowledged capture owns this notice. Identical content and
    // the last completed insert (possibly a delayed image) are not its ID.
    pub(super) saved_notice: Option<u64>,
}
struct InFlight {
    id: u64,
    grant: Arc<AtomicBool>,
    // A newer observation can retire the notice even after the writer
    // crossed its irreversible boundary. Still collect its final status.
    notice: Option<Lease>,
}
struct Rewrite {
    generation: u64,
    data: Arc<Payload>,
    deadline: Instant,
    lease: Lease,
}
fn owned(data: Arc<Payload>) -> Payload {
    Arc::unwrap_or_clone(data)
}

impl<H: Host> Session<H> {
    pub fn rule_note(&self) -> Option<&'static str> {
        self.live.note
    }
    pub(super) fn handles_rewrite(&self, id: u64) -> bool {
        self.live.ongoing.as_ref().is_some_and(|o| o.id == id)
    }
    pub(super) fn cancel_rewrite(&mut self) {
        self.live.pending = None;
        if let Some(write) = &self.live.ongoing {
            write.grant.store(false, Ordering::Release);
        }
    }
    pub(super) fn retire_capture_notice(&mut self) {
        self.live.note = None;
        self.live.saved_notice = None;
        if let Some(write) = &mut self.live.ongoing {
            write.notice = None;
        }
    }
    pub(super) fn capture_refused(&mut self, fault: Fault) {
        self.clear_capture_marker();
        self.retire_capture_notice();
        self.capture_issue = Some(fault);
        self.live.note = Some(crate::storage::Error::Refused(fault).message());
    }
    pub(super) fn take_over_board(&mut self, generation: Option<u64>) {
        self.cancel_rewrite();
        if self.writeback_enabled() {
            self.live.user_generation = generation
                .or_else(|| self.host.as_ref().and_then(Host::current_generation))
                .or(self.local.capture);
        }
    }
    pub(super) fn stop_active_rules(&mut self) {
        self.cancel_rewrite();
        self.live.checking = None;
        self.live.observations.clear();
        self.retire_capture_notice();
    }
    pub(super) fn checking_manual(&self) -> bool {
        self.live
            .checking
            .as_ref()
            .is_some_and(|(_, lease)| lease.valid())
    }
    pub(super) fn has_paste_rules(&self) -> bool {
        !self.rules().paused
            && self
                .rules()
                .entries
                .iter()
                .any(|r| r.enabled && r.published().is_some_and(|s| s.hook == Hook::Paste))
    }

    pub(super) fn rewrite_in_flight(&self) -> bool {
        self.live.ongoing.is_some()
    }

    pub(super) fn reserve_entry(&mut self) -> Result<RecordStamp, Fault> {
        let id = self
            .live
            .next_observation
            .max(self.history.newest())
            .checked_add(1)
            .filter(|&v| v <= i64::MAX as u64)
            .ok_or(Fault::TooLarge)?;
        self.live.next_observation = id;
        Ok(RecordStamp::new(id))
    }

    pub(super) fn observed_copy(&mut self, generation: u64, snap: Snapshot) {
        self.local.capture = Some(generation);
        self.retire_capture_notice();
        let stamp = match self.reserve_entry() {
            Ok(s) => s,
            Err(f) => {
                self.capture_issue = Some(f);
                return;
            }
        };
        let image = snap.data.image.is_some();
        if image || !self.rules().entries.is_empty() {
            let mut env = self.environment();
            if image
                || env.enabled(Hook::Copy)
                || env.enabled(Hook::Save)
                || env.enabled(Hook::Block)
            {
                let size = snap.data.size();
                if !self.is_saved() && size > HISTORY_BYTES {
                    self.capture_issue = Some(Fault::TooLarge);
                    self.live.note = Some("图片超过本次记录的 8 MiB 上限，已跳过");
                    return;
                }
                // Leave one full text + HTML snapshot available while a
                // picture is waiting for the shared decoder.
                let limit = 24 * 1024 * 1024 - if image { 2 * FORMAT_LIMIT } else { 0 };
                if self.live.observations.values().sum::<usize>() + size > limit {
                    self.capture_issue = Some(Fault::Busy);
                    self.live.note = Some("已有大图待处理，已跳过本条");
                    return;
                }
                let Ok(lease) = self.monitored_lease() else {
                    return;
                };
                env.date = crate::template::local_date();
                let input = Input {
                    data: Arc::new(snap.data),
                    source: snap.origin,
                    target: None,
                    answers: vec![],
                };
                let purpose = Purpose::Capture {
                    stamp,
                    generation,
                    protected: snap.protected,
                    deadline: Instant::now() + OP_LIMIT,
                };
                if self
                    .workers
                    .process(Job {
                        lease,
                        env,
                        input,
                        purpose,
                    })
                    .is_err()
                {
                    self.capture_issue = Some(Fault::Busy);
                    self.live.note = Some("处理繁忙，这一条未保存");
                } else {
                    self.live.observations.insert(stamp.id, size);
                }
                return;
            }
        }
        self.commit_capture(stamp, generation, snap, vec![], SaveOptions::default());
    }

    fn commit_capture(
        &mut self,
        stamp: RecordStamp,
        g: u64,
        snap: Snapshot,
        applied: Vec<crate::rules::Pin>,
        save: SaveOptions,
    ) {
        if self.is_saved() {
            self.persist_capture(stamp, g, snap, applied, save);
            return;
        }
        match self
            .history
            .record_at(stamp, snap.data, snap.origin, snap.protected, applied)
        {
            Ok(id) => {
                self.on_saved(id);
                if self.local.capture == Some(g) {
                    self.latest = Some((g, id));
                    self.live.saved_notice = self.live.note.map(|_| id);
                }
            }
            Err(e) if self.local.capture == Some(g) => self.capture_issue = Some(e),
            Err(_) => (),
        }
        self.reconcile_history();
    }

    pub(super) fn check_manual(
        &mut self,
        request: u64,
        data: Arc<Payload>,
        parent: Option<u64>,
        protected: bool,
        expires: Option<u64>,
        lease: Lease,
    ) -> Result<bool, Fault> {
        let env = self.environment();
        if !env.enabled(Hook::Block) && !env.enabled(Hook::Save) {
            return Ok(false);
        }
        let input = Input {
            data,
            source: Origin::Manual,
            target: None,
            answers: vec![],
        };
        let purpose = Purpose::Save {
            stamp: self.reserve_entry()?,
            request,
            parent,
            protected,
            expires,
        };
        self.workers.process(Job {
            lease: lease.clone(),
            env,
            input,
            purpose,
        })?;
        self.live.checking = Some((request, lease));
        Ok(true)
    }

    pub(super) fn direct_rules(&mut self, id: u64, snap: Result<Snapshot, Fault>) {
        let Some(op) = self
            .operation
            .as_ref()
            .filter(|o| o.ticket.id == id && matches!(o.step, Step::Read) && o.ticket.valid())
        else {
            return;
        };
        let snapshot = match snap {
            Ok(s) => s,
            Err(f) => {
                self.resolve(Verified::Failed(f));
                return;
            }
        };
        let target = op.ticket.target.as_ref().map(|t| t.app.clone());
        let lease = op.ticket.lease.clone();
        let input = Input {
            data: Arc::new(snapshot.data),
            source: snapshot.origin,
            target,
            answers: vec![],
        };
        let mut env = self.environment();
        env.date = crate::template::local_date();
        let purpose = Purpose::Direct {
            id,
            protected: snapshot.protected,
            complete: snapshot.complete,
        };
        if let Err(f) = self.workers.process(Job {
            lease,
            env,
            input,
            purpose,
        }) {
            self.resolve(Verified::Failed(f))
        }
    }

    pub(super) fn accept_processed(&mut self, done: Processed) {
        if !done.lease.valid() || self.locked || self.quit {
            return;
        }
        let out = done.outcome;
        // Both capture and explicit SaveCopy consume only a final decision.
        // A stale, invalid or temporary classification cannot grant a write.
        let accepted = !out.blocked
            && out.error.is_none()
            && out.missing.is_none()
            && !out.transient
            && (out.save.is_empty() || self.is_saved() && !self.rules().paused);
        match done.purpose {
            Purpose::Capture {
                stamp,
                generation,
                protected,
                deadline,
            } => {
                if self.live.observations.remove(&stamp.id).is_none()
                    || self.recording != Recording::On
                {
                    return;
                }
                let latest = self.local.capture == Some(generation);
                let Some(history) = out.history.filter(|_| accepted) else {
                    if latest {
                        self.live.note =
                            Some(if out.error.as_deref() == Some("未能解码图片") {
                                "图片格式不支持或数据不完整，已跳过"
                            } else if out.blocked || !out.save.is_empty() {
                                "已按规则跳过保存"
                            } else {
                                "规则没有完成，这一条未保存"
                            });
                    }
                    return;
                };
                if latest
                    && out.matched_pins.iter().any(|pin| {
                        self.rules()
                            .pinned(*pin)
                            .is_some_and(|rule| rule.hook == Hook::Copy)
                    })
                {
                    if out.save.is_empty() {
                        self.live.note = Some("已按复制规则处理");
                    }
                    if let Some(data) = out.system {
                        if self.writeback_enabled()
                            && data.html.is_none()
                            && data.image.is_none()
                            && Instant::now() < deadline
                        {
                            self.live.pending = Some(Rewrite {
                                generation,
                                data,
                                deadline,
                                lease: done.lease,
                            });
                        } else {
                            self.live.note = Some("系统回写未开启或已过期，仅处理历史");
                        }
                    }
                }
                self.commit_capture(
                    stamp,
                    generation,
                    Snapshot {
                        data: owned(history),
                        origin: done.origin,
                        protected,
                        complete: false,
                    },
                    out.applied,
                    out.save,
                );
            }
            Purpose::Save {
                stamp,
                request,
                parent,
                protected,
                expires,
            } => {
                if self.live.checking.as_ref().map(|x| x.0) != Some(request) {
                    return;
                }
                self.live.checking = None;
                if let Some(data) = out
                    .history
                    .filter(|_| accepted && self.is_saved() && out.system.is_none())
                {
                    if let Err(Fault::Busy) = self.try_enqueue(
                        Command::Edit(Edit::SaveCopy {
                            stamp,
                            data,
                            save: out.save,
                            source: parent,
                            protected,
                            expires,
                            lease: done.lease,
                            request,
                        }),
                        false,
                    ) && self.screen == Screen::Preview
                        && self.preview().is_some_and(|p| p.request == request)
                        && !self.busy()
                    {
                        self.report_save_failure(Fault::Busy);
                    }
                } else if self.preview().is_some_and(|p| p.request == request) {
                    self.message = Some("已按规则阻止另存");
                }
            }
            Purpose::Direct {
                id,
                protected,
                complete,
            } => {
                if self.operation.as_ref().is_none_or(|o| {
                    o.ticket.id != id || !o.ticket.valid() || !matches!(o.step, Step::Read)
                }) {
                    return;
                }
                let Some(original) = done.original else {
                    return;
                };
                let data = if let Some(output) = out.output {
                    if out.matched.is_empty() {
                        default_direct(&original, complete, protected).map(|d| d.map(Arc::new))
                    } else if output == original && !protected {
                        // A matched rule can transform the input and restore it
                        // in a later step. Equality cannot authorize a raw paste.
                        Err(if complete {
                            Fault::RuleStopped
                        } else {
                            Fault::UnverifiedOriginal
                        })
                    } else {
                        Ok(Some(output))
                    }
                } else {
                    // Carry the actual reason on this operation. A general
                    // capture note can be replaced before the next invocation.
                    Err(match out.missing {
                        Some(m) if m.pin.id == 0 && m.pin.revision == 1 => Fault::MissingLinkTitle,
                        Some(_) => Fault::MissingRequired,
                        None => Fault::RuleStopped,
                    })
                };
                match data {
                    Ok(data) => self.operation.as_mut().unwrap().step = Step::Focus(data),
                    Err(e) => self.resolve(Verified::Failed(e)),
                }
            }
        }
        self.wake();
    }

    /// Only the matching commit may announce the event's new group. A
    /// writeback warning, if present, still takes precedence.
    pub(super) fn note_saved_format(&mut self, id: u64, plain_text: bool) {
        if self.live.note.is_none() {
            let grouped = self.history.get(id).is_some_and(|row| row.group.is_some());
            self.live.note = match (grouped, plain_text) {
                (true, true) => Some("已按保存前规则归组，仅保留纯文本"),
                (true, false) => Some("已按保存前规则归组"),
                (false, true) => Some("已按保存前规则仅保留纯文本"),
                (false, false) => None,
            };
        }
        self.live.saved_notice = self.live.note.map(|_| id);
    }

    /// Called only after a successful commit of the same observation. There
    /// is no backlog, retry, focus restoration or paste for a rewrite.
    pub(super) fn dispatch_rewrite(&mut self, g: u64) {
        let Some(candidate) = self.live.pending.take() else {
            return;
        };
        if self.live.user_generation == Some(g)
            || g != candidate.generation
            || !self.writeback_enabled()
            || self.recording != Recording::On
            || self.visible
            || self.busy()
            || self.live.ongoing.is_some()
            || self.rules().paused
            || self.workers.events.pending_control()
            || !candidate.lease.valid()
            || Instant::now() >= candidate.deadline
        {
            self.live.note = Some("历史已保存，已跳过本次回写");
            return;
        }
        let id = self.serial();
        let Ok(mut ticket) = Ticket::new(id, Intent::Rewrite, None, g, candidate.lease.clone())
        else {
            return;
        };
        ticket.deadline = ticket.deadline.min(candidate.deadline);
        let grant = Arc::new(AtomicBool::new(true));
        let check = grant.clone();
        let permit = ticket.permit();
        let active: Permit = Arc::new(move || check.load(Ordering::Acquire) && permit());
        if self
            .workers
            .write(&ticket, Some(candidate.data), active)
            .is_ok()
        {
            self.live.ongoing = Some(InFlight {
                id,
                grant,
                notice: Some(candidate.lease),
            });
        } else {
            self.live.note = Some("历史已保存，系统忙，未回写");
        }
    }
    pub(super) fn rewrite_finished(&mut self, status: Verified) {
        let Some(write) = self.live.ongoing.take() else {
            return;
        };
        if matches!(
            status,
            Verified::Unknown | Verified::Partial | Verified::Untouched(_)
        ) {
            self.automation.allow_writeback = false;
        }
        if self.quit
            || self.locked
            || self.recording != Recording::On
            || self.capture_issue.is_some()
            || !write.notice.is_some_and(|lease| lease.valid())
        {
            return;
        }
        self.live.note = Some(match status {
            Verified::Written(g)
                if self.host.as_ref().and_then(Host::current_generation) == Some(g) =>
            {
                "历史和剪贴板已分别处理"
            }
            Verified::Failed(_) => "已保留历史，未改动剪贴板",
            Verified::Replaced | Verified::Written(_) => {
                self.live.saved_notice = None;
                "系统剪贴板已变化，未重试"
            }
            _ => {
                self.live.saved_notice = None;
                "未能核对写入结果，本次回写已停用"
            }
        });
    }
}

#[cfg(all(test, any(windows, target_os = "macos")))]
mod arrival;
