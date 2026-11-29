//! Tokenization of Qlang source text.
//!
//! The crate exposes one entry point, [`lex`], which returns a flat token stream.
//! Keywords are recognised here; everything else is a `TokenKind::Ident` and the
//! parser decides what it means.

mod lexer;
mod token;

pub use lexer::lex;
pub use token::{LexError, Token, TokenKind, is_keyword, is_valid_identifier};

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
