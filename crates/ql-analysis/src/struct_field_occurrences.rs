//! Collecting struct-field occurrences for dependency references.

use std::collections::HashMap;

use ql_ast::ItemKind as AstItemKind;
use ql_span::Span;

use crate::binding::{
    bind_dependency_struct_param, bind_dependency_struct_pattern,
    dependency_struct_binding_for_expr, dependency_struct_binding_for_type_expr,
    dependency_struct_element_binding_for_iterable_expr,
    dependency_struct_import_binding_for_local_name,
};
use crate::binding_value::{
    bind_dependency_iterable_closure_param, bind_dependency_iterable_let,
    bind_dependency_iterable_param, bind_dependency_struct_closure_param,
    bind_dependency_struct_let, bind_dependency_struct_match_pattern,
    push_dependency_struct_field_occurrence_for_binding, shadow_dependency_iterable_pattern,
};
use crate::dependency_semantic::dependency_struct_field_detail;
use crate::types::{
    DependencyIterableScopes, DependencyStructBinding, DependencyStructFieldOccurrence,
    PackageAnalysis,
};
pub(crate) fn collect_dependency_struct_field_occurrences_in_item(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    item: &ql_ast::Item,
    scopes: &mut Vec<HashMap<String, DependencyStructBinding>>,
    iterable_scopes: &mut DependencyIterableScopes,
    occurrences: &mut Vec<DependencyStructFieldOccurrence>,
) {
    match &item.kind {
        AstItemKind::Function(function) => {
            if let Some(body) = &function.body {
                scopes.push(HashMap::new());
                iterable_scopes.push(HashMap::new());
                for param in &function.params {
                    bind_dependency_struct_param(package, module, param, None, scopes);
                    bind_dependency_iterable_param(param, iterable_scopes);
                }
                collect_dependency_struct_field_occurrences_in_block(
                    package,
                    module,
                    body,
                    scopes,
                    iterable_scopes,
                    occurrences,
                );
                iterable_scopes.pop();
                scopes.pop();
            }
        }
        AstItemKind::Const(global) | AstItemKind::Static(global) => {
            collect_dependency_struct_field_occurrences_in_expr(
                package,
                module,
                &global.value,
                scopes,
                iterable_scopes,
                occurrences,
            );
        }
        AstItemKind::Struct(struct_decl) => {
            for field in &struct_decl.fields {
                if let Some(default) = &field.default {
                    collect_dependency_struct_field_occurrences_in_expr(
                        package,
                        module,
                        default,
                        scopes,
                        iterable_scopes,
                        occurrences,
                    );
                }
            }
        }
        AstItemKind::Trait(trait_decl) => {
            for method in &trait_decl.methods {
                if let Some(body) = &method.body {
                    scopes.push(HashMap::new());
                    iterable_scopes.push(HashMap::new());
                    for param in &method.params {
                        bind_dependency_struct_param(package, module, param, None, scopes);
                        bind_dependency_iterable_param(param, iterable_scopes);
                    }
                    collect_dependency_struct_field_occurrences_in_block(
                        package,
                        module,
                        body,
                        scopes,
                        iterable_scopes,
                        occurrences,
                    );
                    iterable_scopes.pop();
                    scopes.pop();
                }
            }
        }
        AstItemKind::Impl(impl_block) => {
            let receiver_binding =
                dependency_struct_binding_for_type_expr(package, module, &impl_block.target);
            for method in &impl_block.methods {
                if let Some(body) = &method.body {
                    scopes.push(HashMap::new());
                    iterable_scopes.push(HashMap::new());
                    for param in &method.params {
                        bind_dependency_struct_param(
                            package,
                            module,
                            param,
                            receiver_binding.as_ref(),
                            scopes,
                        );
                        bind_dependency_iterable_param(param, iterable_scopes);
                    }
                    collect_dependency_struct_field_occurrences_in_block(
                        package,
                        module,
                        body,
                        scopes,
                        iterable_scopes,
                        occurrences,
                    );
                    iterable_scopes.pop();
                    scopes.pop();
                }
            }
        }
        AstItemKind::Extend(extend_block) => {
            let receiver_binding =
                dependency_struct_binding_for_type_expr(package, module, &extend_block.target);
            for method in &extend_block.methods {
                if let Some(body) = &method.body {
                    scopes.push(HashMap::new());
                    iterable_scopes.push(HashMap::new());
                    for param in &method.params {
                        bind_dependency_struct_param(
                            package,
                            module,
                            param,
                            receiver_binding.as_ref(),
                            scopes,
                        );
                        bind_dependency_iterable_param(param, iterable_scopes);
                    }
                    collect_dependency_struct_field_occurrences_in_block(
                        package,
                        module,
                        body,
                        scopes,
                        iterable_scopes,
                        occurrences,
                    );
                    iterable_scopes.pop();
                    scopes.pop();
                }
            }
        }
        AstItemKind::TypeAlias(_) | AstItemKind::Enum(_) | AstItemKind::ExternBlock(_) => {}
    }
}

