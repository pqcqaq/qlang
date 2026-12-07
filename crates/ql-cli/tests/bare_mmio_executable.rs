//! S5.3b2 裸机端到端：`examples/bare-mmio/*.ql` 经 `ql build --platform thumbv7m
//! --emit exe` 编成 ARM ELF，在 QEMU mps2-an385（Cortex-M3）上真跑。
//!
//! 与 `bare_fiber_executable.rs`（S5.3 的 `go`/`join` 运行时接线）和
//! `platform/bare/qemu-matrix.ps1`（S5.3b1 的 C 级 MMIO/ISR 夹具）互补：这里验证的
//! 是**用户写的 `.ql` 源码**这条链路，不嵌入任何测试用 C 垫片——样本就是仓库里
//! `examples/bare-mmio/` 交付的那三个文件。
//!
//! 默认 `#[ignore]`：构建需要能为 ARM 生成代码的 clang、ELF flavor 的 `rust-lld`
//! 与 `thumbv7m-none-eabi` rustup target；QEMU 执行只在设置 `QLANG_QEMU` 时运行
//! （原生 qemu-system-arm，或一个把参数原样转发给它的 wrapper，例如 WSL 里的
//! `qemu-wsl.exe`）。未设置时打印跳过说明并返回，不把「本机没有 QEMU」当失败。
//!
//! 运行方式：
//! ```text
//! cargo test -p ql-cli --test bare_mmio_executable -- --include-ignored
//! QLANG_QEMU=/path/to/qemu-system-arm \
//!   cargo test -p ql-cli --test bare_mmio_executable -- --ignored qemu
//! ```
//!
//! 三通道断言（只判退出码会假阳性，见 S5.3 R3）：
//! - **退出码**：正控 42；总线故障负控 1（`Default_Handler` → `SYS_EXIT(1)`）；
//!   运行时的 trap 走 `SYS_EXIT(0)`，进程仍以 0 退出，所以 0 永远不算通过；
//! - **stdout**：UART0 走 `-serial stdio`，正控必须出现 `QLANG-MMIO-OK` /
//!   `QLANG-IRQ-OK`；负控必须为空；
//! - **stderr**：semihosting 文本走 QEMU stderr，不允许出现 `trap` / `stack
//!   overflow` / `unimplemented` / `HardFault`。
//!
//! 三个样本各跑 3 次：MMIO 与中断都是异步硬件路径，单次通过不足以说明稳定。

mod support;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use support::{TempDir, expect_success, ql_command, run_command_capture, workspace_root};

const SAMPLES: &[(&str, &str)] = &[
    ("positive", "examples/bare-mmio/positive.ql"),
    ("negative", "examples/bare-mmio/negative.ql"),
    ("timer0_irq", "examples/bare-mmio/timer0_irq.ql"),
];

/// 运行时 trap / QEMU 不支持的处理器访问会以文本形式出现在 stderr，而退出码可能
/// 仍是 0（trap 走 SYS_EXIT(0)）。三通道里的 stderr 通道就是用来堵这个洞的。
const FORBIDDEN_STDERR: &[&str] = &["trap", "stack overflow", "unimplemented", "HardFault"];

fn ground_truth_source(relative: &str) -> String {
    let path = workspace_root().join(relative);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read shipped sample `{}`: {error}", path.display()))
}

fn build_bare_elf(temp: &TempDir, name: &str, source_relative: &str) -> PathBuf {
    let root = workspace_root();
    // 样本直接从仓库读，再复制进临时目录构建：测试跑的是交付物本身，不是内联副本。
    let source = ground_truth_source(source_relative);
    let file = temp.write(&format!("{name}.ql"), &source);
    let output_path = temp.path().join(format!("{name}.elf"));

    let mut command = ql_command(&root);
    command.args([
        "build",
        &file.to_string_lossy(),
        "--emit",
        "exe",
        "--platform",
        "thumbv7m",
        "--output",
        &output_path.to_string_lossy(),
    ]);
    let output = run_command_capture(
        &mut command,
        format!("`ql build --emit exe --platform thumbv7m` ({source_relative})"),
    );
    expect_success("bare_mmio_link", source_relative, &output)
        .expect("bare-metal .ql sample should link");
    output_path
}

fn word(elf: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(
        elf[offset..offset + 4]
            .try_into()
            .expect("ELF vector table word"),
    )
}

fn first_load_segment_offset(elf: &[u8]) -> Option<usize> {
    let phoff = u32::from_le_bytes(elf[28..32].try_into().ok()?) as usize;
    let phentsize = u16::from_le_bytes(elf[42..44].try_into().ok()?) as usize;
    let phnum = u16::from_le_bytes(elf[44..46].try_into().ok()?) as usize;
    for index in 0..phnum {
        let base = phoff + index * phentsize;
        let kind = u32::from_le_bytes(elf[base..base + 4].try_into().ok()?);
        if kind == 1 {
            return Some(u32::from_le_bytes(elf[base + 4..base + 8].try_into().ok()?) as usize);
        }
    }
    None
}

