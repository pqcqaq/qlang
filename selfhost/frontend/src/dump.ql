package selfhost.frontend.dump

use std.io.free_string as free_string
use std.option.Option as Option
use std.out.Line as Line
use std.out.line_new as line_new
use std.string.String.{byte_at, cell, len}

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
    let kind_attr: String = attr_str("kind", kind)
    let text_attr: String = attr_str("text", text)
    let span_attr: String = attr_str("span", span)
    var builder: Line = line_new()
    builder.text("TOK idx=")
    builder.number(index)
    builder.text(kind_attr)
    builder.text(text_attr)
    builder.text(span_attr)
    if eof {
        let eof_attr: String = attr_bool("eof", true)
        builder.text(eof_attr)
        let freed_eof: Int = free_string(eof_attr)
    }
    builder.byte(10)
    let freed_kind: Int = free_string(kind_attr)
    let freed_text: Int = free_string(text_attr)
    let freed_span: Int = free_string(span_attr)
    return builder.finish()
}

/// `DIAG idx=N code="..." span="..." msg="..."`: the reference prints the
/// diag index bare, unlike the quoted `TOK`/`TRIV` attributes.
pub fn diag_record(index: Int, code: String, span: String, msg: String) -> String {
    let code_attr: String = attr_str("code", code)
    let span_attr: String = attr_str("span", span)
    let msg_attr: String = attr_str("msg", msg)
    var builder: Line = line_new()
    builder.text("DIAG idx=")
    builder.number(index)
    builder.text(code_attr)
    builder.text(span_attr)
    builder.text(msg_attr)
    builder.byte(10)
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
pub fn document(relative: String, sha: String, mode: String, stage: String, counts: String, records: String) -> String {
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

/// Normalize a command line path the way the reference driver does: drop leading
/// `./` components and spell path separators as `/`.
pub fn normalize_relative(relative: String) -> String {
    let width: Int = relative.len()
    var start: Int = 0
    var stripped: Int = 0
    while stripped < 64
        && start + 1 < width
        && byte_or(relative, start) == 46
        && byte_or(relative, start + 1) == 47
    {
        start = start + 2
        stripped = stripped + 1
    }
    var builder: Line = line_new()
    var index: Int = start
    while index < width {
        let byte: Int = byte_or(relative, index)
        if byte == 92 {
            builder.byte(47)
        } else {
            builder.byte(byte)
        }
        index = index + 1
    }
    return builder.finish()
}

// ---- Path resolution --------------------------------------------------------
//
// The stage driver accepts both repository-relative and absolute source paths.
// These helpers keep every artifact and every `FILE` record relative to
// `--root`, so `--out` never receives a path with a drive or a leading
// separator (the "0-byte `F`" failure: an absolute input used to be written as
// the flat file `F` because the first path byte became the whole name).

/// Whether `byte` is a path separator in either Windows spelling.
fn is_path_separator(byte: Int) -> Bool {
    if byte == 47 {
        return true
    }
    return byte == 92
}

/// Whether `byte` is an ASCII letter, i.e. a plausible drive prefix.
fn is_drive_letter(byte: Int) -> Bool {
    if byte >= 65 && byte <= 90 {
        return true
    }
    if byte >= 97 && byte <= 122 {
        return true
    }
    return false
}

/// ASCII lowercase of `byte`, leaving every other byte unchanged.
fn ascii_lower(byte: Int) -> Int {
    if byte >= 65 && byte <= 90 {
        return byte + 32
    }
    return byte
}

/// The first `end` bytes of `path` as a fresh string.
fn path_prefix_bytes(path: String, end: Int) -> String {
    var builder: Line = line_new()
    var index: Int = 0
    while index < end {
        builder.byte(byte_or(path, index))
        index = index + 1
    }
    return builder.finish()
}

/// `path` from byte `start` to its end as a fresh string.
fn path_tail_bytes(path: String, start: Int) -> String {
    let width: Int = path.len()
    var builder: Line = line_new()
    var index: Int = start
    while index < width {
        builder.byte(byte_or(path, index))
        index = index + 1
    }
    return builder.finish()
}

/// Whether the first `width` bytes of `path` and `root` match case-insensitively.
/// Windows drive letters and directory names are case-insensitive, and the
/// driver must not turn `F:/repo/a.ql` into an out-of-root rejection because the
/// user spelled the drive differently.
fn path_has_prefix(path: String, root: String, width: Int) -> Bool {
    var index: Int = 0
    while index < width {
        if ascii_lower(byte_or(path, index)) != ascii_lower(byte_or(root, index)) {
            return false
        }
        index = index + 1
    }
    return true
}

/// Whether `path` carries a root: a leading separator (`\x`, `/x`,
/// `\\server\share`) or an `[A-Za-z]:<separator>` drive prefix. `""`, `a`,
/// `C:`, and `C:a` stay relative, matching the reference driver's Windows
/// reading.
pub fn is_absolute_path(path: String) -> Bool {
    let width: Int = path.len()
    if width == 0 {
        return false
    }
    if is_path_separator(byte_or(path, 0)) {
        return true
    }
    if width >= 3 {
        if byte_or(path, 1) == 58 && is_drive_letter(byte_or(path, 0)) {
            return is_path_separator(byte_or(path, 2))
        }
    }
    return false
}

/// `path` without trailing separators, so `F:/repo/` and `F:/repo` compare
/// alike. A path that is only separators keeps its first byte.
pub fn strip_trailing_separators(path: String) -> String {
    let width: Int = path.len()
    var end: Int = width
    while end > 0 && is_path_separator(byte_or(path, end - 1)) {
        end = end - 1
    }
    if end == 0 && width > 0 {
        return path_prefix_bytes(path, 1)
    }
    return path_prefix_bytes(path, end)
}

/// `path` expressed relative to the absolute `root`, or `None` when it does not
/// sit strictly under `root`. Both sides are `/`-spelled absolute paths without
/// a trailing separator. Comparison is case-insensitive (see `path_has_prefix`);
/// the result goes through `normalize_relative` so `FILE` records keep the
/// reference spelling.
pub fn path_under_root(path: String, root: String) -> Option[String] {
    let root_width: Int = root.len()
    let path_width: Int = path.len()
    if root_width == 0 {
        return Option.None
    }
    if path_width <= root_width {
        return Option.None
    }
    if !path_has_prefix(path, root, root_width) {
        return Option.None
    }
    if !is_path_separator(byte_or(path, root_width)) {
        return Option.None
    }
    let tail: String = path_tail_bytes(path, root_width + 1)
    let relative: String = normalize_relative(tail)
    let freed_tail: Int = free_string(tail)
    return Option.Some(relative)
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

// ---- SHA-256 ----------------------------------------------------------------

/// Round constants of SHA-256 (FIPS 180-4, section 4.2.2).
const SHA256_ROUND_CONSTANTS: [Int; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
]

/// Rotate a 32-bit unsigned word right by `count` bits, keeping the low 32 bits.
fn sha256_rotr32(value: Int, count: Int) -> Int {
    let low: Int = (value >> count) & 4294967295
    let high: Int = (value << (32 - count)) & 4294967295
    return (low | high) & 4294967295
}

/// SHA-256 digest of a string's raw bytes, as 64 lowercase hex digits.
pub fn sha256_hex(text: String) -> String {
    return sha256_hex_bytes(text.cell(), text.len())
}

/// SHA-256 digest of `bytes` raw bytes starting at `cell`, as 64 lowercase hex
/// digits. The digest covers the pointed-to bytes verbatim (no normalization);
/// `cell` only has to stay valid for the duration of the call.
pub fn sha256_hex_bytes(cell: *const U8, bytes: Int) -> String {
    var hash: [Int; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
        0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ]
    let bit_count: Int = bytes * 8
    let padded: Int = ((bytes + 72) / 64) * 64
    var block: [U8; 64] = [0; 64]
    var words: [Int; 64] = [0; 64]
    var offset: Int = 0
    while offset < padded {
        var index: Int = 0
        while index < 64 {
            let point: Int = offset + index
            var value: U8 = 0 as U8
            if point < bytes {
                value = unsafe { *(cell + point) }
            }
            if point == bytes {
                value = 128 as U8
            }
            if point >= padded - 8 {
                let shift: Int = (padded - 1 - point) * 8
                value = ((bit_count >> shift) & 255) as U8
            }
            block[index] = value
            index = index + 1
        }
        let state0: Int = hash[0]
        let state1: Int = hash[1]
        let state2: Int = hash[2]
        let state3: Int = hash[3]
        let state4: Int = hash[4]
        let state5: Int = hash[5]
        let state6: Int = hash[6]
        let state7: Int = hash[7]
        var round: Int = 0
        while round < 64 {
            var word: Int = 0
            if round < 16 {
                let base: Int = round * 4
                let first: Int = block[base] as Int
                let second: Int = block[base + 1] as Int
                let third: Int = block[base + 2] as Int
                let fourth: Int = block[base + 3] as Int
                word = ((first << 24) | (second << 16) | (third << 8)) | fourth
            } else {
                let previous: Int = words[round - 2]
                let gamma0: Int = (sha256_rotr32(previous, 17) ^ sha256_rotr32(previous, 19)) ^ (previous >> 10)
                let earlier: Int = words[round - 15]
                let gamma1: Int = (sha256_rotr32(earlier, 7) ^ sha256_rotr32(earlier, 18)) ^ (earlier >> 3)
                word = (words[round - 16] + gamma0 + words[round - 7] + gamma1) & 4294967295
            }
            words[round] = word
            let aa: Int = hash[0]
            let bb: Int = hash[1]
            let cc: Int = hash[2]
            let dd: Int = hash[3]
            let ee: Int = hash[4]
            let ff: Int = hash[5]
            let gg: Int = hash[6]
            let hh: Int = hash[7]
            let sigma1: Int = (sha256_rotr32(ee, 6) ^ sha256_rotr32(ee, 11)) ^ sha256_rotr32(ee, 25)
            let choose: Int = (ee & ff) ^ ((~ee) & gg)
            let temp1: Int = (hh + sigma1 + choose + SHA256_ROUND_CONSTANTS[round] + word) & 4294967295
            let sigma0: Int = (sha256_rotr32(aa, 2) ^ sha256_rotr32(aa, 13)) ^ sha256_rotr32(aa, 22)
            let majority: Int = ((aa & bb) ^ (aa & cc)) ^ (bb & cc)
            let temp2: Int = (sigma0 + majority) & 4294967295
            let next0: Int = (temp1 + temp2) & 4294967295
            let next4: Int = (dd + temp1) & 4294967295
            hash[0] = next0
            hash[1] = aa
            hash[2] = bb
            hash[3] = cc
            hash[4] = next4
            hash[5] = ee
            hash[6] = ff
            hash[7] = gg
            round = round + 1
        }
        hash[0] = (hash[0] + state0) & 4294967295
        hash[1] = (hash[1] + state1) & 4294967295
        hash[2] = (hash[2] + state2) & 4294967295
        hash[3] = (hash[3] + state3) & 4294967295
        hash[4] = (hash[4] + state4) & 4294967295
        hash[5] = (hash[5] + state5) & 4294967295
        hash[6] = (hash[6] + state6) & 4294967295
        hash[7] = (hash[7] + state7) & 4294967295
        offset = offset + 64
    }
    var builder: Line = line_new()
    var slot: Int = 0
    while slot < 8 {
        let word: Int = hash[slot]
        var part: Int = 28
        while part >= 0 {
            let nibble: Int = (word >> part) & 15
            builder.byte(hex_digit(nibble))
            part = part - 4
        }
        slot = slot + 1
    }
    return builder.finish()
}
