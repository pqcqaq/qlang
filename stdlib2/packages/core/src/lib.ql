package std.core

// std.core —— 平台无关的基础类型与工具（stdlib2 / M2）。
//
// 平台矩阵：纯 Qlang，零 `extern`、不依赖 std.host，windows / linux / macos /
// bare 四类目标全部支持。平台分支常量集中在 `src/platform.qlh`，由 qlpp 预处理
// 后并入本包；当前 qlpp 还没有接进 `ql build`（qlang.toml 的 `[package]
// preprocess` 开关尚未实现），所以 lib.ql 暂时不 `#include` 它——现在写进去，
// 编译器会把 `#ifdef` 当语法错误。见 docs/design/stdlib-style.md「平台矩阵」。
//
// 本包不放数值函数：min/max/abs/clamp 在 std.math（旧 std.core 把它们和容器
// 工具混在一起，stdlib2 按 §6 拆开）。错误码用 `Errno`：M2 是 `Int` 的透明
// 别名，值为正的 POSIX errno（host ABI 的负状态码取反）；M3 视 ABI 演进取
// opaque，届时只改本文件与签名，调用点不变。

use std.option.Option as Option

// ---------------------------------------------------------------------------
// Bool / Int 辅助
// ---------------------------------------------------------------------------

/// Bool 转整数：`true` → 1，`false` → 0。
pub fn bool_to_int(value: Bool) -> Int {
    if value {
        return 1
    }
    return 0
}

/// 整数转 Bool：0 → `false`，其余（包括负数）→ `true`。
pub fn int_to_bool(value: Int) -> Bool {
    return value != 0
}

/// `value` 是否落在 `[low, high]` 闭区间内；`low > high` 时恒为 `false`。
pub fn in_range(value: Int, low: Int, high: Int) -> Bool {
    if low > high {
        return false
    }
    if value < low {
        return false
    }
    if value > high {
        return false
    }
    return true
}

/// 是否为零。
pub fn is_zero(value: Int) -> Bool {
    return value == 0
}

// ---------------------------------------------------------------------------
// Errno：错误码
// ---------------------------------------------------------------------------
//
// 约定（设计文档 §3「L0 的每个函数只有一个错误约定」）：
//   host ABI 返回 `Int`：`>= 0` 成功，`< 0` 为 `-errno`；
//   Qlang 侧对外用 `Result[T, Errno]`，`Errno` 是正的 errno 值。
// 两个方向的换算只在这里做一次，其余包不要自己写 `0 - status`。

/// 错误码。M2 是 `Int` 的透明别名（正的 POSIX errno 值域，Windows 由 host
/// 映射到同一套值域）；M3 可能改为 opaque，届时调用点不改。
pub type Errno = Int

/// 无错误。`Result` 的 `Err` 分支不应该出现它；它给「状态码 → Errno」的
/// 内部换算当占位值。
pub const NO_ERROR: Errno = 0

/// host ABI 状态码是否表示成功：`status >= 0`。
pub fn is_ok_status(status: Int) -> Bool {
    return status >= 0
}

/// 把 host ABI 的负状态码折成正的 `Errno`：`-ENOENT` → `ENOENT`；非负返回 0。
pub fn errno_of_status(status: Int) -> Errno {
    if status < 0 {
        return 0 - status
    }
    return NO_ERROR
}

/// 把 `Errno` 还原成 host ABI 的状态码：`ENOENT` → `-ENOENT`；0 仍是 0。
pub fn status_of_errno(errno: Errno) -> Int {
    if errno == NO_ERROR {
        return 0
    }
    return 0 - errno
}

// 常量与 host/abi-gen 生成的 std.host 保持同一值域（Windows 映射后同值）。
// tools/stdlib2-gate.ps1 的第 (5) 项检查逐条比对，防止两处漂移。
//
// 命名：`E*` 是 POSIX 名字，值为正；host ABI 失败时返回它的相反数。

