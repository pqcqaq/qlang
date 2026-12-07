package selfhost.frontend.dump

use std.io.free_string as free_string
use std.option.Option as Option
use std.out.Line as Line
use std.out.line_new as line_new
use std.string.String.{byte_at, len}

/// Placeholder SHA-256 digest: 64 lowercase hex zeros keep the `META` field
/// shape byte-identical to a finished dump. The checksum slice replaces this
/// with the real digest of the package source the dump was rendered from.
pub fn sha_placeholder() -> String {
    return "0000000000000000000000000000000000000000000000000000000000000000"
}

/// Dump mode of a package rebuilt from its sources.
pub fn mode_source() -> String {
    return "source"
}

/// Dump mode of a package read through its `.qi` interface.
pub fn mode_interface() -> String {
    return "interface"
}

/// Byte value at `index`, or 0 when the offset is outside the string.
fn byte_or(text: String, index: Int) -> Int {
    let found: Option[Int] = text.byte_at(index)
    return match found {
        Option.Some(byte) => byte,
        Option.None => 0,
    }
}

/// One lowercase hexadecimal digit, `0..=15` to the ASCII byte for it.
fn hex_digit(nibble: Int) -> Int {
    if nibble < 10 {
        return 48 + nibble
    }
    return 87 + nibble
}

/// QLFE string-body encoding: backslash and quote and the two whitespace
/// escapes stay two characters, printable ASCII passes through, every other
/// byte becomes a lowercase `\xHH` escape.
pub fn esc(text: String) -> String {
    let width: Int = text.len()
    var builder: Line = line_new()
    var index: Int = 0
    while index < width {
        let byte: Int = byte_or(text, index)
        if byte == 92 {
            builder.byte(92)
            builder.byte(92)
        } else if byte == 34 {
            builder.byte(92)
            builder.byte(34)
        } else if byte == 10 {
            builder.byte(92)
            builder.byte(110)
        } else if byte == 9 {
            builder.byte(92)
            builder.byte(116)
        } else if byte < 32 {
            builder.byte(92)
            builder.byte(120)
            builder.byte(hex_digit(byte / 16))
            builder.byte(hex_digit(byte % 16))
        } else if byte > 126 {
            builder.byte(92)
            builder.byte(120)
            builder.byte(hex_digit(byte / 16))
            builder.byte(hex_digit(byte % 16))
        } else {
            builder.byte(byte)
        }
        index = index + 1
    }
    return builder.finish()
}

/// A QLFE quoted string: `"<esc(text)>"`, quotes included.
pub fn quoted(text: String) -> String {
    let escaped: String = esc(text)
    var builder: Line = line_new()
    builder.byte(34)
    builder.text(escaped)
    builder.byte(34)
    let freed_escaped: Int = free_string(escaped)
    return builder.finish()
}

/// The one attribute shape every QLFE record uses: ` key="<esc(value)>"`.
pub fn attr_str(key: String, value: String) -> String {
    let escaped: String = esc(value)
    var builder: Line = line_new()
    builder.byte(32)
    builder.text(key)
    builder.byte(61)
    builder.byte(34)
    builder.text(escaped)
    builder.byte(34)
    let freed_escaped: Int = free_string(escaped)
    return builder.finish()
}

/// ` key="<value>"`: QLFE quotes numbers exactly like strings.
pub fn attr_num(key: String, value: Int) -> String {
    var builder: Line = line_new()
    builder.byte(32)
    builder.text(key)
    builder.byte(61)
    builder.byte(34)
    builder.number(value)
    builder.byte(34)
    return builder.finish()
}

/// ` key="1"` for true and ` key="0"` for false.
pub fn attr_bool(key: String, value: Bool) -> String {
    var builder: Line = line_new()
    builder.byte(32)
    builder.text(key)
    builder.byte(61)
    builder.byte(34)
    if value {
        builder.byte(49)
    } else {
        builder.byte(48)
    }
    builder.byte(34)
    return builder.finish()
}

/// The `META` counts field:
/// `lines=N tokens=N trivia=N errors=N nodes=N`.
pub fn counts_summary(lines: Int, tokens: Int, trivia: Int, errors: Int, nodes: Int) -> String {
    var builder: Line = line_new()
    builder.text("lines=")
    builder.number(lines)
    builder.text(" tokens=")
    builder.number(tokens)
    builder.text(" trivia=")
    builder.number(trivia)
    builder.text(" errors=")
    builder.number(errors)
    builder.text(" nodes=")
    builder.number(nodes)
    return builder.finish()
}

/// `FILE "<path>"`: first record of every dump.
pub fn file_record(relative: String) -> String {
    let name: String = quoted(relative)
    var builder: Line = line_new()
    builder.text("FILE ")
    builder.text(name)
    builder.byte(10)
    let freed_name: Int = free_string(name)
    return builder.finish()
}

