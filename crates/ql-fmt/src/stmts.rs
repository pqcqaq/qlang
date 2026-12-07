use ql_ast::{Block, Expr, ExprKind, Path, Pattern, PatternField, PatternKind, Stmt, StmtKind};

use crate::exprs::{
    binary_operand_needs_parens, cast_operand_needs_parens, format_expr, format_head_expr,
    format_ident, format_path, postfix_operand_needs_parens,
};
use crate::text::{write_indent, write_string_literal_body};
use crate::trivia::Trivia;
use crate::types::format_type;

pub(crate) fn format_block(block: &Block, indent: usize, trivia: &mut Trivia, out: &mut String) {
    out.push_str("{\n");
    for (index, stmt) in block.statements.iter().enumerate() {
        trivia.emit_before(stmt.span.start, indent + 1, out);
        let next = block
            .statements
            .get(index + 1)
            .map(StmtBoundary::Statement)
            .or_else(|| block.tail.as_deref().map(StmtBoundary::Tail));
        format_stmt(stmt, indent + 1, trivia, out, next);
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

/// What follows a statement inside a block: the next statement or the block's
/// tail expression.
///
/// Statements that the AST does not record a trailing semicolon for (`let`,
/// `return`, `defer`) are printed without one, because the canonical style keeps
/// blocks semicolon-light. That is only safe when the next item starts with a
/// token the parser cannot read as the continuation of the expression just
/// printed: `let cell = pointer as *mut Int` followed by `*cell = 21` would
/// re-parse into a single statement, because `*` continues the cast. In that
/// case the formatter has to print the semicolon that the source needed to split
/// the two statements, even though the AST does not remember it.
enum StmtBoundary<'a> {
    Statement(&'a Stmt),
    Tail(&'a Expr),
}

impl StmtBoundary<'_> {
    fn continues_expression(&self) -> bool {
        match self {
            StmtBoundary::Statement(stmt) => match &stmt.kind {
                StmtKind::Expr { expr, .. } => expr_starts_with_continuation(expr),
                _ => false,
            },
            StmtBoundary::Tail(expr) => expr_starts_with_continuation(expr),
        }
    }
}

/// Whether the first token printed for `expr` could be read as the continuation
/// of the expression before it (a binary operator, a postfix operator, or an
/// opening bracket the parser takes as a call/index/struct-literal).
fn expr_starts_with_continuation(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Tuple(_)
        | ExprKind::Array(_)
        | ExprKind::RepeatArray { .. }
        | ExprKind::Block(_)
        | ExprKind::Closure { .. }
        | ExprKind::Unary { .. } => true,
        ExprKind::Cast { expr, .. } => {
            cast_operand_needs_parens(&expr.kind) || expr_starts_with_continuation(expr)
        }
        ExprKind::Question(expr) => {
            postfix_operand_needs_parens(&expr.kind) || expr_starts_with_continuation(expr)
        }
        ExprKind::Call { callee, .. } => {
            postfix_operand_needs_parens(&callee.kind) || expr_starts_with_continuation(callee)
        }
        ExprKind::Member { object, .. } => {
            postfix_operand_needs_parens(&object.kind) || expr_starts_with_continuation(object)
        }
        ExprKind::Bracket { target, .. } => {
            postfix_operand_needs_parens(&target.kind) || expr_starts_with_continuation(target)
        }
        ExprKind::Binary { left, op, .. } => {
            binary_operand_needs_parens(left, *op, false) || expr_starts_with_continuation(left)
        }
        ExprKind::Name(_)
        | ExprKind::Integer(_)
        | ExprKind::String { .. }
        | ExprKind::Bool(_)
        | ExprKind::NoneLiteral
        | ExprKind::StructLiteral { .. }
        | ExprKind::SizeOf { .. }
        | ExprKind::Go(_)
        | ExprKind::Scope(_)
        | ExprKind::Unsafe(_)
        | ExprKind::If { .. }
        | ExprKind::Match { .. } => false,
    }
}

fn write_terminator_if_needed(next: Option<StmtBoundary<'_>>, out: &mut String) {
    if matches!(next, Some(boundary) if boundary.continues_expression()) {
        out.push(';');
    }
}

fn format_stmt(
    stmt: &Stmt,
    indent: usize,
    trivia: &mut Trivia,
    out: &mut String,
    next: Option<StmtBoundary<'_>>,
) {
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
            write_terminator_if_needed(next, out);
        }
        StmtKind::Return(value) => {
            out.push_str("return");
            if let Some(value) = value {
                out.push(' ');
                format_expr(value, indent, trivia, out);
            }
            write_terminator_if_needed(next, out);
        }
        StmtKind::Defer(expr) => {
            out.push_str("defer ");
            format_expr(expr, indent, trivia, out);
            write_terminator_if_needed(next, out);
        }
        StmtKind::Break => out.push_str("break"),
        StmtKind::Continue => out.push_str("continue"),
        StmtKind::While { condition, body } => {
            out.push_str("while ");
            format_head_expr(condition, indent, trivia, out);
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
            format_head_expr(iterable, indent, trivia, out);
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
        PatternKind::Or(alternatives) => {
            for (idx, alternative) in alternatives.iter().enumerate() {
                if idx > 0 {
                    out.push_str(" | ");
                }
                format_pattern(alternative, out);
            }
        }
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
        PatternKind::Range { start, end } => {
            if let Some(start) = start {
                out.push_str(start);
            }
            out.push_str("..");
            if let Some(end) = end {
                out.push_str(end);
            }
        }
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
