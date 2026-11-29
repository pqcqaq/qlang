//! Package analysis: definition, references, rename and target queries.

use std::collections::HashMap;

use ql_lexer::lex;
use ql_parser::parse_source;
use ql_resolve::ImportBinding;
use ql_span::Span;

use crate::binding::dependency_value_root_import_binding_matches;
use crate::broken_source::{
    dependency_import_occurrence_in_broken_source, dependency_import_occurrences_in_broken_source,
    dependency_member_receiver_binding_in_broken_source, dependency_method_target_in_broken_source,
    dependency_resolved_import_targets_in_tokens, dependency_struct_field_target_in_broken_source,
    dependency_symbol_for_broken_source_target, dependency_value_occurrence_in_broken_source,
    dependency_value_occurrences_in_broken_source,
};
use crate::completion_sites::dependency_member_sites_in_broken_source;
use crate::dependency_semantic::{
    dependency_identifier_end, dependency_variant_detail, dependency_variant_reference_at,
};
use crate::member_completion::{
    dependency_question_wrapped_field_reference_in_broken_source,
    dependency_question_wrapped_field_reference_in_module,
    dependency_question_wrapped_method_reference_in_broken_source,
    dependency_question_wrapped_method_reference_in_module,
};
use crate::occurrences::{
    dependency_import_occurrence_in_module, dependency_type_import_occurrence_in_module,
};
use crate::query::{
    ReferenceTarget, RenameEdit, RenameError, RenameResult, RenameTarget, SymbolKind,
};
use crate::rename::{
    dependency_import_binding_for_local_name, dependency_import_binding_imported_name,
    dependency_import_binding_uses_direct_local_name,
    dependency_unique_import_binding_for_local_name,
    dependency_value_occurrence_matches_rename_target,
    dependency_value_occurrence_rename_replacement,
    dependency_value_occurrence_supports_same_file_rename, validate_dependency_rename_text,
};
use crate::root_binding::dependency_value_root_binding_in_module;
use crate::struct_field_occurrences::collect_dependency_struct_field_occurrences_in_item;
use crate::symbol_index::dependency_matches_import;
use crate::types::{
    Analysis, BrokenSourceValueSegmentKind, DependencyDefinitionTarget, DependencyHoverInfo,
    DependencyInterface, DependencyMethodOccurrence, DependencyMethodTarget,
    DependencyResolvedTarget, DependencyStructFieldOccurrence, DependencyStructFieldTarget,
    DependencySymbol, DependencyValueOccurrence, DependencyValueTarget, DependencyVariantTarget,
    PackageAnalysis, dependency_struct_bindings_match, dependency_value_target_for_occurrence,
};
use crate::value_occurrences::{
    collect_dependency_method_occurrences_in_item, collect_dependency_value_occurrences_in_item,
};
impl PackageAnalysis {
    pub fn dependency_hover_in_source_at(
        &self,
        source: &str,
        offset: usize,
    ) -> Option<DependencyHoverInfo> {
        let target = self.dependency_target_in_source_at(source, offset)?;
        Some(DependencyHoverInfo {
            span: target.import_span,
            package_name: target.package_name,
            source_path: target.source_path,
            kind: target.kind,
            name: target.name,
            detail: target.detail,
        })
    }

    pub fn dependency_definition_in_source_at(
        &self,
        source: &str,
        offset: usize,
    ) -> Option<DependencyDefinitionTarget> {
        let target = self.dependency_target_in_source_at(source, offset)?;
        Some(DependencyDefinitionTarget {
            package_name: target.package_name,
            manifest_path: target.manifest_path,
            source_path: target.source_path,
            kind: target.kind,
            name: target.name,
            path: target.path,
            span: target.definition_span,
        })
    }

    pub fn dependency_type_definition_in_source_at(
        &self,
        source: &str,
        offset: usize,
    ) -> Option<DependencyDefinitionTarget> {
        let target = self.dependency_type_target_in_source_at(source, offset)?;
        Some(DependencyDefinitionTarget {
            package_name: target.package_name,
            manifest_path: target.manifest_path,
            source_path: target.source_path,
            kind: target.kind,
            name: target.name,
            path: target.path,
            span: target.definition_span,
        })
    }

    pub fn dependency_value_type_definition_in_source_at(
        &self,
        source: &str,
        offset: usize,
    ) -> Option<DependencyDefinitionTarget> {
        let target = self.dependency_value_target_in_source_at(source, offset)?;
        Some(DependencyDefinitionTarget {
            package_name: target.package_name,
            manifest_path: target.manifest_path,
            source_path: target.source_path,
            kind: SymbolKind::Struct,
            name: target.struct_name,
            path: target.path,
            span: target.definition_span,
        })
    }

    pub fn dependency_value_definition_in_source_at(
        &self,
        source: &str,
        offset: usize,
    ) -> Option<DependencyDefinitionTarget> {
        self.dependency_value_type_definition_in_source_at(source, offset)
    }

    pub fn dependency_value_hover_in_source_at(
        &self,
        source: &str,
        offset: usize,
    ) -> Option<DependencyHoverInfo> {
        let target = self.dependency_value_target_in_source_at(source, offset)?;
        Some(DependencyHoverInfo {
            span: target.reference_span,
            package_name: target.package_name,
            source_path: target.source_path,
            kind: SymbolKind::Struct,
            name: target.struct_name,
            detail: target.detail,
        })
    }

