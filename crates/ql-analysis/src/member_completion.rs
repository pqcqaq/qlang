//! Binding member receivers for completion, including `?`-unwrapped chains.

use std::collections::HashMap;

use ql_ast::ItemKind as AstItemKind;
use ql_lexer::Token;
use ql_lexer::TokenKind;
use ql_lexer::lex;
use ql_span::Span;

use crate::binding::{
    bind_dependency_struct_param, bind_dependency_struct_pattern,
    dependency_struct_binding_for_expr, dependency_struct_binding_for_name,
    dependency_struct_binding_for_question_expr, dependency_struct_binding_for_resolved_field,
    dependency_struct_binding_for_type_expr, dependency_struct_element_binding_for_iterable_expr,
};
use crate::binding_value::{
    bind_dependency_iterable_closure_param, bind_dependency_iterable_let,
    bind_dependency_iterable_param, bind_dependency_struct_closure_param,
    bind_dependency_struct_let, bind_dependency_struct_match_pattern,
    shadow_dependency_iterable_pattern,
};
use crate::broken_source::{
    dependency_member_receiver_binding_in_broken_source, token_index_after_balanced_parens,
};
use crate::completion_sites::{
    dependency_indexed_iterable_target_contains, dependency_member_site_in_broken_source,
    dependency_struct_field_completion_span_contains,
};
use crate::types::{
    BrokenSourceDependencyMemberSite, BrokenSourceValueSegmentKind, DependencyIterableScopes,
    DependencyStructBinding, PackageAnalysis,
};
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum DependencyMemberCompletionKind {
    Field,
    Method,
    FieldReceiver,
    MethodReceiver,
    ValueType,
}

pub(crate) fn dependency_member_completion_binding(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    source: &str,
    offset: usize,
    kind: DependencyMemberCompletionKind,
) -> Option<DependencyStructBinding> {
    let mut scopes = vec![HashMap::new()];
    let mut iterable_scopes = vec![HashMap::new()];
    for item in &module.items {
        if let Some(binding) = dependency_member_completion_binding_in_item(
            package,
            module,
            item,
            source,
            offset,
            kind,
            &mut scopes,
            &mut iterable_scopes,
        ) {
            return Some(binding);
        }
    }
    None
}

pub(crate) fn dependency_member_completion_binding_in_broken_source(
    package: &PackageAnalysis,
    source: &str,
    offset: usize,
    kind: DependencyMemberCompletionKind,
) -> Option<DependencyStructBinding> {
    let site = dependency_member_site_in_broken_source(source, offset)?;
    let expected_kind = match kind {
        DependencyMemberCompletionKind::Field | DependencyMemberCompletionKind::FieldReceiver => {
            BrokenSourceValueSegmentKind::Field
        }
        DependencyMemberCompletionKind::Method | DependencyMemberCompletionKind::MethodReceiver => {
            BrokenSourceValueSegmentKind::Method
        }
        DependencyMemberCompletionKind::ValueType => return None,
    };
    if site.member_kind != expected_kind {
        return None;
    }
    let member_span = site.member_span;
    let member_name = site.member_name.clone();
    let binding = dependency_member_receiver_binding_in_broken_source(package, source, &site)?;
    dependency_member_completion_binding_matches(
        &binding,
        source,
        &member_name,
        member_span,
        offset,
        kind,
    )
    .then_some(binding)
}

// Multi-parameter analysis helper: the argument list mirrors the caller's available context.
#[allow(clippy::too_many_arguments)]
fn dependency_member_completion_binding_in_function(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    function: &ql_ast::FunctionDecl,
    receiver_binding: Option<&DependencyStructBinding>,
    source: &str,
    offset: usize,
    kind: DependencyMemberCompletionKind,
    scopes: &mut Vec<HashMap<String, DependencyStructBinding>>,
    iterable_scopes: &mut DependencyIterableScopes,
) -> Option<DependencyStructBinding> {
    let body = function.body.as_ref()?;
    scopes.push(HashMap::new());
    iterable_scopes.push(HashMap::new());
    for param in &function.params {
        let binding = dependency_member_completion_binding_for_param(
            package,
            module,
            param,
            receiver_binding,
            offset,
            kind,
        );
        bind_dependency_struct_param(package, module, param, receiver_binding, scopes);
        bind_dependency_iterable_param(param, iterable_scopes);
        if binding.is_some() {
            iterable_scopes.pop();
            scopes.pop();
            return binding;
        }
    }
    let binding = dependency_member_completion_binding_in_block(
        package,
        module,
        body,
        source,
        offset,
        kind,
        scopes,
        iterable_scopes,
    );
    iterable_scopes.pop();
    scopes.pop();
    binding
}

