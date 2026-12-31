# B15 · 规则与流程实测记录

2026 年 12 月 31 日，`0.5.0-alpha.5`，源码 `cdbea43`。**Mac 和 Windows 客机都验证了「仅历史」会保留系统原文。** Windows 还验证了主动开启回写后，历史和系统剪贴板都得到清理版。以下画面来自两台 ARM64 虚拟机中的打包应用，网址均为合成样本。

## 两端发布 v1，只整理历史

macOS 使用全新的临时测试主目录，选择「仅本次」。Tiny11 Windows 沿用 B13 的本机历史库。两端都从「偏好设置 → 规则与流程」新建默认的「整理网页链接」规则，保留「仅历史」，保存草稿、运行联测，再点「发布并启用」。

![Mac 客机中，v1 用内置网址样本联测，轨迹显示仅处理历史。](assets/mac-b15-rule.png)

收起面板后，Mac 用 `pbcopy`，Windows 用独立测试程序 `RuleGuest.exe`，向各自的系统剪贴板写入同一条新网址。先回读系统原文，再打开 Cliploom 核对历史，点「复制纯文本」后再次回读。两端逐项匹配。

| 核对位置 | 实际内容 |
|---|---|
| 首次系统回读 | `https://example.com/item?id=31&utm_source=test&cat=a%2Fb#top` |
| 历史预览及点击复制后的系统回读 | `https://example.com/item?id=31&cat=a%2Fb#top` |

| Mac · 临时记录 | Windows · 本机历史 |
|---|---|
| ![Mac 链接预览标明整理网页链接 v1，保留编码和锚点。](assets/mac-b15-preview.png) | ![Windows 同一条历史预览及复制纯文本按钮。](assets/tiny-b15-preview.png) |

## Windows 发布 v2，只在本次运行开启回写

将同一条规则的去向改为「两处」，重新联测并发布 v2。下图中的两路输出是**联测候选**。随后在规则列表点「开启剪贴板回写…」，再点「确认开启回写」。

![v2 联测时，历史候选和剪贴板候选均为清理版，底部提示回写未开启。](assets/tiny-b15-system-sim.png)

收起面板后，`RuleGuest.exe` 写入 `CF_UNICODETEXT` 并保持运行。测试程序先核对自己是剪贴板所有者，再每隔约 30 毫秒采样一次序号，共 120 次。

| 核对位置 | 实际内容 |
|---|---|
| 新输入 | `https://example.com/item?id=62&utm_source=second&cat=x%2By#end` |
| 系统回读与 v2 历史预览 | `https://example.com/item?id=62&cat=x%2By#end` |

v1 期间观察到 **0 次**序号变化，所有者保持不变。v2 开启回写后观察到 **1 次**变化，最终所有者已改变。轮询可能漏掉两次采样之间的变化，单次写入调用由下方模拟测试单独核对。

![Windows 客机的历史预览显示 v2 清理结果，编码和锚点仍在。](assets/tiny-b15-rewrite-card.png)

退出并重开 Windows 应用，两条清理版历史仍在，v2 仍显示「已启用」，回写入口恢复为「开启剪贴板回写…」。为继续后续测试，随后停用了这条合成规则。

| 重开后查看历史 | 重开后查看规则 |
|---|---|
| ![两条新历史按时间排列，先前记录仍可见。](assets/tiny-b15-restart.png) | ![v2 仍启用，自动回写已关闭。](assets/tiny-b15-setting-restart.png) |

## 自动化验证范围

开发机 10 组测试共 **368 通过、0 失败、12 忽略**，Clippy 通过。客机另运行下列 release 测试，按端分别计数。两端各忽略 2 个离屏截图导出用例。

| 测试组 | Mac 通过 | Windows 通过 |
|---|---:|---:|
| 规则条件、版本、计划与执行 | 32 | 32 |
| Mac 存储数据库 / Windows 回写格式与资格检查 | 7 | 2 |
| 历史库与会话协调 | 28 | 33 |
| 规则编辑、目录和联测离屏界面 | 18 | 18 |
| 自动处理离屏界面 | 5 | 5 |
| 合计 | **90** | **90** |

两端均为 0 失败。Windows 历史库组多出的 [5 项回写测试](../../tests/library/writeback.rs)使用模拟剪贴板和内存数据库，核对两路输出、单次写入、自写不回采、禁存与暂停、代次变化和手动打开面板。此次真实应用验证限于上述网址流程，未覆盖独立 Windows 真机、Mac 旧库恢复或向其他应用发送粘贴键。

## 构建产物

两个客机测试介质中的主程序与对应归档逐项核对了 SHA-256。

| 文件 | SHA-256 |
|---|---|
| `Cliploom-M1-E-arm64-B15.zip` | `83aa5f699fddefc91e7069f31afd76ceea4c9aabf4749f4ab781a921883f47f4` |
| `Cliploom.app/Contents/MacOS/Cliploom` | `000517b732e47278759ebcd0fde35f3a267014c6e642b5992a583b8eb3798e70` |
| `Cliploom-M1-E-ARM64-B15.exe` | `97e36d28d43223db1442bfb79fa3f8c84b3bd14a608b508b47a646306807a8ed` |

[规则与流程使用指南](rules.md) · [B11 至 B14 实测](daily-validation.md) · [日用指南](README.md)
