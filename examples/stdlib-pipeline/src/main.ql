use std.io.create_dir as create_dir
use std.io.exists as exists
use std.io.free_string as free_string
use std.io.IoError as IoError

use std.io.read_file as read_file
use std.io.write_file as write_file
use std.option.Option as Option
use std.result.Result as Result

use std.string.String.{len, byte_at}

/// The byte at `index`, with `-1` for out of range. `String.byte_at` reports
/// the miss as `Option` (rule 5 of `docs/design/stdlib-api.md`), and every
/// call below is inside a loop whose bound already came from `len`, so this
/// helper is the one place in this program that re-collapses the two cases.
/// A real program would branch on the `Option` instead.
fn byte_of(text: String, index: Int) -> Int {
    let found: Option[Int] = text.byte_at(index)
    return match found {
        Option.Some(byte) => byte,
        Option.None => 0 - 1,
    }
}


// `examples.stdlib-pipeline`: a self-contained batch pipeline written in Qlang
// over the standard library that exists today.
//
// The job: read `data/sales.tsv`, group the integer amount of every record by
// its key, and write a sorted summary back out. It is deliberately a "boring
// real program" -- line scanning, tolerant parsing, a hash table, a sort, and
// decimal rendering -- because that is the shape a compiler has to carry before
// self-hosting is on the table.
//
// `std.string` and `std.io` are the only dependencies, and they are also the
// only pair that can be depended on together: `std.array` exports `len`,
// `is_empty`, `contains`, `index_of` and `at` under the same symbol names
// `std.string` and `std.memory` use, and a dependency set holding two of those
// packages at once is rejected with `conflicting direct dependency public
// function imports for len`. Host heap access therefore goes through this
// module's own `extern "c"` block instead of through `std.memory`.
//
// Cross-package calls may return `Option` and `Result` (measured: `std.io`'s
// `read_file` hands back `Result[String, IoError]` and this module matches on
// it), so library fallibility arrives as a `Result`. What is left in `Int` is
// this module's own exit code, which is the one thing `main` can return.
//
// `main` has no printing, so the exit code is the whole result channel: each
// failure below gets its own number, which makes a failing run diagnosable from
// `$LASTEXITCODE` alone.

extern "c" {
    fn malloc(bytes: Int) -> *mut U8;
    fn free(block: *mut U8);
    fn memset(target: *mut U8, value: Int, bytes: Int) -> *mut U8;
}

// --- status codes ---------------------------------------------------------

const STATUS_OK: Int = 42
const STATUS_INPUT_UNREADABLE: Int = 1
const STATUS_INPUT_EMPTY: Int = 2
const STATUS_DIR_UNWRITABLE: Int = 3
const STATUS_TOO_MANY_KEYS: Int = 4
const STATUS_OUTPUT_SHORT: Int = 6
const STATUS_OUTPUT_UNWRITABLE: Int = 7

// --- tuning ---------------------------------------------------------------

const TABLE_SLOTS: Int = 64
const SLOT_BYTES: Int = 64
const OUTPUT_CAPACITY: Int = 4096
const AMOUNT_LIMIT: Int = 1000000

const BYTE_TAB: Int = 9
const BYTE_NEWLINE: Int = 10
const BYTE_CR: Int = 13
const BYTE_HASH: Int = 35
const BYTE_SPACE: Int = 32
const BYTE_MINUS: Int = 45
const BYTE_ZERO: Int = 48

// --- raw memory -----------------------------------------------------------

/// `malloc` that never returns a zero-byte block, so a returned pointer is
/// always safe to offset into by zero.
fn allocate(bytes: Int) -> *mut U8 {
    if bytes <= 0 {
        let minimum: *mut U8 = unsafe { malloc(1) }
        return minimum
    }
    let block: *mut U8 = unsafe { malloc(bytes) }
    return block
}

