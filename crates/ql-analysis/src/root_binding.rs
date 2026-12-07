//! Resolving value root bindings and rendering dependency type expressions.

use ql_diagnostics::Diagnostic;
use ql_diagnostics::Label;
use ql_parser::ParseError;

use crate::binding::{
    dependency_function_iterable_element_binding_for_local_name,
    dependency_function_question_iterable_element_binding_for_local_name,
    dependency_function_question_return_binding_for_local_name,
    dependency_function_return_binding_for_local_name, dependency_global_binding_for_local_name,
    dependency_global_iterable_element_binding_for_local_name,
    dependency_global_question_binding_for_local_name,
    dependency_global_question_iterable_element_binding_for_local_name,
    dependency_struct_binding_for_bracket_expr,
};
use crate::completion_sites::{
    dependency_indexed_iterable_target_contains, dependency_struct_field_completion_span_contains,
};
use crate::occurrences::dependency_value_root_binding_for_path;
use crate::types::{DependencyStructBinding, PackageAnalysis};
pub(crate) fn dependency_value_root_binding_in_module(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    offset: usize,
) -> Option<DependencyStructBinding> {
    module
        .items
        .iter()
        .find_map(|item| dependency_value_root_binding_in_item(package, module, item, offset))
}

fn dependency_value_root_binding_in_item(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    item: &ql_ast::Item,
    offset: usize,
) -> Option<DependencyStructBinding> {
    match &item.kind {
        ql_ast::ItemKind::Function(function) => function
            .body
            .as_ref()
            .and_then(|body| dependency_value_root_binding_in_block(package, module, body, offset)),
        ql_ast::ItemKind::Const(global) | ql_ast::ItemKind::Static(global) => {
            dependency_value_root_binding_in_expr(package, module, &global.value, offset)
        }
        ql_ast::ItemKind::Impl(impl_block) => impl_block.methods.iter().find_map(|method| {
            method.body.as_ref().and_then(|body| {
                dependency_value_root_binding_in_block(package, module, body, offset)
            })
        }),
        ql_ast::ItemKind::Extend(extend_block) => extend_block.methods.iter().find_map(|method| {
            method.body.as_ref().and_then(|body| {
                dependency_value_root_binding_in_block(package, module, body, offset)
            })
        }),
        _ => None,
    }
}

fn dependency_value_root_binding_in_block(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    block: &ql_ast::Block,
    offset: usize,
) -> Option<DependencyStructBinding> {
    block
        .statements
        .iter()
        .find_map(|stmt| dependency_value_root_binding_in_stmt(package, module, stmt, offset))
        .or_else(|| {
            block.tail.as_ref().and_then(|expr| {
                dependency_value_root_binding_in_expr(package, module, expr, offset)
            })
        })
}

fn dependency_value_root_binding_in_stmt(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    stmt: &ql_ast::Stmt,
    offset: usize,
) -> Option<DependencyStructBinding> {
    match &stmt.kind {
        ql_ast::StmtKind::Let { value, .. }
        | ql_ast::StmtKind::Expr { expr: value, .. }
        | ql_ast::StmtKind::Defer(value)
        | ql_ast::StmtKind::Return(Some(value)) => {
            dependency_value_root_binding_in_expr(package, module, value, offset)
        }
        ql_ast::StmtKind::While { condition, body } => {
            dependency_value_root_binding_in_expr(package, module, condition, offset)
                .or_else(|| dependency_value_root_binding_in_block(package, module, body, offset))
        }
        ql_ast::StmtKind::Loop { body } => {
            dependency_value_root_binding_in_block(package, module, body, offset)
        }
        ql_ast::StmtKind::For { iterable, body, .. } => {
            dependency_value_root_iterable_binding_in_expr(package, module, iterable, offset)
                .or_else(|| {
                    dependency_value_root_binding_in_expr(package, module, iterable, offset)
                })
                .or_else(|| dependency_value_root_binding_in_block(package, module, body, offset))
        }
        ql_ast::StmtKind::Return(None) | ql_ast::StmtKind::Break | ql_ast::StmtKind::Continue => {
            None
        }
    }
}

