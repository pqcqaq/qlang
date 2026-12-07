// The lexer slice: source text to tokens, trivia and recoverable errors.
//
// Reference implementation: `crates/ql-lexer/src/lexer.rs` (680 lines) and
// `crates/ql-lexer/src/token.rs`. This module mirrors the reference scanner
// scanner state machine one dispatch arm at a time: whitespace, `//` and `/*`
// comments, `f"` format strings, string literals, numbers, `_`, escaped
// identifiers, identifiers/keywords, then the longest operator match. Comments
// become trivia (they are what lets a formatter reprint a file); every scanner
// error is recorded and lexing continues, exactly like the reference recovery.
//
// Byte model / DP3. `std.string` never decodes UTF-8, so the port works on
// bytes. For ASCII sources (every fixture in the tracked corpus outside
// comments and string contents) that is byte-for-byte the reference behaviour.
// The three deliberate deviations are listed in the slice report:
//
//   * identifier classification is ASCII-only, so a non-ASCII codepoint is not
//     an identifier character (reference: Unicode `is_alphabetic`);
//   * a non-ASCII byte reached outside comments/strings is one
//     `unexpected character` diagnostic per byte, and the message carries the
//     raw byte rather than the decoded codepoint.
//   * string literals are byte arrays: an unknown escape whose escaped byte is
//     non-ASCII reports that byte in the message with a one-byte span, where
//     the reference decodes the codepoint and spans its UTF-8 sequence.
//
// Text is not stored per token: a token is `kind + span`, and `token_text`
// slices/decodes on demand, so the lexer itself allocates only for growing the
// three result vectors.
//
// Numeric literals. The reference has no float token: `lex_number` always
// produces `Int`, so `1.5` is `Int("1")`, `Dot`, `Int("5")` in both ports.

package selfhost.frontend.lexer

use selfhost.frontend.token.Token as Token
use selfhost.frontend.token.TokenKind as TokenKind
use selfhost.frontend.token.{eof_token as token_eof_token, keyword_kind as token_keyword_kind, punctuation_kind as token_punctuation_kind}
use std.array.Vec as Vec
use std.option.Option as Option
use std.option.Option.{is_some, unwrap}
use std.out.Line as Line
use std.out.line_new as line_new
use std.string.StringView as StringView
use std.string.StringView.{byte_at, copy, len, slice}

/// One comment, the trivia channel of the lexer output.
///
/// Mirrors `ql_lexer::Comment` without its text field: `span` is the byte range
/// and `trivia_text` slices the source on demand.
pub struct LexTrivia {
    trivia_start: Int,
    trivia_end: Int,
    trivia_block: Bool,
}

/// The reference `LexError` variant behind one diagnostic.
///
/// The reference reports a message string; this port keeps a kind plus an
/// integer payload (escaped character byte, `\xNN` value, offending byte) so
/// the message can be rebuilt from the dump layer without storing strings per
/// error. `error_message` renders the reference message verbatim.
pub enum LexErrorKind {
    UnterminatedBlockComment,
    UnterminatedString,
    UnknownEscape,
    EscapeAcrossLine,
    IncompleteHexEscape,
    HexEscapeOutOfRange,
    EscapedIdentifierStart,
    UnterminatedEscapedIdentifier,
    ExpectedHexadecimalDigits,
    ExpectedBinaryDigits,
    ExpectedOctalDigits,
    InvalidNumericSuffix,
    UnexpectedCharacter,
}

/// One recoverable lexical error: a kind, the reference span, and the payload
/// `error_message` needs (the escaped byte, the `\xNN` value, or the offending
/// byte; `0` when the message is fixed).
pub struct LexError {
    error_kind: LexErrorKind,
    error_start: Int,
    error_end: Int,
    error_payload: Int,
}

/// The result of one `lex_all` call: three channels kept apart.
///
/// The reference `LexOutput` splits exactly this way (`tokens`, `errors`,
/// `trivia`), and the dump layer merges trivia and tokens back by span start.
/// A unified slot list would have to filter the trivia back out, so the split
/// is preserved. The vectors grow on demand (`std.array.Vec`), which keeps the
/// value small on the stack: the lexer output is three headers plus a cursor,
/// not a 400 KiB by-value array.
pub struct LexOutput {
    tokens: Vec[Token],
    trivia: Vec[LexTrivia],
    errors: Vec[LexError],
    lex_pos: Int,
}

