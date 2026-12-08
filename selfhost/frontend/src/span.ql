package selfhost.frontend.span

// The span base layer: byte ranges plus the line table that turns a byte
// offset into the one-based `line:column` pair every QLFE dump field carries.
//
// The reference implementation is `crates/ql-span/src` (82 lines). Two dump
// shapes must stay apart:
//
//   * the span stage prints `LINE idx=N start=OFFSET` with **byte offsets**
//     (`line_record`, `line_table`), and
//   * `span=` / diagnostic locations print `line:column` text
//     (`span_text` keeps the byte-offset rendering of the scaffold slice;
//     `LineColumn.text`, `SourceLocation.text` and `line_col_text` are the
//     `line:column` form).
//
// `LineIndex.line_col` never clamps to the file end: an offset past the last
// byte stays on the last tabulated line and its column keeps counting, exactly
// like `ql_span::LineIndex::line_col`.

use std.array.Vec as Vec
use std.io.free_string as free_string
use std.memory.alloc_bytes as alloc_bytes
use std.memory.release_bytes as release_bytes
use std.option.Option as Option
use std.out.Line as Line
use std.out.line_new as line_new
use std.string.String.{byte_at, cell, len}
use std.string.adopt as adopt

/// A byte range in one source file: `start` inclusive, `end` exclusive.
///
/// Mirrors `ql_span::Span`; `len` is saturating, so a reversed range has length
/// zero instead of a negative one.
pub struct Span {
    span_start: Int,
    span_end: Int,
}

impl Span {
    pub fn new(start: Int, end: Int) -> Span {
        return Span { span_start: start, span_end: end }
    }

    pub fn start(&self) -> Int {
        return self.span_start
    }

    pub fn end(&self) -> Int {
        return self.span_end
    }

    /// `ql_span::Span::len`: `end.saturating_sub(start)`.
    pub fn len(&self) -> Int {
        if self.span_end > self.span_start {
            return self.span_end - self.span_start
        }
        return 0
    }

    /// `ql_span::Span::is_empty`: `start >= end`.
    pub fn is_empty(&self) -> Bool {
        return self.span_start >= self.span_end
    }

    /// `ql_span::Span::contains`: half-open byte containment.
    pub fn contains(&self, offset: Int) -> Bool {
        return self.span_start <= offset && offset < self.span_end
    }
}

/// One one-based line and column pair, mirroring `ql_span::LineColumn`.
pub struct LineColumn {
    value_line: Int,
    value_column: Int,
}

impl LineColumn {
    pub fn new(line: Int, column: Int) -> LineColumn {
        return LineColumn { value_line: line, value_column: column }
    }

    pub fn line(&self) -> Int {
        return self.value_line
    }

    pub fn column(&self) -> Int {
        return self.value_column
    }

    /// The `line:column` rendering, the oracle's `span=l:c` arm.
    pub fn text(&self) -> String {
        var builder: Line = line_new()
        builder.number(self.value_line)
        builder.byte(58)
        builder.number(self.value_column)
        return builder.finish()
    }
}

/// A span plus the resolved line/column pair at both ends, mirroring
/// `ql_span::SourceLocation` (`text` is the oracle's `span=l:c-l:c` arm).
pub struct SourceLocation {
    location_span: Span,
    location_start: LineColumn,
    location_end: LineColumn,
}

impl SourceLocation {
    pub fn span(&self) -> Span {
        return self.location_span
    }

    pub fn start(&self) -> LineColumn {
        return self.location_start
    }

    pub fn end(&self) -> LineColumn {
        return self.location_end
    }

    pub fn text(&self) -> String {
        let start: LineColumn = self.location_start
        let end: LineColumn = self.location_end
        var builder: Line = line_new()
        builder.number(start.line())
        builder.byte(58)
        builder.number(start.column())
        builder.byte(45)
        builder.number(end.line())
        builder.byte(58)
        builder.number(end.column())
        return builder.finish()
    }
}

/// Line-start byte offsets, the first one always `0`.
///
/// Mirrors `ql_span::LineIndex`: one entry per `\n` (`offset + 1`) in a single
/// forward pass, so the empty source still has line 1 at offset `0`. The table
/// is a `Vec[Int]` because a source file has no length bound at compile time.
pub struct LineIndex {
    line_starts: Vec[Int],
}

