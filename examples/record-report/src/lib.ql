// `examples.record-report`: a record-processing tool written in Qlang over the
// standard library as it exists today. Nothing below is Rust, host glue, or C
// beyond one `extern "c"` block for `malloc` / `free` / `memset`.
//
// The job, in the shape an operator would describe it:
//
//   read a journal of ledger records, validate every line against the schema
//   below, aggregate the accepted ones by store / kind / channel / sequence,
//   write a fixed-format summary report, then read that report back and
//   verify the numbers it states really are the numbers that were computed.
//
// Nothing is printed: the exit code is the only result channel, so every
// failure mode below owns a distinct number (see `STATUS_*`).
//
// ---------------------------------------------------------------------------
// Input format
// ---------------------------------------------------------------------------
//
// `data/journal.txt` is LF (or CRLF) separated. One record per line, seven
// TAB separated fields:
//
//   seq <TAB> kind <TAB> store <TAB> sku <TAB> qty <TAB> cents <TAB> attrs
//
//   seq    monotonically increasing integer; a repeated seq is a duplicate
//   kind   `sale` | `refund` | `adjust`
//   store  aggregation key, any non-empty text without a TAB
//   sku    free text; reported per store as a distinct counter
//   qty    integer, must be > 0
//   cents  integer, signed: a `sale` is positive, a `refund` negative,
//          an `adjust` may be either
//   attrs  optional `key=value;key=value` pairs (the seventh field may be
//          empty, and is when a line ends with a TAB)
//
// A line starting with `#` is a comment; a line that is empty or all spaces
// is a blank line. Both are *skipped* rather than rejected. Everything else
// that does not satisfy the schema is *rejected*, and the reason is counted
// so the report can say why.
//
// ---------------------------------------------------------------------------
// Output format (fixed, byte-for-byte stable)
// ---------------------------------------------------------------------------
//
//   # record-report 1
//   # accepted <n>
//   # skipped <n>
//   # rejected <n>
//   # stores <n>
//   # checksum <0x...>
//   [totals]
//   records <n> net <n> gross <n> ...
//   [stores]
//   <name> <count> <net> <sales> <refunds> <adjusts> <min> <max> <sku> <first> <last>
//   [top]
//   <name> <net>
//   [kinds]
//   <kind> <count> <net>
//   [channels]
//   <channel> <count>
//   [rejects]
//   <reason> <count>
//   # duplicates <n>
//
// Every section is emitted in a deterministic order: stores and channels are
// sorted by byte order, kinds and reject reasons by their fixed code order, and
// `[top]` is the same store order re-ranked by net. Two runs over one input
// therefore produce identical bytes, which is what the idempotency check in
// `tests/smoke.ql` asserts.
//
// ---------------------------------------------------------------------------
// Where the logic lives, and why it is one file
// ---------------------------------------------------------------------------
//
// `src/lib.ql` is both the package library and the declared `[[bin]]` target
// (see `qlang.toml`). A `src/main.ql` cannot import its own package's
// `src/lib.ql` today -- the LLVM backend rejects that with "does not support
// imported value lowering yet" -- and `tests/smoke.ql` can only import `pub`
// items of the *library* unit. Declaring the library file as the bin is the
// one arrangement that gives the executable and the tests the same code.

use std.array.vec_alloc as vec_alloc

use std.array.vec_free as vec_free

use std.array.vec_len as vec_len

use std.array.vec_new as vec_new

use std.array.vec_push as vec_push

use std.array.vec_release as vec_release

use std.array.Vec as Vec

use std.core.max as max_int

use std.core.min as min_int

use std.hashmap.hash_string as hash_string

use std.hashmap.map_capacity as map_capacity

use std.hashmap.map_get as map_get

use std.hashmap.map_insert as map_insert

use std.hashmap.map_len as map_len

use std.hashmap.map_new as map_new

use std.hashmap.map_slot_key as map_slot_key

use std.hashmap.map_slot_used as map_slot_used

use std.hashmap.map_slot_value as map_slot_value

use std.hashmap.MapError as MapError

use std.hashmap.MapIntInt as MapIntInt

use std.io.free_string as free_string

use std.io.IoError as IoError

use std.io.read_file as read_file

use std.io.write_file as write_file

use std.memory.alloc_bytes as alloc_bytes

use std.memory.release_bytes as release_bytes

use std.option.Option as Option

use std.result.Result as Result

use std.strconv.format_hex as format_hex

use std.strconv.format_int as format_int

use std.strconv.parse_int as parse_int

use std.option.Option as Option

use std.string.String.{byte_at, len, order, slice}

// `String.byte_at` reports a miss as `Option` (rule 5 of
// `docs/design/stdlib-api.md`). Every call in this program is bounded by a
// `len` that already came from this package, so out of range means "the line
// ended": the `-1` folded here is a loop exit condition, not a public
// sentinel. It stays local to this example for that reason.
fn byte_of(text: String, index: Int) -> Int {
    let found: Option[Int] = text.byte_at(index)
    return match found {
        Option.Some(byte) => byte,
        Option.None => 0 - 1,
    }}

// --- status codes ---------------------------------------------------------
//
// `main` returns one of these. The numbers are grouped so that a glance at
// `$LASTEXITCODE` says which stage failed: 1x read, 2x parse, 3x collect,
// 4x render, 5x write, 6x verify.

const STATUS_OK: Int = 0

const STATUS_INPUT_UNREADABLE: Int = 10

const STATUS_INPUT_EMPTY: Int = 11

const STATUS_INPUT_TOO_LARGE: Int = 12

const STATUS_FIELD_OVERFLOW: Int = 21

const STATUS_TOO_MANY_STORES: Int = 31

const STATUS_TOO_MANY_KINDS: Int = 32

const STATUS_MAP_REFUSED: Int = 33

const STATUS_RENDER_OVERFLOW: Int = 41

const STATUS_RENDER_EMPTY: Int = 42

const STATUS_REPORT_UNWRITABLE: Int = 51

const STATUS_REPORT_SHORT: Int = 52

const STATUS_VERIFY_UNREADABLE: Int = 61

const STATUS_VERIFY_LENGTH: Int = 62

const STATUS_VERIFY_PREFIX: Int = 63

const STATUS_VERIFY_COUNT: Int = 64

const STATUS_VERIFY_STORES: Int = 65

const STATUS_VERIFY_TOTAL: Int = 66

const STATUS_VERIFY_CHECKSUM: Int = 67

// --- tuning ---------------------------------------------------------------

const MAX_STORES: Int = 64

const MAX_LINE_FIELDS: Int = 8

const MAX_ATTR_FIELDS: Int = 16

const MAX_SKU_FIELDS: Int = 4

const BODY_CAPACITY: Int = 32768

const HEAD_CAPACITY: Int = 512

const TAIL_CAPACITY: Int = 256

const INPUT_LIMIT: Int = 1048576

const REPORT_VERSION: Int = 1


const COL_STORE: Int = 14

const COL_COUNT: Int = 6

const COL_MONEY: Int = 9

const COL_SEQ: Int = 7

// --- byte constants -------------------------------------------------------

const BYTE_TAB: Int = 9

const BYTE_NEWLINE: Int = 10

const BYTE_CR: Int = 13

const BYTE_SPACE: Int = 32

const BYTE_HASH: Int = 35

const BYTE_EQUALS: Int = 61

const BYTE_SEMICOLON: Int = 59

const BYTE_COMMA: Int = 44

const BYTE_MINUS: Int = 45

const BYTE_ZERO: Int = 48

const BYTE_LOWER_A: Int = 97

const KIND_SALE: Int = 0

const KIND_REFUND: Int = 1

const KIND_ADJUST: Int = 2

const KIND_NAMES: [String; 3] = ["sale", "refund", "adjust"]

const CHANNEL_WEB: Int = 0

const CHANNEL_STORE: Int = 1

const CHANNEL_PARTNER: Int = 2

const CHANNEL_OTHER: Int = 3

const CHANNEL_NAMES: [String; 4] = ["web", "store", "partner", "other"]

const REJECT_TOO_FEW_FIELDS: Int = 0

const REJECT_TOO_MANY_FIELDS: Int = 1

const REJECT_BAD_SEQ: Int = 2

const REJECT_UNKNOWN_KIND: Int = 3

const REJECT_EMPTY_STORE: Int = 4

const REJECT_EMPTY_SKU: Int = 5

const REJECT_BAD_NUMBERS: Int = 6

const REJECT_BAD_SIGN: Int = 7

const REJECT_LONG_STORE: Int = 8

const REJECT_COUNT: Int = 9

const REJECT_NAMES: [String; 9] = [
    "too-few-fields",
    "too-many-fields",
    "bad-seq",
    "unknown-kind",
    "empty-store",
    "empty-sku",
    "bad-numbers",
    "bad-sign",
    "long-store",
]

// --- raw memory -----------------------------------------------------------
//
// `std.memory` hands back `*mut U8` blocks; this tool spells the four calls
// it needs once so that the rest of the file never repeats the cast dance.
/// `malloc` that never returns a zero-byte block, so a returned pointer is
/// always safe to offset by zero.

fn allocate(bytes: Int) -> *mut U8 {
    if bytes <= 0 {
        let minimum: *mut U8 = unsafe { alloc_bytes(1) }
        return minimum
    }
    let block: *mut U8 = unsafe { alloc_bytes(bytes) }
    return block
}
/// `std.memory.release_bytes` already yields a status, so a release is a
/// binding rather than a bare call -- a call whose result is discarded does not
/// parse as a statement here.

fn release(block: *mut U8) -> Int {
    return release_bytes(block)
}

fn clear_block(block: *mut U8, bytes: Int) -> Int {
    var index: Int = 0
    while index < bytes {
        let slot: *mut U8 = unsafe { block + index }
        unsafe {
            *slot = 0;
        }
        index = index + 1
    }
    return 0
}

fn store_byte(block: *mut U8, index: Int, byte: Int) -> Int {
    let narrowed: U8 = byte as U8
    let slot: *mut U8 = unsafe { block + index }
    unsafe {
        *slot = narrowed;
    }
    return 0
}
/// A `String` is `{ data pointer, byte length }`. A literal points into the
/// module's read-only data; a `String` built here owns a heap block and must
/// be handed to `std.io.free_string` once the caller is done with it.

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
    return out}

// --- output buffer --------------------------------------------------------
//
// `Out` is a fixed-capacity byte sink: one `malloc`, a cursor, and an
// `overflowed` flag that turns true the moment a write would overrun. It is
// passed and returned by value, so the cursor lives in the value rather than in
// a pointer the caller has to keep in sync.

struct Out {
    block: *mut U8,
    capacity: Int,
    used: Int,
    overflowed: Bool,}

fn out_new(capacity: Int) -> Out {
    let block: *mut U8 = allocate(capacity)
    let cleared: Int = clear_block(block, capacity)
    return Out { block: block, capacity: capacity, used: 0, overflowed: false }}

fn out_full(out: Out) -> Out {
    return Out { block: out.block, capacity: out.capacity, used: out.used, overflowed: true }}

fn out_push(out: Out, byte: Int) -> Out {
    if out.overflowed {
        return out
    }
    if out.used >= out.capacity {
        return out_full(out)
    }
    let stored: Int = store_byte(out.block, out.used, byte)
    return Out { block: out.block, capacity: out.capacity, used: out.used + 1, overflowed: false }}