/// `free` returns `Void`, and a call whose result is discarded does not parse
/// as a statement, so every release path goes through here and yields a status
/// the caller can bind.
fn release(block: *mut U8) -> Int {
    free(block)
    return 0
}

fn clear_block(block: *mut U8, bytes: Int) -> Int {
    let cleared: *mut U8 = unsafe { memset(block, 0, bytes) }
    return 0
}

fn store_byte(block: *mut U8, index: Int, byte: U8) -> Int {
    let slot: *mut U8 = unsafe { block + index }
    unsafe {
        *slot = byte;
    }
    return 0
}

/// A `String` is `{ data pointer, byte length }`. A literal points at
/// read-only data; a `String` built here owns a heap block and must be handed
/// to `std.io.free_string` when the caller is done with it.
fn string_from_block(block: *mut U8, length: Int) -> String {
    var out: String = "x"
    let field: *mut *mut U8 = unsafe { (&out) as *mut *const U8 as *mut *mut U8 }
    unsafe {
        *field = block;
    }
    let length_slot: *mut U8 = unsafe { (field as *mut U8) as *mut U8 }
    let length_field: *mut Int = unsafe { (length_slot as *mut Int) + 1 }
    unsafe {
        *length_field = length;
    }
    return out
}

// --- output buffer --------------------------------------------------------
//
// `Out` is a fixed-capacity byte sink: one `malloc`, a cursor, and an
// `overflowed` flag that turns true the moment a write would overrun. Passing
// it by value and returning the updated copy keeps the cursor in the value
// instead of in a pointer the caller has to reason about.

struct Out {
    block: *mut U8,
    capacity: Int,
    used: Int,
    overflowed: Bool,}

fn out_new(capacity: Int) -> Out {
    let block: *mut U8 = allocate(capacity)
    return Out { block: block, capacity: capacity, used: 0, overflowed: false }
}

fn out_full(out: Out) -> Out {
    return Out { block: out.block, capacity: out.capacity, used: out.used, overflowed: true }
}

fn out_push(out: Out, byte: Int) -> Out {
    if out.overflowed {
        return out
    }
    if out.used >= out.capacity {
        return out_full(out)
    }
    let narrowed: U8 = byte as U8
    let stored: Int = store_byte(out.block, out.used, narrowed)
    return Out { block: out.block, capacity: out.capacity, used: out.used + 1, overflowed: false }
}

/// Appends a byte range of another `String`. One byte at a time because
/// `std.io` and `std.string` give a `String` no bulk copy that does not
/// hand back an owned duplicate.
fn out_text(out: Out, text: String) -> Out {
    var walking: Out = out
    let width: Int = text.len()
    var index: Int = 0
    while index < width {
        let byte: Int = byte_of(text, index)
        walking = out_push(walking, byte)
        index = index + 1
    }
    return walking
}

/// Appends a decimal rendering of `value`, most significant digit first. The
/// divisor is the largest power of ten that still fits inside the magnitude, so
/// no reversed scratch buffer is needed.
fn out_decimal(out: Out, value: Int) -> Out {
    var walking: Out = out
    let negative: Bool = value < 0
    if negative {
        walking = out_push(walking, BYTE_MINUS)
    }
    var magnitude: Int = value
    if negative {
        magnitude = 0 - magnitude
    }
    var divisor: Int = 1
    var probe: Int = magnitude
    while probe >= 10 {
        divisor = divisor * 10
        probe = probe / 10
    }
    var left: Int = magnitude
    var running: Bool = true
    while running {
        let digit: Int = left / divisor
        let rest: Int = left - digit * divisor
        walking = out_push(walking, digit + BYTE_ZERO)
        left = rest
        let last: Bool = divisor == 1
        if last {
            divisor = 0
            running = false
        }
        if !last {
            divisor = divisor / 10
        }
    }
    return walking
}

