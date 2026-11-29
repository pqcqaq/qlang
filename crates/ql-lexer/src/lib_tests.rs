use super::{TokenKind, is_valid_identifier, lex};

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
