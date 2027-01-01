# B33 · 保存前整理和手动步骤排序

[应用 95f9117](https://github.com/hxsf/sider/tree/95f91171531fda4bfe852d25d28094cc1b43d29e) · 0.5.0-alpha.23 · [Windows 补测 80c743a](https://github.com/hxsf/sider/commit/80c743a9e7d604a34d01ac0219e1d430620a8761) · [日用指南](../../m1/README.md)

选「在本机保留历史」，再打开「自动规则 → 新建保存规则」。可将含 HTML 的摘录放进指定组，在历史里只留下文字。**保存新规则的草稿后就要继续使用 B33 或更新版本。**「模拟运行」也会先保存草稿。[旧版兼容说明](../../m1/rules.md#从旧版升级)

![Windows ARM64 实包。保存前整理按含 HTML 匹配，加入 Read 组，历史只留文字。](images/win-editor.png)

## 两端摘录与重开

在两个独立测试环境选择含 HTML、加入 `Read`、只保留纯文本、命中后停止后续保存规则。使用默认的「阅读指南」富文本样本联测，审核后单独发布。联测样本没有进入历史。

1. 独立测试程序依次提供合成 PNG 和带 HTML 的文字。未开启图片记录。回读系统剪贴板，原 HTML 片段与纯文本均逐项匹配。历史里只有一条文字，加入了 `Read`，没有自动收藏。
2. 正常退出应用后用同一个测试目录重开。选择 `Read`，空格打开保存的副本，点「查看保存规则」，能查到原规则 v1、条件与分组。历史没有恢复被移除的 HTML。
3. Windows 另在预览展开时锁定客机本身，再登录。旧预览未重新出现。按 Alt + V 呼出后仍只有一条。再次复制相同样本后才出现 ×2，第二次回读的 HTML 和纯文本仍与原始样本一致。

| 画面 | Mac 专用测试包 | Windows 日用包 |
|---|---|---|
| 条件和保存方式 | [编辑](images/mac-editor.png) | [编辑](images/win-editor.png) |
| 运行联测 | [历史和系统输出](images/mac-trial.png) | [执行轨迹](images/win-trial.png) |
| 按组查找 | [第一次归组](images/mac-group.png) | [退出后重开](images/win-reopened.png) |
| 重开的历史副本 | [Mac 1070 × 581](images/mac-reopened.png) | [Windows 768 × 528](images/win-history.png) |
| 查看当时的版本 | [Mac v1](images/mac-version.png) | [Windows v1](images/win-reopen-rule.png) |
| 锁定再登录 | 未测客机锁屏 | [登录后](images/win-after-lock.png) · [再复制一次](images/win-after-second.png) |

![Mac 专用测试包重开后，记录说明只保留了纯文本，可查看 v1。](images/mac-reopened.png)

**Mac 构建边界**　日用包在临时主目录第一次建库报读写失败。改用规范路径后，系统提示该临时主目录缺少默认钥匙串，取消后未建库。没有重置任何设置，也未打开客机原来的 B10 库。随后在原生测试账户下将 95f9117 的[数据根目录](../../../native/instance.rs)单独改为固定新目录，重新构建。485 个归档文件中仅此一行有差异。表中 Mac 界面实测来自这份专用包，不能计作日用包升级旧库。另有[两个独立进程](../../../native/storage/guest.rs)在专用临时库验证 PNG、HTML、规则、暂停和正常重开。

## 交换两步的顺序

输入三行，其中两行只相差首尾空格。[先修剪再去重](images/steps.png)得到两行。交换顺序后点「应用并重算」，[先去重再修剪](images/result.png)得到三行。下图来自 CPUI 离屏测试。模板重复使用时，每次填写的值跟随本次调用。移动步骤不会改变自动规则的先后关系。

![调整手动步骤，第二步移到最前面，两行标明原先的位置。](images/order.png)

- [手动调整](../../../tests/library/actions/revise.rs)和[提交时序](../../../tests/submission/manual_steps.rs)覆盖取消、删除、链接参数、模板重复、原目标释放以及旧确认失效。
- [保存前规则](../../../native/rules/execute/tests/save.rs)对照复制时处理和手动另存。分组、保留格式和禁止保存分别判断。暂停普通规则后发布不解除暂停。图片不能转换成文字，命中后停止仍有效。分组与记录在[同一事务](../../../native/storage/db/tests/before_save.rs)中提交。
- [预览与资料库](../../../native/offscreen/rules/saving.rs)验证旧记录按原版本查阅，删除规则后不再指向未发生的复制动作。旧规则若仍引用已解散的组名，下一条命中时会重建组，不会把旧成员找回来。

## 测试和发布边界

| 检查 | macOS ARM64 | Tiny11 ARM64 |
|---|---|---|
| 10 组常规检查 | 开发机和 27.3.1 客机各 763 项通过 | 747 项通过 |
| 客机专项 | T35、4 项具名板、隔离库创建和重开、首次启动、冲突、窗口和规则条 | T35、剪贴板往返、EDIT 控制与两组独立接收、延迟提供方和图片 |
| 短测热唤 / 搜索 P95 | 7.426 / 4.715 ms | 5.366 / 3.560 ms |

短测每端预热 5 次、计时 100 次，静置 2 秒。原生窗口使用受控输入，不含实际键盘和中文选词。完整三轮数据见 [B32](../b32/performance.md)。初次构建 Windows 测试包时两处专用样本缺少新字段，[补测提交](../../../tests/library/writeback.rs)仅改测试文件，并验证历史去重后归组、系统输出只写一次。Mac 开发机 48 项默认忽略，专项分开记。

0.2 交互稿中 30 页重新以 B33 优化构建绘制，主图与 B32 对应文件逐张比对，摘要一致。4 个短时提示沿用 [B32 原生实拍](../b32/README.md#短时提示与插入)，不重复计数。另核对了保存编辑、试算、历史版本与调序。B33 窄屏调序还缺原序号，首开页对锁屏清空的说明不全。另见 [0.3 架构核对](../b32/architecture.md)。

| 归档 | SHA-256 |
|---|---|
| Cliploom-M1-Daily-arm64-B33.zip | `3ea34770766efe72db374c2944c27322b77d2c050ec5f2aa5bc18f55a2f10ca6` |
| Cliploom-M1-Daily-ARM64-B33.zip | `585d5bfab04d2513f6b7e48c95b615d6416f65182dd925b11a6812305f80810d` |
| Mac 专用测试包主程序，仅供区分 | `efb8ef4f4313861a8e9bc87cad79fc771812fd964696897f1b9cf05c0ff51b38` |

两端均解包对照内容。Mac 复核签名与备份流程，旧版运行时更新入口会拒绝替换。Windows 核对 ARM64 架构、图标、依赖和压缩包。独立 Windows 真机、Windows 原生中文输入、真实读屏及混合缩放多屏仍待验。