/// Appends one byte range of `text`, one byte at a time: `std.string` gives a
/// `String` no bulk copy that does not hand back an owned duplicate, and a
/// duplicate per field would be an allocation per field.

fn out_range(out: Out, text: String, start: Int, end: Int) -> Out {
    var walking: Out = out
    let width: Int = text.len()
    var index: Int = start
    while index < end {
        if index < width {
            let byte: Int = byte_of(text, index)
            walking = out_push(walking, byte)
        }
        index = index + 1
    }
    return walking}

fn out_text(out: Out, text: String) -> Out {
    return out_range(out, text, 0, text.len())}

fn out_newline(out: Out) -> Out {
    return out_push(out, BYTE_NEWLINE)}

fn out_spaces(out: Out, count: Int) -> Out {
    var walking: Out = out
    var index: Int = 0
    while index < count {
        walking = out_push(walking, BYTE_SPACE)
        index = index + 1
    }
    return walking}
/// Appends a decimal rendering of `value`, most significant digit first: the
/// divisor is the largest power of ten inside the magnitude, so no reversed
/// scratch buffer is needed. `Int` is 64 bit here, so the magnitude of the
/// most negative value is computed with the same `0 - value` the pipeline
/// example uses and is exact for every value this tool produces.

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
            divisor = 1
            running = false
        }
        if !last {
            divisor = divisor / 10
        }
    }
    return walking}
/// Appends `value` right-aligned inside `width` columns, padded with spaces on
/// the left. A value wider than `width` is written whole: a report column
/// that silently truncates a number would be worse than a ragged column.

fn out_number_column(out: Out, value: Int, width: Int) -> Out {
    let digits: Int = decimal_digits(value)
    let padding: Int = width - digits
    var walking: Out = out
    if padding > 0 {
        walking = out_spaces(walking, padding)
    }
    walking = out_decimal(walking, value)
    return walking}
/// Appends `text` left-aligned inside `width` columns. Only the padding is
/// added: a store name longer than the column keeps pushing the following
/// numbers right, so the columns stay readable for any input.

fn out_text_column(out: Out, text: String, width: Int) -> Out {
    var walking: Out = out_text(out, text)
    let padding: Int = width - text.len()
    if padding > 0 {
        walking = out_spaces(walking, padding)
    }
    return walking}
/// Number of decimal digits `value` needs, sign excluded. Used for column
/// padding only, so it may disagree with `out_decimal` about nothing.

fn decimal_digits(value: Int) -> Int {
    var magnitude: Int = value
    if magnitude < 0 {
        magnitude = 0 - magnitude
    }
    var digits: Int = 1
    var probe: Int = magnitude
    while probe >= 10 {
        digits = digits + 1
        probe = probe / 10
    }
    return digits}

fn out_hex(out: Out, value: Int) -> Out {
    let rendered: String = format_hex(value)
    let walking: Out = out_text(out, rendered)
    let freed: Int = free_string(rendered)
    return walking}

fn out_signed_decimal(out: Out, value: Int) -> Out {
    let rendered: String = format_int(value)
    let walking: Out = out_text(out, rendered)
    let freed: Int = free_string(rendered)
    return walking}
/// NUL-terminates and hands the block back as a `String`. On overflow the block
/// is released and the second element is `-1`, so a caller that checked the
/// status never frees twice.

fn out_finish(out: Out) -> (String, Int) {
    if out.overflowed {
        let released: Int = release(out.block)
        let nothing: *mut U8 = none
        return (string_from_block(nothing, 0), 0 - 1)
    }
    let terminator: Int = store_byte(out.block, out.used, 0)
    return (string_from_block(out.block, out.used), out.used)}

// --- scanning -------------------------------------------------------------

fn find_byte(text: String, from: Int, needle: Int) -> Int {
    let width: Int = text.len()
    var index: Int = max_int(from, 0)
    var found: Int = 0 - 1
    var running: Bool = true
    while running {
        if index >= width {
            running = false
        }
        if running {
            if byte_of(text, index) == needle {
                found = index
                running = false
            }
        }
        if running {
            index = index + 1
        }
    }
    return found}

fn line_end(text: String, from: Int) -> Int {
    let found: Int = find_byte(text, from, BYTE_NEWLINE)
    if found < 0 {
        return text.len()
    }
    return found}
/// Index of the content end of `[start, end)`, i.e. the start of its
/// trailing whitespace run. The scan walks every byte and carries an `inside`
/// flag rather than breaking: an `if` that both tests a cursor and leaves the
/// loop is easy to get wrong across branch types, and this shape is exact.

fn trim_right(text: String, start: Int, end: Int) -> Int {
    var inside: Bool = true
    var stop: Int = start
    var index: Int = start
    while index < end {
        let byte: Int = byte_of(text, index)
        let blank: Bool = is_blank(byte)
        if blank {
            if inside {
                inside = false
                stop = index
            }
        }
        if !blank {
            inside = true
            stop = index + 1
        }
        index = index + 1
    }
    return stop}
/// Index of the first non-blank byte of `[start, end)`, or `end` when the
/// range is all blanks.

fn trim_left(text: String, start: Int, end: Int) -> Int {
    var index: Int = start
    var running: Bool = true
    while running {
        if index >= end {
            running = false
        }
        if running {
            if !is_blank(byte_of(text, index)) {
                running = false
            }
        }
        if running {
            index = index + 1
        }
    }
    return index}

// --- parsing --------------------------------------------------------------
//
// Every field is handled as a *byte range* of the input `String`: nothing is
// copied out of the input, so a 200 record journal costs one allocation (the
// input block) plus the report body. `field_text` is the one place that
// turns a range into an owned `String`, and only the few places that must keep
// a value past the parse call it.

fn field_text(text: String, start: Int, end: Int) -> String {
    if end <= start {
        return ""
    }
    if start < 0 {
        return ""
    }
    return text.slice(start, end)}
/// A **signed** decimal in `[start, end)` with no surrounding blanks (the
/// caller trimmed), `+`/`-` prefix allowed. Reports `(value, ok)`; overflow
/// is rejected before it happens by comparing against `(limit - digit) / 10`
/// the way `std.strconv` does.

fn parse_signed(text: String, start: Int, end: Int) -> (Int, Bool) {
    var cursor: Int = start
    var negative: Bool = false
    var good: Bool = true
    if cursor < end {
        let first: Int = byte_of(text, cursor)
        if first == BYTE_MINUS {
            negative = true
            cursor = cursor + 1
        }
        if first == 43 {
            cursor = cursor + 1
        }
    }
    if cursor >= end {
        good = false
    }
    var total: Int = 0
    let limit: Int = 9223372036854775807
    while cursor < end {
        let byte: Int = byte_of(text, cursor)
        if byte < BYTE_ZERO {
            good = false
        }
        if byte > 57 {
            good = false
        }
        if good {
            let digit: Int = byte - BYTE_ZERO
            if total > (limit - digit) / 10 {
                good = false
            }
            if good {
                total = total * 10 + digit
            }
        }
        cursor = cursor + 1
    }
    if !good {
        return (0, false)
    }
    if negative {
        return (0 - total, true)
    }
    return (total, true)}
/// A **non-negative** decimal, used for `seq` and `qty`: a leading `-` is a
/// rejection rather than a negative number, because neither may be negative.

fn parse_unsigned(text: String, start: Int, end: Int) -> (Int, Bool) {
    if end <= start {
        return (0, false)
    }
    let first: Int = byte_of(text, start)
    if first == BYTE_MINUS {
        return (0, false)
    }
    return parse_signed(text, start, end)}

// --- line shape -----------------------------------------------------------
/// The tab separated fields of one line, as byte ranges of the input. Eight
/// slots is more than the seven fields the schema has, so `too many fields` is
/// a real rejection rather than an overflow of this buffer.

struct Fields {
    starts: [Int; 8],
    ends: [Int; 8],
    count: Int,}

fn empty_fields() -> Fields {
    var starts: [Int; 8] = [0, 0, 0, 0, 0, 0, 0, 0]
    var ends: [Int; 8] = [0, 0, 0, 0, 0, 0, 0, 0]
    return Fields { starts: starts, ends: ends, count: 0 }}
/// Splits `[start, end)` on TAB. A Tab at the very start yields an empty first
/// field, and a Tab at the very end yields an empty last field: the schema
/// wants those to be visible to the checks below rather than silently dropped.

fn split_fields(text: String, start: Int, end: Int) -> Fields {
    var starts: [Int; 8] = [0, 0, 0, 0, 0, 0, 0, 0]
    var ends: [Int; 8] = [0, 0, 0, 0, 0, 0, 0, 0]
    var count: Int = 0
    var cursor: Int = start
    var field_start: Int = start
    var running: Bool = true
    while running {
        if cursor >= end {
            running = false
        }
        if running {
            if byte_of(text, cursor) == BYTE_TAB {
                if count < MAX_LINE_FIELDS {
                    starts[count] = field_start
                    ends[count] = cursor
                }
                count = count + 1
                field_start = cursor + 1
            }
        }
        if running {
            cursor = cursor + 1
        }
    }
    if count < MAX_LINE_FIELDS {
        starts[count] = field_start
        ends[count] = end
    }
    count = count + 1
    return Fields { starts: starts, ends: ends, count: count }}

fn field_start(fields: Fields, index: Int) -> Int {
    if index < 0 {
        return 0
    }
    if index >= MAX_LINE_FIELDS {
        return 0
    }
    return fields.starts[index]}

fn field_end(fields: Fields, index: Int) -> Int {
    if index < 0 {
        return 0
    }
    if index >= MAX_LINE_FIELDS {
        return 0
    }
    return fields.ends[index]}

// --- record shape ---------------------------------------------------------
/// One parsed journal line. The three text fields are ranges into the input
/// `String`, so a record is 14 machine words and owns nothing.

struct Record {
    seq: Int,
    kind: Int,
    channel: Int,
    qty: Int,
    cents: Int,
    store_start: Int,
    store_end: Int,
    sku_start: Int,
    sku_end: Int,
    attrs_start: Int,
    attrs_end: Int,
    accepted: Bool,
    reject: Int,}

fn empty_record() -> Record {
    return Record {
        seq: 0,
        kind: 0,
        channel: CHANNEL_OTHER,
        qty: 0,
        cents: 0,
        store_start: 0,
        store_end: 0,
        sku_start: 0,
        sku_end: 0,
        attrs_start: 0,
        attrs_end: 0,
        accepted: false,
        reject: REJECT_TOO_FEW_FIELDS,
    }}

fn kind_from_text(text: String, start: Int, end: Int) -> Int {
    let width: Int = end - start
    if width == 4 {
        let part: String = field_text(text, start, end)
        let same: Bool = part == "sale"
        let freed: Int = free_string(part)
        if same {
            return KIND_SALE
        }
    }
    if width == 6 {
        let part: String = field_text(text, start, end)
        let same: Bool = part == "refund"
        let freed: Int = free_string(part)
        if same {
            return KIND_REFUND
        }
    }
    if width == 6 {
        let part: String = field_text(text, start, end)
        let same: Bool = part == "adjust"
        let freed: Int = free_string(part)
        if same {
            return KIND_ADJUST
        }
    }
    return 0 - 1}
