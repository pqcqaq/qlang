// `167_path_string_tools`：std.fs 的纯字符串路径工具 —— `join` / `basename` /
// `dirname` / `extension` / `is_absolute`。
//
// 五个函数都只做字节层面的路径变换，不碰文件系统、不要求路径指向的东西
// 存在：输入里 `\` 与 `/` 都算分隔符，但只有 `join` 会把分隔符归一化成 `\`，
// 其余三个拆分类函数原样保留输入字节。每个结果都是**调用方拥有的新堆块**
// （空串也一样），统一用 `std.fs.free_string` 释放；字面量不是堆块，释放会
// 被拒绝而不是静默 free。
//
// 这里把真实用法"拼路径 → 拆回三段 → 重新拼回去"走一遍，并钉住 Windows
// 语义的边界：盘符（`C:` / `C:a` / `C:\a`）、UNC 前缀、根路径、空路径、
// 多点文件名。
//
// 退出码就是结果通道：42 = 通过；其余数字是失败用例的编号（各有唯一编号，
// 从 1 开始）。

use std.fs.basename as basename
use std.fs.dirname as dirname
use std.fs.extension as extension
use std.fs.free_string as free_string
use std.fs.is_absolute as is_absolute
use std.fs.join as join
use std.string.String.{len}

const STATUS_OK: Int = 42

/// 实际结果与期望逐字节相等时 0；无论对错都释放实际结果。
fn text_case(actual: String, expected: String) -> Int {
    let same: Bool = actual == expected
    free_string(actual)
    if same {
        return 0
    }
    return 1
}

fn bool_case(actual: Bool, expected: Bool) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

fn int_case(actual: Int, expected: Int) -> Int {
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

fn main() -> Int {
    // 真实用法：把目录和文件名拼成路径，再拆出名字、父目录和扩展名。
    let path = join("C:/data//logs/", "app.log")
    let name = basename(path)
    let parent = dirname(path)
    let suffix = extension(path)
    let absolute = is_absolute(path)
    // 拆出来的两段重新拼回去必须还是原路径（dirname 不返回 `"."`）。
    let rebuilt = join(parent, name)
    let failed = sum_statuses([
        text_case(path, "C:\\data\\logs\\app.log"),
        text_case(name, "app.log"),
        text_case(parent, "C:\\data\\logs"),
        text_case(suffix, ".log"),
        int_case(suffix.len(), 4),
        int_case(name.len(), 7),
        bool_case(absolute, true),
        text_case(rebuilt, "C:\\data\\logs\\app.log"),
        // join：重复/空段/结尾分隔符收敛，两种分隔符都接受。
        text_case(join("C:\\a\\", "C:/b/"), "C:\\b"),
        text_case(join("", "b.txt"), "b.txt"),
        text_case(join("a", ""), "a"),
        text_case(join("", ""), ""),
        // 绝对 name 替换掉 dir：`join("C:\\a", "\\abs")` 得 `\\abs`。
        text_case(join("C:\\a", "\\abs"), "\\abs"),
        // 盘符与 UNC：前导分隔符也构成根。
        text_case(join("\\\\server\\share", "dir/"), "\\\\server\\share\\dir"),
        text_case(basename("C:\\"), ""),
        text_case(basename("C:"), ""),
        text_case(basename("C:a"), "a"),
        text_case(dirname("C:\\"), "C:\\"),
        text_case(dirname("C:"), ""),
        text_case(dirname("C:/a"), "C:/"),
        text_case(dirname("/a"), "/"),
        text_case(extension("a.tar.gz"), ".gz"),
        text_case(extension(".bashrc"), ""),
        text_case(extension("a."), ""),
        text_case(extension("C:\\d.x\\file"), ""),
        bool_case(is_absolute("C:\\a"), true),
        bool_case(is_absolute("C:a"), false),
        bool_case(is_absolute("C:"), false),
        bool_case(is_absolute("/a"), true),
        bool_case(is_absolute("\\\\server\\share"), true),
        bool_case(is_absolute("a/b"), false),
        bool_case(is_absolute(""), false),
        // 所有权约定：结果（含空串）一定可释放；字面量会被拒绝。
        int_case(free_string(basename("C:\\")), 0),
        int_case(free_string(join("", "")), 0),
        int_case(free_string("literal"), 1),
    ])
    free_string(path)
    free_string(name)
    free_string(parent)
    free_string(suffix)
    free_string(rebuilt)
    if failed == 0 {
        return STATUS_OK
    }
    return failed
}