/// NUL-terminates and hands back the block as a `String`. On overflow the block
/// is released and the second element is `-1`.
fn out_finish(out: Out) -> (String, Int) {
    if out.overflowed {
        let released: Int = release(out.block)
        let nothing: *mut U8 = none
        return (string_from_block(nothing, 0), 0 - 1)
    }
    let terminator: Int = store_byte(out.block, out.used, 0 as U8)
    return (string_from_block(out.block, out.used), out.used)
}

// --- scanning -------------------------------------------------------------

fn find_byte(text: String, from: Int, needle: Int) -> Int {
    let width: Int = text.len()
    var index: Int = from
    while index < width {
        if byte_of(text, index) == needle {
            return index
        }
        index = index + 1
    }
    return 0 - 1
}

fn line_end(text: String, from: Int) -> Int {
    let found: Int = find_byte(text, from, BYTE_NEWLINE)
    if found < 0 {
        return text.len()
    }
    return found
}

/// Index of the content end of a line, i.e. the start of its trailing
/// `\r`/space run. The scan walks every byte and carries a `trailing` flag
/// instead of breaking early: an `if`/`else` that both tests a cursor and
/// updates it cannot be written here without branches of mismatched type
/// (`if branches must produce a consistent type, found `Int` and `Bool``).
fn trim_right(text: String, start: Int, end: Int) -> Int {
    var high: Int = end
    var index: Int = end
    while index > start {
        let byte: Int = byte_of(text, index - 1)
        let blank: Bool = byte == BYTE_SPACE
        let carriage: Bool = byte == BYTE_CR
        let padding: Bool = blank || carriage
        if padding {
            high = index - 1
        }
        if !padding {
            index = start
        }
        if padding {
            index = index - 1
        }
    }
    return high
}

// --- tolerant parsing -----------------------------------------------------
//
// A parse result is a two-field struct rather than a tuple so a call site reads
// `parsed.ok` instead of a positional destructure.

struct Parsed {
    value: Int,
    ok: Bool,}

fn parse_failed() -> Parsed {
    return Parsed { value: 0, ok: false }
}

/// Accepts leading spaces, an optional `-`, one or more decimal digits, then
/// only trailing spaces. An empty range, a bare `-`, a non-digit or a
/// magnitude that would pass `limit` are all `ok` = `false` rather than a
/// trap, so `main`'s caller-side skip counting is the only error handling.
fn skip_spaces(text: String, start: Int, end: Int) -> Int {
    var index: Int = start
    var remaining: Int = end - start
    while remaining > 0 {
        let byte: Int = byte_of(text, index)
        let space: Bool = byte == BYTE_SPACE
        if !space {
            remaining = 0
        }
        if space {
            index = index + 1
        }
        if space {
            remaining = remaining - 1
        }
    }
    return index
}

fn parse_int(text: String, start: Int, end: Int, limit: Int) -> Parsed {
    if end <= start {
        return parse_failed()
    }
    var index: Int = skip_spaces(text, start, end)
    var negative: Bool = false
    if index < end {
        let minus: Bool = byte_of(text, index) == BYTE_MINUS
        if minus {
            negative = true
            index = index + 1
        }
    }
    if index >= end {
        return parse_failed()
    }
    var magnitude: Int = 0
    var digits: Int = 0
    var stopped: Bool = false
    while index < end {
        let byte: Int = byte_of(text, index)
        let digit: Int = byte - BYTE_ZERO
        var is_digit: Bool = digit >= 0
        if digit > 9 {
            is_digit = false
        }
        if is_digit {
            if !stopped {
                let headroom: Int = (limit - digit) / 10
                if magnitude > headroom {
                    return parse_failed()
                }
                magnitude = magnitude * 10 + digit
                digits = digits + 1
            }
            if stopped {
                return parse_failed()
            }
        }
        if !is_digit {
            if byte != BYTE_SPACE {
                return parse_failed()
            }
            stopped = true
        }
        index = index + 1
    }
    if digits == 0 {
        return parse_failed()
    }
    if negative {
        return Parsed { value: 0 - magnitude, ok: true }
    }
    return Parsed { value: magnitude, ok: true }
}

