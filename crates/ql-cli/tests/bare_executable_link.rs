//! S5.0 裸机可执行文件链接冒烟测试。
//!
//! 默认 `#[ignore]`：链接需要能生成 ARM 代码的 clang 和 ELF flavor 的 lld
//! （`rust-lld` 随 llvm-tools 组件安装）。这里只验证链接产物本身（ELF32 / EM_ARM
//! / 向量表首字 = 初始栈指针），运行验证需要 `qemu-system-arm`，见
//! `docs/design/platforms.md`。
//!
//! 运行方式：`cargo test -p ql-cli --test bare_executable_link -- --ignored`

mod support;

use support::{TempDir, expect_success, ql_command, run_command_capture, workspace_root};

fn build_bare_executable(case_name: &str) -> Vec<u8> {
    let root = workspace_root();
    let temp = TempDir::new("bare-elf");
    let source = temp.write("hello.ql", "fn main() -> Int {\n    return 42\n}\n");
    let output_path = temp.path().join("hello.elf");

    let mut command = ql_command(&root);
    command.args([
        "build",
        &source.to_string_lossy(),
        "--emit",
        "exe",
        "--platform",
        "thumbv7m",
        "--output",
        &output_path.to_string_lossy(),
    ]);
    let output = run_command_capture(
        &mut command,
        format!("`ql build <{case_name}> --emit exe --platform thumbv7m`"),
    );
    expect_success(case_name, "bare-metal link", &output).expect("bare link should succeed");
    std::fs::read(&output_path).expect("read linked ELF")
}

fn first_load_segment_offset(elf: &[u8]) -> Option<usize> {
    let phoff = u32::from_le_bytes(elf[28..32].try_into().ok()?) as usize;
    let phentsize = u16::from_le_bytes(elf[42..44].try_into().ok()?) as usize;
    let phnum = u16::from_le_bytes(elf[44..46].try_into().ok()?) as usize;
    for index in 0..phnum {
        let base = phoff + index * phentsize;
        let kind = u32::from_le_bytes(elf[base..base + 4].try_into().ok()?);
        if kind != 1 {
            // PT_LOAD
            continue;
        }
        return Some(u32::from_le_bytes(
            elf[base + 4..base + 8].try_into().ok()?,
        ) as usize);
    }
    None
}

#[test]
#[ignore = "requires clang with the ARM target and an ELF lld (rust-lld)"]
fn thumbv7m_executable_is_an_arm_elf() {
    let elf = build_bare_executable("bare_elf_link");
    assert!(elf.len() > 1024, "suspiciously small ELF: {} bytes", elf.len());
    assert_eq!(&elf[0..4], b"\x7fELF", "not an ELF file");
    assert_eq!(elf[4], 1, "expected ELF32 (EI_CLASS)");
    assert_eq!(elf[5], 1, "expected little-endian (EI_DATA)");
    // ELF32 e_machine 在偏移 18：EM_ARM = 40。
    assert_eq!(u16::from_le_bytes([elf[18], elf[19]]), 40, "expected EM_ARM");
    // e_entry 在偏移 24：必须非零（Reset_Handler）且落在文件可执行区间内。
    let entry = u32::from_le_bytes([elf[24], elf[25], elf[26], elf[27]]);
    assert!(
        entry > 0 && entry < elf.len() as u32,
        "bad entry point {entry:#x}"
    );

    // 向量表落在地址 0 的 PT_LOAD 段首：第一个字是初始栈指针 _estack，必须位于 RAM。
    let text_offset = first_load_segment_offset(&elf).expect("ELF should have a PT_LOAD segment");
    let stack_pointer = u32::from_le_bytes(
        elf[text_offset..text_offset + 4]
            .try_into()
            .expect("vector table word"),
    );
    assert!(
        (0x2000_0000..=0x2000_4000).contains(&stack_pointer),
        "bad initial stack pointer {stack_pointer:#x}"
    );
    // 向量表第二项是 Reset_Handler（thumb 位 = 1），与 e_entry 一致。
    let reset_handler = u32::from_le_bytes(
        elf[text_offset + 4..text_offset + 8]
            .try_into()
            .expect("reset vector word"),
    );
    assert_eq!(reset_handler, entry, "e_entry should be Reset_Handler");
}