    pub fn dependency_variant_type_definition_at(
        &self,
        analysis: &Analysis,
        source: &str,
        offset: usize,
    ) -> Option<DependencyDefinitionTarget> {
        let (root_offset, _, variant_name) = dependency_variant_reference_at(source, offset)?;
        let (binding, _) = analysis.import_binding_at(root_offset)?;
        let (dependency, symbol) = self.resolve_dependency_import_binding(&binding)?;
        dependency.variant_for(symbol, &variant_name)?;
        let definition_span = dependency.artifact_span_for(symbol)?;
        Some(DependencyDefinitionTarget {
            package_name: dependency.artifact.package_name.clone(),
            manifest_path: dependency.manifest.manifest_path.clone(),
            source_path: symbol.source_path.clone(),
            kind: SymbolKind::Enum,
            name: symbol.name.clone(),
            path: dependency.interface_path.clone(),
            span: definition_span,
        })
    }

    pub fn dependency_variant_type_definition_in_source_at(
        &self,
        source: &str,
        offset: usize,
    ) -> Option<DependencyDefinitionTarget> {
        let (root_offset, _, variant_name) = dependency_variant_reference_at(source, offset)?;
        match parse_source(source) {
            Ok(module) => {
                let root_end = dependency_identifier_end(source, root_offset);
                let root_name = source.get(root_offset..root_end)?;
                let (dependency, symbol) =
                    dependency_import_binding_for_local_name(self, &module, root_name)?;
                dependency.variant_for(symbol, &variant_name)?;
                let definition_span = dependency.artifact_span_for(symbol)?;
                Some(DependencyDefinitionTarget {
                    package_name: dependency.artifact.package_name.clone(),
                    manifest_path: dependency.manifest.manifest_path.clone(),
                    source_path: symbol.source_path.clone(),
                    kind: SymbolKind::Enum,
                    name: symbol.name.clone(),
                    path: dependency.interface_path.clone(),
                    span: definition_span,
                })
            }
            Err(_) => {
                let root_end = dependency_identifier_end(source, root_offset);
                let root_name = source.get(root_offset..root_end)?;
                let (tokens, _) = lex(source);
                let (_, target) = dependency_resolved_import_targets_in_tokens(self, &tokens)
                    .get(root_name)?
                    .clone();
                if target.kind != SymbolKind::Enum {
                    return None;
                }

                let (dependency, symbol) =
                    dependency_symbol_for_broken_source_target(self, &target)?;
                if symbol.kind != SymbolKind::Enum {
                    return None;
                }

                dependency.variant_for(symbol, &variant_name)?;
                let definition_span = dependency.artifact_span_for(symbol)?;
                Some(DependencyDefinitionTarget {
                    package_name: dependency.artifact.package_name.clone(),
                    manifest_path: dependency.manifest.manifest_path.clone(),
                    source_path: symbol.source_path.clone(),
                    kind: SymbolKind::Enum,
                    name: symbol.name.clone(),
                    path: dependency.interface_path.clone(),
                    span: definition_span,
                })
            }
        }
    }

    pub fn dependency_struct_field_type_definition_in_source_at(
        &self,
        source: &str,
        offset: usize,
    ) -> Option<DependencyDefinitionTarget> {
        let target = self.dependency_struct_field_target_in_source_at(source, offset)?;
        let dependency = self
            .dependencies
            .iter()
            .find(|dependency| dependency.interface_path == target.path)?;
        let symbol = dependency.symbols.iter().find(|symbol| {
            symbol.kind == SymbolKind::Struct
                && symbol.source_path == target.source_path
                && symbol.name == target.struct_name
        })?;
        let field = dependency.struct_field_for(symbol, &target.name)?;
        let question_wrapped = match parse_source(source) {
            Ok(module) => dependency_question_wrapped_field_reference_in_module(&module, offset),
            Err(_) => dependency_question_wrapped_field_reference_in_broken_source(source, offset),
        };
        if question_wrapped {
            dependency
                .public_question_inner_type_target_for_type_expr(&field.ty)
                .or_else(|| dependency.public_type_target_for_type_expr(&field.ty))
        } else {
            dependency.public_type_target_for_type_expr(&field.ty)
        }
    }

    pub fn dependency_method_type_definition_in_source_at(
        &self,
        source: &str,
        offset: usize,
    ) -> Option<DependencyDefinitionTarget> {
        let target = self.dependency_method_target_in_source_at(source, offset)?;
        let dependency = self
            .dependencies
            .iter()
            .find(|dependency| dependency.interface_path == target.path)?;
        let method = dependency
            .symbols
            .iter()
            .filter(|symbol| symbol.kind == SymbolKind::Struct && symbol.name == target.struct_name)
            .find_map(|symbol| {
                let mut methods = dependency.struct_methods_for(symbol);
                let method = methods.get(&target.name)?;
                (method.source_path == target.source_path
                    && method.definition_span == target.definition_span)
                    .then(|| methods.remove(&target.name))
                    .flatten()
            })?;
        let question_wrapped = match parse_source(source) {
            Ok(module) => dependency_question_wrapped_method_reference_in_module(&module, offset),
            Err(_) => dependency_question_wrapped_method_reference_in_broken_source(source, offset),
        };
        if question_wrapped {
            method
                .question_return_type_definition
                .or(method.return_type_definition)
        } else {
            method.return_type_definition
        }
    }

