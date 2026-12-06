use ql_span::Span;

use crate::token::{Comment, LexError, LexOutput, Token, TokenKind};

/// Lex a source file into tokens and recoverable lexical errors.
///
/// Comments are dropped here; [`lex_with_trivia`] keeps them.
pub fn lex(source: &str) -> (Vec<Token>, Vec<LexError>) {
    let output = lex_with_trivia(source);
    (output.tokens, output.errors)
}

/// Lex a source file, recording comments as trivia alongside the token stream.
///
/// The trivia channel is what lets `ql fmt` reprint a file without losing its
/// comments: a token stream alone cannot say where they were.
pub fn lex_with_trivia(source: &str) -> LexOutput {
    let mut lexer = Lexer::new(source);
    lexer.lex_all()
}

struct Lexer<'a> {
    source: &'a str,
    chars: Vec<(usize, char)>,
    idx: usize,
}

impl<'a> Lexer<'a> {
    fn new(source: &'a str) -> Self {
        Self {
            source,
            chars: source.char_indices().collect(),
            idx: 0,
        }
    }

    fn lex_all(&mut self) -> LexOutput {
        let mut tokens = Vec::new();
        let mut errors = Vec::new();
        let mut trivia = Vec::new();

        while let Some((start, ch)) = self.peek() {
            if ch.is_whitespace() {
                self.bump();
                continue;
            }

            if ch == '/' {
                if self.peek_next_char() == Some('/') {
                    self.bump();
                    self.bump();
                    self.consume_until(|c| c == '\n');
                    trivia.push(Comment {
                        text: self.source[start..self.current_offset()].to_string(),
                        span: Span::new(start, self.current_offset()),
                        is_block: false,
                    });
                    continue;
                }

                if self.peek_next_char() == Some('*') {
                    self.bump();
                    self.bump();

                    let mut terminated = false;
                    while self.peek().is_some() {
                        if self.peek_char() == Some('*') && self.peek_next_char() == Some('/') {
                            self.bump();
                            self.bump();
                            terminated = true;
                            break;
                        }
                        self.bump();
                    }

                    if !terminated {
                        errors.push(LexError {
                            message: "unterminated block comment".into(),
                            span: Span::new(start, self.current_offset()),
                        });
                    }
                    trivia.push(Comment {
                        text: self.source[start..self.current_offset()].to_string(),
                        span: Span::new(start, self.current_offset()),
                        is_block: true,
                    });
                    continue;
                }
            }

            if ch == 'f' && self.peek_next_char() == Some('"') {
                match self.lex_string(true) {
                    Ok(token) => tokens.push(token),
                    Err(error) => {
                        // One malformed literal is one diagnostic: consume the
                        // rest of it so its characters are not lexed again as a
                        // second, cascading error.
                        self.skip_malformed_string();
                        errors.push(error);
                    }
                }
                continue;
            }

            if ch == '"' {
                match self.lex_string(false) {
                    Ok(token) => tokens.push(token),
                    Err(error) => {
                        self.skip_malformed_string();
                        errors.push(error);
                    }
                }
                continue;
            }

            if ch.is_ascii_digit() {
                match self.lex_number() {
                    Ok(token) => tokens.push(token),
                    Err(error) => errors.push(error),
                }
                continue;
            }

            if ch == '_' {
                if self.peek_next_char().is_some_and(is_ident_continue) {
                    tokens.push(self.lex_ident_or_keyword());
                } else {
                    self.bump();
                    tokens.push(Token {
                        kind: TokenKind::Underscore,
                        text: "_".into(),
                        span: Span::new(start, self.current_offset()),
                    });
                }
                continue;
            }

            if ch == '`' {
                match self.lex_escaped_ident() {
                    Ok(token) => tokens.push(token),
                    Err(error) => errors.push(error),
                }
                continue;
            }

            if is_ident_start(ch) {
                tokens.push(self.lex_ident_or_keyword());
                continue;
            }

            let token = match ch {
                '(' => Some(self.single(TokenKind::LParen)),
                ')' => Some(self.single(TokenKind::RParen)),
                '{' => Some(self.single(TokenKind::LBrace)),
                '}' => Some(self.single(TokenKind::RBrace)),
                '[' => Some(self.single(TokenKind::LBracket)),
                ']' => Some(self.single(TokenKind::RBracket)),
                ',' => Some(self.single(TokenKind::Comma)),
                ':' => Some(self.single(TokenKind::Colon)),
                ';' => Some(self.single(TokenKind::Semi)),
                '?' => Some(self.single(TokenKind::Question)),
                '@' => Some(self.single(TokenKind::At)),
                '+' => Some(self.single(TokenKind::Plus)),
                '*' => Some(self.single(TokenKind::Star)),
                '/' => Some(self.single(TokenKind::Slash)),
                '%' => Some(self.single(TokenKind::Percent)),
                '.' => {
                    self.bump();
                    if self.peek_char() == Some('.') {
                        self.bump();
                        Some(Token {
                            kind: TokenKind::DotDot,
                            text: "..".into(),
                            span: Span::new(start, self.current_offset()),
                        })
                    } else {
                        Some(Token {
                            kind: TokenKind::Dot,
                            text: ".".into(),
                            span: Span::new(start, self.current_offset()),
                        })
                    }
                }
                '-' => {
                    self.bump();
                    if self.peek_char() == Some('>') {
                        self.bump();
                        Some(Token {
                            kind: TokenKind::Arrow,
                            text: "->".into(),
                            span: Span::new(start, self.current_offset()),
                        })
                    } else {
                        Some(Token {
                            kind: TokenKind::Minus,
                            text: "-".into(),
                            span: Span::new(start, self.current_offset()),
                        })
                    }
                }
                '=' => {
                    self.bump();
                    if self.peek_char() == Some('>') {
                        self.bump();
                        Some(Token {
                            kind: TokenKind::FatArrow,
                            text: "=>".into(),
                            span: Span::new(start, self.current_offset()),
                        })
                    } else if self.peek_char() == Some('=') {
                        self.bump();
                        Some(Token {
                            kind: TokenKind::EqEq,
                            text: "==".into(),
                            span: Span::new(start, self.current_offset()),
                        })
                    } else {
                        Some(Token {
                            kind: TokenKind::Eq,
                            text: "=".into(),
                            span: Span::new(start, self.current_offset()),
                        })
                    }
                }
                '&' => {
                    self.bump();
                    if self.peek_char() == Some('&') {
                        self.bump();
                        Some(Token {
                            kind: TokenKind::AmpAmp,
                            text: "&&".into(),
                            span: Span::new(start, self.current_offset()),
                        })
                    } else {
                        Some(Token {
                            kind: TokenKind::Amp,
                            text: "&".into(),
                            span: Span::new(start, self.current_offset()),
                        })
                    }
                }
                '|' => {
                    self.bump();
                    if self.peek_char() == Some('|') {
                        self.bump();
                        Some(Token {
                            kind: TokenKind::PipePipe,
                            text: "||".into(),
                            span: Span::new(start, self.current_offset()),
                        })
                    } else {
                        Some(Token {
                            kind: TokenKind::Pipe,
                            text: "|".into(),
                            span: Span::new(start, self.current_offset()),
                        })
                    }
                }
                '^' => Some(self.single(TokenKind::Caret)),
                '~' => Some(self.single(TokenKind::Tilde)),
                '!' => {
                    self.bump();
                    if self.peek_char() == Some('=') {
                        self.bump();
                        Some(Token {
                            kind: TokenKind::BangEq,
                            text: "!=".into(),
                            span: Span::new(start, self.current_offset()),
                        })
                    } else {
                        Some(Token {
                            kind: TokenKind::Bang,
                            text: "!".into(),
                            span: Span::new(start, self.current_offset()),
                        })
                    }
                }
                '<' => {
                    self.bump();
                    if self.peek_char() == Some('=') {
                        self.bump();
                        Some(Token {
                            kind: TokenKind::LtEq,
                            text: "<=".into(),
                            span: Span::new(start, self.current_offset()),
                        })
                    } else if self.peek_char() == Some('<') {
                        self.bump();
                        Some(Token {
                            kind: TokenKind::Shl,
                            text: "<<".into(),
                            span: Span::new(start, self.current_offset()),
                        })
                    } else {
                        Some(Token {
                            kind: TokenKind::Lt,
                            text: "<".into(),
                            span: Span::new(start, self.current_offset()),
                        })
                    }
                }
                '>' => {
                    self.bump();
                    if self.peek_char() == Some('=') {
                        self.bump();
                        Some(Token {
                            kind: TokenKind::GtEq,
                            text: ">=".into(),
                            span: Span::new(start, self.current_offset()),
                        })
                    } else if self.peek_char() == Some('>') {
                        self.bump();
                        Some(Token {
                            kind: TokenKind::Shr,
                            text: ">>".into(),
                            span: Span::new(start, self.current_offset()),
                        })
                    } else {
                        Some(Token {
                            kind: TokenKind::Gt,
                            text: ">".into(),
                            span: Span::new(start, self.current_offset()),
                        })
                    }
                }
                _ => None,
            };

            if let Some(token) = token {
                tokens.push(token);
            } else {
                self.bump();
                errors.push(LexError {
                    message: format!("unexpected character `{ch}`"),
                    span: Span::new(start, self.current_offset()),
                });
            }
        }

        tokens.push(Token {
            kind: TokenKind::Eof,
            text: String::new(),
            span: Span::new(self.current_offset(), self.current_offset()),
        });

        LexOutput {
            tokens,
            errors,
            trivia,
        }
    }