/// `pub const EPERM`（1）：host ABI 失败时返回 `-1`。
pub const EPERM: Int = 1
/// `pub const ENOENT`（2）：host ABI 失败时返回 `-2`。
pub const ENOENT: Int = 2
/// `pub const ESRCH`（3）：host ABI 失败时返回 `-3`。
pub const ESRCH: Int = 3
/// `pub const EINTR`（4）：host ABI 失败时返回 `-4`。
pub const EINTR: Int = 4
/// `pub const EIO`（5）：host ABI 失败时返回 `-5`。
pub const EIO: Int = 5
/// `pub const ENXIO`（6）：host ABI 失败时返回 `-6`。
pub const ENXIO: Int = 6
/// `pub const E2BIG`（7）：host ABI 失败时返回 `-7`。
pub const E2BIG: Int = 7
/// `pub const ENOEXEC`（8）：host ABI 失败时返回 `-8`。
pub const ENOEXEC: Int = 8
/// `pub const EBADF`（9）：host ABI 失败时返回 `-9`。
pub const EBADF: Int = 9
/// `pub const ECHILD`（10）：host ABI 失败时返回 `-10`。
pub const ECHILD: Int = 10
/// `pub const EAGAIN`（11）：host ABI 失败时返回 `-11`。
pub const EAGAIN: Int = 11
/// `pub const ENOMEM`（12）：host ABI 失败时返回 `-12`。
pub const ENOMEM: Int = 12
/// `pub const EACCES`（13）：host ABI 失败时返回 `-13`。
pub const EACCES: Int = 13
/// `pub const EFAULT`（14）：host ABI 失败时返回 `-14`。
pub const EFAULT: Int = 14
/// `pub const EBUSY`（16）：host ABI 失败时返回 `-16`。
pub const EBUSY: Int = 16
/// `pub const EEXIST`（17）：host ABI 失败时返回 `-17`。
pub const EEXIST: Int = 17
/// `pub const EXDEV`（18）：host ABI 失败时返回 `-18`。
pub const EXDEV: Int = 18
/// `pub const ENODEV`（19）：host ABI 失败时返回 `-19`。
pub const ENODEV: Int = 19
/// `pub const ENOTDIR`（20）：host ABI 失败时返回 `-20`。
pub const ENOTDIR: Int = 20
/// `pub const EISDIR`（21）：host ABI 失败时返回 `-21`。
pub const EISDIR: Int = 21
/// `pub const EINVAL`（22）：host ABI 失败时返回 `-22`。
pub const EINVAL: Int = 22
/// `pub const ENFILE`（23）：host ABI 失败时返回 `-23`。
pub const ENFILE: Int = 23
/// `pub const EMFILE`（24）：host ABI 失败时返回 `-24`。
pub const EMFILE: Int = 24
/// `pub const ENOTTY`（25）：host ABI 失败时返回 `-25`。
pub const ENOTTY: Int = 25
/// `pub const EFBIG`（27）：host ABI 失败时返回 `-27`。
pub const EFBIG: Int = 27
/// `pub const ENOSPC`（28）：host ABI 失败时返回 `-28`。
pub const ENOSPC: Int = 28
/// `pub const ESPIPE`（29）：host ABI 失败时返回 `-29`。
pub const ESPIPE: Int = 29
/// `pub const EROFS`（30）：host ABI 失败时返回 `-30`。
pub const EROFS: Int = 30
/// `pub const EMLINK`（31）：host ABI 失败时返回 `-31`。
pub const EMLINK: Int = 31
/// `pub const EPIPE`（32）：host ABI 失败时返回 `-32`。
pub const EPIPE: Int = 32
/// `pub const EDOM`（33）：host ABI 失败时返回 `-33`。
pub const EDOM: Int = 33
/// `pub const ERANGE`（34）：host ABI 失败时返回 `-34`。
pub const ERANGE: Int = 34
/// `pub const ENAMETOOLONG`（36）：host ABI 失败时返回 `-36`。
pub const ENAMETOOLONG: Int = 36
/// `pub const ENOSYS`（38）：host ABI 失败时返回 `-38`。
pub const ENOSYS: Int = 38
/// `pub const ENOTEMPTY`（39）：host ABI 失败时返回 `-39`。
pub const ENOTEMPTY: Int = 39
/// `pub const ELOOP`（40）：host ABI 失败时返回 `-40`。
pub const ELOOP: Int = 40
/// `pub const EOVERFLOW`（75）：host ABI 失败时返回 `-75`。
pub const EOVERFLOW: Int = 75
/// `pub const ETIMEDOUT`（110）：host ABI 失败时返回 `-110`。
pub const ETIMEDOUT: Int = 110

