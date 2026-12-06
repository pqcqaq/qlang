# qlvm — a stack virtual machine, assembler and disassembler in pure Qlang

`qlvm` is a self-contained, deterministic bytecode tool written entirely in
Qlang. It assembles a small textual assembly language with labels, comments,
decimal and hexadecimal operands into bytecode, executes that bytecode on a
32-register-free stack machine, and disassembles the result back to text that
the assembler accepts unchanged.

The program is not a toy demo of one feature: it is a real interpreter with a
two-pass assembler, an instruction listing, a bounded trace ring, an explicit
error model for both assembly-time and run-time faults, and a check table that
exercises every one of them. It exists to demonstrate that a multi-thousand-line
pure-Qlang program with fixed-capacity data structures, pointer-free state,
recursion, string building and precise diagnostics can be built, checked and run
with the current toolchain — and to keep it that way. It is the largest
self-contained interpreter example in `examples/` besides `record-report`.

## Layout

```
examples/qlvm/
├── qlang.toml        # one-file library+binary, std.io/memory/option/out/string
├── src/lib.ql        # 2169 physical lines: ISA, assembler, VM, disassembler, checks
├── tests/smoke.ql    # 179 physical lines: `ql test` self check (silent, exit-code only)
└── README.md
```

`src/lib.ql` is declared as both the package library and its `[[bin]]` for the
same reason `examples/record-report` does it: `ql test` can only import `pub`
items of the package's library unit, and the LLVM backend refuses a
`src/main.ql` that imports this package's own library. The manifest comment
records the details.

## Build, check and run

From the repository root (a working `ql` on `PATH`, or use the debug binary):

```sh
ql check examples/qlvm          # type-checks the example: prints `ok: .../src/lib.ql`
ql build examples/qlvm          # writes examples/qlvm/target/ql/debug/lib.exe
ql run examples/qlvm            # builds and runs; exits 0 when every check passes
ql test examples/qlvm           # runs tests/smoke.ql; `1 passed; 0 failed`
```

`ql run examples/qlvm` writes only to stdout (plus the gitignored `target/`),
so redirect it if you want to diff it:

```sh
ql run examples/qlvm > /tmp/qlvm.out
```

## Expected output

The output is byte-for-byte deterministic: no timestamps, no environment
reads, no uninitialized state. `ql run examples/qlvm` prints exactly:

```
qlvm: stack virtual machine, assembler and disassembler
-----------------------------------------------------------
PASS arithmetic steps=49 code=73
PASS loop-sum steps=121 code=35
PASS factorial steps=63 code=27
PASS fibonacci steps=165 code=51
PASS text-output steps=15 code=22
PASS primes steps=1139 code=80
PASS error-unknown-mnemonic steps=1 code=0
PASS error-missing-operand steps=2 code=0
PASS error-unexpected-operand steps=3 code=0
PASS error-duplicate-label steps=4 code=1
PASS error-undefined-label steps=5 code=2
PASS error-bad-operand steps=6 code=2
PASS error-operand-range steps=7 code=2
PASS vm-divide-by-zero steps=3 code=22
PASS vm-stack-underflow steps=1 code=20
PASS vm-emit-range steps=2 code=29
PASS vm-pc-range steps=1 code=25
PASS vm-step-limit steps=20000 code=28
PASS vm-call-underflow steps=1 code=23
PASS listing-start steps=0 code=255
PASS listing-label steps=0 code=255
PASS listing-call steps=0 code=255
PASS disassembly-push steps=0 code=103
PASS disassembly-call steps=0 code=103
PASS roundtrip-factorial steps=27 code=27
PASS roundtrip-primes steps=80 code=80
PASS trace-rows steps=63 code=3
PASS opcode-table steps=0 code=33
-----------------------------------------------------------
checks failed: 0
```

Exit code `0` means "every check passed"; a non-zero exit is the number of
failed checks, so the check table is the whole result channel even for a
caller that only reads the process status. Each `PASS` line names the case,
the number of VM steps it ran (or assembler diagnostics it produced) and a
`code=` column whose meaning depends on the case: for interpreter checks it is
the expected bytecode length, for assembler checks the expected diagnostic
code, for fault checks the expected VM error code, and for listing checks the
expected line count.

`ql test examples/qlvm` prints only the runner summary (the smoke suite is
silent by design; its exit code would be the number of failed assertions).

## The language it assembles

One instruction per line; `#` or `;` starts a comment; blank lines are ignored.
Labels are `name:` on their own line (an identifier at the start of a line
followed by `:`), and may be targets of `JMP`, `JZ`, `JNZ` and `CALL`. Operands
are decimal (`-7`, `42`), hexadecimal (`0x1f`), or a label name; operands are
range-checked against `OPERAND_LIMIT` (1000000). The assembler makes two passes:
the first records label → bytecode offset, the second emits words.

