# 平台与裸机目标

> 最后同步：2026-12-07（S5.0 + S5.3 切片 + S5.3a-MMIO 宿主面：ABI v1.5 的 6 个 `qlrt_mmio_*` 与 `std.mmio`，hosted/bare 共用同一实现）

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
  S5.3a 的 MMIO 符号（ABI v1.5）沿用这条规则：地址参数是 `Int`，在两个平台上都按 `i64` 传。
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
3. 裸机可执行文件**总是**链接 `ql-runtime` 的 `thumbv7m-none-eabi` 静态库并通过
   `--no-default-features --features bare` 构建（产物在
   `<CARGO_TARGET_DIR>/thumbv7m-none-eabi/{profile}/libql_runtime.a`）：启动向量表槽 11/14 直接引用
   `SVC_Handler`/`PendSV_Handler` 强符号，不链接就会在链接期报未定义符号。宿主目标的行为不变，
   显式 `--link-input` / `QLANG_RUNTIME_STATICLIB` 仍可覆盖。裸机静态库只实现
   `fiber-task-spawn` / `fiber-task-scope` / `mmio`（S5.3a 的 6 个 `qlrt_mmio_*` 与 hosted 共用
   同一份实现，不带调度器依赖）；程序（含依赖库）需要 `fiber-chan` / `fiber-atomic` /
   `fiber-thread` / `fiber-io` 时，链接前会给出点名缺失能力和目标三元组的可读诊断，而不是一屏
   `undefined symbol: qlrt_chan_*`；
4. 用 ELF flavor 的 lld 链接，脚本是 `platform/bare/link.ld`（或 `--linker-script` 覆盖）：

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
| `vectors.c` | 48 项向量表（0x00..0xBC，S5.3b1 从前 16 项扩到 48）：`_estack`、`Reset_Handler`、槽 11 `SVC_Handler`、槽 14 `PendSV_Handler`（均引用 ql-runtime 的强符号；没有链接运行时的旧产物在这两个槽仍是 `Default_Handler`，第一次换栈就会停住）、槽 24 `Timer0_IRQHandler`、其余槽 `Default_Handler`；S5.3b 把槽 3/4 改指运行时强符号 `HardFault_Handler` / `MemManage_Handler`（前者带 HFSR/CFSR 诊断、退出码 1；后者是 MPU 守卫带命中、退出码 3）；带 `KEEP` 防 `--gc-sections` 丢掉。为什么要一次覆盖到 48：NVIC 对表外向量号会取表尾之后的内存当入口地址，漏扩表等于随机跳转，而不是干净的 `Default_Handler` |
| `reset.c` | `.data` 从 LMA 搬到 VMA、`.bss` 清零、调 `main()`，返回值交给 `__semihost_exit` |
| `builtins.c` | freestanding `memcpy`/`memmove`/`memset`/`memcmp`（`count` 用 `unsigned long long`，对应 ABI v1.3）、`__aeabi_unwind_cpp_pr0/pr1` 空桩（ARM 目标所有对象都会引用） |
| `semihost.c` | `bkpt 0xAB`：`SYS_WRITEC`(0x03)、`SYS_WRITE0`(0x04)、`SYS_EXIT_EXTENDED`(0x20) 与基 ABI `SYS_EXIT`(0x18)。退出用扩展形式传块 `[ADP 0x20026 (Stopped_ApplicationExit), code]`，QEMU 把 `block[1]` 当进程退出码（2026-12-07 QEMU 6.2 实测）；不支持扩展形式的监视器退回基 ABI 的 `0x20026`/`0x20023`（只能区分正常/异常），再不行死循环 |
| `mmio.c` | 启动垫片自己的 8/16/32 位 volatile 读写（`qlx_mmio_*`，与 S5.3a 的 `qlrt_mmio_*` 是两个面：前者给启动代码用，后者是语言 ABI）、`qlx_irq_save/restore`（`mrs/msr primask` + `cpsid i`） |
| `timer0.c` | S5.3b1 新增：CMSDK Timer0（`0x4000_0000`，NVIC IRQ8/槽 24）平台垫片。`ql_bare_timer0_prepare(reload_ticks, irq_priority)` 停表、W1C 清状态、设 RELOAD/IPR8/PendSV 的 SHPR3；`set_wakee(task)` + `arm(task, reload)` 挂一次性唤醒；`enable_irq/start/stop` 与 `interrupt_count/wake_count` 观测。`Timer0_IRQHandler` 清标志、停表、计数后调 `qlrt_task_wake`（ISR 里只装 PendSV，实际换栈在异常返回时）。**优先级约束**：设备中断优先级数值必须大于 PendSV（`0x80` vs `0xE0`），否则 PendSV 嵌套进 handler 会把 handler 的 MSP 当成被中断 fiber 的保存区 |