/// A fresh, empty lexer output. `lex_all` fills it in place.
pub fn lex_new() -> LexOutput {
    let tokens: Vec[Token] = Vec.new(0)
    let trivia: Vec[LexTrivia] = Vec.new(0)
    let errors: Vec[LexError] = Vec.new(0)
    return LexOutput { tokens: tokens, trivia: trivia, errors: errors, lex_pos: 0 }
}

/// The dump-layer diagnostic code of lex error `index` (`E-LEX-N`, one-based).
///
/// The reference dump numbers diagnostics per stage, so the code is the error
/// position plus one, not the byte offset.
pub fn lex_error_code(index: Int) -> String {
    var builder: Line = line_new()
    let wrote_prefix: Int = builder.text("E-LEX-")
    let wrote_number: Int = builder.number(index + 1)
    return builder.finish()
}

impl LexOutput {
    // ---- result readers ---------------------------------------------------

    /// Number of tokens, including the final `Eof` token.
    pub fn token_count(&self) -> Int {
        return self.tokens.len()
    }

    /// Number of comments in source order.
    pub fn trivia_count(&self) -> Int {
        return self.trivia.len()
    }

    /// Number of recoverable lexical errors in the order they were found.
    pub fn error_count(&self) -> Int {
        return self.errors.len()
    }

    /// The token at `index`; a zero-width `Eof` stand-in when out of range.
    pub fn token_at(&self, index: Int) -> Token {
        let slot: *mut Token = self.tokens.get(index)
        let empty: *mut Token = none
        if slot == empty {
            return token_eof_token(0)
        }
        return unsafe {
            *slot
        }
    }

    pub fn token_kind(&self, index: Int) -> TokenKind {
        let token: Token = self.token_at(index)
        return token.kind()
    }

    pub fn token_start(&self, index: Int) -> Int {
        let token: Token = self.token_at(index)
        return token.start()
    }

    pub fn token_end(&self, index: Int) -> Int {
        let token: Token = self.token_at(index)
        return token.end()
    }

    /// The text the reference stores in `Token::text`:
    ///
    ///   * `String` / `FormatString`: the contents between the quotes with every
    ///     escape decoded (`f"` consumes two leading bytes);
    ///   * `Ident`: an escaped `` `name` `` identifier yields `name`, anything
    ///     else the source slice;
    ///   * `Int`: the whole literal slice (`source[start..literal_end]`);
    ///   * `Eof`: the empty string.
    pub fn token_text(&self, source: StringView, index: Int) -> String {
        let token: Token = self.token_at(index)
        let kind: TokenKind = token.kind()
        let start: Int = token.start()
        let end: Int = token.end()
        return match kind {
            TokenKind.String => string_literal_text(source, start, end, false),
            TokenKind.FormatString => string_literal_text(source, start, end, true),
            TokenKind.Ident => identifier_text(source, start, end),
            TokenKind.Eof => "",
            _ => source.slice(start, end - start).copy(),
        }
    }

    /// The comment at `index`; a zero-width line stand-in when out of range.
    pub fn trivia_at(&self, index: Int) -> LexTrivia {
        let slot: *mut LexTrivia = self.trivia.get(index)
        let empty: *mut LexTrivia = none
        if slot == empty {
            return LexTrivia { trivia_start: 0, trivia_end: 0, trivia_block: false }
        }
        return unsafe {
            *slot
        }
    }

    pub fn trivia_start(&self, index: Int) -> Int {
        let trivia: LexTrivia = self.trivia_at(index)
        return trivia.trivia_start
    }

    pub fn trivia_end(&self, index: Int) -> Int {
        let trivia: LexTrivia = self.trivia_at(index)
        return trivia.trivia_end
    }

    pub fn trivia_is_block(&self, index: Int) -> Bool {
        let trivia: LexTrivia = self.trivia_at(index)
        return trivia.trivia_block
    }

    /// The comment source slice: the reference keeps the whole `//` / `/* */`
    /// spelling, including the delimiters and excluding a line's `\n`.
    pub fn trivia_text(&self, source: StringView, index: Int) -> String {
        let trivia: LexTrivia = self.trivia_at(index)
        let start: Int = trivia.trivia_start
        let end: Int = trivia.trivia_end
        return source.slice(start, end - start).copy()
    }

