// `189_file_drop_releases_handle`: `File` 的析构必须真的关掉句柄，而不只是刷盘。
//
// 判别力在 Windows：`_wremove` 对仍有未 `fclose` 句柄的文件返回共享冲突（CRT
// 的 `fopen` 不带 FILE_SHARE_DELETE），所以“函数返回后立刻能删掉这个路径”就是
// “句柄已关”的硬证据。POSIX 删除打开中的文件会成功，这条检查在 Linux 上不会
// 失败——它测的是 Windows 的句柄生命周期，不是跨平台语义。
//
// 流程：写 3 字节后不 `close` → 函数出口析构 → 删文件必须成功 → 重新写一轮
// 同样不 `close` → 读回 3 字节（上一轮也刷盘了）→ 再删一次必须成功。
//
// 退出码：42 = 通过；11..16 定位失败断言；`?` 传播的错误码统一 100 - code。

use std.io.File as File
use std.io.IoError as IoError
use std.io.OpenMode as OpenMode
use std.io.create_dir as create_dir
use std.io.exists as exists
use std.io.free_string as free_string
use std.io.join_path as join_path
use std.io.open as open_file
use std.io.read_file as read_file
use std.io.remove_dir as remove_dir
use std.io.remove_file as remove_file
use std.result.Result as Result
use std.string.String.len

const STATUS_OK: Int = 42

fn base_dir() -> String {
    return "target/executable-examples/189-file-drop-release"
}

fn file_path(name: String) -> String {
    return join_path(base_dir(), name)
}

fn discard(path: String) {
    let ignored: Result[Void, IoError] = remove_file(path)
}

/// 把 `Result[Void, IoError]` 折成「0 = Ok，否则负数错误码」：成功臂的载荷是
/// `Void`，不取值只认变体。
fn void_status(result: Result[Void, IoError]) -> Int {
    return match result {
        Result.Ok(_) => 0,
        Result.Err(reason) => 0 - reason.code(),
    }
}

/// 写几个字节后返回：不写 `close`，句柄在函数出口随 `File` 的析构关闭。
fn stage(path: String, text: String) -> Result[Int, IoError] {
    let file: File = open_file(path, OpenMode.Write)?
    let written: Int = file.write(text)?
    return Result.Ok(written)
}

fn read_length(path: String) -> Result[Int, IoError] {
    let loaded: String = read_file(path)?
    let length: Int = loaded.len()
    let ignored: Int = free_string(loaded)
    return Result.Ok(length)
}

fn run() -> Result[Int, IoError] {
    let ignored_target = create_dir("target")
    let ignored_examples = create_dir("target/executable-examples")
    let ignored_base = create_dir(base_dir())
    discard(file_path("handle.bin"))

    let staged: Int = stage(file_path("handle.bin"), "abc")?
    if staged != 3 {
        return Result.Ok(11)
    }
    // 1) 句柄已随 `stage` 返回析构：Windows 上“忘记关闭”会让这一步是
    //    Err(IoError.Remove)（共享冲突），不是 Ok。
    let removed: Int = void_status(remove_file(file_path("handle.bin")))
    if removed != 0 {
        return Result.Ok(12)
    }
    if exists(file_path("handle.bin")) {
        return Result.Ok(13)
    }
    // 2) 已删掉的路径重新写：第一轮的句柄确实放掉了，`open` 不是复用坏句柄。
    let restaged: Int = stage(file_path("handle.bin"), "xyz")?
    if restaged != 3 {
        return Result.Ok(14)
    }
    // 3) 第二轮也不 `close`：读回 3 字节说明析构把内容刷盘了。
    let reread: Int = read_length(file_path("handle.bin"))?
    if reread != 3 {
        return Result.Ok(15)
    }
    // 4) 第二次删除：第二轮的句柄同样已随作用域释放。
    let removed_again: Int = void_status(remove_file(file_path("handle.bin")))
    if removed_again != 0 {
        return Result.Ok(16)
    }
    if exists(file_path("handle.bin")) {
        return Result.Ok(17)
    }
    let ignored_removed = remove_dir(base_dir())
    return Result.Ok(STATUS_OK)
}

fn main() -> Int {
    let outcome: Result[Int, IoError] = run()
    return match outcome {
        Result.Ok(code) => code,
        Result.Err(reason) => 100 - reason.code(),
    }
}