    pub fn dependency_references_in_source_at(
        &self,
        source: &str,
        offset: usize,
    ) -> Option<Vec<ReferenceTarget>> {
        let mut references = if let Ok(module) = parse_source(source) {
            let target_occurrence = dependency_import_occurrence_in_module(&module, offset)?;
            let (dependency, symbol) = dependency_import_binding_for_local_name(
                self,
                &module,
                &target_occurrence.local_name,
            )?;
            source
                .match_indices(&target_occurrence.local_name)
                .filter_map(|(start, _)| {
                    let occurrence = dependency_import_occurrence_in_module(&module, start)?;
                    if occurrence.span.start != start
                        || occurrence.local_name != target_occurrence.local_name
                    {
                        return None;
                    }

                    let (occurrence_dependency, occurrence_symbol) =
                        dependency_import_binding_for_local_name(
                            self,
                            &module,
                            &occurrence.local_name,
                        )?;
                    if occurrence_dependency.interface_path != dependency.interface_path
                        || occurrence_dependency.artifact.package_name
                            != dependency.artifact.package_name
                        || occurrence_symbol.source_path != symbol.source_path
                        || occurrence_symbol.kind != symbol.kind
                        || occurrence_symbol.name != symbol.name
                    {
                        return None;
                    }

                    Some(ReferenceTarget {
                        kind: symbol.kind,
                        name: symbol.name.clone(),
                        span: occurrence.span,
                        is_definition: occurrence.is_definition,
                    })
                })
                .collect::<Vec<_>>()
        } else {
            let occurrences = dependency_import_occurrences_in_broken_source(self, source);
            let target_occurrence = occurrences
                .iter()
                .find(|occurrence| occurrence.span.contains(offset))?
                .clone();
            occurrences
                .into_iter()
                .filter(|occurrence| {
                    occurrence.local_name == target_occurrence.local_name
                        && occurrence.target.path == target_occurrence.target.path
                        && occurrence.target.package_name == target_occurrence.target.package_name
                        && occurrence.target.source_path == target_occurrence.target.source_path
                        && occurrence.target.kind == target_occurrence.target.kind
                        && occurrence.target.name == target_occurrence.target.name
                })
                .map(|occurrence| ReferenceTarget {
                    kind: occurrence.target.kind,
                    name: occurrence.target.name,
                    span: occurrence.span,
                    is_definition: occurrence.is_definition,
                })
                .collect::<Vec<_>>()
        };
        if references.is_empty() {
            return None;
        }
        references.sort_by_key(|reference| (reference.span.start, reference.span.end));
        Some(references)
    }

    pub fn dependency_prepare_rename_in_source_at(
        &self,
        source: &str,
        offset: usize,
    ) -> Option<RenameTarget> {
        let Ok(module) = parse_source(source) else {
            return dependency_import_occurrence_in_broken_source(self, source, offset)
                .map(|occurrence| RenameTarget {
                    kind: SymbolKind::Import,
                    name: occurrence.local_name,
                    span: occurrence.span,
                })
                .or_else(|| {
                    let occurrence =
                        dependency_value_occurrence_in_broken_source(self, source, offset)?;
                    dependency_value_occurrence_supports_same_file_rename(&occurrence).then_some(
                        RenameTarget {
                            kind: occurrence.kind,
                            name: occurrence.local_name,
                            span: occurrence.reference_span,
                        },
                    )
                })
                .or_else(|| {
                    self.dependency_variant_target_in_source_at(source, offset)
                        .map(|target| RenameTarget {
                            kind: SymbolKind::Variant,
                            name: target.name,
                            span: target.reference_span,
                        })
                })
                .or_else(|| {
                    self.dependency_method_target_in_source_at(source, offset)
                        .map(|target| RenameTarget {
                            kind: SymbolKind::Method,
                            name: target.name,
                            span: target.reference_span,
                        })
                })
                .or_else(|| {
                    self.dependency_struct_field_target_in_source_at(source, offset)
                        .map(|target| RenameTarget {
                            kind: SymbolKind::Field,
                            name: target.name,
                            span: target.reference_span,
                        })
                });
        };
        if let Some(occurrence) = dependency_import_occurrence_in_module(&module, offset) {
            if let Some(binding) =
                dependency_unique_import_binding_for_local_name(&module, &occurrence.local_name)
                && self.resolve_dependency_import_binding(&binding).is_some()
            {
                return Some(RenameTarget {
                    kind: SymbolKind::Import,
                    name: occurrence.local_name,
                    span: occurrence.span,
                });
            }
        }

        if let Some(occurrence) = self.dependency_value_occurrence_in_module(&module, offset)
            && dependency_value_occurrence_supports_same_file_rename(&occurrence)
        {
            return Some(RenameTarget {
                kind: occurrence.kind,
                name: occurrence.local_name,
                span: occurrence.reference_span,
            });
        }

        self.dependency_variant_target_in_source_at(source, offset)
            .map(|target| RenameTarget {
                kind: SymbolKind::Variant,
                name: target.name,
                span: target.reference_span,
            })
            .or_else(|| {
                self.dependency_method_target_in_source_at(source, offset)
                    .map(|target| RenameTarget {
                        kind: SymbolKind::Method,
                        name: target.name,
                        span: target.reference_span,
                    })
            })
            .or_else(|| {
                self.dependency_struct_field_target_in_source_at(source, offset)
                    .map(|target| RenameTarget {
                        kind: SymbolKind::Field,
                        name: target.name,
                        span: target.reference_span,
                    })
            })
    }

