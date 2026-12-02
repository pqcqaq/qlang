// Smoke test for `std.input`.
//
// Input cannot be redirected from inside the test binary's own code: `ql test`
// starts the test executable and this package's readers all take fd 0, so what is
// checked here is the end-of-input path — the `Option.None` side of all four
// readers, which is what a stream that closes immediately produces.
//
// The streamed behaviour — a line read off a redirect, then a number, then a
// byte, from one stream — is proven by
// `ramdon_tests/executable_examples/86_sync_console_out_and_in.ql`, which is
// handed stdin by hand when run and rebuilds the same byte-at-a-time read.
//
// Nothing here prints, so this test may run under a harness that asserts silence.

use std.input.read_all as read_all
use std.input.read_byte as read_byte
use std.input.read_int as read_int
use std.input.read_line as read_line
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
    fn free(block: *mut U8)
}

fn text_base(text: String) -> *const U8 {
    let view: *const *const U8 = unsafe { (&text) as *const *const U8 }
    return unsafe { *view }
}

fn release(text: String) -> Int {
    unsafe {
        free(text_base(text) as *mut U8);
    }
    return 0
}

/// At end of input every reader answers `Option.None`, not an empty string and
/// not `-1`: the absence is the absence of data, and a caller's `match` is
/// where it becomes whatever an empty stream should mean.
///
/// The four readers are called in turn on one stream, which is what makes this
/// the end-of-input case rather than four separate ones: once `read_all` has
/// seen the stream close, `read_line`, `read_byte` and `read_int` see a stream
/// with nothing left, and each still has to say so in its own shape.
fn empty_status() -> Int {
    let every_byte: Option[String] = read_all()
    let all_absent: Int = match every_byte {
        Option.Some(text) => 1,
        Option.None => 0,
    }
    let released_all: Int = match every_byte {
        Option.Some(text) => release(text),
        Option.None => 0,
    }
    let line: Option[String] = read_line()
    let line_absent: Int = match line {
        Option.Some(text) => 1,
        Option.None => 0,
    }
    let released_line: Int = match line {
        Option.Some(text) => release(text),
        Option.None => 0,
    }
    let byte: Option[Int] = read_byte()
    let byte_absent: Int = match byte {
        Option.Some(value) => 1,
        Option.None => 0,
    }
    let number: Option[Int] = read_int()
    let number_absent: Int = match number {
        Option.Some(value) => 1,
        Option.None => 0,
    }
    return sum_statuses([
        check_int(all_absent, 0),
        check_int(line_absent, 0),
        check_int(byte_absent, 0),
        check_int(number_absent, 0),
    ])
}

fn main() -> Int {
    return empty_status()
}
