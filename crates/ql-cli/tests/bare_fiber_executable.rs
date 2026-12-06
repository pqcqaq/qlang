//! S5.3 裸机端到端：`go`/`scope`/`join` 程序的运行时自动链接、向量表接线与 QEMU 真跑。
//!
//! 默认 `#[ignore]`：
//! - 链接需要能为 ARM 生成代码的 clang、ELF flavor 的 `rust-lld`（llvm-tools），以及
//!   `thumbv7m-none-eabi` rustup target——ql-runtime 的 bare 静态库由 `ql build` 现场构建；
//! - QEMU 执行只在设置 `QLANG_QEMU` 时运行（可以是 qemu-system-arm 本体，也可以是带参
//!   转发的 wrapper 脚本，例如 WSL 里的用户态 QEMU）。未设置时该用例打印跳过说明并返回，
//!   不把「本机没有 QEMU」当成失败。
//!
//! 运行方式：
//! ```text
//! cargo test -p ql-cli --test bare_fiber_executable -- --ignored
//! QLANG_QEMU=$(command -v qemu-system-arm) \
//!   cargo test -p ql-cli --test bare_fiber_executable -- --ignored qemu
//! ```
//!
//! 这里断言的是「修掉两个断点」的回归面，不是编译器语义：
//! 1. `--platform thumbv7m --emit exe` 对含 `go`/`scope`/`join` 的程序必须链接成功
//!    （S5.2 之前驱动以 "host-only today" 拒绝裸机 + ql-runtime 能力）；
//! 2. 链接脚本里向量表中的 SVCall(11)/PendSV(14) 槽必须指向运行时的强符号，不是
//!    `Default_Handler`——否则 QEMU 里第一次换栈就会以退出码 1 停住；
//! 3. 真的在 Cortex-M3 上跑：`main` 返回 0/1/42 时 QEMU 进程退出码就是 0/1/42，
//!    且并发程序连续三次都通过。

mod support;

use std::path::{Path, PathBuf};
use std::process::Command;

use support::{TempDir, expect_success, ql_command, run_command_capture, workspace_root};

/// 覆盖三种并发表面：`go` + `join`（取回结果）、多个任务按序 join、`scope` 阻塞 join + 回收。
const FIBER_SOURCE: &str = "\
fn work(n: Int) -> Int {
    return n * 2
}

fn burn(n: Int) -> Void {
    var i: Int = 0
    while i < n {
        i = i + 1
    }
    return
}

fn main() -> Int {
    let a: Task[Int] = go work(1)
    let b: Task[Int] = go work(2)
    let c: Task[Int] = go work(3)
    let total: Int = a.join() + b.join() + c.join()
    scope {
        go burn(10);
        go burn(20);
    }
    if total == 12 {
        return 0
    }
    return 1
}
";

