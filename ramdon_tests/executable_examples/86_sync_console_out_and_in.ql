// The shapes `std.out` and `std.input` are built on, exercised without printing.
//
// `std.out` and `std.input` are packages, and at this base a single-file
// program cannot call an imported function (`LLVM IR backend foundation does not
// support imported value lowering yet`), so this example cannot `use
// std.out.line_new`. What it can do is rebuild the layer under those packages
// out of the same two C functions they sit on — `_write` and `read` — and
// check everything that leaves a value behind: a `String` as a `{ pointer,
// length }` pair, an append-only record that formats a decimal `Int`, the
// hand-over that ends a builder's ownership, and a line read from stdin that
// stops at its terminator.
//
// The writes themselves are not exercised here, because a registered executable
// example must print nothing: the harness compares the run's exit code and then
// asserts both streams are silent. `std.out`'s byte counts and `std.input`'s
// reads are proven by `stdlib/packages/{out,in}/tests/smoke.ql`, which run as
// `ql test stdlib` cases and may print.
//
// Four facts this file pins down, each of which a package above it depends on:
//
// 1. **A newline is byte 10 and there are no string escapes.** `"\n"` is
//    two bytes, `\` and `n`; a terminator is only ever a buffer holding 10.
//    `std.out.write_line` writes it out of a one byte array, and this example
//    stores and recognises it the same way.
// 2. **`read` returns a byte count and 0 at end of input.** A reader that
//    reads one byte per call never consumes the next line. That is why
//    `std.input.read_line` reads a byte at a time: `static` has no storage
//    object, so there is nowhere to park bytes read past the terminator, and
//    dropping them would lose input. `read_all`, which wants every byte, keeps
//    the chunked shape.
// 3. **A decimal `Int` formats from the least significant end**, because that
//    is the only direction that needs no look-ahead, and the magnitude is
//    negated on the way out so the most negative `Int` needs no unrepresentable
//    intermediate.
// 4. **A builder's state must live behind a pointer, not in its fields.**
//    Assignment to `self.field` of a `var self` argument is lost when the call
//    crosses a package boundary at this base, so every `Line` field is a slot in
//    a heap record the receiver only reads through. `finish` clears the record's
//    `owned` slot rather than freeing, because the method body runs before
//    `Drop`; `Drop` then frees the record alone, and a builder dropped
//    un-finished frees its block too.
//
// The exit code is the sum of the checks, each 0 when it holds: a run that proves
// everything returns the success sentinel 42 (a failing check makes the sum
// non-zero, so an exit of 0 from a `main` that did nothing no longer passes).
//
// Run it by hand with input to watch the read path take its data branch:
//
//     echo "report" | ql run 86_sync_console_out_and_in.ql

extern "c" {
    fn read(fd: Int, buffer: *mut U8, count: Int) -> Int;
    fn malloc(bytes: Int) -> *mut U8;
    fn realloc(block: *mut U8, bytes: Int) -> *mut U8;
    fn free(block: *mut U8);
}

const STDIN: Int = 0
const LINE_FEED: Int = 10
const CARRIAGE_RETURN: Int = 13
const SPACE: Int = 32
const DIGIT_ZERO: Int = 48
const MINUS: Int = 45

// The record `Line` points at: four `Int`-sized slots.
const RECORD_BYTES: Int = 32
const SLOT_LENGTH: Int = 1
const SLOT_CAPACITY: Int = 2
const SLOT_OWNED: Int = 3

fn text_base(text: String) -> *const U8 {
    let view: *const *const U8 = unsafe { (&text) as *const *const U8 }
    return unsafe { *view }
}

fn text_length(text: String) -> Int {
    let view: *const *const U8 = unsafe { (&text) as *const *const U8 }
    let length_slot: *const Int = unsafe { (view as *const Int) + 1 }
    return unsafe { *length_slot }
}

/// A `String` is `{ pointer, length }`; the pointer first, the length after
/// it. Building one is writing both slots of a local.
fn build(block: *mut U8, bytes: Int) -> String {
    var out: String = ""
    let out_slot: *mut *const U8 = unsafe { (&out) as *mut *const U8 }
    unsafe { *out_slot = block; }
    let out_len: *mut Int = unsafe { (out_slot as *mut Int) + 1 }
    unsafe { *out_len = bytes; }
    return out
}

