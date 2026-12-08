package std.fs

// 整文件读写的 CRT 薄封装：fopen / fread / fwrite / fclose / _wremove /
// _wrename / _wmkdir / _wrmdir，查询走 GetFileAttributesW。handle 级的
// open / read / write / close / seek 已由 `std.io.File` 提供，本包只做
// “一次调用读完/写完整个文件”的直映射。文件系统之外还有一节**纯字符串
// 路径工具**（join / basename / dirname / extension / is_absolute）：它们
// 不碰文件系统、不发明 builder 或链式 API，只是纯函数（2026-12-07 方向
// 收缩的边界：便利层只收这种无句柄、不猜文件系统状态的部分）。
//
// 为什么不复用 `std.io.IoError` 而是自带 `FsError`：错误类型会编进
// `std.fs.qi`，直接复用 `std.io` 的类型会让每个消费者为了在名字层面写
// `Result[String, IoError]` 而多一条对 `std.io` 的依赖，也让 io 接口一改
// 就要重生成 fs.qi。`FsError` 的 `code` 与 `IoError` 同名变体逐一相同
// （1..10），跨包比较错误只需比数字。
//
// 所有权与关闭：本包没有句柄类型、没有 Drop、没有泛型，所有句柄都在一次
// 调用内 fopen -> 读/写 -> fclose，失败路径也先 fclose 再返回 Err；调用方
// 拿到的只有值（Int / Bool / String），`read_file` 返回的 String 用
// `free_string` 释放。裸指针只在包内 helpers 之间传递，不跨包。

use std.memory.block_is_owned as block_is_owned
use std.result.Result as Result
use std.string.adopt as adopt
use std.string.String.{cell, len, slice}

extern "c" {
    fn _wfopen(path: *const U16, mode: *const U16) -> *mut U8
    fn fread(buffer: *mut U8, size: Int, count: Int, handle: *mut U8) -> Int
    fn fwrite(buffer: *const U8, size: Int, count: Int, handle: *mut U8) -> Int
    fn fclose(handle: *mut U8) -> Int
    fn _fseeki64(handle: *mut U8, offset: Int, origin: Int) -> Int
    fn _ftelli64(handle: *mut U8) -> Int
    fn _wremove(path: *const U16) -> Int
    fn _wrename(old_path: *const U16, new_path: *const U16) -> Int
    fn _wmkdir(path: *const U16) -> Int
    fn _wrmdir(path: *const U16) -> Int
    fn GetFileAttributesW(path: *const U16) -> Int
    fn MultiByteToWideChar(codepage: Int, flags: Int, source: *const U8, count: Int, target: *mut U16, capacity: Int) -> Int
    fn malloc(size: Int) -> *mut U8
    fn memcpy(target: *mut U8, source: *const U8, bytes: Int) -> *mut U8
    fn free(block: *mut U8)
}

// 文件操作的失败原因，按“哪一步失败”分类。`0` 留给成功（Result.Ok），
// 正值稳定且只追加：Open=1 Read=2 Write=3 Seek=4 Close=5 Remove=6
// Rename=7 CreateDir=8 RemoveDir=9 Alloc=10。
pub enum FsError {
    Open,
    Read,
    Write,
    Seek,
    Close,
    Remove,
    Rename,
    CreateDir,
    RemoveDir,
    Alloc,
}

impl FsError {
    pub fn code(&self) -> Int {
        return match self {
            FsError.Open => 1,
            FsError.Read => 2,
            FsError.Write => 3,
            FsError.Seek => 4,
            FsError.Close => 5,
            FsError.Remove => 6,
            FsError.Rename => 7,
            FsError.CreateDir => 8,
            FsError.RemoveDir => 9,
            FsError.Alloc => 10,
        }
    }
}

