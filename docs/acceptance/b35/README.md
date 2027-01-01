# B35 · 首开、三次复制冲突与暂停提示

[应用源码 ddb43fe](https://github.com/hxsf/sider/tree/ddb43fef895caaaf4842feb9423553b36840b8cb) · 0.5.0-alpha.25 · [小屏坐标与实绘](setup.md)

这一批修正了 [B34 首开、恢复和分类的三处问题](../b34/README.md#测试边界与发现)。两端打包应用均已实测首次拒绝、示例、开始记录及三次复制冲突。**Windows 常规套件另有图片清空用例超时，本批不作全量通过。** [B36 的复现、修复与双端结果](../b36/README.md)单列。

## T01 · 先拒绝，再看示例

每端分别使用全新的临时目录启动两次打包程序。启动前，独立测试程序先在客机放入同时带 HTML 和纯文本的合成内容。点「暂不开启」，再用面板键打开，进入 U14，触发复制、粘贴和鼠标右键。Windows 另按 Shift + Insert。右键没有出现可执行的粘贴菜单。

| 操作 | macOS 27 ARM64 | Tiny11 ARM64 |
|---|---|---|
| U14，仅使用内置链接 | [示例](images/mac-demo.png) | [示例](images/win-demo.png) |
| 一直不启用记录，查看运行状态后退出 | [界面](images/mac-demo-stats.png) · [程序计数](mac-demo.txt) | [界面](images/win-demo-stats.png) · [程序计数](windows-demo.txt) |
| 另一轮返回首开页，开启本次记录 | [0 条](images/mac-start-empty.png) | [0 条](images/win-start-empty.png) |

未启用这一轮，两端的正文读取、剪贴板写入、保存和发键尝试均为 0。Mac 控件拦下 1 次读取和 1 次写入意图，Windows 拦下 2 次读取和 1 次写入意图。控件实际访问计数均为 0。启用的另一轮，独立程序仍能回读预先放入的原始 HTML 和文字，原记录没有被补采。

## T07 · A 的预览不能覆盖后来复制的 C

两端分别在同一轮客机测试中发布带不同末尾字母的三条合成文字。

1. 复制 A，呼出并按空格。核对两端的原文预览。[Mac](images/mac-a.png) · [Windows](images/win-a.png)。
2. 未关闭预览时，独立程序复制 B，再点复制 A。两端均停在冲突页。[Mac](images/mac-conflict.png)只供保留或刷新。[Windows](images/win-conflict.png)可点「仅复制旧结果…」进入覆盖确认，默认焦点在返回并保留。
3. Windows 显示第二次确认后再到达 C，覆盖确认退回冲突页，未执行替换。Mac 等到 C 后刷新。两个平台都通过独立程序核对最终文字为 C。[Mac 刷新结果](images/mac-refreshed.png)与 [Windows 刷新结果](images/win-refreshed.png)按 C、B、A 排列，均未自动选中。

![Win32 实包刷新后仍保留三次独立复制，旧确认没有覆盖最新内容](images/win-refreshed.png)

[Mac 运行状态](images/mac-stats.png)显示当时读取 3 次、保存 3 条。[Windows 运行状态](images/win-stats.png)显示读取请求 6 次、保存 3 条。计数无法确定每次读取的原因。两端均为写入 0、尝试发键 0。随后 Mac 为模板复核又增加一条网址，故[退出计数](mac-recording.txt)为 4 条。[Windows 退出计数](windows-recording.txt)仍为 3 条。本轮不包含成功写入后、发键前又换板的极窄时序。

## T21、T34 · 实拍后修正

**Markdown 链接**　在 Mac 实包用同一个网址和标题套用内置模板，左栏回到文字动作。更多动作可以展开，保留 JSON 数组的检查入口。[B34 误标](../b34/images/mac-manual-plan.png) · [B35 实包](images/mac-markdown.png) · [宽屏](images/syntax-wide.png) · [最窄窗口](images/syntax-small.png) · [真实数组样本](images/syntax-json.png)。只查看内容的有界片段进行分类，不改规则的条件判定和 JSON 解析器。

**上次退出不完整**　Windows 在独立新库中保存一条合成富文本后，定向中断本轮测试进程。用同一个程序和目录重开，再收起并重新呼出。原记录仍在，保持暂停。底部的“异常退出，记录已暂停”和“请核对后继续”均能读全。[B34 截短](../b34/images/win-interrupted.png) · [B35 实包](images/win-recovered.png)。[有原目标](images/recovery-target-min.png)、[六条记录](images/recovery-light-6-pause.png)和[深色窗口](images/recovery-dark-6-pause.png)为离屏合成对照。

## 测试边界

- 开发机和 macOS 27 客机各 812 项常规检查通过。另跑 T35、具名板、跨进程重开、原生入口与面板定位。Mac 100 次受控短测热唤和搜索 P95 为 7.300、2.287 ms。完整三轮见 [B32](../b32/performance.md)。
- Windows 的首开问题先在[独立测试程序](setup.md)复核。随后 B35 完整构建的库测试 242 通过、1 失败、6 默认忽略。图片清空用例超时，脚本停在第一组。当时的日志没有记录超时发生在哪个等待阶段。实包操作与套件分开记录。
