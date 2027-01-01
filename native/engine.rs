//! The only paths from an approved intent to a platform read, write or dispatch.
//! No system access from preview, search, settings, simulation or widget callbacks.
use crate::model::{IO_LIMIT, Lease, OP_LIMIT, Policy};
use crate::platform::*;
use std::{sync::Arc, time::Instant};

pub struct Snapshot {
    pub data: Payload,
    pub origin: Origin,
    pub protected: bool,
    pub complete: bool,
}

pub fn read_allowed(
    board: &dyn Clipboard,
    meta: &Meta,
    policy: &Policy,
    permit: &Permit,
) -> Result<Snapshot, Fault> {
    policy.allows(meta)?;
    if !permit() {
        return Err(Fault::Expired);
    }
    let body = board.read(meta, permit)?;
    if !permit() {
        return Err(Fault::Expired);
    }
    if meta.html != body.html.is_some() || meta.image != body.image.as_ref().map(|p| p.kind) {
        return Err(Fault::Changed);
    }
    let after = board.capture_metadata()?;
    if after.generation != meta.generation
        || after.own != meta.own
        || after.text != meta.text
        || after.html != meta.html
        || after.image != meta.image
    {
        return Err(Fault::Changed);
    }
    policy.allows(&after)?;
    if meta.origin != after.origin && matches!(&meta.origin, Origin::Verified(_)) {
        return Err(Fault::Changed);
    }
    if !permit() {
        return Err(Fault::Expired);
    }
    let data = policy.protect(body)?;
    let complete = meta.complete
        && after.complete
        && policy.mask.is_none()
        && meta.html == data.html.is_some();
    Ok(Snapshot {
        data,
        origin: meta.origin.clone(),
        protected: policy.mask.is_some(),
        complete,
    })
}

pub enum Observation {
    Baseline(u64),
    /// Emptiness was proven under exclusive access. This grants no version.
    EmptyBaseline,
    Unchanged,
    Captured(u64, Snapshot),
    Skipped(u64, Fault),
}

enum Cursor {
    Empty,
    Generation(u64),
}

/// One observer per consent period. Re-baseline on permission changes or resume.
/// A blocked or rejected generation is never retried under a more permissive policy.
#[derive(Default)]
pub struct Monitor {
    last: Option<Cursor>,
}
impl Monitor {
    /// Latch an empty start before scheduling the reader. A copy made while
    /// that thread is still waking must already be eligible for normal checks.
    pub(crate) fn at_consent(board: &dyn Clipboard, lease: &Lease) -> Self {
        let permit = lease.permit(Instant::now() + IO_LIMIT);
        let empty = permit() && board.confirms_empty_start(&permit) && permit();
        Self {
            last: empty.then_some(Cursor::Empty),
        }
    }
    pub(crate) fn starts_empty(&self) -> bool {
        matches!(self.last, Some(Cursor::Empty))
    }
    pub fn observe(
        &mut self,
        board: &dyn Clipboard,
        policy: &Policy,
        lease: &Lease,
    ) -> Result<Observation, Fault> {
        if !lease.valid() {
            return Err(Fault::Expired);
        }
        let deadline = Instant::now() + IO_LIMIT;
        let before = match board.capture_metadata() {
            // A proven empty start has no comparable generation until the
            // first real copy. Do not keep opening an idle clipboard.
            Err(Fault::Unavailable) if self.starts_empty() => return Ok(Observation::Unchanged),
            Err(Fault::Unavailable) if self.last.is_none() => {
                // Initial contention can end while the board is still empty.
                let permit = lease.permit(deadline);
                let empty = permit() && board.confirms_empty_start(&permit);
                if !permit() {
                    return Err(Fault::Expired);
                }
                if !empty {
                    return Err(Fault::Unavailable);
                }
                self.last = Some(Cursor::Empty);
                return Ok(Observation::EmptyBaseline);
            }
            result => result?,
        };
        if !lease.valid() || Instant::now() >= deadline {
            return Err(Fault::Expired);
        }
        let generation = before.generation;
        match self.last.replace(Cursor::Generation(generation)) {
            None => return Ok(Observation::Baseline(generation)),
            Some(Cursor::Generation(last)) if last > generation => {
                return Ok(Observation::Baseline(generation));
            }
            Some(Cursor::Generation(last)) if last == generation => {
                return Ok(Observation::Unchanged);
            }
            _ => {}
        }
        if before.own {
            return Ok(Observation::Skipped(generation, Fault::Expired));
        }
        let permit = lease.permit(deadline);
        match read_allowed(board, &before, policy, &permit) {
            Ok(snap) if permit() => Ok(Observation::Captured(generation, snap)),
            Err(e) => Ok(Observation::Skipped(generation, e)),
            _ => Err(Fault::Expired),
        }
    }
}

