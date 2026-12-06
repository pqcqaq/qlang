//! Source formatting: [`format_source`] reprints a program in canonical style.
//!
//! The formatter walks the AST and writes one canonical layout per construct, so that
//! formatting an already formatted file is a no-op. Comments are not in the AST, so
//! they are read from the lexer's trivia channel and replayed by source offset;
//! their text is copied through unchanged.

mod entry;
mod exprs;
mod items;
mod stmts;
mod text;
mod trivia;
mod types;

pub use entry::{format_module, format_source};

/// Canonical source text for a single expression.
///
/// The formatter normally walks a whole file and replays the source's comments
/// as it goes. An interface artifact instead embeds one expression at a time (a
/// parameter or field default value), so it needs that expression alone: no
/// surrounding program and no trivia.
pub fn format_expr_text(expr: &ql_ast::Expr) -> String {
    let mut trivia = trivia::Trivia::new(&[], "");
    let mut out = String::new();
    exprs::format_expr(expr, 0, &mut trivia, &mut out);
    out
}

#[cfg(test)]
#[path = "comments_tests.rs"]
mod comments_tests;
#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