fn collect_dependency_struct_field_occurrences_in_block(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    block: &ql_ast::Block,
    scopes: &mut Vec<HashMap<String, DependencyStructBinding>>,
    iterable_scopes: &mut DependencyIterableScopes,
    occurrences: &mut Vec<DependencyStructFieldOccurrence>,
) {
    scopes.push(HashMap::new());
    iterable_scopes.push(HashMap::new());
    for stmt in &block.statements {
        collect_dependency_struct_field_occurrences_in_stmt(
            package,
            module,
            stmt,
            scopes,
            iterable_scopes,
            occurrences,
        );
    }
    if let Some(tail) = &block.tail {
        collect_dependency_struct_field_occurrences_in_expr(
            package,
            module,
            tail,
            scopes,
            iterable_scopes,
            occurrences,
        );
    }
    iterable_scopes.pop();
    scopes.pop();
}

fn collect_dependency_struct_field_occurrences_in_stmt(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    stmt: &ql_ast::Stmt,
    scopes: &mut Vec<HashMap<String, DependencyStructBinding>>,
    iterable_scopes: &mut DependencyIterableScopes,
    occurrences: &mut Vec<DependencyStructFieldOccurrence>,
) {
    match &stmt.kind {
        ql_ast::StmtKind::Let {
            pattern, ty, value, ..
        } => {
            collect_dependency_struct_field_occurrences_in_pattern(
                package,
                module,
                pattern,
                occurrences,
            );
            collect_dependency_struct_field_occurrences_in_expr(
                package,
                module,
                value,
                scopes,
                iterable_scopes,
                occurrences,
            );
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
        }
        ql_ast::StmtKind::Return(Some(expr))
        | ql_ast::StmtKind::Defer(expr)
        | ql_ast::StmtKind::Expr { expr, .. } => {
            collect_dependency_struct_field_occurrences_in_expr(
                package,
                module,
                expr,
                scopes,
                iterable_scopes,
                occurrences,
            );
        }
        ql_ast::StmtKind::While { condition, body } => {
            collect_dependency_struct_field_occurrences_in_expr(
                package,
                module,
                condition,
                scopes,
                iterable_scopes,
                occurrences,
            );
            collect_dependency_struct_field_occurrences_in_block(
                package,
                module,
                body,
                scopes,
                iterable_scopes,
                occurrences,
            );
        }
        ql_ast::StmtKind::Loop { body } => {
            collect_dependency_struct_field_occurrences_in_block(
                package,
                module,
                body,
                scopes,
                iterable_scopes,
                occurrences,
            );
        }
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
            collect_dependency_struct_field_occurrences_in_pattern(
                package,
                module,
                pattern,
                occurrences,
            );
            collect_dependency_struct_field_occurrences_in_expr(
                package,
                module,
                iterable,
                scopes,
                iterable_scopes,
                occurrences,
            );
            scopes.push(HashMap::new());
            iterable_scopes.push(HashMap::new());
            if let Some(binding) = &iterable_binding {
                bind_dependency_struct_pattern(package, pattern, binding, scopes);
            }
            shadow_dependency_iterable_pattern(pattern, iterable_scopes);
            collect_dependency_struct_field_occurrences_in_block(
                package,
                module,
                body,
                scopes,
                iterable_scopes,
                occurrences,
            );
            iterable_scopes.pop();
            scopes.pop();
        }
        ql_ast::StmtKind::Return(None) | ql_ast::StmtKind::Break | ql_ast::StmtKind::Continue => {}
    }
}

