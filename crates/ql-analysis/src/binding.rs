//! Resolving dependency struct bindings for expressions and patterns.

use std::collections::HashMap;

use ql_ast::ItemKind as AstItemKind;

use crate::binding_value::{
    bind_dependency_iterable_let, bind_dependency_struct_let, bind_dependency_struct_match_pattern,
    shadow_dependency_iterable_pattern,
};
use crate::dependency_semantic::dependency_struct_field_detail;
use crate::query::SymbolKind;
use crate::rename::dependency_import_binding_for_local_name;
use crate::root_binding::render_dependency_type_expr;
use crate::types::{
    DependencyDefinitionTarget, DependencyInterface, DependencyIterableScopes,
    DependencyStructBinding, DependencyStructResolvedField, DependencySymbol, PackageAnalysis,
    dependency_struct_bindings_match,
};
pub(crate) fn dependency_struct_import_binding_for_local_name<'a>(
    package: &'a PackageAnalysis,
    module: &ql_ast::Module,
    local_name: &str,
) -> Option<(&'a DependencyInterface, &'a DependencySymbol)> {
    let (dependency, symbol) =
        dependency_import_binding_for_local_name(package, module, local_name)?;
    (symbol.kind == SymbolKind::Struct).then_some((dependency, symbol))
}

fn dependency_struct_binding_for_symbol(
    dependency: &DependencyInterface,
    symbol: &DependencySymbol,
) -> Option<DependencyStructBinding> {
    let struct_decl = dependency.struct_decl_for(symbol)?;
    let definition_span = dependency.artifact_span_for(symbol)?;
    let fields = struct_decl
        .fields
        .iter()
        .filter_map(|field| {
            let definition_span =
                dependency.artifact_source_span(&symbol.source_path, field.name_span)?;
            Some((
                field.name.clone(),
                DependencyStructResolvedField {
                    name: field.name.clone(),
                    detail: dependency_struct_field_detail(field),
                    ty: render_dependency_type_expr(&field.ty),
                    definition_span,
                    type_definition: dependency.public_type_target_for_type_expr(&field.ty),
                    question_type_definition: dependency
                        .public_question_inner_type_target_for_type_expr(&field.ty),
                    iterable_element_type_definition: dependency
                        .public_iterable_element_type_target_for_type_expr(&field.ty),
                    question_iterable_element_type_definition: dependency
                        .public_question_inner_iterable_element_type_target_for_type_expr(
                            &field.ty,
                        ),
                },
            ))
        })
        .collect();
    let methods = dependency.struct_methods_for(symbol);

    Some(DependencyStructBinding {
        package_name: dependency.artifact.package_name.clone(),
        manifest_path: dependency.manifest.manifest_path.clone(),
        source_path: symbol.source_path.clone(),
        struct_name: symbol.name.clone(),
        detail: symbol.detail.clone(),
        path: dependency.interface_path.clone(),
        definition_span,
        fields,
        methods,
    })
}

pub(crate) fn dependency_struct_binding_for_local_name(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    local_name: &str,
) -> Option<DependencyStructBinding> {
    let (dependency, symbol) =
        dependency_struct_import_binding_for_local_name(package, module, local_name)?;
    dependency_struct_binding_for_symbol(dependency, symbol)
}

pub(crate) fn dependency_function_return_binding_for_local_name(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    local_name: &str,
) -> Option<DependencyStructBinding> {
    let (dependency, symbol) =
        dependency_import_binding_for_local_name(package, module, local_name)?;
    let target = dependency.function_return_type_target(symbol)?;
    dependency_struct_binding_for_definition_target(package, &target)
}

pub(crate) fn dependency_function_question_return_binding_for_local_name(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    local_name: &str,
) -> Option<DependencyStructBinding> {
    let (dependency, symbol) =
        dependency_import_binding_for_local_name(package, module, local_name)?;
    let target = dependency.function_question_return_type_target(symbol)?;
    dependency_struct_binding_for_definition_target(package, &target)
}

pub(crate) fn dependency_function_iterable_element_binding_for_local_name(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    local_name: &str,
) -> Option<DependencyStructBinding> {
    let (dependency, symbol) =
        dependency_import_binding_for_local_name(package, module, local_name)?;
    let target = dependency.function_iterable_element_type_target(symbol)?;
    dependency_struct_binding_for_definition_target(package, &target)
}

pub(crate) fn dependency_function_question_iterable_element_binding_for_local_name(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    local_name: &str,
) -> Option<DependencyStructBinding> {
    let (dependency, symbol) =
        dependency_import_binding_for_local_name(package, module, local_name)?;
    let target = dependency.function_question_iterable_element_type_target(symbol)?;
    dependency_struct_binding_for_definition_target(package, &target)
}