/// `channel` of the `attrs` field: `channel=<word>` anywhere in the pair list.
/// A record without one is `other`, which is a legal channel, not a rejection.

fn channel_from_attrs(text: String, start: Int, end: Int) -> Int {
    let width: Int = end - start
    if width <= 0 {
        return CHANNEL_OTHER
    }
    var index: Int = start
    var found: Int = CHANNEL_OTHER
    var cursor: Int = start
    var running: Bool = true
    while running {
        if cursor >= end {
            running = false
        }
        if running {
            let byte: Int = byte_of(text, cursor)
            if byte == BYTE_SEMICOLON {
                if ends_pair(text, index, cursor) {
                    found = channel_of_pair(text, index, cursor, found)
                }
                index = cursor + 1
            }
        }
        if running {
            cursor = cursor + 1
        }
    }
    if ends_pair(text, index, end) {
        found = channel_of_pair(text, index, end, found)
    }
    return found}
/// Whether `[start, end)` begins with `channel=`.

fn ends_pair(text: String, start: Int, end: Int) -> Bool {
    let width: Int = end - start
    if width < 9 {
        return false
    }
    var index: Int = 0
    let prefix: String = "channel="
    var same: Bool = true
    while index < 8 {
        if byte_of(text, start + index) != byte_of(prefix, index) {
            same = false
        }
        index = index + 1
    }
    return same}

fn channel_of_pair(text: String, start: Int, end: Int, fallback: Int) -> Int {
    let value_start: Int = start + 8
    let width: Int = end - value_start
    if width == 3 {
        let part: String = field_text(text, value_start, end)
        let is_web: Bool = part == "web"
        let freed: Int = free_string(part)
        if is_web {
            return CHANNEL_WEB
        }
    }
    if width == 5 {
        let part: String = field_text(text, value_start, end)
        let is_store: Bool = part == "store"
        let freed: Int = free_string(part)
        if is_store {
            return CHANNEL_STORE
        }
    }
    if width == 7 {
        let part: String = field_text(text, value_start, end)
        let is_partner: Bool = part == "partner"
        let freed: Int = free_string(part)
        if is_partner {
            return CHANNEL_PARTNER
        }
    }
    return fallback}
/// How many `key=value` pairs the `attrs` field holds, and whether any pair is
/// malformed (no `=`, empty key or empty value). The report states the count
/// per store, so it is summed over accepted records rather than ignored.

fn count_attrs(text: String, start: Int, end: Int) -> (Int, Bool) {
    let width: Int = end - start
    if width <= 0 {
        return (0, true)
    }
    var pairs: Int = 0
    var good: Bool = true
    var index: Int = start
    var cursor: Int = start
    var running: Bool = true
    while running {
        if cursor >= end {
            running = false
        }
        if running {
            if byte_of(text, cursor) == BYTE_SEMICOLON {
                let pair_good: Bool = pair_ok(text, index, cursor)
                if pair_good {
                    pairs = pairs + 1
                }
                if !pair_good {
                    good = false
                }
                index = cursor + 1
            }
        }
        if running {
            cursor = cursor + 1
        }
    }
    let tail_good: Bool = pair_ok(text, index, end)
    if tail_good {
        pairs = pairs + 1
    }
    if !tail_good {
        good = false
    }
    return (pairs, good)}

fn pair_ok(text: String, start: Int, end: Int) -> Bool {
    let width: Int = end - start
    if width < 3 {
        return false
    }
    let found: Int = find_byte(text, start, BYTE_EQUALS)
    let inside: Bool = found >= start
    if !inside {
        return false
    }
    if found > end - 2 {
        return false
    }
    if found == start {
        return false
    }
    return true}
/// Parses one line. `accepted` is true only when every check passed; `reject`
/// names the first failure in a fixed order so the counts in the report are
/// stable across runs.

fn parse_record(text: String, start: Int, end: Int) -> Record {
    var record: Record = empty_record()
    let fields: Fields = split_fields(text, start, end)
    record.store_start = field_start(fields, 2)
    record.store_end = field_end(fields, 2)
    record.sku_start = field_start(fields, 3)
    record.sku_end = field_end(fields, 3)
    record.attrs_start = field_start(fields, 6)
    record.attrs_end = field_end(fields, 6)
    var stop: Bool = false
    if fields.count < 7 {
        record.reject = REJECT_TOO_FEW_FIELDS
        stop = true
    }
    if !stop {
        if fields.count > 7 {
            record.reject = REJECT_TOO_MANY_FIELDS
            stop = true
        }
    }
    if !stop {
        let seq_start: Int = trim_left(text, field_start(fields, 0), field_end(fields, 0))
        let seq_end: Int = trim_right(text, seq_start, field_end(fields, 0))
        let (seq, seq_ok) = parse_unsigned(text, seq_start, seq_end)
        record.seq = seq
        if !seq_ok {
            record.reject = REJECT_BAD_SEQ
            stop = true
        }
    }
    if !stop {
        let kind_start: Int = trim_left(text, field_start(fields, 1), field_end(fields, 1))
        let kind_end: Int = trim_right(text, kind_start, field_end(fields, 1))
        let kind: Int = kind_from_text(text, kind_start, kind_end)
        record.kind = kind
        if kind < 0 {
            record.reject = REJECT_UNKNOWN_KIND
            stop = true
        }
    }
    if !stop {
        let store_start: Int = trim_left(text, field_start(fields, 2), field_end(fields, 2))
        let store_end: Int = trim_right(text, store_start, field_end(fields, 2))
        record.store_start = store_start
        record.store_end = store_end
        let empty: Bool = store_end <= store_start
        if empty {
            record.reject = REJECT_EMPTY_STORE
            stop = true
        }
        if !empty {
            if store_end - store_start > COL_STORE {
                record.reject = REJECT_LONG_STORE
                stop = true
            }
        }
    }
    if !stop {
        let sku_start: Int = trim_left(text, field_start(fields, 3), field_end(fields, 3))
        let sku_end: Int = trim_right(text, sku_start, field_end(fields, 3))
        record.sku_start = sku_start
        record.sku_end = sku_end
        if sku_end <= sku_start {
            record.reject = REJECT_EMPTY_SKU
            stop = true
        }
    }
    if !stop {
        let qty_start: Int = trim_left(text, field_start(fields, 4), field_end(fields, 4))
        let qty_end: Int = trim_right(text, qty_start, field_end(fields, 4))
        let (qty, qty_ok) = parse_unsigned(text, qty_start, qty_end)
        record.qty = qty
        if !qty_ok {
            record.reject = REJECT_BAD_NUMBERS
            stop = true
        }
        if qty_ok {
            if qty <= 0 {
                record.reject = REJECT_BAD_NUMBERS
                stop = true
            }
        }
    }
    if !stop {
        let cents_start: Int = trim_left(text, field_start(fields, 5), field_end(fields, 5))
        let cents_end: Int = trim_right(text, cents_start, field_end(fields, 5))
        let (cents, cents_ok) = parse_signed(text, cents_start, cents_end)
        record.cents = cents
        if !cents_ok {
            record.reject = REJECT_BAD_NUMBERS
            stop = true
        }
        if cents_ok {
            if record.kind == KIND_SALE {
                if cents <= 0 {
                    record.reject = REJECT_BAD_SIGN
                    stop = true
                }
            }
            if record.kind == KIND_REFUND {
                if cents >= 0 {
                    record.reject = REJECT_BAD_SIGN
                    stop = true
                }
            }
        }
    }
    if !stop {
        let attrs_start: Int = trim_left(text, field_start(fields, 6), field_end(fields, 6))
        let attrs_end: Int = trim_right(text, attrs_start, field_end(fields, 6))
        record.attrs_start = attrs_start
        record.attrs_end = attrs_end
        let (pairs, attrs_ok) = count_attrs(text, attrs_start, attrs_end)
        if !attrs_ok {
            record.reject = REJECT_BAD_NUMBERS
            stop = true
        }
        if attrs_ok {
            record.channel = channel_from_attrs(text, attrs_start, attrs_end)
        }
    }
    if !stop {
        record.accepted = true
    }
    return record}

// --- blank definition -----------------------------------------------------
//
// A field is padded with spaces, and a CRLF input leaves a `\r` at the end of
// the last field; both count as blank so that LF and CRLF journals parse to
// the same records (the smoke test asserts that by comparing the two reports).

fn is_blank(byte: Int) -> Bool {
    if byte == BYTE_SPACE {
        return true
    }
    if byte == BYTE_CR {
        return true
    }
    if byte == BYTE_TAB {
        return true
    }
    return false}

// --- aggregation shapes ---------------------------------------------------
/// One store's accumulators. `name` is an owned `String` (the only owned text
/// in the tool besides the report itself), because a `Vec` of records outlives
/// the aggregate pass and re-deriving the name per render call would mean
/// re-slicing 15 times.

struct StoreAgg {
    name: String,
    count: Int,
    net: Int,
    sales_cents: Int,
    refunds_cents: Int,
    adjusts_cents: Int,
    sales_n: Int,
    refunds_n: Int,
    adjusts_n: Int,
    min_net: Int,
    max_net: Int,
    pairs: Int,
    first_seq: Int,
    last_seq: Int,
    has: Bool,}

fn empty_store() -> StoreAgg {
    return StoreAgg {
        name: "",
        count: 0,
        net: 0,
        sales_cents: 0,
        refunds_cents: 0,
        adjusts_cents: 0,
        sales_n: 0,
        refunds_n: 0,
        adjusts_n: 0,
        min_net: 0,
        max_net: 0,
        pairs: 0,
        first_seq: 0,
        last_seq: 0,
        has: false,
    }}
/// The whole run's state. Every counter here appears somewhere in the report,
/// so a counter that is wrong is visible in the output rather than silent.

struct Tally {
    lines: Int,
    comments: Int,
    blanks: Int,
    accepted: Int,
    rejected: Int,
    duplicates: Int,
    rejects: [Int; 9],
    kinds_n: [Int; 3],
    kinds_net: [Int; 3],
    channels_n: [Int; 4],
    channels_net: [Int; 4],
    stores_n: Int,
    seq_first: Int,
    seq_last: Int,
    seq_min: Int,
    seq_max: Int,
    qty_total: Int,
    cents_total: Int,
    pairs_total: Int,
    checksum: Int,}

fn empty_tally() -> Tally {
    var rejects: [Int; 9] = [0, 0, 0, 0, 0, 0, 0, 0, 0]
    var kinds_n: [Int; 3] = [0, 0, 0]
    var kinds_net: [Int; 3] = [0, 0, 0]
    var channels_n: [Int; 4] = [0, 0, 0, 0]
    var channels_net: [Int; 4] = [0, 0, 0, 0]
    return Tally {
        lines: 0,
        comments: 0,
        blanks: 0,
        accepted: 0,
        rejected: 0,
        duplicates: 0,
        rejects: rejects,
        kinds_n: kinds_n,
        kinds_net: kinds_net,
        channels_n: channels_n,
        channels_net: channels_net,
        stores_n: 0,
        seq_first: 0,
        seq_last: 0,
        seq_min: 0,
        seq_max: 0,
        qty_total: 0,
        cents_total: 0,
        pairs_total: 0,
        checksum: 2166136261,
    }}
/// Why a line was skipped without parsing. `0` is a data line, `1` a comment,
/// `2` a blank line; anything else is a data line.

