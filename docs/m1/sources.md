# B26 · 来源显示与搜索

快捷面板、深色面板、预览和资料库统一显示应用名。拿不到可用名称时只显示 **未知**。在 Cliploom 手动录入或另存的内容显示 **Cliploom**。

[B27](icons.md) 继续使用相同的来源文字，并把首字占位替换为系统图标。下图为 B26 历史画面。

![B26 程序实绘，使用五条合成记录。](assets/ui-b26-sources.png)

| 看到的名称 | 可以搜索 |
|---|---|
| 终端 | 终端、`com.apple.Terminal` |
| Sketchpad | Sketchpad、`Sketchpad.exe` |
| Chrome | Chrome、原始应用标识 |
| 未知 | 未知、记录正文 |
| Cliploom | Cliploom、手动录入 |

Mac 读取当时的前台应用，Windows 读取剪贴板所有者进程。两者都可能是中转应用。显示名称用于辨认和搜索，不能单独证明是哪一个应用最先复制了内容。[来源条件](rules.md)仍按内部记录的证据判断。未核实的来源条件及其取反都按未知处理。应用排除和已保存记录未改动。

## 验证与试用包

源码 `dfc622d`，版本 `0.5.0-alpha.16`。格式检查和 Clippy 通过。开发机常规测试 515 项通过、0 失败，另有 33 项按需执行。[来源用例](../../native/offscreen/sources.rs)核对了两种面板、预览、资料库详情、可见名与原始标识符检索，以及来源条件的判断。

macOS 27 和 Tiny11 ARM64 客机各运行两项来源测试，均通过。两端另用打包应用开启临时记录，复制合成文本后通过默认快捷键重新呼出面板。Mac 的[卡片](assets/mac-b26-labels.png)和[预览](assets/mac-b26-preview.png)均显示「终端」，Windows 的[卡片](assets/tiny-b26-labels.png)显示「PowerShell」。

| 文件 | SHA-256 |
|---|---|
| `Cliploom.app/Contents/MacOS/Cliploom` | `e3ad78aa15e732b4fb8896f6cca6cb8a9848e9d2565f5eddd38afa8885bea703` |
| `Cliploom-M1-Daily-arm64-B26.zip` | `a3d27d63dfcfb1953467117c87b968fa41c7e92135ea7e144d8cfbb4cd7c8579` |
| `Cliploom-M1-Daily-ARM64-B26.exe` | `29ebf04d62615bc3ac5222fdb3a903fea25320dedc83aea900412f31ee9708bc` |
| `Cliploom-M1-Daily-ARM64-B26.zip` | `672e81838132f13e66b7764e1684ea2e22d38195db91199c156a52e573bdb9e8` |