/// 读整个文件：`Ok(contents)`（空文件是长度为 0 的 String），失败给
/// `Err(<哪一步>)`。缓冲由本函数分配，所有权随返回值交给调用方；用完用
/// `free_string` 释放。路径按**进程工作目录**解析（与包目录无关），UTF-8
/// 输入转 UTF-16 后走 `_wfopen`，因此非 ASCII 路径可用。
pub fn read_file(path: String) -> Result[String, FsError] {
    let empty_handle: *mut U8 = none
    let handle: *mut U8 = open_handle(path, "rb")
    if handle == empty_handle {
        return Result.Err(FsError.Open)
    }
    // 长度先测：fread 的次数是“元素个数”，不知道长度就只能按块猜。
    let measured: Int = measure(handle)
    if measured < 0 {
        fclose(handle)
        return Result.Err(FsError.Seek)
    }
    // +1 让空文件也能得到一个非空块，并给字符串尾部一个 NUL，读得越界也不会
    // 踩到别的分配（长度仍然只是 measured）。
    let block: *mut U8 = malloc(measured + 1)
    let empty_block: *mut U8 = none
    if block == empty_block {
        fclose(handle)
        return Result.Err(FsError.Alloc)
    }
    let taken: Int = fread(block, 1, measured, handle)
    let closed: Int = fclose(handle)
    if taken != measured {
        free(block)
        return Result.Err(FsError.Read)
    }
    if closed != 0 {
        free(block)
        return Result.Err(FsError.Close)
    }
    let stop: *mut U8 = unsafe {
        block + measured
    }
    unsafe {
        *stop = 0;
    }
    return Result.Ok(adopt(block, measured))
}

/// 覆盖写整个文件：`Ok(写入字节数)`，失败给 `Err(<哪一步>)`。短写算
/// `FsError.Write`；close 失败算 `FsError.Close`（此时字节可能已经落盘，
/// 调用方不能把 Err 当成“什么都没写”）。
pub fn write_file(path: String, contents: String) -> Result[Int, FsError] {
    return write_whole(path, contents, "wb", FsError.Write)
}

/// 追加到文件末尾：`Ok(本次追加的字节数)`，不改变已有内容。文件不存在时
/// 创建（`"ab"` 的 fopen 语义）。
pub fn append_file(path: String, contents: String) -> Result[Int, FsError] {
    return write_whole(path, contents, "ab", FsError.Write)
}

/// 路径是否存在（文件或目录都算）。用 `GetFileAttributesW` 问一次，顺带
/// 就是 `is_file` / `is_dir` 的同一个事实源；`0xFFFFFFFF`
/// （INVALID_FILE_ATTRIBUTES）表示不存在。
pub fn exists(path: String) -> Bool {
    let attributes: Int = query_attributes(path)
    if attributes < 0 {
        return false
    }
    return true
}

/// 是否是一个**非目录**的目录项。目录、不存在的路径都是 false；符号链接
/// 解析后的目标属性决定答案（Win32 这一层不做额外的链接区分）。
pub fn is_file(path: String) -> Bool {
    let attributes: Int = query_attributes(path)
    if attributes < 0 {
        return false
    }
    if (attributes & 16) != 0 {
        return false
    }
    return true
}

/// 是否是目录（`FILE_ATTRIBUTE_DIRECTORY` = 0x10）。
pub fn is_dir(path: String) -> Bool {
    let attributes: Int = query_attributes(path)
    if attributes < 0 {
        return false
    }
    if (attributes & 16) != 0 {
        return true
    }
    return false
}

/// 文件字节数：`Ok(size)`（空文件 `Ok(0)`），打不开给 `Err(FsError.Open)`，
/// 在“打开”和“测长”两步之间失败给 `Err(FsError.Seek)`。目录不是文件：
/// 对它 fopen 失败，因此这里是 `Err(FsError.Open)`，不是 0。
pub fn size(path: String) -> Result[Int, FsError] {
    let empty_handle: *mut U8 = none
    let handle: *mut U8 = open_handle(path, "rb")
    if handle == empty_handle {
        return Result.Err(FsError.Open)
    }
    let measured: Int = measure(handle)
    let closed: Int = fclose(handle)
    if measured < 0 {
        return Result.Err(FsError.Seek)
    }
    if closed != 0 {
        return Result.Err(FsError.Close)
    }
    return Result.Ok(measured)
}

