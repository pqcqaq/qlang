//! Collecting import and value-root occurrences for dependency references.

use ql_ast::ItemKind as AstItemKind;
use ql_resolve::ImportBinding;

use crate::binding::dependency_struct_binding_for_local_name;
use crate::binding_value::push_dependency_value_root_occurrence;
use crate::completion_sites::dependency_struct_field_completion_span_contains;
use crate::query::SymbolKind;
use crate::types::{
    DependencyImportOccurrence, DependencyStructBinding, DependencyValueOccurrence, PackageAnalysis,
};
pub(crate) fn dependency_import_occurrence_in_module(
    module: &ql_ast::Module,
    offset: usize,
) -> Option<DependencyImportOccurrence> {
    for use_decl in &module.uses {
        if let Some(occurrence) = dependency_import_occurrence_in_use_decl(use_decl, offset) {
            return Some(occurrence);
        }
    }
    for item in &module.items {
        if let Some(occurrence) = dependency_import_occurrence_in_item(item, offset) {
            return Some(occurrence);
        }
    }
    None
}

pub(crate) fn dependency_type_import_occurrence_in_module(
    module: &ql_ast::Module,
    offset: usize,
) -> Option<DependencyImportOccurrence> {
    module
        .items
        .iter()
        .find_map(|item| dependency_type_import_occurrence_in_item(item, offset))
}

fn dependency_import_occurrence_in_use_decl(
    use_decl: &ql_ast::UseDecl,
    offset: usize,
) -> Option<DependencyImportOccurrence> {
    if let Some(group) = &use_decl.group {
        for item in group {
            let binding = ImportBinding::grouped(&use_decl.prefix, item);
            if dependency_struct_field_completion_span_contains(binding.definition_span, offset) {
                return Some(DependencyImportOccurrence {
                    local_name: binding.local_name,
                    span: binding.definition_span,
                    is_definition: true,
                });
            }
        }
        return None;
    }

    let binding = ImportBinding::direct(use_decl);
    dependency_struct_field_completion_span_contains(binding.definition_span, offset).then_some(
        DependencyImportOccurrence {
            local_name: binding.local_name,
            span: binding.definition_span,
            is_definition: true,
        },
    )
}

fn dependency_import_occurrence_in_item(
    item: &ql_ast::Item,
    offset: usize,
) -> Option<DependencyImportOccurrence> {
    match &item.kind {
        AstItemKind::Function(function) => {
            dependency_import_occurrence_in_function(function, offset)
        }
        AstItemKind::Const(global) | AstItemKind::Static(global) => {
            dependency_import_occurrence_in_type_expr(&global.ty, offset)
                .or_else(|| dependency_import_occurrence_in_expr(&global.value, offset))
        }
        AstItemKind::Struct(struct_decl) => struct_decl.fields.iter().find_map(|field| {
            dependency_import_occurrence_in_type_expr(&field.ty, offset).or_else(|| {
                field
                    .default
                    .as_ref()
                    .and_then(|default| dependency_import_occurrence_in_expr(default, offset))
            })
        }),
        AstItemKind::Enum(enum_decl) => {
            enum_decl
                .variants
                .iter()
                .find_map(|variant| match &variant.fields {
                    ql_ast::VariantFields::Unit => None,
                    ql_ast::VariantFields::Tuple(items) => items
                        .iter()
                        .find_map(|item| dependency_import_occurrence_in_type_expr(item, offset)),
                    ql_ast::VariantFields::Struct(fields) => fields.iter().find_map(|field| {
                        dependency_import_occurrence_in_type_expr(&field.ty, offset).or_else(|| {
                            field.default.as_ref().and_then(|default| {
                                dependency_import_occurrence_in_expr(default, offset)
                            })
                        })
                    }),
                })
        }
        AstItemKind::Trait(trait_decl) => trait_decl
            .methods
            .iter()
            .find_map(|method| dependency_import_occurrence_in_function(method, offset)),
        AstItemKind::Impl(impl_block) => {
            dependency_import_occurrence_in_type_expr(&impl_block.target, offset)
                .or_else(|| {
                    impl_block
                        .trait_ty
                        .as_ref()
                        .and_then(|ty| dependency_import_occurrence_in_type_expr(ty, offset))
                })
                .or_else(|| {
                    impl_block.where_clause.iter().find_map(|predicate| {
                        dependency_import_occurrence_in_where_predicate(predicate, offset)
                    })
                })
                .or_else(|| {
                    impl_block
                        .methods
                        .iter()
                        .find_map(|method| dependency_import_occurrence_in_function(method, offset))
                })
        }
        AstItemKind::Extend(extend_block) => {
            dependency_import_occurrence_in_type_expr(&extend_block.target, offset).or_else(|| {
                extend_block
                    .methods
                    .iter()
                    .find_map(|method| dependency_import_occurrence_in_function(method, offset))
            })
        }
        AstItemKind::TypeAlias(type_alias) => {
            dependency_import_occurrence_in_type_expr(&type_alias.ty, offset)
        }
        AstItemKind::ExternBlock(extern_block) => extern_block
            .functions
            .iter()
            .find_map(|function| dependency_import_occurrence_in_function(function, offset)),
    }
}