fn dependency_value_root_iterable_binding_in_expr(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    expr: &ql_ast::Expr,
    offset: usize,
) -> Option<DependencyStructBinding> {
    match &expr.kind {
        // `go`/`scope` 自 S1.5 起是普通可达表达式（typeck 正常 lowering），
        // 早期 S1 把它们当“暂不遍历”的 no-op 会让并发体里的依赖根绑定解析不到。
        ql_ast::ExprKind::Go(call) => {
            dependency_value_root_iterable_binding_in_expr(package, module, call, offset)
        }
        ql_ast::ExprKind::Scope(block) => {
            dependency_value_root_iterable_binding_in_block(package, module, block, offset)
        }
        ql_ast::ExprKind::Name(name)
            if dependency_struct_field_completion_span_contains(expr.span, offset) =>
        {
            dependency_function_iterable_element_binding_for_local_name(package, module, name)
                .or_else(|| {
                    dependency_global_iterable_element_binding_for_local_name(package, module, name)
                })
        }
        ql_ast::ExprKind::Name(_) => None,
        ql_ast::ExprKind::Call { callee, args } => {
            if let ql_ast::ExprKind::Name(name) = &callee.kind
                && dependency_struct_field_completion_span_contains(callee.span, offset)
                && let Some(binding) = dependency_function_iterable_element_binding_for_local_name(
                    package, module, name,
                )
            {
                return Some(binding);
            }

            dependency_value_root_iterable_binding_in_expr(package, module, callee, offset).or_else(
                || {
                    args.iter().find_map(|arg| match arg {
                        ql_ast::CallArg::Positional(expr) => {
                            dependency_value_root_iterable_binding_in_expr(
                                package, module, expr, offset,
                            )
                        }
                        ql_ast::CallArg::Named { value, .. } => {
                            dependency_value_root_iterable_binding_in_expr(
                                package, module, value, offset,
                            )
                        }
                    })
                },
            )
        }
        ql_ast::ExprKind::Question(inner) => match &inner.kind {
            ql_ast::ExprKind::Name(name)
                if dependency_struct_field_completion_span_contains(inner.span, offset) =>
            {
                dependency_function_question_iterable_element_binding_for_local_name(
                    package, module, name,
                )
                .or_else(|| {
                    dependency_global_question_iterable_element_binding_for_local_name(
                        package, module, name,
                    )
                })
            }
            ql_ast::ExprKind::Call { callee, .. }
                if matches!(&callee.kind, ql_ast::ExprKind::Name(_))
                    && dependency_struct_field_completion_span_contains(callee.span, offset) =>
            {
                let ql_ast::ExprKind::Name(name) = &callee.kind else {
                    unreachable!()
                };
                dependency_function_question_iterable_element_binding_for_local_name(
                    package, module, name,
                )
                .or_else(|| {
                    dependency_global_question_iterable_element_binding_for_local_name(
                        package, module, name,
                    )
                })
            }
            _ => dependency_value_root_iterable_binding_in_expr(package, module, inner, offset),
        },
        ql_ast::ExprKind::Tuple(items) | ql_ast::ExprKind::Array(items) => {
            items.iter().find_map(|expr| {
                dependency_value_root_iterable_binding_in_expr(package, module, expr, offset)
            })
        }
        ql_ast::ExprKind::RepeatArray { value, .. } => {
            dependency_value_root_iterable_binding_in_expr(package, module, value, offset)
        }
        ql_ast::ExprKind::Cast { expr, .. } => {
            dependency_value_root_iterable_binding_in_expr(package, module, expr, offset)
        }
        ql_ast::ExprKind::Block(block) | ql_ast::ExprKind::Unsafe(block) => {
            dependency_value_root_iterable_binding_in_block(package, module, block, offset)
        }
        ql_ast::ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => dependency_value_root_iterable_binding_in_expr(package, module, condition, offset)
            .or_else(|| {
                dependency_value_root_iterable_binding_in_block(
                    package,
                    module,
                    then_branch,
                    offset,
                )
            })
            .or_else(|| {
                else_branch.as_ref().and_then(|expr| {
                    dependency_value_root_iterable_binding_in_expr(package, module, expr, offset)
                })
            }),
        ql_ast::ExprKind::Match { value, arms } => dependency_value_root_iterable_binding_in_expr(
            package, module, value, offset,
        )
        .or_else(|| {
            arms.iter().find_map(|arm| {
                arm.guard
                    .as_ref()
                    .and_then(|expr| {
                        dependency_value_root_iterable_binding_in_expr(
                            package, module, expr, offset,
                        )
                    })
                    .or_else(|| {
                        dependency_value_root_iterable_binding_in_expr(
                            package, module, &arm.body, offset,
                        )
                    })
            })
        }),
        ql_ast::ExprKind::Closure { body, .. } => {
            dependency_value_root_iterable_binding_in_expr(package, module, body, offset)
        }
        ql_ast::ExprKind::Member { object, .. } | ql_ast::ExprKind::Unary { expr: object, .. } => {
            dependency_value_root_iterable_binding_in_expr(package, module, object, offset)
        }
        ql_ast::ExprKind::Bracket { target, items } => {
            dependency_value_root_iterable_binding_in_expr(package, module, target, offset).or_else(
                || {
                    items.iter().find_map(|expr| {
                        dependency_value_root_iterable_binding_in_expr(
                            package, module, expr, offset,
                        )
                    })
                },
            )
        }
        ql_ast::ExprKind::StructLiteral { fields, .. } => fields.iter().find_map(|field| {
            field.value.as_ref().and_then(|expr| {
                dependency_value_root_iterable_binding_in_expr(package, module, expr, offset)
            })
        }),
        ql_ast::ExprKind::Binary { left, right, .. } => {
            dependency_value_root_iterable_binding_in_expr(package, module, left, offset).or_else(
                || dependency_value_root_iterable_binding_in_expr(package, module, right, offset),
            )
        }
        ql_ast::ExprKind::Integer(_)
        | ql_ast::ExprKind::String { .. }
        | ql_ast::ExprKind::Bool(_)
        | ql_ast::ExprKind::NoneLiteral => None,
        ql_ast::ExprKind::SizeOf { .. } => None,
    }
}

