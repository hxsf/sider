# Cliploom

Cliploom 是一个用 Rust 和 CPUI 开发的原生剪贴板历史面板。搜回之前复制的文字，清理链接、排版 JSON，或套用自己的模板。先看结果，再决定是否复制。默认由你在目标窗口按系统粘贴键。

**日用试用版 · 0.5.0-alpha.4**　Apple Silicon Mac 用 **B14**，Windows ARM64 用 **B13**。这批构建包含 M1 的本机历史、手动动作和模板，自动规则与工作流仍在计划中。

[日用指南](docs/m1/README.md) · [处理文字和编辑副本](docs/m1/actions.md) · [套用和自建模板](docs/m1/templates.md) · [实测与文件核对](docs/m1/daily-validation.md) · [产品设计](docs/README.md)

![Mac B14 客机的动作与预览面板，左侧保留链接原文，右侧显示清理后生成的 Markdown 链接](docs/m1/assets/mac-template.png)

上图用一条合成网址演示「清理跟踪参数 → 套用模板」。标题填 `guide`，就能把链接整理成 Markdown。原记录保持不变。

## 第一次使用

1. 首次打开默认不记录。可先点「试用示例」，用内置样本熟悉操作。
2. 选「开启本次记录」或「在本机保留历史」。等显示「正在记录」，按 Esc 收起，再复制两段文字。
3. Mac 按 **Control + Option + V**，Windows 按 **Ctrl + Alt + V** 呼出面板。选中较早的卡片，按空格预览。想直接使用就点「复制纯文本」，想整理就点「动作」。
4. 处理后核对预览，点「复制结果」。普通复制核验成功且有入口可重开时，面板会自动收起。确认光标位置，按 **Command + V** 或 **Ctrl + V** 粘贴。

|选择|保留范围|
|---|---|
|仅本次|最多 24 条，合计 8 MiB。退出后清空。|
|在本机保留历史|普通项最多 30 天或 1,000 条，先到为准。收藏免普通淘汰，全部内容合计上限 64 MiB。|

**切换到本机历史时，临时记录和临时模板不会迁入。** 想跨重启复用模板，请先开启本机历史再新建。套用时填写的值和派生结果只供本次使用。更改保护设置会清空历史，包括收藏。

## 试用前须知

- **Mac B14** 修复了从动作页复制后首次重开时底栏被 Dock 遮挡的问题。使用本地临时签名的新版打开旧库，钥匙串可能要求确认。取消后旧库不可用，本轮未验证重新授权后的恢复。请保留原库和原钥匙。
- **Windows ARM64 B13** 在 Tiny11 客机上沿用旧库，并验证了链接清理和模板结果回读。系统刚启动时，若已核实剪贴板为空，请重新选中记录再点「替换剪贴板并复制」。该操作只在剪贴板仍为空时写入，不发粘贴按键。

详见[两台 ARM64 客机的验证范围与已知限制](docs/m1/daily-validation.md)。Windows 版本由 Mac 交叉构建，原生 MSVC、独立 Windows 真机和 x64 仍待验证。Linux X11 的临时记录实验路径本轮未复测。

## 源码构建与自检

使用 Rust 1.96 或更新版本并保留 `vendor/cpui`。本轮使用 Rust 1.101.0。首次构建需取得锁文件中的依赖。打包前请看[平台工具链、SQLCipher 和签名要求](docs/m1/build.md)，尤其注意 Mac 换签后需复核钥匙串访问。

```sh
cargo fmt -p cliploom -- --check
cargo clippy --locked -p cliploom --all-targets -- -D warnings
cargo test --locked --test history --test runtime --test library
```

[0.3 程序设计](docs/0.3/README.md) · [0.2 产品与交互](docs/0.2/README.md) · [第三方声明](THIRD_PARTY_NOTICES.txt) · [CPUI 本地修改](vendor/cpui/CLIPLOOM.md)

此前的 [B10 本机历史试用](docs/m1/README.md#三分钟试用重开应用找回收藏)与[验证记录](docs/m1/validation.md)、[M0 试用版（Mac B8、Windows ARM64 B9）](docs/m0/preview.md)、[原型架构](docs/m0/architecture.md)和[回归记录](docs/m0/vm-run.md)保留供对照。
