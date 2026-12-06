use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ql_ast::{ItemKind, Module};

use crate::dependency_bridge_generic_method_forwarders::{
    RenderedGenericMethodMirror, render_dependency_generic_associated_function_forwarder,
    render_dependency_generic_method_mirror_with_helpers,
};
use crate::dependency_bridge_imports::{
    collect_imported_dependency_externs, dependency_extern_is_imported,
    dependency_import_local_names,
};
use crate::dependency_bridge_modules::dependency_interface_module_import_path;
use crate::dependency_bridge_names::{
    dependency_bridge_method_takes_receiver,
    render_imported_dependency_associated_function_local_alias,
    render_imported_dependency_public_method_forwarder,
};
use crate::dependency_bridge_public_function_forwarders::extend_imported_type_requirements;
use crate::dependency_bridge_public_type_renames::DependencyTypeRenames;
use crate::dependency_bridge_public_types::{
    DependencyPublicTypeDecl, collect_dependency_public_function_type_dependencies,
    dependency_module_imported_type_owners,
    dependency_public_struct_method_bridge_candidates_excluding_traits,
    dependency_public_type_bridge_candidates, owned_public_trait_names,
};
use crate::dependency_bridge_source_modules::collect_dependency_source_modules;

pub(crate) fn collect_dependency_public_method_forwarders_from_modules<E>(
    dependency_package: &str,
    dependency_manifest_path: &Path,
    modules: &[ql_project::InterfaceModule],
    consumer: &Module,
    required_types_by_module_path: &BTreeMap<Vec<String>, BTreeSet<String>>,
    discovered_required_types: &mut BTreeMap<Vec<String>, BTreeSet<String>>,
    forwarders: &mut Vec<String>,
    read_source: impl FnMut(&Path) -> Result<String, E>,
    parse_source_module: impl FnMut(&Path, &str) -> Result<Module, E>,
    type_renames: &DependencyTypeRenames,
) -> Result<(), E> {
    let excluded_traits = owned_public_trait_names(
        &modules
            .iter()
            .map(|module| module.syntax.clone())
            .collect::<Vec<_>>(),
    );
    collect_dependency_source_modules(
        dependency_manifest_path,
        modules,
        read_source,
        parse_source_module,
        |source_module, dependency_source| {
            collect_dependency_module_public_method_forwarders(
                dependency_package,
                source_module,
                dependency_source,
                consumer,
                required_types_by_module_path,
                discovered_required_types,
                forwarders,
                type_renames,
                &excluded_traits,
            );
            Ok(())
        },
    )
}