fn dependency_value_root_iterable_binding_in_block(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    block: &ql_ast::Block,
    offset: usize,
) -> Option<DependencyStructBinding> {
    block
        .statements
        .iter()
        .find_map(|stmt| {
            dependency_value_root_iterable_binding_in_stmt(package, module, stmt, offset)
        })
        .or_else(|| {
            block.tail.as_ref().and_then(|tail| {
                dependency_value_root_iterable_binding_in_expr(package, module, tail, offset)
            })
        })
}

fn dependency_value_root_iterable_binding_in_stmt(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    stmt: &ql_ast::Stmt,
    offset: usize,
) -> Option<DependencyStructBinding> {
    match &stmt.kind {
        ql_ast::StmtKind::Let { value, .. }
        | ql_ast::StmtKind::Expr { expr: value, .. }
        | ql_ast::StmtKind::Defer(value)
        | ql_ast::StmtKind::Return(Some(value)) => {
            dependency_value_root_iterable_binding_in_expr(package, module, value, offset)
        }
        ql_ast::StmtKind::While { condition, body } => {
            dependency_value_root_iterable_binding_in_expr(package, module, condition, offset)
                .or_else(|| {
                    dependency_value_root_iterable_binding_in_block(package, module, body, offset)
                })
        }
        ql_ast::StmtKind::Loop { body } => {
            dependency_value_root_iterable_binding_in_block(package, module, body, offset)
        }
        ql_ast::StmtKind::For { iterable, body, .. } => {
            dependency_value_root_iterable_binding_in_expr(package, module, iterable, offset)
                .or_else(|| {
                    dependency_value_root_iterable_binding_in_block(package, module, body, offset)
                })
        }
        ql_ast::StmtKind::Return(None) | ql_ast::StmtKind::Break | ql_ast::StmtKind::Continue => {
            None
        }
    }
}