/// 删除文件：`Ok(())` 或 `Err(FsError.Remove)`（不存在、被占用都归这一类，
/// 与 CRT `remove` 的单一返回值一致）。文件名是 UTF-8，`_wremove` 收 UTF-16。
pub fn remove_file(path: String) -> Result[Void, FsError] {
    let path_copy = w_path(path)
    let empty: *mut U16 = none
    if path_copy == empty {
        return Result.Err(FsError.Remove)
    }
    let status: Int = _wremove(path_copy)
    free(path_copy as *mut U8)
    if status != 0 {
        return Result.Err(FsError.Remove)
    }
    return Result.Ok(())
}

/// 删除空目录：`Ok(())` 或 `Err(FsError.RemoveDir)`。`_rmdir` 不递归，目录非
/// 空会失败，这正是 CRT 的直映射语义。
pub fn remove_dir(path: String) -> Result[Void, FsError] {
    let path_copy = w_path(path)
    let empty: *mut U16 = none
    if path_copy == empty {
        return Result.Err(FsError.RemoveDir)
    }
    let status: Int = _wrmdir(path_copy)
    free(path_copy as *mut U8)
    if status != 0 {
        return Result.Err(FsError.RemoveDir)
    }
    return Result.Ok(())
}

/// 重命名/移动目录项：`Ok(())` 或 `Err(FsError.Rename)`。同卷替换是 CRT
/// `rename` 的语义；跨卷移动不保证。
pub fn rename(from: String, to: String) -> Result[Void, FsError] {
    let from_copy = w_path(from)
    let to_copy = w_path(to)
    let empty: *mut U16 = none
    if from_copy == empty {
        free(to_copy as *mut U8)
        return Result.Err(FsError.Rename)
    }
    if to_copy == empty {
        free(from_copy as *mut U8)
        return Result.Err(FsError.Rename)
    }
    let status: Int = _wrename(from_copy, to_copy)
    free(from_copy as *mut U8)
    free(to_copy as *mut U8)
    if status != 0 {
        return Result.Err(FsError.Rename)
    }
    return Result.Ok(())
}

/// 创建单层目录：`Ok(())` 或 `Err(FsError.CreateDir)`。父目录必须已存在，
/// 不递归建中间层（CRT `_mkdir` 的直映射）。
pub fn create_dir(path: String) -> Result[Void, FsError] {
    let path_copy = w_path(path)
    let empty: *mut U16 = none
    if path_copy == empty {
        return Result.Err(FsError.CreateDir)
    }
    let status: Int = _wmkdir(path_copy)
    free(path_copy as *mut U8)
    if status != 0 {
        return Result.Err(FsError.CreateDir)
    }
    return Result.Ok(())
}

/// 释放 `read_file` 分配回来的 String。`0` = 释放成功（空 String 也算），
/// 非 0 = **拒绝释放**且没碰那块内存：它不属于本进程堆（比如字面量），或
/// 已经释放过。闸门是 `std.memory.block_is_owned`；不加闸门时对字面量
/// `free` 会以 0xC0000374 带走 UCRT 堆。同 `std.io.free_string` 的契约。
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

/// 覆盖写/追加写的公共实现：`mode` 是 `"wb"` 或 `"ab"`，`short` 是短写时
/// 报告的原因（两种写都报 `FsError.Write`，参数保留是为了让调用点读起来
/// 直接对应“这是哪一种写”）。
fn write_whole(path: String, contents: String, mode: String, short: FsError) -> Result[Int, FsError] {
    let empty_handle: *mut U8 = none
    let handle: *mut U8 = open_handle(path, mode)
    if handle == empty_handle {
        return Result.Err(FsError.Open)
    }
    let width: Int = contents.len()
    let written: Int = fwrite(contents.cell(), 1, width, handle)
    let closed: Int = fclose(handle)
    if written != width {
        return Result.Err(short)
    }
    if closed != 0 {
        return Result.Err(FsError.Close)
    }
    return Result.Ok(written)
}

