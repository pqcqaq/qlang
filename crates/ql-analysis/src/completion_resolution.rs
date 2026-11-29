//! Resolving public struct members and methods for completion targets.

use std::collections::HashMap;
use std::fs;

use ql_ast::ItemKind as AstItemKind;
use ql_parser::parse_source;
use ql_project::default_interface_path;
use ql_span::Span;

use crate::broken_source::dependency_member_receiver_binding_in_broken_source;
use crate::completion_sites::dependency_member_site_in_broken_source;
use crate::dependency_semantic::{dependency_struct_field_detail, dependency_variant_detail};
use crate::implementation::dependency_type_expr_targets_name;
use crate::member_completion::{
    DependencyMemberCompletionKind, dependency_member_completion_binding,
};
use crate::package::{
    normalized_module_source_path, package_module_matches_source_path, package_module_source_path,
};
use crate::query::{CompletionItem, SymbolKind};
use crate::root_binding::render_dependency_type_expr;
use crate::symbol_index::{interface_detail_text, is_public, source_function_detail_text};
use crate::types::{
    BrokenSourceValueSegmentKind, DependencyDefinitionTarget, DependencyInterface,
    DependencyStructBinding, DependencyStructCompletionTarget, DependencyStructResolvedField,
    DependencyStructResolvedMethod, DependencySymbol, PackageAnalysis, PackageModuleAnalysis,
};
pub(crate) fn package_module_for_source_path<'a>(
    package: &'a PackageAnalysis,
    source_path: &str,
) -> Option<&'a PackageModuleAnalysis> {
    package
        .modules
        .iter()
        .find(|module| package_module_matches_source_path(package, module.path(), source_path))
}

pub(crate) fn enum_variant_completions_in_module_source(
    module_source: &str,
    enum_name: &str,
) -> Option<Vec<CompletionItem>> {
    let module = parse_source(module_source).ok()?;
    let enum_decl = module.items.iter().find_map(|item| match &item.kind {
        AstItemKind::Enum(enum_decl)
            if is_public(&enum_decl.visibility) && enum_decl.name == enum_name =>
        {
            Some(enum_decl)
        }
        _ => None,
    })?;

    let mut items = enum_decl
        .variants
        .iter()
        .map(|variant| CompletionItem {
            label: variant.name.clone(),
            insert_text: variant.name.clone(),
            kind: SymbolKind::Variant,
            detail: dependency_variant_detail(&enum_decl.name, variant),
            ty: Some(enum_decl.name.clone()),
            source_package: None,
        })
        .collect::<Vec<_>>();
    items.sort_by(|left, right| {
        left.label
            .cmp(&right.label)
            .then_with(|| left.detail.cmp(&right.detail))
    });
    Some(items)
}

pub(crate) fn dependency_struct_completion_target(
    dependency: &DependencyInterface,
    symbol: &DependencySymbol,
) -> Option<DependencyStructCompletionTarget> {
    (symbol.kind == SymbolKind::Struct).then(|| DependencyStructCompletionTarget {
        package_name: dependency.artifact.package_name.clone(),
        manifest_path: dependency.manifest.manifest_path.clone(),
        source_path: symbol.source_path.clone(),
        struct_name: symbol.name.clone(),
        path: dependency.interface_path.clone(),
    })
}

pub(crate) fn dependency_member_completion_target_in_source_at(
    package: &PackageAnalysis,
    source: &str,
    offset: usize,
    kind: DependencyMemberCompletionKind,
) -> Option<DependencyStructCompletionTarget> {
    let module = parse_source(source).ok()?;
    let target_kind = match kind {
        DependencyMemberCompletionKind::Field => DependencyMemberCompletionKind::FieldReceiver,
        DependencyMemberCompletionKind::Method => DependencyMemberCompletionKind::MethodReceiver,
        other => other,
    };
    let binding =
        dependency_member_completion_binding(package, &module, source, offset, target_kind)?;
    Some(DependencyStructCompletionTarget {
        package_name: binding.package_name,
        manifest_path: binding.manifest_path,
        source_path: binding.source_path,
        struct_name: binding.struct_name,
        path: binding.path,
    })
}

pub(crate) fn dependency_member_completion_target_in_broken_source(
    package: &PackageAnalysis,
    source: &str,
    offset: usize,
    kind: DependencyMemberCompletionKind,
) -> Option<DependencyStructCompletionTarget> {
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
    let binding = dependency_member_receiver_binding_in_broken_source(package, source, &site)?;
    Some(DependencyStructCompletionTarget {
        package_name: binding.package_name,
        manifest_path: binding.manifest_path,
        source_path: binding.source_path,
        struct_name: binding.struct_name,
        path: binding.path,
    })
}