fn dependency_type_import_occurrence_in_item(
    item: &ql_ast::Item,
    offset: usize,
) -> Option<DependencyImportOccurrence> {
    match &item.kind {
        AstItemKind::Function(function) => {
            dependency_type_import_occurrence_in_function(function, offset)
        }
        AstItemKind::Const(global) | AstItemKind::Static(global) => {
            dependency_import_occurrence_in_type_expr(&global.ty, offset)
                .or_else(|| dependency_type_import_occurrence_in_expr(&global.value, offset))
        }
        AstItemKind::Struct(struct_decl) => struct_decl.fields.iter().find_map(|field| {
            dependency_import_occurrence_in_type_expr(&field.ty, offset).or_else(|| {
                field
                    .default
                    .as_ref()
                    .and_then(|default| dependency_type_import_occurrence_in_expr(default, offset))
            })
        }),
        AstItemKind::Enum(enum_decl) => {
            enum_decl
                .variants
                .iter()
                .find_map(|variant| match &variant.fields {
                    ql_ast::VariantFields::Unit => None,
                    ql_ast::VariantFields::Tuple(items) => items
                        .iter()
                        .find_map(|item| dependency_import_occurrence_in_type_expr(item, offset)),
                    ql_ast::VariantFields::Struct(fields) => fields.iter().find_map(|field| {
                        dependency_import_occurrence_in_type_expr(&field.ty, offset).or_else(|| {
                            field.default.as_ref().and_then(|default| {
                                dependency_type_import_occurrence_in_expr(default, offset)
                            })
                        })
                    }),
                })
        }
        AstItemKind::Trait(trait_decl) => trait_decl
            .methods
            .iter()
            .find_map(|method| dependency_type_import_occurrence_in_function(method, offset)),
        AstItemKind::Impl(impl_block) => {
            dependency_import_occurrence_in_type_expr(&impl_block.target, offset)
                .or_else(|| {
                    impl_block
                        .trait_ty
                        .as_ref()
                        .and_then(|ty| dependency_import_occurrence_in_type_expr(ty, offset))
                })
                .or_else(|| {
                    impl_block.where_clause.iter().find_map(|predicate| {
                        dependency_type_import_occurrence_in_where_predicate(predicate, offset)
                    })
                })
                .or_else(|| {
                    impl_block.methods.iter().find_map(|method| {
                        dependency_type_import_occurrence_in_function(method, offset)
                    })
                })
        }
        AstItemKind::Extend(extend_block) => {
            dependency_import_occurrence_in_type_expr(&extend_block.target, offset).or_else(|| {
                extend_block.methods.iter().find_map(|method| {
                    dependency_type_import_occurrence_in_function(method, offset)
                })
            })
        }
        AstItemKind::TypeAlias(type_alias) => {
            dependency_import_occurrence_in_type_expr(&type_alias.ty, offset)
        }
        AstItemKind::ExternBlock(extern_block) => extern_block
            .functions
            .iter()
            .find_map(|function| dependency_type_import_occurrence_in_function(function, offset)),
    }
}

