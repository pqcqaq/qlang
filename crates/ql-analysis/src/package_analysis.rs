//! Package analysis: manifest, modules, public surface and dependency queries.

use std::collections::HashSet;
use std::fs;

use ql_lexer::lex;
use ql_parser::parse_source;
use ql_project::ProjectManifest;

use crate::binding::dependency_struct_import_binding_for_local_name;
use crate::broken_source::{
    dependency_resolved_import_targets_in_tokens, dependency_symbol_for_broken_source_target,
};
use crate::completion_resolution::{
    dependency_member_completion_target_in_broken_source,
    dependency_member_completion_target_in_source_at, dependency_struct_completion_target,
    enum_variant_completions_in_module_source, package_module_for_source_path,
    public_struct_completion_binding, public_struct_completion_binding_in_source,
};
use crate::completion_sites::{
    dependency_struct_field_completion_site,
    dependency_struct_field_completion_site_in_broken_source_tokens,
};
use crate::dependency_semantic::{
    collect_dependency_import_root_semantic_tokens_in_broken_source,
    collect_dependency_import_root_semantic_tokens_in_module,
    collect_dependency_import_semantic_targets_in_broken_source,
    collect_dependency_import_semantic_targets_in_module,
    collect_dependency_semantic_tokens_in_broken_source,
    collect_dependency_semantic_tokens_in_module, dependency_identifier_end,
    dependency_import_completion_context, dependency_struct_field_completion_items,
    dependency_variant_completion_root_offset, dependency_variant_reference_at,
    sort_and_dedup_dependency_import_semantic_targets, sort_and_dedup_semantic_tokens,
};
use crate::implementation::{
    package_implementation_targets_for_trait, package_implementation_targets_for_type,
};
use crate::member_completion::{
    DependencyMemberCompletionKind, dependency_member_completion_binding,
    dependency_member_completion_binding_in_broken_source,
};
use crate::package::analyze_package;
use crate::query::{CompletionItem, ReferenceTarget, SemanticTokenOccurrence, SymbolKind};
use crate::rename::dependency_import_binding_for_local_name;
use crate::root_binding::dependency_value_root_binding_in_module;
use crate::symbol_index::dependency_completion_items;
use crate::types::{
    Analysis, DependencyDefinitionTarget, DependencyEnumCompletionTarget, DependencyHoverInfo,
    DependencyImplementationTarget, DependencyImportSemanticTarget, DependencyInterface,
    DependencyStructBinding, DependencyStructCompletionTarget,
    DependencyStructFieldCompletionTarget, DependencySymbol, PackageAnalysis,
    PackageModuleAnalysis, PackageModuleDiagnostics,
};
impl PackageAnalysis {
    pub fn manifest(&self) -> &ProjectManifest {
        &self.manifest
    }

    pub fn modules(&self) -> &[PackageModuleAnalysis] {
        &self.modules
    }

    pub fn dependencies(&self) -> &[DependencyInterface] {
        &self.dependencies
    }

    /// The modules whose `use` declarations name something a dependency does not
    /// export, with the source and diagnostics to report them.
    pub fn import_diagnostics(&self) -> &[PackageModuleDiagnostics] {
        &self.import_diagnostics
    }

    pub fn public_enum_variant_completions(
        &self,
        source_path: &str,
        enum_name: &str,
    ) -> Option<Vec<CompletionItem>> {
        let module = package_module_for_source_path(self, source_path)?;
        let module_source = fs::read_to_string(module.path())
            .ok()?
            .replace("\r\n", "\n");
        enum_variant_completions_in_module_source(&module_source, enum_name)
    }

    pub fn public_enum_variant_completions_in_source(
        &self,
        source_path: &str,
        module_source: &str,
        enum_name: &str,
    ) -> Option<Vec<CompletionItem>> {
        package_module_for_source_path(self, source_path)?;
        enum_variant_completions_in_module_source(module_source, enum_name)
    }

    pub fn public_struct_literal_field_completions_in_source(
        &self,
        source_path: &str,
        module_source: &str,
        struct_name: &str,
        excluded_field_names: &[String],
    ) -> Option<Vec<CompletionItem>> {
        let binding = public_struct_completion_binding_in_source(
            self,
            source_path,
            module_source,
            struct_name,
        )?;
        let excluded = excluded_field_names.iter().collect::<HashSet<_>>();
        let items = binding
            .fields
            .values()
            .filter(|field| !excluded.contains(&field.name))
            .map(|field| CompletionItem {
                label: field.name.clone(),
                insert_text: field.name.clone(),
                kind: SymbolKind::Field,
                detail: field.detail.clone(),
                ty: Some(field.ty.clone()),
                source_package: None,
            })
            .collect::<Vec<_>>();
        (!items.is_empty()).then_some(items)
    }

