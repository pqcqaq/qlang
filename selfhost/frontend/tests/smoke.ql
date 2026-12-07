// Self check for the `selfhost.frontend` scaffold slice.
//
// `ql test` runs this file with the package root as the working directory and
// turns a non-zero exit code into a failure; the code is the number of failed
// assertions, so `ok` means every byte of the QLFE framing matched.
//
// Qlang string literals do not run escape sequences, so every expected byte
// sequence below is built through `std.out.Line` exactly like the library does.

use selfhost.frontend.attr_bool as attr_bool
use selfhost.frontend.attr_num as attr_num
use selfhost.frontend.attr_str as attr_str
use selfhost.frontend.counts_summary as counts_summary
use selfhost.frontend.document as document
use selfhost.frontend.end_record as end_record
use selfhost.frontend.eof_kind_name as eof_kind_name
use selfhost.frontend.esc as esc
use selfhost.frontend.file_record as file_record
use selfhost.frontend.line_record as line_record
use selfhost.frontend.meta_record as meta_record
use selfhost.frontend.mode_source as mode_source
use selfhost.frontend.out_path as out_path
use selfhost.frontend.quoted as quoted
use selfhost.frontend.sha_placeholder as sha_placeholder
use selfhost.frontend.span_text_between as span_text_between
use selfhost.frontend.tok_record as tok_record
use selfhost.frontend.triv_record as triv_record

use std.io.free_string as free_string
use std.out.Line as Line
use std.out.line_new as line_new
use std.string.String.{contains, ends_with, len, starts_with}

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


fn byte_text(value: Int) -> String {
    var builder: Line = line_new()
    builder.byte(value)
    return builder.finish()
}

fn newline_text() -> String {
    return byte_text(10)
}



fn two_bytes(first: Int, second: Int) -> String {
    var builder: Line = line_new()
    builder.byte(first)
    builder.byte(second)
    return builder.finish()
}

fn four_bytes(first: Int, second: Int, third: Int, fourth: Int) -> String {
    var builder: Line = line_new()
    builder.byte(first)
    builder.byte(second)
    builder.byte(third)
    builder.byte(fourth)
    return builder.finish()
}

/// `esc` of a one-byte input; the input allocation is released here.
fn esc_byte(value: Int) -> String {
    let raw: String = byte_text(value)
    let escaped: String = esc(raw)
    let freed_raw: Int = free_string(raw)
    return escaped
}

fn file_expected() -> String {
    var builder: Line = line_new()
    builder.text("FILE ")
    builder.byte(34)
    builder.text("a.ql")
    builder.byte(34)
    builder.byte(10)
    return builder.finish()
}

fn quoted_a_expected() -> String {
    var builder: Line = line_new()
    builder.byte(34)
    builder.text("a")
    builder.byte(34)
    return builder.finish()
}

fn attr_kv_expected() -> String {
    var builder: Line = line_new()
    builder.byte(32)
    builder.text("k")
    builder.byte(61)
    builder.byte(34)
    builder.text("v")
    builder.byte(34)
    return builder.finish()
}

fn attr_num_expected() -> String {
    var builder: Line = line_new()
    builder.byte(32)
    builder.text("n")
    builder.byte(61)
    builder.byte(34)
    builder.text("7")
    builder.byte(34)
    return builder.finish()
}

fn attr_bool_one_expected() -> String {
    var builder: Line = line_new()
    builder.byte(32)
    builder.text("b")
    builder.byte(61)
    builder.byte(34)
    builder.text("1")
    builder.byte(34)
    return builder.finish()
}

fn attr_bool_zero_expected() -> String {
    var builder: Line = line_new()
    builder.byte(32)
    builder.text("b")
    builder.byte(61)
    builder.byte(34)
    builder.text("0")
    builder.byte(34)
    return builder.finish()
}

fn tok_eof_expected() -> String {
    var builder: Line = line_new()
    builder.text("TOK idx=0 kind=")
    builder.byte(34)
    builder.text("Eof")
    builder.byte(34)
    builder.text(" text=")
    builder.byte(34)
    builder.byte(34)
    builder.text(" span=")
    builder.byte(34)
    builder.text("0-0")
    builder.byte(34)
    builder.text(" eof=")
    builder.byte(34)
    builder.text("1")
    builder.byte(34)
    builder.byte(10)
    return builder.finish()
}

fn tok_ident_expected() -> String {
    var builder: Line = line_new()
    builder.text("TOK idx=1 kind=")
    builder.byte(34)
    builder.text("Ident")
    builder.byte(34)
    builder.text(" text=")
    builder.byte(34)
    builder.text("x")
    builder.byte(34)
    builder.text(" span=")
    builder.byte(34)
    builder.text("1-2")
    builder.byte(34)
    builder.byte(10)
    return builder.finish()
}

fn triv_expected() -> String {
    var builder: Line = line_new()
    builder.text("TRIV kind=")
    builder.byte(34)
    builder.text("line")
    builder.byte(34)
    builder.text(" text=")
    builder.byte(34)
    builder.text("x")
    builder.byte(34)
    builder.text(" span=")
    builder.byte(34)
    builder.text("0-0")
    builder.byte(34)
    builder.byte(10)
    return builder.finish()
}

