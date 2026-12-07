// Self-hosting frontend: package skeleton and QLFE stage driver.
//
// This module is the executable entry point of `selfhost/frontend`. It parses
// the stage-driver command line, renders QLFE records through
// `selfhost.frontend.dump`, and writes the dump to stdout or to the `--out`
// artifact file.
//
// Usage:
//   qlf --stage <tokens|span|ast|hir> [--out DIR] <file>...
//
// Exit codes: 0 when every requested file was rendered, 1 on a usage or input
// failure. A diagnostic record is data; it does not by itself fail the run.
//
// Only the `tokens` and `span` stages exist in this slice: `tokens` renders the
// empty token stream (one end-of-stream token) and `span` renders the line
// table, so the QLFE framing is executable before the lexer lands.

use selfhost.frontend.dump.counts_summary as counts_summary
use selfhost.frontend.dump.document as document
use selfhost.frontend.dump.mode_source as mode_source
use selfhost.frontend.dump.out_path as out_path
use selfhost.frontend.dump.sha_placeholder as sha_placeholder
use selfhost.frontend.dump.tok_record as tok_record
use selfhost.frontend.span.Span as Span
use selfhost.frontend.span.eof_span as eof_span
use selfhost.frontend.span.line_record as span_line_record
use selfhost.frontend.span.span_text as span_text
use selfhost.frontend.token.Token as Token
use selfhost.frontend.token.eof_token as eof_token
use selfhost.frontend.token.token_kind_name as token_kind_name
use std.env.args as env_args
use std.env.Args as Args
use std.io.free_string as free_string
use std.io.IoError as IoError
use std.io.read_file as read_file
use std.io.write_file as write_file
use std.option.Option as Option
use std.out.Line as Line
use std.out.line_new as line_new
use std.out.write as write
use std.out.write_line as write_line
use std.result.Result as Result
use std.string.String.{byte_at, len, starts_with}

const EXIT_OK: Int = 0

const EXIT_FAILURE: Int = 1

/// Byte value at `index`, or 0 when the offset is outside the string.
fn byte_or(text: String, index: Int) -> Int {
    let found: Option[Int] = text.byte_at(index)
    return match found {
        Option.Some(byte) => byte,
        Option.None => 0,
    }
}

fn print_usage() -> Int {
    write_line("usage: qlf --stage <tokens|span|ast|hir> [--out DIR] <file>...")
    write_line("  this scaffold slice renders the `tokens` and `span` stages only")
    write_line("  exit: 0 success, 1 usage or input failure")
    return EXIT_OK
}

fn stage_supported(stage: String) -> Bool {
    if stage == "tokens" {
        return true
    }
    if stage == "span" {
        return true
    }
    return false
}

fn is_flag(text: String) -> Bool {
    if text == "--stage" {
        return true
    }
    if text == "--out" {
        return true
    }
    return false
}

/// The `index`th program argument, or the empty string past the end.
fn arg_at(view: Args, index: Int) -> String {
    let found: Option[String] = view.at(index)
    return match found {
        Option.Some(text) => text,
        Option.None => "",
    }
}

/// Number of lines: the newline count plus one, so an empty file has one line.
fn line_count(text: String) -> Int {
    let width: Int = text.len()
    var count: Int = 1
    var index: Int = 0
    while index < width {
        let byte: Int = byte_or(text, index)
        if byte == 10 {
            count = count + 1
        }
        index = index + 1
    }
    return count
}

/// The `span` stage records: one `LINE idx=N start=OFFSET` per line start.
fn span_records(source: String) -> String {
    let width: Int = source.len()
    var builder: Line = line_new()
    var count: Int = 1
    let first: String = span_line_record(0, 0)
    builder.text(first)
    let freed_first: Int = free_string(first)
    var index: Int = 0
    while index < width {
        let byte: Int = byte_or(source, index)
        if byte == 10 {
            let record: String = span_line_record(count, index + 1)
            builder.text(record)
            let freed_record: Int = free_string(record)
            count = count + 1
        }
        index = index + 1
    }
    return builder.finish()
}

fn stdout_status(written: Option[Int]) -> Int {
    return match written {
        Option.Some(_) => EXIT_OK,
        Option.None => EXIT_FAILURE,
    }
}

fn written_status(written: Result[Int, IoError]) -> Int {
    return match written {
        Result.Ok(_) => EXIT_OK,
        Result.Err(_) => EXIT_FAILURE,
    }
}

