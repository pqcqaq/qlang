// `examples.stdlib-pipeline`: a self-contained batch pipeline written in Qlang
// over the standard library that exists today.
//
// The job: read `data/sales.tsv`, group the integer amount of every record by
// its key, and write a sorted summary back out. It is deliberately a "boring
// real program" -- line scanning, tolerant parsing, a hash table, a sort, and
// decimal rendering -- because that is the shape a compiler has to carry before
// self-hosting is on the table.
//
// The dependencies are the stdlib packages the job actually needs: `std.io`
// (the file system), `std.memory` (the slot table and the order array),
// `std.out` (`Line`, for rendering), `std.string` (byte indexing) and
// `std.option` (for the `Option` the other two packages' signatures mention).
// A dependency set's public names collide only when two packages export the
// same free function name, and these five do not overlap.
//
// `main` has no printing, so the exit code is the whole result channel: each
// failure below gets its own number, which makes a failing run diagnosable from
// `$LASTEXITCODE` alone.

use std.io.create_dir as create_dir
use std.io.exists as exists
use std.io.free_string as free_string
use std.io.read_file as read_file
use std.io.write_file as write_file
use std.memory as memory
// `Option` is not named anywhere in this file, but `std.out`'s bridged
// declarations spell `Option[Int]` (via `Line::write_out_line`), so the type
// has to be in scope for the bridge pass to run. Without it the whole
// `extend String` forwarder set is dropped and the errors appear at this file's
// `String` call sites as `unknown member `len` on type `String`` -- a
// misleading pointer, since `Option` is what is missing.
use std.option.Option as Option
use std.out.Line as Line
use std.out.line_new as line_new
use std.result.Result as Result
use std.string.String.{len, slice}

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
const OUTPUT_BUDGET: Int = 4096
const AMOUNT_LIMIT: Int = 1000000

const BYTE_TAB: Int = 9
const BYTE_NEWLINE: Int = 10
const BYTE_CR: Int = 13
const BYTE_HASH: Int = 35
const BYTE_SPACE: Int = 32
const BYTE_MINUS: Int = 45
const BYTE_ZERO: Int = 48

// --- layout ---------------------------------------------------------------
//
// The table is one zeroed heap block of `TABLE_SLOTS` `Slot`s. `sizeof(Slot)`
// is both the element stride and the size handed to `memory.alloc_zeroed_bytes`,
// so the two cannot drift apart, and every untouched slot reads as
// `used: false` rather than as uninitialised heap.

struct Slot {
    key_start: Int,
    key_len: Int,
    total: Int,
    count: Int,
    used: Bool,}

fn slot_at(table: *mut Slot, index: Int) -> *mut Slot {
    return unsafe {
        table + index
    }
}

fn slot_read(table: *mut Slot, index: Int) -> Slot {
    return memory.read(slot_at(table, index))
}

fn slot_write(table: *mut Slot, index: Int, slot: Slot) -> Void {
    memory.write(slot_at(table, index), slot)
    return
}

fn order_at(order: *mut Int, index: Int) -> Int {
    return memory.read(unsafe { order + index })
}

fn order_put(order: *mut Int, index: Int, value: Int) -> Void {
    memory.write(unsafe { order + index }, value)
    return
}

// --- scanning -------------------------------------------------------------
//
// `text[index]` is the byte at `index` as an `Int` in `0..=255`, so every
// scan below compares bytes directly, and every bound comes from `len`.