    fn lex_string(&mut self, is_format: bool) -> Result<Token, LexError> {
        let start = self.current_offset();
        if is_format {
            self.bump();
        }
        self.bump();

        let content_start = self.current_offset();
        // `None` until the first escape: an escape-free literal then keeps the
        // exact source slice as its text, so existing literals stay byte-for-byte
        // identical. Once an escape is decoded, every following character has to
        // be appended to the decoded text as well.
        let mut decoded: Option<String> = None;
        while let Some((offset, ch)) = self.peek() {
            if ch == '"' {
                self.bump();
                let text = match decoded {
                    Some(text) => text,
                    None => self.source[content_start..offset].to_string(),
                };
                return Ok(Token {
                    kind: if is_format {
                        TokenKind::FormatString
                    } else {
                        TokenKind::String
                    },
                    text,
                    span: Span::new(start, self.current_offset()),
                });
            }

            if ch == '\\' {
                let escape_start = offset;
                self.bump();
                let Some((_, escaped)) = self.peek() else {
                    return Err(LexError {
                        message: "unterminated string literal".into(),
                        span: Span::new(start, self.current_offset()),
                    });
                };
                let decoded_char = if escaped == 'x' {
                    self.bump();
                    self.decode_hex_escape(escape_start)?
                } else {
                    self.bump();
                    match escaped {
                        'n' => '\n',
                        't' => '\t',
                        'r' => '\r',
                        '\\' => '\\',
                        '"' => '"',
                        '0' => '\0',
                        '\n' | '\r' => {
                            return Err(LexError {
                                message: "unknown escape sequence: a backslash cannot continue a \
                                          string literal across a line break"
                                    .into(),
                                span: Span::new(escape_start, self.current_offset()),
                            });
                        }
                        other => {
                            return Err(LexError {
                                message: format!("unknown escape sequence `\\{other}`"),
                                span: Span::new(escape_start, self.current_offset()),
                            });
                        }
                    }
                };

                if decoded.is_none() {
                    decoded = Some(self.source[content_start..escape_start].to_string());
                }
                decoded
                    .as_mut()
                    .expect("decoded text was just initialized")
                    .push(decoded_char);
                continue;
            }

            if let Some(text) = decoded.as_mut() {
                text.push(ch);
            }
            self.bump();
        }

        Err(LexError {
            message: "unterminated string literal".into(),
            span: Span::new(start, self.current_offset()),
        })
    }