fn collect_dependency_struct_field_occurrences_in_pattern(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    pattern: &ql_ast::Pattern,
    occurrences: &mut Vec<DependencyStructFieldOccurrence>,
) {
    match &pattern.kind {
        ql_ast::PatternKind::Tuple(items)
        | ql_ast::PatternKind::Array(items)
        | ql_ast::PatternKind::TupleStruct { items, .. } => {
            for item in items {
                collect_dependency_struct_field_occurrences_in_pattern(
                    package,
                    module,
                    item,
                    occurrences,
                );
            }
        }
        ql_ast::PatternKind::Struct { path, fields, .. } => {
            for field in fields {
                push_dependency_struct_field_occurrence_for_path(
                    package,
                    module,
                    path,
                    &field.name,
                    field.name_span,
                    occurrences,
                );
                if let Some(pattern) = &field.pattern {
                    collect_dependency_struct_field_occurrences_in_pattern(
                        package,
                        module,
                        pattern,
                        occurrences,
                    );
                }
            }
        }
        ql_ast::PatternKind::Name(_)
        | ql_ast::PatternKind::Path(_)
        | ql_ast::PatternKind::Integer(_)
        | ql_ast::PatternKind::String(_)
        | ql_ast::PatternKind::Bool(_)
        | ql_ast::PatternKind::NoneLiteral
        | ql_ast::PatternKind::Range { .. }
        | ql_ast::PatternKind::Wildcard => {}
        ql_ast::PatternKind::Or(alternatives) => {
            for alternative in alternatives {
                collect_dependency_struct_field_occurrences_in_pattern(
                    package,
                    module,
                    alternative,
                    occurrences,
                );
            }
        }
    }
}

