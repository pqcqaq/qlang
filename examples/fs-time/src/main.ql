// `examples.fs-time`: 一次真实的“写文件 → 读回 → 计时 → 清理”，全部走
// `std.fs` 与 `std.time` 的 CRT 直映射 API，没有额外封装。
//
// 退出码就是全部结果通道：成功返回 42；每一步失败各有一个独立编号，
// 于是从 `$LASTEXITCODE` 一个数就能定位失败位置。运行时的工作目录是
// 本示例包目录，`target/` 在任何层都被 .gitignore 忽略，临时文件不会
// 进入版本树。

use std.fs.FsError as FsError
use std.fs.append_file as append_file
use std.fs.create_dir as create_dir
use std.fs.exists as exists
use std.fs.free_string as free_string
use std.fs.is_file as is_file
use std.fs.read_file as read_file
use std.fs.remove_dir as remove_dir
use std.fs.remove_file as remove_file
use std.fs.size as size
use std.fs.write_file as write_file
use std.result.Result as Result
use std.string.String.{concat, len}
use std.time.monotonic_ms as monotonic_ms
use std.time.sleep_ms as sleep_ms
use std.time.wall_seconds as wall_seconds

/// 临时文件落在示例包目录下（相对路径），不碰仓库外任何路径。
fn base_dir() -> String {
    return "target/fs-time"
}

fn file_path(name: String) -> String {
    return base_dir().concat("/").concat(name)
}

/// 负载 16 字节：两行 ASCII，便于和 `size` 的结果对上。
fn payload() -> String {
    return "fs-time\nexit 42\n"
}

/// 一次完整的读写 + 计时；成功返回 42，失败返回该步编号。
fn run_report() -> Result[Int, FsError] {
    let ignore_parent = create_dir("target")
    let ignore_base = create_dir(base_dir())
    let path = file_path("probe.txt")
    let ignore_stale = remove_file(path)

    let written: Int = write_file(path, payload())?
    if written != payload().len() {
        return Result.Ok(11)
    }
    let measured: Int = size(path)?
    if measured != payload().len() {
        return Result.Ok(12)
    }
    if exists(path) == false {
        return Result.Ok(13)
    }
    if is_file(path) == false {
        return Result.Ok(14)
    }

    let read: String = read_file(path)?
    let same = read == payload()
    let released: Int = free_string(read)
    if released != 0 {
        return Result.Ok(15)
    }
    if same == false {
        return Result.Ok(16)
    }

    let appended: Int = append_file(path, "!")?
    if appended != 1 {
        return Result.Ok(17)
    }
    let grown: Int = size(path)?
    if grown != measured + 1 {
        return Result.Ok(18)
    }

    // 计时：墙钟秒必须像 Unix 时间，单调毫秒必须像毫秒。
    let wall: Int = wall_seconds()
    if wall < 1700000000 {
        return Result.Ok(19)
    }
    let started: Int = monotonic_ms()
    sleep_ms(40)
    let elapsed: Int = monotonic_ms() - started
    if elapsed < 30 {
        return Result.Ok(20)
    }
    if elapsed > 5000 {
        return Result.Ok(21)
    }

    let ignore_file = remove_file(path)?
    let ignore_dir = remove_dir(base_dir())?
    if exists(path) {
        return Result.Ok(22)
    }
    return Result.Ok(42)
}

fn main() -> Int {
    let report = run_report()
    return match report {
        Result.Ok(code) => code,
        // 失败统一落到 90..99：公共码 1..10 反着减，和成功码 42 分得开。
        Result.Err(reason) => 100 - reason.code(),
    }
}
