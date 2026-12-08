// std.out 的打印机与 Line 构建器补强测试。
//
// 现有 smoke.ql 覆盖 write/write_line/write_bytes/write_newline、print_int/
// print_bool/print_hex，以及 Line 的 text/number/hex/boolean/pad_to/len/finish/
// Drop；这里补上只读视图写入（write_view/write_line_view）、所有 print_line_*
// 便捷打印机、print_line，以及 Line 的 radix/byte/write_out_line 三条配方。
// 每个写入口都用字节计数当可观察结果：ql test 只在失败时回显 stdout，所以
// 断言必须落在返回值上。

use std.io.free_string as free_string
use std.option.Option as Option
use std.out.Line as Line
use std.out.line_new as line_new
use std.out.print_bool as print_bool
use std.out.print_hex as print_hex
use std.out.print_int as print_int
use std.out.print_line as print_line
use std.out.print_line_bool as print_line_bool
use std.out.print_line_hex as print_line_hex
use std.out.print_line_int as print_line_int
use std.out.write_line_view as write_line_view
use std.out.write_newline as write_newline
use std.out.write_view as write_view
use std.string.String.{view}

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

fn check_text(actual: String, expected: String) -> Int {
    if (actual == expected) {
        return 0
    }
    return 1
}

/// 把 Option[Int] 的字节计数压成 Int：没有计数给 -1，永远不会和真实计数相等。
fn count_of(counted: Option[Int]) -> Int {
    let value: Int = match counted {
        Option.Some(loaded) => loaded,
        Option.None => 0 - 1,
    }
    return value
}

/// 只读视图写入口：write_view 不补换行，write_line_view 补一个字节。
fn view_writer_status() -> Int {
    let text: String = "abc"
    let bare: Int = count_of(write_view(text.view()))
    let lined: Int = count_of(write_line_view(text.view()))
    return check_int(bare, 3) + check_int(lined, 4)
}

/// 便捷打印机：返回的字节数必须等于渲染后的长度（换行版本多 1）。
fn print_helpers_status() -> Int {
    let int_bare: Int = count_of(print_int(42))
    let int_line: Int = count_of(print_line_int(42))
    let bool_bare: Int = count_of(print_bool(true))
    let bool_line: Int = count_of(print_line_bool(false))
    let hex_bare: Int = count_of(print_hex(255))
    let hex_line: Int = count_of(print_line_hex(255))
    let text_line: Int = count_of(print_line("ab"))
    let blank: Int = count_of(write_newline())
    return check_int(int_bare, 2)
        + check_int(int_line, 3)
        + check_int(bool_bare, 4)
        + check_int(bool_line, 6)
        + check_int(hex_bare, 2)
        + check_int(hex_line, 3)
        + check_int(text_line, 3)
        + check_int(blank, 1)
}

/// Line.radix：2..=36 按给定进制渲染，越界回退十进制（与 std.strconv 一致）。
fn radix_status() -> Int {
    var line: Line = line_new()
    let after_text: Int = line.text("n")
    let after_binary: Int = line.radix(255, 2)
    let after_octal: Int = line.radix(255, 8)
    let after_fallback: Int = line.radix(255, 1)
    let length: Int = line.len()
    let rendered: String = line.finish()
    let same: Int = check_text(rendered, "n11111111377255")
    let released: Int = free_string(rendered)
    return check_int(after_text, 1)
        + check_int(after_binary, 9)
        + check_int(after_octal, 12)
        + check_int(after_fallback, 15)
        + check_int(length, 15)
        + same
        + check_int(released, 0)
}

/// Line.byte：原样追加一个字节，用来拼标点。
fn byte_status() -> Int {
    var line: Line = line_new()
    let first: Int = line.byte(65)
    let second: Int = line.byte(58)
    let third: Int = line.number(7)
    let fourth: Int = line.byte(33)
    let length: Int = line.len()
    let rendered: String = line.finish()
    let same: Int = check_text(rendered, "A:7!")
    let released: Int = free_string(rendered)
    return check_int(first, 1)
        + check_int(second, 2)
        + check_int(third, 3)
        + check_int(fourth, 4)
        + check_int(length, 4)
        + same
        + check_int(released, 0)
}

/// Line.pad_to 在已有内容上补空格；布尔值的文本参与列宽。
fn pad_status() -> Int {
    var line: Line = line_new()
    let first: Int = line.text("x")
    let second: Int = line.boolean(false)
    let padded: Int = line.pad_to(10)
    let narrowed: Int = line.pad_to(3)
    let length: Int = line.len()
    let rendered: String = line.finish()
    let same: Int = check_text(rendered, "xfalse    ")
    let released: Int = free_string(rendered)
    return check_int(first, 1)
        + check_int(second, 6)
        + check_int(padded, 10)
        + check_int(narrowed, 10)
        + check_int(length, 10)
        + same
        + check_int(released, 0)
}

/// write_out_line = finish + write_line + 释放渲染文本：计数是长度加换行。
fn write_out_line_status() -> Int {
    var line: Line = line_new()
    let first: Int = line.text("ab")
    let second: Int = line.number(3)
    let written: Int = count_of(line.write_out_line())
    return check_int(first, 2) + check_int(second, 3) + check_int(written, 4)
}

fn main() -> Int {
    return view_writer_status()
        + print_helpers_status()
        + radix_status()
        + byte_status()
        + pad_status()
        + write_out_line_status()
}
