# Cliploom

**M0 技术原型 · 0.4.0-alpha.1**　原生剪贴板历史面板，使用 Rust 与 CPUI。开机不自启，初次启动不读取已有剪贴内容。默认只复制，系统粘贴键保持原样。

**M0 原生验收进行中**　[双端客体回归](docs/m0/vm-run.md)已复核 Mac 面板收起后的手动粘贴，以及 Windows ARM64 的原框接收和移焦拒绝。另见 [Mac 较早构建的长测](docs/m0/mac-run.md)。独立 Windows 真机尚待验证。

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
| Windows x64 和 ARM64 | ARM64 交叉构建在 Tiny11 上通过 168 项常规测试及桌面专项。记事本、写字板和独立 EDIT 样本分开记录 | 原生 MSVC、x64、独立 Windows 机器及长测 |
| macOS | Apple Silicon 构建 7 完成 184 项常规测试。Mac 客体中的收件器及文本编辑均恢复手动粘贴 | 物理热键、辅助功能、输入法、多屏和睡眠恢复，Intel 与旧系统另验 |
| Linux x64 | 本地 X11 实验版，纯文本记录、搜索与手动复制 | 无自动发键、系统托盘或可靠锁屏通知。Wayland 会话不开启采集 |

**本轮止于 M0。** 历史最多 24 条、正文合计 8 MiB，只在内存中使用。历史与偏好不跨重启保留。完整清洗、格式转换、变量模板、条件 Hook、顺序工作流与模拟属于下一阶段。项目没有 WebView 或前端服务依赖。

## 从源码构建

使用 Rust 1.96 或更新版本，首次构建需取得 `Cargo.lock` 中的依赖。当前验证工具链为 Rust 1.101。请保留源码中的 `vendor/cpui`，其中包含必要的本地修改。

**macOS**　需 Xcode Command Line Tools 和本机 Rust 工具链。下列命令保留并核验已有应用，只有路径不存在时才生成新包。单独执行打包命令会替换原应用，构建号默认是 1。复现构建 4 请用[本轮构建设置](docs/m0/mac-run.md#复跑入口)。

```sh
if [ ! -e dist/macos/Cliploom.app ]; then
  ./scripts/package-macos.sh
fi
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