fn dependency_value_root_binding_in_expr(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    expr: &ql_ast::Expr,
    offset: usize,
) -> Option<DependencyStructBinding> {
    match &expr.kind {
        // 同上：并发体里的依赖根绑定（如 `go 处理(item)` 的 `item`）必须继续解析。
        ql_ast::ExprKind::Go(call) => {
            dependency_value_root_binding_in_expr(package, module, call, offset)
        }
        ql_ast::ExprKind::Scope(block) => {
            dependency_value_root_binding_in_block(package, module, block, offset)
        }
        ql_ast::ExprKind::Name(name)
            if dependency_struct_field_completion_span_contains(expr.span, offset) =>
        {
            dependency_global_binding_for_local_name(package, module, name)
        }
        ql_ast::ExprKind::Name(_) => None,
        ql_ast::ExprKind::Call { callee, args } => {
            if let ql_ast::ExprKind::Name(name) = &callee.kind
                && dependency_struct_field_completion_span_contains(callee.span, offset)
                && let Some(binding) =
                    dependency_function_return_binding_for_local_name(package, module, name)
            {
                return Some(binding);
            }

            dependency_value_root_binding_in_expr(package, module, callee, offset).or_else(|| {
                args.iter().find_map(|arg| match arg {
                    ql_ast::CallArg::Positional(expr) => {
                        dependency_value_root_binding_in_expr(package, module, expr, offset)
                    }
                    ql_ast::CallArg::Named { value, .. } => {
                        dependency_value_root_binding_in_expr(package, module, value, offset)
                    }
                })
            })
        }
        ql_ast::ExprKind::Question(inner) => match &inner.kind {
            ql_ast::ExprKind::Name(name)
                if dependency_struct_field_completion_span_contains(inner.span, offset) =>
            {
                dependency_global_question_binding_for_local_name(package, module, name)
            }
            ql_ast::ExprKind::Call { callee, .. }
                if matches!(&callee.kind, ql_ast::ExprKind::Name(_))
                    && dependency_struct_field_completion_span_contains(callee.span, offset) =>
            {
                let ql_ast::ExprKind::Name(name) = &callee.kind else {
                    unreachable!()
                };
                dependency_function_question_return_binding_for_local_name(package, module, name)
                    .or_else(|| {
                        dependency_global_question_binding_for_local_name(package, module, name)
                    })
            }
            _ => dependency_value_root_binding_in_expr(package, module, inner, offset),
        },
        ql_ast::ExprKind::Tuple(items) | ql_ast::ExprKind::Array(items) => items
            .iter()
            .find_map(|expr| dependency_value_root_binding_in_expr(package, module, expr, offset)),
        ql_ast::ExprKind::RepeatArray { value, .. } => {
            dependency_value_root_binding_in_expr(package, module, value, offset)
        }
        ql_ast::ExprKind::Cast { expr, .. } => {
            dependency_value_root_binding_in_expr(package, module, expr, offset)
        }
        ql_ast::ExprKind::Block(block) | ql_ast::ExprKind::Unsafe(block) => {
            dependency_value_root_binding_in_block(package, module, block, offset)
        }
        ql_ast::ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => dependency_value_root_binding_in_expr(package, module, condition, offset)
            .or_else(|| {
                dependency_value_root_binding_in_block(package, module, then_branch, offset)
            })
            .or_else(|| {
                else_branch.as_ref().and_then(|expr| {
                    dependency_value_root_binding_in_expr(package, module, expr, offset)
                })
            }),
        ql_ast::ExprKind::Match { value, arms } => {
            dependency_value_root_binding_in_expr(package, module, value, offset).or_else(|| {
                arms.iter().find_map(|arm| {
                    arm.guard
                        .as_ref()
                        .and_then(|expr| {
                            dependency_value_root_binding_in_expr(package, module, expr, offset)
                        })
                        .or_else(|| {
                            dependency_value_root_binding_in_expr(
                                package, module, &arm.body, offset,
                            )
                        })
                })
            })
        }
        ql_ast::ExprKind::Closure { body, .. } => {
            dependency_value_root_binding_in_expr(package, module, body, offset)
        }
        ql_ast::ExprKind::Member { object, .. } | ql_ast::ExprKind::Unary { expr: object, .. } => {
            dependency_value_root_binding_in_expr(package, module, object, offset)
        }
        ql_ast::ExprKind::Bracket { target, items } => {
            if dependency_indexed_iterable_target_contains(target, offset) {
                dependency_value_root_iterable_binding_in_expr(package, module, target, offset)
                    .or_else(|| {
                        dependency_struct_binding_for_bracket_expr(package, module, target, &[])
                    })
                    .or_else(|| {
                        dependency_value_root_binding_in_expr(package, module, target, offset)
                    })
            } else {
                dependency_value_root_binding_in_expr(package, module, target, offset).or_else(
                    || {
                        items.iter().find_map(|expr| {
                            dependency_value_root_binding_in_expr(package, module, expr, offset)
                        })
                    },
                )
            }
        }
        ql_ast::ExprKind::StructLiteral { path, fields } => {
            dependency_value_root_binding_for_path(package, module, path, offset).or_else(|| {
                fields.iter().find_map(|field| {
                    field.value.as_ref().and_then(|expr| {
                        dependency_value_root_binding_in_expr(package, module, expr, offset)
                    })
                })
            })
        }
        ql_ast::ExprKind::Binary { left, right, .. } => {
            dependency_value_root_binding_in_expr(package, module, left, offset)
                .or_else(|| dependency_value_root_binding_in_expr(package, module, right, offset))
        }
        ql_ast::ExprKind::Integer(_)
        | ql_ast::ExprKind::String { .. }
        | ql_ast::ExprKind::Bool(_)
        | ql_ast::ExprKind::NoneLiteral => None,
        ql_ast::ExprKind::SizeOf { .. } => None,
    }
}