fn find_byte(text: String, from: Int, needle: Int) -> Int {
    let width: Int = text.len()
    var index: Int = from
    while index < width {
        if text[index] == needle {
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
/// `\r`/space run.
fn trim_right(text: String, start: Int, end: Int) -> Int {
    var high: Int = end
    while high > start {
        let byte: Int = text[high - 1]
        let blank: Bool = byte == BYTE_SPACE || byte == BYTE_CR
        if !blank {
            break
        }
        high = high - 1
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

fn skip_spaces(text: String, start: Int, end: Int) -> Int {
    var index: Int = start
    while index < end {
        if text[index] != BYTE_SPACE {
            break
        }
        index = index + 1
    }
    return index
}

/// Accepts leading spaces, an optional `-`, one or more decimal digits, then
/// only trailing spaces. An empty range, a bare `-`, a non-digit or a
/// magnitude that would pass `limit` are all `ok` = `false` rather than a
/// trap, so the caller's skip counting is the only error handling.
fn parse_int(text: String, start: Int, end: Int, limit: Int) -> Parsed {
    if end <= start {
        return parse_failed()
    }
    var index: Int = skip_spaces(text, start, end)
    var negative: Bool = false
    if index < end {
        if text[index] == BYTE_MINUS {
            negative = true
            index = index + 1
        }
    }
    var magnitude: Int = 0
    var digits: Int = 0
    while index < end {
        let digit: Int = text[index] - BYTE_ZERO
        let is_digit: Bool = digit >= 0 && digit <= 9
        if !is_digit {
            break
        }
        let headroom: Int = (limit - digit) / 10
        if magnitude > headroom {
            return parse_failed()
        }
        magnitude = magnitude * 10 + digit
        digits = digits + 1
        index = index + 1
    }
    if digits == 0 {
        return parse_failed()
    }
    if skip_spaces(text, index, end) != end {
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

fn hash_range(text: String, start: Int, end: Int) -> Int {
    var index: Int = start
    var mixed: Int = 2166136261
    while index < end {
        mixed = mixed * 16777619
        mixed = mixed + text[index]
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
        let left_byte: Int = text[left_start + index]
        let right_byte: Int = text[right_start + index]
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
/// caller turns into `STATUS_TOO_MANY_KEYS`.
fn table_add(text: String, table: *mut Slot, start: Int, end: Int, amount: Int, live: Int) -> (Int, Int) {
    let bucket: Int = hash_range(text, start, end) % TABLE_SLOTS
    var probe: Int = 0
    while probe < TABLE_SLOTS {
        let index: Int = (bucket + probe) % TABLE_SLOTS
        let slot: Slot = slot_read(table, index)
        if !slot.used {
            slot_write(table, index, Slot { key_start: start, key_len: end - start, total: amount, count: 1, used: true })
            return (live + 1, 0)
        }
        if slot_matches(text, slot, start, end) {
            slot_write(table, index, Slot { key_start: slot.key_start, key_len: slot.key_len, total: slot.total + amount, count: slot.count + 1, used: true })
            return (live, 0)
        }
        probe = probe + 1
    }
    return (live, 0 - 1)
}

fn count_live(table: *mut Slot) -> Int {
    var live: Int = 0
    var index: Int = 0
    while index < TABLE_SLOTS {
        if slot_read(table, index).used {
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
// on a bounded table is cheaper than a better algorithm's setup. `order` holds
// the slot indices in output order.

fn collect_live(table: *mut Slot, order: *mut Int) -> Int {
    var live: Int = 0
    var index: Int = 0
    while index < TABLE_SLOTS {
        if slot_read(table, index).used {
            order_put(order, live, index)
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
            let smallest_slot: Slot = slot_read(table, order_at(order, smallest))
            let scan_slot: Slot = slot_read(table, order_at(order, scan))
            let cmp: Int = compare_range(text, scan_slot.key_start, scan_slot.key_len, smallest_slot.key_start, smallest_slot.key_len)
            if cmp < 0 {
                smallest = scan
            }
            scan = scan + 1
        }
        if smallest != position {
            let held: Int = order_at(order, position)
            order_put(order, position, order_at(order, smallest))
            order_put(order, smallest, held)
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
    if tally.live_keys != count_live(table) {
        return 93
    }
    return 0
}

// --- rendering ------------------------------------------------------------
//
// `std.out.Line` is the byte sink: it grows its own buffer, and each part is
// appended by a method whose name says the part's type (`text`, `number`,
// `byte`). `finish` hands the rendered `String` over, so the program owns
// the release again with `free_string`. `Line` is built and finished in one
// function, because a `Line` owns a `Drop` and moving it across calls only
// buys an ownership question for no readability.

fn render_summary(text: String, table: *mut Slot, order: *mut Int, live: Int, tally: Tally) -> (String, Int) {
    var out: Line = line_new()
    out.text("# records: ")
    out.number(tally.records)
    out.byte(BYTE_NEWLINE)
    out.text("# skipped: ")
    out.number(tally.skipped)
    out.byte(BYTE_NEWLINE)
    out.text("# keys: ")
    out.number(tally.live_keys)
    out.byte(BYTE_NEWLINE)
    out.text("# total: ")
    out.number(tally.grand_total)
    out.byte(BYTE_NEWLINE)
    var position: Int = 0
    while position < live {
        let slot: Slot = slot_read(table, order_at(order, position))
        let key: String = text.slice(slot.key_start, slot.key_start + slot.key_len)
        out.text(key)
        free_string(key)
        out.byte(BYTE_TAB)
        out.number(slot.total)
        out.byte(BYTE_TAB)
        out.number(slot.count)
        out.byte(BYTE_NEWLINE)
        position = position + 1
    }
    let rendered: Int = out.len()
    let summary: String = out.finish()
    return (summary, rendered)
}

// --- record dispatch ------------------------------------------------------

struct Row {
    key_start: Int,
    key_len: Int,
    amount: Int,
    accepted: Bool,}

fn blank_row(start: Int) -> Row {
    return Row { key_start: start, key_len: 0, amount: 0, accepted: false }
}

/// One line is `key<TAB>amount[<TAB>ignored...]`. A `#` in column zero, an
/// empty line, a missing tab, an empty key and an unparseable amount are all
/// rejected identically: `accepted` stays `false` and the caller counts a
/// skip. A trailing `\r` (a CRLF file) and trailing spaces are trimmed first,
/// so a CRLF fixture parses the same as an LF one.
fn parse_row(text: String, start: Int, end: Int) -> Row {
    let high: Int = trim_right(text, start, end)
    if high <= start {
        return blank_row(start)
    }
    if text[start] == BYTE_HASH {
        return blank_row(start)
    }
    let tab: Int = find_byte(text, start, BYTE_TAB)
    if tab < 0 || tab > high || tab == start {
        return blank_row(start)
    }
    let second_tab: Int = find_byte(text, tab + 1, BYTE_TAB)
    var amount_end: Int = high
    if second_tab >= 0 && second_tab < high {
        amount_end = second_tab
    }
    let parsed: Parsed = parse_int(text, tab + 1, amount_end, AMOUNT_LIMIT)
    if !parsed.ok {
        return blank_row(start)
    }
    return Row { key_start: start, key_len: tab - start, amount: parsed.value, accepted: true }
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
        let row: Row = parse_row(text, cursor, end)
        if row.accepted {
            let (new_live, status) = table_add(text, table, row.key_start, row.key_start + row.key_len, row.amount, live)
            full = status < 0
            if !full {
                records = records + 1
                grand_total = grand_total + row.amount
                live = new_live
            }
        } else {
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
    if exists(path) {
        return 0
    }
    return match create_dir(path) {
        Result.Ok(unit) => 0,
        Result.Err(reason) => 1,
    }
}

fn main() -> Int {
    let output_dir_status: Int = ensure_dir("target/examples")
    let nested_dir_status: Int = ensure_dir("target/examples/stdlib-pipeline")
    let input_path: String = "examples/stdlib-pipeline/data/sales.tsv"
    let output_path: String = "target/examples/stdlib-pipeline/summary.tsv"

    let (source, source_len) = match read_file(input_path) {
        Result.Ok(text) => (text, text.len()),
        Result.Err(reason) => ("", 0 - 1),
    }
    if source_len < 0 {
        return STATUS_INPUT_UNREADABLE
    }
    if source_len == 0 {
        free_string(source)
        return STATUS_INPUT_EMPTY
    }

    let table_bytes: *mut U8 = memory.alloc_zeroed_bytes(TABLE_SLOTS, sizeof(Slot))
    let table: *mut Slot = unsafe {
        table_bytes as *mut Slot
    }
    let order_bytes: *mut U8 = memory.alloc_bytes(TABLE_SLOTS * sizeof(Int))
    let order: *mut Int = unsafe {
        order_bytes as *mut Int
    }

    let (records, skipped, grand_total) = run_pipeline(source, table)
    if grand_total < 0 {
        free_string(source)
        memory.release_bytes(table_bytes)
        memory.release_bytes(order_bytes)
        return STATUS_TOO_MANY_KEYS
    }

    let tally: Tally = Tally { records: records, skipped: skipped, grand_total: grand_total, live_keys: count_live(table) }
    let live: Int = sort_live(source, table, order)
    let accounting: Int = accounting_status(table, tally)
    if accounting != 0 {
        free_string(source)
        memory.release_bytes(table_bytes)
        memory.release_bytes(order_bytes)
        return accounting
    }

    let (summary, summary_len) = render_summary(source, table, order, live, tally)
    if summary_len > OUTPUT_BUDGET {
        free_string(summary)
        free_string(source)
        memory.release_bytes(table_bytes)
        memory.release_bytes(order_bytes)
        return STATUS_OUTPUT_SHORT
    }

    let written: Int = match write_file(output_path, summary) {
        Result.Ok(count) => count,
        Result.Err(reason) => 0 - 1,
    }
    free_string(summary)
    free_string(source)
    memory.release_bytes(table_bytes)
    memory.release_bytes(order_bytes)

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