// ---------------------------------------------------------------------------
// StringView：只读字节视图
// ---------------------------------------------------------------------------
//
// 视图不拥有内存：没有 Drop、没有释放入口。它只是 (地址, 字节长度)——16 字节，
// 按值传。构造它的唯一入口 `from_raw` 由调用方保证底层内存可读且存活；
// `slice` 只是改指针和长度，零拷贝。
//
// 注意：这里所有解引用都走 `unsafe`（语言只把解引用/指针算术列为 unsafe），
// 但视图本身没有 unsafe 的构造口——`from_raw` 是安全函数，契约写在文档里，
// 因为 M2 的调用方（std.str / std.out）都从 host 缓冲区或静态字节数组拿指针。

/// 只读字节视图：`{数据指针, 字节长度}`，不拥有内存、没有释放入口。
pub struct StringView {
    cell: *const U8,
    length: Int,
}

impl StringView {
    /// 从裸指针 + 字节长度构造视图。调用方保证 `[cell, cell + length)` 在视图
    /// 生命周期内可读；不复制字节。
    pub fn from_raw(cell: *const U8, length: Int) -> StringView {
        return StringView {
            cell: cell,
            length: length,
        }
    }

    /// 从 `*mut U8` 构造只读视图；所有权仍归调用方。
    pub fn from_mut(cell: *mut U8, length: Int) -> StringView {
        let readonly: *const U8 = cell as *const U8
        return StringView {
            cell: readonly,
            length: length,
        }
    }

    /// 字节长度（不解释 UTF-8，不是字符数）。
    pub fn len(&self) -> Int {
        return self.length
    }

    /// 是否空视图。
    pub fn is_empty(&self) -> Bool {
        return self.length == 0
    }

    /// 数据指针；视图仍然不转移所有权。
    pub fn pointer(&self) -> *const U8 {
        return self.cell
    }

    /// 第 `index` 个字节（0 起），越界返回 `Option.None`。
    pub fn byte_at(&self, index: Int) -> Option[Int] {
        if index < 0 {
            return Option.None
        }
        if index >= self.length {
            return Option.None
        }
        let byte: U8 = unsafe {
            *(self.cell + index)
        }
        return Option.Some(byte as Int)
    }

    /// `[start, start + length)` 的子视图；越界返回 `Option.None`，否则零拷贝
    /// 共享底层内存。
    pub fn slice(&self, start: Int, length: Int) -> Option[StringView] {
        if start < 0 {
            return Option.None
        }
        if length < 0 {
            return Option.None
        }
        if start + length > self.length {
            return Option.None
        }
        let cell: *const U8 = unsafe {
            self.cell + start
        }
        return Option.Some(StringView {
            cell: cell,
            length: length,
        })
    }

    /// 逐字节比较：长度相同且每个字节相等才为 `true`。不解释 UTF-8。
    pub fn equals(&self, other: StringView) -> Bool {
        if self.length != other.length {
            return false
        }
        var index: Int = 0
        while index < self.length {
            let left: U8 = unsafe {
                *(self.cell + index)
            }
            let right: U8 = unsafe {
                *(other.cell + index)
            }
            if (left as Int) != (right as Int) {
                return false
            }
            index = index + 1
        }
        return true
    }
}
