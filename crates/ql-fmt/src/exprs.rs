use ql_ast::{BinaryOp, CallArg, Expr, ExprKind, MatchArm, Path, StructLiteralField};

use crate::stmts::{format_block, format_pattern};
use crate::text::{needs_identifier_escape, write_indent, write_string_literal_body};
use crate::trivia::Trivia;
use crate::types::format_type;

pub(crate) fn format_expr(expr: &Expr, indent: usize, trivia: &mut Trivia, out: &mut String) {
    match &expr.kind {
        ExprKind::Name(name) => {
            if name == "self" {
                out.push_str("self");
            } else {
                format_ident(name, out);
            }
        }
        ExprKind::Integer(value) => out.push_str(value),
        ExprKind::String { value, is_format } => {
            if *is_format {
                out.push('f');
            }
            out.push('"');
            write_string_literal_body(value, out);
            out.push('"');
        }
        ExprKind::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
        ExprKind::NoneLiteral => out.push_str("none"),
        ExprKind::Tuple(items) => {
            out.push('(');
            for (idx, item) in items.iter().enumerate() {
                if idx > 0 {
                    out.push_str(", ");
                }
                format_expr(item, indent, trivia, out);
            }
            if items.len() == 1 {
                out.push(',');
            }
            out.push(')');
        }
        ExprKind::Array(items) => {
            out.push('[');
            for (idx, item) in items.iter().enumerate() {
                if idx > 0 {
                    out.push_str(", ");
                }
                format_expr(item, indent, trivia, out);
            }
            out.push(']');
        }
        ExprKind::RepeatArray { value, len, .. } => {
            out.push('[');
            format_expr(value, indent, trivia, out);
            out.push_str("; ");
            out.push_str(len);
            out.push(']');
        }
        ExprKind::Block(block) => format_block(block, indent, trivia, out),
        ExprKind::Go(call) => {
            out.push_str("go ");
            format_expr(call, indent, trivia, out);
        }
        ExprKind::Scope(block) => {
            out.push_str("scope ");
            format_block(block, indent, trivia, out);
        }
        ExprKind::Unsafe(block) => {
            out.push_str("unsafe ");
            format_block(block, indent, trivia, out);
        }
        ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => {
            out.push_str("if ");
            format_head_expr(condition, indent, trivia, out);
            out.push(' ');
            format_block(then_branch, indent, trivia, out);
            if let Some(else_branch) = else_branch {
                out.push_str(" else ");
                format_expr(else_branch, indent, trivia, out);
            }
        }
        ExprKind::Match { value, arms } => format_match_expr(value, arms, indent, trivia, out),
        ExprKind::Closure {
            is_move,
            params,
            body,
        } => {
            if *is_move {
                out.push_str("move ");
            }
            out.push('(');
            for (idx, param) in params.iter().enumerate() {
                if idx > 0 {
                    out.push_str(", ");
                }
                format_ident(&param.name, out);
                // A closure parameter may carry a type annotation; it is part of
                // the program, so it has to be printed back.
                if let Some(ty) = &param.ty {
                    out.push_str(": ");
                    format_type(ty, out);
                }
            }
            out.push_str(") => ");
            format_expr(body, indent, trivia, out);
        }
        ExprKind::Call { callee, args } => {
            let callee_parens = postfix_operand_needs_parens(&callee.kind);
            if callee_parens {
                out.push('(');
            }
            format_expr(callee, indent, trivia, out);
            if callee_parens {
                out.push(')');
            }
            out.push('(');
            for (idx, arg) in args.iter().enumerate() {
                if idx > 0 {
                    out.push_str(", ");
                }
                match arg {
                    CallArg::Positional(expr) => format_expr(expr, indent, trivia, out),
                    CallArg::Named { name, value, .. } => {
                        format_ident(name, out);
                        out.push_str(": ");
                        format_expr(value, indent, trivia, out);
                    }
                }
            }
            out.push(')');
        }
        ExprKind::Member { object, field, .. } => {
            let object_parens = postfix_operand_needs_parens(&object.kind);
            if object_parens {
                out.push('(');
            }
            format_expr(object, indent, trivia, out);
            if object_parens {
                out.push(')');
            }
            out.push('.');
            format_ident(field, out);
        }
        ExprKind::Bracket { target, items } => {
            let target_parens = postfix_operand_needs_parens(&target.kind);
            if target_parens {
                out.push('(');
            }
            format_expr(target, indent, trivia, out);
            if target_parens {
                out.push(')');
            }
            out.push('[');
            for (idx, item) in items.iter().enumerate() {
                if idx > 0 {
                    out.push_str(", ");
                }
                format_expr(item, indent, trivia, out);
            }
            out.push(']');
        }
        ExprKind::StructLiteral { path, fields } => {
            format_path(path, out);
            out.push_str(" { ");
            for (idx, field) in fields.iter().enumerate() {
                if idx > 0 {
                    out.push_str(", ");
                }
                format_struct_literal_field(field, indent, trivia, out);
            }
            out.push_str(" }");
        }
        ExprKind::Binary { left, op, right } => {
            // The AST keeps no parentheses, so the ones the grammar needs have to
            // be put back: `(a - b) * c` and `a - b * c` are different
            // trees, and only the tree is stored.
            let left_parens = binary_operand_needs_parens(left, *op, false);
            if left_parens {
                out.push('(');
            }
            format_expr(left, indent, trivia, out);
            if left_parens {
                out.push(')');
            }
            out.push(' ');
            out.push_str(match op {
                BinaryOp::Assign => "=",
                BinaryOp::OrOr => "||",
                BinaryOp::AndAnd => "&&",
                BinaryOp::BitOr => "|",
                BinaryOp::BitXor => "^",
                BinaryOp::BitAnd => "&",
                BinaryOp::Shl => "<<",
                BinaryOp::Shr => ">>",
                BinaryOp::Add => "+",
                BinaryOp::Sub => "-",
                BinaryOp::Mul => "*",
                BinaryOp::Div => "/",
                BinaryOp::Rem => "%",
                BinaryOp::EqEq => "==",
                BinaryOp::BangEq => "!=",
                BinaryOp::Gt => ">",
                BinaryOp::GtEq => ">=",
                BinaryOp::Lt => "<",
                BinaryOp::LtEq => "<=",
            });
            out.push(' ');
            let right_parens = binary_operand_needs_parens(right, *op, true);
            if right_parens {
                out.push('(');
            }
            format_expr(right, indent, trivia, out);
            if right_parens {
                out.push(')');
            }
        }
        ExprKind::Unary { op, expr } => {
            out.push_str(match op {
                ql_ast::UnaryOp::Not => "!",
                ql_ast::UnaryOp::BitNot => "~",
                ql_ast::UnaryOp::Neg => "-",
                ql_ast::UnaryOp::Await => "await ",
                ql_ast::UnaryOp::Spawn => "spawn ",
                ql_ast::UnaryOp::Deref => "*",
                ql_ast::UnaryOp::AddressOf => "&",
            });
            // A prefix operator takes only the postfix expression after it, so an
            // operand that is a whole binary expression, `if`, `match`, closure
            // or block has to be parenthesized: `-(a + b)` is not `-a + b`.
            let parenthesize = unary_operand_needs_parens(*op, &expr.kind);
            if parenthesize {
                out.push('(');
            }
            format_expr(expr, indent, trivia, out);
            if parenthesize {
                out.push(')');
            }
        }
        ExprKind::Cast { expr, ty } => {
            // `as` binds tighter than every prefix operator and looser than none
            // of them, so a cast of anything but a postfix expression has to
            // keep its parentheses: `&value as T` is `&(value as T)`, not
            // `(&value) as T`.
            let parenthesize = cast_operand_needs_parens(&expr.kind);
            if parenthesize {
                out.push('(');
            }
            format_expr(expr, indent, trivia, out);
            if parenthesize {
                out.push(')');
            }
            out.push_str(" as ");
            format_type(ty, out);
        }
        ExprKind::Question(expr) => {
            let operand_parens = postfix_operand_needs_parens(&expr.kind);
            if operand_parens {
                out.push('(');
            }
            format_expr(expr, indent, trivia, out);
            if operand_parens {
                out.push(')');
            }
            out.push('?');
        }
        ExprKind::SizeOf { ty, is_align } => {
            out.push_str(if *is_align { "alignof" } else { "sizeof" });
            out.push('(');
            format_type(ty, out);
            out.push(')');
        }
    }
}

