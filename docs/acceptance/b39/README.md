# B39 · 搜索、重开与两项原生失败

**本轮未发布为日用版。** [应用 d0fea99](https://github.com/hxsf/sider/tree/d0fea993267f3ffac2f60cf129d35c7b98fcf003) 在单独的 Mac 原生检查中失败两项。快捷键不可用时，界面同时移除了卡片序号。[原生流程](../../../native/desktop_macos/driver.rs)在非激活窗口寻找未选中的卡片时，`--named-smoke` 和 `--named-flow` 均停在 `missing unselected card`。[原始结论](macos-session.txt)保留失败标记。这两项未计入常规套件。Windows 双列最窄样本另有匹配提示被截短，见下表。

## T01、T12 · Mac 实包在同一份本机库重开

使用 macOS 27.3.1 ARM64 专用客机，运行打包程序。先将客机原有测试目录移到同一卷保留，使用全新的应用数据目录。测试后退出所有本轮进程，核对设备号和目录标识，恢复原测试目录。没有使用旧库做升级测试。

1. 独立程序在启动前放入一段合成文字。[首开](images/mac-first.png)选「暂不开启」，再用 ⌥V 呼出，在[示例页](images/mac-demo.png)按 ⌘V 与 ⌘C。返回后启用本机历史，[列表从空白开始](images/mac-fresh.png)。
2. 用终端复制长文和网址，再从 [Receiver 的 Copy URL](images/mac-receiver.png) 复制相同网址。接收器沿用 B29 窗口标题，复制链接 1 次、失败 0 次。两条网址[分开显示](images/mac-three.png)。搜索 [del](images/mac-full-match.png) 命中长文后段。清除搜索，⌘2 选中终端那一条，再明确复制。外部回读与原网址一致。
3. 退出 Cliploom，在应用关闭期间另复制一段带 `While-Closed` 的文字，再打开同一程序。[原三条都在](images/mac-reopened.png)，[rec](images/mac-rec.png) 命中 Receiver 一条，[term](images/mac-term.png) 命中终端两条，[while](images/mac-no-backfill.png) 未命中。这里重启的是应用，客机一直运行。

[首个进程](macos-counters.txt)共读 3 次、保存 3 条、核实写入 1 次，不能用这个总数拆分每个阶段。[重开进程](macos-reopened-counters.txt)已在记录，读取、写入、保存和发键次数均为 0。[运行阶段与接收器计数](macos-session.txt)另列。显示的应用名仅用于辨认来源，不构成剪贴板所有权证明。

## T10、T11 · Windows 实包

同一台 Tiny11 ARM64 客机，用独立本机库复制[三条记录](images/win-initial.png)。在搜索框输入 [del](images/win-body.png)，长文卡显示「全文匹配」，无数字键。此时按 [Ctrl + 1](images/win-digit-field.png) 不会选卡。[回车进入结果](images/win-entered.png)后才出现选中标记和快捷键。

![Windows 实包在输入中给出全文匹配和回车提示。](images/win-body.png)

清除后输入 [pow](images/win-source.png)，三条都显示「来源匹配」。进入[资料库](images/win-library.png)保留查询。选中[第二条](images/win-cedar.png)并复制后，由外部程序逐字核对包含 CRLF 的全文。[退出计数](windows-counters.txt)正文请求 6 次、保存 3 条、核实写入 1 次、发键 0 次。本机库重开对照见 [B38](../b38/README.md)。

## 对照与边界

下图均为合成内容的 CPUI 离屏实绘。浅色列表中同时存在仅正文后段命中、来源命中和可见正文命中。图中没有用额外正文补齐摘要。

| 状态 | Mac | Windows ARM64 |
|---|---|---|
| 浅色 | [宽屏](images/mac-light.png) · [紧凑](images/mac-compact.png) · [窄屏](images/mac-narrow.png) | [宽屏](images/windows-light.png) · [紧凑](images/windows-compact.png) · [窄屏](images/windows-narrow.png) |
| 两列、已选、无匹配 | [两列](images/mac-dense.png) · [选中](images/mac-selected.png) · [空](images/mac-empty.png) | [两列截短](images/windows-dense.png) · [选中](images/windows-selected.png) · [空](images/windows-empty.png) |
| 深色 | [宽屏](images/mac-dark.png) · [紧凑](images/mac-dark-compact.png) · [刷新](images/mac-refresh.png) · [收藏后](images/mac-starred.png) | [宽屏](images/windows-dark.png) · [紧凑](images/windows-dark-compact.png) · [刷新](images/windows-refresh.png) · [收藏后](images/windows-starred.png) |
| 资料库 | [宽屏](images/mac-archive.png) · [窄屏](images/mac-archive-small.png) | [宽屏](images/windows-archive.png) · [窄屏](images/windows-archive-small.png) |

开发机与 Mac 客机各通过 857 项，Windows 客机 841 项，均为 [10 组常规套件](suites.csv)。[到期检查](../../../native/session/live/arrival/expiry.rs)使用可控时钟跨过 30 天期限，覆盖迟到查询、清空关键词、合并计数、收藏、预览释放与新增项，未作 30 天实机长测。

| 专项 | Mac | Windows |
|---|---|---|
| T03 注册冲突与 T07 合成板换代 | [结果](macos-native.txt) | [结果](windows-native.txt) |
| T08 短测热唤 / 搜索 P95 | [7.224 / 2.484 ms](macos-burst.txt) | [4.884 / 2.857 ms](windows-burst.txt) |
| 20 组组合负载，合成输入 | [逐组数据](macos-mixed.txt) | [逐组数据](windows-mixed.txt) |
| 千条独立记录的磁盘库 | [取回与检索](macos-large.txt) | [取回与检索](windows-large.txt) |

T03 是同进程两个独立系统注册对象。T07 是真实协调器与合成测试端点。负载定义、写盘交集与统计见 [B37](../b37/mixed.md)。两台客机均已关机。