// Multi-parameter analysis helper: the argument list mirrors the caller's available context.
#[allow(clippy::too_many_arguments)]
fn dependency_member_completion_binding_in_item(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    item: &ql_ast::Item,
    source: &str,
    offset: usize,
    kind: DependencyMemberCompletionKind,
    scopes: &mut Vec<HashMap<String, DependencyStructBinding>>,
    iterable_scopes: &mut DependencyIterableScopes,
) -> Option<DependencyStructBinding> {
    match &item.kind {
        AstItemKind::Function(function) => dependency_member_completion_binding_in_function(
            package,
            module,
            function,
            None,
            source,
            offset,
            kind,
            scopes,
            iterable_scopes,
        ),
        AstItemKind::Const(global) | AstItemKind::Static(global) => {
            dependency_member_completion_binding_in_expr(
                package,
                module,
                &global.value,
                source,
                offset,
                kind,
                scopes,
                iterable_scopes,
            )
        }
        AstItemKind::Struct(struct_decl) => struct_decl.fields.iter().find_map(|field| {
            field.default.as_ref().and_then(|default| {
                dependency_member_completion_binding_in_expr(
                    package,
                    module,
                    default,
                    source,
                    offset,
                    kind,
                    scopes,
                    iterable_scopes,
                )
            })
        }),
        AstItemKind::Trait(trait_decl) => {
            for method in &trait_decl.methods {
                let binding = dependency_member_completion_binding_in_function(
                    package,
                    module,
                    method,
                    None,
                    source,
                    offset,
                    kind,
                    scopes,
                    iterable_scopes,
                );
                if binding.is_some() {
                    return binding;
                }
            }
            None
        }
        AstItemKind::Impl(impl_block) => {
            let receiver_binding =
                dependency_struct_binding_for_type_expr(package, module, &impl_block.target);
            for method in &impl_block.methods {
                let binding = dependency_member_completion_binding_in_function(
                    package,
                    module,
                    method,
                    receiver_binding.as_ref(),
                    source,
                    offset,
                    kind,
                    scopes,
                    iterable_scopes,
                );
                if binding.is_some() {
                    return binding;
                }
            }
            None
        }
        AstItemKind::Extend(extend_block) => {
            let receiver_binding =
                dependency_struct_binding_for_type_expr(package, module, &extend_block.target);
            for method in &extend_block.methods {
                let binding = dependency_member_completion_binding_in_function(
                    package,
                    module,
                    method,
                    receiver_binding.as_ref(),
                    source,
                    offset,
                    kind,
                    scopes,
                    iterable_scopes,
                );
                if binding.is_some() {
                    return binding;
                }
            }
            None
        }
        AstItemKind::TypeAlias(_) | AstItemKind::Enum(_) | AstItemKind::ExternBlock(_) => None,
    }
}

fn dependency_member_completion_binding_for_param(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    param: &ql_ast::Param,
    receiver_binding: Option<&DependencyStructBinding>,
    offset: usize,
    kind: DependencyMemberCompletionKind,
) -> Option<DependencyStructBinding> {
    if !matches!(kind, DependencyMemberCompletionKind::ValueType) {
        return None;
    }
    match param {
        ql_ast::Param::Regular { name_span, ty, .. } => {
            dependency_struct_field_completion_span_contains(*name_span, offset)
                .then(|| dependency_struct_binding_for_type_expr(package, module, ty))
                .flatten()
        }
        ql_ast::Param::Receiver { span, .. } => {
            dependency_struct_field_completion_span_contains(*span, offset)
                .then(|| receiver_binding.cloned())
                .flatten()
        }
    }
}

fn dependency_member_completion_binding_for_closure_param(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    param: &ql_ast::ClosureParam,
    offset: usize,
    kind: DependencyMemberCompletionKind,
) -> Option<DependencyStructBinding> {
    if !matches!(kind, DependencyMemberCompletionKind::ValueType) {
        return None;
    }
    let ty = param.ty.as_ref()?;
    dependency_struct_field_completion_span_contains(param.span, offset)
        .then(|| dependency_struct_binding_for_type_expr(package, module, ty))
        .flatten()
}