/// Whether a prefix operator's operand has to be parenthesized when reprinted.
///
/// A prefix operator is applied to the postfix expression after it, so an
/// operand that is a whole binary expression, `if`, `match`, closure or block
/// subtypes the operator (`-(a + b)` is not `-a + b`).
pub(crate) fn unary_operand_needs_parens(op: ql_ast::UnaryOp, kind: &ExprKind) -> bool {
    // A prefix operator is printed flush against its operand, so `&` followed
    // by another `&` would lex as the single `&&` operator and `&&x` would no
    // longer parse. Parenthesizing the inner address-of keeps the two tokens
    // apart without changing the tree.
    if matches!(op, ql_ast::UnaryOp::AddressOf)
        && matches!(
            kind,
            ExprKind::Unary {
                op: ql_ast::UnaryOp::AddressOf,
                ..
            }
        )
    {
        return true;
    }

    matches!(
        kind,
        ExprKind::Binary { .. }
            | ExprKind::If { .. }
            | ExprKind::Match { .. }
            | ExprKind::Closure { .. }
            | ExprKind::Block(_)
            | ExprKind::Unsafe(_)
    )
}

/// Prints an expression that sits in a *head position*: the condition of an
/// `if` or `while`, the iterable of a `for`, and the value of a `match`.
///
/// Those operands are parsed in the parser's `HeadProjected` mode, where a
/// struct literal `Name { ... }` is only kept when a `.` or `[` follows it -
/// otherwise it is retracted (the braces are read as the following block
/// instead). Reprinting `if (Pair { left: 1 })` as `if Pair { left: 1 }` would
/// therefore re-parse as `if Pair` with a block `{ left: 1 }`, so any struct
/// literal the parser would retract makes the whole operand parenthesized:
/// inside parentheses the parser is back in ordinary expression mode and keeps
/// every struct literal.
pub(crate) fn format_head_expr(expr: &Expr, indent: usize, trivia: &mut Trivia, out: &mut String) {
    let parenthesize = head_expr_needs_parens(expr);
    if parenthesize {
        out.push('(');
    }
    format_expr(expr, indent, trivia, out);
    if parenthesize {
        out.push(')');
    }
}

