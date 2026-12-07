package std.env

// 进程环境的最小**只读**面：`main` 的 `argc/argv`、环境变量、当前工作目录。
//
// 平台事实（与 `std.memory` / `std.fs` 相同）：本包只实现
// `x86_64-pc-windows-msvc`，三条数据来源分别是
//
// - `argc/argv`：宿主 `@main` 包装器把 C 的 `(i32 %argc, ptr %argv)` 交给
//   `fn main(argc: Int, argv: *mut *mut U8)`（`ql-codegen-llvm` 的 entry 约定，
//   见 `main_with_arguments` 的 IR 回归）。`argv` 是 CRT 的 `char **`，在
//   Windows 上按进程 ANSI 代码页（`CP_ACP`）编码；`Args.at` 用
//   `MultiByteToWideChar(CP_ACP)` → `WideCharToMultiByte(CP_UTF8)` 转成 UTF-8，
//   所以调用方拿到的 `String` 始终是合法 UTF-8。ACP 表示不了的字符在进程
//   启动时已经被 CRT 替换成 `?`，本包无法恢复；要完整 Unicode 参数需要走
//   `GetCommandLineW` 并自己解析命令行，那不在本包的契约里。
// - 环境变量：CRT `_wgetenv`（宽字符，不受 ACP 影响）取指针，`wcslen` 量长度，
//   `WideCharToMultiByte(CP_UTF8)` 转成 `String` 的 UTF-8 字节。查询按 Windows
//   的规则**大小写不敏感**（`Path` 与 `PATH` 得到同一个值）。
// - 当前目录：`GetCurrentDirectoryW`，两段式调用（先问所需长度再取），同样
//   转 UTF-8。没有模块级可变状态可用（语言没有全局 `var`），所以这里不提供
//   "静态缓冲 view"：每次调用都分配一个新 `String` 交给调用方，别名问题从
//   设计上不存在。
//
// ## 所有权（本包最重要的一条约定）
//
// `String` 没有析构函数（见 `docs/design/destructors.md`），所以本包**返回的
// 每个非空 `String` 都是 malloc 堆块**，所有权交给调用方，必须用
// `std.env.free_string`（或等价的 `std.io.free_string`，同一个
// `std.memory.block_is_owned` 闸门）释放。`free_string` 返回 `0` 表示释放成功，
// `1` 表示拒绝（不是本进程堆的块：字面量 / 已释放过 / 静态数据）。
//
// 包内所有临时宽字符缓冲、中间 UTF-8 缓冲都在返回前释放；唯一的所有权出口
// 是返回值。`Args` 本身只是 `argc/argv` 的**借用视图**（两个字段，不分配），
// 它的 `at` 才分配：遍历时记得对每个 `Option.Some` 里的 `String` 调
// `free_string`。
//
// 与 `std.io` / `std.fs` 的 `free_string` 是同一实现（同样的 0/1 语义）。本包
// 保留自己的一份，是为了让"只读环境信息"的调用方不必为了释放一个 `String`
// 把 `std.io`（及其 `std.task` 依赖）拉进依赖图。
//
// ## 不提供写操作
//
// 本包不提供 `set_var` / `set_var` 之类的写入口，也不提供
// `FreeEnvironmentStrings`：Windows 进程环境块由 CRT 与系统共同维护，
// `_wputenv` 与 `SetEnvironmentVariableW` 的可见性规则不同（前者更新 CRT 的
// 副本与进程块、后者只更新进程块），在没有明确语义前不暴露一个会让人误以为
// "改了就对所有读者可见"的入口。argv 与 cwd 同理：只读。

use std.memory.block_is_owned as block_is_owned
use std.option.Option as Option
use std.string.adopt as adopt
use std.string.String.{cell, len}

