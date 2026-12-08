// `188_file_scope_drop_flush`: `std.io.File` 在作用域出口自动关闭——调用点
// 不写 `close`，写进去的字节也必须完整落盘。
//
// `write` 只把字节交给 C `stdio`：10000 字节按 4096 的缓冲块推进，前 8192
// 已经过过缓冲（交给内核），剩 1808 字节还停在用户态——10000 不是 4096 的
// 整数倍，这就是旧文档里“忘 close 只读回 8192”那个数。`write_without_close`
// 写完直接返回，让
// `File` 的 `impl Drop` 在函数出口跑 `release_record`（`fclose`：先刷缓冲再
// 关句柄）；随后在另一个函数里重新 `open` 同一路径 `read_file`，长度必须正好
// 10000——短了就是“析构没有 flush/close”。
//
// 退出码：42 = 通过；11..15 定位失败断言；`?` 传播的错误码统一 100 - code。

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
use std.string.String.{concat, len}

const STATUS_OK: Int = 42
/// 64 字节一行 × 156 行 = 9984，再补 16 字节 = 10000：刻意不是 4096 的倍数。
const PAYLOAD: Int = 10000
const LINES: Int = 156

fn base_dir() -> String {
    return "target/executable-examples/188-file-scope-drop"
}

fn file_path(name: String) -> String {
    return join_path(base_dir(), name)
}

fn line() -> String {
    return "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
}

/// 10000 字节的确定性内容。
fn payload() -> String {
    var text: String = ""
    var index: Int = 0
    while index < LINES {
        text = text.concat(line())
        index = index + 1
    }
    return text.concat("0123456789abcdef")
}

fn discard(path: String) {
    let ignored: Result[Void, IoError] = remove_file(path)
}

/// 写完直接返回：不写 `close`，句柄与缓冲由函数出口的析构处理。
fn write_without_close() -> Result[Int, IoError] {
    let file: File = open_file(file_path("payload.bin"), OpenMode.Write)?
    let content: String = payload()
    let written: Int = file.write(content)?
    let ignored: Int = free_string(content)
    return Result.Ok(written)
}

/// 重新打开同一路径读回：这是“析构真的 flush 并关掉了”的证据。
fn read_back() -> Result[Int, IoError] {
    let loaded: String = read_file(file_path("payload.bin"))?
    let length: Int = loaded.len()
    let ignored: Int = free_string(loaded)
    return Result.Ok(length)
}

fn run() -> Result[Int, IoError] {
    let ignored_target = create_dir("target")
    let ignored_examples = create_dir("target/executable-examples")
    let ignored_base = create_dir(base_dir())
    discard(file_path("payload.bin"))

    let written: Int = write_without_close()?
    if written != PAYLOAD {
        return Result.Ok(11)
    }
    // 句柄已在 `write_without_close` 返回时析构；缓冲里剩的 1808 字节必须已刷盘。
    let length: Int = read_back()?
    if length != PAYLOAD {
        return Result.Ok(12)
    }
    // 再来一轮：确认第一轮析构后路径可复用，不是“第一次碰巧读完”。
    let written_again: Int = write_without_close()?
    if written_again != PAYLOAD {
        return Result.Ok(13)
    }
    let length_again: Int = read_back()?
    if length_again != PAYLOAD {
        return Result.Ok(14)
    }
    discard(file_path("payload.bin"))
    if exists(file_path("payload.bin")) {
        return Result.Ok(15)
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
