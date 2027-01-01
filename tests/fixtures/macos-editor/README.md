# Receiver · B29 Mac 客机专项

这是独立 AppKit 接收器，只供已隔离的 macOS ARM64 测试来宾使用。先确认主客剪贴板共享已关闭且当前是专用合成桌面。请让系统应用程序菜单和两个文本框都能看到。程序本身不申请辅助功能权限，不监听系统事件、不发键。产品侧的发键权限由测试负责人单独开启，试验完成后撤回。

在这里运行 `bash build.sh` 仅构建和验证签名。将生成的 `Receiver.app` 放入客机测试介质的 `Suites` 目录后，使用专用本地账号 `labuser`，指定已有、可写的日志目录。

```sh
open -n -W --env CLIPLOOM_DISPOSABLE_DESKTOP=1 ./Suites/Receiver.app --args "$logs/receiver.log"
```

| 控件 | 作用 |
| --- | --- |
| Copy marker | 写入 ASCII 文字 `Cliploom-B29-Target`，前后各有两个 ASCII 空格。 |
| Copy URL | 写入 `https://example.com/guide?id=42&utm_source=newsletter#install`。 |
| Focus A / Focus B | 将键盘焦点交给本窗的上框或下框。 |
| Reset | 清空两个框及其接收计数、递增 reset 轮号，保留当前目标。不会改变剪贴板。 |
| Command + V / Command + Q | 通过标准菜单粘贴，或退出接收器。 |

先用目标 A、手动 Command + V 做正对照。另起一轮点 Reset，重新发布合成标记，确认 Active、Key 均为 1，Focus 为期望框，再通过 Cliploom 操作。切换目标后独立复测。按同一次运行的 seq、reset 分组，等待至少 3 秒检查最后一行及实际画面；勿将不同轮次的值相加。日志为追加模式，每次重启序号重新计数。

- `paste` 统计该 NSTextView 的 paste: 调用，`done` 统计父类方法返回，`edits` 统计 didChangeText 通知。方法返回不能单独证明已插入。手动打字也会增加 edits。
- `raw`、`trim` 分别表示全文精确等于带空格标记、去掉首尾空格的标记。`url` 是原链接，`clean` 是 `https://example.com/guide?id=42#install`，`md` 是 `[Guide](https://example.com/guide?id=42#install)`。`empty` 表示空框。
- 在新清空的目标框上，需同时核对一次 paste、一次 done、实际内容精确匹配、符合对照的 edits 以及旁框未变化。失败或未知不可补发。日志只写固定字段、计数和布尔值。
