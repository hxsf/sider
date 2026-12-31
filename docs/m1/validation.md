# B10 · 本机历史实测记录

2026 年 12 月 31 日，源码 `b1d651a`，版本 `0.5.0-alpha.1`。本页只记录构建 10，范围对应 [0.3 第 23 节](../0.3/06-integration.md)的 C 阶段第一批功能。

**在 macOS ARM64 和 Tiny11 ARM64 两台虚拟机中，退出应用再打开同一份程序后，均能找回已收藏的 Alpha，复制后脚本回读通过。** 本轮验证了同一用户、同一应用的正常重启。系统重启、换用户或换签后的恢复仍待验证。

[试用步骤](README.md) · [构建环境](build.md) · [验收工作簿](../0.2/Cliploom-Backlog.xlsx)

## 两端实际操作

使用隔离账户和系统剪贴板，输入均为合成文字。两端先完成下方五组测试，再启动打包程序。选择「在本机保留历史」，收起面板后让脚本依次复制三条样本，重新呼出并给第一条加星。两端均点面板电源图标退出，再启动同一份程序，进入「收藏」，重新选中 Alpha，点「复制纯文本」。

|核对项|macOS ARM64 客机|Tiny11 Windows ARM64 客机|
|---|---|---|
|前两条|依次为 `M1-Alpha-4731`、`M1-Beta-8620`|同左|
|最后一条|带查询参数和锚点的 example.com 链接|文字 `M1-Gamma-2916`|
|重开后|收藏页显示一条 Alpha|收藏页输入 `al`，命中一条 Alpha|
|复制后回读|脚本用 `pbpaste` 取值并比对，PASS|脚本用 `Get-Clipboard -Raw` 取值并比对，PASS|

|Mac 重开后的收藏页|Windows 重开后在收藏页搜索|
|---|---|
|![Mac 客机的收藏页，显示合成记录 M1-Alpha-4731](assets/mac-restored-star.png)|![Windows 客机在收藏中输入 al，命中 M1-Alpha-4731](assets/windows-restored-search.png)|

最后写入剪贴板的样本与 Alpha 不同。上图记录了重开后的检索结果，脚本另行核对再次复制的内容。Mac 的命令替换会去掉末尾换行，Windows 的 `Trim()` 会去掉首尾空白，随后区分大小写比较。本次判据限于样本文本匹配，未检验字节级空白保留、自动发键或目标应用插入。

回读通过后，分别在两台客机里用面板快捷键重新呼出。下图为面板上部，仍显示原来的三条记录，Alpha 的星标仍在。

|Mac · Control + Option + V|Windows · Ctrl + Alt + V|
|---|---|
|![Mac 重新呼出后显示链接、Beta 和带星标的 Alpha](assets/mac-reopened-history.png)|![Windows 重新呼出后显示 Gamma、Beta 和带星标的 Alpha](assets/windows-reopened-history.png)|

## 自动测试与证据范围

**Mac 开发机** 选择性测试共 224 项通过，0 失败，7 项忽略。含 Rust 库单元测试 42、主程序与离屏界面 25、采集 17、CPUI 隔离 8、历史 9、键盘 7、本机历史集成 4、生命周期 66、运行时 12、提交 34。忽略项包括命名剪贴板专项、离屏压力、图像导出和长时确认检查。

**两台客机** 各自执行同一组 38 项，均为 0 失败。下表按每台客机列出。与开发机测试重复的用例保留各平台结果，不相加为独立覆盖数。

|测试组|每端通过|验证内容|
|---|---:|---|
|[存储事务](../../native/storage/db/tests.rs)|4|临时文件建库、同密钥重开、错误密钥、异常标记、提交取消及写入失败|
|[历史模型](../../tests/history.rs)|9|事件顺序、重复数据共享、保留期、条数和容量、收藏保护|
|[运行时](../../tests/runtime.rs)|12|采集、提交、检索队列与取消，中文、宽度和大小写匹配|
|[本机历史集成](../../tests/library.rs)|4|配置回执前禁采、删除后立即失效、分组与清理、加载不抢示例或设置|
|[CPUI 本机历史](../../native/offscreen/library.rs)|9|离屏操作首次设置、收藏、分组、检索、暂停、删除及清理。另有 1 项图像导出默认忽略|