pub(crate) fn render_dependency_type_expr(ty: &ql_ast::TypeExpr) -> String {
    match &ty.kind {
        ql_ast::TypeExprKind::Pointer { is_const, inner } => {
            let qualifier = if *is_const { "const " } else { "" };
            format!("*{}{}", qualifier, render_dependency_type_expr(inner))
        }
        ql_ast::TypeExprKind::Array { element, len } => {
            format!("[{}; {}]", render_dependency_type_expr(element), len)
        }
        ql_ast::TypeExprKind::Named { path, args } => {
            let mut rendered = path.segments.join(".");
            if !args.is_empty() {
                rendered.push('[');
                rendered.push_str(
                    &args
                        .iter()
                        .map(render_dependency_type_expr)
                        .collect::<Vec<_>>()
                        .join(", "),
                );
                rendered.push(']');
            }
            rendered
        }
        ql_ast::TypeExprKind::Tuple(items) => {
            let mut rendered = String::from("(");
            rendered.push_str(
                &items
                    .iter()
                    .map(render_dependency_type_expr)
                    .collect::<Vec<_>>()
                    .join(", "),
            );
            if items.len() == 1 {
                rendered.push(',');
            }
            rendered.push(')');
            rendered
        }
        ql_ast::TypeExprKind::Callable { params, ret } => format!(
            "({}) -> {}",
            params
                .iter()
                .map(render_dependency_type_expr)
                .collect::<Vec<_>>()
                .join(", "),
            render_dependency_type_expr(ret)
        ),
    }
}

pub fn parse_errors_to_diagnostics(errors: Vec<ParseError>) -> Vec<Diagnostic> {
    errors
        .into_iter()
        .map(|error| Diagnostic::error(error.message).with_label(Label::new(error.span)))
        .collect()
}
