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
use std.option.Option as Option
use std.out.Line as Line
use std.out.line_new as line_new
use std.string.String.{byte_at, len}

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

/// `ql_span::locate`: resolves both ends of `span` in `source`.
pub fn locate(source: String, span: Span) -> SourceLocation {
    var index: LineIndex = LineIndex.new(source)
    let location: SourceLocation = SourceLocation {
        location_span: span,
        location_start: index.line_col(span.start()),
        location_end: index.line_col(span.end()),
    }
    index.free()
    return location
}

/// The number of tabulated line starts for `source`.
pub fn line_count(source: String) -> Int {
    var index: LineIndex = LineIndex.new(source)
    let count: Int = index.len()
    index.free()
    return count
}

/// Byte offset at which one-based `line` starts, or `-1`.
pub fn line_start_at(source: String, line: Int) -> Int {
    var index: LineIndex = LineIndex.new(source)
    let start: Int = index.line_start(line)
    index.free()
    return start
}

/// The `line:column` rendering of one byte offset.
pub fn line_col_text(source: String, offset: Int) -> String {
    var index: LineIndex = LineIndex.new(source)
    let column: LineColumn = index.line_col(offset)
    let text: String = column.text()
    index.free()
    return text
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
    var builder: Line = line_new()
    var index: LineIndex = LineIndex.new(source)
    let count: Int = index.len()
    var line: Int = 1
    while line <= count {
        let record: String = line_record(line - 1, index.line_start(line))
        builder.text(record)
        let freed: Int = free_string(record)
        line = line + 1
    }
    index.free()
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
    let value: Int = unsafe { *slot }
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
