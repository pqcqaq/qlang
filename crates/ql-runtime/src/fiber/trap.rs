//! 运行时陷阱：不可恢复的契约违例（死锁、双重 join、非法句柄）必须给出可读诊断。
//!
//! 这里刻意不使用 `panic!`：panic 的 unwind 会穿过 fiber 的自定义栈与切换函数的
//! 汇编帧，unwind 信息并不可靠；先写 stderr 再 abort 能保证错误信息一定被看到。

use std::io::Write;

/// 打印 `qlang runtime trap: ...` 后立即中止进程。
pub(crate) fn trap(message: &str) -> ! {
    let mut stderr = std::io::stderr().lock();
    let _ = writeln!(stderr, "qlang runtime trap: {message}");
    let _ = stderr.flush();
    drop(stderr);
    std::process::abort()
}
