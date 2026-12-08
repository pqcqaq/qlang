// Self-hosting frontend: package skeleton and QLFE stage driver.
//
// This module is the executable entry point of `selfhost/frontend`. It parses
// the stage-driver command line, renders QLFE records through
// `selfhost.frontend.dump`, and writes the dump to stdout, to the `--out`
// artifact file, or compares it against an `--expect` golden dump.
//
// Usage:
//   qlf [--stage <tokens|span|ast|hir>] [--root DIR] [--out DIR]
//       [--expect FILE] <file>...
//
// `--root` is the repository (or corpus) root that relative inputs, absolute
// inputs, and `--out` artifact names are resolved against; it defaults to the
// current directory. Absolute inputs are accepted as long as they sit under the
// root: the input is mapped back to its root-relative spelling, so every `FILE`
// record and every artifact name stays relative and `--out` never receives an
// absolute path (that used to write a 0-byte file named after the drive letter).
//
// Exit codes: 0 when every requested file was rendered (and matched `--expect`
// when given), 1 when a rendered dump differs from its `--expect` golden file,
// 2 on a usage error or an unsupported stage, 3 when an input cannot be read or
// resolved under `--root` (or `--expect` cannot be read). A diagnostic record is
// data; it does not by itself fail the run.
//
// 本切片实现四个阶段：`tokens` 渲染词法 trivia/token/诊断记录，`span` 渲染行表，
// `ast` 渲染解析器 arena，`hir` 把解析后的 arena lowering 成 HIR arena 再渲染。
// 词法/语法被拒时 `hir` 不产记录，那些 `DIAG` 记录属于 `ast` 阶段；`--expect`
// 只与单个 golden dump 比对，`--root` 把绝对输入映射回仓库相对拼写。

use selfhost.frontend.ast_dump.ast_stage_records as ast_stage_records
use selfhost.frontend.ast_dump.record_lines as ast_record_lines
use selfhost.frontend.ast_dump.prefix_line_count as ast_prefix_line_count
use selfhost.frontend.ast_dump.records_are_diags as ast_records_are_diags
use selfhost.frontend.hir_dump.hir_stage_records as hir_stage_records
use selfhost.frontend.dump.counts_summary as counts_summary
use selfhost.frontend.dump.diag_record as diag_record
use selfhost.frontend.dump.document as document
use selfhost.frontend.dump.is_absolute_path as is_absolute_path
use selfhost.frontend.dump.mode_interface as mode_interface
use selfhost.frontend.dump.mode_source as mode_source
use selfhost.frontend.dump.normalize_relative as normalize_relative
use selfhost.frontend.dump.out_path as out_path
use selfhost.frontend.dump.path_under_root as path_under_root
use selfhost.frontend.dump.sha256_hex as sha256_hex
use selfhost.frontend.dump.strip_trailing_separators as strip_trailing_separators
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
use std.env.cwd as env_cwd
use std.io.free_string as free_string
use std.io.IoError as IoError
use std.io.join_path as join_path
use std.io.read_file as read_file
use std.io.write_file as write_file
use selfhost.frontend.wire.ast_qfw_for_source as ast_qfw_for_source
use selfhost.frontend.wire.hir_qfw_for_source as hir_qfw_for_source
use selfhost.frontend.wire.wire_out_path as wire_out_path
use std.option.Option as Option
use std.out.Line as Line
use std.out.line_new as line_new
use std.out.write as write
use std.out.write_line as write_line
use std.result.Result as Result
use std.string.String.byte_at
use std.string.String.len
use std.string.String.starts_with
use std.string.String.view
use std.string.String.ends_with as ends_with

/// Nothing failed: every requested dump was rendered, or matched `--expect`.
const EXIT_OK: Int = 0

/// A rendered dump differs from the `--expect` golden file.
const EXIT_DIFF: Int = 1

/// The command line is malformed, or the requested stage is unavailable.
const EXIT_USAGE: Int = 2

/// An input could not be read, resolved under `--root`, or written.
const EXIT_IO: Int = 3

/// Byte value at `index`, or 0 when the offset is outside the string.
fn byte_or(text: String, index: Int) -> Int {
    let found: Option[Int] = text.byte_at(index)
    return match found {
        Option.Some(byte) => byte,
        Option.None => 0,
    }
}

