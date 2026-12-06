use ql_ast::{Block, Path, Pattern, PatternField, PatternKind, Stmt, StmtKind};

use crate::exprs::{format_expr, format_ident, format_path};
use crate::text::{write_indent, write_string_literal_body};
use crate::trivia::Trivia;
use crate::types::format_type;

pub(crate) fn format_block(block: &Block, indent: usize, trivia: &mut Trivia, out: &mut String) {
    out.push_str("{\n");
    for stmt in &block.statements {
        trivia.emit_before(stmt.span.start, indent + 1, out);
        format_stmt(stmt, indent + 1, trivia, out);
        out.push('\n');
    }
    if let Some(tail) = &block.tail {
        trivia.emit_before(tail.span.start, indent + 1, out);
        write_indent(indent + 1, out);
        format_expr(tail, indent + 1, trivia, out);
        out.push('\n');
    }
    // Comments between the last statement and the closing brace belong to the block.
    trivia.emit_before(closing_brace_offset(block), indent + 1, out);
    write_indent(indent, out);
    out.push('}');
}

/// Byte offset of a block's closing `}`, i.e. one before the span's end.
fn closing_brace_offset(block: &Block) -> usize {
    block.span.end.saturating_sub(1)
}

fn format_stmt(stmt: &Stmt, indent: usize, trivia: &mut Trivia, out: &mut String) {
    write_indent(indent, out);
    match &stmt.kind {
        StmtKind::Let {
            mutable,
            pattern,
            ty,
            value,
        } => {
            out.push_str(if *mutable { "var " } else { "let " });
            format_pattern(pattern, out);
            if let Some(ty) = ty {
                out.push_str(": ");
                format_type(ty, out);
            }
            out.push_str(" = ");
            format_expr(value, indent, trivia, out);
        }
        StmtKind::Return(value) => {
            out.push_str("return");
            if let Some(value) = value {
                out.push(' ');
                format_expr(value, indent, trivia, out);
            }
        }
        StmtKind::Defer(expr) => {
            out.push_str("defer ");
            format_expr(expr, indent, trivia, out);
        }
        StmtKind::Break => out.push_str("break"),
        StmtKind::Continue => out.push_str("continue"),
        StmtKind::While { condition, body } => {
            out.push_str("while ");
            format_expr(condition, indent, trivia, out);
            out.push(' ');
            format_block(body, indent, trivia, out);
        }
        StmtKind::Loop { body } => {
            out.push_str("loop ");
            format_block(body, indent, trivia, out);
        }
        StmtKind::For {
            is_await,
            pattern,
            iterable,
            body,
        } => {
            out.push_str("for ");
            if *is_await {
                out.push_str("await ");
            }
            format_pattern(pattern, out);
            out.push_str(" in ");
            format_expr(iterable, indent, trivia, out);
            out.push(' ');
            format_block(body, indent, trivia, out);
        }
        StmtKind::Expr { expr, terminated } => {
            format_expr(expr, indent, trivia, out);
            if *terminated {
                out.push(';');
            }
        }
    }
}

pub(crate) fn format_pattern(pattern: &Pattern, out: &mut String) {
    match &pattern.kind {
        PatternKind::Name(name) => format_ident(name, out),
        PatternKind::Tuple(items) => {
            out.push('(');
            for (idx, item) in items.iter().enumerate() {
                if idx > 0 {
                    out.push_str(", ");
                }
                format_pattern(item, out);
            }
            out.push(')');
        }
        PatternKind::Array(items) => {
            out.push('[');
            for (idx, item) in items.iter().enumerate() {
                if idx > 0 {
                    out.push_str(", ");
                }
                format_pattern(item, out);
            }
            out.push(']');
        }
        PatternKind::Path(path) => format_path(path, out),
        PatternKind::TupleStruct { path, items } => {
            format_path(path, out);
            out.push('(');
            for (idx, item) in items.iter().enumerate() {
                if idx > 0 {
                    out.push_str(", ");
                }
                format_pattern(item, out);
            }
            out.push(')');
        }
        PatternKind::Struct {
            path,
            fields,
            has_rest,
        } => format_struct_pattern(path, fields, *has_rest, out),
        PatternKind::Integer(value) => out.push_str(value),
        PatternKind::String(value) => {
            out.push('"');
            write_string_literal_body(value, out);
            out.push('"');
        }
        PatternKind::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
        PatternKind::NoneLiteral => out.push_str("none"),
        PatternKind::Wildcard => out.push('_'),
    }
}

fn format_struct_pattern(path: &Path, fields: &[PatternField], has_rest: bool, out: &mut String) {
    format_path(path, out);
    out.push_str(" { ");
    for (idx, field) in fields.iter().enumerate() {
        if idx > 0 {
            out.push_str(", ");
        }
        format_ident(&field.name, out);
        if let Some(pattern) = &field.pattern {
            out.push_str(": ");
            format_pattern(pattern, out);
        }
    }
    if has_rest {
        if !fields.is_empty() {
            out.push_str(", ");
        }
        out.push_str("..");
    }
    out.push_str(" }");
}
