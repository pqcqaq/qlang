//! Accessors and lookups over one dependency interface artifact.

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use ql_ast::ItemKind as AstItemKind;
use ql_project::InterfaceArtifact;
use ql_project::ProjectManifest;
use ql_span::Span;

use crate::dependency_semantic::dependency_variant_detail;
use crate::implementation::dependency_type_expr_targets_name;
use crate::query::{CompletionItem, SymbolKind};
use crate::root_binding::render_dependency_type_expr;
use crate::symbol_index::{interface_detail_text, is_public, push_dependency_symbol};
use crate::types::{
    DependencyDefinitionTarget, DependencyInterface, DependencyStructResolvedMethod,
    DependencySymbol,
};
impl DependencyInterface {
    pub fn manifest(&self) -> &ProjectManifest {
        &self.manifest
    }

    pub fn interface_path(&self) -> &Path {
        &self.interface_path
    }

    pub fn artifact(&self) -> &InterfaceArtifact {
        &self.artifact
    }

    pub fn symbols(&self) -> &[DependencySymbol] {
        &self.symbols
    }

    pub fn workspace_symbols(&self) -> Vec<DependencySymbol> {
        let mut symbols = self.symbols.clone();
        for module in &self.artifact.modules {
            for item in &module.syntax.items {
                let AstItemKind::Enum(enum_decl) = &item.kind else {
                    continue;
                };
                if !is_public(&enum_decl.visibility) {
                    continue;
                }
                for variant in &enum_decl.variants {
                    push_dependency_symbol(
                        &self.artifact.package_name,
                        &module.source_path,
                        SymbolKind::Variant,
                        &variant.name,
                        variant.name_span,
                        dependency_variant_detail(&enum_decl.name, variant),
                        &mut symbols,
                    );
                }
            }
        }
        symbols
    }

    pub fn symbols_named(&self, name: &str) -> Vec<&DependencySymbol> {
        self.symbols
            .iter()
            .filter(|symbol| symbol.name == name)
            .collect()
    }

    pub fn definition_span_for_symbol(&self, symbol: &DependencySymbol) -> Option<Span> {
        self.artifact_span_for(symbol)
    }

    pub(crate) fn public_type_target_for_type_expr(
        &self,
        ty: &ql_ast::TypeExpr,
    ) -> Option<DependencyDefinitionTarget> {
        let ql_ast::TypeExprKind::Named { path, .. } = &ty.kind else {
            return None;
        };
        let [type_name] = path.segments.as_slice() else {
            return None;
        };
        let mut matches = self
            .symbols_named(type_name)
            .into_iter()
            .filter(|symbol| {
                matches!(
                    symbol.kind,
                    SymbolKind::Struct
                        | SymbolKind::Enum
                        | SymbolKind::Trait
                        | SymbolKind::TypeAlias
                )
            })
            .collect::<Vec<_>>();
        if matches.len() != 1 {
            return None;
        }
        let symbol = matches.pop()?;
        let span = self.artifact_span_for(symbol)?;
        Some(DependencyDefinitionTarget {
            package_name: symbol.package_name.clone(),
            manifest_path: self.manifest.manifest_path.clone(),
            source_path: symbol.source_path.clone(),
            kind: symbol.kind,
            name: symbol.name.clone(),
            path: self.interface_path.clone(),
            span,
        })
    }

    pub(crate) fn public_question_inner_type_target_for_type_expr(
        &self,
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
        self.public_type_target_for_type_expr(inner)
            .or_else(|| self.public_question_inner_type_target_for_type_expr(inner))
    }

    pub(crate) fn public_question_inner_iterable_element_type_target_for_type_expr(
        &self,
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
        self.public_iterable_element_type_target_for_type_expr(inner)
            .or_else(|| {
                self.public_question_inner_iterable_element_type_target_for_type_expr(inner)
            })
    }

    fn public_common_type_target_for_type_exprs(
        &self,
        items: &[ql_ast::TypeExpr],
    ) -> Option<DependencyDefinitionTarget> {
        let mut items = items.iter();
        let first = self.public_type_target_for_type_expr(items.next()?)?;
        for item in items {
            let target = self.public_type_target_for_type_expr(item)?;
            if target != first {
                return None;
            }
        }
        Some(first)
    }

