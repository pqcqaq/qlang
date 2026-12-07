# 裸机 MMIO / 设备中断示例（QEMU mps2-an385）

S5.3b1/S5.3b2 验收样本：单文件 `.ql` 程序在 Cortex-M3 裸机上直接访问 CMSDK APB
UART0 / Timer0，用 `--platform thumbv7m` 由 `ql build` 编出 ARM ELF（`rust-lld`），
在 QEMU 里真跑。

## 布局

- `positive.ql`：使能 UART0 TX、写 `QLANG-MMIO-OK\n`、回读 `CTRL`（0x40004008）与
  `PID0`（0x40004FE0），成功时 `main` 返回 42。
- `negative.ql`：写未映射地址 `0x50000000` → BusFault → `Default_Handler` →
  semihosting `SYS_EXIT(1)`。
- `timer0_irq.ql`（S5.3b2）：`.ql` 调平台垫片编程 CMSDK Timer0（`CTRL`/`RELOAD`）与
  NVIC（`ISER0`/`IPR8`），轮询 ISR 计数看到**恰好 1 次**中断后停表，写
  `QLANG-IRQ-OK\n` 并返回 42。为什么需要它：前两个样本只证明 MMIO 读写通道，
  这个样本证明"`.ql` 编出来的程序真的收到设备中断"——设备 → NVIC → 向量槽 24 →
  `Timer0_IRQHandler`。ISR 本体仍是 C 垫片（语言层还没有 IRQ 原语），
  "ISR 唤醒 parked fiber"由 `platform/bare/qemu-matrix.ps1` 的 `isr-wake` 组覆盖。

## 构建与运行

```powershell
$repo = (Get-Location).Path
# ld.lld 需要 ELF flavor：rustup 的 rust-lld 复制成 ld.lld.exe，-ld-path 指向它
$lld = "$(rustc --print sysroot)\lib\rustlib\x86_64-pc-windows-msvc\bin\rust-lld.exe"
ql build examples/bare-mmio/positive.ql --platform thumbv7m --emit exe `
  --ld-path $lld -o "$repo/target/bare-mmio/positive.elf"
ql build examples/bare-mmio/negative.ql --platform thumbv7m --emit exe `
  --ld-path $lld -o "$repo/target/bare-mmio/negative.elf"
ql build examples/bare-mmio/timer0_irq.ql --platform thumbv7m --emit exe `
  --ld-path $lld -o "$repo/target/bare-mmio/timer0_irq.elf"

# QEMU 在 WSL 用户态时用转发器（见 platform/bare/qemu-matrix.ps1）
# 注意：-serial 用 stdio，别用 file:F:\...（转发器只转换独立盘符参数）
wsl -e bash /mnt/f/qlang/target/s53b2/tools/qemu-wsl.sh `
  -M mps2-an385 -cpu cortex-m3 -nographic -monitor none `
  -serial stdio -semihosting-config enable=on,target=native `
  -kernel "/mnt/f/qlang/target/s53b2/wt/target/bare-mmio/positive.elf"
```

也可以直接用矩阵脚本（推荐，三通道断言都写好了）或 CLI 测试：

```powershell
$env:QLANG_QEMU = 'F:\qlang\target\s53b2\tools\qemu-wsl.sh'   # 或原生 qemu-system-arm
powershell -NoProfile -ExecutionPolicy Bypass -File platform/bare/qemu-matrix.ps1 -Mode MmioPos
powershell -NoProfile -ExecutionPolicy Bypass -File platform/bare/qemu-matrix.ps1 -Mode MmioNeg `
  -Ql target/debug/ql.exe
powershell -NoProfile -ExecutionPolicy Bypass -File platform/bare/qemu-matrix.ps1 -Mode QlTimerIrq `
  -Ql target/debug/ql.exe

# Rust 集成测试：没设 QLANG_QEMU 会明确跳过 QEMU 用例
cargo test -p ql-cli --test bare_mmio_executable -- --ignored
```

## 实测输出（2026-12-07，QEMU 6.2.0 / rust-lld，三个样本各跑 3 次一致）

```text
positive:    qemu exit=42, serial="QLANG-MMIO-OK", semihosting stderr 空
negative:    qemu exit=1,  serial 空（BusFault 走 Default_Handler -> SYS_EXIT(1)）
timer0_irq:  qemu exit=42, serial="QLANG-IRQ-OK", semihosting stderr 空
```

注意负例的判据是**退出码 1**：运行时的 trap 走 `SYS_EXIT(0)`，进程会以 0 退出，
只看退出码会把故障误判成通过（见 `platform/bare/README.md` 与 S5.3b1/S5.3b2 report）。
