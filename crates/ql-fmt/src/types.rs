use ql_ast::{TypeExpr, TypeExprKind};

use crate::exprs::format_path;

pub(crate) fn format_type(ty: &TypeExpr, out: &mut String) {
    match &ty.kind {
        TypeExprKind::Pointer { is_const, inner } => {
            out.push('*');
            if *is_const {
                out.push_str("const ");
            } else {
                out.push_str("mut ");
            }
            format_type(inner, out);
        }
        TypeExprKind::Array { element, len } => {
            out.push('[');
            format_type(element, out);
            out.push_str("; ");
            out.push_str(len);
            out.push(']');
        }
        TypeExprKind::Named { path, args } => {
            format_path(path, out);
            if !args.is_empty() {
                out.push('[');
                for (idx, arg) in args.iter().enumerate() {
                    if idx > 0 {
                        out.push_str(", ");
                    }
                    format_type(arg, out);
                }
                out.push(']');
            }
        }
        TypeExprKind::Tuple(items) => {
            out.push('(');
            for (idx, item) in items.iter().enumerate() {
                if idx > 0 {
                    out.push_str(", ");
                }
                format_type(item, out);
            }
            if items.len() == 1 {
                out.push(',');
            }
            out.push(')');
        }
        TypeExprKind::Callable { params, ret } => {
            out.push('(');
            for (idx, param) in params.iter().enumerate() {
                if idx > 0 {
                    out.push_str(", ");
                }
                format_type(param, out);
            }
            out.push_str(") -> ");
            format_type(ret, out);
        }
    }
}