/// Render one dump and deliver it to stdout or to its `--out` artifact.
fn deliver(
    relative: String,
    stage: String,
    counts: String,
    records: String,
    out_dir: String,
    has_out: Bool,
) -> Int {
    let digest: String = sha_placeholder()
    let mode: String = mode_source()
    let rendered: String = document(relative, digest, mode, stage, counts, records)
    if has_out {
        let target: String = out_path(out_dir, relative)
        let written: Result[Int, IoError] = write_file(target, rendered)
        let freed_target: Int = free_string(target)
        let freed_rendered: Int = free_string(rendered)
        return written_status(written)
    }
    let written: Option[Int] = write(rendered)
    let freed_rendered: Int = free_string(rendered)
    return stdout_status(written)
}

/// Render one source file. `source` is released here; the caller keeps `stage`.
fn emit_file(relative: String, source: String, stage: String, out_dir: String, has_out: Bool) -> Int {
    if stage == "span" {
        let records: String = span_records(source)
        let counts: String = counts_summary(line_count(source), 0, 0, 0, 0)
        let status: Int = deliver(relative, "span", counts, records, out_dir, has_out)
        let freed_records: Int = free_string(records)
        let freed_counts: Int = free_string(counts)
        let freed_source: Int = free_string(source)
        return status
    }
    let eof: Token = eof_token(source.len())
    let gap: Span = eof_span(source.len())
    let kind_name: String = token_kind_name(eof.kind())
    let span_name: String = span_text(gap)
    let record: String = tok_record(0, kind_name, "", span_name, true)
    let counts: String = counts_summary(line_count(source), 1, 0, 0, 0)
    let status: Int = deliver(relative, stage, counts, record, out_dir, has_out)
    let freed_kind: Int = free_string(kind_name)
    let freed_span: Int = free_string(span_name)
    let freed_record: Int = free_string(record)
    let freed_counts: Int = free_string(counts)
    let freed_source: Int = free_string(source)
    return status
}

fn report_unreadable(relative: String) -> Int {
    var builder: Line = line_new()
    builder.text("qlf: cannot read ")
    builder.text(relative)
    let message: String = builder.finish()
    write_line(message)
    let freed_message: Int = free_string(message)
    return EXIT_FAILURE
}

fn run_one(relative: String, stage: String, out_dir: String, has_out: Bool) -> Int {
    return match read_file(relative) {
        Result.Ok(source) => emit_file(relative, source, stage, out_dir, has_out),
        Result.Err(_) => report_unreadable(relative),
    }
}

fn main(argc: Int, argv: *mut *mut U8) -> Int {
    let view: Args = env_args(argc, argv)
    let total: Int = view.count()
    var stage: String = "tokens"
    var out_dir: String = ""
    var has_out: Bool = false
    var wants_help: Bool = false
    var index: Int = 1
    while index < total {
        let text: String = arg_at(view, index)
        if text == "--stage" {
            stage = arg_at(view, index + 1)
            index = index + 1
        } else if text == "--out" {
            out_dir = arg_at(view, index + 1)
            has_out = true
            index = index + 1
        } else if text == "-h" {
            wants_help = true
        } else if text == "--help" {
            wants_help = true
        } else if text.starts_with("--") {
            print_usage()
            let freed_flag: Int = free_string(text)
            return EXIT_FAILURE
        }
        let freed_arg: Int = free_string(text)
        index = index + 1
    }
    if wants_help {
        print_usage()
        let freed_stage: Int = free_string(stage)
        let freed_out: Int = free_string(out_dir)
        return EXIT_OK
    }
    if !stage_supported(stage) {
        print_usage()
        let freed_stage: Int = free_string(stage)
        let freed_out: Int = free_string(out_dir)
        return EXIT_FAILURE
    }
    var files: Int = 0
    var failures: Int = 0
    var scan: Int = 1
    while scan < total {
        let text: String = arg_at(view, scan)
        if is_flag(text) {
            scan = scan + 2
        } else {
            files = files + 1
            failures = failures + run_one(text, stage, out_dir, has_out)
            scan = scan + 1
        }
        let freed_arg: Int = free_string(text)
    }
    let freed_stage: Int = free_string(stage)
    let freed_out: Int = free_string(out_dir)
    if files == 0 {
        print_usage()
        return EXIT_FAILURE
    }
    if failures > 0 {
        return EXIT_FAILURE
    }
    return EXIT_OK
}