impl LineIndex {
    pub fn new(source: String) -> LineIndex {
        var starts: Vec[Int] = Vec.new(0)
        starts.push(0)
        let width: Int = source.len()
        var offset: Int = 0
        while offset < width {
            if byte_or(source, offset) == 10 {
                starts.push(offset + 1)
            }
            offset = offset + 1
        }
        return LineIndex { line_starts: starts }
    }

    /// The number of tabulated line starts: `1` for the empty source, and a
    /// trailing newline does not add a phantom start.
    pub fn len(&self) -> Int {
        let starts: Vec[Int] = self.line_starts
        return starts.len()
    }

    /// Byte offset at which one-based `line` starts, or `-1` when the line has
    /// no tabulated start. Line 1 always starts at `0`, also on the empty
    /// source; a line past a trailing newline does not exist and yields `-1`.
    pub fn line_start(&self, line: Int) -> Int {
        let starts: Vec[Int] = self.line_starts
        return start_of(starts, line)
    }

    /// `ql_span::LineIndex::line_col`.
    ///
    /// The line is the greatest tabulated start not past `offset` (binary
    /// search), and the column is `offset - start + 1`. A negative offset is
    /// clamped to `0`; an offset past the end of the file is not.
    pub fn line_col(&self, offset: Int) -> LineColumn {
        let starts: Vec[Int] = self.line_starts
        return col_of(starts, offset)
    }

    /// Releases the line table. The index must not be used afterwards.
    pub fn free(move self) -> Void {
        self.line_starts.free()
        return
    }
}

// ---- one table per source --------------------------------------------------
//
// `locate` used to build a fresh `LineIndex` on every call, and the dump
// stages call it once per token, once per trivia item and once per span line.
// Filling the table walks the entire source, so rebuilding it per record is
// quadratic in the file size: roughly `bytes x records` byte visits, which is
// enough to push a 186 KB `parser.ql` token dump past the 60 s gate while the
// same file's span stage, one `locate` per line, stays cheap.
//
// The table is a pure function of the bytes of one file, so one table per
// source is enough. The cache below owns that table in module storage and the
// public lookups read it; `LineIndex` stays the plain reference table that the
// tests build directly, on purpose.
//
// A hit is decided by comparing the bytes, never by pointer identity or
// length. The dumpers free each source when they are done with it, the
// allocator hands the same address back to the next file, and that next file
// may have the same length, so a pointer-plus-length key could serve the
// previous file's line table for the current one. Comparing the cached bytes
// exactly, as two `String`s, is still much cheaper than refilling the table.
//
// Storage is `static` scalars: v1 gives module storage to scalar statics whose
// initializer folds to a compile-time constant, raw pointers initialized to
// `none` included. `static` carries no synchronization; v1 runs one OS thread
// with cooperative scheduling, so this forward pass may own that storage.
static CACHE_READY: Bool = false
static CACHE_SOURCE: *mut U8 = none
static CACHE_SOURCE_LENGTH: Int = 0
static CACHE_STARTS: *mut U8 = none
static CACHE_STARTS_LENGTH: Int = 0

/// Makes the cached table describe exactly the bytes of `source`.
fn cache_sync(source: String) -> Void {
    let width: Int = source.len()
    if cache_hit(source, width) {
        return
    }
    cache_rebuild(source, width)
    return
}

/// Whether the cached table was built from exactly the bytes of `source`.
fn cache_hit(source: String, width: Int) -> Bool {
    let ready: Bool = CACHE_READY
    if ready {
        let cached_length: Int = CACHE_SOURCE_LENGTH
        if cached_length == width {
            if width == 0 {
                return true
            }
            let cached: String = adopt(CACHE_SOURCE, cached_length)
            let same: Bool = source == cached
            return same
        }
    }
    return false
}

