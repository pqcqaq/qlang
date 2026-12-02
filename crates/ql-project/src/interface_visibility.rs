//! Rejecting a public surface that mentions a type the package does not export.
//!
//! An interface artifact is what another package compiles against, so everything
//! it names has to be reachable from there. A package can still declare a type
//! without `pub` and use it freely inside its own sources; the moment one of its
//! public items mentions that type, though, the package is publishing a half-type
//! and a consumer meets the problem as ``could not resolve the struct type for
//! this aggregate value`` from the backend, or as ``unresolved type `Inner```
//! while it parses the artifact itself. Neither points at the cause.
//!
//! The rule, stated once: a package may not export a public surface that
//! mentions a type it does not export. This module checks a module's exported
//! surface while the interface is produced, so the error names the item, the type,
//! and the visibility, and the offending package writes no artifact at all.
//!
//! The check is per source file because that is the scope the interface records:
//! one `.qi` carries one section per source file, and a name resolves inside the
//! file that spells it, so a private declaration only ever hides a type from the
//! file it sits in.

use std::collections::{BTreeMap, BTreeSet};

use ql_ast::{
    EnumDecl, ExtendBlock, ExternBlock, FunctionDecl, GenericParam, ImplBlock, Item, ItemKind,
    Module, Param, Path as AstPath, StructDecl, TraitDecl, TypeAliasDecl, TypeExpr, TypeExprKind,
    VariantFields, Visibility, WherePredicate,
};
use ql_diagnostics::{Diagnostic, INTERFACE_PRIVATE_TYPE_CODE, Label};
use ql_span::Span;

/// Every public surface of `module` that mentions a type the file keeps private,
/// in source order.
pub fn module_interface_violations(package_name: &str, module: &Module) -> Vec<Diagnostic> {
    let mut collector = ViolationCollector {
        package_name,
        private_types: private_types(module),
        imports: imported_names(module),
        reported: BTreeSet::new(),
        diagnostics: Vec::new(),
    };
    for item in &module.items {
        collector.item(item);
    }
    collector.diagnostics
}

/// The types this file declares without `pub`, keyed by name.
struct DeclaredType {
    keyword: &'static str,
    name_span: Span,
}

fn private_types(module: &Module) -> BTreeMap<String, DeclaredType> {
    let mut declared = BTreeMap::new();
    for item in &module.items {
        let Some((name, keyword, visibility, name_span)) = declared_type(item) else {
            continue;
        };
        if !is_public(visibility) {
            declared.insert(name.to_owned(), DeclaredType { keyword, name_span });
        }
    }
    declared
}

fn declared_type(item: &Item) -> Option<(&str, &'static str, &Visibility, Span)> {
    match &item.kind {
        ItemKind::Struct(StructDecl {
            visibility,
            name,
            name_span,
            ..
        }) => Some((name, "struct", visibility, *name_span)),
        ItemKind::Enum(EnumDecl {
            visibility,
            name,
            name_span,
            ..
        }) => Some((name, "enum", visibility, *name_span)),
        ItemKind::Trait(TraitDecl {
            visibility,
            name,
            name_span,
            ..
        }) => Some((name, "trait", visibility, *name_span)),
        ItemKind::TypeAlias(TypeAliasDecl {
            visibility,
            name,
            name_span,
            ..
        }) => Some((name, "type alias", visibility, *name_span)),
        _ => None,
    }
}

/// Every name this file binds to something imported from another package, so a
/// signature spelling an imported name is not blamed on a private local type of
/// the same name.
fn imported_names(module: &Module) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for use_decl in &module.uses {
        if let Some(group) = &use_decl.group {
            for item in group {
                names.insert(item.alias.clone().unwrap_or_else(|| item.name.clone()));
            }
            continue;
        }
        let Some(last) = use_decl.prefix.segments.last() else {
            continue;
        };
        names.insert(use_decl.alias.clone().unwrap_or_else(|| last.clone()));
    }
    names
}

struct ViolationCollector<'a> {
    package_name: &'a str,
    private_types: BTreeMap<String, DeclaredType>,
    imports: BTreeSet<String>,
    reported: BTreeSet<(String, String)>,
    diagnostics: Vec<Diagnostic>,
}

