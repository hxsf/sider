# Mac 本地接手 · Cliploom M0

**已有 Mac 主工作副本。** 先读[当前试用版](preview.md)，再按需查阅[双端虚拟机回归](vm-run.md)与[较早的 Mac 记录](mac-run.md)。主线为 [hxsf/sider](https://github.com/hxsf/sider) 的 main。已有仓库从当前 main 继续，保留本地提交和已签名包。下文的导入步骤只用于新环境。使用同一来源版本在 Windows VM 做日常回归，用独立 Windows 设备复核系统行为。Linux 只承担轻量回归。

## 给本地 Codex 或已获授权的桌面代理

两种下载只需任选一种。在解压目录打开本地开发会话，发一句「请阅读 START-HERE.md，按里面的分工接手 Cliploom M0」。若已经位于克隆后的仓库，可以改发「请阅读 docs/m0/handoff.md，接手 M0 真机验证」。下面是完整的接手提示。

接手 Cliploom 的 M0 真机验证，你继续当副 PM 兼技术负责人。先检查当前目录的交接说明和校验值。若是 Git 包，把 Cliploom.bundle 克隆到新的 Cliploom 目录，保留原历史，不覆盖现有工作。若是源码快照，先核对来源版本。读 README.md 和 docs/m0/handoff.md，按现状续做，先别进入 M1。

以这台 Mac 为主开发机，先核对原生架构和本地工具链，只获取当前目标缺少的锁定依赖。完成离线自检、原生构建和签名核验。只在已授权的隔离测试账户里用合成文本验证权限、首开零读取、热唤和手动复制。优先查清粘贴请求发出但接收框没插入的问题。能访问 Windows 虚拟机就独立复测，关闭剪贴板共享，区分 ARM64、x64 仿真和 Windows 真机。没有合适环境就标待测，继续其他工作。

坚持 Rust + CPUI、无 WebView、热窗口、单常驻主进程。保留独立快捷键和默认只复制，不接管系统粘贴。每轮请多名子代理交叉评审，修补后复测，分批提交源码和去敏结论。不上传剪贴内容，不降低系统保护。你负责协调和汇总，不让我传递日志。只有重大产品分歧、权限决定或无法绕开的阻塞才找我。

## 选择一种交接包

**带历史包**适合继续开发。包含 Git bundle、接手提示和去敏实测附件。解压后从包含 `Cliploom.bundle` 的目录执行。使用全新的空目录名，已有项目不得直接覆盖。

```sh
shasum -a 256 -c SHA256SUMS.txt
git bundle list-heads ./Cliploom.bundle
git clone -b main ./Cliploom.bundle Cliploom
git -C Cliploom bundle verify ../Cliploom.bundle
git -C Cliploom fsck --full
git -C Cliploom rev-parse HEAD
git -C Cliploom status --short
```

HEAD 应与包内 `REVISION.txt` 一致，状态应为空。仅新克隆的 bundle 副本默认将 origin 指向本地文件。已接手的 Mac 工作副本把它保留为 handoff-bundle，origin 已改为 GitHub 仓库。

**精简源码包**适合先在小带宽环境中验证。解压后核验 `SHA256SUMS.txt`，进入 `Cliploom` 目录。它来自同一提交，保留当前工程、M0 文档及 0.3 设计，不带 .git 和旧版大附件。`REVISION.txt` 是来源提交。可直接构建。要续接已有历史，请用带历史包并把本地改动作为独立补丁核对，避免把快照当成原仓库历史。

两种包都不含应用二进制、测试 EXE、Rust 编译缓存、Wine 前缀、个人配置或真实剪贴内容。`vendor/cpui` 是修改后的上游源码，`Cargo.lock` 锁定版本，图标是应用包输入，都要保留。`field-notes` 存放本轮样本与输出，以后新增原始结果放在仓库外。请勿把全量系统日志、录屏、环境变量或真实输入带入版本库。

## 第一站　Mac 上做本地验证

1. 执行 `uname -m`、`rustc -vV`、`cargo -V`、`xcode-select -p`，记录架构与版本。Apple Silicon 使用原生 arm64 终端，Intel 使用 x86_64。Rust 需要 1.96 或更新版本。本轮 Linux 构建使用 1.101.0。检查工作区改动后再操作。缺少开发工具时不自动安装系统软件。
2. **先利用缓存。** 下面的自检只使用现有依赖，逻辑测试与临时包均在私有临时目录执行。通过后包会被删除。它不启动图形程序，不请求辅助功能权限，不读写系统剪贴板。

```sh
/bin/bash scripts/check-m0-macos.sh --build
```

3. 如果缺少依赖且当前环境允许联网，仅为实际目标补缓存，然后复跑。不要清理已有缓存。`rustc -vV` 的 host 应为 `aarch64-apple-darwin` 或 `x86_64-apple-darwin`，并与硬件匹配。

```sh
host=$(rustc -vV | awk '/^host: / {print $2}')
cargo fetch --locked --target "$host"
/bin/bash scripts/check-m0-macos.sh --build
```

4. 留下可试用的单架构本地签名应用时，先确认 `dist/macos/Cliploom.app` 没有需保留的构建。使用同一个工具链和 CARGO_HOME。应用保留在当前项目，不安装到系统目录。

```sh
CARGO_NET_OFFLINE=true /bin/bash scripts/package-macos.sh
/bin/bash scripts/package-macos.sh --verify
shasum -a 256 dist/macos/Cliploom.app/Contents/MacOS/Cliploom
```

5. 仅在隔离测试会话中继续[Mac 验收单](macos.md)。先测命名剪贴板和首次未授权输入，再测手动确认。保持固定的包路径和签名，记录变化。辅助功能由设备所有者决定。不可用时保留手动复制。

## 第二站　Windows 独立回归

**不要把宿主和客体的剪贴板接起来。** 使用单独的登录会话，关掉虚拟机双向剪贴板共享、远程重定向与云同步，先用合成哨兵确认隔离。未确认隔离时只跑构建与无桌面交互的自检。不要对日常桌面发送测试键。

- 确认 Windows 本身和 rustc host 的架构与本机工具链。Apple Silicon 常用 ARM64 客体。ARM64 原生、x64 仿真和独立 x64 设备分开记。Windows ARM64 可以验证控制逻辑和原生 ARM64 路径，不能代替 x64 硬件。
- 使用本机 Rust MSVC 与 Visual Studio C++ 工具、Windows SDK。在源码根目录执行。需要网络才补依赖，按实际架构选择 `aarch64-pc-windows-msvc` 或 `x86_64-pc-windows-msvc`。系统限制 PowerShell 脚本时保留现有策略。
- CPU 架构检查和 PE 资源核验不能代替真机交互。当前交接未附带先前的 x64 GNU EXE，跳过其专用的 `-ExePath` 比对即可。

```powershell
.\scripts\check-m0-windows.ps1 -Build
```

缓存缺失且允许联网时，确认下列宿主正确后再预取。

```powershell
$triple = ((rustc -vV | Select-String '^host: ').Line -replace '^host: ', '')
if ($triple -notin @('x86_64-pc-windows-msvc','aarch64-pc-windows-msvc')) { throw 'Check native MSVC host' }
cargo fetch --locked --target $triple
if ($LASTEXITCODE -eq 0) { .\scripts\check-m0-windows.ps1 -Build }
```

自检生成 `dist/windows/Cliploom-local-msvc.exe`，重跑会替换该文件。需要比较时先保留旧样本。按[Windows 验收单](windows.md)沿用自检报告的 Rust-host 和这个 EXE，跳过重复构建。另有[受控 EDIT 接收框](../../tests/fixtures/windows-edit/README.md)。先在空白编辑器建立手动 Ctrl + V 的正对照，再测受控接收框和真实编辑器。注意结果差异和接收器自身的测量扰动。

**带宽估算。** 按本轮锁文件和缓存中压缩 crate 的体积，Mac 单一目标约 16 MiB，Windows 单一 MSVC 目标约 30 MiB。实际按依赖特性、缓存命中和索引传输变化。Rust、系统 SDK、IDE 和虚拟机不在估计内。尽量复用缓存，避免一次拉取全部平台。

## 下一轮先处理的三个问题

1. **原生行为。** 复核 T01–T03。未授权进程和输入控件不得读取正文。测试中文输入法、撤销、菜单、锁屏、休眠、热键冲突、多屏和失焦重开。先做不发键的路径。
2. **端到端插入。** 复核 T04–T07。同一合成样本分开记录写入请求、外部核对的剪贴板状态、发键回执、原控件实际插入次数和其他控件变化。Wine 中几种接收器差异明显。即使发现 Ctrl 状态不同，也要先在真实 Windows 验证。不要用自动重试、循环抢焦点或延长按键来掩盖问题。
3. **负载与隔离。** 复核 T08。主进程与临时读端合计测量。每端 3 轮各 20 冷、20 首、5 预热、100 热、600 秒收起，再测恢复、持续挂起提供方和手动退出。保留每次原始值。M0 的小样本不得替代千条含图基准。

出现错投、重复、越权读取、静默覆盖或迟到补发，立即禁用相应路径并保留最小反例。通过的手动路径可以继续验证。先完成 M0 真机门槛，再议持久化、模板和 Hook。

## 汇总一次，避免人工中转

本地负责人统一整理同一来源版本的各端结果。有同一授权私有工作区时直接共用该记录，没有写入渠道时保留本地去敏摘要，禁止自行公开或请求远程登录凭据。当前云会话不持有 Mac、Windows 或 Dots 的远程控制通道，也不会自动同步本地进度。

每条结果只需来源提交、设备类型和架构、系统与工具链版本、构建摘要、测试编号、尝试数、实际成功数、失败阶段和结论。状态统一为通过、失败、受限、待测。禁止用「请求已发送」填「实际插入」。