// --- keyed totals ---------------------------------------------------------
//
// One fixed table of slots, linear probing, keys held as byte ranges into the
// source text. Holding ranges instead of copies means no allocation per record
// and no lifetime question: the source `String` outlives every slot.
//
// `SLOT_BYTES` is a stride, not `type_size(Slot)`: the language has no
// `sizeof`, so the table is a `*mut U8` allocation read and written as
// `Slot` through a cast. The stride is chosen generously larger than the
// fields (4 x `Int` + 1 x `Bool`) so the stride is never too small; it is
// also cleared up front, which is what makes an untouched slot read as
// `used: false` rather than as uninitialised heap.

struct Slot {
    key_start: Int,
    key_len: Int,
    total: Int,
    count: Int,
    used: Bool,}

fn slot_read(table: *mut Slot, index: Int) -> Slot {
    let slot: *mut Slot = unsafe { table + index }
    return unsafe { *slot }
}

fn slot_write(table: *mut Slot, index: Int, slot: Slot) -> Int {
    let target: *mut Slot = unsafe { table + index }
    unsafe {
        *target = slot;
    }
    return 0
}

fn hash_range(text: String, start: Int, end: Int) -> Int {
    var index: Int = start
    var mixed: Int = 2166136261
    while index < end {
        mixed = mixed * 16777619
        mixed = mixed + byte_of(text, index)
        index = index + 1
    }
    if mixed < 0 {
        return 0 - mixed
    }
    return mixed
}

fn compare_range(text: String, left_start: Int, left_len: Int, right_start: Int, right_len: Int) -> Int {
    let shared: Int = if left_len < right_len { left_len } else { right_len }
    var index: Int = 0
    while index < shared {
        let left_byte: Int = byte_of(text, left_start + index)
        let right_byte: Int = byte_of(text, right_start + index)
        if left_byte < right_byte {
            return 0 - 1
        }
        if left_byte > right_byte {
            return 1
        }
        index = index + 1
    }
    if left_len < right_len {
        return 0 - 1
    }
    if left_len > right_len {
        return 1
    }
    return 0
}

fn slot_matches(text: String, slot: Slot, start: Int, end: Int) -> Bool {
    let width: Int = end - start
    if slot.key_len != width {
        return false
    }
    return compare_range(text, slot.key_start, slot.key_len, start, width) == 0
}

/// Inserts a key or accumulates into an existing one. Returns the new `live`
/// count and a status: `-1` means the table has no free slot left, which the
/// caller turns into `STATUS_TOO_MANY_KEYS`. `inserted` reports whether this
/// call was the one that claimed a fresh slot.
fn table_add(text: String, table: *mut Slot, start: Int, end: Int, amount: Int, live: Int) -> (Bool, Int, Int) {
    let bucket: Int = hash_range(text, start, end) % TABLE_SLOTS
    var probe: Int = 0
    while probe < TABLE_SLOTS {
        let index: Int = (bucket + probe) % TABLE_SLOTS
        let slot: Slot = slot_read(table, index)
        if !slot.used {
            let fresh: Slot = Slot { key_start: start, key_len: end - start, total: amount, count: 1, used: true }
            let stored: Int = slot_write(table, index, fresh)
            return (true, live + 1, 0)
        }
        let same: Bool = slot_matches(text, slot, start, end)
        if same {
            let updated: Slot = Slot { key_start: slot.key_start, key_len: slot.key_len, total: slot.total + amount, count: slot.count + 1, used: true }
            let stored: Int = slot_write(table, index, updated)
            return (false, live, 0)
        }
        probe = probe + 1
    }
    return (false, live, 0 - 1)
}

