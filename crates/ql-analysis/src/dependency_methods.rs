//! The public methods a consumer's imported types carry.
//!
//! A `use dep.Bag` type import names a type, not its methods, but the defining
//! package's public `impl`/`extend` methods belong to the type: `bag.push(x)`
//! and `bag.len()` are what the type does, and asking the user to import each
//! method separately is busywork. This module turns the dependency interfaces
//! (`.qi` artifacts) into the [`ImportedMethodTable`] the type checker consults
//! for member lookup on imported types.
//!
//! Only the *defining* package is consulted: extending a type from somewhere
//! else is a different mechanism (explicit method imports / the build bridge).
//! Private methods stay in the table so the checker can report a private call
//! instead of an unknown member, but they are never selected as callable.

use std::collections::{HashMap, HashSet};

use ql_ast::ItemKind as AstItemKind;
use ql_ast::{GenericParam, Param, TypeExpr, TypeExprKind};
use ql_resolve::{ResolutionMap, ScopeKind, TypeResolution};
use ql_typeck::{
    ImportedMethod, ImportedMethodOrigin, ImportedMethodTable, ImportedType, builtin_type,
};

use crate::implementation::dependency_type_expr_targets_name;
use crate::query::SymbolKind;
use crate::symbol_index::is_public;
use crate::types::DependencyInterface;

/// Build the imported-method table one module's analysis should use.
///
/// Every type import in the module that names a type of a loaded dependency
/// contributes that package's public methods for the type. Imports of anything
/// else (functions, constants, built-in extensions) contribute nothing, which
/// keeps their existing lookup path untouched.
pub(crate) fn imported_method_table(
    resolution: &ResolutionMap,
    dependencies: &[DependencyInterface],
) -> ImportedMethodTable {
    let mut table = ImportedMethodTable::new();
    if dependencies.is_empty() {
        return table;
    }

    let mut seen = HashSet::new();
    for scope in resolution
        .scopes
        .scopes()
        .iter()
        .filter(|scope| scope.kind == ScopeKind::Module && scope.parent.is_none())
    {
        for binding in &scope.type_bindings {
            let TypeResolution::Import(import) = &binding.resolution else {
                continue;
            };
            let Some((package_name, type_name)) = split_import_path(&import.path.segments) else {
                continue;
            };
            let Some(interface) = dependencies
                .iter()
                .find(|dependency| dependency.artifact.package_name == package_name)
            else {
                continue;
            };
            if !seen.insert(import.path.segments.join(".")) {
                continue;
            }
            let type_path = import.path.segments.join(".");
            for symbol in interface.symbols.iter().filter(|symbol| {
                symbol.name == type_name
                    && matches!(symbol.kind, SymbolKind::Struct | SymbolKind::Enum)
            }) {
                let Some(module) = interface
                    .artifact
                    .modules
                    .iter()
                    .find(|module| module.source_path == symbol.source_path)
                else {
                    continue;
                };
                let Some(type_generics) =
                    declared_generics(&module.syntax, &symbol.name, symbol.kind)
                else {
                    continue;
                };
                push_type_methods(
                    &mut table,
                    interface.artifact.package_name.as_str(),
                    &type_path,
                    &module.contents,
                    &module.source_path,
                    &symbol.name,
                    &type_generics,
                    &module.syntax,
                );
            }
        }
    }
    table
}

/// Split `dep.sub.Bag` into the package (`dep`) and the type's declared name.
fn split_import_path(segments: &[String]) -> Option<(&str, &str)> {
    if segments.len() < 2 {
        return None;
    }
    let package = segments.first()?;
    let type_name = segments.last()?;
    Some((package.as_str(), type_name.as_str()))
}

/// The generic parameters the type itself declares, in declaration order.
fn declared_generics(
    module: &ql_ast::Module,
    type_name: &str,
    kind: SymbolKind,
) -> Option<Vec<String>> {
    for item in &module.items {
        match (&item.kind, kind) {
            (AstItemKind::Struct(declaration), SymbolKind::Struct)
                if declaration.name == type_name && is_public(&declaration.visibility) =>
            {
                return Some(generic_names(&declaration.generics));
            }
            (AstItemKind::Enum(declaration), SymbolKind::Enum)
                if declaration.name == type_name && is_public(&declaration.visibility) =>
            {
                return Some(generic_names(&declaration.generics));
            }
            _ => {}
        }
    }
    None
}

fn generic_names(generics: &[GenericParam]) -> Vec<String> {
    generics
        .iter()
        .map(|generic| generic.name.clone())
        .collect()
}