| # | Mnemonic | Operand | Effect |
|---|----------|---------|--------|
| 0 | `NOP` | — | no operation |
| 1 | `PUSH` | value | push a value |
| 2 | `POP` | — | discard top |
| 3 | `DUP` | — | duplicate top |
| 4 | `SWAP` | — | swap top two |
| 5 | `OVER` | — | push second-from-top |
| 6–10 | `ADD` `SUB` `MUL` `DIV` `MOD` | — | arithmetic, `DIV`/`MOD` trap on zero |
| 11 | `NEG` | — | negate top |
| 12–16 | `AND` `OR` `XOR` `SHL` `SHR` | — | bitwise |
| 17–22 | `EQ` `NE` `LT` `LE` `GT` `GE` | — | comparisons (push `0`/`1`) |
| 23 | `JMP` | target | unconditional jump |
| 24–25 | `JZ` `JNZ` | target | jump if top is / is not zero (pops) |
| 26 | `CALL` | target | push return address, jump |
| 27 | `RET` | — | return |
| 28 | `LOAD` | address | push memory word |
| 29 | `STORE` | address | pop into memory word |
| 30 | `PRINT` | — | pop and print decimal |
| 31 | `EMIT` | — | pop and emit a byte |
| 32 | `HALT` | — | stop successfully |

Memory is 256 words; the value stack is 64 words; the call stack is 32
frames; output is a 256-byte buffer. The machine also has a bounded trace ring
of 64 rows (`pc`, opcode, stack depth, top-of-stack before executing) and a
128-entry line table so the listing can show each source line next to its
offset.

## Failure model

Assembly-time diagnostics carry a line number and a message; the code is
`ASSEMBLE_OK = 0` or one of `1 unknown mnemonic`, `2 missing operand`,
`3 unexpected operand`, `4 duplicate label`, `5 undefined label`,
`6 bad operand (not a number or a label)`, `7 operand out of range`,
`8 code buffer full`, `9 too many labels`, `10 too many lines`,
`11 malformed label`. The program prints none of this from a passing run; the
check table pins the codes and the diagnostics are visible through
`Vm.diag_text()` (the smoke suite asserts on the message text).

Run-time faults are VM error codes `20 stack underflow`, `21 stack overflow`,
`22 divide by zero`, `23 call underflow`, `24 call overflow`,
`25 pc out of range`, `26 memory address out of range`, `27 unknown opcode`,
`28 step limit reached` (20 000 steps), `29 emit value out of byte range`,
`30 output buffer full`, `31 halted without `HALT``. A faulted run stops
immediately and reports the first fault; `run(trace_limit)` also stops at the
trace limit when asked, with the trace table still inspectable.

## Determinism and self-checks

Every check is a pure function of the source constants: the example has no
clock, no randomness, no file or network input, and no thread. `ql test
examples/qlvm` runs the smoke suite, which covers text helpers, the operand
parser (including range sentinels), the opcode table in both directions, a
small assemble → run → output path, assembler diagnostics, disassembly
round-tripping and the trace ring. `ql run examples/qlvm` covers the same
layers end to end plus recursive factorial, iterative Fibonacci, a primes
sieve-ish trial-division loop and six error paths.

Measured 2026-12-06, against the workspace at `89bf2fe3`:
`src/lib.ql` is 2169 physical lines (69 028 bytes), `tests/smoke.ql` is
163 physical lines, the manifest is 18 lines; `ql check`, `ql build`, `ql run`
and `ql test` all pass.

## Known language gaps

Building this program exercised the current surface and recorded every place
the language or standard library forced a workaround. They are not worked
around silently; each one has a minimal repro and the chosen workaround in
`target/bigprog/report.md`. The short version:

- Qlang string literals have no escape sequences, so no `"\n"`; all multi-line
  text goes through `std.out.Line` byte by byte.
- A `const` may appear in an array field type, but the LLVM backend needs a
  literal length, so the capacities are written twice (const + literal) with a
  comment tying them together. An array repeat literal `[value; const]` is
  rejected outright; only literal or generic lengths work.
- `if`/`else` branches are unified even in statement position, so
  flag-variable loops (`while running { ... running = false ... }` alongside an
  `Int` assignment) do not type-check; `break`-based loops are the idiom.
- Cross-package `String` helpers are not all bridgeable
  (`concat`, `repeat`, `trim`, generic `std.string.join`) and comparing two
  `String`s with `==` is not available; the example uses its own byte loops,
  `text_equal`, and `std.out.Line`.
- Generic stdlib helpers such as `Result.unwrap_ok_or` cannot be called from a
  dependent package ("cannot synthesize direct dependency public function
  bridge for generic function ..."); `match` on `Option`/`Result` is the
  workaround.
