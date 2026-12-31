# Cliploom

Cliploom 是用 Rust 和 CPUI 开发的原生剪贴板历史面板。可以找回文字和截图、保留文字格式、清理网址，也能把常用步骤做成模板和规则。默认由你核对后复制，到目标窗口按系统粘贴键。

**B17 日用试用版 · 0.5.0-alpha.7**　Apple Silicon Mac 和 Windows ARM64 都可打开资料库连续取用记录，暂停时单独处理当前文字，也能把上次手动步骤存成规则草稿。首次打开默认不记录，图片记录需单独开启。

[日用指南](docs/m1/README.md) · [资料库与单次处理](docs/m1/archive.md) · [静态图片与富文本](docs/m1/media.md) · [动作与编辑](docs/m1/actions.md) · [模板](docs/m1/templates.md) · [规则与流程](docs/m1/rules.md) · [B17 实测和文件核对](docs/m1/archive-validation.md)

![B17 Mac 客机的资料库，左侧切换记录范围，中间选中较早的文字，右侧查看详情并复制。](docs/m1/assets/mac-b17-detail.png)

## 选择平台

| 平台 | 试用包 | 呼出面板 | 在目标窗口粘贴 |
|---|---|---|---|
| Apple Silicon Mac | 解压 `Cliploom-M1-Daily-arm64-B17.zip`，打开 Cliploom.app | **Control + Option + V** | **Command + V** |
| Windows ARM64 | 运行 `Cliploom-M1-Daily-ARM64-B17.exe` | **Ctrl + Alt + V** | **Ctrl + V** |

## 第一次使用

1. 可先点「试用示例」。准备好后，选「开启本次记录」或「在本机保留历史」。两种方式都从新的复制开始。
2. 要保存截图，进入「偏好设置 → 本机历史」，勾选「记录静态图片」。等显示「正在记录」，按 Esc 收起，再复制一段文字或一张图片。
3. 用上表快捷键呼出面板，选中卡片，按空格预览。文字默认复制为纯文本。要保留加粗和段落，可选「保留格式 → 复制富文本」。图片点「复制图片」。
4. 在快捷面板中，普通复制核验成功且有入口可重开时，面板会自动收起。想连续复制几条，点「资料库」或文件夹图标，**复制后资料库保持打开**。确认目标位置，再按系统粘贴键。

只想处理当前文字又不想恢复记录时，在已暂停的快捷面板点「仅用一次剪贴板文字」。核对预览后可以手动处理和复制，文字及其编辑结果不会另存到历史。

需要经常整理网址时，到「偏好设置 → 规则与流程」新建默认的「整理网页链接」规则。保留「仅历史」，保存草稿、联测通过后发布。这样新网址在历史里会去掉跟踪参数，系统剪贴板仍保留原网址。Windows 的剪贴板回写需在本机历史模式下另行确认。

|选择|保留范围|
|---|---|
|仅本次|最多 24 条，合计 8 MiB。退出后清空。|
|在本机保留历史|普通项最多 30 天或 1,000 条，先到为准。收藏免普通淘汰，全部内容合计上限 64 MiB。|

**切换到本机历史时，临时记录、模板、规则和流程不会迁入。** 想跨重启复用，请先开启本机历史再新建。套用模板时填写的值和派生结果只供本次使用。更改保护设置会清空历史，包括收藏。

## 试用前须知

- **Mac**　B17 打包应用用临时记录验证了资料库和单次处理。另用两个测试进程验证新库恢复图片、HTML、规则和暂停状态。换用本地临时签名的新版可能触发钥匙串确认，换签后恢复旧库仍待验证。请保留原库和原钥匙。
- **Windows ARM64**　Tiny11 客机的 B17 沿用 B16 的 11 条记录，包括图片。系统刚启动时，若面板确认剪贴板为空，请重新选中卡片，核对「替换剪贴板并复制」按钮所指的内容再操作。
- **已有本机历史**　首次保存图片会升级数据库格式。库里还有图片时，请继续使用支持图片的版本。

详见 [B17 资料库实测](docs/m1/archive-validation.md)、[B16 图片与富文本实测](docs/m1/media-validation.md)、[B15 规则实测](docs/m1/rules-validation.md)和 [B11 至 B14 日用实测](docs/m1/daily-validation.md)。Windows 版本由 Mac 交叉构建，原生 MSVC、独立 Windows 真机和 x64 仍待验证。Linux X11 的临时记录实验路径本轮未复测。

## 源码构建与自检

使用 Rust 1.96 或更新版本并保留 `vendor/cpui`。本轮使用 Rust 1.101.0。首次构建需取得锁文件中的依赖。打包前请看[平台工具链、SQLCipher 和签名要求](docs/m1/build.md)，尤其注意 Mac 换签后需复核钥匙串访问。

```sh
cargo fmt -p cliploom -- --check
cargo clippy --locked -p cliploom --all-targets -- -D warnings
cargo test --locked --test history --test runtime --test library
```

[文档导航](docs/README.md) · [0.3 程序设计](docs/0.3/README.md) · [0.2 产品与交互](docs/0.2/README.md) · [第三方声明](THIRD_PARTY_NOTICES.txt) · [CPUI 本地修改](vendor/cpui/CLIPLOOM.md)

此前的 [B10 本机历史试用](docs/m1/README.md#三分钟试用重开应用找回收藏)与[验证记录](docs/m1/validation.md)、[M0 试用版（Mac B8、Windows ARM64 B9）](docs/m0/preview.md)、[原型架构](docs/m0/architecture.md)和[回归记录](docs/m0/vm-run.md)保留供对照。
