// Windows 长路径（`MAX_PATH`）的第三层回归测试。
//
// `_wfopen` / `_wremove` / `_wmkdir` / `GetFileAttributesW` 走的 CRT/Win32
// 路径有 260 字符的固定缓冲区，除非调用方传扩展长度路径（`\\?\...`）。
// 更长的路径以前会报“不存在”，即使文件其实可达：`qlf --out <深层路径>`
// 因此失败（全语料差分的 26 个 error），而 Rust oracle 的 `std::fs` 自己
// 会扩展路径所以通过。修复是 `std.fs` 的 `w_path`：绝对且长度 >= 240 字节
// 的路径加 `\\?\` 前缀（UNC 路径加 `\\?\UNC\`），更短或相对路径一个字节
// 都不动。
//
// 本文件在 274 字节的绝对路径上钉住公开面：write/exists/is_file/size/
// read/remove，外加同目录的短路径作为“行为未变”的对照。放在 `tests/` 下
// 所以 `ql test stdlib` 会跑到；用例写成求和，退出码定位第一个失败步骤。
use std.fs.FsError as FsError
use std.fs.create_dir as create_dir
use std.fs.exists as exists
use std.fs.free_string as free_string
use std.fs.is_absolute as is_absolute
use std.fs.is_file as is_file
use std.fs.read_file as read_file
use std.fs.remove_file as remove_file
use std.fs.size as size
use std.fs.write_file as write_file
use std.result.Result as Result
use std.string.String.{len}

/// 固定的绝对测试目录：`F:\qlang\target` 是构建树，测试夹具在仓库之外。
/// `create_dir` 不建父目录，所以这里只比已有目录低一层。
fn base_dir() -> String {
    return "F:\\qlang\\target\\longpath-test"
}

/// `w_path` 的“原样”对照：短、绝对、同一目录。
fn short_path() -> String {
    return "F:\\qlang\\target\\longpath-test\\short-fs.txt"
}

/// 274 字节：29 字节基 + 1 个分隔符 + 244 字节文件名（240 个填充字节
/// 加 `.txt`）。文件名远低于 255 字节的组件上限，所以唯一的限制就是
/// `MAX_PATH`（260）。
fn long_path() -> String {
    return "F:\\qlang\\target\\longpath-test\\bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb.txt"
}

/// 274 字节，和 `long_path` 等长，但分隔符是 `/`：`\\?\` 形式不做分隔符
/// 翻译，所以 `w_path` 会在刚转好的那块内存里把 `/` 全部换成分隔符反斜杠。
/// 没有这一步，这段路径会从可用变成非法路径。
fn slash_path() -> String {
    return "F:/qlang/target/longpath-test/dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd.txt"
}

fn payload_text() -> String {
    return "long-path-payload"
}

fn check_int(actual: Int, expected: Int) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

fn check_bool(actual: Bool, expected: Bool) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

/// 成功时 0，失败时 0 - 该步的公共码。用例之间靠这个数字定位是哪一步。
fn void_status(result: Result[Void, FsError]) -> Int {
    return match result {
        Result.Ok(unit) => 0,
        Result.Err(reason) => 0 - reason.code(),
    }
}

fn int_status(result: Result[Int, FsError]) -> Int {
    return match result {
        Result.Ok(inner) => inner,
        Result.Err(reason) => 0 - reason.code(),
    }
}

/// 成功后读回的 `String` 由测试自己释放（没有 Drop）：内容不符 1，
/// `free_string` 拒绝 2。
fn text_status(result: Result[String, FsError], expected: String) -> Int {
    return match result {
        Result.Ok(text) => text_is(text, expected),
        Result.Err(reason) => 0 - reason.code(),
    }
}

fn text_is(text: String, expected: String) -> Int {
    var same = 0
    if text == expected {
        same = 1
    }
    let released = free_string(text)
    if released != 0 {
        return 2
    }
    if same == 1 {
        return 0
    }
    return 1
}

/// 目录已存在不算失败（`create_dir` 对已存在目录报 Err），只以 `exists`
/// 作为断言；父目录 `F:\qlang\target` 由构建树提供。
fn ensure_base() -> Int {
    let base: String = base_dir()
    if exists(base) {
        return 0
    }
    let created: Result[Void, FsError] = create_dir(base)
    let status: Int = void_status(created)
    if status != 0 {
        return 0 - status
    }
    return check_bool(exists(base), true)
}

/// 阈值内的绝对路径必须与修复前逐字节一致。
fn short_status() -> Int {
    let path: String = short_path()
    let wrote: Int = int_status(write_file(path, payload_text()))
    let present: Bool = exists(path)
    let regular: Bool = is_file(path)
    let measured: Int = int_status(size(path))
    let read_back: Int = text_status(read_file(path), payload_text())
    let removed: Int = void_status(remove_file(path))
    return check_int(wrote, 17)
        + check_bool(present, true)
        + check_bool(regular, true)
        + check_int(measured, 17)
        + check_int(read_back, 0)
        + check_int(removed, 0)
}

/// 274 字节的绝对路径：修复前第一步就失败，修复后整条链路都能走。
fn long_status() -> Int {
    let path: String = long_path()
    let long_enough: Bool = path.len() > 270
    let wrote: Int = int_status(write_file(path, payload_text()))
    let present: Bool = exists(path)
    let regular: Bool = is_file(path)
    let measured: Int = int_status(size(path))
    let read_back: Int = text_status(read_file(path), payload_text())
    let removed: Int = void_status(remove_file(path))
    let gone: Bool = exists(path)
    var status: Int = check_bool(long_enough, true)
    status = status + check_int(wrote, 17)
    status = status + check_bool(present, true)
    status = status + check_bool(regular, true)
    status = status + check_int(measured, 17)
    status = status + check_int(read_back, 0)
    status = status + check_int(removed, 0)
    status = status + check_bool(gone, false)
    return status
}

/// `long_status` 的 `/` 分隔符版本：前缀生效后分隔符被归一化，整条链路可走。
fn slash_status() -> Int {
    let path: String = slash_path()
    let long_enough: Bool = path.len() > 270
    let absolute: Bool = is_absolute(path)
    let wrote: Int = int_status(write_file(path, payload_text()))
    let present: Bool = exists(path)
    let regular: Bool = is_file(path)
    let measured: Int = int_status(size(path))
    let read_back: Int = text_status(read_file(path), payload_text())
    let removed: Int = void_status(remove_file(path))
    let gone: Bool = exists(path)
    var status: Int = check_bool(long_enough, true)
    status = status + check_bool(absolute, true)
    status = status + check_int(wrote, 17)
    status = status + check_bool(present, true)
    status = status + check_bool(regular, true)
    status = status + check_int(measured, 17)
    status = status + check_int(read_back, 0)
    status = status + check_int(removed, 0)
    status = status + check_bool(gone, false)
    return status
}

fn main() -> Int {
    let base: Int = ensure_base()
    if base != 0 {
        return base
    }
    return short_status() + long_status() + slash_status()
}
