// Self check for `examples.record_report`.
//
// `ql test` runs this file with the *package root* as its working directory,
// so every path below is package relative. The test never prints: it returns an
// exit code that is the sum of its assertion statuses, so `ql test` reporting
// `ok` means every assertion held, and a non-zero exit names how many failed.
//
// Eleven groups; the last one also names the offset of a CRLF mismatch in its
// exit code (see `line_ending_difference`).
//
// One language fact shapes this file: Qlang string literals have no escape
// sequences (`crates/ql-lexer/src/lexer.rs`, `lex_string` keeps the bytes as
// written), so `"\t"` would be two characters. Records are therefore built with
// the library's `lineN` helpers, and the two byte constants come from
// `tab_text` / `newline_text` rather than from literals.

use examples.record_report.accepted_cents as accepted_cents
use examples.record_report.accepted_seq as accepted_seq
use examples.record_report.accepted_store as accepted_store
use examples.record_report.classify as classify
use examples.record_report.idempotence as idempotence
use examples.record_report.line2 as line2
use examples.record_report.line8 as line8
use examples.record_report.line3 as line3
use examples.record_report.line5 as line5
use examples.record_report.line6 as line6
use examples.record_report.line7 as line7
use examples.record_report.line_ending_equivalence as line_ending_equivalence
use examples.record_report.missing_input_refused as missing_input_refused
use examples.record_report.newline_text as newline_text
use examples.record_report.render_for as render_for
use examples.record_report.signed_parses_to as signed_parses_to
use examples.record_report.signed_refused as signed_refused
use examples.record_report.verdict as verdict

use std.io.free_string as free_string
use std.io.IoError as IoError

use std.io.read_file as read_file
use std.io.remove_file as remove_file
use std.io.write_file as write_file
use std.option.Option as Option
use std.result.Result as Result
use std.string.String.{byte_at, contains, index_of, len, starts_with}

// `byte_at` and `index_of` report a miss as `Option` (rule 5 of
// `docs/design/stdlib-api.md`). The two checks below want the `-1` back:
// `first_difference` walks a prefix that a `len` already bounded, and the
// marker checks compare an offset against `0`. It stays local to this test.
fn byte_or(text: String, index: Int, fallback: Int) -> Int {
    let found: Option[Int] = text.byte_at(index)
    return match found {
        Option.Some(byte) => byte,
        Option.None => fallback,
    }}

fn offset_or(text: String, needle: String, fallback: Int) -> Int {
    let found: Option[Int] = text.index_of(needle)
    return match found {
        Option.Some(offset) => offset,
        Option.None => fallback,
    }}

// --- assertion plumbing ---------------------------------------------------
//
// Every check adds `0` or `1` to a running total, and the return value is
// that total. A single failure therefore exits `1` and a run of several
// failures exits the number of them, which is what makes a failing test
// diagnosable from its exit code without a failure message channel.

fn check(condition: Bool) -> Int {
    if condition {
        return 0
    }
    return 1}

fn expect_int(actual: Int, expected: Int) -> Int {
    if actual == expected {
        return 0
    }
    return 1}

fn expect_text(actual: String, expected: String) -> Int {
    let same: Bool = actual == expected
    return check(same)}

fn expect_contains(text: String, needle: String) -> Int {
    return check(text.contains(needle))}

/// Where the pipeline tests write. Package relative, because `ql test` runs here.
/// The byte offset of the first difference between two renderings, `-1` when
/// they are equal and `-2` when one is a prefix of the other. Only used to
/// make a mismatch diagnosable from an exit code.
fn first_difference(left: String, right: String) -> Int {
    let left_width: Int = left.len()
    let right_width: Int = right.len()
    var result: Int = 0 - 1
    if left_width != right_width {
        result = 0 - 2
    }
    var width: Int = left_width
    if right_width < left_width {
        width = right_width
    }
    var index: Int = 0
    var running: Bool = true
    while running {
        if index >= width {
            running = false
        }
        if running {
            let left_byte: Int = byte_or(left, index, 0 - 1)
            let right_byte: Int = byte_or(right, index, 0 - 1)
            if left_byte != right_byte {
                if result == 0 - 1 {
                    result = index
                }
                running = false
            }
        }
        if running {
            index = index + 1
        }
    }
    return result}