/// Fills the table for `source`, installs it and releases the previous copy.
fn cache_rebuild(source: String, width: Int) -> Void {
    var count: Int = 1
    var offset: Int = 0
    while offset < width {
        if byte_or(source, offset) == 10 {
            count = count + 1
        }
        offset = offset + 1
    }
    let starts_block: *mut U8 = alloc_bytes(count * 8)
    let starts: *mut Int = unsafe {
        starts_block as *mut Int
    }
    unsafe {
        *starts = 0
    }
    var line: Int = 1
    var scan: Int = 0
    while scan < width {
        if byte_or(source, scan) == 10 {
            unsafe {
                *(starts + line) = scan + 1
            }
            line = line + 1
        }
        scan = scan + 1
    }
    var copy: *mut U8 = none
    if width > 0 {
        copy = alloc_bytes(width)
        let origin: *const U8 = source.cell()
        var index: Int = 0
        while index < width {
            unsafe {
                *(copy + index) = *(origin + index)
            }
            index = index + 1
        }
    }
    if CACHE_READY {
        let stale_starts: Int = release_bytes(CACHE_STARTS)
        if CACHE_SOURCE_LENGTH > 0 {
            let stale_source: Int = release_bytes(CACHE_SOURCE)
        }
    }
    CACHE_STARTS = starts_block
    CACHE_STARTS_LENGTH = count
    CACHE_SOURCE = copy
    CACHE_SOURCE_LENGTH = width
    CACHE_READY = true
    return
}

/// `start_of` on the cached table: the offset of one-based `line`, or `-1`.
fn cache_line_start(line: Int) -> Int {
    if line < 1 {
        return 0 - 1
    }
    if line > CACHE_STARTS_LENGTH {
        return 0 - 1
    }
    let starts: *mut Int = unsafe {
        CACHE_STARTS as *mut Int
    }
    return unsafe {
        *(starts + (line - 1))
    }
}

/// `line_col` on the cached table: greatest tabulated start not past `offset`,
/// plus one. A negative offset is clamped to `0`; an offset past the end of the
/// file is not.
fn cache_line_col(offset: Int) -> LineColumn {
    var target: Int = offset
    if target < 0 {
        target = 0
    }
    var low: Int = 1
    var high: Int = CACHE_STARTS_LENGTH
    while low < high {
        let middle: Int = low + (high - low + 1) / 2
        if cache_line_start(middle) <= target {
            low = middle
        } else {
            high = middle - 1
        }
    }
    let origin: Int = cache_line_start(low)
    var extra: Int = target - origin
    if extra < 0 {
        extra = 0
    }
    return LineColumn.new(low, extra + 1)
}

/// `ql_span::locate`: resolves both ends of `span` in `source`.
///
/// Reads the table cached for this source instead of refilling a `LineIndex`
/// per call; the result is byte-identical to building one per call.
pub fn locate(source: String, span: Span) -> SourceLocation {
    cache_sync(source)
    let location: SourceLocation = SourceLocation { location_span: span, location_start: cache_line_col(span.start()), location_end: cache_line_col(span.end()) }
    return location
}

/// The number of tabulated line starts for `source`.
pub fn line_count(source: String) -> Int {
    cache_sync(source)
    return CACHE_STARTS_LENGTH
}

/// Byte offset at which one-based `line` starts, or `-1`.
pub fn line_start_at(source: String, line: Int) -> Int {
    cache_sync(source)
    return cache_line_start(line)
}

/// The `line:column` rendering of one byte offset.
pub fn line_col_text(source: String, offset: Int) -> String {
    cache_sync(source)
    let column: LineColumn = cache_line_col(offset)
    return column.text()
}

/// The `line:column-line:column` rendering of a byte range.
pub fn locate_text(source: String, start: Int, end: Int) -> String {
    let span: Span = Span.new(start, end)
    let location: SourceLocation = locate(source, span)
    return location.text()
}

