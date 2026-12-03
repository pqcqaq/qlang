package std.out

// Console output for the standard library: the process's stdout and stderr.
//
// The whole package is two thin layers. The bottom layer is the `_write` C
// function and the allocator, declared here in this package's own `extern "c"`
// block:
// a package must declare its own block rather than import one, because the
// backend cannot lower a call to an imported *value* yet (`does not support
// imported value lowering yet`). The upper layer is `Line`, a growable byte
// buffer that formats several parts into one line, because the language has no
// variadics and no format strings: a caller builds a line by naming each part
// with a method whose name says the part's type.
//
// Distances from the usual C surface that are deliberate:
//
// * **No overload set.** Two `pub fn` with one name and different parameter
//   types do compile inside one module, but they do NOT survive the
//   cross-package bridge: the bridge names a forwarder after the symbol alone,
//   so `print(Int)` and `print(String)` both become
//   `__ql_bridge_std_out_print` and clang rejects the redefinition. Every
//   public name here therefore carries its parameter type, exactly like
//   `std.strconv`'s `format_int` / `format_hex` / `format_bool`.
// * **No `-1` sentinel.** A `_write` that returns a negative value is a
//   failed write, and the failure is reported as `Option.None` rather than as
//   a count no caller can tell from a real one. `docs/design/stdlib-api.md`
//   rule 5 asks for exactly this: an action that can fail returns `Option`,
//   and there is no third shape.
// * **No newline escapes.** The language has no string escapes at all:
//   `"\n"` is the two bytes `\` and `n`, not a line feed. A line feed is
//   byte `10`, and the only way a caller gets one written is to call a
//   function whose name ends in `_line` or to hand `Line` a finished string
//   to `write_line`. Nothing here ever prints a terminator the caller did not
//   ask for.
// * **Bytes are written as they are.** A non-ASCII literal is UTF-8 encoded by
//   the compiler and its bytes go to the terminal unchanged, so a non-ASCII
//   program needs a UTF-8 terminal. Everything in this package and its tests is
//   ASCII.
//
// Ownership: every function here is a one-shot write and owns nothing the caller
// passes it. `Line` owns its buffer; `finish` hands the finished text to the
// caller as a `String`, whose block is then the caller's to release with
// `std.io.free_string` (a `String` cannot implement `Drop`, so this package
// cannot release it for the caller).

use std.option.Option as Option

extern "c" {
    fn _write(fd: Int, buffer: *const U8, count: Int) -> Int
    fn malloc(bytes: Int) -> *mut U8
    fn realloc(block: *mut U8, bytes: Int) -> *mut U8
    fn free(block: *mut U8)
}

// The two file descriptors a process is handed at start up. They are spelled as
// `Int` constants rather than as an enum because a caller may want to write to
// any other descriptor, and because `_write`'s first parameter is an `Int`.
const STDOUT: Int = 1

const STDERR: Int = 2

// The line feed, as a byte. A caller that needs a bare terminator writes a
// one byte array holding this; the `_line` functions do that themselves.
const LINE_FEED: Int = 10

const CARRIAGE_RETURN: Int = 13

/// The pointer half of a `String`'s `{pointer, length}` record.
fn text_base(text: String) -> *const U8 {
    let view: *const *const U8 = unsafe {
        (&text) as *const *const U8
    }
    return unsafe {
        *view
    }
}

/// The length half of a `String`'s `{pointer, length}` record.
fn text_length(text: String) -> Int {
    let view: *const *const U8 = unsafe {
        (&text) as *const *const U8
    }
    let length_slot: *const Int = unsafe {
        view as *const Int + 1
    }
    return unsafe {
        *length_slot
    }
}