`main() -> Int` 的 IR 仍是 `define i32 @main()`：`Reset_Handler` 把 `i32` 返回值直接当作
semihosting 退出码，不需要改 codegen。

### 限制

- `main(argc, argv)` 形态在裸机上不受支持（既没有 argc/argv 的来源，也没有 stub）。当前直接在
  `main` 上调用，若未来语言层允许带参入口需要在驱动里加显式诊断，而不是静默传 0。
- `__aeabi_ldivmod` / `__aeabi_uldivmod` 未实现：只有运行期 i64 除法才会引用它们；需要时链接期报
  未定义符号比在启动文件里塞一个错误实现更安全。S5.1 随 runtime 拆分一起补。
- 没有堆；单核 M:1 纤程调度（S5.2 runtime + S5.3 向量表接线后 `go`/`scope`/`join` 可在裸机换栈），
  ISR 里不允许 `go`（见 `docs/design/concurrency.md` §B）。裸机 runtime 不提供 `malloc`/`_write`，
  `std.out` 不可用。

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

`--platform`、`--linker-script`、`--link-arg`、`--stack-size`、`--ld-path` 都同时接受
`--opt value` 与 `--opt=value` 两种写法。`--link-arg` 可重复，原样透传给 clang（一般写成
`-Wl,…`）。`ql build` 与 `ql test` 都接受 `--link-arg`：`ql test` 把它透传到 tests 可执行文件
的链接命令。宿主可执行文件（`--platform host` 且 `--emit exe`）链接时 `--link-arg` 同样生效：
写成 `-Wl,...` 的值原样交给 clang，其余值经 clang 的 `-Xlinker` 逐字转发给系统链接器。GNU
链接器抬栈用 `--link-arg=-Wl,--stack,8388608`（或 `--link-arg=--stack=8388608`），MSVC
链接器用 `--link-arg=/STACK:8388608`。裸机路径保持原有行为（参数仍原样拼到 clang 命令行）。

宿主 exe 的主线程栈不再依赖 PE 默认的 2 MiB：驱动默认在最终链接命令里加一条显式栈参数
（GNU `ld` 用 `--stack=16777216`，MSVC `link.exe` 用 `/STACK:16777216`，均经 `-Xlinker`
转发），可用 `--stack-size <字节数>` 覆盖，`--stack-size=0` 恢复链接器默认。默认栈参数排在
`--link-arg` 之前；如果 `--link-arg` 里已经自带栈参数（`-Wl,--stack,…`、`--stack=…`、
`/STACK:…`），驱动不再注入默认值，以用户参数为准。静态库、动态库与裸机目标不受影响。

`--ld-path` 指向的文件**名字必须是 `ld.lld`**（Windows 上可以写不带 `.exe` 的路径，clang 会自己补
`.exe`）：`rust-lld` 是通用 lld 驱动，按 argv[0] 分发 flavor，直接传 `rust-lld.exe` 会得到
`lld is a generic driver` 错误。驱动内部发现 rust-lld 时就是复制成 `ld.lld.exe` 再用的。

`--platform` 也出现在 `ql run` / `ql test` 上，但目前只接受 `host`；交叉目标产物会报
`error: \`ql run\` cannot run a cross-target executable on the host`，runner 支持留给后续切片。
`ql test` 还接受 `--link-arg`，用于 tests 可执行文件的宿主链接（与 `ql build` 同名同义）。

## 6. 验证

链接产物（不需要 QEMU）：