fn dependency_import_occurrence_in_function(
    function: &ql_ast::FunctionDecl,
    offset: usize,
) -> Option<DependencyImportOccurrence> {
    function
        .params
        .iter()
        .find_map(|param| match param {
            ql_ast::Param::Regular { ty, .. } => {
                dependency_import_occurrence_in_type_expr(ty, offset)
            }
            ql_ast::Param::Receiver { .. } => None,
        })
        .or_else(|| {
            function
                .return_type
                .as_ref()
                .and_then(|ty| dependency_import_occurrence_in_type_expr(ty, offset))
        })
        .or_else(|| {
            function.where_clause.iter().find_map(|predicate| {
                dependency_import_occurrence_in_where_predicate(predicate, offset)
            })
        })
        .or_else(|| {
            function
                .body
                .as_ref()
                .and_then(|body| dependency_import_occurrence_in_block(body, offset))
        })
}

fn dependency_type_import_occurrence_in_function(
    function: &ql_ast::FunctionDecl,
    offset: usize,
) -> Option<DependencyImportOccurrence> {
    function
        .params
        .iter()
        .find_map(|param| match param {
            ql_ast::Param::Regular { ty, .. } => {
                dependency_import_occurrence_in_type_expr(ty, offset)
            }
            ql_ast::Param::Receiver { .. } => None,
        })
        .or_else(|| {
            function
                .return_type
                .as_ref()
                .and_then(|ty| dependency_import_occurrence_in_type_expr(ty, offset))
        })
        .or_else(|| {
            function.where_clause.iter().find_map(|predicate| {
                dependency_type_import_occurrence_in_where_predicate(predicate, offset)
            })
        })
        .or_else(|| {
            function
                .body
                .as_ref()
                .and_then(|body| dependency_type_import_occurrence_in_block(body, offset))
        })
}

fn dependency_import_occurrence_in_where_predicate(
    predicate: &ql_ast::WherePredicate,
    offset: usize,
) -> Option<DependencyImportOccurrence> {
    dependency_import_occurrence_in_type_expr(&predicate.target, offset).or_else(|| {
        predicate
            .bounds
            .iter()
            .find_map(|bound| dependency_import_occurrence_for_path(bound, offset))
    })
}

fn dependency_type_import_occurrence_in_where_predicate(
    predicate: &ql_ast::WherePredicate,
    offset: usize,
) -> Option<DependencyImportOccurrence> {
    dependency_import_occurrence_in_type_expr(&predicate.target, offset).or_else(|| {
        predicate
            .bounds
            .iter()
            .find_map(|bound| dependency_import_occurrence_for_path(bound, offset))
    })
}

fn dependency_import_occurrence_in_block(
    block: &ql_ast::Block,
    offset: usize,
) -> Option<DependencyImportOccurrence> {
    for stmt in &block.statements {
        if let Some(occurrence) = dependency_import_occurrence_in_stmt(stmt, offset) {
            return Some(occurrence);
        }
    }
    block
        .tail
        .as_ref()
        .and_then(|tail| dependency_import_occurrence_in_expr(tail, offset))
}

fn dependency_type_import_occurrence_in_block(
    block: &ql_ast::Block,
    offset: usize,
) -> Option<DependencyImportOccurrence> {
    for stmt in &block.statements {
        if let Some(occurrence) = dependency_type_import_occurrence_in_stmt(stmt, offset) {
            return Some(occurrence);
        }
    }
    block
        .tail
        .as_ref()
        .and_then(|tail| dependency_type_import_occurrence_in_expr(tail, offset))
}