fn classify_line(text: String, start: Int, end: Int) -> Int {
    let first: Int = trim_left(text, start, end)
    if first >= end {
        return 2
    }
    let byte: Int = byte_of(text, first)
    if byte == BYTE_HASH {
        return 1
    }
    return 0}

fn line_is_data(text: String, start: Int, end: Int) -> Bool {
    return classify_line(text, start, end) == 0}

// --- store table ----------------------------------------------------------
//
// Stores are aggregated in a `Vec[StoreAgg]` with a `MapIntInt` from
// `hash_string(name)` to `index + 1` as the fast path. A hash hit is only
// trusted after the name compares equal, and a mismatch falls back to a linear
// scan, so a collision costs time rather than correctness -- which is exactly
// the contract `std.hashmap` documents for an `Int` keyed map used as a
// string index.

fn store_name_matches(agg: StoreAgg, text: String, start: Int, end: Int) -> Bool {
    if !agg.has {
        return false
    }
    if agg.name.len() != end - start {
        return false
    }
    var index: Int = 0
    var same: Bool = true
    while index < end - start {
        if byte_of(agg.name, index) != byte_of(text, start + index) {
            same = false
        }
        index = index + 1
    }
    return same}

fn find_store(stores: Vec[StoreAgg], text: String, start: Int, end: Int) -> Int {
    var walk: Int = 0
    var found: Int = 0 - 1
    var running: Bool = true
    while running {
        if walk >= vec_len(stores) {
            running = false
        }
        if running {
            let base: *mut StoreAgg = stores.store
            let slot: *mut StoreAgg = unsafe { base + walk }
            let agg: StoreAgg = unsafe { *slot }
            if store_name_matches(agg, text, start, end) {
                found = walk
                running = false
            }
        }
        if running {
            walk = walk + 1
        }
    }
    return found}

fn read_store(stores: Vec[StoreAgg], index: Int) -> StoreAgg {
    if index < 0 {
        return empty_store()
    }
    if index >= vec_len(stores) {
        return empty_store()
    }
    let base: *mut StoreAgg = stores.store
    let slot: *mut StoreAgg = unsafe { base + index }
    return unsafe { *slot }}

fn write_store(stores: Vec[StoreAgg], index: Int, value: StoreAgg) -> Int {
    if index < 0 {
        return 1
    }
    if index >= vec_len(stores) {
        return 1
    }
    let base: *mut StoreAgg = stores.store
    let slot: *mut StoreAgg = unsafe { base + index }
    unsafe {
        *slot = value;
    }
    return 0}
/// Opens (or creates) the accumulator for one store name. The returned `index`
/// is `-1` when the table is full, which is a status the caller turns into
/// `STATUS_TOO_MANY_STORES` rather than a silent merge into another store.

fn open_store(stores: Vec[StoreAgg], index_of: MapIntInt, text: String, start: Int, end: Int) -> (Vec[StoreAgg], Int) {
    let found: Int = find_store(stores, text, start, end)
    if found >= 0 {
        return (stores, found)
    }
    if vec_len(stores) >= MAX_STORES {
        return (stores, 0 - 1)
    }
    let stored: StoreAgg = StoreAgg {
        name: field_text(text, start, end),
        count: 0,
        net: 0,
        sales_cents: 0,
        refunds_cents: 0,
        adjusts_cents: 0,
        sales_n: 0,
        refunds_n: 0,
        adjusts_n: 0,
        min_net: 0,
        max_net: 0,
        pairs: 0,
        first_seq: 0,
        last_seq: 0,
        has: true,
    }
    let position: Int = vec_len(stores)
    let grown: Vec[StoreAgg] = vec_push(stores, stored)
    let name_hash: Int = hash_string(stored.name)
    let landed: Result[Bool, MapError] = map_insert(index_of, name_hash, position + 1)
    if map_refused(landed) {
        return (grown, 0 - 1)
    }
    return (grown, position)}

// --- the aggregate pass ---------------------------------------------------
/// Folds one accepted record into the tally and its store row. The checksum is
/// an FNV-1a over `(seq, kind, cents)` of every accepted record, so a
/// changed record changes the checksum even when every total happens to stay
/// equal -- that is what makes the self check stronger than comparing totals.

fn fold_record(tally: Tally, agg: StoreAgg, record: Record, pairs: Int) -> (Tally, StoreAgg) {
    var next: Tally = tally
    var row: StoreAgg = agg
    next.accepted = next.accepted + 1
    next.qty_total = next.qty_total + record.qty
    next.cents_total = next.cents_total + record.cents
    next.pairs_total = next.pairs_total + pairs
    next.kinds_n[record.kind] = next.kinds_n[record.kind] + 1
    next.kinds_net[record.kind] = next.kinds_net[record.kind] + record.cents
    next.channels_n[record.channel] = next.channels_n[record.channel] + 1
    next.channels_net[record.channel] = next.channels_net[record.channel] + record.cents
    if next.accepted == 1 {
        next.seq_first = record.seq
        next.seq_last = record.seq
        next.seq_min = record.seq
        next.seq_max = record.seq
    }
    if record.seq < next.seq_min {
        next.seq_min = record.seq
    }
    if record.seq > next.seq_max {
        next.seq_max = record.seq
    }
    next.seq_last = record.seq
    next.checksum = checksum_record(next.checksum, record)
    row.count = row.count + 1
    row.net = row.net + record.cents
    row.pairs = row.pairs + pairs
    if record.kind == KIND_SALE {
        row.sales_cents = row.sales_cents + record.cents
        row.sales_n = row.sales_n + 1
    }
    if record.kind == KIND_REFUND {
        row.refunds_cents = row.refunds_cents + record.cents
        row.refunds_n = row.refunds_n + 1
    }
    if record.kind == KIND_ADJUST {
        row.adjusts_cents = row.adjusts_cents + record.cents
        row.adjusts_n = row.adjusts_n + 1
    }
    if row.count == 1 {
        row.min_net = record.cents
        row.max_net = record.cents
        row.first_seq = record.seq
        row.last_seq = record.seq
    }
    if record.cents < row.min_net {
        row.min_net = record.cents
    }
    if record.cents > row.max_net {
        row.max_net = record.cents
    }
    if record.seq < row.first_seq {
        row.first_seq = record.seq
    }
    if record.seq > row.last_seq {
        row.last_seq = record.seq
    }
    return (next, row)}
/// A rolling polynomial hash over the four numbers of a record, reduced modulo
/// `2^31 - 1` after every step. The modulus is deliberately small: it keeps
/// the running value positive, so `format_hex` renders it without a sign and the
/// report states a hash rather than a negative integer. It is a checksum, not a
/// cryptographic digest: it exists so that a record edited in place changes the
/// header even when every total stays equal.

fn checksum_record(seed: Int, record: Record) -> Int {
    var state: Int = checksum_int(seed, record.seq)
    state = checksum_int(state, record.kind)
    state = checksum_int(state, record.cents)
    state = checksum_int(state, record.qty)
    return state}

fn checksum_int(seed: Int, value: Int) -> Int {
    var state: Int = seed
    var magnitude: Int = value
    if magnitude < 0 {
        magnitude = 0 - magnitude
        state = checksum_byte(state, 1)
    }
    if value >= 0 {
        state = checksum_byte(state, 0)
    }
    var steps: Int = 0
    var left: Int = magnitude
    while steps < 8 {
        let byte: Int = left % 256
        state = checksum_byte(state, byte)
        left = left / 256
        steps = steps + 1
    }
    return state}

fn checksum_byte(seed: Int, byte: Int) -> Int {
    let mixed: Int = seed * 131
    let narrowed: Int = byte % 256
    let sum: Int = mixed + narrowed
    return sum % 2147483647}

// --- the scan driver ------------------------------------------------------
/// The result of scanning the journal: where the aggregates live, and the tally
/// plus the duplicate table, which the render pass needs to state counts.

struct Scan {
    tally: Tally,
    stores: Vec[StoreAgg],
    seen: MapIntInt,
    status: Int,}

fn scan_lines(text: String, width: Int, tally: Tally, stores: Vec[StoreAgg], index_of: MapIntInt, seen: MapIntInt) -> Scan {
    var next: Tally = tally
    var rows: Vec[StoreAgg] = stores
    var status: Int = STATUS_OK
    var cursor: Int = 0
    var running: Bool = true
    let text_width: Int = text.len()
    while running {
        if cursor >= width {
            running = false
        }
        if cursor >= text_width {
            running = false
        }
        if running {
            let stop: Int = line_end(text, cursor)
            let kind_of_line: Int = classify_line(text, cursor, stop)
            if kind_of_line == 0 {
                let outcome: Step = scan_one_line(text, cursor, stop, next, rows, index_of, seen)
                next = outcome.tally
                rows = outcome.stores
                status = outcome.status
                if status != STATUS_OK {
                    running = false
                }
            }
            if kind_of_line == 1 {
                next.comments = next.comments + 1
            }
            if kind_of_line == 2 {
                next.blanks = next.blanks + 1
            }
            next.lines = next.lines + 1
            if stop >= width {
                running = false
            }
            if stop < width {
                cursor = stop + 1
            }
        }
    }
    return Scan { tally: next, stores: rows, seen: seen, status: status }}
/// One line's effect on the run state. A struct rather than a tuple because a
/// tuple's elements cannot be reached by name or index, so every caller would
/// have to destructure immediately.

struct Step {
    tally: Tally,
    stores: Vec[StoreAgg],
    status: Int,}

fn scan_one_line(text: String, start: Int, end: Int, tally: Tally, stores: Vec[StoreAgg], index_of: MapIntInt, seen: MapIntInt) -> Step {
    var next: Tally = tally
    let record: Record = parse_record(text, start, end)
    if !record.accepted {
        next.rejected = next.rejected + 1
        next.rejects[record.reject] = next.rejects[record.reject] + 1
        return Step { tally: next, stores: stores, status: STATUS_OK }
    }
    let already: Option[Int] = map_get(seen, record.seq)
    if map_holds(already) {
        next.duplicates = next.duplicates + 1
        return Step { tally: next, stores: stores, status: STATUS_OK }
    }
    let marked: Result[Bool, MapError] = map_insert(seen, record.seq, 1)
    if map_refused(marked) {
        return Step { tally: next, stores: stores, status: STATUS_MAP_REFUSED }
    }
    let opened: (Vec[StoreAgg], Int) = open_store(stores, index_of, text, record.store_start, record.store_end)
    let (grown, position) = opened
    if position < 0 {
        return Step { tally: next, stores: grown, status: STATUS_TOO_MANY_STORES }
    }
    let (pairs, attrs_ok) = count_attrs(text, record.attrs_start, record.attrs_end)
    let current: StoreAgg = read_store(grown, position)
    let (folded, row) = fold_record(next, current, record, pairs)
    let written: Int = write_store(grown, position, row)
    return Step { tally: folded, stores: grown, status: STATUS_OK }}

// --- ordering -------------------------------------------------------------
//
// Store rows are ordered by name, byte order, with `order` from `std.string`
// rather than a hand written loop: the comparator is the library's, so a change
// there shows up here. Ties are impossible because names are unique.
//
// The sort is a selection sort over the row vector with every comparison going
// through `order`; 64 rows is small enough that an insertion sort would also
// do, and the selection sort needs no shifting of `StoreAgg` values.