extern "c" {
    fn _wgetenv(name: *const U16) -> *mut U16
    fn wcslen(text: *const U16) -> Int
    fn MultiByteToWideChar(code_page: Int, flags: Int, source: *const U8, source_length: Int, target: *mut U16, target_length: Int) -> Int
    fn WideCharToMultiByte(code_page: Int, flags: Int, source: *const U16, source_length: Int, target: *mut U8, target_length: Int, default_char: *const U8, used: *mut Int) -> Int
    fn GetCurrentDirectoryW(capacity: Int, buffer: *mut U16) -> Int
    fn malloc(bytes: Int) -> *mut U8
    fn free(block: *mut U8)
}

/// `CP_ACP`：进程 ANSI 代码页，`argv` 的编码。
const CP_ACP: Int = 0
/// `CP_UTF8`：`String` 的编码。
const CP_UTF8: Int = 65001
/// `GetCurrentDirectoryW` 的重试上限。只有另一个线程在"问长度"和"取内容"
/// 之间改了当前目录才会进第二圈；8 圈是防御上限，不是正常路径。
const CWD_ATTEMPTS: Int = 8

// ---------------------------------------------------------------------------
// 小块工具
// ---------------------------------------------------------------------------

/// 从 `source` 起找第一个值等于 `needle` 的字节，找到返回索引，否则 -1。
fn find_byte(source: *const U8, length: Int, needle: Int) -> Int {
    var index = 0
    while index < length {
        let value = unsafe { *(source + index) }
        if (value as Int) == needle {
            return index
        }
        index = index + 1
    }
    return 0 - 1
}

/// `text` 的字节长度。C 字符串（`argv` 的每一项）以 NUL 结尾，所以这里量到
/// 第一个 0 为止；返回的是字节数，不是字符数。
fn c_string_length(text: *const U8) -> Int {
    var index = 0
    while true {
        let value = unsafe { *(text + index) }
        if (value as Int) == 0 {
            return index
        }
        index = index + 1
    }
    return index
}

/// 原样复制 `length` 个字节到新 malloc 块并包装成 `String`。只在 ACP 转换
/// 失败或输入为空时用：它不做任何解码，字节保持原样。
fn copy_bytes(source: *const U8, length: Int) -> String {
    let size = if length > 0 { length } else { 1 }
    let block: *mut U8 = malloc(size)
    let empty: *mut U8 = none
    if block == empty {
        return adopt(empty, 0)
    }
    var index = 0
    while index < length {
        let value = unsafe { *(source + index) }
        unsafe { *(block + index) = value; }
        index = index + 1
    }
    return adopt(block, length)
}

/// 把 `units` 个 UTF-16 单元转成一个新的 UTF-8 `String`（不含 NUL）。
/// `units` 为 0 时返回空串；`WideCharToMultiByte` 失败也只可能发生在参数
/// 非法时（这里不会），按空串处理并让 `adopt` 负责记录长度。
fn wide_to_utf8(source: *const U16, units: Int) -> String {
    if units <= 0 {
        return copy_bytes(source as *const U8, 0)
    }
    let bytes: Int = WideCharToMultiByte(CP_UTF8, 0, source, units, none, 0, none, none)
    if bytes <= 0 {
        return copy_bytes(source as *const U8, 0)
    }
    let block: *mut U8 = malloc(bytes)
    let empty: *mut U8 = none
    if block == empty {
        return adopt(empty, 0)
    }
    let written: Int = WideCharToMultiByte(CP_UTF8, 0, source, units, block, bytes, none, none)
    return adopt(block, written)
}

/// UTF-8 `text` → 新 malloc 的 UTF-16 块（末尾带 NUL），`_w*` 入口的形状。
/// 调用方负责 `free`。字节不合法时变成 `U+FFFD`，调用本身不会失败。
fn utf8_to_wide(text: String) -> *mut U16 {
    let length = text.len()
    let units: Int = length + 1
    let raw: *mut U16 = malloc(units * 2) as *mut U16
    let empty: *mut U16 = none
    if raw == empty {
        return raw
    }
    let written: Int = MultiByteToWideChar(CP_UTF8, 0, text.cell(), length, raw, units)
    let stop: *mut U16 = unsafe { raw + written }
    unsafe { *stop = 0; }
    return raw
}

