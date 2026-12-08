// std.strconv 的 StringView 解析入口补强测试。
//
// 现有 smoke.ql 只走 String 版本（parse_int / parse_int_radix）；这两个
// `*_view` 入口是唯一的"无拷贝解析"路径，并且共享同一份 ParseError 码表。
// 这里钉住：成功值、错误码、与 String 版本逐项等价，以及解析只认视图边界
// （视图后面还有字符时不能被算进数字）。

use std.result.Result as Result
use std.strconv.ParseError as ParseError
use std.strconv.parse_int as parse_int
use std.strconv.parse_int_radix as parse_int_radix
use std.strconv.parse_int_radix_view as parse_int_radix_view
use std.strconv.parse_int_view as parse_int_view
use std.string.String.{view}
use std.string.StringView as StringView
use std.string.StringView.{slice}

fn check_int(actual: Int, expected: Int) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

fn reason_code(reason: ParseError) -> Int {
    return reason.code()
}

/// 解析出的数字，或"负的错误码"：两类结果用一个 Int 表达，断言只需比一次。
fn parsed(result: Result[Int, ParseError]) -> Int {
    return match result {
        Result.Ok(inner) => inner,
        Result.Err(reason) => 0 - reason_code(reason),
    }
}

fn view_int(text: String) -> Int {
    return parsed(parse_int_view(text.view()))
}

fn view_radix(text: String, radix: Int) -> Int {
    return parsed(parse_int_radix_view(text.view(), radix))
}

/// 十进制视图入口：符号、前后缀错误、空视图、溢出边界。
fn decimal_view_status() -> Int {
    let max_text: String = "9223372036854775807"
    let min_text: String = "-9223372036854775808"
    let overflow_text: String = "9223372036854775808"
    let empty_text: String = ""
    return check_int(view_int("42"), 42)
        + check_int(view_int("0"), 0)
        + check_int(view_int("+42"), 42)
        + check_int(view_int("-7"), 0 - 7)
        + check_int(view_int(max_text), 9223372036854775807)
        + check_int(view_int(min_text), 0 - 9223372036854775807 - 1)
        // 码表：Empty=1、Sign=2、Digit=3、Overflow=4、BadRadix=5。
        + check_int(view_int(empty_text), 0 - 1)
        + check_int(view_int("abc"), 0 - 3)
        + check_int(view_int("12x"), 0 - 3)
        + check_int(view_int(""), 0 - 1)
        + check_int(view_int("+"), 0 - 2)
        + check_int(view_int(overflow_text), 0 - 4)
}

/// 指定进制的视图入口：各进制成功值与三类错误（Digit / BadRadix）。
fn radix_view_status() -> Int {
    return check_int(view_radix("ff", 16), 255)
        + check_int(view_radix("10", 2), 2)
        + check_int(view_radix("77", 8), 63)
        + check_int(view_radix("-10", 2), 0 - 2)
        + check_int(view_radix("z", 36), 35)
        // 数字超出进制：Digit(码 3)，不是 BadRadix。
        + check_int(view_radix("2", 2), 0 - 3)
        + check_int(view_radix("g", 16), 0 - 3)
        // 进制本身非法：BadRadix(码 5)。
        + check_int(view_radix("12", 1), 0 - 5)
        + check_int(view_radix("12", 37), 0 - 5)
}

/// 与 String 版本逐项等价：两个入口必须对同一输入给出同一结果。
fn equivalence_status() -> Int {
    let samples: [String; 5] = ["42", "-7", "abc", "", "9223372036854775808"]
    var failed = 0
    for sample in samples {
        let from_string: Int = parsed(parse_int(sample))
        let from_view: Int = parsed(parse_int_view(sample.view()))
        failed = failed + check_int(from_view, from_string)
    }
    let radix_text: String = "ff"
    failed = failed + check_int(
        parsed(parse_int_radix(radix_text, 16)),
        parsed(parse_int_radix_view(radix_text.view(), 16)),
    )
    return failed
}

/// 视图边界：解析只看视图里的字节，后面的字符不能被读进数字。
fn view_bounds_status() -> Int {
    let whole: String = "42abc"
    let cut: StringView = whole.view().slice(0, 2)
    let signed: String = "x-5y"
    let inner: StringView = signed.view().slice(1, 2)
    let empty_view: StringView = whole.view().slice(0, 0)
    return check_int(parsed(parse_int_view(cut)), 42)
        + check_int(parsed(parse_int_view(inner)), 0 - 5)
        + check_int(parsed(parse_int_view(empty_view)), 0 - 1)
}

fn main() -> Int {
    return decimal_view_status()
        + radix_view_status()
        + equivalence_status()
        + view_bounds_status()
}
