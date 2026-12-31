# Cliploom

Cliploom 是一个用 Rust 和 CPUI 开发的原生剪贴板历史面板。连续复制几段文字后，可以搜回前面那段，预览并复制成纯文本。默认由你在目标窗口按系统粘贴键。

**M1-C · 0.5.0-alpha.1 · 构建 10** 现在可以选择只保留本次记录，或把历史保存在本机，重启应用后继续搜索、收藏和分组。

[试用本机历史](docs/m1/README.md) · [B10 实测与文件核对](docs/m1/validation.md) · [构建说明](docs/m1/build.md) · [产品设计](docs/README.md)

![Cliploom 的历史面板，选中一张重复复制两次的卡片，顶部提示另有一条新记录](docs/m1/assets/wide-cards.png)

图为 B10 用合成内容在 CPUI 中离屏绘制的面板。新复制的内容先显示条数，点刷新再加入当前列表。

## 第一次使用

1. 首次打开默认不记录。可先点「试用示例」，用内置样本熟悉操作。
2. 选「开启本次记录」或「在本机保留历史」。等显示「正在记录」，按 Esc 收起，再复制两段文字。
3. Mac 按 **Control + Option + V**，Windows 按 **Ctrl + Alt + V**。选中较早的卡片，按空格预览或点「复制纯文本」。
4. 普通复制核验成功且有入口可重开时，面板会自动收起。确认光标位置，按 **Command + V** 或 **Ctrl + V** 粘贴。

|选择|保留范围|
|---|---|
|仅本次|最多 24 条，合计 8 MiB。退出后清空。|
|在本机保留历史|普通项最多 30 天或 1,000 条，先到为准。收藏免普通淘汰，全部内容合计上限 64 MiB。|

**切换到本机历史时，原有的临时记录不会迁入。** 想保留的文字请在切换完成后重新复制。更改保护设置会清空历史，包括收藏。清理前请核对范围。

## B10 验证范围

macOS ARM64 和 Tiny11 ARM64 两台虚拟机都在退出并重开各自的 B10 应用后，从收藏中找回了 Alpha。再次复制后，脚本读到的剪贴板文字与样本一致。Windows 版本由 Mac 交叉构建，原生 MSVC 构建和独立 Windows 真机仍待验证。Linux X11 仅有临时记录实验路径，本轮未复测。

这是 M1 的第一批功能。B10 不含 D 阶段的内容转换和模板，也不含 E 阶段的规则、工作流和模拟。示例里的链接清理只演示固定样本。

## 源码构建与自检

使用 Rust 1.96 或更新版本并保留 `vendor/cpui`。本轮使用 Rust 1.101.0。首次构建需取得锁文件中的依赖。打包前请看[平台工具链、SQLCipher 和签名要求](docs/m1/build.md)，尤其注意 Mac 换签后需复核钥匙串访问。

```sh
cargo fmt -p cliploom -- --check
cargo clippy --locked -p cliploom --all-targets -- -D warnings
cargo test --locked --test history --test runtime --test library
```

[0.3 程序设计](docs/0.3/README.md) · [0.2 产品与交互](docs/0.2/README.md) · [第三方声明](THIRD_PARTY_NOTICES.txt) · [CPUI 本地修改](vendor/cpui/CLIPLOOM.md)

此前的 [M0 试用版（Mac B8、Windows ARM64 B9）](docs/m0/preview.md)、[原型架构](docs/m0/architecture.md)和[回归记录](docs/m0/vm-run.md)保留供对照。