    /// The error at `index`; an `unexpected character` stand-in out of range.
    pub fn error_at(&self, index: Int) -> LexError {
        let slot: *mut LexError = self.errors.get(index)
        let empty: *mut LexError = none
        if slot == empty {
            return LexError { error_kind: LexErrorKind.UnexpectedCharacter, error_start: 0, error_end: 0, error_payload: 0 }
        }
        return unsafe {
            *slot
        }
    }

    pub fn error_kind(&self, index: Int) -> LexErrorKind {
        let error: LexError = self.error_at(index)
        return error.error_kind
    }

    pub fn error_start(&self, index: Int) -> Int {
        let error: LexError = self.error_at(index)
        return error.error_start
    }

    pub fn error_end(&self, index: Int) -> Int {
        let error: LexError = self.error_at(index)
        return error.error_end
    }

    /// The reference diagnostic message verbatim (the dump layer escapes it).
    pub fn error_message(&self, index: Int) -> String {
        let error: LexError = self.error_at(index)
        return match error.error_kind {
            LexErrorKind.UnterminatedBlockComment => "unterminated block comment",
            LexErrorKind.UnterminatedString => "unterminated string literal",
            LexErrorKind.UnknownEscape => unknown_escape_message(error.error_payload),
            LexErrorKind.EscapeAcrossLine => "unknown escape sequence: a backslash cannot continue a string literal across a line break",
            LexErrorKind.IncompleteHexEscape => incomplete_hex_message(),
            LexErrorKind.HexEscapeOutOfRange => hex_range_message(error.error_payload),
            LexErrorKind.EscapedIdentifierStart => "escaped identifier must start with a valid identifier character",
            LexErrorKind.UnterminatedEscapedIdentifier => "unterminated escaped identifier",
            LexErrorKind.ExpectedHexadecimalDigits => "expected hexadecimal digits after `0x`",
            LexErrorKind.ExpectedBinaryDigits => "expected binary digits after `0b`",
            LexErrorKind.ExpectedOctalDigits => "expected octal digits after `0o`",
            LexErrorKind.InvalidNumericSuffix => "invalid numeric literal suffix",
            LexErrorKind.UnexpectedCharacter => unexpected_character_message(error.error_payload),
        }
    }

    /// Releases the three result vectors. The output must not be used after.
    pub fn free(move self) -> Void {
        self.tokens.free()
        self.trivia.free()
        self.errors.free()
        return
    }

    // ---- the scanner ------------------------------------------------------

    /// Lex `source` into this output, returning the token count (with `Eof`).
    ///
    /// Mirrors `Lexer::lex_all`: every dispatch arm either consumes one token,
    /// one comment (trivia) or one recoverable error, and the loop runs until
    /// the cursor reaches the end of the source; then the `Eof` token at
    /// `source.len()` is appended.
    pub fn lex_all(var self, source: StringView) -> Int {
        self.tokens.clear()
        self.trivia.clear()
        self.errors.clear()
        self.lex_pos = 0
        let width: Int = source.len()
        while self.lex_pos < width {
            let start: Int = self.lex_pos
            let byte: Int = byte_at_or(source, start)
            if is_whitespace_byte(byte) {
                self.lex_pos = start + 1
            } else if byte == 47 && byte_at_or(source, start + 1) == 47 {
                self.lex_line_comment(source)
            } else if byte == 47 && byte_at_or(source, start + 1) == 42 {
                self.lex_block_comment(source)
            } else if byte == 102 && byte_at_or(source, start + 1) == 34 {
                let failed: Bool = self.lex_string(source, true)
                if failed {
                    self.skip_malformed_string(source)
                }
            } else if byte == 34 {
                let failed: Bool = self.lex_string(source, false)
                if failed {
                    self.skip_malformed_string(source)
                }
            } else if is_decimal_digit_byte(byte) {
                self.lex_number(source)
            } else if byte == 95 {
                if is_ident_continue_byte(byte_at_or(source, start + 1)) {
                    self.lex_ident_or_keyword(source)
                } else {
                    self.push_token(Token.new(TokenKind.Underscore, start, start + 1))
                    self.lex_pos = start + 1
                }
            } else if byte == 96 {
                self.lex_escaped_ident(source)
            } else if is_ident_start_byte(byte) {
                self.lex_ident_or_keyword(source)
            } else if !self.lex_punctuation(source) {
                self.push_error(LexErrorKind.UnexpectedCharacter, start, start + 1, byte)
                self.lex_pos = start + 1
            }
        }
        self.push_token(token_eof_token(width))
        return self.token_count()
    }

