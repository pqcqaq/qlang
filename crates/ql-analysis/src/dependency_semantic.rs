//! Semantic tokens and semantic targets derived from dependency imports.

use std::collections::HashMap;

use ql_lexer::TokenKind;
use ql_lexer::lex;
use ql_span::Span;

use crate::broken_source::{
    dependency_import_bindings_in_tokens, dependency_import_local_names_in_module,
    dependency_member_receiver_binding_in_broken_source,
    dependency_resolved_import_targets_in_tokens, dependency_symbol_for_broken_source_target,
    dependency_value_occurrences_in_broken_source,
};
use crate::completion_sites::dependency_member_sites_in_broken_source;
use crate::occurrences::dependency_import_occurrence_in_module;
use crate::query::{CompletionItem, SemanticTokenOccurrence, SymbolKind};
use crate::rename::{
    dependency_import_binding_for_local_name, dependency_import_bindings_for_use_decl,
};
use crate::root_binding::render_dependency_type_expr;
use crate::types::{
    BrokenSourceValueSegmentKind, DependencyImportSemanticTarget, DependencyInterface,
    DependencySymbol, PackageAnalysis,
};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DependencyImportPathMatch<'a> {
    None,
    PathPrefix(&'a str),
    Exact,
}

impl DependencyImportPathMatch<'_> {
    pub(crate) const fn is_exact(self) -> bool {
        matches!(self, Self::Exact)
    }
}

pub(crate) fn dependency_import_path_match<'a>(
    path_segments: &'a [String],
    completed_segments: &[String],
) -> DependencyImportPathMatch<'a> {
    if completed_segments.len() > path_segments.len() {
        return DependencyImportPathMatch::None;
    }

    if !completed_segments
        .iter()
        .zip(path_segments.iter())
        .all(|(left, right)| left == right)
    {
        return DependencyImportPathMatch::None;
    }

    if completed_segments.len() == path_segments.len() {
        DependencyImportPathMatch::Exact
    } else {
        DependencyImportPathMatch::PathPrefix(path_segments[completed_segments.len()].as_str())
    }
}

#[derive(Debug)]
pub(crate) struct DependencyImportCompletionContext {
    pub(crate) completed_segments: Vec<String>,
    pub(crate) excluded_item_names: Vec<String>,
}

pub(crate) fn dependency_import_completion_context(
    source: &str,
    offset: usize,
) -> Option<DependencyImportCompletionContext> {
    let offset = offset.min(source.len());
    let line_start = source[..offset]
        .rfind('\n')
        .map(|index| index + 1)
        .unwrap_or(0);
    let line_end = source[offset..]
        .find('\n')
        .map(|index| offset + index)
        .unwrap_or(source.len());
    let line_prefix = source.get(line_start..offset)?;
    let trimmed_prefix = line_prefix.trim_start();
    let path_prefix = trimmed_prefix.strip_prefix("use ")?;
    let line_suffix = source.get(offset..line_end)?;
    if path_prefix.contains('}') {
        return None;
    }
    if line_suffix.trim_start().starts_with("as ") {
        return None;
    }

    if path_prefix.contains('{') {
        if path_prefix.matches('{').count() != 1 {
            return None;
        }
        let (group_prefix, group_items_prefix) = path_prefix.split_once('{')?;
        let group_items = group_items_prefix.split(',').collect::<Vec<_>>();
        let current_item_prefix = group_items_prefix
            .rsplit(',')
            .next()
            .map(str::trim)
            .unwrap_or_default();
        if current_item_prefix.starts_with("as ") || current_item_prefix.contains(" as ") {
            return None;
        }
        return Some(DependencyImportCompletionContext {
            completed_segments: dependency_import_path_segments(
                group_prefix.trim().trim_end_matches('.'),
                false,
            ),
            excluded_item_names: group_items
                .iter()
                .take(group_items.len().saturating_sub(1))
                .filter_map(|item| dependency_group_item_name(item))
                .collect(),
        });
    }

    Some(DependencyImportCompletionContext {
        completed_segments: dependency_import_path_segments(
            path_prefix,
            !path_prefix.ends_with('.'),
        ),
        excluded_item_names: Vec::new(),
    })
}