/// 打开一个 CRT 文件句柄：路径与模式都先转 UTF-16，失败返回空指针。调用方
/// 负责 `fclose`，所以这里没有所有权类型——句柄不跨函数边界，不进 Result。
fn open_handle(path: String, mode: String) -> *mut U8 {
    let empty: *mut U8 = none
    let path_copy = w_path(path)
    let no_units: *mut U16 = none
    if path_copy == no_units {
        return empty
    }
    let mode_copy = w_string(mode)
    if mode_copy == no_units {
        free(path_copy as *mut U8)
        return empty
    }
    let handle: *mut U8 = _wfopen(path_copy, mode_copy)
    free(path_copy as *mut U8)
    free(mode_copy as *mut U8)
    return handle
}

/// 量出当前句柄的字节长度并把位置留在开头（`size`/`read_file` 共用）：
/// seek 到尾部 + ftell + seek 回 0。任何一步失败返回 `-1`（包内哨兵，不出
/// 现在公开 API 里；文件长度不可能是负数）。
fn measure(handle: *mut U8) -> Int {
    let moved: Int = _fseeki64(handle, 0, 2)
    if moved != 0 {
        return 0 - 1
    }
    let total: Int = _ftelli64(handle)
    if total < 0 {
        return 0 - 1
    }
    let rewound: Int = _fseeki64(handle, 0, 0)
    if rewound != 0 {
        return 0 - 1
    }
    return total
}

/// 问一次 `GetFileAttributesW`，返回属性位或 `-1`（不存在/路径非法）。
///
/// 返回值是 32 位 `DWORD` 而不是 `Int` 的地方：x64 ABI 下 `EAX` 之外的
/// 高位没有保证，所以先 `& 0xFFFFFFFF` 再比较 `INVALID_FILE_ATTRIBUTES`，
/// 不能直接拿符号位判断。
fn query_attributes(path: String) -> Int {
    let path_copy = w_path(path)
    let empty: *mut U16 = none
    if path_copy == empty {
        return 0 - 1
    }
    let raw: Int = GetFileAttributesW(path_copy)
    free(path_copy as *mut U8)
    let masked: Int = raw & 4294967295
    if masked == 4294967295 {
        return 0 - 1
    }
    return masked
}

/// UTF-8 String -> 带 NUL 的 UTF-16 块（每个 `_w` 入口都要求这个形状）。
/// `65001` 是 CP_UTF8；`0` = 不启用“非法字节直接失败”，坏字节变 U+FFFD，
/// 于是非法路径是“文件系统拒绝的路径”，不是空指针。调用方用 `free` 释放。
fn w_string(text: String) -> *mut U16 {
    let length = text.len()
    let base = text.cell()
    let units = length + 1
    let raw: *mut U16 = malloc(units * 2) as *mut U16
    let empty: *mut U16 = none
    if raw == empty {
        return raw
    }
    let written: Int = MultiByteToWideChar(65001, 0, base, length, raw, units)
    let stop: *mut U16 = unsafe {
        raw + written
    }
    unsafe {
        *stop = 0;
    }
    return raw
}

// ---------------------------------------------------------------------------
// 路径工具（纯字符串层，2026-12-07）
//
// `join` / `basename` / `dirname` / `extension` / `is_absolute` 只做字节层面
// 的切分与拼接：不访问文件系统、不校验存在性、不解析 `..` / `.` 段（别名与
// 相对段留给调用方用 `std.fs.exists` 等判断，本包不猜）。
//
// host 语义（本构建的目标平台是 Windows）：
//   - 两种分隔符都接受：`/`（47）与 `\`（92）。只有 `join` 会改写分隔符，
//     输出统一用 `\`；切分类入口返回输入的原样切片副本。
//   - 盘符形如 `[A-Za-z]:`。`C:` 单独出现是 drive-relative，**不是**绝对
//     路径；`C:\x` / `C:/x` 才是绝对路径。`C:a` 也是相对路径。
//   - 开头的分隔符是“根”：1 个 = 当前盘根（`\x`），2 个及以上 = UNC 前缀
//     （`\\server\share`，规范化后保留 2 个）。开头的 `\x` 也算绝对路径
//     （Python `ntpath` 口径；Go 的 `filepath.IsAbs` 要求盘符，本包不采用）。
//
// 所有权：`String` 是可复制的 `{ptr, len}`，没有 Drop、没有语言级所有权
// （docs/design/destructors.md §7）。这 5 个入口**都返回新分配的堆块**
// （空结果也是堆上的空块），调用方用 `std.fs.free_string` 释放；
// `free_string` 是 fail-closed 的，对字面量/重复释放返回非 0 且不碰内存。