fn store_before(left: StoreAgg, right: StoreAgg) -> Bool {
    return left.name.order(right.name) < 0}

fn sort_stores(stores: Vec[StoreAgg]) -> Vec[StoreAgg] {
    var ordered: Vec[StoreAgg] = vec_new(0)
    var taken: [Bool; 64] = [
        false, false, false, false, false, false, false, false,
        false, false, false, false, false, false, false, false,
        false, false, false, false, false, false, false, false,
        false, false, false, false, false, false, false, false,
        false, false, false, false, false, false, false, false,
        false, false, false, false, false, false, false, false,
        false, false, false, false, false, false, false, false,
        false, false, false, false, false, false, false, false,
    ]
    var width: Int = vec_len(stores)
    var picked: Int = 0
    while picked < width {
        var best: Int = 0 - 1
        var walk: Int = 0
        while walk < width {
            if !taken[walk] {
                let candidate: StoreAgg = read_store(stores, walk)
                if best < 0 {
                    best = walk
                }
                if best >= 0 {
                    let held: StoreAgg = read_store(stores, best)
                    if store_before(candidate, held) {
                        best = walk
                    }
                }
            }
            walk = walk + 1
        }
        if best >= 0 {
            taken[best] = true
            ordered = vec_push(ordered, read_store(stores, best))
        }
        picked = picked + 1
    }
    return ordered}
/// The order of the `[top]` section: the same rows, ranked by net descending
/// with the name breaking ties. Written as an index permutation, so the section
/// is a view of the same data rather than a second aggregate.

fn rank_stores(stores: Vec[StoreAgg]) -> Vec[Int] {
    var rank: Vec[Int] = vec_new(0)
    var taken: [Bool; 64] = [
        false, false, false, false, false, false, false, false,
        false, false, false, false, false, false, false, false,
        false, false, false, false, false, false, false, false,
        false, false, false, false, false, false, false, false,
        false, false, false, false, false, false, false, false,
        false, false, false, false, false, false, false, false,
        false, false, false, false, false, false, false, false,
        false, false, false, false, false, false, false, false,
    ]
    var width: Int = vec_len(stores)
    var placed: Int = 0
    while placed < width {
        var best: Int = 0 - 1
        var walk: Int = 0
        while walk < width {
            if !taken[walk] {
                let candidate: StoreAgg = read_store(stores, walk)
                if best < 0 {
                    best = walk
                }
                if best >= 0 {
                    let held: StoreAgg = read_store(stores, best)
                    if better_rank(candidate, held) {
                        best = walk
                    }
                }
            }
            walk = walk + 1
        }
        if best >= 0 {
            taken[best] = true
            rank = vec_push(rank, best)
        }
        placed = placed + 1
    }
    return rank}

fn better_rank(candidate: StoreAgg, held: StoreAgg) -> Bool {
    if candidate.net > held.net {
        return true
    }
    if candidate.net < held.net {
        return false
    }
    return candidate.name.order(held.name) < 0}

fn read_rank(rank: Vec[Int], position: Int) -> Int {
    if position < 0 {
        return 0 - 1
    }
    if position >= vec_len(rank) {
        return 0 - 1
    }
    let base: *mut Int = rank.store
    let slot: *mut Int = unsafe { base + position }
    return unsafe { *slot}}

// --- rendering ------------------------------------------------------------
//
// The report is built into one `Out` block in section order. Every section
// after the header is sorted, and every number is written with the same
// `out_decimal`, so two runs over one input cannot differ by a byte.

fn render_head(out: Out, tally: Tally, checksum: Int) -> Out {
    var walking: Out = out_text(out, "# record-report ")
    walking = out_decimal(walking, REPORT_VERSION)
    walking = out_newline(walking)
    walking = out_text(walking, "# accepted ")
    walking = out_decimal(walking, tally.accepted)
    walking = out_newline(walking)
    walking = out_text(walking, "# skipped ")
    walking = out_decimal(walking, tally.comments + tally.blanks)
    walking = out_newline(walking)
    walking = out_text(walking, "# rejected ")
    walking = out_decimal(walking, tally.rejected)
    walking = out_newline(walking)
    walking = out_text(walking, "# stores ")
    walking = out_decimal(walking, tally.stores_n)
    walking = out_newline(walking)
    walking = out_text(walking, "# checksum ")
    walking = out_hex(walking, checksum)
    walking = out_newline(walking)
    walking = out_text(walking, "# duplicates ")
    walking = out_decimal(walking, tally.duplicates)
    walking = out_newline(walking)
    return walking}
/// `[totals]` states the run's arithmetic in one line each, so a reader can
/// check the report against the journal with a calculator rather than a script.

fn render_totals(out: Out, tally: Tally) -> Out {
    var walking: Out = out_text(out, "[totals]")
    walking = out_newline(walking)
    walking = out_text(walking, "records ")
    walking = out_decimal(walking, tally.accepted)
    walking = out_text(walking, " net ")
    walking = out_decimal(walking, tally.cents_total)
    walking = out_text(walking, " sales ")
    walking = out_decimal(walking, tally.kinds_net[KIND_SALE])
    walking = out_text(walking, " refunds ")
    walking = out_decimal(walking, tally.kinds_net[KIND_REFUND])
    walking = out_text(walking, " adjusts ")
    walking = out_decimal(walking, tally.kinds_net[KIND_ADJUST])
    walking = out_newline(walking)
    walking = out_text(walking, "qty ")
    walking = out_decimal(walking, tally.qty_total)
    walking = out_text(walking, " pairs ")
    walking = out_decimal(walking, tally.pairs_total)
    walking = out_text(walking, " lines ")
    walking = out_decimal(walking, tally.lines)
    walking = out_text(walking, " comments ")
    walking = out_decimal(walking, tally.comments)
    walking = out_text(walking, " blanks ")
    walking = out_decimal(walking, tally.blanks)
    walking = out_newline(walking)
    walking = out_text(walking, "seq first ")
    walking = out_decimal(walking, tally.seq_first)
    walking = out_text(walking, " last ")
    walking = out_decimal(walking, tally.seq_last)
    walking = out_text(walking, " min ")
    walking = out_decimal(walking, tally.seq_min)
    walking = out_text(walking, " max ")
    walking = out_decimal(walking, tally.seq_max)
    walking = out_newline(walking)
    return walking}

fn render_store_row(out: Out, row: StoreAgg) -> Out {
    var walking: Out = out_text_column(out, row.name, COL_STORE)
    walking = out_number_column(walking, row.count, COL_COUNT)
    walking = out_number_column(walking, row.net, COL_MONEY)
    walking = out_number_column(walking, row.sales_cents, COL_MONEY)
    walking = out_number_column(walking, row.refunds_cents, COL_MONEY)
    walking = out_number_column(walking, row.adjusts_cents, COL_MONEY)
    walking = out_number_column(walking, row.min_net, COL_MONEY)
    walking = out_number_column(walking, row.max_net, COL_MONEY)
    walking = out_number_column(walking, row.pairs, COL_COUNT)
    walking = out_number_column(walking, row.first_seq, COL_SEQ)
    walking = out_number_column(walking, row.last_seq, COL_SEQ)
    walking = out_newline(walking)
    return walking}
/// `[stores]` is the long section: one row per store with the ten numbers a
/// reconciliation needs. Its rows come from the name-sorted vector, so the
/// report is diffable between runs.

fn render_stores(out: Out, stores: Vec[StoreAgg]) -> Out {
    var walking: Out = out_text(out, "[stores]")
    walking = out_newline(walking)
    var index: Int = 0
    let width: Int = vec_len(stores)
    while index < width {
        let row: StoreAgg = read_store(stores, index)
        walking = render_store_row(walking, row)
        index = index + 1
    }
    return walking}
/// `[top]` re-ranks the same rows by net. It is a separate section rather
/// than a re-sort of `[stores]` because the two orders answer different
/// questions and a reader should not have to re-sort to answer either.

fn render_top(out: Out, stores: Vec[StoreAgg], rank: Vec[Int]) -> Out {
    var walking: Out = out_text(out, "[top]")
    walking = out_newline(walking)
    var position: Int = 0
    let width: Int = vec_len(rank)
    while position < width {
        let index: Int = read_rank(rank, position)
        let row: StoreAgg = read_store(stores, index)
        walking = out_text_column(walking, row.name, COL_STORE)
        walking = out_number_column(walking, row.net, COL_MONEY)
        walking = out_number_column(walking, row.count, COL_COUNT)
        walking = out_newline(walking)
        position = position + 1
    }
    return walking}
/// `[kinds]` and `[channels]` are emitted in their code order rather than
/// sorted by name: the codes are the schema, and a fixed order is stable even
/// when a count is zero.

fn render_kinds(out: Out, tally: Tally) -> Out {
    var walking: Out = out_text(out, "[kinds]")
    walking = out_newline(walking)
    var index: Int = 0
    while index < 3 {
        walking = out_text_column(walking, KIND_NAMES[index], COL_STORE)
        walking = out_number_column(walking, tally.kinds_n[index], COL_COUNT)
        walking = out_number_column(walking, tally.kinds_net[index], COL_MONEY)
        walking = out_newline(walking)
        index = index + 1
    }
    return walking}

fn render_channels(out: Out, tally: Tally) -> Out {
    var walking: Out = out_text(out, "[channels]")
    walking = out_newline(walking)
    var index: Int = 0
    while index < 4 {
        walking = out_text_column(walking, CHANNEL_NAMES[index], COL_STORE)
        walking = out_number_column(walking, tally.channels_n[index], COL_COUNT)
        walking = out_number_column(walking, tally.channels_net[index], COL_MONEY)
        walking = out_newline(walking)
        index = index + 1
    }
    return walking}
/// `[rejects]` is the error path's own report: one row per reason in code
/// order, including the reasons that never happened. A zero row is
/// information -- it says that failure mode was exercised and did not fire.

fn render_rejects(out: Out, tally: Tally) -> Out {
    var walking: Out = out_text(out, "[rejects]")
    walking = out_newline(walking)
    var index: Int = 0
    var total: Int = 0
    while index < REJECT_COUNT {
        walking = out_text_column(walking, REJECT_NAMES[index], COL_STORE + COL_COUNT)
        walking = out_number_column(walking, tally.rejects[index], COL_COUNT)
        walking = out_newline(walking)
        total = total + tally.rejects[index]
        index = index + 1
    }
    walking = out_text_column(walking, "rejected-total", COL_STORE + COL_COUNT)
    walking = out_number_column(walking, total, COL_COUNT)
    walking = out_newline(walking)
    return walking}
/// Renders the whole report. `(text, status)`: `status` is the byte count, or
/// `STATUS_RENDER_OVERFLOW` when the body outgrew its block.

fn render_report(tally: Tally, stores: Vec[StoreAgg], rank: Vec[Int], checksum: Int) -> (String, Int) {
    var block: Out = out_new(BODY_CAPACITY)
    block = render_head(block, tally, checksum)
    block = render_totals(block, tally)
    block = render_stores(block, stores)
    block = render_top(block, stores, rank)
    block = render_kinds(block, tally)
    block = render_channels(block, tally)
    block = render_rejects(block, tally)
    if block.overflowed {
        let dropped: Int = release(block.block)
        return ("", STATUS_RENDER_OVERFLOW)
    }
    let (text, written) = out_finish(block)
    if written <= 0 {
        return ("", STATUS_RENDER_EMPTY)
    }
    return (text, written)}