    pub(crate) fn public_iterable_element_type_target_for_type_expr(
        &self,
        ty: &ql_ast::TypeExpr,
    ) -> Option<DependencyDefinitionTarget> {
        match &ty.kind {
            ql_ast::TypeExprKind::Array { element, .. } => {
                self.public_type_target_for_type_expr(element)
            }
            ql_ast::TypeExprKind::Tuple(items) => {
                self.public_common_type_target_for_type_exprs(items)
            }
            _ => None,
        }
    }

    pub(crate) fn import_path_variants(&self) -> Vec<Vec<String>> {
        let mut variants = self
            .artifact
            .modules
            .iter()
            .filter_map(|module| {
                module
                    .syntax
                    .package
                    .as_ref()
                    .map(|package| package.path.segments.clone())
            })
            .collect::<Vec<_>>();

        if let Some(package) = &self.manifest.package {
            variants.push(vec![package.name.clone()]);
        }

        if variants.is_empty() {
            variants.push(vec![self.artifact.package_name.clone()]);
        }

        variants.sort();
        variants.dedup();
        variants
    }

    pub(crate) fn artifact_span_for(&self, symbol: &DependencySymbol) -> Option<Span> {
        self.artifact_source_span(&symbol.source_path, symbol.span)
    }

    pub(crate) fn artifact_source_span(&self, source_path: &str, span: Span) -> Option<Span> {
        let source = fs::read_to_string(&self.interface_path)
            .ok()?
            .replace("\r\n", "\n");
        let mut search_start = 0usize;
        for module in &self.artifact.modules {
            let header = format!("// source: {}", module.source_path);
            let header_index = source.get(search_start..)?.find(&header)? + search_start;
            let body_search_start = header_index + header.len();
            let module_index = source
                .get(body_search_start..)?
                .find(&module.contents)
                .map(|offset| body_search_start + offset)?;
            if module.source_path == source_path {
                return Some(Span::new(
                    module_index + span.start,
                    module_index + span.end,
                ));
            }
            search_start = module_index + module.contents.len();
        }
        None
    }

