//! Same-file editor queries over an [`Analysis`] snapshot.

use std::path::Path;

use ql_borrowck::BorrowckResult;
use ql_borrowck::render_result as render_borrowck_result;
use ql_diagnostics::Diagnostic;
use ql_diagnostics::render_diagnostics;
use ql_hir::ExprId;
use ql_hir::ItemId;
use ql_hir::ItemKind as HirItemKind;
use ql_hir::LocalId;
use ql_hir::PatternId;
use ql_mir::MirModule;
use ql_mir::render_module as render_mir_module;
use ql_resolve::ImportBinding;
use ql_resolve::ResolutionMap;
use ql_resolve::TypeResolution;
use ql_span::Span;
use ql_typeck::Ty;
use ql_typeck::TypeckResult;

use crate::completion_sites::local_struct_field_completion_site;
use crate::query::{
    AsyncContextInfo, CallHierarchyItem, CompletionItem, DefinitionTarget, DocumentSymbolTarget,
    HoverInfo, IncomingCall, LoopControlContextInfo, OutgoingCall, ReferenceTarget, RenameError,
    RenameResult, RenameTarget, SemanticTokenOccurrence, SymbolKind, TypeHierarchyItem,
    render_generics, render_struct_detail, render_type_alias_detail,
};
use crate::runtime::RuntimeRequirement;
use crate::types::{Analysis, ImplementationTarget};
impl Analysis {
    pub fn ast(&self) -> &ql_ast::Module {
        &self.ast
    }

    pub fn hir(&self) -> &ql_hir::Module {
        &self.hir
    }

    pub fn mir(&self) -> &MirModule {
        &self.mir
    }

    pub fn resolution(&self) -> &ResolutionMap {
        &self.resolution
    }

    pub fn typeck(&self) -> &TypeckResult {
        &self.typeck
    }

    pub fn borrowck(&self) -> &BorrowckResult {
        &self.borrowck
    }

    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    /// Return the runtime capabilities currently required by this module.
    ///
    /// This is a conservative source-ordered summary of the runtime surface already
    /// present in HIR: `go`/`scope` syntax sugar plus `qlrt_*` extern ABI calls from
    /// the stdlib. `ql`'s driver/codegen already consume it to pin the runtime ABI
    /// version a module needs (see ql-runtime `capability.rs`, current ABI v1.6).
    pub fn runtime_requirements(&self) -> &[RuntimeRequirement] {
        &self.runtime_requirements
    }

    pub fn has_errors(&self) -> bool {
        !self.diagnostics().is_empty()
    }

    pub fn expr_ty(&self, expr_id: ExprId) -> Option<&Ty> {
        self.typeck.expr_ty(expr_id)
    }

    pub fn pattern_ty(&self, pattern_id: PatternId) -> Option<&Ty> {
        self.typeck.pattern_ty(pattern_id)
    }

    pub fn local_ty(&self, local_id: LocalId) -> Option<&Ty> {
        self.typeck.local_ty(local_id)
    }

    /// Return the smallest indexed semantic symbol that covers `offset`.
    ///
    /// This stays conservative on purpose:
    /// - expression queries cover root bindings plus struct fields, unique method members,
    ///   enum variant tokens, trait default methods, Task handle intrinsics and operator
    ///   protocol methods (`op_add` … `op_ge`), but still do not model deeper member
    ///   chains or module-path semantics
    /// - builtin types can hover but have no source definition span
    /// - import aliases are source-backed within the current file, and local aliases that
    ///   point at local enum items can forward variant-token queries; module graphs are
    ///   still resolved only to the imported root binding, not beyond it
    pub fn symbol_at(&self, offset: usize) -> Option<HoverInfo> {
        self.index.symbol_at(offset)
    }

    /// Return hover-ready semantic data for the symbol covering `offset`.
    pub fn hover_at(&self, offset: usize) -> Option<HoverInfo> {
        self.symbol_at(offset)
    }

    /// Return the source-backed import binding covering `offset`.
    pub fn import_binding_at(&self, offset: usize) -> Option<(ImportBinding, Span)> {
        self.index.import_binding_at(offset)
    }