fn build_bare_elf(temp: &TempDir, name: &str, source: &str) -> PathBuf {
    let root = workspace_root();
    let file = temp.write(&format!("{name}.ql"), source);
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
    let output = run_command_capture(&mut command, "`ql build --emit exe --platform thumbv7m`");
    expect_success("bare_fiber_link", "bare fiber link", &output)
        .expect("bare-metal fiber link should succeed");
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

#[test]
#[ignore = "requires clang with the ARM target, ELF lld and the thumbv7m-none-eabi target"]
fn thumbv7m_fiber_executable_links_runtime_and_wires_switch_vectors() {
    let temp = TempDir::new("bare-fiber");
    let elf_path = build_bare_elf(&temp, "fiber", FIBER_SOURCE);
    let elf = std::fs::read(&elf_path).expect("read linked ELF");
    assert!(
        elf.len() > 1024,
        "suspiciously small ELF: {} bytes",
        elf.len()
    );
    assert_eq!(&elf[0..4], b"\x7fELF", "not an ELF file");
    assert_eq!(elf[4], 1, "expected ELF32 (EI_CLASS)");
    assert_eq!(elf[5], 1, "expected little-endian (EI_DATA)");
    assert_eq!(
        u16::from_le_bytes([elf[18], elf[19]]),
        40,
        "expected EM_ARM"
    );

    // 向量表在地址 0 的 PT_LOAD 段首：word[0]=初始 MSP，word[1]=Reset_Handler。
    let vectors = first_load_segment_offset(&elf).expect("ELF should have a PT_LOAD segment");
    let entry = u32::from_le_bytes([elf[24], elf[25], elf[26], elf[27]]);
    let stack_pointer = word(&elf, vectors);
    assert!(
        (0x2000_0000..=0x2000_4000).contains(&stack_pointer),
        "bad initial stack pointer {stack_pointer:#x}"
    );
    let reset_handler = word(&elf, vectors + 4);
    assert_eq!(reset_handler, entry, "e_entry should be Reset_Handler");

    // 槽 11/14 必须是运行时的 SVC_Handler/PendSV_Handler（thumb 位为 1），且不是
    // Default_Handler（槽 15，SysTick 仍是它）。这两项是 go/primary-switch 的唯一入口。
    let default_handler = word(&elf, vectors + 15 * 4);
    let svc_handler = word(&elf, vectors + 11 * 4);
    let pendsv_handler = word(&elf, vectors + 14 * 4);
    assert_ne!(
        svc_handler, default_handler,
        "SVCall vector still points at Default_Handler: the runtime static library was not linked"
    );
    assert_ne!(
        pendsv_handler, default_handler,
        "PendSV vector still points at Default_Handler: the runtime static library was not linked"
    );
    assert_eq!(svc_handler & 1, 1, "SVC_Handler must be a Thumb target");
    assert_eq!(
        pendsv_handler & 1,
        1,
        "PendSV_Handler must be a Thumb target"
    );
    assert_ne!(
        svc_handler, pendsv_handler,
        "SVC and PendSV are distinct entries"
    );
}

fn qemu_arguments(elf: &Path) -> Vec<String> {
    [
        "-M",
        "mps2-an385",
        "-cpu",
        "cortex-m3",
        "-nographic",
        "-monitor",
        "none",
        "-serial",
        "none",
        "-semihosting-config",
        "enable=on,target=native",
        "-kernel",
        &elf.to_string_lossy(),
    ]
    .iter()
    .map(|argument| argument.to_string())
    .collect()
}

fn run_under_qemu(qemu: &str, elf: &Path) -> std::process::ExitStatus {
    let mut command = Command::new(qemu);
    command.args(qemu_arguments(elf));
    command
        .status()
        .unwrap_or_else(|error| panic!("failed to spawn QLANG_QEMU={qemu}: {error}"))
}

#[test]
#[ignore = "requires QLANG_QEMU=/path/to/qemu-system-arm (or a wrapper script)"]
fn thumbv7m_fiber_executable_runs_in_qemu() {
    let Some(qemu) = std::env::var_os("QLANG_QEMU") else {
        eprintln!(
            "skipping QEMU execution: set QLANG_QEMU=/path/to/qemu-system-arm \
             (or a wrapper script that forwards its arguments)"
        );
        return;
    };
    let qemu = qemu.to_string_lossy().into_owned();
    let temp = TempDir::new("bare-qemu");
    let fiber_elf = build_bare_elf(&temp, "fiber", FIBER_SOURCE);
    let failing_elf = build_bare_elf(&temp, "failing", "fn main() -> Int {\n    return 1\n}\n");

    // 连续三次运行：换栈、join、scope 回收都要稳定。
    for run in 1..=3 {
        let status = run_under_qemu(&qemu, &fiber_elf);
        assert_eq!(
            status.code(),
            Some(0),
            "fiber program failed under QEMU on run {run} ({status:?})"
        );
    }

    // 失败路径：非 0 返回值必须变成非 0 的 QEMU 退出码，证明上面的 0 不是默认值。
    let status = run_under_qemu(&qemu, &failing_elf);
    assert_eq!(
        status.code(),
        Some(1),
        "a bare program returning 1 should make QEMU exit 1 ({status:?})"
    );
}
