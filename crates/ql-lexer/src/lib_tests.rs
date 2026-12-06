use super::{TokenKind, is_valid_identifier, lex, lex_with_trivia};

fn token_kinds(source: &str) -> Vec<TokenKind> {
    let (tokens, errors) = lex(source);
    assert!(errors.is_empty(), "unexpected lex errors: {errors:?}");
    tokens.into_iter().map(|token| token.kind).collect()
}

#[test]
fn lexes_underscore_prefixed_identifiers() {
    let (tokens, errors) = lex("let _value = 1");

    assert!(errors.is_empty(), "unexpected lex errors: {errors:?}");
    assert_eq!(tokens[1].kind, TokenKind::Ident);
    assert_eq!(tokens[1].text, "_value");
}

#[test]
fn lexes_escaped_identifiers_as_plain_idents() {
    let (tokens, errors) = lex("let `type` = 1");

    assert!(errors.is_empty(), "unexpected lex errors: {errors:?}");
    assert_eq!(tokens[1].kind, TokenKind::Ident);
    assert_eq!(tokens[1].text, "type");
}

#[test]
fn lexes_standalone_bang_token() {
    assert_eq!(
        token_kinds("!flag"),
        vec![TokenKind::Bang, TokenKind::Ident, TokenKind::Eof]
    );
}

#[test]
fn lexes_logical_and_or_tokens() {
    assert_eq!(
        token_kinds("left && right || tail"),
        vec![
            TokenKind::Ident,
            TokenKind::AmpAmp,
            TokenKind::Ident,
            TokenKind::PipePipe,
            TokenKind::Ident,
            TokenKind::Eof
        ]
    );
}

#[test]
fn lexes_bitwise_and_shift_tokens() {
    assert_eq!(
        token_kinds("a & b | c ^ d ~ e << f >> g"),
        vec![
            TokenKind::Ident,
            TokenKind::Amp,
            TokenKind::Ident,
            TokenKind::Pipe,
            TokenKind::Ident,
            TokenKind::Caret,
            TokenKind::Ident,
            TokenKind::Tilde,
            TokenKind::Ident,
            TokenKind::Shl,
            TokenKind::Ident,
            TokenKind::Shr,
            TokenKind::Ident,
            TokenKind::Eof
        ]
    );
}

#[test]
fn prefers_longest_logical_and_angle_token() {
    assert_eq!(
        token_kinds("a && b || c <= d >= e < f > g"),
        vec![
            TokenKind::Ident,
            TokenKind::AmpAmp,
            TokenKind::Ident,
            TokenKind::PipePipe,
            TokenKind::Ident,
            TokenKind::LtEq,
            TokenKind::Ident,
            TokenKind::GtEq,
            TokenKind::Ident,
            TokenKind::Lt,
            TokenKind::Ident,
            TokenKind::Gt,
            TokenKind::Ident,
            TokenKind::Eof
        ]
    );
}

#[test]
fn validates_identifier_shapes_without_keyword_policy() {
    assert!(is_valid_identifier("value"));
    assert!(is_valid_identifier("_value2"));
    assert!(is_valid_identifier("match"));

    assert!(!is_valid_identifier(""));
    assert!(!is_valid_identifier("2value"));
    assert!(!is_valid_identifier("value-name"));
    assert!(!is_valid_identifier("`value`"));
}

#[test]
fn rejects_numeric_literals_with_identifier_suffixes() {
    let (tokens, errors) = lex("let value = 1abc");

    assert_eq!(
        token_kinds("let _ = 0xff"),
        vec![
            TokenKind::Let,
            TokenKind::Underscore,
            TokenKind::Eq,
            TokenKind::Int,
            TokenKind::Eof
        ]
    );
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].message, "invalid numeric literal suffix");
    assert_eq!(tokens.last().map(|token| token.kind), Some(TokenKind::Eof));
}

#[test]
fn records_line_comments_as_trivia_without_adding_tokens() {
    let source = "// leading\nlet value = 1 // trailing\n// after\n";
    let (tokens, errors) = lex(source);
    let lexed = lex_with_trivia(source);

    assert!(errors.is_empty(), "unexpected lex errors: {errors:?}");
    assert_eq!(lexed.errors, errors);
    assert_eq!(lexed.tokens, tokens);
    assert_eq!(
        lexed
            .tokens
            .iter()
            .map(|token| token.text.as_str())
            .collect::<Vec<_>>(),
        vec!["let", "value", "=", "1", ""]
    );
    assert_eq!(
        lexed
            .trivia
            .iter()
            .map(|comment| comment.text.as_str())
            .collect::<Vec<_>>(),
        vec!["// leading", "// trailing", "// after"]
    );
    assert!(lexed.trivia.iter().all(|comment| !comment.is_block));
}

#[test]
fn a_line_comment_stops_before_the_newline() {
    let source = "// text\nnext";
    let lexed = lex_with_trivia(source);

    assert_eq!(lexed.trivia.len(), 1);
    assert_eq!(lexed.trivia[0].text, "// text");
    assert_eq!(
        &source[lexed.trivia[0].span.start..lexed.trivia[0].span.end],
        "// text"
    );
}

#[test]
fn records_block_comments_as_trivia_with_their_internal_breaks() {
    let source = "/* one\n   two */\nlet value = 1";
    let lexed = lex_with_trivia(source);

    assert!(lexed.errors.is_empty(), "unexpected lex errors");
    assert_eq!(lexed.trivia.len(), 1);
    assert_eq!(lexed.trivia[0].text, "/* one\n   two */");
    assert!(lexed.trivia[0].is_block);
    assert_eq!(lexed.tokens[0].text, "let");
}