数据库测试用随机测试密钥，在临时目录对正文、来源、组名和排除项的固定标记做明文抽检。限制 SQLite 最大页数来触发失败，丢弃未完成正常收尾的连接来检查异常恢复。这些结果只覆盖所测文件和时点。客机手动重开程序则走真实用户的钥匙串或 DPAPI。

## 对照验收用例

|用例|B10 已有证据|仍待验证|
|---|---|---|
|T09–T11 · 面板、检索、键盘|新增不改选中项、删除撤销旧选择、搜索取消与刷新、Windows 客机检索|原生中文输入法候选和长按、读屏树、重开首帧及完整键盘路径|
|T12–T13 · 事件和收藏|模型区分来源证据、保护范围及不同 HTML，双端重开找回收藏，离屏分组与改名|两种真实来源复制同文后的重开、两端原生分组全流程|
|T14–T15 · 暂停、到期和删除|暂停后重新建立基线、超 1,000 条、30 天边界、共享内容末次回收、清理保留收藏|两端锁屏与唤醒交错、排队中的清空与长期到期观察。规则暂停依赖 E 阶段|
|T33–T34 · 本地保护与故障|SQLCipher 临时库、错误密钥保留原库、失败事务不发布半条记录、异常标记后暂停|系统钥匙不可用、换签、真实磁盘满、迁移中断、事务中强退及恢复目录全面检查|
|T35 · 资料管理|面板与偏好设置内管理记录和分组，收起后不恢复旧目标或分组草稿|完整资料库、规则来源、模板试填及其撤销与读屏验证|

Windows 是 Mac 上交叉构建的 `aarch64-pc-windows-gnullvm` 版本。原生 MSVC、独立 Windows 真机和 x64 均待验证。B10 未复跑三轮完整性能基准。以往的 [M0 客机记录](../m0/vm-run.md)按原构建号保留。D、E 阶段没有计入本版验收。

## 核对实际文件

本地保留的 B10 文件如下。Mac 应用使用 ad hoc 签名，包内主程序、ZIP 解包后的主程序和客机介质中的主程序散列一致。Windows 客机所用 EXE 与下表 EXE 一致。仓库不附二进制发布包。

|文件|SHA-256|
|---|---|
|`dist/m1/Cliploom-M1-C-arm64-B10.zip`|`488bb224cb62f36b2a29f76ee4ad15e04396a0a9026a83d6087ba7c411edd6ee`|
|`Cliploom.app/Contents/MacOS/Cliploom`|`188bd9ebbc22b04f42a0dc1b72841ebf1a7b4bb6ba61c16fb32990952417113d`|
|`dist/windows/Cliploom-M1-C-ARM64-B10.exe`|`d9b710a69249a8a395de76cb01894e396c028d21aab7381340389ae874e3d94e`|

## 复跑合成测试

使用 `b1d651a` 的独立源码副本，按[构建说明](build.md)备好本机工具链和依赖缓存。在源码根目录运行下列测试即可复核上述五组。测试使用合成输入，不需启用个人剪贴板或访问个人钥匙串。

```sh
cargo test --frozen --lib storage::db::tests -- --test-threads=1
cargo test --frozen --test history --test runtime --test library -- --test-threads=1
cargo test --frozen --bin cliploom offscreen::library:: -- --test-threads=1
```

可另行在 Mac 上导出宽屏、紧凑和窄屏的合成界面。使用新目录，避免覆盖原图。输出与上方真实客机面板截图分开。

```sh
mkdir -p .stage
CLIPLOOM_M1_REVIEW="$PWD/.stage/m1-ui-$(date +%Y%m%d-%H%M%S)" \
cargo test --frozen --bin cliploom offscreen::library::export_library_ui -- --ignored --exact
```