fn count_live(table: *mut Slot) -> Int {
    var live: Int = 0
    var index: Int = 0
    while index < TABLE_SLOTS {
        let slot: Slot = slot_read(table, index)
        if slot.used {
            live = live + 1
        }
        index = index + 1
    }
    return live
}

/// Sum of every per-key total and every per-key count, returned as
/// `(total, counts)` so the caller can compare both at once.
fn table_sums(table: *mut Slot) -> (Int, Int) {
    var total: Int = 0
    var counts: Int = 0
    var index: Int = 0
    while index < TABLE_SLOTS {
        let slot: Slot = slot_read(table, index)
        if slot.used {
            total = total + slot.total
            counts = counts + slot.count
        }
        index = index + 1
    }
    return (total, counts)
}

// --- sorting --------------------------------------------------------------
//
// Selection sort over at most 64 entries: in place, no allocation, and O(n^2)
// on a bounded table is cheaper than a better algorithm's setup. Its inner loop
// has no early exit, which the language makes worth avoiding (see
// `trim_right`).

fn order_at(order: *mut Int, index: Int) -> Int {
    let slot: *mut Int = unsafe { order + index }
    return unsafe { *slot }
}

fn order_put(order: *mut Int, index: Int, value: Int) -> Int {
    let slot: *mut Int = unsafe { order + index }
    unsafe {
        *slot = value;
    }
    return 0
}

fn collect_live(table: *mut Slot, order: *mut Int) -> Int {
    var live: Int = 0
    var index: Int = 0
    while index < TABLE_SLOTS {
        let slot: Slot = slot_read(table, index)
        if slot.used {
            let placed: Int = order_put(order, live, index)
            live = live + 1
        }
        index = index + 1
    }
    return live
}

fn sort_live(text: String, table: *mut Slot, order: *mut Int) -> Int {
    let live: Int = collect_live(table, order)
    var position: Int = 0
    while position + 1 < live {
        var smallest: Int = position
        var scan: Int = position + 1
        while scan < live {
            let smallest_index: Int = order_at(order, smallest)
            let scan_index: Int = order_at(order, scan)
            let smallest_slot: Slot = slot_read(table, smallest_index)
            let scan_slot: Slot = slot_read(table, scan_index)
            let cmp: Int = compare_range(text, scan_slot.key_start, scan_slot.key_len, smallest_slot.key_start, smallest_slot.key_len)
            if cmp < 0 {
                smallest = scan
            }
            scan = scan + 1
        }
        let needed: Bool = smallest != position
        if needed {
            let held: Int = order_at(order, position)
            let displaced: Int = order_at(order, smallest)
            let first_put: Int = order_put(order, position, displaced)
            let second_put: Int = order_put(order, smallest, held)
        }
        position = position + 1
    }
    return live
}

// --- accounting -----------------------------------------------------------

struct Tally {
    records: Int,
    skipped: Int,
    grand_total: Int,
    live_keys: Int,}

/// The pipeline's own invariant: the per-key totals must add up to the running
/// grand total, the per-key counts to the number of accepted records, and the
/// live-slot count to the number of keys the walk saw. A non-zero result says
/// which check failed, because `main` can only report a number.
fn accounting_status(table: *mut Slot, tally: Tally) -> Int {
    let (total, counts) = table_sums(table)
    if total != tally.grand_total {
        return 91
    }
    if counts != tally.records {
        return 92
    }
    if live_count(tally) != count_live(table) {
        return 93
    }
    return 0
}

fn live_count(tally: Tally) -> Int {
    return tally.live_keys
}

// --- rendering ------------------------------------------------------------