    pub(crate) fn variant_completions_for(
        &self,
        symbol: &DependencySymbol,
    ) -> Option<Vec<CompletionItem>> {
        if symbol.kind != SymbolKind::Enum {
            return None;
        }

        let enum_decl = self.enum_decl_for(symbol)?;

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

    pub(crate) fn variant_for<'a>(
        &'a self,
        symbol: &DependencySymbol,
        variant_name: &str,
    ) -> Option<&'a ql_ast::EnumVariant> {
        let enum_decl = self.enum_decl_for(symbol)?;
        enum_decl
            .variants
            .iter()
            .find(|variant| variant.name == variant_name)
    }

    fn enum_decl_for<'a>(&'a self, symbol: &DependencySymbol) -> Option<&'a ql_ast::EnumDecl> {
        if symbol.kind != SymbolKind::Enum {
            return None;
        }

        self.artifact
            .modules
            .iter()
            .find(|module| module.source_path == symbol.source_path)?
            .syntax
            .items
            .iter()
            .find_map(|item| match &item.kind {
                AstItemKind::Enum(enum_decl)
                    if is_public(&enum_decl.visibility) && enum_decl.name == symbol.name =>
                {
                    Some(enum_decl)
                }
                _ => None,
            })
    }

    pub(crate) fn struct_field_for<'a>(
        &'a self,
        symbol: &DependencySymbol,
        field_name: &str,
    ) -> Option<&'a ql_ast::FieldDecl> {
        let struct_decl = self.struct_decl_for(symbol)?;
        struct_decl
            .fields
            .iter()
            .find(|field| field.name == field_name)
    }

    pub(crate) fn struct_decl_for<'a>(
        &'a self,
        symbol: &DependencySymbol,
    ) -> Option<&'a ql_ast::StructDecl> {
        if symbol.kind != SymbolKind::Struct {
            return None;
        }

        self.artifact
            .modules
            .iter()
            .find(|module| module.source_path == symbol.source_path)?
            .syntax
            .items
            .iter()
            .find_map(|item| match &item.kind {
                AstItemKind::Struct(struct_decl)
                    if is_public(&struct_decl.visibility) && struct_decl.name == symbol.name =>
                {
                    Some(struct_decl)
                }
                _ => None,
            })
    }

    fn function_decl_for<'a>(
        &'a self,
        symbol: &DependencySymbol,
    ) -> Option<&'a ql_ast::FunctionDecl> {
        if symbol.kind != SymbolKind::Function {
            return None;
        }

        self.artifact
            .modules
            .iter()
            .find(|module| module.source_path == symbol.source_path)?
            .syntax
            .items
            .iter()
            .find_map(|item| match &item.kind {
                AstItemKind::Function(function)
                    if is_public(&function.visibility) && function.name == symbol.name =>
                {
                    Some(function)
                }
                AstItemKind::ExternBlock(extern_block) if is_public(&extern_block.visibility) => {
                    extern_block
                        .functions
                        .iter()
                        .find(|function| function.name == symbol.name)
                }
                _ => None,
            })
    }

    pub(crate) fn function_return_type_target(
        &self,
        symbol: &DependencySymbol,
    ) -> Option<DependencyDefinitionTarget> {
        let function = self.function_decl_for(symbol)?;
        let return_type = function.return_type.as_ref()?;
        self.public_type_target_for_type_expr(return_type)
    }

    pub(crate) fn function_question_return_type_target(
        &self,
        symbol: &DependencySymbol,
    ) -> Option<DependencyDefinitionTarget> {
        let function = self.function_decl_for(symbol)?;
        let return_type = function.return_type.as_ref()?;
        self.public_question_inner_type_target_for_type_expr(return_type)
    }

    pub(crate) fn function_iterable_element_type_target(
        &self,
        symbol: &DependencySymbol,
    ) -> Option<DependencyDefinitionTarget> {
        let function = self.function_decl_for(symbol)?;
        let return_type = function.return_type.as_ref()?;
        self.public_iterable_element_type_target_for_type_expr(return_type)
    }

    pub(crate) fn function_question_iterable_element_type_target(
        &self,
        symbol: &DependencySymbol,
    ) -> Option<DependencyDefinitionTarget> {
        let function = self.function_decl_for(symbol)?;
        let return_type = function.return_type.as_ref()?;
        self.public_question_inner_iterable_element_type_target_for_type_expr(return_type)
    }

    fn global_decl_for<'a>(&'a self, symbol: &DependencySymbol) -> Option<&'a ql_ast::GlobalDecl> {
        if !matches!(symbol.kind, SymbolKind::Const | SymbolKind::Static) {
            return None;
        }

        self.artifact
            .modules
            .iter()
            .find(|module| module.source_path == symbol.source_path)?
            .syntax
            .items
            .iter()
            .find_map(|item| match &item.kind {
                AstItemKind::Const(global)
                    if symbol.kind == SymbolKind::Const
                        && is_public(&global.visibility)
                        && global.name == symbol.name =>
                {
                    Some(global)
                }
                AstItemKind::Static(global)
                    if symbol.kind == SymbolKind::Static
                        && is_public(&global.visibility)
                        && global.name == symbol.name =>
                {
                    Some(global)
                }
                _ => None,
            })
    }

    pub(crate) fn global_type_target(
        &self,
        symbol: &DependencySymbol,
    ) -> Option<DependencyDefinitionTarget> {
        let global = self.global_decl_for(symbol)?;
        self.public_type_target_for_type_expr(&global.ty)
    }

    pub(crate) fn global_question_type_target(
        &self,
        symbol: &DependencySymbol,
    ) -> Option<DependencyDefinitionTarget> {
        let global = self.global_decl_for(symbol)?;
        self.public_question_inner_type_target_for_type_expr(&global.ty)
    }

    pub(crate) fn global_iterable_element_type_target(
        &self,
        symbol: &DependencySymbol,
    ) -> Option<DependencyDefinitionTarget> {
        let global = self.global_decl_for(symbol)?;
        self.public_iterable_element_type_target_for_type_expr(&global.ty)
    }

    pub(crate) fn global_question_iterable_element_type_target(
        &self,
        symbol: &DependencySymbol,
    ) -> Option<DependencyDefinitionTarget> {
        let global = self.global_decl_for(symbol)?;
        self.public_question_inner_iterable_element_type_target_for_type_expr(&global.ty)
    }

    pub(crate) fn struct_methods_for(
        &self,
        symbol: &DependencySymbol,
    ) -> HashMap<String, DependencyStructResolvedMethod> {
        if symbol.kind != SymbolKind::Struct {
            return HashMap::new();
        }

        let mut impl_candidates: HashMap<String, Vec<DependencyStructResolvedMethod>> =
            HashMap::new();
        let mut extend_candidates: HashMap<String, Vec<DependencyStructResolvedMethod>> =
            HashMap::new();

        for module in &self.artifact.modules {
            for item in &module.syntax.items {
                match &item.kind {
                    AstItemKind::Impl(impl_block)
                        if dependency_type_expr_targets_name(&impl_block.target, &symbol.name) =>
                    {
                        for method in impl_block
                            .methods
                            .iter()
                            .filter(|method| is_public(&method.visibility))
                        {
                            let Some(definition_span) =
                                self.artifact_source_span(&module.source_path, method.name_span)
                            else {
                                continue;
                            };
                            impl_candidates
                                .entry(method.name.clone())
                                .or_default()
                                .push(DependencyStructResolvedMethod {
                                    name: method.name.clone(),
                                    source_path: module.source_path.clone(),
                                    detail: interface_detail_text(
                                        &module.contents,
                                        method.span,
                                        &method.name,
                                    ),
                                    return_type: method
                                        .return_type
                                        .as_ref()
                                        .map(render_dependency_type_expr),
                                    definition_span,
                                    return_type_definition: method
                                        .return_type
                                        .as_ref()
                                        .and_then(|ty| self.public_type_target_for_type_expr(ty)),
                                    question_return_type_definition: method
                                        .return_type
                                        .as_ref()
                                        .and_then(|ty| {
                                            self.public_question_inner_type_target_for_type_expr(ty)
                                        }),
                                    iterable_element_type_definition: method
                                        .return_type
                                        .as_ref()
                                        .and_then(|ty| {
                                            self.public_iterable_element_type_target_for_type_expr(
                                                ty,
                                            )
                                        }),
                                    question_iterable_element_type_definition: method
                                        .return_type
                                        .as_ref()
                                        .and_then(|ty| {
                                            self.public_question_inner_iterable_element_type_target_for_type_expr(
                                                ty,
                                            )
                                        }),
                                });
                        }
                    }
                    AstItemKind::Extend(extend_block)
                        if dependency_type_expr_targets_name(
                            &extend_block.target,
                            &symbol.name,
                        ) =>
                    {
                        for method in extend_block
                            .methods
                            .iter()
                            .filter(|method| is_public(&method.visibility))
                        {
                            let Some(definition_span) =
                                self.artifact_source_span(&module.source_path, method.name_span)
                            else {
                                continue;
                            };
                            extend_candidates
                                .entry(method.name.clone())
                                .or_default()
                                .push(DependencyStructResolvedMethod {
                                    name: method.name.clone(),
                                    source_path: module.source_path.clone(),
                                    detail: interface_detail_text(
                                        &module.contents,
                                        method.span,
                                        &method.name,
                                    ),
                                    return_type: method
                                        .return_type
                                        .as_ref()
                                        .map(render_dependency_type_expr),
                                    definition_span,
                                    return_type_definition: method
                                        .return_type
                                        .as_ref()
                                        .and_then(|ty| self.public_type_target_for_type_expr(ty)),
                                    question_return_type_definition: method
                                        .return_type
                                        .as_ref()
                                        .and_then(|ty| {
                                            self.public_question_inner_type_target_for_type_expr(ty)
                                        }),
                                    iterable_element_type_definition: method
                                        .return_type
                                        .as_ref()
                                        .and_then(|ty| {
                                            self.public_iterable_element_type_target_for_type_expr(
                                                ty,
                                            )
                                        }),
                                    question_iterable_element_type_definition: method
                                        .return_type
                                        .as_ref()
                                        .and_then(|ty| {
                                            self.public_question_inner_iterable_element_type_target_for_type_expr(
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
}
