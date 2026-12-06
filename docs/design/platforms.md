# 平台与裸机目标

> 最后同步：2026-12-06（S5.0 切片）

S5.0 只做「平台参数化 + 第一条裸机链路」：让代码生成、驱动与 CLI 知道自己在为哪个平台产出，并打通
`thumbv7m-none-eabi` 的链接产物。它不引入 runtime 的 `no_std` 拆分、不实现纤程调度，也不改变宿主
（`x86_64-pc-windows-*` / `x86_64-pc-linux-*`）的任何可观察行为。

## 1. 平台模型

两个 crate 各有一份平台描述，职责不同：

| 位置 | 类型 | 职责 |
| --- | --- | --- |
| `crates/ql-codegen-llvm/src/platform.rs` | `PlatformSpec` | 只影响 IR 文本：triple、datalayout、指针宽度、ABI 字宽、`String` 布局 |
| `crates/ql-driver/src/platform.rs` | `Platform` | 包住 `PlatformSpec`，另加 clang 目标参数、启动源码、链接脚本、产物扩展名、QEMU 命令 |

`PlatformSpec` 字段：

| 字段 | 宿主 | `thumbv7m` |
| --- | --- | --- |
| `name` | `host` | `thumbv7m` |
| `llvm_triple` | 编译期宿主编译三元组（`naming.rs::default_target_triple`） | `thumbv7m-none-unknown-eabi` |
| `data_layout` | `None`（不输出该行） | `e-m:e-p:32:32-Fi8-i64:64-v128:64:128-a:0:32-n32-S64` |
| `pointer_bits` | `usize::BITS` | 32 |
| `kernel` | `Hosted` | `BareMetal` |

`llvm_triple` 必须是 **clang 归一化后的名字**：`thumbv7m-none-unknown-eabi`（vendor 与 env 补全
`unknown`）。写成简写会让 clang 每次都报 `-Woverride-module`。

`data_layout` 是 `Option`：宿主保持原样不输出 datalayout 行，这是宿主 IR 逐字节不变的前提；裸机
按 `clang -target … -Xclang -fdump-record-layouts` 实测结果固定上面那一行（probe P-11）。

## 2. ABI v1.3：跨平台字宽固定为 64 位

裸机是 32 位指针，但 S5.0 **不缩窄 ABI**：

- 运行期 ABI 里的 `usize` 参数（`qlrt_task_spawn` / `qlrt_scope_spawn` 的 `env_size`、`out_size`、
  `stack_size`）固定按 `i64` 传，Rust runtime 侧 `usize` 在 32 位目标上仍是 64 位
  （`abi_word_ty()` 返回 `"i64"`）。这样 32 位目标不需要在调用点插入 `trunc`/`zext`，也不会改变
  宿主 IR。
- `Int` / `ISize` 在 32 位目标上**保持 64 位**：S5.0 不做 32 位 `Int`，语言语义不变。
- enum tag、`String` 载荷的长度字段保持 64 位。

`String` 的 ABI 布局按指针宽度推导而不是硬编码：

```
size  = align_to(pointer_bytes, 8) + 8
align = 8
```

所以宿主（8 字节指针）是 `16/8`，`thumbv7m`（4 字节指针）也是 `16/8`。这里容易误以为 32 位目标上
是 `12/4`：`{ ptr, i64 }` 的 `len` 需要 8 字节对齐（datalayout 里 `i64:64`），`ptr` 占 0..3，
`len` 只能从偏移 8 开始，于是总大小 16、对齐 8。实测（2026-12-06，clang 18.1.5）：

```text
$ clang -target thumbv7m-none-eabi -Xclang -fdump-record-layouts probe.c
typedef struct ql_string ql_string;
          [sizeof=16, align=8]
           [0] const char *ptr;
           [8] long long len;
```

因为宿主与裸机结果相同，`llvm_string_aggregate_ty()` 不需要平台参数，宿主 IR 不变。

## 3. IR 上的可观察差异

只有两处：

1. `target triple` 行的值来自 `PlatformSpec::llvm_triple`；
2. 当 `data_layout` 是 `Some` 时，紧跟 triple 输出 `target datalayout = "…"`。

