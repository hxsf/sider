//! Read-only snapshot for Settings. A green row describes the adapter now;
//! it never gets reused by the ticket, monitoring or send paths.
use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Availability {
    Available,
    Disabled,
    NeedsConsent,
    Limited,
    Unsupported,
    Unknown,
}

impl Availability {
    pub fn label(self) -> &'static str {
        match self {
            Self::Available => "可用",
            Self::Disabled => "未开启",
            Self::NeedsConsent => "待允许",
            Self::Limited => "受限",
            Self::Unsupported => "不支持",
            Self::Unknown => "待核实",
        }
    }
}

#[derive(Clone, Copy)]
pub struct Capability {
    pub label: &'static str,
    pub bindings: Option<(Option<Key>, Option<Key>)>,
    pub state: Availability,
    pub explanation: &'static str,
}

/// All rows are sampled together. No application names, window titles, field
/// contents, simulation inputs or clipboard generations are part of this data.
pub struct Capabilities {
    pub checked_at: std::time::SystemTime,
    pub rows: [Capability; 8],
}

impl<H: Host> Session<H> {
    pub fn capabilities(&self) -> Capabilities {
        use Availability::*;
        let live = !self.quit && !self.locked && self.has_platform();
        let paused = self.recording == Recording::Paused;
        let watching = self.recording == Recording::On && self.primed();
        let read_hint = watching
            && live
            && !self.storage_busy()
            && self.capture_issue != Some(Fault::ReadStalled);
        let platform = self
            .host
            .as_ref()
            .filter(|_| live)
            .map(|h| h.platform_status(read_hint))
            .unwrap_or_default();
        let item = |label, (state, explanation)| Capability {
            label,
            bindings: None,
            state,
            explanation,
        };
        let desktop = (Unknown, "当前桌面不可用，可使用隔离示例");
        let stopped = self.recording == Recording::Stopped;
        let closed = (Disabled, "已全部停止 · 只可管理保留的历史");
        let disabled = if stopped {
            closed
        } else {
            (Disabled, "先在快捷键设置中单独开启发送")
        };
        let unsupported = (Unsupported, "此平台保留手动复制");
        let check = if platform.input_restricted {
            "当前输入环境暂不可用，请回到普通文本窗口后重试"
        } else if cfg!(windows) {
            "回到当前桌面，在普通窗口重新呼出"
        } else {
            "在快捷键设置中打开系统设置，核对 Cliploom 后从目标窗口重新呼出"
        };
        let watch = if !live {
            desktop
        } else if self.storage_busy() {
            (Limited, "本机记录暂不可用，请先核对本机历史")
        } else if stopped {
            closed
        } else if self.mask_reset_required() {
            (NeedsConsent, "请先核对遮盖设置")
        } else if self.recording == Recording::Off {
            (Disabled, "从首页选择记录方式")
        } else if paused {
            (Disabled, "已暂停，可从历史面板继续记录")
        } else if !platform.observer {
            (Limited, "桌面会话已变化，请返回后重新开启")
        } else if !watching {
            (Unknown, "正在建立基线，不追溯旧内容")
        } else {
            (Available, "只观察新复制的内容")
        };
        let read = if !live {
            desktop
        } else if stopped {
            closed
        } else if self.capture_issue == Some(Fault::ReadDenied)
            || platform.read == ReadAccess::Denied
        {
            (NeedsConsent, "系统拒绝读取，允许后再继续记录")
        } else if self.capture_issue == Some(Fault::ReadStalled) {
            (Limited, "上次读取超时，请检查来源后继续")
        } else if !watching || !platform.observer || self.storage_busy() {
            if paused && !self.storage_busy() && !self.mask_reset_required() {
                (Disabled, "暂停自动读取，可在面板单独取用一次")
            } else {
                watch
            }
        } else if self.policy.strict && platform.source != SourceEvidence::Verified {
            (Limited, "严格模式下当前平台的来源均会被跳过")
        } else if self.capture_issue == Some(Fault::Busy) {
            (Limited, "系统正忙，仍可浏览已有记录")
        } else if platform.read == ReadAccess::Ask {
            (NeedsConsent, "由系统逐次询问，拒绝时不读取")
        } else if platform.read == ReadAccess::Allowed {
            (Available, "逐条核对来源、格式与记录范围")
        } else {
            (Unknown, "逐次核对读取资格，本页不试读正文")
        };
        let write = if !live {
            desktop
        } else if stopped {
            closed
        } else if !platform.writer {
            (Limited, "当前会话不可写，请回到原桌面")
        } else if self.storage_busy() || self.recording == Recording::Off {
            (Disabled, "开启记录后，可明确选择复制")
        } else if self.stalled() {
            (Limited, "系统尚未返回，请勿重复操作")
        } else if self.workers.replace {
            (Available, "手动复制，冲突时按代次复核并再次确认")
        } else {
            (Available, "手动复制，冲突时保留新内容并重新选择")
        };
        let origin = if !live {
            desktop
        } else {
            match platform.source {
                SourceEvidence::Unknown => (Unknown, "显示未知，来源条件不会命中"),
                SourceEvidence::Foreground => {
                    (Limited, "按前台应用显示名称，无法核实时跳过来源条件")
                }
                SourceEvidence::Owner => (Limited, "按所有者显示名称，无法核实时跳过来源条件"),
                SourceEvidence::Verified => (Available, "仍须对每一条记录核实来源"),
            }
        };
        let target = if !live {
            desktop
        } else if cfg!(target_os = "linux") {
            unsupported
        } else if !self.send_enabled {
            disabled
        } else if !platform.target {
            (Limited, check)
        } else {
            (Available, "从目标窗口呼出，每次重新核对焦点")
        };
        let shortcuts = if !live {
            desktop
        } else if self.panel_key.is_some() {
            (Available, "已注册面板键，增强键在快捷键页单独设置")
        } else if self.direct_key.is_some() {
            (Limited, "仅注册了增强键，可重新录制面板键")
        } else if self.tray() {
            (Disabled, "可从托盘或菜单栏呼出，在设置中重新录制")
        } else {
            (Limited, "请先绑定面板键再收起窗口")
        };
        let release = if !live {
            desktop
        } else if cfg!(target_os = "linux") {
            unsupported
        } else if !platform.release {
            (Limited, "无法核实松键，只能手动复制")
        } else {
            (Available, "发送前须确认触发键与修饰键均已松开")
        };
        let send = if !live {
            desktop
        } else if cfg!(target_os = "linux") {
            unsupported
        } else if !self.send_enabled {
            disabled
        } else if !platform.send || !platform.release || !platform.target {
            (Limited, check)
        } else {
            (Available, "只报告请求发出，实际插入请检查原窗口")
        };
        Capabilities {
            checked_at: std::time::SystemTime::now(),
            rows: [
                item("监听变化", watch),
                item("读取内容", read),
                item("写入剪贴板", write),
                item("来源识别", origin),
                item("目标识别", target),
                Capability {
                    bindings: (self.panel_key.is_some() || self.direct_key.is_some())
                        .then_some((self.panel_key, self.direct_key)),
                    ..item("全局快捷键", shortcuts)
                },
                item("松键核验", release),
                item("发送按键", send),
            ],
        }
    }
}