```powershell
cargo test -p ql-cli --test codegen_bare_platform_ir
cargo test -p ql-cli --test bare_executable_link -- --ignored
cargo test -p ql-cli --test bare_fiber_executable -- --ignored   # go/join/scope 链接 + 向量表接线
cargo test -p ql-cli --test codegen_mmio_ir            # S5.3a：6 条 declare（地址 i64）金样
cargo test -p ql-cli --test project_run_s5_mmio       # S5.3a：堆内存 read→write→read + unsafe 诊断
cargo test -p ql-runtime                              # S5.3a：mmio 4 例，不依赖硬件
llvm-readelf -h -S app.elf        # ELF32、Machine: ARM、Entry 落在 .text、.text 在 0x0
llvm-objdump -d app.elf           # Reset_Handler 调 main 和 __semihost_exit
llvm-objdump -s -j .text app.elf  # 首字 0x20004000（_estack），第二字 Reset_Handler 地址
```

2026-12-07 实测 `bare_fiber_executable` 的链接用例：含 `go`/`join`/`scope` 的程序链接成功，
向量表槽 11/14 指向 ql-runtime 的 `SVC_Handler`/`PendSV_Handler` 强符号（thumb 位为 1），
不再是 `Default_Handler`。

### 6.1 QEMU 执行（2026-12-07 实测，S5.3）

QEMU 6.2.0（验证环境是 WSL2 Ubuntu 的用户态 QEMU；`mps2-an385` / `lm3s6965evb` 都是 Cortex-M3
且支持 semihosting，本仓库链接脚本内存映射按 `lm3s6965evb`（FLASH 256K / RAM 16K）取保守值）：

```bash
qemu-system-arm -M mps2-an385 -cpu cortex-m3 -nographic -monitor none -serial none \
    -semihosting-config enable=on,target=native -kernel app.elf
# 进程退出码 = main 的返回值
```

| 程序 | 期望退出码 | 实测 |
| --- | --- | --- |
| `fn main() -> Int { return 42 }` | 42 | 42、42、42 |
| `go`/`join`/`scope` 并发程序 | 0 | 0、0、0 |
| `fn main() -> Int { return 1 }` | 1 | 1、1、1 |
| 依赖 `std.option` 子集（`Option.Some` + `match` + `unwrap_or`） | 42 | 42、42、42 |

stdlib 子集验证（2026-12-07）：包模式 `ql build <pkg> --platform thumbv7m --emit exe` 对只依赖
`std.option` 的程序可直接产出裸机 ELF 并在 QEMU 上按退出码断言；需要宿主才有的能力时构建在链接前
失败并给出可读诊断，例如依赖 `std.chan` 的程序报
`裸机 ql-runtime（thumbv7m-none-eabi, bare 后端）只实现 fiber-task-spawn / fiber-task-scope / mmio；
当前程序还需要 fiber-chan …`（error，退出码 1）。

一键 smoke：`platform/bare/qemu-smoke.sh`（用 PATH 上的 `qemu-system-arm`，或 `QLANG_QEMU`
指定；缺失时打印 SKIP 并以 0 退出，不伪装成通过）。Rust 侧等价用例是
`cargo test -p ql-cli --test bare_fiber_executable -- --ignored <qemu 用例>`：只有设置
`QLANG_QEMU` 时才真跑 QEMU（可指向任意转发参数的 wrapper，例如 Windows 侧接到 WSL 用户态
QEMU 的脚本），未设置打印跳过说明；QEMU 用例连续跑 3 次并断言退出码。

负控（证明上面的 0 不是默认值）：把槽 11/14 改回 `Default_Handler` 再链接同一份目标文件，
QEMU 退出码立即变成 1（只拆 SVCall 或只拆 PendSV 同样退 1）——`Default_Handler` 没有任何恢复
路径，直接 `__semihost_exit(1)`，所以并发程序能跑通就说明真的走了运行时换栈路径。

**执行侧已知残留**：裸机 runtime 没有 `malloc`/`_write` 实现，`std.out` 在裸机上不可用，因此
`std.out` 这类用例的断言只能靠退出码（S5.3b1 起矩阵另外断言 semihosting stderr 与 UART serial）；
MPU 已配置（S5.3b：4 个 no-access 守卫带 region，MemManage 诊断 + 退出码 3，见
`concurrency.md` §11.11）；中断上下文里 wake 任务的路径（ISR → PendSV）已在 S5.3b1 用 Timer0 真实中断在 QEMU
上验证（见 §6.3）。WSL 用户态 QEMU 需要自己拼 `LD_LIBRARY_PATH`，不属于仓库可移植性范围。