fn dependency_import_path_segments(path_prefix: &str, drop_last_segment: bool) -> Vec<String> {
    let mut segments = path_prefix
        .split('.')
        .map(str::trim)
        .filter(|segment| !segment.is_empty())
        .map(ToOwned::to_owned)
        .collect::<Vec<_>>();
    if drop_last_segment {
        segments.pop();
    }
    segments
}

fn dependency_group_item_name(item: &str) -> Option<String> {
    let item = item.trim();
    if item.is_empty() {
        return None;
    }

    item.split_once(" as ")
        .map(|(name, _)| name)
        .unwrap_or(item)
        .split('.')
        .next_back()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(ToOwned::to_owned)
}

pub(crate) fn dependency_variant_completion_root_offset(
    source: &str,
    offset: usize,
) -> Option<usize> {
    dependency_variant_reference_at(source, offset).map(|(root_offset, _, _)| root_offset)
}

fn dependency_identifier_start(source: &str, end: usize) -> usize {
    let bytes = source.as_bytes();
    let mut start = end.min(bytes.len());
    while start > 0 && is_dependency_identifier_byte(bytes[start - 1]) {
        start -= 1;
    }
    start
}

fn is_dependency_identifier_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'`'
}

pub(crate) fn dependency_identifier_end(source: &str, start: usize) -> usize {
    let bytes = source.as_bytes();
    let mut end = start.min(bytes.len());
    while end < bytes.len() && is_dependency_identifier_byte(bytes[end]) {
        end += 1;
    }
    end
}

pub(crate) fn dependency_variant_reference_at(
    source: &str,
    offset: usize,
) -> Option<(usize, Span, String)> {
    let offset = offset.min(source.len());
    let member_start = dependency_identifier_start(source, offset);
    let member_end = dependency_identifier_end(source, member_start);
    if member_start == member_end {
        return None;
    }
    if member_start == 0 || source.as_bytes().get(member_start - 1) != Some(&b'.') {
        return None;
    }

    let root_end = member_start - 1;
    let root_start = dependency_identifier_start(source, root_end);
    if root_start == root_end {
        return None;
    }
    if root_start > 0 && source.as_bytes().get(root_start - 1) == Some(&b'.') {
        return None;
    }

    let variant_name = source.get(member_start..member_end)?.to_owned();
    Some((
        root_start,
        Span::new(member_start, member_end),
        variant_name,
    ))
}

fn dependency_variant_semantic_tokens_in_module(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    source: &str,
) -> Vec<SemanticTokenOccurrence> {
    let mut tokens = Vec::new();
    for (dot_offset, _) in source.match_indices('.') {
        let member_offset = dot_offset + 1;
        let Some((root_offset, span, variant_name)) =
            dependency_variant_reference_at(source, member_offset)
        else {
            continue;
        };
        if span.start != member_offset {
            continue;
        }

        let root_end = dependency_identifier_end(source, root_offset);
        let Some(root_name) = source.get(root_offset..root_end) else {
            continue;
        };
        let Some((dependency, symbol)) =
            dependency_import_binding_for_local_name(package, module, root_name)
        else {
            continue;
        };
        if dependency.variant_for(symbol, &variant_name).is_none() {
            continue;
        }

        tokens.push(SemanticTokenOccurrence {
            span,
            kind: SymbolKind::Variant,
        });
    }
    tokens
}