其它宽度（spawn 声明与调用、`memcmp` 长度类型、`String` 聚合类型与布局）都按 `PlatformSpec`
计算，但在 S5.0 的两种平台上结果完全相同，因此宿主 IR 逐字节不变。回归证据：

```powershell
# 宿主金样：103 个 tests/codegen/pass/*.ll 全部逐字节一致（{{TARGET_TRIPLE}} 占位符按测试约定替换）
python F:\qlang\target\s5\check_host_ir.py
# 基线二进制（983cf53a）与 S5.0 二进制对 220 个 fixtures/codegen/pass/*.ql 逐字节对比
python F:\qlang\target\s5\check_host_ir_base.py
```

裸机目标新增独立金样 `tests/codegen/bare/pass/thumbv7m_platform.ll`（源文件
`fixtures/codegen/bare/pass/thumbv7m_platform.ql`），由
`crates/ql-cli/tests/codegen_bare_platform_ir.rs` 驱动，检查 triple、datalayout、以及 ABI 宽度仍是
`i64`。

## 4. 裸机启动链路

`Platform::is_bare_metal()` 为真时，`ql-driver` 走 `build_bare_executable_file`
（`crates/ql-driver/src/build.rs`）：

1. 生成文本 IR → `clang -target thumbv7m-none-unknown-eabi -mcpu=cortex-m3 -mthumb -ffreestanding
   -fno-builtin -fno-exceptions -fno-unwind-tables -fno-asynchronous-unwind-tables -nostdlib -c`；
2. 把 `platform/bare/*.c` 编成启动对象（同样的 target 参数）；
3. 用 ELF flavor 的 lld 链接，脚本是 `platform/bare/link.ld`（或 `--linker-script` 覆盖）：

```text
clang -target thumbv7m-none-unknown-eabi -mcpu=cortex-m3 -mthumb \
      -nostdlib --ld-path=<ld.lld> \
      -Wl,--script=<link.ld> -Wl,--entry=Reset_Handler -Wl,--gc-sections \
      -o app.elf app.o vectors.o reset.o builtins.o semihost.o mmio.o
```

**链接器必须是 ELF flavor 的 lld。** MinGW 自带的 `ld.lld.exe` 会拒绝 `-T/--script`（PE flavor）。
驱动按 `QLANG_LLD` → PATH 上的 `ld.lld` → rustup `rust-lld` 的顺序找；找到 `rust-lld` 时复制成
临时目录里的 `ld.lld.exe` 再交给 `--ld-path`（Windows `clang` 只按名字传 `--ld-path`，它会自己加
`.exe`）。`--ld-path` 的目标不允许携带参数前缀；需要前缀时驱动会报错而不是悄悄忽略。

内存映射（`platform/bare/link.ld`，QEMU `mps2-an385`/`lm3s6965evb` 的 Cortex-M3 仿真范围）：

| 区域 | 地址 | 大小 | 内容 |
| --- | --- | --- | --- |
| FLASH | `0x0000_0000` | 256 KiB | `.vectors`（KEEP）、`.text`、`.rodata`、`.data` 的 LMA |
| RAM | `0x2000_0000` | 16 KiB | `_estack` 指向 RAM 末尾、`.data` VMA、`.bss`、`.ql_stacks`（NOLOAD） |

启动文件职责（`platform/bare/`）：

| 文件 | 职责 |
| --- | --- |
| `vectors.c` | 16 项向量表：`_estack`、`Reset_Handler`、12 个 `Default_Handler`；带 `KEEP` 防 `--gc-sections` 丢掉 |
| `reset.c` | `.data` 从 LMA 搬到 VMA、`.bss` 清零、调 `main()`，返回值交给 `__semihost_exit` |
| `builtins.c` | freestanding `memcpy`/`memmove`/`memset`/`memcmp`（`count` 用 `unsigned long long`，对应 ABI v1.3）、`__aeabi_unwind_cpp_pr0/pr1` 空桩（ARM 目标所有对象都会引用） |
| `semihost.c` | `bkpt 0xAB`：`SYS_WRITEC`(0x03)、`SYS_WRITE0`(0x04)、`SYS_EXIT`(0x18)；退出用 ADP `0x20026`（`Stopped_ApplicationExit`），于是 QEMU 进程退出码就是 `main` 的返回值 |
| `mmio.c` | 8/16/32 位 volatile 读写、`qlx_irq_save/restore`（`mrs/msr primask` + `cpsid i`） |

