# 裸机 ISR 唤醒 fiber 示例（QEMU mps2-an385）

S5.3b1 的核心验收场景：Timer0 中断在 **spinner fiber 正在运行时**唤醒一个已经
`park` 的 waiter fiber，PendSV 在异常返回时抢占 spinner 并恢复 waiter。

## 结构

```text
main
 ├─ spawn W(waiter)      登记 Timer0 唤醒目标 -> 1ms 单次中断 -> park
 ├─ yield               让 W 先武装并 park
 ├─ spawn S(spinner)     w 运行后 S 持续写 spin_progress
 └─ join(S)              根 fiber 阻塞
      Timer0 IRQ 打断 S
        -> platform/bare/timer0.c: 清标志/停表/qlrt_task_wake(W)
        -> ql-runtime: ISR 里只装 PendSV，异常返回时换栈
        -> W 从 park 点恢复，断言 spin_progress>0 且 spinner 尚未结束
```

`isr_wake.c` 一个源文件用 `-DNC` 编译出三个变体：

| NC | 构造 | 期望 |
| --- | --- | --- |
| 0（默认） | 正常武装 + 登记唤醒目标 | exit 0，stderr `PROBE-ISR-WAKE PASS` |
| 1 | 不使能 NVIC（中断到不了） | exit 2，stderr `PROBE-NC-NO-IRQ PASS (exit 2)` |
| 2 | 使能中断但不登记唤醒目标 | exit 2，stderr `PROBE-NC-NO-WAKE PASS (exit 2)` |

负控 2 特别重要：它证明唤醒来自 `qlrt_task_wake`，而不是"中断一来 fiber 就会跑"。

## 运行

需要 clang（ARM 目标）、ELF flavor `rust-lld`、`thumbv7m-none-eabi` target，QEMU 在
WSL 用户态时准备转发器。

```powershell
# 一组
powershell -NoProfile -ExecutionPolicy Bypass -File platform/bare/qemu-matrix.ps1 -Mode IsrWake
# 全矩阵（含 MMIO 正/负、NC1、NC2、R1 回归）
powershell -NoProfile -ExecutionPolicy Bypass -File platform/bare/qemu-matrix.ps1 -Mode All
```

脚本自己用 clang 编译 `platform/bare/*.c` + 本目录 `isr_wake.c`，再链接
`ql-runtime` 的 `thumbv7m-none-eabi` 静态库（`--no-default-features --features bare`）。

## 实测输出（2026-12-07，QEMU 6.2.0 / mps2-an385 / Cortex-M3）

```text
isr-wake:  exit=0  stderr="PROBE-ISR-WAKE PASS"      serial 空
nc1:       exit=2  stderr="PROBE-NC-NO-IRQ PASS (exit 2)"
nc2:       exit=2  stderr="PROBE-NC-NO-WAKE PASS (exit 2)"
r1-baseline: exit=0  stderr="bare-metal stack overflow: sampled stack pointer
             0x20003e58 left its own stack slot while switching fibers"
```

最后一行是修复前的 ql-runtime（`ad318e5e`）：**退出码 0**，trap 只在 stderr 里。
所以矩阵断言同时看退出码、semihosting stderr 与 UART serial 三通道。
