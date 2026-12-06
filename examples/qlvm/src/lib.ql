// `examples.qlvm`: a stack virtual machine, an assembler, and a disassembler
// written in Qlang, over the standard library that exists today.
//
// The example is one deterministic program with one job: turn a small assembly
// language into machine words, run those words on a stack machine, and prove
// the round trips hold. It is a "real program" in the sense the self-hosting
// roadmap cares about -- a text front end, an encoder, an interpreter loop, a
// printer, and a test suite -- and it avoids every runtime dependency a
// compiler cannot yet carry: no networking, no threads, no files, no `Rc`.
//
// The machine (`QLVM`) has:
//   * 1024 one-word slots of code, 256 words of data memory,
//     a 64-word data stack, a 32-word call stack;
//   * 33 opcodes: arithmetic, bitwise, comparison, branch, call/return,
//     memory load/store, print (decimal), emit (one byte), halt;
//   * a step budget (`MAX_STEPS`), so a non-terminating program reports an
//     error instead of hanging.
//
// The assembler is two passes over a newline-separated source string:
//   pass 1  scans each line, trims comments and blanks, records `label:`
//           definitions with their code address, validates the mnemonic and
//           whether it takes an operand, and records one `LineInfo` per line;
//   pass 2  re-walks the recorded lines, resolves operands (decimal, `0x`
//           hexadecimal, or a label), checks the operand range, and writes
//           the encoded words into `Vm.code`.
//
// The example also ships a disassembler (machine words back to text) and uses
// it for a round-trip check: assemble -> disassemble -> assemble again and
// compare the two disassemblies. The test suite at the bottom assembles eight
// small programs, checks their exact output bytes, checks six assembler
// diagnostics, checks six runtime faults, and checks the listing, trace,
// disassembly and opcode table. `main` returns 0 only when every check passes.
//
// --- what the language made awkward (see the example README for the list) ---
//
// 1. Cross-package `String` concatenation is not available: `extend String`
//    methods with a by-value `self` receiver (`concat`, `repeat`, `trim`, ...)
//    have no bridge declaration in a dependent package, and there is no
//    `+` on strings. Every string this program builds, including the source
//    text, diagnostics, listing and machine output, goes through
//    `std.out.Line` (text / number / byte / finish) instead.
// 2. Cross-package generic functions are not lowerable: `std.string.join`,
//    `std.option.unwrap_or` and friends report "cannot synthesize direct
//    dependency public function bridge for generic function". So this program
//    does not use them; the two loops that need that shape are written out.
// 3. String literals have no escape sequences, so a newline byte cannot be
//    written in a literal. Sources are built as an array of one-line literals
//    joined by `Line.byte(10)`.
// 4. A `match` statement whose arms assign inside blocks still has to agree on
//    one type; expression-position `match` returning `Int` is the shape that
//    works cleanly here.

use std.io.free_string as free_string
use std.option.Option as Option
use std.out.Line as Line
use std.out.line_new as line_new
use std.string.String.{byte_at, len, slice}

// --- status codes ---------------------------------------------------------

const ASSEMBLE_OK: Int = 0
const ERR_UNKNOWN_MNEMONIC: Int = 1
const ERR_MISSING_OPERAND: Int = 2
const ERR_UNEXPECTED_OPERAND: Int = 3
const ERR_DUPLICATE_LABEL: Int = 4
const ERR_UNDEFINED_LABEL: Int = 5
const ERR_BAD_OPERAND: Int = 6
const ERR_OPERAND_RANGE: Int = 7
const ERR_CODE_FULL: Int = 8
const ERR_TOO_MANY_LABELS: Int = 9
const ERR_TOO_MANY_LINES: Int = 10
const ERR_BAD_LABEL: Int = 11

const VM_OK: Int = 0
const ERR_STACK_UNDERFLOW: Int = 20
const ERR_STACK_OVERFLOW: Int = 21
const ERR_DIVIDE_BY_ZERO: Int = 22
const ERR_CALL_UNDERFLOW: Int = 23
const ERR_CALL_OVERFLOW: Int = 24
const ERR_PC_RANGE: Int = 25
const ERR_MEMORY_RANGE: Int = 26
const ERR_UNKNOWN_OPCODE: Int = 27
const ERR_STEP_LIMIT: Int = 28
const ERR_EMIT_RANGE: Int = 29
const ERR_OUTPUT_FULL: Int = 30
const ERR_NO_HALT: Int = 31

// --- machine limits -------------------------------------------------------

const CODE_CAPACITY: Int = 1024
const MEMORY_CAPACITY: Int = 256
const STACK_CAPACITY: Int = 64
const CALL_CAPACITY: Int = 32
const OUTPUT_CAPACITY: Int = 256
const DIAG_CAPACITY: Int = 512
const TRACE_CAPACITY: Int = 64
const LABEL_CAPACITY: Int = 32
const LINE_CAPACITY: Int = 128
const MAX_STEPS: Int = 20000
const OPERAND_LIMIT: Int = 1000000
const PARSE_FAILED: Int = -1
const PARSE_RANGE: Int = -2

// --- byte constants -------------------------------------------------------

const BYTE_TAB: Int = 9
const BYTE_NEWLINE: Int = 10
const BYTE_SPACE: Int = 32
const BYTE_HASH: Int = 35
const BYTE_SEMICOLON: Int = 59
const BYTE_COLON: Int = 58
const BYTE_MINUS: Int = 45
const BYTE_ZERO: Int = 48
const BYTE_NINE: Int = 57
const BYTE_UPPER_X: Int = 88
const BYTE_LOWER_X: Int = 120
const BYTE_LOWER_A: Int = 97
const BYTE_LOWER_F: Int = 102
const BYTE_UPPER_A: Int = 65
const BYTE_UPPER_F: Int = 70

// --- opcodes --------------------------------------------------------------
//
// Each opcode has a fixed number of operand words after it (`OPCODE_OPERANDS`):
// zero for stack-only instructions, one for immediates, addresses and memory
// slots. `code_len` counts words, not instructions, and labels resolve to word
// addresses.

const OP_NOP: Int = 0
const OP_PUSH: Int = 1
const OP_POP: Int = 2
const OP_DUP: Int = 3
const OP_SWAP: Int = 4
const OP_OVER: Int = 5
const OP_ADD: Int = 6
const OP_SUB: Int = 7
const OP_MUL: Int = 8
const OP_DIV: Int = 9
const OP_MOD: Int = 10
const OP_NEG: Int = 11
const OP_AND: Int = 12
const OP_OR: Int = 13
const OP_XOR: Int = 14
const OP_SHL: Int = 15
const OP_SHR: Int = 16
const OP_EQ: Int = 17
const OP_NE: Int = 18
const OP_LT: Int = 19
const OP_LE: Int = 20
const OP_GT: Int = 21
const OP_GE: Int = 22
const OP_JMP: Int = 23
const OP_JZ: Int = 24
const OP_JNZ: Int = 25
const OP_CALL: Int = 26
const OP_RET: Int = 27
const OP_LOAD: Int = 28
const OP_STORE: Int = 29
const OP_PRINT: Int = 30
const OP_EMIT: Int = 31
const OP_HALT: Int = 32
const OPCODE_COUNT: Int = 33

const OPCODE_NAMES: [String; 33] = [
    "NOP",
    "PUSH",
    "POP",
    "DUP",
    "SWAP",
    "OVER",
    "ADD",
    "SUB",
    "MUL",
    "DIV",
    "MOD",
    "NEG",
    "AND",
    "OR",
    "XOR",
    "SHL",
    "SHR",
    "EQ",
    "NE",
    "LT",
    "LE",
    "GT",
    "GE",
    "JMP",
    "JZ",
    "JNZ",
    "CALL",
    "RET",
    "LOAD",
    "STORE",
    "PRINT",
    "EMIT",
    "HALT",
]

const OPCODE_OPERANDS: [Int; 33] = [
    0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 1, 1, 1, 1, 0, 1, 1, 0, 0, 0,
]

// --- records --------------------------------------------------------------

pub struct Label {
    start: Int,
    length: Int,
    address: Int,
    defined: Bool,
}

