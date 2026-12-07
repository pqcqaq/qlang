// Self check for the `selfhost.frontend` span base layer.
//
// `ql test` runs this file with the package root as the working directory and
// turns a non-zero exit code into a failure; the code is the number of failed
// assertions, so `ok` means the line table and the byte-offset positions match
// the `ql-span` reference on every shape below.
//
// Qlang string literals do not run escape sequences, so every fixture and
// every expected byte sequence is built through `std.out.Line` exactly like the
// library does. The cases cover the shapes the `span` dump stage must survive:
// the empty file, a single unterminated line, an unterminated last line, a
// trailing newline (no phantom line), a run of blank lines, and CRLF input.

use selfhost.frontend.span_line_col as span_line_col
use selfhost.frontend.span_line_count as span_line_count
use selfhost.frontend.span_line_start as span_line_start
use selfhost.frontend.span_line_table as span_line_table
use selfhost.frontend.span_lines_count as span_lines_count
use selfhost.frontend.span_locate_text as span_locate_text
use selfhost.frontend.span_slice_line as span_slice_line
use selfhost.frontend.span_text_between as span_text_between

use std.io.free_string as free_string
use std.out.Line as Line
use std.out.line_new as line_new

fn check(condition: Bool) -> Int {
    if condition {
        return 0
    }
    return 1
}

/// Compare two strings and release both: one string never outlives a check.
fn same(actual: String, expected: String) -> Int {
    let equal: Bool = actual == expected
    let freed_actual: Int = free_string(actual)
    let freed_expected: Int = free_string(expected)
    return check(equal)
}

// ---- fixtures --------------------------------------------------------------

fn empty_text() -> String {
    var builder: Line = line_new()
    return builder.finish()
}

/// `abc`
fn single_line_text() -> String {
    var builder: Line = line_new()
    builder.text("abc")
    return builder.finish()
}

/// `a\nb`
fn two_line_text() -> String {
    var builder: Line = line_new()
    builder.text("a")
    builder.byte(10)
    builder.text("b")
    return builder.finish()
}

/// `a\n`
fn trailing_newline_text() -> String {
    var builder: Line = line_new()
    builder.text("a")
    builder.byte(10)
    return builder.finish()
}

/// `a\n\n\nb`
fn blank_run_text() -> String {
    var builder: Line = line_new()
    builder.text("a")
    builder.byte(10)
    builder.byte(10)
    builder.byte(10)
    builder.text("b")
    return builder.finish()
}

/// `a\r\nb\r\n`
fn crlf_lines_text() -> String {
    var builder: Line = line_new()
    builder.text("a")
    builder.byte(13)
    builder.byte(10)
    builder.text("b")
    builder.byte(13)
    builder.byte(10)
    return builder.finish()
}

fn one_row_table() -> String {
    var builder: Line = line_new()
    builder.text("LINE idx=0 start=0")
    builder.byte(10)
    return builder.finish()
}

fn two_row_table() -> String {
    var builder: Line = line_new()
    builder.text("LINE idx=0 start=0")
    builder.byte(10)
    builder.text("LINE idx=1 start=2")
    builder.byte(10)
    return builder.finish()
}

fn trailing_row_table() -> String {
    var builder: Line = line_new()
    builder.text("LINE idx=0 start=0")
    builder.byte(10)
    builder.text("LINE idx=1 start=2")
    builder.byte(10)
    return builder.finish()
}

fn blank_run_row_table() -> String {
    var builder: Line = line_new()
    builder.text("LINE idx=0 start=0")
    builder.byte(10)
    builder.text("LINE idx=1 start=2")
    builder.byte(10)
    builder.text("LINE idx=2 start=3")
    builder.byte(10)
    builder.text("LINE idx=3 start=4")
    builder.byte(10)
    return builder.finish()
}

