# B27 界面逐页比对

[结论](README.md) · [逐项核查](features.md) · [双端用例](cases.md) · [画面对照](visual.md) · [架构与交错](architecture.md) · [平台与基准](platform.md) · [复现场景](probes.md)

[原始交互图册](../../0.2/Cliploom-UX.pdf)共 38 页。U08、U09、U15、U16 属后续阶段，余下 34 页均按页核对。30 页有同一或相近状态，U27、U34、U36 只能捕捉重新打开后的状态，U38 缺同类画面。**30 不是通过页数。**

左侧是图册原页的应用区域。右侧是 B27 渲染，合成样本和平台可能不同。为并排阅读统一显示宽度，未用缩放后的像素证明尺寸或精确匹配。U01 使用系统图标和合成记录。普通离屏样本无系统图标时走类型图标。真实双来源见 [Mac 客机](../../m1/assets/mac-b27-duo.png)、[Windows 客机](../../m1/assets/tiny-b27-duo.png)和[原生记录](../../m1/icons.md)。U32、U33 和 U35–U36 有额外的独立测试。查看 [U33 填写](visual/extra-u33-fill.png)、[结果](visual/extra-u33-output.png)与 [U36 无匹配历史](visual/extra-u36-empty.png)。

**主路径相符** 只表示画面中的核心分区和操作相符。**平台分流** 按平台能力或设置展示差别。其余项直接写出缺口。操作结果需另查对应的 T 用例。