pub(crate) fn public_struct_completion_binding(
    package: &PackageAnalysis,
    source_path: &str,
    struct_name: &str,
) -> Option<DependencyStructBinding> {
    let module = package_module_for_source_path(package, source_path)?;
    let module_source = fs::read_to_string(module.path())
        .ok()?
        .replace("\r\n", "\n");
    public_struct_completion_binding_in_source(package, source_path, &module_source, struct_name)
}

fn public_type_symbol_in_module(
    module: &ql_ast::Module,
    type_name: &str,
) -> Vec<(SymbolKind, Span, String)> {
    module
        .items
        .iter()
        .filter_map(|item| match &item.kind {
            AstItemKind::Struct(struct_decl)
                if is_public(&struct_decl.visibility) && struct_decl.name == type_name =>
            {
                Some((
                    SymbolKind::Struct,
                    struct_decl.name_span,
                    struct_decl.name.clone(),
                ))
            }
            AstItemKind::Enum(enum_decl)
                if is_public(&enum_decl.visibility) && enum_decl.name == type_name =>
            {
                Some((
                    SymbolKind::Enum,
                    enum_decl.name_span,
                    enum_decl.name.clone(),
                ))
            }
            AstItemKind::Trait(trait_decl)
                if is_public(&trait_decl.visibility) && trait_decl.name == type_name =>
            {
                Some((
                    SymbolKind::Trait,
                    trait_decl.name_span,
                    trait_decl.name.clone(),
                ))
            }
            AstItemKind::TypeAlias(type_alias)
                if is_public(&type_alias.visibility) && type_alias.name == type_name =>
            {
                Some((
                    SymbolKind::TypeAlias,
                    type_alias.name_span,
                    type_alias.name.clone(),
                ))
            }
            _ => None,
        })
        .collect()
}

fn package_public_type_target_for_type_expr_with_override(
    package: &PackageAnalysis,
    source_override: Option<(&str, &ql_ast::Module)>,
    ty: &ql_ast::TypeExpr,
) -> Option<DependencyDefinitionTarget> {
    let ql_ast::TypeExprKind::Named { path, .. } = &ty.kind else {
        return None;
    };
    let [type_name] = path.segments.as_slice() else {
        return None;
    };

    let mut matches = Vec::<(SymbolKind, Span, String, String)>::new();
    if let Some((override_source_path, override_module)) = source_override {
        matches.extend(
            public_type_symbol_in_module(override_module, type_name)
                .into_iter()
                .map(|(kind, span, name)| {
                    (
                        kind,
                        span,
                        normalized_module_source_path(override_source_path),
                        name,
                    )
                }),
        );
    }

    for module in &package.modules {
        let Some(module_source_path) = package_module_source_path(package, module.path()) else {
            continue;
        };
        if source_override.is_some_and(|(override_source_path, _)| {
            normalized_module_source_path(override_source_path) == module_source_path
        }) {
            continue;
        }
        matches.extend(
            public_type_symbol_in_module(module.analysis().ast(), type_name)
                .into_iter()
                .map(|(kind, span, name)| (kind, span, module_source_path.clone(), name)),
        );
    }

    if matches.len() != 1 {
        return None;
    }
    let (kind, span, source_path, name) = matches.pop()?;
    Some(DependencyDefinitionTarget {
        package_name: package.manifest.package.as_ref()?.name.clone(),
        manifest_path: package.manifest.manifest_path.clone(),
        source_path,
        kind,
        name,
        path: default_interface_path(&package.manifest).ok()?,
        span,
    })
}

fn package_question_inner_type_target_for_type_expr_with_override(
    package: &PackageAnalysis,
    source_override: Option<(&str, &ql_ast::Module)>,
    ty: &ql_ast::TypeExpr,
) -> Option<DependencyDefinitionTarget> {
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
    package_public_type_target_for_type_expr_with_override(package, source_override, inner).or_else(
        || {
            package_question_inner_type_target_for_type_expr_with_override(
                package,
                source_override,
                inner,
            )
        },
    )
}

fn package_common_type_target_for_type_exprs_with_override(
    package: &PackageAnalysis,
    source_override: Option<(&str, &ql_ast::Module)>,
    items: &[ql_ast::TypeExpr],
) -> Option<DependencyDefinitionTarget> {
    let mut items = items.iter();
    let first = package_public_type_target_for_type_expr_with_override(
        package,
        source_override,
        items.next()?,
    )?;
    for item in items {
        let target =
            package_public_type_target_for_type_expr_with_override(package, source_override, item)?;
        if target != first {
            return None;
        }
    }
    Some(first)
}