fn crlf_row_table() -> String {
    var builder: Line = line_new()
    builder.text("LINE idx=0 start=0")
    builder.byte(10)
    builder.text("LINE idx=1 start=3")
    builder.byte(10)
    builder.text("LINE idx=2 start=6")
    builder.byte(10)
    return builder.finish()
}

// ---- checks ----------------------------------------------------------------

fn check_empty_file() -> Int {
    var failures: Int = 0
    let source: String = empty_text()
    // The empty source still tabulates line 1 at offset 0, but `str::lines`
    // yields nothing and line 2 does not exist.
    failures = failures + check(span_line_count(source) == 1)
    failures = failures + check(span_line_start(source, 1) == 0)
    failures = failures + check(span_line_start(source, 2) == 0 - 1)
    failures = failures + check(span_line_start(source, 0) == 0 - 1)
    failures = failures + check(span_lines_count(source) == 0)
    failures = failures + same(span_line_col(source, 0), "1:1")
    failures = failures + same(span_slice_line(source, 1), "")
    failures = failures + same(span_line_table(source), one_row_table())
    let freed_source: Int = free_string(source)
    return failures
}

fn check_single_line() -> Int {
    var failures: Int = 0
    let source: String = single_line_text()
    failures = failures + check(span_line_count(source) == 1)
    failures = failures + check(span_line_start(source, 1) == 0)
    failures = failures + check(span_line_start(source, 2) == 0 - 1)
    failures = failures + check(span_lines_count(source) == 1)
    failures = failures + same(span_line_col(source, 0), "1:1")
    failures = failures + same(span_line_col(source, 1), "1:2")
    failures = failures + same(span_line_col(source, 3), "1:4")
    // Past the last byte the position stays on line 1 and keeps counting.
    failures = failures + same(span_line_col(source, 9), "1:10")
    failures = failures + same(span_slice_line(source, 1), "abc")
    failures = failures + same(span_slice_line(source, 2), "")
    failures = failures + same(span_locate_text(source, 0, 1), "1:1-1:2")
    failures = failures + same(span_locate_text(source, 0, 3), "1:1-1:4")
    failures = failures + same(span_locate_text(source, 3, 3), "1:4-1:4")
    failures = failures + same(span_line_table(source), one_row_table())
    let freed_source: Int = free_string(source)
    return failures
}

fn check_two_lines() -> Int {
    var failures: Int = 0
    let source: String = two_line_text()
    failures = failures + check(span_line_count(source) == 2)
    failures = failures + check(span_line_start(source, 1) == 0)
    failures = failures + check(span_line_start(source, 2) == 2)
    failures = failures + check(span_line_start(source, 3) == 0 - 1)
    failures = failures + check(span_lines_count(source) == 2)
    failures = failures + same(span_line_col(source, 1), "1:2")
    failures = failures + same(span_line_col(source, 2), "2:1")
    failures = failures + same(span_line_col(source, 3), "2:2")
    failures = failures + same(span_line_col(source, 0), "1:1")
    // A negative offset is clamped to the first byte instead of underflowing.
    failures = failures + same(span_line_col(source, 0 - 5), "1:1")
    failures = failures + same(span_slice_line(source, 1), "a")
    failures = failures + same(span_slice_line(source, 2), "b")
    failures = failures + same(span_slice_line(source, 3), "")
    failures = failures + same(span_locate_text(source, 0, 3), "1:1-2:2")
    failures = failures + same(span_locate_text(source, 1, 2), "1:2-2:1")
    failures = failures + same(span_line_table(source), two_row_table())
    let freed_source: Int = free_string(source)
    return failures
}

