//! Fixed, content-free wording shared by the two desktop status panels.
//! Receipt and notice are the same value. Neither owns a target or payload.
use super::{Fault, Notice};

impl Notice {
    pub fn is_copy(self) -> bool {
        self == Self::Copied
    }

    pub fn warning(self) -> bool {
        !matches!(self, Self::Copied | Self::Dispatched)
    }

    /// The title is a second visual cue. Keep the icon and full wording
    /// as well, so a receipt never has to be identified by color alone.
    pub fn title_rgb(self) -> u32 {
        match self {
            Self::Copied => 0x182e2d,
            Self::Dispatched => 0x006d60,
            _ => 0xac4a2b,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Copied => "已复制",
            Self::Dispatched => "已发出粘贴请求",
            Self::CopiedNotSent => "已复制，未发送",
            Self::SendUnknown => "发送状态未知",
            Self::Partial => "写入不完整，未发送",
            Self::Unknown => "无法确认剪贴板内容，未发送",
            Self::Replaced => "剪贴板已更新，未发送",
            Self::Rejected(Fault::UnverifiedOriginal) => "格式未能完整核对，未粘贴",
            Self::Rejected(Fault::MissingLinkTitle) => "缺少链接标题，未粘贴",
            Self::Rejected(Fault::MissingRequired) => "缺少必填项，未粘贴",
            Self::Rejected(Fault::RuleStopped) => "增强未完成，未粘贴",
            Self::Rejected(_) => "未发送粘贴请求",
            Self::HistoryUnconfirmed => self.summary(),
        }
    }

    pub fn detail(self) -> &'static str {
        match self {
            Self::Copied => "请在需要的位置手动粘贴。未发送粘贴指令。",
            Self::Dispatched => "如未看到结果，请先检查目标窗口。",
            Self::CopiedNotSent => "请先确认内容和目标，再手动粘贴。",
            Self::SendUnknown => "请先检查目标窗口。本次不会再发送。",
            Self::Partial | Self::Unknown => "请先检查剪贴板，再重新选择内容。",
            Self::Replaced => "请保留当前内容，回到面板刷新后重新选择。",
            Self::Rejected(Fault::UnverifiedOriginal) => "请核对剪贴板内容，再在原窗口手动粘贴。",
            Self::Rejected(Fault::MissingLinkTitle) => {
                "在目标窗口重新呼出面板，选择内容或手动录入，再填写标题。"
            }
            Self::Rejected(Fault::MissingRequired) => {
                "在目标窗口重新呼出面板，选择内容或手动录入，再补填。"
            }
            Self::Rejected(Fault::RuleStopped) => "请重新打开面板，核对处理步骤。",
            Self::Rejected(e) => e.message(),
            Self::HistoryUnconfirmed => "下次启动时，请先核对历史和记录状态。",
        }
    }
}
