//! Tokenization of Qlang source text.
//!
//! The crate exposes two entry points: [`lex`], which returns a flat token
//! stream, and [`lex_with_trivia`], which additionally reports the comments the
//! stream omits so that a formatter can reprint them.
//! Keywords are recognised here; everything else is a `TokenKind::Ident` and the
//! parser decides what it means.

mod lexer;
mod token;

pub use lexer::{lex, lex_with_trivia};
pub use token::{Comment, LexError, LexOutput, Token, TokenKind, is_keyword, is_valid_identifier};

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