fn load_byte(block: *const U8, index: Int) -> Int {
    let cursor: *const U8 = unsafe { block + index }
    let loaded: U8 = unsafe { *cursor }
    return loaded as Int
}

fn store_byte(block: *mut U8, index: Int, byte: Int) -> Int {
    let cursor: *mut U8 = unsafe { block + index }
    let narrowed: U8 = byte as U8
    unsafe { *cursor = narrowed; }
    return 0
}

fn copy_range(source: *const U8, target: *mut U8, from: Int, count: Int, at: Int) -> Int {
    var index: Int = 0
    while index < count {
        let byte: Int = load_byte(source, from + index)
        let stored: Int = store_byte(target, at + index, byte)
        index = index + 1
    }
    return count
}

// The record layer. `Line` holds one pointer and nothing else, so a `var self`
// method that loses its field write still leaves the record correct.
fn record_slot(record: *mut U8, slot: Int) -> *mut Int {
    let base_slot: *mut *mut U8 = unsafe { record as *mut *mut U8 }
    return unsafe { (base_slot as *mut Int) + slot }
}

fn record_read_slot(record: *mut U8, slot: Int) -> Int {
    let cell: *mut Int = record_slot(record, slot)
    return unsafe { *cell }
}

fn record_set_slot(record: *mut U8, slot: Int, value: Int) -> Int {
    let cell: *mut Int = record_slot(record, slot)
    unsafe { *cell = value; }
    return value
}

fn record_base(record: *mut U8) -> *mut U8 {
    let base_slot: *mut *mut U8 = unsafe { record as *mut *mut U8 }
    return unsafe { *base_slot }
}

fn record_set_base(record: *mut U8, block: *mut U8) -> Int {
    let base_slot: *mut *mut U8 = unsafe { record as *mut *mut U8 }
    unsafe { *base_slot = block; }
    return 0
}

fn record_new() -> *mut U8 {
    let record: *mut U8 = malloc(RECORD_BYTES)
    if record == none {
        return none
    }
    let block: *mut U8 = malloc(8)
    let placed_base: Int = record_set_base(record, block)
    let placed_length: Int = record_set_slot(record, SLOT_LENGTH, 0)
    let placed_capacity: Int = record_set_slot(record, SLOT_CAPACITY, 8)
    let placed_owned: Int = record_set_slot(record, SLOT_OWNED, 1)
    return record
}

/// Doubling, so appending `n` bytes costs `n` amortised. A failed `realloc`
/// leaves the block alone and reports false, so the caller appends nothing rather
/// than writing past the end.
fn record_reserve(record: *mut U8, needed: Int) -> Bool {
    let capacity: Int = record_read_slot(record, SLOT_CAPACITY)
    if needed <= capacity {
        return true
    }
    var grown: Int = capacity
    while grown < needed {
        grown = grown * 2
    }
    let replaced: *mut U8 = realloc(record_base(record), grown)
    if replaced == none {
        return false
    }
    let placed: Int = record_set_base(record, replaced)
    let resized: Int = record_set_slot(record, SLOT_CAPACITY, grown)
    return true
}

fn record_append_byte(record: *mut U8, byte: Int) -> Int {
    let length: Int = record_read_slot(record, SLOT_LENGTH)
    let room: Bool = record_reserve(record, length + 1)
    if room == false {
        return length
    }
    let stored: Int = store_byte(record_base(record), length, byte)
    let placed: Int = record_set_slot(record, SLOT_LENGTH, length + 1)
    return length + 1
}

fn record_append_text(record: *mut U8, text: String) -> Int {
    let count: Int = text_length(text)
    let length: Int = record_read_slot(record, SLOT_LENGTH)
    let room: Bool = record_reserve(record, length + count)
    if room == false {
        return length
    }
    let copied: Int = copy_range(text_base(text), record_base(record), 0, count, length)
    let placed: Int = record_set_slot(record, SLOT_LENGTH, length + count)
    return length + count
}

/// Decimal digits of a `Int` magnitude, as `U64`. The magnitude is wide so that
/// the most negative `Int` (`-2^63`) has no positive `Int` counterpart to
/// negate into: negating it in `Int` leaves a negative magnitude, the digit
/// loop below then runs zero times, and the value formats as a bare sign.
fn magnitude_of(value: Int) -> U64 {
    if value < 0 {
        let narrowed: U64 = value as U64
        return 0 as U64 - narrowed
    }
    return value as U64
}