    pub fn type_import_binding_at(&self, offset: usize) -> Option<ImportBinding> {
        self.index.type_import_binding_at(offset)
    }

    /// Return async semantic context for `await` / `spawn` / `for await` at `offset`.
    pub fn async_context_at(&self, offset: usize) -> Option<AsyncContextInfo> {
        self.index.async_context_at(offset)
    }

    /// Return loop-control semantic context for `break` / `continue` at `offset`.
    pub fn loop_control_context_at(&self, offset: usize) -> Option<LoopControlContextInfo> {
        self.index.loop_control_context_at(offset)
    }

    /// Return the definition site for the symbol covering `offset`, when the target lives in source.
    pub fn definition_at(&self, offset: usize) -> Option<DefinitionTarget> {
        self.index.definition_at(offset)
    }

    /// Return the explicit type-definition target covering `offset`, when the target lives in source.
    pub fn type_definition_at(&self, offset: usize) -> Option<DefinitionTarget> {
        self.index.type_definition_at(offset)
    }

    /// Return same-file implementation sites for the symbol covering `offset`.
    ///
    /// This currently stays conservative on purpose:
    /// - type implementation queries return same-file `impl` / `extend` block spans
    /// - trait implementation queries return same-file `impl Trait for ...` block spans
    /// - trait-method implementation queries return matching same-file impl method definition spans
    /// - method call sites that already resolve to concrete impl/extend methods still use
    ///   `definition_at`
    pub fn implementations_at(&self, offset: usize) -> Option<Vec<ImplementationTarget>> {
        let definition = self.definition_at(offset)?;

        let mut targets = match definition.kind {
            SymbolKind::Struct | SymbolKind::Enum | SymbolKind::TypeAlias => {
                let item_id = self.same_file_item_id_for_definition(&definition)?;
                self.implementation_targets_for_type_item(item_id)
            }
            SymbolKind::Trait => {
                let item_id = self.same_file_item_id_for_definition(&definition)?;
                self.implementation_targets_for_trait_item(item_id)
            }
            SymbolKind::Method => {
                let (trait_item_id, method_name) =
                    self.same_file_trait_method_for_definition_span(definition.span)?;
                self.implementation_targets_for_trait_method(trait_item_id, &method_name)
            }
            _ => Vec::new(),
        };

        if targets.is_empty() {
            return None;
        }

        targets.sort_by_key(|target| (target.span.start, target.span.end));
        targets.dedup_by_key(|target| (target.span.start, target.span.end));
        Some(targets)
    }

    /// Return every indexed occurrence for the symbol covering `offset` within the current file.
    pub fn references_at(&self, offset: usize) -> Option<Vec<ReferenceTarget>> {
        self.index.references_at(offset)
    }

    pub fn call_hierarchy_item_at(&self, offset: usize) -> Option<CallHierarchyItem> {
        self.index.call_hierarchy_item_at(offset)
    }

    pub fn incoming_calls_at(&self, offset: usize) -> Option<Vec<IncomingCall>> {
        self.index.incoming_calls_at(offset)
    }

    pub fn outgoing_calls_at(&self, offset: usize) -> Option<Vec<OutgoingCall>> {
        self.index.outgoing_calls_at(offset)
    }

    pub fn type_hierarchy_item_at(&self, offset: usize) -> Option<TypeHierarchyItem> {
        self.index.type_hierarchy_item_at(offset)
    }

    pub fn supertypes_at(&self, offset: usize) -> Option<Vec<TypeHierarchyItem>> {
        let item = self.type_hierarchy_item_at(offset)?;
        let mut supertypes = Vec::new();
        match item.kind {
            SymbolKind::Struct | SymbolKind::Enum | SymbolKind::TypeAlias => {
                let item_id = self.same_file_item_id_for_type_hierarchy_item(&item)?;
                supertypes.extend(self.type_hierarchy_trait_items_for_type_item(item_id));
                if item.kind == SymbolKind::TypeAlias
                    && let Some(target) = self.type_alias_target_item(item_id)
                {
                    supertypes.push(target);
                }
            }
            SymbolKind::Trait => {}
            _ => return None,
        }
        sort_type_hierarchy_items(&mut supertypes);
        Some(supertypes)
    }

