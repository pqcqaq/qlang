use std::collections::{BTreeMap, BTreeSet};

use ql_ast::{FunctionDecl, ItemKind, Module, Param, Visibility};

use crate::dependency_bridge_imports::ImportedDependencyExterns;
use crate::dependency_bridge_names::supports_dependency_public_method_import_bridge;

#[derive(Clone, Copy)]
pub(crate) struct DependencyPublicTypeBridgeCandidate<'a> {
    pub(crate) item: &'a ql_ast::Item,
    pub(crate) decl: DependencyPublicTypeDecl<'a>,
}

#[derive(Clone, Copy)]
pub(crate) enum DependencyPublicTypeDecl<'a> {
    Struct(&'a ql_ast::StructDecl),
    Enum(&'a ql_ast::EnumDecl),
    TypeAlias(&'a ql_ast::TypeAliasDecl),
}

impl<'a> DependencyPublicTypeDecl<'a> {
    fn name(self) -> &'a str {
        match self {
            Self::Struct(struct_decl) => struct_decl.name.as_str(),
            Self::Enum(enum_decl) => enum_decl.name.as_str(),
            Self::TypeAlias(alias) => alias.name.as_str(),
        }
    }

    pub(crate) fn is_generic(self) -> bool {
        match self {
            Self::Struct(struct_decl) => !struct_decl.generics.is_empty(),
            Self::Enum(enum_decl) => !enum_decl.generics.is_empty(),
            Self::TypeAlias(alias) => !alias.generics.is_empty(),
        }
    }
}

pub(crate) fn dependency_public_type_bridge_candidates<'a>(
    module: &'a Module,
) -> BTreeMap<String, DependencyPublicTypeBridgeCandidate<'a>> {
    let mut candidates = BTreeMap::new();
    for item in &module.items {
        let decl = match &item.kind {
            ItemKind::Struct(struct_decl) if struct_decl.visibility == Visibility::Public => {
                DependencyPublicTypeDecl::Struct(struct_decl)
            }
            ItemKind::Enum(enum_decl) if enum_decl.visibility == Visibility::Public => {
                DependencyPublicTypeDecl::Enum(enum_decl)
            }
            ItemKind::TypeAlias(alias)
                if alias.visibility == Visibility::Public
                    && !alias.is_opaque
                    && alias.generics.is_empty() =>
            {
                DependencyPublicTypeDecl::TypeAlias(alias)
            }
            _ => continue,
        };
        candidates.insert(
            decl.name().to_owned(),
            DependencyPublicTypeBridgeCandidate { item, decl },
        );
    }
    candidates
}

/// Maps each name one dependency module imports *and then writes in a signature
/// type position* to the module import path it came from
/// (`use std.option.Option as Option` yields `Option` -> `std.option`).
///
/// A dependency's public signature may name a type it imported rather than one it
/// declares. Copying that signature into a consumer keeps the name but not the
/// declaration, so the name stays an imported type at code generation and the
/// backend rejects the aggregate. The bridge forwards the declaration from the
/// package named here instead.
///
/// A `use` alone does not say what it binds: `use std.array` binds a module and
/// `use std.core.{max_int}` binds a function. Only a name the module then writes
/// as a type has a declaration to forward, so the map stays a type-name map.
pub(crate) fn dependency_module_imported_type_owners(
    module: &Module,
) -> BTreeMap<String, Vec<String>> {
    let type_position_names = collect_module_type_position_names(module);
    let mut owners = BTreeMap::new();
    for use_decl in &module.uses {
        let prefix = &use_decl.prefix.segments;
        if let Some(group) = &use_decl.group {
            for item in group {
                let local_name = item.alias.as_ref().unwrap_or(&item.name);
                if type_position_names.contains(local_name) {
                    owners.insert(local_name.clone(), prefix.clone());
                }
            }
            continue;
        }
        if prefix.len() < 2 {
            continue;
        }
        let module_path = prefix[..prefix.len() - 1].to_vec();
        let Some(symbol_name) = prefix.last() else {
            continue;
        };
        let local_name = use_decl.alias.as_ref().unwrap_or(symbol_name);
        if type_position_names.contains(local_name) {
            owners.insert(local_name.clone(), module_path);
        }
    }
    owners
}