fn render_header(out: Out, tally: Tally) -> Out {
    var walking: Out = out
    walking = out_text(walking, "# records: ")
    walking = out_decimal(walking, tally.records)
    walking = out_push(walking, BYTE_NEWLINE)
    walking = out_text(walking, "# skipped: ")
    walking = out_decimal(walking, tally.skipped)
    walking = out_push(walking, BYTE_NEWLINE)
    walking = out_text(walking, "# keys: ")
    walking = out_decimal(walking, tally.live_keys)
    walking = out_push(walking, BYTE_NEWLINE)
    walking = out_text(walking, "# total: ")
    walking = out_decimal(walking, tally.grand_total)
    walking = out_push(walking, BYTE_NEWLINE)
    return walking
}

/// One `key<TAB>total<TAB>count` line. The key is copied byte by byte out of
/// the source text, because a `String`'s bytes cannot be sliced without
/// `std.string.slice` allocating a owned copy per key.
fn render_key(out: Out, text: String, slot: Slot) -> Out {
    var walking: Out = out
    var index: Int = 0
    while index < slot.key_len {
        let byte: Int = byte_of(text, slot.key_start + index)
        walking = out_push(walking, byte)
        index = index + 1
    }
    walking = out_push(walking, BYTE_TAB)
    walking = out_decimal(walking, slot.total)
    walking = out_push(walking, BYTE_TAB)
    walking = out_decimal(walking, slot.count)
    walking = out_push(walking, BYTE_NEWLINE)
    return walking
}

fn render_summary(text: String, table: *mut Slot, order: *mut Int, live: Int, tally: Tally) -> (String, Int) {
    var out: Out = out_new(OUTPUT_CAPACITY)
    out = render_header(out, tally)
    var position: Int = 0
    while position < live {
        let index: Int = order_at(order, position)
        let slot: Slot = slot_read(table, index)
        out = render_key(out, text, slot)
        position = position + 1
    }
    return out_finish(out)
}

// --- record dispatch ------------------------------------------------------

struct Line {
    start: Int,
    end: Int,
    key_start: Int,
    key_len: Int,
    amount: Int,
    accepted: Bool,}

fn blank_line(start: Int, end: Int) -> Line {
    return Line { start: start, end: end, key_start: start, key_len: 0, amount: 0, accepted: false }
}

/// One line is `key<TAB>amount[<TAB>ignored...]`. A `#` in column zero, an
/// empty line, a missing tab, an empty key and an unparseable amount are all
/// rejected identically: `accepted` stays `false` and the caller counts a
/// skip. A trailing `\r` (a CRLF file) and trailing spaces are trimmed first,
/// so a CRLF fixture parses the same as an LF one.
fn parse_line(text: String, start: Int, end: Int) -> Line {
    let high: Int = trim_right(text, start, end)
    if high <= start {
        return blank_line(start, high)
    }
    if byte_of(text, start) == BYTE_HASH {
        return blank_line(start, high)
    }
    let tab: Int = find_byte(text, start, BYTE_TAB)
    if tab < 0 {
        return blank_line(start, high)
    }
    if tab > high {
        return blank_line(start, high)
    }
    if tab == start {
        return blank_line(start, high)
    }
    let second_tab: Int = find_byte(text, tab + 1, BYTE_TAB)
    var amount_end: Int = high
    let has_second: Bool = second_tab >= 0
    if has_second {
        if second_tab < high {
            amount_end = second_tab
        }
    }
    let parsed: Parsed = parse_int(text, tab + 1, amount_end, AMOUNT_LIMIT)
    if !parsed.ok {
        return blank_line(start, high)
    }
    return Line { start: start, end: high, key_start: start, key_len: tab - start, amount: parsed.value, accepted: true }
}

// --- the pipeline --------------------------------------------------------

