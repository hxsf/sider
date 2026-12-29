# Windows EDIT 人工验收夹具

只在一次性、本地登录的隔离 Windows 测试环境使用。先关闭宿主与虚拟机剪贴板共享、远程重定向、云同步、系统历史及其他剪贴板管理器。测试会用合成编号覆盖系统剪贴板并触发真实按键。不要使用日常账户、个人数据或真实文档。

`receiver.c` 是单独编译的 Win32 程序，不进入产品包。它只处理自己窗口的消息，不注册全局快捷键，不注入按键，不调用剪贴板 API，不读其他窗口，不写日志。复制和粘贴由标准 EDIT 控件处理。只记录计数和匹配结果，勿保存编辑框截图或正文。

## 编译与启动

在本目录打开已有 Windows SDK 的开发者 PowerShell。编译到临时目录。MSVC 示例需要支持 C11 的工具链。

```powershell
$dir = Join-Path ([IO.Path]::GetTempPath()) ([Guid]::NewGuid().ToString('N'))
$null = New-Item -ItemType Directory -Path $dir
$exe = Join-Path $dir 'edit-probe.exe'
$obj = Join-Path $dir 'receiver.obj'
cl /nologo /std:c11 /W4 /O2 /MT "/Fo$obj" "/Fe$exe" receiver.c user32.lib /link /SUBSYSTEM:WINDOWS
if ($LASTEXITCODE -ne 0) { throw 'Build failed' }
```

使用 MinGW-w64 时，保留上面的临时目录和变量，将 `cl` 命令替换成下行。

```powershell
gcc -std=c11 -Wall -Wextra -O2 -static -mwindows receiver.c -o $exe -luser32
```

必须同时提供精确的隔离参数和当前进程的环境开关。缺失或多余参数会返回 2，不创建窗口。仅在新的测试终端运行下列命令。第一组选 `A`，关闭两个窗口后第二组改为 `AC` 再运行。

```powershell
$role = 'A'
try {
    $env:CLIPLOOM_DISPOSABLE_DESKTOP = '1'
    Start-Process -FilePath $exe -ArgumentList '--isolated B'
    Start-Process -FilePath $exe -ArgumentList "--isolated $role"
} finally {
    Remove-Item Env:CLIPLOOM_DISPOSABLE_DESKTOP -ErrorAction SilentlyContinue
}
```

两个进程分别显示原目标 A 和另一窗口 B。AC 模式下 A 窗口还包含第二个输入框 C。按[真机验收单](../../../docs/m0/windows.md)核对待验 EXE。首次开启记录，明确允许发送按键，保留面板快捷键 Ctrl+Alt+V。关闭面板，确保测试窗口之间没有其他可输入内容的应用。

## 每个样本

1. 在 A 中按 F2，生成并全选本轮第一个编号，按 Ctrl+C。等第一条记录就绪，再按 F3 生成并全选第二个编号，按 Ctrl+C。两次复制可先各等约一秒。保持第二个编号全选，A 的 `now` 应为 `second`。F2 会重置 A 和 C 的本轮计数，先记下上轮结果。
2. 仅在指定的同窗用例中按 F6 或 F7，确认顶栏已显示 `armed`。保持 A 的焦点，按 Ctrl+Alt+V。核实最新两张卡与本轮顺序相符，向右选择第一段对应的卡片。若缺卡或顺序不符，本轮准备失败，勿提交。
3. 按表确认或取消。等待至少 3 秒后再操作其他窗口。计数标签会稍后刷新，在本窗口按 F9 可手动刷新。B 的计数持续累加，比较每轮增量。记录应用回执、运行状态中写入请求的增量、各框计数及匹配结果。

|组别|按顺序执行|数量|
|---|---|---|
|A 与 B，建议 100% 缩放|普通回车与鼠标单击粘贴按钮交替 5 轮，然后依次长按回车 1.1 秒松开、按住回车时按 Esc、按住回车切到 B、双击确认|14|
|AC 与 B，建议 150% 缩放|普通回车、F6、F7、长按回车 1.1 秒松开、F6、F7、普通回车、按住回车时按 Esc、按住回车切到 B|9|

F6、F7 均在呼出前设置，呼出后用回车确认。F6 令窗口下次回焦时优先交给 C。F7 另外设置约 80 毫秒的本地计时器，仅在本窗口仍活动、C 仍持焦时交还 A。确认 C 的 `focus` 实际增加，F7 还须核对 `timer returned to A`。系统未通过父窗口回焦或计时器未触发时，标明未覆盖。取消或切到 B 时尽快松开回车，避免物理长按本身触发连发。

## 判定