/// M0's opt-in direct shortcut removes edge whitespace as plain text. If the
/// content would not change we can only use the proven all-formats path.
pub fn direct(
    board: &dyn Clipboard,
    generation: u64,
    policy: &Policy,
    permit: &Permit,
) -> Result<Option<Payload>, Fault> {
    let snap = direct_input(board, generation, policy, permit)?;
    default_direct(&snap.data, snap.complete, snap.protected)
}
pub(crate) fn direct_input(
    board: &dyn Clipboard,
    generation: u64,
    policy: &Policy,
    permit: &Permit,
) -> Result<Snapshot, Fault> {
    if !permit() {
        return Err(Fault::Expired);
    }
    let expires = Instant::now() + IO_LIMIT;
    let original = permit.clone();
    let bounded: Permit = Arc::new(move || Instant::now() < expires && original());
    let meta = board.capture_metadata()?;
    if meta.image.is_some() {
        return Err(Fault::Unsupported);
    }
    if !bounded() {
        return Err(Fault::Expired);
    }
    if meta.generation != generation {
        return Err(Fault::Changed);
    }
    read_allowed(board, &meta, policy, &bounded)
}

pub(crate) fn default_direct(
    data: &Payload,
    complete: bool,
    protected: bool,
) -> Result<Option<Payload>, Fault> {
    let trimmed = data.text.trim();
    if trimmed.is_empty() {
        return Err(Fault::Invalid);
    }
    if trimmed != data.text || protected {
        Ok(Some(Payload::plain(trimmed)))
    } else if complete {
        Ok(None)
    } else {
        Err(Fault::UnverifiedOriginal)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Intent {
    Copy,
    Replace,
    Paste,
    Direct,
    /// After-save system output of explicitly enabled desktop rules only.
    Rewrite,
}
impl Intent {
    pub fn sends(self) -> bool {
        matches!(self, Self::Paste | Self::Direct)
    }
}
pub struct Ticket {
    pub id: u64,
    pub intent: Intent,
    pub target: Option<Target>,
    pub generation: Option<u64>,
    pub lease: Lease,
    pub deadline: Instant,
    chord: Option<Permit>,
}
impl Ticket {
    pub fn new(
        id: u64,
        intent: Intent,
        target: Option<Target>,
        generation: u64,
        lease: Lease,
    ) -> Result<Self, Fault> {
        if intent.sends() && target.is_none() {
            return Err(Fault::NoTarget);
        }
        if !lease.valid() {
            return Err(Fault::Expired);
        }
        Ok(Self {
            id,
            intent,
            target: target.filter(|_| intent.sends()),
            generation: Some(generation),
            lease,
            deadline: Instant::now() + OP_LIMIT,
            chord: None,
        })
    }
    pub(crate) fn empty_copy(id: u64, lease: Lease) -> Result<Self, Fault> {
        if !lease.valid() {
            return Err(Fault::Expired);
        }
        Ok(Self {
            id,
            lease,
            generation: None,
            intent: Intent::Copy,
            target: None,
            deadline: Instant::now() + OP_LIMIT,
            chord: None,
        })
    }
    pub fn valid(&self) -> bool {
        self.lease.valid() && Instant::now() < self.deadline
    }
    pub(crate) fn wait_for_digit(&mut self, probe: Permit) {
        debug_assert!(self.intent == Intent::Paste && self.target.is_some());
        // Initial key-down waits. A later press after release retires the
        // grant permanently, including on the serial writer.
        use std::sync::atomic::{AtomicU8, Ordering};
        let state = AtomicU8::new(0);
        self.chord = Some(Arc::new(move || {
            if probe() {
                let _ = state.compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire);
                state.load(Ordering::Acquire) == 1
            } else {
                let _ = state.compare_exchange(1, 2, Ordering::AcqRel, Ordering::Acquire);
                false
            }
        }));
    }
    pub(crate) fn numbered(&self) -> bool {
        self.chord.is_some()
    }
    pub(crate) fn digit_released(&self) -> bool {
        self.chord.as_ref().is_none_or(|check| check())
    }
    pub fn permit(&self) -> Permit {
        let lease = self.lease.permit(self.deadline);
        if let Some(check) = self.chord.clone() {
            Arc::new(move || lease() && check() && lease())
        } else {
            lease
        }
    }

    /// A waiting return to the original window may finish asynchronously. A
    /// caller can wait, but must never request another focus transfer.
    pub fn ready(&self, host: &impl Host) -> Result<bool, Fault> {
        self.ready_for_focus(host, false)
    }
    /// Only a confirmed, one-shot return from our own paused panel can
    /// await asynchronous activation before the first read.
    pub(crate) fn ready_for_focus(&self, host: &impl Host, returning: bool) -> Result<bool, Fault> {
        if !self.valid() {
            return Err(Fault::Expired);
        }
        if let Some(target) = &self.target {
            if !host.send_available() {
                return Err(Fault::Denied);
            }
            // Observe represses even while an asynchronous focus request is
            // still pending. A later key-up cannot restore a revoked chord.
            if !self.digit_released() {
                return Err(Fault::Expired);
            }
            if !host.focused(target) {
                return if self.intent == Intent::Direct && !returning {
                    Err(Fault::NoTarget)
                } else {
                    Ok(false)
                };
            }
            if !host.released() {
                return Ok(false);
            }
        }
        // Native trust and focus checks can cross the ticket's deadline.
        // Only the original live grant can survive a successful probe.
        self.valid().then_some(true).ok_or(Fault::Expired)
    }
    pub fn write_permit(&self, host: &impl Host) -> Permit {
        let valid = self.permit();
        if let Some(t) = &self.target {
            let focus = host.focus_permit(t);
            Arc::new(move || valid() && focus() && valid())
        } else {
            valid
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Verified {
    Written(u64),
    Untouched(u64),
    Failed(Fault),
    Partial,
    Unknown,
    Replaced,
}
/// Worker side. Only an explicit fresh confirmation can request ReplaceOld.
/// No caller retries or restores previous clipboard data, even after a partial write.
pub fn execute_io(
    board: &dyn Clipboard,
    expected: u64,
    intent: Intent,
    data: Option<&Payload>,
    permit: &Permit,
) -> Verified {
    if !permit() {
        return Verified::Failed(Fault::Expired);
    }
    if matches!(intent, Intent::Replace | Intent::Rewrite) && !board.can_replace() {
        return Verified::Failed(Fault::Unsupported);
    }
    let meta = match board.metadata() {
        Ok(m) => m,
        Err(e) => return Verified::Failed(e),
    };
    if meta.generation != expected {
        return Verified::Failed(Fault::Changed);
    }
    if intent == Intent::Rewrite {
        if meta.sensitive {
            return Verified::Failed(Fault::Sensitive);
        }
        if meta.own || !meta.text || meta.image.is_some() {
            return Verified::Failed(Fault::Changed);
        }
        if data.is_none_or(|d| d.html.is_some()) {
            return Verified::Failed(Fault::Unsupported);
        }
    }
    if !permit() {
        return Verified::Failed(Fault::Expired);
    }
    let Some(data) = data else {
        return if intent == Intent::Direct && meta.complete && !meta.sensitive {
            Verified::Untouched(expected)
        } else {
            Verified::Failed(Fault::Unsupported)
        };
    };
    if data.image.is_some() && intent != Intent::Copy {
        return Verified::Failed(Fault::Unsupported);
    }
    if let Err(e) = data.validate() {
        return Verified::Failed(e);
    }
    let mode = match intent {
        Intent::Replace => WriteMode::ReplaceOld,
        Intent::Rewrite => WriteMode::Rule,
        _ => WriteMode::User,
    };
    verify_publication(board, data, board.write(expected, data, mode, permit))
}

/// This path never replaces a populated clipboard or dispatches a key event.
pub(crate) fn execute_empty_copy(
    board: &dyn Clipboard,
    intent: Intent,
    data: Option<&Payload>,
    permit: &Permit,
) -> Verified {
    let Some(data) = data else {
        return Verified::Failed(Fault::Invalid);
    };
    if intent != Intent::Copy {
        return Verified::Failed(Fault::Unsupported);
    }
    if let Err(e) = data.validate() {
        return Verified::Failed(e);
    }
    if !permit() {
        return Verified::Failed(Fault::Expired);
    }
    verify_publication(board, data, board.fill_empty(data, permit))
}
fn verify_publication(board: &dyn Clipboard, data: &Payload, result: Written) -> Verified {
    match result {
        Written::Rejected(e) => Verified::Failed(e),
        Written::Partial => Verified::Partial,
        Written::Unknown => Verified::Unknown,
        Written::Complete(ours) => match board.metadata() {
            Ok(m) if m.generation != ours => Verified::Replaced,
            Ok(m)
                if m.own
                    && !m.sensitive
                    && m.text == data.image.is_none()
                    && m.image == data.image.as_ref().map(|p| p.kind)
                    && m.html == data.html.is_some() =>
            {
                Verified::Written(ours)
            }
            _ => Verified::Unknown,
        },
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Receipt {
    Copied,
    Dispatched,
    CopiedNotSent,
    SendUnknown,
    Partial,
    Unknown,
    Replaced,
    Rejected(Fault),
    /// Terminal storage status. Never a clipboard submission or a retry.
    HistoryUnconfirmed,
}
impl Receipt {
    pub fn after_paste(&self) -> bool {
        *self == Self::Dispatched
    }
    pub fn summary(&self) -> &'static str {
        match self {
            Self::Copied => "已复制 · 粘贴前请核对",
            Self::Dispatched => "已发出粘贴请求 · 请核对原窗口",
            Self::CopiedNotSent => "已复制，未发送 · 请核对内容与目标",
            Self::SendUnknown => "发送状态未知 · 请检查原窗口",
            Self::Partial => "写入不完整，未发送",
            Self::Unknown => "无法确认剪贴板内容，未发送",
            Self::Replaced => "剪贴板已更新，未发送",
            Self::Rejected(e) => e.message(),
            Self::HistoryUnconfirmed => "未能确认本机历史已保存",
        }
    }
}
impl Fault {
    pub fn message(self) -> &'static str {
        match self {
            Self::Busy => "系统繁忙 · 请稍后重新选择",
            Self::Changed => "剪贴板已更新 · 已保留新内容",
            Self::Unavailable => "平台暂不可用",
            Self::Denied => "权限或隐私限制 · 未执行",
            Self::ReadStalled => "读取超时 · 已暂停记录，请检查来源后继续",
            Self::ReadDenied => "系统拒绝读取 · 记录已暂停",
            Self::Unsupported => "当前格式或平台不支持此操作",
            Self::UnverifiedOriginal => "未能核对所有原始格式 · 请回到原窗口手动粘贴",
            Self::TooLarge => "内容超出安全上限",
            Self::Sensitive => "已按隐私设置跳过",
            Self::MissingLinkTitle => "缺少链接标题，未粘贴 · 请重选或手动录入并填写标题",
            Self::MissingRequired => "缺少必填项，未粘贴 · 请重选或手动录入并补填",
            Self::RuleStopped => "增强未完成，未粘贴 · 请打开面板核对规则",
            Self::Invalid => "没有可用的文本",
            Self::Conflict => "快捷键已被占用 · 原设置未更改",
            Self::Expired => "操作已过期 · 请重新选择",
            Self::NoTarget => "目标已变化 · 未发送",
            Self::Unknown => "无法核实系统状态",
        }
    }
}

/// Consumes the operation. Even if the OS did not acknowledge the send, this
/// function never retries. No write happens here and no unconfirmed target is used.
pub fn finish(host: &mut impl Host, ticket: Ticket, verified: Verified) -> Receipt {
    finish_with_attempt(host, ticket, verified).0
}

/// The second value counts one request that reached the OS, regardless of
/// how many key events the platform uses or accepts for that request.
pub(crate) fn finish_with_attempt(
    host: &mut impl Host,
    ticket: Ticket,
    verified: Verified,
) -> (Receipt, bool) {
    let (generation, wrote) = match verified {
        Verified::Failed(f) => return (Receipt::Rejected(f), false),
        Verified::Partial => return (Receipt::Partial, false),
        Verified::Unknown => return (Receipt::Unknown, false),
        Verified::Replaced => return (Receipt::Replaced, false),
        Verified::Written(g) => (g, true),
        Verified::Untouched(g)
            if ticket.intent == Intent::Direct && ticket.generation == Some(g) =>
        {
            (g, false)
        }
        Verified::Untouched(_) => return (Receipt::Rejected(Fault::Invalid), false),
    };
    // A worker receipt may wait in a queue. No live identity at settlement
    // means neither "ready to paste" nor permission to issue a key event.
    let current = |host: &_| match Host::current_generation(host) {
        None => Err(Receipt::Unknown),
        Some(g) if g != generation => Err(Receipt::Replaced),
        Some(_) => Ok(()),
    };
    if let Err(receipt) = current(host) {
        return (receipt, false);
    }
    if !ticket.intent.sends() {
        return (Receipt::Copied, false);
    }
    let refused = if wrote {
        Receipt::CopiedNotSent
    } else {
        Receipt::Rejected(Fault::NoTarget)
    };
    if ticket.ready(host) != Ok(true) {
        return (current(host).err().unwrap_or(refused), false);
    }
    let Some(t) = &ticket.target else {
        return (refused, false);
    };
    let sent = host.send(t, generation, &ticket.permit());
    let receipt = match sent {
        Sent::Dispatched => Receipt::Dispatched,
        Sent::None | Sent::Zero => current(host).err().unwrap_or(refused),
        Sent::Unknown => Receipt::SendUnknown,
    };
    (receipt, sent != Sent::None)
}