    fn push_token(var self, token: Token) -> Void {
        self.tokens.push(token)
        return
    }

    fn push_trivia(var self, start: Int, end: Int, is_block: Bool) -> Void {
        self.trivia.push(LexTrivia { trivia_start: start, trivia_end: end, trivia_block: is_block })
        return
    }

    fn push_error(var self, kind: LexErrorKind, start: Int, end: Int, payload: Int) -> Void {
        self.errors.push(LexError { error_kind: kind, error_start: start, error_end: end, error_payload: payload })
        return
    }

    /// `// ...`: from the first slash to (not including) the line's `\n` or EOF.
    fn lex_line_comment(var self, source: StringView) -> Void {
        let start: Int = self.lex_pos
        self.lex_pos = start + 2
        while self.lex_pos < source.len() {
            if byte_at_or(source, self.lex_pos) == 10 {
                break
            }
            self.lex_pos = self.lex_pos + 1
        }
        self.push_trivia(start, self.lex_pos, false)
        return
    }

    /// `/* ... */`: nested openers are not tracked (the reference does not
    /// either). Unterminated input still produces one trivia record and one
    /// error, ending at EOF.
    fn lex_block_comment(var self, source: StringView) -> Void {
        let start: Int = self.lex_pos
        self.lex_pos = start + 2
        var terminated: Bool = false
        while self.lex_pos < source.len() {
            if byte_at_or(source, self.lex_pos) == 42 && byte_at_or(source, self.lex_pos + 1) == 47 {
                self.lex_pos = self.lex_pos + 2
                terminated = true
                break
            }
            self.lex_pos = self.lex_pos + 1
        }
        if !terminated {
            self.push_error(LexErrorKind.UnterminatedBlockComment, start, self.lex_pos, 0)
        }
        self.push_trivia(start, self.lex_pos, true)
        return
    }

    /// `"..."` or `f"..."`.
    ///
    /// Returns whether an error was recorded; the caller then calls
    /// `skip_malformed_string`, the reference's "one malformed literal is one
    /// diagnostic" recovery. Valid escapes are only validated here: the text is
    /// decoded later by `token_text`, so error spans are the reference's spans
    /// and no string is built during scanning.
    fn lex_string(var self, source: StringView, is_format: Bool) -> Bool {
        let start: Int = self.lex_pos
        if is_format {
            self.lex_pos = start + 1
        } else {
            self.lex_pos = start
        }
        self.lex_pos = self.lex_pos + 1
        while true {
            let byte: Int = byte_at_or(source, self.lex_pos)
            if byte == 0 - 1 {
                self.push_error(LexErrorKind.UnterminatedString, start, self.lex_pos, 0)
                return true
            }
            if byte == 34 {
                self.lex_pos = self.lex_pos + 1
                var kind: TokenKind = TokenKind.String
                if is_format {
                    kind = TokenKind.FormatString
                }
                self.push_token(Token.new(kind, start, self.lex_pos))
                return false
            }
            if byte == 92 {
                let escape_start: Int = self.lex_pos
                self.lex_pos = escape_start + 1
                let escaped: Int = byte_at_or(source, self.lex_pos)
                if escaped == 0 - 1 {
                    self.push_error(LexErrorKind.UnterminatedString, start, self.lex_pos, 0)
                    return true
                }
                if escaped == 120 {
                    self.lex_pos = self.lex_pos + 1
                    let failed: Bool = self.decode_hex_escape(source, escape_start)
                    if failed {
                        return true
                    }
                } else {
                    self.lex_pos = self.lex_pos + 1
                    if escaped == 10 || escaped == 13 {
                        self.push_error(LexErrorKind.EscapeAcrossLine, escape_start, self.lex_pos, escaped)
                        return true
                    }
                    if !is_string_escape_byte(escaped) {
                        self.push_error(LexErrorKind.UnknownEscape, escape_start, self.lex_pos, escaped)
                        return true
                    }
                }
            } else {
                self.lex_pos = self.lex_pos + 1
            }
        }
    }