pub(crate) fn dependency_global_binding_for_local_name(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    local_name: &str,
) -> Option<DependencyStructBinding> {
    let (dependency, symbol) =
        dependency_import_binding_for_local_name(package, module, local_name)?;
    let target = dependency.global_type_target(symbol)?;
    dependency_struct_binding_for_definition_target(package, &target)
}

pub(crate) fn dependency_global_question_binding_for_local_name(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    local_name: &str,
) -> Option<DependencyStructBinding> {
    let (dependency, symbol) =
        dependency_import_binding_for_local_name(package, module, local_name)?;
    let target = dependency.global_question_type_target(symbol)?;
    dependency_struct_binding_for_definition_target(package, &target)
}

pub(crate) fn dependency_value_root_import_binding_matches(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    local_name: &str,
    target: &DependencyStructBinding,
) -> bool {
    [
        dependency_function_return_binding_for_local_name(package, module, local_name),
        dependency_function_question_return_binding_for_local_name(package, module, local_name),
        dependency_function_iterable_element_binding_for_local_name(package, module, local_name),
        dependency_function_question_iterable_element_binding_for_local_name(
            package, module, local_name,
        ),
        dependency_global_binding_for_local_name(package, module, local_name),
        dependency_global_question_binding_for_local_name(package, module, local_name),
        dependency_global_iterable_element_binding_for_local_name(package, module, local_name),
        dependency_global_question_iterable_element_binding_for_local_name(
            package, module, local_name,
        ),
    ]
    .into_iter()
    .flatten()
    .any(|binding| dependency_struct_bindings_match(&binding, target))
}

pub(crate) fn dependency_global_iterable_element_binding_for_local_name(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    local_name: &str,
) -> Option<DependencyStructBinding> {
    let (dependency, symbol) =
        dependency_import_binding_for_local_name(package, module, local_name)?;
    let target = dependency.global_iterable_element_type_target(symbol)?;
    dependency_struct_binding_for_definition_target(package, &target)
}

pub(crate) fn dependency_global_question_iterable_element_binding_for_local_name(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    local_name: &str,
) -> Option<DependencyStructBinding> {
    let (dependency, symbol) =
        dependency_import_binding_for_local_name(package, module, local_name)?;
    let target = dependency.global_question_iterable_element_type_target(symbol)?;
    dependency_struct_binding_for_definition_target(package, &target)
}

pub(crate) fn dependency_struct_binding_for_type_expr(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    ty: &ql_ast::TypeExpr,
) -> Option<DependencyStructBinding> {
    let ql_ast::TypeExprKind::Named { path, .. } = &ty.kind else {
        return None;
    };
    let [root_name] = path.segments.as_slice() else {
        return None;
    };
    dependency_struct_binding_for_local_name(package, module, root_name)
}

fn dependency_struct_common_binding_for_type_exprs(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    items: &[ql_ast::TypeExpr],
) -> Option<DependencyStructBinding> {
    let mut items = items.iter();
    let first = dependency_struct_binding_for_type_expr(package, module, items.next()?)?;
    for item in items {
        let binding = dependency_struct_binding_for_type_expr(package, module, item)?;
        if binding != first {
            return None;
        }
    }
    Some(first)
}

fn dependency_struct_element_binding_for_type_expr(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    ty: &ql_ast::TypeExpr,
) -> Option<DependencyStructBinding> {
    match &ty.kind {
        ql_ast::TypeExprKind::Array { element, .. } => {
            dependency_struct_binding_for_type_expr(package, module, element)
        }
        ql_ast::TypeExprKind::Tuple(items) => {
            dependency_struct_common_binding_for_type_exprs(package, module, items)
        }
        _ => None,
    }
}

fn dependency_struct_question_element_binding_for_type_expr(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    ty: &ql_ast::TypeExpr,
) -> Option<DependencyStructBinding> {
    let ql_ast::TypeExprKind::Named { path, args } = &ty.kind else {
        return None;
    };
    let [type_name] = path.segments.as_slice() else {
        return None;
    };
    let inner = match (type_name.as_str(), args.as_slice()) {
        ("Option", [inner]) => inner,
        ("Result", [inner, ..]) => inner,
        _ => return None,
    };
    dependency_struct_element_binding_for_type_expr(package, module, inner).or_else(|| {
        dependency_struct_question_element_binding_for_type_expr(package, module, inner)
    })
}

