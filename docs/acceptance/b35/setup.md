# B35 首开页小屏核验

**360 × 300 的底栏已在两端留出 10 像素。** B34 在 Tiny11 ARM64 运行首开测试时，「示例」按钮从 y=268 延伸到窗口底边 y=300，未达到至少留 6 像素的要求。Mac 同项通过。B35 给说明文字指定行高，空间不足时允许滚动说明区，保留按钮高度。现在两端该按钮都在 x=113–166、y=258–290。

## 保留方式与快捷键

| Mac · Apple Silicon | Windows · Tiny11 ARM64 |
| --- | --- |
| ![Mac 首次打开，默认快捷键为 Option+V](setup-evidence/mac-u10-min.png) | ![Windows 首次打开，默认快捷键为 Alt+V](setup-evidence/windows-u10-min.png) |
| ![Mac 显示 Control、Option、Shift 和空格](setup-evidence/mac-u10-chord.png) | ![Windows 显示 Ctrl+Alt+Shift+空格](setup-evidence/windows-u10-chord.png) |

同一长组合键的录制按钮在 Mac 上宽 145 像素，在 Windows 上宽 196 像素。两端均完整显示，底栏位置不变。

选择「仅本次」后，锁屏或退出会清空本次历史。有临时规则时，锁屏还会清除这些规则并关闭记录。[Mac 提示](setup-evidence/mac-u10-ended-min.png)和 [Windows 提示](setup-evidence/windows-u10-ended-min.png)均说明关闭原因。改用本机历史后，正常重启应用会继续记录或保持暂停。

## 验证范围

两端均使用与 [6636d99](https://github.com/hxsf/sider/tree/6636d99178a0b0c92ec22aa4ea236456765e7562) 程序源码相同的 CPUI 测试程序。Mac 在 Apple Silicon 开发机上运行调试版。Windows 测试程序在 Mac 上按 `release` 配置交叉编译，在 Tiny11 ARM64 客机中运行。两端的首开交互测试和离屏导图测试均通过。

每端检查 27 种尺寸的首次打开和临时规则清除后两种状态，另测 4 个未绑定或长组合键场景。共 58 个场景，每个核对 12 处文字与控件边界。[Mac 坐标表](setup-evidence/mac-setup-bounds.csv)和 [Windows 坐标表](setup-evidence/windows-setup-bounds.csv)各 696 项全部通过，底栏按钮最小高度均为 32 像素。

图片为 1 倍比例的离屏实绘。测试使用合成剪贴板、内存历史和模拟锁屏事件，未验证正式包窗口、系统锁屏、全局快捷键注册或其他缩放比例。