fn head_expr_needs_parens(expr: &Expr) -> bool {
    head_expr_needs_parens_at(expr, false)
}

/// `rescued` says a `.` or `[` is printed right after this expression, which is
/// exactly what keeps a struct literal alive in head-projecting parse mode.
fn head_expr_needs_parens_at(expr: &Expr, rescued: bool) -> bool {
    match &expr.kind {
        ExprKind::StructLiteral { .. } => !rescued,
        ExprKind::Member { object, .. } => {
            !postfix_operand_needs_parens(&object.kind) && head_expr_needs_parens_at(object, true)
        }
        ExprKind::Bracket { target, .. } => {
            !postfix_operand_needs_parens(&target.kind) && head_expr_needs_parens_at(target, true)
        }
        ExprKind::Question(inner) => {
            !postfix_operand_needs_parens(&inner.kind) && head_expr_needs_parens_at(inner, false)
        }
        ExprKind::Call { callee, .. } => {
            !postfix_operand_needs_parens(&callee.kind) && head_expr_needs_parens_at(callee, false)
        }
        ExprKind::Cast { expr, .. } => {
            !cast_operand_needs_parens(&expr.kind) && head_expr_needs_parens_at(expr, false)
        }
        ExprKind::Unary { op, expr } => {
            !unary_operand_needs_parens(*op, &expr.kind) && head_expr_needs_parens_at(expr, false)
        }
        ExprKind::Binary { left, op, right } => {
            (!binary_operand_needs_parens(left, *op, false)
                && head_expr_needs_parens_at(left, false))
                || (!binary_operand_needs_parens(right, *op, true)
                    && head_expr_needs_parens_at(right, false))
        }
        ExprKind::Go(operand) => head_expr_needs_parens_at(operand, false),
        // Everything else either starts with a token that cannot begin a struct
        // literal (`(`, `[`, a literal, `sizeof`, `unsafe`, `scope`) or is
        // parsed by its own rule that already puts struct literals back in
        // ordinary expression mode (blocks, `if`, `match`, closures).
        _ => false,
    }
}

/// Whether a cast's operand has to be parenthesized when reprinted.
///
/// The AST keeps no parentheses, so the formatter has to put back the ones the
/// grammar needs. `as` is parsed at postfix level, which binds tighter than
/// every prefix operator (`-x as T` is `-(x as T)`) and tighter than every
/// binary operator (`a + b as T` is `a + (b as T)`), so an operand that is
/// one of those subtypes the cast rather than the whole expression.
pub(crate) fn cast_operand_needs_parens(kind: &ExprKind) -> bool {
    matches!(
        kind,
        ExprKind::Unary { .. }
            | ExprKind::Binary { .. }
            | ExprKind::If { .. }
            | ExprKind::Match { .. }
            | ExprKind::Closure { .. }
            | ExprKind::Block(_)
            | ExprKind::Unsafe(_)
    )
}