    /// Consumes the remainder of a malformed string literal, up to and
    /// including its closing quote.
    ///
    /// Without this, the characters after a rejected escape would be lexed
    /// again as ordinary tokens and could start a second, unrelated string
    /// literal, so the same source character would produce more than one
    /// diagnostic.
    fn skip_malformed_string(&mut self) {
        while let Some((_, ch)) = self.peek() {
            self.bump();
            if ch == '\\' {
                self.bump();
            } else if ch == '"' {
                break;
            }
        }
    }
    /// Decodes the `NN` of a `\xNN` escape; the `\x` itself is already consumed.

    ///
    /// String literals are stored in a UTF-8 `String`, so a raw byte above
    /// `0x7F` cannot be represented without changing the byte model (a `\xFF`
    /// would have to become the two-byte UTF-8 encoding of U+00FF, and the
    /// language's byte-oriented string operations would then disagree with the
    /// escape). `\xNN` is therefore limited to `0x00..=0x7F`, one byte written
    /// as one byte; wider values are rejected rather than silently re-encoded.
    fn decode_hex_escape(&mut self, escape_start: usize) -> Result<char, LexError> {
        let mut value = 0u32;
        let mut digits = 0;
        while digits < 2 {
            let Some((_, ch)) = self.peek() else {
                break;
            };
            if !ch.is_ascii() {
                break;
            }
            let Some(nibble) = ch.to_digit(16) else {
                break;
            };
            value = value * 16 + nibble;
            digits += 1;
            self.bump();
        }

        if digits != 2 {
            return Err(LexError {
                message: "incomplete `\\x` escape: expected two hexadecimal digits".into(),
                span: Span::new(escape_start, self.current_offset()),
            });
        }

        if value > 0x7F {
            return Err(LexError {
                message: format!(
                    "`\\x{value:02X}` is out of range: string literals are UTF-8 text, so \
                     `\\xNN` must be in `0x00..=0x7F`"
                ),
                span: Span::new(escape_start, self.current_offset()),
            });
        }

        Ok(char::from_u32(value).expect("an ASCII byte is always a valid char"))
    }