impl ViolationCollector<'_> {
    fn item(&mut self, item: &Item) {
        match &item.kind {
            ItemKind::Function(function) if is_public(&function.visibility) => {
                let subject = format!("public function `{}`", function.name);
                self.function(function, &BTreeSet::new(), &subject);
            }
            ItemKind::Const(global) if is_public(&global.visibility) => {
                let subject = format!("public constant `{}`", global.name);
                self.type_expr(&global.ty, &BTreeSet::new(), &subject);
            }
            ItemKind::Static(global) if is_public(&global.visibility) => {
                let subject = format!("public static `{}`", global.name);
                self.type_expr(&global.ty, &BTreeSet::new(), &subject);
            }
            ItemKind::Struct(struct_decl) if is_public(&struct_decl.visibility) => {
                let scope = generic_names(&struct_decl.generics);
                let subject = format!("public struct `{}`", struct_decl.name);
                for field in &struct_decl.fields {
                    self.type_expr(&field.ty, &scope, &subject);
                }
                self.generic_bounds(&struct_decl.generics, &scope, &subject);
            }
            ItemKind::Enum(enum_decl) if is_public(&enum_decl.visibility) => {
                let scope = generic_names(&enum_decl.generics);
                let subject = format!("public enum `{}`", enum_decl.name);
                self.variants(enum_decl, &scope, &subject);
                self.generic_bounds(&enum_decl.generics, &scope, &subject);
            }
            ItemKind::Trait(trait_decl) if is_public(&trait_decl.visibility) => {
                let scope = generic_names(&trait_decl.generics);
                let subject = format!("public trait `{}`", trait_decl.name);
                for method in &trait_decl.methods {
                    let method_subject = format!(
                        "method `{}` of public trait `{}`",
                        method.name, trait_decl.name
                    );
                    self.function(method, &scope, &method_subject);
                }
                self.generic_bounds(&trait_decl.generics, &scope, &subject);
            }
            ItemKind::TypeAlias(type_alias) if is_public(&type_alias.visibility) => {
                let scope = generic_names(&type_alias.generics);
                let subject = format!("public type alias `{}`", type_alias.name);
                self.type_expr(&type_alias.ty, &scope, &subject);
                self.generic_bounds(&type_alias.generics, &scope, &subject);
            }
            ItemKind::ExternBlock(extern_block) if is_public(&extern_block.visibility) => {
                self.extern_block(extern_block);
            }
            ItemKind::Impl(impl_block) => self.impl_block(impl_block),
            ItemKind::Extend(extend_block) => self.extend_block(extend_block),
            _ => {}
        }
    }

    fn variants(&mut self, enum_decl: &EnumDecl, scope: &BTreeSet<String>, subject: &str) {
        for variant in &enum_decl.variants {
            match &variant.fields {
                VariantFields::Unit => {}
                VariantFields::Tuple(types) => {
                    for ty in types {
                        self.type_expr(ty, scope, subject);
                    }
                }
                VariantFields::Struct(fields) => {
                    for field in fields {
                        self.type_expr(&field.ty, scope, subject);
                    }
                }
            }
        }
    }

    fn extern_block(&mut self, extern_block: &ExternBlock) {
        for function in &extern_block.functions {
            let subject = format!("public `extern` function `{}`", function.name);
            self.function(function, &BTreeSet::new(), &subject);
        }
    }

    /// An `impl` block is published when it carries a `pub` method. A destructor
    /// implementation is published too, so a consumer can destroy a value of an
    /// exported type, but it publishes no callable surface: a private type with a
    /// destructor stays an implementation detail of its own package.
    fn impl_block(&mut self, impl_block: &ImplBlock) {
        let public_methods = impl_block
            .methods
            .iter()
            .filter(|method| is_public(&method.visibility))
            .collect::<Vec<_>>();
        if public_methods.is_empty() {
            return;
        }
        let scope = generic_names(&impl_block.generics);
        self.type_expr(&impl_block.target, &scope, "public `impl` block");
        if let Some(trait_ty) = &impl_block.trait_ty {
            self.type_expr(trait_ty, &scope, "public `impl` block");
        }
        for method in public_methods {
            let subject = format!("public method `{}`", method.name);
            self.function(method, &scope, &subject);
        }
    }

    fn extend_block(&mut self, extend_block: &ExtendBlock) {
        let public_methods = extend_block
            .methods
            .iter()
            .filter(|method| is_public(&method.visibility))
            .collect::<Vec<_>>();
        if public_methods.is_empty() {
            return;
        }
        let scope = generic_names(&extend_block.generics);
        self.type_expr(&extend_block.target, &scope, "public `extend` block");
        for method in public_methods {
            let subject = format!("public method `{}`", method.name);
            self.function(method, &scope, &subject);
        }
    }

    fn function(&mut self, function: &FunctionDecl, enclosing: &BTreeSet<String>, subject: &str) {
        let mut scope = enclosing.clone();
        scope.extend(generic_names(&function.generics));
        for param in &function.params {
            if let Param::Regular { ty, .. } = param {
                self.type_expr(ty, &scope, subject);
            }
        }
        if let Some(return_type) = &function.return_type {
            self.type_expr(return_type, &scope, subject);
        }
        self.generic_bounds(&function.generics, &scope, subject);
        self.where_clause(&function.where_clause, &scope, subject);
    }

    fn generic_bounds(
        &mut self,
        generics: &[GenericParam],
        scope: &BTreeSet<String>,
        subject: &str,
    ) {
        for generic in generics {
            for bound in &generic.bounds {
                self.path(bound, generic.name_span, scope, subject);
            }
        }
    }

    fn where_clause(
        &mut self,
        predicates: &[WherePredicate],
        scope: &BTreeSet<String>,
        subject: &str,
    ) {
        for predicate in predicates {
            self.type_expr(&predicate.target, scope, subject);
            for bound in &predicate.bounds {
                self.path(bound, predicate.target.span, scope, subject);
            }
        }
    }

    fn type_expr(&mut self, ty: &TypeExpr, scope: &BTreeSet<String>, subject: &str) {
        match &ty.kind {
            TypeExprKind::Pointer { inner, .. } => self.type_expr(inner, scope, subject),
            TypeExprKind::Array { element, .. } => self.type_expr(element, scope, subject),
            TypeExprKind::Named { path, args } => {
                self.path(path, ty.span, scope, subject);
                for arg in args {
                    self.type_expr(arg, scope, subject);
                }
            }
            TypeExprKind::Tuple(items) => {
                for item in items {
                    self.type_expr(item, scope, subject);
                }
            }
            TypeExprKind::Callable { params, ret } => {
                for param in params {
                    self.type_expr(param, scope, subject);
                }
                self.type_expr(ret, scope, subject);
            }
        }
    }

    fn path(&mut self, path: &AstPath, span: Span, scope: &BTreeSet<String>, subject: &str) {
        let Some(name) = path.segments.last() else {
            return;
        };
        if scope.contains(name) || self.imports.contains(name) {
            return;
        }
        if let [first, ..] = path.segments.as_slice()
            && path.segments.len() > 1
            && first != self.package_name
            && first != "self"
        {
            return;
        }
        let Some(declared) = self.private_types.get(name) else {
            return;
        };
        if !self.reported.insert((name.clone(), subject.to_owned())) {
            return;
        }

        self.diagnostics.push(
            Diagnostic::error(format!(
                "{} `{name}` is private to package `{}` and cannot appear in the interface of {subject}",
                declared.keyword, self.package_name
            ))
            .with_code(INTERFACE_PRIVATE_TYPE_CODE)
            .with_label(Label::new(span))
            .with_label(
                Label::new(declared.name_span)
                    .with_message(format!("`{name}` is declared here"))
                    .secondary(),
            )
            .with_note(format!(
                "a package publishes only the types it declares `pub`; mark `{name}` `pub`, \
                 or keep it out of every public signature"
            )),
        );
    }
}

fn generic_names(generics: &[GenericParam]) -> BTreeSet<String> {
    generics
        .iter()
        .map(|generic| generic.name.clone())
        .collect()
}

fn is_public(visibility: &Visibility) -> bool {
    matches!(visibility, Visibility::Public)
}