    pub fn subtypes_at(&self, offset: usize) -> Option<Vec<TypeHierarchyItem>> {
        let item = self.type_hierarchy_item_at(offset)?;
        let item_id = self.same_file_item_id_for_type_hierarchy_item(&item)?;
        let mut subtypes = match item.kind {
            SymbolKind::Struct | SymbolKind::Enum | SymbolKind::TypeAlias => {
                self.type_hierarchy_alias_items_for_type_item(item_id)
            }
            SymbolKind::Trait => self.type_hierarchy_type_items_for_trait_item(item_id),
            _ => return None,
        };
        sort_type_hierarchy_items(&mut subtypes);
        Some(subtypes)
    }

    /// Return rename metadata when the symbol under `offset` is safe for same-file renaming.
    pub fn prepare_rename_at(&self, offset: usize) -> Option<RenameTarget> {
        self.index.prepare_rename_at(offset)
    }

    /// Return same-file rename edits for the symbol covering `offset`.
    pub fn rename_at(
        &self,
        offset: usize,
        new_name: &str,
    ) -> Result<Option<RenameResult>, RenameError> {
        self.index.rename_at(offset, new_name)
    }

    /// Return visible completion candidates at `offset`.
    ///
    /// This currently stays conservative on purpose:
    /// - only same-file completion is supported
    /// - lexical-scope completion currently covers value and type positions already represented in HIR
    /// - member completion currently covers already-parsed member tokens whose receiver type is
    ///   stable, plus same-file parsed enum variant paths, including local import aliases that
    ///   point at local enum items
    /// - parse-tolerant same-file struct field-label completion covers direct and deeper
    ///   struct-like literal/pattern paths when the root resolves to a local struct item
    /// - ambiguous member surfaces, parse-error tolerant completion, and cross-file project indexing
    ///   are still intentionally deferred
    pub fn completions_at(&self, offset: usize) -> Option<Vec<CompletionItem>> {
        self.index
            .semantic_completions_at(offset)
            .or_else(|| self.local_struct_field_completions_at(offset))
            .or_else(|| self.index.lexical_completions_at(offset))
    }

    /// Return source-backed semantic-token occurrences for the current file.
    ///
    /// This intentionally reuses the same conservative query surface as hover/definition/references:
    /// only tokens with stable source-backed semantic identity are emitted.
    pub fn semantic_tokens(&self) -> Vec<SemanticTokenOccurrence> {
        self.index.semantic_tokens()
    }

    /// Return source-backed document outline declarations for the current file.
    ///
    /// This stays conservative and only exports document-level declarations with stable source
    /// identity: top-level items plus member declarations already represented in the query index.
    pub fn document_symbols(&self) -> Vec<DocumentSymbolTarget> {
        self.index.document_symbols()
    }

    fn local_struct_field_completions_at(&self, offset: usize) -> Option<Vec<CompletionItem>> {
        let site = local_struct_field_completion_site(&self.ast, offset)?;
        self.index
            .local_struct_field_completion_items_for_root_name(
                &site.root_name,
                &site.excluded_field_names,
            )
    }

    pub fn render_diagnostics(&self, path: &Path, source: &str) -> String {
        render_diagnostics(path, source, self.diagnostics())
    }

    pub fn render_mir(&self) -> String {
        render_mir_module(&self.mir, &self.hir)
    }

    pub fn render_borrowck(&self) -> String {
        render_borrowck_result(&self.borrowck, &self.mir)
    }

    fn same_file_item_id_for_definition(&self, definition: &DefinitionTarget) -> Option<ItemId> {
        self.hir.items.iter().copied().find(|&item_id| {
            match (&self.hir.item(item_id).kind, definition.kind) {
                (HirItemKind::Struct(struct_decl), SymbolKind::Struct) => {
                    struct_decl.name_span == definition.span
                }
                (HirItemKind::Enum(enum_decl), SymbolKind::Enum) => {
                    enum_decl.name_span == definition.span
                }
                (HirItemKind::TypeAlias(type_alias), SymbolKind::TypeAlias) => {
                    type_alias.name_span == definition.span
                }
                (HirItemKind::Trait(trait_decl), SymbolKind::Trait) => {
                    trait_decl.name_span == definition.span
                }
                _ => false,
            }
        })
    }

