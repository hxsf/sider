# Cliploom M0 · 构建 1 验收基线

**本页为历史记录。** 接手后续工作请先看[Mac 实测与续接](mac-run.md)。下文的“本轮”与应用摘要仅指构建 1。

2026-12-29 至 12-30，UTC+8。源码从 `c0ac668` 接手，以下验收对象为 `87bbf8e80c3998011fe2c6f3c7dd3dad3cc8ef17`，版本 `0.4.0-alpha.1`，构建号 1。

**M0 仍在验收。** Mac arm64 的构建、链接、签名和无桌面回归通过。没有可用的授权隔离图形会话或 Windows 测试入口，本轮未启动正式应用、授予系统权限、访问通用或命名粘贴板、注册全局键或向桌面发键。继续使用独立面板键、默认只复制，保留系统粘贴行为。自动发键仍是实验项，暂不进入 M1。

|环境|本轮结果|下一项真实验证|
|---|---|---|
|Mac 主开发机|构建通过，交互待测|[Mac 验收单](macos.md)的私有命名板、未授权首开、热键和手动复制|
|Windows VM|待测|先确认客体架构与剪贴板隔离，原生 MSVC 自检后做日常回归。ARM64 与 x64 仿真分组|
|独立 Windows 真机|待测|同一版源码做[独立复核](windows.md)，尤其是权限、焦点、插入、读进程回收和合计资源|

## 已核对的 Mac 包

Mac14,5，原生 arm64，macOS 27.2.1（26B131），Xcode 27.3（27C47），SDK 27.3，Rust/Cargo 1.101.0，`aarch64-apple-darwin`。交接目录 8 项 SHA-256、bundle 完整性、Git 对象和起始 HEAD 均核对通过。缺失的 Cargo 依赖按当前宿主与锁文件补齐，未改锁文件。另按脚本固定摘要取得两个 CPUI 原包，复放 27 个文件的源码差异，逐文件一致。

|对象|SHA-256|
|---|---|
|本地签名应用内的 `Contents/MacOS/Cliploom`，5,368,576 字节| `519de6500872acdd3fbdf7fde64f9974a065dd7d54e4eb39a1de30a80927a109` |
|Cargo.lock| `550da30b404944f9ee05879bac40e9b94d47babf82b9e35845848243259e22b0` |
|CPUI 0.4.3 与 cpui-render 0.4.3 本地差异| `71550f77455bad924cd7e5c33a2c0c69d3a444bc3aa98ea6c2ebdfaef23b1ca1` |

保留包位于 `dist/macos/Cliploom.app`，没有安装或公证。单个 arm64 Mach-O，17 条依赖都来自系统。包标识为 `org.cliploom.desktop`，`LSUIElement=true`，图标与源码逐字节相同。plist 和 Mach-O 的最低系统版本均为 11.0，尚未在该版本启动。严格签名核验通过，ad hoc + hardened runtime，无附加 entitlements。对副本分别设置错误的完整版本、指定不匹配的构建号、移除图标及声明，三个签名有效的反例均被验包脚本拒绝。

**复现条件。** 此机单独切换 `RUSTC_WORKSPACE_WRAPPER` 的未设置与空值时，包内程序摘要不同。下列命令对齐自检的空值设置，并将编译器记录的本机用户目录映射为固定前缀。仅在本次构建子进程中使用。相同设置下，保留包、临时自检复核副本、中文与空格路径下独立构建的包逐文件一致。换路径、工具链或签名后先核对实际文件和授权主体。

```sh
(
  export RUSTC_WRAPPER= RUSTC_WORKSPACE_WRAPPER=
  export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=/cliploom/build"
  export CARGO_NET_OFFLINE=true CLIPLOOM_SIGN_IDENTITY=- CLIPLOOM_BUILD_NUMBER=1
  /bin/bash scripts/check-m0-macos.sh --build
)
/bin/bash scripts/package-macos.sh --verify
shasum -a 256 dist/macos/Cliploom.app/Contents/MacOS/Cliploom
```

自检创建并清除临时包。只有需要生成新包时，才在相同的子进程环境里运行 `/bin/bash scripts/package-macos.sh`，它会替换项目内已有的有效应用包。

## 回归与原生缺口

Mac 端 rustfmt、Clippy 全目标警告即失败、离线常规测试及干净源码自检通过。常规测试 9 组共 175 项，未计入 3 项默认忽略的用例。另单跑两项无桌面的具名专项，分别通过。需要隔离会话的命名板用例保留待测。

|用例|本轮证据与修补|尚待真机核对|
|---|---|---|
|T01–T02 首开与授权|[正式面板离屏测试](../../native/offscreen.rs)使用内存 Host，试用、搜索、模拟复制和设置的适配层及控件系统读写均为 0。Tab 拆分输入、组字结束和带修饰的回车或空格不再误开记录。首开时原有内容未入库|系统授权提示与撤权、中文输入法候选、菜单及真实读屏|
|T03 面板与常驻|Foundation 合成对象验证状态栏可见性通知与解除。Windows 不再将缺少 Explorer 重启通知的托盘算作唯一可靠入口。修复短屏底栏、窄屏设置重叠与单列卡片无法用鼠标翻页|实际菜单、托盘、热键冲突、显示器、重开、休眠和锁屏|
|T04–T05 采集与保护|[未发布的 AppKit 对象](../../native/platform/macos/board/unpublished.rs) 5 项通过。同一类双格式提供方，仅取文本和同时取两种格式时，文本/HTML 请求数分别为 1/0、1/1。敏感标记和多项均为 0/0。模拟撤权和换代均拒绝半份结果。离屏界面核对遮盖、去除 HTML、辅助树与模拟锁屏清空|实际粘贴板归属与权限、挂起提供方、来源排除及跨应用复制|
|T06 复制与发送|内存 Host 中的旧卡经明确确认只复制一次，纯文本、无发键。修复松键前切换面板、队列满、回焦中收起、辅助点击与重绘抢先。Windows 先拒绝已识别的只读和密码 EDIT|真实目标是否插入、次数及旁框变化，特别是写入后未插入|
|T07 过期写回|刷新固定当时代次，异步代次不再授权旧选择。冲突当时无可靠代次则禁用替换。第 19 秒确认、写入时已超过 20 秒的合成反例，修补前覆盖了新内容，修补后实际写入 0 次|系统写入临界区和撤权时序。Mac 最后核对与系统写入之间仍有竞争窗口|
|T08 资源与响应|下表仅计 CPUI 离屏开合和内存搜索|原生冷启动、首次与热唤、600 秒收起、恢复、压力、退出及 Windows 父子合计开销|