fn dependency_struct_question_binding_for_type_expr(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    ty: &ql_ast::TypeExpr,
) -> Option<DependencyStructBinding> {
    let ql_ast::TypeExprKind::Named { path, args } = &ty.kind else {
        return None;
    };
    let [type_name] = path.segments.as_slice() else {
        return None;
    };
    let inner = match (type_name.as_str(), args.as_slice()) {
        ("Option", [inner]) => inner,
        ("Result", [inner, ..]) => inner,
        _ => return None,
    };
    dependency_struct_binding_for_type_expr(package, module, inner)
        .or_else(|| dependency_struct_question_binding_for_type_expr(package, module, inner))
}

fn local_function_decl_for_name<'a>(
    module: &'a ql_ast::Module,
    name: &str,
) -> Option<&'a ql_ast::FunctionDecl> {
    module.items.iter().find_map(|item| match &item.kind {
        AstItemKind::Function(function) if function.name == name => Some(function),
        _ => None,
    })
}

fn local_receiver_method_decl_for_name<'a>(
    package: &PackageAnalysis,
    module: &'a ql_ast::Module,
    receiver_binding: &DependencyStructBinding,
    name: &str,
) -> Option<&'a ql_ast::FunctionDecl> {
    let mut matches = module
        .items
        .iter()
        .flat_map(|item| match &item.kind {
            AstItemKind::Impl(impl_block) => impl_block
                .methods
                .iter()
                .filter(move |method| method.name == name)
                .filter(move |_| {
                    dependency_struct_binding_for_type_expr(package, module, &impl_block.target)
                        .as_ref()
                        .is_some_and(|binding| binding == receiver_binding)
                })
                .collect::<Vec<_>>(),
            AstItemKind::Extend(extend_block) => extend_block
                .methods
                .iter()
                .filter(move |method| method.name == name)
                .filter(move |_| {
                    dependency_struct_binding_for_type_expr(package, module, &extend_block.target)
                        .as_ref()
                        .is_some_and(|binding| binding == receiver_binding)
                })
                .collect::<Vec<_>>(),
            _ => Vec::new(),
        })
        .collect::<Vec<_>>();
    if matches.len() != 1 {
        return None;
    }
    matches.pop()
}

pub(crate) fn dependency_struct_binding_for_name(
    scopes: &[HashMap<String, DependencyStructBinding>],
    name: &str,
) -> Option<DependencyStructBinding> {
    scopes
        .iter()
        .rev()
        .find_map(|scope| scope.get(name).cloned())
}

fn dependency_struct_element_binding_for_name(
    scopes: &DependencyIterableScopes,
    name: &str,
) -> Option<DependencyStructBinding> {
    for scope in scopes.iter().rev() {
        if let Some(binding) = scope.get(name) {
            return binding.clone();
        }
    }
    None
}

pub(crate) fn dependency_struct_binding_for_definition_target(
    package: &PackageAnalysis,
    target: &DependencyDefinitionTarget,
) -> Option<DependencyStructBinding> {
    if target.kind != SymbolKind::Struct {
        return None;
    }
    let dependency = package
        .dependencies
        .iter()
        .find(|dependency| dependency.interface_path == target.path)?;
    let symbol = dependency.symbols.iter().find(|symbol| {
        symbol.kind == SymbolKind::Struct
            && symbol.source_path == target.source_path
            && symbol.name == target.name
    })?;
    dependency_struct_binding_for_symbol(dependency, symbol)
}

pub(crate) fn dependency_struct_binding_for_call_expr(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    callee: &ql_ast::Expr,
    scopes: &[HashMap<String, DependencyStructBinding>],
) -> Option<DependencyStructBinding> {
    match &callee.kind {
        ql_ast::ExprKind::Name(name) => {
            if let Some(function) = local_function_decl_for_name(module, name) {
                let return_type = function.return_type.as_ref()?;
                dependency_struct_binding_for_type_expr(package, module, return_type)
            } else {
                dependency_function_return_binding_for_local_name(package, module, name)
            }
        }
        ql_ast::ExprKind::Member { object, field, .. } => {
            let binding = dependency_struct_binding_for_expr(package, module, object, scopes)?;
            if let Some(method) = binding.methods.get(field) {
                let return_type = method.return_type_definition.as_ref()?;
                return dependency_struct_binding_for_definition_target(package, return_type);
            }
            let method = local_receiver_method_decl_for_name(package, module, &binding, field)?;
            let return_type = method.return_type.as_ref()?;
            dependency_struct_binding_for_type_expr(package, module, return_type)
        }
        _ => None,
    }
}