/// Renders the method forwarders a module's public aggregate types need.
///
/// Shared by the dependency path and the package-under-test path: both hold a
/// module's parsed source and the map of types the consumer requires per module
/// import path, and both need the same `impl` block the consumer's
/// `value.method()` resolves against.
#[allow(clippy::too_many_arguments)]
pub(crate) fn collect_dependency_module_public_method_forwarders(
    dependency_package: &str,
    module: &Module,
    contents: &str,
    consumer: &Module,
    required_types_by_module_path: &BTreeMap<Vec<String>, BTreeSet<String>>,
    discovered_required_types: &mut BTreeMap<Vec<String>, BTreeSet<String>>,
    forwarders: &mut Vec<String>,
    type_renames: &DependencyTypeRenames,
    excluded_traits: &BTreeSet<String>,
) {
    let module_import_path = dependency_interface_module_import_path(dependency_package, module);
    let type_candidates = dependency_public_type_bridge_candidates(module);
    // A method signature can name a type the module imported from another
    // package (`Line.write_out_line(self) -> Option[Int]`). The consumer's root
    // module has no `use std.option.Option`, so unless the defining package's
    // declaration is forwarded too the generated forwarder signature cannot be
    // resolved -- and a single unresolved type in one forwarder drops the whole
    // generated section. Same-module types are handled below; imported ones
    // have to be recorded by their defining module path.
    let imported_type_owners = dependency_module_imported_type_owners(module);
    let mut pending_types = required_types_by_module_path
        .get(&module_import_path)
        .cloned()
        .unwrap_or_default();
    // The signature walk only records the types a bridged function mentions. A
    // consumer that imports the type itself (`use dep.Bag as Bag`) and calls its
    // methods names no function at all, so without this the type never reaches
    // the method pass and `bag.push(...)` resolves to no member.
    let imported_externs = collect_imported_dependency_externs(
        consumer,
        &BTreeSet::from([module_import_path.clone()]),
    );
    for type_name in type_candidates.keys() {
        if dependency_extern_is_imported(&imported_externs, &module_import_path, type_name) {
            pending_types.insert(type_name.clone());
        }
    }
    let mut processed_types = BTreeSet::new();
    let mut emitted_methods = BTreeSet::<(String, String)>::new();

    while let Some(type_name) = pending_types.iter().next().cloned() {
        pending_types.remove(&type_name);
        if !processed_types.insert(type_name.clone()) || !type_candidates.contains_key(&type_name) {
            continue;
        }
        if let Some(candidate) = type_candidates
            .get(&type_name)
            .filter(|candidate| candidate.decl.is_generic())
        {
            // A generic `struct` and a generic `enum` mirror the same way: the
            // dependency's inherent `impl[T] Type[T]` block is copied into the
            // consumer, whose own monomorphization specializes it per
            // instantiation. Structs used to be the only shape the mirror
            // accepted, which left a generic enum's associated functions and
            // members unresolvable: `Res.ok(..)` reported "unknown variant".
            let mirror_target = match candidate.decl {
                DependencyPublicTypeDecl::Struct(decl) => Some((
                    decl.name.clone(),
                    decl.generics
                        .iter()
                        .map(|generic| generic.name.clone())
                        .collect::<Vec<_>>(),
                )),
                DependencyPublicTypeDecl::Enum(decl) => Some((
                    decl.name.clone(),
                    decl.generics
                        .iter()
                        .map(|generic| generic.name.clone())
                        .collect::<Vec<_>>(),
                )),
                // An alias carries no `impl` block of its own, so there is
                // nothing to mirror; the underlying type's own pass handles its
                // members.
                DependencyPublicTypeDecl::TypeAlias(_) => None,
            };
            let rendered_mirror =
                mirror_target
                    .as_ref()
                    .and_then(|(declared_name, generic_names)| {
                        render_dependency_generic_method_mirror_with_helpers(
                            consumer,
                            module,
                            contents,
                            declared_name,
                            generic_names,
                        )
                    });
            if let Some(mirror) = &rendered_mirror
                && let Some((declared_name, generic_names)) = &mirror_target
            {
                // The helper bindings are module items, so two types of one
                // module that call the same helper would declare it twice.
                for binding in &mirror.helper_forwarders {
                    let binding = type_renames.apply(&module_import_path, binding);
                    if !forwarders.contains(&binding) {
                        forwarders.push(binding);
                    }
                }
                forwarders.push(type_renames.apply(&module_import_path, &mirror.block));
                collect_bare_associated_function_forwarders(
                    consumer,
                    module,
                    contents,
                    &module_import_path,
                    &type_name,
                    declared_name,
                    generic_names,
                    mirror,
                    forwarders,
                    type_renames,
                    excluded_traits,
                );
            }
            // A mirrored signature can return or take another generic type of the
            // same module (a pair value returning Pair[T]), and the consumer only
            // ever names the outer one. The block that other type needs has to be
            // rendered too, or its member access has no member even though the
            // outer call resolved. Walking the methods here is what makes the
            // mirror pass reach it; the non-generic branch below does the same for
            // the methods it forwards one by one.
            let mut dependencies = BTreeSet::new();
            for (_, method) in dependency_public_struct_method_bridge_candidates_excluding_traits(
                module,
                &type_name,
                excluded_traits,
            ) {
                dependencies.extend(collect_dependency_public_function_type_dependencies(
                    method,
                    &type_candidates,
                ));
                extend_imported_type_requirements(
                    method,
                    &imported_type_owners,
                    discovered_required_types,
                );
            }
            let required_types = discovered_required_types
                .entry(module_import_path.clone())
                .or_default();
            for dependency in dependencies {
                if required_types.insert(dependency.clone()) {
                    pending_types.insert(dependency);
                }
            }
            continue;
        }

        for (method_name, method) in
            dependency_public_struct_method_bridge_candidates_excluding_traits(
                module,
                &type_name,
                excluded_traits,
            )
        {
            let type_dependencies =
                collect_dependency_public_function_type_dependencies(method, &type_candidates);
            extend_imported_type_requirements(
                method,
                &imported_type_owners,
                discovered_required_types,
            );
            if !type_dependencies.is_empty() {
                let required_types = discovered_required_types
                    .entry(module_import_path.clone())
                    .or_default();
                for dependency in type_dependencies {
                    if required_types.insert(dependency.clone()) {
                        pending_types.insert(dependency);
                    }
                }
            }

            if !emitted_methods.insert((type_name.clone(), method_name.clone())) {
                continue;
            }

            if let Some(forwarder) = render_imported_dependency_public_method_forwarder(
                &module_import_path,
                &type_name,
                method,
                contents,
            ) {
                forwarders.push(type_renames.apply(&module_import_path, &forwarder));
            }
            // `Thing.make(...)` needs the `impl` block above, but a renamed or
            // grouped use of the same member (`use dep.Thing.make as make_thing`,
            // `use dep.Thing.{make}`) calls it by a plain local name instead,
            // and that call carries no member at all. Binding the export symbol
            // as a `const` per imported local name is what makes it resolve.
            //
            // Only an associated function has this spelling: a receiver-bearing
            // method is a member of a *value* (`made.peek()`), never a local
            // callable, and binding its pointer-taking export symbol as a
            // `const` would declare a callable whose type no caller could use.
            if dependency_bridge_method_takes_receiver(method) {
                continue;
            }
            let type_import_path = struct_method_import_path(&module_import_path, &type_name);
            for local_name in
                dependency_import_local_names(consumer, &type_import_path, &method_name, false)
            {
                let Some(local_alias) = render_imported_dependency_associated_function_local_alias(
                    &module_import_path,
                    &type_name,
                    method,
                    contents,
                    &local_name,
                ) else {
                    continue;
                };
                forwarders.push(type_renames.apply(&module_import_path, &local_alias));
            }
        }
    }
}