### 6.2 MMIO 宿主面（S5.3a，2026-12-07 实测）

ABI v1.5 的 6 个 `qlrt_mmio_read8/16/32`、`qlrt_mmio_write8/16/32` 由 `crates/ql-runtime/src/mmio.rs`
实现：参数是 `addr: i64`，函数体只有一次 `read_volatile` / `write_volatile`。它们**不依赖调度器、
不参与 feature 分支**，所以 hosted 与 `bare` 静态库导出同一份实现；语言面由 `std.mmio` 的四文件包
提供（`qlang.toml` / `std.mmio.qi` / `src/lib.ql` / `tests/smoke.ql`），包内只有 `extern "c"` 声明与
薄转发，**不改变 `unsafe` 边界**（取地址仍需 `(unsafe { &cell }) as Int`）。运行时不校验地址——
B-01 只要求目标平台有 volatile MMIO，越界/非设备地址由调用方负责。

实测（2026-12-07）：

- `cargo test -p ql-runtime` 0 failed（mmio 4 例：宽度签名锁定、字节/半字/字往返、连续访问不缓存）；
- `cargo test -p ql-cli --test codegen_mmio_ir` 2 passed——`tests/codegen/pass/mmio_abi.ll` 锁住 6 条
  `declare`（`i8 @qlrt_mmio_read8(i64)` …），并断言产物里没有 `define` 运行时符号；
- `cargo test -p ql-cli --test project_run_s5_mmio` 2 passed——项目态 `std.mmio` + `std.memory` 在
  16 字节堆块上 write32 两次→read32 两次、+8 write16/read16、+12 write8/read8，退出 42；
  同一文件断言去掉 `unsafe` 的裸指针解引用仍报
  ``dereferencing a raw pointer requires an `unsafe` block``；
- `ql test stdlib` 29 passed / 0 failed（新增 `std.mmio` smoke）、`ql check --sync-interfaces stdlib`
  22 行 `ok:`、`ql project emit-interface --check stdlib` 21 个 `ok interface`、`ql check stdlib` 0（2026-12-07 末次复测：30 passed、23 行 `ok:`、22 个 `ok interface`）。

**S5.3b1（2026-12-07）已补**：Cortex-M3 上的真实 UART MMIO、Timer0 中断里 `wake` + PendSV
唤醒已 park 的 fiber、以及 QEMU 下"退出码 + stderr + serial"三通道断言（见 §6.3）；
**S5.3b-MPU（2026-12-07）已补**栈守卫带 + MPU（见 §6.4）；SysTick 抢占 demo 与真实设备
驱动仍未做。

### 6.3 S5.3b1：MMIO + Timer0 ISR 唤醒（2026-12-07 QEMU 实测）

S5.3b1 把裸机执行从"只有退出码的 16 项向量表"推进到可复现的 6 组矩阵：

- 平台：`vectors.c` 扩到 48 项、槽 24 接 `Timer0_IRQHandler`；新增 `platform/bare/timer0.c`
  （CMSDK Timer0 + NVIC，见 §4）；`platform.rs` 的 `BARE_BOOT_SOURCES` 登记 `timer0.c`（启动
  源码会一起进 `emit_c`/项目构建）；`ql-driver` 的 `thumbv7m` 裸机构建（clang + `rust-lld`，
  `--platform thumbv7m --emit exe`）跑通。
- 验收脚本：`platform/bare/qemu-matrix.ps1`（6 组：`MmioPos`/`MmioNeg`/`IsrWake`/`Nc1`/`Nc2`/
  `R1Regression`）。每组同时断言**退出码 + semihosting stderr + UART serial**。为什么不能只看
  退出码：运行时 trap 走 `SYS_EXIT(0)`，进程以 0 退出，修复前的 R1 故障因此"退出码通过"。
- 夹具：`examples/bare-mmio/`（MMIO 正/负）、`examples/bare-isr-wake/`（NC0/NC1/NC2 三变体）。