/// Names the module writes in a signature type position.
///
/// A `use` declaration binds a name without saying whether it names a type, a
/// function, or a whole module (`use std.array`). Only a name the module then
/// writes as a type is forwarded, so a module import never makes the module
/// itself look like an imported type owner, and a grouped import that also
/// carries functions forwards only the types among them.
fn collect_module_type_position_names(module: &Module) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for item in &module.items {
        match &item.kind {
            ItemKind::Function(function) => collect_function_type_names(function, &mut names),
            ItemKind::Const(global) | ItemKind::Static(global) => {
                collect_type_expr_names(&global.ty, &mut names);
            }
            ItemKind::Struct(decl) => {
                for field in &decl.fields {
                    collect_type_expr_names(&field.ty, &mut names);
                }
            }
            ItemKind::Enum(decl) => {
                for variant in &decl.variants {
                    match &variant.fields {
                        ql_ast::VariantFields::Unit => {}
                        ql_ast::VariantFields::Tuple(types) => {
                            for ty in types {
                                collect_type_expr_names(ty, &mut names);
                            }
                        }
                        ql_ast::VariantFields::Struct(fields) => {
                            for field in fields {
                                collect_type_expr_names(&field.ty, &mut names);
                            }
                        }
                    }
                }
            }
            ItemKind::Trait(decl) => {
                for method in &decl.methods {
                    collect_function_type_names(method, &mut names);
                }
            }
            ItemKind::Impl(block) => {
                if let Some(trait_ty) = &block.trait_ty {
                    collect_type_expr_names(trait_ty, &mut names);
                }
                collect_type_expr_names(&block.target, &mut names);
                for method in &block.methods {
                    collect_function_type_names(method, &mut names);
                }
            }
            ItemKind::Extend(block) => {
                collect_type_expr_names(&block.target, &mut names);
                for method in &block.methods {
                    collect_function_type_names(method, &mut names);
                }
            }
            ItemKind::TypeAlias(alias) => collect_type_expr_names(&alias.ty, &mut names),
            ItemKind::ExternBlock(block) => {
                for function in &block.functions {
                    collect_function_type_names(function, &mut names);
                }
            }
        }
    }
    names
}

fn collect_function_type_names(function: &FunctionDecl, names: &mut BTreeSet<String>) {
    for param in &function.params {
        if let Param::Regular { ty, .. } = param {
            collect_type_expr_names(ty, names);
        }
    }
    if let Some(return_type) = &function.return_type {
        collect_type_expr_names(return_type, names);
    }
}

fn collect_type_expr_names(ty: &ql_ast::TypeExpr, names: &mut BTreeSet<String>) {
    match &ty.kind {
        ql_ast::TypeExprKind::Pointer { inner, .. } => collect_type_expr_names(inner, names),
        ql_ast::TypeExprKind::Array { element, .. } => collect_type_expr_names(element, names),
        ql_ast::TypeExprKind::Named { path, args } => {
            if let [name] = path.segments.as_slice() {
                names.insert(name.clone());
            }
            for arg in args {
                collect_type_expr_names(arg, names);
            }
        }
        ql_ast::TypeExprKind::Tuple(items) => {
            for item in items {
                collect_type_expr_names(item, names);
            }
        }
        ql_ast::TypeExprKind::Callable { params, ret } => {
            for param in params {
                collect_type_expr_names(param, names);
            }
            collect_type_expr_names(ret, names);
        }
    }
}

fn type_expr_base_name(ty: &ql_ast::TypeExpr) -> Option<String> {
    match &ty.kind {
        ql_ast::TypeExprKind::Named { path, .. } => path.segments.last().cloned(),
        _ => None,
    }
}

pub(crate) fn dependency_public_struct_method_bridge_candidates<'a>(
    module: &'a Module,
    struct_name: &str,
) -> BTreeMap<String, &'a FunctionDecl> {
    dependency_public_struct_method_bridge_candidates_excluding_traits(
        module,
        struct_name,
        &BTreeSet::new(),
    )
}