/// 静态检查：`.ql` 构建产物必须是 ARM ELF，且向量表里 SVC(11)/PendSV(14) 与
/// Timer0(24) 三个槽都指向真入口。槽 24 非 Default_Handler 才能证明驱动的
/// `BARE_BOOT_SOURCES` 把 `platform/bare/timer0.c` 链进了每个裸机产物——
/// 否则 timer0_irq.ql 在 QEMU 里第一次中断就会跳进 Default_Handler。
#[test]
#[ignore = "requires clang with the ARM target, ELF lld and the thumbv7m-none-eabi target"]
fn thumbv7m_mmio_samples_link_arm_elf_with_wired_vectors() {
    let temp = TempDir::new("bare-mmio-link");
    for (name, relative) in SAMPLES {
        let elf_path = build_bare_elf(&temp, name, relative);
        let elf = std::fs::read(&elf_path).expect("read linked ELF");
        assert!(
            elf.len() > 1024,
            "{relative}: suspiciously small ELF: {} bytes",
            elf.len()
        );
        assert_eq!(&elf[0..4], b"\x7fELF", "{relative}: not an ELF file");
        assert_eq!(elf[4], 1, "{relative}: expected ELF32 (EI_CLASS)");
        assert_eq!(elf[5], 1, "{relative}: expected little-endian (EI_DATA)");
        assert_eq!(
            u16::from_le_bytes([elf[18], elf[19]]),
            40,
            "{relative}: expected EM_ARM"
        );

        let vectors = first_load_segment_offset(&elf).expect("ELF should have a PT_LOAD segment");
        let entry = u32::from_le_bytes([elf[24], elf[25], elf[26], elf[27]]);
        let stack_pointer = word(&elf, vectors);
        assert!(
            (0x2000_0000..=0x2000_4000).contains(&stack_pointer),
            "{relative}: bad initial stack pointer {stack_pointer:#x}"
        );
        assert_eq!(
            word(&elf, vectors + 4),
            entry,
            "{relative}: e_entry should be Reset_Handler"
        );

        let default_handler = word(&elf, vectors + 15 * 4);
        for (slot, label) in [
            (11, "SVC_Handler"),
            (14, "PendSV_Handler"),
            (24, "Timer0_IRQHandler"),
        ] {
            let handler = word(&elf, vectors + slot * 4);
            assert_ne!(
                handler, default_handler,
                "{relative}: vector slot {slot} ({label}) still points at Default_Handler"
            );
            assert_eq!(
                handler & 1,
                1,
                "{relative}: slot {slot} ({label}) must be a Thumb target"
            );
        }
    }
}

fn qemu_arguments(elf: &Path) -> Vec<String> {
    // `-serial stdio`：UART 字节进 QEMU stdout，semihosting 文本进 stderr，两个通道
    // 在 Rust 里都能 byte-faithful 捕获，不依赖 WSL/native 的文件路径换算。
    [
        "-M",
        "mps2-an385",
        "-cpu",
        "cortex-m3",
        "-nographic",
        "-monitor",
        "none",
        "-serial",
        "stdio",
        "-semihosting-config",
        "enable=on,target=native",
        "-kernel",
        &elf.to_string_lossy(),
    ]
    .iter()
    .map(|argument| argument.to_string())
    .collect()
}

fn run_under_qemu(qemu: &str, elf: &Path) -> Output {
    Command::new(qemu)
        .args(qemu_arguments(elf))
        .output()
        .unwrap_or_else(|error| panic!("failed to spawn QLANG_QEMU={qemu}: {error}"))
}

fn assert_no_trap(stderr: &str, context: &str) {
    for pattern in FORBIDDEN_STDERR {
        assert!(
            !stderr.to_lowercase().contains(&pattern.to_lowercase()),
            "{context}: stderr must not contain `{pattern}` (trap exits 0 and would fake a pass):\n{stderr}"
        );
    }
}

fn assert_exit(actual: Output, expected: i32, context: &str) -> Output {
    assert_eq!(
        actual.status.code(),
        Some(expected),
        "{context}: expected QEMU exit {expected} ({:?})",
        actual.status
    );
    let stderr = String::from_utf8_lossy(&actual.stderr);
    assert_no_trap(&stderr, context);
    actual
}

#[test]
#[ignore = "requires QLANG_QEMU=/path/to/qemu-system-arm (or a wrapper script)"]
fn thumbv7m_mmio_samples_run_in_qemu() {
    let Some(qemu) = std::env::var_os("QLANG_QEMU") else {
        eprintln!(
            "skipping QEMU execution: set QLANG_QEMU=/path/to/qemu-system-arm \
             (or a wrapper that forwards its arguments)"
        );
        return;
    };
    let qemu = qemu.to_string_lossy().into_owned();
    let temp = TempDir::new("bare-mmio-qemu");

    let positive = build_bare_elf(&temp, "positive", SAMPLES[0].1);
    let negative = build_bare_elf(&temp, "negative", SAMPLES[1].1);
    let timer0_irq = build_bare_elf(&temp, "timer0_irq", SAMPLES[2].1);

    for run in 1..=3 {
        // 正控：UART 写 "QLANG-MMIO-OK" 并回读 CTRL/PID0 一致 → 42。
        let output = assert_exit(run_under_qemu(&qemu, &positive), 42, &format!("positive run {run}"));
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            stdout.contains("QLANG-MMIO-OK"),
            "positive run {run}: UART marker missing from stdout: [{stdout:?}]"
        );

        // 负控：写未映射地址 → BusFault → Default_Handler → SYS_EXIT(1)；serial 必须为空。
        let output = assert_exit(run_under_qemu(&qemu, &negative), 1, &format!("negative run {run}"));
        assert!(
            output.stdout.is_empty(),
            "negative run {run}: a faulting program must not emit UART bytes: {:?}",
            String::from_utf8_lossy(&output.stdout)
        );

        // ISR 正控：.ql 编 Timer0/NVIC 寄存器 → 真设备中断 → 槽 24 handler 计数 → 42。
        let output = assert_exit(
            run_under_qemu(&qemu, &timer0_irq),
            42,
            &format!("timer0_irq run {run}"),
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            stdout.contains("QLANG-IRQ-OK"),
            "timer0_irq run {run}: UART marker missing from stdout: [{stdout:?}]"
        );
    }
}