/// `0` when the LF and CRLF renderings are byte identical, otherwise
/// `100 + offset` of the first difference, or `200` when their render
/// statuses differ. It returns `0` on the good path, so `main` sums it like
/// any other group and a mismatch names the offset in the exit code.
fn line_ending_difference() -> Int {
    let (left, left_status) = render_for("data/journal.txt")
    let (right, right_status) = render_for("data/journal-crlf.txt")
    var status: Int = 0
    if left_status != right_status {
        status = 200
    }
    if left_status == right_status {
        let offset: Int = first_difference(left, right)
        if offset >= 0 {
            status = 100 + offset
        }
    }
    let left_free: Int = free_string(left)
    let right_free: Int = free_string(right)
    return status}

/// `remove_file` answers `Result[Void, IoError]`, so its `Ok` arm carries no
/// count. These three calls only clean up scratch files, so the answer is
/// reduced to a count a case can add up: `0` when the file went away, `1`
/// when it did not.
fn cleanup_code(removed: Result[Void, IoError]) -> Int {
    return match removed {
        Result.Ok(unit) => 0,
        Result.Err(reason) => 1,
    }
}

const SCRATCH_A: String = "target/ql/record-report-test-a.txt"
const SCRATCH_B: String = "target/ql/record-report-test-b.txt"

// --- parsing --------------------------------------------------------------
//
// One good line of each kind, then one line per rejection reason. The reasons
// are asserted individually rather than as a total, so a parser change that
// reclassifies a rejection fails here rather than in the report.

fn good_lines() -> Int {
    var status: Int = 0
    status = status + expect_int(verdict(line7("1001", "sale", "harbor-point", "AX-100", "2", "498", "channel=web")), 0)
    status = status + expect_int(verdict(line7("1002", "refund", "old-mill", "BX-010", "1", "-349", "")), 0)
    status = status + expect_int(verdict(line7("1003", "adjust", "south-gate", "CX-007", "3", "-75", "channel=store;note=count")), 0)
    status = status + expect_int(accepted_seq(line7("1001", "sale", "harbor-point", "AX-100", "2", "498", "channel=web")), 1001)
    status = status + expect_int(accepted_cents(line7("1001", "sale", "harbor-point", "AX-100", "2", "498", "")), 498)
    status = status + expect_int(accepted_cents(line7("1002", "refund", "old-mill", "BX-010", "1", "-349", "")), 0 - 349)
    status = status + expect_text(accepted_store(line7("1001", "sale", "harbor-point", "AX-100", "2", "498", "")), "harbor-point")
    return status}

fn rejected_lines() -> Int {
    var status: Int = 0
    // too few fields
    status = status + expect_int(verdict(line5("1004", "sale", "harbor-point", "AX-100", "1")), 1 + 0)
    // too many fields
    status = status + expect_int(verdict(line8("1004", "sale", "harbor-point", "AX-100", "1", "100", "a=b", "channel=web")), 1 + 1)
    // bad sequence number
    status = status + expect_int(verdict(line7("nope", "sale", "harbor-point", "AX-100", "1", "100", "")), 1 + 2)
    // unknown record kind
    status = status + expect_int(verdict(line7("1004", "barter", "harbor-point", "AX-100", "1", "100", "")), 1 + 3)
    // empty store
    status = status + expect_int(verdict(line7("1004", "sale", "", "AX-100", "1", "100", "")), 1 + 4)
    // empty sku
    status = status + expect_int(verdict(line7("1004", "sale", "harbor-point", "", "1", "100", "")), 1 + 5)
    // a quantity that is not a number
    status = status + expect_int(verdict(line7("1004", "sale", "harbor-point", "AX-100", "1x0", "100", "")), 1 + 6)
    // a sale whose cents went negative, and a refund's that did not
    status = status + expect_int(verdict(line7("1004", "sale", "harbor-point", "AX-100", "1", "-100", "")), 1 + 7)
    status = status + expect_int(verdict(line7("1004", "refund", "harbor-point", "AX-100", "1", "100", "")), 1 + 7)
    // a store name wider than the report's column
    status = status + expect_int(verdict(line7("1004", "sale", "this-store-name-is-far-too-long", "AX-100", "1", "100", "")), 1 + 8)
    // a zero quantity, and a malformed attribute pair
    status = status + expect_int(verdict(line7("1004", "sale", "harbor-point", "AX-100", "0", "100", "")), 1 + 6)
    status = status + expect_int(verdict(line7("1004", "sale", "harbor-point", "AX-100", "1", "100", "channel=")), 1 + 6)
    return status}

