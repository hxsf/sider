# B17 · 资料库与暂停期间单次处理实测

2026 年 12 月 31 日，`0.5.0-alpha.7`，源码 `fc7a1bc`。**两台 ARM64 客机都从资料库复制了较早的记录，复制后窗口保持打开。** 暂停记录后，两端又分别读取一次新网址、手动清理并复制，系统回读一致，历史条数保持不变。

[资料库使用指南](archive.md) · [日用指南](README.md) · [B16 图片与富文本实测](media-validation.md)

## 取回上一条文字

使用两端的打包应用和客机系统剪贴板。macOS 27 选择「开启本次记录」。Tiny11 Windows 沿用 B16 的本机历史库，已有 11 条记录，包含图片。以下画面均来自客机，输入为合成样本。

1. 依次复制 `Cliploom B17 - reading list` 和 `Cliploom B17 - new note`。
2. 呼出快捷面板，点「资料库」，选中较早的 `reading list`，点「复制纯文本」。
3. 两端资料库都保留在屏幕上。脚本分别回读系统剪贴板，均精确匹配 `Cliploom B17 - reading list`。

| Mac · 列表和详情并排 | Windows · 单独打开详情 |
|---|---|
| ![Mac 临时记录中共有两条，选中较早的 reading list。](assets/mac-b17-detail.png) | ![Windows 资料库显示 reading list 详情和复制纯文本按钮。](assets/tiny-b17-detail.png) |

## 暂停时清理网址

返回快捷面板，暂停记录并收起面板。脚本写入下表中的网址。重新呼出面板，点「仅用一次剪贴板文字」，手动选择「清理跟踪参数」，核对结果后点「复制结果」。

| 核对位置 | 两端相同的文字 |
|---|---|
| 暂停后写入 | `https://example.com/daily?id=17&utm_source=one#top` |
| 复制后系统回读 | `https://example.com/daily?id=17#top` |

![Mac 的动作预览中对照临时副本和处理结果，移除 utm_source 后保留 id 和锚点。](assets/mac-b17-clean.png)

Mac 仍为 2 条临时记录。Windows 新增两条文字后为 13 条，点「继续记录」后仍为 13 条，暂停期间的网址没有补录。

![Windows 恢复记录后显示 13 条，前两条仍是 new note 和 reading list。](assets/tiny-b17-resumed.png)

## 自动化与原生专项

Mac 开发机的常规测试共 **412 通过、0 失败、17 项默认忽略**。格式检查和 Clippy 通过。截图导出另行运行。下表统计在各客机运行的测试套件，Mac 使用调试构建，Windows 使用优化构建，两端均为 0 失败，各跳过 1 项可选的资料库截图导出。

| 测试组 | macOS ARM64 | Tiny11 ARM64 |
|---|---:|---:|
| 历史库与会话协调 | 31 | 36 |
| 资料库离屏界面 | 10 | 10 |
| 上次手动动作复用 | 6 | 6 |
| 编辑和临时副本 | 6 | 6 |
| 通过合计 | **53** | **58** |

[动作复用回归](../../native/offscreen/reuse.rs)使用合成剪贴板，核对手动步骤、模板版本、空目标草稿，以及取消、锁屏和撤权后的处理。真实应用操作覆盖上文两条路径。

Mac 客机还单独通过以下两项，不计入表中。

- **[新库创建与重开](../../native/storage/guest.rs)**　两个独立测试进程分别创建、重开同一个新库，各通过 1 项。恢复了 PNG、带 HTML 的文字、一条启用的 v1 规则和暂停状态，并核对 PNG 解码像素。打包应用本轮使用临时记录，未用它重启恢复图片，也未触碰 B10 旧库。换签后恢复旧库仍待验证。
- **[窗口定位](../../native/desktop_macos/placement.rs)**　`--named-placement` 使用独立命名剪贴板和 AppKit 窗口。复制并收起后首次重开，窗口底边高出屏幕可用区下沿 12 点，底栏最低按钮高出 23 点。

独立 Windows 真机尚待验证。本轮核对的是系统剪贴板内容，未验证向其他应用发送粘贴键或目标控件插入。

## 文件核对

两个客机测试介质中的主程序均与对应归档的 SHA-256 一致。

| 文件 | SHA-256 |
|---|---|
| `Cliploom-M1-Daily-arm64-B17.zip` | `2894ad5dc8ad292df47af034f41e141a8d2c8cdd782ed26ebc90cc8834f0f07e` |
| `Cliploom.app/Contents/MacOS/Cliploom` | `776babc115ea520e1e001bfb52d4ae98e2e0750d934284332b1b48736aafe387` |
| `Cliploom-M1-Daily-ARM64-B17.exe` | `c7cb0768e1a875b4fcdc4fa073deb98d2977062591ab1bf0515311f6f33154ff` |