// --- reading the report back ----------------------------------------------
//
// The report is re-read as bytes and every number it states is compared with
// the number the run computed, section by section. This is the half of the
// tool that makes it a tool: the exit code says whether the file on disk
// really states what was computed, not whether the computation liked its own
// input.
//
// Two primitives are enough: `next_span` walks one space-delimited token, and
// `read_int` parses one. Both return their cursor alongside their value
// because a tuple's elements cannot be reached by name.

fn next_span(text: String, from: Int, stop: Int) -> (Int, Int) {
    var walk: Int = from
    var skipping: Bool = true
    while skipping {
        if walk >= stop {
            skipping = false
        }
        if skipping {
            if byte_of(text, walk) != BYTE_SPACE {
                skipping = false
            }
        }
        if skipping {
            walk = walk + 1
        }
    }
    var scan: Int = walk
    var closing: Bool = true
    while closing {
        if scan >= stop {
            closing = false
        }
        if closing {
            if byte_of(text, scan) == BYTE_SPACE {
                closing = false
            }
        }
        if closing {
            scan = scan + 1
        }
    }
    return (scan, walk)}
/// One integer token after `cursor`: the advanced cursor, the value, and whether
/// the token really was an integer. A missing token is `ok = false` rather than a
/// zero, so a truncated report cannot pass a numeric comparison by accident.

fn read_int(text: String, cursor: Int, stop: Int) -> (Int, Int, Bool) {
    let (after, start) = next_span(text, cursor, stop)
    if start >= stop {
        return (after, 0, false)
    }
    if after <= start {
        return (after, 0, false)
    }
    let (value, ok) = parse_signed(text, start, after)
    return (after, value, ok)}

fn number_after(text: String, start: Int, end: Int, prefix: String) -> (Int, Bool) {
    let width: Int = prefix.len()
    if end - start <= width {
        return (0, false)
    }
    var index: Int = 0
    var same: Bool = true
    while index < width {
        if byte_of(text, start + index) != byte_of(prefix, index) {
            same = false
        }
        index = index + 1
    }
    if !same {
        return (0, false)
    }
    return parse_signed(text, start + width, end)}
/// Whether `[start, end)` is exactly the literal.

fn matches_word(text: String, start: Int, end: Int, literal: String) -> Bool {
    let width: Int = literal.len()
    if end - start != width {
        return false
    }
    var index: Int = 0
    var same: Bool = true
    while index < width {
        if byte_of(text, start + index) != byte_of(literal, index) {
            same = false
        }
        index = index + 1
    }
    return same}

fn is_hex_digit(byte: Int) -> Bool {
    if byte >= BYTE_ZERO {
        if byte <= 57 {
            return true
        }
    }
    if byte >= BYTE_LOWER_A {
        if byte <= 102 {
            return true
        }
    }
    return false}

fn hex_digit(byte: Int) -> Int {
    if byte <= 57 {
        return byte - BYTE_ZERO
    }
    return byte - BYTE_LOWER_A + 10}
/// `0x`-prefixed hexadecimal, or plain hexadecimal; `(value, ok)`.

fn hex_value(text: String, start: Int, end: Int) -> (Int, Bool) {
    var cursor: Int = start
    var good: Bool = true
    if end - start > 2 {
        if byte_of(text, cursor) == BYTE_ZERO {
            if byte_of(text, cursor + 1) == 120 {
                cursor = cursor + 2
            }
        }
    }
    if cursor >= end {
        return (0, false)
    }
    var total: Int = 0
    while cursor < end {
        let byte: Int = byte_of(text, cursor)
        let digit_ok: Bool = is_hex_digit(byte)
        if digit_ok {
            total = total * 16 + hex_digit(byte)
        }
        if !digit_ok {
            good = false
        }
        cursor = cursor + 1
    }
    if !good {
        return (0, false)
    }
    return (total, true)}

// --- what the report says -------------------------------------------------

struct ReportView {
    saw_version: Bool,
    saw_checksum: Bool,
    version: Int,
    accepted: Int,
    skipped: Int,
    rejected: Int,
    stores: Int,
    duplicates: Int,
    checksum: Int,
    totals_records: Int,
    totals_net: Int,
    totals_sales: Int,
    totals_refunds: Int,
    totals_adjusts: Int,
    totals_qty: Int,
    totals_pairs: Int,
    totals_seq_first: Int,
    totals_seq_last: Int,
    store_rows: Int,
    store_count_sum: Int,
    store_net_sum: Int,
    store_sales_sum: Int,
    top_rows: Int,
    kind_rows: Int,
    kind_count_sum: Int,
    channel_rows: Int,
    channel_count_sum: Int,
    reject_rows: Int,
    reject_sum: Int,}

fn empty_view() -> ReportView {
    return ReportView {
        saw_version: false,
        saw_checksum: false,
        version: 0,
        accepted: 0,
        skipped: 0,
        rejected: 0,
        stores: 0,
        duplicates: 0,
        checksum: 0,
        totals_records: 0,
        totals_net: 0,
        totals_sales: 0,
        totals_refunds: 0,
        totals_adjusts: 0,
        totals_qty: 0,
        totals_pairs: 0,
        totals_seq_first: 0,
        totals_seq_last: 0,
        store_rows: 0,
        store_count_sum: 0,
        store_net_sum: 0,
        store_sales_sum: 0,
        top_rows: 0,
        kind_rows: 0,
        kind_count_sum: 0,
        channel_rows: 0,
        channel_count_sum: 0,
        reject_rows: 0,
        reject_sum: 0,
    }}
/// Section numbers, in report order. `0` is the header block (the `#` lines)
/// and the numbers are the `[name]` sections that follow.

const SECTION_HEADER: Int = 0

const SECTION_TOTALS: Int = 1

const SECTION_STORES: Int = 2

const SECTION_TOP: Int = 3

const SECTION_KINDS: Int = 4

const SECTION_CHANNELS: Int = 5

const SECTION_REJECTS: Int = 6
/// Which section a line belongs to: a `[name]` header starts one, any other
/// line keeps the current section.

fn section_of_line(text: String, start: Int, end: Int, current: Int) -> Int {
    let first: Int = trim_left(text, start, end)
    let last: Int = trim_right(text, first, end)
    if last - first < 3 {
        return current
    }
    if byte_of(text, first) != 91 {
        return current
    }
    var found: Int = current
    if matches_word(text, first, last, "[totals]") {
        found = SECTION_TOTALS
    }
    if matches_word(text, first, last, "[stores]") {
        found = SECTION_STORES
    }
    if matches_word(text, first, last, "[top]") {
        found = SECTION_TOP
    }
    if matches_word(text, first, last, "[kinds]") {
        found = SECTION_KINDS
    }
    if matches_word(text, first, last, "[channels]") {
        found = SECTION_CHANNELS
    }
    if matches_word(text, first, last, "[rejects]") {
        found = SECTION_REJECTS
    }
    return found}
/// The section a `[name]` header line opens, or `-1` when the line is not a
/// header. A header is never absorbed as a row of the section it opens, which is
/// what keeps the row counts equal to the number of data rows.
fn section_opening(text: String, start: Int, end: Int) -> Int {
    if end - start < 3 {
        return 0 - 1
    }
    if byte_of(text, start) != 91 {
        return 0 - 1
    }
    let opening: Int = section_of_line(text, start, end, 0 - 1)
    return opening}

/// Folds one already-trimmed line into the view. The section decides how.

fn absorb_line(text: String, start: Int, end: Int, section: Int, view: ReportView) -> ReportView {
    var next: ReportView = view
    if section == SECTION_HEADER {
        next = absorb_header(text, start, end, next)
    }
    if section == SECTION_TOTALS {
        next = absorb_totals(text, start, end, next)
    }
    if section == SECTION_STORES {
        next = absorb_store_row(text, start, end, next)
    }
    if section == SECTION_TOP {
        next.top_rows = next.top_rows + 1
    }
    if section == SECTION_KINDS {
        next = absorb_kind_row(text, start, end, next)
    }
    if section == SECTION_CHANNELS {
        next = absorb_channel_row(text, start, end, next)
    }
    if section == SECTION_REJECTS {
        next = absorb_reject_row(text, start, end, next)
    }
    return next}
/// The `#` header block. `# record-report <n>` must be there (any other
/// version is a mismatch, not an old-format file to guess at), and so must
/// `# checksum`.

fn absorb_header(text: String, start: Int, end: Int, view: ReportView) -> ReportView {
    var next: ReportView = view
    let (version, ok_version) = number_after(text, start, end, "# record-report ")
    let (accepted, ok_accepted) = number_after(text, start, end, "# accepted ")
    let (skipped, ok_skipped) = number_after(text, start, end, "# skipped ")
    let (rejected, ok_rejected) = number_after(text, start, end, "# rejected ")
    let (stores, ok_stores) = number_after(text, start, end, "# stores ")
    let (duplicates, ok_duplicates) = number_after(text, start, end, "# duplicates ")
    if ok_version {
        next.version = version
        next.saw_version = true
    }
    if ok_accepted {
        next.accepted = accepted
    }
    if ok_skipped {
        next.skipped = skipped
    }
    if ok_rejected {
        next.rejected = rejected
    }
    if ok_stores {
        next.stores = stores
    }
    if ok_duplicates {
        next.duplicates = duplicates
    }
    let prefix_width: Int = 11
    if end - start > prefix_width {
        if matches_word(text, start, start + prefix_width, "# checksum ") {
            let (checksum, ok_checksum) = hex_value(text, start + prefix_width, end)
            if ok_checksum {
                next.checksum = checksum
                next.saw_checksum = true
            }
        }
    }
    return next}
/// `records <n> net <n> sales <n> refunds <n> adjusts <n>` on the first
/// `[totals]` line, then `qty/pairs/lines/comments/blanks` and
/// `seq first/last/min/max` on the next two. Only the money numbers are
/// compared; the rest are read so that a token mismatch shifts no later value.

fn absorb_totals(text: String, start: Int, end: Int, view: ReportView) -> ReportView {
    var next: ReportView = view
    let (after_key, key_start) = next_span(text, start, end)
    let key: String = field_text(text, key_start, after_key)
    let is_records: Bool = key == "records"
    let is_qty: Bool = key == "qty"
    let is_seq: Bool = key == "seq"
    let dropped: Int = free_string(key)
    if is_records {
        let (c1, records, ok1) = read_int(text, after_key, end)
        let (c2, label_net) = next_span(text, c1, end)
        let (c3, net, ok2) = read_int(text, c2, end)
        let (c4, label_sales) = next_span(text, c3, end)
        let (c5, sales, ok3) = read_int(text, c4, end)
        let (c6, label_refunds) = next_span(text, c5, end)
        let (c7, refunds, ok4) = read_int(text, c6, end)
        let (c8, label_adjusts) = next_span(text, c7, end)
        let (c9, adjusts, ok5) = read_int(text, c8, end)
        if ok1 {
            next.totals_records = records
        }
        if ok2 {
            next.totals_net = net
        }
        if ok3 {
            next.totals_sales = sales
        }
        if ok4 {
            next.totals_refunds = refunds
        }
        if ok5 {
            next.totals_adjusts = adjusts
        }
    }
    if is_qty {
        let (c1, quantity, ok1) = read_int(text, after_key, end)
        let (c2, label_pairs) = next_span(text, c1, end)
        let (c3, pairs, ok2) = read_int(text, c2, end)
        if ok1 {
            next.totals_qty = quantity
        }
        if ok2 {
            next.totals_pairs = pairs
        }
    }
    if is_seq {
        let (c1, label_first) = next_span(text, after_key, end)
        let (c2, first, ok2) = read_int(text, c1, end)
        let (c3, label_last) = next_span(text, c2, end)
        let (c4, last, ok4) = read_int(text, c3, end)
        if ok2 {
            next.totals_seq_first = first
        }
        if ok4 {
            next.totals_seq_last = last
        }
    }
    return next}
