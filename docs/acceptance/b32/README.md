# B32 · 面板尺寸、历史恢复与原生响应

[应用源码 991dc54](https://github.com/hxsf/sider/tree/991dc54d3e99498f77eb5fbdde0985d4c655b298) · 0.5.0-alpha.22 · [三轮实测与原始计时](performance.md) · [按 0.3 设计逐项复核](architecture.md)

这一轮处理了 [B31 对照后列出的差异](../b31/README.md#对照后需修)，并修正历史库繁忙时另存可能丢失编辑的问题。下列图均来自合成样本。程序实际打开的窗口、原生提示专项和离屏画布分别说明。

## 对照原稿

| 交互稿 | 本轮改动 | 核对方式 |
|---|---|---|
| U01、U11、U24 | 面板沿工作区展开。临时跳过后说明如何恢复步骤。 | macOS 27 单屏专项测得两侧各 16 点、底边 12 点、圆角半径 19 点，外角透明，系统阴影开启。规则条 663 × 157，间距 25，保持 5 秒后跳过再恢复，窗口高度保持 519，收回后 324。 |
| U06 | 同时有来源、目标时按全部、任一和取反解释未确认的结果。 | [编辑器](../../../native/ui/rule_editor.rs)和[条件用例](../../../native/rules/conditions.rs)覆盖编辑与实际判定。 |
| U12、U25、U37 | Windows 深色面板请求高 330。按当前系统显示按键，选中与确认保持分开。 | 在 Windows ARM64 上运行 CPUI 导图，依次核对[新增](images/win-u12.png)、[刷新](images/win-u25.png)和[确认焦点](images/win-u37.png)。1310 × 330 是离屏尺寸，客机桌面为 800 × 600。 |
| U14 | 示例页独立使用 1030 × 576，返回后恢复设置页尺寸。 | Mac 实包截图见下。 |
| U28、U31、U35 | 规则动作页使用 1170 × 610，历史副本预览使用 1070 × 581。注明历史只剩什么、复制及粘贴各会改变什么。 | 从 [界面入口](../../../native/ui.rs)取得尺寸请求，再在[动作页](../../../native/offscreen/actions.rs)和[预览页](../../../native/offscreen/read.rs)检查。小屏仍按工作区收窄。 |
| F20、T19 | 动作不可用时说明原因，筛选后保留说明，恢复适用条件后可操作。 | [动作菜单](../../../native/ui/actions/menu.rs)和多种宽度的交互测试。完整读屏顺序尚未实测。 |

![B32 Mac 实包中可直接试用的链接清理，记录保持关闭](images/mac-example.png)

Windows 另用系统图标绘制[浅色面板](images/win-icons-panel.png)、[深色面板](images/win-icons-dark.png)和[资料库](images/win-icons-archive.png)。图标来自本机应用，卡片与目标为合成样本，未安装的来源不假造图标。

## 短时提示与插入

| 状态 | macOS 27 | Windows ARM64 |
|---|---|---|
| U27 已复制、未发送 | [Mac](images/mac-u27.png) | [Windows](images/win-u27.png) |
| U34 请求已发出 | [Mac](images/mac-u34.png) | [Windows](images/win-u34.png) |
| U36 缺少标题 | [Mac](images/mac-u36.png) | [Windows](images/win-u36.png) |
| U38 仅复制 | [Mac](images/mac-u38.png) | [Windows](images/win-u38.png) |

以上是两个系统用固定状态触发的原生窗口。Mac 同一窗口复用，518 × 96，底边 24，不抢焦点，允许点击穿透。Windows 四次均在约 2.82 秒后消失。U34 只能表明请求发出，实际插入另见 [Mac 接收器计数](../b30/mac.md)、[Windows 对照](../b30/windows.md)与 [B31 手动粘贴](../b31/README.md)。

## 常规检查和专项

| 检查 | Mac | Windows |
|---|---|---|
| 10 组常规测试 | 开发机与 macOS 27.3.1 客机各 726 通过 | Tiny11 ARM64 客机 709 通过 |
| T07 等待写入途中到期 | 20 秒专项通过 | 20 秒专项通过 |
| T35 打开千条磁盘库 | 103.875 ms | 129.937 ms |
| T35 查正文尾部唯一命中 | 87.061 ms | 189.030 ms |
| T35 按来源筛选千条 | 0.246 ms | 0.317 ms |
| T08 独立短测，热唤 / 搜索 P95 | 7.254 / 2.249 ms | 5.518 / 2.515 ms |

[T35](../../../native/storage/db/tests/lazy/large.rs) 使用 1,000 份互异内容，其中 50 份 HTML、50 张 PNG。初始列表和来源搜索均无正文读取。全文尾部检索分 32 片，读取 950 份正文。删除一项后重开，剩 999 项，两次过期引用均被拒绝。**磁盘尾部检索慢于摘要搜索**，未计入 T08 的热搜数据。短测只静置 2 秒，Mac 有一次搜索为 33.959 ms。三轮各静置 10 分钟的数据在[完整记录](performance.md)中单列。

- Mac 具名剪贴板 4 项、窗口流程、定位、丢帧和规则浮层专项均通过。两个[独立进程](../../../native/storage/guest.rs)创建和重开同一临时库。重开核对 PNG、HTML、规则版本和暂停状态，正常退出后未标记为中断。
- Windows 独立测试覆盖文本与 HTML、延迟返回、PNG、DIB、DIBV5、混合格式和过大图片。两个 EDIT 用例第一次在初始化时未能激活接收框，未进入实际发送。保留首次失败记录，同一构建在测试窗口前台复测，接收和目标失效两组各自取得父、子进程通过回执。系统中仅有英文输入，合成中文搜索不代表通过中文输入法选词。

## 编辑保留、时限和退出

1. B32 初选包 `7012b4b` 在图片占满在途容量时触发另存失败。最终包为显式另存预留一份正文额度，繁忙时保留编辑与重试入口。另测迟到结果不能覆盖下一份编辑。[额度](../../../native/runtime/budget.rs)只限制排队和在途负载，[压力测试](../../../native/session/live/arrival/save_pressure.rs)没有测量整机内存上限。
2. 修改联测样本后，旧确认失效。提交期间的新草稿继续保留。冲突确认、单次读取与增强回焦共用各自原来的截止时间，最后一刻点确认也不续期。见[发布先后](../../../native/session/live/arrival/publication.rs)和[时钟用例](../../../native/session/clock/tests.rs)。
3. 主动退出先关闭入口，再等历史库收尾。未收到完成结果会给提示。中断重开时保留暂停原因，明确恢复后才清除。见[退出流程](../../../native/session/exit.rs)、[临时库关停](../../../native/storage/db/tests/shutdown.rs)与[重开状态](../../../native/session/live/arrival/recovery.rs)。

## 文件校验

| 归档 | SHA-256 |
|---|---|
| Cliploom-M1-Daily-arm64-B32.zip | `365ccf552b6f09949f24e20d8f7dd1fa0a793828cb0fc4c6ac1fef07e02d888f` |
| Cliploom-M1-Daily-ARM64-B32.zip | `d68b29bb0611e2db150a3b598a9ba1898c1129fcb2cdd08011a7298a2483200e` |
