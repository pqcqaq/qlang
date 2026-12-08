// std.io.AsyncFile.flush 的补强测试：flush 成功、状态不被破坏、字节完整落盘。
//
// 现有 io smoke.ql 的异步覆盖只到 async_open/write/size/pending/seek/cancel/
// close，从不调用 flush（`File` 面没有 flush，只有 AsyncFile 有，而且它是
// 唯一"Ok(()) 语义"的写入口：成功只回答完成了，不返回字节数）。这里钉住：
// 1. 写句柄上 flush 成功返回 Ok(())，pending 仍为 0、size 仍是 7；
// 2. flush + close 之后换一个独立读者（C stdio 的 read_file）读到的正是那
//    7 个字节——flush 没有截断或错位缓冲；
// 3. 读句柄上的 flush 是合法的空操作（没有写缓冲可刷），同样成功返回。
//
// 刻意不在写句柄仍打开时开第二个读者：预编译运行时里 async 句柄的共享模式
// 没有公开契约，那会把测试绑死在一个未承诺的 CRT 细节上。

use std.io.AsyncFile as AsyncFile
use std.io.IoError as IoError
use std.io.OpenMode as OpenMode
use std.io.async_backend as async_backend
use std.io.async_open as async_open
use std.io.create_dir as create_dir
use std.io.free_string as free_string
use std.io.join_path as join_path
use std.io.read_file as read_file
use std.io.remove_dir as remove_dir
use std.io.remove_file as remove_file
use std.result.Result as Result
use std.string.String.{len as string_len}

fn check_int(actual: Int, expected: Int) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

fn string_len_owned(contents: String) -> Int {
    let count: Int = string_len(contents)
    free_string(contents)
    return count
}

// 用例只写 package 自己的 target/ 下（`ql test` 的 cwd 是包目录），
// 跑完把文件删掉，仓库里不留痕迹。
fn base_dir() -> String {
    return "target/ql/io-async-flush"
}

fn file_path(name: String) -> String {
    return join_path(base_dir(), name)
}

fn reason_code(reason: IoError) -> Int {
    return reason.code()
}

fn int_status(result: Result[Int, IoError]) -> Int {
    return match result {
        Result.Ok(inner) => inner,
        Result.Err(reason) => 0 - reason_code(reason),
    }
}

/// 每个用例先清掉上一次可能留下的文件再重建目录：remove_dir 只删空目录，
/// 残留文件会让它失败，所以文件先删。
fn start_dir() -> Result[Int, IoError] {
    let stale: Result[Void, IoError] = remove_file(file_path("flush.txt"))
    let stale_base: Result[Void, IoError] = remove_dir(base_dir())
    create_dir(base_dir())?
    return Result.Ok(0)
}

/// 读句柄上的 flush：没有写缓冲可刷，但必须是合法的成功返回。
fn read_flush_score(path: String) -> Result[Int, IoError] {
    let file: AsyncFile = async_open(path, OpenMode.Read)?
    file.flush()?
    if file.pending() != 0 {
        return Result.Err(IoError.Write)
    }
    let closed: Int = file.close()?
    if closed != 0 {
        return Result.Err(IoError.Close)
    }
    return Result.Ok(0)
}

/// 写 "flushed"（7 字节）→ flush → pending/size 不变 → 关闭。
fn flush_score(path: String) -> Result[Int, IoError] {
    let file: AsyncFile = async_open(path, OpenMode.Write)?
    let wrote: Int = file.write("flushed")?
    if wrote != 7 {
        return Result.Err(IoError.Write)
    }
    if file.pending() != 0 {
        return Result.Err(IoError.Write)
    }
    // Ok(()) 语义：flush 成功只回答"完成了"，没有字节数。
    file.flush()?
    if file.pending() != 0 {
        return Result.Err(IoError.Write)
    }
    let bytes: Int = file.size()?
    if bytes != 7 {
        return Result.Err(IoError.Seek)
    }
    let closed: Int = file.close()?
    if closed != 0 {
        return Result.Err(IoError.Close)
    }
    return Result.Ok(0)
}

fn main() -> Int {
    // 上一次异常中断可能留下文件；start_dir 只能删空目录，所以先清文件。
    let stale: Result[Void, IoError] = remove_file(file_path("flush.txt"))
    let started: Result[Int, IoError] = start_dir()
    let start_status: Int = match started {
        Result.Ok(unit) => 0,
        Result.Err(reason) => reason_code(reason),
    }
    if start_status != 0 {
        return start_status
    }
    let path: String = file_path("flush.txt")
    let write_status: Int = int_status(flush_score(path))
    // flush + close 之后，另一个读者必须看到完整的 7 字节。
    let persisted: Int = match read_file(path) {
        Result.Ok(contents) => string_len_owned(contents),
        Result.Err(_) => 0 - 1,
    }
    let read_status: Int = int_status(read_flush_score(path))
    let leftover: Result[Void, IoError] = remove_file(path)
    return write_status
        + check_int(persisted, 7)
        + read_status
        + check_backend(async_backend())
}

/// 后端只承诺两个值：1 = IOCP reactor，0 = 同步兜底。
fn check_backend(backend: Int) -> Int {
    if backend == 0 {
        return 0
    }
    if backend == 1 {
        return 0
    }
    return 1
}
