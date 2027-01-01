# B30 · Windows ARM64 接收端记录

在 Tiny11 ARM64 客机（系统 10.0.22621.1265、4 个虚拟 CPU、约 8 GiB、800 × 600、均衡模式）运行未改动的 [B30 源码](https://github.com/hxsf/sider/tree/e3f616aa883d9a006b9cc43c0bacbedf98c89885)。普通测试账户，临时记录，测试前关闭主客剪贴板共享。只用合成编号。以下为这台客机结果。

## 对照与判定

先在[首次打开](windows/first.png)点「暂不开启」，在独立 [Win32 EDIT 接收器](../../../tests/fixtures/windows-edit/README.md#独立诊断组)做手动正对照。再按 Alt + V 重开，运行状态的[读、写、保存和发送均为 0](windows/no-consent.png)。开启本次记录后，勾选允许发送并录制 Alt + J 作为本次增强键。

每轮由测试窗 A 准备两段编号，C 是同窗另一输入框，B 是另一进程的窗口。核对全选、代次与接收器的准备状态。确认后等待至少 3 秒再按 F9。保存计数区，避开编辑框正文。每组的 A、C 和 B 截图分别对应各自的输入框。

| 轮次及操作 | A 的最终值 | A 的 Ctrl + V / WM_PASTE / done | C 和 B | 计数区 |
|---|---|---|---|---|
| 1　手动 Ctrl + V | 第一段 | 1 / 1 / 1 | 均未写入 | [A](windows/manual-a.png) [C](windows/manual-c.png) [B](windows/manual-b.png) |
| 2　点第二张卡再按 Enter | 第一段 | 1 / 1 / 1 | 均未写入 | [A](windows/panel-a.png) [C](windows/panel-c.png) [B](windows/panel-b.png) |
| 3　[第二张标有「直贴」](windows/win-eligible.png)，按 Ctrl + 2 | 第一段 | 1 / 1 / 1 | 均未写入 | [A](windows/number-a.png) [C](windows/number-c.png) [B](windows/number-b.png) |
| 4　设定 F6，Ctrl + 2 回焦时转到 C | 仍为第二段 | 0 / 0 / 0 | C 获焦，无写入 | [A](windows/switch-a.png) [C](windows/switch-c.png) [B](windows/switch-b.png) |
| 5　设定 F7，Ctrl + 2 回焦时转到 C 再返回 A | 仍为第二段 | 0 / 0 / 0 | C 获焦，无写入 | [A](windows/switch-back-a.png) [C](windows/switch-back-c.png) [B](windows/switch-back-b.png) |
| 6　暂停，先取消，另行确认一次 | 仍为第二段 | 0 / 0 / 0 | 均未写入 | [A](windows/paused-result-a.png) [C](windows/paused-result-c.png) [B](windows/paused-result-b.png) |
| 7　暂停，选中带尾空格的新输入复制，明确确认增强一次 | 第一段，尾空格已移除 | 1 / 1 / 1 | 均未写入 | [A](windows/once-trim-a.png) [C](windows/once-trim-c.png) [B](windows/once-trim-b.png) |

成功替换时，消息进入与返回时的活动窗口和焦点都为 A。原生 EDIT 清空选区再插入，产生两次编辑通知，手动对照也是两次。三组自动替换均与手动对照相符。单次 `done=1` 配合最终全文匹配证明这个编辑框替换一次，不能从应用的「完整发出」计数推断其它应用的行为。

## 暂停、停止和恢复

- 第 2 至 5 轮后，应用累计读取 8 次、保存 8 次，写入、核验、尝试发键、完整发出各 2 次，[未知 0 次](windows/win-two-accepted.png)。
- 第 6 轮在暂停状态用 Alt + J，[按 Esc 取消](windows/paused-cancel.png)，上述计数不变。再次打开[单次询问](windows/paused-confirm.png)并确认，应用[报告格式不支持](windows/paused-receipt.png)，正文读取增至 9，[其它计数不变](windows/paused-rejected.png)。这次没有独立核实准备的空格是否被选中，只记一次受限结果。
- 第 7 轮从新样本开始，用 End、空格、Shift + Home 和 Ctrl + C 明确选择这一行。单次确认后[累计读取 10 次，保存仍为 8 次](windows/once-accepted.png)，完整写入和完整发出均为 3 次。没有把暂停时读取的结果加进历史。
- 在本机历史页选择「全部停止并保留历史」，外部再复制并按 Alt + J，未打开增强。Alt + V 重开[仍为 8 条](windows/stopped-return.png)。[既有记录仅可管理](windows/stopped-detail.png)，[计数未增加](windows/win-stop-count.png)。恢复后仅复制一个新编号，[历史增至 9 条](windows/win-new-baseline.png)，暂停和停止期间的内容均未补入，数字角标已恢复「选中」。

## 套件范围

常规 638 项通过，另跑 T35 临时大库、T07 替换时限、Win32 格式往返、EDIT 计数自测和独立进程接收测试。接收测试的父、子进程各自都打印一次 libtest 通过，第一版启动脚本误把两行判为冲突。该脚本因此未继续执行下一项，独立进程的失效测试需单独核对。上表的控制切换使用另行启动的 P2 接收器和真实安装包。