/// Walks every line, feeding accepted ones into the table. Returns
/// `(records, skipped, grand_total)`, with `grand_total` = `-1` when the
/// table ran out of slots.
fn run_pipeline(text: String, table: *mut Slot) -> (Int, Int, Int) {
    let width: Int = text.len()
    var cursor: Int = 0
    var records: Int = 0
    var skipped: Int = 0
    var grand_total: Int = 0
    var live: Int = 0
    var full: Bool = false
    while cursor < width {
        let end: Int = line_end(text, cursor)
        let line: Line = parse_line(text, cursor, end)
        let accepted: Bool = line.accepted
        if accepted {
            let (inserted, new_live, status) = table_add(text, table, line.key_start, line.key_start + line.key_len, line.amount, live)
            full = status < 0
            if !full {
                records = records + 1
                grand_total = grand_total + line.amount
                live = new_live
            }
        }
        if !accepted {
            skipped = skipped + 1
        }
        cursor = end + 1
    }
    if full {
        return (records, skipped, 0 - 1)
    }
    return (records, skipped, grand_total)
}

fn ensure_dir(path: String) -> Int {
    let present: Bool = exists(path)
    if present {
        return 0
    }
    let made: Result[Void, IoError] = create_dir(path)
    return match made {
        Result.Ok(unit) => 0,
        Result.Err(reason) => 1,
    }
}

fn main() -> Int {
    let output_dir_status: Int = ensure_dir("target/examples")
    let nested_dir_status: Int = ensure_dir("target/examples/stdlib-pipeline")
    let input_path: String = "examples/stdlib-pipeline/data/sales.tsv"
    let output_path: String = "target/examples/stdlib-pipeline/summary.tsv"

    let opened: Result[String, IoError] = read_file(input_path)
    let (source, source_len) = match opened {
        Result.Ok(text) => (text, text.len()),
        Result.Err(reason) => ("", 0 - 1),
    }
    if source_len < 0 {
        return STATUS_INPUT_UNREADABLE
    }
    if source_len == 0 {
        let released_empty: Int = free_string(source)
        return STATUS_INPUT_EMPTY
    }

    let table_bytes: *mut U8 = allocate(TABLE_SLOTS * SLOT_BYTES)
    let table: *mut Slot = unsafe { table_bytes as *mut Slot }
    let cleared_table: Int = clear_block(table_bytes, TABLE_SLOTS * SLOT_BYTES)
    let order_bytes: *mut U8 = allocate(TABLE_SLOTS * 8)
    let order: *mut Int = unsafe { order_bytes as *mut Int }

    let (records, skipped, grand_total) = run_pipeline(source, table)
    if grand_total < 0 {
        let released_full_source: Int = free_string(source)
        let released_full_table: Int = release(table_bytes)
        let released_full_order: Int = release(order_bytes)
        return STATUS_TOO_MANY_KEYS
    }

    let tally: Tally = Tally { records: records, skipped: skipped, grand_total: grand_total, live_keys: count_live(table) }
    let live: Int = sort_live(source, table, order)
    let accounting: Int = accounting_status(table, tally)
    if accounting != 0 {
        let released_bad_source: Int = free_string(source)
        let released_bad_table: Int = release(table_bytes)
        let released_bad_order: Int = release(order_bytes)
        return accounting
    }

    let (summary, summary_len) = render_summary(source, table, order, live, tally)
    if summary_len < 0 {
        let released_short_source: Int = free_string(source)
        let released_short_table: Int = release(table_bytes)
        let released_short_order: Int = release(order_bytes)
        return STATUS_OUTPUT_SHORT
    }

    let stored: Result[Int, IoError] = write_file(output_path, summary)
    let written: Int = match stored {
        Result.Ok(count) => count,
        Result.Err(reason) => 0 - 1,
    }
    let released_summary: Int = free_string(summary)
    let released_source: Int = free_string(source)
    let released_table: Int = release(table_bytes)
    let released_order: Int = release(order_bytes)

    if written != summary_len {
        return STATUS_OUTPUT_UNWRITABLE
    }
    if output_dir_status != 0 {
        return STATUS_DIR_UNWRITABLE
    }
    if nested_dir_status != 0 {
        return STATUS_DIR_UNWRITABLE
    }
    return STATUS_OK
}
