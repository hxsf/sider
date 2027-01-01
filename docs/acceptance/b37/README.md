# B37 · 资料库、覆盖确认和组合负载

[应用源码 3e114e8](https://github.com/hxsf/sider/tree/3e114e88eb31de2dd6785532b42abfe2b35a9174) · 0.5.0-alpha.27 · [使用说明](../../m1/README.md) · [M0](../../m0/progress.md) · [M1](../../m1/progress.md)

**资料库现在能从多行代码中显示实际字段。** 紧凑窗口也会等覆盖结果返回，才说明这次有没有写入。搜索一批记录时，同一份长文只查一次，来源仍逐条判断。

## U05 · 选到正确的代码

| 旧版首行只有括号 | 新版在标题显示字段，保留收藏位置 |
|---|---|
| ![Mac 旧代码离屏，第一条为方括号，第二条为大括号。](images/before-code-small.png) | ![Mac 新代码离屏，可分别看到海盐和雪松。](images/mac-code-small.png) |

**Mac 实包**　在临时记录中依次复制三段合成 JSON。[快捷面板](images/mac-code-shelf.png)显示来源图标和代码。打开资料库，点第二条「雪松」，核对右侧原文后点「复制纯文本」。独立程序逐字节核对，缩进、引号和换行与第二条完全相同。[资料库继续打开](images/mac-archive-copied.png)，没有自动选中下一条。[退出计数](macos-counters.txt)为保存 3 条、核实写入 1 次、发键 0 次。快捷面板中的单行代码仍可能在字段名中间换行。

![Mac 实包从列表选中雪松，右侧仍是原文。](images/mac-code-selected.png)

[列表代码](../../../native/ui/archive.rs)只使用已有摘要。对于独占一行的起始括号，查找下一行可辨认的文字。窄列中的单行片段可按引号外的逗号折为两行，各自截短。[交互检查](../../../native/offscreen/archive.rs)核对点击第二行能打开对应原文，带转义引号的值不会在内部逗号处拆开，超长英文串不会挤走收藏按钮，收藏也不更改选中项。不同代码仍可能有相同摘要，复制前可核对详情。

| 离屏对照 | Mac | Windows ARM64 |
|---|---|---|
| U05 同类样本 | [上次手动动作](images/mac-archive.png) · [系统应用图标](images/mac-archive-icons.png) | [上次手动动作](images/win-archive-u05.png) |
| 多行数组、对象和紧凑代码 | [1244 × 627](images/mac-code-wide.png) | [1244 × 627](images/win-archive-wide-code.png) · [860 × 360](images/win-archive-compact-code.png) · [360 × 425](images/win-archive-narrow-code.png) |

## T07 · 核实后再报告覆盖结果

旧版已经交出写入任务，紧凑界面却把不能重复使用的按钮当成了过期确认。[回归用例](../../../native/offscreen/read/replace.rs)让合成剪贴板完成一次写入，先绘制一帧，再让界面接收写入回执。在 768 × 324 旧版中，写入核实次数为 1，界面同时显示「本次没有写入」。新版的两个布局共用等待页，回执到达前不报告失败或成功。

| 修补前的合成窗口 | 修补后同一时刻 |
|---|---|
| ![旧版误报本次没有写入。](images/before-compact-pending.png) | ![新版只表示正在核对剪贴板。](images/after-compact-pending.png) |

**Windows 实包**　独立程序复制 A，再于[预览 A](images/win-preview.png)期间复制 B。点复制时先[保留当前内容](images/win-b-conflict.png)。选「仅复制旧结果…」后，[第二次确认默认返回并保留](images/win-b-confirm.png)。这一轮明确点「覆盖并仅复制」。[面板提示已复制](images/win-copied.png)，外部程序回读为 A。[刷新后仅有 B 和 A 两条](images/win-after-refresh.png)，没有自动选中或重复入库。[退出计数](windows-counters.txt)核实写入 1 次、保存 2 条、发键 0 次。

实包证实了写入最终结果。等待中的单帧由 Windows 测试程序控制时序绘制，另见[确认页](images/win-confirm-compact-confirm.png)、[紧凑等待页](images/win-confirm-compact-pending.png)、[最小窗口](images/win-confirm-small-pending.png)和[客机同尺寸](images/win-confirm-guest-pending.png)。[B36 再次复制 C](../b36/README.md#手动排序与冲突)仍由原来的确认作废逻辑处理。写后发键前的换板需另验。

## T03 · 停用后从哪里恢复

两端临时目录各执行一次。停用面板键并保存后，收起面板。按原组合均未呼出。通过常驻入口返回设置，恢复默认并保存，再用原组合实际收起、重新呼出。

| 操作 | macOS 27 | Tiny11 |
|---|---|---|
| 停用后 | [未设置](images/mac-unbound.png) | [未绑定](images/win-unbound.png) |
| 打开面板 | [菜单栏的显示与收起](images/mac-status-menu.png) | [点托盘图标后打开](images/win-from-tray.png) |
| 恢复默认 | [⌥V](images/mac-restored.png) | [Alt + V](images/win-restored.png) |

与 [B36 的改绑和系统粘贴键检查](../b36/README.md#快捷键与临时记录)分开。没有改动宿主键位或直接增强开关。

## T35 · 多次复制同一篇长文

用交替的两种来源构造 32 次独立复制，共用一篇 2 MiB 正文。以前按事件逐份计入扫描额度，查询结尾只出现一次的文字时，分 32 批读取同一正文 32 次。现在只需 **1 批、1 次正文读取**，仍按原顺序返回 32 次事件。只按来源查找时，每条记录分别核对来源。两台客机均通过[存储检查](../../../native/storage/db/tests/lazy/shared.rs)和[会话交错检查](../../../native/session/live/arrival.rs)。

每批最多 32 条事件、2 MiB 独立文字，复用仅限同一批中相同内容号和相同保护范围的正文命中结果。撤回、长度与逐条身份仍核对，遮盖检查仍逐条计入额度。上面的次数不能推及跨批检索或独立长文。

| 千条互不相同的磁盘记录 | [Mac 原始记录](macos-large.txt) | [Windows 原始记录](windows-large.txt) |
|---|---|---|
| 打开库，不读正文 | 105.901 ms | 125.755 ms |
| 完整检索尾部，读 950 份正文 | 89.787 ms | 216.224 ms |
| 按共同来源检索，不读正文 | 0.366 ms | 0.392 ms |

每端各 1 轮，含 50 条 HTML 与 50 张图。全文搜索耗时为存储层单次读完 32 批的时间。两端删除 1 条后重开，均为 999 条，删除项不再命中。

## 双端交付

- [组合负载和短测](mixed.md)列出两端的逐组计时、实际重叠以及独立复算命令。组字、搜索命中和 Esc 清空三个阶段 P95 均小于 3 ms。输入为测试程序合成。
- [常规测试分组](suites.csv)包括 10 组。开发机和 macOS 客机各 824 通过、54 默认忽略，Windows 客机 808 通过、52 默认忽略。均为 0 失败。格式和 Clippy 通过。另测具名板、重开、原生入口、独立接收器、延迟提供方与图片，未重复加到常规总数。
- [系统图标和主色](images/mac-system-icons.png)为 Mac 离屏实绘。与 B36 比较，30 页离屏主图仅 U05 有变化。另有 U05 的图标补图和 140 个附加场景中的 1 个资料库画面变化，已逐张查看。新增覆盖确认与等待共 8 个画面。4 个即时提示仍以 [B32](../b32/README.md#短时提示与插入)为准。
- Mac 解包后逐文件比对，B28 更新在独立目录核对安装及备份，已有实例运行时拒绝覆盖。Windows 检查 ARM64 程序、图标、依赖和压缩包内容。

| 交付文件 | SHA-256 |
|---|---|
| Cliploom-M1-Daily-arm64-B37.zip | `727975623de2b1745fedb7ea91f81dfb95ac943297c2690e8c74b8412beb05fe` |
| Cliploom-M1-Daily-ARM64-B37.zip | `6be81913074bd9f4bef70cc9374ce6499903f38ff8818a6cbae45e8d20bb4765` |

M0 与 M1 仍有原生组合待验。两台测试机均为 ARM64 客机，Windows 系统只有英语输入法。独立 Windows 硬件、系统中文候选、多屏缩放与读屏操作等未并入本次结论。