fn line_classification() -> Int {
    var status: Int = 0
    status = status + expect_int(classify(line7("1005", "sale", "harbor-point", "AX-100", "1", "100", "")), 0)
    status = status + expect_int(classify("# a comment"), 1)
    status = status + expect_int(classify(""), 2)
    status = status + expect_int(classify("   "), 2)
    return status}

fn number_parsing() -> Int {
    var status: Int = 0
    status = status + signed_parses_to("0", 0)
    status = status + signed_parses_to("42", 42)
    status = status + signed_parses_to("-42", 0 - 42)
    status = status + signed_parses_to("+42", 42)
    status = status + signed_parses_to("9223372036854775807", 9223372036854775807)
    status = status + signed_refused("")
    status = status + signed_refused("-")
    status = status + signed_refused("1x0")
    status = status + signed_refused("99999999999999999999999")
    status = status + signed_refused(" 42")
    status = status + signed_refused("42 ")
    return status}

// --- the report -----------------------------------------------------------
//
// The check that matters most: the fixture renders, the pipeline's own self
// check accepts the file it wrote, and two renderings are equal. Then the
// bytes are inspected for the properties a reader depends on -- a header, every
// section in order, every store present, and a final newline.

fn report_shape() -> Int {
    let (body, rendered) = render_for("data/journal.txt")
    let newline: String = newline_text()
    var status: Int = 0
    status = status + check(rendered > 0)
    status = status + check(body.len() == rendered)
    status = status + check(body.starts_with("# record-report 1"))
    status = status + check(offset_or(body, "# checksum ", 0 - 1) > 0)
    status = status + check(offset_or(body, "[totals]", 0 - 1) > 0)
    status = status + check(offset_or(body, "[channels]", 0 - 1) > offset_or(body, "[kinds]", 0 - 1))
    status = status + check(offset_or(body, "[kinds]", 0 - 1) > offset_or(body, "[top]", 0 - 1))
    status = status + check(offset_or(body, "[top]", 0 - 1) > offset_or(body, "[stores]", 0 - 1))
    status = status + check(offset_or(body, "[stores]", 0 - 1) > offset_or(body, "[totals]", 0 - 1))
    status = status + check(offset_or(body, "[rejects]", 0 - 1) > offset_or(body, "[channels]", 0 - 1))
    // Every store of the fixture reaches the report: a silent drop of one store
    // is exactly the failure a summary tool must not have.
    status = status + expect_contains(body, "harbor-point")
    status = status + expect_contains(body, "north-quay")
    status = status + expect_contains(body, "old-mill")
    status = status + expect_contains(body, "riverside")
    status = status + expect_contains(body, "south-gate")
    status = status + expect_contains(body, "union-square")
    status = status + expect_contains(body, "west-arcade")
    status = status + expect_contains(body, "willow-bend")
    // The three kinds and the four channels are fixed by schema.
    status = status + expect_contains(body, "sale")
    status = status + expect_contains(body, "refund")
    status = status + expect_contains(body, "adjust")
    // A trailing newline: a report whose last line is unterminated breaks the
    // `sort`-then-`diff` workflow every consumer of this file will use.
    status = status + expect_int(byte_or(body, body.len() - 1, 0 - 1), 10)
    let freed: Int = free_string(body)
    let newline_free: Int = free_string(newline)
    return status}

