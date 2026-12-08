// `160_file_io_threshold_edges`: S4.5 —— `std.io.File` 池化大 IO 的边角语义。
//
// 159 验证正常路径；这里验证「池化路径不能把错误吃掉」：池化 EOF 必须返回
// `Ok(0)`、短读要如实报字节数、负数容量先于任何 IO 被拒绝、读模式句柄上的
// 写入（同步小写 / 池化大写）都必须落成 `Err(Write)`、越界 seek 落成
// `Err(Seek)`、空文件与空写入的返回值必须是 `Ok(0)`。
//
// 退出码：42 = 通过；11..30 定位失败断言；`?` 传播的错误码统一 100 - code。

use std.io.File as File
use std.io.IoError as IoError
use std.io.OpenMode as OpenMode
use std.io.SeekFrom as SeekFrom
use std.io.create_dir as create_dir
use std.io.exists as exists
use std.io.free_string as free_string
use std.io.join_path as join_path
use std.io.open as open_file
use std.io.read_file as read_file
use std.io.remove_dir as remove_dir
use std.io.remove_file as remove_file
use std.io.write_file as write_file
use std.memory.alloc_bytes as alloc_bytes
use std.memory.release_bytes as release_bytes
use std.result.Result as Result
use std.string.String.{concat, len}

const STATUS_OK: Int = 42
/// `std.io` 的池化阈值：容量达到它才走池，下面故意贴着它两侧各测一次。
const POOL_MIN_BYTES: Int = 65536
/// 一块 1 MiB 的读缓冲：同时用于「容量远大于文件」的池化短读。
const HUGE_READ: Int = 1048576
/// 每个边角文件的大小：2 × 64 KiB，写入与整块读都过阈值。
const FILE_BYTES: Int = 131072

fn base_dir() -> String {
    return "target/executable-examples/160-file-io-edges"
}

fn file_path(name: String) -> String {
    return join_path(base_dir(), name)
}

fn line() -> String {
    return "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
}

fn block() -> String {
    var text: String = ""
    var index: Int = 0
    while index < 16 {
        text = text.concat(line())
        index = index + 1
    }
    return text
}

fn chunk() -> String {
    var text: String = ""
    var index: Int = 0
    while index < 64 {
        text = text.concat(block())
        index = index + 1
    }
    return text
}

fn discard(path: String) {
    let ignored: Result[Void, IoError] = remove_file(path)
}

/// 把 `Result[Int, IoError]` 折成「0 = Ok，否则公共错误码」，方便和期望值比较。
fn code_of(outcome: Result[Int, IoError]) -> Int {
    return match outcome {
        Result.Ok(_) => 0,
        Result.Err(reason) => reason.code(),
    }
}

/// 读文件并只回答长度：失败是 -公共码，同时释放读到的字符串。
fn read_length(path: String) -> Int {
    let outcome: Result[String, IoError] = read_file(path)
    return match outcome {
        Result.Ok(text) => {
            let length: Int = text.len()
            let ignored: Int = free_string(text)
            return length
        },
        Result.Err(reason) => 0 - reason.code(),
    }
}

