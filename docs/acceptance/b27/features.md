# B27 逐项核查 · 功能分工第 6 至 41 行

[结论](README.md) · [逐项核查](features.md) · [双端用例](cases.md) · [画面对照](visual.md) · [架构与交错](architecture.md) · [平台与基准](platform.md) · [复现场景](probes.md)

工作簿原列保留初稿文字。来源只显示应用名或「未知」等后续决定见[口径](README.md)。每项以主要问题归类一次，另列对使用有影响的细节。代码链接锁定 B27 源码，测试位置不等于原生验收通过。

## F01

**M0　首次开启　·　部分验证**　[T01](cases.md#t01)　[U10](visual/U10.png) · [U14](visual/U14.png)

先取基线。拒绝、试用、粘贴键、菜单及失败剪切有隔离用例，首开不补旧板。

| 核对项 | 内容 |
| --- | --- |
| 前端要求 | 说明本地保存范围，提供开启和暂不开启 |
| 核心要求 | 先取基线，授权前及隔离试填须拦截框架对系统的正文读写 |
| 验收条件 | 同意前的内容不入库，样本与试填不接触系统内容 |
| macOS | B7 客机首开正文零读写，B8 走过示例。 |
| Windows | 客机首开零读写，B9 从空板首次复制读 1 次。 |
| 仍需完成 | 同包连做拒绝、U14 右键和组合键、授权后外部复制与重启。Win 加 Shift+Insert，独立采集单列。 |

[`native/engine.rs:74-145`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/engine.rs#L74-L145) · [`tests/cpui_isolation.rs:64-150`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/tests/cpui_isolation.rs#L64-L150) · [`native/offscreen.rs:371-421`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/offscreen.rs#L371-L421)

记录　[m0/vm-run](../../m0/vm-run.md) · [m0/preview](../../m0/preview.md)

## F02

**M0　系统能力　·　实现缺口**　[T02](cases.md#t02)

设置有六行及周期复核。监听和读取、目标和发送合并。缺独立松键状态、分项核验时间及所有发键尝试计数。按住确认、回焦前撤权的隔离测试里回焦、写入、发送均为零。

| 核对项 | 内容 |
| --- | --- |
| 前端要求 | 逐项显示监听、热键、识别、发送的可用性 |
| 核心要求 | 适配器上报能力、授权状态与原因，动态刷新 |
| 验收条件 | 撤销授权后取消相关操作，保留手动路径 |
| macOS | 有权限检查，未见真实按下确认到松键间撤回，再撤读的完整操作。 |
| Windows | 有前台与会话检查。未见逐项撤回、拒绝读取和权限较高窗口的完整分端记录。 |
| 仍需完成 | 在确认键按住时改权限，旧操作零写零发。恢复后明确另选仅复制，再验读被拒后停采。记录尝试、完成、未知。 |

[`native/ui/preferences.rs:628-734`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/preferences.rs#L628-L734) · [`native/session.rs:1875-1921`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/session.rs#L1875-L1921) · [`tests/submission.rs:674-731`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/tests/submission.rs#L674-L731) · [`tests/lifecycle.rs:557-579`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/tests/lifecycle.rs#L557-L579) · [`tests/lifecycle.rs:1416-1440`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/tests/lifecycle.rs#L1416-L1440)

记录　[m0/native-acceptance](../../m0/native-acceptance.md)

## F03

**M0　快捷键注册　·　部分验证**　[T03](cases.md#t03)　[U10](visual/U10.png) · [U20](visual/U20.png)

两路独立，冲突保留旧键。接收时取目标及代次，另查松键。新装默认 ⌥V 或 Alt+V，可录制。

| 核对项 | 内容 |
| --- | --- |
| 前端要求 | 可单独改绑或停用面板、直接增强。系统接管默认关 |
| 核心要求 | 单一注册者。捕获原窗口和代次，独立核实抬键。失败保留原绑定 |
| 验收条件 | 普通粘贴保持系统行为，冲突可改绑 |
| macOS | B23 录制、拒绝原生粘贴键及重启后呼出。B7 手动 ⌘V。 |
| Windows | B23 录制及重开，B25 Alt+V 呼出。早期手动 Ctrl+V。 |
| 仍需完成 | 外部占键、停一路、排队时长期按住和切窗再回。不重放、不借新目标。与 F04 共用 T03 和三轮运行基准。 |

[`native/session/shortcuts.rs:13-90`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/session/shortcuts.rs#L13-L90) · [`native/platform/macos/keys.rs:169-252`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/platform/macos/keys.rs#L169-L252) · [`native/platform/windows.rs:185-262`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/platform/windows.rs#L185-L262)

记录　[m1/design](../../m1/design.md) · [m0/vm-run](../../m0/vm-run.md)

## F04

**M0　分发与单实例　·　受限路径**　[T03](cases.md#t03)

应用包、托盘及会话锁具备。Windows 获准读取可短时派生同一 EXE，空闲一个进程与全程单进程要分开核实。

| 核对项 | 内容 |
| --- | --- |
| 前端要求 | 托盘区分呼出、收起、暂停和退出 |
| 核心要求 | 一份应用，默认单进程。重复启动激活已有实例，无常驻 helper |
| 验收条件 | 离线启动，重复打开不重复采集，退出释放监听和热键 |
| macOS | B4 二次启动复用，B27 ARM64 单应用包和本机启动已核对。 |
| Windows | 旧客机离线介质和本地目录均启动，空闲重复启动仅一份。B27 ARM64 单 EXE。 |
| 仍需完成 | 两端干净系统退出后监听和热键均释放。Win 还需父子进程退出、挂起、回执丢失与合计资源，判定短时进程例外。 |

[`native/instance.rs:16-70`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/instance.rs#L16-L70) · [`native/main.rs:17-30`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/main.rs#L17-L30) · [`native/platform/windows/reader/process.rs:111-187`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/platform/windows/reader/process.rs#L111-L187)

记录　[m0/vm-run](../../m0/vm-run.md) · [m0/mac-run](../../m0/mac-run.md) · [m1/icons](../../m1/icons.md)

## F05

**M0　内容采集　·　部分验证**　[T04](cases.md#t04)

元数据先行，版本、资格和表示复核。替身覆盖撕裂及暂停。F06 的可见名称漏排也影响换源场景。

| 核对项 | 内容 |
| --- | --- |
| 前端要求 | 呈现来源、类型、时间与不可用原因 |
| 核心要求 | 先检查元数据，再一致读取多格式快照 |
| 验收条件 | 读取中内容变化则丢弃混合版本并重取 |
| macOS | 早期命名板双格式、上限及慢提供方，B16 真实 PNG、HTML。 |
| Windows | 旧客机双格式、延迟读取，B16 真实多格式回读。 |
| 仍需完成 | 同场在两格式间换排除来源、入库前暂停。区分真实正文调用、被丢弃字节和最终入库。Mac 读取没有互斥承诺。 |

[`native/engine.rs:14-57`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/engine.rs#L14-L57) · [`native/platform/macos/board.rs:163-188`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/platform/macos/board.rs#L163-L188) · [`native/platform/windows/clipboard.rs:442-510`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/platform/windows/clipboard.rs#L442-L510) · [`tests/capture.rs:123-219`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/tests/capture.rs#L123-L219) · [`tests/capture.rs:282-355`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/tests/capture.rs#L282-L355) · [`tests/capture.rs:566-641`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/tests/capture.rs#L566-L641)

记录　[m0/mac-run](../../m0/mac-run.md) · [m0/vm-run](../../m0/vm-run.md) · [m1/media-validation](../../m1/media-validation.md)

## F06

**M0　隐私排除　·　复现偏差**　[T05](cases.md#t05)

排除设置称按名称包含，B27 只查原标识。四组显示名各读 1 次并形成记录候选，四组原标识均零读。该反例用真实监测器与合成来源。

| 核对项 | 内容 |
| --- | --- |
| 前端要求 | 来源标已确认、推测或未知，提供严格模式 |
| 核心要求 | 敏感和排除优先。未确认禁自动外发，严格模式不读正文 |
| 验收条件 | 强制脱敏失败即停止，原格式和派生物无残留 |
| macOS | 备忘录、终端的可见名漏排。B27 客机实拍另证短名和图标，未在用户库复现。 |
| Windows | 记事本、VS Code 的可见名漏排。B27 客机实拍另证记事本标签，未作真实外部取数反例。 |
| 仍需完成 | 先按原标识或停采。修补后核对名称、原标识、未知和相似名称。再以四种唯一标记验库、索引、附件、日志和读屏。 |

[`native/model.rs:108-164`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/model.rs#L108-L164) · [`native/platform/application.rs:15-39`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/platform/application.rs#L15-L39) · [`native/ui/preferences.rs:547-572`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/preferences.rs#L547-L572) · [`tests/capture.rs:220-280`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/tests/capture.rs#L220-L280)

记录　[m1/sources](../../m1/sources.md) · [m1/icons](../../m1/icons.md)

## F07

**M0　粘贴目标　·　实现缺口**　[T06](cases.md#t06)　[U27](visual/U27.png)

确认时核验原目标和松键，写后检查归属和焦点。U27/U34 只有重开后消息，失焦不自动补发。

| 核对项 | 内容 |
| --- | --- |
| 前端要求 | 明确原目标。失效后不恢复已隐藏的预览或实填内容 |
| 核心要求 | 核验进程、窗口、可见焦点变更和授权，写后复核归属与焦点 |
| 验收条件 | 目标失效不写不发。写后失焦不发，不强制回滚 |
| macOS | B7 收起后手动 ⌘V，A 一次、B 零。命名板专测不代表授权后自动投递。 |
| Windows | 早期 EDIT 接收器的键盘、鼠标确认各一次 WM_PASTE，转 C 或转回均零。另有置前受拒样本。 |
| 仍需完成 | 同应用双窗、控件切走再回、写后失焦、弹窗及锁屏。分开记录发送与接收，独立 Windows 硬件复核。 |

[`native/engine.rs:461-504`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/engine.rs#L461-L504) · [`native/platform/macos/focus.rs:332-465`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/platform/macos/focus.rs#L332-L465) · [`native/platform/windows/focus.rs:531-550`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/platform/windows/focus.rs#L531-L550) · [`tests/submission.rs:296-381`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/tests/submission.rs#L296-L381)

记录　[m0/vm-run](../../m0/vm-run.md) · [m0/mac-run](../../m0/mac-run.md)

## F08

**M0　写回保护　·　受限路径**　[T07](cases.md#t07)　[U04](visual/U04.png) · [U26](visual/U26.png)

二次确认绑定当时代次和原期限。乙的同意不能覆盖丙。替身的 20 秒过期专项通过。

| 核对项 | 内容 |
| --- | --- |
| 前端要求 | 显示冲突与刷新。仅复制旧结果需二次确认 |
| 核心要求 | 同一提交通道。确认只绑定当前代次。互斥不足禁自动回写 |
| 验收条件 | 检测到新复制或版本不明，旧任务不得自动写入 |
| macOS | B4 受控冲突 15 轮，旧预览零写。缺互斥，按定稿关闭 U26 及后台回写。 |
| Windows | 同锁内复核和写。B15 回写观察到一次序号变化，无法换算成写调用次数。 |
| 仍需完成 | Win 实际三代冲突、过期前后和迟到按钮。两端均测写后外部更换，复核最后内容及零补发。 |

[`native/session.rs:1185-1257`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/session.rs#L1185-L1257) · [`native/platform/windows/clipboard.rs:515-585`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/platform/windows/clipboard.rs#L515-L585) · [`native/platform/macos/board.rs:326-330`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/platform/macos/board.rs#L326-L330) · [`tests/submission.rs:773-901`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/tests/submission.rs#L773-L901)

记录　[m0/mac-run](../../m0/mac-run.md) · [m1/rules-validation](../../m1/rules-validation.md)

## F09

**M0　线程与热唤出　·　实现缺口**　[T08](cases.md#t08)

独立读取、串行写入和有界计算存在。采集后的串行队列让后到文字等慢图，面板预览另有任务线程，无法按附录先处理文字。未找到整组同版原生负载。

| 核对项 | 内容 |
| --- | --- |
| 前端要求 | 隐藏保留窗口和低成本资源，不持续绘制 |
| 核心要求 | UI 不阻塞。后台计算池有界，慢读取隔离，数据库串行写入 |
| 验收条件 | 三轮复测。无压力不重建，慢任务下能输入、选词和取消 |
| macOS | B4 三轮受控窗口各隐藏 600 秒，面板零绘制。B18 三轮千条离屏。 |
| Windows | 旧客机延迟读取有成功释放记录，B18 三轮千条离屏，无整组原生长测。 |
| 仍需完成 | 按运行基准做三轮，包含真实热键、慢提供方、写盘与图片并行、中文选词取消、永久挂起后退出及恢复。 |

[`native/runtime.rs:343-435`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/runtime.rs#L343-L435) · [`native/session/live.rs:75-127`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/session/live.rs#L75-L127) · [`native/rules/execute.rs:278-293`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/rules/execute.rs#L278-L293) · [`native/session/pictures.rs:31-67`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/session/pictures.rs#L31-L67) · [`native/session.rs:1922-1943`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/session.rs#L1922-L1943) · [`native/storage.rs:289-304`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/storage.rs#L289-L304)

记录　[m0/mac-run](../../m0/mac-run.md) · [m0/vm-run](../../m0/vm-run.md) · [m1/quick-validation](../../m1/quick-validation.md)

## F10

**M1　底部面板　·　实现缺口**　[T09](cases.md#t09)　[U01](visual/U01.png)

底部单行、冻结顺序、刷新重选均有。隔离会话选聚合卡、加三条、删当前、拒绝旧预览已实测。观察顺序和提交序号未分离。

| 核对项 | 内容 |
| --- | --- |
| 前端要求 | 活动屏底部单行卡片。复用外壳，清理旧会话 |
| 核心要求 | 冻结记录标识与顺序，只统计允许新增项，撤权立即失效 |
| 验收条件 | 新增不移位，删除停提交。重开首帧和读屏无旧内容 |
| macOS | B25 AppKit 定位、圆角和重开首帧，B27 访达与终端实拍。 |
| Windows | B24 英文新记录刷新，B25 重开，B27 记事本与 PowerShell 实拍。 |
| 仍需完成 | 慢图 41、文字 42 先入库的时序无法用当前队列复现。还要查同包混合缩放、首帧、撤销和读屏树旧值。 |

[`native/session.rs:1634-1665`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/session.rs#L1634-L1665) · [`native/session/library.rs:541-566`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/session/library.rs#L541-L566) · [`native/session/live.rs:75-127`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/session/live.rs#L75-L127) · [`native/storage/db.rs:31-39`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/storage/db.rs#L31-L39)

记录　[m1/shelf](../../m1/shelf.md) · [m1/icons](../../m1/icons.md)

## F11

**M1　中文搜索　·　部分验证**　[T10](cases.md#t10)　[U12](visual/U12.png) · [U25](visual/U25.png) · [U37](visual/U37.png)

检索分正文和来源，查询作废和刷新重选有覆盖。中文首字与候选的实际证据分端不同。

| 核对项 | 内容 |
| --- | --- |
| 前端要求 | 提供显式搜索。验证首字输入、选词与转到结果 |
| 核心要求 | 取消过期查询，正文与来源分字段检索 |
| 验收条件 | 选词不发键，旧查询不覆盖。刷新保留关键词，清除选择 |
| macOS | B20 至 B22 客机真实拼音首字、数字与空格选词、Esc 和重开。 |
| Windows | B20 显式英文检索，B24 深色搜索保词、刷新、改选和回读。 |
| 仍需完成 | Win 原生中文输入仍缺。两端持续按回车、过时结果迟到、候选定位及换屏后重做 U12 到 U25。 |

[`native/runtime.rs:483-516`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/runtime.rs#L483-L516) · [`native/session.rs:1030-1050`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/session.rs#L1030-L1050) · [`native/offscreen/first_ime.rs:45-135`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/offscreen/first_ime.rs#L45-L135) · [`native/offscreen/search.rs:55-123`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/offscreen/search.rs#L55-L123)

记录　[m1/input](../../m1/input.md) · [m1/shelf](../../m1/shelf.md)

## F12

**M1　键盘与辅助　·　受限路径**　[T11](cases.md#t11)　[U01](visual/U01.png) · [U37](visual/U37.png)

数字组合键只选完整可见卡，另行确认。没有可标直贴的就绪卡，因此不能做直贴与仅选择的完整对照。

| 核对项 | 内容 |
| --- | --- |
| 前端要求 | 标直贴与选中，输入法优先。可见焦点和读屏反馈 |
| 核心要求 | 绑定按键当时的意图，抬键后再验。状态变化不补发 |
| 验收条件 | 搜索、模板和仅复制都不误用数字键或重复回车 |
| macOS | B23 ⌘3 选第三张，另行复制回读。 |
| Windows | B23 Ctrl+2 选卡，B24 经复制焦点确认。 |
| 仍需完成 | 在能可靠判断松键的平台核对是否启用直贴，保留选中退路。实际 VoiceOver 与讲述人、计算中和组字中的对照仍缺。 |

[`native/ui/cards.rs:16-104`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/cards.rs#L16-L104) · [`native/ui/cards.rs:523-537`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/cards.rs#L523-L537) · [`native/offscreen/digits.rs:1`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/offscreen/digits.rs#L1)

记录　[m1/design](../../m1/design.md) · [m1/shelf](../../m1/shelf.md)

## F13

**M1　历史与去重　·　复现偏差**　[T12](cases.md#t12)

同文异源与不同处理范围在独立数据库重开后保持区分。第 1,001 条淘汰最早成员时，冻结组计数仍返回 1,000，刷新才变 999。

| 核对项 | 内容 |
| --- | --- |
| 前端要求 | 区分最近复制与收藏，重复项显示次数 |
| 核心要求 | 内容可复用，复制事件保留独立来源与时间 |
| 验收条件 | 同文不同来源按当前事件命中，重启可搜 |
| macOS | B27 真实双应用不同内容，未覆盖两应用复制同文、重开及命中。 |
| Windows | B27 真实双应用不同内容，同文重开仍缺。 |
| 仍需完成 | 只缩减冻结组中已失效成员，不并入新增同文或切换代表。两端各用两个应用重复同文，冷重开核对来源和次数。 |

[`native/model.rs:217-227`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/model.rs#L217-L227) · [`native/session/library.rs:541-566`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/session/library.rs#L541-L566) · [`native/session.rs:1634-1665`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/session.rs#L1634-L1665) · [`tests/history.rs:26-83`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/tests/history.rs#L26-L83)

记录　[m1/sources](../../m1/sources.md) · [m1/icons](../../m1/icons.md)

## F14

**M1　收藏与分组　·　复现偏差**　[T13](cases.md#t13)

分组自动加星，解散后仍星标。普通记录移入、解散、清未收藏后仍余 1 条。界面有说明，仍偏离 0.3 分组不延长保留期。

| 核对项 | 内容 |
| --- | --- |
| 前端要求 | 支持收藏、取消、移动、改名、删除分组 |
| 核心要求 | 分组引用记录，删除分组不连带删除内容 |
| 验收条件 | 移除分组后内容仍在历史，收藏不意外丢失 |
| macOS | B10 同版本重开收藏。未见完整组生命周期。 |
| Windows | B10 至 B12 旧收藏重开。未见完整组生命周期。 |
| 仍需完成 | 让分组与收藏独立，已有收藏不可因升级被取消。逐步验改名、解散、取消收藏、过期与重开。只测试已收藏的项会漏掉此差异。 |

[`native/model.rs:473-495`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/model.rs#L473-L495) · [`native/storage.rs:214-235`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/storage.rs#L214-L235) · [`native/ui/library.rs:290-326`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/library.rs#L290-L326) · [`native/offscreen/library.rs:274-311`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/offscreen/library.rs#L274-L311)

记录　[m1/validation](../../m1/validation.md) · [m1/daily-validation](../../m1/daily-validation.md) · [m1/README](../../m1/README.md)

## F15

**M1　暂停与恢复　·　实现缺口**　[T14](cases.md#t14)

暂停记录、暂停普通规则和停止并清空具备。总停与清空绑定。暂停时可授权读取单次文字，但独立直接增强要求记录开启。

| 核对项 | 内容 |
| --- | --- |
| 前端要求 | 区分暂停记录、暂停规则和全部停止 |
| 核心要求 | 记录暂停仍可另行授权即时项。锁屏作废待发与待存操作 |
| 验收条件 | 暂停不补录。暂停规则仍保护隐私。解锁保留暂停状态 |
| macOS | B17 暂停期间处理网址，仍两条临时记录。 |
| Windows | B17 暂停处理后仍 13 条。B18 保留暂停并需另行恢复。 |
| 仍需完成 | 区分停止与清历史的语义。待发中锁屏、解锁、重启和暂停单次授权后缺参的组合仍缺。 |

[`native/session.rs:789-839`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/session.rs#L789-L839) · [`native/session.rs:1386-1416`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/session.rs#L1386-L1416) · [`native/session.rs:1796-1821`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/session.rs#L1796-L1821) · [`native/ui/preferences.rs:778-837`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/preferences.rs#L778-L837)

记录　[m1/archive-validation](../../m1/archive-validation.md) · [m1/quick-validation](../../m1/quick-validation.md)

## F16

**M1　保留和删除　·　部分验证**　[T15](cases.md#t15)

单项、普通项、含收藏清理，时限与容量淘汰有实现。真实临时库核验共享图片至最后引用才回收。T12 计数偏差另列。

| 核对项 | 内容 |
| --- | --- |
| 前端要求 | 分别展示清理普通项和包含收藏的范围 |
| 核心要求 | 撤销派生授权引用，清理索引与无引用附件 |
| 验收条件 | 删除后搜索、缩略图、旧预览均不可访问 |
| macOS | B16 临时 PNG 与数据库、图片套件，打包应用重开保留图片未在此验证。 |
| Windows | B16 旧库由 9 至 11 条后重开、图片与数据库套件。 |
| 仍需完成 | 解码、入库前后清空并冷重启。到期、千条上限、收藏及同附件的旧索引、预览、缓存都要检查。 |

[`native/model.rs:428-456`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/model.rs#L428-L456) · [`native/session/library.rs:677-720`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/session/library.rs#L677-L720) · [`native/session/pictures.rs:85-114`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/session/pictures.rs#L85-L114) · [`native/storage/db/tests.rs:333-420`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/storage/db/tests.rs#L333-L420)

记录　[m1/media-validation](../../m1/media-validation.md)

## F17

**M1　内容预览　·　部分验证**　[T16](cases.md#t16)　[U23](visual/U23.png)

文字、链接、代码、颜色、静态图和 HTML 源码预览。解析器限制 12 MiB 和 1,600 万像素，有拒绝远程图片与脚本用例。

| 核对项 | 内容 |
| --- | --- |
| 前端要求 | 文本、链接、代码、颜色、图片各有对应预览 |
| 核心要求 | 区分物理格式与语义，限额解码，禁止远程加载 |
| 验收条件 | 恶意富文本不执行脚本或加载外部资源 |
| macOS | B16 真实 PNG 逐字节回读，独立板另测 TIFF。 |
| Windows | B16 打包程序 PNG 取回，适配器测 DIB 和 DIBV5。 |
| 仍需完成 | 带脚本和远程图片的页面须测实际请求、执行和峰值内存。超大图后仍要能操作且给出原因。 |

[`native/picture.rs:10-65`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/picture.rs#L10-L65) · [`native/transform/markdown.rs:452-504`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/transform/markdown.rs#L452-L504) · [`native/offscreen/pictures.rs:376-390`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/offscreen/pictures.rs#L376-L390)

记录　[m1/media-validation](../../m1/media-validation.md)

## F18

**M1　原文与纯文本　·　复现偏差**　[T17](cases.md#t17)　[U02](visual/U02.png) · [U23](visual/U23.png) · [U24](visual/U24.png) · [U35](visual/U35.png)

离屏操作「查看原文」切换时零写，但随后复制会使用未清理链接。历史 M3 仍只可复制三行，未取回前态。U35 同时写历史处理和没有处理步骤。

| 核对项 | 内容 |
| --- | --- |
| 前端要求 | 区分原文、历史副本与脱敏内容。跳过可恢复 |
| 核心要求 | 按允许格式构造输出，强制脱敏优先 |
| 验收条件 | Shift+Enter 只切预览。不能取回未获准或已被替换的原文 |
| macOS | B16 纯文字和 HTML 回读，B25 原生窗口跳过与恢复。 |
| Windows | B16 格式核对，B18 遮盖词后复制。 |
| 仍需完成 | 切换输出须标明下一次复制什么。已整理或遮盖的副本须标明来源。两端交错旧预览、Shift+Enter 和真实三行接收。 |

[`native/ui/actions/document.rs:79-119`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/actions/document.rs#L79-L119) · [`native/ui/cards/read.rs:165-213`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/cards/read.rs#L165-L213) · [`native/session/actions.rs:269-325`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/session/actions.rs#L269-L325) · [`native/model.rs:141-164`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/model.rs#L141-L164)

记录　[m1/media-validation](../../m1/media-validation.md) · [m1/shelf](../../m1/shelf.md) · [m1/quick-validation](../../m1/quick-validation.md)

## F19

**M1　临时编辑　·　部分验证**　[T18](cases.md#t18)

手动录入、编辑、取消、普通另存和限制分支有实现。实填和单次读取的临时副本不可直接另存。

| 核对项 | 内容 |
| --- | --- |
| 前端要求 | 手动录入或编辑副本，区分另存与临时输出 |
| 核心要求 | 副本仅在会话保留，手动另存不伪造复制事件 |
| 验收条件 | 取消后原记录、剪贴板、规则均未变化 |
| macOS | B18 临时编辑重开撤销未恢复、系统内容未变。 |
| Windows | B12 另存后重开，新项与原记录均在。 |
| 仍需完成 | 单轮执行取消、另存及独立录入，记录代次、事件数、无复制规则。实填后改字、转换再另存和收藏均须受限。 |

[`native/session/compose.rs:21-115`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/session/compose.rs#L21-L115) · [`native/session/compose.rs:146-225`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/session/compose.rs#L146-L225) · [`tests/library/actions.rs:162-258`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/tests/library/actions.rs#L162-L258)

记录　[m1/quick-validation](../../m1/quick-validation.md) · [m1/daily-validation](../../m1/daily-validation.md)

## F20

**M1　上下文动作　·　复现偏差**　[T19](cases.md#t19)

图片与文字动作分开。65,537 字节文本的临时编辑项禁用，界面和辅助树均未解释 64 KiB 限制。动作的类型和成本声明分散。

| 核对项 | 内容 |
| --- | --- |
| 前端要求 | 按输入类型展示可执行项及禁用原因 |
| 核心要求 | 动作声明输入输出、参数和副作用类别 |
| 验收条件 | 图片不推荐 JSON，文本可手动尝试解析 |
| macOS | B16 图片复制、B23 链接动作。 |
| Windows | B16 图片复制、B13 链接动作。 |
| 仍需完成 | 在同一菜单切换图片、普通文字、超限文字、非法 JSON。逐个验证理由、键盘焦点和实际可点击区域。 |

[`native/ui/actions/menu.rs:130-179`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/actions/menu.rs#L130-L179) · [`native/ui/actions/menu.rs:207-217`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/actions/menu.rs#L207-L217) · [`native/ui/actions/menu.rs:240-275`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/actions/menu.rs#L240-L275) · [`native/offscreen/actions.rs:229-258`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/offscreen/actions.rs#L229-L258) · [`native/rules.rs:46-79`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/rules.rs#L46-L79)

记录　[m1/media-validation](../../m1/media-validation.md) · [m1/design](../../m1/design.md) · [m1/daily-validation](../../m1/daily-validation.md)

## F21

**M1　文本清洗　·　实现缺口**　[T20](cases.md#t20)

中英混排互换修剪与去重顺序、撤销与零提交离屏通过。空值不能直接提交，可撤销、清空步骤或跳过后另行确认非空结果。符合 T20 不自动提交，缺 F21 所写的空结果确认。

| 核对项 | 内容 |
| --- | --- |
| 前端要求 | 空格、空行、重复行、断行、大小写可组合 |
| 核心要求 | 保留换行语义，空结果要求确认，支持撤销一步 |
| 验收条件 | 多行中英混排按所选步骤清洗，顺序可复现 |
| macOS | 未见打包应用完整 T20 记录。 |
| Windows | 未见打包应用完整 T20 记录。 |
| 仍需完成 | 空结果继续禁止自动提交。明确主动确认语义后再改。实测换行、逐步结果、含空行的撤销及实际零误写。 |

[`native/transform/text.rs:13-92`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/transform/text.rs#L13-L92) · [`native/transform.rs:179-182`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/transform.rs#L179-L182) · [`native/offscreen/actions.rs:292-320`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/offscreen/actions.rs#L292-L320)

记录　[m1/actions](../../m1/actions.md)

## F22

**M1　格式转换　·　实现缺口**　[T21](cases.md#t21)　[U19](visual/U19.png)

离屏与词法用例核对了大整数 9007199254740993、重复键、错误行列和 HTML 转换。丢弃样式和链接地址、保留链接文字的提醒在转换预览后才出现，提交前可见，选择前无提醒。

| 核对项 | 内容 |
| --- | --- |
| 前端要求 | 提供 JSON 排版、压缩、HTML 转 Markdown |
| 核心要求 | 安全解析，保留数字字面值，超限或有损先告知 |
| 验收条件 | 无效 JSON 指明位置，不覆盖输入或静默降精度 |
| macOS | B16 实际富文本回读，不等于已验 HTML 转换。 |
| Windows | B16 实际富文本回读，未覆盖整套 JSON、HTML。 |
| 仍需完成 | 选择转换前说明损失。用原字面值比对两种 JSON 及 HTML 输出，确认歧义不覆盖。 |

[`native/transform/json.rs:304-420`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/transform/json.rs#L304-L420) · [`native/transform/markdown.rs:452-504`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/transform/markdown.rs#L452-L504) · [`native/transform.rs:289-291`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/transform.rs#L289-L291) · [`native/ui/actions/document.rs:141-159`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/actions/document.rs#L141-L159)

记录　[m1/actions](../../m1/actions.md) · [m1/media-validation](../../m1/media-validation.md)

## F23

**M1　链接清理　·　部分验证**　[T22](cases.md#t22)　[U02](visual/U02.png)

按位置保留原有编码、重复键和锚点。已知签名及解析歧义有跳过测试，不承诺识别任意自定义签名。

| 核对项 | 内容 |
| --- | --- |
| 前端要求 | 展示参数差异，可逐项保留，疑似签名提示跳过 |
| 核心要求 | 离线按清单移除追踪字段，已知签名或解析歧义不改写 |
| 验收条件 | 其余参数顺序、原始编码、重复键及锚点不变 |
| macOS | B13 链接套模板按完整内容核对，B17 暂停清理，B25 再回读。 |
| Windows | B13 保留重复 id、%2F 和锚点，B17 暂停清理后回读。 |
| 仍需完成 | 同一版本逐项勾回、签名保留、歧义跳过，记录原字节和实际零请求。 |

[`native/transform/links.rs:125-152`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/transform/links.rs#L125-L152) · [`native/transform/links.rs:166-378`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/transform/links.rs#L166-L378) · [`native/offscreen/actions.rs:129-151`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/offscreen/actions.rs#L129-L151)

记录　[m1/daily-validation](../../m1/daily-validation.md) · [m1/archive-validation](../../m1/archive-validation.md) · [m1/shelf](../../m1/shelf.md)

## F24

**M1　变量模板　·　实现缺口**　[T23](cases.md#t23)　[U03](visual/U03.png) · [U18](visual/U18.png) · [U22](visual/U22.png)

命名字段、同名复用、日期默认值和版本固定具备。模板页只统计直接引用当前版的部分规则。旧版本缺清晰升级提示与完整影响范围。

| 核对项 | 内容 |
| --- | --- |
| 前端要求 | 支持创建、复制、修改、删除和引用提示 |
| 核心要求 | 解析命名字段、默认值、日期、当前内容，禁止求值 |
| 验收条件 | 同一变量只填一次，编辑不改变已发布版本 |
| macOS | B13 套用内置模板。未验修改定义后对旧规则的提示。 |
| Windows | B13 同一内置模板。未验新旧依赖升级。 |
| 仍需完成 | 同一姓名和日期各重复引用，计表单字段。修改定义后核对直接与间接引用仍锁旧版，并能明确选择升级。 |

[`native/template/pattern.rs:53-114`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/template/pattern.rs#L53-L114) · [`native/template/catalog.rs:93-191`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/template/catalog.rs#L93-L191) · [`native/ui/templates/desktop.rs:87-98`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/templates/desktop.rs#L87-L98) · [`native/ui/rule_editor.rs:684-731`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/rule_editor.rs#L684-L731)

记录　[m1/templates](../../m1/templates.md) · [m1/daily-validation](../../m1/daily-validation.md)

## F25

**M1　模板填表　·　部分验证**　[T24](cases.md#t24)　[U03](visual/U03.png) · [U22](visual/U22.png) · [U29](visual/U29.png) · [U36](visual/U36.png)

独立调用、取消一层、可选留空、后台必填拒绝有测试。缺参时实际未写未发，恢复提示错误另见 F27。

| 核对项 | 内容 |
| --- | --- |
| 前端要求 | 必填、可选分明，实时预览，取消不写入 |
| 核心要求 | 一次运行固定日期及输入，静默缺参停止 |
| 验收条件 | 无占位符泄漏，取消不改剪贴板 |
| macOS | B13 清理、填 guide、套模板和复制回读。 |
| Windows | B13 同路径。B19 合并后重开仍需填标题。 |
| 仍需完成 | 手动取消、全空白、确认、自动 v2 取消与直接增强连做。第 32 节 D 应由接收控件实际收到一次，历史仍 L。 |

[`native/session/templates.rs:79-206`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/session/templates.rs#L79-L206) · [`native/rules/plan.rs:193-265`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/rules/plan.rs#L193-L265) · [`native/offscreen/automatic.rs:132`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/offscreen/automatic.rs#L132) · [`tests/library/actions.rs:274`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/tests/library/actions.rs#L274)

记录　[m1/daily-validation](../../m1/daily-validation.md) · [m1/merge](../../m1/merge.md)

## F26

**M1　粘贴提交　·　实现缺口**　[T25](cases.md#t25)　[U04](visual/U04.png) · [U26](visual/U26.png) · [U27](visual/U27.png) · [U34](visual/U34.png) · [U38](visual/U38.png)

一次占用和部分、归属不明、已写未发、完整与未知均有分支。缺所有发送尝试独立计数，系统返回零与未调用共用一种结果。U27/U34 重开才见，U38 在托盘。

| 核对项 | 内容 |
| --- | --- |
| 前端要求 | 按第 31 节分别呈现已发出、未发送和结果未知 |
| 核心要求 | 票据一次消费，写前写后核验。独立记录尝试与完成次数 |
| 验收条件 | 部分或未知不补发。系统内容不明不报告已复制 |
| macOS | 命名板和手动接收有证据，未证授权后整链。 |
| Windows | 早期受控 EDIT 观察匹配，部分完成和零调用还缺实际计数。 |
| 仍需完成 | 按回执矩阵重放双击、部分写、换板、部分发送与未知。核对写尝试、写完成、发尝试、发完整、发未知、事件及接收。 |

[`native/engine.rs:390-435`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/engine.rs#L390-L435) · [`native/session.rs:1447-1453`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/session.rs#L1447-L1453) · [`native/platform/windows/focus.rs:531-550`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/platform/windows/focus.rs#L531-L550) · [`native/shell.rs:77-89`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/shell.rs#L77-L89) · [`tests/submission.rs:689-771`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/tests/submission.rs#L689-L771)

记录　[m0/mac-run](../../m0/mac-run.md) · [m0/vm-run](../../m0/vm-run.md)

## F27

**M1　直接增强粘贴　·　复现偏差**　[T26](cases.md#t26)　[U36](visual/U36.png)

独立入口只取当前项。缺参两例均零写零发，重开却报没有可用的文本。两平台都报告完整性不足，免写发出只有替身正例。

| 核对项 | 内容 |
| --- | --- |
| 前端要求 | 独立入口，遇到缺参或失效提示打开面板 |
| 核心要求 | 只用本次当前项，缺参停止。仅全格式、代次和目标一致才可免写 |
| 验收条件 | 无历史替代。不可证实的原样请求停止，不强转文本 |
| macOS | Mac 当前 complete=false。B17 暂停读取是手动路径。 |
| Windows | Windows 当前也为 false。B17 手动处理不能代替独立增强。 |
| 仍需完成 | 缺参要提示重选或手动录入。缺暂停时另行授权的独立增强入口。另验延迟提供方、无历史和撤权。证据不足继续停止，不放宽免写。 |

[`native/session/live.rs:332-341`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/session/live.rs#L332-L341) · [`native/session.rs:955-962`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/session.rs#L955-L962) · [`native/platform/macos/board.rs:277-278`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/platform/macos/board.rs#L277-L278) · [`native/platform/windows/clipboard.rs:622-624`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/platform/windows/clipboard.rs#L622-L624) · [`tests/submission.rs:903-1017`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/tests/submission.rs#L903-L1017)

记录　[m1/archive-validation](../../m1/archive-validation.md)

## F28

**M1　手动转规则　·　复现偏差**　[T27](cases.md#t27)　[U06](visual/U06.png) · [U28](visual/U28.png) · [U29](visual/U29.png) · [U31](visual/U31.png) · [U32](visual/U32.png) · [U33](visual/U33.png)

手动配置和上游分开，原位合并可行。来源未知但目标已知时草稿漏掉来源条件，另一来源样本也可发布。仍需点发布，欠缺的是对范围变化的明确选择。

| 核对项 | 内容 |
| --- | --- |
| 前端要求 | 分开规则与手动步骤。只把手动配置存成草稿 |
| 核心要求 | 只复用获准配置，不带实填、样本、授权或原窗口。缺失范围留待选择 |
| 验收条件 | U31–33 不复制上游，合并需同范围且用户明确选择 |
| macOS | B19 客机套件，未实操打包程序合并后重启。 |
| Windows | B19 程序合并重开，A v2 保持顺位、B 独立未启用。 |
| 仍需完成 | 缺失条件留待选择或显式移除。实测 U31 至 U33 各种去向、上游只执行一次，名称、实填和样本不写入配置。 |

[`native/session/rules.rs:346-412`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/session/rules.rs#L346-L412) · [`native/rules/book.rs:98-126`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/rules/book.rs#L98-L126) · [`native/offscreen/reuse.rs:1`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/offscreen/reuse.rs#L1) · [`tests/library/rules.rs:403`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/tests/library/rules.rs#L403)

记录　[m1/merge](../../m1/merge.md)

## F29

**M1　条件与顺序　·　部分验证**　[T28](cases.md#t28)　[U06](visual/U06.png) · [U07](visual/U07.png)

初始输入、全部或任一、未知取反和非法正则有覆盖。仅目标命中的专门理由主要在联测。

| 核对项 | 内容 |
| --- | --- |
| 前端要求 | 按原输入判断条件，显示无法判定、未到达和已跳过 |
| 核心要求 | 限制正则成本。前序停止仅影响其后普通规则。未知取反仍未知 |
| 验收条件 | 不支持的字段禁止发布，错误正则给出修复提示 |
| macOS | 前台仅提供线索。B27 名称和图标不提高证据等级。 |
| Windows | 进程所有者仅提供线索或未知。打包程序的来源显示不能证明可确认来源。 |
| 仍需完成 | 实测复制规则含目标、错误表达式、未知取反与任一目标为真。在真实预览区分条件理由和触发入口。 |

[`native/rules/conditions.rs:163-271`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/rules/conditions.rs#L163-L271) · [`native/rules/execute.rs:328-370`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/rules/execute.rs#L328-L370) · [`native/rules/execute/tests.rs:245`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/rules/execute/tests.rs#L245)

记录　[m1/sources](../../m1/sources.md) · [m1/rules](../../m1/rules.md)

## F30

**M1　复制规则　·　部分验证**　[T29](cases.md#t29)　[U17](visual/U17.png) · [U21](visual/U21.png) · [U35](visual/U35.png)

两个输出各从初值开始，失败丢弃中间结果。隔离样本系统四行、历史三行，跳过后仍三行。实际回写要等保存成功。

| 核对项 | 内容 |
| --- | --- |
| 前端要求 | 区分历史与系统输出，展示命中链和最终写回内容 |
| 核心要求 | 分开处理两个输出，写回需显式开启，合并意图后单次提交 |
| 验收条件 | 历史整理不回写。多次请求最多合并写一次，回声不重触发 |
| macOS | B15 临时历史清链接，系统保留原文。平台不提供可靠互斥，按裁定禁后台回写。 |
| Windows | B15 本机库历史专用清理，显式回写观察一次序号改变，重开已关闭。 |
| 仍需完成 | M4 存 M3 后核对重开、附件和索引。Win 双请求合一、回声迟到、外部同文与保存失败。轮询次数不能代替调用次数。 |

[`native/rules/execute.rs:401-435`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/rules/execute.rs#L401-L435) · [`native/session/live.rs:222-278`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/session/live.rs#L222-L278) · [`native/session/library.rs:479-509`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/session/library.rs#L479-L509) · [`native/rules/execute/tests.rs:183-243`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/rules/execute/tests.rs#L183-L243)

记录　[m1/rules-validation](../../m1/rules-validation.md)

## F31

**M1　粘贴规则　·　复现偏差**　[T30](cases.md#t30)　[U11](visual/U11.png) · [U24](visual/U24.png) · [U28](visual/U28.png) · [U30](visual/U30.png)

按目标准备自动预览，变化时作废旧结果。手填 Obsidian 的联测通过，传入 Windows 适配器形态 Obsidian.exe 则未命中。合成身份示例，未启动该应用。

| 核对项 | 内容 |
| --- | --- |
| 前端要求 | 显示变化、命中原因，规则更新提示重新试算 |
| 核心要求 | 普通条件读初始输入，动作顺序传值。预览只运行本地纯动作 |
| 验收条件 | 启停、移序、回退都作废旧确认。失效时不提交 |
| macOS | B25 原生浮条配合模拟目标核对跳过、恢复。 |
| Windows | 早期 EDIT 回焦未覆盖换目标后规则重算，显示名与原标识问题已在引擎复现。 |
| 仍需完成 | 直接选择可识别的应用标识或准确提示输入形式。不要放宽普通条件。真目标配合三类来源、切窗和撤权，核对旧预览不可用。 |

[`native/session/actions.rs:138-179`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/session/actions.rs#L138-L179) · [`native/rules/conditions.rs:239-271`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/rules/conditions.rs#L239-L271) · [`native/platform/windows/focus.rs:419-453`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/platform/windows/focus.rs#L419-L453) · [`native/offscreen/automatic.rs:76-182`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/offscreen/automatic.rs#L76-L182)

记录　[m1/shelf](../../m1/shelf.md) · [m1/rules](../../m1/rules.md)

## F32

**M1　顺序工作流　·　实现缺口**　[T31](cases.md#t31)　[U13](visual/U13.png) · [U17](visual/U17.png) · [U30](visual/U30.png)

不可变规则、流程与模板引用、停用、排序、循环和回退有测试。步骤只有启用、操作与通道，缺稳定步骤标识和普通动作版本。

| 核对项 | 内容 |
| --- | --- |
| 前端要求 | 新建、排序、复制、禁用动作，引用已存流程 |
| 核心要求 | 生成不可变版本，校验输入输出，阻止循环引用 |
| 验收条件 | 停用某步可复算，更新流程不暗改已发布规则 |
| macOS | B17 独立测试进程重开读回 v1。 |
| Windows | B15 发布后重开保持 v2。 |
| 仍需完成 | 补齐逐步版本与类型追踪。两端同一共享流程升级、回退、拒删被引用模板，旧操作资格不能恢复。 |

[`native/rules.rs:45-79`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/rules.rs#L45-L79) · [`native/rules/book.rs:131-198`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/rules/book.rs#L131-L198) · [`native/rules/plan.rs:193-295`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/rules/plan.rs#L193-L295) · [`native/rules/book/tests.rs:203`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/rules/book/tests.rs#L203)

记录　[m1/archive-validation](../../m1/archive-validation.md) · [m1/rules-validation](../../m1/rules-validation.md)

## F33

**M1　规则模拟器　·　复现偏差**　[T32](cases.md#t32)　[U07](visual/U07.png) · [U21](visual/U21.png) · [U32](visual/U32.png) · [U33](visual/U33.png)

联测会漏掉复制入口的排除与严格未知。两组合成元数据被正式入口 Policy::allows 拒绝，模拟器却展示候选并认作正例。另有样本过期、缺参和未到达保护。

| 核对项 | 内容 |
| --- | --- |
| 前端要求 | 区分试填和全链联测。显示版本顺序与被阻断步骤 |
| 核心要求 | 使用独立样本与替身，核对启用代次、依赖和策略。无真实系统调用 |
| 验收条件 | 零真实读写，不发键。新步骤需要可达正例，缺参不代填 |
| macOS | B15 打包程序发布一条网址规则，B19 合并套件。 |
| Windows | B15 同一网址规则，B19 打包程序原位合并。 |
| 仍需完成 | 统一入口判断，受阻无候选、无发布凭据。核验新步骤全覆盖、提交时样本修订与顺序变化。多例同屏缺失和能否发布分开判。 |

[`native/rules/execute.rs:491-519`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/rules/execute.rs#L491-L519) · [`native/session/rules.rs:203-318`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/session/rules.rs#L203-L318) · [`native/storage.rs:464-482`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/storage.rs#L464-L482) · [`native/storage/db.rs:212-239`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/storage/db.rs#L212-L239)

记录　[m1/rules-validation](../../m1/rules-validation.md) · [m1/merge](../../m1/merge.md)

## F34

**M1　本地存储保护　·　实现缺口**　[T33](cases.md#t33)

本机库和系统钥匙有正常路径，残缺库不当新库。先取钥，再在开库后检查库能力，未见独立预检或迁移前短期恢复副本及中断核验。

| 核对项 | 内容 |
| --- | --- |
| 前端要求 | 密钥不可用时显示仅本次会话，不静默降级 |
| 核心要求 | 库、附件和索引受保护，密钥交给系统保管 |
| 验收条件 | 密钥锁定不覆盖原库，不产生明文副本 |
| macOS | B17 新库双进程重开。B18 坏库临时编辑。B11 换签后旧库对话取消。 |
| Windows | B18 新库重开、遮盖与收藏保留，仍暂停。 |
| 仍需完成 | 两端实际不可用后重启、临时输入、解锁，不补录、不合并。核对原库、恢复目录与独立迁移副本。 |

[`native/storage/db.rs:75-106`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/storage/db.rs#L75-L106) · [`native/storage/keys/macos.rs:59-127`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/storage/keys/macos.rs#L59-L127) · [`native/storage/keys/windows.rs:52-112`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/storage/keys/windows.rs#L52-L112) · [`native/storage.rs:517-569`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/storage.rs#L517-L569) · [`native/storage/db.rs:279-290`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/storage/db.rs#L279-L290) · [`native/storage/db.rs:334-345`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/storage/db.rs#L334-L345)

记录　[m1/archive-validation](../../m1/archive-validation.md) · [m1/quick-validation](../../m1/quick-validation.md) · [m1/daily-validation](../../m1/daily-validation.md)

## F35

**M1　错误与恢复　·　实现缺口**　[T34](cases.md#t34)

事务前重验，保存成功才派生回写。独立库用 max_page_count 模拟写满，覆盖回滚、错钥和异常标记。收尾错误被丢弃，未证所有在途操作都已结算。

| 核对项 | 内容 |
| --- | --- |
| 前端要求 | 区分可重试、权限不足、已复制及任务过期 |
| 核心要求 | 错误码和恢复操作分离，不在日志中写正文 |
| 验收条件 | 保存失败无后续保存事件，过期任务不回写 |
| macOS | 开发机真实临时库故障注入，未在打包程序做全场强退。 |
| Windows | B19 残缺库和 B15 正常重开不涵盖写满与迁移中断。 |
| 仍需完成 | 规则已提交、计划未切换时发旧操作或强退。再验磁盘满、迁移中断、旧版或新版完整、无重放、无虚假保存完成。 |

[`native/storage.rs:406-422`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/storage.rs#L406-L422) · [`native/storage.rs:612-617`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/storage.rs#L612-L617) · [`native/storage/db.rs:242-251`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/storage/db.rs#L242-L251) · [`native/session.rs:692-715`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/session.rs#L692-L715) · [`native/storage/db/tests.rs:128-192`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/storage/db/tests.rs#L128-L192) · [`native/session/library.rs:479-509`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/session/library.rs#L479-L509)

记录　[m1/rules-validation](../../m1/rules-validation.md) · [m1/merge](../../m1/merge.md)

## F36

**M1　资料库　·　实现缺口**　[T35](cases.md#t35)　[U05](visual/U05.png) · [U22](visual/U22.png)

资料库释放旧目标，取回后仍打开。数据库开库查询全部正文、HTML 和图片编码。分页显示、延迟解码不等于按需读详情。

| 核对项 | 内容 |
| --- | --- |
| 前端要求 | 列表筛选、批量清理、详情、规则来源和设置 |
| 核心要求 | 按需读详情，管理窗口不沿用旧目标发送 |
| 验收条件 | 默认仅复制，收起清预览与私密值，可复用窗口资源 |
| macOS | B17 取较早项并回读，B27 双来源资料库实拍。 |
| Windows | B17 取较早项并回读，保持窗口。 |
| 仍需完成 | 按需读详情并测大库。U22 试填、菜单、剪切、Win Shift+Insert、清空再开、实际读屏与百次复用同轮核对。 |

[`native/session/library.rs:81-98`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/session/library.rs#L81-L98) · [`native/storage/db.rs:405-452`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/storage/db.rs#L405-L452) · [`native/storage/db.rs:490`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/storage/db.rs#L490) · [`native/offscreen/archive.rs:189`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/offscreen/archive.rs#L189)

记录　[m1/archive-validation](../../m1/archive-validation.md) · [m1/icons](../../m1/icons.md)
