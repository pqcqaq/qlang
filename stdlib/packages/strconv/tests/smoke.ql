use std.strconv.format_bool as format_bool
use std.strconv.format_hex as format_hex
use std.strconv.format_int as format_int
use std.strconv.format_int_radix as format_int_radix
use std.strconv.format_u64 as format_u64
use std.strconv.format_u64_radix as format_u64_radix
use std.result.Result as Result
use std.string.String.{cell}
use std.strconv.ParseError as ParseError
use std.strconv.parse_int as parse_int
use std.strconv.parse_int_radix as parse_int_radix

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

/// The parsed number, or the negated reason number. The parse cases below only
/// care *which* reason came back, so the mapping is one function. Since
/// 2026-12-06 the enum owns the number (`ParseError.code()`); `code_status`
/// below pins the public table.
fn reason_code(reason: ParseError) -> Int {
    return reason.code()
}

/// 公共码表断言：`Digit` 携带的字节不进数值，只回答“哪一类原因”。
/// 数值是对外承诺，改它必须同时改这里和错误契约文档。
fn code_status() -> Int {
    // 变体构造表达式不能直接当方法接收者（LLVM 后端限制），先绑到局部变量。
    let empty = ParseError.Empty
    let sign = ParseError.Sign
    let digit = ParseError.Digit(65)
    let overflow = ParseError.Overflow
    let bad_radix = ParseError.BadRadix
    return check_int(empty.code(), 1)
        + check_int(sign.code(), 2)
        + check_int(digit.code(), 3)
        + check_int(overflow.code(), 4)
        + check_int(bad_radix.code(), 5)
}

fn parsed_int(result: Result[Int, ParseError]) -> Int {
    return match result {
        Result.Ok(inner) => inner,
        Result.Err(reason) => 0 - reason_code(reason),
    }
}

fn parsed_code(result: Result[Int, ParseError]) -> Int {
    return match result {
        Result.Ok(inner) => 0,
        Result.Err(reason) => reason_code(reason),
    }
}

fn sum_statuses[N](statuses: [Int; N]) -> Int {
    var total = 0
    for status in statuses {
        total = total + status
    }
    return total
}

fn format_status() -> Int {
    return sum_statuses([
        check_text(format_int(0), "0"),
        check_text(format_int(7), "7"),
        check_text(format_int(10), "10"),
        check_text(format_int(12345), "12345"),
        check_text(format_int(0 - 7), "-7"),
        check_text(format_int(0 - 12345), "-12345"),
        check_text(format_int(9223372036854775807), "9223372036854775807"),
        check_text(format_int(0 - 9223372036854775807 - 1), "-9223372036854775808"),
    ])
}

fn radix_status() -> Int {
    return sum_statuses([
        check_text(format_int_radix(0, 2), "0"),
        check_text(format_int_radix(1, 2), "1"),
        check_text(format_int_radix(10, 2), "1010"),
        check_text(format_int_radix(0 - 10, 2), "-1010"),
        check_text(format_int_radix(8, 8), "10"),
        check_text(format_int_radix(0 - 511, 8), "-777"),
        check_text(format_hex(0), "0"),
        check_text(format_hex(255), "ff"),
        check_text(format_hex(0 - 255), "-ff"),
        check_text(format_hex(9223372036854775807), "7fffffffffffffff"),
        check_text(format_hex(0 - 9223372036854775807 - 1), "-8000000000000000"),
        check_text(format_int_radix(35, 36), "z"),
        check_text(format_int_radix(12345, 1), "12345"),
    ])
}

fn bool_status() -> Int {
    return sum_statuses([check_text(format_bool(true), "true"), check_text(format_bool(false), "false")])
}

extern "c" {
    fn free(block: *mut U8);
}

/// Defect: `format_bool` answered with the string literals `"true"`/`"false"`,
/// which live in read-only static data, while the package header promised that
/// every block handed out belongs to the caller. A caller doing the documented
/// thing — releasing the result with `std.io.free_string` — freed static data.
/// It mallocs now, so two calls answer two distinct blocks, both non-null and
/// both safe to release here.
fn bool_ownership_status() -> Int {
    let when_true: String = format_bool(true)
    let when_false: String = format_bool(false)
    let also_true: String = format_bool(true)
    let true_address: Int = unsafe { when_true.cell() as Int }
    let also_true_address: Int = unsafe { also_true.cell() as Int }
    let false_address: Int = unsafe { when_false.cell() as Int }
    let shared: Bool = true_address == also_true_address
    let distinct_from_false: Bool = true_address != false_address
    let null_block: Bool = true_address == 0
    unsafe {
        free(when_true.cell() as *mut U8);
    }
    unsafe {
        free(also_true.cell() as *mut U8);
    }
    unsafe {
        free(when_false.cell() as *mut U8);
    }
    return sum_statuses([
        check_text(when_true, "true"),
        check_text(when_false, "false"),
        check_bool(shared, false),
        check_bool(distinct_from_false, true),
        check_bool(null_block, false),
    ])
}