fn dependency_struct_binding_for_member_expr(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    object: &ql_ast::Expr,
    field: &str,
    scopes: &[HashMap<String, DependencyStructBinding>],
) -> Option<DependencyStructBinding> {
    let binding = dependency_struct_binding_for_expr(package, module, object, scopes)?;
    let field = binding.fields.get(field)?;
    let type_definition = field.type_definition.as_ref()?;
    dependency_struct_binding_for_definition_target(package, type_definition)
}

pub(crate) fn dependency_struct_binding_for_question_expr(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    inner: &ql_ast::Expr,
    scopes: &[HashMap<String, DependencyStructBinding>],
) -> Option<DependencyStructBinding> {
    if let Some(binding) = dependency_struct_binding_for_expr(package, module, inner, scopes) {
        return Some(binding);
    }

    match &inner.kind {
        ql_ast::ExprKind::Name(name) => {
            dependency_global_question_binding_for_local_name(package, module, name)
        }
        ql_ast::ExprKind::Member { object, field, .. } => {
            let binding = dependency_struct_binding_for_expr(package, module, object, scopes)?;
            let field = binding.fields.get(field)?;
            let type_definition = field.question_type_definition.as_ref()?;
            dependency_struct_binding_for_definition_target(package, type_definition)
        }
        ql_ast::ExprKind::Call { callee, .. } => match &callee.kind {
            ql_ast::ExprKind::Name(name) => {
                if let Some(function) = local_function_decl_for_name(module, name) {
                    let return_type = function.return_type.as_ref()?;
                    dependency_struct_question_binding_for_type_expr(package, module, return_type)
                } else {
                    dependency_function_question_return_binding_for_local_name(
                        package, module, name,
                    )
                    .or_else(|| {
                        dependency_global_question_binding_for_local_name(package, module, name)
                    })
                }
            }
            ql_ast::ExprKind::Member { object, field, .. } => {
                let binding = dependency_struct_binding_for_expr(package, module, object, scopes)?;
                if let Some(method) = binding.methods.get(field) {
                    let return_type = method.question_return_type_definition.as_ref()?;
                    return dependency_struct_binding_for_definition_target(package, return_type);
                }
                let method = local_receiver_method_decl_for_name(package, module, &binding, field)?;
                let return_type = method.return_type.as_ref()?;
                dependency_struct_question_binding_for_type_expr(package, module, return_type)
            }
            _ => None,
        },
        _ => None,
    }
}

pub(crate) fn dependency_struct_binding_for_resolved_field(
    package: &PackageAnalysis,
    field: &DependencyStructResolvedField,
) -> Option<DependencyStructBinding> {
    let type_definition = field.type_definition.as_ref()?;
    dependency_struct_binding_for_definition_target(package, type_definition)
}

fn dependency_struct_binding_for_block_expr(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    block: &ql_ast::Block,
    scopes: &[HashMap<String, DependencyStructBinding>],
) -> Option<DependencyStructBinding> {
    let mut scopes = scopes.to_vec();
    scopes.push(HashMap::new());
    let mut iterable_scopes = DependencyIterableScopes::new();
    iterable_scopes.push(HashMap::new());
    for stmt in &block.statements {
        if let ql_ast::StmtKind::Let {
            pattern, ty, value, ..
        } = &stmt.kind
        {
            bind_dependency_struct_let(
                package,
                module,
                pattern,
                ty.as_ref(),
                value,
                &mut scopes,
                &iterable_scopes,
            );
            bind_dependency_iterable_let(
                package,
                module,
                pattern,
                value,
                &scopes,
                &mut iterable_scopes,
            );
        }
    }
    block
        .tail
        .as_ref()
        .and_then(|tail| dependency_struct_binding_for_expr(package, module, tail, &scopes))
}

fn dependency_struct_binding_for_if_expr(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    then_branch: &ql_ast::Block,
    else_branch: &ql_ast::Expr,
    scopes: &[HashMap<String, DependencyStructBinding>],
) -> Option<DependencyStructBinding> {
    let then_binding =
        dependency_struct_binding_for_block_expr(package, module, then_branch, scopes)?;
    let else_binding = dependency_struct_binding_for_expr(package, module, else_branch, scopes)?;
    (then_binding == else_binding).then_some(then_binding)
}