    /// The `NN` of a `\xNN` escape; the `\x` is already consumed.
    ///
    /// Two ASCII hex digits are required and the value must be in `0x00..=0x7F`
    /// (the reference rejects wider values instead of re-encoding them as the
    /// two-byte UTF-8 sequence of U+00NN).
    fn decode_hex_escape(var self, source: StringView, escape_start: Int) -> Bool {
        var value: Int = 0
        var digits: Int = 0
        while digits < 2 {
            let byte: Int = byte_at_or(source, self.lex_pos)
            if byte < 0 || byte > 127 {
                break
            }
            let nibble: Int = hex_nibble(byte)
            if nibble < 0 {
                break
            }
            value = value * 16 + nibble
            digits = digits + 1
            self.lex_pos = self.lex_pos + 1
        }
        if digits != 2 {
            self.push_error(LexErrorKind.IncompleteHexEscape, escape_start, self.lex_pos, 0)
            return true
        }
        if value > 127 {
            self.push_error(LexErrorKind.HexEscapeOutOfRange, escape_start, self.lex_pos, value)
            return true
        }
        return false
    }

    /// Consume the rest of a rejected string up to and including its closing
    /// quote, so its contents do not lex again into cascading diagnostics.
    fn skip_malformed_string(var self, source: StringView) -> Void {
        while true {
            let byte: Int = byte_at_or(source, self.lex_pos)
            if byte == 0 - 1 {
                return
            }
            self.lex_pos = self.lex_pos + 1
            if byte == 92 {
                if byte_at_or(source, self.lex_pos) != 0 - 1 {
                    self.lex_pos = self.lex_pos + 1
                }
            } else if byte == 34 {
                return
            }
        }
    }

    /// `` `name` ``. A backtick must be followed by an identifier start; the
    /// body runs to the closing backtick. Anything else is one of the two
    /// reference errors, and the recovery consumes up to whitespace/backtick.
    fn lex_escaped_ident(var self, source: StringView) -> Void {
        let start: Int = self.lex_pos
        self.lex_pos = start + 1
        if !is_ident_start_byte(byte_at_or(source, self.lex_pos)) {
            self.push_error(LexErrorKind.EscapedIdentifierStart, start, self.lex_pos, 0)
            return
        }
        self.lex_pos = self.lex_pos + 1
        while is_ident_continue_byte(byte_at_or(source, self.lex_pos)) {
            self.lex_pos = self.lex_pos + 1
        }
        if byte_at_or(source, self.lex_pos) != 96 {
            while true {
                let byte: Int = byte_at_or(source, self.lex_pos)
                if byte == 0 - 1 {
                    break
                }
                if byte == 96 || is_whitespace_byte(byte) {
                    break
                }
                self.lex_pos = self.lex_pos + 1
            }
            if byte_at_or(source, self.lex_pos) == 96 {
                self.lex_pos = self.lex_pos + 1
            }
            self.push_error(LexErrorKind.UnterminatedEscapedIdentifier, start, self.lex_pos, 0)
            return
        }
        self.lex_pos = self.lex_pos + 1
        self.push_token(Token.new(TokenKind.Ident, start, self.lex_pos))
        return
    }

    /// A number literal: decimal, or `0x` / `0b` / `0o` radix form, with `_`
    /// separators. There is no float token in the reference. A trailing
    /// identifier character is the `invalid numeric literal suffix` error.
    fn lex_number(var self, source: StringView) -> Void {
        let start: Int = self.lex_pos
        self.lex_pos = start + 1
        if byte_at_or(source, start) == 48 {
            let marker: Int = byte_at_or(source, self.lex_pos)
            if marker == 120 || marker == 88 {
                self.lex_pos = self.lex_pos + 1
                if !self.consume_number_digits(source, 16) {
                    self.push_error(LexErrorKind.ExpectedHexadecimalDigits, start, self.lex_pos, 0)
                    return
                }
            } else if marker == 98 || marker == 66 {
                self.lex_pos = self.lex_pos + 1
                if !self.consume_number_digits(source, 2) {
                    self.push_error(LexErrorKind.ExpectedBinaryDigits, start, self.lex_pos, 0)
                    return
                }
            } else if marker == 111 || marker == 79 {
                self.lex_pos = self.lex_pos + 1
                if !self.consume_number_digits(source, 8) {
                    self.push_error(LexErrorKind.ExpectedOctalDigits, start, self.lex_pos, 0)
                    return
                }
            } else {
                let consumed: Bool = self.consume_number_digits(source, 10)
            }
        } else {
            let consumed: Bool = self.consume_number_digits(source, 10)
        }
        let literal_end: Int = self.lex_pos
        if is_ident_start_byte(byte_at_or(source, self.lex_pos)) {
            while is_ident_continue_byte(byte_at_or(source, self.lex_pos)) {
                self.lex_pos = self.lex_pos + 1
            }
            self.push_error(LexErrorKind.InvalidNumericSuffix, start, self.lex_pos, 0)
            return
        }
        self.push_token(Token.new(TokenKind.Int, start, literal_end))
        return
    }

