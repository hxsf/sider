# B28 测试组、取证边界与构建标识

[本轮结果和画面](README.md) · [B27 复审](../b27/README.md) · [0.3 验证要求](../../0.3/06-integration.md)

版本 0.5.0-alpha.18 · [源码 942b99f](https://github.com/hxsf/sider/tree/942b99faca7802af0cae13bf4eaddeb0a62064cf)。应用、离线客机套件与测试源码按同一提交构建。分别核对归档、解包后的应用和分发到测试盘的主程序及测试文件。开发机的格式、Clippy 全目标检查和 10 组常规测试通过，550 项通过、0 失败、35 默认忽略。客机单独计，不能把三组数据相加称为新覆盖。

## 两端 ARM64 客机

macOS 27，桌面 1920×1200。Tiny11 Windows ARM64，桌面 800×600。两者均使用独立临时配置，运行 release 测试程序。每组必须返回成功、执行数大于零并有明确的测试摘要。应用退出、客机正常关机后，读取结果盘只读副本，将摘要与具名日志逐一核对，主套件每端未见重名重复计数。

表内是通过数 / 默认跳过数。最后一列为可定位的测试模块或关键词。两端均包含替身与离屏测试，不能把下表当作完整的 35 条原生验收场景。

| 分组 | Mac | Windows | 模块或用例 |
|---|---:|---:|---|
| F06-capture | 5 / 0 | 5 / 0 | capture · t05_ |
| F06-sources | 3 / 1 | 3 / 1 | offscreen::sources |
| F13-same-copy | 1 / 0 | 1 / 0 | capture · t04_t12_ |
| F13-history | 9 / 0 | 9 / 0 | history |
| F13-repeats | 2 / 0 | 2 / 0 | library · repeat |
| F13-library-ui | 12 / 1 | 12 / 1 | offscreen::library |
| F18-read | 9 / 1 | 9 / 1 | offscreen::read |
| F18-formats | 7 / 1 | 7 / 1 | offscreen::pictures |
| F18-bypass | 5 / 0 | 5 / 0 | offscreen::automatic |
| F18-actions | 13 / 0 | 13 / 0 | actions |
| F20-actions-ui | 15 / 2 | 15 / 2 | offscreen::actions |
| F22-json | 5 / 0 | 5 / 0 | transform::json::tests |
| F22-markdown | 6 / 0 | 6 / 0 | transform::markdown::tests |
| F26-submit | 33 / 1 | 33 / 1 | submission · 排除 direct |
| F27-direct | 5 / 0 | 5 / 0 | submission · direct |
| F28-reuse | 9 / 0 | 9 / 0 | offscreen::reuse |
| F28-merge | 3 / 1 | 3 / 1 | offscreen::merge |
| F33-engine | 19 / 0 | 19 / 0 | rules::execute::tests |
| F33-session | 9 / 0 | 9 / 0 | rules |
| F33-editor | 14 / 2 | 14 / 2 | offscreen::rule_editor |
| F33-lab | 20 / 3 | 20 / 3 | offscreen::rules |
| UI-fill | 8 / 2 | 8 / 2 | offscreen::fill |
| UI-isolation | 12 / 0 | 9 / 0 | cpui_isolation |
| UI-colors | 6 / 0 | 6 / 0 | ui::cards::tests |
| UI-notice | 1 / 0 | 1 / 1 | 各平台 notice 的布局检查 |
| UI-tray | 不适用 | 1 / 0 | platform::windows::tray |
| 主套件合计 | 231 / 15 | 229 / 16 | 分别为 25 和 26 组，均 0 失败 |

实际提示窗专项在主套件之后独立运行。Windows 默认跳过的提示窗用例已在此显式执行一次。Mac 使用独立主线程驱动。打包程序两端均另外验证了按键呼出、图标与色卡、清理链接、仅复制提示、系统回读以及应用排除前后计数。

| 系统 | 观察到的事实 | 不包含 |
|---|---|---|
| Mac | 驱动起始处于隐藏状态，四次复用同一 518×96 提示窗，底距 24。未成为键窗或主窗，忽略鼠标，定时消失、主动撤回均通过。 | 未向外部接收应用自动投递，未实按被覆盖的底层控件。 |
| Windows | 四次保持前台窗口和测试线程焦点。中心点命中测试未返回提示窗。U27/U34/U36/U38 实测隐藏时间分别为 2798、2817、2818、2813 毫秒。 | 未用真实鼠标点击下层编辑框，不据测试线程焦点判断外部编辑控件是否收到输入。 |

## 复测入口

开发机常规检查不启动交互式原生专项。需预先备齐当前锁文件对应的本地依赖。

```sh
cargo fmt -p cliploom -- --check
cargo clippy --frozen --all-targets -- -D warnings
cargo test --frozen --lib --bin cliploom --test library --test keyboard --test history --test lifecycle --test submission --test capture --test runtime --test cpui_isolation
bash scripts/review-panels.sh target/cliploom-review-new
```

最后一项需新的导出目录。更新后的 U35 位于 read/reference-u35.png。下列独立图形专项仅用于可见的隔离桌面。Mac 需主线程，不使用系统通用剪贴板。

```sh
CLIPLOOM_TEST_MACOS_PASTEBOARD=named-only cargo test --frozen --release --test desktop_macos -- --named-notice
```

Windows 测试包在 Mac 交叉构建，执行发生在 Windows 客机内。在专用 Windows 开发环境也可按[平台说明](../../m1/build.md)备齐工具链后执行下方筛选。运行时保持当前前台窗口。

```powershell
$previousDesktopSetting = $env:CLIPLOOM_DISPOSABLE_DESKTOP
try {
    $env:CLIPLOOM_DISPOSABLE_DESKTOP = '1'
    cargo test --frozen --release --lib -- --ignored --exact platform::windows::notice::tests::stock_notices --nocapture
} finally {
    $env:CLIPLOOM_DISPOSABLE_DESKTOP = $previousDesktopSetting
}
```

## 本地包摘要

| 文件 | SHA-256 |
|---|---|
| `dist/m1/B28/Cliploom.app/Contents/MacOS/Cliploom` | `566952b49aa1c09f7270402cc288aa67203115ccf64320108386bc4189bbc849` |
| `dist/m1/Cliploom-M1-Daily-arm64-B28.zip` | `7c39007d0a89efff0a63bd8580bae3685dc3460cb2e45306404d4934bc1f0d23` |
| `dist/windows/Cliploom-M1-Daily-ARM64-B28.exe` | `7b8d84885a82ddba0cbc1682906aaf1c10d731fdd0011170899cf8fe601e14b3` |
| `dist/windows/Cliploom-M1-Daily-ARM64-B28.zip` | `38642212967c53090290ddda4f44cd56965e118698bbd8f83efc80fc946456fa` |

Mac 为本地开发签名。升级脚本已在隔离副本核对原程序、备份、替换和新程序，旧程序运行时会中止替换。Windows 产物为 ARM64 PE32+ GUI，静态核对 22 个导入库名。原生 MSVC 和独立 Windows 硬件的结论另计。