/// ACP（进程 ANSI 代码页）字节 → 新的 UTF-8 `String`。两段式转换：先问
/// UTF-16 需要几个单元，再转成宽字符，最后走 `wide_to_utf8`。
fn acp_to_utf8(source: *const U8, length: Int) -> String {
    if length <= 0 {
        return copy_bytes(source, 0)
    }
    let units: Int = MultiByteToWideChar(CP_ACP, 0, source, length, none, 0)
    if units <= 0 {
        // 不是合法 ACP 序列（几乎只可能是调用方传了坏指针）；原样保留字节，
        // 比返回空串更容易被看见。
        return copy_bytes(source, length)
    }
    let raw: *mut U16 = malloc(units * 2) as *mut U16
    let empty: *mut U16 = none
    if raw == empty {
        return copy_bytes(source, 0)
    }
    let written: Int = MultiByteToWideChar(CP_ACP, 0, source, length, raw, units)
    let text = wide_to_utf8(raw, written)
    free(raw as *mut U8)
    return text
}

// ---------------------------------------------------------------------------
// argv
// ---------------------------------------------------------------------------

/// `main` 的 `argc/argv` 的只读视图：两个字段，不复制、不分配，只借用宿主
/// 传进来的那块 C 内存。值的生命周期跟随 `main` 的参数（整个进程），视图
/// 本身可以被拷来拷去（两个字段都是值）。
///
/// 它不实现迭代器协议：`while` 循环 + `count` / `at` 就是全部用法。每调一次
/// `at` 都会分配一个 `String`，所以遍历后要逐个 `free_string`。
pub struct Args {
    length: Int,
    values: *mut *mut U8,
}

impl Args {
    /// 参数个数（含第 0 个：可执行文件路径），就是宿主的 `argc`。
    pub fn count(&self) -> Int {
        return self.length
    }

    /// 第 `index` 个参数的 UTF-8 副本。`index < 0` 或 `index >= count` 时返
    /// 回 `Option.None`；`argv` 为 null 或对应槽位为 null（C 标准允许
    /// `argv[argc] == NULL`）时同样返回 `None`。第 0 项是宿主传给 `_start`
    /// 的可执行文件路径，其余是命令行参数。
    ///
    /// 返回的 `String` 是 malloc 堆块，调用方用 `free_string` 释放。
    pub fn at(&self, index: Int) -> Option[String] {
        if index < 0 {
            return Option.None
        }
        if index >= self.length {
            return Option.None
        }
        let empty_slots: *mut *mut U8 = none
        if self.values == empty_slots {
            return Option.None
        }
        let slot: *mut *mut U8 = unsafe { self.values + index }
        let text: *mut U8 = unsafe { *slot }
        let empty: *mut U8 = none
        if text == empty {
            return Option.None
        }
        let bytes = c_string_length(text as *const U8)
        return Option.Some(acp_to_utf8(text as *const U8, bytes))
    }
}

/// 把宿主 `@main` 包装器给的 `argc/argv` 包装成可遍历视图。Qlang 没有模块
/// 级可变状态，所以没有"全局 argv"式的 `args_count()/arg(i)`：参数必须从
/// `main` 的参数显式传进来，这也是本函数要两个参数的原因。
///
/// `argv` 只被借用，本函数不分配；视图里的字符串由 `Args.at` 按需复制。
pub fn args(argc: Int, argv: *mut *mut U8) -> Args {
    return Args { length: argc, values: argv }
}

// ---------------------------------------------------------------------------
// 环境变量
// ---------------------------------------------------------------------------

