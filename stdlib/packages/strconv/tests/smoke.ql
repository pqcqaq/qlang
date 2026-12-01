use std.strconv.format_bool as format_bool
use std.strconv.format_hex as format_hex
use std.strconv.format_int as format_int
use std.strconv.format_int_radix as format_int_radix
use std.strconv.parse_int as parse_int
use std.strconv.parse_int_radix as parse_int_radix
use std.string.equal as equal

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
    if equal(actual, expected) {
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

/// The byte block behind a `String`, read through the record's first field (the
/// `{ ptr, i64 }` ABI `std.string` also relies on).
fn text_base(text: String) -> *const U8 {
    let view: *const *const U8 = unsafe { (&text) as *const *const U8 }
    return unsafe { *view }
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
    let true_address: Int = unsafe { text_base(when_true) as Int }
    let also_true_address: Int = unsafe { text_base(also_true) as Int }
    let false_address: Int = unsafe { text_base(when_false) as Int }
    let shared: Bool = true_address == also_true_address
    let distinct_from_false: Bool = true_address != false_address
    let null_block: Bool = true_address == 0
    unsafe {
        free(text_base(when_true) as *mut U8);
    }
    unsafe {
        free(text_base(also_true) as *mut U8);
    }
    unsafe {
        free(text_base(when_false) as *mut U8);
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
    let (zero, zero_ok) = parse_int("0")
    let (seven, seven_ok) = parse_int("7")
    let (big, big_ok) = parse_int("12345")
    let (negative, negative_ok) = parse_int("-12345")
    let (plus, plus_ok) = parse_int("+42")
    let (maximum, maximum_ok) = parse_int("9223372036854775807")
    let (minimum, minimum_ok) = parse_int("-9223372036854775808")
    let (empty, empty_ok) = parse_int("")
    let (sign_only, sign_only_ok) = parse_int("-")
    let (letters, letters_ok) = parse_int("12a")
    let (spaces, spaces_ok) = parse_int(" 12")
    let (overflow, overflow_ok) = parse_int("9223372036854775808")
    let (underflow, underflow_ok) = parse_int("-9223372036854775809")
    return sum_statuses([
        check_bool(zero_ok, true),
        check_int(zero, 0),
        check_bool(seven_ok, true),
        check_int(seven, 7),
        check_bool(big_ok, true),
        check_int(big, 12345),
        check_bool(negative_ok, true),
        check_int(negative, 0 - 12345),
        check_bool(plus_ok, true),
        check_int(plus, 42),
        check_bool(maximum_ok, true),
        check_int(maximum, 9223372036854775807),
        check_bool(minimum_ok, true),
        check_int(minimum, 0 - 9223372036854775807 - 1),
        check_bool(empty_ok, false),
        check_bool(sign_only_ok, false),
        check_bool(letters_ok, false),
        check_bool(spaces_ok, false),
        check_bool(overflow_ok, false),
        check_bool(underflow_ok, false),
    ])
}

fn parse_radix_status() -> Int {
    let (binary, binary_ok) = parse_int_radix("1010", 2)
    let (octal, octal_ok) = parse_int_radix("-777", 8)
    let (hex, hex_ok) = parse_int_radix("ff", 16)
    let (upper, upper_ok) = parse_int_radix("FF", 16)
    let (base36, base36_ok) = parse_int_radix("z", 36)
    let (mismatched, mismatched_ok) = parse_int_radix("12", 2)
    let (bad_base, bad_base_ok) = parse_int_radix("12", 1)
    return sum_statuses([
        check_bool(binary_ok, true),
        check_int(binary, 10),
        check_bool(octal_ok, true),
        check_int(octal, 0 - 511),
        check_bool(hex_ok, true),
        check_int(hex, 255),
        check_bool(upper_ok, true),
        check_int(upper, 255),
        check_bool(base36_ok, true),
        check_int(base36, 35),
        check_bool(mismatched_ok, false),
        check_bool(bad_base_ok, false),
    ])
}

fn roundtrip_status() -> Int {
    let values: [Int; 6] = [0, 1, 0 - 1, 4096, 0 - 98765, 9223372036854775807]
    var total = 0
    for value in values {
        let rendered = format_int(value)
        let (parsed, parsed_ok) = parse_int(rendered)
        total = total + check_bool(parsed_ok, true)
        total = total + check_int(parsed, value)
    }
    let minimum_rendered = format_int(0 - 9223372036854775807 - 1)
    let (minimum_parsed, minimum_ok) = parse_int(minimum_rendered)
    total = total + check_bool(minimum_ok, true)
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
            let (parsed, parsed_ok) = parse_int_radix(rendered, radix)
            total = total + check_bool(parsed_ok, true)
            total = total + check_int(parsed, value)
        }
    }
    let (positive_overflow, positive_overflow_ok) = parse_int_radix("8000000000000000", 16)
    let (negative_overflow, negative_overflow_ok) = parse_int_radix("-8000000000000001", 16)
    total = total + check_bool(positive_overflow_ok, false)
    total = total + check_int(positive_overflow, 0)
    total = total + check_bool(negative_overflow_ok, false)
    total = total + check_int(negative_overflow, 0)
    return total
}

fn main() -> Int {
    return format_status() + radix_status() + bool_status() + bool_ownership_status() + parse_status() + parse_radix_status() + roundtrip_status() + radix_roundtrip_status()
}
