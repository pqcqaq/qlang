use ql_ast::{BinaryOp, CallArg, Expr, ExprKind, MatchArm, Path, StructLiteralField};

use crate::stmts::{format_block, format_pattern};
use crate::text::{needs_identifier_escape, write_indent};
use crate::types::format_type;

pub(crate) fn format_expr(expr: &Expr, indent: usize, out: &mut String) {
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
            out.push_str(value);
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
                format_expr(item, indent, out);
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
                format_expr(item, indent, out);
            }
            out.push(']');
        }
        ExprKind::RepeatArray { value, len, .. } => {
            out.push('[');
            format_expr(value, indent, out);
            out.push_str("; ");
            out.push_str(len);
            out.push(']');
        }
        ExprKind::Block(block) => format_block(block, indent, out),
        ExprKind::Unsafe(block) => {
            out.push_str("unsafe ");
            format_block(block, indent, out);
        }
        ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => {
            out.push_str("if ");
            format_expr(condition, indent, out);
            out.push(' ');
            format_block(then_branch, indent, out);
            if let Some(else_branch) = else_branch {
                out.push_str(" else ");
                format_expr(else_branch, indent, out);
            }
        }
        ExprKind::Match { value, arms } => format_match_expr(value, arms, indent, out),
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
                out.push_str(&param.name);
            }
            out.push_str(") => ");
            format_expr(body, indent, out);
        }
        ExprKind::Call { callee, args } => {
            format_expr(callee, indent, out);
            out.push('(');
            for (idx, arg) in args.iter().enumerate() {
                if idx > 0 {
                    out.push_str(", ");
                }
                match arg {
                    CallArg::Positional(expr) => format_expr(expr, indent, out),
                    CallArg::Named { name, value, .. } => {
                        format_ident(name, out);
                        out.push_str(": ");
                        format_expr(value, indent, out);
                    }
                }
            }
            out.push(')');
        }
        ExprKind::Member { object, field, .. } => {
            format_expr(object, indent, out);
            out.push('.');
            format_ident(field, out);
        }
        ExprKind::Bracket { target, items } => {
            format_expr(target, indent, out);
            out.push('[');
            for (idx, item) in items.iter().enumerate() {
                if idx > 0 {
                    out.push_str(", ");
                }
                format_expr(item, indent, out);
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
                format_struct_literal_field(field, indent, out);
            }
            out.push_str(" }");
        }
        ExprKind::Binary { left, op, right } => {
            format_expr(left, indent, out);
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
            format_expr(right, indent, out);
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
            format_expr(expr, indent, out);
        }
        ExprKind::Cast { expr, ty } => {
            format_expr(expr, indent, out);
            out.push_str(" as ");
            format_type(ty, out);
        }
        ExprKind::Question(expr) => {
            format_expr(expr, indent, out);
            out.push('?');
        }
    }
}

fn format_match_expr(value: &Expr, arms: &[MatchArm], indent: usize, out: &mut String) {
    out.push_str("match ");
    format_expr(value, indent, out);
    out.push_str(" {\n");
    for arm in arms {
        write_indent(indent + 1, out);
        format_pattern(&arm.pattern, out);
        if let Some(guard) = &arm.guard {
            out.push_str(" if ");
            format_expr(guard, indent + 1, out);
        }
        out.push_str(" => ");
        format_expr(&arm.body, indent + 1, out);
        out.push_str(",\n");
    }
    write_indent(indent, out);
    out.push('}');
}

fn format_struct_literal_field(field: &StructLiteralField, indent: usize, out: &mut String) {
    format_ident(&field.name, out);
    if let Some(value) = &field.value {
        out.push_str(": ");
        format_expr(value, indent, out);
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