/// 本包唯一的“分隔符”定义：Windows 的 `\` 与兼容的 `/`。
fn is_separator(value: Int) -> Bool {
    if value == 92 {
        return true
    }
    if value == 47 {
        return true
    }
    return false
}

fn is_ascii_letter(value: Int) -> Bool {
    if value >= 65 && value <= 90 {
        return true
    }
    if value >= 97 && value <= 122 {
        return true
    }
    return false
}

/// 私有取字节：越界是调用方已经排除过的前置条件（与 `std.string` 的
/// `view_byte` 同一个约定，不做检查、不返回 `Option`）。
fn path_byte(text: String, index: Int) -> Int {
    let base: *const U8 = text.cell()
    let slot: *const U8 = unsafe {
        base + index
    }
    let value: U8 = unsafe {
        *slot
    }
    return value as Int
}

fn path_put_byte(block: *mut U8, index: Int, value: Int) {
    let slot: *mut U8 = unsafe {
        block + index
    }
    unsafe {
        *slot = value as U8;
    }
}

/// 就地把一条已转换的路径里的 `/` 换成分隔符反斜杠。普通 Win32 路径里 `/` 和
/// 反斜杠等价，但 `\\?\` 形式按字面解释剩下的每个字符：一旦加上扩展前缀，原本
/// 用 `/` 也能打开的长路径会变成非法路径。Rust 的 `std::fs` 在构造 verbatim
/// 路径时同样会先统一分隔符；这里放在 `w_path` 刚写完的那块内存上扫一遍，只有
/// 真的加了前缀的路径才会走到。
fn normalize_extended_separators(target: *mut U16, units: Int) {
    let backslash: U16 = 92 as U16
    var index: Int = 0
    while index < units {
        let slot: *mut U16 = unsafe {
            target + index
        }
        let value: U16 = unsafe {
            *slot
        }
        let widened: Int = value as Int
        if widened == 47 {
            unsafe {
                *slot = backslash;
            }
        }
        index = index + 1
    }
}

/// `w_path` 要前置的前缀长度（UTF-16 unit）：`\\?\` 配盘符绝对路径是 4，
/// `\\?\UNC\` 配 UNC 路径是 8，原样交给 `_w` 入口是 0。
///
/// 扩展长度前缀（`\\?\`）是绕开 Win32 的 `MAX_PATH`（260 字符）的办法，代价
/// 是它同时关闭路径规范化：只认 `\\` 分隔符，不做 `.`/`..` 归一化（路径里的
/// `/` 由 `w_path` 在加前缀后自己统一，见 `normalize_extended_separators`）。所以
/// 只对“绝对、且长得会触顶”的路径启用：长度 >= 240 字节，并且是盘符形如
/// `[A-Za-z]:\\` 或 UNC（开头两个分隔符）的绝对路径。没到阈值的路径一个
/// 字节都不动，保持原有 `_w` 行为；相对路径也不动——`\\?\` 只收绝对路径。
/// 已经带 `\\?\` 或 `\\.\` 前缀的路径直接跳过：再套一层会变成 Win32 拒绝
/// 的 `\\?\\\?\...`。
fn extended_prefix_units(text: String) -> Int {
    let length: Int = text.len()
    if length < 240 {
        return 0
    }
    let first: Int = path_byte(text, 0)
    let second: Int = path_byte(text, 1)
    if is_separator(first) && is_separator(second) {
        let third: Int = path_byte(text, 2)
        if third == 63 {
            return 0
        }
        if third == 46 {
            return 0
        }
        return 8
    }
    if is_ascii_letter(first) {
        let colon: Int = path_byte(text, 1)
        let third: Int = path_byte(text, 2)
        if colon == 58 && is_separator(third) {
            return 4
        }
    }
    return 0
}

