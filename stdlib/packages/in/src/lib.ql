package std.input

// Console input for the standard library: the process's stdin.
//
// The bottom layer is the C `read` function, declared in this package's own
// `extern "c"` block (a package must declare its own rather than import a
// wrapper). The upper layer turns byte counts into the shapes a caller wants: a
// line, the rest of the stream, one byte, and one parsed integer.
//
// ## Failure shapes
//
// * "There was nothing left" is `Option.None`. End of input is not an error;
//   a loop that reads lines until it ends is the normal use, so the absence is
//   the payload-free `Option.None` rather than an error code.
// * "The bytes did not parse" is also `Option.None` for `read_int`, because
//   a caller cannot act on a partial parse and the line has already been
//   consumed. A caller that wants both the text and the parse calls
//   `read_line` and `std.strconv.parse_int` itself.
// * No function here returns a `-1` sentinel. `docs/design/stdlib-api.md`
//   rule 5 asks for `Option` for absence, and a `-1` would also pollute a
//   process exit code, the language's only other result channel.
// * **No overload set.** There is one `read_line`, not one for a `String`
//   and one for a `[U8; N]`: the cross-package bridge names a forwarder
//   after the symbol alone, so same-named overloads collide in the
//   dependency's generated code. Distinct names per type, as in `std.out` and
//   `std.strconv`.
//
// ## Ownership
//
// `read_line` and `read_all` return a `String` whose block this package
// allocated. `String` cannot implement `Drop` (it is a plain `{pointer,
// length}` record, not a struct), so the block is caller owned and the caller
// releases it with `std.io.free_string` after its last use. `free_string`
// skips the empty string, so the release is unconditional.
//
// ## Why `read_line` reads one byte at a time
//
// The rule this package must keep is that reading one line must not consume the
// next: a redirected stream holding three lines has to give them back one at a
// time, in order.
//
// Two shapes were measured on 2026-12-02 at HEAD (probes under
// `target/console/probe/gran`, a 1 MB redirected file):
//
// | shape                              | time    | bytes returned         |
// |------------------------------------|---------|-----------------------|
// | `read(0, block, 1)` in a loop    | 2216 ms | exactly, 1 at a time |
// | `read(0, block, 4096)` in a loop | 71 ms   | exactly, 4096 at a time |
//
// One `read` with a large `count` returns as much as the stream has right now
// (a 1 MB file came back in 4096 byte reads whose counts summed to exactly
// 1000000), and a `read` with `count` 1 returns exactly one byte — so a
// chunked reader can only keep one line at a time by handing the bytes it read
// past the terminator back to its caller. A scalar `static` does own storage
// now (`crates/ql-mir/src/lower.rs` gives a scalar `static` a global), so
// parking the over-read bytes in a package-level static is possible; that
// rewrite is not done here, and until it is `read_line` stays the slow shape
// because silently dropping the rest of a chunk would lose input.
//
// `read_line` therefore reads one byte per call: correct, never over-reads, and
// 31x slower than the chunked shape on a 1 MB stream. That is the honest
// trade — silently dropping the rest of a chunk would lose input, which is worse
// than a slow line reader. `read_all` is the chunked shape, because it wants
// everything anyway.

use std.option.Option as Option
use std.option.unwrap_or as unwrap_or
use std.string.String.{len, byte_at}

extern "c" {
    fn read(fd: Int, buffer: *mut U8, count: Int) -> Int
    fn malloc(bytes: Int) -> *mut U8
    fn realloc(block: *mut U8, bytes: Int) -> *mut U8
    fn free(block: *mut U8)
}

const STDIN: Int = 0

const LINE_FEED: Int = 10

const CARRIAGE_RETURN: Int = 13

const MINUS: Int = 45

const PLUS: Int = 43

const DIGIT_ZERO: Int = 48

const DIGIT_NINE: Int = 57

/// The initial and step size of a line's buffer. A line longer than this grows
/// by doubling, so the block a caller releases is whatever the line needed.
const CHUNK: Int = 4096

fn reserve(bytes: Int) -> *mut U8 {
    if bytes > 0 {
        return malloc(bytes)
    }
    return malloc(1)
}

fn grow(block: *mut U8, bytes: Int) -> *mut U8 {
    if bytes > 0 {
        return realloc(block, bytes)
    }
    return realloc(block, 1)
}