fn dependency_struct_binding_for_match_expr(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    value: &ql_ast::Expr,
    arms: &[ql_ast::MatchArm],
    scopes: &[HashMap<String, DependencyStructBinding>],
) -> Option<DependencyStructBinding> {
    let value_binding = dependency_struct_binding_for_expr(package, module, value, scopes);
    let mut resolved = None;
    for arm in arms {
        let mut arm_scopes = scopes.to_vec();
        arm_scopes.push(HashMap::new());
        if let Some(binding) = &value_binding {
            bind_dependency_struct_match_pattern(package, &arm.pattern, binding, &mut arm_scopes);
        }
        let body_binding =
            dependency_struct_binding_for_expr(package, module, &arm.body, &arm_scopes)?;
        if resolved
            .as_ref()
            .is_some_and(|binding| binding != &body_binding)
        {
            return None;
        }
        resolved = Some(body_binding);
    }
    resolved
}

fn dependency_struct_common_binding_for_exprs(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    items: &[ql_ast::Expr],
    scopes: &[HashMap<String, DependencyStructBinding>],
) -> Option<DependencyStructBinding> {
    let mut items = items.iter();
    let first = dependency_struct_binding_for_expr(package, module, items.next()?, scopes)?;
    for item in items {
        let binding = dependency_struct_binding_for_expr(package, module, item, scopes)?;
        if binding != first {
            return None;
        }
    }
    Some(first)
}

fn dependency_struct_element_binding_for_block_expr(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    block: &ql_ast::Block,
    scopes: &[HashMap<String, DependencyStructBinding>],
    iterable_scopes: &DependencyIterableScopes,
) -> Option<DependencyStructBinding> {
    let mut scopes = scopes.to_vec();
    scopes.push(HashMap::new());
    let mut iterable_scopes = iterable_scopes.to_vec();
    iterable_scopes.push(HashMap::new());
    for stmt in &block.statements {
        if let ql_ast::StmtKind::Let {
            pattern, ty, value, ..
        } = &stmt.kind
        {
            bind_dependency_struct_let(
                package,
                module,
                pattern,
                ty.as_ref(),
                value,
                &mut scopes,
                &iterable_scopes,
            );
            bind_dependency_iterable_let(
                package,
                module,
                pattern,
                value,
                &scopes,
                &mut iterable_scopes,
            );
        }
    }
    block.tail.as_ref().and_then(|tail| {
        dependency_struct_element_binding_for_iterable_expr(
            package,
            module,
            tail,
            &scopes,
            &iterable_scopes,
        )
    })
}

fn dependency_struct_question_element_binding_for_block_expr(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    block: &ql_ast::Block,
    scopes: &[HashMap<String, DependencyStructBinding>],
    iterable_scopes: &DependencyIterableScopes,
) -> Option<DependencyStructBinding> {
    let mut scopes = scopes.to_vec();
    scopes.push(HashMap::new());
    let mut iterable_scopes = iterable_scopes.to_vec();
    iterable_scopes.push(HashMap::new());
    for stmt in &block.statements {
        if let ql_ast::StmtKind::Let {
            pattern, ty, value, ..
        } = &stmt.kind
        {
            bind_dependency_struct_let(
                package,
                module,
                pattern,
                ty.as_ref(),
                value,
                &mut scopes,
                &iterable_scopes,
            );
            bind_dependency_iterable_let(
                package,
                module,
                pattern,
                value,
                &scopes,
                &mut iterable_scopes,
            );
        }
    }
    block.tail.as_ref().and_then(|tail| {
        dependency_struct_element_binding_for_question_expr(
            package,
            module,
            tail,
            &scopes,
            &iterable_scopes,
        )
    })
}

fn dependency_struct_element_binding_for_if_expr(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    then_branch: &ql_ast::Block,
    else_branch: &ql_ast::Expr,
    scopes: &[HashMap<String, DependencyStructBinding>],
    iterable_scopes: &DependencyIterableScopes,
) -> Option<DependencyStructBinding> {
    let then_binding = dependency_struct_element_binding_for_block_expr(
        package,
        module,
        then_branch,
        scopes,
        iterable_scopes,
    )?;
    let else_binding = dependency_struct_element_binding_for_iterable_expr(
        package,
        module,
        else_branch,
        scopes,
        iterable_scopes,
    )?;
    (then_binding == else_binding).then_some(then_binding)
}

fn dependency_struct_question_element_binding_for_if_expr(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    then_branch: &ql_ast::Block,
    else_branch: &ql_ast::Expr,
    scopes: &[HashMap<String, DependencyStructBinding>],
    iterable_scopes: &DependencyIterableScopes,
) -> Option<DependencyStructBinding> {
    let then_binding = dependency_struct_question_element_binding_for_block_expr(
        package,
        module,
        then_branch,
        scopes,
        iterable_scopes,
    )?;
    let else_binding = dependency_struct_element_binding_for_question_expr(
        package,
        module,
        else_branch,
        scopes,
        iterable_scopes,
    )?;
    (then_binding == else_binding).then_some(then_binding)
}