fn dependency_member_completion_binding_for_pattern(
    package: &PackageAnalysis,
    pattern: &ql_ast::Pattern,
    binding: &DependencyStructBinding,
    offset: usize,
    kind: DependencyMemberCompletionKind,
) -> Option<DependencyStructBinding> {
    if !matches!(kind, DependencyMemberCompletionKind::ValueType) {
        return None;
    }
    match &pattern.kind {
        ql_ast::PatternKind::Name(_) => {
            dependency_struct_field_completion_span_contains(pattern.span, offset)
                .then_some(binding.clone())
        }
        ql_ast::PatternKind::Tuple(items) | ql_ast::PatternKind::Array(items) => {
            items.iter().find_map(|item| {
                dependency_member_completion_binding_for_pattern(
                    package, item, binding, offset, kind,
                )
            })
        }
        ql_ast::PatternKind::Struct { fields, .. } => fields.iter().find_map(|field| {
            let field_binding = binding
                .fields
                .get(&field.name)
                .and_then(|field| dependency_struct_binding_for_resolved_field(package, field))?;
            field.pattern.as_ref().and_then(|pattern| {
                dependency_member_completion_binding_for_pattern(
                    package,
                    pattern,
                    &field_binding,
                    offset,
                    kind,
                )
            })
        }),
        _ => None,
    }
}

// Multi-parameter analysis helper: the argument list mirrors the caller's available context.
#[allow(clippy::too_many_arguments)]
fn dependency_member_completion_binding_in_block(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    block: &ql_ast::Block,
    source: &str,
    offset: usize,
    kind: DependencyMemberCompletionKind,
    scopes: &mut Vec<HashMap<String, DependencyStructBinding>>,
    iterable_scopes: &mut DependencyIterableScopes,
) -> Option<DependencyStructBinding> {
    scopes.push(HashMap::new());
    iterable_scopes.push(HashMap::new());
    for stmt in &block.statements {
        if let Some(binding) = dependency_member_completion_binding_in_stmt(
            package,
            module,
            stmt,
            source,
            offset,
            kind,
            scopes,
            iterable_scopes,
        ) {
            iterable_scopes.pop();
            scopes.pop();
            return Some(binding);
        }
    }
    let binding = block.tail.as_ref().and_then(|tail| {
        dependency_member_completion_binding_in_expr(
            package,
            module,
            tail,
            source,
            offset,
            kind,
            scopes,
            iterable_scopes,
        )
    });
    iterable_scopes.pop();
    scopes.pop();
    binding
}

// Multi-parameter analysis helper: the argument list mirrors the caller's available context.
#[allow(clippy::too_many_arguments)]
fn dependency_member_completion_binding_in_stmt(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    stmt: &ql_ast::Stmt,
    source: &str,
    offset: usize,
    kind: DependencyMemberCompletionKind,
    scopes: &mut Vec<HashMap<String, DependencyStructBinding>>,
    iterable_scopes: &mut DependencyIterableScopes,
) -> Option<DependencyStructBinding> {
    match &stmt.kind {
        ql_ast::StmtKind::Let {
            pattern, ty, value, ..
        } => {
            let expr_binding = dependency_member_completion_binding_in_expr(
                package,
                module,
                value,
                source,
                offset,
                kind,
                scopes,
                iterable_scopes,
            );
            let let_binding = ty
                .as_ref()
                .and_then(|ty| dependency_struct_binding_for_type_expr(package, module, ty))
                .or_else(|| dependency_struct_binding_for_expr(package, module, value, scopes));
            let pattern_binding = let_binding.as_ref().and_then(|binding| {
                dependency_member_completion_binding_for_pattern(
                    package, pattern, binding, offset, kind,
                )
            });
            bind_dependency_struct_let(
                package,
                module,
                pattern,
                ty.as_ref(),
                value,
                scopes,
                iterable_scopes,
            );
            bind_dependency_iterable_let(package, module, pattern, value, scopes, iterable_scopes);
            expr_binding.or(pattern_binding)
        }
        ql_ast::StmtKind::Return(Some(expr))
        | ql_ast::StmtKind::Defer(expr)
        | ql_ast::StmtKind::Expr { expr, .. } => dependency_member_completion_binding_in_expr(
            package,
            module,
            expr,
            source,
            offset,
            kind,
            scopes,
            iterable_scopes,
        ),
        ql_ast::StmtKind::While { condition, body } => {
            dependency_member_completion_binding_in_expr(
                package,
                module,
                condition,
                source,
                offset,
                kind,
                scopes,
                iterable_scopes,
            )
            .or_else(|| {
                dependency_member_completion_binding_in_block(
                    package,
                    module,
                    body,
                    source,
                    offset,
                    kind,
                    scopes,
                    iterable_scopes,
                )
            })
        }
        ql_ast::StmtKind::Loop { body } => dependency_member_completion_binding_in_block(
            package,
            module,
            body,
            source,
            offset,
            kind,
            scopes,
            iterable_scopes,
        ),
        ql_ast::StmtKind::For {
            pattern,
            iterable,
            body,
            ..
        } => {
            let iterable_binding = dependency_struct_element_binding_for_iterable_expr(
                package,
                module,
                iterable,
                scopes,
                iterable_scopes,
            );
            let expr_binding = dependency_member_completion_binding_in_expr(
                package,
                module,
                iterable,
                source,
                offset,
                kind,
                scopes,
                iterable_scopes,
            );
            let pattern_binding = iterable_binding.as_ref().and_then(|binding| {
                dependency_member_completion_binding_for_pattern(
                    package, pattern, binding, offset, kind,
                )
            });

            scopes.push(HashMap::new());
            iterable_scopes.push(HashMap::new());
            if let Some(binding) = &iterable_binding {
                bind_dependency_struct_pattern(package, pattern, binding, scopes);
            }
            shadow_dependency_iterable_pattern(pattern, iterable_scopes);
            let body_binding = dependency_member_completion_binding_in_block(
                package,
                module,
                body,
                source,
                offset,
                kind,
                scopes,
                iterable_scopes,
            );
            iterable_scopes.pop();
            scopes.pop();

            expr_binding.or(pattern_binding).or(body_binding)
        }
        ql_ast::StmtKind::Return(None) | ql_ast::StmtKind::Break | ql_ast::StmtKind::Continue => {
            None
        }
    }
}