/// 把 `units` 个 UTF-16 unit 的前缀写进已经留好位置的块：`units` 只会是 4
/// 或 8（`0` 表示不加前缀，此时不碰这块内存）。前缀本身是 ASCII，逐个 code
/// unit 写，`w_path` 的转换就能从它后面接着写。码位：`\\?\` = 92 92 63 92；
/// `\\?\UNC\` 再跟 85 78 67 92（`UNC\` 必须大写，Win32 只认这一种写法）。
fn write_extended_prefix(raw: *mut U16, units: Int) {
    if units >= 4 {
        let backslash: U16 = 92 as U16
        let question: U16 = 63 as U16
        let slot0: *mut U16 = raw
        let slot1: *mut U16 = unsafe {
            raw + 1
        }
        let slot2: *mut U16 = unsafe {
            raw + 2
        }
        let slot3: *mut U16 = unsafe {
            raw + 3
        }
        unsafe {
            *slot0 = backslash;
        }
        unsafe {
            *slot1 = backslash;
        }
        unsafe {
            *slot2 = question;
        }
        unsafe {
            *slot3 = backslash;
        }
    }
    if units == 8 {
        let upper_u: U16 = 85 as U16
        let upper_n: U16 = 78 as U16
        let upper_c: U16 = 67 as U16
        let slot4: *mut U16 = unsafe {
            raw + 4
        }
        let slot5: *mut U16 = unsafe {
            raw + 5
        }
        let slot6: *mut U16 = unsafe {
            raw + 6
        }
        let slot7: *mut U16 = unsafe {
            raw + 7
        }
        unsafe {
            *slot4 = upper_u;
        }
        unsafe {
            *slot5 = upper_n;
        }
        unsafe {
            *slot6 = upper_c;
        }
        unsafe {
            *slot7 = backslash;
        }
    }
}

/// `w_string` + 长绝对路径的扩展长度前缀：本包所有收路径的 `_w` 入口都用
/// 它，规则见 `extended_prefix_units`。UNC 路径去掉开头的两个分隔符，因为
/// `\\?\UNC\` 自己就以分隔符结尾。
fn w_path(text: String) -> *mut U16 {
    let length: Int = text.len()
    let base: *const U8 = text.cell()
    let prefix: Int = extended_prefix_units(text)
    var skip: Int = 0
    if prefix == 8 {
        skip = 2
    }
    let source_length: Int = length - skip
    let units: Int = prefix + source_length + 1
    let raw: *mut U16 = malloc(units * 2) as *mut U16
    let empty: *mut U16 = none
    if raw == empty {
        return raw
    }
    write_extended_prefix(raw, prefix)
    let target: *mut U16 = unsafe {
        raw + prefix
    }
    let source: *const U8 = unsafe {
        base + skip
    }
    let written: Int = MultiByteToWideChar(65001, 0, source, source_length, target, source_length + 1)
    if prefix != 0 {
        normalize_extended_separators(target, written)
    }
    let stop: *mut U16 = unsafe {
        target + written
    }
    unsafe {
        *stop = 0;
    }
    return raw
}

/// 长度 0 也要一块非空指针：和 `std.string` 的 `reserve` 同一个形状，
/// 负长度（拼接溢出后的产物）与失败的 `malloc` 一样报 null 块。
fn path_reserve(bytes: Int) -> *mut U8 {
    if bytes > 0 {
        return malloc(bytes)
    }
    if bytes < 0 {
        let empty: *mut U8 = none
        return empty
    }
    return malloc(1)
}

fn path_empty() -> String {
    let block = path_reserve(0)
    return adopt(block, 0)
}

fn path_one_byte(value: Int) -> String {
    let block = path_reserve(1)
    let empty: *mut U8 = none
    if block == empty {
        return adopt(empty, 0)
    }
    path_put_byte(block, 0, value)
    return adopt(block, 1)
}

