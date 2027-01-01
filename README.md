# Cliploom

Cliploom 是用 Rust 和 CPUI 开发的原生剪贴板历史面板。可以找回文字和截图、保留文字格式、清理网址，也能把常用步骤做成模板和规则。默认由你核对后复制，到目标窗口按系统粘贴键。

**[B37 交付与实测](docs/acceptance/b37/README.md)**　[三种输出](docs/m1/actions.md#选择本次输出) · [为什么命中这条规则](docs/m1/rules.md#查看本次命中的粘贴规则) · [保存前自动归组](docs/m1/rules.md#保存前整理) · [手动调序](docs/m1/actions.md#调整手动步骤)

[M0 进度](docs/m0/progress.md) · [M1 进度](docs/m1/progress.md) · [架构复核](docs/acceptance/b32/architecture.md) · [三轮响应时间](docs/acceptance/b32/performance.md)。尚未全部签收。

**B37 日用试用版 · 0.5.0-alpha.27**　Apple Silicon Mac 和 Windows ARM64 可以搜索文字、按编号选卡，或连续取用资料库里的多条记录。首次打开默认不记录，图片记录需单独开启。

[B27 图标与配色](docs/m1/icons.md) · [来源与搜索](docs/m1/sources.md) · [B25 实拍与核对](docs/m1/shelf.md) · [原稿对照](docs/m1/design.md) · [日用指南](docs/m1/README.md) · [资料库](docs/m1/archive.md) · [图片与富文本](docs/m1/media.md) · [动作](docs/m1/actions.md) · [模板](docs/m1/templates.md) · [规则与流程](docs/m1/rules.md) · [合并规则](docs/m1/merge.md) · [B22 实测和文件核对](docs/m1/input.md) · [M1 进度](docs/m1/progress.md)

![B37 用本机应用图标和主色显示卡片。合成示例中已允许发送，实际默认仅复制。](docs/acceptance/b37/images/mac-system-icons.png)

## 选择平台

| 平台 | 试用包 | 默认呼出面板 | 在目标窗口粘贴 |
|---|---|---|---|
| Apple Silicon Mac | 解压 `Cliploom-M1-Daily-arm64-B37.zip`，打开 Cliploom.app | **Option + V（⌥V）** | **Command + V** |
| Windows ARM64 | 解压 `Cliploom-M1-Daily-ARM64-B37.zip`，运行 Cliploom.exe | **Alt + V** | **Ctrl + V** |

**升级后以设置页的键位为准。** 已保存的旧组合会保留。首次设置可点「设置面板快捷键」。日后打开「偏好设置」，在「呼出底部面板」一行点「重新录制」。按下组合，全部松开后按 Enter 或点「保存快捷键」。面板键在这台设备上保留，即使没有开启历史。详见[录制与停用快捷键](docs/m1/README.md#录制与停用快捷键)。

## 第一次使用

1. 想先体验，点「用示例试试」，小窗口点「试用示例」。准备好后选「开启本次记录」或「在本机保留历史」。等显示「正在记录」，按 Esc 收起，复制一段文字。
2. 呼出面板，点选卡片，按空格预览。Mac 可直接输入拼音搜索。聚焦搜索框可用 Mac 的 **⌘F** 或 Windows 的 **Ctrl + F**。卡片多时，把指针放在卡片区，左右滑动触控板或滚动鼠标滚轮。
3. 核对后点「复制原文」或「复制纯文本」，回到目标文档按系统粘贴键。快捷面板核验复制成功且可以重新打开时会自动收起。要接着取用多条记录，点「资料库」，复制后资料库会保持打开。
4. 要退出，点面板底部的「… → 退出 Cliploom」，也可从 Mac 菜单栏或 Windows 托盘退出。**收起面板后，应用仍在运行。**

想保留网页格式，可在预览中选择「保留格式 → 复制富文本」。要记录截图，进入「偏好设置 → 全部设置 → 本机历史」，勾选「记录静态图片」，再复制图片。小窗口没有「全部设置」按钮时直接选相应分类。

**卡片标记决定数字键的作用。** Mac 用 Command 加数字，Windows 用 Ctrl 加数字。默认「选中」只定位。开启允许发送后，符合条件的纯文本卡会显示「直贴」，松键并重新核对后可直接粘贴。

暂停后可用「仅用一次剪贴板文字」预览，或明确确认「增强一次」。在「本机历史」选「全部停止并保留历史」会停止读写，不删除既有记录。

需要经常整理网址时，到「资料库 → 自动规则 → 新建规则」，保留「整理网页链接」和「仅历史」，保存草稿、联测通过后发布。新网址会在历史里去掉跟踪参数，系统剪贴板仍保留原网址。Windows 的剪贴板回写需在本机历史模式下另行确认。

|选择|保留范围|
|---|---|
|仅本次|最多 24 条，合计 8 MiB。锁屏或退出后清空。|
|在本机保留历史|普通项最多 30 天或 1,000 条，先到为准。收藏免普通淘汰，全部内容合计上限 64 MiB。|

只想把新复制的网页摘录归入一个组，可用[保存前整理](docs/m1/rules.md#保存前整理)。如果希望日后仍可复制富文本，请不要勾选「富文本只保留纯文本」。

**切换到本机历史时，临时记录、模板、规则和流程不会迁入。** 想跨重启复用，请先开启本机历史再新建。套用模板时填写的值和派生结果只供本次使用。

**更改保护设置前请看清按钮。** 本机历史因遮盖词需要重设而暂停时，可重新输入遮盖词，点「核对并保留历史」。通过后仍要手动点「继续记录」。普通保护变更仍会清空历史和收藏，详见[恢复遮盖与保留历史](docs/m1/README.md#恢复遮盖与保留历史)。

## 试用前须知

- **Mac**　换用本地临时签名的新版可能触发钥匙串确认，换签后恢复旧库仍待验证。请保留原库和原钥匙。本机库不可用时可用「临时编辑」直接键入文字，关闭即丢弃，不读写系统剪贴板。
- **Windows ARM64**　Tiny11 客机上验证了 B18 新库重开后保留已遮盖的记录和收藏。系统刚启动时，若面板确认剪贴板为空，请重新选中卡片，核对「替换剪贴板并复制」按钮所指的内容再操作。
- **已有本机历史**　首次打开 B28 或更早版本的库会迁移，包括纯文字库。首次保存规则变更还会升级规则格式。保存「保存前整理」的草稿后，需继续使用 B33 或更新版本。详见[升级说明](docs/m1/media.md#打开旧资料库)。

![B22 历史截图，Mac 客机中在快捷面板直接输入拼音，选词时保留原卡片。](docs/m1/assets/mac-b22-composition.png)

以往记录见 [B22 输入与搜索](docs/m1/input.md)、[B19 原位合并](docs/m1/merge.md)、[B18 选卡与遮盖恢复](docs/m1/quick-validation.md)、[B17 资料库](docs/m1/archive-validation.md)、[B16 图片与富文本](docs/m1/media-validation.md)、[B15 规则](docs/m1/rules-validation.md)和 [B11 至 B14 日用实测](docs/m1/daily-validation.md)。Windows 版本由 Mac 交叉构建，原生 MSVC 和独立 Windows 真机仍待验证。当前以 ARM64 为主。Linux X11 的临时记录实验路径本轮未复测。

## 源码构建与自检

使用 Rust 1.96 或更新版本并保留 `vendor/cpui`。本轮使用 Rust 1.101.0。首次构建需取得锁文件中的依赖。打包前请看[平台工具链、SQLCipher 和签名要求](docs/m1/build.md)，尤其注意 Mac 换签后需复核钥匙串访问。

```sh
cargo fmt -p cliploom -- --check
cargo clippy --locked -p cliploom --all-targets -- -D warnings
cargo test --locked --test history --test runtime --test library
```

[文档导航](docs/README.md) · [0.3 程序设计](docs/0.3/README.md) · [0.2 产品与交互](docs/0.2/README.md) · [第三方声明](THIRD_PARTY_NOTICES.txt) · [CPUI 本地修改](vendor/cpui/CLIPLOOM.md)

此前的 [B10 本机历史试用](docs/m1/README.md#三分钟试用重开应用找回收藏)与[验证记录](docs/m1/validation.md)、[M0 试用版（Mac B8、Windows ARM64 B9）](docs/m0/preview.md)、[原型架构](docs/m0/architecture.md)和[回归记录](docs/m0/vm-run.md)保留供对照。