fn collect_dependency_struct_field_occurrences_in_expr(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    expr: &ql_ast::Expr,
    scopes: &mut Vec<HashMap<String, DependencyStructBinding>>,
    iterable_scopes: &mut DependencyIterableScopes,
    occurrences: &mut Vec<DependencyStructFieldOccurrence>,
) {
    match &expr.kind {
        // `go`/`scope` 自 S1.5 起是普通可达表达式；不递归会让并发体里的
        // 依赖结构体字段出现位置（跨包 rename/references 的依据）漏掉。
        ql_ast::ExprKind::Go(call) => collect_dependency_struct_field_occurrences_in_expr(
            package,
            module,
            call,
            scopes,
            iterable_scopes,
            occurrences,
        ),
        ql_ast::ExprKind::Scope(block) => collect_dependency_struct_field_occurrences_in_block(
            package,
            module,
            block,
            scopes,
            iterable_scopes,
            occurrences,
        ),
        ql_ast::ExprKind::Tuple(items) | ql_ast::ExprKind::Array(items) => {
            for item in items {
                collect_dependency_struct_field_occurrences_in_expr(
                    package,
                    module,
                    item,
                    scopes,
                    iterable_scopes,
                    occurrences,
                );
            }
        }
        ql_ast::ExprKind::RepeatArray { value, .. } => {
            collect_dependency_struct_field_occurrences_in_expr(
                package,
                module,
                value,
                scopes,
                iterable_scopes,
                occurrences,
            );
        }
        ql_ast::ExprKind::Cast { expr, .. } => {
            collect_dependency_struct_field_occurrences_in_expr(
                package,
                module,
                expr,
                scopes,
                iterable_scopes,
                occurrences,
            );
        }
        ql_ast::ExprKind::Block(block) | ql_ast::ExprKind::Unsafe(block) => {
            collect_dependency_struct_field_occurrences_in_block(
                package,
                module,
                block,
                scopes,
                iterable_scopes,
                occurrences,
            );
        }
        ql_ast::ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => {
            collect_dependency_struct_field_occurrences_in_expr(
                package,
                module,
                condition,
                scopes,
                iterable_scopes,
                occurrences,
            );
            collect_dependency_struct_field_occurrences_in_block(
                package,
                module,
                then_branch,
                scopes,
                iterable_scopes,
                occurrences,
            );
            if let Some(expr) = else_branch {
                collect_dependency_struct_field_occurrences_in_expr(
                    package,
                    module,
                    expr,
                    scopes,
                    iterable_scopes,
                    occurrences,
                );
            }
        }
        ql_ast::ExprKind::Match { value, arms } => {
            collect_dependency_struct_field_occurrences_in_expr(
                package,
                module,
                value,
                scopes,
                iterable_scopes,
                occurrences,
            );
            let value_binding = dependency_struct_binding_for_expr(package, module, value, scopes);
            for arm in arms {
                scopes.push(HashMap::new());
                iterable_scopes.push(HashMap::new());
                if let Some(binding) = &value_binding {
                    bind_dependency_struct_match_pattern(package, &arm.pattern, binding, scopes);
                }
                shadow_dependency_iterable_pattern(&arm.pattern, iterable_scopes);
                collect_dependency_struct_field_occurrences_in_pattern(
                    package,
                    module,
                    &arm.pattern,
                    occurrences,
                );
                if let Some(guard) = &arm.guard {
                    collect_dependency_struct_field_occurrences_in_expr(
                        package,
                        module,
                        guard,
                        scopes,
                        iterable_scopes,
                        occurrences,
                    );
                }
                collect_dependency_struct_field_occurrences_in_expr(
                    package,
                    module,
                    &arm.body,
                    scopes,
                    iterable_scopes,
                    occurrences,
                );
                iterable_scopes.pop();
                scopes.pop();
            }
        }
        ql_ast::ExprKind::Closure { params, body, .. } => {
            scopes.push(HashMap::new());
            iterable_scopes.push(HashMap::new());
            for param in params {
                bind_dependency_struct_closure_param(package, module, param, scopes);
                bind_dependency_iterable_closure_param(param, iterable_scopes);
            }
            collect_dependency_struct_field_occurrences_in_expr(
                package,
                module,
                body,
                scopes,
                iterable_scopes,
                occurrences,
            );
            iterable_scopes.pop();
            scopes.pop();
        }
        ql_ast::ExprKind::Call { callee, args } => {
            match &callee.kind {
                ql_ast::ExprKind::Member { object, .. } => {
                    collect_dependency_struct_field_occurrences_in_expr(
                        package,
                        module,
                        object,
                        scopes,
                        iterable_scopes,
                        occurrences,
                    );
                }
                _ => {
                    collect_dependency_struct_field_occurrences_in_expr(
                        package,
                        module,
                        callee,
                        scopes,
                        iterable_scopes,
                        occurrences,
                    );
                }
            }
            for arg in args {
                match arg {
                    ql_ast::CallArg::Positional(expr) => {
                        collect_dependency_struct_field_occurrences_in_expr(
                            package,
                            module,
                            expr,
                            scopes,
                            iterable_scopes,
                            occurrences,
                        );
                    }
                    ql_ast::CallArg::Named { value, .. } => {
                        collect_dependency_struct_field_occurrences_in_expr(
                            package,
                            module,
                            value,
                            scopes,
                            iterable_scopes,
                            occurrences,
                        );
                    }
                }
            }
        }
        ql_ast::ExprKind::Member {
            object,
            field,
            field_span,
        } => {
            collect_dependency_struct_field_occurrences_in_expr(
                package,
                module,
                object,
                scopes,
                iterable_scopes,
                occurrences,
            );
            if let Some(binding) =
                dependency_struct_binding_for_expr(package, module, object, scopes)
            {
                push_dependency_struct_field_occurrence_for_binding(
                    &binding,
                    field,
                    *field_span,
                    occurrences,
                );
            }
        }
        ql_ast::ExprKind::Question(object) => {
            collect_dependency_struct_field_occurrences_in_expr(
                package,
                module,
                object,
                scopes,
                iterable_scopes,
                occurrences,
            );
        }
        ql_ast::ExprKind::Bracket { target, items } => {
            collect_dependency_struct_field_occurrences_in_expr(
                package,
                module,
                target,
                scopes,
                iterable_scopes,
                occurrences,
            );
            for item in items {
                collect_dependency_struct_field_occurrences_in_expr(
                    package,
                    module,
                    item,
                    scopes,
                    iterable_scopes,
                    occurrences,
                );
            }
        }
        ql_ast::ExprKind::StructLiteral { path, fields } => {
            for field in fields {
                push_dependency_struct_field_occurrence_for_path(
                    package,
                    module,
                    path,
                    &field.name,
                    field.name_span,
                    occurrences,
                );
                if let Some(value) = &field.value {
                    collect_dependency_struct_field_occurrences_in_expr(
                        package,
                        module,
                        value,
                        scopes,
                        iterable_scopes,
                        occurrences,
                    );
                }
            }
        }
        ql_ast::ExprKind::Binary { left, right, .. } => {
            collect_dependency_struct_field_occurrences_in_expr(
                package,
                module,
                left,
                scopes,
                iterable_scopes,
                occurrences,
            );
            collect_dependency_struct_field_occurrences_in_expr(
                package,
                module,
                right,
                scopes,
                iterable_scopes,
                occurrences,
            );
        }
        ql_ast::ExprKind::Unary { expr, .. } => {
            collect_dependency_struct_field_occurrences_in_expr(
                package,
                module,
                expr,
                scopes,
                iterable_scopes,
                occurrences,
            );
        }
        ql_ast::ExprKind::Name(_)
        | ql_ast::ExprKind::Integer(_)
        | ql_ast::ExprKind::String { .. }
        | ql_ast::ExprKind::Bool(_)
        | ql_ast::ExprKind::NoneLiteral => {}
        ql_ast::ExprKind::SizeOf { .. } => {},
    }
}

fn push_dependency_struct_field_occurrence_for_path(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    path: &ql_ast::Path,
    field_name: &str,
    field_span: Span,
    occurrences: &mut Vec<DependencyStructFieldOccurrence>,
) {
    let Some(root_name) = path.segments.first() else {
        return;
    };
    let Some((dependency, symbol)) =
        dependency_struct_import_binding_for_local_name(package, module, root_name)
    else {
        return;
    };
    let Some(field) = dependency.struct_field_for(symbol, field_name) else {
        return;
    };
    let Some(definition_span) =
        dependency.artifact_source_span(&symbol.source_path, field.name_span)
    else {
        return;
    };
    occurrences.push(DependencyStructFieldOccurrence {
        reference_span: field_span,
        package_name: dependency.artifact.package_name.clone(),
        manifest_path: dependency.manifest.manifest_path.clone(),
        source_path: symbol.source_path.clone(),
        struct_name: symbol.name.clone(),
        name: field.name.clone(),
        detail: dependency_struct_field_detail(field),
        path: dependency.interface_path.clone(),
        definition_span,
    });
}
