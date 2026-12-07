//! Collecting method and value occurrences for dependency references.

use std::collections::HashMap;

use ql_ast::ItemKind as AstItemKind;

use crate::binding::{
    bind_dependency_struct_param, bind_dependency_struct_pattern,
    dependency_struct_binding_for_call_expr, dependency_struct_binding_for_expr,
    dependency_struct_binding_for_question_expr, dependency_struct_binding_for_type_expr,
    dependency_struct_element_binding_for_iterable_expr,
};
use crate::binding_value::{
    bind_dependency_iterable_closure_param, bind_dependency_iterable_let,
    bind_dependency_iterable_param, bind_dependency_struct_closure_param,
    bind_dependency_struct_let, bind_dependency_struct_match_pattern,
    bind_dependency_value_closure_param, bind_dependency_value_let,
    bind_dependency_value_match_pattern, bind_dependency_value_param,
    bind_dependency_value_pattern, dependency_value_binding_for_name,
    push_dependency_indexed_value_root_occurrence_for_bracket_target,
    push_dependency_method_occurrence_for_binding, push_dependency_value_occurrence,
    push_dependency_value_root_occurrence, shadow_dependency_iterable_pattern,
};
use crate::occurrences::push_dependency_value_root_occurrence_for_path;
use crate::query::SymbolKind;
use crate::types::{
    DependencyIterableScopes, DependencyMethodOccurrence, DependencyStructBinding,
    DependencyValueBinding, DependencyValueOccurrence, PackageAnalysis,
};
pub(crate) fn collect_dependency_method_occurrences_in_item(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    item: &ql_ast::Item,
    scopes: &mut Vec<HashMap<String, DependencyStructBinding>>,
    iterable_scopes: &mut DependencyIterableScopes,
    occurrences: &mut Vec<DependencyMethodOccurrence>,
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
                collect_dependency_method_occurrences_in_block(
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
            collect_dependency_method_occurrences_in_expr(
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
                    collect_dependency_method_occurrences_in_expr(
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
                    collect_dependency_method_occurrences_in_block(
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
                    collect_dependency_method_occurrences_in_block(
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
                    collect_dependency_method_occurrences_in_block(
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

fn collect_dependency_method_occurrences_in_block(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    block: &ql_ast::Block,
    scopes: &mut Vec<HashMap<String, DependencyStructBinding>>,
    iterable_scopes: &mut DependencyIterableScopes,
    occurrences: &mut Vec<DependencyMethodOccurrence>,
) {
    scopes.push(HashMap::new());
    iterable_scopes.push(HashMap::new());
    for stmt in &block.statements {
        collect_dependency_method_occurrences_in_stmt(
            package,
            module,
            stmt,
            scopes,
            iterable_scopes,
            occurrences,
        );
    }
    if let Some(tail) = &block.tail {
        collect_dependency_method_occurrences_in_expr(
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

fn collect_dependency_method_occurrences_in_stmt(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    stmt: &ql_ast::Stmt,
    scopes: &mut Vec<HashMap<String, DependencyStructBinding>>,
    iterable_scopes: &mut DependencyIterableScopes,
    occurrences: &mut Vec<DependencyMethodOccurrence>,
) {
    match &stmt.kind {
        ql_ast::StmtKind::Let {
            pattern, ty, value, ..
        } => {
            collect_dependency_method_occurrences_in_expr(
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
            collect_dependency_method_occurrences_in_expr(
                package,
                module,
                expr,
                scopes,
                iterable_scopes,
                occurrences,
            );
        }
        ql_ast::StmtKind::While { condition, body } => {
            collect_dependency_method_occurrences_in_expr(
                package,
                module,
                condition,
                scopes,
                iterable_scopes,
                occurrences,
            );
            collect_dependency_method_occurrences_in_block(
                package,
                module,
                body,
                scopes,
                iterable_scopes,
                occurrences,
            );
        }
        ql_ast::StmtKind::Loop { body } => {
            collect_dependency_method_occurrences_in_block(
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
            collect_dependency_method_occurrences_in_expr(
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
            collect_dependency_method_occurrences_in_block(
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

fn collect_dependency_method_occurrences_in_expr(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    expr: &ql_ast::Expr,
    scopes: &mut Vec<HashMap<String, DependencyStructBinding>>,
    iterable_scopes: &mut DependencyIterableScopes,
    occurrences: &mut Vec<DependencyMethodOccurrence>,
) {
    match &expr.kind {
        // `go`/`scope` 自 S1.5 起是普通可达表达式；不递归会让并发体里的
        // 依赖方法出现位置（跨包 rename/references 的依据）漏掉。
        ql_ast::ExprKind::Go(call) => collect_dependency_method_occurrences_in_expr(
            package,
            module,
            call,
            scopes,
            iterable_scopes,
            occurrences,
        ),
        ql_ast::ExprKind::Scope(block) => collect_dependency_method_occurrences_in_block(
            package,
            module,
            block,
            scopes,
            iterable_scopes,
            occurrences,
        ),
        ql_ast::ExprKind::Tuple(items) | ql_ast::ExprKind::Array(items) => {
            for item in items {
                collect_dependency_method_occurrences_in_expr(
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
            collect_dependency_method_occurrences_in_expr(
                package,
                module,
                value,
                scopes,
                iterable_scopes,
                occurrences,
            );
        }
        ql_ast::ExprKind::Cast { expr, .. } => {
            collect_dependency_method_occurrences_in_expr(
                package,
                module,
                expr,
                scopes,
                iterable_scopes,
                occurrences,
            );
        }
        ql_ast::ExprKind::Block(block) | ql_ast::ExprKind::Unsafe(block) => {
            collect_dependency_method_occurrences_in_block(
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
            collect_dependency_method_occurrences_in_expr(
                package,
                module,
                condition,
                scopes,
                iterable_scopes,
                occurrences,
            );
            collect_dependency_method_occurrences_in_block(
                package,
                module,
                then_branch,
                scopes,
                iterable_scopes,
                occurrences,
            );
            if let Some(expr) = else_branch {
                collect_dependency_method_occurrences_in_expr(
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
            collect_dependency_method_occurrences_in_expr(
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
                if let Some(guard) = &arm.guard {
                    collect_dependency_method_occurrences_in_expr(
                        package,
                        module,
                        guard,
                        scopes,
                        iterable_scopes,
                        occurrences,
                    );
                }
                collect_dependency_method_occurrences_in_expr(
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
            collect_dependency_method_occurrences_in_expr(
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
                ql_ast::ExprKind::Member {
                    object,
                    field,
                    field_span,
                } => {
                    collect_dependency_method_occurrences_in_expr(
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
                        push_dependency_method_occurrence_for_binding(
                            &binding,
                            field,
                            *field_span,
                            occurrences,
                        );
                    }
                }
                _ => {
                    collect_dependency_method_occurrences_in_expr(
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
                        collect_dependency_method_occurrences_in_expr(
                            package,
                            module,
                            expr,
                            scopes,
                            iterable_scopes,
                            occurrences,
                        );
                    }
                    ql_ast::CallArg::Named { value, .. } => {
                        collect_dependency_method_occurrences_in_expr(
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
        ql_ast::ExprKind::Member { object, .. } => {
            collect_dependency_method_occurrences_in_expr(
                package,
                module,
                object,
                scopes,
                iterable_scopes,
                occurrences,
            );
        }
        ql_ast::ExprKind::Bracket { target, items } => {
            collect_dependency_method_occurrences_in_expr(
                package,
                module,
                target,
                scopes,
                iterable_scopes,
                occurrences,
            );
            for item in items {
                collect_dependency_method_occurrences_in_expr(
                    package,
                    module,
                    item,
                    scopes,
                    iterable_scopes,
                    occurrences,
                );
            }
        }
        ql_ast::ExprKind::StructLiteral { fields, .. } => {
            for field in fields {
                if let Some(value) = &field.value {
                    collect_dependency_method_occurrences_in_expr(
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
            collect_dependency_method_occurrences_in_expr(
                package,
                module,
                left,
                scopes,
                iterable_scopes,
                occurrences,
            );
            collect_dependency_method_occurrences_in_expr(
                package,
                module,
                right,
                scopes,
                iterable_scopes,
                occurrences,
            );
        }
        ql_ast::ExprKind::Unary { expr, .. } | ql_ast::ExprKind::Question(expr) => {
            collect_dependency_method_occurrences_in_expr(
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

pub(crate) fn collect_dependency_value_occurrences_in_item(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    item: &ql_ast::Item,
    binding_scopes: &mut Vec<HashMap<String, DependencyStructBinding>>,
    iterable_scopes: &mut DependencyIterableScopes,
    value_scopes: &mut Vec<HashMap<String, DependencyValueBinding>>,
    occurrences: &mut Vec<DependencyValueOccurrence>,
) {
    match &item.kind {
        AstItemKind::Function(function) => collect_dependency_value_occurrences_in_function(
            package,
            module,
            function,
            None,
            binding_scopes,
            iterable_scopes,
            value_scopes,
            occurrences,
        ),
        AstItemKind::Const(global) | AstItemKind::Static(global) => {
            collect_dependency_value_occurrences_in_expr(
                package,
                module,
                &global.value,
                binding_scopes,
                iterable_scopes,
                value_scopes,
                occurrences,
            );
        }
        AstItemKind::Struct(struct_decl) => {
            for field in &struct_decl.fields {
                if let Some(default) = &field.default {
                    collect_dependency_value_occurrences_in_expr(
                        package,
                        module,
                        default,
                        binding_scopes,
                        iterable_scopes,
                        value_scopes,
                        occurrences,
                    );
                }
            }
        }
        AstItemKind::Trait(trait_decl) => {
            for method in &trait_decl.methods {
                collect_dependency_value_occurrences_in_function(
                    package,
                    module,
                    method,
                    None,
                    binding_scopes,
                    iterable_scopes,
                    value_scopes,
                    occurrences,
                );
            }
        }
        AstItemKind::Impl(impl_block) => {
            let receiver_binding =
                dependency_struct_binding_for_type_expr(package, module, &impl_block.target);
            for method in &impl_block.methods {
                collect_dependency_value_occurrences_in_function(
                    package,
                    module,
                    method,
                    receiver_binding.as_ref(),
                    binding_scopes,
                    iterable_scopes,
                    value_scopes,
                    occurrences,
                );
            }
        }
        AstItemKind::Extend(extend_block) => {
            let receiver_binding =
                dependency_struct_binding_for_type_expr(package, module, &extend_block.target);
            for method in &extend_block.methods {
                collect_dependency_value_occurrences_in_function(
                    package,
                    module,
                    method,
                    receiver_binding.as_ref(),
                    binding_scopes,
                    iterable_scopes,
                    value_scopes,
                    occurrences,
                );
            }
        }
        AstItemKind::TypeAlias(_) | AstItemKind::Enum(_) | AstItemKind::ExternBlock(_) => {}
    }
}

// Multi-parameter analysis helper: the argument list mirrors the caller's available context.
#[allow(clippy::too_many_arguments)]
fn collect_dependency_value_occurrences_in_function(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    function: &ql_ast::FunctionDecl,
    receiver_binding: Option<&DependencyStructBinding>,
    binding_scopes: &mut Vec<HashMap<String, DependencyStructBinding>>,
    iterable_scopes: &mut DependencyIterableScopes,
    value_scopes: &mut Vec<HashMap<String, DependencyValueBinding>>,
    occurrences: &mut Vec<DependencyValueOccurrence>,
) {
    let Some(body) = &function.body else {
        return;
    };
    binding_scopes.push(HashMap::new());
    iterable_scopes.push(HashMap::new());
    value_scopes.push(HashMap::new());
    for param in &function.params {
        bind_dependency_value_param(
            package,
            module,
            param,
            receiver_binding,
            binding_scopes,
            value_scopes,
            occurrences,
        );
        bind_dependency_iterable_param(param, iterable_scopes);
    }
    collect_dependency_value_occurrences_in_block(
        package,
        module,
        body,
        binding_scopes,
        iterable_scopes,
        value_scopes,
        occurrences,
    );
    value_scopes.pop();
    iterable_scopes.pop();
    binding_scopes.pop();
}

fn collect_dependency_value_occurrences_in_block(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    block: &ql_ast::Block,
    binding_scopes: &mut Vec<HashMap<String, DependencyStructBinding>>,
    iterable_scopes: &mut DependencyIterableScopes,
    value_scopes: &mut Vec<HashMap<String, DependencyValueBinding>>,
    occurrences: &mut Vec<DependencyValueOccurrence>,
) {
    binding_scopes.push(HashMap::new());
    iterable_scopes.push(HashMap::new());
    value_scopes.push(HashMap::new());
    for stmt in &block.statements {
        collect_dependency_value_occurrences_in_stmt(
            package,
            module,
            stmt,
            binding_scopes,
            iterable_scopes,
            value_scopes,
            occurrences,
        );
    }
    if let Some(tail) = &block.tail {
        collect_dependency_value_occurrences_in_expr(
            package,
            module,
            tail,
            binding_scopes,
            iterable_scopes,
            value_scopes,
            occurrences,
        );
    }
    value_scopes.pop();
    iterable_scopes.pop();
    binding_scopes.pop();
}

fn collect_dependency_value_occurrences_in_stmt(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    stmt: &ql_ast::Stmt,
    binding_scopes: &mut Vec<HashMap<String, DependencyStructBinding>>,
    iterable_scopes: &mut DependencyIterableScopes,
    value_scopes: &mut Vec<HashMap<String, DependencyValueBinding>>,
    occurrences: &mut Vec<DependencyValueOccurrence>,
) {
    match &stmt.kind {
        ql_ast::StmtKind::Let {
            pattern, ty, value, ..
        } => {
            collect_dependency_value_occurrences_in_expr(
                package,
                module,
                value,
                binding_scopes,
                iterable_scopes,
                value_scopes,
                occurrences,
            );
            bind_dependency_value_let(
                package,
                module,
                pattern,
                ty.as_ref(),
                value,
                binding_scopes,
                iterable_scopes,
                value_scopes,
                occurrences,
            );
            bind_dependency_iterable_let(
                package,
                module,
                pattern,
                value,
                binding_scopes,
                iterable_scopes,
            );
        }
        ql_ast::StmtKind::Return(Some(expr))
        | ql_ast::StmtKind::Defer(expr)
        | ql_ast::StmtKind::Expr { expr, .. } => {
            collect_dependency_value_occurrences_in_expr(
                package,
                module,
                expr,
                binding_scopes,
                iterable_scopes,
                value_scopes,
                occurrences,
            );
        }
        ql_ast::StmtKind::While { condition, body } => {
            collect_dependency_value_occurrences_in_expr(
                package,
                module,
                condition,
                binding_scopes,
                iterable_scopes,
                value_scopes,
                occurrences,
            );
            collect_dependency_value_occurrences_in_block(
                package,
                module,
                body,
                binding_scopes,
                iterable_scopes,
                value_scopes,
                occurrences,
            );
        }
        ql_ast::StmtKind::Loop { body } => {
            collect_dependency_value_occurrences_in_block(
                package,
                module,
                body,
                binding_scopes,
                iterable_scopes,
                value_scopes,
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
                binding_scopes,
                iterable_scopes,
            );
            collect_dependency_value_occurrences_in_expr(
                package,
                module,
                iterable,
                binding_scopes,
                iterable_scopes,
                value_scopes,
                occurrences,
            );
            binding_scopes.push(HashMap::new());
            iterable_scopes.push(HashMap::new());
            value_scopes.push(HashMap::new());
            if let Some(binding) = &iterable_binding {
                bind_dependency_value_pattern(
                    package,
                    pattern,
                    binding,
                    binding_scopes,
                    value_scopes,
                    occurrences,
                );
            }
            shadow_dependency_iterable_pattern(pattern, iterable_scopes);
            collect_dependency_value_occurrences_in_block(
                package,
                module,
                body,
                binding_scopes,
                iterable_scopes,
                value_scopes,
                occurrences,
            );
            value_scopes.pop();
            iterable_scopes.pop();
            binding_scopes.pop();
        }
        ql_ast::StmtKind::Return(None) | ql_ast::StmtKind::Break | ql_ast::StmtKind::Continue => {}
    }
}

fn collect_dependency_value_occurrences_in_expr(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    expr: &ql_ast::Expr,
    binding_scopes: &mut Vec<HashMap<String, DependencyStructBinding>>,
    iterable_scopes: &mut DependencyIterableScopes,
    value_scopes: &mut Vec<HashMap<String, DependencyValueBinding>>,
    occurrences: &mut Vec<DependencyValueOccurrence>,
) {
    match &expr.kind {
        // `go`/`scope` 自 S1.5 起是普通可达表达式；不递归会让并发体里的
        // 依赖值引用出现位置漏掉。
        ql_ast::ExprKind::Go(call) => collect_dependency_value_occurrences_in_expr(
            package,
            module,
            call,
            binding_scopes,
            iterable_scopes,
            value_scopes,
            occurrences,
        ),
        ql_ast::ExprKind::Scope(block) => collect_dependency_value_occurrences_in_block(
            package,
            module,
            block,
            binding_scopes,
            iterable_scopes,
            value_scopes,
            occurrences,
        ),
        ql_ast::ExprKind::Tuple(items) | ql_ast::ExprKind::Array(items) => {
            for item in items {
                collect_dependency_value_occurrences_in_expr(
                    package,
                    module,
                    item,
                    binding_scopes,
                    iterable_scopes,
                    value_scopes,
                    occurrences,
                );
            }
        }
        ql_ast::ExprKind::RepeatArray { value, .. } => {
            collect_dependency_value_occurrences_in_expr(
                package,
                module,
                value,
                binding_scopes,
                iterable_scopes,
                value_scopes,
                occurrences,
            );
        }
        ql_ast::ExprKind::Cast { expr, .. } => {
            collect_dependency_value_occurrences_in_expr(
                package,
                module,
                expr,
                binding_scopes,
                iterable_scopes,
                value_scopes,
                occurrences,
            );
        }
        ql_ast::ExprKind::Block(block) | ql_ast::ExprKind::Unsafe(block) => {
            collect_dependency_value_occurrences_in_block(
                package,
                module,
                block,
                binding_scopes,
                iterable_scopes,
                value_scopes,
                occurrences,
            );
        }
        ql_ast::ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => {
            collect_dependency_value_occurrences_in_expr(
                package,
                module,
                condition,
                binding_scopes,
                iterable_scopes,
                value_scopes,
                occurrences,
            );
            collect_dependency_value_occurrences_in_block(
                package,
                module,
                then_branch,
                binding_scopes,
                iterable_scopes,
                value_scopes,
                occurrences,
            );
            if let Some(expr) = else_branch {
                collect_dependency_value_occurrences_in_expr(
                    package,
                    module,
                    expr,
                    binding_scopes,
                    iterable_scopes,
                    value_scopes,
                    occurrences,
                );
            }
        }
        ql_ast::ExprKind::Match { value, arms } => {
            collect_dependency_value_occurrences_in_expr(
                package,
                module,
                value,
                binding_scopes,
                iterable_scopes,
                value_scopes,
                occurrences,
            );
            let value_binding =
                dependency_struct_binding_for_expr(package, module, value, binding_scopes);
            for arm in arms {
                binding_scopes.push(HashMap::new());
                iterable_scopes.push(HashMap::new());
                value_scopes.push(HashMap::new());
                if let Some(binding) = &value_binding {
                    bind_dependency_value_match_pattern(
                        package,
                        &arm.pattern,
                        binding,
                        binding_scopes,
                        value_scopes,
                        occurrences,
                    );
                }
                shadow_dependency_iterable_pattern(&arm.pattern, iterable_scopes);
                if let Some(guard) = &arm.guard {
                    collect_dependency_value_occurrences_in_expr(
                        package,
                        module,
                        guard,
                        binding_scopes,
                        iterable_scopes,
                        value_scopes,
                        occurrences,
                    );
                }
                collect_dependency_value_occurrences_in_expr(
                    package,
                    module,
                    &arm.body,
                    binding_scopes,
                    iterable_scopes,
                    value_scopes,
                    occurrences,
                );
                value_scopes.pop();
                iterable_scopes.pop();
                binding_scopes.pop();
            }
        }
        ql_ast::ExprKind::Closure { params, body, .. } => {
            binding_scopes.push(HashMap::new());
            iterable_scopes.push(HashMap::new());
            value_scopes.push(HashMap::new());
            for param in params {
                bind_dependency_value_closure_param(
                    package,
                    module,
                    param,
                    binding_scopes,
                    value_scopes,
                    occurrences,
                );
                bind_dependency_iterable_closure_param(param, iterable_scopes);
            }
            collect_dependency_value_occurrences_in_expr(
                package,
                module,
                body,
                binding_scopes,
                iterable_scopes,
                value_scopes,
                occurrences,
            );
            value_scopes.pop();
            iterable_scopes.pop();
            binding_scopes.pop();
        }
        ql_ast::ExprKind::Call { callee, args } => {
            if let ql_ast::ExprKind::Member {
                field, field_span, ..
            } = &callee.kind
                && let Some(binding) =
                    dependency_struct_binding_for_call_expr(package, module, callee, binding_scopes)
            {
                push_dependency_value_root_occurrence(
                    SymbolKind::Method,
                    field,
                    *field_span,
                    &binding,
                    occurrences,
                );
            }
            collect_dependency_value_occurrences_in_expr(
                package,
                module,
                callee,
                binding_scopes,
                iterable_scopes,
                value_scopes,
                occurrences,
            );
            for arg in args {
                match arg {
                    ql_ast::CallArg::Positional(expr) => {
                        collect_dependency_value_occurrences_in_expr(
                            package,
                            module,
                            expr,
                            binding_scopes,
                            iterable_scopes,
                            value_scopes,
                            occurrences,
                        );
                    }
                    ql_ast::CallArg::Named { value, .. } => {
                        collect_dependency_value_occurrences_in_expr(
                            package,
                            module,
                            value,
                            binding_scopes,
                            iterable_scopes,
                            value_scopes,
                            occurrences,
                        );
                    }
                }
            }
        }
        ql_ast::ExprKind::Member { object, .. } => {
            collect_dependency_value_occurrences_in_expr(
                package,
                module,
                object,
                binding_scopes,
                iterable_scopes,
                value_scopes,
                occurrences,
            );
        }
        ql_ast::ExprKind::Question(inner) => {
            match &inner.kind {
                ql_ast::ExprKind::Member {
                    field, field_span, ..
                } => {
                    if let Some(binding) = dependency_struct_binding_for_question_expr(
                        package,
                        module,
                        inner,
                        binding_scopes,
                    ) {
                        push_dependency_value_root_occurrence(
                            SymbolKind::Field,
                            field,
                            *field_span,
                            &binding,
                            occurrences,
                        );
                    }
                }
                ql_ast::ExprKind::Call { callee, .. } => {
                    if let ql_ast::ExprKind::Member {
                        field, field_span, ..
                    } = &callee.kind
                        && let Some(binding) = dependency_struct_binding_for_question_expr(
                            package,
                            module,
                            inner,
                            binding_scopes,
                        )
                    {
                        push_dependency_value_root_occurrence(
                            SymbolKind::Method,
                            field,
                            *field_span,
                            &binding,
                            occurrences,
                        );
                    }
                }
                _ => {}
            }
            collect_dependency_value_occurrences_in_expr(
                package,
                module,
                inner,
                binding_scopes,
                iterable_scopes,
                value_scopes,
                occurrences,
            );
        }
        ql_ast::ExprKind::Bracket { target, items } => {
            push_dependency_indexed_value_root_occurrence_for_bracket_target(
                package,
                module,
                target,
                binding_scopes,
                occurrences,
            );
            collect_dependency_value_occurrences_in_expr(
                package,
                module,
                target,
                binding_scopes,
                iterable_scopes,
                value_scopes,
                occurrences,
            );
            for item in items {
                collect_dependency_value_occurrences_in_expr(
                    package,
                    module,
                    item,
                    binding_scopes,
                    iterable_scopes,
                    value_scopes,
                    occurrences,
                );
            }
        }
        ql_ast::ExprKind::StructLiteral { path, fields } => {
            push_dependency_value_root_occurrence_for_path(package, module, path, occurrences);
            for field in fields {
                if let Some(value) = &field.value {
                    collect_dependency_value_occurrences_in_expr(
                        package,
                        module,
                        value,
                        binding_scopes,
                        iterable_scopes,
                        value_scopes,
                        occurrences,
                    );
                }
            }
        }
        ql_ast::ExprKind::Binary { left, right, .. } => {
            collect_dependency_value_occurrences_in_expr(
                package,
                module,
                left,
                binding_scopes,
                iterable_scopes,
                value_scopes,
                occurrences,
            );
            collect_dependency_value_occurrences_in_expr(
                package,
                module,
                right,
                binding_scopes,
                iterable_scopes,
                value_scopes,
                occurrences,
            );
        }
        ql_ast::ExprKind::Unary { expr, .. } => {
            collect_dependency_value_occurrences_in_expr(
                package,
                module,
                expr,
                binding_scopes,
                iterable_scopes,
                value_scopes,
                occurrences,
            );
        }
        ql_ast::ExprKind::Name(name) => {
            let Some(binding) = dependency_value_binding_for_name(value_scopes, name) else {
                return;
            };
            push_dependency_value_occurrence(binding, expr.span, false, occurrences);
        }
        ql_ast::ExprKind::Integer(_)
        | ql_ast::ExprKind::String { .. }
        | ql_ast::ExprKind::Bool(_)
        | ql_ast::ExprKind::NoneLiteral => {}
        ql_ast::ExprKind::SizeOf { .. } => {},
    }
}