    pub fn dependency_rename_in_source_at(
        &self,
        source: &str,
        offset: usize,
        new_name: &str,
    ) -> Result<Option<RenameResult>, RenameError> {
        validate_dependency_rename_text(new_name)?;

        let module = match parse_source(source) {
            Ok(module) => module,
            Err(_) => {
                return Ok(self
                    .dependency_import_rename_in_broken_source(source, offset, new_name)
                    .or_else(|| {
                        self.dependency_value_rename_in_broken_source(source, offset, new_name)
                    })
                    .or_else(|| self.dependency_variant_rename_in_source(source, offset, new_name))
                    .or_else(|| self.dependency_method_rename_in_source(source, offset, new_name))
                    .or_else(|| {
                        self.dependency_struct_field_rename_in_source(source, offset, new_name)
                    }));
            }
        };
        if let Some(target_occurrence) = dependency_import_occurrence_in_module(&module, offset) {
            if let Some(target_binding) = dependency_unique_import_binding_for_local_name(
                &module,
                &target_occurrence.local_name,
            ) && let Some((dependency, symbol)) =
                self.resolve_dependency_import_binding(&target_binding)
            {
                let mut edits = source
                    .match_indices(&target_occurrence.local_name)
                    .filter_map(|(start, _)| {
                        let occurrence = dependency_import_occurrence_in_module(&module, start)?;
                        if occurrence.span.start != start
                            || occurrence.local_name != target_occurrence.local_name
                        {
                            return None;
                        }

                        let occurrence_binding = dependency_unique_import_binding_for_local_name(
                            &module,
                            &occurrence.local_name,
                        )?;
                        let (occurrence_dependency, occurrence_symbol) =
                            self.resolve_dependency_import_binding(&occurrence_binding)?;
                        if occurrence_dependency.interface_path != dependency.interface_path
                            || occurrence_dependency.artifact.package_name
                                != dependency.artifact.package_name
                            || occurrence_symbol.source_path != symbol.source_path
                            || occurrence_symbol.kind != symbol.kind
                            || occurrence_symbol.name != symbol.name
                        {
                            return None;
                        }

                        let replacement = if occurrence.is_definition
                            && dependency_import_binding_uses_direct_local_name(&occurrence_binding)
                        {
                            format!(
                                "{} as {}",
                                dependency_import_binding_imported_name(&occurrence_binding)?,
                                new_name
                            )
                        } else {
                            new_name.to_owned()
                        };
                        Some(RenameEdit {
                            span: occurrence.span,
                            replacement,
                        })
                    })
                    .collect::<Vec<_>>();
                if edits.is_empty() {
                    return Ok(None);
                }
                edits.sort_by_key(|edit| (edit.span.start, edit.span.end));

                return Ok(Some(RenameResult {
                    kind: SymbolKind::Import,
                    old_name: target_occurrence.local_name,
                    new_name: new_name.to_owned(),
                    edits,
                }));
            }
        }

        let Some(target_occurrence) = self.dependency_value_occurrence_in_module(&module, offset)
        else {
            return Ok(self
                .dependency_variant_rename_in_source(source, offset, new_name)
                .or_else(|| self.dependency_method_rename_in_source(source, offset, new_name))
                .or_else(|| {
                    self.dependency_struct_field_rename_in_source(source, offset, new_name)
                }));
        };
        if !dependency_value_occurrence_supports_same_file_rename(&target_occurrence) {
            return Ok(None);
        }

        let replacement = new_name.to_owned();
        let mut edits = self
            .dependency_value_occurrences(&module)
            .into_iter()
            .filter(|occurrence| {
                dependency_value_occurrence_matches_rename_target(occurrence, &target_occurrence)
            })
            .map(|occurrence| RenameEdit {
                span: occurrence.reference_span,
                replacement: dependency_value_occurrence_rename_replacement(
                    &occurrence,
                    replacement.as_str(),
                ),
            })
            .collect::<Vec<_>>();
        if edits.is_empty() {
            return Ok(None);
        }
        edits.sort_by_key(|edit| (edit.span.start, edit.span.end));

        Ok(Some(RenameResult {
            kind: target_occurrence.kind,
            old_name: target_occurrence.local_name,
            new_name: new_name.to_owned(),
            edits,
        }))
    }

    fn dependency_variant_rename_in_source(
        &self,
        source: &str,
        offset: usize,
        new_name: &str,
    ) -> Option<RenameResult> {
        let target = self.dependency_variant_target_in_source_at(source, offset)?;
        let replacement = new_name.to_owned();
        let mut edits = self
            .dependency_variant_references_in_source_at(source, offset)?
            .into_iter()
            .map(|reference| RenameEdit {
                span: reference.span,
                replacement: replacement.clone(),
            })
            .collect::<Vec<_>>();
        if edits.is_empty() {
            return None;
        }
        edits.sort_by_key(|edit| (edit.span.start, edit.span.end));

        Some(RenameResult {
            kind: SymbolKind::Variant,
            old_name: target.name,
            new_name: new_name.to_owned(),
            edits,
        })
    }

    fn dependency_import_rename_in_broken_source(
        &self,
        source: &str,
        offset: usize,
        new_name: &str,
    ) -> Option<RenameResult> {
        let target_occurrence =
            dependency_import_occurrence_in_broken_source(self, source, offset)?;
        let target_local_name = target_occurrence.local_name.clone();
        let target = target_occurrence.target.clone();
        let (tokens, _) = lex(source);
        let resolved_imports = dependency_resolved_import_targets_in_tokens(self, &tokens);
        let (binding, _) = resolved_imports.get(target_local_name.as_str())?;
        let imported_name = dependency_import_binding_uses_direct_local_name(binding)
            .then(|| dependency_import_binding_imported_name(binding))
            .flatten();
        let mut edits = dependency_import_occurrences_in_broken_source(self, source)
            .into_iter()
            .filter(|occurrence| {
                occurrence.local_name == target_local_name && occurrence.target == target
            })
            .map(|occurrence| RenameEdit {
                span: occurrence.span,
                replacement: if occurrence.is_definition {
                    imported_name
                        .map(|imported_name| format!("{imported_name} as {new_name}"))
                        .unwrap_or_else(|| new_name.to_owned())
                } else {
                    new_name.to_owned()
                },
            })
            .collect::<Vec<_>>();
        if edits.is_empty() {
            return None;
        }
        edits.sort_by_key(|edit| (edit.span.start, edit.span.end));

        Some(RenameResult {
            kind: SymbolKind::Import,
            old_name: target_local_name,
            new_name: new_name.to_owned(),
            edits,
        })
    }