    fn same_file_item_id_for_type_hierarchy_item(
        &self,
        item: &TypeHierarchyItem,
    ) -> Option<ItemId> {
        self.hir.items.iter().copied().find(|&item_id| {
            match (&self.hir.item(item_id).kind, item.kind) {
                (HirItemKind::Struct(struct_decl), SymbolKind::Struct) => {
                    struct_decl.name_span == item.selection_span
                }
                (HirItemKind::Enum(enum_decl), SymbolKind::Enum) => {
                    enum_decl.name_span == item.selection_span
                }
                (HirItemKind::TypeAlias(type_alias), SymbolKind::TypeAlias) => {
                    type_alias.name_span == item.selection_span
                }
                (HirItemKind::Trait(trait_decl), SymbolKind::Trait) => {
                    trait_decl.name_span == item.selection_span
                }
                _ => false,
            }
        })
    }

    fn same_file_trait_method_for_definition_span(&self, span: Span) -> Option<(ItemId, String)> {
        self.hir.items.iter().copied().find_map(|item_id| {
            let HirItemKind::Trait(trait_decl) = &self.hir.item(item_id).kind else {
                return None;
            };
            trait_decl
                .methods
                .iter()
                .find(|method| method.name_span == span)
                .map(|method| (item_id, method.name.clone()))
        })
    }

    fn type_hierarchy_item_for_item_id(&self, item_id: ItemId) -> Option<TypeHierarchyItem> {
        match &self.hir.item(item_id).kind {
            HirItemKind::Struct(struct_decl) => Some(TypeHierarchyItem {
                kind: SymbolKind::Struct,
                name: struct_decl.name.clone(),
                detail: render_struct_detail(
                    struct_decl.is_data,
                    &struct_decl.name,
                    &struct_decl.generics,
                ),
                span: struct_decl.span,
                selection_span: struct_decl.name_span,
            }),
            HirItemKind::Enum(enum_decl) => Some(TypeHierarchyItem {
                kind: SymbolKind::Enum,
                name: enum_decl.name.clone(),
                detail: format!(
                    "enum {}{}",
                    enum_decl.name,
                    render_generics(&enum_decl.generics)
                ),
                span: enum_decl.span,
                selection_span: enum_decl.name_span,
            }),
            HirItemKind::Trait(trait_decl) => Some(TypeHierarchyItem {
                kind: SymbolKind::Trait,
                name: trait_decl.name.clone(),
                detail: format!(
                    "trait {}{}",
                    trait_decl.name,
                    render_generics(&trait_decl.generics)
                ),
                span: trait_decl.span,
                selection_span: trait_decl.name_span,
            }),
            HirItemKind::TypeAlias(alias) => Some(TypeHierarchyItem {
                kind: SymbolKind::TypeAlias,
                name: alias.name.clone(),
                detail: render_type_alias_detail(&self.hir, alias),
                span: alias.span,
                selection_span: alias.name_span,
            }),
            _ => None,
        }
    }

    fn type_hierarchy_trait_items_for_type_item(&self, item_id: ItemId) -> Vec<TypeHierarchyItem> {
        let mut items = Vec::new();
        for &candidate_item_id in &self.hir.items {
            let HirItemKind::Impl(impl_block) = &self.hir.item(candidate_item_id).kind else {
                continue;
            };
            if self.type_item_for_type_id(impl_block.target) != Some(item_id) {
                continue;
            }
            let Some(trait_item_id) = impl_block
                .trait_ty
                .and_then(|ty| self.type_item_for_type_id(ty))
            else {
                continue;
            };
            if let Some(item) = self.type_hierarchy_item_for_item_id(trait_item_id) {
                items.push(item);
            }
        }
        items
    }