fn dependency_import_occurrence_in_stmt(
    stmt: &ql_ast::Stmt,
    offset: usize,
) -> Option<DependencyImportOccurrence> {
    match &stmt.kind {
        ql_ast::StmtKind::Let {
            pattern, ty, value, ..
        } => dependency_import_occurrence_in_pattern(pattern, offset)
            .or_else(|| {
                ty.as_ref()
                    .and_then(|ty| dependency_import_occurrence_in_type_expr(ty, offset))
            })
            .or_else(|| dependency_import_occurrence_in_expr(value, offset)),
        ql_ast::StmtKind::Return(Some(expr))
        | ql_ast::StmtKind::Defer(expr)
        | ql_ast::StmtKind::Expr { expr, .. } => dependency_import_occurrence_in_expr(expr, offset),
        ql_ast::StmtKind::While { condition, body } => {
            dependency_import_occurrence_in_expr(condition, offset)
                .or_else(|| dependency_import_occurrence_in_block(body, offset))
        }
        ql_ast::StmtKind::Loop { body } => dependency_import_occurrence_in_block(body, offset),
        ql_ast::StmtKind::For {
            pattern,
            iterable,
            body,
            ..
        } => dependency_import_occurrence_in_pattern(pattern, offset)
            .or_else(|| dependency_import_occurrence_in_expr(iterable, offset))
            .or_else(|| dependency_import_occurrence_in_block(body, offset)),
        ql_ast::StmtKind::Return(None) | ql_ast::StmtKind::Break | ql_ast::StmtKind::Continue => {
            None
        }
    }
}

fn dependency_type_import_occurrence_in_stmt(
    stmt: &ql_ast::Stmt,
    offset: usize,
) -> Option<DependencyImportOccurrence> {
    match &stmt.kind {
        ql_ast::StmtKind::Let { ty, value, .. } => ty
            .as_ref()
            .and_then(|ty| dependency_import_occurrence_in_type_expr(ty, offset))
            .or_else(|| dependency_type_import_occurrence_in_expr(value, offset)),
        ql_ast::StmtKind::Return(Some(expr))
        | ql_ast::StmtKind::Defer(expr)
        | ql_ast::StmtKind::Expr { expr, .. } => {
            dependency_type_import_occurrence_in_expr(expr, offset)
        }
        ql_ast::StmtKind::While { condition, body } => {
            dependency_type_import_occurrence_in_expr(condition, offset)
                .or_else(|| dependency_type_import_occurrence_in_block(body, offset))
        }
        ql_ast::StmtKind::Loop { body } => dependency_type_import_occurrence_in_block(body, offset),
        ql_ast::StmtKind::For { iterable, body, .. } => {
            dependency_type_import_occurrence_in_expr(iterable, offset)
                .or_else(|| dependency_type_import_occurrence_in_block(body, offset))
        }
        ql_ast::StmtKind::Return(None) | ql_ast::StmtKind::Break | ql_ast::StmtKind::Continue => {
            None
        }
    }
}

fn dependency_import_occurrence_in_type_expr(
    ty: &ql_ast::TypeExpr,
    offset: usize,
) -> Option<DependencyImportOccurrence> {
    match &ty.kind {
        ql_ast::TypeExprKind::Pointer { inner, .. } => {
            dependency_import_occurrence_in_type_expr(inner, offset)
        }
        ql_ast::TypeExprKind::Array { element, .. } => {
            dependency_import_occurrence_in_type_expr(element, offset)
        }
        ql_ast::TypeExprKind::Named { path, args } => {
            dependency_import_occurrence_for_path(path, offset).or_else(|| {
                args.iter()
                    .find_map(|arg| dependency_import_occurrence_in_type_expr(arg, offset))
            })
        }
        ql_ast::TypeExprKind::Tuple(items) => items
            .iter()
            .find_map(|item| dependency_import_occurrence_in_type_expr(item, offset)),
        ql_ast::TypeExprKind::Callable { params, ret } => params
            .iter()
            .find_map(|param| dependency_import_occurrence_in_type_expr(param, offset))
            .or_else(|| dependency_import_occurrence_in_type_expr(ret, offset)),
    }
}

