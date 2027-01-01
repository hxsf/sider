# B34 · 三种输出与规则合并

[应用源码 b30595d](https://github.com/hxsf/sider/tree/b30595dcfd426781795a28fea3a238ebec622216) · 0.5.0-alpha.24 · [操作说明](../../m1/actions.md#选择本次输出)

**两个系统的打包程序都通过三种输出的原生回读。Windows 常规回归发现一处 360 × 300 的布局错误，本批不作全量通过。** 本页的实包图都来自 ARM64 客机，用合成内容测试。Mac 选择仅本次记录，Windows 使用单独新建的本机历史。

## T17 · 从系统剪贴板核对输出

独立程序只在开头提供一次混合大小写的 21 字节文字和带加粗标签的 45 字节 HTML 片段。先在动作页选「转为大写」，再切换输出。当次确认复制后，重新呼出面板，从同一条历史记录开始下一组。下面的回读程序只判断这份样本是否逐项匹配。

| 操作 | 实际回读 | Mac | Windows |
|---|---|---|---|
| 切换「保留格式」再选「纯文本」，确认复制 | 原文字，已无 HTML | [纯文本](images/mac-plain.png) | [纯文本](images/win-plain-original.png) |
| 选择「处理结果」并复制 | 全部大写，无 HTML | [大写结果](images/mac-processed.png) | [大写结果](images/win-processed.png) |
| 预览 HTML 转 Markdown，切到「保留格式」，Shift + Enter 恢复，收起 | 仍为上一组大写文字，无 HTML | [预览](images/mac-markdown.png) | [预览](images/win-markdown.png) |
| 再次进入动作页，选择「保留格式」，确认复制富文本 | 原文字与 HTML 均恢复，Windows 另核对 CF_HTML 封装 | [格式页](images/mac-rich.png) | [格式页](images/win-rich.png) |

格式页配图摄于首次切换，末组确认前使用的动作是 Markdown 转换。读回原格式前已经独立确认了纯文本与大写两次替换，避免把初始样本当成应用的复制结果。步骤之间是否有瞬间写入由[提交计数](../../../tests/submission/outputs.rs)和[离屏交互](../../../native/offscreen/actions/outputs.rs)核对，两端实包只测各次操作完成后的系统内容。没有把[Mac](images/mac-copy-notice.png)或[Windows](images/win-copy-notice.png)的复制提示当作接收应用排版或插入的证据。

![Mac 实包，所选输出为原始 HTML 和配对文字，左侧保留临时步骤。](images/mac-rich.png)

## T27、T32 · Mac 实包从手动模板合并到原位新版本

1. 清理链接的粘贴规则 v1 设为命中后停止。新复制的链接仍有跟踪参数，手动套用内置 Markdown 链接模板，输入 [Draft](images/mac-manual-fill.png)，点「继续处理」，从[手动步骤](images/mac-manual-plan.png)建规则。
2. [独立草稿](images/mac-template-draft.png)只带入模板 v1，未带入填写值。将来源条件改为「网页链接」，移除目标条件，与前一条规则的适用范围对齐。顺序联测中，[第一条已执行，独立草稿未到达](images/mac-stopped-draft.png)。
3. 选择追加到前一条规则的新草稿。在[空白标题栏](images/mac-merge-empty.png)另填 Guide，继续联测，输出包含 `id=42` 和 `#install`，只去除跟踪参数。两步都执行后再单独确认发布。
4. [原位 v2 启用，独立草稿仍未启用](images/mac-merge-confirmed.png)。查看[两个已发布版本](images/mac-merge-versions.png)。联测当前 v2 时[标题重新为空](images/mac-merge-recheck.png)，没有沿用 Draft 或 Guide。

![U33 实包，沿用清理动作并追加模板，确认发布前核对完整输出](images/mac-merge-review.png)

本轮从手动模板建草稿，再联测并发布。未实际向目标应用发送按键，也没有把临时模式计作跨重启保留。跨重启动作另见 [B19 Windows](../../m1/merge.md)。[资料库实拍](images/mac-library.png)展示含 HTML 的记录和上次手动动作。

## T34 · Windows 实包异常退出后恢复

在专用临时目录建立新库并完成一次保存。测试程序按本轮启动的进程、启动时间、程序路径、会话与库路径确认唯一应用后，中断这个测试进程。重开同一份程序和库。

- [首次重新打开](images/win-interrupted.png)已暂停，原来的一条富文本仍在。收起面板，复制两个不同的合成样本，[再次呼出](images/win-after-paused-copies.png)仍为一条。
- 点「继续记录」，[旧样本没有补录](images/win-resumed.png)。再次提供相同的富文本后才显示 [×2](images/win-next-copy.png)。随后正常退出。
- 中断发生在空闲且写入已完成时。提交和界面切换之间强退的窄时间窗由[独立存储进程](../../../native/storage/db/tests/shutdown.rs)覆盖，尚未在完整程序中定点触发。

## 原型与程序架构

复核 [0.2 交互稿](../../0.2/Cliploom-UX.pdf)中 M0、M1 的 34 个状态。重新绘制 30 个主图，其中 U10、U28、U31 的内容相较 B33 有变化。其余主图逐张摘要相同。U21 展开对照更新了保存说明。U38 补充实包提示，其余即时提示沿用 [B32 双端窗口](../b32/README.md#短时提示与插入)。

| 改动 | 证据 |
|---|---|
| F01 说明本次和本机历史的保留方式 | [Mac 首开实拍](images/mac-welcome.png) · [Windows 首开实拍](images/win-welcome.png) |
| F17、F18 资料库同时显示内容类型与 HTML，解释保留上限 | [列表](images/formats-wide-list.png) · [超过上限](images/formats-narrow-limit.png) · [小屏三种输出](images/outputs-narrow-rich.png) |
| F21 手动步骤调整后保留原序号 | [360 × 300 调序](images/order-small-order.png)，同名模板不显示本次填写值 |
| F29、F31 多条粘贴规则按命中顺序查看，标明由哪项条件决定 | [命中列表](images/matches-wide-hits.png) · [仅目标](images/matches-target-only-hits.png) · [同时命中文字](images/matches-target-and-text-detail.png) |
| F33 联测根据每一条样本分别说明保存、回写和发送 | [最小窗口对照](images/saving-matrix-min.png) |
| 0.3 §04 每个普通结果队列在有新一批结果时通知，消费让出时再唤醒 | [入队和复查](../../../native/wake.rs) · [并发和退出](../../../native/wake/tests.rs)。8 条积压结果从 8 次通知降至 1 次。未测整机功耗。 |
| 采集被拒后停止显示上一次的成功。迟到回执不覆盖新状态 | [收尾、失效、删除与改组](../../../native/session/live/arrival/before_save.rs) |

## 测试边界与发现

- 开发机 799 通过，0 失败，51 项默认忽略。macOS 27.3.1 客机发布优化构建 799 通过。具名板、专用库的创建和重开、窗口与规则条、千条磁盘库均通过。100 次原生窗口短测，热唤和搜索 P95 为 7.385 和 2.279 ms。合成输入，另见 [B32 正式负载](../b32/performance.md)。
- Tiny11 ARM64 客机先通过 240 个库用例。应用测试 273 通过，1 失败，42 项默认忽略。360 × 300 时「试用示例」下沿到了 y=300，未留出 6 像素边距。脚本在这一组停止，余下常规组没有计入。上面列出的打包程序操作单独进行。
- 从本轮实拍还发现，Windows 在 768 宽窗口的中断说明被截短，Mac 的 Markdown 链接结果被归到「JSON 动作」。两项都需要修正。

| 日用包 | SHA-256 |
|---|---|
| Cliploom-M1-Daily-arm64-B34.zip | `504d48285c9afe6ff78a583e7eb8f589c3c5824459cba1ac7e9f476a12591fea` |
| Cliploom-M1-Daily-ARM64-B34.zip | `16b1791bb5948a7898005466f74bcd546a83a532e14fd9fbc98525946c03d257` |
