use ql_lexer::is_keyword as lexer_is_keyword;

pub(crate) fn needs_identifier_escape(name: &str) -> bool {
    lexer_is_keyword(name)
        || name.is_empty()
        || !name.chars().next().is_some_and(is_ident_start)
        || !name.chars().all(is_ident_continue)
}

fn is_ident_start(ch: char) -> bool {
    ch == '_' || ch.is_alphabetic()
}

fn is_ident_continue(ch: char) -> bool {
    ch == '_' || ch.is_alphanumeric()
}

/// Reprints the decoded body of a string literal so that lexing the result
/// produces exactly the same bytes again.
///
/// Control characters and the two characters a literal cannot carry raw are
/// written as the escapes the lexer accepts; everything else, including
/// non-ASCII text, is kept as-is so escape-free literals stay byte-identical.
pub(crate) fn write_string_literal_body(value: &str, out: &mut String) {
    for ch in value.chars() {
        match ch {
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\0' => out.push_str("\\0"),
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            ch if ch.is_ascii_control() => {
                use std::fmt::Write as _;
                let _ = write!(out, "\\x{:02X}", u32::from(ch));
            }
            ch => out.push(ch),
        }
    }
}

pub(crate) fn write_indent(indent: usize, out: &mut String) {
    for _ in 0..indent {
        out.push_str("    ");
    }
}