fn dependency_type_import_occurrence_in_expr(
    expr: &ql_ast::Expr,
    offset: usize,
) -> Option<DependencyImportOccurrence> {
    match &expr.kind {
        // `go`/`scope` 自 S1.5 起是普通可达表达式（typeck 正常 lowering），
        // 早期 S1 把它们当“暂不遍历”的 no-op 会让导入名在并发体里的出现位置查不到。
        ql_ast::ExprKind::Go(call) => dependency_type_import_occurrence_in_expr(call, offset),
        ql_ast::ExprKind::Scope(block) => {
            dependency_type_import_occurrence_in_block(block, offset)
        }
        ql_ast::ExprKind::Name(_)
        | ql_ast::ExprKind::Integer(_)
        | ql_ast::ExprKind::String { .. }
        | ql_ast::ExprKind::Bool(_)
        | ql_ast::ExprKind::NoneLiteral => None,
        ql_ast::ExprKind::Tuple(items) | ql_ast::ExprKind::Array(items) => items
            .iter()
            .find_map(|item| dependency_type_import_occurrence_in_expr(item, offset)),
        ql_ast::ExprKind::RepeatArray { value, .. } => {
            dependency_type_import_occurrence_in_expr(value, offset)
        }
        ql_ast::ExprKind::Cast { expr, .. } => {
            dependency_type_import_occurrence_in_expr(expr, offset)
        }
        ql_ast::ExprKind::Block(block) | ql_ast::ExprKind::Unsafe(block) => {
            dependency_type_import_occurrence_in_block(block, offset)
        }
        ql_ast::ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => dependency_type_import_occurrence_in_expr(condition, offset)
            .or_else(|| dependency_type_import_occurrence_in_block(then_branch, offset))
            .or_else(|| {
                else_branch
                    .as_ref()
                    .and_then(|expr| dependency_type_import_occurrence_in_expr(expr, offset))
            }),
        ql_ast::ExprKind::Match { value, arms } => {
            dependency_type_import_occurrence_in_expr(value, offset).or_else(|| {
                arms.iter().find_map(|arm| {
                    arm.guard
                        .as_ref()
                        .and_then(|guard| dependency_type_import_occurrence_in_expr(guard, offset))
                        .or_else(|| dependency_type_import_occurrence_in_expr(&arm.body, offset))
                })
            })
        }
        ql_ast::ExprKind::Closure { params, body, .. } => params
            .iter()
            .find_map(|param| {
                param
                    .ty
                    .as_ref()
                    .and_then(|ty| dependency_import_occurrence_in_type_expr(ty, offset))
            })
            .or_else(|| dependency_type_import_occurrence_in_expr(body, offset)),
        ql_ast::ExprKind::Call { callee, args } => {
            dependency_type_import_occurrence_in_expr(callee, offset).or_else(|| {
                args.iter().find_map(|arg| match arg {
                    ql_ast::CallArg::Positional(expr) => {
                        dependency_type_import_occurrence_in_expr(expr, offset)
                    }
                    ql_ast::CallArg::Named { value, .. } => {
                        dependency_type_import_occurrence_in_expr(value, offset)
                    }
                })
            })
        }
        ql_ast::ExprKind::Member { object, .. } => {
            dependency_type_import_occurrence_in_expr(object, offset)
        }
        ql_ast::ExprKind::Bracket { target, items } => {
            dependency_type_import_occurrence_in_expr(target, offset).or_else(|| {
                items
                    .iter()
                    .find_map(|item| dependency_type_import_occurrence_in_expr(item, offset))
            })
        }
        ql_ast::ExprKind::StructLiteral { fields, .. } => fields.iter().find_map(|field| {
            field
                .value
                .as_ref()
                .and_then(|value| dependency_type_import_occurrence_in_expr(value, offset))
        }),
        ql_ast::ExprKind::Binary { left, right, .. } => {
            dependency_type_import_occurrence_in_expr(left, offset)
                .or_else(|| dependency_type_import_occurrence_in_expr(right, offset))
        }
        ql_ast::ExprKind::Unary { expr, .. } | ql_ast::ExprKind::Question(expr) => {
            dependency_type_import_occurrence_in_expr(expr, offset)
        }
        ql_ast::ExprKind::SizeOf { .. } => None,
    }
}