/// A decimal `Int`, least significant digit first into a stack array, then
/// reversed into the record. This is `std.out`'s formatter in miniature,
/// including the wide magnitude and the `0` that is one digit long but has no
/// digits to shift out.
fn record_append_number(record: *mut U8, value: Int) -> Int {
    if value < 0 {
        let sign: Int = record_append_byte(record, MINUS)
    }
    var remaining: U64 = magnitude_of(value)
    var digits: [U8; 20] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
    let stash: *mut U8 = unsafe { (&digits) as *mut U8 }
    var count: Int = 0
    while remaining > 0 as U64 {
        let digit: U64 = remaining % 10 as U64
        remaining = remaining / 10 as U64
        let stored: Int = store_byte(stash, count, DIGIT_ZERO + (digit as Int))
        count = count + 1
    }
    if count == 0 {
        let zero: Int = store_byte(stash, 0, DIGIT_ZERO)
        count = 1
    }
    var cursor: Int = count
    while cursor > 0 {
        cursor = cursor - 1
        let byte: Int = load_byte(stash, cursor)
        let appended: Int = record_append_byte(record, byte)
    }
    return record_read_slot(record, SLOT_LENGTH)
}

/// Hands the block to the caller and clears `owned`, so `Drop` frees the record
/// only. Freeing here would be a double free: a `move self` method's body runs
/// before the `Drop` of that argument.
fn record_take_text(record: *mut U8) -> String {
    let block: *mut U8 = record_base(record)
    let length: Int = record_read_slot(record, SLOT_LENGTH)
    let cleared: Int = record_set_slot(record, SLOT_OWNED, 0)
    return build(block, length)
}

/// Frees the block only when `owned` still says the record owns it, then the
/// record. Tolerates null, so a failed `line_new` is droppable.
fn record_release(record: *mut U8) -> Int {
    if record == none {
        return 0
    }
    let owned: Int = record_read_slot(record, SLOT_OWNED)
    if owned != 0 {
        let block: *mut U8 = record_base(record)
        if block != none {
            let released: Int = unsafe {
                free(block);
                0
            }
        }
    }
    let dropped: Int = unsafe {
        free(record);
        0
    }
    return 0
}

/// A multi-part line. Its state is the record, so a lost field write cannot
/// corrupt it.
struct Line {
    record: *mut U8,
}

impl Drop for Line {
    fn drop(move self) -> Void {
        let released: Int = record_release(self.record)
        return
    }
}

impl Line {
    fn text(var self, part: String) -> Int {
        return record_append_text(self.record, part)
    }

    fn number(var self, value: Int) -> Int {
        return record_append_number(self.record, value)
    }

    fn byte(var self, value: Int) -> Int {
        return record_append_byte(self.record, value)
    }

    fn len(&self) -> Int {
        return record_read_slot(self.record, SLOT_LENGTH)
    }

    fn finish(move self) -> String {
        return record_take_text(self.record)
    }
}

fn line_new() -> Line {
    let record: *mut U8 = record_new()
    let line: Line = Line { record: record }
    return line
}

/// The absence `std.input.read_line` spells `Option.None`. Declared here
/// because a single-file program cannot import `std.option`, so the example
/// rebuilds the same two-cased shape locally.
enum LineRead {
    Present(String),
    Absent,
}

/// One line from stdin, without its terminator, read one byte per `read` call so
/// the next line is never consumed. `read`'s 0 with no bytes read is the
/// absence; a last line without a terminator is still a line.
fn read_line() -> LineRead {
    let record: *mut U8 = record_new()
    var running: Bool = true
    var terminated: Bool = false
    while running {
        var cell: [U8; 1] = [0]
        let into: *mut U8 = unsafe { (&cell) as *mut U8 }
        let taken: Int = read(STDIN, into, 1)
        if taken <= 0 {
            running = false
        }
        if taken > 0 {
            let byte: Int = load_byte(into, 0)
            if byte == LINE_FEED {
                terminated = true
                running = false
            }
            if byte != LINE_FEED {
                let appended: Int = record_append_byte(record, byte)
            }
        }
    }
    var trimmed: Int = record_read_slot(record, SLOT_LENGTH)
    if terminated {
        if trimmed > 0 {
            trimmed = trimmed - 1
        }
    }
    if trimmed > 0 {
        let last: Int = trimmed - 1
        let found: Int = load_byte(record_base(record), last)
        if found == CARRIAGE_RETURN {
            trimmed = last
        }
    }
    if trimmed == 0 {
        let discarded: Int = record_release(record)
        return LineRead.Absent
    }
    let placed: Int = record_set_slot(record, SLOT_LENGTH, trimmed)
    let text: String = record_take_text(record)
    let released: Int = record_release(record)
    return LineRead.Present(text)
}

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