pub struct LineInfo {
    start: Int,
    length: Int,
    label_start: Int,
    label_len: Int,
    mnemonic_start: Int,
    mnemonic_len: Int,
    operand_start: Int,
    operand_len: Int,
    address: Int,
}

pub struct TraceRow {
    pc: Int,
    opcode: Int,
    depth: Int,
    top: Int,
}

fn label_zero() -> Label {
    return Label { start: 0, length: 0, address: 0, defined: false }
}

fn line_info_zero() -> LineInfo {
    return LineInfo {
        start: 0,
        length: 0,
        label_start: 0,
        label_len: 0,
        mnemonic_start: 0,
        mnemonic_len: 0,
        operand_start: 0,
        operand_len: 0,
        address: 0,
    }
}

fn trace_zero() -> TraceRow {
    return TraceRow { pc: 0, opcode: 0, depth: 0, top: 0 }
}

// --- text helpers ---------------------------------------------------------
//
// `String` comparisons are not available as operators, and cross-package
// generic helpers cannot be bridged, so the three comparisons this program
// needs live here: whole-string equality, a span-to-string comparison, and a
// substring search for the diagnostic checks.

fn byte_at_or(text: String, index: Int, fallback: Int) -> Int {
    let width: Int = text.len()
    if index < 0 {
        return fallback
    }
    if index >= width {
        return fallback
    }
    let fetched: Int = match byte_at(text, index) {
        Option.Some(found) => found,
        Option.None => fallback,
    }
    return fetched
}

pub fn text_equal(left: String, right: String) -> Bool {
    let left_width: Int = left.len()
    let right_width: Int = right.len()
    if left_width != right_width {
        return false
    }
    var index: Int = 0
    while index < left_width {
        let left_byte: Int = byte_at_or(left, index, -1)
        let right_byte: Int = byte_at_or(right, index, -2)
        if left_byte != right_byte {
            return false
        }
        index = index + 1
    }
    return true
}

fn text_equal_span(text: String, start: Int, length: Int, other: String) -> Bool {
    let other_width: Int = other.len()
    if length != other_width {
        return false
    }
    var index: Int = 0
    while index < length {
        let text_byte: Int = byte_at_or(text, start + index, -1)
        let other_byte: Int = byte_at_or(other, index, -2)
        if text_byte != other_byte {
            return false
        }
        index = index + 1
    }
    return true
}

fn text_equal_spans(
    left: String,
    left_start: Int,
    left_len: Int,
    right: String,
    right_start: Int,
    right_len: Int,
) -> Bool {
    if left_len != right_len {
        return false
    }
    var index: Int = 0
    while index < left_len {
        let left_byte: Int = byte_at_or(left, left_start + index, -1)
        let right_byte: Int = byte_at_or(right, right_start + index, -2)
        if left_byte != right_byte {
            return false
        }
        index = index + 1
    }
    return true
}

pub fn text_contains(haystack: String, needle: String) -> Bool {
    let hay_width: Int = haystack.len()
    let needle_width: Int = needle.len()
    if needle_width == 0 {
        return true
    }
    if needle_width > hay_width {
        return false
    }
    var start: Int = 0
    let last_start: Int = hay_width - needle_width
    while start <= last_start {
        if text_equal_span(haystack, start, needle_width, needle) {
            return true
        }
        start = start + 1
    }
    return false
}

/// Four hexadecimal digits for a code or memory address. Addresses above
/// `0xFFFF` are not reachable in this machine, so four digits is exact.
pub fn hex_text(value: Int, width: Int) -> String {
    let digits: String = "0123456789abcdef"
    var builder: Line = line_new()
    var shift: Int = (width - 1) * 4
    while shift >= 0 {
        let nibble: Int = (value >> shift) & 15
        let character: Int = byte_at_or(digits, nibble, BYTE_ZERO)
        let appended: Int = builder.byte(character)
        shift = shift - 4
    }
    return builder.finish()
}

pub fn decimal_text(value: Int) -> String {
    var builder: Line = line_new()
    let appended: Int = builder.number(value)
    return builder.finish()
}

/// Parses a decimal or `0x`-prefixed operand span. `PARSE_FAILED` means a
/// character that cannot appear in the number, `PARSE_RANGE` means the value
/// does not fit `OPERAND_LIMIT`. A sentinel keeps the assembler's control flow
/// flat; every caller checks both values before using the result.
pub fn parse_number(source: String, start: Int, length: Int) -> Int {
    if length <= 0 {
        return PARSE_FAILED
    }
    var cursor: Int = start
    let end: Int = start + length
    var negative: Bool = false
    let first: Int = byte_at_or(source, cursor, -1)
    if first == BYTE_MINUS {
        negative = true
        cursor = cursor + 1
        if cursor >= end {
            return PARSE_FAILED
        }
    }
    var hexadecimal: Bool = false
    let lead: Int = byte_at_or(source, cursor, -1)
    if lead == BYTE_ZERO {
        if cursor + 1 < end {
            let marker: Int = byte_at_or(source, cursor + 1, -1)
            if marker == BYTE_LOWER_X || marker == BYTE_UPPER_X {
                hexadecimal = true
                cursor = cursor + 2
            }
        }
    }
    if cursor >= end {
        return PARSE_FAILED
    }
    var value: Int = 0
    while cursor < end {
        let byte: Int = byte_at_or(source, cursor, -1)
        var digit: Int = -1
        if byte >= BYTE_ZERO {
            if byte <= BYTE_NINE {
                digit = byte - BYTE_ZERO
            }
        }
        if hexadecimal {
            if byte >= BYTE_LOWER_A {
                if byte <= BYTE_LOWER_F {
                    digit = byte - BYTE_LOWER_A + 10
                }
            }
            if byte >= BYTE_UPPER_A {
                if byte <= BYTE_UPPER_F {
                    digit = byte - BYTE_UPPER_A + 10
                }
            }
        }
        if digit < 0 {
            return PARSE_FAILED
        }
        if hexadecimal {
            if value > OPERAND_LIMIT {
                return PARSE_RANGE
            }
            value = value * 16 + digit
        } else {
            if value > OPERAND_LIMIT {
                return PARSE_RANGE
            }
            value = value * 10 + digit
        }
        if value > OPERAND_LIMIT {
            return PARSE_RANGE
        }
        cursor = cursor + 1
    }
    if negative {
        return 0 - value
    }
    return value
}

pub fn opcode_name(opcode: Int) -> String {
    if opcode < 0 {
        return "?"
    }
    if opcode >= OPCODE_COUNT {
        return "?"
    }
    return OPCODE_NAMES[opcode]
}

fn opcode_operand_words(opcode: Int) -> Int {
    if opcode < 0 {
        return 0
    }
    if opcode >= OPCODE_COUNT {
        return 0
    }
    return OPCODE_OPERANDS[opcode]
}

pub fn opcode_for_name(name: String) -> Int {
    var index: Int = 0
    while index < OPCODE_COUNT {
        let candidate: String = OPCODE_NAMES[index]
        if text_equal(candidate, name) {
            return index
        }
        index = index + 1
    }
    return -1
}

// --- the machine ----------------------------------------------------------

// Array field lengths are written as literals: the LLVM backend needs a
// concrete length here, and a const is accepted by the type checker but not by
// the backend ("requires concrete array length for return type"). The numbers
// match CODE_CAPACITY etc. one for one.
pub struct Vm {
    code: [Int; 1024],
    code_len: Int,
    memory: [Int; 256],
    stack: [Int; 64],
    sp: Int,
    call_stack: [Int; 32],
    csp: Int,
    pc: Int,
    output: [Int; 256],
    output_len: Int,
    steps: Int,
    halted: Bool,
    error: Int,
    trace: [TraceRow; 64],
    trace_len: Int,
    trace_limit: Int,
    labels: [Label; 32],
    label_count: Int,
    lines: [LineInfo; 128],
    line_count: Int,
    diag: [Int; 512],
    diag_len: Int,
}