/// Whether a postfix operator's operand (the base of `.field`, `[index]`,
/// `(args)` or `?`) has to be parenthesized when reprinted.
///
/// The AST keeps no parentheses, so the formatter has to put back the ones the
/// grammar needs. Postfix operators extend the preceding *primary* expression
/// and therefore bind tighter than every prefix operator: in `*work.field` the
/// `*` takes the whole member access, so a dereference used as a member base
/// must keep its parentheses (`(*work).field`), otherwise the printed text
/// re-parses to a different tree with a different meaning. The same holds for
/// every other form the grammar does not accept as a postfix base: prefix
/// operators, casts, `if`, `match`, closures, `unsafe`, `go` and `scope`.
pub(crate) fn postfix_operand_needs_parens(kind: &ExprKind) -> bool {
    !matches!(
        kind,
        ExprKind::Name(_)
            | ExprKind::Integer(_)
            | ExprKind::String { .. }
            | ExprKind::Bool(_)
            | ExprKind::NoneLiteral
            | ExprKind::Tuple(_)
            | ExprKind::Array(_)
            | ExprKind::RepeatArray { .. }
            | ExprKind::Block(_)
            | ExprKind::StructLiteral { .. }
            | ExprKind::SizeOf { .. }
            | ExprKind::Call { .. }
            | ExprKind::Member { .. }
            | ExprKind::Bracket { .. }
            | ExprKind::Question(_)
    )
}

/// The precedence the parser gives a binary operator (higher binds tighter).
fn binary_precedence(op: BinaryOp) -> u8 {
    match op {
        BinaryOp::Assign => 1,
        BinaryOp::OrOr => 2,
        BinaryOp::AndAnd => 3,
        BinaryOp::EqEq | BinaryOp::BangEq => 4,
        BinaryOp::Gt | BinaryOp::GtEq | BinaryOp::Lt | BinaryOp::LtEq => 5,
        BinaryOp::BitOr => 6,
        BinaryOp::BitXor => 7,
        BinaryOp::BitAnd => 8,
        BinaryOp::Shl | BinaryOp::Shr => 9,
        BinaryOp::Add | BinaryOp::Sub => 10,
        BinaryOp::Mul | BinaryOp::Div | BinaryOp::Rem => 11,
    }
}

/// Whether a binary operand has to be parenthesized when reprinted.
///
/// `left` says which side of `op` the operand sits on. A tighter operand needs
/// nothing; a looser one needs parentheses, and so does an equal one on the
/// side associativity does not already pick up: `a - (b - c)` is not
/// `a - b - c`.
pub(crate) fn binary_operand_needs_parens(operand: &Expr, op: BinaryOp, is_right: bool) -> bool {
    let Some(operand_op) = operand_binary_op(&operand.kind) else {
        // Not a binary operator: an `if`/`match`/closure/block takes the whole
        // expression at statement level, so as an operand it needs parentheses on
        // either side. Comparisons never take one, either.
        return matches!(
            operand.kind,
            ExprKind::If { .. }
                | ExprKind::Match { .. }
                | ExprKind::Closure { .. }
                | ExprKind::Block(_)
                | ExprKind::Unsafe(_)
        );
    };

    let operand_precedence = binary_precedence(operand_op);
    let parent_precedence = binary_precedence(op);

    if operand_precedence < parent_precedence {
        return true;
    }
    if operand_precedence > parent_precedence {
        return false;
    }
    // Equal precedence: the parser's associativity decides. Only assignment is
    // right assoc, so for everything else an equal operand on the right keeps
    // its parentheses and one on the left does not.
    let right_assoc = op == BinaryOp::Assign;
    if right_assoc { !is_right } else { is_right }
}

fn operand_binary_op(kind: &ExprKind) -> Option<BinaryOp> {
    match kind {
        ExprKind::Binary { op, .. } => Some(*op),
        _ => None,
    }
}

fn format_match_expr(
    value: &Expr,
    arms: &[MatchArm],
    indent: usize,
    trivia: &mut Trivia,
    out: &mut String,
) {
    out.push_str("match ");
    format_head_expr(value, indent, trivia, out);
    out.push_str(" {\n");
    for arm in arms {
        trivia.emit_before(arm.pattern.span.start, indent + 1, out);
        write_indent(indent + 1, out);
        format_pattern(&arm.pattern, out);
        if let Some(guard) = &arm.guard {
            out.push_str(" if ");
            format_expr(guard, indent + 1, trivia, out);
        }
        out.push_str(" => ");
        format_expr(&arm.body, indent + 1, trivia, out);
        out.push_str(",\n");
    }
    write_indent(indent, out);
    out.push('}');
}

fn format_struct_literal_field(
    field: &StructLiteralField,
    indent: usize,
    trivia: &mut Trivia,
    out: &mut String,
) {
    format_ident(&field.name, out);
    if let Some(value) = &field.value {
        out.push_str(": ");
        format_expr(value, indent, trivia, out);
    }
}

pub(crate) fn format_path(path: &Path, out: &mut String) {
    for (idx, segment) in path.segments.iter().enumerate() {
        if idx > 0 {
            out.push('.');
        }
        format_ident(segment, out);
    }
}

pub(crate) fn format_ident(name: &str, out: &mut String) {
    if needs_identifier_escape(name) {
        out.push('`');
        out.push_str(name);
        out.push('`');
    } else {
        out.push_str(name);
    }
}