fn build(block: *mut U8, bytes: Int) -> String {
    var out: String = ""
    let out_slot: *mut *const U8 = unsafe {
        (&out) as *mut *const U8
    }
    unsafe {
        *out_slot = block;
    }
    let out_len: *mut Int = unsafe {
        out_slot as *mut Int + 1
    }
    unsafe {
        *out_len = bytes;
    }
    return out
}

/// The pointer half of a `String`'s `{pointer, length}` record. `text.len()`
/// (`std.string`) answers the length half, but no method hands out the data
/// pointer, and releasing the block needs one.
fn text_base(text: String) -> *const U8 {
    let view: *const *const U8 = unsafe {
        (&text) as *const *const U8
    }
    return unsafe {
        *view
    }
}

fn store_byte(block: *mut U8, index: Int, byte: Int) -> Int {
    let cursor: *mut U8 = unsafe {
        block + index
    }
    let narrowed: U8 = byte as U8
    unsafe {
        *cursor = narrowed;
    }
    return 0
}

fn load_byte(block: *const U8, index: Int) -> Int {
    let cursor: *const U8 = unsafe {
        block + index
    }
    let loaded: U8 = unsafe {
        *cursor
    }
    return loaded as Int
}

fn release_block(block: *mut U8) {
    if block == none {
        return
    }
    free(block)
}

fn release_text(text: String) {
    let block: *mut U8 = text_base(text) as *mut U8
    release_block(block)
}

/// Reads one byte. `Option.Some(0..=255)` is a byte, `Option.None` is end
/// of input or a refused read.
///
/// The one function here that does not separate failure from end of input: a
/// caller reading byte by byte cannot act on the difference, and `read_all`
/// reports the same two shapes for a whole stream.
pub fn read_byte() -> Option[Int] {
    var cell: [U8; 1] = [0]
    let block: *mut U8 = unsafe {
        (&cell) as *mut U8
    }
    let taken: Int = read(STDIN, block, 1)
    if taken <= 0 {
        return Option.None
    }
    let loaded: Int = load_byte(block, 0)
    return Option.Some(loaded)
}

/// Reads the rest of stdin into one `String`, line terminators included.
///
/// `Option.None` at end of input with nothing read, so "the pipe had nothing"
/// is distinguishable from "the pipe had a zero byte". The block is caller
/// owned: `std.io.free_string` releases it.
///
/// This is the chunked shape from the header's table: it wants every remaining
/// byte, so one `read` per 4 KiB is exactly right and there is nothing to
/// carry over.
pub fn read_all() -> Option[String] {
    let first: *mut U8 = reserve(CHUNK)
    if first == none {
        return Option.None
    }
    var block: *mut U8 = first
    var capacity: Int = CHUNK
    var length: Int = 0
    var running: Bool = true
    while running {
        if length == capacity {
            let grown: Int = capacity * 2
            let replaced: *mut U8 = grow(block, grown)
            if replaced == none {
                release_block(block)
                return Option.None
            }
            block = replaced
            capacity = grown
        }
        let into: *mut U8 = unsafe {
            block + length
        }
        let taken: Int = read(STDIN, into, capacity - length)
        if taken <= 0 {
            running = false
        }
        if taken > 0 {
            length = length + taken
        }
    }
    if length == 0 {
        release_block(block)
        return Option.None
    }
    return Option.Some(build(block, length))
}

/// Reads one line, without its terminator.
///
/// The line ends at a line feed (byte 10) or at end of input. A carriage
/// return (byte 13) immediately before the line feed is dropped, because a
/// Windows console and a redirected file both deliver CRLF; a carriage return
/// anywhere else in the line is kept, so a lone CR is not silently eaten.
///
/// `Option.None` at end of input with no bytes read; a line that ended at end
/// of input without a terminator is still `Option.Some`. The returned
/// `String`'s block is caller owned: `std.io.free_string` releases it.
///
/// Reads one byte per `read` call, which is the header's measured trade: it
/// never consumes a byte past the line, so consecutive calls give a
/// multi-line stream back in order with no buffer to hide the read-ahead in.
pub fn read_line() -> Option[String] {
    let block: *mut U8 = reserve(CHUNK)
    if block == none {
        return Option.None
    }
    var current: *mut U8 = block
    var capacity: Int = CHUNK
    var length: Int = 0
    var running: Bool = true
    var terminated: Bool = false
    while running {
        if length >= capacity {
            let grown: Int = capacity * 2
            let replaced: *mut U8 = grow(current, grown)
            if replaced == none {
                running = false
            }
            if replaced != none {
                current = replaced
                capacity = grown
            }
        }
        if running {
            let into: *mut U8 = unsafe {
                current + length
            }
            let taken: Int = read(STDIN, into, 1)
            if taken <= 0 {
                running = false
            }
            if taken > 0 {
                let byte: Int = load_byte(current, length)
                length = length + 1
                if byte == LINE_FEED {
                    terminated = true
                    running = false
                }
            }
        }
    }
    return trim_and_build(current, length, terminated)
}