impl Vm {
    pub fn new() -> Vm {
        // A repeat literal only accepts a literal count, not a const, so these numbers
        // mirror CODE_CAPACITY etc. one for one.
        return Vm { code: [0; 1024], code_len: 0, memory: [0; 256], stack: [0; 64], sp: 0, call_stack: [0; 32], csp: 0, pc: 0, output: [0; 256], output_len: 0, steps: 0, halted: false, error: 0, trace: [trace_zero(); 64], trace_len: 0, trace_limit: 0, labels: [label_zero(); 32], label_count: 0, lines: [line_info_zero(); 128], line_count: 0, diag: [0; 512], diag_len: 0 }
    }

    /// Clears the whole machine except the tuning constants, so an instance
    /// can assemble and run more than one program without rebuilding it.
    fn reset_state(var self) -> Int {
        var index: Int = 0
        while index < CODE_CAPACITY {
            self.code[index] = 0
            index = index + 1
        }
        index = 0
        while index < MEMORY_CAPACITY {
            self.memory[index] = 0
            index = index + 1
        }
        index = 0
        while index < STACK_CAPACITY {
            self.stack[index] = 0
            index = index + 1
        }
        index = 0
        while index < CALL_CAPACITY {
            self.call_stack[index] = 0
            index = index + 1
        }
        index = 0
        while index < OUTPUT_CAPACITY {
            self.output[index] = 0
            index = index + 1
        }
        index = 0
        while index < TRACE_CAPACITY {
            self.trace[index] = trace_zero()
            index = index + 1
        }
        index = 0
        while index < LABEL_CAPACITY {
            self.labels[index] = label_zero()
            index = index + 1
        }
        index = 0
        while index < LINE_CAPACITY {
            self.lines[index] = line_info_zero()
            index = index + 1
        }
        index = 0
        while index < DIAG_CAPACITY {
            self.diag[index] = 0
            index = index + 1
        }
        self.code_len = 0
        self.sp = 0
        self.csp = 0
        self.pc = 0
        self.output_len = 0
        self.steps = 0
        self.halted = false
        self.error = 0
        self.trace_len = 0
        self.trace_limit = 0
        self.label_count = 0
        self.line_count = 0
        self.diag_len = 0
        return 0
    }

    // --- diagnostics ------------------------------------------------------

    fn append_diag_byte(var self, value: Int) -> Int {
        if self.diag_len >= DIAG_CAPACITY {
            return 0
        }
        self.diag[self.diag_len] = value
        self.diag_len = self.diag_len + 1
        return 0
    }

    fn append_diag_text(var self, text: String) -> Int {
        var index: Int = 0
        let width: Int = text.len()
        while index < width {
            let byte: Int = byte_at_or(text, index, -1)
            let appended: Int = self.append_diag_byte(byte)
            index = index + 1
        }
        return 0
    }

    fn append_diag_number(var self, value: Int) -> Int {
        let rendered: String = decimal_text(value)
        let appended: Int = self.append_diag_text(rendered)
        let freed: Int = free_string(rendered)
        return 0
    }

    pub fn diag_text(&self) -> String {
        var builder: Line = line_new()
        var index: Int = 0
        while index < self.diag_len {
            let appended: Int = builder.byte(self.diag[index])
            index = index + 1
        }
        return builder.finish()
    }

    fn fail(var self, code: Int, line_number: Int, message: String) -> Int {
        self.error = code
        let start: Int = self.append_diag_text("line ")
        let number: Int = self.append_diag_number(line_number)
        let separator: Int = self.append_diag_text(": ")
        let body: Int = self.append_diag_text(message)
        return code
    }

    fn fail_span(
        var self,
        code: Int,
        line_number: Int,
        message: String,
        source: String,
        start: Int,
        length: Int,
    ) -> Int {
        self.error = code
        let head: Int = self.append_diag_text("line ")
        let number: Int = self.append_diag_number(line_number)
        let separator: Int = self.append_diag_text(": ")
        let body: Int = self.append_diag_text(message)
        let text: String = slice(source, start, start + length)
        let quoted: Int = self.append_diag_text(text)
        let freed: Int = free_string(text)
        return code
    }

    // --- assembler, pass 1 ------------------------------------------------

    fn skip_spaces(&self, source: String, start: Int, end: Int) -> Int {
        var cursor: Int = start
        while cursor < end {
            let byte: Int = byte_at_or(source, cursor, -1)
            if byte == BYTE_SPACE || byte == BYTE_TAB {
                cursor = cursor + 1
            } else {
                return cursor
            }
        }
        return cursor
    }

    fn define_label(
        var self,
        source: String,
        start: Int,
        length: Int,
        line_number: Int,
    ) -> Int {
        var index: Int = 0
        while index < self.label_count {
            let same: Bool = text_equal_spans(
                source,
                start,
                length,
                source,
                self.labels[index].start,
                self.labels[index].length,
            )
            if same {
                let duplicate: Int = self.fail_span(
                    ERR_DUPLICATE_LABEL,
                    line_number,
                    "duplicate label ",
                    source,
                    start,
                    length,
                )
                return ERR_DUPLICATE_LABEL
            }
            index = index + 1
        }
        if self.label_count >= LABEL_CAPACITY {
            let full: Int = self.fail(ERR_TOO_MANY_LABELS, line_number, "too many labels")
            return ERR_TOO_MANY_LABELS
        }
        self.labels[self.label_count] = Label {
            start: start,
            length: length,
            address: self.code_len,
            defined: true,
        }
        self.label_count = self.label_count + 1
        return ASSEMBLE_OK
    }

    fn lookup_label(&self, source: String, start: Int, length: Int) -> Int {
        var index: Int = 0
        while index < self.label_count {
            let same: Bool = text_equal_spans(
                source,
                start,
                length,
                source,
                self.labels[index].start,
                self.labels[index].length,
            )
            if same {
                return self.labels[index].address
            }
            index = index + 1
        }
        return -1
    }