实测（QEMU 6.2.0 `mps2-an385`/Cortex-M3；`QLANG_QEMU` 指向 WSL 用户态 QEMU wrapper）：

```powershell
$env:QLANG_QEMU = 'F:\qlang\target\s53b1\tools\qemu-wsl.sh'
powershell -NoProfile -ExecutionPolicy Bypass -File platform/bare/qemu-matrix.ps1 -Mode All `
    -Ql target\debug\ql.exe
```

| 组 | 构造 | 退出码 | stderr | serial |
| --- | --- | --- | --- | --- |
| MmioPos | UART0 使能 TX、写 `QLANG-MMIO-OK`、回读 CTRL/PID0 | 42 | 空 | `QLANG-MMIO-OK` |
| MmioNeg | 写未映射 `0x5000_0000` → BusFault | 1 | 空 | 空 |
| IsrWake | spinner 运行时 Timer0 唤醒已 park 的 waiter | 0 | `PROBE-ISR-WAKE PASS` | 空 |
| Nc1 | 不使能 NVIC（中断到不了） | 2 | `PROBE-NC-NO-IRQ PASS (exit 2)` | 空 |
| Nc2 | 使能中断但不登记 wakee | 2 | `PROBE-NC-NO-WAKE PASS (exit 2)` | 空 |
| R1Regression | 修复前 ql-runtime `ad318e5e` + 修复后平台/夹具 | 0 | `bare-metal stack overflow: sampled stack pointer 0x20003e58 left its own stack slot while switching fibers` | 空 |

R1 回归组用 `git worktree` 现场构建修复前运行时、链接同一份平台与夹具，证明"修复前仅 stderr
报 trap（exit 0）→ 修复后 ISR 唤醒真跑通（exit 0 且 stderr 无 trap）"。Rust 入口：
`cargo test -p ql-runtime --test bare_qemu_matrix -- --ignored`（未设 `QLANG_QEMU` 时按约定跳过）。

### 6.4 S5.3b-MPU：栈守卫带 + MPU 野写 trap（2026-12-07 QEMU 实测）

S5.2 的哨兵都是**事后**判定（切换采样 SP、释放查金丝雀），不经过 SP 的野写只要落进
同池其它槽或 `.bss` 就静默。S5.3b 给每个 fiber 栈槽前方留 256 B 守卫带（`stride =
2048 + 256`，32 B 对齐），首次 `spawn` 在临界区里把每条守卫带编程成 Cortex-M3 的
no-access MPU region（4 个槽 / 8 个 region，`PRIVDEFENA=1`、`HFNMIENA=0`），此后
region 与切换路径都不再动；槽内访问与 ROM/RAM 默认映射照常。

| 用例（`-Mode GuardWildWrite`） | 改造前 `92321abd` | 改造后 |
| --- | --- | --- |
| 写 `__ql_stacks_start + 2304`（不经过 SP） | exit 0，stderr 只有 `PROBE-GUARD SURVIVED` | exit 3，stderr `bare-metal MPU guard violation: data access to a no-access fiber-stack guard band at 0x20001660 (CFSR=0x82)` |
| 正常栈访问 + `spawn`/`join` 正控 | exit 0 | exit 0（无误报） |

矩阵因此从 7 组扩到 8 组（新增 `GuardWildWrite`，仍以退出码 + stderr + serial 三通道
断言）。限制：守卫带 256 B 可被更长的下溢跨过（仍由 SP 采样/金丝雀兜底）；只保护
fiber 栈槽，不隔离 `.bss`/`.data`/MSP；region 上限 `min(DREGION, STACK_SLOTS)`；
无 MPU 的核静默退化为哨兵。细节见 `concurrency.md` §11.11。

## 7. 相关文档

- [`concurrency.md`](/design/concurrency) §11（S5 状态）、§B（裸机约束）
- [`task.md`](https://github.com/)(`crates/ql-runtime/task.md`) ABI v1.2 → v1.3 变更待补：本节所述的
  「ABI 字宽固定 64 位」是 S5.0 的实现事实，runtime 文档的 v1.3 章节随 runtime 拆分落地时回填。