fn parse_status() -> Int {
    let zero = parsed_int(parse_int("0"))
    let seven = parsed_int(parse_int("7"))
    let big = parsed_int(parse_int("12345"))
    let negative = parsed_int(parse_int("-12345"))
    let plus = parsed_int(parse_int("+42"))
    let maximum = parsed_int(parse_int("9223372036854775807"))
    let minimum = parsed_int(parse_int("-9223372036854775808"))
    let empty_code = parsed_code(parse_int(""))
    let sign_only_code = parsed_code(parse_int("-"))
    let letters_code = parsed_code(parse_int("12a"))
    let spaces_code = parsed_code(parse_int(" 12"))
    let overflow_code = parsed_code(parse_int("9223372036854775808"))
    let underflow_code = parsed_code(parse_int("-9223372036854775809"))
    return sum_statuses([
        check_int(zero, 0),
        check_int(seven, 7),
        check_int(big, 12345),
        check_int(negative, 0 - 12345),
        check_int(plus, 42),
        check_int(maximum, 9223372036854775807),
        check_int(minimum, 0 - 9223372036854775807 - 1),
        check_int(empty_code, 1),
        check_int(sign_only_code, 2),
        check_int(letters_code, 3),
        check_int(spaces_code, 3),
        check_int(overflow_code, 4),
        check_int(underflow_code, 4),
    ])
}

fn parse_radix_status() -> Int {
    let binary = parsed_int(parse_int_radix("1010", 2))
    let octal = parsed_int(parse_int_radix("-777", 8))
    let hex = parsed_int(parse_int_radix("ff", 16))
    let upper = parsed_int(parse_int_radix("FF", 16))
    let base36 = parsed_int(parse_int_radix("z", 36))
    let mismatched_code = parsed_code(parse_int_radix("12", 2))
    let bad_base_code = parsed_code(parse_int_radix("12", 1))
    return sum_statuses([
        check_int(binary, 10),
        check_int(octal, 0 - 511),
        check_int(hex, 255),
        check_int(upper, 255),
        check_int(base36, 35),
        check_int(mismatched_code, 3),
        check_int(bad_base_code, 5),
    ])
}

fn roundtrip_status() -> Int {
    let values: [Int; 6] = [0, 1, 0 - 1, 4096, 0 - 98765, 9223372036854775807]
    var total = 0
    for value in values {
        let rendered = format_int(value)
        let parsed = parsed_int(parse_int(rendered))
        total = total + check_int(parsed, value)
    }
    let minimum_rendered = format_int(0 - 9223372036854775807 - 1)
    let minimum_parsed = parsed_int(parse_int(minimum_rendered))
    total = total + check_int(minimum_parsed, 0 - 9223372036854775807 - 1)
    return total
}

fn radix_roundtrip_status() -> Int {
    let values: [Int; 5] = [0, 255, 0 - 255, 9223372036854775807, 0 - 9223372036854775807 - 1]
    let radixes: [Int; 4] = [2, 8, 10, 16]
    var total = 0
    for value in values {
        for radix in radixes {
            let rendered = format_int_radix(value, radix)
            let parsed = parsed_int(parse_int_radix(rendered, radix))
            total = total + check_int(parsed, value)
        }
    }
    let positive_overflow_code = parsed_code(parse_int_radix("8000000000000000", 16))
    let negative_overflow_code = parsed_code(parse_int_radix("-8000000000000001", 16))
    total = total + check_int(positive_overflow_code, 4)
    total = total + check_int(negative_overflow_code, 4)
    return total
}

fn u64_status() -> Int {
    return sum_statuses([
        check_text(format_u64(0 as U64), "0"),
        check_text(format_u64(1 as U64), "1"),
        check_text(format_u64(9223372036854775807 as U64 + 1 as U64), "9223372036854775808"),
        check_text(format_u64(0 as U64 - 1 as U64), "18446744073709551615"),
        check_text(format_u64_radix(0 as U64, 2), "0"),
        check_text(format_u64_radix(255 as U64, 16), "ff"),
        check_text(format_u64_radix(0 as U64 - 1 as U64, 16), "ffffffffffffffff"),
        check_text(format_u64_radix(35 as U64, 36), "z"),
        check_text(format_u64_radix(7 as U64, 1), "7"),
        check_text(format_u64_radix(0 as U64 - 1 as U64, 8), "1777777777777777777777"),
    ])
}

/// Each `format_u64` answer is a fresh caller-owned block, zero included.
fn u64_ownership_status() -> Int {
    let maximum = format_u64(0 as U64 - 1 as U64)
    let zero = format_u64(0 as U64)
    let maximum_address: Int = unsafe { maximum.cell() as Int }
    let zero_address: Int = unsafe { zero.cell() as Int }
    let distinct = maximum_address != zero_address
    let non_null = maximum_address != 0
    let zero_non_null = zero_address != 0
    let maximum_copied = check_text(maximum, "18446744073709551615")
    let zero_copied = check_text(zero, "0")
    unsafe {
        free(maximum.cell() as *mut U8);
    }
    unsafe {
        free(zero.cell() as *mut U8);
    }
    return sum_statuses([check_bool(distinct, true), check_bool(non_null, true), check_bool(zero_non_null, true), maximum_copied, zero_copied])
}

fn main() -> Int {
    return format_status() + radix_status() + bool_status() + bool_ownership_status() + parse_status() + parse_radix_status() + roundtrip_status() + radix_roundtrip_status() + code_status() + u64_status() + u64_ownership_status()
}