fn line_expected() -> String {
    var builder: Line = line_new()
    builder.text("LINE idx=2 start=10")
    builder.byte(10)
    return builder.finish()
}

fn meta_prefix() -> String {
    var builder: Line = line_new()
    builder.text("META sha256=")
    builder.byte(34)
    return builder.finish()
}

fn mode_needle() -> String {
    var builder: Line = line_new()
    builder.text(" mode=")
    builder.byte(34)
    builder.text("source")
    builder.byte(34)
    return builder.finish()
}

fn check_esc() -> Int {
    var failures: Int = 0
    failures = failures + same(esc("abc"), "abc")
    failures = failures + same(esc_byte(34), two_bytes(92, 34))
    failures = failures + same(esc_byte(10), two_bytes(92, 110))
    failures = failures + same(esc_byte(9), two_bytes(92, 116))
    failures = failures + same(esc_byte(92), two_bytes(92, 92))
    failures = failures + same(esc_byte(31), four_bytes(92, 120, 49, 102))
    failures = failures + same(esc_byte(127), four_bytes(92, 120, 55, 102))
    failures = failures + same(esc_byte(200), four_bytes(92, 120, 99, 56))
    let quote: String = esc_byte(34)
    failures = failures + check(quote.len() == 2)
    let freed_quote: Int = free_string(quote)
    return failures
}

fn check_records() -> Int {
    var failures: Int = 0
    failures = failures + same(counts_summary(1, 0, 0, 0, 0), "lines=1 tokens=0 trivia=0 errors=0 nodes=0")
    failures = failures + same(file_record("a.ql"), file_expected())
    failures = failures + same(quoted("a"), quoted_a_expected())
    failures = failures + same(attr_str("k", "v"), attr_kv_expected())
    failures = failures + same(attr_num("n", 7), attr_num_expected())
    failures = failures + same(attr_bool("b", true), attr_bool_one_expected())
    failures = failures + same(attr_bool("b", false), attr_bool_zero_expected())
    failures = failures + same(tok_record(0, "Eof", "", span_text_between(0, 0), true), tok_eof_expected())
    failures = failures + same(tok_record(1, "Ident", "x", "1-2", false), tok_ident_expected())
    failures = failures + same(triv_record("line", "x", "0-0"), triv_expected())
    failures = failures + same(line_record(2, 10), line_expected())
    failures = failures + same(span_text_between(3, 9), "3-9")
    failures = failures + same(eof_kind_name(5), "Eof")
    failures = failures + same(out_path("out", "src/main.ql"), "out/src_main.ql.qlfe")
    return failures
}

fn check_framing() -> Int {
    var failures: Int = 0
    let counts: String = counts_summary(1, 1, 0, 0, 0)
    let record: String = tok_record(0, "Eof", "", span_text_between(0, 0), true)
    let rendered: String = document("a.ql", sha_placeholder(), mode_source(), "tokens", counts, record)
    let file_head: String = file_expected()
    let tail: String = end_record()
    let meta_head: String = meta_prefix()
    let meta_mode: String = mode_needle()
    failures = failures + check(rendered.starts_with(file_head))
    failures = failures + check(rendered.ends_with(tail))
    failures = failures + check(rendered.contains(meta_head))
    failures = failures + check(rendered.contains(meta_mode))
    failures = failures + check(rendered.contains(counts))
    let freed_rendered: Int = free_string(rendered)
    let freed_head: Int = free_string(file_head)
    let freed_tail: Int = free_string(tail)
    let freed_meta_head: Int = free_string(meta_head)
    let freed_meta_mode: Int = free_string(meta_mode)
    let freed_counts: Int = free_string(counts)
    let freed_record: Int = free_string(record)
    return failures
}

fn check_meta() -> Int {
    var failures: Int = 0
    let counts: String = counts_summary(1, 1, 0, 0, 0)
    let meta: String = meta_record(sha_placeholder(), mode_source(), "tokens", counts)
    let meta_head: String = meta_prefix()
    let meta_mode: String = mode_needle()
    let newline: String = newline_text()
    failures = failures + check(meta.starts_with(meta_head))
    failures = failures + check(meta.contains(meta_mode))
    failures = failures + check(meta.contains(counts))
    failures = failures + check(meta.ends_with(newline))
    let freed_meta: Int = free_string(meta)
    let freed_head: Int = free_string(meta_head)
    let freed_mode: Int = free_string(meta_mode)
    let freed_newline: Int = free_string(newline)
    let freed_counts: Int = free_string(counts)
    return failures
}

fn check_span() -> Int {
    var failures: Int = 0
    let row: String = line_record(0, 0)
    let newline: String = newline_text()
    failures = failures + check(row.starts_with("LINE idx=0 start=0"))
    failures = failures + check(row.ends_with(newline))
    let freed_row: Int = free_string(row)
    let freed_newline: Int = free_string(newline)
    return failures
}

fn main() -> Int {
    var failures: Int = 0
    failures = failures + check_esc()
    failures = failures + check_records()
    failures = failures + check_framing()
    failures = failures + check_meta()
    failures = failures + check_span()
    return failures
}
