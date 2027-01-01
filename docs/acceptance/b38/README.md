# B38 · 连续搜索与代码卡片

[应用源码 d946f4b](https://github.com/hxsf/sider/tree/d946f4bd2e8ab3f0b86dded9c34594f11cece42c) · 0.5.0-alpha.28 · [日用指南](../../m1/README.md) · [M0 进度](../../m0/progress.md) · [M1 进度](../../m1/progress.md)

**继续输入搜索词时，应用可以跳过刚才已确定不匹配的长文。** 如果一次检索未完成，页面保留关键词并提供重试。资料库、分组和删除确认会显示同一条代码的首个有效字段，方便核对。

## T01 · Windows 从首开到重启

在 Tiny11 ARM64 客机新建专用目录，使用打包程序和合成文字。

1. 另一进程在启动前预置一段文字。首次打开点[暂不开启](images/win-first.png)，用 Alt + V 重新呼出，再进入[试用示例](images/win-demo.png)。在该页依次按 Ctrl + V、Shift + Insert 和 Ctrl + C。示例内容保持不变。
2. 返回后选「在本机保留历史」。[新库为 0 条](images/win-just-enabled.png)，预置文字没有进入历史。外部程序再复制两段 JSON 和一条长记录，[列表依次显示三张卡](images/win-shelf.png)。
3. 核对完下面的操作后正常退出 Cliploom。另一程序在此期间放入含 `While-Closed` 的新文字，再从同一目录重开。客机操作系统保持运行。[仍为原来的 3 条](images/win-reopened.png)，搜索 [while](images/win-closed-not-found.png) 没有结果，换成 [cedar](images/win-reopened-hit.png) 可找回原记录。

[首次进程](windows-counters.txt)的控件读写均为 0，整轮正文请求 5 次、保存 3 条、核实写入 1 次。[重开进程](windows-reopened-counters.txt)启动时已恢复记录，正文请求、写入和新增均为 0。全程关闭记录与右键菜单的独立对照见 [B35](../b35/README.md)。本次未以 Mac 正式包和已有历史库重复整个流程。

## T10 · 从三个结果缩到一个

在 Windows 实包用 Ctrl + F 搜索。[d 命中 3 条](images/win-query-d.png)，继续键入 [del 只剩长文](images/win-query-del.png)，输入 [deltax 时确实没有匹配](images/win-query-empty.png)。退格到 [delta](images/win-back-delta.png) 后找回同一条记录。按回车进入结果，再按空格[查看原文末尾](images/win-full-match.png)。命中词位于 743 字节原文的末尾，超出卡片摘要，卡面仍显示开头。

### 连续输入时少读多少

以下为[固定分片时序的 SQL 检查](../../../native/session/live/arrival/refine.rs)。数值为读取正文字段的次数，均未读取 HTML 或图片。

| 样本 | 实测 |
|---|---|
| 四次复制中两次同文不同来源 | 「终」读 3 份，「终端」读 1 份，命中的两次复制顺序不变。继续输入「终端备」时只剩正文命中，原本仅来源命中的记录也重新核对了正文。 |
| 68 份长文，第二批回执尚未收到时改词 | 从 `q` 改为 `Ｑ8`。第一批中已排除 31 份，其余 37 份全部重查，保留 3 个结果。迟到回执不会改写新列表。 |
| 再从三个结果继续缩小或退格 | `q8z` 读 3 份后保留 1 个结果。退格回 `q8`，重新查 68 份，恢复到 3 个结果。 |
| 已完成且没有匹配 | 在同一范围内继续加字仍无匹配时可读 0 份。失败、撤回或刷新后重查。 |

[查询控制](../../../native/session/details.rs)只在同一页、同一有效授权、同一事件对象下使用已核实的未命中结果。比较的是归一化后的子串关系，处理过组合重音、日文浊音、大小写与全半角变化。[存储端](../../../native/storage/db/reads.rs)分别核对文字和来源，只返回未命中事件的弱引用。跳过、已删除或尚未完成的记录不能算作未命中。收起面板、清空关键词、切换资料库、换组或刷新都要丢弃原有判断。

### 搜索失败与没有匹配

![B38 离屏示例。搜索未完成时保留日程一词，出现重试搜索。](images/mac-retry-light.png)

[旧画面](images/before-retry-light.png)在底部报告检索失败，中间却说没有结果。现在可点「重试搜索」，也可在搜索框按回车。重试不会刷新到后来复制的记录，不会自动选卡，不会复制或发键。若输入法仍在组字，回车留给输入法。

协调器用受控失败回执验证状态，界面用[合成失败状态](../../../native/offscreen/search/retry.rs)和实际内存库重试验证。恢复时结果为空，迟到的重试点击也无法代替清除搜索。以下为两端 CPUI 测试程序实绘，没有人为损坏真实资料库。

| 窗口 | Mac | Windows ARM64 |
|---|---|---|
| 浅色快捷面板 | [常规](images/mac-retry-light.png) · [最小](images/mac-retry-small.png) | [常规](images/windows-retry-light.png) · [最小](images/windows-retry-small.png) |
| 深色快捷面板 | [紧凑](images/mac-retry-dark-compact.png) | [紧凑](images/windows-retry-dark-compact.png) |
| 资料库 | [宽屏](images/mac-retry-archive.png) · [最小](images/mac-retry-archive-small.png) | [宽屏](images/windows-retry-archive.png) · [最小](images/windows-retry-archive-small.png) |

## U01、U05 · 看清正在操作哪一条

**Mac 实包**　[同一组输入在 B37 的表现](../b37/images/mac-code-shelf.png)中，第三张卡把 padding 拆成两半。B38 优先在引号外的逗号后换行，适合完整的单行代码。超长单个字段仍可能换行或省略。

![B38 Mac 客机快捷面板。三个来源图标对应终端，第三条保留了完整的 padding 字段。](images/mac-shelf.png)

[选中「雪松」](images/mac-selected.png)后点删除，[确认页也显示「雪松」](images/mac-pending-delete.png)。点取消，仍为原来的第二项。再点[复制纯文本](images/mac-copy.png)，独立程序回读与原始缩进和换行逐字节相同。[Mac 退出计数](macos-counters.txt)为保存 3 次、核实写入 1 次、发键 0 次。

**Windows 实包**　从[资料库](images/win-library.png)点开[第二段代码](images/win-code-selected.png)。[分组](images/win-code-group.png)和[删除确认](images/win-code-delete.png)都能辨认 `cedar`。取消后[复制并回到原列表](images/win-code-result.png)，外部程序按原始 CRLF 和全部内容核对通过。两端均未实际删除这条测试记录。

| 离屏场景 | Mac | Windows ARM64 |
|---|---|---|
| 紧凑快捷面板 | [修补前](images/before-code-compact.png) · [修补后](images/mac-code-compact.png) | [浅色](images/windows-code-compact.png) |
| 深色卡片和选中提示 | [紧凑](images/mac-code-dark-compact.png) · [系统图标](images/dark-code.png) | [紧凑](images/windows-code-dark-compact.png) |
| 管理与删除 | [修补前](images/before-code-delete.png) · [常规](images/mac-code-delete.png) · [窄屏分组](images/mac-code-narrow-group.png) · [窄屏删除](images/mac-code-narrow-delete.png) | [分组](images/windows-code-narrow-group.png) · [删除](images/windows-code-narrow-delete.png) |

[同类对照测试](../../../native/offscreen/archive/code.rs)还核对转义引号和字符串内的逗号，摘要仍限 512 字节。0.2 原稿的 30 页离屏主图与 B37 对应文件摘要一致，主色对照里的深色补图已更新。[Mac 图标样本](images/system-icons.png)使用系统图标与合成记录。

## T03、T07 · 快捷键与提交

- **系统注册冲突**　[Mac](../../../native/desktop_macos/hotkey.rs) 和 [Windows](../../../native/platform/windows/clipboard.rs) 各在一个测试进程中使用两个独立注册对象。占用候选键时改绑失败，旧键仍有效。放开候选键后改绑成功，旧键可重新注册。释放新键后，测试对象能重新取得新键。只验证注册与释放，没有模拟另一常驻程序的实际按键。
- **写后又换板**　[提交测试](../../../tests/submission.rs)在后台写入线程确实核实一次写入后，暂缓主线程处理回执。把合成板换为带 HTML 的 C，暂不发变更通知。结算时保留 C，发送入口调用 0 次，不回滚、不重试。未换板的对照调用 1 次。两端均以测试平台适配器控制临界时序，没有把结果算作系统实际发键或接收。

[Mac 两项输出](macos-native.txt) · [Windows 两项输出](windows-native.txt) · [B37 Windows 实包覆盖回读](../b37/README.md#t07--核实后再报告覆盖结果) · [B30 原生接收器](../b30/README.md)

## 自动化与交付

[10 组常规检查](suites.csv)在开发机和 macOS 客机各通过 840 项、默认忽略 56 项。Windows 客机通过 824 项、默认忽略 54 项。三处均为 0 失败。格式检查和 Clippy 通过。原生专项与导图另计。Mac 独立窗口定位检查实测左右各 16 点，底边距工作区 12 点，外角半径 19 点，有阴影。

| 测量 | macOS 27.3.1 ARM64 | Tiny11 10.0.22621.1265 ARM64 |
|---|---|---|
| 短测热唤 / 搜索 P95 | [7.290 / 2.295 ms](macos-burst.txt) | [4.141 / 2.876 ms](windows-burst.txt) |
| 短测呈现 / 未呈现回调 | 767 / 79 | 770 / 0 |
| 组合负载组字 / 搜索 / 清空 P95 | [2.332 / 3.051 / 2.345 ms](macos-mixed.txt) | [1.212 / 2.761 / 1.469 ms](windows-mixed.txt) |
| 各阶段与写盘有交集的组数 | 20 / 20 / 20，同组均重叠 20 | 5 / 20 / 13，同组均重叠 2 |
| 千条磁盘库打开 / 首次尾部检索 | [100.977 / 84.601 ms](macos-large.txt) | [124.897 / 173.975 ms](windows-large.txt) |

两端分别为 4 核、约 8 GiB。短测沿用 5 次预热、100 次计时、2 秒隐藏。另做各 20 组[组合负载](../b37/mixed.md)，两个系统使用原生窗口、合成组字、内存库及独立文件同步。未呈现回调不能直接换算为物理掉帧。首次尾部检索各读 950 份不同正文，本次改动不跳过首次扫描。

```sh
python3 -IB scripts/check-mixed-load.py docs/acceptance/b38/macos-mixed.txt docs/acceptance/b38/windows-mixed.txt
```

| 试用包 | SHA-256 |
|---|---|
| Cliploom-M1-Daily-arm64-B38.zip | `a76e42d3034fe5b3155bc4a67a4122ee98c15b251d604fd80856258d2dfaba1c` |
| Cliploom-M1-Daily-ARM64-B38.zip | `316bad350dcea81d5bf3f74412a25b3836c7a61cf8afc75ab6cb7d19c17f7ab4` |

安装包已解压比对。Mac 从 B28 到 B38 的更新用独立目录验证了旧版备份和运行中拒绝替换。两台客机都已正常关机。M0 和 M1 的完整签收仍缺部分原生组合，尤其 Windows 系统中文选词、读屏、混合缩放多屏与睡眠恢复。Windows 暂无独立真机。
