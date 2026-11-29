//! Indexing dependency interface symbols and import completions.

use ql_ast::Item as AstItem;
use ql_ast::ItemKind as AstItemKind;
use ql_ast::Visibility as AstVisibility;
use ql_project::InterfaceArtifact;
use ql_project::InterfaceModule;
use ql_resolve::ImportBinding;
use ql_span::Span;

use crate::dependency_semantic::{
    DependencyImportCompletionContext, DependencyImportPathMatch, dependency_import_path_match,
};
use crate::query::{CompletionItem, SymbolKind};
use crate::types::{DependencyInterface, DependencySymbol};
pub(crate) fn index_dependency_symbols(artifact: &InterfaceArtifact) -> Vec<DependencySymbol> {
    let mut symbols = Vec::new();
    for module in &artifact.modules {
        index_interface_module_symbols(&artifact.package_name, module, &mut symbols);
    }
    symbols
}

fn index_interface_module_symbols(
    package_name: &str,
    module: &InterfaceModule,
    symbols: &mut Vec<DependencySymbol>,
) {
    for item in &module.syntax.items {
        index_interface_item_symbols(package_name, module, item, symbols);
    }
}

fn index_interface_item_symbols(
    package_name: &str,
    module: &InterfaceModule,
    item: &AstItem,
    symbols: &mut Vec<DependencySymbol>,
) {
    match &item.kind {
        AstItemKind::Function(function) if is_public(&function.visibility) => {
            push_dependency_symbol(
                package_name,
                &module.source_path,
                SymbolKind::Function,
                &function.name,
                function.span,
                interface_detail_text(&module.contents, function.span, &function.name),
                symbols,
            )
        }
        AstItemKind::Const(global) if is_public(&global.visibility) => push_dependency_symbol(
            package_name,
            &module.source_path,
            SymbolKind::Const,
            &global.name,
            item.span,
            interface_detail_text(&module.contents, item.span, &global.name),
            symbols,
        ),
        AstItemKind::Static(global) if is_public(&global.visibility) => push_dependency_symbol(
            package_name,
            &module.source_path,
            SymbolKind::Static,
            &global.name,
            item.span,
            interface_detail_text(&module.contents, item.span, &global.name),
            symbols,
        ),
        AstItemKind::Struct(struct_decl) if is_public(&struct_decl.visibility) => {
            push_dependency_symbol(
                package_name,
                &module.source_path,
                SymbolKind::Struct,
                &struct_decl.name,
                item.span,
                interface_detail_text(&module.contents, item.span, &struct_decl.name),
                symbols,
            );
        }
        AstItemKind::Enum(enum_decl) if is_public(&enum_decl.visibility) => {
            push_dependency_symbol(
                package_name,
                &module.source_path,
                SymbolKind::Enum,
                &enum_decl.name,
                item.span,
                interface_detail_text(&module.contents, item.span, &enum_decl.name),
                symbols,
            );
        }
        AstItemKind::Trait(trait_decl) if is_public(&trait_decl.visibility) => {
            push_dependency_symbol(
                package_name,
                &module.source_path,
                SymbolKind::Trait,
                &trait_decl.name,
                item.span,
                interface_detail_text(&module.contents, item.span, &trait_decl.name),
                symbols,
            );
            for method in &trait_decl.methods {
                push_dependency_symbol(
                    package_name,
                    &module.source_path,
                    SymbolKind::Method,
                    &method.name,
                    method.span,
                    interface_detail_text(&module.contents, method.span, &method.name),
                    symbols,
                );
            }
        }
        AstItemKind::Impl(impl_block) => {
            for method in impl_block
                .methods
                .iter()
                .filter(|method| is_public(&method.visibility))
            {
                push_dependency_symbol(
                    package_name,
                    &module.source_path,
                    SymbolKind::Method,
                    &method.name,
                    method.span,
                    interface_detail_text(&module.contents, method.span, &method.name),
                    symbols,
                );
            }
        }
        AstItemKind::Extend(extend_block) => {
            for method in extend_block
                .methods
                .iter()
                .filter(|method| is_public(&method.visibility))
            {
                push_dependency_symbol(
                    package_name,
                    &module.source_path,
                    SymbolKind::Method,
                    &method.name,
                    method.span,
                    interface_detail_text(&module.contents, method.span, &method.name),
                    symbols,
                );
            }
        }
        AstItemKind::TypeAlias(type_alias) if is_public(&type_alias.visibility) => {
            push_dependency_symbol(
                package_name,
                &module.source_path,
                SymbolKind::TypeAlias,
                &type_alias.name,
                item.span,
                interface_detail_text(&module.contents, item.span, &type_alias.name),
                symbols,
            );
        }
        AstItemKind::ExternBlock(extern_block) if is_public(&extern_block.visibility) => {
            for function in &extern_block.functions {
                push_dependency_symbol(
                    package_name,
                    &module.source_path,
                    SymbolKind::Function,
                    &function.name,
                    function.span,
                    interface_detail_text(&module.contents, function.span, &function.name),
                    symbols,
                );
            }
        }
        _ => {}
    }
}

