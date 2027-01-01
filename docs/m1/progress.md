# Cliploom M1 进度 · 截至 B40

**可试用版本为 B40（`0.5.0-alpha.30`，应用源码 `2c59bc0`），支持 Apple Silicon Mac 和 Windows ARM64。** 建议先用默认的仅复制模式。[日用指南](README.md)介绍安装与快捷键，[资料库](archive.md)适合连续取用记录，[规则与流程](rules.md)介绍联测和发布。

**[B40 卡片与双列](../acceptance/b40/README.md)**　输入中提示回车进入结果，保留每张卡的可读序号。窄屏可以看清命中原因与重复次数。已修正 [B39](../acceptance/b39/README.md) 两项 Mac 原生失败。到期记录不再等到下一轮数据库维护才从可见列表移除。

**[B38 连续搜索与代码卡片](../acceptance/b38/README.md)**　继续输入时减少长文重复读取，搜索未完成可重试。代码卡片优先在字段间换行，分组和删除时显示相同的字段标题。Windows 实包重开后未补录关闭期间的内容。

**[B37 资料库与覆盖确认](../acceptance/b37/README.md)**　代码摘要显示实际字段。共享正文在一个查询批次里只读一次。覆盖确认会等待回执再报告结果。两端另做[组合负载](../acceptance/b37/mixed.md)。

**[B36 清空后的下一张图](../acceptance/b36/README.md)**　在途图片尚未开始解码就被清空时，下一条新记录可以使用已释放的位置。

**[B35 首开与恢复](../acceptance/b35/README.md)**　修复窄屏首开、恢复原因截断和 Markdown 链接误认成 JSON 的问题。此前 [B34 实包](../acceptance/b34/README.md)验证了三种输出、Mac 手动草稿原位合并和 Windows 异常退出后暂停。

**[B33 保存与手动调序](../acceptance/b33/README.md)**　新增保存前自动归组、历史格式选择与按原版本回看。此前 [B31](../acceptance/b31/README.md)验证不同来源同文与重开，[B32](../acceptance/b32/README.md)修正窗体尺寸、确认期限、另存和退出，补充[原生三轮负载](../acceptance/b32/performance.md)与[24 节设计逐项核对](../acceptance/b32/architecture.md)。

**[B30 修补与双端验收](../acceptance/b30/README.md)**　资料库改为按需加载，修正分组、晚图排序和新库中断恢复。增加数字直贴、保留历史的全部停止、单次增强、多样本对照和固定步骤版本。历史基线见[B27 复审](../acceptance/b27/README.md)与[B28 修补](../acceptance/b28/README.md)。

本页按[原始工作簿](../0.2/Cliploom-Backlog.xlsx)逐项对照 M1 的 27 项功能与主用例，以 [0.3 定稿](../0.3/00-baseline.md)为准。功能已可操作、测试套件通过和两端原生验收分别记录。**M1 尚未完成全量验收。**

[B27](icons.md) 展示应用图标和主色卡片。[B26 来源与搜索](sources.md)说明应用名、未知及来源条件的区别。[B25 界面与复核](shelf.md)记录规则浮条、版本详情、Windows 深色搜索与两端实拍。[B23 对照](design.md)列出原稿、主面板和键位恢复结果。首次安装默认使用 Option + V 或 Alt + V，已有设置沿用。

## 怎么看证据

- **套件**包括模型、临时数据库、模拟剪贴板和离屏界面。B38 开发机 840 项通过，0 失败，56 项默认忽略。两端独立数字见 [B38 验收记录](../acceptance/b38/README.md)。[B40](../acceptance/b40/README.md)按变更复测界面，开发机 313 项、两端客机各 39 项。默认忽略的原生任务和长测单独核对，不能合并为一个通过率。
- **双端客机**指 macOS ARM64 和 Tiny11 Windows ARM64 虚拟机。下表中的构建号指实际验证该路径的版本。历史结果不自动算作 B40 重测。
- **独立 Windows 真机**尚待验证。Windows 日用包由 Mac 交叉构建，原生 MSVC 构建、真实设备上的焦点、权限、插入结果和资源占用仍需复核。

## 面板与历史