    fn dependency_value_rename_in_broken_source(
        &self,
        source: &str,
        offset: usize,
        new_name: &str,
    ) -> Option<RenameResult> {
        let target_occurrence = dependency_value_occurrence_in_broken_source(self, source, offset)?;
        if !dependency_value_occurrence_supports_same_file_rename(&target_occurrence) {
            return None;
        }

        let replacement = new_name.to_owned();
        let mut edits = dependency_value_occurrences_in_broken_source(self, source)
            .into_iter()
            .filter(|occurrence| {
                dependency_value_occurrence_matches_rename_target(occurrence, &target_occurrence)
            })
            .map(|occurrence| RenameEdit {
                span: occurrence.reference_span,
                replacement: dependency_value_occurrence_rename_replacement(
                    &occurrence,
                    replacement.as_str(),
                ),
            })
            .collect::<Vec<_>>();
        if edits.is_empty() {
            return None;
        }
        edits.sort_by_key(|edit| (edit.span.start, edit.span.end));

        Some(RenameResult {
            kind: target_occurrence.kind,
            old_name: target_occurrence.local_name,
            new_name: new_name.to_owned(),
            edits,
        })
    }

    fn dependency_method_rename_in_source(
        &self,
        source: &str,
        offset: usize,
        new_name: &str,
    ) -> Option<RenameResult> {
        let target = self.dependency_method_target_in_source_at(source, offset)?;
        let replacement = new_name.to_owned();
        let mut edits = self
            .dependency_method_references_in_source_at(source, offset)?
            .into_iter()
            .map(|reference| RenameEdit {
                span: reference.span,
                replacement: replacement.clone(),
            })
            .collect::<Vec<_>>();
        if edits.is_empty() {
            return None;
        }
        edits.sort_by_key(|edit| (edit.span.start, edit.span.end));

        Some(RenameResult {
            kind: SymbolKind::Method,
            old_name: target.name,
            new_name: new_name.to_owned(),
            edits,
        })
    }

    fn dependency_struct_field_rename_in_source(
        &self,
        source: &str,
        offset: usize,
        new_name: &str,
    ) -> Option<RenameResult> {
        let target = self.dependency_struct_field_target_in_source_at(source, offset)?;
        let replacement = new_name.to_owned();
        let mut edits = self
            .dependency_struct_field_references_in_source_at(source, offset)?
            .into_iter()
            .map(|reference| RenameEdit {
                span: reference.span,
                replacement: replacement.clone(),
            })
            .collect::<Vec<_>>();
        if edits.is_empty() {
            return None;
        }
        edits.sort_by_key(|edit| (edit.span.start, edit.span.end));

        Some(RenameResult {
            kind: SymbolKind::Field,
            old_name: target.name,
            new_name: new_name.to_owned(),
            edits,
        })
    }

    pub fn dependency_value_references_in_source_at(
        &self,
        source: &str,
        offset: usize,
    ) -> Option<Vec<ReferenceTarget>> {
        let mut references = if let Ok(module) = parse_source(source) {
            if let Some(target_occurrence) =
                self.dependency_value_occurrence_in_module(&module, offset)
            {
                self.dependency_value_occurrences(&module)
                    .into_iter()
                    .filter(|occurrence| {
                        occurrence.local_name == target_occurrence.local_name
                            && occurrence.definition_span == target_occurrence.definition_span
                            && occurrence.package_name == target_occurrence.package_name
                            && occurrence.source_path == target_occurrence.source_path
                            && occurrence.struct_name == target_occurrence.struct_name
                            && occurrence.path == target_occurrence.path
                    })
                    .map(|occurrence| ReferenceTarget {
                        kind: occurrence.kind,
                        name: occurrence.local_name,
                        span: occurrence.reference_span,
                        is_definition: occurrence.is_definition,
                    })
                    .collect::<Vec<_>>()
            } else if let Some(target_occurrence) =
                dependency_import_occurrence_in_module(&module, offset)
            {
                let target_binding =
                    dependency_value_root_binding_in_module(self, &module, offset)?;
                source
                    .match_indices(&target_occurrence.local_name)
                    .filter_map(|(start, _)| {
                        let occurrence = dependency_import_occurrence_in_module(&module, start)?;
                        if occurrence.span.start != start
                            || occurrence.local_name != target_occurrence.local_name
                        {
                            return None;
                        }

                        if occurrence.is_definition {
                            if !dependency_value_root_import_binding_matches(
                                self,
                                &module,
                                &occurrence.local_name,
                                &target_binding,
                            ) {
                                return None;
                            }
                        } else {
                            let occurrence_binding =
                                dependency_value_root_binding_in_module(self, &module, start)?;
                            if !dependency_struct_bindings_match(
                                &occurrence_binding,
                                &target_binding,
                            ) {
                                return None;
                            }
                        }

                        Some(ReferenceTarget {
                            kind: SymbolKind::Struct,
                            name: target_occurrence.local_name.clone(),
                            span: occurrence.span,
                            is_definition: occurrence.is_definition,
                        })
                    })
                    .collect::<Vec<_>>()
            } else {
                Self::dependency_value_references_in_broken_source(self, source, offset)?
            }
        } else {
            Self::dependency_value_references_in_broken_source(self, source, offset)?
        };
        if references.is_empty() {
            return None;
        }
        references.sort_by_key(|reference| (reference.span.start, reference.span.end));
        Some(references)
    }