pub(crate) fn push_dependency_symbol(
    package_name: &str,
    source_path: &str,
    kind: SymbolKind,
    name: &str,
    span: Span,
    detail: String,
    symbols: &mut Vec<DependencySymbol>,
) {
    symbols.push(DependencySymbol {
        package_name: package_name.to_owned(),
        source_path: source_path.to_owned(),
        kind,
        name: name.to_owned(),
        detail,
        span,
    });
}

pub(crate) fn interface_detail_text(source: &str, span: Span, fallback_name: &str) -> String {
    let detail = source
        .get(span.start..span.end)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .unwrap_or(fallback_name);
    detail
        .strip_prefix("pub ")
        .unwrap_or(detail)
        .trim()
        .to_owned()
}

pub(crate) fn source_function_detail_text(source: &str, span: Span, fallback_name: &str) -> String {
    let detail = interface_detail_text(source, span, fallback_name);
    detail
        .split_once('{')
        .map(|(signature, _)| signature.trim().to_owned())
        .unwrap_or(detail)
}

pub(crate) fn is_public(visibility: &AstVisibility) -> bool {
    matches!(visibility, AstVisibility::Public)
}

pub(crate) fn dependency_matches_import(
    dependency: &DependencyInterface,
    binding: &ImportBinding,
) -> bool {
    let prefix_segments = binding
        .path
        .segments
        .split_last()
        .map(|(_, prefix)| prefix)
        .unwrap_or(&[]);
    if prefix_segments.is_empty() {
        return true;
    }

    dependency
        .import_path_variants()
        .iter()
        .any(|segments| dependency_import_path_match(segments, prefix_segments).is_exact())
}

pub(crate) fn dependency_completion_items(
    dependency: &DependencyInterface,
    context: &DependencyImportCompletionContext,
) -> Vec<CompletionItem> {
    let mut items = Vec::new();
    for segments in dependency.import_path_variants() {
        match dependency_import_path_match(&segments, &context.completed_segments) {
            DependencyImportPathMatch::None => {}
            DependencyImportPathMatch::PathPrefix(next_segment) => {
                if context
                    .excluded_item_names
                    .iter()
                    .any(|name| name == next_segment)
                {
                    continue;
                }
                items.push(CompletionItem {
                    label: next_segment.to_owned(),
                    insert_text: next_segment.to_owned(),
                    kind: SymbolKind::Import,
                    detail: format!("package {}", segments.join(".")),
                    ty: None,
                    source_package: None,
                });
            }
            DependencyImportPathMatch::Exact => {
                items.extend(
                    dependency
                        .symbols()
                        .iter()
                        .filter(|symbol| {
                            !context
                                .excluded_item_names
                                .iter()
                                .any(|name| name == &symbol.name)
                        })
                        .map(|symbol| CompletionItem {
                            label: symbol.name.clone(),
                            insert_text: symbol.name.clone(),
                            kind: symbol.kind,
                            detail: symbol.detail.clone(),
                            ty: None,
                            source_package: Some(symbol.package_name.clone()),
                        }),
                );
            }
        }
    }
    items
}