fn run() -> Result[Int, IoError] {
    let ignored_target = create_dir("target")
    let ignored_examples = create_dir("target/executable-examples")
    let ignored_base = create_dir(base_dir())
    discard(file_path("absent.bin"))
    discard(file_path("empty.bin"))
    discard(file_path("payload.bin"))
    discard(file_path("written.bin"))

    // 1. 打开不存在的文件：Err(Open)，码 1。
    let missing: Result[File, IoError] = open_file(file_path("absent.bin"), OpenMode.Read)
    let missing_code: Int = match missing {
        Result.Ok(_) => 0,
        Result.Err(reason) => reason.code(),
    }
    if missing_code != 1 {
        return Result.Ok(11)
    }

    // 2. 空写入与空文件：`Ok(0)`，且读回确实是 0 字节（池化 EOF 只对非空
    //    文件走池，这里先固定空文件本身的语义）。
    let empty_write: Result[Int, IoError] = write_file(file_path("empty.bin"), "")
    if code_of(empty_write) != 0 {
        return Result.Ok(12)
    }
    let empty_bytes: Int = match empty_write {
        Result.Ok(bytes) => bytes,
        Result.Err(_) => POOL_MIN_BYTES,
    }
    if empty_bytes != 0 {
        return Result.Ok(13)
    }
    if read_length(file_path("empty.bin")) != 0 {
        return Result.Ok(14)
    }

    // 3. 种一个 128 KiB 文件，后面所有池化读都读它。
    let payload: String = chunk().concat(chunk())
    let seeded: Int = write_file(file_path("payload.bin"), payload)?
    let ignored_payload = free_string(payload)
    if seeded != FILE_BYTES {
        return Result.Ok(15)
    }
    if read_length(file_path("payload.bin")) != FILE_BYTES {
        return Result.Ok(16)
    }

    // 4. 池化短读：容量 1 MiB 远大于 128 KiB 文件，必须只答真实字节数。
    let buffer: *mut U8 = alloc_bytes(HUGE_READ)
    let reader: File = open_file(file_path("payload.bin"), OpenMode.Read)?
    let whole: Int = reader.read(buffer, HUGE_READ)?
    if whole != FILE_BYTES {
        return Result.Ok(17)
    }
    // 再读一次就是池化 EOF：Ok(0)，且可以重复读。
    let eof_once: Int = reader.read(buffer, HUGE_READ)?
    if eof_once != 0 {
        return Result.Ok(18)
    }
    let eof_twice: Int = reader.read(buffer, HUGE_READ)?
    if eof_twice != 0 {
        return Result.Ok(19)
    }
    // 5. 负数容量：在碰 FILE* 之前就被拒绝（码 2），句柄位置不动。
    let negative: Result[Int, IoError] = reader.read(buffer, 0 - 1)
    if code_of(negative) != 2 {
        return Result.Ok(20)
    }
    // 6. 零容量：同步路径，Ok(0)，位置不动。
    let zero: Int = reader.read(buffer, 0)?
    if zero != 0 {
        return Result.Ok(21)
    }
    // 7. 恰好阈值：池化读走 64 KiB（先回到文件头，上面已经读到 EOF）。
    let back_start: Int = reader.seek(0, SeekFrom.Start)?
    if back_start != 0 {
        return Result.Ok(22)
    }
    let exact: Int = reader.read(buffer, POOL_MIN_BYTES)?
    if exact != POOL_MIN_BYTES {
        return Result.Ok(23)
    }
    let cursor: Int = reader.seek(0, SeekFrom.Current)?
    if cursor != POOL_MIN_BYTES {
        return Result.Ok(24)
    }
    // 8. 越界 seek 与池化 EOF：seek 到文件尾之外仍成功，池化读答 Ok(0)。
    let far: Int = reader.seek(1000000, SeekFrom.Start)?
    if far != 1000000 {
        return Result.Ok(25)
    }
    let past_end: Int = reader.read(buffer, HUGE_READ)?
    if past_end != 0 {
        return Result.Ok(26)
    }
    // 9. 起点之前的 seek：Err(Seek)，码 4。
    let before: Result[Int, IoError] = reader.seek(0 - 1, SeekFrom.Start)
    if code_of(before) != 4 {
        return Result.Ok(27)
    }
    // 10. 读模式句柄上的写入：同步小写与池化大写都在 fwrite 短写上落成
    //     Err(Write)，码 3；池化路径不能把失败吞成「写成功」。
    let small_write: Result[Int, IoError] = reader.write("x")
    if code_of(small_write) != 3 {
        return Result.Ok(28)
    }
    // 显式关闭（不能省）：这一处要断言 `close` 自己的状态（读句柄关闭应为
    // `Ok(0)`），而析构会丢弃返回值，所以由测试显式调用并检查。
    let close_code: Int = match reader.close() {
        Result.Ok(_) => 0,
        Result.Err(reason) => reason.code(),
    }
    if close_code != 0 {
        return Result.Ok(29)
    }

    // 11. 池化大写在只读句柄上失败：另开一个干净句柄，避免错误标记影响上面。
    let readonly: File = open_file(file_path("payload.bin"), OpenMode.Read)?
    let big_piece: String = chunk()
    let big_write: Result[Int, IoError] = readonly.write(big_piece)
    if code_of(big_write) != 3 {
        return Result.Ok(30)
    }
    // 显式关闭（不能省）：后面收尾要删除 `payload.bin`，Windows 上句柄未
    // 关时删除会共享冲突；这里提前释放，不等 `run` 返回。
    let ignored_readonly = readonly.close()?

    // 12. 空 String 的 File.write：Ok(0)，close 后文件 0 字节。
    let writer: File = open_file(file_path("written.bin"), OpenMode.Write)?
    let nothing: Int = writer.write("")?
    if nothing != 0 {
        return Result.Ok(31)
    }
    // 显式关闭（不能省）：紧接着要重新打开同一路径读长度，写句柄必须先
    // 刷盘并关闭。
    let ignored_writer = writer.close()?
    if read_length(file_path("written.bin")) != 0 {
        return Result.Ok(32)
    }
    let ignored_released = release_bytes(buffer)

    // 收尾：清掉临时文件与目录。
    discard(file_path("empty.bin"))
    discard(file_path("payload.bin"))
    discard(file_path("written.bin"))
    let gone: Bool = exists(file_path("payload.bin")) == false
    if gone == false {
        return Result.Ok(33)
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