fn dependency_struct_element_binding_for_match_expr(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    value: &ql_ast::Expr,
    arms: &[ql_ast::MatchArm],
    scopes: &[HashMap<String, DependencyStructBinding>],
    iterable_scopes: &DependencyIterableScopes,
) -> Option<DependencyStructBinding> {
    let value_binding = dependency_struct_binding_for_expr(package, module, value, scopes);
    let mut resolved = None;
    for arm in arms {
        let mut arm_scopes = scopes.to_vec();
        arm_scopes.push(HashMap::new());
        let mut arm_iterable_scopes = iterable_scopes.to_vec();
        arm_iterable_scopes.push(HashMap::new());
        if let Some(binding) = &value_binding {
            bind_dependency_struct_match_pattern(package, &arm.pattern, binding, &mut arm_scopes);
        }
        shadow_dependency_iterable_pattern(&arm.pattern, &mut arm_iterable_scopes);
        let body_binding = dependency_struct_element_binding_for_iterable_expr(
            package,
            module,
            &arm.body,
            &arm_scopes,
            &arm_iterable_scopes,
        )?;
        if resolved
            .as_ref()
            .is_some_and(|binding| binding != &body_binding)
        {
            return None;
        }
        resolved = Some(body_binding);
    }
    resolved
}

fn dependency_struct_question_element_binding_for_match_expr(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    value: &ql_ast::Expr,
    arms: &[ql_ast::MatchArm],
    scopes: &[HashMap<String, DependencyStructBinding>],
    iterable_scopes: &DependencyIterableScopes,
) -> Option<DependencyStructBinding> {
    let value_binding = dependency_struct_binding_for_expr(package, module, value, scopes);
    let mut resolved = None;
    for arm in arms {
        let mut arm_scopes = scopes.to_vec();
        arm_scopes.push(HashMap::new());
        let mut arm_iterable_scopes = iterable_scopes.to_vec();
        arm_iterable_scopes.push(HashMap::new());
        if let Some(binding) = &value_binding {
            bind_dependency_struct_match_pattern(package, &arm.pattern, binding, &mut arm_scopes);
        }
        shadow_dependency_iterable_pattern(&arm.pattern, &mut arm_iterable_scopes);
        let body_binding = dependency_struct_element_binding_for_question_expr(
            package,
            module,
            &arm.body,
            &arm_scopes,
            &arm_iterable_scopes,
        )?;
        if resolved
            .as_ref()
            .is_some_and(|binding| binding != &body_binding)
        {
            return None;
        }
        resolved = Some(body_binding);
    }
    resolved
}

fn dependency_struct_element_binding_for_call_expr(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    callee: &ql_ast::Expr,
    scopes: &[HashMap<String, DependencyStructBinding>],
) -> Option<DependencyStructBinding> {
    match &callee.kind {
        ql_ast::ExprKind::Name(name) => {
            if let Some(function) = local_function_decl_for_name(module, name) {
                let return_type = function.return_type.as_ref()?;
                dependency_struct_element_binding_for_type_expr(package, module, return_type)
            } else {
                dependency_function_iterable_element_binding_for_local_name(package, module, name)
                    .or_else(|| {
                        dependency_global_iterable_element_binding_for_local_name(
                            package, module, name,
                        )
                    })
            }
        }
        ql_ast::ExprKind::Member { object, field, .. } => {
            let binding = dependency_struct_binding_for_expr(package, module, object, scopes)?;
            if let Some(method) = binding.methods.get(field) {
                let target = method.iterable_element_type_definition.as_ref()?;
                return dependency_struct_binding_for_definition_target(package, target);
            }
            let method = local_receiver_method_decl_for_name(package, module, &binding, field)?;
            let return_type = method.return_type.as_ref()?;
            dependency_struct_element_binding_for_type_expr(package, module, return_type)
        }
        _ => None,
    }
}

fn dependency_struct_element_binding_for_member_expr(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    object: &ql_ast::Expr,
    field: &str,
    scopes: &[HashMap<String, DependencyStructBinding>],
) -> Option<DependencyStructBinding> {
    let binding = dependency_struct_binding_for_expr(package, module, object, scopes)?;
    let field = binding.fields.get(field)?;
    let target = field.iterable_element_type_definition.as_ref()?;
    dependency_struct_binding_for_definition_target(package, target)
}

