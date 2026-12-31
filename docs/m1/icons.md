# B27 · 应用图标与卡片配色

来源应用的真实图标出现在卡片左上角。顶栏采用图标主色，正文铺同色浅底。所选卡片仍有独立的勾选标记和外圈，图片和色值预览保留原色。底栏显示可用粘贴目标的图标，资料库与原文预览沿用相同的应用图标。

![B27 的浅色面板。Safari、访达、备忘录、终端和文本编辑各有自己的图标与顶部色带。](assets/ui-b27-panel.png)

上图为程序离屏渲染。图标来自 Mac 已安装的系统应用，记录和目标是合成样本。另可查看[资料库](assets/ui-b27-archive.png)及[深色配色示例](assets/ui-b27-dark.png)。后者在 Mac 上强制使用深色界面以比较颜色，快捷键仍为 Mac 键位。

## 取不到图标时

- 有应用名称时显示名称，没有名称时显示「未知」。手动录入与另存记录使用 Cliploom 自身的图标。
- 应用已卸载、可用信息不足或系统暂时无法提供图标时，使用文字、图片、链接等类型图标和中性底色。图标到达前后位置不变。
- Mac 通过系统注册信息查找应用包。Windows 从运行中的同名应用或系统目录读取图标。已退出的第三方 Windows 应用可能只有文件名，重开历史时仍可搜索。
- 图标和颜色只影响显示，来源判断、规则与搜索继续使用原有信息。参见[来源与搜索](sources.md)。

## 复核

应用源码 `32c9ef1`，版本 `0.5.0-alpha.17`。开发机格式检查和 Clippy 通过，常规测试 524 项通过、0 失败，另有 35 项按需运行。后台按应用加载 64 × 64 像素图标，常驻缓存最多 64 张。主色从不透明度足够的像素中提取。浅色和深色顶栏按亮度选择标题颜色。测试覆盖同一来源在多种内容间复用、图标迟到时保留选中项、找不到应用时不串图和标题对比度。

本地备齐依赖后，可用以下命令输出对照图。目录必须尚未存在，仅读取固定的系统应用图标。

```bash
CLIPLOOM_ICON_REVIEW="$PWD/target/cliploom-icons" cargo test --frozen --bin cliploom -- --ignored --exact offscreen::app_icons::system_gallery
```

## 双端客机实拍

两台 ARM64 客机均运行了打包程序。图标来自客机实际提供的应用，文本均为测试输入。

- **macOS 27**　先在终端产生三条不同类型的记录，再从访达复制 Project。面板中访达为蓝色，三条终端卡片均为深色。回到面板后仍对应原记录。另见[资料库中的同一组记录](assets/mac-b27-archive.png)。客机跑了 11 项来源、图标和取色检查，均通过。
- **Tiny11**　先从 PowerShell 复制测试文字，随后从记事本复制 Notes。两条卡片分别带有相应的图标和配色。客机 12 项检查通过，包含真实系统图标提取和本机图标画面导出。

![Mac 客机中访达与终端分别取色，同一应用的三条记录颜色一致。](assets/mac-b27-duo.png)

![Windows 客机中的记事本与 PowerShell，带实际程序图标。](assets/tiny-b27-duo.png)

## 本地试用包

| 文件 | SHA-256 |
|---|---|
| `Cliploom.app/Contents/MacOS/Cliploom` | `de888cf3b4d2ff26ac12fad624a2da66b54477193eb7ca33e422f9e615a0410e` |
| `Cliploom-M1-Daily-arm64-B27.zip` | `3cf0e79e10cf4dd9ebe3d0f2a85c088dc4c36af0746e83c01097b375d615f266` |
| `Cliploom-M1-Daily-ARM64-B27.exe` | `2f7249d302a4b251b9334baa50470f412c78d576a5e25830b9e4c835eddad7a6` |
| `Cliploom-M1-Daily-ARM64-B27.zip` | `5ea8e0decc060ab9c5a1dc301f39a91d95c15af7b1c50c1a156b08d97dc1c1b4` |