/// One line of `source` with Rust `str::lines` semantics: the newline is not
/// part of the line, a `\r` immediately before the `\n` is not either, a
/// trailing newline does not add an empty last line, and an out-of-range line
/// (or the empty source) is the empty string.
pub fn slice_for_line(source: String, line: Int) -> String {
    var builder: Line = line_new()
    if line < 1 {
        return builder.finish()
    }
    let width: Int = source.len()
    if width == 0 {
        return builder.finish()
    }
    var line_start: Int = 0
    var line_end: Int = 0 - 1
    var line_number: Int = 1
    var cursor: Int = 0
    while cursor < width {
        if byte_or(source, cursor) == 10 {
            if line_number == line {
                line_end = cursor
                break
            }
            line_number = line_number + 1
            line_start = cursor + 1
        }
        cursor = cursor + 1
    }
    if line_end < 0 {
        if line_number != line {
            return builder.finish()
        }
        if byte_or(source, width - 1) == 10 {
            return builder.finish()
        }
        line_end = width
    }
    if line_end > line_start && byte_or(source, line_end - 1) == 13 {
        line_end = line_end - 1
    }
    var index: Int = line_start
    while index < line_end {
        builder.byte(byte_or(source, index))
        index = index + 1
    }
    return builder.finish()
}

/// The number of lines Rust `str::lines` would yield: every `\n` starts a line
/// terminator, and a final chunk without a newline is one more line.
pub fn lines_count(source: String) -> Int {
    let width: Int = source.len()
    if width == 0 {
        return 0
    }
    var count: Int = 0
    var cursor: Int = 0
    while cursor < width {
        if byte_or(source, cursor) == 10 {
            count = count + 1
        }
        cursor = cursor + 1
    }
    if byte_or(source, width - 1) != 10 {
        count = count + 1
    }
    return count
}

/// The whole span stage block for `source`: one `LINE idx=N start=OFFSET`
/// record per tabulated line start, in order.
pub fn line_table(source: String) -> String {
    cache_sync(source)
    var builder: Line = line_new()
    let count: Int = CACHE_STARTS_LENGTH
    var line: Int = 1
    while line <= count {
        let record: String = line_record(line - 1, cache_line_start(line))
        builder.text(record)
        let freed: Int = free_string(record)
        line = line + 1
    }
    return builder.finish()
}

/// Placeholder rendering: `<start>-<end>` byte offsets.
pub fn span_text(span: Span) -> String {
    var builder: Line = line_new()
    builder.number(span.start())
    builder.byte(45)
    builder.number(span.end())
    return builder.finish()
}

/// The zero-width span at the end of a source file.
pub fn eof_span(offset: Int) -> Span {
    return Span.new(offset, offset)
}

/// One `LINE` record of the span stage: the byte offset at which line `index`
/// starts. The record carries its own trailing newline.
pub fn line_record(index: Int, start: Int) -> String {
    var builder: Line = line_new()
    builder.text("LINE idx=")
    builder.number(index)
    builder.text(" start=")
    builder.number(start)
    builder.byte(10)
    return builder.finish()
}

/// The byte at `index`, or `0` when the offset is outside `text`.
///
/// Only callers that already bounded the offset use it, so a `0` never stands
/// in for a real byte.
fn byte_or(text: String, index: Int) -> Int {
    let found: Option[Int] = text.byte_at(index)
    return match found {
        Option.Some(byte) => byte,
        Option.None => 0,
    }
}

/// `start_of` on a bare table: the offset of one-based `line`, or `-1`.
fn start_of(starts: Vec[Int], line: Int) -> Int {
    if line < 1 {
        return 0 - 1
    }
    if line > starts.len() {
        return 0 - 1
    }
    let slot: *mut Int = starts.get(line - 1)
    let empty: *mut Int = none
    if slot == empty {
        return 0 - 1
    }
    let value: Int = unsafe {
        *slot
    }
    return value
}

/// `line_col` on a bare table: greatest start not past `offset`, plus one.
fn col_of(starts: Vec[Int], offset: Int) -> LineColumn {
    var target: Int = offset
    if target < 0 {
        target = 0
    }
    var low: Int = 1
    var high: Int = starts.len()
    while low < high {
        let middle: Int = low + (high - low + 1) / 2
        if start_of(starts, middle) <= target {
            low = middle
        } else {
            high = middle - 1
        }
    }
    let origin: Int = start_of(starts, low)
    var extra: Int = target - origin
    if extra < 0 {
        extra = 0
    }
    return LineColumn.new(low, extra + 1)
}