### 投递结果如何判定

每轮先做手动正对照。对同一份构建、同一接收器，分别记录操作前和结算后的「运行状态」增量。启用 `--m0-counters` 时，正常退出可从可用的标准输出取得累计计数。退出前尚未返回的工作可能不在快照里。

|观察|含义|
|---|---|
|`adapter_writes`|进入适配层的写入请求，仍可能被拒绝|
|`verified_writes`|工作线程确认写后代次、归属与格式匹配。未读回正文，之后也可能再次换代|
|`dispatched`、`send_unknown`|完整发键请求、部分或不确定发键。剪贴板本身状态不明另看回执|
|外部接收端|独立记录系统内容是否匹配、原框插入次数、其他框变化。观察不到的阶段标未知，不由前一列推算|

Windows 适配器测试模块用本机已缓存且摘要与锁文件一致的 Windows 绑定做了 Mac 宿主离线类型检查和 Clippy，从该版源码抽取的三个纯判定测试通过。新夹具的纯 C11 计数测试与 UBSan 通过。尚未在 Windows 上执行 PowerShell、编译链接 MSVC 主程序及诊断窗口、运行真实接收测试。

保留[归档 EDIT 组和独立诊断组](../../tests/fixtures/windows-edit/README.md)。诊断只观察自有控件，分别计 V、修饰状态、粘贴字符、粘贴消息、编辑通知及匹配变化。隔离 Rust 接收器要求单次非重复 V 与精确结果，继续观察 3 秒，并检查其他测试框。同步消息或两次采样之间的短暂变化仍可能漏掉。

原 [Wine 对照](validation.md)的旧 EDIT 15/15、Unicode EDIT 5/15、记事本 6/12 仍各自独立。部分 V 到达时没有满足 Ctrl+V 判据是待复核线索。真实 Windows 是否复现及原因均待验证。发键节奏保持不变，禁止自动补发或循环抢焦点。

## T08 离屏压力补测

同版 release **测试程序**，单进程中每轮新建一个内存会话。每轮复用同一个 1120 × 380、1 倍缩放的 CPUI 离屏上下文和三个缓冲区。24 条合成双格式记录共 8,387,232 字节。每轮先预热 5 次，再计 100 次。每次从合成面板事件到正确卡片与复制按钮就绪，核对旧辅助动作失效、撤销不带回前次查询。搜索从输入查询到正确结果出现在辅助树。收起计至查询清空且辅助树只剩窗口根节点。计时包含测试断言，按第 ⌈n × p⌉ 个样本取分位，单位毫秒。

|轮次|有效开合及搜索|重开 P50 / P95|搜索 P50 / P95|最慢搜索|收起 P95|
|---|---:|---:|---:|---:|---:|
|1|100/100|0.390 / 0.426|26.424 / 26.625|27.296|0.004|
|2|100/100|0.401 / 0.458|26.429 / 27.036|27.473|0.005|
|3|100/100|0.417 / 0.502|26.500 / 28.221|29.810|0.008|
|合计|300/300|0.400 / 0.472|26.443 / 27.772|29.810|0.007|

每轮适配层仅有 24 次合成读取、0 次写入、0 次队列丢弃，控件系统读写和发键均为 0。此层未创建系统窗口，耗时不含真实按键、系统激活、粘贴板服务及显示器呈现。不能据此判定原生热唤达标。

测试二进制 SHA-256 为 `4a9c16e446802a84d203aedbb9d4eb8757880647bc97f4815c8c6caeabc24c91`。逐次记录在仓库外的 `m0-local-evidence-87bbf8e/mac-arm64-offscreen-matched.csv`，含预热共 315 行数据，SHA-256 为 `cdc962b5f223678791c27625d4bf79199d7e1e29aa8b737308dec727a1712a5d`。此前另一构建口径的同版测试搜索 P95 为 27.305 毫秒，单独保存，未并表。

### 单独复跑无桌面专项

在已补齐依赖的 Mac 上，只运行以下具名测试。各自应出现 `1 passed`。压力组另核对 315 行以 `M0_OFFSCREEN,` 开头的纯数值样本，序号 0 至 4 是预热。

```sh
triple=$(rustc -vV | awk '/^host: / {print $2}')
cargo test --frozen --target "$triple" --test submission \
  replacement_expires_while_waiting_to_write -- --ignored --exact
(
  export RUSTC_WRAPPER= RUSTC_WORKSPACE_WRAPPER=
  export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=/cliploom/build"
  export CARGO_TARGET_DIR="$PWD/.stage/macos" MACOSX_DEPLOYMENT_TARGET=11.0
  cargo test --frozen --release --target "$triple" --bin cliploom \
    offscreen::repeated_reopen_and_search_at_history_limit -- --ignored --exact --nocapture
)
```