/// Collect the type's `impl`/`extend` methods from one interface module into the
/// module table under `type_path`.
///
/// The selection mirrors what the build bridge forwards: an `impl` method wins
/// over an `extend` method with the same name, a unique public definition is
/// callable, and several public definitions of one name stay in the table so
/// member lookup can report the ambiguity with every candidate. Private
/// declarations are kept for the private-call diagnostic.
#[allow(clippy::too_many_arguments)]
fn push_type_methods(
    table: &mut ImportedMethodTable,
    package: &str,
    type_path: &str,
    module_source: &str,
    source_path: &str,
    type_name: &str,
    type_generics: &[String],
    module: &ql_ast::Module,
) {
    let mut impl_methods: HashMap<String, Vec<ImportedMethod>> = HashMap::new();
    let mut extend_methods: HashMap<String, Vec<ImportedMethod>> = HashMap::new();
    for item in &module.items {
        match &item.kind {
            AstItemKind::Impl(block)
                if dependency_type_expr_targets_name(&block.target, type_name) =>
            {
                collect_methods(
                    &mut impl_methods,
                    &block.methods,
                    package,
                    type_path,
                    module_source,
                    source_path,
                    type_generics,
                );
            }
            AstItemKind::Extend(block)
                if dependency_type_expr_targets_name(&block.target, type_name) =>
            {
                collect_methods(
                    &mut extend_methods,
                    &block.methods,
                    package,
                    type_path,
                    module_source,
                    source_path,
                    type_generics,
                );
            }
            _ => {}
        }
    }

    // An `impl` method wins over an `extend` method with the same name, which is
    // the precedence the build bridge uses when it forwards methods.
    let mut impl_names = HashSet::new();
    for (name, methods) in impl_methods {
        impl_names.insert(name);
        for method in selected_methods(methods) {
            table.push_method(type_path, method);
        }
    }
    for (name, methods) in extend_methods {
        if impl_names.contains(&name) {
            continue;
        }
        for method in selected_methods(methods) {
            table.push_method(type_path, method);
        }
    }
}

/// The definitions of one method name that the table records.
///
/// A unique public definition is callable; several public definitions stay
/// recorded so member lookup reports the ambiguity with every candidate. With
/// no public definition, the private ones are recorded so the checker can name
/// the defining package.
fn selected_methods(methods: Vec<ImportedMethod>) -> Vec<ImportedMethod> {
    let mut callable = methods
        .iter()
        .filter(|method| method.is_public)
        .cloned()
        .collect::<Vec<_>>();
    if callable.is_empty() {
        callable = methods
            .into_iter()
            .filter(|method| !method.is_public)
            .collect();
    }
    callable
}

fn collect_methods(
    methods_by_name: &mut HashMap<String, Vec<ImportedMethod>>,
    methods: &[ql_ast::FunctionDecl],
    package: &str,
    type_path: &str,
    module_source: &str,
    source_path: &str,
    type_generics: &[String],
) {
    for method in methods {
        methods_by_name
            .entry(method.name.clone())
            .or_default()
            .push(ImportedMethod {
                name: method.name.clone(),
                receiver: method.params.iter().find_map(|param| match param {
                    Param::Receiver { kind, .. } => Some(*kind),
                    Param::Regular { .. } => None,
                }),
                params: method
                    .params
                    .iter()
                    .filter_map(|param| match param {
                        Param::Receiver { .. } => None,
                        Param::Regular { ty, .. } => Some(imported_type(ty, type_generics)),
                    })
                    .collect(),
                ret: method
                    .return_type
                    .as_ref()
                    .map(|ret| imported_type(ret, type_generics)),
                is_public: is_public(&method.visibility),
                type_generics: type_generics.to_vec(),
                origin: ImportedMethodOrigin {
                    type_path: type_path.to_owned(),
                    package: package.to_owned(),
                    source_path: source_path.to_owned(),
                    line: line_of(module_source, method.name_span.start),
                },
            });
    }
}

fn line_of(source: &str, offset: usize) -> usize {
    source
        .get(..offset.min(source.len()))
        .map_or(1, |prefix| prefix.matches('\n').count() + 1)
}

/// Lower one interface type expression into the table's own type model.
fn imported_type(ty: &TypeExpr, generics: &[String]) -> ImportedType {
    match &ty.kind {
        TypeExprKind::Pointer { is_const, inner } => ImportedType::Pointer {
            is_const: *is_const,
            inner: Box::new(imported_type(inner, generics)),
        },
        TypeExprKind::Array { element, len } => ImportedType::Array {
            element: Box::new(imported_type(element, generics)),
            len: len.parse::<usize>().ok(),
        },
        TypeExprKind::Tuple(items) => ImportedType::Tuple(
            items
                .iter()
                .map(|item| imported_type(item, generics))
                .collect(),
        ),
        TypeExprKind::Callable { params, ret } => ImportedType::Callable {
            params: params
                .iter()
                .map(|param| imported_type(param, generics))
                .collect(),
            ret: Box::new(imported_type(ret, generics)),
        },
        TypeExprKind::Named { path, args } => {
            let args = args
                .iter()
                .map(|arg| imported_type(arg, generics))
                .collect::<Vec<_>>();
            if path.segments.len() == 1 {
                let name = &path.segments[0];
                if generics.iter().any(|generic| generic == name) {
                    return ImportedType::Generic(name.clone());
                }
                if let Some(builtin) = builtin_type(name) {
                    return ImportedType::Builtin(builtin);
                }
            }
            ImportedType::TypePath {
                path: path.segments.join("."),
                args,
            }
        }
    }
}
