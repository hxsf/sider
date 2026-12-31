//! Display aliases also support search and conservative pre-read exclusions.
//! Storage and rule evaluation retain the original identifier and evidence.
use super::Origin;

impl Origin {
    pub fn application_name(&self) -> &str {
        match self {
            Self::Verified(name) | Self::Inferred(name) => application_name(name),
            Self::Manual => "Cliploom",
            Self::Unknown => "未知",
        }
    }
}

pub fn application_name(original: &str) -> &str {
    let raw = original.trim();
    let short = match raw {
        "com.apple.Terminal" => "终端",
        "com.apple.Safari" => "Safari",
        "com.apple.Notes" => "备忘录",
        "com.apple.TextEdit" => "文本编辑",
        "com.apple.Preview" => "预览",
        "com.apple.finder" => "访达",
        "com.apple.screencaptureui" | "com.apple.screenshot.launcher" => "截图",
        "com.google.Chrome" | "chrome.exe" => "Chrome",
        "com.microsoft.VSCode" | "Code.exe" => "VS Code",
        "com.microsoft.Word" | "WINWORD.EXE" => "Word",
        "com.microsoft.Excel" | "EXCEL.EXE" => "Excel",
        "com.microsoft.edgemac" | "msedge.exe" => "Edge",
        "com.tinyspeck.slackmacgap" => "Slack",
        "md.obsidian" => "Obsidian",
        "notepad.exe" | "Notepad.exe" => "记事本",
        "explorer.exe" => "文件资源管理器",
        "SnippingTool.exe" | "ScreenClippingHost.exe" => "截图",
        "powershell.exe" | "PowerShell.exe" | "pwsh.exe" => "PowerShell",
        _ => match raw.rsplit_once('.') {
            Some((name, ext)) if ext.eq_ignore_ascii_case("exe") => name,
            Some((bundle, name)) if bundle.contains('.') => name,
            _ => raw,
        },
    };
    if short.trim().is_empty() {
        "未知"
    } else {
        short
    }
}