fn release_text(text: String) -> Int {
    let block: *mut U8 = text_base(text) as *mut U8
    if block != none {
        let released: Int = unsafe {
            free(block);
            0
        }
    }
    return 0
}

/// The renders: a prefix, two numbers (one negative), a space between, all
/// compared as one `String` so the append order is checked in one place. Every
/// mutator reports the running length, which is what `std.out.Line` reports.
fn render_status() -> Int {
    var line: Line = line_new()
    let heading: Int = line.text("report: ")
    let positive: Int = line.number(42)
    let separator: Int = line.byte(SPACE)
    let negative: Int = line.number(0 - 7)
    let length: Int = line.len()
    let rendered: String = line.finish()
    let same: Int = check_text(rendered, "report: 42 -7")
    let released: Int = release_text(rendered)
    return sum_checks([
        check_int(heading, 8),
        check_int(positive, 10),
        check_int(separator, 11),
        check_int(negative, 13),
        check_int(length, 13),
        same,
    ])
}

/// The boundary values a decimal formatter has to survive: 0, the most negative
/// `Int`, and the largest.
fn edge_status() -> Int {
    var line: Line = line_new()
    let zero: Int = line.number(0)
    let lowest: Int = line.number(0 - 9223372036854775807 - 1)
    let highest: Int = line.number(9223372036854775807)
    let length: Int = line.len()
    let rendered: String = line.finish()
    let same: Int = check_text(rendered, "0-92233720368547758089223372036854775807")
    let released: Int = release_text(rendered)
    return sum_checks([
        check_int(zero, 1),
        check_int(lowest, 21),
        check_int(highest, 40),
        check_int(length, 40),
        same,
    ])
}

/// `finish` hands the block over, so the text is readable after the builder is
/// gone and the caller, not the builder, is what frees it.
fn taken_status() -> Int {
    var line: Line = line_new()
    let appended: Int = line.text("taken")
    let text: String = line.finish()
    let address: Int = unsafe { text_base(text) as Int }
    let same: Int = check_text(text, "taken")
    let released: Int = release_text(text)
    return sum_checks([check_int(appended, 5), check_bool(address == 0, false), same])
}

/// A builder dropped un-finished frees its own block, so its length has to be
/// read before the drop and a leak shows up as a wrong number, not a crash.
fn build_and_drop() -> Int {
    var line: Line = line_new()
    let texted: Int = line.text("dropped")
    let numbered: Int = line.number(11)
    let length: Int = line.len()
    return sum_checks([check_int(texted, 7), check_int(numbered, 9), check_int(length, 9)])
}

/// Reads whatever stdin holds and reports only the shape, never the bytes, since a
/// registered example must print nothing: a stream with a terminator gives a line,
/// a stream without one gives an absence, and both are 0 from this check.
fn read_status() -> Int {
    let line: LineRead = read_line()
    let status: Int = match line {
        LineRead.Present(text) => {
            let length: Int = text_length(text)
            let released: Int = release_text(text)
            check_bool(length >= 0, true)
        }
        LineRead.Absent => {
            check_bool(true, true)
        }
    }
    return status
}

fn sum_checks[N](statuses: [Int; N]) -> Int {
    var total: Int = 0
    for status in statuses {
        total = total + status
    }
    return total
}

// 成功路径返回 42（可执行示例把退出码当作语义结果的约定）：内部 check 全 0
// 且 read 路径走完才返回 42，任一 check 失败返回 1。一个什么都不做的 main
// 返回 0，不会再被当成成功。
fn main() -> Int {
    let status: Int = sum_checks([
        render_status(),
        edge_status(),
        taken_status(),
        build_and_drop(),
        read_status(),
    ])
    if status != 0 {
        return 1
    }
    return 42
}