fn check_trailing_newline() -> Int {
    var failures: Int = 0
    let source: String = trailing_newline_text()
    // The newline terminates line 1, so there is no line 2 start, but the line
    // counter still reports two starts because the file ends with a newline.
    failures = failures + check(span_line_count(source) == 2)
    failures = failures + check(span_line_start(source, 2) == 2)
    failures = failures + check(span_line_start(source, 3) == 0 - 1)
    failures = failures + check(span_lines_count(source) == 1)
    failures = failures + same(span_line_col(source, 2), "2:1")
    // An offset at the very end is beyond the last tabulated line's bytes, but
    // the position still names line 2, column 2.
    failures = failures + same(span_line_col(source, 3), "2:2")
    failures = failures + same(span_slice_line(source, 1), "a")
    failures = failures + same(span_slice_line(source, 2), "")
    failures = failures + same(span_locate_text(source, 0, 2), "1:1-2:1")
    failures = failures + same(span_line_table(source), trailing_row_table())
    let freed_source: Int = free_string(source)
    return failures
}

fn check_blank_run() -> Int {
    var failures: Int = 0
    let source: String = blank_run_text()
    failures = failures + check(span_line_count(source) == 4)
    failures = failures + check(span_line_start(source, 1) == 0)
    failures = failures + check(span_line_start(source, 2) == 2)
    failures = failures + check(span_line_start(source, 3) == 3)
    failures = failures + check(span_line_start(source, 4) == 4)
    failures = failures + check(span_line_start(source, 5) == 0 - 1)
    failures = failures + check(span_lines_count(source) == 4)
    failures = failures + same(span_line_col(source, 2), "2:1")
    failures = failures + same(span_line_col(source, 3), "3:1")
    failures = failures + same(span_line_col(source, 4), "4:1")
    failures = failures + same(span_line_col(source, 5), "4:2")
    failures = failures + same(span_slice_line(source, 1), "a")
    failures = failures + same(span_slice_line(source, 2), "")
    failures = failures + same(span_slice_line(source, 3), "")
    failures = failures + same(span_slice_line(source, 4), "b")
    failures = failures + same(span_slice_line(source, 5), "")
    failures = failures + same(span_locate_text(source, 1, 4), "1:2-4:1")
    failures = failures + same(span_line_table(source), blank_run_row_table())
    let freed_source: Int = free_string(source)
    return failures
}

fn check_crlf() -> Int {
    var failures: Int = 0
    let source: String = crlf_lines_text()
    failures = failures + check(span_line_count(source) == 3)
    failures = failures + check(span_line_start(source, 1) == 0)
    failures = failures + check(span_line_start(source, 2) == 3)
    failures = failures + check(span_line_start(source, 3) == 6)
    failures = failures + check(span_line_start(source, 4) == 0 - 1)
    // `str::lines` drops the `\r` before the `\n`, so a trailing newline plus
    // CRLF terminators still yields only two lines.
    failures = failures + check(span_lines_count(source) == 2)
    failures = failures + same(span_line_col(source, 1), "1:2")
    // Offset 2 is the `\r`; it counts as a column byte, not a line break.
    failures = failures + same(span_line_col(source, 2), "1:3")
    failures = failures + same(span_line_col(source, 3), "2:1")
    failures = failures + same(span_line_col(source, 6), "3:1")
    failures = failures + same(span_slice_line(source, 1), "a")
    failures = failures + same(span_slice_line(source, 2), "b")
    failures = failures + same(span_slice_line(source, 3), "")
    failures = failures + same(span_locate_text(source, 0, 3), "1:1-2:1")
    failures = failures + same(span_line_table(source), crlf_row_table())
    let freed_source: Int = free_string(source)
    return failures
}

/// The scaffold slice's byte-offset rendering must not drift while the line
/// table is added.
fn check_scaffold_span_text() -> Int {
    var failures: Int = 0
    failures = failures + same(span_text_between(3, 9), "3-9")
    failures = failures + same(span_text_between(0, 0), "0-0")
    return failures
}

fn main() -> Int {
    var failures: Int = 0
    failures = failures + check_empty_file()
    failures = failures + check_single_line()
    failures = failures + check_two_lines()
    failures = failures + check_trailing_newline()
    failures = failures + check_blank_run()
    failures = failures + check_crlf()
    failures = failures + check_scaffold_span_text()
    return failures
}