/// The same member set, leaving out implementations of the named traits.
///
/// A dependency trait's default bodies are bridged as `impl`/`extend` copies of
/// their own, so a member forwarder for the same method would declare it twice
/// and type checking would call the call ambiguous. The export wrappers still
/// need the full set: the dependency library has to export those symbols.
pub(crate) fn dependency_public_struct_method_bridge_candidates_excluding_traits<'a>(
    module: &'a Module,
    struct_name: &str,
    excluded_traits: &BTreeSet<String>,
) -> BTreeMap<String, &'a FunctionDecl> {
    let mut impl_candidates = BTreeMap::<String, Vec<&'a FunctionDecl>>::new();
    let mut extend_candidates = BTreeMap::<String, Vec<&'a FunctionDecl>>::new();
    let mut trait_impl_candidates = BTreeMap::<String, Vec<&'a FunctionDecl>>::new();

    for item in &module.items {
        match &item.kind {
            ItemKind::Impl(impl_block)
                if impl_block.trait_ty.is_none()
                    && dependency_type_expr_targets_struct(&impl_block.target, struct_name) =>
            {
                for method in impl_block
                    .methods
                    .iter()
                    .filter(|method| supports_dependency_public_method_import_bridge(method))
                {
                    impl_candidates
                        .entry(method.name.clone())
                        .or_default()
                        .push(method);
                }
            }
            ItemKind::Impl(impl_block)
                if impl_block.trait_ty.is_some()
                    && dependency_type_expr_targets_struct(&impl_block.target, struct_name)
                    && impl_block
                        .trait_ty
                        .as_ref()
                        .and_then(type_expr_base_name)
                        .is_none_or(|name| !excluded_traits.contains(&name)) =>
            {
                for method in impl_block
                    .methods
                    .iter()
                    .filter(|method| supports_dependency_public_method_import_bridge(method))
                {
                    trait_impl_candidates
                        .entry(method.name.clone())
                        .or_default()
                        .push(method);
                }
            }
            ItemKind::Extend(extend_block)
                if dependency_type_expr_targets_struct(&extend_block.target, struct_name) =>
            {
                for method in extend_block
                    .methods
                    .iter()
                    .filter(|method| supports_dependency_public_method_import_bridge(method))
                {
                    extend_candidates
                        .entry(method.name.clone())
                        .or_default()
                        .push(method);
                }
            }
            _ => {}
        }
    }

    let mut methods = BTreeMap::new();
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
    for (name, candidates) in trait_impl_candidates {
        if methods.contains_key(&name) || candidates.len() != 1 {
            continue;
        }
        methods.insert(name, candidates.into_iter().next().unwrap());
    }
    methods
}

/// Whether `use <module>.<Type>.{symbol}` names an associated function of
/// `<Type>` rather than a module-level function of the enclosing module.
///
/// The type does not have to be declared by the module being bridged: a package
/// may extend a type it imports (`std.string` extends `std.core.String`), and the
/// method bridge still binds `<Type>.<symbol>` from that module. Looking only at
/// the module's own public type declarations would miss exactly that case and
/// then declare both the method forwarder and the module-level `const` alias.
pub(crate) fn dependency_type_scope_claims_symbol(
    module: &Module,
    scope_type: &str,
    symbol_name: &str,
) -> bool {
    dependency_public_struct_method_bridge_candidates(module, scope_type).contains_key(symbol_name)
}

pub(crate) fn collect_dependency_public_type_expr_dependencies<'a>(
    ty: &ql_ast::TypeExpr,
    type_candidates: &BTreeMap<String, DependencyPublicTypeBridgeCandidate<'a>>,
    dependencies: &mut BTreeSet<String>,
) {
    match &ty.kind {
        ql_ast::TypeExprKind::Pointer { inner, .. } => {
            collect_dependency_public_type_expr_dependencies(inner, type_candidates, dependencies);
        }
        ql_ast::TypeExprKind::Array { element, .. } => {
            collect_dependency_public_type_expr_dependencies(
                element,
                type_candidates,
                dependencies,
            );
        }
        ql_ast::TypeExprKind::Named { path, args } => {
            if let [name] = path.segments.as_slice()
                && type_candidates.contains_key(name)
            {
                dependencies.insert(name.clone());
            }
            for arg in args {
                collect_dependency_public_type_expr_dependencies(
                    arg,
                    type_candidates,
                    dependencies,
                );
            }
        }
        ql_ast::TypeExprKind::Tuple(items) => {
            for item in items {
                collect_dependency_public_type_expr_dependencies(
                    item,
                    type_candidates,
                    dependencies,
                );
            }
        }
        ql_ast::TypeExprKind::Callable { params, ret } => {
            for param in params {
                collect_dependency_public_type_expr_dependencies(
                    param,
                    type_candidates,
                    dependencies,
                );
            }
            collect_dependency_public_type_expr_dependencies(ret, type_candidates, dependencies);
        }
    }
}