// Multi-parameter analysis helper: the argument list mirrors the caller's available context.
#[allow(clippy::too_many_arguments)]
fn dependency_member_completion_binding_in_expr(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    expr: &ql_ast::Expr,
    source: &str,
    offset: usize,
    kind: DependencyMemberCompletionKind,
    scopes: &mut Vec<HashMap<String, DependencyStructBinding>>,
    iterable_scopes: &mut DependencyIterableScopes,
) -> Option<DependencyStructBinding> {
    match &expr.kind {
        ql_ast::ExprKind::Go(call) => dependency_member_completion_binding_in_expr(
            package,
            module,
            call,
            source,
            offset,
            kind,
            scopes,
            iterable_scopes,
        ),
        ql_ast::ExprKind::Scope(block) => dependency_member_completion_binding_in_block(
            package,
            module,
            block,
            source,
            offset,
            kind,
            scopes,
            iterable_scopes,
        ),
        ql_ast::ExprKind::Tuple(items) | ql_ast::ExprKind::Array(items) => {
            items.iter().find_map(|item| {
                dependency_member_completion_binding_in_expr(
                    package,
                    module,
                    item,
                    source,
                    offset,
                    kind,
                    scopes,
                    iterable_scopes,
                )
            })
        }
        ql_ast::ExprKind::RepeatArray { value, .. } => {
            dependency_member_completion_binding_in_expr(
                package,
                module,
                value,
                source,
                offset,
                kind,
                scopes,
                iterable_scopes,
            )
        }
        ql_ast::ExprKind::Cast { expr, .. } => dependency_member_completion_binding_in_expr(
            package,
            module,
            expr,
            source,
            offset,
            kind,
            scopes,
            iterable_scopes,
        ),
        ql_ast::ExprKind::Block(block) | ql_ast::ExprKind::Unsafe(block) => {
            dependency_member_completion_binding_in_block(
                package,
                module,
                block,
                source,
                offset,
                kind,
                scopes,
                iterable_scopes,
            )
        }
        ql_ast::ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => dependency_member_completion_binding_in_expr(
            package,
            module,
            condition,
            source,
            offset,
            kind,
            scopes,
            iterable_scopes,
        )
        .or_else(|| {
            dependency_member_completion_binding_in_block(
                package,
                module,
                then_branch,
                source,
                offset,
                kind,
                scopes,
                iterable_scopes,
            )
        })
        .or_else(|| {
            else_branch.as_ref().and_then(|expr| {
                dependency_member_completion_binding_in_expr(
                    package,
                    module,
                    expr,
                    source,
                    offset,
                    kind,
                    scopes,
                    iterable_scopes,
                )
            })
        }),
        ql_ast::ExprKind::Match { value, arms } => dependency_member_completion_binding_in_expr(
            package,
            module,
            value,
            source,
            offset,
            kind,
            scopes,
            iterable_scopes,
        )
        .or_else(|| {
            let value_binding = dependency_struct_binding_for_expr(package, module, value, scopes);
            for arm in arms {
                scopes.push(HashMap::new());
                iterable_scopes.push(HashMap::new());
                let pattern_binding = value_binding.as_ref().and_then(|binding| {
                    dependency_member_completion_binding_for_pattern(
                        package,
                        &arm.pattern,
                        binding,
                        offset,
                        kind,
                    )
                });
                if let Some(binding) = &value_binding {
                    bind_dependency_struct_match_pattern(package, &arm.pattern, binding, scopes);
                }
                shadow_dependency_iterable_pattern(&arm.pattern, iterable_scopes);
                let binding = pattern_binding.or_else(|| {
                    arm.guard
                        .as_ref()
                        .and_then(|guard| {
                            dependency_member_completion_binding_in_expr(
                                package,
                                module,
                                guard,
                                source,
                                offset,
                                kind,
                                scopes,
                                iterable_scopes,
                            )
                        })
                        .or_else(|| {
                            dependency_member_completion_binding_in_expr(
                                package,
                                module,
                                &arm.body,
                                source,
                                offset,
                                kind,
                                scopes,
                                iterable_scopes,
                            )
                        })
                });
                iterable_scopes.pop();
                scopes.pop();
                if binding.is_some() {
                    return binding;
                }
            }
            None
        }),
        ql_ast::ExprKind::Closure { params, body, .. } => {
            scopes.push(HashMap::new());
            iterable_scopes.push(HashMap::new());
            for param in params {
                let binding = dependency_member_completion_binding_for_closure_param(
                    package, module, param, offset, kind,
                );
                bind_dependency_struct_closure_param(package, module, param, scopes);
                bind_dependency_iterable_closure_param(param, iterable_scopes);
                if binding.is_some() {
                    iterable_scopes.pop();
                    scopes.pop();
                    return binding;
                }
            }
            let binding = dependency_member_completion_binding_in_expr(
                package,
                module,
                body,
                source,
                offset,
                kind,
                scopes,
                iterable_scopes,
            );
            iterable_scopes.pop();
            scopes.pop();
            binding
        }
        ql_ast::ExprKind::Call { callee, args } => dependency_member_completion_binding_in_expr(
            package,
            module,
            callee,
            source,
            offset,
            kind,
            scopes,
            iterable_scopes,
        )
        .or_else(|| {
            args.iter().find_map(|arg| match arg {
                ql_ast::CallArg::Positional(expr) => dependency_member_completion_binding_in_expr(
                    package,
                    module,
                    expr,
                    source,
                    offset,
                    kind,
                    scopes,
                    iterable_scopes,
                ),
                ql_ast::CallArg::Named { value, .. } => {
                    dependency_member_completion_binding_in_expr(
                        package,
                        module,
                        value,
                        source,
                        offset,
                        kind,
                        scopes,
                        iterable_scopes,
                    )
                }
            })
        }),
        ql_ast::ExprKind::Name(name) => {
            if !matches!(kind, DependencyMemberCompletionKind::ValueType)
                || !dependency_struct_field_completion_span_contains(expr.span, offset)
            {
                return None;
            }
            dependency_struct_binding_for_name(scopes, name)
        }
        ql_ast::ExprKind::Member {
            object,
            field,
            field_span,
        } => dependency_member_completion_binding_in_expr(
            package,
            module,
            object,
            source,
            offset,
            kind,
            scopes,
            iterable_scopes,
        )
        .or_else(|| {
            let binding = dependency_struct_binding_for_expr(package, module, object, scopes)?;
            dependency_member_completion_binding_matches(
                &binding,
                source,
                field,
                *field_span,
                offset,
                kind,
            )
            .then_some(binding)
        }),
        ql_ast::ExprKind::Bracket { target, items } => {
            if matches!(kind, DependencyMemberCompletionKind::ValueType)
                && dependency_indexed_iterable_target_contains(target, offset)
            {
                dependency_struct_element_binding_for_iterable_expr(
                    package,
                    module,
                    target,
                    scopes,
                    iterable_scopes,
                )
                .or_else(|| {
                    dependency_member_completion_binding_in_expr(
                        package,
                        module,
                        target,
                        source,
                        offset,
                        kind,
                        scopes,
                        iterable_scopes,
                    )
                })
                .or_else(|| {
                    items.iter().find_map(|item| {
                        dependency_member_completion_binding_in_expr(
                            package,
                            module,
                            item,
                            source,
                            offset,
                            kind,
                            scopes,
                            iterable_scopes,
                        )
                    })
                })
            } else {
                dependency_member_completion_binding_in_expr(
                    package,
                    module,
                    target,
                    source,
                    offset,
                    kind,
                    scopes,
                    iterable_scopes,
                )
                .or_else(|| {
                    items.iter().find_map(|item| {
                        dependency_member_completion_binding_in_expr(
                            package,
                            module,
                            item,
                            source,
                            offset,
                            kind,
                            scopes,
                            iterable_scopes,
                        )
                    })
                })
            }
        }
        ql_ast::ExprKind::StructLiteral { fields, .. } => fields.iter().find_map(|field| {
            field.value.as_ref().and_then(|value| {
                dependency_member_completion_binding_in_expr(
                    package,
                    module,
                    value,
                    source,
                    offset,
                    kind,
                    scopes,
                    iterable_scopes,
                )
            })
        }),
        ql_ast::ExprKind::Binary { left, right, .. } => {
            dependency_member_completion_binding_in_expr(
                package,
                module,
                left,
                source,
                offset,
                kind,
                scopes,
                iterable_scopes,
            )
            .or_else(|| {
                dependency_member_completion_binding_in_expr(
                    package,
                    module,
                    right,
                    source,
                    offset,
                    kind,
                    scopes,
                    iterable_scopes,
                )
            })
        }
        ql_ast::ExprKind::Unary { expr, .. } => dependency_member_completion_binding_in_expr(
            package,
            module,
            expr,
            source,
            offset,
            kind,
            scopes,
            iterable_scopes,
        ),
        ql_ast::ExprKind::Question(expr) => {
            if matches!(kind, DependencyMemberCompletionKind::ValueType) {
                match &expr.kind {
                    ql_ast::ExprKind::Member { field_span, .. } if field_span.contains(offset) => {
                        return dependency_struct_binding_for_question_expr(
                            package, module, expr, scopes,
                        );
                    }
                    ql_ast::ExprKind::Call { callee, .. }
                        if matches!(
                            &callee.kind,
                            ql_ast::ExprKind::Member { field_span, .. } if field_span.contains(offset)
                        ) =>
                    {
                        return dependency_struct_binding_for_question_expr(
                            package, module, expr, scopes,
                        );
                    }
                    _ => {}
                }
            }
            dependency_member_completion_binding_in_expr(
                package,
                module,
                expr,
                source,
                offset,
                kind,
                scopes,
                iterable_scopes,
            )
        }
        ql_ast::ExprKind::Integer(_)
        | ql_ast::ExprKind::String { .. }
        | ql_ast::ExprKind::Bool(_)
        | ql_ast::ExprKind::NoneLiteral => None,
        ql_ast::ExprKind::SizeOf { .. } => None,
    }
}