    fn lex_escaped_ident(&mut self) -> Result<Token, LexError> {
        let start = self.current_offset();
        self.bump();

        let ident_start = self.current_offset();
        if !self.peek_char().is_some_and(is_ident_start) {
            return Err(LexError {
                message: "escaped identifier must start with a valid identifier character".into(),
                span: Span::new(start, self.current_offset()),
            });
        }

        self.bump();
        self.consume_while(is_ident_continue);
        let ident_end = self.current_offset();

        if self.peek_char() != Some('`') {
            self.consume_until(|ch| ch == '`' || ch.is_whitespace());
            if self.peek_char() == Some('`') {
                self.bump();
            }
            return Err(LexError {
                message: "unterminated escaped identifier".into(),
                span: Span::new(start, self.current_offset()),
            });
        }

        self.bump();
        Ok(Token {
            kind: TokenKind::Ident,
            text: self.source[ident_start..ident_end].to_string(),
            span: Span::new(start, self.current_offset()),
        })
    }

    fn lex_number(&mut self) -> Result<Token, LexError> {
        let start = self.current_offset();
        self.bump();

        if self.source.as_bytes()[start] == b'0' {
            match self.peek_char() {
                Some('x') | Some('X') => {
                    self.bump();
                    if !self.consume_number_digits(|ch| ch.is_ascii_hexdigit()) {
                        return Err(LexError {
                            message: "expected hexadecimal digits after `0x`".into(),
                            span: Span::new(start, self.current_offset()),
                        });
                    }
                }
                Some('b') | Some('B') => {
                    self.bump();
                    if !self.consume_number_digits(|ch| matches!(ch, '0' | '1')) {
                        return Err(LexError {
                            message: "expected binary digits after `0b`".into(),
                            span: Span::new(start, self.current_offset()),
                        });
                    }
                }
                Some('o') | Some('O') => {
                    self.bump();
                    if !self.consume_number_digits(|ch| matches!(ch, '0'..='7')) {
                        return Err(LexError {
                            message: "expected octal digits after `0o`".into(),
                            span: Span::new(start, self.current_offset()),
                        });
                    }
                }
                _ => {
                    self.consume_number_digits(|ch| ch.is_ascii_digit());
                }
            }
        } else {
            self.consume_number_digits(|ch| ch.is_ascii_digit());
        }

        let literal_end = self.current_offset();
        if self.peek_char().is_some_and(is_ident_start) {
            self.consume_while(is_ident_continue);
            return Err(LexError {
                message: "invalid numeric literal suffix".into(),
                span: Span::new(start, self.current_offset()),
            });
        }

        Ok(Token {
            kind: TokenKind::Int,
            text: self.source[start..literal_end].to_string(),
            span: Span::new(start, literal_end),
        })
    }