fn print_usage() -> Int {
    write_line("usage: qlf [--stage <tokens|span|ast|hir>] [--root DIR] [--out DIR]")
    write_line("           [--expect FILE] <file>...")
    write_line("  --stage   dump stage; default tokens (tokens, span, ast, hir are implemented)")
    write_line("  --root    repository root for inputs and artifacts; default .")
    write_line("  --out     write each <root-relative path>.qlfe under DIR")
    write_line("  --emit    output form; \"wire\" writes QFW for the ast and hir stages")
    write_line("  --expect  compare one rendered dump with a golden .qlfe file")
    write_line("  exit: 0 success, 1 difference, 2 usage/unsupported, 3 input/output error")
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
    if text == "--root" {
        return true
    }
    if text == "--out" {
        return true
    }
    if text == "--expect" {
        return true
    }
    if text == "--emit" {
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
fn emit_tokens(relative: String, source: String, stage: String, out_dir: String, has_out: Bool, expect_path: String, has_expect: Bool) -> Int {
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
    let interface_mode: Bool = relative.ends_with(".qi")
    var mode: String = mode_source()
    if interface_mode {
        mode = mode_interface()
    }
    let status: Int = deliver(relative, source, mode, stage, counts, records, out_dir, has_out, expect_path, has_expect)
    let freed_records: Int = free_string(records)
    let freed_counts: Int = free_string(counts)
    let freed_source: Int = free_string(source)
    return status
}

fn stdout_status(written: Option[Int]) -> Int {
    return match written {
        Option.Some(_) => EXIT_OK,
        Option.None => EXIT_IO,
    }
}

fn written_status(written: Result[Int, IoError]) -> Int {
    return match written {
        Result.Ok(_) => EXIT_OK,
        Result.Err(_) => EXIT_IO,
    }
}

/// `EXIT_OK` when `rendered` is byte-identical to `expected` (`expected` is
/// released here); `EXIT_DIFF` otherwise.
fn compare_expected_text(expected: String, rendered: String) -> Int {
    var status: Int = EXIT_DIFF
    if rendered == expected {
        status = EXIT_OK
    }
    let freed_expected: Int = free_string(expected)
    return status
}

/// Compare `rendered` against the `--expect` golden dump read from `path`.
fn compare_with_golden(path: String, rendered: String) -> Int {
    return match read_file(path) {
        Result.Ok(expected) => compare_expected_text(expected, rendered),
        Result.Err(_) => report_unreadable(path),
    }
}

/// Render one dump and deliver it to stdout, to its `--out` artifact, or to the
/// `--expect` golden comparison (only one of the three is active).
///
/// `mode` is the dump's parsing mode (`source` or `interface`); the caller owns
/// the string and keeps it alive for the call, as with `stage`.
fn deliver(relative: String, source: String, mode: String, stage: String, counts: String, records: String, out_dir: String, has_out: Bool, expect_path: String, has_expect: Bool) -> Int {
    let digest: String = sha256_hex(source)
    let rendered: String = document(relative, digest, mode, stage, counts, records)
    let freed_digest: Int = free_string(digest)
    if has_expect {
        let status: Int = compare_with_golden(expect_path, rendered)
        let freed_rendered: Int = free_string(rendered)
        return status
    }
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
fn emit_ast(relative: String, source: String, stage: String, out_dir: String, has_out: Bool, expect_path: String, has_expect: Bool) -> Int {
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
    let status: Int = deliver(relative, source, mode, stage, counts, records, out_dir, has_out, expect_path, has_expect)
    let freed_records: Int = free_string(records)
    let freed_counts: Int = free_string(counts)
    let freed_source: Int = free_string(source)
    return status
}

/// Render one source file. `source` is released here; the caller keeps `stage`.
fn emit_file(relative: String, source: String, stage: String, out_dir: String, has_out: Bool, expect_path: String, has_expect: Bool, emit_mode: String, has_emit: Bool) -> Int {
    if has_emit {
        return emit_wire(relative, source, stage, out_dir, has_out)
    }
    if stage == "hir" {
        return emit_hir(relative, source, stage, out_dir, has_out, expect_path, has_expect)
    }
    if stage == "ast" {
        return emit_ast(relative, source, stage, out_dir, has_out, expect_path, has_expect)
    }
    if stage == "span" {
        let records: String = span_records(source)
        let counts: String = counts_summary(line_count(source), 0, 0, 0, 0)
        let interface_mode: Bool = relative.ends_with(".qi")
        var mode: String = mode_source()
        if interface_mode {
            mode = mode_interface()
        }
        let status: Int = deliver(relative, source, mode, "span", counts, records, out_dir, has_out, expect_path, has_expect)
        let freed_records: Int = free_string(records)
        let freed_counts: Int = free_string(counts)
        let freed_source: Int = free_string(source)
        return status
    }
    return emit_tokens(relative, source, stage, out_dir, has_out, expect_path, has_expect)
}

/// Render the `hir` stage: lower the parsed arena to HIR, print its QLFE records.
fn emit_hir(relative: String, source: String, stage: String, out_dir: String, has_out: Bool, expect_path: String, has_expect: Bool) -> Int {
    let interface_mode: Bool = relative.ends_with(".qi")
    let records: String = hir_stage_records(source, interface_mode)
    let errors: Int = ast_prefix_line_count(records, "DIAG")
    let nodes: Int = ast_prefix_line_count(records, "NODE")
    var mode: String = mode_source()
    if interface_mode {
        mode = mode_interface()
    }
    let counts: String = counts_summary(line_count(source), 0, 0, errors, nodes)
    let status: Int = deliver(relative, source, mode, stage, counts, records, out_dir, has_out, expect_path, has_expect)
    let freed_records: Int = free_string(records)
    let freed_counts: Int = free_string(counts)
    let freed_source: Int = free_string(source)
    return status
}

/// Render the `ast` or `hir` stage as a QFW binary instead of QLFE text
/// (`--emit wire`). `source` is released here; an empty encoded result means the
/// input did not parse, which the QLFE paths report as `DIAG` records instead.
fn emit_wire(relative: String, source: String, stage: String, out_dir: String, has_out: Bool) -> Int {
    let interface_mode: Bool = relative.ends_with(".qi")
    var bytes: String = ""
    if stage == "ast" {
        bytes = ast_qfw_for_source(source, interface_mode)
    } else {
        bytes = hir_qfw_for_source(source, interface_mode)
    }
    if bytes.len() == 0 {
        var builder: Line = line_new()
        builder.text("qlf: cannot encode stage ")
        builder.text(stage)
        builder.text(": ")
        builder.text(relative)
        let message: String = builder.finish()
        write_line(message)
        let freed_message: Int = free_string(message)
        let freed_source: Int = free_string(source)
        return EXIT_USAGE
    }
    if has_out {
        let target: String = wire_out_path(out_dir, relative)
        let written: Result[Int, IoError] = write_file(target, bytes)
        let freed_target: Int = free_string(target)
        let freed_bytes: Int = free_string(bytes)
        let freed_source: Int = free_string(source)
        return written_status(written)
    }
    let written: Option[Int] = write(bytes)
    let freed_bytes: Int = free_string(bytes)
    let freed_source: Int = free_string(source)
    return stdout_status(written)
}

fn report_unreadable(relative: String) -> Int {
    var builder: Line = line_new()
    builder.text("qlf: cannot read ")
    builder.text(relative)
    let message: String = builder.finish()
    write_line(message)
    let freed_message: Int = free_string(message)
    return EXIT_IO
}

/// The absolute, `/`-spelled working directory, or `""` when it is unknown.
fn cwd_root() -> String {
    return match env_cwd() {
        Option.Some(directory) => take_normalized(directory),
        Option.None => "",
    }
}

/// Normalize `directory` to `/` spelling and release it: `cwd()` hands back an
/// owned block and the caller here owns it.
fn take_normalized(directory: String) -> String {
    let slashed: String = normalize_relative(directory)
    let freed_directory: Int = free_string(directory)
    return slashed
}

/// The absolute, `/`-spelled form of `--root` without a trailing separator.
///
/// `.` (the default) and the empty string mean the working directory; a
/// relative root is resolved against the working directory.
fn absolute_root(root: String) -> String {
    let slashed: String = normalize_relative(root)
    let clean: String = strip_trailing_separators(slashed)
    let freed_slashed: Int = free_string(slashed)
    if clean == "" || clean == "." {
        let freed_clean: Int = free_string(clean)
        return cwd_root()
    }
    if is_absolute_path(clean) {
        return clean
    }
    let base: String = cwd_root()
    let joined: String = join_path(base, clean)
    let freed_base: Int = free_string(base)
    let freed_clean: Int = free_string(clean)
    return joined
}

/// Resolve one command line input against `root_base` (absolute, `/`-spelled).
///
/// Relative inputs keep their normalized spelling; absolute inputs are mapped
/// back under the root so every `FILE` record and artifact name stays relative.
/// `None` means the input escapes `--root` and must not be rendered (writing it
/// would let an absolute path reach `--out`, which used to yield the 0-byte
/// drive-letter file).
fn resolve_input(text: String, root_base: String) -> Option[String] {
    let normalized: String = normalize_relative(text)
    if !is_absolute_path(normalized) {
        return Option.Some(normalized)
    }
    let relative: Option[String] = path_under_root(normalized, root_base)
    let freed_normalized: Int = free_string(normalized)
    return relative
}

fn report_outside_root(text: String) -> Int {
    var builder: Line = line_new()
    builder.text("qlf: input is outside --root: ")
    builder.text(text)
    let message: String = builder.finish()
    write_line(message)
    let freed_message: Int = free_string(message)
    return EXIT_IO
}

/// Read and render one resolved input; `relative` and `full` are released here.
fn render_resolved(relative: String, stage: String, out_dir: String, has_out: Bool, expect_path: String, has_expect: Bool, emit_mode: String, has_emit: Bool, root_base: String) -> Int {
    let full: String = join_path(root_base, relative)
    let status: Int = match read_file(full) {
        Result.Ok(source) => emit_file(relative, source, stage, out_dir, has_out, expect_path, has_expect, emit_mode, has_emit),
        Result.Err(_) => report_unreadable(relative),
    }
    let freed_full: Int = free_string(full)
    let freed_relative: Int = free_string(relative)
    return status
}

fn run_one(text: String, stage: String, out_dir: String, has_out: Bool, expect_path: String, has_expect: Bool, emit_mode: String, has_emit: Bool, root_base: String) -> Int {
    let resolved: Option[String] = resolve_input(text, root_base)
    return match resolved {
        Option.Some(relative) => render_resolved(relative, stage, out_dir, has_out, expect_path, has_expect, emit_mode, has_emit, root_base),
        Option.None => report_outside_root(text),
    }
}

/// Combine two per-file exit codes: an I/O failure dominates a difference, and
/// success never overrides either.
fn merge_status(current: Int, next: Int) -> Int {
    if next == EXIT_OK {
        return current
    }
    if current == EXIT_IO || next == EXIT_IO {
        return EXIT_IO
    }
    return next
}

/// Report a recognized but not yet implemented stage (`hir`) and exit usage.
fn report_unavailable(stage: String) -> Int {
    var builder: Line = line_new()
    builder.text("qlf: stage '")
    builder.text(stage)
    builder.text("' is not available yet; supported stages: tokens, span, ast")
    let message: String = builder.finish()
    write_line(message)
    let freed_message: Int = free_string(message)
    return EXIT_USAGE
}

fn main(argc: Int, argv: *mut *mut U8) -> Int {
    let view: Args = env_args(argc, argv)
    let total: Int = view.count()
    var stage: String = "tokens"
    var out_dir: String = ""
    var has_out: Bool = false
    var root: String = "."
    var expect_path: String = ""
    var has_expect: Bool = false
    var emit_mode: String = ""
    var has_emit: Bool = false
    var wants_help: Bool = false
    var usage_bad: Bool = false
    var inputs: Int = 0
    var index: Int = 1
    while index < total {
        let text: String = arg_at(view, index)
        if text == "--stage" {
            if index + 1 >= total {
                usage_bad = true
            } else {
                stage = arg_at(view, index + 1)
                index = index + 1
            }
        } else if text == "--out" {
            if index + 1 >= total {
                usage_bad = true
            } else {
                out_dir = arg_at(view, index + 1)
                has_out = true
                index = index + 1
            }
        } else if text == "--root" {
            if index + 1 >= total {
                usage_bad = true
            } else {
                root = arg_at(view, index + 1)
                index = index + 1
            }
        } else if text == "--expect" {
            if index + 1 >= total {
                usage_bad = true
            } else {
                expect_path = arg_at(view, index + 1)
                has_expect = true
                index = index + 1
            }
        } else if text == "--emit" {
            if index + 1 >= total {
                usage_bad = true
            } else {
                emit_mode = arg_at(view, index + 1)
                has_emit = true
                index = index + 1
            }
        } else if text == "-h" {
            wants_help = true
        } else if text == "--help" {
            wants_help = true
        } else if text.starts_with("--") {
            print_usage()
            let freed_flag: Int = free_string(text)
            return EXIT_USAGE
        } else {
            inputs = inputs + 1
        }
        let freed_arg: Int = free_string(text)
        index = index + 1
    }
    if wants_help {
        print_usage()
        let freed_stage: Int = free_string(stage)
        let freed_out: Int = free_string(out_dir)
        let freed_root: Int = free_string(root)
        let freed_expect: Int = free_string(expect_path)
        return EXIT_OK
    }
    if usage_bad {
        print_usage()
        let freed_stage: Int = free_string(stage)
        let freed_out: Int = free_string(out_dir)
        let freed_root: Int = free_string(root)
        let freed_expect: Int = free_string(expect_path)
        return EXIT_USAGE
    }
    if !stage_supported(stage) {
        report_unavailable(stage)
        let freed_stage: Int = free_string(stage)
        let freed_out: Int = free_string(out_dir)
        let freed_root: Int = free_string(root)
        let freed_expect: Int = free_string(expect_path)
        return EXIT_USAGE
    }
    if has_emit {
        if emit_mode != "wire" {
            write_line("qlf: --emit accepts only 'wire'")
            let freed_stage: Int = free_string(stage)
            let freed_out: Int = free_string(out_dir)
            let freed_root: Int = free_string(root)
            let freed_expect: Int = free_string(expect_path)
            let freed_emit: Int = free_string(emit_mode)
            return EXIT_USAGE
        }
        if stage != "hir" {
            if stage != "ast" {
                write_line("qlf: --emit wire is available for the ast and hir stages only")
                let freed_stage: Int = free_string(stage)
                let freed_out: Int = free_string(out_dir)
                let freed_root: Int = free_string(root)
                let freed_expect: Int = free_string(expect_path)
                let freed_emit: Int = free_string(emit_mode)
                return EXIT_USAGE
            }
        }
        if has_expect {
            write_line("qlf: --expect compares rendered text; it cannot be combined with --emit")
            let freed_stage: Int = free_string(stage)
            let freed_out: Int = free_string(out_dir)
            let freed_root: Int = free_string(root)
            let freed_expect: Int = free_string(expect_path)
            let freed_emit: Int = free_string(emit_mode)
            return EXIT_USAGE
        }
    }
    if has_expect && inputs > 1 {
        write_line("qlf: --expect compares one rendered dump at a time")
        let freed_stage: Int = free_string(stage)
        let freed_out: Int = free_string(out_dir)
        let freed_root: Int = free_string(root)
        let freed_expect: Int = free_string(expect_path)
        return EXIT_USAGE
    }
    let root_base: String = absolute_root(root)
    var files: Int = 0
    var exit_status: Int = EXIT_OK
    var scan: Int = 1
    while scan < total {
        let text: String = arg_at(view, scan)
        if is_flag(text) {
            scan = scan + 2
        } else {
            files = files + 1
            exit_status = merge_status(exit_status, run_one(text, stage, out_dir, has_out, expect_path, has_expect, emit_mode, has_emit, root_base))
            scan = scan + 1
        }
        let freed_arg: Int = free_string(text)
    }
    let freed_stage: Int = free_string(stage)
    let freed_out: Int = free_string(out_dir)
    let freed_root: Int = free_string(root)
    let freed_expect: Int = free_string(expect_path)
    let freed_emit: Int = free_string(emit_mode)
    let freed_base: Int = free_string(root_base)
    if files == 0 {
        print_usage()
        return EXIT_USAGE
    }
    if exit_status != EXIT_OK {
        return exit_status
    }
    return EXIT_OK
}