pub(crate) fn dependency_variant_detail(enum_name: &str, variant: &ql_ast::EnumVariant) -> String {
    match &variant.fields {
        ql_ast::VariantFields::Unit => format!("variant {}.{}", enum_name, variant.name),
        ql_ast::VariantFields::Tuple(items) => format!(
            "variant {}.{}({})",
            enum_name,
            variant.name,
            items
                .iter()
                .map(render_dependency_type_expr)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        ql_ast::VariantFields::Struct(fields) => format!(
            "variant {}.{} {{ {} }}",
            enum_name,
            variant.name,
            fields
                .iter()
                .map(|field| format!("{}: {}", field.name, render_dependency_type_expr(&field.ty)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

pub(crate) fn dependency_struct_field_detail(field: &ql_ast::FieldDecl) -> String {
    format!(
        "field {}: {}",
        field.name,
        render_dependency_type_expr(&field.ty)
    )
}

pub(crate) fn dependency_struct_field_completion_items(
    dependency: &DependencyInterface,
    symbol: &DependencySymbol,
    excluded_field_names: &[String],
) -> Option<Vec<CompletionItem>> {
    let mut items = dependency
        .struct_decl_for(symbol)?
        .fields
        .iter()
        .filter(|field| !excluded_field_names.iter().any(|name| name == &field.name))
        .map(|field| CompletionItem {
            label: field.name.clone(),
            insert_text: field.name.clone(),
            kind: SymbolKind::Field,
            detail: dependency_struct_field_detail(field),
            ty: Some(render_dependency_type_expr(&field.ty)),
            source_package: None,
        })
        .collect::<Vec<_>>();
    if items.is_empty() {
        return None;
    }
    items.sort_by(|left, right| {
        left.label
            .cmp(&right.label)
            .then_with(|| left.detail.cmp(&right.detail))
    });
    Some(items)
}

const fn semantic_token_kind_sort_rank(kind: SymbolKind) -> u8 {
    match kind {
        SymbolKind::Function => 0,
        SymbolKind::Const => 1,
        SymbolKind::Static => 2,
        SymbolKind::Struct => 3,
        SymbolKind::Enum => 4,
        SymbolKind::Variant => 5,
        SymbolKind::Trait => 6,
        SymbolKind::TypeAlias => 7,
        SymbolKind::Field => 8,
        SymbolKind::Method => 9,
        SymbolKind::Local => 10,
        SymbolKind::Parameter => 11,
        SymbolKind::Generic => 12,
        SymbolKind::SelfParameter => 13,
        SymbolKind::BuiltinType => 14,
        SymbolKind::Import => 15,
    }
}

pub(crate) fn sort_and_dedup_semantic_tokens(tokens: &mut Vec<SemanticTokenOccurrence>) {
    tokens.sort_by_key(|token| {
        (
            token.span.start,
            token.span.end,
            semantic_token_kind_sort_rank(token.kind),
        )
    });
    tokens.dedup_by(|left, right| left.span == right.span && left.kind == right.kind);
}

pub(crate) fn collect_dependency_semantic_tokens_in_module(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    source: &str,
) -> Vec<SemanticTokenOccurrence> {
    let mut tokens = dependency_variant_semantic_tokens_in_module(package, module, source);
    tokens.extend(
        package
            .dependency_value_occurrences(module)
            .into_iter()
            .map(|occurrence| SemanticTokenOccurrence {
                span: occurrence.reference_span,
                kind: occurrence.kind,
            }),
    );
    tokens.extend(
        package
            .dependency_struct_field_occurrences(module)
            .into_iter()
            .map(|occurrence| SemanticTokenOccurrence {
                span: occurrence.reference_span,
                kind: SymbolKind::Field,
            }),
    );
    tokens.extend(
        package
            .dependency_method_occurrences(module)
            .into_iter()
            .map(|occurrence| SemanticTokenOccurrence {
                span: occurrence.reference_span,
                kind: SymbolKind::Method,
            }),
    );
    tokens
}

pub(crate) fn collect_dependency_import_root_semantic_tokens_in_module(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
    source: &str,
) -> Vec<SemanticTokenOccurrence> {
    let mut tokens = Vec::new();
    for local_name in dependency_import_local_names_in_module(module) {
        let Some((_, symbol)) =
            dependency_import_binding_for_local_name(package, module, local_name.as_str())
        else {
            continue;
        };
        for (start, _) in source.match_indices(local_name.as_str()) {
            let Some(occurrence) = dependency_import_occurrence_in_module(module, start) else {
                continue;
            };
            if occurrence.local_name == local_name && occurrence.span.start == start {
                tokens.push(SemanticTokenOccurrence {
                    span: occurrence.span,
                    kind: symbol.kind,
                });
            }
        }
    }
    tokens
}

pub(crate) fn collect_dependency_import_root_semantic_tokens_in_broken_source(
    package: &PackageAnalysis,
    source: &str,
) -> Vec<SemanticTokenOccurrence> {
    let (tokens, _) = lex(source);
    let mut unique_kinds = HashMap::new();
    let mut local_name_counts = HashMap::new();
    for binding in dependency_import_bindings_in_tokens(&tokens) {
        let Some((_, symbol)) = package.resolve_dependency_import_binding(&binding) else {
            continue;
        };
        *local_name_counts
            .entry(binding.local_name.clone())
            .or_insert(0usize) += 1;
        unique_kinds.insert(binding.local_name, symbol.kind);
    }

    tokens
        .into_iter()
        .filter(|token| token.kind == TokenKind::Ident)
        .filter_map(|token| {
            (local_name_counts.get(token.text.as_str()) == Some(&1usize))
                .then(|| unique_kinds.get(token.text.as_str()).copied())
                .flatten()
                .map(|kind| SemanticTokenOccurrence {
                    span: token.span,
                    kind,
                })
        })
        .collect()
}

pub(crate) fn collect_dependency_import_semantic_targets_in_module(
    package: &PackageAnalysis,
    module: &ql_ast::Module,
) -> Vec<DependencyImportSemanticTarget> {
    let mut targets = Vec::new();
    for use_decl in &module.uses {
        let bindings = dependency_import_bindings_for_use_decl(use_decl);
        for binding in bindings {
            let Some((dependency, symbol)) = package.resolve_dependency_import_binding(&binding)
            else {
                continue;
            };
            targets.push(DependencyImportSemanticTarget {
                span: binding.definition_span,
                package_name: dependency.artifact.package_name.clone(),
                kind: symbol.kind,
                name: symbol.name.clone(),
            });
        }
    }
    targets
}

pub(crate) fn collect_dependency_import_semantic_targets_in_broken_source(
    package: &PackageAnalysis,
    source: &str,
) -> Vec<DependencyImportSemanticTarget> {
    let (tokens, _) = lex(source);
    dependency_resolved_import_targets_in_tokens(package, &tokens)
        .into_values()
        .map(|(binding, target)| DependencyImportSemanticTarget {
            span: binding.definition_span,
            package_name: target.package_name,
            kind: target.kind,
            name: target.name,
        })
        .collect()
}

pub(crate) fn sort_and_dedup_dependency_import_semantic_targets(
    targets: &mut Vec<DependencyImportSemanticTarget>,
) {
    targets.sort_by_key(|target| {
        (
            target.span.start,
            target.span.end,
            semantic_token_kind_sort_rank(target.kind),
            target.package_name.clone(),
            target.name.clone(),
        )
    });
    targets.dedup_by(|left, right| {
        left.span == right.span
            && left.package_name == right.package_name
            && left.kind == right.kind
            && left.name == right.name
    });
}

pub(crate) fn collect_dependency_semantic_tokens_in_broken_source(
    package: &PackageAnalysis,
    source: &str,
) -> Vec<SemanticTokenOccurrence> {
    let mut tokens = dependency_value_occurrences_in_broken_source(package, source)
        .into_iter()
        .map(|occurrence| SemanticTokenOccurrence {
            span: occurrence.reference_span,
            kind: occurrence.kind,
        })
        .collect::<Vec<_>>();

    tokens.extend(
        dependency_member_sites_in_broken_source(source)
            .into_iter()
            .filter_map(|site| {
                let binding =
                    dependency_member_receiver_binding_in_broken_source(package, source, &site)?;
                let kind = match site.member_kind {
                    BrokenSourceValueSegmentKind::Field => binding
                        .fields
                        .contains_key(&site.member_name)
                        .then_some(SymbolKind::Field)?,
                    BrokenSourceValueSegmentKind::Method => binding
                        .methods
                        .contains_key(&site.member_name)
                        .then_some(SymbolKind::Method)?,
                };
                Some(SemanticTokenOccurrence {
                    span: site.member_span,
                    kind,
                })
            }),
    );

    let (lexed_tokens, _) = lex(source);
    let import_targets = dependency_resolved_import_targets_in_tokens(package, &lexed_tokens);
    tokens.extend(
        lexed_tokens
            .iter()
            .filter(|token| token.kind == TokenKind::Ident)
            .filter_map(|token| {
                let (root_offset, span, variant_name) =
                    dependency_variant_reference_at(source, token.span.start)?;
                if span != token.span {
                    return None;
                }

                let root_end = dependency_identifier_end(source, root_offset);
                let root_name = source.get(root_offset..root_end)?;
                let (_, target) = import_targets.get(root_name)?;
                if target.kind != SymbolKind::Enum {
                    return None;
                }

                let (dependency, symbol) =
                    dependency_symbol_for_broken_source_target(package, target)?;
                dependency.variant_for(symbol, &variant_name)?;
                Some(SemanticTokenOccurrence {
                    span,
                    kind: SymbolKind::Variant,
                })
            }),
    );

    tokens
}