/// Drops the terminator and a carriage return just before it, then hands the
/// line back as a caller owned `String`. `terminated` false means the stream
/// ended without a terminator, in which case the bytes are the line.
fn trim_and_build(block: *mut U8, length: Int, terminated: Bool) -> Option[String] {
    if terminated == false {
        if length == 0 {
            release_block(block)
            return Option.None
        }
        return Option.Some(build(block, length))
    }
    var line_end: Int = length - 1
    if line_end > 0 {
        let before: Int = line_end - 1
        let byte: Int = load_byte(block, before)
        if byte == CARRIAGE_RETURN {
            line_end = before
        }
    }
    let line: String = build(block, line_end)
    return Option.Some(line)
}

/// Reads one line and parses it as a decimal `Int`.
///
/// `Option.None` when the line does not parse, when it is empty, and at end
/// of input. The line's block is released here, because a caller that asked
/// for the number has no other use for it.
///
/// The parse is a short loop rather than a call to `std.strconv.parse_int` so
/// that `std.in` needs no dependency on `std.strconv` for one conversion. A
/// caller who needs a radix, or the raw text next to the number, uses
/// `read_line` plus `std.strconv.parse_int`.
pub fn read_int() -> Option[Int] {
    let line: Option[String] = read_line()
    let parsed: Option[Int] = match line {
        Option.Some(text) => number_from_line(text),
        Option.None => Option.None,
    }
    return parsed
}

/// Parses one line and releases the line's block, so the release happens on
/// every path the parse can take.
fn number_from_line(text: String) -> Option[Int] {
    let value: Option[Int] = parse_into_option(text)
    release_text(text)
    return value
}

fn parse_into_option(text: String) -> Option[Int] {
    let length: Int = text.len()
    let pair: (Int, Bool) = parse_decimal(text, length)
    let (value, ok) = pair
    if ok {
        return Option.Some(value)
    }
    return Option.None
}

/// A decimal parse of the first `length` bytes. An empty string, a lone sign,
/// a non-digit, and a digit that would overflow `Int` all report failure,
/// mirroring `std.strconv.parse_int`'s `(value, ok)` shape.
fn parse_decimal(text: String, length: Int) -> (Int, Bool) {
    if length <= 0 {
        let empty_failure: (Int, Bool) = (0, false)
        return empty_failure
    }
    var index: Int = 0
    var negative: Bool = false
    let first: Int = unwrap_or(text.byte_at(0), 0 - 1)
    if first == MINUS {
        negative = true
        index = 1
    }
    if first == PLUS {
        index = 1
    }
    if index >= length {
        let sign_failure: (Int, Bool) = (0, false)
        return sign_failure
    }
    var value: Int = 0
    var running: Bool = true
    while running {
        if index >= length {
            running = false
        }
        if running {
            let byte: Int = unwrap_or(text.byte_at(index), 0 - 1)
            if byte < DIGIT_ZERO {
                let bad_low: (Int, Bool) = (0, false)
                return bad_low
            }
            if byte > DIGIT_NINE {
                let bad_high: (Int, Bool) = (0, false)
                return bad_high
            }
            let digit: Int = byte - DIGIT_ZERO
            let scaled: Int = value * 10
            let next: Int = scaled + digit
            if next < scaled {
                let overflowed: (Int, Bool) = (0, false)
                return overflowed
            }
            value = next
            index = index + 1
        }
    }
    if negative {
        let flipped: Int = 0 - value
        let signed: (Int, Bool) = (flipped, true)
        return signed
    }
    let plain: (Int, Bool) = (value, true)
    return plain
}
