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
// 本切片已实现四个阶段：`tokens` 渲染词法 trivia/token/诊断记录，`span` 渲染行表，
// `ast` 渲染解析器 arena，`hir` 把解析后的 arena lowering 成 HIR arena 再渲染。
// 词法/语法被拒时 `hir` 不产记录，那些 `DIAG` 记录属于 `ast` 阶段。

use selfhost.frontend.ast_dump.ast_stage_records as ast_stage_records
use selfhost.frontend.ast_dump.record_lines as ast_record_lines
use selfhost.frontend.ast_dump.records_are_diags as ast_records_are_diags
use selfhost.frontend.hir_dump.hir_stage_records as hir_stage_records
use selfhost.frontend.dump.counts_summary as counts_summary
use selfhost.frontend.dump.diag_record as diag_record
use selfhost.frontend.dump.document as document
use selfhost.frontend.dump.mode_interface as mode_interface
use selfhost.frontend.dump.mode_source as mode_source
use selfhost.frontend.dump.normalize_relative as normalize_relative
use selfhost.frontend.dump.out_path as out_path
use selfhost.frontend.dump.sha256_hex as sha256_hex
use selfhost.frontend.dump.tok_record as tok_record
use selfhost.frontend.dump.triv_record as triv_record
use selfhost.frontend.lexer.LexOutput as LexOutput
use selfhost.frontend.lexer.lex_error_code as lex_error_code
use selfhost.frontend.lexer.lex_new as lex_new
use selfhost.frontend.span.line_record as span_line_record
use selfhost.frontend.span.locate_text as locate_text
use selfhost.frontend.token.token_kind_name as token_kind_name
use std.env.args as env_args
use std.env.Args as Args
use std.io.free_string as free_string
use std.io.IoError as IoError
use std.io.read_file as read_file
use std.io.write_file as write_file
use std.option.Option as Option
use std.option.Option as Option
use std.out.Line as Line
use std.out.line_new as line_new
use std.out.write as write
use std.out.write_line as write_line
use std.result.Result as Result
use std.string.String.{byte_at, len, starts_with, view}
use std.string.String.ends_with as ends_with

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
    write_line("  this slice renders the `tokens`, `span`, `ast`, and `hir` stages")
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
    if stage == "ast" {
        return true
    }
    if stage == "hir" {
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

/// The `tokens` stage: lex `source` and render the reference dump's records.
///
/// Trivia and tokens are merged by span start, and a comment that starts where
/// a token starts is emitted first, matching `ql_frontend_oracle::Dump`. Every
/// token becomes a `TOK` row (the final `Eof` token carries `eof="1"`) and every
/// lexical error becomes one `DIAG` row after the token stream, numbered
/// `E-LEX-N` from one. `source` is released here; the caller keeps `stage`.
fn emit_tokens(relative: String, source: String, stage: String, out_dir: String, has_out: Bool) -> Int {
    var output: LexOutput = lex_new()
    let token_total: Int = output.lex_all(source.view())
    let trivia_total: Int = output.trivia_count()
    let error_total: Int = output.error_count()
    var builder: Line = line_new()
    var trivia_index: Int = 0
    var token_index: Int = 0
    var finished: Bool = false
    while !finished {
        let has_trivia: Bool = trivia_index < trivia_total
        let has_token: Bool = token_index < token_total
        if !has_trivia && !has_token {
            finished = true
        } else {
            var take_trivia: Bool = false
            if has_trivia {
                if !has_token {
                    take_trivia = true
                } else if output.trivia_start(trivia_index) <= output.token_start(token_index) {
                    take_trivia = true
                }
            }
            if take_trivia {
                let trivia_text: String = output.trivia_text(source.view(), trivia_index)
                let trivia_span: String = locate_text(source, output.trivia_start(trivia_index), output.trivia_end(trivia_index))
                var trivia_kind: String = "line"
                if output.trivia_is_block(trivia_index) {
                    trivia_kind = "block"
                }
                let record: String = triv_record(trivia_kind, trivia_text, trivia_span)
                builder.text(record)
                let freed_kind: Int = free_string(trivia_kind)
                let freed_text: Int = free_string(trivia_text)
                let freed_span: Int = free_string(trivia_span)
                let freed_record: Int = free_string(record)
                trivia_index = trivia_index + 1
            } else {
                let kind_name: String = token_kind_name(output.token_kind(token_index))
                let token_text: String = output.token_text(source.view(), token_index)
                let token_span: String = locate_text(source, output.token_start(token_index), output.token_end(token_index))
                let eof: Bool = kind_name == "Eof"
                let record: String = tok_record(token_index, kind_name, token_text, token_span, eof)
                builder.text(record)
                let freed_kind: Int = free_string(kind_name)
                let freed_text: Int = free_string(token_text)
                let freed_span: Int = free_string(token_span)
                let freed_record: Int = free_string(record)
                token_index = token_index + 1
            }
        }
    }
    var error_index: Int = 0
    while error_index < error_total {
        let code: String = lex_error_code(error_index)
        let error_span: String = locate_text(source, output.error_start(error_index), output.error_end(error_index))
        let message: String = output.error_message(error_index)
        let record: String = diag_record(error_index, code, error_span, message)
        builder.text(record)
        let freed_code: Int = free_string(code)
        let freed_span: Int = free_string(error_span)
        let freed_message: Int = free_string(message)
        let freed_record: Int = free_string(record)
        error_index = error_index + 1
    }
    let records: String = builder.finish()
    let counts: String = counts_summary(line_count(source), token_total, trivia_total, error_total, 0)
    output.free()
    let status: Int = deliver(relative, source, mode_source(), stage, counts, records, out_dir, has_out)
    let freed_records: Int = free_string(records)
    let freed_counts: Int = free_string(counts)
    let freed_source: Int = free_string(source)
    return status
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
///
/// `mode` is the dump's parsing mode (`source` or `interface`); the caller owns
/// the string and keeps it alive for the call, as with `stage`.
fn deliver(relative: String, source: String, mode: String, stage: String, counts: String, records: String, out_dir: String, has_out: Bool) -> Int {
    let digest: String = sha256_hex(source)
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

/// The `ast` stage: parse `source` and render the arena as `NODE` records.
///
/// A lexer or parser rejection renders `DIAG` records instead; those count as
/// errors, not nodes, and stay data like the `tokens` stage's diagnostics. The
/// mode follows the input extension, matching the reference driver. `source` is
/// released here; the caller keeps `stage`.
fn emit_ast(relative: String, source: String, stage: String, out_dir: String, has_out: Bool) -> Int {
    let interface_mode: Bool = relative.ends_with(".qi")
    let records: String = ast_stage_records(source, interface_mode)
    let record_total: Int = ast_record_lines(records)
    var errors: Int = 0
    var nodes: Int = 0
    if ast_records_are_diags(records) {
        errors = record_total
    } else {
        nodes = record_total
    }
    var mode: String = mode_source()
    if interface_mode {
        mode = mode_interface()
    }
    let counts: String = counts_summary(line_count(source), 0, 0, errors, nodes)
    let status: Int = deliver(relative, source, mode, stage, counts, records, out_dir, has_out)
    let freed_records: Int = free_string(records)
    let freed_counts: Int = free_string(counts)
    let freed_source: Int = free_string(source)
    return status
}

/// `hir` 阶段：词法+语法解析 `source`，lowering 后渲染 HIR 记录。
///
/// 词法/语法被拒（`DIAG` 记录归 `ast` 阶段）或 lowering 失败时阶段入口返回空串，
/// 于是被拒文件只渲染零记录 `META` 计数。模式与 `ast` 阶段一样跟随扩展名。
/// `source` 在此释放，`stage` 归调用方。
fn emit_hir(relative: String, source: String, stage: String, out_dir: String, has_out: Bool) -> Int {
    let interface_mode: Bool = relative.ends_with(".qi")
    let records: String = hir_stage_records(source, interface_mode)
    let record_total: Int = ast_record_lines(records)
    let nodes: Int = record_total
    var mode: String = mode_source()
    if interface_mode {
        mode = mode_interface()
    }
    let counts: String = counts_summary(line_count(source), 0, 0, 0, nodes)
    let status: Int = deliver(relative, source, mode, stage, counts, records, out_dir, has_out)
    let freed_records: Int = free_string(records)
    let freed_counts: Int = free_string(counts)
    let freed_source: Int = free_string(source)
    return status
}

/// Render one source file. `source` is released here; the caller keeps `stage`.
fn emit_file(relative: String, source: String, stage: String, out_dir: String, has_out: Bool) -> Int {
    if stage == "hir" {
        return emit_hir(relative, source, stage, out_dir, has_out)
    }
    if stage == "ast" {
        return emit_ast(relative, source, stage, out_dir, has_out)
    }
    if stage == "span" {
        let records: String = span_records(source)
        let counts: String = counts_summary(line_count(source), 0, 0, 0, 0)
        let status: Int = deliver(relative, source, mode_source(), "span", counts, records, out_dir, has_out)
        let freed_records: Int = free_string(records)
        let freed_counts: Int = free_string(counts)
        let freed_source: Int = free_string(source)
        return status
    }
    return emit_tokens(relative, source, stage, out_dir, has_out)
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

fn run_one(text: String, stage: String, out_dir: String, has_out: Bool) -> Int {
    let relative: String = normalize_relative(text)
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