fn package_iterable_element_type_target_for_type_expr_with_override(
    package: &PackageAnalysis,
    source_override: Option<(&str, &ql_ast::Module)>,
    ty: &ql_ast::TypeExpr,
) -> Option<DependencyDefinitionTarget> {
    match &ty.kind {
        ql_ast::TypeExprKind::Array { element, .. } => {
            package_public_type_target_for_type_expr_with_override(
                package,
                source_override,
                element,
            )
        }
        ql_ast::TypeExprKind::Tuple(items) => {
            package_common_type_target_for_type_exprs_with_override(package, source_override, items)
        }
        _ => None,
    }
}

fn package_question_inner_iterable_element_type_target_for_type_expr_with_override(
    package: &PackageAnalysis,
    source_override: Option<(&str, &ql_ast::Module)>,
    ty: &ql_ast::TypeExpr,
) -> Option<DependencyDefinitionTarget> {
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
    package_iterable_element_type_target_for_type_expr_with_override(
        package,
        source_override,
        inner,
    )
    .or_else(|| {
        package_question_inner_iterable_element_type_target_for_type_expr_with_override(
            package,
            source_override,
            inner,
        )
    })
}

pub(crate) fn public_struct_completion_binding_in_source(
    package: &PackageAnalysis,
    source_path: &str,
    module_source: &str,
    struct_name: &str,
) -> Option<DependencyStructBinding> {
    package_module_for_source_path(package, source_path)?;
    let module = parse_source(module_source).ok()?;
    let (struct_decl, detail) = module.items.iter().find_map(|item| match &item.kind {
        AstItemKind::Struct(struct_decl)
            if is_public(&struct_decl.visibility) && struct_decl.name == struct_name =>
        {
            Some((
                struct_decl,
                interface_detail_text(module_source, item.span, &struct_decl.name),
            ))
        }
        _ => None,
    })?;
    let fields = struct_decl
        .fields
        .iter()
        .map(|field| {
            (
                field.name.clone(),
                DependencyStructResolvedField {
                    name: field.name.clone(),
                    detail: dependency_struct_field_detail(field),
                    ty: render_dependency_type_expr(&field.ty),
                    definition_span: field.name_span,
                    type_definition: package_public_type_target_for_type_expr_with_override(
                        package,
                        Some((source_path, &module)),
                        &field.ty,
                    ),
                    question_type_definition:
                        package_question_inner_type_target_for_type_expr_with_override(
                            package,
                            Some((source_path, &module)),
                            &field.ty,
                        ),
                    iterable_element_type_definition:
                        package_iterable_element_type_target_for_type_expr_with_override(
                            package,
                            Some((source_path, &module)),
                            &field.ty,
                        ),
                    question_iterable_element_type_definition:
                        package_question_inner_iterable_element_type_target_for_type_expr_with_override(
                            package,
                            Some((source_path, &module)),
                            &field.ty,
                        ),
                },
            )
        })
        .collect::<HashMap<_, _>>();

    Some(DependencyStructBinding {
        package_name: package.manifest.package.as_ref()?.name.clone(),
        manifest_path: package.manifest.manifest_path.clone(),
        source_path: source_path.to_owned(),
        struct_name: struct_name.to_owned(),
        detail,
        path: default_interface_path(&package.manifest).ok()?,
        definition_span: struct_decl.name_span,
        fields,
        methods: public_struct_methods_for_source_path(
            package,
            struct_name,
            Some((source_path, module_source)),
        ),
    })
}