    /// Digits of `base` with `_` separators; reports whether a real digit was
    /// seen (a run of only underscores is not a number).
    fn consume_number_digits(var self, source: StringView, base: Int) -> Bool {
        var consumed: Bool = false
        while true {
            let byte: Int = byte_at_or(source, self.lex_pos)
            if is_digit_of_base(byte, base) {
                consumed = true
                self.lex_pos = self.lex_pos + 1
            } else if byte == 95 {
                self.lex_pos = self.lex_pos + 1
            } else {
                break
            }
        }
        return consumed
    }

    fn lex_ident_or_keyword(var self, source: StringView) -> Void {
        let start: Int = self.lex_pos
        self.lex_pos = start + 1
        while is_ident_continue_byte(byte_at_or(source, self.lex_pos)) {
            self.lex_pos = self.lex_pos + 1
        }
        let text: StringView = source.slice(start, self.lex_pos - start)
        var kind: TokenKind = TokenKind.Ident
        let keyword: Option[TokenKind] = token_keyword_kind(text)
        if is_some(keyword) {
            kind = unwrap(keyword)
        }
        self.push_token(Token.new(kind, start, self.lex_pos))
        return
    }

    /// Longest-match operator/punctuation token, tried as a two-byte spelling
    /// from the frozen L2 table and then as a one-byte spelling. The table is
    /// exactly the reference operator set, so this is the reference match with
    /// the branching moved into data. Returns whether a token was produced.
    fn lex_punctuation(var self, source: StringView) -> Bool {
        let start: Int = self.lex_pos
        if start + 1 < source.len() {
            let pair_kind: Option[TokenKind] = token_punctuation_kind(source.slice(start, 2))
            if is_some(pair_kind) {
                return self.take_punctuation(start, 2, unwrap(pair_kind))
            }
        }
        let single_kind: Option[TokenKind] = token_punctuation_kind(source.slice(start, 1))
        if is_some(single_kind) {
            return self.take_punctuation(start, 1, unwrap(single_kind))
        }
        return false
    }

    fn take_punctuation(var self, start: Int, width: Int, kind: TokenKind) -> Bool {
        self.push_token(Token.new(kind, start, start + width))
        self.lex_pos = start + width
        return true
    }
}

// ---- byte predicates (DP3: the ASCII subset of the reference char rules) ----

fn byte_at_or(source: StringView, index: Int) -> Int {
    if index < 0 {
        return 0 - 1
    }
    return match source.byte_at(index) {
        Option.Some(inner) => inner,
        Option.None => 0 - 1,
    }
}

fn is_ident_start_byte(byte: Int) -> Bool {
    if byte == 95 {
        return true
    }
    if byte >= 65 && byte <= 90 {
        return true
    }
    return byte >= 97 && byte <= 122
}

fn is_ident_continue_byte(byte: Int) -> Bool {
    if is_ident_start_byte(byte) {
        return true
    }
    return byte >= 48 && byte <= 57
}

/// The ASCII members of Rust `char::is_whitespace`: TAB, LF, VT, FF, CR, space.
fn is_whitespace_byte(byte: Int) -> Bool {
    if byte == 32 {
        return true
    }
    return byte >= 9 && byte <= 13
}

fn is_decimal_digit_byte(byte: Int) -> Bool {
    return byte >= 48 && byte <= 57
}

fn is_digit_of_base(byte: Int, base: Int) -> Bool {
    if base == 16 {
        if byte >= 48 && byte <= 57 {
            return true
        }
        if byte >= 65 && byte <= 70 {
            return true
        }
        return byte >= 97 && byte <= 102
    }
    if base == 8 {
        return byte >= 48 && byte <= 55
    }
    if base == 2 {
        return byte == 48 || byte == 49
    }
    return byte >= 48 && byte <= 57
}