fn dependency_struct_element_binding_for_question_expr(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    inner: &ql_ast::Expr,
    scopes: &[HashMap<String, DependencyStructBinding>],
    iterable_scopes: &DependencyIterableScopes,
) -> Option<DependencyStructBinding> {
    if let Some(binding) = dependency_struct_element_binding_for_iterable_expr(
        package,
        module,
        inner,
        scopes,
        iterable_scopes,
    ) {
        return Some(binding);
    }

    match &inner.kind {
        ql_ast::ExprKind::Name(name) => {
            dependency_global_question_iterable_element_binding_for_local_name(
                package, module, name,
            )
        }
        ql_ast::ExprKind::Block(block) | ql_ast::ExprKind::Unsafe(block) => {
            dependency_struct_question_element_binding_for_block_expr(
                package,
                module,
                block,
                scopes,
                iterable_scopes,
            )
        }
        ql_ast::ExprKind::If {
            then_branch,
            else_branch: Some(else_branch),
            ..
        } => dependency_struct_question_element_binding_for_if_expr(
            package,
            module,
            then_branch,
            else_branch,
            scopes,
            iterable_scopes,
        ),
        ql_ast::ExprKind::Match { value, arms } => {
            dependency_struct_question_element_binding_for_match_expr(
                package,
                module,
                value,
                arms,
                scopes,
                iterable_scopes,
            )
        }
        ql_ast::ExprKind::Member { object, field, .. } => {
            let binding = dependency_struct_binding_for_expr(package, module, object, scopes)?;
            let field = binding.fields.get(field)?;
            let target = field.question_iterable_element_type_definition.as_ref()?;
            dependency_struct_binding_for_definition_target(package, target)
        }
        ql_ast::ExprKind::Call { callee, .. } => match &callee.kind {
            ql_ast::ExprKind::Name(name) => {
                if let Some(function) = local_function_decl_for_name(module, name) {
                    let return_type = function.return_type.as_ref()?;
                    dependency_struct_question_element_binding_for_type_expr(
                        package,
                        module,
                        return_type,
                    )
                } else {
                    dependency_function_question_iterable_element_binding_for_local_name(
                        package, module, name,
                    )
                    .or_else(|| {
                        dependency_global_question_iterable_element_binding_for_local_name(
                            package, module, name,
                        )
                    })
                }
            }
            ql_ast::ExprKind::Member { object, field, .. } => {
                let binding = dependency_struct_binding_for_expr(package, module, object, scopes)?;
                if let Some(method) = binding.methods.get(field) {
                    let target = method.question_iterable_element_type_definition.as_ref()?;
                    return dependency_struct_binding_for_definition_target(package, target);
                }
                let method = local_receiver_method_decl_for_name(package, module, &binding, field)?;
                let return_type = method.return_type.as_ref()?;
                dependency_struct_question_element_binding_for_type_expr(
                    package,
                    module,
                    return_type,
                )
            }
            _ => None,
        },
        _ => None,
    }
}

pub(crate) fn dependency_struct_element_binding_for_iterable_expr(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    expr: &ql_ast::Expr,
    scopes: &[HashMap<String, DependencyStructBinding>],
    iterable_scopes: &DependencyIterableScopes,
) -> Option<DependencyStructBinding> {
    match &expr.kind {
        ql_ast::ExprKind::Name(name) => {
            dependency_struct_element_binding_for_name(iterable_scopes, name).or_else(|| {
                dependency_global_iterable_element_binding_for_local_name(package, module, name)
            })
        }
        ql_ast::ExprKind::Tuple(items) | ql_ast::ExprKind::Array(items) => {
            dependency_struct_common_binding_for_exprs(package, module, items, scopes)
        }
        ql_ast::ExprKind::RepeatArray { value, .. } => {
            dependency_struct_element_binding_for_iterable_expr(
                package,
                module,
                value,
                scopes,
                iterable_scopes,
            )
        }
        ql_ast::ExprKind::Block(block) | ql_ast::ExprKind::Unsafe(block) => {
            dependency_struct_element_binding_for_block_expr(
                package,
                module,
                block,
                scopes,
                iterable_scopes,
            )
        }
        ql_ast::ExprKind::If {
            then_branch,
            else_branch: Some(else_branch),
            ..
        } => dependency_struct_element_binding_for_if_expr(
            package,
            module,
            then_branch,
            else_branch,
            scopes,
            iterable_scopes,
        ),
        ql_ast::ExprKind::Match { value, arms } => {
            dependency_struct_element_binding_for_match_expr(
                package,
                module,
                value,
                arms,
                scopes,
                iterable_scopes,
            )
        }
        ql_ast::ExprKind::Call { callee, .. } => {
            dependency_struct_element_binding_for_call_expr(package, module, callee, scopes)
        }
        ql_ast::ExprKind::Member { object, field, .. } => {
            dependency_struct_element_binding_for_member_expr(
                package, module, object, field, scopes,
            )
        }
        ql_ast::ExprKind::Question(inner) => dependency_struct_element_binding_for_question_expr(
            package,
            module,
            inner,
            scopes,
            iterable_scopes,
        ),
        _ => None,
    }
}