/// One `[stores]` row: a `COL_STORE`-wide name column, then ten integers.
/// The name is not compared here (the smoke test compares the sections
/// verbatim); the numbers are summed so the sections' totals are checked
/// against the header's.

fn absorb_store_row(text: String, start: Int, end: Int, view: ReportView) -> ReportView {
    var next: ReportView = view
    let (c1, count, ok1) = read_int(text, start + COL_STORE, end)
    let (c2, net, ok2) = read_int(text, c1, end)
    let (c3, sales, ok3) = read_int(text, c2, end)
    next.store_rows = next.store_rows + 1
    if ok1 && ok2 && ok3 {
        next.store_count_sum = next.store_count_sum + count
        next.store_net_sum = next.store_net_sum + net
        next.store_sales_sum = next.store_sales_sum + sales
    }
    return next}

fn absorb_kind_row(text: String, start: Int, end: Int, view: ReportView) -> ReportView {
    var next: ReportView = view
    let (c1, count, ok1) = read_int(text, start + COL_STORE, end)
    next.kind_rows = next.kind_rows + 1
    if ok1 {
        next.kind_count_sum = next.kind_count_sum + count
    }
    return next}

fn absorb_channel_row(text: String, start: Int, end: Int, view: ReportView) -> ReportView {
    var next: ReportView = view
    let (c1, count, ok1) = read_int(text, start + COL_STORE, end)
    next.channel_rows = next.channel_rows + 1
    if ok1 {
        next.channel_count_sum = next.channel_count_sum + count
    }
    return next}
/// `[rejects]` has one row per reason plus a `rejected-total` row. The
/// reasons are summed; the total row is counted but not summed, so a missing
/// reason row would make the two disagree.

fn absorb_reject_row(text: String, start: Int, end: Int, view: ReportView) -> ReportView {
    var next: ReportView = view
    let name_end: Int = trim_right(text, start, start + COL_STORE + COL_COUNT)
    let (c1, count, ok1) = read_int(text, start + COL_STORE + COL_COUNT, end)
    let literal: String = "rejected-total"
    let literal_width: Int = literal.len()
    var probe_index: Int = 0
    var probe_same: Bool = true
    while probe_index < literal_width {
        let text_byte: Int = byte_of(text, start + probe_index)
        let literal_byte: Int = byte_of(literal, probe_index)
        if text_byte != literal_byte {
            probe_same = false
        }
        probe_index = probe_index + 1
    }
    let is_total: Bool = probe_same
    if !is_total {
        next.reject_rows = next.reject_rows + 1
        if ok1 {
            next.reject_sum = next.reject_sum + count
        }
    }
    return next}
/// Walks the whole report and produces the view.

fn read_report(text: String, width: Int) -> ReportView {
    var view: ReportView = empty_view()
    var section: Int = SECTION_HEADER
    var cursor: Int = 0
    var running: Bool = true
    while running {
        if cursor >= width {
            running = false
        }
        if running {
            let stop: Int = line_end(text, cursor)
            let first: Int = trim_left(text, cursor, stop)
            let last: Int = trim_right(text, first, stop)
            let opening: Int = section_opening(text, first, last)
            if opening >= 0 {
                section = opening
            }
            if opening < 0 {
                if last > first {
                    view = absorb_line(text, first, last, section, view)
                }
            }
            if stop >= width {
                running = false
            }
            if stop < width {
                cursor = stop + 1
            }
        }
    }
    return view}

// --- the self check -------------------------------------------------------
//
// `verify_report` compares the file's claims with the run's aggregates. Each
// disagreement owns a status, so a failing report says which equality broke.
// The comparisons are deliberately redundant where they can be: `store_count_sum`
// re-adds the per-store rows and must equal `accepted`, which is a claim the
// header makes independently. A renderer that drops a row fails that even when
// every row it did write is right.

fn verify_report(view: ReportView, tally: Tally, stores: Vec[StoreAgg], checksum: Int) -> Int {
    if !view.saw_version {
        return STATUS_VERIFY_PREFIX
    }
    if !view.saw_checksum {
        return STATUS_VERIFY_PREFIX
    }
    if view.version != REPORT_VERSION {
        return STATUS_VERIFY_PREFIX
    }
    if view.accepted != tally.accepted {
        return STATUS_VERIFY_COUNT
    }
    if view.rejected != tally.rejected {
        return STATUS_VERIFY_COUNT
    }
    if view.skipped != tally.comments + tally.blanks {
        return STATUS_VERIFY_COUNT
    }
    if view.duplicates != tally.duplicates {
        return STATUS_VERIFY_COUNT
    }
    if view.stores != tally.stores_n {
        return STATUS_VERIFY_STORES
    }
    if view.checksum != checksum {
        return STATUS_VERIFY_CHECKSUM
    }
    if view.totals_records != tally.accepted {
        return STATUS_VERIFY_TOTAL
    }
    if view.totals_net != tally.cents_total {
        return STATUS_VERIFY_TOTAL
    }
    if view.totals_sales != tally.kinds_net[KIND_SALE] {
        return STATUS_VERIFY_TOTAL
    }
    if view.totals_refunds != tally.kinds_net[KIND_REFUND] {
        return STATUS_VERIFY_TOTAL
    }
    if view.totals_adjusts != tally.kinds_net[KIND_ADJUST] {
        return STATUS_VERIFY_TOTAL
    }
    if view.store_rows != tally.stores_n {
        return STATUS_VERIFY_STORES
    }
    if view.store_count_sum != tally.accepted {
        return STATUS_VERIFY_STORES
    }
    if view.store_net_sum != tally.cents_total {
        return STATUS_VERIFY_TOTAL
    }
    if view.store_sales_sum != tally.kinds_net[KIND_SALE] {
        return STATUS_VERIFY_TOTAL
    }
    if view.top_rows != tally.stores_n {
        return STATUS_VERIFY_STORES
    }
    if view.kind_rows != 3 {
        return STATUS_VERIFY_STORES
    }
    if view.kind_count_sum != tally.accepted {
        return STATUS_VERIFY_STORES
    }
    if view.channel_rows != 4 {
        return STATUS_VERIFY_STORES
    }
    if view.channel_count_sum != tally.accepted {
        return STATUS_VERIFY_STORES
    }
    if view.reject_rows != REJECT_COUNT {
        return STATUS_VERIFY_STORES
    }
    if view.reject_sum != tally.rejected {
        return STATUS_VERIFY_TOTAL
    }
    let readded: Int = row_net_sum(stores)
    if readded != tally.cents_total {
        return STATUS_VERIFY_TOTAL
    }
    if row_count_sum(stores) != tally.accepted {
        return STATUS_VERIFY_COUNT
    }
    return STATUS_OK}
/// An independent re-add of the per-store nets, straight from the aggregate
/// vector. It exists so that a renderer bug cannot hide behind the report's own
/// self consistency.

fn row_net_sum(stores: Vec[StoreAgg]) -> Int {
    var total: Int = 0
    var index: Int = 0
    let width: Int = vec_len(stores)
    while index < width {
        let row: StoreAgg = read_store(stores, index)
        total = total + row.net
        index = index + 1
    }
    return total}

fn row_count_sum(stores: Vec[StoreAgg]) -> Int {
    var total: Int = 0
    var index: Int = 0
    let width: Int = vec_len(stores)
    while index < width {
        let row: StoreAgg = read_store(stores, index)
        total = total + row.count
        index = index + 1
    }
    return total}

// --- the error shapes of `std.io` and `std.hashmap` ------------------------
//
// The library reports failure through `Result`/`Option` now, so every call
// below is one of these four conversions. They are local to this example: a
// library function never returns a sentinel, but a status number is still the
// right thing for this program's exit code.

/// The bytes of a `read_file` result, and its length, or an empty string and
/// `-1`. `-1` is this program's own "could not read" marker, not the
/// library's: the library answers `Result.Err(IoError.Read)`.
///
/// The empty string handed back on the error path is the literal `""`, not a
/// heap block, so a caller must **not** `free_string` it: freeing a literal
/// reaches `free` with a static address and traps. Every failure branch below
/// therefore skips the release, and only the `Ok` path (which owns a buffer)
/// frees it.
fn read_pair(read: Result[String, IoError]) -> (String, Int) {
    return match read {
        Result.Ok(text) => (text, text.len()),
        Result.Err(reason) => ("", 0 - 1),
    }
}

/// The written byte count, or `-1` when the write failed.
fn written_count(stored: Result[Int, IoError]) -> Int {
    return match stored {
        Result.Ok(count) => count,
        Result.Err(reason) => 0 - 1,
    }
}

/// Whether a map insert was refused because the map could not grow.
fn map_refused(landed: Result[Bool, MapError]) -> Bool {
    return match landed {
        Result.Ok(_) => false,
        Result.Err(_) => true,
    }
}

/// Whether a map lookup found the key.
fn map_holds(found: Option[Int]) -> Bool {
    return match found {
        Option.Some(_) => true,
        Option.None => false,
    }
}

// --- the pipeline ---------------------------------------------------------
//
// One run: read the journal, scan it, order the rows, render the report, write
// it, read it back, verify. Every step returns a status, and the first
// non-zero status is the exit code -- so a failure never continues into a later
// step that would report a different number for it.

struct Run {
    tally: Tally,
    stores: Vec[StoreAgg],
    status: Int,}

fn read_journal(path: String) -> (String, Int) {
    let (text, width) = read_pair(read_file(path))
    if width < 0 {
        // No buffer to release: the error path handed back the literal `""`.
        return ("", 0 - STATUS_INPUT_UNREADABLE)
    }
    if width == 0 {
        let dropped: Int = free_string(text)
        return ("", 0 - STATUS_INPUT_EMPTY)
    }
    if width > INPUT_LIMIT {
        let dropped: Int = free_string(text)
        return ("", 0 - STATUS_INPUT_TOO_LARGE)
    }
    return (text, width)}
/// The status a negative `read_journal` width stands for. `read_journal` returns
/// a negative number rather than a positive status so that its two results stay
/// typed apart: a caller that only remembers to test `width < 0` cannot then
/// pass a status to the scanner as if it were a byte count.
fn journal_status(width: Int) -> Int {
    return 0 - width}