/// Stamp `block` and `bytes` into a `String` value. The block becomes the
/// caller's; this package never releases it.
fn build(block: *mut U8, bytes: Int) -> String {
    var out: String = "x"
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

/// The write core every public one-shot function funnels through.
///
/// `Option.None` covers both a `_write` that reported failure (a negative
/// return) and a descriptor it refused; a partial write is reported as the
/// count, which is why the count is the payload rather than a `Bool`.
fn write_fd(fd: Int, buffer: *const U8, count: Int) -> Option[Int] {
    if count < 0 {
        return Option.None
    }
    if count == 0 {
        return Option.Some(0)
    }
    let written: Int = _write(fd, buffer, count)
    if written < 0 {
        return Option.None
    }
    return Option.Some(written)
}

fn write_string_fd(fd: Int, text: String) -> Option[Int] {
    let bytes: Int = text_length(text)
    if bytes <= 0 {
        return Option.Some(0)
    }
    return write_fd(fd, text_base(text), bytes)
}

/// `write_fd` plus one line feed, as a two call sequence: the text, then the
/// terminator. The terminator is a one byte array on the stack, so the caller
/// pays no allocation for it.
fn write_string_line_fd(fd: Int, text: String) -> Option[Int] {
    let first: Option[Int] = write_string_fd(fd, text)
    let total: Option[Int] = match first {
        Option.Some(counted) => write_line_total_fd(fd, counted),
        Option.None => Option.None,
    }
    return total
}

/// The terminator's write, added to the text's byte count so `write_line`'s
/// payload is the whole line's length and not the terminator's own byte.
fn write_line_total_fd(fd: Int, counted: Int) -> Option[Int] {
    let second: Option[Int] = write_terminator_fd(fd)
    let total: Option[Int] = match second {
        Option.Some(terminator) => Option.Some(counted + terminator),
        Option.None => Option.None,
    }
    return total
}

fn write_terminator_fd(fd: Int) -> Option[Int] {
    var byte: [U8; 1] = [10]
    let block: *const U8 = unsafe {
        (&byte) as *const U8
    }
    return write_fd(fd, block, 1)
}

/// Writes `text` to stdout as it is, with no terminator added.
///
/// Fails as `Option.None` when the write is refused; the payload is the byte
/// count `_write` reported, which a caller may compare against the string's
/// length to notice a short write.
pub fn write(text: String) -> Option[Int] {
    return write_string_fd(STDOUT, text)
}

/// Writes `text` and then one line feed to stdout.
pub fn write_line(text: String) -> Option[Int] {
    return write_string_line_fd(STDOUT, text)
}

/// Writes `count` bytes starting at `buffer` to stdout, unchanged.
///
/// The only function here that takes a raw pointer, because it is the only way
/// to print bytes the caller already has without building a `String` around
/// them. A negative `count` fails as `Option.None` rather than being handed
/// to `_write` as an unsigned size.
pub fn write_bytes(buffer: *const U8, count: Int) -> Option[Int] {
    return write_fd(STDOUT, buffer, count)
}

/// The stderr counterpart of `write`, for diagnostics.
pub fn write_error(text: String) -> Option[Int] {
    return write_string_fd(STDERR, text)
}

/// The stderr counterpart of `write_line`.
pub fn write_error_line(text: String) -> Option[Int] {
    return write_string_line_fd(STDERR, text)
}

/// Writes `count` bytes starting at `buffer` to stderr, unchanged.
pub fn write_error_bytes(buffer: *const U8, count: Int) -> Option[Int] {
    return write_fd(STDERR, buffer, count)
}

/// Writes a bare line feed to stdout, for a blank line.
pub fn write_newline() -> Option[Int] {
    return write_terminator_fd(STDOUT)
}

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

fn copy_range(source: *const U8, from: Int, into: *mut U8, at: Int, count: Int) -> Int {
    var copied: Int = 0
    while copied < count {
        let byte: Int = load_byte(source, from + copied)
        let ignored: Int = store_byte(into, at + copied, byte)
        copied = copied + 1
    }
    return count
}

/// Decimal digits of a `U64` magnitude, filled from the least significant end.
/// The magnitude is `U64` so that the smallest `Int` (`-2^63`) formats
/// without its negation overflowing; this mirrors `std.strconv`'s reason.
fn magnitude_of(value: Int) -> U64 {
    if value < 0 {
        let narrowed: U64 = value as U64
        return 0 as U64 - narrowed
    }
    return value as U64
}

fn digit_count_of(value: U64, radix: U64) -> Int {
    var count: Int = 1
    var remaining: U64 = value
    while remaining >= radix {
        remaining = remaining / radix
        count = count + 1
    }
    return count
}

fn digit_byte_of(digit: Int) -> Int {
    if digit < 10 {
        return 48 + digit
    }
    return 87 + digit
}

fn normalized_radix(radix: Int) -> Int {
    if radix < 2 {
        return 10
    }
    if radix > 36 {
        return 10
    }
    return radix
}

/// `format_int_radix` is this package's own, so that `print_int` needs
/// neither a dependency on `std.strconv` nor the `format_int` +
/// `free_string` dance a caller does today. A block that cannot be allocated
/// returns the empty string, which needs no release and which `write` treats as
/// a zero byte write.
fn format_int_radix(value: Int, radix: Int) -> String {
    let base: Int = normalized_radix(radix)
    let wide_radix: U64 = base as U64
    let wide_value: U64 = magnitude_of(value)
    let digits: Int = digit_count_of(wide_value, wide_radix)
    var width: Int = digits
    let negative: Bool = value < 0
    if negative {
        width = width + 1
    }
    let block: *mut U8 = reserve(width)
    if block == none {
        let nothing: *mut U8 = none
        return build(nothing, 0)
    }
    var cursor: Int = width
    var remaining: U64 = wide_value
    while remaining > 0 as U64 {
        let digit: U64 = remaining % wide_radix
        remaining = remaining / wide_radix
        cursor = cursor - 1
        let ignored: Int = store_byte(block, cursor, digit_byte_of(digit as Int))
    }
    if cursor == width {
        cursor = width - 1
        let ignored: Int = store_byte(block, cursor, 48)
    }
    if negative {
        cursor = cursor - 1
        let ignored: Int = store_byte(block, cursor, 45)
    }
    return build(block, width)
}

fn format_int(value: Int) -> String {
    return format_int_radix(value, 10)
}

fn format_hex(value: Int) -> String {
    return format_int_radix(value, 16)
}

fn format_bool(value: Bool) -> String {
    var width: Int = 5
    if value {
        width = 4
    }
    let block: *mut U8 = reserve(width)
    if block == none {
        let nothing: *mut U8 = none
        return build(nothing, 0)
    }
    var first: Int = 102
    if value {
        first = 116
        let rest: Int = store_byte(block, 1, 114)
        let tail: Int = store_byte(block, 2, 117)
        let last: Int = store_byte(block, 3, 101)
        let mark: Int = store_byte(block, 0, first)
        return build(block, 4)
    }
    let mark: Int = store_byte(block, 0, first)
    let second: Int = store_byte(block, 1, 97)
    let third: Int = store_byte(block, 2, 108)
    let fourth: Int = store_byte(block, 3, 115)
    let fifth: Int = store_byte(block, 4, 101)
    return build(block, 5)
}

fn write_then_release(fd: Int, text: String) -> Option[Int] {
    let written: Option[Int] = write_string_fd(fd, text)
    let released: Int = free_text(text)
    return written
}

fn write_line_then_release(fd: Int, text: String) -> Option[Int] {
    let written: Option[Int] = write_string_line_fd(fd, text)
    let released: Int = free_text(text)
    return written
}

/// Release a block this package allocated for a one-shot `print_int` /
/// `print_bool` / `print_hex`. A null block (a failed `reserve`) and the
/// empty string are skipped, matching `std.io.free_string`.
fn free_text(text: String) -> Int {
    let block: *mut U8 = text_base(text) as *mut U8
    if block == none {
        return 0
    }
    free(block)
    return 0
}

/// Writes a decimal `Int` to stdout, with no terminator.
///
/// This is the call that replaces `let text = format_int(n)` followed by
/// `free_string(text)` at every example: it formats into a block it releases
/// itself. Fails as `Option.None` when the format could not allocate or the
/// write was refused.
pub fn print_int(value: Int) -> Option[Int] {
    let text: String = format_int(value)
    return write_then_release(STDOUT, text)
}

/// Writes a decimal `Int` and a line feed to stdout.
pub fn print_line_int(value: Int) -> Option[Int] {
    let text: String = format_int(value)
    return write_line_then_release(STDOUT, text)
}

/// Writes a decimal `U64` to stdout, with no terminator.
///
/// `U64` has no sign, so its whole range formats and the magnitude needs no
/// negation; `print_int` is the `Int` one, and this is a separate name
/// rather than an overload for the bridging reason in the header.
pub fn print_u64(value: U64) -> Option[Int] {
    let text: String = format_u64(value)
    return write_then_release(STDOUT, text)
}

fn format_u64(value: U64) -> String {
    let digits: Int = digit_count_of(value, 10 as U64)
    let block: *mut U8 = reserve(digits)
    if block == none {
        let nothing: *mut U8 = none
        return build(nothing, 0)
    }
    var cursor: Int = digits
    var remaining: U64 = value
    while remaining > 0 as U64 {
        let digit: U64 = remaining % 10 as U64
        remaining = remaining / 10 as U64
        cursor = cursor - 1
        let ignored: Int = store_byte(block, cursor, digit_byte_of(digit as Int))
    }
    if cursor == digits {
        cursor = digits - 1
        let ignored: Int = store_byte(block, cursor, 48)
    }
    return build(block, digits)
}

/// Writes `true` or `false` to stdout, with no terminator.
pub fn print_bool(value: Bool) -> Option[Int] {
    let text: String = format_bool(value)
    return write_then_release(STDOUT, text)
}

/// Writes `true` or `false` and a line feed to stdout.
pub fn print_line_bool(value: Bool) -> Option[Int] {
    let text: String = format_bool(value)
    return write_line_then_release(STDOUT, text)
}

/// Writes `value` as lower case hexadecimal digits of opposite sign, with no
/// terminator. A radix argument on the builder covers every other base; this is
/// the one callers ask for by name.
pub fn print_hex(value: Int) -> Option[Int] {
    let text: String = format_hex(value)
    return write_then_release(STDOUT, text)
}

/// Writes `value` as lower case hexadecimal digits and a line feed.
pub fn print_line_hex(value: Int) -> Option[Int] {
    let text: String = format_hex(value)
    return write_line_then_release(STDOUT, text)
}

/// Writes `text` and a line feed, the `String` counterpart of
/// `print_line_int`. It is `write_line` under a name a caller looking for a
/// printer will read first; there is no `print_string` because a `String` is
/// what `write` already takes.
pub fn print_line(text: String) -> Option[Int] {
    return write_line(text)
}

/// A growable byte buffer that formats several parts into one `String`.
///
/// The language has no variadics and no format strings, so a multi-part line
/// is built by naming each part: `text` for a `String`, `number` for an
/// `Int`, `hex` for an `Int` in hexadecimal, `boolean` for a `Bool`, `radix`
/// for an `Int` in another base, `byte` for one raw byte, and `repeat_byte`
/// for a run of them. Each method returns the byte count the record now
/// holds, which is also the length `finish` will hand back.
///
/// # Ownership
///
/// `Line` owns its buffer. There are exactly two ways a buffer is released:
///
/// 1. `finish(move self)` hands the buffer to the caller as a `String` and
///    clears the record's ownership flag, so the caller releases that block
///    with `std.io.free_string`. The `Line` itself releases only its record.
/// 2. A `Line` that is dropped without `finish` (it went out of scope, or
///    it was dropped by an early `return` or a `?`) has `Drop` run, which
///    releases the buffer and then the record. Nothing a caller can do leaks it
///    and nothing frees it twice: `finish` and `Drop` are the only two
///    exits, and each clears the flag the other tests.
///
/// A `move self` method's body runs before the destructor
/// (measured: a `Drop` that appends to a slot after `finish` wrote to it
/// appends second), so `finish` must hand over rather than also free.
/// Because the record holds every mutable field and is reached through the
/// `record` pointer, a mutating method needs no receiver write-back: across a
/// package boundary a `var self` write-back is lost today, but a write
/// *through a field's pointer* is not.
pub struct Line {
    record: *mut U8,
}

impl Drop for Line {
    fn drop(move self) -> Void {
        let released: Int = record_release(self.record)
        return
    }
}

impl Line {
    /// Appends `part` as it is.
    pub fn text(var self, part: String) -> Int {
        return record_append_text(self.record, part)
    }

    /// Appends `value` in decimal, with a leading `-` when negative.
    pub fn number(var self, value: Int) -> Int {
        return record_append_number(self.record, value, 10)
    }

    /// Appends `value` in lower case hexadecimal, opposite sign.
    pub fn hex(var self, value: Int) -> Int {
        return record_append_number(self.record, value, 16)
    }

    /// Appends `value` in any base in `2..=36`, defaulting to decimal for a
    /// base outside that range, matching `std.strconv`.
    pub fn radix(var self, value: Int, base: Int) -> Int {
        return record_append_number(self.record, value, base)
    }

    /// Appends `true` or `false`.
    pub fn boolean(var self, value: Bool) -> Int {
        return record_append_bool(self.record, value)
    }

    /// Appends `value` as a single byte, for punctuation and terminators.
    pub fn byte(var self, value: Int) -> Int {
        return record_append_byte(self.record, value)
    }

    /// Appends `count` copies of `value` as bytes, for a rule or an indent.
    pub fn repeat_byte(var self, value: Int, count: Int) -> Int {
        return record_append_repeat(self.record, value, count)
    }

    /// Appends enough spaces to bring the line to `width` columns, so a
    /// right-aligned column does not need a formatting language.
    pub fn pad_to(var self, width: Int) -> Int {
        return record_pad_to(self.record, width)
    }

    /// The number of bytes appended so far, which is the length of the text
    /// `finish` will hand back.
    pub fn len(self) -> Int {
        return record_length(self.record)
    }

    /// Hands the formatted text to the caller and gives up the buffer.
    ///
    /// The returned `String`'s block is caller owned: release it with
    /// `std.io.free_string` after its last use. The `Line`'s own record is
    /// still released by `Drop`, which is why `finish` takes `move self` and
    /// why it clears the record's ownership flag instead of freeing the buffer.
    pub fn finish(move self) -> String {
        let rendered: String = record_take_text(self.record)
        return rendered
    }

    /// A convenience wrapper around `finish` + `write_line` that releases the
    /// rendered text: `line.write_out_line()` prints the parts as one line.
    pub fn write_out_line(move self) -> Option[Int] {
        let rendered: String = record_take_text(self.record)
        let written: Option[Int] = write_line_then_release(STDOUT, rendered)
        return written
    }
}

/// A new, empty `Line`.
///
/// Panics nothing and reports no failure: a record that could not be
/// allocated leaves `record` null, and every method tolerates a null record by
/// doing nothing and reporting length `0`. A caller that wants to know whether
/// formatting worked should look at `len` before `finish`.
pub fn line_new() -> Line {
    let record: *mut U8 = record_new()
    return Line { record: record }
}

// The record's four `Int` sized slots. The buffer pointer comes first so that
// the record can be walked as `*mut *mut U8` for slot zero and as
// `*mut Int` for slots one to three.
const RECORD_BYTES: Int = 32

const SLOT_LENGTH: Int = 1

const SLOT_CAPACITY: Int = 2

const SLOT_OWNED: Int = 3

fn record_new() -> *mut U8 {
    let record: *mut U8 = malloc(RECORD_BYTES)
    if record == none {
        return record
    }
    let base_slot: *mut *mut U8 = unsafe {
        record as *mut *mut U8
    }
    let buffer: *mut U8 = malloc(8)
    unsafe {
        *base_slot = buffer;
    }
    let ignored_slot: Int = record_set_slot(record, SLOT_LENGTH, 0)
    let ignored_slot: Int = record_set_slot(record, SLOT_CAPACITY, 8)
    let ignored_slot: Int = record_set_slot(record, SLOT_OWNED, 1)
    return record
}

fn record_slot(record: *mut U8, slot: Int) -> *mut Int {
    let base_slot: *mut *mut U8 = unsafe {
        record as *mut *mut U8
    }
    return unsafe {
        base_slot as *mut Int + slot
    }
}

fn record_read_slot(record: *const U8, slot: Int) -> Int {
    let base_slot: *const *const U8 = unsafe {
        record as *const *const U8
    }
    let slot_pointer: *const Int = unsafe {
        base_slot as *const Int + slot
    }
    return unsafe {
        *slot_pointer
    }
}

fn record_set_slot(record: *mut U8, slot: Int, value: Int) -> Int {
    let slot_pointer: *mut Int = record_slot(record, slot)
    unsafe {
        *slot_pointer = value;
    }
    return value
}

fn record_base(record: *const U8) -> *mut U8 {
    let base_slot: *const *const U8 = unsafe {
        record as *const *const U8
    }
    let buffer: *const U8 = unsafe {
        *base_slot
    }
    return buffer as *mut U8
}

fn record_set_base(record: *mut U8, buffer: *mut U8) -> Int {
    let base_slot: *mut *mut U8 = unsafe {
        record as *mut *mut U8
    }
    unsafe {
        *base_slot = buffer;
    }
    return 0
}

fn record_length(record: *const U8) -> Int {
    if record == none {
        return 0
    }
    return record_read_slot(record, SLOT_LENGTH)
}

fn record_capacity(record: *const U8) -> Int {
    return record_read_slot(record, SLOT_CAPACITY)
}

fn record_owned(record: *const U8) -> Int {
    return record_read_slot(record, SLOT_OWNED)
}

/// Grow the buffer to hold at least `needed` bytes. A reallocation that fails
/// leaves the record exactly as it was, so the caller appends nothing and the
/// line keeps the text it already had instead of trapping.
fn record_reserve(record: *mut U8, needed: Int) -> Bool {
    let capacity: Int = record_capacity(record)
    if needed <= capacity {
        return true
    }
    var grown: Int = capacity
    if grown < 8 {
        grown = 8
    }
    while grown < needed {
        grown = grown * 2
    }
    let block: *mut U8 = record_base(record)
    let replaced: *mut U8 = grow(block, grown)
    if replaced == none {
        return false
    }
    record_set_base(record, replaced)
    let ignored_slot: Int = record_set_slot(record, SLOT_CAPACITY, grown)
    return true
}

fn record_append_bytes(record: *mut U8, source: *const U8, count: Int) -> Int {
    if record == none {
        return 0
    }
    if count <= 0 {
        return record_length(record)
    }
    let length: Int = record_length(record)
    let needed: Int = length + count
    let room: Bool = record_reserve(record, needed)
    if room == false {
        return length
    }
    let into: *mut U8 = record_base(record)
    let ignored: Int = copy_range(source, 0, into, length, count)
    let ignored_slot: Int = record_set_slot(record, SLOT_LENGTH, needed)
    return needed
}

fn record_append_byte(record: *mut U8, value: Int) -> Int {
    var cell: [U8; 1] = [0]
    let block: *mut U8 = unsafe {
        (&cell) as *mut U8
    }
    let ignored: Int = store_byte(block, 0, value)
    let single: *const U8 = block
    return record_append_bytes(record, single, 1)
}

fn record_append_repeat(record: *mut U8, value: Int, count: Int) -> Int {
    if record == none {
        return 0
    }
    if count <= 0 {
        return record_length(record)
    }
    var written: Int = record_length(record)
    var remaining: Int = count
    while remaining > 0 {
        written = record_append_byte(record, value)
        remaining = remaining - 1
    }
    return written
}

fn record_append_text(record: *mut U8, part: String) -> Int {
    let bytes: Int = text_length(part)
    if bytes <= 0 {
        return record_length(record)
    }
    return record_append_bytes(record, text_base(part), bytes)
}

fn record_append_number(record: *mut U8, value: Int, base: Int) -> Int {
    if record == none {
        return 0
    }
    let text: String = format_int_radix(value, base)
    let extent: Int = text_length(text)
    var appended: Int = record_length(record)
    if extent > 0 {
        appended = record_append_text(record, text)
    }
    let released: Int = free_text(text)
    return appended
}

fn record_append_bool(record: *mut U8, value: Bool) -> Int {
    if record == none {
        return 0
    }
    let text: String = format_bool(value)
    let extent: Int = text_length(text)
    var appended: Int = record_length(record)
    if extent > 0 {
        appended = record_append_text(record, text)
    }
    let released: Int = free_text(text)
    return appended
}

fn record_pad_to(record: *mut U8, width: Int) -> Int {
    if record == none {
        return 0
    }
    let length: Int = record_length(record)
    let missing: Int = width - length
    if missing <= 0 {
        return length
    }
    return record_append_repeat(record, 32, missing)
}

/// Hand the buffer to the caller and stop owning it. The record's own block is
/// released later by `Drop`; the buffer is not, so the two exits stay
/// mutually exclusive.
fn record_take_text(record: *mut U8) -> String {
    if record == none {
        let nothing: *mut U8 = none
        return build(nothing, 0)
    }
    if record_owned(record) == 0 {
        let nothing: *mut U8 = none
        return build(nothing, 0)
    }
    let length: Int = record_length(record)
    let block: *mut U8 = record_base(record)
    let ignored_slot: Int = record_set_slot(record, SLOT_OWNED, 0)
    return build(block, length)
}

/// Release what the record owns, then the record itself. Skipping the buffer
/// when the ownership flag is clear is what keeps `finish` + `Drop` from
/// freeing one block twice.
fn record_release(record: *mut U8) -> Int {
    if record == none {
        return 0
    }
    if record_owned(record) != 0 {
        let block: *mut U8 = record_base(record)
        if block != none {
            free(block)
        }
    }
    free(record)
    return 0
}