pub(crate) fn dependency_struct_binding_for_bracket_expr(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    target: &ql_ast::Expr,
    scopes: &[HashMap<String, DependencyStructBinding>],
) -> Option<DependencyStructBinding> {
    let iterable_scopes = DependencyIterableScopes::new();
    dependency_struct_element_binding_for_iterable_expr(
        package,
        module,
        target,
        scopes,
        &iterable_scopes,
    )
}

pub(crate) fn dependency_struct_binding_for_expr(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    expr: &ql_ast::Expr,
    scopes: &[HashMap<String, DependencyStructBinding>],
) -> Option<DependencyStructBinding> {
    match &expr.kind {
        ql_ast::ExprKind::Name(name) => dependency_struct_binding_for_name(scopes, name)
            .or_else(|| dependency_global_binding_for_local_name(package, module, name)),
        ql_ast::ExprKind::Tuple(items) | ql_ast::ExprKind::Array(items) => {
            dependency_struct_common_binding_for_exprs(package, module, items, scopes)
        }
        ql_ast::ExprKind::RepeatArray { value, .. } => {
            dependency_struct_binding_for_expr(package, module, value, scopes)
        }
        ql_ast::ExprKind::StructLiteral { path, .. } => {
            let [root_name] = path.segments.as_slice() else {
                return None;
            };
            dependency_struct_binding_for_local_name(package, module, root_name)
        }
        ql_ast::ExprKind::Block(block) | ql_ast::ExprKind::Unsafe(block) => {
            dependency_struct_binding_for_block_expr(package, module, block, scopes)
        }
        ql_ast::ExprKind::If {
            then_branch,
            else_branch: Some(else_branch),
            ..
        } => {
            dependency_struct_binding_for_if_expr(package, module, then_branch, else_branch, scopes)
        }
        ql_ast::ExprKind::Match { value, arms } => {
            dependency_struct_binding_for_match_expr(package, module, value, arms, scopes)
        }
        ql_ast::ExprKind::Member { object, field, .. } => {
            dependency_struct_binding_for_member_expr(package, module, object, field, scopes)
        }
        ql_ast::ExprKind::Call { callee, .. } => {
            dependency_struct_binding_for_call_expr(package, module, callee, scopes)
        }
        ql_ast::ExprKind::Bracket { target, .. } => {
            dependency_struct_binding_for_bracket_expr(package, module, target, scopes)
        }
        ql_ast::ExprKind::Question(inner) => {
            dependency_struct_binding_for_question_expr(package, module, inner, scopes)
        }
        _ => None,
    }
}

pub(crate) fn bind_dependency_struct_param(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    param: &ql_ast::Param,
    receiver_binding: Option<&DependencyStructBinding>,
    scopes: &mut [HashMap<String, DependencyStructBinding>],
) {
    let scope = scopes.last_mut().expect("scope stack must be non-empty");
    match param {
        ql_ast::Param::Regular { name, ty, .. } => {
            let Some(binding) = dependency_struct_binding_for_type_expr(package, module, ty) else {
                return;
            };
            scope.insert(name.clone(), binding);
        }
        ql_ast::Param::Receiver { .. } => {
            let Some(binding) = receiver_binding else {
                return;
            };
            scope.insert(String::from("self"), binding.clone());
        }
    }
}

pub(crate) fn bind_dependency_struct_pattern(
    package: &PackageAnalysis,
    pattern: &ql_ast::Pattern,
    binding: &DependencyStructBinding,
    scopes: &mut [HashMap<String, DependencyStructBinding>],
) {
    match &pattern.kind {
        ql_ast::PatternKind::Name(name) => {
            scopes
                .last_mut()
                .expect("scope stack must be non-empty")
                .insert(name.clone(), binding.clone());
        }
        ql_ast::PatternKind::Tuple(items) | ql_ast::PatternKind::Array(items) => {
            for item in items {
                bind_dependency_struct_pattern(package, item, binding, scopes);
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
                    bind_dependency_struct_pattern(package, pattern, &field_binding, scopes);
                } else {
                    scopes
                        .last_mut()
                        .expect("scope stack must be non-empty")
                        .insert(field.name.clone(), field_binding);
                }
            }
        }
        _ => {}
    }
}