/// 环境变量 `name` 的值，没有定义时返回 `Option.None`。函数名是 `get` 而
/// 不是 `var`：`var` 是语言的关键字，不能作函数名。
///
/// - 按 Windows 规则**大小写不敏感**：`get("Path")` 与 `get("PATH")` 得到同
///   一个值。
/// - 定义为空串的变量返回 `Option.Some("")`，与未定义（`None`）区分开：
///   `cmd` 的 `set FOO=` 是"定义为空"。
/// - `name` 为空、含 NUL、或含 `=` 时显式拒绝并返回 `None`（Windows 的环境
///   变量名不允许这些字节；含 NUL 的名字还会让 C 字符串在 NUL 处截断，静默
///   查错变量比拒绝更难查）。
/// - 每次调用都向 CRT 现查（`_wgetenv`），不做进程内缓存：父进程/启动器在
///   启动后改的环境块对此调用不可见，这与 CRT 的语义一致。
///
/// 返回值是 malloc 堆上的 UTF-8 `String`，调用方用 `free_string` 释放。
pub fn get(name: String) -> Option[String] {
    let length = name.len()
    if length <= 0 {
        return Option.None
    }
    let base = name.cell()
    if find_byte(base, length, 0) >= 0 {
        return Option.None
    }
    if find_byte(base, length, 61) >= 0 {
        return Option.None
    }
    let wide = utf8_to_wide(name)
    let empty: *mut U16 = none
    if wide == empty {
        return Option.None
    }
    let found: *mut U16 = _wgetenv(wide)
    free(wide as *mut U8)
    let missing: *mut U16 = none
    if found == missing {
        return Option.None
    }
    let units: Int = wcslen(found)
    return Option.Some(wide_to_utf8(found, units))
}

// ---------------------------------------------------------------------------
// 当前工作目录
// ---------------------------------------------------------------------------

/// 进程的当前工作目录，绝对路径，UTF-8。
///
/// `GetCurrentDirectoryW` 的两段式用法：`(0, null)` 返回"含结尾 NUL 的所需
/// 单元数"，再按这个长度分配并真正读取。读取成功时返回值是**不含 NUL 的
/// 字符数**；缓冲区不够时返回值是所需长度（含 NUL），此时按新长度重试，最多
/// `CWD_ATTEMPTS` 圈（只有别的线程在这两步之间 `chdir` 才会用到第二圈）。
///
/// 每次调用分配一个新 `String`（malloc 堆块），调用方用 `free_string` 释放；
/// 两次调用之间目录可能已经变化，所以不要把两次结果当同一个快照比较。
pub fn cwd() -> Option[String] {
    var capacity: Int = GetCurrentDirectoryW(0, none)
    if capacity <= 0 {
        return Option.None
    }
    var attempt = 0
    while attempt < CWD_ATTEMPTS {
        let units = capacity
        let raw: *mut U16 = malloc(units * 2) as *mut U16
        let empty: *mut U16 = none
        if raw == empty {
            return Option.None
        }
        let written: Int = GetCurrentDirectoryW(units, raw)
        if written > 0 {
            if written < units {
                let text = wide_to_utf8(raw, written)
                free(raw as *mut U8)
                return Option.Some(text)
            }
            // 缓冲区在两次调用之间不够了：`written` 是新的所需长度（含 NUL）。
            capacity = written
        }
        free(raw as *mut U8)
        attempt = attempt + 1
    }
    return Option.None
}

// ---------------------------------------------------------------------------
// 释放
// ---------------------------------------------------------------------------

/// 释放本包（以及 `std.io` / `std.fs`）返回的堆 `String`：返回 `0` 表示释放
/// 成功，`1` 表示**拒绝且没有碰内存**。
///
/// 与 `std.io.free_string` 逐行相同：闸门是 `std.memory.block_is_owned`。
/// 不要对字面量或已经释放过的 `String` 调用它：闸门会拒绝（`1`）；闸门查不
/// 出来的块（`HeapValidate` 的已知极限，见 `std.memory` 的说明）同样拒绝，
/// 而不是冒 `0xC0000374` 让进程当场死掉。
///
/// 空串（`adopt(none, 0)` 的形状）返回 `0`：没有块可释放。
pub fn free_string(text: String) -> Int {
    let base: *mut U8 = text.cell() as *mut U8
    let empty: *mut U8 = none
    if base == empty {
        return 0
    }
    let owned: Int = block_is_owned(base)
    if owned == 0 {
        return 1
    }
    free(base)
    return 0
}

