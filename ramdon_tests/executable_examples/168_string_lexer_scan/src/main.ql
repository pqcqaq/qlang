// 168：词法扫描 —— `std.string` 词法面的端到端示例（UNIX 式偏移契约）。
//
// 一段两行的 qlang 片段被扫成「标识符 / 数字 / 标点 / 注释」四类词法单元：
//   * `find` / `find_from` / `rfind` / `index_of_byte` 给字节偏移，未命中
//     返回 `-1`（扫描器的顺序终止条件，不是错误）；
//   * `slice` / `trim*` 返回只读 `StringView`，零拷贝，生命周期跟随源块；
//   * 源块和临时块最后都还回去（`std.io.free_string`），扫描本身零分配。
//
// 语言没有字符串转义（`"\n"` 是两个字节），所以换行字节 10 只能写进堆块：
// 这里用一次 `malloc` + `adopt` 造一个 1 字节的分隔符，再 `join` 成两行源码。

use std.io.free_string as free_string
use std.option.Option as Option
use std.string.String as String
use std.string.String.{len, view, starts_with, ends_with}
use std.string.StringView as StringView
use std.string.StringView.{len, byte_at, index_of_byte, slice, copy}
use std.string.adopt as adopt
use std.string.join as join
use std.string.find as find_text
use std.string.find_from as find_from_text
use std.string.rfind as rfind_text
use std.string.index_of_byte as index_of_byte_text
use std.string.slice as slice_text
use std.string.trim as trim_text
use std.string.trim_start as trim_start_text
use std.string.trim_end as trim_end_text

extern "c" {
    fn malloc(bytes: Int) -> *mut U8;
}

fn expect_int(actual: Int, expected: Int) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

fn expect_bool(actual: Bool, expected: Bool) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

fn expect_text(actual: String, expected: String) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

fn is_whitespace(byte: Int) -> Bool {
    if byte == 32 {
        return true
    }
    if byte == 9 {
        return true
    }
    if byte == 10 {
        return true
    }
    if byte == 13 {
        return true
    }
    return false
}

fn is_ident_start(byte: Int) -> Bool {
    if byte >= 65 && byte <= 90 {
        return true
    }
    if byte >= 97 && byte <= 122 {
        return true
    }
    if byte == 95 {
        return true
    }
    return false
}

fn is_ident_byte(byte: Int) -> Bool {
    if is_ident_start(byte) {
        return true
    }
    if byte >= 48 && byte <= 57 {
        return true
    }
    return false
}

fn is_digit(byte: Int) -> Bool {
    if byte >= 48 && byte <= 57 {
        return true
    }
    return false
}

fn view_byte(view: StringView, index: Int) -> Int {
    return match view.byte_at(index) {
        Option.Some(inner) => inner,
        Option.None => 0 - 1,
    }
}

// 一行数据的两种结束位置：标识符到第一个非标识符字节，数字到第一个非数字字节。
fn identifier_end(view: StringView) -> Int {
    let width = view.len()
    var index = 1
    var scanning = true
    while index < width && scanning {
        if is_ident_byte(view_byte(view, index)) {
            index = index + 1
        } else {
            scanning = false
        }
    }
    return index
}

fn number_end(view: StringView) -> Int {
    let width = view.len()
    var index = 1
    var scanning = true
    while index < width && scanning {
        if is_digit(view_byte(view, index)) {
            index = index + 1
        } else {
            scanning = false
        }
    }
    return index
}

// 一次词法扫描：位置永远在 [0, width] 内移动，遇到 `//` 就跳到行尾。
fn scan_status(source: String) -> Int {
    let width = source.len()
    let text: StringView = source.view()
    var position = 0
    var identifiers = 0
    var numbers = 0
    var punctuation = 0
    var comments = 0
    while position < width {
        // 空白是布局，不是词法单元：按字节跳过。
        var skipping = true
        while skipping && position < width {
            if is_whitespace(view_byte(text, position)) {
                position = position + 1
            } else {
                skipping = false
            }
        }
        if position < width {
            let rest: StringView = text.slice(position, width - position)
            let mark = view_byte(rest, 0)
            if mark == 47 && view_byte(rest, 1) == 47 {
                // `//` 注释吞掉到行尾（不含换行）。
                comments = comments + 1
                let newline = rest.index_of_byte(10)
                if newline < 0 {
                    position = width
                } else {
                    position = position + newline + 1
                }
            } else if is_ident_start(mark) {
                identifiers = identifiers + 1
                position = position + identifier_end(rest)
            } else if is_digit(mark) {
                numbers = numbers + 1
                position = position + number_end(rest)
            } else {
                punctuation = punctuation + 1
                position = position + 1
            }
        }
    }
    return expect_int(identifiers, 4)
        + expect_int(numbers, 1)
        + expect_int(punctuation, 5)
        + expect_int(comments, 1)
        + expect_int(width, 46)
}

fn make_newline() -> String {
    let block: *mut U8 = malloc(1)
    let slot: *mut U8 = block
    unsafe {
        *slot = 10
    }
    return adopt(block, 1)
}

fn build_source() -> String {
    let lines: [String; 3] = [
        "  fn scan(value) {",
        "    count = 42 // set  ",
        "}  ",
    ]
    let separator: String = make_newline()
    let source: String = join(lines, separator)
    let freed = free_string(separator)
    if freed != 0 {
        return ""
    }
    return source
}

// 边界与空针：空 needle 是所有偏移契约里唯一"总能匹配"的输入。
fn edge_status(source: String) -> Int {
    let head: String = slice_text(source, 2, 2).copy()
    var statuses = 0
    statuses = statuses + expect_int(find_text(source, ""), 0)
    statuses = statuses + expect_int(find_text(source, "fn"), 2)
    statuses = statuses + expect_int(find_from_text(source, "(", 3), 9)
    statuses = statuses + expect_int(rfind_text(source, " "), 45)
    statuses = statuses + expect_int(index_of_byte_text(source, 10), 18)
    statuses = statuses + expect_int(find_text(source, "not-in-source"), 0 - 1)
    statuses = statuses + expect_int(find_text(source, "a-needle-longer-than-source"), 0 - 1)
    statuses = statuses + expect_int(trim_text(source).len(), 42)
    statuses = statuses + expect_int(trim_start_text(source).len(), 44)
    statuses = statuses + expect_int(trim_end_text(source).len(), 44)
    statuses = statuses + expect_bool(source.starts_with("  fn"), true)
    statuses = statuses + expect_bool(source.ends_with("}  "), true)
    statuses = statuses + expect_text(head, "fn")
    let freed = free_string(head)
    return statuses + expect_int(freed, 0)
}

// 成功路径返回 42（可执行示例把退出码当作语义结果的约定）：扫描与边界检查
// 全 0、且源块确实已释放才返回 42；失败返回非 0 的检查和（或释放失败时的 1），
// 空 main 的 0 不会再被当成成功。
fn main() -> Int {
    let source: String = build_source()
    let statuses = scan_status(source) + edge_status(source)
    let freed = free_string(source)
    if statuses != 0 {
        return statuses
    }
    if freed != 0 {
        return 1
    }
    return 42
}
