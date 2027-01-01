# Cliploom M0 · 原生验收进度

截至 [B40](../acceptance/b40/README.md)，按 [0.2 工作簿](../0.2/Cliploom-Backlog.xlsx)的 F01–F09 与 T01–T08 复核。M0 能力随 M1 日用包交付。默认仅复制，试用与快捷键操作见[日用指南](../m1/README.md)。**尚未全量签收。**

| 功能 · 用例 | 取得的证据 | 未覆盖组合 |
|---|---|---|
| F01 · T01 首次使用 | [B30 两端接收与拒绝](../acceptance/b30/README.md)和 [B32 Mac 实包示例](../acceptance/b32/images/mac-example.png)。冷启动各 60 次，注册时记录均关闭。示例交互与禁止后台补采有[独立用例](../../tests/cpui_isolation.rs)。[B35 两端实包](../acceptance/b35/README.md)拒绝后在示例页按系统复制、粘贴键，Windows 另按 Shift + Insert。全程关闭时读写、保存、发键均为 0。另一次开启后从空列表开始，只采新内容。[B38 Windows](../acceptance/b38/README.md#t01--windows-从首开到重启)同一份库中拒绝、试用、启用、复制 3 条再重启。关闭期间的新内容未补录。[B39 Mac 正式包](../acceptance/b39/README.md)也验证了同库拒绝、示例、启用、复制三条、退出和再次启动。 | 右键没有可执行的粘贴菜单。 |
| F02 · T02 能力变化 | [B30 Mac 客机](../acceptance/b30/mac.md)取得仅复制对照、允许后插入与撤回后的对照。[设置](../../native/ui/preferences.rs)显示核对时间和尝试、发出及未知计数。 | 原生按下确认与松键之间撤销、读取被拒后暂停、恢复后改用仅复制。 |
| F03 · T03 两路快捷键 | 首装默认 ⌥V 或 Alt + V。独立增强需另启。[B36 实包](../acceptance/b36/README.md#快捷键与临时记录)拒绝系统粘贴键后，分别录制 ⌥K、Alt + K，松键后确认并实测呼出和收起。[B37](../acceptance/b37/README.md#t03--停用后从哪里恢复)核对停用、菜单栏或托盘打开及恢复默认。[B38 两端](../acceptance/b38/README.md#t03t07--快捷键与提交)同进程独立注册者占新键，旧组合保留，释放后改绑成功。[B40 卡片编号](../acceptance/b40/README.md)对全局占用的数字组合留空。 | 原生长按、独立应用占键、两路同时启用时停用一路、队列延迟和切窗的组合。 |
| F04 · T03 单实例与常驻 | [重复启动](vm-run.md)及 [B32 注册和退出](../acceptance/b32/performance.md)。一个常驻主进程，Windows 读取可能短暂启动同一程序的子进程。 | Windows 父子进程的合计资源。 |
| F05 · T04 同一代采集 | [B32 Windows](../acceptance/b32/README.md)实测文本与 HTML、延迟提供方、混合格式和图片。[采集套件](../../tests/capture.rs)核对代次、晚到及来源检查。 | 真实应用切换格式时恰好换成排除来源、入库前恰好暂停。 |
| F06 · T05 来源与排除 | [B28 反例和双端实测](../acceptance/b28/README.md)补齐显示名与原标识排除。[B31](../acceptance/b31/README.md)同文换来源。界面显示应用名或「未知」，[来源条件](../m1/sources.md)仍依据可核对的身份。 | 排除、来源未核实、来源未知、遮盖失败四类样本的全链路联合检查。 |
| F07 · T06 回焦与实际插入 | [Mac](../acceptance/b30/mac.md)5 次和 [Windows](../acceptance/b30/windows.md)3 次分别核对接收框。Windows 同窗另一框、转走再返回均未误投。[B31](../acceptance/b31/README.md)另核对手动 Markdown。 | 不同编辑器、写后失焦和系统提示中的实际接收。短时「已发出」不证明插入。 |
| F08 · T07 版本冲突 | [B32](../acceptance/b32/README.md)两端 20 秒等待专项通过，[原确认期限](../../native/session/clock/tests.rs)不续期。无互斥替换能力时不提供强制覆盖。[B35 两端实包](../acceptance/b35/README.md)核对三次复制后保留 C、零写入和零补发。[B36 Windows](../acceptance/b36/README.md#手动排序与冲突)实拍 C 到达后自动退出旧确认。[B37 Windows](../acceptance/b37/README.md#t07--核实后再报告覆盖结果)实测明确覆盖并独立回读 A。[B38 两端](../acceptance/b38/README.md#t03t07--快捷键与提交)合成板写入核实后又换 C，结算时没有补发或重写。 | 在正式包系统剪贴板上重现写入核实后与发送前的变化。 |
| F09 · T08 响应 | [B32 三轮原始计时](../acceptance/b32/performance.md)。每端热唤和搜索各 300 次，六轮隐藏 10 分钟均无绘制与布局。[普通队列合并通知](../../native/wake/tests.rs)与退出终态单独核对。Mac 两次搜索超过 30 ms。[B37 组合负载](../acceptance/b37/mixed.md)各 20 组核对合成组字、搜索和 Esc 清空，另计每阶段的实际写盘交集。 | 原生输入法、读屏、连续热键、解码和写盘并行的整组反馈。 |

平台数据均按实际运行版本注明。Mac 开发机负责构建与离屏复核，桌面实测使用专用 macOS 和 Tiny11 ARM64 客机。Windows 暂无独立硬件，系统只有英语输入法。客机自身锁定和宿主锁定下客机继续工作分开记录。当前 UI、按键和存储策略以日用包为准，旧 [M0 原型](README.md)仅保留原阶段结论。

[M1 进度](../m1/progress.md) · [24 节架构与 12 条时序](../acceptance/b32/architecture.md) · [旧版专项](native-acceptance.md)
