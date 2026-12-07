// Self check for the QLFE record renderers in `src/dump.ql`.
//
// `ql test` runs this file with the package root as the working directory and
// turns a non-zero exit code into a failure; the code is the number of failed
// assertions, so `ok` means every rendered row matched the reference format.
//
// The expected rows are transcriptions of
// `crates/ql-frontend-oracle/src/dump.rs`: attribute order, the bare `DIAG
// idx=` and `TOK idx=` numbers, the ` eof="1"` suffix only on the
// end-of-stream token, the lowercase `\xHH` escape, and the trailing newline
// every record carries (the `META` counts summary carries none).
//
// Qlang string literals do not run escape sequences, so quotes, tabs, backslashes
// and non-ASCII bytes are emitted through `std.out.Line` byte by byte.

use selfhost.frontend.{counts_summary, diag_record, tok_record, triv_record}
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

// ---- expected rows ---------------------------------------------------------

/// `lines=3 tokens=7 trivia=2 errors=1 nodes=0`
fn counts_expected() -> String {
    var builder: Line = line_new()
    builder.text("lines=3 tokens=7 trivia=2 errors=1 nodes=0")
    return builder.finish()
}

/// `TOK idx=0 kind="Ident" text="x" span="1:1-1:2"` plus the record newline.
fn tok_row_expected() -> String {
    var builder: Line = line_new()
    builder.text("TOK idx=0 kind=")
    builder.byte(34)
    builder.text("Ident")
    builder.byte(34)
    builder.text(" text=")
    builder.byte(34)
    builder.text("x")
    builder.byte(34)
    builder.text(" span=")
    builder.byte(34)
    builder.text("1:1-1:2")
    builder.byte(34)
    builder.byte(10)
    return builder.finish()
}

/// `TOK idx=12 kind="Eof" text="" span="2:5-2:5" eof="1"` plus the newline.
fn tok_eof_expected() -> String {
    var builder: Line = line_new()
    builder.text("TOK idx=12 kind=")
    builder.byte(34)
    builder.text("Eof")
    builder.byte(34)
    builder.text(" text=")
    builder.byte(34)
    builder.byte(34)
    builder.text(" span=")
    builder.byte(34)
    builder.text("2:5-2:5")
    builder.byte(34)
    builder.text(" eof=")
    builder.byte(34)
    builder.text("1")
    builder.byte(34)
    builder.byte(10)
    return builder.finish()
}

/// `TRIV kind="line" text="// a\tb" span="1:1-1:7"` plus the newline.
fn triv_row_expected() -> String {
    var builder: Line = line_new()
    builder.text("TRIV kind=")
    builder.byte(34)
    builder.text("line")
    builder.byte(34)
    builder.text(" text=")
    builder.byte(34)
    builder.text("// a")
    builder.byte(92)
    builder.byte(116)
    builder.text("b")
    builder.byte(34)
    builder.text(" span=")
    builder.byte(34)
    builder.text("1:1-1:7")
    builder.byte(34)
    builder.byte(10)
    return builder.finish()
}

/// `TRIV kind="line" text="\xa9" span="1:1-1:2"` plus the newline.
fn triv_high_expected() -> String {
    var builder: Line = line_new()
    builder.text("TRIV kind=")
    builder.byte(34)
    builder.text("line")
    builder.byte(34)
    builder.text(" text=")
    builder.byte(34)
    builder.byte(92)
    builder.text("xa9")
    builder.byte(34)
    builder.text(" span=")
    builder.byte(34)
    builder.text("1:1-1:2")
    builder.byte(34)
    builder.byte(10)
    return builder.finish()
}

/// `DIAG idx=3 code="E-LEX-4" span="2:1-2:3" msg="bad"` plus the newline.
fn diag_row_expected() -> String {
    var builder: Line = line_new()
    builder.text("DIAG idx=")
    builder.number(3)
    builder.text(" code=")
    builder.byte(34)
    builder.text("E-LEX-4")
    builder.byte(34)
    builder.text(" span=")
    builder.byte(34)
    builder.text("2:1-2:3")
    builder.byte(34)
    builder.text(" msg=")
    builder.byte(34)
    builder.text("bad")
    builder.byte(34)
    builder.byte(10)
    return builder.finish()
}