fn dependency_import_occurrence_in_pattern(
    pattern: &ql_ast::Pattern,
    offset: usize,
) -> Option<DependencyImportOccurrence> {
    match &pattern.kind {
        ql_ast::PatternKind::Tuple(items) | ql_ast::PatternKind::Array(items) => items
            .iter()
            .find_map(|item| dependency_import_occurrence_in_pattern(item, offset)),
        ql_ast::PatternKind::Path(path) => dependency_import_occurrence_for_path(path, offset),
        ql_ast::PatternKind::TupleStruct { path, items } => {
            dependency_import_occurrence_for_path(path, offset).or_else(|| {
                items
                    .iter()
                    .find_map(|item| dependency_import_occurrence_in_pattern(item, offset))
            })
        }
        ql_ast::PatternKind::Struct { path, fields, .. } => {
            dependency_import_occurrence_for_path(path, offset).or_else(|| {
                fields.iter().find_map(|field| {
                    field.pattern.as_ref().and_then(|pattern| {
                        dependency_import_occurrence_in_pattern(pattern, offset)
                    })
                })
            })
        }
        ql_ast::PatternKind::Name(_)
        | ql_ast::PatternKind::Integer(_)
        | ql_ast::PatternKind::String(_)
        | ql_ast::PatternKind::Bool(_)
        | ql_ast::PatternKind::NoneLiteral
        | ql_ast::PatternKind::Range { .. }
        | ql_ast::PatternKind::Wildcard => None,
        ql_ast::PatternKind::Or(alternatives) => alternatives
            .iter()
            .find_map(|alternative| {
                dependency_import_occurrence_in_pattern(alternative, offset)
            }),
    }
}

