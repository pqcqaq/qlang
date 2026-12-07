//! Binding values and iterable elements to dependency structs.

use std::collections::HashMap;

use ql_span::Span;

use crate::binding::{
    bind_dependency_struct_pattern, dependency_struct_binding_for_bracket_expr,
    dependency_struct_binding_for_expr, dependency_struct_binding_for_resolved_field,
    dependency_struct_binding_for_type_expr, dependency_struct_element_binding_for_iterable_expr,
};
use crate::query::SymbolKind;
use crate::types::{
    DependencyIterableScopes, DependencyMethodOccurrence, DependencyStructBinding,
    DependencyStructFieldOccurrence, DependencyValueBinding, DependencyValueDefinitionRename,
    DependencyValueOccurrence, PackageAnalysis,
};
pub(crate) fn bind_dependency_struct_closure_param(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    param: &ql_ast::ClosureParam,
    scopes: &mut [HashMap<String, DependencyStructBinding>],
) {
    let Some(ty) = &param.ty else {
        return;
    };
    let Some(binding) = dependency_struct_binding_for_type_expr(package, module, ty) else {
        return;
    };
    scopes
        .last_mut()
        .expect("scope stack must be non-empty")
        .insert(param.name.clone(), binding);
}

pub(crate) fn shadow_dependency_iterable_pattern(
    pattern: &ql_ast::Pattern,
    scopes: &mut DependencyIterableScopes,
) {
    match &pattern.kind {
        ql_ast::PatternKind::Name(name) => {
            scopes
                .last_mut()
                .expect("iterable scope stack must be non-empty")
                .insert(name.clone(), None);
        }
        ql_ast::PatternKind::Tuple(items)
        | ql_ast::PatternKind::Array(items)
        | ql_ast::PatternKind::TupleStruct { items, .. } => {
            for item in items {
                shadow_dependency_iterable_pattern(item, scopes);
            }
        }
        ql_ast::PatternKind::Struct { fields, .. } => {
            for field in fields {
                if let Some(pattern) = &field.pattern {
                    shadow_dependency_iterable_pattern(pattern, scopes);
                } else {
                    scopes
                        .last_mut()
                        .expect("iterable scope stack must be non-empty")
                        .insert(field.name.clone(), None);
                }
            }
        }
        ql_ast::PatternKind::Path(_)
        | ql_ast::PatternKind::Integer(_)
        | ql_ast::PatternKind::String(_)
        | ql_ast::PatternKind::Bool(_)
        | ql_ast::PatternKind::NoneLiteral
        | ql_ast::PatternKind::Range { .. }
        | ql_ast::PatternKind::Wildcard => {}
        ql_ast::PatternKind::Or(alternatives) => {
            for alternative in alternatives {
                shadow_dependency_iterable_pattern(alternative, scopes);
            }
        }
    }
}

fn bind_dependency_iterable_alias_pattern(
    pattern: &ql_ast::Pattern,
    binding: &DependencyStructBinding,
    scopes: &mut DependencyIterableScopes,
) {
    match &pattern.kind {
        ql_ast::PatternKind::Name(name) => {
            scopes
                .last_mut()
                .expect("iterable scope stack must be non-empty")
                .insert(name.clone(), Some(binding.clone()));
        }
        _ => shadow_dependency_iterable_pattern(pattern, scopes),
    }
}

pub(crate) fn bind_dependency_iterable_param(
    param: &ql_ast::Param,
    scopes: &mut DependencyIterableScopes,
) {
    let name = match param {
        ql_ast::Param::Regular { name, .. } => name,
        ql_ast::Param::Receiver { .. } => "self",
    };
    scopes
        .last_mut()
        .expect("iterable scope stack must be non-empty")
        .insert(String::from(name), None);
}

pub(crate) fn bind_dependency_iterable_closure_param(
    param: &ql_ast::ClosureParam,
    scopes: &mut DependencyIterableScopes,
) {
    scopes
        .last_mut()
        .expect("iterable scope stack must be non-empty")
        .insert(param.name.clone(), None);
}

fn pattern_destructures_dependency_iterable_elements(pattern: &ql_ast::Pattern) -> bool {
    matches!(
        pattern.kind,
        ql_ast::PatternKind::Tuple(_) | ql_ast::PatternKind::Array(_)
    )
}

