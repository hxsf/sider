# B40 · 卡片序号、命中说明与紧凑双列

[日用程序 2c59bc0](https://github.com/hxsf/sider/tree/2c59bc05662815d05619c5d1f5d20e89fbb3e11e) · 0.5.0-alpha.30 · [日用指南](../../m1/README.md) · [M0](../../m0/progress.md) · [M1](../../m1/progress.md)

**[B39](../b39/README.md) 的两项 Mac 原生失败均已按原判据通过。** 搜索框有焦点时，回车进入结果。按当前组合无法选卡时隐藏对应的快捷键，卡片序号和应用名仍可分别读取。全局键占用第二张卡的组合时，第一、第三张的编号不变。

## 原生复测

- [Mac 客机](macos.txt)的 `--named-smoke` 与 `--named-flow` 使用原测试程序及独立具名剪贴板。两项都以成功状态退出，末行均为 `PASS desktop_macos`。第一次检查核实写入 1 次，测试框插入 1 次，旁框 0 次，系统发送 0 次。第二项检查覆盖两次变化、保留内容、清除选择、重新确认和恢复后不补录，记录 1 次写入。这里的插入由测试接收器完成，不能当成向任意应用自动粘贴的证明。
- [Windows ARM64](windows.txt) 和 Mac 客机分别通过 39 项卡片、应用图标和搜索检查，7 项默认忽略。随后各跑一次 410 × 324 导图检查。开发机通过 313 项界面测试，49 项默认忽略，另跑格式和 Clippy。以上按范围分别统计，B40 未重跑全部历史专项。
- [序号检查](../../../native/offscreen/digits/guard.rs)在无键盘焦点的 1888 × 324 面板中，从 CPUI 可访问性树获取真实位置，再按位置点击。序号附在卡片前导图标，单独保留应用名和可用快捷键。测试包括模拟图标加载后的节点关系，未完成系统读屏软件的全流程走查。

## 双列实绘

[旧版 Windows 双列](../b39/images/windows-dense.png)只剩省略号。现在窄卡片用「全文」「来源」两个短标签，重复次数另起一行。换焦时收藏按钮不移动。以下是两个平台在客机里用合成数据绘制的画面，已逐张检查。

| 场景 | Mac | Windows ARM64 |
|---|---|---|
| 两次同文、编辑搜索词 | [聚焦](images/macos-2-focused.png) | [聚焦](images/windows-2-focused.png) |
| 回车进入结果 | [选中](images/macos-2-selected.png) | [选中](images/windows-2-selected.png) |
| 一千次同文，旁边有收藏 | [聚焦](images/macos-1000-focused.png) | [聚焦](images/windows-1000-focused.png) |
| 同一组卡片恢复数字键 | [选中](images/macos-1000-selected.png) | [选中](images/windows-1000-selected.png) |

![Windows 的两列卡片可同时辨认命中原因、次数、收藏和选中快捷键。](images/windows-1000-selected.png)

本次还保留了 B39 的[同文跨来源重开与长文搜索](../b39/README.md)和[到期剔除](../../../native/session/live/arrival/expiry.rs)。重开实测来自 B39。到期检查用测试时钟跨过 30 天，独立 Windows 硬件、Windows 中文输入法、读屏操作、混合缩放多屏与睡眠恢复等仍待验证。M0 和 M1 尚未整体验收。

## 复核入口

在已准备依赖的 Mac 开发机运行以下命令，输出目录需为新目录。[导图脚本](../../../scripts/review-panels.sh)使用合成输入和本机标准应用图标，不打开这些应用。两组共 28 个导出用例通过，本次得到 393 张 PNG。沿用的 30 张原型主图与 B39 的文件摘要一致。四条短时提示仍见 [B32](../b32/README.md)。

```sh
bash scripts/review-panels.sh --daily target/cliploom-review-b40
```

| 试用包 | SHA-256 |
|---|---|
| Cliploom-M1-Daily-arm64-B40.zip | `1988cafeaeeb41f17fe977be26f13c7e1a5270697b09845d9aae9b3ff29d49bb` |
| Cliploom-M1-Daily-ARM64-B40.zip | `ed046c91474538eb7e7a6bc6a2a8683f7208e98fbcd75d5bdaf9d4c324ee6ea9` |