    /// Scans one source line: records a label, the mnemonic span and the
    /// operand span, validates them, and advances the code address by the
    /// instruction's word count. Encoding itself happens in pass 2.
    fn scan_one_line(
        var self,
        source: String,
        start: Int,
        end: Int,
        line_number: Int,
    ) -> Int {
        var cursor: Int = self.skip_spaces(source, start, end)
        if cursor >= end {
            return ASSEMBLE_OK
        }
        let first: Int = byte_at_or(source, cursor, -1)
        if first == BYTE_HASH {
            return ASSEMBLE_OK
        }
        if first == BYTE_SEMICOLON {
            return ASSEMBLE_OK
        }
        // A label is an identifier directly followed by `:`.
        var probe: Int = cursor
        while probe < end {
            let byte: Int = byte_at_or(source, probe, -1)
            if byte == BYTE_SPACE || byte == BYTE_TAB || byte == BYTE_COLON {
                break
            }
            probe = probe + 1
        }
        var label_start: Int = 0
        var label_len: Int = 0
        if probe < end {
            let marker: Int = byte_at_or(source, probe, -1)
            if marker == BYTE_COLON {
                label_start = cursor
                label_len = probe - cursor
                if label_len <= 0 {
                    let bad: Int = self.fail(ERR_BAD_LABEL, line_number, "empty label")
                    return ERR_BAD_LABEL
                }
                let defined: Int = self.define_label(source, label_start, label_len, line_number)
                if defined != ASSEMBLE_OK {
                    return defined
                }
                cursor = probe + 1
                cursor = self.skip_spaces(source, cursor, end)
            }
        }
        // Mnemonic span.
        let mnemonic_start: Int = cursor
        while cursor < end {
            let byte: Int = byte_at_or(source, cursor, -1)
            if byte == BYTE_SPACE || byte == BYTE_TAB {
                break
            }
            cursor = cursor + 1
        }
        let mnemonic_len: Int = cursor - mnemonic_start
        if mnemonic_len == 0 {
            // A label on a line of its own is still a recorded line, so the
            // listing can show it; there is no mnemonic to encode.
            if self.line_count >= LINE_CAPACITY {
                let full: Int = self.fail(ERR_TOO_MANY_LINES, line_number, "too many lines")
                return ERR_TOO_MANY_LINES
            }
            self.lines[self.line_count] = LineInfo {
                start: start,
                length: end - start,
                label_start: label_start,
                label_len: label_len,
                mnemonic_start: 0,
                mnemonic_len: 0,
                operand_start: 0,
                operand_len: 0,
                address: self.code_len,
            }
            self.line_count = self.line_count + 1
            return ASSEMBLE_OK
        }
        let mnemonic: String = slice(source, mnemonic_start, mnemonic_start + mnemonic_len)
        let opcode: Int = opcode_for_name(mnemonic)
        let freed_mnemonic: Int = free_string(mnemonic)
        if opcode < 0 {
            let unknown: Int = self.fail_span(
                ERR_UNKNOWN_MNEMONIC,
                line_number,
                "unknown mnemonic ",
                source,
                mnemonic_start,
                mnemonic_len,
            )
            return ERR_UNKNOWN_MNEMONIC
        }
        // Operand span, trimmed on the right.
        var operand_start: Int = self.skip_spaces(source, cursor, end)
        var operand_end: Int = end
        while operand_end > operand_start {
            let byte: Int = byte_at_or(source, operand_end - 1, -1)
            if byte != BYTE_SPACE && byte != BYTE_TAB {
                break
            }
            operand_end = operand_end - 1
        }
        let operand_len: Int = operand_end - operand_start
        let wants_operand: Int = opcode_operand_words(opcode)
        if wants_operand == 1 {
            if operand_len == 0 {
                let missing: Int = self.fail_span(
                    ERR_MISSING_OPERAND,
                    line_number,
                    "missing operand for ",
                    source,
                    mnemonic_start,
                    mnemonic_len,
                )
                return ERR_MISSING_OPERAND
            }
        } else {
            if operand_len > 0 {
                let unexpected: Int = self.fail_span(
                    ERR_UNEXPECTED_OPERAND,
                    line_number,
                    "unexpected operand for ",
                    source,
                    mnemonic_start,
                    mnemonic_len,
                )
                return ERR_UNEXPECTED_OPERAND
            }
        }
        if self.line_count >= LINE_CAPACITY {
            let full: Int = self.fail(ERR_TOO_MANY_LINES, line_number, "too many lines")
            return ERR_TOO_MANY_LINES
        }
        self.lines[self.line_count] = LineInfo {
            start: start,
            length: end - start,
            label_start: label_start,
            label_len: label_len,
            mnemonic_start: mnemonic_start,
            mnemonic_len: mnemonic_len,
            operand_start: operand_start,
            operand_len: operand_len,
            address: self.code_len,
        }
        self.line_count = self.line_count + 1
        self.code_len = self.code_len + 1 + wants_operand
        if self.code_len > CODE_CAPACITY {
            let full: Int = self.fail(ERR_CODE_FULL, line_number, "code capacity exceeded")
            return ERR_CODE_FULL
        }
        return ASSEMBLE_OK
    }

    fn scan_lines(var self, source: String) -> Int {
        let total: Int = source.len()
        var cursor: Int = 0
        var line_number: Int = 0
        while cursor < total {
            var end: Int = cursor
            while end < total {
                let byte: Int = byte_at_or(source, end, -1)
                if byte == BYTE_NEWLINE {
                    break
                }
                end = end + 1
            }
            line_number = line_number + 1
            let status: Int = self.scan_one_line(source, cursor, end, line_number)
            if status != ASSEMBLE_OK {
                return status
            }
            if end < total {
                cursor = end + 1
            }
            if end >= total {
                cursor = total
            }
        }
        return ASSEMBLE_OK
    }

    // --- assembler, pass 2 ------------------------------------------------

    fn operand_value(
        var self,
        source: String,
        start: Int,
        length: Int,
        line_number: Int,
    ) -> Int {
        if length <= 0 {
            let missing: Int = self.fail(ERR_MISSING_OPERAND, line_number, "missing operand")
            return 0
        }
        let first: Int = byte_at_or(source, start, -1)
        var numeric: Bool = false
        if first == BYTE_MINUS {
            numeric = true
        }
        if first >= BYTE_ZERO {
            if first <= BYTE_NINE {
                numeric = true
            }
        }
        if numeric {
            let parsed: Int = parse_number(source, start, length)
            if parsed == PARSE_FAILED {
                let bad: Int = self.fail_span(
                    ERR_BAD_OPERAND,
                    line_number,
                    "bad number ",
                    source,
                    start,
                    length,
                )
                return 0
            }
            if parsed == PARSE_RANGE {
                let range: Int = self.fail_span(
                    ERR_OPERAND_RANGE,
                    line_number,
                    "number out of range ",
                    source,
                    start,
                    length,
                )
                return 0
            }
            return parsed
        }
        let address: Int = self.lookup_label(source, start, length)
        if address < 0 {
            let undefined: Int = self.fail_span(
                ERR_UNDEFINED_LABEL,
                line_number,
                "undefined label ",
                source,
                start,
                length,
            )
            return 0
        }
        return address
    }

    fn encode_line(var self, source: String, index: Int) -> Int {
        let info: LineInfo = self.lines[index]
        if info.mnemonic_len == 0 {
            return ASSEMBLE_OK
        }
        let mnemonic: String = slice(
            source,
            info.mnemonic_start,
            info.mnemonic_start + info.mnemonic_len,
        )
        let opcode: Int = opcode_for_name(mnemonic)
        let freed: Int = free_string(mnemonic)
        if opcode < 0 {
            self.error = ERR_UNKNOWN_MNEMONIC
            return ERR_UNKNOWN_MNEMONIC
        }
        if self.code_len >= CODE_CAPACITY {
            self.error = ERR_CODE_FULL
            return ERR_CODE_FULL
        }
        self.code[self.code_len] = opcode
        self.code_len = self.code_len + 1
        let wants_operand: Int = opcode_operand_words(opcode)
        if wants_operand == 1 {
            let line_number: Int = index + 1
            let value: Int = self.operand_value(
                source,
                info.operand_start,
                info.operand_len,
                line_number,
            )
            if self.error != 0 {
                return self.error
            }
            if self.code_len >= CODE_CAPACITY {
                self.error = ERR_CODE_FULL
                return ERR_CODE_FULL
            }
            self.code[self.code_len] = value
            self.code_len = self.code_len + 1
        }
        return ASSEMBLE_OK
    }

    fn encode_all(var self, source: String) -> Int {
        self.code_len = 0
        var index: Int = 0
        while index < self.line_count {
            let status: Int = self.encode_line(source, index)
            if status != ASSEMBLE_OK {
                return status
            }
            index = index + 1
        }
        return ASSEMBLE_OK
    }

    pub fn assemble(var self, source: String) -> Int {
        let cleared: Int = self.reset_state()
        let scanned: Int = self.scan_lines(source)
        if scanned != ASSEMBLE_OK {
            return scanned
        }
        let encoded: Int = self.encode_all(source)
        return encoded
    }

    // --- runtime ----------------------------------------------------------

    fn fail_here(var self, code: Int) -> Int {
        if self.error == 0 {
            self.error = code
        }
        return self.error
    }

    fn push(var self, value: Int) -> Int {
        if self.sp >= STACK_CAPACITY {
            return self.fail_here(ERR_STACK_OVERFLOW)
        }
        self.stack[self.sp] = value
        self.sp = self.sp + 1
        return 0
    }

    fn pop(var self) -> Int {
        if self.sp <= 0 {
            let failed: Int = self.fail_here(ERR_STACK_UNDERFLOW)
            return 0
        }
        self.sp = self.sp - 1
        return self.stack[self.sp]
    }

    fn peek(&self) -> Int {
        if self.sp <= 0 {
            return 0
        }
        return self.stack[self.sp - 1]
    }

    fn fetch(var self) -> Int {
        if self.pc < 0 {
            let failed: Int = self.fail_here(ERR_PC_RANGE)
            return 0
        }
        if self.pc >= self.code_len {
            let failed: Int = self.fail_here(ERR_PC_RANGE)
            return 0
        }
        let value: Int = self.code[self.pc]
        self.pc = self.pc + 1
        return value
    }

