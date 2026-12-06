// Self check for `examples.qlvm`.
//
// `ql test` runs this file with the *package root* as its working directory and
// never prints: it returns an exit code equal to the number of failed checks,
// so a silent success is exit 0. Every assertion below is named so a weighted
// failure is attributable from the code alone.
//
// The test imports only what the library really exports: `pub` free functions
// and the `pub` `Vm` type with its `pub` methods. It builds its own source
// text through `std.out.Line` because Qlang string literals have no escape
// sequences (a `"\n"` would be two bytes, not a newline).

use examples.qlvm.Vm as Vm
use examples.qlvm.Label as Label
use examples.qlvm.LineInfo as LineInfo
use examples.qlvm.TraceRow as TraceRow
use examples.qlvm.opcode_for_name as opcode_for_name
use examples.qlvm.opcode_name as opcode_name
use examples.qlvm.parse_number as parse_number
use examples.qlvm.text_contains as text_contains
use examples.qlvm.text_equal as text_equal

use std.io.free_string as free_string
use std.option.Option as Option
use std.out.Line as Line
use std.out.line_new as line_new

fn check(ok: Bool) -> Int {
    return if ok { 0 } else { 1 }
}

fn check_word(ok: Bool, weight: Int) -> Int {
    return if ok { 0 } else { weight }
}

// "PUSH 7\nPUSH 5\nADD\nPRINT\nHALT" without string escapes.
fn small_source() -> String {
    var builder: Line = line_new()
    let first: Int = builder.text("PUSH 7")
    let first_newline: Int = builder.byte(10)
    let second: Int = builder.text("PUSH 5")
    let second_newline: Int = builder.byte(10)
    let third: Int = builder.text("ADD")
    let third_newline: Int = builder.byte(10)
    let fourth: Int = builder.text("PRINT")
    let fourth_newline: Int = builder.byte(10)
    let fifth: Int = builder.text("HALT")
    let fifth_newline: Int = builder.byte(10)
    return builder.finish()
}

// "BOGUS 1\nHALT"
fn bogus_source() -> String {
    var builder: Line = line_new()
    let first: Int = builder.text("BOGUS 1")
    let first_newline: Int = builder.byte(10)
    let second: Int = builder.text("HALT")
    let second_newline: Int = builder.byte(10)
    return builder.finish()
}

fn text_checks() -> Int {
    var failures: Int = 0
    failures = failures + check(text_equal("add", "add"))
    failures = failures + check(text_contains("unknown mnemonic BOGUS", "mnemonic"))
    failures = failures + check(!text_equal("add", "sub"))
    failures = failures + check(!text_contains("add", "sub"))
    failures = failures + check(text_equal("", ""))
    failures = failures + check(text_contains("anything", ""))
    return failures
}

fn number_checks() -> Int {
    var failures: Int = 0

    failures = failures + check(parse_number("123", 0, 3) == 123)
    failures = failures + check(parse_number("-7", 0, 2) == -7)
    failures = failures + check(parse_number("0x1f", 0, 4) == 31)
    failures = failures + check(parse_number("12x", 0, 3) == -1)
    failures = failures + check(parse_number("99999999", 0, 8) == -2)
    return failures
}

fn opcode_checks() -> Int {
    var failures: Int = 0
    failures = failures + check(opcode_for_name("ADD") == 6)
    failures = failures + check(opcode_for_name("HALT") == 32)
    failures = failures + check(opcode_for_name("NOPE") == -1)
    failures = failures + check(text_equal(opcode_name(6), "ADD"))
    failures = failures + check(text_equal(opcode_name(32), "HALT"))
    return failures
}

fn assemble_checks() -> Int {
    var failures: Int = 0
    let source: String = small_source()
    var machine: Vm = Vm.new()
    let assembled: Int = machine.assemble(source)
    let freed: Int = free_string(source)
    failures = failures + check(assembled == 0)
    failures = failures + check(machine.program_words() == 7)
    let started: Int = machine.run(0)
    failures = failures + check(started == 0)
    failures = failures + check(machine.halted_state())
    let output: String = machine.output_text()
    failures = failures + check(text_equal(output, "12"))
    let freed_output: Int = free_string(output)
    let listing: String = machine.disassembly()
    failures = failures + check(text_contains(listing, "PUSH 7"))
    failures = failures + check(text_contains(listing, "HALT"))
    let freed_listing: Int = free_string(listing)
    return failures
}

fn error_checks() -> Int {
    var failures: Int = 0
    let source: String = bogus_source()
    var machine: Vm = Vm.new()
    let assembled: Int = machine.assemble(source)
    let freed: Int = free_string(source)
    failures = failures + check(assembled == 1)
    failures = failures + check_word(machine.program_words() == 0, 2)
    let diagnostic: String = machine.diag_text()
    failures = failures + check(text_contains(diagnostic, "unknown mnemonic"))
    let freed_diagnostic: Int = free_string(diagnostic)
    return failures
}

fn roundtrip_checks() -> Int {
    var failures: Int = 0
    let source: String = small_source()
    var first: Vm = Vm.new()
    let assembled: Int = first.assemble(source)
    let freed: Int = free_string(source)
    failures = failures + check(assembled == 0)
    let listing: String = first.disassembly()
    var second: Vm = Vm.new()
    let assembled_again: Int = second.assemble(listing)
    failures = failures + check(assembled_again == 0)
    let listing_again: String = second.disassembly()
    failures = failures + check(text_equal(listing, listing_again))
    let freed_listing: Int = free_string(listing)
    let freed_listing_again: Int = free_string(listing_again)
    let started: Int = second.run(0)
    failures = failures + check(started == 0)
    let output: String = second.output_text()
    failures = failures + check(text_equal(output, "12"))
    let freed_output: Int = free_string(output)
    return failures
}

fn trace_checks() -> Int {
    var failures: Int = 0
    let source: String = small_source()
    var machine: Vm = Vm.new()
    let assembled: Int = machine.assemble(source)
    let freed: Int = free_string(source)
    failures = failures + check(assembled == 0)
    let started: Int = machine.run(4)
    failures = failures + check(started == 0)
    failures = failures + check(machine.trace_rows() == 4)
    let trace: String = machine.trace_text()
    failures = failures + check(text_contains(trace, "pc=0000"))
    let freed_trace: Int = free_string(trace)
    return failures
}


fn main() -> Int {
    var failures: Int = 0
    failures = failures + text_checks()
    failures = failures + number_checks()
    failures = failures + opcode_checks()
    failures = failures + assemble_checks()
    failures = failures + error_checks()
    failures = failures + roundtrip_checks()
    failures = failures + trace_checks()
    return failures
}