    fn dependency_value_references_in_broken_source(
        package: &PackageAnalysis,
        source: &str,
        offset: usize,
    ) -> Option<Vec<ReferenceTarget>> {
        let occurrences = dependency_value_occurrences_in_broken_source(package, source);
        let target_occurrence = occurrences
            .iter()
            .find(|occurrence| occurrence.reference_span.contains(offset))?
            .clone();
        Some(
            occurrences
                .into_iter()
                .filter(|occurrence| {
                    dependency_value_occurrence_matches_rename_target(
                        occurrence,
                        &target_occurrence,
                    )
                })
                .map(|occurrence| ReferenceTarget {
                    kind: occurrence.kind,
                    name: occurrence.local_name,
                    span: occurrence.reference_span,
                    is_definition: occurrence.is_definition,
                })
                .collect(),
        )
    }

    pub(crate) fn dependency_method_references_in_broken_source(
        package: &PackageAnalysis,
        source: &str,
        offset: usize,
    ) -> Option<Vec<ReferenceTarget>> {
        let target = dependency_method_target_in_broken_source(package, source, offset)?;
        let references = dependency_member_sites_in_broken_source(source)
            .into_iter()
            .filter(|site| site.member_kind == BrokenSourceValueSegmentKind::Method)
            .filter_map(|site| {
                let binding =
                    dependency_member_receiver_binding_in_broken_source(package, source, &site)?;
                let method = binding.methods.get(&site.member_name)?;
                (binding.package_name == target.package_name
                    && method.source_path == target.source_path
                    && binding.struct_name == target.struct_name
                    && method.name == target.name
                    && binding.path == target.path
                    && method.definition_span == target.definition_span)
                    .then(|| ReferenceTarget {
                        kind: SymbolKind::Method,
                        name: method.name.clone(),
                        span: site.member_span,
                        is_definition: false,
                    })
            })
            .collect::<Vec<_>>();
        (!references.is_empty()).then_some(references)
    }

    pub(crate) fn dependency_struct_field_references_in_broken_source(
        package: &PackageAnalysis,
        source: &str,
        offset: usize,
    ) -> Option<Vec<ReferenceTarget>> {
        let target = dependency_struct_field_target_in_broken_source(package, source, offset)?;
        let references = dependency_member_sites_in_broken_source(source)
            .into_iter()
            .filter(|site| site.member_kind == BrokenSourceValueSegmentKind::Field)
            .filter_map(|site| {
                let binding =
                    dependency_member_receiver_binding_in_broken_source(package, source, &site)?;
                let field = binding.fields.get(&site.member_name)?;
                (binding.package_name == target.package_name
                    && binding.source_path == target.source_path
                    && binding.struct_name == target.struct_name
                    && field.name == target.name
                    && binding.path == target.path
                    && field.definition_span == target.definition_span)
                    .then(|| ReferenceTarget {
                        kind: SymbolKind::Field,
                        name: field.name.clone(),
                        span: site.member_span,
                        is_definition: false,
                    })
            })
            .collect::<Vec<_>>();
        (!references.is_empty()).then_some(references)
    }

    pub fn dependency_target_at(
        &self,
        analysis: &Analysis,
        offset: usize,
    ) -> Option<DependencyResolvedTarget> {
        let (binding, import_span) = analysis.import_binding_at(offset)?;
        let (dependency, symbol) = self.resolve_dependency_import_binding(&binding)?;
        let definition_span = dependency.artifact_span_for(symbol)?;
        Some(DependencyResolvedTarget {
            import_span,
            package_name: dependency.artifact.package_name.clone(),
            manifest_path: dependency.manifest.manifest_path.clone(),
            source_path: symbol.source_path.clone(),
            kind: symbol.kind,
            name: symbol.name.clone(),
            detail: symbol.detail.clone(),
            path: dependency.interface_path.clone(),
            definition_span,
        })
    }

    fn dependency_target_in_source_at(
        &self,
        source: &str,
        offset: usize,
    ) -> Option<DependencyResolvedTarget> {
        if let Ok(module) = parse_source(source) {
            let occurrence = dependency_import_occurrence_in_module(&module, offset)?;
            let (dependency, symbol) =
                dependency_import_binding_for_local_name(self, &module, &occurrence.local_name)?;
            let definition_span = dependency.artifact_span_for(symbol)?;
            return Some(DependencyResolvedTarget {
                import_span: occurrence.span,
                package_name: dependency.artifact.package_name.clone(),
                manifest_path: dependency.manifest.manifest_path.clone(),
                source_path: symbol.source_path.clone(),
                kind: symbol.kind,
                name: symbol.name.clone(),
                detail: symbol.detail.clone(),
                path: dependency.interface_path.clone(),
                definition_span,
            });
        }

        dependency_import_occurrence_in_broken_source(self, source, offset)
            .map(|occurrence| occurrence.target)
    }

    fn dependency_type_target_in_source_at(
        &self,
        source: &str,
        offset: usize,
    ) -> Option<DependencyResolvedTarget> {
        if let Ok(module) = parse_source(source) {
            let occurrence = dependency_type_import_occurrence_in_module(&module, offset)?;
            let (dependency, symbol) =
                dependency_import_binding_for_local_name(self, &module, &occurrence.local_name)?;
            if !matches!(
                symbol.kind,
                SymbolKind::Struct | SymbolKind::Enum | SymbolKind::Trait | SymbolKind::TypeAlias
            ) {
                return None;
            }
            let definition_span = dependency.artifact_span_for(symbol)?;
            return Some(DependencyResolvedTarget {
                import_span: occurrence.span,
                package_name: dependency.artifact.package_name.clone(),
                manifest_path: dependency.manifest.manifest_path.clone(),
                source_path: symbol.source_path.clone(),
                kind: symbol.kind,
                name: symbol.name.clone(),
                detail: symbol.detail.clone(),
                path: dependency.interface_path.clone(),
                definition_span,
            });
        }

        dependency_import_occurrence_in_broken_source(self, source, offset).and_then(|occurrence| {
            matches!(
                occurrence.target.kind,
                SymbolKind::Struct | SymbolKind::Enum | SymbolKind::Trait | SymbolKind::TypeAlias
            )
            .then_some(occurrence.target)
        })
    }