    fn emit_byte(var self, value: Int) -> Int {
        if self.output_len >= OUTPUT_CAPACITY {
            return self.fail_here(ERR_OUTPUT_FULL)
        }
        if value < 0 {
            return self.fail_here(ERR_EMIT_RANGE)
        }
        if value > 255 {
            return self.fail_here(ERR_EMIT_RANGE)
        }
        self.output[self.output_len] = value
        self.output_len = self.output_len + 1
        return 0
    }

    /// Appends the decimal rendering of `value` to the output buffer, most
    /// significant digit first. The magnitude of the most negative `Int` is
    /// the one value `0 - value` cannot represent, but no program here
    /// produces it; the divisor loop is the same one the pipeline example
    /// uses.
    fn emit_decimal(var self, value: Int) -> Int {
        if self.output_len >= OUTPUT_CAPACITY {
            return self.fail_here(ERR_OUTPUT_FULL)
        }
        let negative: Bool = value < 0
        var magnitude: Int = value
        if negative {
            magnitude = 0 - magnitude
            let sign: Int = self.emit_byte(BYTE_MINUS)
            if self.error != 0 {
                return self.error
            }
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
            let emitted: Int = self.emit_byte(digit + BYTE_ZERO)
            if self.error != 0 {
                return self.error
            }
            left = rest
            if divisor == 1 {
                running = false
            }
            if divisor > 1 {
                divisor = divisor / 10
            }
        }
        return 0
    }

    fn record_trace(var self, start_pc: Int, opcode: Int) -> Int {
        if self.trace_limit <= 0 {
            return 0
        }
        if self.trace_len >= TRACE_CAPACITY {
            return 0
        }
        if self.trace_len >= self.trace_limit {
            return 0
        }
        self.trace[self.trace_len] = TraceRow {
            pc: start_pc,
            opcode: opcode,
            depth: self.sp,
            top: self.peek(),
        }
        self.trace_len = self.trace_len + 1
        return 0
    }

    pub fn run(var self, trace_limit: Int) -> Int {
        self.pc = 0
        self.sp = 0
        self.csp = 0
        self.output_len = 0
        self.steps = 0
        self.halted = false
        self.error = 0
        self.trace_len = 0
        self.trace_limit = trace_limit
        while self.steps < MAX_STEPS {
            if self.halted {
                break
            }
            if self.error != 0 {
                break
            }
            if self.pc < 0 {
                let bad_pc: Int = self.fail_here(ERR_PC_RANGE)
                break
            }
            if self.pc >= self.code_len {
                let bad_pc: Int = self.fail_here(ERR_PC_RANGE)
                break
            }
            let start_pc: Int = self.pc
            let opcode: Int = self.code[self.pc]
            self.pc = self.pc + 1
            self.steps = self.steps + 1
            let traced: Int = self.record_trace(start_pc, opcode)
            if opcode == OP_NOP {
                let ignored: Int = 0
            }
            if opcode == OP_PUSH {
                let literal: Int = self.fetch()
                if self.error == 0 {
                    let pushed: Int = self.push(literal)
                }
            }
            if opcode == OP_POP {
                let dropped: Int = self.pop()
            }
            if opcode == OP_DUP {
                let value: Int = self.pop()
                if self.error == 0 {
                    let first: Int = self.push(value)
                    if self.error == 0 {
                        let second: Int = self.push(value)
                    }
                }
            }
            if opcode == OP_SWAP {
                let right: Int = self.pop()
                let left: Int = self.pop()
                if self.error == 0 {
                    let first: Int = self.push(right)
                    if self.error == 0 {
                        let second: Int = self.push(left)
                    }
                }
            }
            if opcode == OP_OVER {
                let right: Int = self.pop()
                let left: Int = self.pop()
                if self.error == 0 {
                    let first: Int = self.push(left)
                    if self.error == 0 {
                        let second: Int = self.push(right)
                        if self.error == 0 {
                            let third: Int = self.push(left)
                        }
                    }
                }
            }
            if opcode == OP_ADD {
                let right: Int = self.pop()
                let left: Int = self.pop()
                if self.error == 0 {
                    let sum: Int = self.push(left + right)
                }
            }
            if opcode == OP_SUB {
                let right: Int = self.pop()
                let left: Int = self.pop()
                if self.error == 0 {
                    let difference: Int = self.push(left - right)
                }
            }
            if opcode == OP_MUL {
                let right: Int = self.pop()
                let left: Int = self.pop()
                if self.error == 0 {
                    let product: Int = self.push(left * right)
                }
            }
            if opcode == OP_DIV {
                let right: Int = self.pop()
                let left: Int = self.pop()
                if self.error == 0 {
                    if right == 0 {
                        let divided: Int = self.fail_here(ERR_DIVIDE_BY_ZERO)
                    } else {
                        let quotient: Int = self.push(left / right)
                    }
                }
            }
            if opcode == OP_MOD {
                let right: Int = self.pop()
                let left: Int = self.pop()
                if self.error == 0 {
                    if right == 0 {
                        let divided: Int = self.fail_here(ERR_DIVIDE_BY_ZERO)
                    } else {
                        let remainder: Int = self.push(left - (left / right) * right)
                    }
                }
            }
            if opcode == OP_NEG {
                let value: Int = self.pop()
                if self.error == 0 {
                    let negated: Int = self.push(0 - value)
                }
            }
            if opcode == OP_AND {
                let right: Int = self.pop()
                let left: Int = self.pop()
                if self.error == 0 {
                    let combined: Int = self.push(left & right)
                }
            }
            if opcode == OP_OR {
                let right: Int = self.pop()
                let left: Int = self.pop()
                if self.error == 0 {
                    let combined: Int = self.push(left | right)
                }
            }
            if opcode == OP_XOR {
                let right: Int = self.pop()
                let left: Int = self.pop()
                if self.error == 0 {
                    let combined: Int = self.push(left ^ right)
                }
            }
            if opcode == OP_SHL {
                let shift: Int = self.pop()
                let value: Int = self.pop()
                if self.error == 0 {
                    let shifted: Int = self.push(value << shift)
                }
            }
            if opcode == OP_SHR {
                let shift: Int = self.pop()
                let value: Int = self.pop()
                if self.error == 0 {
                    let shifted: Int = self.push(value >> shift)
                }
            }
            if opcode == OP_EQ {
                let right: Int = self.pop()
                let left: Int = self.pop()
                if self.error == 0 {
                    var flag: Int = 0
                    if left == right {
                        flag = 1
                    }
                    let pushed: Int = self.push(flag)
                }
            }
            if opcode == OP_NE {
                let right: Int = self.pop()
                let left: Int = self.pop()
                if self.error == 0 {
                    var flag: Int = 0
                    if left != right {
                        flag = 1
                    }
                    let pushed: Int = self.push(flag)
                }
            }
            if opcode == OP_LT {
                let right: Int = self.pop()
                let left: Int = self.pop()
                if self.error == 0 {
                    var flag: Int = 0
                    if left < right {
                        flag = 1
                    }
                    let pushed: Int = self.push(flag)
                }
            }
            if opcode == OP_LE {
                let right: Int = self.pop()
                let left: Int = self.pop()
                if self.error == 0 {
                    var flag: Int = 0
                    if left <= right {
                        flag = 1
                    }
                    let pushed: Int = self.push(flag)
                }
            }
            if opcode == OP_GT {
                let right: Int = self.pop()
                let left: Int = self.pop()
                if self.error == 0 {
                    var flag: Int = 0
                    if left > right {
                        flag = 1
                    }
                    let pushed: Int = self.push(flag)
                }
            }
            if opcode == OP_GE {
                let right: Int = self.pop()
                let left: Int = self.pop()
                if self.error == 0 {
                    var flag: Int = 0
                    if left >= right {
                        flag = 1
                    }
                    let pushed: Int = self.push(flag)
                }
            }
            if opcode == OP_JMP {
                let target: Int = self.fetch()
                if self.error == 0 {
                    self.pc = target
                }
            }
            if opcode == OP_JZ {
                let target: Int = self.fetch()
                let condition: Int = self.pop()
                if self.error == 0 {
                    if condition == 0 {
                        self.pc = target
                    }
                }
            }
            if opcode == OP_JNZ {
                let target: Int = self.fetch()
                let condition: Int = self.pop()
                if self.error == 0 {
                    if condition != 0 {
                        self.pc = target
                    }
                }
            }
            if opcode == OP_CALL {
                let target: Int = self.fetch()
                if self.error == 0 {
                    if self.csp >= CALL_CAPACITY {
                        let failed: Int = self.fail_here(ERR_CALL_OVERFLOW)
                    } else {
                        self.call_stack[self.csp] = self.pc
                        self.csp = self.csp + 1
                        self.pc = target
                    }
                }
            }
            if opcode == OP_RET {
                if self.csp <= 0 {
                    let failed: Int = self.fail_here(ERR_CALL_UNDERFLOW)
                } else {
                    self.csp = self.csp - 1
                    self.pc = self.call_stack[self.csp]
                }
            }
            if opcode == OP_LOAD {
                let address: Int = self.fetch()
                if self.error == 0 {
                    if address < 0 {
                        let failed: Int = self.fail_here(ERR_MEMORY_RANGE)
                    } else {
                        if address >= MEMORY_CAPACITY {
                            let failed: Int = self.fail_here(ERR_MEMORY_RANGE)
                        } else {
                            let value: Int = self.memory[address]
                            let pushed: Int = self.push(value)
                        }
                    }
                }
            }
            if opcode == OP_STORE {
                let address: Int = self.fetch()
                let value: Int = self.pop()
                if self.error == 0 {
                    if address < 0 {
                        let failed: Int = self.fail_here(ERR_MEMORY_RANGE)
                    } else {
                        if address >= MEMORY_CAPACITY {
                            let failed: Int = self.fail_here(ERR_MEMORY_RANGE)
                        } else {
                            self.memory[address] = value
                        }
                    }
                }
            }
            if opcode == OP_PRINT {
                let value: Int = self.pop()
                if self.error == 0 {
                    let emitted: Int = self.emit_decimal(value)
                }
            }
            if opcode == OP_EMIT {
                let value: Int = self.pop()
                if self.error == 0 {
                    let emitted: Int = self.emit_byte(value)
                }
            }
            if opcode == OP_HALT {
                self.halted = true
            }
            if opcode > OP_HALT {
                let failed: Int = self.fail_here(ERR_UNKNOWN_OPCODE)
            }
            if opcode < 0 {
                let failed: Int = self.fail_here(ERR_UNKNOWN_OPCODE)
            }
        }
        if self.error != 0 {
            return self.error
        }
        if !self.halted {
            if self.steps >= MAX_STEPS {
                return self.fail_here(ERR_STEP_LIMIT)
            }
            return self.fail_here(ERR_NO_HALT)
        }
        return VM_OK
    }

