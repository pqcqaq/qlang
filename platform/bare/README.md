# platform/bare —— Cortex-M 裸机启动垫片

给 `ql build --platform thumbv7m` / `emit_c` 生成的 C 提供最小启动代码：向量表、
复位入口、`Default_Handler`、semihosting 退出与串口/定时器垫片。运行时（fiber
调度、trap）在 `crates/ql-runtime`，这里只放"芯片相关但运行时不该知道"的东西。

## 向量表（`vectors.c`）

48 项，覆盖 0x00..0xBC，与真实 Cortex-M 向量表前 48 项一一对应：

| 槽 | 偏移 | 入口 |
| --- | --- | --- |
| 0 | 0x00 | `_estack`（初始 MSP，来自 `link.ld`） |
| 1 | 0x04 | `Reset_Handler` |
| 11 | 0x2C | `SVC_Handler`（运行时强符号，用于 fiber 初次进入） |
| 14 | 0x38 | `PendSV_Handler`（运行时强符号，fiber 切换） |
| 24 | 0x60 | `Timer0_IRQHandler`（本目录 `timer0.c`，mps2-an385 的 IRQ8） |
| 其余 | — | `Default_Handler` |

为什么表要一次扩到 48：NVIC 对表外向量号会取表尾之后的内存当入口地址，任何一处
"忘了扩表"都会变成随机跳转，而不是干净的 Default_Handler。运行时按 `.vectors`
section + `used` 保留整表。

## `timer0.c`（CMSDK Timer0 垫片）

- 寄存器：`CTRL 0x40000000` / `RELOAD 0x40000008` / `INTSTATUS 0x4000000C`（W1C）。
- NVIC：`ISER0 0xE000E100`、`ICER0 0xE000E180`、`IPR8 0xE000E408`、
  `SHPR3 0xE000ED20`（byte2 = PendSV 优先级）。
- API：`ql_bare_timer0_prepare(reload_ticks, irq_priority)`（默认 25000 = 1ms @25MHz）、
  `ql_bare_timer0_set_wakee(qlrt_task_*)`、`ql_bare_timer0_enable_irq/disable_irq`、
  `ql_bare_timer0_start/stop`、`ql_bare_timer0_arm(task, reload)`、
  `ql_bare_timer0_interrupt_count/wake_count()`。
- **优先级约束**：设备中断必须低于 PendSV（数值更大，例 `0x80` vs `0xE0`）。否则
  PendSV 在 handler 内部抢占，会把 handler 的 MSP 当成"被中断 fiber 的栈"保存，
  异常返回后栈彻底错位。

## 矩阵脚本（`qemu-matrix.ps1`）

```powershell
# QEMU 在 PATH 或原生 Windows 时
$env:QLANG_QEMU = 'qemu-system-arm'
# QEMU 在 WSL 用户态时：写一个转发器（见下方）
$env:QLANG_QEMU = 'F:\qlang\target\s53b2\tools\qemu-wsl.sh'

powershell -NoProfile -ExecutionPolicy Bypass -File platform/bare/qemu-matrix.ps1 -Mode All
powershell -NoProfile -ExecutionPolicy Bypass -File platform/bare/qemu-matrix.ps1 -Mode QlTimerIrq
powershell -NoProfile -ExecutionPolicy Bypass -File platform/bare/qemu-matrix.ps1 -Mode IsrWake
powershell -NoProfile -ExecutionPolicy Bypass -File platform/bare/qemu-matrix.ps1 -Mode R1Regression `
  -Ql target/debug/ql.exe
```

7 组：`MmioPos` / `MmioNeg` / `QlTimerIrq` / `IsrWake` / `Nc1` / `Nc2` / `R1Regression`。
前三组是 **.ql 构建组**：直接对 `examples/bare-mmio/*.ql` 跑
`ql build --platform thumbv7m --emit exe`，不经过任何 scratch C 夹具；其中
`QlTimerIrq` 由 `.ql` 编程 Timer0/NVIC，断言真设备中断经向量槽 24 的 handler 计数
后 exit 42。其余组用本目录 C 夹具。每组同时断言
**退出码 + semihosting stderr + UART serial** 三通道：

- .ql 资产组的退出码约定：42 正控、1 总线故障负控（`Default_Handler`→`SYS_EXIT(1)`）、
  7 回读不一致、8 中断计数≠1、9 中断超时；**0 永不作为通过**——运行时 trap 走
  `SYS_EXIT(0)`，进程照样以 0 退出。

- 运行时的 trap 走 `SYS_EXIT(0)`，进程以 0 退出——只看 exit 会把故障误判成通过；
- BusFault 负例是 `Default_Handler` → `SYS_EXIT(1)`，serial 必须为空；
- ISR 唤醒正例的判据在 stderr（夹具自己打印 PASS），serial 必须为空。

R1 回归组的 `-BaselineCommit` 默认 `ad318e5e`：脚本用 `git worktree` 现场构建修复前
的 ql-runtime，链接**同一份**修复后平台与夹具，证明"退出码 0 + stderr trap"的
修复前行为与修复后通过。需要本机有 `git`、`clang`（可编 ARM 目标）、ELF flavor 的
`rust-lld`（脚本自动从 rustup sysroot 复制成 `ld.lld.exe`）和 `thumbv7m-none-eabi`
target。

WSL 转发器示例（QEMU 装在 WSL 用户态、带私有 ld 路径时）：

```sh
#!/bin/sh
QEMU_ROOT="$HOME/qemu-pkgs/usrroot"
LD_LIBRARY_PATH="$QEMU_ROOT/usr/lib/x86_64-linux-gnu:$LD_LIBRARY_PATH" \
  "$QEMU_ROOT/usr/bin/qemu-system-arm" "$@"
```

## 脚本为什么 ASCII-only

`qemu-matrix.ps1` 全文件只含 ASCII 字符、UTF-8 no-BOM、LF。Windows PowerShell 5.1
按 ANSI 代码页读无 BOM 脚本，任何非 ASCII 字符都会变成乱码甚至解析错误；这个脚本
要在用户机器上直接双击/`-File` 跑，不能假设 PS7。中文说明放这个 README。