    pub(crate) fn resolve_dependency_import_binding<'a>(
        &'a self,
        binding: &ImportBinding,
    ) -> Option<(&'a DependencyInterface, &'a DependencySymbol)> {
        let imported_name = binding.path.segments.last()?;
        let mut matches = self
            .dependencies
            .iter()
            .filter(|dependency| dependency_matches_import(dependency, binding))
            .flat_map(|dependency| {
                dependency
                    .symbols()
                    .iter()
                    .filter(move |symbol| &symbol.name == imported_name)
                    .map(move |symbol| (dependency, symbol))
            })
            .collect::<Vec<_>>();
        if matches.len() != 1 {
            return None;
        }
        matches.pop()
    }

    pub(crate) fn dependency_variant_target_at(
        &self,
        analysis: &Analysis,
        source: &str,
        offset: usize,
    ) -> Option<DependencyVariantTarget> {
        let (root_offset, reference_span, variant_name) =
            dependency_variant_reference_at(source, offset)?;
        let (binding, _) = analysis.import_binding_at(root_offset)?;
        let (dependency, symbol) = self.resolve_dependency_import_binding(&binding)?;
        let variant = dependency.variant_for(symbol, &variant_name)?;
        let definition_span =
            dependency.artifact_source_span(&symbol.source_path, variant.name_span)?;
        Some(DependencyVariantTarget {
            reference_span,
            package_name: dependency.artifact.package_name.clone(),
            manifest_path: dependency.manifest.manifest_path.clone(),
            source_path: symbol.source_path.clone(),
            enum_name: symbol.name.clone(),
            name: variant.name.clone(),
            detail: dependency_variant_detail(&symbol.name, variant),
            path: dependency.interface_path.clone(),
            definition_span,
        })
    }

    pub(crate) fn dependency_variant_target_in_source_at(
        &self,
        source: &str,
        offset: usize,
    ) -> Option<DependencyVariantTarget> {
        let module = match parse_source(source) {
            Ok(module) => module,
            Err(_) => return self.dependency_variant_target_in_broken_source(source, offset),
        };
        let (root_offset, reference_span, variant_name) =
            dependency_variant_reference_at(source, offset)?;
        let root_end = dependency_identifier_end(source, root_offset);
        let root_name = source.get(root_offset..root_end)?;
        let (dependency, symbol) =
            dependency_import_binding_for_local_name(self, &module, root_name)?;
        let variant = dependency.variant_for(symbol, &variant_name)?;
        let definition_span =
            dependency.artifact_source_span(&symbol.source_path, variant.name_span)?;
        Some(DependencyVariantTarget {
            reference_span,
            package_name: dependency.artifact.package_name.clone(),
            manifest_path: dependency.manifest.manifest_path.clone(),
            source_path: symbol.source_path.clone(),
            enum_name: symbol.name.clone(),
            name: variant.name.clone(),
            detail: dependency_variant_detail(&symbol.name, variant),
            path: dependency.interface_path.clone(),
            definition_span,
        })
    }

    pub(crate) fn dependency_variant_target_in_broken_source(
        &self,
        source: &str,
        offset: usize,
    ) -> Option<DependencyVariantTarget> {
        let (root_offset, reference_span, variant_name) =
            dependency_variant_reference_at(source, offset)?;
        let root_end = dependency_identifier_end(source, root_offset);
        let root_name = source.get(root_offset..root_end)?;
        let (tokens, _) = lex(source);
        let (_, target) = dependency_resolved_import_targets_in_tokens(self, &tokens)
            .get(root_name)?
            .clone();
        if target.kind != SymbolKind::Enum {
            return None;
        }

        let (dependency, symbol) = dependency_symbol_for_broken_source_target(self, &target)?;
        if symbol.kind != SymbolKind::Enum {
            return None;
        }

        let variant = dependency.variant_for(symbol, &variant_name)?;
        let definition_span =
            dependency.artifact_source_span(&symbol.source_path, variant.name_span)?;
        Some(DependencyVariantTarget {
            reference_span,
            package_name: dependency.artifact.package_name.clone(),
            manifest_path: dependency.manifest.manifest_path.clone(),
            source_path: symbol.source_path.clone(),
            enum_name: symbol.name.clone(),
            name: variant.name.clone(),
            detail: dependency_variant_detail(&symbol.name, variant),
            path: dependency.interface_path.clone(),
            definition_span,
        })
    }

    fn dependency_value_occurrence_in_module(
        &self,
        module: &ql_ast::Module,
        offset: usize,
    ) -> Option<DependencyValueOccurrence> {
        self.dependency_value_occurrences(module)
            .into_iter()
            .find(|occurrence| occurrence.reference_span.contains(offset))
    }

    pub(crate) fn dependency_value_occurrences(
        &self,
        module: &ql_ast::Module,
    ) -> Vec<DependencyValueOccurrence> {
        let mut binding_scopes = vec![HashMap::new()];
        let mut iterable_scopes = vec![HashMap::new()];
        let mut value_scopes = vec![HashMap::new()];
        let mut occurrences = Vec::new();
        for item in &module.items {
            collect_dependency_value_occurrences_in_item(
                self,
                module,
                item,
                &mut binding_scopes,
                &mut iterable_scopes,
                &mut value_scopes,
                &mut occurrences,
            );
        }
        occurrences
    }

    pub(crate) fn dependency_struct_field_target_at(
        &self,
        analysis: &Analysis,
        offset: usize,
    ) -> Option<DependencyStructFieldTarget> {
        self.dependency_struct_field_occurrences(analysis.ast())
            .into_iter()
            .find(|occurrence| occurrence.reference_span.contains(offset))
            .map(|occurrence| DependencyStructFieldTarget {
                reference_span: occurrence.reference_span,
                package_name: occurrence.package_name,
                manifest_path: occurrence.manifest_path,
                source_path: occurrence.source_path,
                struct_name: occurrence.struct_name,
                name: occurrence.name,
                detail: occurrence.detail,
                path: occurrence.path,
                definition_span: occurrence.definition_span,
            })
    }

    pub(crate) fn dependency_method_target_at(
        &self,
        analysis: &Analysis,
        offset: usize,
    ) -> Option<DependencyMethodTarget> {
        self.dependency_method_occurrences(analysis.ast())
            .into_iter()
            .find(|occurrence| occurrence.reference_span.contains(offset))
            .map(|occurrence| DependencyMethodTarget {
                reference_span: occurrence.reference_span,
                package_name: occurrence.package_name,
                manifest_path: occurrence.manifest_path,
                source_path: occurrence.source_path,
                struct_name: occurrence.struct_name,
                name: occurrence.name,
                detail: occurrence.detail,
                path: occurrence.path,
                definition_span: occurrence.definition_span,
            })
    }

    pub(crate) fn dependency_struct_field_target_in_source_at(
        &self,
        source: &str,
        offset: usize,
    ) -> Option<DependencyStructFieldTarget> {
        let module = match parse_source(source) {
            Ok(module) => module,
            Err(_) => return dependency_struct_field_target_in_broken_source(self, source, offset),
        };
        self.dependency_struct_field_occurrences(&module)
            .into_iter()
            .find(|occurrence| occurrence.reference_span.contains(offset))
            .map(|occurrence| DependencyStructFieldTarget {
                reference_span: occurrence.reference_span,
                package_name: occurrence.package_name,
                manifest_path: occurrence.manifest_path,
                source_path: occurrence.source_path,
                struct_name: occurrence.struct_name,
                name: occurrence.name,
                detail: occurrence.detail,
                path: occurrence.path,
                definition_span: occurrence.definition_span,
            })
    }

    pub(crate) fn dependency_method_target_in_source_at(
        &self,
        source: &str,
        offset: usize,
    ) -> Option<DependencyMethodTarget> {
        let module = match parse_source(source) {
            Ok(module) => module,
            Err(_) => return dependency_method_target_in_broken_source(self, source, offset),
        };
        self.dependency_method_occurrences(&module)
            .into_iter()
            .find(|occurrence| occurrence.reference_span.contains(offset))
            .map(|occurrence| DependencyMethodTarget {
                reference_span: occurrence.reference_span,
                package_name: occurrence.package_name,
                manifest_path: occurrence.manifest_path,
                source_path: occurrence.source_path,
                struct_name: occurrence.struct_name,
                name: occurrence.name,
                detail: occurrence.detail,
                path: occurrence.path,
                definition_span: occurrence.definition_span,
            })
    }

    fn dependency_value_target_in_source_at(
        &self,
        source: &str,
        offset: usize,
    ) -> Option<DependencyValueTarget> {
        let module = match parse_source(source) {
            Ok(module) => module,
            Err(_) => {
                let occurrence =
                    dependency_value_occurrence_in_broken_source(self, source, offset)?;
                return dependency_value_target_for_occurrence(self, &occurrence);
            }
        };
        if let Some(occurrence) = self.dependency_value_occurrence_in_module(&module, offset) {
            return dependency_value_target_for_occurrence(self, &occurrence);
        }

        let binding = self.dependency_value_root_binding_in_source_at(source, offset)?;
        Some(DependencyValueTarget {
            reference_span: Span::new(offset, offset),
            package_name: binding.package_name,
            manifest_path: binding.manifest_path,
            source_path: binding.source_path,
            struct_name: binding.struct_name,
            detail: binding.detail,
            path: binding.path,
            definition_span: binding.definition_span,
        })
    }

    pub(crate) fn dependency_struct_field_occurrences(
        &self,
        module: &ql_ast::Module,
    ) -> Vec<DependencyStructFieldOccurrence> {
        let mut occurrences = Vec::new();
        let mut scopes = vec![HashMap::new()];
        let mut iterable_scopes = vec![HashMap::new()];
        for item in &module.items {
            collect_dependency_struct_field_occurrences_in_item(
                self,
                module,
                item,
                &mut scopes,
                &mut iterable_scopes,
                &mut occurrences,
            );
        }
        occurrences
    }

    pub(crate) fn dependency_method_occurrences(
        &self,
        module: &ql_ast::Module,
    ) -> Vec<DependencyMethodOccurrence> {
        let mut occurrences = Vec::new();
        let mut scopes = vec![HashMap::new()];
        let mut iterable_scopes = vec![HashMap::new()];
        for item in &module.items {
            collect_dependency_method_occurrences_in_item(
                self,
                module,
                item,
                &mut scopes,
                &mut iterable_scopes,
                &mut occurrences,
            );
        }
        occurrences
    }
}