    // --- renderers --------------------------------------------------------

    pub fn output_text(&self) -> String {
        var builder: Line = line_new()
        var index: Int = 0
        while index < self.output_len {
            let appended: Int = builder.byte(self.output[index])
            index = index + 1
        }
        return builder.finish()
    }

    pub fn listing(&self, source: String) -> String {
        var builder: Line = line_new()
        var index: Int = 0
        while index < self.line_count {
            let info: LineInfo = self.lines[index]
            let address: String = hex_text(info.address, 4)
            let head: Int = builder.text(address)
            let separator: Int = builder.text(": ")
            let freed_address: Int = free_string(address)
            if info.label_len > 0 {
                let label: String = slice(
                    source,
                    info.label_start,
                    info.label_start + info.label_len,
                )
                let label_text: Int = builder.text(label)
                let colon: Int = builder.text(":")
                let freed_label: Int = free_string(label)
            }
            if info.mnemonic_len > 0 {
                let mnemonic: String = slice(
                    source,
                    info.mnemonic_start,
                    info.mnemonic_start + info.mnemonic_len,
                )
                let mnemonic_text: Int = builder.text(mnemonic)
                let freed_mnemonic: Int = free_string(mnemonic)
                if info.operand_len > 0 {
                    let operand: String = slice(
                        source,
                        info.operand_start,
                        info.operand_start + info.operand_len,
                    )
                    let space: Int = builder.text(" ")
                    let operand_text: Int = builder.text(operand)
                    let freed_operand: Int = free_string(operand)
                }
            }
            let newline: Int = builder.byte(BYTE_NEWLINE)
            index = index + 1
        }
        return builder.finish()
    }

    pub fn disassembly(&self) -> String {
        var builder: Line = line_new()
        var cursor: Int = 0
        while cursor < self.code_len {
            let opcode: Int = self.code[cursor]
            let name: String = opcode_name(opcode)
            let written: Int = builder.text(name)
            let freed_name: Int = free_string(name)
            cursor = cursor + 1
            let wants_operand: Int = opcode_operand_words(opcode)
            if wants_operand == 1 {
                if cursor < self.code_len {
                    let operand: Int = self.code[cursor]
                    let space: Int = builder.text(" ")
                    let rendered: Int = builder.number(operand)
                    cursor = cursor + 1
                }
            }
            let newline: Int = builder.byte(BYTE_NEWLINE)
        }
        return builder.finish()
    }

    pub fn trace_text(&self) -> String {
        var builder: Line = line_new()
        var index: Int = 0
        while index < self.trace_len {
            let row: TraceRow = self.trace[index]
            let pc_text: String = hex_text(row.pc, 4)
            let head: Int = builder.text("pc=")
            let pc_written: Int = builder.text(pc_text)
            let freed_pc: Int = free_string(pc_text)
            let separator: Int = builder.text(" op=")
            let name: String = opcode_name(row.opcode)
            let name_written: Int = builder.text(name)
            let freed_name: Int = free_string(name)
            let depth_head: Int = builder.text(" depth=")
            let depth_written: Int = builder.number(row.depth)
            let top_head: Int = builder.text(" top=")
            let top_written: Int = builder.number(row.top)
            let newline: Int = builder.byte(BYTE_NEWLINE)
            index = index + 1
        }
        return builder.finish()
    }

    pub fn program_words(&self) -> Int {
        return self.code_len
    }

    pub fn trace_rows(&self) -> Int {
        return self.trace_len
    }

    pub fn halted_state(&self) -> Bool {
        return self.halted
    }
}

// --- output and checks ----------------------------------------------------

fn print_line(text: String) -> Int {
    var builder: Line = line_new()
    let written: Int = builder.text(text)
    let result: Option[Int] = builder.write_out_line()
    return 0
}

fn print_case(name: String, ok: Bool, steps: Int, code_len: Int) -> Int {
    var builder: Line = line_new()
    var head: Int = 0
    if ok {
        head = builder.text("PASS ")
    } else {
        head = builder.text("FAIL ")
    }
    let name_text: Int = builder.text(name)
    let steps_head: Int = builder.text(" steps=")
    let steps_text: Int = builder.number(steps)
    let code_head: Int = builder.text(" code=")
    let code_text: Int = builder.number(code_len)
    let written: Option[Int] = builder.write_out_line()
    return 0
}

fn check_run(
    name: String,
    source: String,
    expected: String,
    expected_code_len: Int,
) -> Int {
    var vm: Vm = Vm.new()
    let status: Int = vm.assemble(source)
    if status != ASSEMBLE_OK {
        let diagnostic: String = vm.diag_text()
        let shown: Int = print_case(name, false, status, 0)
        let printed: Int = print_line(diagnostic)
        let freed: Int = free_string(diagnostic)
        return 1
    }
    if vm.code_len != expected_code_len {
        let shown: Int = print_case(name, false, 0, vm.code_len)
        return 1
    }
    let run_status: Int = vm.run(4)
    let actual: String = vm.output_text()
    let matches: Bool = text_equal(actual, expected)
    var ok: Bool = matches
    if run_status != VM_OK {
        ok = false
    }
    if !vm.halted {
        ok = false
    }
    let shown: Int = print_case(name, ok, vm.steps, vm.code_len)
    let freed_output: Int = free_string(actual)
    if !ok {
        let expected_len: Int = expected.len()
        let actual_len: Int = actual.len()
        let printed_expected: Int = print_case("expected", true, expected_len, actual_len)
    }
    return if ok { 0 } else { 1 }
}