`main() -> Int` 的 IR 仍是 `define i32 @main()`：`Reset_Handler` 把 `i32` 返回值直接当作
semihosting 退出码，不需要改 codegen。

### 限制

- `main(argc, argv)` 形态在裸机上不受支持（既没有 argc/argv 的来源，也没有 stub）。当前直接在
  `main` 上调用，若未来语言层允许带参入口需要在驱动里加显式诊断，而不是静默传 0。
- `__aeabi_ldivmod` / `__aeabi_uldivmod` 未实现：只有运行期 i64 除法才会引用它们；需要时链接期报
  未定义符号比在启动文件里塞一个错误实现更安全。S5.1 随 runtime 拆分一起补。
- 没有堆、没有调度器、单核 M:1；ISR 里不允许 `go`（见 `docs/design/concurrency.md` §B）。

## 5. 使用方式

```powershell
# 只出 IR（可以看到 triple/datalayout）
ql build app.ql --emit llvm-ir --platform thumbv7m -o app.ll

# 出 ARM ELF（默认扩展名是 .elf）
ql build app.ql --emit exe --platform thumbv7m -o app.elf

# 覆盖链接脚本或链接参数、指定 ELF lld
ql build app.ql --emit exe --platform thumbv7m `
    --linker-script custom.ld --link-arg=-Wl,--defsym=foo=1 --ld-path C:\path\to\ld.lld
```

`--platform`、`--linker-script`、`--link-arg`、`--ld-path` 都同时接受 `--opt value` 与 `--opt=value`
两种写法。`--link-arg` 可重复，原样透传给 clang（一般写成 `-Wl,…`）。

`--ld-path` 指向的文件**名字必须是 `ld.lld`**（Windows 上可以写不带 `.exe` 的路径，clang 会自己补
`.exe`）：`rust-lld` 是通用 lld 驱动，按 argv[0] 分发 flavor，直接传 `rust-lld.exe` 会得到
`lld is a generic driver` 错误。驱动内部发现 rust-lld 时就是复制成 `ld.lld.exe` 再用的。

`--platform` 也出现在 `ql run` / `ql test` 上，但目前只接受 `host`；交叉目标产物会报
`error: \`ql run\` cannot run a cross-target executable on the host`，runner 支持留给后续切片。

## 6. 验证

链接产物（不需要 QEMU）：

```powershell
cargo test -p ql-cli --test codegen_bare_platform_ir
cargo test -p ql-cli --test bare_executable_link -- --ignored
llvm-readelf -h -S app.elf        # ELF32、Machine: ARM、Entry 落在 .text、.text 在 0x0
llvm-objdump -d app.elf           # Reset_Handler 调 main 和 __semihost_exit
llvm-objdump -s -j .text app.elf  # 首字 0x20004000（_estack），第二字 Reset_Handler 地址
```

2026-12-06 实测（本机无 QEMU，见下）：ELF 67932 字节，`Machine: ARM`，`Entry point address: 0x71`，
`.text` 起始 0x0、大小 0x2c6，`.data`/`.bss` 均为空段。

运行（**需要** `qemu-system-arm`，本机未安装，因此 S5.0 的执行验证是未验证状态）：

```powershell
qemu-system-arm -M lm3s6965evb -cpu cortex-m3 -nographic -semihosting -kernel app.elf
# main 返回 42 时进程退出码为 42；main 正常返回 0 时为 0。
```

若要在 CI 中断言：检查 `qemu-system-arm` 是否存在，缺失时跳过并明确标记 unverified；存在时断言
stdout 与退出码。`mps2-an385` 与 `lm3s6965evb` 都是 Cortex-M3 且支持 semihosting；本仓库的链接脚本
内存映射按 `lm3s6965evb`（FLASH 256K / RAM 16K）取保守值。

## 7. 相关文档

- [`concurrency.md`](/design/concurrency) §11（S5 状态）、§B（裸机约束）
- [`task.md`](https://github.com/)(`crates/ql-runtime/task.md`) ABI v1.2 → v1.3 变更待补：本节所述的
  「ABI 字宽固定 64 位」是 S5.0 的实现事实，runtime 文档的 v1.3 章节随 runtime 拆分落地时回填。