/// 开头根的长度：0 = 没有根，1 = 当前盘根，2 = UNC 前缀。
fn root_prefix_len(text: String) -> Int {
    let width = text.len()
    if width == 0 {
        return 0
    }
    if !is_separator(path_byte(text, 0)) {
        return 0
    }
    if width >= 2 && is_separator(path_byte(text, 1)) {
        return 2
    }
    return 1
}

/// 盘符前缀的长度（`[A-Za-z]:`）：0 = 没有盘符。
fn drive_prefix_len(text: String) -> Int {
    let width = text.len()
    if width < 2 {
        return 0
    }
    if path_byte(text, 1) != 58 {
        return 0
    }
    if !is_ascii_letter(path_byte(text, 0)) {
        return 0
    }
    return 2
}

/// 把分隔符折叠成一个 `\`、丢掉空段与结尾分隔符（根除外），输出不会比
/// 输入长。盘符与开头的根（1 个分隔符，或 UNC 的 2 个）原样保留。
fn normalize_path(text: String) -> String {
    let width = text.len()
    if width == 0 {
        return path_empty()
    }
    let block = path_reserve(width)
    let empty: *mut U8 = none
    if block == empty {
        return adopt(empty, 0)
    }
    var written = 0
    var last_is_separator = false
    var pos = 0
    let lead = root_prefix_len(text)
    if lead > 0 {
        path_put_byte(block, written, 92)
        written = written + 1
        last_is_separator = true
        if lead == 2 {
            path_put_byte(block, written, 92)
            written = written + 1
        }
        pos = lead
        while pos < width && is_separator(path_byte(text, pos)) {
            pos = pos + 1
        }
    } else if drive_prefix_len(text) > 0 {
        path_put_byte(block, written, path_byte(text, 0))
        written = written + 1
        path_put_byte(block, written, 58)
        written = written + 1
        pos = 2
        if pos < width && is_separator(path_byte(text, pos)) {
            path_put_byte(block, written, 92)
            written = written + 1
            last_is_separator = true
            pos = pos + 1
            while pos < width && is_separator(path_byte(text, pos)) {
                pos = pos + 1
            }
        }
    }
    var need_separator = false
    while pos < width {
        let value = path_byte(text, pos)
        if is_separator(value) {
            if written > 0 {
                need_separator = true
            }
            pos = pos + 1
        } else {
            if need_separator && !last_is_separator {
                path_put_byte(block, written, 92)
                written = written + 1
                last_is_separator = true
            }
            path_put_byte(block, written, value)
            written = written + 1
            last_is_separator = false
            need_separator = false
            pos = pos + 1
        }
    }
    return adopt(block, written)
}

/// 拼一个路径：`dir` 与 `name` 之间恰好一个 `\`。重复分隔符折叠、空段
/// 忽略、结尾分隔符去掉（根除外）；`dir` 为空时等于 `name`，`name` 为空时
/// 等于 `dir`（两边都不加分隔符）。`name` 自身是绝对路径时**替换** `dir`
/// （与 Python `ntpath.join` 一致）。结果一定是新的堆块，用 `free_string`
/// 释放。
///
/// 例：`join("C:\\a", "b.txt")` 是 `C:\a\b.txt`；
/// `join("a//b/", "/c")` 是 `a\b\c`；`join("a", "C:\\b")` 是 `C:\b`。
pub fn join(dir: String, name: String) -> String {
    let name_width = name.len()
    if name_width > 0 && is_absolute(name) {
        return normalize_path(name)
    }
    let dir_width = dir.len()
    if dir_width == 0 {
        return normalize_path(name)
    }
    if name_width == 0 {
        return normalize_path(dir)
    }
    let combined_width = dir_width + 1 + name_width
    let block = path_reserve(combined_width)
    let empty: *mut U8 = none
    if block == empty {
        return adopt(empty, 0)
    }
    memcpy(block, dir.cell(), dir_width)
    path_put_byte(block, dir_width, 92)
    let tail_slot: *mut U8 = unsafe {
        block + dir_width + 1
    }
    memcpy(tail_slot, name.cell(), name_width)
    let combined: String = adopt(block, combined_width)
    let normalized: String = normalize_path(combined)
    free(block)
    return normalized
}