/// `n`, `t`, `r`, `\`, `"`, `0`: the six single-character string escapes.
fn is_string_escape_byte(byte: Int) -> Bool {
    if byte == 110 {
        return true
    }
    if byte == 116 {
        return true
    }
    if byte == 114 {
        return true
    }
    if byte == 92 {
        return true
    }
    if byte == 34 {
        return true
    }
    return byte == 48
}

/// The value a byte contributes as a hexadecimal digit, `-1` when it is none.
fn hex_nibble(byte: Int) -> Int {
    if byte >= 48 && byte <= 57 {
        return byte - 48
    }
    if byte >= 65 && byte <= 70 {
        return byte - 55
    }
    if byte >= 97 && byte <= 102 {
        return byte - 87
    }
    return 0 - 1
}

fn upper_hex_digit(value: Int) -> Int {
    if value < 10 {
        return 48 + value
    }
    return 55 + value
}

// ---- token text and diagnostic messages -------------------------------------

/// The contents of a string literal with every escape decoded.
///
/// Only valid escapes reach here: `lex_string` rejected the literal otherwise.
/// `\xNN` contributes the raw byte `NN` (the reference allows only `0x00..=0x7F`
/// so one byte is one byte).
fn string_literal_text(source: StringView, start: Int, end: Int, is_format: Bool) -> String {
    var content_start: Int = start + 1
    if is_format {
        content_start = start + 2
    }
    let content_end: Int = end - 1
    var builder: Line = line_new()
    var cursor: Int = content_start
    while cursor < content_end {
        let byte: Int = byte_at_or(source, cursor)
        if byte == 92 {
            let escape_byte: Int = byte_at_or(source, cursor + 1)
            if escape_byte == 120 {
                let high: Int = hex_nibble(byte_at_or(source, cursor + 2))
                let low: Int = hex_nibble(byte_at_or(source, cursor + 3))
                let wrote_hex: Int = builder.byte(high * 16 + low)
                cursor = cursor + 4
            } else {
                let wrote_escape: Int = builder.byte(unescape_byte(escape_byte))
                cursor = cursor + 2
            }
        } else {
            let wrote_byte: Int = builder.byte(byte)
            cursor = cursor + 1
        }
    }
    return builder.finish()
}

fn unescape_byte(byte: Int) -> Int {
    if byte == 110 {
        return 10
    }
    if byte == 116 {
        return 9
    }
    if byte == 114 {
        return 13
    }
    if byte == 48 {
        return 0
    }
    return byte
}

/// The token text of an identifier: `` `while` `` yields `while`, anything else
/// yields the source slice.
fn identifier_text(source: StringView, start: Int, end: Int) -> String {
    if byte_at_or(source, start) == 96 {
        return source.slice(start + 1, end - start - 2).copy()
    }
    return source.slice(start, end - start).copy()
}

fn unknown_escape_message(payload: Int) -> String {
    var builder: Line = line_new()
    let wrote_head: Int = builder.text("unknown escape sequence `")
    let wrote_slash: Int = builder.byte(92)
    let wrote_escaped: Int = builder.byte(payload)
    let wrote_tail: Int = builder.byte(96)
    return builder.finish()
}

fn incomplete_hex_message() -> String {
    var builder: Line = line_new()
    let wrote_head: Int = builder.text("incomplete `")
    let wrote_slash: Int = builder.byte(92)
    let wrote_marker: Int = builder.byte(120)
    let wrote_tail: Int = builder.text("` escape: expected two hexadecimal digits")
    return builder.finish()
}

fn hex_range_message(value: Int) -> String {
    var builder: Line = line_new()
    let wrote_open: Int = builder.text("`")
    let wrote_slash: Int = builder.byte(92)
    let wrote_marker: Int = builder.byte(120)
    let wrote_high: Int = builder.byte(upper_hex_digit(value / 16))
    let wrote_low: Int = builder.byte(upper_hex_digit(value % 16))
    let wrote_body: Int = builder.text("` is out of range: string literals are UTF-8 text, so `")
    let wrote_slash_again: Int = builder.byte(92)
    let wrote_marker_again: Int = builder.byte(120)
    let wrote_tail: Int = builder.text("NN` must be in `0x00..=0x7F`")
    return builder.finish()
}

fn unexpected_character_message(payload: Int) -> String {
    var builder: Line = line_new()
    let wrote_head: Int = builder.text("unexpected character `")
    let wrote_character: Int = builder.byte(payload)
    let wrote_tail: Int = builder.byte(96)
    return builder.finish()
}