#[test]
fn doc_comments_are_trivia_like_any_other_line_comment() {
    let source = "/// doc\n///\npub fn f() -> Int {\n    return 1\n}\n";
    let lexed = lex_with_trivia(source);

    assert!(lexed.errors.is_empty(), "unexpected lex errors");
    assert_eq!(
        lexed
            .trivia
            .iter()
            .map(|comment| comment.text.as_str())
            .collect::<Vec<_>>(),
        vec!["/// doc", "///"]
    );
    assert_eq!(lexed.tokens[0].text, "pub");
}

#[test]
fn an_unterminated_block_comment_is_recorded_and_reported() {
    let source = "/* open\nlet value = 1";
    let (tokens, errors) = lex(source);
    let lexed = lex_with_trivia(source);

    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].message, "unterminated block comment");
    assert_eq!(lexed.trivia.len(), 1);
    assert_eq!(lexed.trivia[0].text, "/* open\nlet value = 1");
    assert!(lexed.trivia[0].is_block);
    assert_eq!(tokens.last().map(|token| token.kind), Some(TokenKind::Eof));
}

#[test]
fn a_comment_holding_string_syntax_is_not_lexed_as_a_string() {
    let source = "// a \"quote\" and a `tick`\nlet value = 1";
    let lexed = lex_with_trivia(source);

    assert!(lexed.errors.is_empty(), "unexpected lex errors");
    assert_eq!(lexed.trivia.len(), 1);
    assert_eq!(lexed.trivia[0].text, "// a \"quote\" and a `tick`");
    assert_eq!(
        lexed
            .tokens
            .iter()
            .map(|token| token.text.as_str())
            .collect::<Vec<_>>(),
        vec!["let", "value", "=", "1", ""]
    );
}

#[test]
fn lex_with_trivia_keeps_the_token_stream_lex_returns() {
    let source = "package demo\n\n// between\n\nuse std.option.Option as Option\n";
    let (tokens, errors) = lex(source);
    let lexed = lex_with_trivia(source);

    assert_eq!(lexed.tokens, tokens);
    assert_eq!(lexed.errors, errors);
    assert_eq!(lexed.trivia.len(), 1);
}

fn lexed_string(source: &str) -> String {
    let (tokens, errors) = lex(source);
    assert!(errors.is_empty(), "unexpected lex errors: {errors:?}");
    let token = tokens
        .iter()
        .find(|token| token.kind == TokenKind::String)
        .expect("expected a string token");
    token.text.clone()
}

#[test]
fn decodes_c_style_string_escapes() {
    assert_eq!(lexed_string(r#""a\nb""#), "a\nb");
    assert_eq!(lexed_string(r#""tab\there""#), "tab\there");
    assert_eq!(lexed_string(r#""\r\0""#), "\r\0");
    assert_eq!(lexed_string(r#""back\\slash""#), "back\\slash");
    assert_eq!(lexed_string(r#""a\"b""#), "a\"b");
}

#[test]
fn decodes_two_digit_hex_escapes_in_the_ascii_range() {
    assert_eq!(lexed_string(r#""\x41\x0A""#), "A\n");
    assert_eq!(lexed_string(r#""\x00""#), "\0");
}

#[test]
fn decodes_escapes_behind_a_format_string_prefix() {
    let (tokens, errors) = lex(r#"f"a\nb""#);

    assert!(errors.is_empty(), "unexpected lex errors: {errors:?}");
    assert_eq!(tokens[0].kind, TokenKind::FormatString);
    assert_eq!(tokens[0].text, "a\nb");
}

#[test]
fn escape_free_literals_keep_their_exact_source_bytes() {
    assert_eq!(lexed_string(r#""hello""#), "hello");
    assert_eq!(lexed_string(r#""héllo 你好""#), "héllo 你好");
    assert_eq!(
        lexed_string(r#""plain text, no escapes""#),
        "plain text, no escapes"
    );
}

#[test]
fn reports_an_unknown_escape_with_its_exact_span() {
    let (_, errors) = lex(r#""a\qb""#);

    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].message, "unknown escape sequence `\\q`");
    assert_eq!(errors[0].span.start, 2);
    assert_eq!(errors[0].span.end, 4);
}

#[test]
fn reports_an_incomplete_hex_escape_with_its_exact_span() {
    let (_, errors) = lex(r#""\x1""#);

    assert_eq!(errors.len(), 1);
    assert_eq!(
        errors[0].message,
        "incomplete `\\x` escape: expected two hexadecimal digits"
    );
    assert_eq!(errors[0].span.start, 1);
    assert_eq!(errors[0].span.end, 4);
}

#[test]
fn reports_a_hex_escape_above_ascii_as_out_of_range() {
    let (_, errors) = lex(r#""\x80""#);

    assert_eq!(errors.len(), 1);
    assert_eq!(
        errors[0].message,
        "`\\x80` is out of range: string literals are UTF-8 text, so `\\xNN` must be in \
         `0x00..=0x7F`"
    );
    assert_eq!(errors[0].span.start, 1);
    assert_eq!(errors[0].span.end, 5);
}

#[test]
fn reports_a_trailing_backslash_as_an_unterminated_literal() {
    let (_, errors) = lex("\"abc\\");

    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].message, "unterminated string literal");
    assert_eq!(errors[0].span.start, 0);
    assert_eq!(errors[0].span.end, 5);
}