// ---- input rows ------------------------------------------------------------

/// A line comment whose text contains a tab: `// a<TAB>b`.
fn tabbed_comment() -> String {
    var builder: Line = line_new()
    builder.text("// a")
    builder.byte(9)
    builder.text("b")
    return builder.finish()
}

/// A comment text holding the single non-ASCII byte 0xA9.
fn high_byte_comment() -> String {
    var builder: Line = line_new()
    builder.byte(169)
    return builder.finish()
}

// ---- cases -----------------------------------------------------------------

/// The `META` counts field has no trailing newline and the reference order.
fn check_counts_summary() -> Int {
    return same(counts_summary(3, 7, 2, 1, 0), counts_expected())
}

/// A token row: bare index, quoted kind/text/span, no `eof` attribute.
fn check_tok_row() -> Int {
    return same(tok_record(0, "Ident", "x", "1:1-1:2", false), tok_row_expected())
}

/// The end-of-stream row: multi-digit index and the ` eof="1"` suffix.
fn check_tok_eof_row() -> Int {
    return same(tok_record(12, "Eof", "", "2:5-2:5", true), tok_eof_expected())
}

/// A trivia row: tab escaped as `\t`, comment delimiters kept verbatim.
fn check_triv_row() -> Int {
    let input: String = tabbed_comment()
    let actual: String = triv_record("line", input, "1:1-1:7")
    let freed_input: Int = free_string(input)
    return same(actual, triv_row_expected())
}

/// A non-ASCII byte becomes a lowercase `\xHH` escape, not raw bytes.
fn check_triv_high_byte() -> Int {
    let input: String = high_byte_comment()
    let actual: String = triv_record("line", input, "1:1-1:2")
    let freed_input: Int = free_string(input)
    return same(actual, triv_high_expected())
}

/// A diagnostic row: the index is a bare number, like `TOK idx=`.
fn check_diag_row() -> Int {
    return same(diag_record(3, "E-LEX-4", "2:1-2:3", "bad"), diag_row_expected())
}

/// A message needing the QLFE escapes: `a<TAB>"<0xC3>`.
fn escaped_message() -> String {
    var builder: Line = line_new()
    builder.text("a")
    builder.byte(9)
    builder.byte(34)
    builder.byte(195)
    return builder.finish()
}

/// `DIAG idx=0 code="E-LEX-5" span="1:1-1:2" msg="a\t\"\xc3"`.
fn diag_escaped_expected() -> String {
    var builder: Line = line_new()
    builder.text("DIAG idx=")
    builder.number(0)
    builder.text(" code=")
    builder.byte(34)
    builder.text("E-LEX-5")
    builder.byte(34)
    builder.text(" span=")
    builder.byte(34)
    builder.text("1:1-1:2")
    builder.byte(34)
    builder.text(" msg=")
    builder.byte(34)
    builder.text("a")
    builder.byte(92)
    builder.byte(116)
    builder.byte(92)
    builder.byte(34)
    builder.byte(92)
    builder.byte(120)
    builder.byte(99)
    builder.byte(51)
    builder.byte(34)
    builder.byte(10)
    return builder.finish()
}

/// The diag attributes escape like every other quoted field.
fn check_diag_escaped() -> Int {
    let message: String = escaped_message()
    let actual: String = diag_record(0, "E-LEX-5", "1:1-1:2", message)
    let freed_message: Int = free_string(message)
    return same(actual, diag_escaped_expected())
}

fn main() -> Int {
    var failures: Int = 0
    failures = failures + check_counts_summary()
    failures = failures + check_tok_row()
    failures = failures + check_tok_eof_row()
    failures = failures + check_triv_row()
    failures = failures + check_triv_high_byte()
    failures = failures + check_diag_row()
    failures = failures + check_diag_escaped()
    return failures
}
