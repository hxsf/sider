# Cliploom

**M0 技术原型 · 0.4.0-alpha.1**　原生剪贴板历史面板，使用 Rust 与 CPUI。开机不自启，初次启动不读取已有剪贴内容。默认只复制，系统粘贴键保持原样。

**M0 原生验收进行中**　Mac arm64 已完成离线构建、签名核验与离屏回归。真实桌面、Windows VM 和独立 Windows 设备尚待验收。请先读[最新验收记录](docs/m0/native-acceptance.md)与[本地接手说明](docs/m0/handoff.md)，只在隔离测试账户使用合成内容。

首次打开先点「试用示例」。面板键在 Mac 上是 **Control + Option + V**，Windows 和 X11 上是 **Ctrl + Alt + V**。

![只复制模式，五次合成复制生成文本、链接、代码、颜色和命令卡](docs/m0/assets/copy.png)

图中是 Windows 兼容环境的默认历史面板。卡片上的应用名是根据剪贴板所有者推测的。建议先在隔离账户用虚构文字试用。

## 从这里开始

- [3–5 分钟试用](docs/m0/try.md)　不授权即可先看示例。请保留系统安全检查。
- [本轮交付与功能表](docs/m0/README.md)　F01–F09 实现、T01–T08 证据和未验收项。
- [程序结构](docs/m0/architecture.md)　热窗口、工作线程、采集隔离、授权和提交边界。
- [实测与复跑](docs/m0/validation.md)　含 [macOS](docs/m0/macos.md) 和 [Windows](docs/m0/windows.md) 真机清单。

| 平台 | 本轮实现和验证 | 尚待确认 |
|---|---|---|
| Windows x64 | 单一 GUI EXE，单个常驻主进程，获准读取时短暂调用同一文件的采集模式 | 原生 Windows 的粘贴、托盘、锁屏和资源表现。Wine 记事本出现过请求发出却未插入 |
| macOS | Apple Silicon 原生链接、单程序应用包、本地签名、AppKit 内存对象与 CPUI 离屏测试通过 | 隔离桌面的首次启动、权限、实际复制与投递、热唤和资源，Intel 与旧系统另验 |
| Linux x64 | 本地 X11 实验版，纯文本记录、搜索与手动复制 | 无自动发键、系统托盘或可靠锁屏通知。Wayland 会话不开启采集 |

**本轮止于 M0。** 历史最多 24 条、正文合计 8 MiB，只在内存中使用。历史与偏好不跨重启保留。完整清洗、格式转换、变量模板、条件 Hook、顺序工作流与模拟属于下一阶段。项目没有 WebView 或前端服务依赖。

## 从源码构建

使用 Rust 1.96 或更新版本，首次构建需取得 `Cargo.lock` 中的依赖。当前验证工具链为 Rust 1.101。请保留源码中的 `vendor/cpui`，其中包含必要的本地修改。

**macOS**　需 Xcode Command Line Tools 和本机 Rust 工具链。默认生成单可执行文件的本地签名应用包，路径为 `dist/macos/Cliploom.app`。重新签名可能需要重新授予辅助功能权限。

```sh
./scripts/package-macos.sh
./scripts/package-macos.sh --verify
```

**Windows x64 或 ARM64**　使用与 Windows 客体架构相符的 Visual Studio C++ 生成工具、Windows SDK 和 Rust MSVC 工具链。按[接手说明](docs/m0/handoff.md)预取目标依赖后，在 PowerShell 运行原生自检。产物为 `dist/windows/Cliploom-local-msvc.exe`，重复构建前请按需保留旧版本。

```powershell
./scripts/check-m0-windows.ps1 -Build
```

**Linux X11**　需要本地图形会话、XFixes、XKB、系统字体与可用的 C 工具链。建议安装中文字体。验证环境为 Debian 13 x86_64。其他发行版可在本地重新构建。

```sh
cargo build --release --locked --bin cliploom
cargo run --release --locked --bin cliploom
```

## 开发与审阅

```sh
cargo fmt -p cliploom -- --check
cargo clippy --locked -p cliploom --all-targets -- -D warnings
cargo test --locked -p cliploom --all-targets
```

普通测试不启用会改写系统剪贴板的隔离用例。原生测试有明确的设备与隔离前提，见各平台清单。不要在日常账户中一次性启用所有忽略的测试。

[0.3 程序设计](docs/0.3/README.md) 保留当时的设计基线。本轮实现、实测例外和后续边界以 [M0 文档](docs/m0/README.md) 为准。依赖声明见 [第三方声明](THIRD_PARTY_NOTICES.txt) 与 [CPUI 变更记录](vendor/cpui/CLIPLOOM.md)。