- `Ctrl+V` 只计本框收到的组合键按下，`WM_PASTE` 只计本框收到的粘贴消息。`hits` 只在 A 持焦、原窗口活动、已准备第二段且处理粘贴消息后与本轮第一段完全匹配时增加。`focus` 是控件获得焦点的次数，`now` 是最近一次检查的匹配状态。
- 15 个正向样本逐次检查 A 的前三项是否各为 1、`now` 是否为 `first`。双击也只能有一次实际插入。拒发、发键未插入和成功分开记。B、C 收到任何粘贴或出现意外内容都要停查。
- 8 个取消或切换目标样本应无写入请求、无粘贴键和粘贴消息。A 保持 `second`，B 和 C 保持 `empty`。不要重跑覆盖拒发结果。
- 此夹具不检查系统剪贴板正文、所有者或代次。没有收到按键无法单独证明应用未写入。合并应用回执及适配层计数判断，证据不足时标记未知。标准 EDIT 的结果也不能替代对真实编辑器、输入法及权限边界的验证。

## 独立诊断组

保留上面的 `receiver.c` 作为原样对照。另编译 `diagnostic.c`，只在本窗口处理消息时多做计数和匹配。观测可能改变时序，两组分开记录。沿用前述隔离条件，先关掉旧夹具。在本目录的开发者 PowerShell 中运行。

```powershell
$dir = Join-Path ([IO.Path]::GetTempPath()) ([Guid]::NewGuid().ToString('N'))
$null = New-Item -ItemType Directory -Path $dir
$exe = Join-Path $dir 'edit-diagnostic.exe'
$obj = Join-Path $dir 'diagnostic.obj'
cl /nologo /std:c11 /W4 /O2 /MT "/Fo$obj" "/Fe$exe" diagnostic.c user32.lib /link /SUBSYSTEM:WINDOWS
if ($LASTEXITCODE -ne 0) { throw 'Build failed' }
$role = 'AC'
try {
    $env:CLIPLOOM_DISPOSABLE_DESKTOP = '1'
    Start-Process -FilePath $exe -ArgumentList '--isolated --diagnose B'
    Start-Process -FilePath $exe -ArgumentList "--isolated --diagnose $role"
} finally {
    Remove-Item Env:CLIPLOOM_DISPOSABLE_DESKTOP -ErrorAction SilentlyContinue
}
```

1. **先做手动正对照。** 在 A 按 F2、Ctrl+C、F3，保留第二段全选。此轮只复制第一段。按 F4，核对显示 `armed` 和 `now second`。在 A 直接按 Ctrl+V，等待 3 秒，核对 `hits 1` 和 `now first`，B 和存在的 C 均保持空白且 `edits`、`WM_PASTE` 无增量。手动路径不稳定时先排查测试环境，结果与面板组分开登记。
2. **再试面板。** 每轮从 F2 重新开始，按上表准备并分别复制两段。第二段全选时按 F4 开始计数，确认 `armed`，之后再按需用 F6 或 F7、呼出并操作面板。F4 只在准备成功时清零 A、C。B 比较前后差值。F9 只刷新显示。单框组把 `$role` 改为 `A`。
3. **逐次记录。** 分列应用写入请求、发键回执、各框计数增量与最终匹配。未独立核验的系统剪贴板状态记未知。B、C 出现粘贴、文字变化或疑似重复投递立即停止。任何失败均不补发。

|计数|只说明本控件观察到的事实|
|---|---|
|`V` / `off`|本框持焦 / 未持焦时收到 V 按下消息的次数。`sys` 和 `repeat` 分别标出持焦时的系统键消息和带重复标志或重复次数大于一的消息|
|`Ctrl+V` / `noCtrl` / `Alt` / `extra`|持焦 V 中，普通按下且仅 Ctrl 有效、缺 Ctrl、按着 Alt、按着 Shift 或 Win 的次数。后三项可重叠|
|`WM_CHAR(22)` / `WM_PASTE` / `edits`|粘贴字符、粘贴消息和 EDIT 的 EN_CHANGE 通知，分别计数。某阶段缺失时仍核对最终值|
|`hits` / `focus` / `now`|A 在本窗口活动且持焦时从 second 变到 first 的次数、控件得焦次数、当前值匹配。嵌套消息重复观察同一状态只算一次。重复按键、粘贴或编辑通知须单列核查，单个匹配不能排除重复|

若观察到中间空值，可能同时出现 `hits 0` 和 `now first`。如实记录最终匹配，插入次数标为未知。单独的多次 `EN_CHANGE` 也无法证明多次插入。

纯计数逻辑可在普通环境用 C11 编译运行 `test-diagnostic.c`。它不创建窗口，无法验证 Win32 消息或目标实际插入。