    fn type_hierarchy_type_items_for_trait_item(&self, item_id: ItemId) -> Vec<TypeHierarchyItem> {
        let mut items = Vec::new();
        for &candidate_item_id in &self.hir.items {
            let HirItemKind::Impl(impl_block) = &self.hir.item(candidate_item_id).kind else {
                continue;
            };
            if impl_block
                .trait_ty
                .and_then(|trait_ty| self.type_item_for_type_id(trait_ty))
                != Some(item_id)
            {
                continue;
            }
            let Some(target_item_id) = self.type_item_for_type_id(impl_block.target) else {
                continue;
            };
            if let Some(item) = self.type_hierarchy_item_for_item_id(target_item_id) {
                items.push(item);
            }
        }
        items
    }

    fn type_hierarchy_alias_items_for_type_item(&self, item_id: ItemId) -> Vec<TypeHierarchyItem> {
        let mut items = Vec::new();
        for &candidate_item_id in &self.hir.items {
            let HirItemKind::TypeAlias(alias) = &self.hir.item(candidate_item_id).kind else {
                continue;
            };
            if self.type_item_for_type_id(alias.ty) != Some(item_id) {
                continue;
            }
            if let Some(item) = self.type_hierarchy_item_for_item_id(candidate_item_id) {
                items.push(item);
            }
        }
        items
    }

    fn type_alias_target_item(&self, item_id: ItemId) -> Option<TypeHierarchyItem> {
        let HirItemKind::TypeAlias(alias) = &self.hir.item(item_id).kind else {
            return None;
        };
        let target_item_id = self.type_item_for_type_id(alias.ty)?;
        self.type_hierarchy_item_for_item_id(target_item_id)
    }

    fn implementation_targets_for_type_item(&self, item_id: ItemId) -> Vec<ImplementationTarget> {
        let mut targets = Vec::new();

        for &candidate_item_id in &self.hir.items {
            match &self.hir.item(candidate_item_id).kind {
                HirItemKind::Impl(impl_block)
                    if self.type_item_for_type_id(impl_block.target) == Some(item_id) =>
                {
                    targets.push(ImplementationTarget {
                        span: self.hir.item(candidate_item_id).span,
                    });
                }
                HirItemKind::Extend(extend_block)
                    if self.type_item_for_type_id(extend_block.target) == Some(item_id) =>
                {
                    targets.push(ImplementationTarget {
                        span: self.hir.item(candidate_item_id).span,
                    });
                }
                _ => {}
            }
        }

        targets
    }

    fn implementation_targets_for_trait_item(&self, item_id: ItemId) -> Vec<ImplementationTarget> {
        let mut targets = Vec::new();

        for &candidate_item_id in &self.hir.items {
            let HirItemKind::Impl(impl_block) = &self.hir.item(candidate_item_id).kind else {
                continue;
            };
            if impl_block
                .trait_ty
                .and_then(|trait_ty| self.type_item_for_type_id(trait_ty))
                == Some(item_id)
            {
                targets.push(ImplementationTarget {
                    span: self.hir.item(candidate_item_id).span,
                });
            }
        }

        targets
    }

    fn implementation_targets_for_trait_method(
        &self,
        trait_item_id: ItemId,
        method_name: &str,
    ) -> Vec<ImplementationTarget> {
        let mut targets = Vec::new();

        for &candidate_item_id in &self.hir.items {
            let HirItemKind::Impl(impl_block) = &self.hir.item(candidate_item_id).kind else {
                continue;
            };
            if impl_block
                .trait_ty
                .and_then(|trait_ty| self.type_item_for_type_id(trait_ty))
                != Some(trait_item_id)
            {
                continue;
            }
            targets.extend(
                impl_block
                    .methods
                    .iter()
                    .filter(|method| method.name == method_name)
                    .map(|method| ImplementationTarget {
                        span: method.name_span,
                    }),
            );
        }

        targets
    }

    fn type_item_for_type_id(&self, type_id: ql_hir::TypeId) -> Option<ItemId> {
        match self.resolution.type_resolution(type_id) {
            Some(TypeResolution::Item(item_id)) => Some(*item_id),
            _ => None,
        }
    }
}

fn sort_type_hierarchy_items(items: &mut Vec<TypeHierarchyItem>) {
    items.sort_by_key(|item| {
        (
            item.selection_span.start,
            item.selection_span.end,
            item.name.clone(),
        )
    });
    items.dedup_by_key(|item| {
        (
            item.selection_span.start,
            item.selection_span.end,
            item.kind,
        )
    });
}