/// 最后一个路径分量（目录项名）。分隔符结尾先去掉；空路径、只有根/盘符的
/// 路径（`\`、`/`、`C:\`、`C:`）返回空串。`C:a` 这种 drive-relative 取
/// `a`。结果一定是新的堆块，用 `free_string` 释放。
pub fn basename(path: String) -> String {
    let width = path.len()
    var end = width
    while end > 0 && is_separator(path_byte(path, end - 1)) {
        end = end - 1
    }
    if end == 0 {
        return path_empty()
    }
    let drive = drive_prefix_len(path)
    if end == drive {
        return path_empty()
    }
    var start = end
    while start > 0 && !is_separator(path_byte(path, start - 1)) {
        start = start - 1
    }
    if start < drive {
        start = drive
    }
    return path.slice(start, end)
}

/// 最后一个分隔符之前的部分。结尾分隔符先去掉，父目录自身的结尾分隔符也
/// 去掉（根除外）；没有目录分量时返回空串（**不发明 `"."`**，这样
/// `join(dirname(p), basename(p))` 能重新拼回 `p`）。`C:\a` 得 `C:\`，
/// `C:/a` 得 `C:/`（保留输入的写法），`C:` 与 `a` 得空串。结果一定是新的
/// 堆块，用 `free_string` 释放。
pub fn dirname(path: String) -> String {
    let width = path.len()
    if width == 0 {
        return path_empty()
    }
    var end = width
    while end > 0 && is_separator(path_byte(path, end - 1)) {
        end = end - 1
    }
    if end == 0 {
        return path.slice(0, root_prefix_len(path))
    }
    let drive = drive_prefix_len(path)
    if end == drive {
        if width > end {
            return path.slice(0, end + 1)
        }
        return path_empty()
    }
    var last = end - 1
    while last >= 0 && !is_separator(path_byte(path, last)) {
        last = last - 1
    }
    if last < 0 {
        return path_empty()
    }
    var parent_end = last
    while parent_end > 0 && is_separator(path_byte(path, parent_end - 1)) {
        parent_end = parent_end - 1
    }
    if parent_end == 0 {
        return path.slice(0, root_prefix_len(path))
    }
    if parent_end == drive {
        return path.slice(0, last + 1)
    }
    return path.slice(0, parent_end)
}

/// 最后一个路径分量的扩展名（**含点**）。没有目录分量时看路径本身；以下
/// 情况返回空串：没有点、点在分量开头（`.bashrc` 是整名，不是扩展名）、
/// 点在分量结尾（`a.` 的空后缀不算）。`a.tar.gz` 得 `.gz`。结果一定是新
/// 的堆块，用 `free_string` 释放。
pub fn extension(path: String) -> String {
    let width = path.len()
    var end = width
    while end > 0 && is_separator(path_byte(path, end - 1)) {
        end = end - 1
    }
    var start = end
    while start > 0 && !is_separator(path_byte(path, start - 1)) {
        start = start - 1
    }
    let drive = drive_prefix_len(path)
    if start < drive {
        start = drive
    }
    var dot = 0 - 1
    var scan = start
    while scan < end {
        if path_byte(path, scan) == 46 {
            dot = scan
        }
        scan = scan + 1
    }
    if dot < 0 {
        return path_empty()
    }
    if dot == start {
        return path_empty()
    }
    if dot == end - 1 {
        return path_empty()
    }
    return path.slice(dot, end)
}

/// `path` 是否带根（Windows 口径）：首字节是分隔符（`\x`、`/x`、
/// `\\server\share`）算绝对；`[A-Za-z]:` 后紧跟分隔符（`C:\x`、
/// `C:/x`）算绝对。`""`、`a`、`C:`、`C:a` 都不算。
pub fn is_absolute(path: String) -> Bool {
    let width = path.len()
    if width == 0 {
        return false
    }
    if is_separator(path_byte(path, 0)) {
        return true
    }
    let drive = drive_prefix_len(path)
    if drive == 0 {
        return false
    }
    if width == drive {
        return false
    }
    return is_separator(path_byte(path, drive))
}