fn check_error(
    name: String,
    source: String,
    expected_code: Int,
    hint: String,
) -> Int {
    var vm: Vm = Vm.new()
    let status: Int = vm.assemble(source)
    let diagnostic: String = vm.diag_text()
    var ok: Bool = status == expected_code
    if !text_contains(diagnostic, hint) {
        ok = false
    }
    let shown: Int = print_case(name, ok, status, vm.line_count)
    if !ok {
        let printed: Int = print_line(diagnostic)
    }
    let freed: Int = free_string(diagnostic)
    return if ok { 0 } else { 1 }
}

fn check_vm_error(name: String, source: String, expected_code: Int) -> Int {
    var vm: Vm = Vm.new()
    let status: Int = vm.assemble(source)
    if status != ASSEMBLE_OK {
        let diagnostic: String = vm.diag_text()
        let shown: Int = print_case(name, false, status, 0)
        let printed: Int = print_line(diagnostic)
        let freed: Int = free_string(diagnostic)
        return 1
    }
    let run_status: Int = vm.run(0)
    let ok: Bool = run_status == expected_code
    let shown: Int = print_case(name, ok, vm.steps, run_status)
    return if ok { 0 } else { 1 }
}

fn check_contains(name: String, value: String, needle: String) -> Int {
    let ok: Bool = text_contains(value, needle)
    let shown: Int = print_case(name, ok, 0, value.len())
    return if ok { 0 } else { 1 }
}

fn check_trace(name: String, source: String, expected_rows: Int) -> Int {
    var vm: Vm = Vm.new()
    let status: Int = vm.assemble(source)
    if status != ASSEMBLE_OK {
        let shown: Int = print_case(name, false, status, 0)
        return 1
    }
    let run_status: Int = vm.run(expected_rows)
    let ok: Bool = vm.trace_len == expected_rows
    let shown: Int = print_case(name, ok, vm.steps, vm.trace_len)
    return if ok { 0 } else { 1 }
}

fn check_roundtrip(name: String, source: String) -> Int {
    var first: Vm = Vm.new()
    let first_status: Int = first.assemble(source)
    if first_status != ASSEMBLE_OK {
        let shown: Int = print_case(name, false, first_status, 0)
        return 1
    }
    let disassembly: String = first.disassembly()
    var second: Vm = Vm.new()
    let second_status: Int = second.assemble(disassembly)
    let after: String = second.disassembly()
    var ok: Bool = second_status == ASSEMBLE_OK
    if !text_equal(disassembly, after) {
        ok = false
    }
    if first.code_len != second.code_len {
        ok = false
    }
    let shown: Int = print_case(name, ok, second.code_len, first.code_len)
    let freed_first: Int = free_string(disassembly)
    let freed_second: Int = free_string(after)
    return if ok { 0 } else { 1 }
}

fn check_opcode_table(name: String) -> Int {
    var ok: Bool = true
    var index: Int = 0
    while index < OPCODE_COUNT {
        let candidate: String = OPCODE_NAMES[index]
        let found: Int = opcode_for_name(candidate)
        if found != index {
            ok = false
        }
        index = index + 1
    }
    let shown: Int = print_case(name, ok, 0, OPCODE_COUNT)
    return if ok { 0 } else { 1 }
}

// --- source builders ------------------------------------------------------
//
// String literals in this language have no escape sequences, so every source
// is an array of one-line literals joined with a newline byte. `Line` is the
// only cross-package string builder that can append bytes, so the join is one
// loop and one `finish`.


fn build_joined[N](lines: [String; N]) -> String {
    var builder: Line = line_new()
    for line in lines {
        let written: Int = builder.text(line)
        let newline: Int = builder.byte(BYTE_NEWLINE)
    }
    return builder.finish()
}

// --- the demo programs ----------------------------------------------------

fn program_arithmetic() -> String {
    let lines: [String; 49] = [
        "PUSH 7",
        "PUSH 5",
        "ADD",
        "PRINT",
        "PUSH 10",
        "EMIT",
        "PUSH 7",
        "PUSH 5",
        "SUB",
        "PRINT",
        "PUSH 10",
        "EMIT",
        "PUSH 7",
        "PUSH 5",
        "MUL",
        "PRINT",
        "PUSH 10",
        "EMIT",
        "PUSH 1",
        "PUSH 4",
        "SHL",
        "PRINT",
        "PUSH 10",
        "EMIT",
        "PUSH 16",
        "PUSH 2",
        "SHR",
        "PRINT",
        "PUSH 10",
        "EMIT",
        "PUSH 6",
        "PUSH 3",
        "AND",
        "PRINT",
        "PUSH 10",
        "EMIT",
        "PUSH 6",
        "PUSH 3",
        "OR",
        "PRINT",
        "PUSH 10",
        "EMIT",
        "PUSH 6",
        "PUSH 3",
        "XOR",
        "PRINT",
        "PUSH 10",
        "EMIT",
        "HALT",
    ]
    return build_joined(lines)
}

fn program_loop_sum() -> String {
    let lines: [String; 22] = [
        "PUSH 10",
        "STORE 0",
        "PUSH 0",
        "STORE 1",
        "loop:",
        "LOAD 0",
        "JZ done",
        "LOAD 1",
        "LOAD 0",
        "ADD",
        "STORE 1",
        "LOAD 0",
        "PUSH 1",
        "SUB",
        "STORE 0",
        "JMP loop",
        "done:",
        "LOAD 1",
        "PRINT",
        "PUSH 10",
        "EMIT",
        "HALT",
    ]
    return build_joined(lines)
}

fn program_factorial() -> String {
    let lines: [String; 21] = [
        "PUSH 6",
        "CALL fact",
        "PRINT",
        "PUSH 10",
        "EMIT",
        "HALT",
        "fact:",
        "DUP",
        "PUSH 1",
        "LE",
        "JZ recurse",
        "POP",
        "PUSH 1",
        "RET",
        "recurse:",
        "DUP",
        "PUSH 1",
        "SUB",
        "CALL fact",
        "MUL",
        "RET",
    ]
    return build_joined(lines)
}

fn program_fibonacci() -> String {
    let lines: [String; 30] = [
        "PUSH 0",
        "STORE 0",
        "PUSH 1",
        "STORE 1",
        "PUSH 10",
        "STORE 2",
        "loop:",
        "LOAD 2",
        "JZ done",
        "LOAD 0",
        "LOAD 1",
        "ADD",
        "STORE 3",
        "LOAD 1",
        "STORE 0",
        "LOAD 3",
        "STORE 1",
        "LOAD 2",
        "PUSH 1",
        "SUB",
        "STORE 2",
        "JMP loop",
        "done:",
        "LOAD 0",
        "PRINT",
        "PUSH 10",
        "EMIT",
        "LOAD 0",
        "STORE 4",
        "HALT",
    ]
    return build_joined(lines)
}

fn program_text_output() -> String {
    let lines: [String; 15] = [
        "PUSH 81",
        "EMIT",
        "PUSH 76",
        "EMIT",
        "PUSH 86",
        "EMIT",
        "PUSH 77",
        "EMIT",
        "PUSH 10",
        "EMIT",
        "PUSH 42",
        "PRINT",
        "PUSH 10",
        "EMIT",
        "HALT",
    ]
    return build_joined(lines)
}

