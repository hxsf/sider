//! The evaluator returns candidates only. History is authoritative after the
//! storage receipt. The system candidate is optional, single-use and never sent.
use super::*;
use crate::{
    rules::{
        Hook, Processed,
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
    observations: std::collections::VecDeque<usize>,
    user_generation: Option<u64>,
    ongoing: Option<(u64, Arc<AtomicBool>)>,
    note: Option<&'static str>,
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
        self.live.ongoing.as_ref().is_some_and(|o| o.0 == id)
    }
    pub(super) fn cancel_rewrite(&mut self) {
        self.live.pending = None;
        if let Some((_, grant)) = &self.live.ongoing {
            grant.store(false, Ordering::Release);
        }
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
        self.live.note = None;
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

    pub(super) fn observed_copy(&mut self, generation: u64, snap: Snapshot) {
        self.local.capture = Some(generation);
        self.live.note = None;
        // Later text shares this FIFO while an image is being checked. It
        // cannot jump ahead of an earlier observation on the fast path.
        let ordered = snap.data.image.is_some() || !self.live.observations.is_empty();
        if ordered || !self.rules().entries.is_empty() {
            let mut env = self.environment();
            if ordered || env.enabled(Hook::Copy) || env.enabled(Hook::Block) {
                let size = snap.data.size();
                if !self.is_saved() && size > HISTORY_BYTES {
                    self.capture_issue = Some(Fault::TooLarge);
                    self.live.note = Some("图片超过本次记录的 8 MiB 上限，已跳过");
                    return;
                }
                if self.live.observations.iter().sum::<usize>() + size > 24 * 1024 * 1024 {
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
                    self.live.observations.push_back(size);
                }
                return;
            }
        }
        self.commit_capture(generation, snap, vec![]);
    }

    fn commit_capture(&mut self, g: u64, snap: Snapshot, applied: Vec<crate::rules::Pin>) {
        if self.is_saved() {
            self.persist_capture(g, snap, applied);
            return;
        }
        match self
            .history
            .record(snap.data, snap.origin, snap.protected, applied)
        {
            Ok(id) if self.local.capture == Some(g) => self.latest = Some((g, id)),
            Ok(_) => (),
            Err(e) => self.capture_issue = Some(e),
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
        if !env.enabled(Hook::Block) {
            return Ok(false);
        }
        let input = Input {
            data,
            source: Origin::Manual,
            target: None,
            answers: vec![],
        };
        let purpose = Purpose::Save {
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
        match done.purpose {
            Purpose::Capture {
                generation,
                protected,
                deadline,
            } => {
                self.live.observations.pop_front();
                if self.recording != Recording::On {
                    return;
                }
                let latest = self.local.capture == Some(generation);
                let Some(history) = out.history else {
                    if latest {
                        self.live.note =
                            Some(if out.error.as_deref() == Some("未能解码图片") {
                                "图片格式不支持或数据不完整，已跳过"
                            } else if out.blocked {
                                "已按规则跳过保存"
                            } else {
                                "规则没有完成，这一条未保存"
                            });
                    }
                    return;
                };
                if latest && !out.matched.is_empty() {
                    self.live.note = Some("已按复制规则处理");
                    if let Some(data) = out.system {
                        if self.writeback_enabled()
                            && data.html.is_none()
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
                    generation,
                    Snapshot {
                        data: owned(history),
                        origin: done.origin,
                        protected,
                        complete: false,
                    },
                    out.applied,
                );
            }
            Purpose::Save {
                request,
                parent,
                protected,
                expires,
            } => {
                if self.live.checking.as_ref().map(|x| x.0) != Some(request) {
                    return;
                }
                self.live.checking = None;
                if let Some(data) = out.history {
                    self.enqueue(
                        Command::Edit(Edit::SaveCopy {
                            data,
                            source: parent,
                            protected,
                            expires,
                            lease: done.lease,
                            request,
                        }),
                        false,
                    );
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
                        if complete {
                            Ok(None)
                        } else {
                            Err(Fault::Unsupported)
                        }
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
        let Ok(mut ticket) = Ticket::new(id, Intent::Rewrite, None, g, candidate.lease) else {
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
            self.live.ongoing = Some((id, grant));
        } else {
            self.live.note = Some("历史已保存，系统忙，未回写");
        }
    }
    pub(super) fn rewrite_finished(&mut self, status: Verified) {
        self.live.ongoing = None;
        if self.quit || self.locked {
            return;
        }
        self.live.note = Some(match status {
            Verified::Written(g)
                if self.host.as_ref().and_then(Host::current_generation) == Some(g) =>
            {
                "历史和剪贴板已分别处理"
            }
            Verified::Failed(_) => "已保留历史，未改动剪贴板",
            Verified::Replaced | Verified::Written(_) => "系统剪贴板已变化，未重试",
            _ => {
                self.automation.allow_writeback = false;
                "未能核对写入结果，本次回写已停用"
            }
        });
    }
}