fn collect(text: String, width: Int) -> Run {
    let tally: Tally = empty_tally()
    var stores: Vec[StoreAgg] = vec_new(0)
    var index_of: MapIntInt = map_new(0)
    var seen: MapIntInt = map_new(0)
    let scan: Scan = scan_lines(text, width, tally, stores, index_of, seen)
    let counted: Int = map_len(seen)
    let keys: Int = map_len(index_of)
    var tally_out: Tally = scan.tally
    tally_out.stores_n = vec_len(scan.stores)
    var status: Int = scan.status
    if keys != tally_out.stores_n {
        status = STATUS_MAP_REFUSED
    }
    let seen_free: Int = seen.free()
    let keys_free: Int = index_of.free()
    return Run { tally: tally_out, stores: scan.stores, status: status }}

fn release_store_names(stores: Vec[StoreAgg]) -> Int {
    var index: Int = 0
    let width: Int = vec_len(stores)
    while index < width {
        let row: StoreAgg = read_store(stores, index)
        let dropped: Int = free_string(row.name)
        index = index + 1
    }
    return 0}
// --- public surface -------------------------------------------------------
//
// `tests/smoke.ql` imports these. Each returns an `Int` status or a plain
// number rather than a struct, so the test does not depend on this file's
// internal shapes -- an internal refactor stays internal.
//
// Paths are relative to the *current working directory*, which is the package
// root under `ql test` (`test_discovery` runs each test with the package root
// as its working directory) and the repository root under
// `ql run examples/record-report`. `main` below therefore passes repository
// relative paths, while the test passes package relative ones.

/// A `String` holding one TAB byte. Qlang string literals have no escape
/// sequences (`\t` would be two characters), so the tests name the byte here
/// rather than embedding a literal TAB in the assertion text.
pub fn tab_text() -> String {
    let block: Out = out_push(out_new(2), 9)
    let (text, written) = out_finish(block)
    return text}

/// A `String` holding one newline byte, for the same reason as `tab_text`.
pub fn newline_text() -> String {
    let block: Out = out_push(out_new(2), 10)
    let (text, written) = out_finish(block)
    return text}

/// `0` for a data line, `1` for a comment, `2` for a blank line.
pub fn classify(text: String) -> Int {
    return classify_line(text, 0, text.len())}

/// `0` when `line` is an accepted record, otherwise `1 + <reject reason>`.
/// This is the one place the parse verdict is reduced to a number, so the test
/// can assert each rejection reason without knowing the record struct.
pub fn verdict(line: String) -> Int {
    let record: Record = parse_record(line, 0, line.len())
    if record.accepted {
        return 0
    }
    return 1 + record.reject}

/// The sequence number of an accepted record, or `-1` when the line is not
/// one. A tool that silently reports `0` for an unparsed line would be a tool
/// whose failures look like data.
pub fn accepted_seq(line: String) -> Int {
    let record: Record = parse_record(line, 0, line.len())
    if !record.accepted {
        return 0 - 1
    }
    return record.seq}

/// The signed cents of an accepted record, or `0` when the line is not one
/// (call `verdict` first to tell the two apart).
pub fn accepted_cents(line: String) -> Int {
    let record: Record = parse_record(line, 0, line.len())
    if !record.accepted {
        return 0
    }
    return record.cents}

/// The store name of an accepted record, or `""` when it is not one.
pub fn accepted_store(line: String) -> String {
    let record: Record = parse_record(line, 0, line.len())
    if !record.accepted {
        return ""}
    return field_text(line, record.store_start, record.store_end)}

/// Joins fields with single TAB bytes. The parser only reads TAB separated
/// input, and Qlang string literals have no escape sequences, so a record line
/// has to be built rather than spelled. `line7` is the full record shape; the
/// shorter versions exist because "too few fields" is one of the rejections.
pub fn line2(a: String, b: String) -> String {
    return join_tab(2, a, b, "", "", "", "", "")}

pub fn line3(a: String, b: String, c: String) -> String {
    return join_tab(3, a, b, c, "", "", "", "")}

pub fn line5(a: String, b: String, c: String, d: String, e: String) -> String {
    return join_tab(5, a, b, c, d, e, "", "")}

pub fn line6(a: String, b: String, c: String, d: String, e: String, f: String) -> String {
    return join_tab(6, a, b, c, d, e, f, "")}

pub fn line7(a: String, b: String, c: String, d: String, e: String, f: String, h: String) -> String {
    return join_tab(7, a, b, c, d, e, f, h)}

pub fn line8(a: String, b: String, c: String, d: String, e: String, f: String, h: String, i: String) -> String {
    var block: Out = out_new(256)
    block = out_text(block, a)
    block = out_push(block, BYTE_TAB)
    block = out_text(block, b)
    block = out_push(block, BYTE_TAB)
    block = out_text(block, c)
    block = out_push(block, BYTE_TAB)
    block = out_text(block, d)
    block = out_push(block, BYTE_TAB)
    block = out_text(block, e)
    block = out_push(block, BYTE_TAB)
    block = out_text(block, f)
    block = out_push(block, BYTE_TAB)
    block = out_text(block, h)
    block = out_push(block, BYTE_TAB)
    block = out_text(block, i)
    let (text, written) = out_finish(block)
    return text}

/// The shared body of the `line*` helpers: `count` of the seven strings,
/// separated by single TAB bytes. Trailing empty fields are significant here,
/// which is why this appends a TAB after every field but the last.
fn join_tab(count: Int, a: String, b: String, c: String, d: String, e: String, f: String, h: String) -> String {
    var block: Out = out_new(256)
    block = out_text(block, a)
    if count > 1 {
        block = out_push(block, BYTE_TAB)
        block = out_text(block, b)
    }
    if count > 2 {
        block = out_push(block, BYTE_TAB)
        block = out_text(block, c)
    }
    if count > 3 {
        block = out_push(block, BYTE_TAB)
        block = out_text(block, d)
    }
    if count > 4 {
        block = out_push(block, BYTE_TAB)
        block = out_text(block, e)
    }
    if count > 5 {
        block = out_push(block, BYTE_TAB)
        block = out_text(block, f)
    }
    if count > 6 {
        block = out_push(block, BYTE_TAB)
        block = out_text(block, h)
    }
    let (text, written) = out_finish(block)
    return text}

/// `0` when `text` parses as a signed decimal equal to `expected`.
pub fn signed_parses_to(text: String, expected: Int) -> Int {
    let (value, ok) = parse_signed(text, 0, text.len())
    if !ok {
        return 1
    }
    if value != expected {
        return 2
    }
    return 0}

/// `0` when `text` is refused as a signed decimal (bad digit, empty, or an
/// overflow).
pub fn signed_refused(text: String) -> Int {
    let (value, ok) = parse_signed(text, 0, text.len())
    if ok {
        return 1
    }
    return 0}

/// The report's bytes rendered for `journal`, without writing anything: the
/// test compares two renderings for equality without touching the disk. `status`
/// is `STATUS_OK` or the first failure the scan hit.
pub fn render_for(journal: String) -> (String, Int) {
    let (text, width) = read_journal(journal)
    if width < 0 {
        return ("", journal_status(width))
    }
    let collected: Run = collect(text, width)
    let dropped: Int = free_string(text)
    if collected.status != STATUS_OK {
        return ("", collected.status)
    }
    let ordered: Vec[StoreAgg] = sort_stores(collected.stores)
    let rank: Vec[Int] = rank_stores(ordered)
    let (body, written) = render_report(collected.tally, ordered, rank, collected.tally.checksum)
    let released: Int = release_store_names(ordered)
    let rank_free: Int = vec_free(rank)
    let store_free: Int = vec_free(ordered)
    return (body, written)}

/// Runs the whole pipeline over `journal` and writes `report`; the return value
/// is the same status `main` would exit with.
pub fn run_pipeline(journal: String, report: String) -> Int {
    let (text, width) = read_journal(journal)
    if width < 0 {
        return journal_status(width)
    }
    let collected: Run = collect(text, width)
    let dropped: Int = free_string(text)
    if collected.status != STATUS_OK {
        return collected.status
    }
    let ordered: Vec[StoreAgg] = sort_stores(collected.stores)
    let rank: Vec[Int] = rank_stores(ordered)
    let (body, rendered) = render_report(collected.tally, ordered, rank, collected.tally.checksum)
    if rendered <= 0 {
        return rendered
    }
    let written: Int = written_count(write_file(report, body))
    let body_free: Int = free_string(body)
    if written < 0 {
        return STATUS_REPORT_UNWRITABLE
    }
    if written == 0 {
        return STATUS_REPORT_SHORT
    }
    let (read_back, back_width) = read_pair(read_file(report))
    if back_width < 0 {
        return STATUS_VERIFY_UNREADABLE
    }
    let view: ReportView = read_report(read_back, back_width)
    let back_free: Int = free_string(read_back)
    let verdict_status: Int = verify_report(view, collected.tally, ordered, collected.tally.checksum)
    let released: Int = release_store_names(ordered)
    let rank_free: Int = vec_free(rank)
    let store_free: Int = vec_free(ordered)
    return verdict_status}

/// `0` when running the pipeline twice over `journal` produces identical report
/// bytes. Two files rather than one, because a second write over the same path
/// would be identical even if the renderer were not deterministic.
pub fn idempotence(journal: String, first: String, second: String) -> Int {
    let one: Int = run_pipeline(journal, first)
    if one != STATUS_OK {
        return 100 + one
    }
    let two: Int = run_pipeline(journal, second)
    if two != STATUS_OK {
        return 200 + two
    }
    let (left, left_width) = read_pair(read_file(first))
    let (right, right_width) = read_pair(read_file(second))
    var status: Int = STATUS_OK
    if left_width != right_width {
        status = 1
    }
    if left_width == right_width {
        let same: Bool = left == right
        if !same {
            status = 2
        }
    }
    let left_free: Int = free_string(left)
    let right_free: Int = free_string(right)
    return status}

/// `0` when a CRLF journal renders exactly the bytes an LF journal does. This is
/// a property of the scanner (`is_blank` treats `\r` as blank), and it is
/// asserted rather than assumed.
pub fn line_ending_equivalence(lf_journal: String, crlf_journal: String) -> Int {
    let (left, left_status) = render_for(lf_journal)
    if left_status <= 0 {
        return 10
    }
    let (right, right_status) = render_for(crlf_journal)
    if right_status <= 0 {
        return 20
    }
    var status: Int = STATUS_OK
    let same: Bool = left == right
    if !same {
        status = 1
    }
    let left_free: Int = free_string(left)
    let right_free: Int = free_string(right)
    return status}

/// `0` when the tool refuses a journal it cannot read, with the documented
/// status rather than a crash or a zero.
pub fn missing_input_refused(path: String) -> Int {
    let (text, width) = read_pair(read_file(path))
    if width >= 0 {
        let dropped: Int = free_string(text)
        return 1
    }
    let status: Int = run_pipeline(path, "irrelevant.txt")
    if status != STATUS_INPUT_UNREADABLE {
        return 2
    }
    return 0}

// --- entry point ---------------------------------------------------------
//
// `ql run examples/record-report` runs this with the repository root as the
// working directory, so the two paths are repository relative -- the same
// convention `examples/stdlib-pipeline` uses.

fn main() -> Int {
    let from_root: Int = run_pipeline(
        "examples/record-report/data/journal.txt",
        "examples/record-report/report.txt")
    if from_root == STATUS_INPUT_UNREADABLE {
        return run_pipeline("data/journal.txt", "report.txt")
    }
    return from_root}