/// Renders the module-level forwarders a bare-name import of a generic
/// dependency type's associated function needs.
///
/// `use dep.Box2.make as make` binds the local name `make` to a dependency
/// symbol. For a non-generic member the non-generic branch below binds that
/// name as a `const` alias of the exported symbol; a generic member has no
/// single instantiation to alias, so the bridge declares a generic free
/// function instead, whose body forwards to the mirrored associated function.
///
/// Only methods the mirror actually rendered are forwarded: a method it skipped
/// has no member in the consumer to call, so a forwarder would not resolve.
fn collect_bare_associated_function_forwarders(
    consumer: &Module,
    module: &Module,
    contents: &str,
    module_import_path: &[String],
    type_name: &str,
    declared_name: &str,
    generic_names: &[String],
    mirror: &RenderedGenericMethodMirror,
    forwarders: &mut Vec<String>,
    type_renames: &DependencyTypeRenames,
    excluded_traits: &BTreeSet<String>,
) {
    let type_import_path = struct_method_import_path(module_import_path, type_name);
    for (method_name, method) in dependency_public_struct_method_bridge_candidates_excluding_traits(
        module,
        type_name,
        excluded_traits,
    ) {
        if !mirror.mirrored_methods.contains(&method_name) {
            continue;
        }
        for local_name in
            dependency_import_local_names(consumer, &type_import_path, &method_name, false)
        {
            if consumer_declares_root_name(consumer, &local_name) {
                continue;
            }
            let Some(forwarder) = render_dependency_generic_associated_function_forwarder(
                contents,
                declared_name,
                generic_names,
                method,
                &local_name,
            ) else {
                continue;
            };
            let forwarder = type_renames.apply(module_import_path, &forwarder);
            if !forwarders.contains(&forwarder) {
                forwarders.push(forwarder);
            }
        }
    }
}

/// Whether the consumer's own module already declares `name` as a top-level item.
///
/// A bridged bare-name forwarder is a module item, so a name the consumer spells
/// itself keeps the consumer's declaration; declaring it again would be a
/// duplicate item.
fn consumer_declares_root_name(consumer: &Module, name: &str) -> bool {
    consumer.items.iter().any(|item| match &item.kind {
        ItemKind::Function(function) => function.name == name,
        ItemKind::Const(global) | ItemKind::Static(global) => global.name == name,
        ItemKind::Struct(decl) => decl.name == name,
        ItemKind::Enum(decl) => decl.name == name,
        ItemKind::Trait(decl) => decl.name == name,
        ItemKind::TypeAlias(alias) => alias.name == name,
        ItemKind::Impl(_) | ItemKind::Extend(_) | ItemKind::ExternBlock(_) => false,
    })
}
/// The import path a consumer spells one struct member with: the module path,
/// then the struct name, then the member name.
fn struct_method_import_path(module_import_path: &[String], struct_name: &str) -> Vec<String> {
    let mut path = module_import_path.to_vec();
    path.push(struct_name.to_owned());
    path
}

#[cfg(test)]
#[path = "dependency_bridge_public_method_forwarders_tests.rs"]
mod tests;
