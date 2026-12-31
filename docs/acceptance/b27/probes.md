# B27 复现记录 · 合成输入

[结论](README.md) · [逐项核查](features.md) · [双端用例](cases.md) · [画面对照](visual.md) · [架构与交错](architecture.md) · [平台与基准](platform.md) · [复现场景](probes.md)

应用源码固定为 [32c9ef1](https://github.com/hxsf/sider/tree/32c9ef1538940ffe9ce850db8ef46e330739930a)。只在独立目录追加测试，没有替换 B27 产品实现。用真实的业务代码和指定的替身窗口、板、目标、样本或临时数据库。只保留合成标识、计数与界面。Windows 形态的输入在 Mac 运行共用逻辑，不表示已在真实 Windows 应用上触发。

## 重点反例

|功能|独立复现步骤|实际结果|对使用的影响|
|---|---|---|---|
|F06|建立监听基线，往排除列表填显示名，提供新一代带应用标识的普通文字，再改填原标识重做。|四组显示名各读一次并形成采集候选，四组原标识均为零读。|按标签排除不可靠。未证明写入过用户库。|
|F13|连续存同文 1,000 条，选中聚合卡，再入库不同内容的第 1,001 条。|最早的一个事件被淘汰，旧卡计数接口仍返回 1,000。刷新后为 999。|冻结选卡不应冻结已失效成员的次数。|
|F14|普通项入组，解散组，清未收藏项。|收藏数加 1，最后余 1 条。|加入分组本身延长保留期。既有说明承认加星，技术定稿未同意这种绑定。|
|F18|清理测试链接，点「查看原文」，再单独点复制。|切换本身不写不发。复制时写出含跟踪参数的原始链接。|查看操作实际改变所选输出。U35 另有历史副本说明矛盾。|
|F20|桌面打开 65,537 字节的文字，检查动作菜单。|编辑不可用。菜单及辅助描述均未解释上限。|输入较长时用户不知如何恢复。|
|F27|给直接增强添加内置链接模板，以试填标题发布，对当前链接执行，另测没有对应记录。|缺项均无写入或发键，重开提示没有可用的文本。|阻止了半成品，未说明标题如何补填。|
|F28|未知来源、已知目标，手动清理并复制。从上次操作保存草稿，换来源联测。|已填目标，未带来源条件。换来源样本仍可联测通过并手动发布。|缺对范围扩大的明确选择。|
|F31|手输 Obsidian，先用同名模拟目标，再用 Windows 适配器形态 Obsidian.exe。|联测成功，实际规则引擎对完整进程标识未命中。|没有任何真实应用被投递。需明确区分展示名与规则标识。|
|F33|一次排除已填来源，另一次严格模式下来源留空。比较入口判断与模拟结果。|两次入口都拒绝，联测却返回候选并计作正例。|发布用样本与真实可执行路径脱节。|

## 对照记录

- **T02** 在确认按住、回焦前撤回。回焦、写入、发送均零，增强解除绑定。[当时画面](visual/extra-t02.png)
- **T09、T12、T17** 加三条后删除当前，原预览失效。两个来源、两种处理范围在独立持久库重开后仍分离。真实规则处理合成 M4 得到 M3，跳过及恢复后只写三行一次，不发键。
- **T20、T21** 中英混排行的步骤互换和撤销通过。首次驱动错点滚动区外，修正为滚动到按钮再点。不能仅凭节点位于外窗内就判定可点。HTML 损失提示在转换后、主动复制前出现。按“选择前可见”的严格解读有缺口，不据此认定丢失过用户输入。
- **T25、T26** 区分了写后未发、完整发出和仅复制。下方 after_paste 取自完整发出计数，无法证明接收应用插入或每个操作号都有单独通知。U38 的 feedback 只是调用了既有提示接口。
- **T27、T32** 同一规则原位合并时旧版和顺位保留，前序停止时独立草稿不能直接发布。U32/U33 重绘图像与原次一致，不能替代真实窗口全部交互。

## 抽取的原始计数

    M4 complete=false hidden=1 restore=0 writes=0 sends=0 after_paste=0 receipt=Some(Rejected(Unsupported))
    M4 complete=true hidden=1 restore=0 writes=0 sends=1 after_paste=1 receipt=Some(Dispatched)
    T02 revoked between confirmation down and up, writes=0 sends=0 restore=0 screen=Preview message=Some("发送权限已失效 · 未发送，请重新选择") last=None
    T05 source=com.apple.Notes display=备忘录 exclusion=com.apple.Notes reads=0 captured=false
    T05 source=com.apple.Notes display=备忘录 exclusion=备忘录 reads=1 captured=true
    T05 source=com.apple.Terminal display=终端 exclusion=com.apple.Terminal reads=0 captured=false
    T05 source=com.apple.Terminal display=终端 exclusion=终端 reads=1 captured=true
    T05 source=notepad.exe display=记事本 exclusion=notepad.exe reads=0 captured=false
    T05 source=notepad.exe display=记事本 exclusion=记事本 reads=1 captured=true
    T05 source=Code.exe display=VS Code exclusion=Code.exe reads=0 captured=false
    T05 source=Code.exe display=VS Code exclusion=VS Code reads=1 captured=true
    U27 last=CopiedNotSent hidden=1 native_feedback=0 restore=1 sends=0 after_paste=0
    U34 last=Dispatched hidden=1 native_feedback=0 restore=1 sends=1 after_paste=1
    U38 hidden=1 feedback=1 writes=1 sends=0 after_paste=0
    U35 published Flow #1.1 Copy #2.1 history_lines=3 clipboard_lines=4 target=Obsidian write=0 send=0
    U36 current link baseline, history_delta=0 read=1 write=0 send=0, reopen message=Some("没有可用的文本") note=Some("直接增强缺少必填项，请在面板中重新选择并填写")
    U36 reopen message=Some("没有可用的文本") rule_note=Some("直接增强缺少必填项，请在面板中重新选择并填写")
    at_capacity_still_visible=1000 after_refresh=999
    after_group_favorites=1 after_clear_unstarred=1
    disabled=true attached_description=false exposes_64kib=false
    before_action=false after_action=true
    strict=false, live_allow=false, simulator_positive=true, displays_output=true
    strict=true, live_allow=false, simulator_positive=true, displays_output=true
    label_positive=true, exact_process_target_matched=false
    original_unknown=true, target_prefilled=true, source_predicate=false, different_app_sample_positive=true, published=true

独立复放共 21 项。4 项按原设计写的断言暴露偏差，分别是组计数、入组即收藏、编辑上限说明和转换前损失提示。其他检查含验证差异存在的断言，不能把剩下 17 项计为产品通过。验收版本不因后续修补而改变。