fn dependency_member_completion_binding_matches(
    binding: &DependencyStructBinding,
    source: &str,
    field_name: &str,
    field_span: Span,
    offset: usize,
    kind: DependencyMemberCompletionKind,
) -> bool {
    if !dependency_struct_field_completion_span_contains(field_span, offset) {
        return false;
    }
    let field_prefix_match = binding
        .fields
        .keys()
        .any(|name| name.starts_with(field_name));
    let method_prefix_match = binding
        .methods
        .keys()
        .any(|name| name.starts_with(field_name));
    let next_non_whitespace = source
        .get(field_span.end..)
        .and_then(|suffix| suffix.chars().find(|ch| !ch.is_whitespace()));
    match kind {
        DependencyMemberCompletionKind::Field => {
            field_prefix_match && next_non_whitespace != Some('(')
        }
        DependencyMemberCompletionKind::Method => {
            method_prefix_match && (next_non_whitespace == Some('(') || !field_prefix_match)
        }
        DependencyMemberCompletionKind::FieldReceiver => next_non_whitespace != Some('('),
        DependencyMemberCompletionKind::MethodReceiver => next_non_whitespace == Some('('),
        DependencyMemberCompletionKind::ValueType => false,
    }
}

pub(crate) fn dependency_question_wrapped_field_reference_in_module(
    module: &ql_ast::Module,
    offset: usize,
) -> bool {
    module.items.iter().any(|item| {
        dependency_question_wrapped_reference_in_item(
            item,
            offset,
            DependencyQuestionWrappedReferenceKind::Field,
        )
    })
}