pub(crate) fn dependency_public_type_bridge_order<'a>(
    symbol_name: &str,
    type_candidates: &BTreeMap<String, DependencyPublicTypeBridgeCandidate<'a>>,
) -> Option<Vec<String>> {
    let mut visiting = BTreeSet::new();
    let mut visited = BTreeSet::new();
    let mut ordered = Vec::new();
    if collect_dependency_public_type_bridge_order(
        symbol_name,
        type_candidates,
        &mut visiting,
        &mut visited,
        &mut ordered,
    ) {
        Some(ordered)
    } else {
        None
    }
}

/// The type names whose declaration the bridge copies into the consumer.
///
/// A type is copied when the consumer imports it, or when a forwarded value,
/// function, or method signature names it; copying a type also copies every type
/// its fields and variant payloads name (`dependency_public_type_bridge_order`).
/// A destructor bridge is only usable for a type the consumer holds a
/// declaration for, so the drop pass asks exactly this set. A type the consumer
/// imported directly needs the forwarding `impl Drop`, and so does a type that
/// only arrived as another copied type's field: the consumer's own aggregate
/// declares that field, its type checker recurses into the field's destructor,
/// and without the forwarding impl it sees no destructor at all and skips the
/// drop.
pub(crate) fn dependency_bridged_public_type_names(
    module: &Module,
    imported_externs: Option<&ImportedDependencyExterns>,
    module_import_path: &[String],
    required_type_names: Option<&BTreeSet<String>>,
) -> BTreeSet<String> {
    let type_candidates = dependency_public_type_bridge_candidates(module);
    let mut names = BTreeSet::new();
    for type_name in type_candidates.keys() {
        let imported = imported_externs.is_none_or(|imports| {
            crate::dependency_bridge_imports::dependency_extern_is_imported(
                imports,
                module_import_path,
                type_name,
            )
        });
        let required_by_bridge = required_type_names
            .is_some_and(|required_type_names| required_type_names.contains(type_name));
        if !imported && !required_by_bridge {
            continue;
        }
        if let Some(ordered_names) =
            dependency_public_type_bridge_order(type_name, &type_candidates)
        {
            names.extend(ordered_names);
        }
    }
    names
}

/// Records the packages that must supply a declaration for every type name a
/// bridged signature imported rather than declared.
///
/// `dependencies` is keyed by the importing module's own import path, the same
/// key the type declaration pass uses, so a declaration is forwarded from exactly
/// the package whose module the dependency's `use` named.
pub(crate) fn collect_dependency_imported_type_expr_dependencies(
    ty: &ql_ast::TypeExpr,
    imported_type_owners: &BTreeMap<String, Vec<String>>,
    dependencies: &mut BTreeMap<Vec<String>, BTreeSet<String>>,
) {
    match &ty.kind {
        ql_ast::TypeExprKind::Pointer { inner, .. } => {
            collect_dependency_imported_type_expr_dependencies(
                inner,
                imported_type_owners,
                dependencies,
            );
        }
        ql_ast::TypeExprKind::Array { element, .. } => {
            collect_dependency_imported_type_expr_dependencies(
                element,
                imported_type_owners,
                dependencies,
            );
        }
        ql_ast::TypeExprKind::Named { path, args } => {
            if let [name] = path.segments.as_slice()
                && let Some(owner_module_path) = imported_type_owners.get(name)
            {
                dependencies
                    .entry(owner_module_path.clone())
                    .or_default()
                    .insert(name.clone());
            }
            for arg in args {
                collect_dependency_imported_type_expr_dependencies(
                    arg,
                    imported_type_owners,
                    dependencies,
                );
            }
        }
        ql_ast::TypeExprKind::Tuple(items) => {
            for item in items {
                collect_dependency_imported_type_expr_dependencies(
                    item,
                    imported_type_owners,
                    dependencies,
                );
            }
        }
        ql_ast::TypeExprKind::Callable { params, ret } => {
            for param in params {
                collect_dependency_imported_type_expr_dependencies(
                    param,
                    imported_type_owners,
                    dependencies,
                );
            }
            collect_dependency_imported_type_expr_dependencies(
                ret,
                imported_type_owners,
                dependencies,
            );
        }
    }
}

pub(crate) fn collect_dependency_public_function_imported_type_dependencies(
    function: &FunctionDecl,
    imported_type_owners: &BTreeMap<String, Vec<String>>,
) -> BTreeMap<Vec<String>, BTreeSet<String>> {
    let mut dependencies = BTreeMap::new();
    for param in &function.params {
        if let Param::Regular { ty, .. } = param {
            collect_dependency_imported_type_expr_dependencies(
                ty,
                imported_type_owners,
                &mut dependencies,
            );
        }
    }
    if let Some(return_type) = &function.return_type {
        collect_dependency_imported_type_expr_dependencies(
            return_type,
            imported_type_owners,
            &mut dependencies,
        );
    }
    dependencies
}