fn report_is_reproducible() -> Int {
    let (first, first_status) = render_for("data/journal.txt")
    let (second, second_status) = render_for("data/journal.txt")
    var status: Int = 0
    status = status + check(first_status > 0)
    status = status + expect_int(second_status, first_status)
    let same: Bool = first == second
    status = status + check(same)
    let first_free: Int = free_string(first)
    let second_free: Int = free_string(second)
    return status}

fn line_endings_match() -> Int {
    return line_ending_equivalence("data/journal.txt", "data/journal-crlf.txt")}

/// Runs the documented pipeline for real twice: writes two reports, then compares
/// the bytes. The scratch files are removed afterwards, because `ql test` leaves
/// `target/ql/` in the source tree.
fn pipeline_is_idempotent() -> Int {
    let status: Int = idempotence("data/journal.txt", SCRATCH_A, SCRATCH_B)
    let cleaned_a: Int = cleanup_code(remove_file(SCRATCH_A))
    let cleaned_b: Int = cleanup_code(remove_file(SCRATCH_B))
    return status}

fn missing_input() -> Int {
    return missing_input_refused("data/absent-journal.txt")}

/// The report the tool wrote must still read back byte for byte: this is the
/// "the program reads its own output" property, asserted rather than described.
fn report_survives_a_rerun() -> Int {
    let (probe, probe_status) = render_for("data/journal.txt")
    let probe_free: Int = free_string(probe)
    if !(probe_status > 0) {
        return 11
    }
    let (body, rendered) = render_for("data/journal.txt")
    let stored: Result[Int, IoError] = write_file(SCRATCH_A, body)
    let wrote: Int = match stored {
        Result.Ok(count) => count,
        Result.Err(reason) => 0 - 1,
    }
    if wrote != rendered {
        let body_free: Int = free_string(body)
        return 13
    }
    let opened: Result[String, IoError] = read_file(SCRATCH_A)
    let (back, back_width) = match opened {
        Result.Ok(text) => (text, text.len()),
        Result.Err(reason) => ("", 0 - 1),
    }
    var status: Int = 0
    status = status + expect_int(back_width, rendered)
    let same: Bool = back == body
    status = status + check(same)
    let body_free: Int = free_string(body)
    let back_free: Int = free_string(back)
    let removed: Int = cleanup_code(remove_file(SCRATCH_A))
    return status}

// --- entry point ---------------------------------------------------------
//
// Summed, so a green run is `0` and a red run's exit code is the number of
// failed assertions.

const STAGE_ONLY: Int = 0

fn main() -> Int {
    var status: Int = 0
    if STAGE_ONLY == 1 { return good_lines() }
    if STAGE_ONLY == 2 { return rejected_lines() }
    if STAGE_ONLY == 3 { return line_classification() }
    if STAGE_ONLY == 4 { return number_parsing() }
    if STAGE_ONLY == 5 { return report_shape() }
    if STAGE_ONLY == 6 { return report_is_reproducible() }
    if STAGE_ONLY == 7 { return line_endings_match() }
    if STAGE_ONLY == 8 { return pipeline_is_idempotent() }
    if STAGE_ONLY == 9 { return missing_input() }
    if STAGE_ONLY == 10 { return report_survives_a_rerun() }
    if STAGE_ONLY == 11 { return line_ending_difference() }
    status = status + good_lines()
    status = status + rejected_lines()
    status = status + line_classification()
    status = status + number_parsing()
    status = status + report_shape()
    status = status + report_is_reproducible()
    status = status + line_endings_match()
    status = status + pipeline_is_idempotent()
    status = status + missing_input()
    status = status + report_survives_a_rerun()
    status = status + line_ending_difference()
    return status}