    pub fn public_struct_literal_field_completions(
        &self,
        source_path: &str,
        struct_name: &str,
        excluded_field_names: &[String],
    ) -> Option<Vec<CompletionItem>> {
        let binding = public_struct_completion_binding(self, source_path, struct_name)?;
        let excluded = excluded_field_names.iter().collect::<HashSet<_>>();
        let items = binding
            .fields
            .values()
            .filter(|field| !excluded.contains(&field.name))
            .map(|field| CompletionItem {
                label: field.name.clone(),
                insert_text: field.name.clone(),
                kind: SymbolKind::Field,
                detail: field.detail.clone(),
                ty: Some(field.ty.clone()),
                source_package: None,
            })
            .collect::<Vec<_>>();
        (!items.is_empty()).then_some(items)
    }

    pub fn public_struct_member_field_completions(
        &self,
        source_path: &str,
        struct_name: &str,
    ) -> Option<Vec<CompletionItem>> {
        let binding = public_struct_completion_binding(self, source_path, struct_name)?;
        let mut items = binding
            .fields
            .values()
            .map(|field| CompletionItem {
                label: field.name.clone(),
                insert_text: field.name.clone(),
                kind: SymbolKind::Field,
                detail: field.detail.clone(),
                ty: Some(field.ty.clone()),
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

    pub fn public_struct_member_field_completions_in_source(
        &self,
        source_path: &str,
        module_source: &str,
        struct_name: &str,
    ) -> Option<Vec<CompletionItem>> {
        let binding = public_struct_completion_binding_in_source(
            self,
            source_path,
            module_source,
            struct_name,
        )?;
        let mut items = binding
            .fields
            .values()
            .map(|field| CompletionItem {
                label: field.name.clone(),
                insert_text: field.name.clone(),
                kind: SymbolKind::Field,
                detail: field.detail.clone(),
                ty: Some(field.ty.clone()),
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

    pub fn public_struct_method_completions(
        &self,
        source_path: &str,
        struct_name: &str,
    ) -> Option<Vec<CompletionItem>> {
        let binding = public_struct_completion_binding(self, source_path, struct_name)?;
        let mut items = binding
            .methods
            .values()
            .map(|method| CompletionItem {
                label: method.name.clone(),
                insert_text: method.name.clone(),
                kind: SymbolKind::Method,
                detail: method.detail.clone(),
                ty: method.return_type.clone(),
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

    pub fn public_struct_method_completions_in_source(
        &self,
        source_path: &str,
        module_source: &str,
        struct_name: &str,
    ) -> Option<Vec<CompletionItem>> {
        let binding = public_struct_completion_binding_in_source(
            self,
            source_path,
            module_source,
            struct_name,
        )?;
        let mut items = binding
            .methods
            .values()
            .map(|method| CompletionItem {
                label: method.name.clone(),
                insert_text: method.name.clone(),
                kind: SymbolKind::Method,
                detail: method.detail.clone(),
                ty: method.return_type.clone(),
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

    pub fn public_struct_member_field_definition_in_source(
        &self,
        source_path: &str,
        module_source: &str,
        struct_name: &str,
        field_name: &str,
    ) -> Option<DependencyDefinitionTarget> {
        let binding = public_struct_completion_binding_in_source(
            self,
            source_path,
            module_source,
            struct_name,
        )?;
        let field = binding.fields.get(field_name)?.clone();
        Some(DependencyDefinitionTarget {
            package_name: binding.package_name.clone(),
            manifest_path: binding.manifest_path.clone(),
            source_path: binding.source_path.clone(),
            kind: SymbolKind::Field,
            name: field.name,
            path: binding.path.clone(),
            span: field.definition_span,
        })
    }

    pub fn public_struct_member_field_type_definition_in_source(
        &self,
        source_path: &str,
        module_source: &str,
        struct_name: &str,
        field_name: &str,
    ) -> Option<DependencyDefinitionTarget> {
        let binding = public_struct_completion_binding_in_source(
            self,
            source_path,
            module_source,
            struct_name,
        )?;
        binding.fields.get(field_name)?.type_definition.clone()
    }

    pub fn public_struct_method_definition_in_source(
        &self,
        source_path: &str,
        module_source: &str,
        struct_name: &str,
        method_name: &str,
    ) -> Option<DependencyDefinitionTarget> {
        let binding = public_struct_completion_binding_in_source(
            self,
            source_path,
            module_source,
            struct_name,
        )?;
        let method = binding.methods.get(method_name)?.clone();
        Some(DependencyDefinitionTarget {
            package_name: binding.package_name.clone(),
            manifest_path: binding.manifest_path.clone(),
            source_path: method.source_path,
            kind: SymbolKind::Method,
            name: method.name,
            path: binding.path.clone(),
            span: method.definition_span,
        })
    }

    pub fn public_struct_method_type_definition_in_source(
        &self,
        source_path: &str,
        module_source: &str,
        struct_name: &str,
        method_name: &str,
    ) -> Option<DependencyDefinitionTarget> {
        let binding = public_struct_completion_binding_in_source(
            self,
            source_path,
            module_source,
            struct_name,
        )?;
        binding
            .methods
            .get(method_name)?
            .return_type_definition
            .clone()
    }

    pub fn dependency_variant_completion_target_in_source_at(
        &self,
        source: &str,
        offset: usize,
    ) -> Option<DependencyEnumCompletionTarget> {
        let module = parse_source(source).ok()?;
        let root_offset = dependency_variant_completion_root_offset(source, offset)?;
        let root_end = dependency_identifier_end(source, root_offset);
        let root_name = source.get(root_offset..root_end)?;
        let (dependency, symbol) =
            dependency_import_binding_for_local_name(self, &module, root_name)?;
        (symbol.kind == SymbolKind::Enum).then(|| DependencyEnumCompletionTarget {
            package_name: dependency.artifact.package_name.clone(),
            manifest_path: dependency.manifest.manifest_path.clone(),
            source_path: symbol.source_path.clone(),
            enum_name: symbol.name.clone(),
            path: dependency.interface_path.clone(),
        })
    }

    pub fn dependency_struct_field_completion_target_in_source_at(
        &self,
        source: &str,
        offset: usize,
    ) -> Option<DependencyStructFieldCompletionTarget> {
        let module = parse_source(source).ok()?;
        let site = dependency_struct_field_completion_site(&module, offset)?;
        let (dependency, symbol) =
            dependency_struct_import_binding_for_local_name(self, &module, &site.root_name)?;
        Some(DependencyStructFieldCompletionTarget {
            target: dependency_struct_completion_target(dependency, symbol)?,
            excluded_field_names: site.excluded_field_names,
        })
    }

    pub fn dependency_method_completion_target_in_source_at(
        &self,
        source: &str,
        offset: usize,
    ) -> Option<DependencyStructCompletionTarget> {
        dependency_member_completion_target_in_source_at(
            self,
            source,
            offset,
            DependencyMemberCompletionKind::Method,
        )
        .or_else(|| {
            dependency_member_completion_target_in_broken_source(
                self,
                source,
                offset,
                DependencyMemberCompletionKind::MethodReceiver,
            )
        })
    }

    pub fn dependency_member_field_completion_target_in_source_at(
        &self,
        source: &str,
        offset: usize,
    ) -> Option<DependencyStructCompletionTarget> {
        dependency_member_completion_target_in_source_at(
            self,
            source,
            offset,
            DependencyMemberCompletionKind::Field,
        )
        .or_else(|| {
            dependency_member_completion_target_in_broken_source(
                self,
                source,
                offset,
                DependencyMemberCompletionKind::FieldReceiver,
            )
        })
    }

    fn dependency_value_binding_in_source_at(
        &self,
        source: &str,
        offset: usize,
    ) -> Option<DependencyStructBinding> {
        let module = parse_source(source).ok()?;
        dependency_member_completion_binding(
            self,
            &module,
            source,
            offset,
            DependencyMemberCompletionKind::ValueType,
        )
    }

    pub(crate) fn dependency_value_root_binding_in_source_at(
        &self,
        source: &str,
        offset: usize,
    ) -> Option<DependencyStructBinding> {
        self.dependency_value_binding_in_source_at(source, offset)
            .or_else(|| {
                let module = parse_source(source).ok()?;
                dependency_value_root_binding_in_module(self, &module, offset)
            })
    }

    pub fn dependency_symbols(&self) -> Vec<&DependencySymbol> {
        self.dependencies
            .iter()
            .flat_map(|dependency| dependency.symbols())
            .collect()
    }

    pub fn dependency_symbols_named(&self, name: &str) -> Vec<&DependencySymbol> {
        self.dependencies
            .iter()
            .flat_map(|dependency| dependency.symbols_named(name))
            .collect()
    }

    pub fn dependency_completions_at(
        &self,
        source: &str,
        offset: usize,
    ) -> Option<Vec<CompletionItem>> {
        let context = dependency_import_completion_context(source, offset)?;
        let mut items = self
            .dependencies
            .iter()
            .flat_map(|dependency| dependency_completion_items(dependency, &context))
            .collect::<Vec<_>>();

        items.sort_by(|left, right| {
            left.label
                .cmp(&right.label)
                .then_with(|| left.detail.cmp(&right.detail))
        });
        items.dedup_by(|left, right| {
            left.label == right.label && left.detail == right.detail && left.kind == right.kind
        });
        Some(items)
    }

    pub fn dependency_variant_completions_at(
        &self,
        source: &str,
        offset: usize,
    ) -> Option<Vec<CompletionItem>> {
        let root_offset = dependency_variant_completion_root_offset(source, offset)?;
        match parse_source(source) {
            Ok(module) => {
                let root_end = dependency_identifier_end(source, root_offset);
                let root_name = source.get(root_offset..root_end)?;
                let (dependency, symbol) =
                    dependency_import_binding_for_local_name(self, &module, root_name)?;
                dependency.variant_completions_for(symbol)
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

                dependency.variant_completions_for(symbol)
            }
        }
    }

    pub fn dependency_struct_field_completions_at(
        &self,
        source: &str,
        offset: usize,
    ) -> Option<Vec<CompletionItem>> {
        match parse_source(source) {
            Ok(module) => {
                let site = dependency_struct_field_completion_site(&module, offset)?;
                let (dependency, symbol) = dependency_struct_import_binding_for_local_name(
                    self,
                    &module,
                    &site.root_name,
                )?;
                dependency_struct_field_completion_items(
                    dependency,
                    symbol,
                    &site.excluded_field_names,
                )
            }
            Err(_) => {
                let (tokens, _) = lex(source);
                let site = dependency_struct_field_completion_site_in_broken_source_tokens(
                    &tokens, offset,
                )?;
                let (_, target) = dependency_resolved_import_targets_in_tokens(self, &tokens)
                    .get(site.root_name.as_str())?
                    .clone();
                let (dependency, symbol) =
                    dependency_symbol_for_broken_source_target(self, &target)?;
                if symbol.kind != SymbolKind::Struct {
                    return None;
                }

                dependency_struct_field_completion_items(
                    dependency,
                    symbol,
                    &site.excluded_field_names,
                )
            }
        }
    }

    pub fn dependency_method_completions_at(
        &self,
        source: &str,
        offset: usize,
    ) -> Option<Vec<CompletionItem>> {
        let binding = match parse_source(source) {
            Ok(module) => dependency_member_completion_binding(
                self,
                &module,
                source,
                offset,
                DependencyMemberCompletionKind::Method,
            ),
            Err(_) => dependency_member_completion_binding_in_broken_source(
                self,
                source,
                offset,
                DependencyMemberCompletionKind::Method,
            ),
        }?;
        let mut items = binding
            .methods
            .values()
            .map(|method| CompletionItem {
                label: method.name.clone(),
                insert_text: method.name.clone(),
                kind: SymbolKind::Method,
                detail: method.detail.clone(),
                ty: method.return_type.clone(),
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

    pub fn dependency_member_field_completions_at(
        &self,
        source: &str,
        offset: usize,
    ) -> Option<Vec<CompletionItem>> {
        let binding = match parse_source(source) {
            Ok(module) => dependency_member_completion_binding(
                self,
                &module,
                source,
                offset,
                DependencyMemberCompletionKind::Field,
            ),
            Err(_) => dependency_member_completion_binding_in_broken_source(
                self,
                source,
                offset,
                DependencyMemberCompletionKind::Field,
            ),
        }?;
        let mut items = binding
            .fields
            .values()
            .map(|field| CompletionItem {
                label: field.name.clone(),
                insert_text: field.name.clone(),
                kind: SymbolKind::Field,
                detail: field.detail.clone(),
                ty: Some(field.ty.clone()),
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

    pub fn dependency_variant_hover_at(
        &self,
        analysis: &Analysis,
        source: &str,
        offset: usize,
    ) -> Option<DependencyHoverInfo> {
        let target = self.dependency_variant_target_at(analysis, source, offset)?;
        Some(DependencyHoverInfo {
            span: target.reference_span,
            package_name: target.package_name,
            source_path: target.source_path,
            kind: SymbolKind::Variant,
            name: target.name,
            detail: target.detail,
        })
    }

    pub fn dependency_variant_hover_in_source_at(
        &self,
        source: &str,
        offset: usize,
    ) -> Option<DependencyHoverInfo> {
        let target = self.dependency_variant_target_in_source_at(source, offset)?;
        Some(DependencyHoverInfo {
            span: target.reference_span,
            package_name: target.package_name,
            source_path: target.source_path,
            kind: SymbolKind::Variant,
            name: target.name,
            detail: target.detail,
        })
    }

    pub fn dependency_variant_definition_at(
        &self,
        analysis: &Analysis,
        source: &str,
        offset: usize,
    ) -> Option<DependencyDefinitionTarget> {
        let target = self.dependency_variant_target_at(analysis, source, offset)?;
        Some(DependencyDefinitionTarget {
            package_name: target.package_name,
            manifest_path: target.manifest_path,
            source_path: target.source_path,
            kind: SymbolKind::Variant,
            name: target.name,
            path: target.path,
            span: target.definition_span,
        })
    }

    pub fn dependency_variant_definition_in_source_at(
        &self,
        source: &str,
        offset: usize,
    ) -> Option<DependencyDefinitionTarget> {
        let target = self.dependency_variant_target_in_source_at(source, offset)?;
        Some(DependencyDefinitionTarget {
            package_name: target.package_name,
            manifest_path: target.manifest_path,
            source_path: target.source_path,
            kind: SymbolKind::Variant,
            name: target.name,
            path: target.path,
            span: target.definition_span,
        })
    }

    pub fn dependency_variant_references_at(
        &self,
        analysis: &Analysis,
        source: &str,
        offset: usize,
    ) -> Option<Vec<ReferenceTarget>> {
        let target = self.dependency_variant_target_at(analysis, source, offset)?;
        let mut references = source
            .match_indices(&target.name)
            .filter_map(|(start, _)| {
                let (root_offset, span, variant_name) =
                    dependency_variant_reference_at(source, start)?;
                if span.start != start || variant_name != target.name {
                    return None;
                }

                let (binding, _) = analysis.import_binding_at(root_offset)?;
                let (dependency, symbol) = self.resolve_dependency_import_binding(&binding)?;
                if dependency.interface_path != target.path
                    || dependency.artifact.package_name != target.package_name
                    || symbol.kind != SymbolKind::Enum
                    || symbol.source_path != target.source_path
                    || symbol.name != target.enum_name
                {
                    return None;
                }

                Some(ReferenceTarget {
                    kind: SymbolKind::Variant,
                    name: target.name.clone(),
                    span,
                    is_definition: false,
                })
            })
            .collect::<Vec<_>>();
        if references.is_empty() {
            return None;
        }
        references.sort_by_key(|reference| (reference.span.start, reference.span.end));
        Some(references)
    }

    pub fn dependency_variant_references_in_source_at(
        &self,
        source: &str,
        offset: usize,
    ) -> Option<Vec<ReferenceTarget>> {
        let module = match parse_source(source) {
            Ok(module) => module,
            Err(_) => return self.dependency_variant_references_in_broken_source(source, offset),
        };
        let target = self.dependency_variant_target_in_source_at(source, offset)?;
        let mut references = source
            .match_indices(&target.name)
            .filter_map(|(start, _)| {
                let (root_offset, span, variant_name) =
                    dependency_variant_reference_at(source, start)?;
                if span.start != start || variant_name != target.name {
                    return None;
                }

                let root_end = dependency_identifier_end(source, root_offset);
                let root_name = source.get(root_offset..root_end)?;
                let (dependency, symbol) =
                    dependency_import_binding_for_local_name(self, &module, root_name)?;
                if dependency.interface_path != target.path
                    || dependency.artifact.package_name != target.package_name
                    || symbol.kind != SymbolKind::Enum
                    || symbol.source_path != target.source_path
                    || symbol.name != target.enum_name
                {
                    return None;
                }

                Some(ReferenceTarget {
                    kind: SymbolKind::Variant,
                    name: target.name.clone(),
                    span,
                    is_definition: false,
                })
            })
            .collect::<Vec<_>>();
        if references.is_empty() {
            return None;
        }
        references.sort_by_key(|reference| (reference.span.start, reference.span.end));
        Some(references)
    }

    fn dependency_variant_references_in_broken_source(
        &self,
        source: &str,
        offset: usize,
    ) -> Option<Vec<ReferenceTarget>> {
        let target = self.dependency_variant_target_in_broken_source(source, offset)?;
        let (tokens, _) = lex(source);
        let import_targets = dependency_resolved_import_targets_in_tokens(self, &tokens);
        let mut references = source
            .match_indices(&target.name)
            .filter_map(|(start, _)| {
                let (root_offset, span, variant_name) =
                    dependency_variant_reference_at(source, start)?;
                if span.start != start || variant_name != target.name {
                    return None;
                }

                let root_end = dependency_identifier_end(source, root_offset);
                let root_name = source.get(root_offset..root_end)?;
                let (_, resolved_target) = import_targets.get(root_name)?;
                if resolved_target.kind != SymbolKind::Enum {
                    return None;
                }

                let (dependency, symbol) =
                    dependency_symbol_for_broken_source_target(self, resolved_target)?;
                if dependency.interface_path != target.path
                    || dependency.manifest.manifest_path != target.manifest_path
                    || symbol.kind != SymbolKind::Enum
                    || symbol.source_path != target.source_path
                    || symbol.name != target.enum_name
                {
                    return None;
                }

                dependency.variant_for(symbol, &variant_name)?;

                Some(ReferenceTarget {
                    kind: SymbolKind::Variant,
                    name: target.name.clone(),
                    span,
                    is_definition: false,
                })
            })
            .collect::<Vec<_>>();
        if references.is_empty() {
            return None;
        }
        references.sort_by_key(|reference| (reference.span.start, reference.span.end));
        Some(references)
    }

    pub fn dependency_struct_field_hover_at(
        &self,
        analysis: &Analysis,
        offset: usize,
    ) -> Option<DependencyHoverInfo> {
        let target = self.dependency_struct_field_target_at(analysis, offset)?;
        Some(DependencyHoverInfo {
            span: target.reference_span,
            package_name: target.package_name,
            source_path: target.source_path,
            kind: SymbolKind::Field,
            name: target.name,
            detail: target.detail,
        })
    }

    pub fn dependency_method_hover_at(
        &self,
        analysis: &Analysis,
        offset: usize,
    ) -> Option<DependencyHoverInfo> {
        let target = self.dependency_method_target_at(analysis, offset)?;
        Some(DependencyHoverInfo {
            span: target.reference_span,
            package_name: target.package_name,
            source_path: target.source_path,
            kind: SymbolKind::Method,
            name: target.name,
            detail: target.detail,
        })
    }

    pub fn dependency_method_hover_in_source_at(
        &self,
        source: &str,
        offset: usize,
    ) -> Option<DependencyHoverInfo> {
        let target = self.dependency_method_target_in_source_at(source, offset)?;
        Some(DependencyHoverInfo {
            span: target.reference_span,
            package_name: target.package_name,
            source_path: target.source_path,
            kind: SymbolKind::Method,
            name: target.name,
            detail: target.detail,
        })
    }

    pub fn dependency_struct_field_hover_in_source_at(
        &self,
        source: &str,
        offset: usize,
    ) -> Option<DependencyHoverInfo> {
        let target = self.dependency_struct_field_target_in_source_at(source, offset)?;
        Some(DependencyHoverInfo {
            span: target.reference_span,
            package_name: target.package_name,
            source_path: target.source_path,
            kind: SymbolKind::Field,
            name: target.name,
            detail: target.detail,
        })
    }

    pub fn dependency_struct_field_definition_at(
        &self,
        analysis: &Analysis,
        offset: usize,
    ) -> Option<DependencyDefinitionTarget> {
        let target = self.dependency_struct_field_target_at(analysis, offset)?;
        Some(DependencyDefinitionTarget {
            package_name: target.package_name,
            manifest_path: target.manifest_path,
            source_path: target.source_path,
            kind: SymbolKind::Field,
            name: target.name,
            path: target.path,
            span: target.definition_span,
        })
    }

    pub fn dependency_method_definition_at(
        &self,
        analysis: &Analysis,
        offset: usize,
    ) -> Option<DependencyDefinitionTarget> {
        let target = self.dependency_method_target_at(analysis, offset)?;
        Some(DependencyDefinitionTarget {
            package_name: target.package_name,
            manifest_path: target.manifest_path,
            source_path: target.source_path,
            kind: SymbolKind::Method,
            name: target.name,
            path: target.path,
            span: target.definition_span,
        })
    }

    pub fn dependency_method_definition_in_source_at(
        &self,
        source: &str,
        offset: usize,
    ) -> Option<DependencyDefinitionTarget> {
        let target = self.dependency_method_target_in_source_at(source, offset)?;
        Some(DependencyDefinitionTarget {
            package_name: target.package_name,
            manifest_path: target.manifest_path,
            source_path: target.source_path,
            kind: SymbolKind::Method,
            name: target.name,
            path: target.path,
            span: target.definition_span,
        })
    }

    pub fn dependency_struct_field_definition_in_source_at(
        &self,
        source: &str,
        offset: usize,
    ) -> Option<DependencyDefinitionTarget> {
        let target = self.dependency_struct_field_target_in_source_at(source, offset)?;
        Some(DependencyDefinitionTarget {
            package_name: target.package_name,
            manifest_path: target.manifest_path,
            source_path: target.source_path,
            kind: SymbolKind::Field,
            name: target.name,
            path: target.path,
            span: target.definition_span,
        })
    }

    pub fn dependency_struct_field_references_at(
        &self,
        analysis: &Analysis,
        offset: usize,
    ) -> Option<Vec<ReferenceTarget>> {
        let target = self.dependency_struct_field_target_at(analysis, offset)?;
        let mut references = self
            .dependency_struct_field_occurrences(analysis.ast())
            .into_iter()
            .filter(|occurrence| {
                occurrence.package_name == target.package_name
                    && occurrence.source_path == target.source_path
                    && occurrence.struct_name == target.struct_name
                    && occurrence.name == target.name
                    && occurrence.path == target.path
            })
            .map(|occurrence| ReferenceTarget {
                kind: SymbolKind::Field,
                name: occurrence.name,
                span: occurrence.reference_span,
                is_definition: false,
            })
            .collect::<Vec<_>>();
        if references.is_empty() {
            return None;
        }
        references.sort_by_key(|reference| (reference.span.start, reference.span.end));
        Some(references)
    }

    pub fn dependency_method_references_at(
        &self,
        analysis: &Analysis,
        offset: usize,
    ) -> Option<Vec<ReferenceTarget>> {
        let target = self.dependency_method_target_at(analysis, offset)?;
        let mut references = self
            .dependency_method_occurrences(analysis.ast())
            .into_iter()
            .filter(|occurrence| {
                occurrence.package_name == target.package_name
                    && occurrence.source_path == target.source_path
                    && occurrence.struct_name == target.struct_name
                    && occurrence.name == target.name
                    && occurrence.path == target.path
            })
            .map(|occurrence| ReferenceTarget {
                kind: SymbolKind::Method,
                name: occurrence.name,
                span: occurrence.reference_span,
                is_definition: false,
            })
            .collect::<Vec<_>>();
        if references.is_empty() {
            return None;
        }
        references.sort_by_key(|reference| (reference.span.start, reference.span.end));
        Some(references)
    }

    pub fn dependency_method_references_in_source_at(
        &self,
        source: &str,
        offset: usize,
    ) -> Option<Vec<ReferenceTarget>> {
        let mut references = if let Ok(module) = parse_source(source) {
            let target = self.dependency_method_target_in_source_at(source, offset)?;
            self.dependency_method_occurrences(&module)
                .into_iter()
                .filter(|occurrence| {
                    occurrence.package_name == target.package_name
                        && occurrence.source_path == target.source_path
                        && occurrence.struct_name == target.struct_name
                        && occurrence.name == target.name
                        && occurrence.path == target.path
                })
                .map(|occurrence| ReferenceTarget {
                    kind: SymbolKind::Method,
                    name: occurrence.name,
                    span: occurrence.reference_span,
                    is_definition: false,
                })
                .collect::<Vec<_>>()
        } else {
            Self::dependency_method_references_in_broken_source(self, source, offset)?
        };
        if references.is_empty() {
            return None;
        }
        references.sort_by_key(|reference| (reference.span.start, reference.span.end));
        Some(references)
    }

    pub fn dependency_struct_field_references_in_source_at(
        &self,
        source: &str,
        offset: usize,
    ) -> Option<Vec<ReferenceTarget>> {
        let mut references = if let Ok(module) = parse_source(source) {
            let target = self.dependency_struct_field_target_in_source_at(source, offset)?;
            self.dependency_struct_field_occurrences(&module)
                .into_iter()
                .filter(|occurrence| {
                    occurrence.package_name == target.package_name
                        && occurrence.source_path == target.source_path
                        && occurrence.struct_name == target.struct_name
                        && occurrence.name == target.name
                        && occurrence.path == target.path
                })
                .map(|occurrence| ReferenceTarget {
                    kind: SymbolKind::Field,
                    name: occurrence.name,
                    span: occurrence.reference_span,
                    is_definition: false,
                })
                .collect::<Vec<_>>()
        } else {
            Self::dependency_struct_field_references_in_broken_source(self, source, offset)?
        };
        if references.is_empty() {
            return None;
        }
        references.sort_by_key(|reference| (reference.span.start, reference.span.end));
        Some(references)
    }

    /// Return dependency-backed semantic-token occurrences for the current source.
    ///
    /// This augments same-file semantic tokens with dependency-aware value/member/variant surfaces
    /// that require package interface knowledge.
    pub fn dependency_semantic_tokens_in_source(
        &self,
        source: &str,
    ) -> Vec<SemanticTokenOccurrence> {
        let module = match parse_source(source) {
            Ok(module) => module,
            Err(_) => return Vec::new(),
        };

        let mut tokens = collect_dependency_semantic_tokens_in_module(self, &module, source);
        sort_and_dedup_semantic_tokens(&mut tokens);
        tokens
    }

    pub fn dependency_import_root_semantic_tokens_in_source(
        &self,
        source: &str,
    ) -> Vec<SemanticTokenOccurrence> {
        let module = match parse_source(source) {
            Ok(module) => module,
            Err(_) => return Vec::new(),
        };

        let mut tokens =
            collect_dependency_import_root_semantic_tokens_in_module(self, &module, source);
        sort_and_dedup_semantic_tokens(&mut tokens);
        tokens
    }

    pub fn dependency_import_semantic_targets_in_source(
        &self,
        source: &str,
    ) -> Vec<DependencyImportSemanticTarget> {
        let mut targets = match parse_source(source) {
            Ok(module) => collect_dependency_import_semantic_targets_in_module(self, &module),
            Err(_) => collect_dependency_import_semantic_targets_in_broken_source(self, source),
        };
        sort_and_dedup_dependency_import_semantic_targets(&mut targets);
        targets
    }

    /// Return dependency-backed semantic-token occurrences that remain available even when
    /// same-file semantic analysis failed or the current source contains parse errors.
    pub fn dependency_fallback_semantic_tokens_in_source(
        &self,
        source: &str,
    ) -> Vec<SemanticTokenOccurrence> {
        let mut tokens = match parse_source(source) {
            Ok(module) => {
                let mut tokens =
                    collect_dependency_semantic_tokens_in_module(self, &module, source);
                tokens.extend(collect_dependency_import_root_semantic_tokens_in_module(
                    self, &module, source,
                ));
                tokens
            }
            Err(_) => {
                let mut tokens = collect_dependency_semantic_tokens_in_broken_source(self, source);
                tokens.extend(
                    collect_dependency_import_root_semantic_tokens_in_broken_source(self, source),
                );
                tokens
            }
        };
        sort_and_dedup_semantic_tokens(&mut tokens);
        tokens
    }

    pub fn dependency_hover_at(
        &self,
        analysis: &Analysis,
        offset: usize,
    ) -> Option<DependencyHoverInfo> {
        let target = self.dependency_target_at(analysis, offset)?;
        Some(DependencyHoverInfo {
            span: target.import_span,
            package_name: target.package_name,
            source_path: target.source_path,
            kind: target.kind,
            name: target.name,
            detail: target.detail,
        })
    }

    pub fn dependency_definition_at(
        &self,
        analysis: &Analysis,
        offset: usize,
    ) -> Option<DependencyDefinitionTarget> {
        let target = self.dependency_target_at(analysis, offset)?;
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

    pub fn dependency_type_definition_at(
        &self,
        analysis: &Analysis,
        offset: usize,
    ) -> Option<DependencyDefinitionTarget> {
        let binding = analysis.type_import_binding_at(offset)?;
        let (dependency, symbol) = self.resolve_dependency_import_binding(&binding)?;
        let definition_span = dependency.artifact_span_for(symbol)?;
        Some(DependencyDefinitionTarget {
            package_name: dependency.artifact.package_name.clone(),
            manifest_path: dependency.manifest.manifest_path.clone(),
            source_path: symbol.source_path.clone(),
            kind: symbol.kind,
            name: symbol.name.clone(),
            path: dependency.interface_path.clone(),
            span: definition_span,
        })
    }

    pub fn dependency_implementations_at(
        &self,
        analysis: &Analysis,
        offset: usize,
    ) -> Option<Vec<DependencyImplementationTarget>> {
        let target = self.dependency_type_definition_at(analysis, offset)?;
        if !matches!(
            target.kind,
            SymbolKind::Struct | SymbolKind::Enum | SymbolKind::Trait | SymbolKind::TypeAlias
        ) {
            return None;
        }

        let dependency_package = analyze_package(target.manifest_path.as_path()).ok()?;
        let mut targets = match target.kind {
            SymbolKind::Struct | SymbolKind::Enum | SymbolKind::TypeAlias => {
                package_implementation_targets_for_type(&dependency_package, &target.name)
            }
            SymbolKind::Trait => {
                package_implementation_targets_for_trait(&dependency_package, &target.name)
            }
            _ => Vec::new(),
        };

        if targets.is_empty() {
            return None;
        }

        targets.sort_by_key(|target| {
            (
                target.source_path.clone(),
                target.span.start,
                target.span.end,
            )
        });
        targets.dedup_by_key(|target| {
            (
                target.source_path.clone(),
                target.span.start,
                target.span.end,
            )
        });
        Some(targets)
    }
}