pub(crate) fn bind_dependency_struct_let(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    pattern: &ql_ast::Pattern,
    ty: Option<&ql_ast::TypeExpr>,
    value: &ql_ast::Expr,
    scopes: &mut [HashMap<String, DependencyStructBinding>],
    iterable_scopes: &DependencyIterableScopes,
) {
    let binding = ty
        .and_then(|ty| dependency_struct_binding_for_type_expr(package, module, ty))
        .or_else(|| dependency_struct_binding_for_expr(package, module, value, scopes))
        .or_else(|| {
            if pattern_destructures_dependency_iterable_elements(pattern) {
                dependency_struct_element_binding_for_iterable_expr(
                    package,
                    module,
                    value,
                    scopes,
                    iterable_scopes,
                )
            } else {
                None
            }
        });
    let Some(binding) = binding else {
        return;
    };
    bind_dependency_struct_pattern(package, pattern, &binding, scopes);
}

pub(crate) fn bind_dependency_iterable_let(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    pattern: &ql_ast::Pattern,
    value: &ql_ast::Expr,
    binding_scopes: &[HashMap<String, DependencyStructBinding>],
    iterable_scopes: &mut DependencyIterableScopes,
) {
    let binding = dependency_struct_element_binding_for_iterable_expr(
        package,
        module,
        value,
        binding_scopes,
        iterable_scopes,
    );
    if let Some(binding) = &binding {
        bind_dependency_iterable_alias_pattern(pattern, binding, iterable_scopes);
    } else {
        shadow_dependency_iterable_pattern(pattern, iterable_scopes);
    }
}

pub(crate) fn bind_dependency_struct_match_pattern(
    package: &PackageAnalysis,
    pattern: &ql_ast::Pattern,
    binding: &DependencyStructBinding,
    scopes: &mut [HashMap<String, DependencyStructBinding>],
) {
    bind_dependency_struct_pattern(package, pattern, binding, scopes);
}

pub(crate) fn dependency_value_binding_for_name<'a>(
    scopes: &'a [HashMap<String, DependencyValueBinding>],
    name: &str,
) -> Option<&'a DependencyValueBinding> {
    scopes.iter().rev().find_map(|scope| scope.get(name))
}

pub(crate) fn push_dependency_value_occurrence(
    binding: &DependencyValueBinding,
    reference_span: Span,
    is_definition: bool,
    occurrences: &mut Vec<DependencyValueOccurrence>,
) {
    occurrences.push(DependencyValueOccurrence {
        kind: binding.kind,
        local_name: binding.local_name.clone(),
        reference_span,
        definition_span: binding.definition_span,
        definition_rename: binding.definition_rename.clone(),
        package_name: binding.dependency.package_name.clone(),
        manifest_path: binding.dependency.manifest_path.clone(),
        source_path: binding.dependency.source_path.clone(),
        struct_name: binding.dependency.struct_name.clone(),
        path: binding.dependency.path.clone(),
        is_definition,
    });
}

pub(crate) fn push_dependency_value_root_occurrence(
    kind: SymbolKind,
    local_name: &str,
    reference_span: Span,
    dependency: &DependencyStructBinding,
    occurrences: &mut Vec<DependencyValueOccurrence>,
) {
    let binding = DependencyValueBinding {
        kind,
        local_name: local_name.to_owned(),
        definition_span: dependency.definition_span,
        definition_rename: DependencyValueDefinitionRename::Direct,
        dependency: dependency.clone(),
    };
    push_dependency_value_occurrence(&binding, reference_span, false, occurrences);
}