/// `META sha256="..." mode="..." stage="..." counts="..."`.
pub fn meta_record(sha: String, mode: String, stage: String, counts: String) -> String {
    let sha_attr: String = attr_str("sha256", sha)
    let mode_attr: String = attr_str("mode", mode)
    let stage_attr: String = attr_str("stage", stage)
    let counts_attr: String = attr_str("counts", counts)
    var builder: Line = line_new()
    builder.text("META")
    builder.text(sha_attr)
    builder.text(mode_attr)
    builder.text(stage_attr)
    builder.text(counts_attr)
    builder.byte(10)
    let freed_sha: Int = free_string(sha_attr)
    let freed_mode: Int = free_string(mode_attr)
    let freed_stage: Int = free_string(stage_attr)
    let freed_counts: Int = free_string(counts_attr)
    return builder.finish()
}

/// `TRIV kind="line|block" text="..." span="..."`.
pub fn triv_record(kind: String, text: String, span: String) -> String {
    let kind_attr: String = attr_str("kind", kind)
    let text_attr: String = attr_str("text", text)
    let span_attr: String = attr_str("span", span)
    var builder: Line = line_new()
    builder.text("TRIV")
    builder.text(kind_attr)
    builder.text(text_attr)
    builder.text(span_attr)
    builder.byte(10)
    let freed_kind: Int = free_string(kind_attr)
    let freed_text: Int = free_string(text_attr)
    let freed_span: Int = free_string(span_attr)
    return builder.finish()
}

/// `TOK idx=N kind="..." text="..." span="..."` plus ` eof="1"` on the end-of-stream
/// token.
pub fn tok_record(index: Int, kind: String, text: String, span: String, eof: Bool) -> String {
    let index_attr: String = attr_num("idx", index)
    let kind_attr: String = attr_str("kind", kind)
    let text_attr: String = attr_str("text", text)
    let span_attr: String = attr_str("span", span)
    var builder: Line = line_new()
    builder.text("TOK")
    builder.text(index_attr)
    builder.text(kind_attr)
    builder.text(text_attr)
    builder.text(span_attr)
    if eof {
        let eof_attr: String = attr_bool("eof", true)
        builder.text(eof_attr)
        let freed_eof: Int = free_string(eof_attr)
    }
    builder.byte(10)
    let freed_index: Int = free_string(index_attr)
    let freed_kind: Int = free_string(kind_attr)
    let freed_text: Int = free_string(text_attr)
    let freed_span: Int = free_string(span_attr)
    return builder.finish()
}

/// `DIAG idx=N code="..." span="..." msg="..."`.
pub fn diag_record(index: Int, code: String, span: String, msg: String) -> String {
    let index_attr: String = attr_num("idx", index)
    let code_attr: String = attr_str("code", code)
    let span_attr: String = attr_str("span", span)
    let msg_attr: String = attr_str("msg", msg)
    var builder: Line = line_new()
    builder.text("DIAG")
    builder.text(index_attr)
    builder.text(code_attr)
    builder.text(span_attr)
    builder.text(msg_attr)
    builder.byte(10)
    let freed_index: Int = free_string(index_attr)
    let freed_code: Int = free_string(code_attr)
    let freed_span: Int = free_string(span_attr)
    let freed_msg: Int = free_string(msg_attr)
    return builder.finish()
}

/// `END` and its trailing newline: last record of every dump.
pub fn end_record() -> String {
    var builder: Line = line_new()
    builder.text("END")
    builder.byte(10)
    return builder.finish()
}

/// A whole dump: `FILE`, `META`, the stage records, then `END`.
pub fn document(
    relative: String,
    sha: String,
    mode: String,
    stage: String,
    counts: String,
    records: String,
) -> String {
    let head: String = file_record(relative)
    let meta: String = meta_record(sha, mode, stage, counts)
    let tail: String = end_record()
    var builder: Line = line_new()
    builder.text(head)
    builder.text(meta)
    builder.text(records)
    builder.text(tail)
    let freed_head: Int = free_string(head)
    let freed_meta: Int = free_string(meta)
    let freed_tail: Int = free_string(tail)
    return builder.finish()
}

/// The `--out` artifact path: `<dir>/<file path with `/` replaced by `_`>.qlfe`.
pub fn out_path(dir: String, relative: String) -> String {
    let width: Int = relative.len()
    var builder: Line = line_new()
    builder.text(dir)
    builder.byte(47)
    var index: Int = 0
    while index < width {
        let byte: Int = byte_or(relative, index)
        if byte == 47 {
            builder.byte(95)
        } else {
            builder.byte(byte)
        }
        index = index + 1
    }
    builder.text(".qlfe")
    return builder.finish()
}