| 功能 · 用例 | B40 已有 | 证据与缺口 |
|---|---|---|
| F10 · T09 | 底部横排，冻结原有卡片。慢图片不阻塞新文字，晚到只提示，刷新后按观察顺序重排。 | [序号 41 与 42 的两种存储模式](../../native/session/live/arrival.rs)及 [B25 位置实测](shelf.md)。真实混合缩放多屏仍待验。 |
| F11 · T10 | 按文字、应用名或原始来源标识搜索，支持中文单字、全半角和大小写匹配。可显示来源或全文匹配说明。 | [B10](validation.md) 有检索套件、Windows 客机搜索。[Mac 系统拼音](input.md)已核对首字、选词、Esc 和搜索确认。[Windows 已实测深色面板英文刷新与选卡](shelf.md)，[B38 Windows](../acceptance/b38/README.md#t10--从三个结果缩到一个)已验证英文连续输入与退格恢复全文位置。原生中文选词与长按仍待验证。 |
| F12 · T11 | 数字角标分「选中」和「直贴」。输入框、候选、模板、流程及资料库中禁止直贴。 | [B30 Windows 接收端](../acceptance/b30/windows.md)确认 Ctrl + 2 成功一次、焦点变化两次均未误投。[按键时序](../../tests/submission/digits.rs)覆盖重按和撤回。实际读屏待验。 |
| F13 · T12 | 独立保存复制事件，相邻同类记录可合并展示次数。 | B28 淘汰不再多计冻结成员。双端各自实测排除一个应用、换另一个复制同文。[B31 Windows](../acceptance/b31/README.md)已核对两来源获准后重开、检索和删除。[B39 Mac 实包](../acceptance/b39/README.md)用两个不同来源复制同一个网址，重开后按来源分别找回。 |
| F14 · T13 | 分组和星标独立，可改组、解散或取消收藏。普通记录加入组后仍会到期，也会被普通清理删除。 | [临时数据库冷开](../../native/storage/db/tests/migration.rs)覆盖共享内容、过期与取消收藏。[B33 新摘录归组](../acceptance/b33/README.md#两端摘录与重开)不自动收藏，旧版已存在的星标保留。 |
| F15 · T14 | 暂停记录、暂停规则、全部停止并保留历史，以及停止并清空分别处理。 | [B30 Windows](../acceptance/b30/windows.md)验证暂停、取消询问、成功增强、停止后仅管理、恢复不补采。[B33](../acceptance/b33/README.md)核对 Windows 本机历史锁定再登录。[B36 Windows 临时模式](../acceptance/b36/README.md#快捷键与临时记录)核对清除规则并关闭记录，再启用时历史与规则均为空。另有[锁屏与待发操作对照](../../tests/lifecycle/stopped.rs)。 |
| F16 · T15 | 按范围删除和淘汰，最后引用删除后回收共享正文、图片和摘要。 | [B36 清空与解码交错](../acceptance/b36/README.md)及[大库专项](../../native/storage/db/tests/lazy/large.rs)覆盖清空后再次复制、删除已加载项后重开，拒绝取回旧项。[可控时间](../../native/session/live/arrival/expiry.rs)另验过期、清空搜索与合并计数，不重定向到同组项。仍需核对原生内存压力下的撤回。 |

## 内容处理与提交

| 功能 · 用例 | B40 已有 | 证据与缺口 |
|---|---|---|
| F17 · T16 | 文字、链接、代码、颜色和静态图预览。HTML 显示静态源码。 | [B16](media-validation.md) 双端 PNG 回读，另测 Mac TIFF、Windows DIB/DIBV5。[B36 Mac](../acceptance/b36/README.md)实拍清空后重新采集和展开新截图。恶意内容的网络计数和峰值内存待测。 |
| F18 · T17 | [保留格式、纯文本和处理结果](actions.md#选择本次输出)可在同一次手动计划内切换。Shift + Enter 可跳过并恢复，显示实际核对过的步骤数。 | [B34 双端原生逐项回读](../acceptance/b34/README.md#t17--从系统剪贴板核对输出)、[跳过示例](../acceptance/b30/images/u24.png)和[遮盖对照](../../native/offscreen/artboard/bypass.rs)。跳过不能恢复遮盖前内容。 |
| F19 · T18 | 手动录入、编辑副本、另存普通结果。试填、实填和单次读取结果不能另存。 | [B12](daily-validation.md) Windows 重开找回另存项，B17 套件覆盖取消和编辑副本。 |
| F20 · T19 | 图片和文字分开操作。文字可按内容选择动作，失败时停止提交。[B35](../../native/offscreen/actions/syntax.rs)区分 Markdown 链接、编号说明和 JSON。 | B28 已提示编辑副本 64 KiB 限制。[B32](../acceptance/b32/README.md)补齐已测动作及搜索结果中的禁用原因，实际读屏待验。 |
| F21 · T20 | 组合清洗、[调整或移除任意手动步骤](actions.md#调整手动步骤)、撤销与空结果确认。空结果只能确认后编辑空白副本，不清空剪贴板。 | [B36 Mac](../acceptance/b36/README.md#手动排序与冲突)实拍链接模板与大写转换交换顺序后的重算。[空结果实绘](../acceptance/b30/images/empty.png)与[取消、撤销、另存检查](../../tests/library/actions/empty.rs)。 |
| F22 · T21 | JSON 排版与压缩保留数字写法，错误显示位置。HTML 转 Markdown 只支持静态子集。 | [转换说明](actions.md)与解析套件覆盖重复键、精度和不支持的结构。B28 在选择 Markdown 转换前显示损失提醒。 |
| F23 · T22 | 按清单清理跟踪参数，可逐项保留。已知签名或有歧义时跳过。 | B13 双端回读保留重复参数、编码和锚点。B17 双端核对暂停时的清理结果。 |
| F24 · T23 | 模板引用固定版本。修改后显示旧引用和当前版本，手动可保留单模板候选。 | [使用旧版](../acceptance/b30/images/manual-template.png)。嵌套调用需逐层核对，不自动替换。 |
| F25 · T24 | 必填、选填、默认值和显式留空，实时预览与取消。 | B13 双端实际套用 Markdown 模板。重复调用、缺参停止有套件覆盖。 |
| F26 · T25 | 提交前后核验，区分写入、尝试发送、完整发出和未知。 | [Windows 接收器对照](../acceptance/b30/windows.md)和[提交测试](../../tests/submission.rs)。不同编辑器仍需按各自实际插入结果判定。 |
| F27 · T26 | 直接增强只取当前项。暂停时先询问，确认后才读取一次，不保存。缺参停止，不回放联测值。 | [Windows 实包](../acceptance/b30/windows.md)核对取消和尾空格处理。原样免写只做过合成正例。 |

## 规则与顺序流程

| 功能 · 用例 | B40 已有 | 证据与缺口 |
|---|---|---|
| F28 · T27 | 「存为规则」和「上次手动动作」可建独立草稿。条件一致且受阻时可在原规则上联测新版。只带手动配置，不带上游动作、原文或实填值。 | [复用套件](../../native/offscreen/reuse.rs)覆盖空目标和撤权。来源和目标均可留空保存。B28 发布前须补全或明确移除，切换类型再切回保留范围。见 [B34 Mac 与 B19 Windows 合并实测](merge.md)。 |
| F29 · T28 | 按初始输入判断条件，支持全部、任一、取反和有成本限制的正则。 | B18 套件覆盖[来源对照](rules.md#看懂来源对照)、未知取反和禁存优先。Mac 单次读取显示来源未知。模拟来源不能证明系统能识别来源。 |
| F30 · T29 | 历史和系统两路独立处理，随后可用[保存前整理](rules.md#保存前整理)决定分组与保留格式。仅 Windows 本机历史可另行开启本次纯文本回写。 | [B15](rules-validation.md) 双端核对仅历史，Windows 开启回写后观察到一次序号变化。单次写入和回声由模拟套件核对。 |
| F31 · T30 | 按精确应用标识选择目标。预览可[逐条核对命中条件与版本](rules.md#查看本次命中的粘贴规则)。查看规则后释放原目标。 | [规则比较](rules.md#看懂来源对照)与[目标恢复反例](../../tests/submission.rs)。系统无法核实身份时不把未知来源当作命中。 |
| F32 · T31 | 每步固定编号及动作版本，显示调用链和处理通道。支持重排、禁用、复制、回退和循环检查。 | [查看步骤](../acceptance/b30/images/u17-steps.png)。[旧格式迁移](../../native/rules/book/migration.rs)覆盖临界 2 MiB、事务失败与旧引用。 |
| F33 · T32 | 按顺序联测。主样本必须实际跑完所需步骤，自动对照只解释差异。合并草稿可单独保存。 | [U07、U21](rules.md)及[U32、U33](merge.md)。同一流程调用两次时分别核对路径和补填，不复用已作废的发布确认。 |

**U31–U33 原位合并**　B19 已在 Windows 客机的打包应用中把未到达的 Markdown 步骤并入原清理规则。重开后确认 v2 已启用，顺位和停止设置保留，独立草稿仍未启用，标题需重新填写。B34 在 Mac 实包中也完成了试算、发布 v2 和重新补填。[操作与实测](merge.md)

## 数据保护、恢复与资料库

| 功能 · 用例 | B40 已有 | 证据与缺口 |
|---|---|---|
| F34 · T33 | SQLCipher 本地库，Mac 钥匙串、Windows 用户级 DPAPI。库不可用时可重试或仅在内存中临时编辑。 | B32、B33 Mac 两进程验证新库重开，另有 [B33 专用目录的原生测试包](../acceptance/b33/README.md)核对新规则和 HTML。B18 Mac 用独立空库验证临时编辑，Windows 验证新库保留遮盖历史。真实密钥故障与 Mac 换签恢复旧库仍待验。 |
| F35 · T34 | 迁移前保留可核验副本，中断启动先暂停。新库发布后只有原创建者能继续本轮。 | [迁移](../../native/storage/db/tests/migration.rs)与[创建中断](../../native/storage/db/tests/publication.rs)使用独立临时库。[B34 Windows](../acceptance/b34/README.md#t34--windows-实包异常退出后恢复)实包验证中断后先暂停、恢复不补录。[B35](../acceptance/b35/README.md)实拍恢复提示完整可读。无真实用户库操作。 |
| F36 · T35 | 列表使用有界摘要，长文字、HTML 和图片按需取回。全文检索分片，[B37 共享正文及多行标题](../acceptance/b37/README.md)已核对多来源记录、按字段选择和全文复制。进入资料库释放旧目标，复制后保持打开。 | [T35](../../native/storage/db/tests/lazy/large.rs)使用千条独立内容。[B38 首次检索尾部](../acceptance/b38/README.md#自动化与交付)读取 950 份正文，Mac 为 84.601 ms，Windows 为 173.975 ms。另测[迟到和删除](../../tests/library/details.rs)。真实读屏仍待验。 |

## 选卡、联测和历史恢复

- **来源比对**　[规则联测](../../native/rules/execute/source_check.rs)对照填写来源与来源未核实时的结果。任一情况触发禁存时隐藏输出，比较结果不授予发布资格。
- **数字操作**　[卡片快捷键](../../native/offscreen/digits.rs)使用 Mac Command 或 Windows Ctrl 加 1 至 9。默认只选中，只有明确标注「直贴」的已就绪纯文本才可在松键后尝试粘贴。
- **保护设置与旧历史**　[恢复遮盖](README.md#恢复遮盖与保留历史)仅在本机记录已暂停、需要重设或原先启用了遮盖，且其他保护选项未变时提供保留历史的操作。冲突时不修改。核对通过后仍须手动继续记录。普通保护变更仍会清空历史和收藏。
- **临时编辑**　库不可用时只允许直接键入，关闭后丢弃。B18 Mac 客机核对了粘贴隔离、重新进入时无旧撤销内容，系统剪贴板和空库保持原状。

## 签收前还需验证

1. 继续完成 [M0 原生余项](../m0/progress.md)，包括按键期间焦点与权限变化、Windows 中文输入、读屏与长按取消、多屏缩放、Mac 客机锁屏和两端睡眠恢复。独立 Windows 真机另列。
2. [B32 运行基准](../acceptance/b32/performance.md)把原生窗口、内存板和临时磁盘库分开。[B37](../acceptance/b37/mixed.md)补入合成组字、慢读、图片、收藏与独立写盘。真实热键、正式库落盘和系统中文选词的组合仍待补足。

[B27 图标与配色](icons.md) · [B26 来源与搜索](sources.md) · [B25 实拍与复核](shelf.md) · [B23 设计与实测](design.md) · [B22 输入与搜索](input.md) · [B19 原位合并](merge.md) · [B18 选卡与遮盖恢复](quick-validation.md) · [B17 资料库实测](archive-validation.md) · [B16 图片实测](media-validation.md) · [B15 规则实测](rules-validation.md) · [B11 至 B14 日用实测](daily-validation.md) · [B10 历史实测](validation.md)