pub(crate) fn push_dependency_indexed_value_root_occurrence_for_bracket_target(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    target: &ql_ast::Expr,
    binding_scopes: &[HashMap<String, DependencyStructBinding>],
    occurrences: &mut Vec<DependencyValueOccurrence>,
) {
    let Some(binding) =
        dependency_struct_binding_for_bracket_expr(package, module, target, binding_scopes)
    else {
        return;
    };

    match &target.kind {
        ql_ast::ExprKind::Member {
            field, field_span, ..
        } => {
            push_dependency_value_root_occurrence(
                SymbolKind::Field,
                field,
                *field_span,
                &binding,
                occurrences,
            );
        }
        ql_ast::ExprKind::Call { callee, .. } => {
            if let ql_ast::ExprKind::Member {
                field, field_span, ..
            } = &callee.kind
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
        ql_ast::ExprKind::Question(inner) => match &inner.kind {
            ql_ast::ExprKind::Member {
                field, field_span, ..
            } => {
                push_dependency_value_root_occurrence(
                    SymbolKind::Field,
                    field,
                    *field_span,
                    &binding,
                    occurrences,
                );
            }
            ql_ast::ExprKind::Call { callee, .. } => {
                if let ql_ast::ExprKind::Member {
                    field, field_span, ..
                } = &callee.kind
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
        },
        ql_ast::ExprKind::Bracket { target, .. } => {
            push_dependency_indexed_value_root_occurrence_for_bracket_target(
                package,
                module,
                target,
                binding_scopes,
                occurrences,
            );
        }
        _ => {}
    }
}

// Multi-parameter analysis helper: the argument list mirrors the caller's available context.
#[allow(clippy::too_many_arguments)]
fn bind_dependency_value_local(
    kind: SymbolKind,
    local_name: String,
    definition_span: Span,
    definition_rename: DependencyValueDefinitionRename,
    dependency: DependencyStructBinding,
    binding_scopes: &mut [HashMap<String, DependencyStructBinding>],
    value_scopes: &mut [HashMap<String, DependencyValueBinding>],
    occurrences: &mut Vec<DependencyValueOccurrence>,
) {
    binding_scopes
        .last_mut()
        .expect("scope stack must be non-empty")
        .insert(local_name.clone(), dependency.clone());
    let binding = DependencyValueBinding {
        kind,
        local_name,
        definition_span,
        definition_rename,
        dependency,
    };
    value_scopes
        .last_mut()
        .expect("scope stack must be non-empty")
        .insert(binding.local_name.clone(), binding.clone());
    push_dependency_value_occurrence(&binding, binding.definition_span, true, occurrences);
}

pub(crate) fn bind_dependency_value_param(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    param: &ql_ast::Param,
    receiver_binding: Option<&DependencyStructBinding>,
    binding_scopes: &mut [HashMap<String, DependencyStructBinding>],
    value_scopes: &mut [HashMap<String, DependencyValueBinding>],
    occurrences: &mut Vec<DependencyValueOccurrence>,
) {
    match param {
        ql_ast::Param::Regular {
            name, name_span, ty, ..
        } => {
            let Some(binding) = dependency_struct_binding_for_type_expr(package, module, ty) else {
                return;
            };
            bind_dependency_value_local(
                SymbolKind::Parameter,
                name.clone(),
                *name_span,
                DependencyValueDefinitionRename::Direct,
                binding,
                binding_scopes,
                value_scopes,
                occurrences,
            );
        }
        ql_ast::Param::Receiver { span, .. } => {
            let Some(binding) = receiver_binding.cloned() else {
                return;
            };
            bind_dependency_value_local(
                SymbolKind::SelfParameter,
                String::from("self"),
                *span,
                DependencyValueDefinitionRename::Direct,
                binding,
                binding_scopes,
                value_scopes,
                occurrences,
            );
        }
    }
}

pub(crate) fn bind_dependency_value_closure_param(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    param: &ql_ast::ClosureParam,
    binding_scopes: &mut [HashMap<String, DependencyStructBinding>],
    value_scopes: &mut [HashMap<String, DependencyValueBinding>],
    occurrences: &mut Vec<DependencyValueOccurrence>,
) {
    let Some(ty) = &param.ty else {
        return;
    };
    let Some(binding) = dependency_struct_binding_for_type_expr(package, module, ty) else {
        return;
    };
    bind_dependency_value_local(
        SymbolKind::Parameter,
        param.name.clone(),
        param.span,
        DependencyValueDefinitionRename::Direct,
        binding,
        binding_scopes,
        value_scopes,
        occurrences,
    );
}

pub(crate) fn bind_dependency_value_pattern(
    package: &PackageAnalysis,
    pattern: &ql_ast::Pattern,
    binding: &DependencyStructBinding,
    binding_scopes: &mut [HashMap<String, DependencyStructBinding>],
    value_scopes: &mut [HashMap<String, DependencyValueBinding>],
    occurrences: &mut Vec<DependencyValueOccurrence>,
) {
    match &pattern.kind {
        ql_ast::PatternKind::Name(name) => {
            bind_dependency_value_local(
                SymbolKind::Local,
                name.clone(),
                pattern.span,
                DependencyValueDefinitionRename::Direct,
                binding.clone(),
                binding_scopes,
                value_scopes,
                occurrences,
            );
        }
        ql_ast::PatternKind::Tuple(items) | ql_ast::PatternKind::Array(items) => {
            for item in items {
                bind_dependency_value_pattern(
                    package,
                    item,
                    binding,
                    binding_scopes,
                    value_scopes,
                    occurrences,
                );
            }
        }
        ql_ast::PatternKind::Struct { fields, .. } => {
            for field in fields {
                let Some(field_binding) = binding
                    .fields
                    .get(&field.name)
                    .and_then(|field| dependency_struct_binding_for_resolved_field(package, field))
                else {
                    continue;
                };
                if let Some(pattern) = &field.pattern {
                    bind_dependency_value_pattern(
                        package,
                        pattern,
                        &field_binding,
                        binding_scopes,
                        value_scopes,
                        occurrences,
                    );
                } else {
                    bind_dependency_value_local(
                        SymbolKind::Local,
                        field.name.clone(),
                        field.name_span,
                        DependencyValueDefinitionRename::StructShorthandField {
                            field_name: field.name.clone(),
                        },
                        field_binding,
                        binding_scopes,
                        value_scopes,
                        occurrences,
                    );
                }
            }
        }
        _ => {}
    }
}

// Multi-parameter analysis helper: the argument list mirrors the caller's available context.
#[allow(clippy::too_many_arguments)]
pub(crate) fn bind_dependency_value_let(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    pattern: &ql_ast::Pattern,
    ty: Option<&ql_ast::TypeExpr>,
    value: &ql_ast::Expr,
    binding_scopes: &mut [HashMap<String, DependencyStructBinding>],
    iterable_scopes: &DependencyIterableScopes,
    value_scopes: &mut [HashMap<String, DependencyValueBinding>],
    occurrences: &mut Vec<DependencyValueOccurrence>,
) {
    let binding = ty
        .and_then(|ty| dependency_struct_binding_for_type_expr(package, module, ty))
        .or_else(|| dependency_struct_binding_for_expr(package, module, value, binding_scopes))
        .or_else(|| {
            if pattern_destructures_dependency_iterable_elements(pattern) {
                dependency_struct_element_binding_for_iterable_expr(
                    package,
                    module,
                    value,
                    binding_scopes,
                    iterable_scopes,
                )
            } else {
                None
            }
        });
    let Some(binding) = binding else {
        return;
    };
    bind_dependency_value_pattern(
        package,
        pattern,
        &binding,
        binding_scopes,
        value_scopes,
        occurrences,
    );
}

pub(crate) fn bind_dependency_value_match_pattern(
    package: &PackageAnalysis,
    pattern: &ql_ast::Pattern,
    binding: &DependencyStructBinding,
    binding_scopes: &mut [HashMap<String, DependencyStructBinding>],
    value_scopes: &mut [HashMap<String, DependencyValueBinding>],
    occurrences: &mut Vec<DependencyValueOccurrence>,
) {
    bind_dependency_value_pattern(
        package,
        pattern,
        binding,
        binding_scopes,
        value_scopes,
        occurrences,
    );
}

pub(crate) fn push_dependency_struct_field_occurrence_for_binding(
    binding: &DependencyStructBinding,
    field_name: &str,
    field_span: Span,
    occurrences: &mut Vec<DependencyStructFieldOccurrence>,
) {
    let Some(field) = binding.fields.get(field_name) else {
        return;
    };
    occurrences.push(DependencyStructFieldOccurrence {
        reference_span: field_span,
        package_name: binding.package_name.clone(),
        manifest_path: binding.manifest_path.clone(),
        source_path: binding.source_path.clone(),
        struct_name: binding.struct_name.clone(),
        name: field.name.clone(),
        detail: field.detail.clone(),
        path: binding.path.clone(),
        definition_span: field.definition_span,
    });
}

pub(crate) fn push_dependency_method_occurrence_for_binding(
    binding: &DependencyStructBinding,
    method_name: &str,
    method_span: Span,
    occurrences: &mut Vec<DependencyMethodOccurrence>,
) {
    let Some(method) = binding.methods.get(method_name) else {
        return;
    };
    occurrences.push(DependencyMethodOccurrence {
        reference_span: method_span,
        package_name: binding.package_name.clone(),
        manifest_path: binding.manifest_path.clone(),
        source_path: method.source_path.clone(),
        struct_name: binding.struct_name.clone(),
        name: method.name.clone(),
        detail: method.detail.clone(),
        path: binding.path.clone(),
        definition_span: method.definition_span,
    });
}
