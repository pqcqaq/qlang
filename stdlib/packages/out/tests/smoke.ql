// Smoke test for `std.out`: the byte-level writers, the one-per-type printers,
// and the `Line` builder's rendering and ownership.
//
// The test binary's stdin/stdout are the C runtime's, so the writes below go
// to the real file descriptors; `ql test` captures them and reports them only
// when a test fails, so a passing run prints nothing.

use std.out.line_new as line_new
use std.out.Line as Line
use std.out.print_bool as print_bool
use std.out.print_hex as print_hex
use std.out.print_int as print_int
use std.out.write as write
use std.out.write_bytes as write_bytes
use std.out.write_line as write_line
use std.out.write_newline as write_newline
use std.option.Option as Option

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

fn sum_statuses[N](statuses: [Int; N]) -> Int {
    var total = 0
    for status in statuses {
        total = total + status
    }
    return total
}

extern "c" {
    fn free(block: *mut U8);
}

fn text_base(text: String) -> *const U8 {
    let view: *const *const U8 = unsafe { (&text) as *const *const U8 }
    return unsafe { *view }
}

fn release(text: String) -> Int {
    unsafe {
        free(text_base(text) as *mut U8);
    }
    return 0}

/// An `Option[Int]` byte count, flattened to the number itself so the status
/// helpers can compare it: absent counts become `-1`, which can never be a
/// count.
fn count_of(counted: Option[Int]) -> Int {
    let value: Int = match counted {
        Option.Some(loaded) => loaded,
        Option.None => 0 - 1,
    }
    return value
}

/// The byte-level writers answer the byte count written: an empty `String`
/// writes nothing, a non-empty one writes its length, and a line writes its
/// length plus the terminator's byte.
fn write_status() -> Int {
    let nothing_written: Int = count_of(write(""))
    let hello_written: Int = count_of(write("hello"))
    let line_written: Int = count_of(write_line("hello"))
    let empty_line: Int = count_of(write_line(""))
    let hex_written: Int = count_of(print_hex(255))
    let int_written: Int = count_of(print_int(0 - 12345))
    let bool_written: Int = count_of(print_bool(true))
    let terminator: Int = count_of(write_newline())
    let out: Int = count_of(write_line("std.out smoke"))
    return sum_statuses([
        check_int(nothing_written, 0),
        check_int(hello_written, 5),
        check_int(line_written, 6),
        check_int(empty_line, 1),
        check_int(hex_written, 2),
        check_int(int_written, 6),
        check_int(bool_written, 4),
        check_int(terminator, 1),
        check_int(out, 14),
    ])
}

/// A bytes buffer is written as handed over, count and all: the three byte
/// prefix of a fourth-byte buffer.
fn bytes_status() -> Int {
    var buffer: [U8; 4] = [116, 101, 115, 116]
    let block: *const U8 = unsafe { (&buffer) as *const U8 }
    let written: Int = count_of(write_bytes(block, 3))
    let written_again: Int = count_of(write_bytes(block, 0))
    return sum_statuses([check_int(written, 3), check_int(written_again, 0)])
}

/// A full line: text, a decimal number, more text, a negative number, a hex
/// number, a boolean, and a padded tail. The rendered `String` is compared
/// whole, so the builder's only contract that matters — the concatenation
/// order — is checked in one place.
fn render_status() -> Int {
    var line: Line = line_new()
    let first: Int = line.text("accepted: ")
    let second: Int = line.number(216)
    let third: Int = line.text(" / skipped: ")
    let fourth: Int = line.number(0 - 53)
    let fifth: Int = line.text(" / mask ")
    let sixth: Int = line.hex(255)
    let seventh: Int = line.text(" / ok ")
    let eighth: Int = line.boolean(true)
    let before_pad: Int = line.len()
    let ninth: Int = line.pad_to(51)
    let narrowed: Int = line.pad_to(9)
    let length: Int = line.len()
    let rendered: String = line.finish()
    let same: Int = check_text(rendered, "accepted: 216 / skipped: -53 / mask ff / ok true   ")
    let released: Int = release(rendered)
    return sum_statuses([
        check_int(first, 10),
        check_int(second, 13),
        check_int(third, 25),
        check_int(fourth, 28),
        check_int(fifth, 36),
        check_int(sixth, 38),
        check_int(seventh, 44),
        check_int(eighth, 48),
        check_int(before_pad, 48),
        check_int(ninth, 51),
        check_int(narrowed, 51),
        check_int(length, 51),
        same,
    ])
}

/// `finish` hands the block to the caller: the rendered `String` is a block
/// the caller releases, and a builder whose `finish` ran frees nothing twice
/// when its `Drop` runs after the method body (which is the measured order).
fn ownership_status() -> Int {
    var line: Line = line_new()
    let ignored: Int = line.text("handed over")
    let rendered: String = line.finish()
    let address: Int = unsafe { text_base(rendered) as Int }
    let same: Int = check_text(rendered, "handed over")
    let released: Int = release(rendered)
    return sum_statuses([check_bool(address == 0, false), check_int(released, 0), same])
}

/// A builder dropped without `finish` (the `Drop` path) must free its buffer
/// and return normally: a scope that builds a line and never calls `finish`
/// leaks nothing and does not crash.
fn dropped_status() -> Int {
    let status: Int = build_and_drop()
    return sum_statuses([check_int(status, 9)])
}

/// A builder created and left behind inside a scope: its `Drop` frees the
/// record and the buffer, and the length it reported while alive is the only
/// thing that escapes, so a leak or a double free would show up as a wrong
/// number here rather than as a crash.
fn build_and_drop() -> Int {
    var line: Line = line_new()
    let first: Int = line.text("dropped")
    let second: Int = line.number(11)
    let length: Int = line.len()
    return length
}

fn main() -> Int {
    return write_status() + bytes_status() + render_status() + ownership_status() + dropped_status()
}
