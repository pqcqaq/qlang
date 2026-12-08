// Layer-three regression for Windows long paths (`MAX_PATH`).
//
// `_wfopen` / `_wremove` / `_waccess` / `_wmkdir` take the CRT path, whose
// fixed buffer is 260 characters unless the caller passes an extended-length
// path (`\\?\...`). A longer path used to fail with ENOENT even when the file
// was reachable, which broke `qlf --out <deep path>`: the corpus diff showed
// 26 such errors while the Rust oracle, whose `std::fs` extends paths itself,
// passed. The fix is `std.io`'s `w_path`: an absolute path of at least 240
// bytes is handed to the wide entry points with the `\\?\` prefix (a UNC path
// gets `\\?\UNC\`), and every shorter or relative path is converted exactly
// as before.
//
// This file pins the public face on a 274-byte absolute path: write, read,
// exists, remove, and a short path in the same directory as the "no behaviour
// change" control. A second 274-byte path spells the separators as `/` to pin
// the normalization the prefix needs. It lives next to `smoke.ql` so a plain
// `ql test stdlib` runs it; the cases are written as sums so the exit code
// names the first failing step.
use std.io.IoError as IoError
use std.io.create_dir as create_dir
use std.io.exists as exists
use std.io.free_string as free_string
use std.io.read_file as read_file
use std.io.remove_file as remove_file
use std.io.write_file as write_file
use std.option.unwrap_or as unwrap_or
use std.result.Result as Result
use std.string.String.{len, byte_at}

/// Fixed absolute scratch directory: `F:\qlang\target` is the build tree, so
/// the fixture is outside the repository. `create_dir` does not create parents,
/// which is why this is one level below an existing directory.
fn base_dir() -> String {
    return "F:\\qlang\\target\\longpath-test"
}

/// The `w_path` "unchanged" control: short, absolute, same directory.
fn short_path() -> String {
    return "F:\\qlang\\target\\longpath-test\\short.txt"
}

/// 274 bytes: the 29-byte base, one separator, and a 244-byte file name
/// (240 filler bytes plus `.txt`). The name stays under the 255-byte component
/// limit, so the only limit under test is `MAX_PATH` (260).
fn long_path() -> String {
    return "F:\\qlang\\target\\longpath-test\\aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.txt"
}

/// 274 bytes, the same length as `long_path`, but with `/` separators: the
/// `\\?\` form turns off separator translation, so `w_path` rewrites every `/`
/// to `\\` in the block it just converted. Without that rewrite this path would
/// go from working (it is under the old 260 limit only when short, and long
/// enough here to be extended) to invalid, which is exactly the regression the
/// rewrite prevents.
fn slash_path() -> String {
    return "F:/qlang/target/longpath-test/cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc.txt"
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
fn int_status(result: Result[Int, IoError]) -> Int {
    return match result {
        Result.Ok(inner) => inner,
        Result.Err(reason) => 0 - reason.code(),
    }
}

fn void_status(result: Result[Void, IoError]) -> Int {
    return match result {
        Result.Ok(unit) => 0,
        Result.Err(reason) => 0 - reason.code(),
    }
}

/// 成功后读回的 `String` 由测试自己释放（没有 Drop）：内容不符 1，
/// `free_string` 拒绝 2。
fn text_status(result: Result[String, IoError], expected: String) -> Int {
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
    let created: Result[Void, IoError] = create_dir(base)
    let status: Int = void_status(created)
    if status != 0 {
        return 0 - status
    }
    return check_bool(exists(base), true)
}

/// 阈值内的绝对路径必须与修复前逐字节一致：写、读回、删除都走原路径。
fn short_status() -> Int {
    let path: String = short_path()
    let wrote: Int = int_status(write_file(path, payload_text()))
    let present: Bool = exists(path)
    let read_back: Int = text_status(read_file(path), payload_text())
    let removed: Int = void_status(remove_file(path))
    return check_int(wrote, 17) + check_bool(present, true) + check_int(read_back, 0) + check_int(removed, 0)
}

/// 274 字节的绝对路径：修复前 `write_file` 就失败，修复后整条链路都能走。
fn long_status() -> Int {
    let path: String = long_path()
    let long_enough: Bool = path.len() > 270
    let starts_with_drive: Int = unwrap_or(path.byte_at(0), 0 - 1)
    let wrote: Int = int_status(write_file(path, payload_text()))
    let present: Bool = exists(path)
    let read_back: Int = text_status(read_file(path), payload_text())
    let removed: Int = void_status(remove_file(path))
    let gone: Bool = exists(path)
    var status: Int = check_bool(long_enough, true)
    status = status + check_int(starts_with_drive, 70)
    status = status + check_int(wrote, 17)
    status = status + check_bool(present, true)
    status = status + check_int(read_back, 0)
    status = status + check_int(removed, 0)
    status = status + check_bool(gone, false)
    return status
}

/// `long_status` 的 `/` 分隔符版本：前缀生效后分隔符被归一化，整条链路可走。
fn slash_status() -> Int {
    let path: String = slash_path()
    let long_enough: Bool = path.len() > 270
    let separator_at: Int = unwrap_or(path.byte_at(2), 0 - 1)
    let wrote: Int = int_status(write_file(path, payload_text()))
    let present: Bool = exists(path)
    let read_back: Int = text_status(read_file(path), payload_text())
    let removed: Int = void_status(remove_file(path))
    let gone: Bool = exists(path)
    var status: Int = check_bool(long_enough, true)
    status = status + check_int(separator_at, 47)
    status = status + check_int(wrote, 17)
    status = status + check_bool(present, true)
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
