# B36 · 日用版验收记录

[应用源码 f4ca5b4](https://github.com/hxsf/sider/tree/f4ca5b4021eb91661bb3b52b210b5e41947b9d42) · 0.5.0-alpha.26 · [日用指南](../../m1/README.md) · [M0](../../m0/progress.md) · [M1](../../m1/progress.md)

**B36 解决了清空历史后，尚未开始的旧图片占用唯一等待位置的问题。** [B34](../b34/README.md) 的小屏首开失败和 [B35](../b35/README.md) 的图片清空超时用例均已在两台 ARM64 客机通过。本次仍保持默认仅复制。两端的应用操作限于专用客机和合成样本。

## 清空后马上复制下一张图

Mac 实包中先启用本次记录，接收一条富文本和一个链接，再开启静态图片记录，用客机截图功能复制设置窗口。图像卡、链接和富文本共三条。

![Mac 实包中的三张历史卡片。画面裁切至面板。](images/mac-with-image.png)

点[只清空历史](images/mac-clear-question.png)后，[历史为空，记录继续](images/mac-cleared.png)。再复制另一张窗口截图，[显示 1 条新记录](images/mac-image-new.png)。点刷新，选中后按空格，[预览显示 1934 × 370 的新 PNG](images/mac-image-preview.png)。这验证了从界面清空到重新取图的完整操作。并发时间窗另用下方可控交错检查。

| 已核对的条件 | 结果 |
|---|---|
| 原用例中锁住解码器，清空等待中的 41，再复制 42 | 仅 42 保存，编号未复用。 |
| 让图片处理线程在第一次取任务前等待，41 已排队，清空后发 42 | 修补前 42 被判繁忙。修补后，旧任务与字节额度已收回，42 可以排队。 |
| 保持 42 有效，再重建基线、送 43 | 43 遇到真实繁忙，不能挤掉 42。存储和列表中均只有 42。 |
| 存储回执占用本轮处理预算，普通结果通道已满 | 主循环让出后会续唤，后续串行任务得到处理。 |

[修补](../../../native/runtime.rs)只回收已经失效、仍未取出的图片。已开始的任务继续核对原来的许可。容量与测试超时均未调大。[清空用例](../../../native/session/live/arrival.rs)与[续唤用例](../../../native/session/live/arrival/wake_handoff.rs)在两端常规组中通过，随后单独再跑通过。B35 当时只有超时记录，可控反例能解释这一结果，无法证明当时一定发生了相同交错。

## 快捷键与临时记录

| 阶段 | Mac 实包 | Windows 实包 |
|---|---|---|
| 首次打开，记录关闭 | [⌥V](images/mac-welcome.png) | [Alt + V](images/win-welcome.png) |
| 尝试录制系统粘贴键，保存不可用 | [⌘V](images/mac-system-key.png) | [Ctrl + V](images/win-system-key.png) |
| 重新录制，松键后显示待保存 | [⌥K](images/mac-remap.png) | [Alt + K](images/win-remap.png) |
| Enter 确认，新键实际收起和呼出 | [已更新](images/mac-remapped.png) | [已更新](images/win-remapped.png) |

两套组合只用于本轮临时测试目录，安装包默认值未改。Windows 另在仅本次记录中[启用一条规则](images/win-temporary-rule.png)，锁定客机，重新登录后用刚才录制的键呼出。界面写明[临时规则已清除，记录已关闭](images/win-rule-lock.png)。主动开启本次记录后，[历史为空](images/win-clean-start.png)，[规则为 0 / 64](images/win-clean-rules.png)。本机保留模式的锁屏对照见 [B33](../b33/README.md#两端摘录与重开)。

## 手动排序与冲突

**Mac 调序**　先把链接套用到标题为 Guide 的 [Markdown 模板](images/mac-template.png)。[再转大写](images/mac-two-steps.png)，标题也变成 GUIDE。在[排序窗口](images/mac-order-clean.png)把转大写移到第一步，标出原来的两个序号。[应用并重算](images/mac-recomputed.png)后，只有作为输入的网址变成大写，标题仍为 Guide。这里只用合成网址演示步骤顺序，不建议改写真正网址的大小写。

**Windows 再次变化**　[预览 A](images/win-before-conflict.png)期间外部复制 B，点击复制 A 后出现[冲突页](images/win-b-conflict.png)。选「仅复制旧结果…」后进入[第二次确认](images/win-b-confirm.png)，默认焦点为返回并保留。未确认时复制 C，界面自动[退出覆盖确认](images/win-c-retired.png)。刷新后[依次列出 C、B、A，未选中任何一条](images/win-shelf.png)。独立程序回读 C 一致，应用写入和发送均为 0。

[Mac 退出计数](macos-counters.txt)与 [Windows 退出计数](windows-counters.txt)分别记录保存 4 次、3 次。Windows 正文读取请求 6 次，不能把请求数当作入库条数。两端均未尝试发键，实际目标插入另见 [Mac](../b30/mac.md)和 [Windows](../b30/windows.md)的独立接收器。

## 自动化结果

| 检查 | macOS 27.3.1 ARM64 | Tiny11 10.0.22621.1265 ARM64 |
|---|---|---|
| [10 组常规测试](suites.csv) | 814 通过，0 失败，53 默认忽略 | 798 通过，0 失败，51 默认忽略 |
| 另测 | 具名板 4 项，隔离库创建和重开，启动、冲突、定位及规则浮层 | EDIT 控制、两组独立接收、格式往返、延迟提供方、图片与界面专项 |
| T35 千条磁盘库打开 | 105.027 ms | 124.940 ms |
| T35 查找大段正文的尾部 | 86.238 ms | 210.759 ms |
| T08 短测，热唤 / 搜索 P95 | [7.180 / 2.335 ms](macos-burst.txt) | [4.608 / 2.812 ms](windows-burst.txt) |

开发机另有 814 通过、0 失败、53 默认忽略，格式检查和 Clippy 通过。常规组只统计各自的 10 组，不重复加上单独核对的用例。两端短测各预热 5 次、计时 100 次，输入和千条记录受控，窗口实际绘制，隐藏 2 秒。单列的大库尾部搜索分 32 批读取 950 份正文。完整三轮基准见 [B32](../b32/performance.md)。

与 B35 对照，30 张交互主图和 140 张新增场景的离屏输出逐张摘要相同。Windows 另核对[紧凑模板](images/win-syntax-compact.png)、[中断提示](images/win-recovery-light-6-pause.png)、[有目标的最小窗口](images/win-recovery-target-min.png)。[Mac 图标和应用主色](images/system-icons.png)使用系统图标及合成记录。原型 U27、U34、U36、U38 的即时提示沿用 [B32 记录](../b32/README.md#短时提示与插入)。

## 0.3 程序设计的后续核对

[B32 的 24 节与 12 条时序](../b32/architecture.md)仍按当时的代码和证据保留。此后新增了以下验证。

- 第 04 节的过载与唤醒见本页清空与续唤测试。第 08 节的再次换板见 B35 和 B36 的三次连续复制。
- 第 13、15 节的保存前整理与手动步骤调整见 [B33](../b33/README.md)，本次在 Mac 实包重新核对了调序后的输出。
- 第 23 节中的原位合并已有 [Mac 与 Windows 的操作记录](../../m1/merge.md)。两端在不同版本核对，未将其合并计为本版用例。
- 第 24 节的短测和长测采用不同的静置时间。当前两项均不能代替在慢读、图片、写盘和系统输入法同时工作时的测量。

## 使用范围

两端均为 ARM64 客机。缺少独立 Windows 真机和 Windows 原生中文选词环境。混合缩放多屏、完整读屏操作、真实睡眠恢复、Mac 换签后重开旧库和重叠负载仍需单独核对。M0 与 M1 尚未整体签收。

| 日用包 | SHA-256 |
|---|---|
| Cliploom-M1-Daily-arm64-B36.zip | `9c007e99279ed2ef279ee2f82ddf8ba7154ad7e152ade998b14d0f612f137ba0` |
| Cliploom-M1-Daily-ARM64-B36.zip | `5ffeccbe4a2dc35137dba560c765e3e1d0b911c05a225c16f9bc07f6add1d0ee` |

Mac 按主程序摘要和签名核对解包副本。B28 → B36 在隔离目录验证替换与备份，并核对应用运行时拒绝覆盖。Windows 逐项核对 ARM64 可执行文件、图标资源、依赖、说明文件和归档。