fn public_struct_methods_for_source_path(
    package: &PackageAnalysis,
    struct_name: &str,
    source_override: Option<(&str, &str)>,
) -> HashMap<String, DependencyStructResolvedMethod> {
    let mut impl_candidates: HashMap<String, Vec<DependencyStructResolvedMethod>> = HashMap::new();
    let mut extend_candidates: HashMap<String, Vec<DependencyStructResolvedMethod>> =
        HashMap::new();

    for module in &package.modules {
        let Some(module_source_path) = package_module_source_path(package, module.path()) else {
            continue;
        };
        let (module_source, module_ast) = if let Some((override_source_path, override_source)) =
            source_override
            && normalized_module_source_path(override_source_path) == module_source_path
        {
            if let Ok(parsed_module) = parse_source(override_source) {
                (override_source.replace("\r\n", "\n"), parsed_module)
            } else {
                let Ok(module_source) = fs::read_to_string(module.path()) else {
                    continue;
                };
                (
                    module_source.replace("\r\n", "\n"),
                    module.analysis().ast().clone(),
                )
            }
        } else {
            let Ok(module_source) = fs::read_to_string(module.path()) else {
                continue;
            };
            (
                module_source.replace("\r\n", "\n"),
                module.analysis().ast().clone(),
            )
        };
        for item in &module_ast.items {
            match &item.kind {
                AstItemKind::Impl(impl_block)
                    if dependency_type_expr_targets_name(&impl_block.target, struct_name) =>
                {
                    for method in impl_block
                        .methods
                        .iter()
                        .filter(|method| is_public(&method.visibility))
                    {
                        impl_candidates
                            .entry(method.name.clone())
                            .or_default()
                            .push(DependencyStructResolvedMethod {
                                name: method.name.clone(),
                                source_path: module_source_path.clone(),
                                detail: source_function_detail_text(
                                    &module_source,
                                    method.span,
                                    &method.name,
                                ),
                                return_type: method
                                    .return_type
                                    .as_ref()
                                    .map(render_dependency_type_expr),
                                definition_span: method.name_span,
                                return_type_definition: method.return_type.as_ref().and_then(|ty| {
                                    package_public_type_target_for_type_expr_with_override(
                                        package,
                                        Some((module_source_path.as_str(), &module_ast)),
                                        ty,
                                    )
                                }),
                                question_return_type_definition: method
                                    .return_type
                                    .as_ref()
                                    .and_then(|ty| {
                                        package_question_inner_type_target_for_type_expr_with_override(
                                            package,
                                            Some((module_source_path.as_str(), &module_ast)),
                                            ty,
                                        )
                                    }),
                                iterable_element_type_definition: method
                                    .return_type
                                    .as_ref()
                                    .and_then(|ty| {
                                        package_iterable_element_type_target_for_type_expr_with_override(
                                            package,
                                            Some((module_source_path.as_str(), &module_ast)),
                                            ty,
                                        )
                                    }),
                                question_iterable_element_type_definition: method
                                    .return_type
                                    .as_ref()
                                    .and_then(|ty| {
                                        package_question_inner_iterable_element_type_target_for_type_expr_with_override(
                                            package,
                                            Some((module_source_path.as_str(), &module_ast)),
                                            ty,
                                        )
                                    }),
                            });
                    }
                }
                AstItemKind::Extend(extend_block)
                    if dependency_type_expr_targets_name(&extend_block.target, struct_name) =>
                {
                    for method in extend_block
                        .methods
                        .iter()
                        .filter(|method| is_public(&method.visibility))
                    {
                        extend_candidates
                            .entry(method.name.clone())
                            .or_default()
                            .push(DependencyStructResolvedMethod {
                                name: method.name.clone(),
                                source_path: module_source_path.clone(),
                                detail: source_function_detail_text(
                                    &module_source,
                                    method.span,
                                    &method.name,
                                ),
                                return_type: method
                                    .return_type
                                    .as_ref()
                                    .map(render_dependency_type_expr),
                                definition_span: method.name_span,
                                return_type_definition: method.return_type.as_ref().and_then(|ty| {
                                    package_public_type_target_for_type_expr_with_override(
                                        package,
                                        Some((module_source_path.as_str(), &module_ast)),
                                        ty,
                                    )
                                }),
                                question_return_type_definition: method
                                    .return_type
                                    .as_ref()
                                    .and_then(|ty| {
                                        package_question_inner_type_target_for_type_expr_with_override(
                                            package,
                                            Some((module_source_path.as_str(), &module_ast)),
                                            ty,
                                        )
                                    }),
                                iterable_element_type_definition: method
                                    .return_type
                                    .as_ref()
                                    .and_then(|ty| {
                                        package_iterable_element_type_target_for_type_expr_with_override(
                                            package,
                                            Some((module_source_path.as_str(), &module_ast)),
                                            ty,
                                        )
                                    }),
                                question_iterable_element_type_definition: method
                                    .return_type
                                    .as_ref()
                                    .and_then(|ty| {
                                        package_question_inner_iterable_element_type_target_for_type_expr_with_override(
                                            package,
                                            Some((module_source_path.as_str(), &module_ast)),
                                            ty,
                                        )
                                    }),
                            });
                    }
                }
                _ => {}
            }
        }
    }

    let mut methods = HashMap::new();
    for (name, candidates) in impl_candidates {
        if candidates.len() == 1 {
            methods.insert(name, candidates.into_iter().next().unwrap());
        }
    }
    for (name, candidates) in extend_candidates {
        if methods.contains_key(&name) || candidates.len() != 1 {
            continue;
        }
        methods.insert(name, candidates.into_iter().next().unwrap());
    }
    methods
}