fn program_primes() -> String {
    let lines: [String; 51] = [
        "PUSH 0",
        "STORE 0",
        "PUSH 2",
        "STORE 1",
        "loop:",
        "LOAD 1",
        "PUSH 30",
        "LT",
        "JZ done",
        "PUSH 2",
        "STORE 2",
        "PUSH 1",
        "STORE 3",
        "divloop:",
        "LOAD 2",
        "LOAD 2",
        "MUL",
        "LOAD 1",
        "GT",
        "JNZ prime",
        "LOAD 1",
        "LOAD 2",
        "MOD",
        "JZ composite",
        "LOAD 2",
        "PUSH 1",
        "ADD",
        "STORE 2",
        "JMP divloop",
        "composite:",
        "PUSH 0",
        "STORE 3",
        "prime:",
        "LOAD 3",
        "JZ next",
        "LOAD 0",
        "PUSH 1",
        "ADD",
        "STORE 0",
        "next:",
        "LOAD 1",
        "PUSH 1",
        "ADD",
        "STORE 1",
        "JMP loop",
        "done:",
        "LOAD 0",
        "PRINT",
        "PUSH 10",
        "EMIT",
        "HALT",
    ]
    return build_joined(lines)
}
fn expected_arithmetic() -> String {
    let lines: [String; 8] = ["12", "2", "35", "16", "4", "2", "7", "5"]
    return build_joined(lines)
}

fn expected_loop_sum() -> String {
    let lines: [String; 1] = ["55"]
    return build_joined(lines)
}

fn expected_factorial() -> String {
    let lines: [String; 1] = ["720"]
    return build_joined(lines)
}

fn expected_fibonacci() -> String {
    let lines: [String; 1] = ["55"]
    return build_joined(lines)
}

fn expected_text_output() -> String {
    let lines: [String; 2] = ["QLVM", "42"]
    return build_joined(lines)
}

fn expected_primes() -> String {
    let lines: [String; 1] = ["10"]
    return build_joined(lines)
}

// --- main -----------------------------------------------------------------

fn main() -> Int {
    let banner: Int = print_line("qlvm: stack virtual machine, assembler and disassembler")
    let rule: Int = print_line("-----------------------------------------------------------")
    let source_arithmetic: String = program_arithmetic()
    let source_loop: String = program_loop_sum()
    let source_factorial: String = program_factorial()
    let source_fibonacci: String = program_fibonacci()
    let source_text: String = program_text_output()
    let source_primes: String = program_primes()
    let expected_math: String = expected_arithmetic()
    let expected_loop: String = expected_loop_sum()
    let expected_factorial_text: String = expected_factorial()
    let expected_fib: String = expected_fibonacci()
    let expected_text: String = expected_text_output()
    let expected_prime: String = expected_primes()

    var failures: Int = 0
    failures = failures + check_run("arithmetic", source_arithmetic, expected_math, 73)
    failures = failures + check_run("loop-sum", source_loop, expected_loop, 35)
    failures = failures + check_run("factorial", source_factorial, expected_factorial_text, 27)
    failures = failures + check_run("fibonacci", source_fibonacci, expected_fib, 51)
    failures = failures + check_run("text-output", source_text, expected_text, 22)
    failures = failures + check_run("primes", source_primes, expected_prime, 80)

    let err_unknown: String = build_joined(["BOGUS 1", "HALT"])
    let err_missing: String = build_joined(["PUSH", "HALT"])
    let err_unexpected: String = build_joined(["HALT 5"])
    let err_duplicate: String = build_joined(["loop:", "loop:", "HALT"])
    let err_undefined: String = build_joined(["JMP nowhere", "HALT"])
    let err_bad: String = build_joined(["PUSH 12x", "HALT"])
    let err_range: String = build_joined(["PUSH 99999999", "HALT"])

    failures = failures + check_error("error-unknown-mnemonic", err_unknown, ERR_UNKNOWN_MNEMONIC, "unknown mnemonic")
    failures = failures + check_error("error-missing-operand", err_missing, ERR_MISSING_OPERAND, "missing operand")
    failures = failures + check_error("error-unexpected-operand", err_unexpected, ERR_UNEXPECTED_OPERAND, "unexpected operand")
    failures = failures + check_error("error-duplicate-label", err_duplicate, ERR_DUPLICATE_LABEL, "duplicate label")
    failures = failures + check_error("error-undefined-label", err_undefined, ERR_UNDEFINED_LABEL, "undefined label")
    failures = failures + check_error("error-bad-operand", err_bad, ERR_BAD_OPERAND, "bad number")
    failures = failures + check_error("error-operand-range", err_range, ERR_OPERAND_RANGE, "out of range")

    let vm_div: String = build_joined(["PUSH 7", "PUSH 0", "DIV", "HALT"])
    let vm_underflow: String = build_joined(["POP", "HALT"])
    let vm_emit: String = build_joined(["PUSH 999", "EMIT", "HALT"])
    let vm_pc: String = build_joined(["JMP 99", "HALT"])
    let vm_steps: String = build_joined(["loop:", "JMP loop"])
    let vm_call: String = build_joined(["RET", "HALT"])

    failures = failures + check_vm_error("vm-divide-by-zero", vm_div, ERR_DIVIDE_BY_ZERO)
    failures = failures + check_vm_error("vm-stack-underflow", vm_underflow, ERR_STACK_UNDERFLOW)
    failures = failures + check_vm_error("vm-emit-range", vm_emit, ERR_EMIT_RANGE)
    failures = failures + check_vm_error("vm-pc-range", vm_pc, ERR_PC_RANGE)
    failures = failures + check_vm_error("vm-step-limit", vm_steps, ERR_STEP_LIMIT)
    failures = failures + check_vm_error("vm-call-underflow", vm_call, ERR_CALL_UNDERFLOW)

    // The listing, trace and round-trip checks reuse the factorial program:
    // it has a label, a call and a return, so it exercises every recorded
    // line kind at once.
    var listing_vm: Vm = Vm.new()
    let listing_status: Int = listing_vm.assemble(source_factorial)
    let listing: String = listing_vm.listing(source_factorial)
    failures = failures + check_contains("listing-start", listing, "0000: PUSH 6")
    failures = failures + check_contains("listing-label", listing, "0009: fact:")
    failures = failures + check_contains("listing-call", listing, "CALL fact")
    let freed_listing: Int = free_string(listing)

    let disassembly: String = listing_vm.disassembly()
    failures = failures + check_contains("disassembly-push", disassembly, "PUSH 6")
    failures = failures + check_contains("disassembly-call", disassembly, "CALL 9")
    let freed_disassembly: Int = free_string(disassembly)

    failures = failures + check_roundtrip("roundtrip-factorial", source_factorial)
    failures = failures + check_roundtrip("roundtrip-primes", source_primes)
    failures = failures + check_trace("trace-rows", source_factorial, 3)
    failures = failures + check_opcode_table("opcode-table")

    let summary_head: Int = print_line("-----------------------------------------------------------")
    var summary: Line = line_new()
    let summary_text: Int = summary.text("checks failed: ")
    let summary_number: Int = summary.number(failures)
    let summary_written: Option[Int] = summary.write_out_line()

    let freed: Int = free_string(source_arithmetic)
    let freed_loop: Int = free_string(source_loop)
    let freed_factorial: Int = free_string(source_factorial)
    let freed_fibonacci: Int = free_string(source_fibonacci)
    let freed_text: Int = free_string(source_text)
    let freed_primes: Int = free_string(source_primes)
    let freed_math: Int = free_string(expected_math)
    let freed_expected_loop: Int = free_string(expected_loop)
    let freed_expected_factorial: Int = free_string(expected_factorial_text)
    let freed_expected_fib: Int = free_string(expected_fib)
    let freed_expected_text: Int = free_string(expected_text)
    let freed_expected_prime: Int = free_string(expected_prime)
    let freed_unknown: Int = free_string(err_unknown)
    let freed_missing: Int = free_string(err_missing)
    let freed_unexpected: Int = free_string(err_unexpected)
    let freed_duplicate: Int = free_string(err_duplicate)
    let freed_undefined: Int = free_string(err_undefined)
    let freed_bad: Int = free_string(err_bad)
    let freed_range: Int = free_string(err_range)
    let freed_div: Int = free_string(vm_div)
    let freed_underflow: Int = free_string(vm_underflow)
    let freed_emit: Int = free_string(vm_emit)
    let freed_pc: Int = free_string(vm_pc)
    let freed_steps: Int = free_string(vm_steps)
    let freed_call: Int = free_string(vm_call)

    if failures == 0 {
        return 0
    }
    return 1
}
