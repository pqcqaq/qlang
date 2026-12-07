//! 裸机陷阱出口：写一行诊断（semihosting `SYS_WRITEC`），然后停住。
//!
//! 裸机上没有 `std::process::exit`，也没有可用的 `panic` 处理器（那属于最终
//! 二进制的启动垫片）。运行时的契约违例统一走这里：
//!
//! 1. 尽力把诊断写到调试控制台（semihosting；没有调试器时 `bkpt` 触发
//!    HardFault，这是裸机上可接受的确定性失败）；
//! 2. 若 semihosting 可用，请求 `SYS_EXIT` 让 QEMU / 调试器结束会话；
//! 3. 否则原地自旋，等待调试器或看门狗（绝不返回错误状态给调用方）。
//!
//! 非 ARM 目标（例如在宿主上 `cargo check --features bare` 做 no_std 检查）
//! 退化成空实现，只保留"不返回"的语义，保证同一份源码可以在宿主上类型检查。

use core::fmt::{self, Write as _};

use crate::foundation::message::{TRAP_LINE_BYTES, TrapLine};

/// 写一行诊断并停住。`line` 不应包含换行符（本函数补一个）。
pub(crate) fn trap(line: &str) -> ! {
    write_str(line);
    write_str("\n");
    exit()
}

/// 静态文本陷阱（用于不可恢复的内部不变量）。
pub(crate) fn trap_text(line: &'static str) -> ! {
    trap(line)
}

/// 把任意 `Display` 错误格式化成诊断行再陷阱（复用状态机的中英文案）。
pub(crate) fn trap_error(error: &dyn fmt::Display) -> ! {
    let mut line = TrapLine::<TRAP_LINE_BYTES>::new();
    let _ = write!(line, "{error}");
    trap(line.as_str())
}

fn write_str(text: &str) {
    for byte in text.as_bytes() {
        write_byte(*byte);
    }
}

#[cfg(target_arch = "arm")]
fn write_byte(byte: u8) {
    // SAFETY: semihosting ANGEL ABI：`bkpt 0xAB`，r0 = 操作号，r1 = 参数。
    // SYS_WRITEC (0x03)：把 r1 指向的单个字符写到调试控制台。
    unsafe {
        core::arch::asm!(
            "bkpt 0xAB",
            in("r0") 0x03usize,
            in("r1") &byte as *const u8 as usize,
            options(nostack),
        );
    }
}

#[cfg(not(target_arch = "arm"))]
fn write_byte(byte: u8) {
    // 非 ARM 目标没有 semihosting；编译期吞掉，只在真正 trap 时停住。
    let _ = byte;
}

/// 请求调试器结束会话；没有 semihosting 时自旋。
#[cfg(target_arch = "arm")]
fn exit() -> ! {
    // SAFETY: SYS_EXIT (0x18) + ADP_Stopped_ApplicationExit (0x20026)。
    unsafe {
        core::arch::asm!(
            "bkpt 0xAB",
            in("r0") 0x18usize,
            in("r1") 0x20026usize,
            options(nostack),
        );
    }
    loop {
        core::hint::spin_loop();
    }
}

#[cfg(not(target_arch = "arm"))]
fn exit() -> ! {
    loop {
        core::hint::spin_loop();
    }
}

/// 裸机 `#[panic_handler]` 的输出：转成一行诊断再停住，保证 panic 与运行时
/// 契约违例走同一条可读路径（semihosting / SYS_EXIT）。
pub(crate) fn panic_line(info: &core::panic::PanicInfo<'_>) -> ! {
    let mut line = TrapLine::<TRAP_LINE_BYTES>::new();
    let _ = write!(line, "panic: {info}");
    trap(line.as_str())
}