pub(crate) fn dependency_question_wrapped_method_reference_in_module(
    module: &ql_ast::Module,
    offset: usize,
) -> bool {
    module.items.iter().any(|item| {
        dependency_question_wrapped_reference_in_item(
            item,
            offset,
            DependencyQuestionWrappedReferenceKind::Method,
        )
    })
}

pub(crate) fn dependency_question_wrapped_field_reference_in_broken_source(
    source: &str,
    offset: usize,
) -> bool {
    let site = match dependency_member_site_in_broken_source(source, offset) {
        Some(site) if site.member_kind == BrokenSourceValueSegmentKind::Field => site,
        _ => return false,
    };
    dependency_immediate_member_receiver_is_question_unwrapped(&site)
        || dependency_broken_source_field_reference_has_trailing_question(source, offset)
}

pub(crate) fn dependency_question_wrapped_method_reference_in_broken_source(
    source: &str,
    offset: usize,
) -> bool {
    let (tokens, member_index) =
        match dependency_member_tokens_and_index_in_broken_source(source, offset) {
            Some(value) => value,
            None => return false,
        };
    if tokens.get(member_index + 1).map(|token| token.kind) != Some(TokenKind::LParen) {
        return false;
    }
    token_index_after_balanced_parens(&tokens, member_index + 1)
        .and_then(|index| tokens.get(index))
        .map(|token| token.kind)
        == Some(TokenKind::Question)
}