    fn lex_ident_or_keyword(&mut self) -> Token {
        let start = self.current_offset();
        self.bump();
        self.consume_while(is_ident_continue);
        let text = &self.source[start..self.current_offset()];
        let kind = keyword_kind(text).unwrap_or(TokenKind::Ident);
        Token {
            kind,
            text: text.to_string(),
            span: Span::new(start, self.current_offset()),
        }
    }

    fn single(&mut self, kind: TokenKind) -> Token {
        let start = self.current_offset();
        self.bump();
        Token {
            kind,
            text: self.source[start..self.current_offset()].to_string(),
            span: Span::new(start, self.current_offset()),
        }
    }

    fn consume_until(&mut self, predicate: impl Fn(char) -> bool) {
        while let Some((_, ch)) = self.peek() {
            if predicate(ch) {
                break;
            }
            self.bump();
        }
    }

    fn consume_while(&mut self, predicate: impl Fn(char) -> bool) {
        while let Some((_, ch)) = self.peek() {
            if !predicate(ch) {
                break;
            }
            self.bump();
        }
    }

    fn consume_number_digits(&mut self, predicate: impl Fn(char) -> bool) -> bool {
        let mut consumed_digit = false;
        while let Some((_, ch)) = self.peek() {
            if predicate(ch) {
                consumed_digit = true;
                self.bump();
            } else if ch == '_' {
                self.bump();
            } else {
                break;
            }
        }
        consumed_digit
    }

    fn bump(&mut self) -> Option<(usize, char)> {
        let next = self.chars.get(self.idx).copied();
        self.idx += usize::from(next.is_some());
        next
    }

    fn peek(&self) -> Option<(usize, char)> {
        self.chars.get(self.idx).copied()
    }

    fn peek_char(&self) -> Option<char> {
        self.peek().map(|(_, ch)| ch)
    }

    fn peek_next_char(&self) -> Option<char> {
        self.chars.get(self.idx + 1).map(|(_, ch)| *ch)
    }

    fn current_offset(&self) -> usize {
        self.peek()
            .map(|(offset, _)| offset)
            .unwrap_or_else(|| self.source.len())
    }
}

pub(crate) fn is_ident_start(ch: char) -> bool {
    ch == '_' || ch.is_alphabetic()
}

pub(crate) fn is_ident_continue(ch: char) -> bool {
    ch == '_' || ch.is_alphanumeric()
}

pub(crate) fn keyword_kind(text: &str) -> Option<TokenKind> {
    Some(match text {
        "package" => TokenKind::Package,
        "use" => TokenKind::Use,
        "pub" => TokenKind::Pub,
        "const" => TokenKind::Const,
        "static" => TokenKind::Static,
        "let" => TokenKind::Let,
        "var" => TokenKind::Var,
        "fn" => TokenKind::Fn,
        "async" => TokenKind::LegacyAsync,
        "await" => TokenKind::LegacyAwait,
        "spawn" => TokenKind::LegacySpawn,
        "defer" => TokenKind::Defer,
        "return" => TokenKind::Return,
        "break" => TokenKind::Break,
        "continue" => TokenKind::Continue,
        "if" => TokenKind::If,
        "else" => TokenKind::Else,
        "match" => TokenKind::Match,
        "for" => TokenKind::For,
        "while" => TokenKind::While,
        "loop" => TokenKind::Loop,
        "in" => TokenKind::In,
        "where" => TokenKind::Where,
        "struct" => TokenKind::Struct,
        "data" => TokenKind::Data,
        "enum" => TokenKind::Enum,
        "trait" => TokenKind::Trait,
        "impl" => TokenKind::Impl,
        "extend" => TokenKind::Extend,
        "type" => TokenKind::Type,
        "opaque" => TokenKind::Opaque,
        "extern" => TokenKind::Extern,
        "unsafe" => TokenKind::Unsafe,
        "is" => TokenKind::Is,
        "as" => TokenKind::As,
        "satisfies" => TokenKind::Satisfies,
        "none" => TokenKind::NoneKw,
        "true" => TokenKind::TrueKw,
        "false" => TokenKind::FalseKw,
        "self" => TokenKind::SelfKw,
        "move" => TokenKind::MoveKw,
        _ => return None,
    })
}
