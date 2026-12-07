# 裸机 MMIO 示例（QEMU mps2-an385）

S5.3b1 验收样本：单文件 `.ql` 程序在 Cortex-M3 裸机上直接访问 CMSDK APB UART0，
用 `--platform thumbv7m` 由 `ql build` 编出 ARM ELF（`rust-lld`），在 QEMU 里真跑。

## 布局

- `positive.ql`：使能 UART0 TX、写 `QLANG-MMIO-OK\n`、回读 `CTRL`（0x40004008）与
  `PID0`（0x40004FE0），成功时 `main` 返回 42。
- `negative.ql`：写未映射地址 `0x50000000` → BusFault → `Default_Handler` →
  semihosting `SYS_EXIT(1)`。

## 构建与运行

```powershell
# ld.lld 需要 ELF flavor：rustup 的 rust-lld 复制成 ld.lld.exe 即可
$lld = "$(rustc --print sysroot)\lib\rustlib\x86_64-pc-windows-msvc\bin\rust-lld.exe"
ql build examples/bare-mmio/positive.ql --platform thumbv7m --emit exe `
  --ld-path $lld -o examples/bare-mmio/build/positive.elf
ql build examples/bare-mmio/negative.ql --platform thumbv7m --emit exe `
  --ld-path $lld -o examples/bare-mmio/build/negative.elf

# QEMU 在 WSL 用户态时用转发器（见 platform/bare/qemu-matrix.ps1）
wsl -e bash /mnt/f/qlang/target/s53b1/tools/qemu-wsl.sh `
  -M mps2-an385 -cpu cortex-m3 -nographic -monitor none `
  -serial file:/mnt/f/qlang/target/s53b1/scratch/pos.serial -semihosting-config enable=on,target=native `
  -kernel /mnt/f/qlang/target/s53b1/wt/examples/bare-mmio/build/positive.elf
```

也可以直接用矩阵脚本跑这一组（推荐，三通道断言都写好了）：

```powershell
$env:QLANG_QEMU = 'F:\qlang\target\s53b1\tools\qemu-wsl.sh'   # 或原生 qemu-system-arm
powershell -NoProfile -ExecutionPolicy Bypass -File platform/bare/qemu-matrix.ps1 -Mode MmioPos
powershell -NoProfile -ExecutionPolicy Bypass -File platform/bare/qemu-matrix.ps1 -Mode MmioNeg
```

## 实测输出（2026-12-07，QEMU 6.2.0 / clang 18.1.5 / rust-lld）

```text
positive: qemu exit=42, serial="QLANG-MMIO-OK", semihosting stderr 空
negative: qemu exit=1, serial 空（BusFault 走 Default_Handler -> SYS_EXIT(1)）
```

注意负例的判据是**退出码 1**：运行时的 trap 走 `SYS_EXIT(0)`，进程会以 0 退出，
只看退出码会把故障误判成通过（见 `platform/bare/README.md` 与 S5.3b1 report）。