pub(crate) fn collect_dependency_public_function_type_dependencies<'a>(
    function: &FunctionDecl,
    type_candidates: &BTreeMap<String, DependencyPublicTypeBridgeCandidate<'a>>,
) -> BTreeSet<String> {
    let mut dependencies = BTreeSet::new();
    for param in &function.params {
        if let Param::Regular { ty, .. } = param {
            collect_dependency_public_type_expr_dependencies(
                ty,
                type_candidates,
                &mut dependencies,
            );
        }
    }
    if let Some(return_type) = &function.return_type {
        collect_dependency_public_type_expr_dependencies(
            return_type,
            type_candidates,
            &mut dependencies,
        );
    }
    dependencies
}

fn dependency_type_expr_targets_struct(ty: &ql_ast::TypeExpr, struct_name: &str) -> bool {
    let ql_ast::TypeExprKind::Named { path, .. } = &ty.kind else {
        return false;
    };
    path.segments
        .last()
        .is_some_and(|segment| segment == struct_name)
}

fn dependency_public_type_dependencies<'a>(
    symbol_name: &str,
    type_candidates: &BTreeMap<String, DependencyPublicTypeBridgeCandidate<'a>>,
) -> Option<BTreeSet<String>> {
    let candidate = type_candidates.get(symbol_name)?;
    let mut dependencies = BTreeSet::new();
    match candidate.decl {
        DependencyPublicTypeDecl::Struct(struct_decl) => {
            for field in &struct_decl.fields {
                collect_dependency_public_type_expr_dependencies(
                    &field.ty,
                    type_candidates,
                    &mut dependencies,
                );
            }
        }
        DependencyPublicTypeDecl::Enum(enum_decl) => {
            for variant in &enum_decl.variants {
                match &variant.fields {
                    ql_ast::VariantFields::Unit => {}
                    ql_ast::VariantFields::Tuple(items) => {
                        for item in items {
                            collect_dependency_public_type_expr_dependencies(
                                item,
                                type_candidates,
                                &mut dependencies,
                            );
                        }
                    }
                    ql_ast::VariantFields::Struct(fields) => {
                        for field in fields {
                            collect_dependency_public_type_expr_dependencies(
                                &field.ty,
                                type_candidates,
                                &mut dependencies,
                            );
                        }
                    }
                }
            }
        }
        DependencyPublicTypeDecl::TypeAlias(alias) => {
            collect_dependency_public_type_expr_dependencies(
                &alias.ty,
                type_candidates,
                &mut dependencies,
            );
        }
    }
    Some(dependencies)
}

fn collect_dependency_public_type_bridge_order<'a>(
    symbol_name: &str,
    type_candidates: &BTreeMap<String, DependencyPublicTypeBridgeCandidate<'a>>,
    visiting: &mut BTreeSet<String>,
    visited: &mut BTreeSet<String>,
    ordered: &mut Vec<String>,
) -> bool {
    if visited.contains(symbol_name) {
        return true;
    }
    let Some(_) = type_candidates.get(symbol_name) else {
        return false;
    };
    if !visiting.insert(symbol_name.to_owned()) {
        return false;
    }

    let Some(dependencies) = dependency_public_type_dependencies(symbol_name, type_candidates)
    else {
        visiting.remove(symbol_name);
        return false;
    };

    for dependency in dependencies {
        if !collect_dependency_public_type_bridge_order(
            &dependency,
            type_candidates,
            visiting,
            visited,
            ordered,
        ) {
            visiting.remove(symbol_name);
            return false;
        }
    }

    visiting.remove(symbol_name);
    visited.insert(symbol_name.to_owned());
    ordered.push(symbol_name.to_owned());
    true
}

#[cfg(test)]
#[path = "dependency_bridge_public_types_tests.rs"]
mod tests;

/// The public traits the dependency's interface modules declare.
pub(crate) fn owned_public_trait_names(modules: &[Module]) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for module in modules {
        for item in &module.items {
            if let ItemKind::Trait(trait_decl) = &item.kind
                && trait_decl.visibility == ql_ast::Visibility::Public
            {
                names.insert(trait_decl.name.clone());
            }
        }
    }
    names
}
