use std.fs.FsError as FsError
use std.fs.append_file as append_file
use std.fs.basename as basename
use std.fs.create_dir as create_dir
use std.fs.dirname as dirname
use std.fs.exists as exists
use std.fs.extension as extension
use std.fs.free_string as free_string
use std.fs.is_absolute as is_absolute
use std.fs.is_dir as is_dir
use std.fs.is_file as is_file
use std.fs.join as join
use std.fs.read_file as read_file
use std.fs.remove_dir as remove_dir
use std.fs.remove_file as remove_file
use std.fs.rename as rename
use std.fs.size as size
use std.fs.write_file as write_file
use std.result.Result as Result
use std.string.String.{concat, len}

// 所有用例都写在相对于**测试进程工作目录**的 `target/stdfs/tmp` 下：ql test
// 把测试二进制的工作目录设成包目录，`target/` 在任何层都被 .gitignore 忽略，
// 于是真实文件读写既落在仓库内，又不会留在版本树里。
fn base_dir() -> String {
    return "target/stdfs/tmp"
}

fn text_path(name: String) -> String {
    return base_dir().concat("/").concat(name)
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

fn sum_statuses[N](statuses: [Int; N]) -> Int {
    var total = 0
    for status in statuses {
        total = total + status
    }
    return total
}

fn reason_code(reason: FsError) -> Int {
    return reason.code()
}

/// 公共码表：变体数值是对外承诺（退出码/日志/跨语言），每个都钉字面值。
fn code_status() -> Int {
    // 变体构造表达式不能直接当方法接收者（LLVM 后端限制），先绑到局部变量。
    let open = FsError.Open
    let read = FsError.Read
    let write = FsError.Write
    let seek = FsError.Seek
    let close = FsError.Close
    let remove = FsError.Remove
    let rename = FsError.Rename
    let create_dir = FsError.CreateDir
    let remove_dir = FsError.RemoveDir
    let alloc = FsError.Alloc
    return check_int(open.code(), 1)
        + check_int(read.code(), 2)
        + check_int(write.code(), 3)
        + check_int(seek.code(), 4)
        + check_int(close.code(), 5)
        + check_int(remove.code(), 6)
        + check_int(rename.code(), 7)
        + check_int(create_dir.code(), 8)
        + check_int(remove_dir.code(), 9)
        + check_int(alloc.code(), 10)
}

/// 成功时 0，失败时 0 - 该步的公共码。用例之间靠这个数字定位是哪一步。
fn void_status(result: Result[Void, FsError]) -> Int {
    return match result {
        Result.Ok(unit) => 0,
        Result.Err(reason) => 0 - reason_code(reason),
    }
}

fn int_status(result: Result[Int, FsError]) -> Int {
    return match result {
        Result.Ok(inner) => inner,
        Result.Err(reason) => 0 - reason_code(reason),
    }
}

/// `String` 内容的断言：成功 0；内容不符 1；`free_string` 拒绝释放 2。
fn text_status(result: Result[String, FsError], expected: String) -> Int {
    return match result {
        Result.Ok(text) => text_is(text, expected),
        Result.Err(reason) => 0 - reason_code(reason),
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

/// 读文件失败时的公共码；成功返回 0（并把读到的 String 释放掉）。
fn text_error_code(result: Result[String, FsError]) -> Int {
    return match result {
        Result.Ok(text) => released_or(text, 0),
        Result.Err(reason) => reason_code(reason),
    }
}

fn released_or(text: String, value: Int) -> Int {
    let released = free_string(text)
    if released != 0 {
        return 0 - 100
    }
    return value
}

/// 空文件读出来是长度 0 的 String（不是错误）。
fn empty_text_status(result: Result[String, FsError]) -> Int {
    return match result {
        Result.Ok(text) => empty_is(text),
        Result.Err(reason) => 0 - reason_code(reason),
    }
}

fn empty_is(text: String) -> Int {
    let width = text.len()
    let released = free_string(text)
    if released != 0 {
        return 2
    }
    if width == 0 {
        return 0
    }
    return 1
}

/// 逐级建好 `target/stdfs/tmp`：CRT `_mkdir` 只建一层，父目录必须已存在，
/// 所以这里按层调用；已存在不算失败（上次运行可能留下了目录）。
fn ensure_directory(path: String) -> Result[Void, FsError] {
    if is_dir(path) {
        return Result.Ok(())
    }
    return create_dir(path)
}

fn start_dir() -> Result[Int, FsError] {
    ensure_directory("target")?
    ensure_directory("target/stdfs")?
    ensure_directory(base_dir())?
    // 清掉上次运行可能残留的目录；目录本来就可能不存在，失败不算错。
    let stale: Result[Void, FsError] = remove_dir(base_dir())
    if is_dir(base_dir()) {
        return Result.Ok(1)
    }
    ensure_directory(base_dir())?
    return Result.Ok(0)
}

/// 写、存在性、类型、大小、读回、追加，全部走真实临时文件。
fn text_round_trip_status() -> Result[Int, FsError] {
    let started: Int = start_dir()?
    let path = text_path("text.txt")
    let written: Int = write_file(path, "abc\ndef")?
    let present = exists(path)
    let file = is_file(path)
    let directory = is_dir(path)
    let measured: Int = size(path)?
    let read = text_status(read_file(path), "abc\ndef")
    let appended: Int = append_file(path, "!")?
    let grown: Int = size(path)?
    let read_again = text_status(read_file(path), "abc\ndef!")
    let empty_path = text_path("empty.txt")
    let wrote_empty: Int = write_file(empty_path, "")?
    let empty_size: Int = size(empty_path)?
    let empty_read = empty_text_status(read_file(empty_path))
    let cleaned = sum_statuses([
        void_status(remove_file(path)),
        void_status(remove_file(empty_path)),
    ])
    return Result.Ok(sum_statuses([
        check_int(started, 0),
        check_int(written, 7),
        check_bool(present, true),
        check_bool(file, true),
        check_bool(directory, false),
        check_int(measured, 7),
        check_int(read, 0),
        check_int(appended, 1),
        check_int(grown, 8),
        check_int(read_again, 0),
        check_int(wrote_empty, 0),
        check_int(empty_size, 0),
        check_int(empty_read, 0),
        check_int(cleaned, 0),
    ]))
}

/// 目录：建、判定、删；`_mkdir` 不递归，父目录缺失报 CreateDir。
fn directory_status() -> Result[Int, FsError] {
    let started: Int = start_dir()?
    let path = text_path("dir")
    let created = void_status(create_dir(path))
    let present = exists(path)
    let directory = is_dir(path)
    let file = is_file(path)
    let removed = void_status(remove_dir(path))
    let gone = exists(path)
    // 删第二次报 RemoveDir(9)；父目录缺失建目录报 CreateDir(8)。
    let again = void_status(remove_dir(path))
    let nested = void_status(create_dir(text_path("no-parent/deep")))
    return Result.Ok(sum_statuses([
        check_int(started, 0),
        check_int(created, 0),
        check_bool(present, true),
        check_bool(directory, true),
        check_bool(file, false),
        check_int(removed, 0),
        check_bool(gone, false),
        check_int(again, 0 - 9),
        check_int(nested, 0 - 8),
    ]))
}

/// 重命名（含非 ASCII 路径）与删除：改名后旧名不存在、新名内容不变。
fn rename_status() -> Result[Int, FsError] {
    let started: Int = start_dir()?
    let source = text_path("中文.txt")
    let target = text_path("中文-改名.txt")
    let written: Int = write_file(source, "内容")?
    let renamed = void_status(rename(source, target))
    let old_gone = exists(source)
    let new_present = exists(target)
    let read = text_status(read_file(target), "内容")
    let removed = void_status(remove_file(target))
    let gone = exists(target)
    let missing_read = text_error_code(read_file(text_path("absent.txt")))
    let missing_rename = void_status(rename(text_path("absent-a.txt"), text_path("absent-b.txt")))
    let missing_remove = void_status(remove_file(text_path("absent.txt")))
    return Result.Ok(sum_statuses([
        check_int(started, 0),
        check_int(written, 6),
        check_int(renamed, 0),
        check_bool(old_gone, false),
        check_bool(new_present, true),
        check_int(read, 0),
        check_int(removed, 0),
        check_bool(gone, false),
        check_int(missing_read, 1),
        check_int(missing_rename, 0 - 7),
        check_int(missing_remove, 0 - 6),
    ]))
}

/// 打开失败的统一形状：不存在的路径读/测长都是 `Err(FsError.Open)`。
fn open_failure_status() -> Result[Int, FsError] {
    let started: Int = start_dir()?
    let read = text_error_code(read_file(text_path("absent.txt")))
    let measured = int_status(size(text_path("absent.txt")))
    let wrote = int_status(write_file(text_path("no-dir/x.txt"), "x"))
    let directory_size = int_status(size(base_dir()))
    return Result.Ok(sum_statuses([
        check_int(started, 0),
        check_int(read, 1),
        check_int(measured, 0 - 1),
        check_int(wrote, 0 - 1),
        check_int(directory_size, 0 - 1),
    ]))
}

/// 路径工具的一个用例：实际结果与期望逐字节相等时 0；无论对错都释放实际
/// 结果（这五个函数的结果一律是调用方拥有的堆块）。
fn text_case(actual: String, expected: String) -> Int {
    let same: Bool = actual == expected
    free_string(actual)
    if same {
        return 0
    }
    return 1
}

/// 纯字符串路径工具：Windows 样式（`\` 与 `/` 都算分隔符，结果只用 `\`），
/// 只做字符串变换、不碰文件系统、不要求路径指向的东西存在。这里覆盖 join
/// 的归一化、basename/dirname/extension 的边界、is_absolute 的盘符规则，
/// 以及"结果总是可释放堆块"的所有权约定。
fn path_status() -> Int {
    let head = dirname("C:\\a\\b.txt")
    let tail = basename("C:\\a\\b.txt")
    let rebuilt = join(head, tail)
    free_string(head)
    free_string(tail)
    return sum_statuses([
        // join：重复/空段/结尾分隔符归一化，两种分隔符都接受，输出只用 `\`。
        text_case(join("C:\\a", "b.txt"), "C:\\a\\b.txt"),
        text_case(join("C:/a/", "b.txt"), "C:\\a\\b.txt"),
        text_case(join("a//", "b"), "a\\b"),
        text_case(join("a/", "b/"), "a\\b"),
        text_case(join("", "b.txt"), "b.txt"),
        text_case(join("a", ""), "a"),
        text_case(join("", ""), ""),
        text_case(join("C:\\a\\", "C:/b/"), "C:\\b"),
        text_case(join("C:", "x"), "C:\\x"),
        // 绝对 name 替换掉 dir（与 Python/Go 的 join 不同，源码里写清了）。
        text_case(join("C:\\a", "\\abs"), "\\abs"),
        text_case(join("rel", "/abs"), "\\abs"),
        // UNC 前缀的两个开头分隔符保留成一个根。
        text_case(join("\\\\server\\share", "dir/"), "\\\\server\\share\\dir"),
        // basename：去掉结尾分隔符；根/盘符本身没有名字；`C:a` 取 `a`。
        text_case(basename("C:\\a\\b.txt"), "b.txt"),
        text_case(basename("C:\\"), ""),
        text_case(basename("C:"), ""),
        text_case(basename("C:a"), "a"),
        text_case(basename("a//"), "a"),
        text_case(basename("/"), ""),
        text_case(basename(""), ""),
        text_case(basename("a"), "a"),
        // dirname：不发明 `"."`；根保留输入写法；父目录的结尾分隔符去掉。
        text_case(dirname("C:\\a\\b.txt"), "C:\\a"),
        text_case(dirname("a/b/"), "a"),
        text_case(dirname("a"), ""),
        text_case(dirname(""), ""),
        text_case(dirname("C:\\"), "C:\\"),
        text_case(dirname("C:"), ""),
        text_case(dirname("C:\\a"), "C:\\"),
        text_case(dirname("C:/a"), "C:/"),
        text_case(dirname("/a"), "/"),
        text_case(dirname("/"), "/"),
        // extension：含点；开头/结尾的点都不算扩展名。
        text_case(extension("a.tar.gz"), ".gz"),
        text_case(extension(".bashrc"), ""),
        text_case(extension("a."), ""),
        text_case(extension("C:\\d.x\\file"), ""),
        text_case(extension("a/b.c/"), ".c"),
        text_case(extension("x"), ""),
        text_case(extension(""), ""),
        // is_absolute：盘符加分隔符或前导分隔符（含 UNC）才算绝对。
        check_bool(is_absolute("C:\\a"), true),
        check_bool(is_absolute("C:/a"), true),
        check_bool(is_absolute("/a"), true),
        check_bool(is_absolute("\\\\server\\share"), true),
        check_bool(is_absolute("C:a"), false),
        check_bool(is_absolute("C:"), false),
        check_bool(is_absolute("a/b"), false),
        check_bool(is_absolute(""), false),
        // 所有权：结果（含空串）一定是可释放堆块，字面量则被拒绝。
        check_int(free_string(basename("C:\\")), 0),
        check_int(free_string(join("", "")), 0),
        check_int(free_string("literal"), 1),
        // join(dirname(p), basename(p)) 能拼回 p（dirname 不返回 `"."`）。
        text_case(rebuilt, "C:\\a\\b.txt"),
    ])
}

/// 用例函数的返回：成功是 0，失败是失败步数或该步的公共码。
fn status_of(result: Result[Int, FsError]) -> Int {
    return match result {
        Result.Ok(status) => status,
        Result.Err(reason) => 0 - reason_code(reason),
    }
}

fn main() -> Int {
    var failed = 0
    failed = failed + code_status()
    failed = failed + path_status()
    let text: Result[Int, FsError] = text_round_trip_status()
    failed = failed + status_of(text)
    let directories: Result[Int, FsError] = directory_status()
    failed = failed + status_of(directories)
    let renames: Result[Int, FsError] = rename_status()
    failed = failed + status_of(renames)
    let open_failures: Result[Int, FsError] = open_failure_status()
    failed = failed + status_of(open_failures)
    // 收尾：删掉空目录，让仓库里的 `target/stdfs` 只留下构建产物。
    let removed: Result[Void, FsError] = remove_dir(base_dir())
    failed = failed + void_status(removed)
    if is_dir(base_dir()) {
        failed = failed + 1
    }
    return failed
}