| 对照图 | 主界面 | 涉及功能 | 视觉判断 |
| --- | --- | --- | --- |
| [U01](visual/U01.png) | 快捷面板 | [F10](features.md#f10)、[F12](features.md#f12) | 部分符合 |
| [U02](visual/U02.png) | 链接动作与预览 | [F18](features.md#f18)、[F23](features.md#f23) | 操作偏差 |
| [U03](visual/U03.png) | 手动套用模板 | [F24](features.md#f24)、[F25](features.md#f25) | 部分符合 |
| [U04](visual/U04.png) | 内容变化 | [F08](features.md#f08)、[F26](features.md#f26) | 平台分流 |
| [U05](visual/U05.png) | 资料库 | [F36](features.md#f36) | 主路径相符 |
| [U06](visual/U06.png) | 规则草稿 | [F28](features.md#f28)、[F29](features.md#f29) | 操作偏差 |
| [U07](visual/U07.png) | 链接规则联测 | [F29](features.md#f29)、[F33](features.md#f33) | 明显缺口 |
| [U10](visual/U10.png) | 首次设置 | [F01](features.md#f01)、[F03](features.md#f03) | 主路径相符 |
| [U11](visual/U11.png) | 规则命中 | [F31](features.md#f31) | 主路径相符 |
| [U12](visual/U12.png) | 有新增的搜索 | [F11](features.md#f11) | 平台分流 |
| [U13](visual/U13.png) | 顺序工作流 | [F32](features.md#f32) | 部分符合 |
| [U14](visual/U14.png) | 隔离试用 | [F01](features.md#f01) | 主路径相符 |
| [U17](visual/U17.png) | 复制时处理 | [F30](features.md#f30)、[F32](features.md#f32) | 部分符合 |
| [U18](visual/U18.png) | 模板编辑 | [F24](features.md#f24) | 主路径相符 |
| [U19](visual/U19.png) | JSON 压缩 | [F22](features.md#f22) | 部分符合 |
| [U20](visual/U20.png) | 两路快捷键 | [F03](features.md#f03) | 平台分流 |
| [U21](visual/U21.png) | 复制规则联测 | [F30](features.md#f30)、[F33](features.md#f33) | 明显缺口 |
| [U22](visual/U22.png) | 模板试填 | [F24](features.md#f24)、[F25](features.md#f25)、[F36](features.md#f36) | 主路径相符 |
| [U23](visual/U23.png) | 原文预览 | [F17](features.md#f17)、[F18](features.md#f18) | 主路径相符 |
| [U24](visual/U24.png) | 临时跳过 | [F18](features.md#f18)、[F31](features.md#f31) | 部分符合 |
| [U25](visual/U25.png) | 刷新后重选 | [F11](features.md#f11) | 主路径相符 |
| [U26](visual/U26.png) | 二次覆盖确认 | [F08](features.md#f08)、[F26](features.md#f26) | 操作偏差 |
| [U27](visual/U27.png) | 已复制但未发出 | [F07](features.md#f07)、[F26](features.md#f26) | 缺即时画面 |
| [U28](visual/U28.png) | 自动步骤与追加 | [F28](features.md#f28)、[F31](features.md#f31) | 部分符合 |
| [U29](visual/U29.png) | 自动后填模板 | [F25](features.md#f25)、[F28](features.md#f28) | 部分符合 |
| [U30](visual/U30.png) | 已发布版本详情 | [F31](features.md#f31)、[F32](features.md#f32) | 主路径相符 |
| [U31](visual/U31.png) | 自动与手动结果 | [F28](features.md#f28) | 部分符合 |
| [U32](visual/U32.png) | 独立草稿被前序停止 | [F28](features.md#f28)、[F33](features.md#f33) | 明显缺口 |
| [U33](visual/U33.png) | 原位合并 | [F28](features.md#f28)、[F33](features.md#f33) | 明显缺口 |
| [U34](visual/U34.png) | 发出粘贴请求 | [F26](features.md#f26) | 缺即时画面 |
| [U35](visual/U35.png) | 已整理的历史 | [F18](features.md#f18)、[F30](features.md#f30) | 明显缺口 |
| [U36](visual/U36.png) | 直接增强缺标题 | [F25](features.md#f25)、[F27](features.md#f27) | 缺即时画面 |
| [U37](visual/U37.png) | 复制焦点 | [F11](features.md#f11)、[F12](features.md#f12) | 主路径相符 |
| [U38](visual/U38.png) | 仅复制完成 | [F26](features.md#f26) | 缺即时画面 |

## 跨页要求

尺寸按 [0.2 第 07 至 10 节](../../0.2/02-experience.md)及后续决定核对。下列像素抽样取自原大小离屏图，采用 sRGB 相对亮度计算，非并排缩略图取样。

| 项目 | B27 复核结果 |
|---|---|
| 底部面板与卡片 | 通常两侧各 16、底部 12，去掉宽度上限。U01 是 1312×324，五张约 244×200，间隔与圆角 12。768×324 为三张。深色检索宽屏为四列。按宽高断点重排，工作区低于 600 不必然进入紧凑布局。 |
| 管理页 | 1244×627 的稿面。资料库 ≥1100 三栏，860 至 1099 收起导航，更窄时列表与详情分层。规则和模板的侧栏也要求高 ≥540。 |
| 屏幕优先级 | Mac 以指针屏定位，未优先取目标几何。Windows 只有允许发送且已有目标中心时才优先用目标，其他情况用指针。目标与指针在不同屏的行为不能判为完全一致。全屏、台前调度、跨屏缩放待实测。 |
| 字体与缩放 | 默认正文 14、小字 13，紧凑动作结果为 13。Win 框架读取系统文字比例，Mac 在对应适配层返回 1。2× 像素缓冲不等于 200% 字号，未核实大字无裁切。 |
| 点击区域 | 目标至少 32×32。紧凑清洗按钮高 26，偏好页签可低至 24、27、30，收藏按钮 30×30。选中勾图形是装饰，不作为按钮判定。 |
| 颜色与焦点 | 色卡 #888888 白字 3.545∶1，#898989 采用 #182E2D 为 4.091∶1，都低于 4.5。Safari 应用标题两色样本 6.14 和 4.61。U37 焦点圈两侧各 2 像素、11.96∶1，空闲搜索框描边 2.76∶1。U01 次级按钮描边对白 1.50∶1。描边不足不等于按钮没有文字提示。 |
| 选中与悬停 | U05 已选底色与悬停色约 1.02∶1。缺独立选中勾。卡片有选中勾和外框，键盘焦点与卡片选择分别判断。辅助树的数字位置节点与可见操作范围仍要用真实读屏核对。 |
| 快捷键与取消 | 组字和混合键有保护。退出普通搜索会清选择，不会回到先前选卡。刷新清选择符合另一个场景，不应为恢复焦点而恢复旧提交资格。 |
| 主题与动效 | 已使用主色 #006D60、浅底 #F5F8F5、警示 #AC4A2B。深色 #172625 针对特定 Windows 卡片页，并非全应用深色。动效时长倍率为 0，未验系统减动与降低透明度。 |

可查 [窗口几何](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui.rs#L403-L445)、[Mac 屏幕](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/platform/macos.rs#L238-L255)、[Win 屏幕](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/platform/windows.rs#L478-L490)、[色卡](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/cards.rs#L2207-L2215)、[收藏控件](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/cards.rs#L2340-L2366)和[系统文字缩放](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/vendor/cpui/src/platform.rs#L230-L260)。

## U01　快捷面板

**部分符合**　[U01](visual/U01.png)　[`native/ui/cards.rs`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/cards.rs)

本页一行五列、顶部工具栏和底部操作栏均在。列数随可用宽度变化。新要求改用真图标和主色，标签只写应用名或未知。

图稿部分卡可数字直贴，B27 所有数字都只选中。数字选择后还需单独确认。

## U02　链接动作与预览

**操作偏差**　[U02](visual/U02.png)　[`native/ui/actions/document.rs`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/actions/document.rs)

左右分区、删除线、结果与保留参数选择已实绘。

原稿有原文、纯文本、处理结果三态。成品用两项和额外跳过按钮。读屏名「查看原文」实际切换本次输出，须明确后果。

## U03　手动套用模板

**部分符合**　[U03](visual/U03.png)　[`native/ui/fill.rs`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/fill.rs)

标题只填一次，左侧沿用上一步，右侧输出 Markdown，底栏可复制或粘贴。

增加模板选择和「继续处理」。后者的读屏名称是「应用模板」，需统一名称，另验焦点顺序。

## U04　内容变化

**平台分流**　[U04](visual/U04.png)　[`native/ui/cards/read.rs`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/cards/read.rs)

橙色提示、旧结果、保留新内容、仅复制旧结果及刷新路径可见。

示例目标在拒绝后已释放，成品标为仅复制。「仅复制旧结果…」的读屏名为「仍要替换…」。覆盖入口仅在可复核时开放，Mac 不应强行补入口。

## U05　资料库

**主路径相符**　[U05](visual/U05.png)　[`native/ui/archive.rs`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/archive.rs)

导航、搜索列表、详情和上次手动步骤落在三栏中，能从详情仅复制。

多了返回、预览与管理入口。旧截图的来源状态按新要求移除。此图为无系统图标的测试场景，另见双来源原生图。

## U06　规则草稿

**操作偏差**　[U06](visual/U06.png)　[`native/session/rules.rs`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/session/rules.rs)

三类条件、顺序动作、停止开关、保存草稿和模拟运行都可见。

来源与目标改为文字框，当前图只能证明已填条件的状态。来源不明而目标可用时生成草稿可漏掉来源条件，需明确选择范围。

## U07　链接规则联测

**明显缺口**　[U07](visual/U07.png)　[`native/ui/rules/lab/desktop.rs`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/rules/lab/desktop.rs)

能填写样本、对照一个未知来源分支、查看轨迹和输出。

原稿四例分别为命中、换目标、来源未知和签名保护。当前是单个输入的轨迹，切换样本按钮不等于四例结果。

## U10　首次设置

**主路径相符**　[U10](visual/U10.png)　[`native/ui/welcome.rs`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/welcome.rs)

双栏、保留范围、键位与暂不开启、示例入口相符。

按日用需求拆分临时和本机两种开启方式，首开可改面板键，独立增强在设置录制。仍需在两端重验首次授权全过程。

## U11　规则命中

**主路径相符**　[U11](visual/U11.png)　[`native/ui/cards/review.rs`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/cards/review.rs)

命中卡上方有已发布版本、处理结果、跳过与查看规则，底栏标明将粘贴的内容。

图为合成目标，图标走类型回退。已检查 Mac 原生布局和透明度，不能据此断言真实目标匹配与发送。

## U12　有新增的搜索

**平台分流**　[U12](visual/U12.png)　[`native/ui/cards/search.rs`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/cards/search.rs)

三张冻结卡、右侧键盘提示、顶部刷新和未选中时的禁用按钮相符。

左侧增加资料库和设置。程序图是强制深色离屏，B24 客机验证英文刷新，Windows 原生拼音和长按仍缺。

## U13　顺序工作流

**部分符合**　[U13](visual/U13.png)　[`native/ui/rule_editor/desktop.rs`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/rule_editor/desktop.rs)

修剪、删空行、去重顺序及独立样本的两行输出可见。

原稿「回看复制规则示例」没有同位置入口。「保存为新版本」改为先联测再发布，符合后续发布约束。

## U14　隔离试用

**主路径相符**　[U14](visual/U14.png)　[`native/ui/welcome.rs`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/welcome.rs)

示例网址的删除线、结果、无系统写入说明和返回入口均有。

另加示例卡片入口。当前为固定教学示例，静态对照不能替代真实菜单、输入法和剪贴板计数。

## U17　复制时处理

**部分符合**　[U17](visual/U17.png)　[`native/ui/rule_editor/desktop.rs`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/rule_editor/desktop.rs)

历史显示三行、系统四行且不回写，实际界面分开显示两路。

缺直接「查看步骤」入口，引用版本通过选择框展示。固定动作试算不代表真实复制已联测。

## U18　模板编辑

**主路径相符**　[U18](visual/U18.png)　[`native/ui/templates/desktop.rs`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/templates/desktop.rs)

变量标签、取值方式、样本、预览与 v1 引用提示均可见。

新增正文与写法切换。发布引用仍固定旧版本，引用方有没有升级提示要另验。

## U19　JSON 压缩

**部分符合**　[U19](visual/U19.png)　[`native/ui/actions/document.rs`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/actions/document.rs)

带行号的输入与压缩结果、撤销与目标可见。

原稿单列格式检查通过和保留字段数，成品主要显示行数变化。另通过精度及歧义用例核对转换。

## U20　两路快捷键

**平台分流**　[U20](visual/U20.png)　[`native/ui/preferences/hotkeys.rs`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/preferences/hotkeys.rs)

面板键、直接增强、系统粘贴与录制都保留。

左图是 Windows 已绑定示例，右图是 Mac 未启用发送。新版本单独保存键位，直接增强按本次启用。冲突与松键仍需原生组合验收。

## U21　复制规则联测

**明显缺口**　[U21](visual/U21.png)　[`native/rules/execute.rs`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/rules/execute.rs)

有历史候选、系统候选和执行轨迹。

原稿列三例，包括未命中和已排除来源。成品单例，且模拟可把入口拒绝的样本判成发布正例。

## U22　模板试填

**主路径相符**　[U22](visual/U22.png)　[`native/ui/templates/desktop/trial.rs`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/templates/desktop/trial.rs)

独立样本、双栏预览、无接收窗口和返回编辑均可见。

原稿明确输出 Markdown，成品泛称生成文本。仅有画面不能证明剪切、菜单粘贴、撤销均隔离。

## U23　原文预览

**主路径相符**　[U23](visual/U23.png)　[`native/ui/cards/read.rs`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/cards/read.rs)

未选动作时只有原链接及提示，底部保留清理、复制或粘贴。

上方多了模板、编辑副本和动作入口。当前样本为普通链接，不涵盖已整理的历史副本。

## U24　临时跳过

**部分符合**　[U24](visual/U24.png)　[`native/ui/cards/review.rs`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/cards/review.rs)

原文和恢复按钮出现，卡片、底栏提示联动，规则保持启用。

原稿显示跳过步骤数和保留参数的解释。成品说明本次使用原文、切卡后恢复，未给出跳过数量。

## U25　刷新后重选

**主路径相符**　[U25](visual/U25.png)　[`native/ui/cards/search.rs`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/cards/search.rs)

保留「项目」，三条变四条，首卡仍有新增徽标，顶部提示已刷新并清除原选择。

增加收藏等操作。右图为离屏布局，Windows 实际交互证据另列。

## U26　二次覆盖确认

**操作偏差**　[U26](visual/U26.png)　[`native/ui/cards/read.rs`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/cards/read.rs)

只显示旧结果，默认焦点在保留当前内容，操作与保留分开。

屏幕显示「覆盖并仅复制」，读屏名称为「确认替换并复制」，保留按钮也有两种名称。当前对照使用可覆盖的模拟平台。

## U27　已复制但未发出

**缺即时画面**　[U27](visual/U27.png)　[`native/session.rs`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/session.rs)

原稿要求目标窗口变化后立即提示。B27 可保存这一结果，在再次呼出后展示上次状态。

右图是重新打开后的面板。没有捕捉到操作当下的可见提示。

## U28　自动步骤与追加

**部分符合**　[U28](visual/U28.png)　[`native/ui/actions/menu.rs`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/actions/menu.rs)

自动步骤只读、版本与手动追加分区均有，未提供无手动步骤的建规则入口。

原稿有突出的一键 Markdown 入口和删除参数数量，成品为普通模板入口与较笼统的行数。实际来源显示未知。

## U29　自动后填模板

**部分符合**　[U29](visual/U29.png)　[`native/ui/fill.rs`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/fill.rs)

清理后的地址保留，模板标题、实时预览、继续、复制和粘贴都可见。

「规则带入 1 条」按规则计，原稿按步骤计。继续处理的可见与读屏名称不同。

## U30　已发布版本详情

**主路径相符**　[U30](visual/U30.png)　[`native/ui/rules/published.rs`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/rules/published.rs)

显示生效版本、条件、动作、停止说明与冲突示例入口，查看不自动生成草稿。

右上有返回箭头，冲突示例未展开。截图核对的是只读详情，不据此推断旧版本升级与回退均已验收。

## U31　自动与手动结果

**部分符合**　[U31](visual/U31.png)　[`native/ui/actions/document.rs`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/actions/document.rs)

上游网址与手动追加结果分开展示，只有手动配置可建草稿。

步骤计数与原稿的 01、02 编号不同。此样本来源未知，不能替代未确认范围的发布测试。

## U32　独立草稿被前序停止

**明显缺口**　[U32](visual/U32.png)　[`native/ui/rules/lab.rs`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/rules/lab.rs)

隔离复现可见前序命中后停止、独立草稿未到达，联测不能直接通过。

原稿的保留独立草稿、保留手动套用和追加到指定草稿三种去向，现集中为返回编辑、运行联测和原位合并，缺独立手动套用入口。

## U33　原位合并

**明显缺口**　[U33](visual/U33.png)　[`native/ui/rules/lab/merge.rs`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/rules/lab/merge.rs)

同一范围的原位联测可通过，v1 到 v2 说明存在，输出要切换查看。

原稿把结果和缺标题警告同时突出，程序仅留底部小字。缺显式「只保存草稿」「返回独立草稿」路径。

## U34　发出粘贴请求

**缺即时画面**　[U34](visual/U34.png)　[`native/session.rs`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/session.rs)

成品只报告请求发出，不判定实际插入，复现图是下一次打开的消息。

未见原稿中的即时成功浮层。不能用重新打开的文字证明接收控件插入。

## U35　已整理的历史

**明显缺口**　[U35](visual/U35.png)　[`native/ui/cards/read.rs`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/cards/read.rs)

真实引擎在隔离样本中将四行整理为三行，预览显示历史副本和规则名。

一边写历史已处理，一边写「没有处理步骤」。缺原稿右侧的复制时操作、当时未回写和不可恢复前态说明。

## U36　直接增强缺标题

**缺即时画面**　[U36](visual/U36.png)　[`native/session/live.rs`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/session/live.rs)

专测中缺参停止且未写入和发键。成品重开后显示「没有可用的文本」。

通用失败消息盖住了缺少必填项的提示，未生成具体缺失的字段名，用户也看不到如何补填。右图只反映重开状态。

## U37　复制焦点

**主路径相符**　[U37](visual/U37.png)　[`native/ui/cards/search.rs`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/ui/cards/search.rs)

第二张卡片已选，复制按钮有焦点外圈与 Enter 提示。

普通按钮写「复制原文」，辅助名为「复制纯文本」。宽屏图为离屏，Tiny11 窄屏另有实证。不能代替真实读屏。

## U38　仅复制完成

**缺即时画面**　[U38](visual/U38.png)　[`native/shell.rs`](https://github.com/hxsf/sider/blob/32c9ef1538940ffe9ce850db8ef46e330739930a/native/shell.rs)

成品的普通复制在能重开且已收起时用菜单栏或托盘提示，资料库、替换与保留窗口的反馈在原界面。本页没有同态程序截图。

原稿有完整的已复制、手动粘贴、未发键说明。菜单反馈是实现取舍，未证明用户看到等价提示。