fn dependency_import_occurrence_in_expr(
    expr: &ql_ast::Expr,
    offset: usize,
) -> Option<DependencyImportOccurrence> {
    match &expr.kind {
        // 同上：`go`/`scope` 是普通表达式，导入名出现位置必须递归到并发体内部。
        ql_ast::ExprKind::Go(call) => dependency_import_occurrence_in_expr(call, offset),
        ql_ast::ExprKind::Scope(block) => dependency_import_occurrence_in_block(block, offset),
        ql_ast::ExprKind::Name(name) => dependency_struct_field_completion_span_contains(
            expr.span, offset,
        )
        .then_some(DependencyImportOccurrence {
            local_name: name.clone(),
            span: expr.span,
            is_definition: false,
        }),
        ql_ast::ExprKind::Tuple(items) | ql_ast::ExprKind::Array(items) => items
            .iter()
            .find_map(|item| dependency_import_occurrence_in_expr(item, offset)),
        ql_ast::ExprKind::RepeatArray { value, .. } => {
            dependency_import_occurrence_in_expr(value, offset)
        }
        ql_ast::ExprKind::Cast { expr, .. } => dependency_import_occurrence_in_expr(expr, offset),
        ql_ast::ExprKind::Block(block) | ql_ast::ExprKind::Unsafe(block) => {
            dependency_import_occurrence_in_block(block, offset)
        }
        ql_ast::ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => dependency_import_occurrence_in_expr(condition, offset)
            .or_else(|| dependency_import_occurrence_in_block(then_branch, offset))
            .or_else(|| {
                else_branch
                    .as_ref()
                    .and_then(|expr| dependency_import_occurrence_in_expr(expr, offset))
            }),
        ql_ast::ExprKind::Match { value, arms } => {
            dependency_import_occurrence_in_expr(value, offset).or_else(|| {
                arms.iter().find_map(|arm| {
                    dependency_import_occurrence_in_pattern(&arm.pattern, offset)
                        .or_else(|| {
                            arm.guard.as_ref().and_then(|guard| {
                                dependency_import_occurrence_in_expr(guard, offset)
                            })
                        })
                        .or_else(|| dependency_import_occurrence_in_expr(&arm.body, offset))
                })
            })
        }
        ql_ast::ExprKind::Closure { body, .. } => {
            dependency_import_occurrence_in_expr(body, offset)
        }
        ql_ast::ExprKind::Call { callee, args } => {
            dependency_import_occurrence_in_expr(callee, offset).or_else(|| {
                args.iter().find_map(|arg| match arg {
                    ql_ast::CallArg::Positional(expr) => {
                        dependency_import_occurrence_in_expr(expr, offset)
                    }
                    ql_ast::CallArg::Named { value, .. } => {
                        dependency_import_occurrence_in_expr(value, offset)
                    }
                })
            })
        }
        ql_ast::ExprKind::Member { object, .. } | ql_ast::ExprKind::Question(object) => {
            dependency_import_occurrence_in_expr(object, offset)
        }
        ql_ast::ExprKind::Bracket { target, items } => {
            dependency_import_occurrence_in_expr(target, offset).or_else(|| {
                items
                    .iter()
                    .find_map(|item| dependency_import_occurrence_in_expr(item, offset))
            })
        }
        ql_ast::ExprKind::StructLiteral { path, fields } => {
            dependency_import_occurrence_for_path(path, offset).or_else(|| {
                fields.iter().find_map(|field| {
                    field
                        .value
                        .as_ref()
                        .and_then(|value| dependency_import_occurrence_in_expr(value, offset))
                })
            })
        }
        ql_ast::ExprKind::Binary { left, right, .. } => {
            dependency_import_occurrence_in_expr(left, offset)
                .or_else(|| dependency_import_occurrence_in_expr(right, offset))
        }
        ql_ast::ExprKind::Unary { expr, .. } => dependency_import_occurrence_in_expr(expr, offset),
        ql_ast::ExprKind::Integer(_)
        | ql_ast::ExprKind::String { .. }
        | ql_ast::ExprKind::Bool(_)
        | ql_ast::ExprKind::NoneLiteral => None,
        ql_ast::ExprKind::SizeOf { .. } => None,
    }
}

fn dependency_import_occurrence_for_path(
    path: &ql_ast::Path,
    offset: usize,
) -> Option<DependencyImportOccurrence> {
    let [local_name] = path.segments.as_slice() else {
        return None;
    };
    let span = path.first_segment_span()?;
    dependency_struct_field_completion_span_contains(span, offset).then_some(
        DependencyImportOccurrence {
            local_name: local_name.clone(),
            span,
            is_definition: false,
        },
    )
}

pub(crate) fn dependency_value_root_binding_for_path(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    path: &ql_ast::Path,
    offset: usize,
) -> Option<DependencyStructBinding> {
    let root_name = path.segments.first()?;
    let span = path.first_segment_span()?;
    dependency_struct_field_completion_span_contains(span, offset)
        .then(|| dependency_struct_binding_for_local_name(package, module, root_name))
        .flatten()
}

pub(crate) fn push_dependency_value_root_occurrence_for_path(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    path: &ql_ast::Path,
    occurrences: &mut Vec<DependencyValueOccurrence>,
) {
    let Some(root_name) = path.segments.first() else {
        return;
    };
    let Some(reference_span) = path.first_segment_span() else {
        return;
    };
    let Some(binding) = dependency_struct_binding_for_local_name(package, module, root_name) else {
        return;
    };
    push_dependency_value_root_occurrence(
        SymbolKind::Struct,
        root_name,
        reference_span,
        &binding,
        occurrences,
    );
}
