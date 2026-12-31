# 快捷面板里的中文搜索与选词

**用 Mac 系统拼音时，可在卡片区直接输入。** 也可以用 **Command + F** 或 Windows 的 **Ctrl + F** 先把光标放进搜索框。以下画面来自 ARM64 客机中的打包应用，全部使用合成资料。

## 一次搜索里，选词、选卡和预览各自独立

在 Mac 客机中用 Control + Option + V 呼出快捷面板，没有点击搜索框，也没有按 Command + F。直接输入 `beifen` 后，候选框跟随搜索输入框。组字期间三张卡片仍在原位。

![B20 中直接输入 beifen，系统拼音显示“备份”，历史尚未按未提交的拼音筛选。](assets/mac-b20-direct.png)

按 **1** 选择「备份」。此时只有「备份照片 · 周末」一条匹配，尚未选卡。另按回车才选中它，按空格预览。在候选框里按空格则用来选词，例如输入 `huiyi` 后按空格得到「会议」。数字选词和 Command 加数字选卡是两种操作。

![B20 中按 1 选词后的结果，底部提示需要另行选择记录。](assets/mac-b20-candidate.png)

Windows 客机使用 Ctrl + Alt + V 呼出，按 Ctrl + F 输入 `alpha`，回车选中 `alpha check B20`，空格打开预览。退出后，系统剪贴板仍为较晚复制的 `beta B20`。这里验证的是 Windows 英文输入和焦点转移，Windows 中文输入法仍待实测。

![B20 Windows 快捷面板显示 alpha 的唯一匹配结果，搜索框已退出编辑，卡片有选中标记。](assets/tiny-b20-search.png)

## 为什么还要在重开后输入第二个词

- **B19**　从卡片区直接输入 `bei`，开头的 `b` 先变成了普通搜索文字，输入法只处理 `ei`。重新呼出并先按 Command + F 后，同一输入法可以完整处理拼音。
- **B20**　搜索框先向输入法提供候选框位置，出现组字后才取得焦点。直接首字、数字和空格选词、中文逗号、Esc 取消以及另一次回车定位都在 macOS 27 客机通过。另发现，输入 `bei` 尚未选词就收起面板，重开时搜索框虽然是空的，继续输入 `hui` 却会出现 `bei hui`。
- **B21**　隐藏、切换输入目标或在同一输入框内点鼠标移动光标时，会结束旧窗口对应的系统组字。在原生面板里以未提交的 `bei` 开始，收起重开后再打 `hui`，只出现「会」等新候选。同框点击和切到资料库再输入也都没有旧前缀。
- **B22**　区分点击之前和之后出现的组字。点击时已有的组字应取消，点击之后才到达的第一段拼音应保留。两种时间顺序都在[同帧输入测试](../../tests/cpui_isolation.rs)中构造复现，避免把普通手速的界面测试算作同帧验证。

| B21 收起前 | B21 重开后 |
|---|---|
| ![搜索框里有未选词的 bei，候选首项为被。](assets/mac-b21-before-hide.png) | ![重新打 hui，候选首项为会，未出现先前的 bei。](assets/mac-b21-after-hide.png) |

在卡片区组字时切到资料库，按 Command + F 后输入 `hui`，空格选「会」，再按回车。右侧显示「会议记录 · 周五早上」的详情，左侧历史总数保持 3 条。

![B21 资料库搜索会字，显示一条匹配的会议记录。](assets/mac-b21-archive-detail.png)

B20 和 B21 在两台客机分别做了窗口与输入回归。Mac 每版 30 项、Windows 每版 28 项定向测试通过，均另有 2 项截图导出默认忽略。Mac 另运行 AppKit 的独立窗口定位测试，两版首次重开时窗口底部距可用区边缘 12 点，底栏最低按钮距边缘 23 点。Windows B21 还以 `al` 查到 `alpha check B21` 并打开[实际预览](assets/tiny-b21-preview.png)。两端退出时系统剪贴板均保持各自初始放入的最后一条合成数据。

## B22 日用版核验

源码 `828765e`，Cargo 版本 `0.5.0-alpha.12`。Mac 的应用版本栏为 0.5.0，构建号为 22。两端都运行 ARM64 打包程序，使用独立测试目录和合成资料。

| macOS 27 | Tiny11 Windows |
|---|---|
| ![收起带有 hui 候选的面板，重开后输入 beifen，新的候选为备份。](assets/mac-b22-composition.png) | ![点选较早的第二条记录 alpha check B22，准备复制。](assets/tiny-b22-second.png) |

- **Mac**　直接输入 `hui`，保留候选时用 Control + Option + V 收起，再次呼出，点击搜索框输入 `beifen`。候选只有本轮的拼音。按 1 选中「备份」，回车选卡，点「复制纯文本」。重新呼出，搜索框已清空，仍是原来的三条。退出后回读系统剪贴板，与 `备份照片 · 周末` 逐字节一致。客机随后恢复原输入源。
- **Windows**　按 Ctrl + Alt + V 呼出，在 `beta B22` 和 `alpha check B22` 中用鼠标选较早的第二条，点「复制纯文本」。重新呼出时仍为两条。退出后回读系统剪贴板，与 `alpha check B22` 完全相同。

开发机常规测试 **445 通过，0 失败，20 项默认忽略**。格式检查和 Clippy 通过。客机运行以下 release 套件，两端各另有 2 项截图导出默认忽略。

| 测试组 | Mac 通过 | Windows 通过 |
|---|---:|---:|
| [输入隔离和事件顺序](../../tests/cpui_isolation.rs) | 12 | 9 |
| [键盘](../../tests/keyboard.rs) | 7 | 7 |
| [首字与候选](../../native/offscreen/first_ime.rs) | 4 | 4 |
| [数字选卡](../../native/offscreen/digits.rs) | 5 | 5 |
| [原位合并](../../native/offscreen/merge.rs) | 3 | 3 |
| 合计 | 31 | 28 |

Mac 另完成 [AppKit 重开定位](../../native/desktop_macos/placement.rs)，底边和底栏按钮距可用区下沿分别为 12 和 23 点。窗口切换期间测试终端出现过输入法服务唤醒提示。以上用例均完成，尚不能据此判断其它输入法或长时间切换的表现。

本轮未测 Windows 原生中文选词、持续长按、混合缩放双屏、读屏全流程和独立 Windows 硬件。系统剪贴板回读只确认复制内容，目标编辑器的插入结果另计。换用临时签名的 Mac 新版打开旧库也仍待验证。

## 试用包

Windows 压缩包中有 `Cliploom.exe`、快速说明和第三方声明。Mac 压缩包中有应用及第三方声明。两份压缩包解压得到的程序都与实测程序一致。

| 文件 | SHA-256 |
|---|---|
| `Cliploom.app/Contents/MacOS/Cliploom` | `3f5d881ec8f203c2a7f954719a75a7e0a3ee5afb1108137bbc633a8a00ce5621` |
| `Cliploom-M1-Daily-arm64-B22.zip` | `e150992942755f07247427d3d1507441bdd2f399ce12f3c69f6790be6f861d82` |
| `Cliploom-M1-Daily-ARM64-B22.exe` | `e809fe9d979baed0f762f20463d85205ce06afa7bdab11b31845786a7b707a7e` |
| `Cliploom-M1-Daily-ARM64-B22.zip` | `821360619345f4df1e740763b7be48429424d51b5388b0be221e0643c1335294` |

[日用指南](README.md) · [合并规则](merge.md) · [M1 功能与验收进度](progress.md)