fn dependency_immediate_member_receiver_is_question_unwrapped(
    site: &BrokenSourceDependencyMemberSite,
) -> bool {
    site.receiver_candidate
        .segments
        .last()
        .map(|segment| segment.question_unwrap)
        .unwrap_or(site.receiver_candidate.root_question_unwrap)
}

fn dependency_broken_source_field_reference_has_trailing_question(
    source: &str,
    offset: usize,
) -> bool {
    let (tokens, member_index) =
        match dependency_member_tokens_and_index_in_broken_source(source, offset) {
            Some(value) => value,
            None => return false,
        };
    tokens.get(member_index + 1).map(|token| token.kind) == Some(TokenKind::Question)
}

fn dependency_member_tokens_and_index_in_broken_source(
    source: &str,
    offset: usize,
) -> Option<(Vec<Token>, usize)> {
    let (tokens, _) = lex(source);
    let member_index = tokens.iter().enumerate().find_map(|(index, token)| {
        (token.kind == TokenKind::Ident
            && dependency_struct_field_completion_span_contains(token.span, offset))
        .then_some(index)
    })?;
    Some((tokens, member_index))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DependencyQuestionWrappedReferenceKind {
    Field,
    Method,
}

fn dependency_question_wrapped_reference_in_item(
    item: &ql_ast::Item,
    offset: usize,
    kind: DependencyQuestionWrappedReferenceKind,
) -> bool {
    match &item.kind {
        ql_ast::ItemKind::Function(function) => function
            .body
            .as_ref()
            .is_some_and(|body| dependency_question_wrapped_reference_in_block(body, offset, kind)),
        ql_ast::ItemKind::Const(global) | ql_ast::ItemKind::Static(global) => {
            dependency_question_wrapped_reference_in_expr(&global.value, offset, kind)
        }
        ql_ast::ItemKind::Impl(block) => block.methods.iter().any(|method| {
            method.body.as_ref().is_some_and(|body| {
                dependency_question_wrapped_reference_in_block(body, offset, kind)
            })
        }),
        ql_ast::ItemKind::Extend(block) => block.methods.iter().any(|method| {
            method.body.as_ref().is_some_and(|body| {
                dependency_question_wrapped_reference_in_block(body, offset, kind)
            })
        }),
        _ => false,
    }
}

fn dependency_question_wrapped_reference_in_block(
    block: &ql_ast::Block,
    offset: usize,
    kind: DependencyQuestionWrappedReferenceKind,
) -> bool {
    block
        .statements
        .iter()
        .any(|stmt| dependency_question_wrapped_reference_in_stmt(stmt, offset, kind))
        || block
            .tail
            .as_ref()
            .is_some_and(|expr| dependency_question_wrapped_reference_in_expr(expr, offset, kind))
}

fn dependency_question_wrapped_reference_in_stmt(
    stmt: &ql_ast::Stmt,
    offset: usize,
    kind: DependencyQuestionWrappedReferenceKind,
) -> bool {
    match &stmt.kind {
        ql_ast::StmtKind::Let { value, .. }
        | ql_ast::StmtKind::Return(Some(value))
        | ql_ast::StmtKind::Defer(value)
        | ql_ast::StmtKind::Expr { expr: value, .. } => {
            dependency_question_wrapped_reference_in_expr(value, offset, kind)
        }
        ql_ast::StmtKind::While { condition, body } => {
            dependency_question_wrapped_reference_in_expr(condition, offset, kind)
                || dependency_question_wrapped_reference_in_block(body, offset, kind)
        }
        ql_ast::StmtKind::Loop { body } => {
            dependency_question_wrapped_reference_in_block(body, offset, kind)
        }
        ql_ast::StmtKind::For { iterable, body, .. } => {
            dependency_question_wrapped_reference_in_expr(iterable, offset, kind)
                || dependency_question_wrapped_reference_in_block(body, offset, kind)
        }
        ql_ast::StmtKind::Return(None) | ql_ast::StmtKind::Break | ql_ast::StmtKind::Continue => {
            false
        }
    }
}

fn dependency_question_wrapped_reference_in_expr(
    expr: &ql_ast::Expr,
    offset: usize,
    kind: DependencyQuestionWrappedReferenceKind,
) -> bool {
    match &expr.kind {
        ql_ast::ExprKind::Go(call) => {
            dependency_question_wrapped_reference_in_expr(call, offset, kind)
        }
        ql_ast::ExprKind::Scope(block) => {
            dependency_question_wrapped_reference_in_block(block, offset, kind)
        }
        ql_ast::ExprKind::Tuple(items) | ql_ast::ExprKind::Array(items) => items
            .iter()
            .any(|item| dependency_question_wrapped_reference_in_expr(item, offset, kind)),
        ql_ast::ExprKind::RepeatArray { value, .. } => {
            dependency_question_wrapped_reference_in_expr(value, offset, kind)
        }
        ql_ast::ExprKind::Cast { expr, .. } => {
            dependency_question_wrapped_reference_in_expr(expr, offset, kind)
        }
        ql_ast::ExprKind::Block(block) | ql_ast::ExprKind::Unsafe(block) => {
            dependency_question_wrapped_reference_in_block(block, offset, kind)
        }
        ql_ast::ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => {
            dependency_question_wrapped_reference_in_expr(condition, offset, kind)
                || dependency_question_wrapped_reference_in_block(then_branch, offset, kind)
                || else_branch.as_ref().is_some_and(|expr| {
                    dependency_question_wrapped_reference_in_expr(expr, offset, kind)
                })
        }
        ql_ast::ExprKind::Match { value, arms } => {
            dependency_question_wrapped_reference_in_expr(value, offset, kind)
                || arms.iter().any(|arm| {
                    arm.guard.as_ref().is_some_and(|guard| {
                        dependency_question_wrapped_reference_in_expr(guard, offset, kind)
                    }) || dependency_question_wrapped_reference_in_expr(&arm.body, offset, kind)
                })
        }
        ql_ast::ExprKind::Closure { body, .. } => {
            dependency_question_wrapped_reference_in_expr(body, offset, kind)
        }
        ql_ast::ExprKind::Call { callee, args } => {
            dependency_question_wrapped_reference_in_expr(callee, offset, kind)
                || args.iter().any(|arg| match arg {
                    ql_ast::CallArg::Positional(expr) => {
                        dependency_question_wrapped_reference_in_expr(expr, offset, kind)
                    }
                    ql_ast::CallArg::Named { value, .. } => {
                        dependency_question_wrapped_reference_in_expr(value, offset, kind)
                    }
                })
        }
        ql_ast::ExprKind::Member { object, .. } => {
            dependency_question_wrapped_reference_in_expr(object, offset, kind)
        }
        ql_ast::ExprKind::Question(inner) => {
            dependency_question_wrapped_reference_matches(inner, offset, kind)
                || dependency_question_wrapped_reference_in_expr(inner, offset, kind)
        }
        ql_ast::ExprKind::Bracket { target, items } => {
            dependency_question_wrapped_reference_in_expr(target, offset, kind)
                || items
                    .iter()
                    .any(|item| dependency_question_wrapped_reference_in_expr(item, offset, kind))
        }
        ql_ast::ExprKind::StructLiteral { fields, .. } => fields.iter().any(|field| {
            field.value.as_ref().is_some_and(|value| {
                dependency_question_wrapped_reference_in_expr(value, offset, kind)
            })
        }),
        ql_ast::ExprKind::Binary { left, right, .. } => {
            dependency_question_wrapped_reference_in_expr(left, offset, kind)
                || dependency_question_wrapped_reference_in_expr(right, offset, kind)
        }
        ql_ast::ExprKind::Unary { expr, .. } => {
            dependency_question_wrapped_reference_in_expr(expr, offset, kind)
        }
        ql_ast::ExprKind::Name(_)
        | ql_ast::ExprKind::Integer(_)
        | ql_ast::ExprKind::String { .. }
        | ql_ast::ExprKind::Bool(_)
        | ql_ast::ExprKind::NoneLiteral => false,
        ql_ast::ExprKind::SizeOf { .. } => false,
    }
}

fn dependency_question_wrapped_reference_matches(
    expr: &ql_ast::Expr,
    offset: usize,
    kind: DependencyQuestionWrappedReferenceKind,
) -> bool {
    match kind {
        DependencyQuestionWrappedReferenceKind::Field => {
            matches!(&expr.kind, ql_ast::ExprKind::Member { field_span, .. } if field_span.contains(offset))
        }
        DependencyQuestionWrappedReferenceKind::Method => matches!(
            &expr.kind,
            ql_ast::ExprKind::Call { callee, .. }
                if matches!(
                    &callee.kind,
                    ql_ast::ExprKind::Member { field_span, .. } if field_span.contains(offset)
                )
        ),
    }
}
