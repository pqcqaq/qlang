//! Carries a dependency's `extend <builtin> { pub fn ... }` methods to consumers.
//!
//! A builtin receiver type (`String`, `Int`, ...) is shared by every package,
//! so a method a dependency attaches to it has no nominal item the consumer could
//! import and call: `extend String` in the dependency's own package makes
//! `text.size()` work there, and the consumer used to see no member at all. The
//! consumer's method lookup scans every `extend` block in *its* module, so the
//! bridge splices `extend String { pub fn size(self) -> Int { return
//! __ql_bridge_method_<module>_String_size(self) } }` into the consumer and the
//! exporting package emits that symbol from its own `extend` block.
//!
//! Only the builtin types the consumer imports are forwarded (`use
//! <package>.String` or `use <package>.String.size`), which keeps one consumer
//! from silently gaining methods it never asked for. Two packages extending the
//! same builtin with the same method name cannot both be forwarded -- the
//! consumer has one flat namespace of methods -- so that is reported as a conflict
//! instead of letting the first package win.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use ql_ast::{FunctionDecl, ItemKind, Module};
use ql_parser::parse_source;
use ql_project::{
    default_interface_path, load_interface_artifact, load_project_manifest,
    load_reference_manifests, package_name,
};

use crate::build_plan::{
    PrepareProjectTargetBuildError, PrepareProjectTargetBuildFailureKind,
    report_project_build_dependency_error, target_prep_dependency_interface_failure,
    target_prep_dependency_manifest_failure, target_prep_dependency_source_parse_failure,
    target_prep_dependency_source_read_failure,
};
use crate::dependency_bridge_builtin_types::{
    builtin_type_name, dependency_bridge_builtin_type_name,
};
use crate::dependency_bridge_imports::collect_top_level_definition_names;
use crate::dependency_bridge_modules::dependency_interface_module_import_path;
use crate::dependency_bridge_names::{
    DependencyExternOwner, dependency_bridge_method_takes_receiver,
    record_dependency_extern_declaration, render_imported_dependency_builtin_method_forwarder,
    render_imported_dependency_builtin_method_value_forwarder,
};
use crate::dependency_bridge_public_type_renames::DependencyTypeRenames;
use crate::dependency_bridge_public_types::{
    DependencyPublicTypeBridgeCandidate,
    collect_dependency_public_function_imported_type_dependencies,
    collect_dependency_public_function_type_dependencies, dependency_module_imported_type_owners,
    dependency_public_type_bridge_candidates,
};
use crate::dependency_bridge_reporting::{
    report_dependency_interface_load_failure, report_dependency_source_parse_failure,
    report_dependency_source_read_failure, report_direct_dependency_symbol_conflict,
};
use crate::dependency_bridge_source_modules::collect_dependency_source_modules;
use crate::dependency_generic_bridge::dependency_imported_bare_local_names;
use crate::project_manifest_paths::reference_manifest_path;

/// What went wrong while forwarding a dependency's builtin `extend` methods.
#[derive(Debug)]
pub(crate) enum DependencyPublicExtendMethodBridgeError {
    DependencyConflict {
        symbol: String,
        owner: DependencyExternOwner,
    },
}

pub(crate) fn report_direct_dependency_extend_method_bridge_error(
    command_label: &str,
    dependency_package: &str,
    error: DependencyPublicExtendMethodBridgeError,
) {
    match error {
        DependencyPublicExtendMethodBridgeError::DependencyConflict { symbol, owner } => {
            report_direct_dependency_symbol_conflict(
                command_label,
                "extend method",
                &symbol,
                &owner.package_name,
                dependency_package,
                "keep direct dependency extend method names unique across packages that both extend the same builtin type",
            );
        }
    }
}

pub(crate) fn dependency_extend_method_bridge_target_prep_error(
    error: DependencyPublicExtendMethodBridgeError,
    dependency_package: &str,
    dependency_manifest_path: &Path,
) -> PrepareProjectTargetBuildError {
    let failure_kind = match error {
        DependencyPublicExtendMethodBridgeError::DependencyConflict { symbol, owner } => {
            PrepareProjectTargetBuildFailureKind::DependencyExtendMethodConflict {
                symbol,
                first_package: owner.package_name,
                first_manifest_path: owner.manifest_path,
                conflicting_package: dependency_package.to_owned(),
                conflicting_manifest_path: dependency_manifest_path.to_path_buf(),
            }
        }
    };
    PrepareProjectTargetBuildError {
        failure_kind: Box::new(failure_kind),
    }
}

/// Renders the builtin `extend` forwarders one dependency module needs.
///
/// `symbol` is spelled `<builtin>.<method>` rather than the bridge symbol name
/// because that spelling is what the consumer writes and what two packages can
/// collide on: the bridge symbol itself already carries the exporting module path.
///
/// A copied signature is the declaring package's own source text, so a type the
/// dependency imported (`Result` from `std.result`) or declared itself
/// (`CapacityError`) is not nameable where the consumer splices the block. Both
/// are recorded in `required_types_by_module_path` -- keyed, exactly as the
/// public-function pass keys them, by the module import path that has to supply
/// the declaration -- so the type-declaration pass copies them in.
#[allow(clippy::too_many_arguments)]
pub(crate) fn collect_dependency_module_builtin_method_forwarders(
    dependency_package: &str,
    dependency_manifest_path: &Path,
    module: &Module,
    contents: &str,
    imported_builtin_methods: Option<&BTreeMap<String, Option<BTreeSet<String>>>>,
    consumer_module: Option<&Module>,
    required_types_by_module_path: &mut BTreeMap<Vec<String>, BTreeSet<String>>,
    owners_by_symbol: &mut BTreeMap<String, DependencyExternOwner>,
    declarations: &mut Vec<String>,
    type_renames: &DependencyTypeRenames,
) -> Result<(), DependencyPublicExtendMethodBridgeError> {
    let module_import_path = dependency_interface_module_import_path(dependency_package, module);
    let consumer_root_names = consumer_module.map(collect_top_level_definition_names);
    let type_candidates = dependency_public_type_bridge_candidates(module);
    let imported_type_owners = dependency_module_imported_type_owners(module);

    for item in &module.items {
        let ItemKind::Extend(extend_block) = &item.kind else {
            continue;
        };
        let Some(builtin_name) = dependency_bridge_builtin_type_name(&extend_block.target) else {
            continue;
        };
        // A receiver-bearing method is imported through the builtin type it is a
        // member of (`use <package>.Int` / `use <package>.Int.twice`). An
        // associated function has no receiver, so there is no member spelling of
        // it to import: the consumer names it as a plain function of the module
        // (`use <package>.answer as answer`) and calls `answer()`. That
        // spelling is not one the builtin-typed map records, so it is
        // collected here.
        let module_imported = consumer_module
            .map(|consumer| module_imported_associated_names(consumer, &module_import_path))
            .unwrap_or_default();
        // `None` here means the caller forwards every member of the block (the
        // package-under-test path and the unit tests do that); `Some` is the
        // consumer's own import map.
        let imported_through_type = match imported_builtin_methods {
            None => Some(None),
            Some(imports) => match imports.get(builtin_name) {
                None => None,
                Some(methods) => Some(methods.as_ref()),
            },
        };

        for method in &extend_block.methods {
            let takes_receiver = dependency_bridge_method_takes_receiver(method);
            // A receiver-less member is only bridged when the consumer imports
            // it by its own name: `use <package>.Int` imports the type, which
            // imports its methods, not the associated functions of the module.
            let imported = if takes_receiver {
                match imported_through_type {
                    None => false,
                    Some(None) => true,
                    Some(Some(methods)) => methods.contains(&method.name),
                }
            } else {
                imported_builtin_methods.is_none() || module_imported.contains(&method.name)
            };
            if !imported {
                continue;
            }
            let Some(forwarder) = render_imported_dependency_builtin_method_forwarder(
                &module_import_path,
                builtin_name,
                method,
                contents,
            ) else {
                continue;
            };
            record_builtin_method_required_types(
                method,
                &module_import_path,
                &type_candidates,
                &imported_type_owners,
                required_types_by_module_path,
            );
            let symbol = format!("{builtin_name}.{}", method.name);
            if owners_by_symbol
                .get(&symbol)
                .is_some_and(|owner| owner.package_name == dependency_package)
            {
                continue;
            }
            record_dependency_extern_declaration(
                dependency_package,
                dependency_manifest_path,
                &symbol,
                type_renames.apply(&module_import_path, forwarder.trim()),
                owners_by_symbol,
                declarations,
            )
            .map_err(|(symbol, owner)| {
                DependencyPublicExtendMethodBridgeError::DependencyConflict { symbol, owner }
            })?;

            let Some(consumer_root_names) = &consumer_root_names else {
                continue;
            };
            let Some(consumer_module) = consumer_module else {
                continue;
            };
            // The local-name spelling of an associated function is the module's
            // own (`use <package>.answer`), not the builtin type's
            // (`use <package>.Int.twice`), so it is looked up against the
            // import path the consumer actually writes.
            let value_import_path = if takes_receiver {
                builtin_method_import_path(&module_import_path, builtin_name)
            } else {
                module_import_path.clone()
            };
            for local_name in dependency_imported_bare_local_names(
                consumer_module,
                &value_import_path,
                &method.name,
            ) {
                // The consumer's own top-level definition of that name is what
                // the consumer's bare use already resolves to, so the bridge
                // must not declare a second definition of it.
                if consumer_root_names.contains(&local_name) {
                    continue;
                }
                let Some(value_forwarder) =
                    render_imported_dependency_builtin_method_value_forwarder(
                        &module_import_path,
                        builtin_name,
                        &local_name,
                        method,
                        contents,
                    )
                else {
                    continue;
                };
                if owners_by_symbol
                    .get(&local_name)
                    .is_some_and(|owner| owner.package_name == dependency_package)
                {
                    continue;
                }
                record_dependency_extern_declaration(
                    dependency_package,
                    dependency_manifest_path,
                    &local_name,
                    type_renames.apply(&module_import_path, value_forwarder.trim()),
                    owners_by_symbol,
                    declarations,
                )
                .map_err(|(symbol, owner)| {
                    DependencyPublicExtendMethodBridgeError::DependencyConflict { symbol, owner }
                })?;
            }
        }
    }

    Ok(())
}

/// The receiver-less `extend` members of one module the consumer imports by
/// their own name (`use <package>.answer as answer`).
///
/// The type-named spellings (`use <package>.Int.twice`,
/// `use <package>.Int.{twice}`) are the builtin-typed import map's business;
/// only a bare `<package>.<name>` names an associated function's own symbol.
fn module_imported_associated_names(
    consumer_module: &Module,
    module_import_path: &[String],
) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for use_decl in &consumer_module.uses {
        let Some(rest) = use_decl.prefix.segments.strip_prefix(module_import_path) else {
            continue;
        };
        let [name] = rest else {
            continue;
        };
        if builtin_type_name(name).is_none() {
            names.insert(name.clone());
        }
    }
    names
}

/// Records the type names the consumer must be able to name because one copied
/// `extend` signature spells them.
///
/// The declaration pass is what turns these entries into copied
/// `pub struct`/`pub enum` declarations, so an entry keyed by the importing
/// module's import path (or by this module's own) makes the copied
/// signature resolvable exactly where it is spliced into the consumer.
fn record_builtin_method_required_types<'a>(
    method: &FunctionDecl,
    module_import_path: &[String],
    type_candidates: &BTreeMap<String, DependencyPublicTypeBridgeCandidate<'a>>,
    imported_type_owners: &BTreeMap<String, Vec<String>>,
    required_types_by_module_path: &mut BTreeMap<Vec<String>, BTreeSet<String>>,
) {
    let declared = collect_dependency_public_function_type_dependencies(method, type_candidates);
    if !declared.is_empty() {
        required_types_by_module_path
            .entry(module_import_path.to_vec())
            .or_default()
            .extend(declared);
    }
    let imported =
        collect_dependency_public_function_imported_type_dependencies(method, imported_type_owners);
    for (owner_path, names) in imported {
        required_types_by_module_path
            .entry(owner_path)
            .or_default()
            .extend(names);
    }
}

/// The import path a consumer spells one `extend` method of a builtin type
/// with: the module path, then the builtin type, then the method name.
fn builtin_method_import_path(module_import_path: &[String], builtin_name: &str) -> Vec<String> {
    let mut path = module_import_path.to_vec();
    path.push(builtin_name.to_owned());
    path
}

pub(crate) fn render_direct_dependency_extend_method_forwarders(
    command_label: &str,
    manifest_path: &Path,
    source: &str,
    type_renames: &DependencyTypeRenames,
    report_failure: bool,
) -> Result<RenderedDependencyExtendMethodForwarders, u8> {
    let consumer_module = parse_consumer_module(source);
    let manifest = load_project_manifest(manifest_path).map_err(|error| {
        if report_failure {
            report_project_build_dependency_error(command_label, None, &error);
        }
        1
    })?;
    let direct_dependencies = load_reference_manifests(&manifest).map_err(|error| {
        if report_failure {
            report_project_build_dependency_error(command_label, Some(manifest_path), &error);
        }
        1
    })?;

    let mut declarations = Vec::new();
    let mut owners_by_symbol = BTreeMap::<String, DependencyExternOwner>::new();
    let mut required_types_by_module_path = BTreeMap::<Vec<String>, BTreeSet<String>>::new();

    for dependency in direct_dependencies {
        let dependency_package = match package_name(&dependency) {
            Ok(name) => name.to_owned(),
            Err(error) => {
                if report_failure {
                    report_project_build_dependency_error(
                        command_label,
                        Some(manifest_path),
                        &error,
                    );
                }
                return Err(1);
            }
        };
        let interface_path = default_interface_path(&dependency).map_err(|error| {
            if report_failure {
                report_project_build_dependency_error(command_label, Some(manifest_path), &error);
            }
            1
        })?;
        let artifact = load_interface_artifact(&interface_path).map_err(|error| {
            if report_failure {
                report_dependency_interface_load_failure(
                    command_label,
                    manifest_path,
                    "dependency builtin extend method bridges",
                    &interface_path,
                    error,
                );
            }
            1
        })?;

        collect_dependency_source_modules(
            &dependency.manifest_path,
            &artifact.modules,
            |dependency_source_path| {
                fs::read_to_string(dependency_source_path).map_err(|error| {
                    if report_failure {
                        report_dependency_source_read_failure(
                            command_label,
                            manifest_path,
                            "dependency builtin extend method bridges",
                            dependency_source_path,
                            error,
                        );
                    }
                    1
                })
            },
            |dependency_source_path, dependency_source| {
                parse_source(dependency_source).map_err(|_| {
                    if report_failure {
                        report_dependency_source_parse_failure(
                            command_label,
                            &dependency_package,
                            dependency_source_path,
                            "builtin extend method bridges",
                        );
                    }
                    1
                })
            },
            |source_module, dependency_source| {
                let imported_builtin_methods = collect_module_imported_builtin_methods(
                    &consumer_module,
                    &dependency_package,
                    source_module,
                );
                collect_dependency_module_builtin_method_forwarders(
                    &dependency_package,
                    &dependency.manifest_path,
                    source_module,
                    dependency_source,
                    Some(&imported_builtin_methods),
                    Some(&consumer_module),
                    &mut required_types_by_module_path,
                    &mut owners_by_symbol,
                    &mut declarations,
                    type_renames,
                )
                .map_err(|error| {
                    if report_failure {
                        report_direct_dependency_extend_method_bridge_error(
                            command_label,
                            &dependency_package,
                            error,
                        );
                    }
                    1
                })
            },
        )?;
    }

    Ok(RenderedDependencyExtendMethodForwarders {
        forwarders: declarations.join("\n\n"),
        required_types_by_module_path,
    })
}

/// The quiet twin of [`render_direct_dependency_extend_method_forwarders`].
///
/// It returns the error instead of reporting it, so `ql build` can decide
/// whether the failure is worth a diagnostic. The large `Err` variant is the
/// bridge's shared one; every renderer in this module returns it unchanged so a
/// caller can pass the same error to the same reporter.
#[allow(clippy::result_large_err)]
pub(crate) fn render_direct_dependency_extend_method_forwarders_quiet(
    manifest_path: &Path,
    source: &str,
    type_renames: &DependencyTypeRenames,
) -> Result<RenderedDependencyExtendMethodForwarders, PrepareProjectTargetBuildError> {
    let consumer_module = parse_consumer_module(source);
    let manifest = load_project_manifest(manifest_path)
        .map_err(|error| target_prep_dependency_manifest_failure(None, &error))?;
    let manifest_dir = manifest.manifest_path.parent().unwrap_or(Path::new("."));
    let direct_dependencies = manifest
        .references
        .packages
        .iter()
        .map(|reference| {
            let reference_manifest_path = reference_manifest_path(&manifest, reference);
            let dependency_manifest = load_project_manifest(&manifest_dir.join(reference))
                .map_err(|error| {
                    target_prep_dependency_manifest_failure(Some(&reference_manifest_path), &error)
                })?;
            Ok::<_, PrepareProjectTargetBuildError>(dependency_manifest)
        })
        .collect::<Result<Vec<_>, _>>()?;

    let mut declarations = Vec::new();
    let mut owners_by_symbol = BTreeMap::<String, DependencyExternOwner>::new();
    let mut required_types_by_module_path = BTreeMap::<Vec<String>, BTreeSet<String>>::new();

    for dependency_manifest in direct_dependencies {
        let dependency_package = package_name(&dependency_manifest)
            .map(str::to_owned)
            .map_err(|error| {
                target_prep_dependency_manifest_failure(
                    Some(&dependency_manifest.manifest_path),
                    &error,
                )
            })?;
        let interface_path = default_interface_path(&dependency_manifest).map_err(|error| {
            target_prep_dependency_manifest_failure(
                Some(&dependency_manifest.manifest_path),
                &error,
            )
        })?;
        let artifact = load_interface_artifact(&interface_path).map_err(|error| {
            target_prep_dependency_interface_failure(
                &dependency_manifest.manifest_path,
                &dependency_package,
                &interface_path,
                error,
            )
        })?;

        collect_dependency_source_modules(
            &dependency_manifest.manifest_path,
            &artifact.modules,
            |dependency_source_path| {
                fs::read_to_string(dependency_source_path).map_err(|error| {
                    target_prep_dependency_source_read_failure(
                        &dependency_manifest.manifest_path,
                        &dependency_package,
                        dependency_source_path,
                        error,
                    )
                })
            },
            |dependency_source_path, dependency_source| {
                parse_source(dependency_source).map_err(|_| {
                    target_prep_dependency_source_parse_failure(
                        &dependency_manifest.manifest_path,
                        &dependency_package,
                        dependency_source_path,
                        "builtin extend method bridges",
                    )
                })
            },
            |source_module, dependency_source| {
                let imported_builtin_methods = collect_module_imported_builtin_methods(
                    &consumer_module,
                    &dependency_package,
                    source_module,
                );
                collect_dependency_module_builtin_method_forwarders(
                    &dependency_package,
                    &dependency_manifest.manifest_path,
                    source_module,
                    dependency_source,
                    Some(&imported_builtin_methods),
                    Some(&consumer_module),
                    &mut required_types_by_module_path,
                    &mut owners_by_symbol,
                    &mut declarations,
                    type_renames,
                )
                .map_err(|error| {
                    dependency_extend_method_bridge_target_prep_error(
                        error,
                        &dependency_package,
                        &dependency_manifest.manifest_path,
                    )
                })
            },
        )?;
    }

    Ok(RenderedDependencyExtendMethodForwarders {
        forwarders: declarations.join("\n\n"),
        required_types_by_module_path,
    })
}

/// Renders the builtin `extend` method forwarders a package's own test module
/// needs for the library modules of that same package.
///
/// `ql test <package>` compiles the package's `tests/` module against the
/// package's own `lib.lib`, so the methods the package attaches to a builtin
/// receiver type stay in `lib.lib` and are not callable across the boundary:
/// the test module's method lookup scans only the `extend` blocks *it* holds.
/// The library does export `__ql_bridge_method_<module>_<builtin>_<method>`
/// for every such method, and the direct-dependency path renders an `extend`
/// block forwarding to exactly that symbol; the package-under-test path has to
/// render the same forwarding `extend` block for its own library modules.
///
/// The filter is the dependency one as well: only the builtin types or methods
/// the test module imports are forwarded, so a bare `use <package>` keeps them
/// out of the test module's namespace.
pub(crate) fn collect_package_under_test_builtin_method_forwarders(
    package_name: &str,
    manifest_path: &Path,
    root_source_module: &ql_ast::Module,
    bridge_modules: &[crate::dependency_bridge_modules::PackageBridgeModule],
    required_types_by_module_path: &mut BTreeMap<Vec<String>, BTreeSet<String>>,
) -> Vec<String> {
    let mut declarations = Vec::new();
    let mut owners_by_symbol = BTreeMap::<String, DependencyExternOwner>::new();
    let type_renames = DependencyTypeRenames::empty();
    for module in bridge_modules {
        let module_import_path =
            dependency_interface_module_import_path(package_name, &module.module);
        let imported_builtin_methods =
            collect_imported_dependency_builtin_methods(root_source_module, &module_import_path);
        // A package's own `extend` blocks cannot collide with themselves: the
        // collector skips a symbol its own package already owns, and there is
        // exactly one owning package here.
        let _ = collect_dependency_module_builtin_method_forwarders(
            package_name,
            manifest_path,
            &module.module,
            &module.source,
            Some(&imported_builtin_methods),
            Some(root_source_module),
            required_types_by_module_path,
            &mut owners_by_symbol,
            &mut declarations,
            &type_renames,
        );
    }
    declarations
}

/// The rendered `extend <builtin>` method forwarders of the direct
/// dependencies, plus the type declarations those copied signatures need.
///
/// The forwarders are the dependency's own `extend` method source text, so a
/// signature naming a type the dependency imported or declared is only
/// resolvable in the consumer once the type-declaration pass has copied that
/// type too -- which is what `required_types_by_module_path` asks for.
pub(crate) struct RenderedDependencyExtendMethodForwarders {
    pub(crate) forwarders: String,
    pub(crate) required_types_by_module_path: BTreeMap<Vec<String>, BTreeSet<String>>,
}

/// The consumer's module, or an empty one.
///
/// The consumer is read only to learn which dependency builtin types it imports;
/// a source that does not parse imports none, and the build reports the parse
/// error on its own pass.
fn parse_consumer_module(source: &str) -> Module {
    parse_source(source).unwrap_or_else(|_| Module {
        package: None,
        uses: Vec::new(),
        items: Vec::new(),
    })
}

/// The builtin imports of one dependency module, seen from the consumer.
///
/// A dependency module's import path is the path the consumer spells, so the same
/// import collection every other bridge pass uses answers "does the consumer
/// import this builtin type", for `use <package>.String`, `use
/// <package>.{String, Int}` and `use <package>.String.size` alike.
fn collect_module_imported_builtin_methods(
    consumer_module: &Module,
    dependency_package: &str,
    dependency_module: &Module,
) -> BTreeMap<String, Option<BTreeSet<String>>> {
    let module_import_path =
        dependency_interface_module_import_path(dependency_package, dependency_module);
    collect_imported_dependency_builtin_methods(consumer_module, &module_import_path)
}

/// The builtin types the consumer imports from one dependency module.
///
/// `None` per builtin means ``every method that builtin's `extend` blocks
/// declare'': `use <package>.String` imports the type, while
/// `use <package>.String.size` imports one method of it and stays specific.
pub(crate) fn collect_imported_dependency_builtin_methods(
    consumer_module: &Module,
    module_import_path: &[String],
) -> BTreeMap<String, Option<BTreeSet<String>>> {
    let mut imported = BTreeMap::<String, Option<BTreeSet<String>>>::new();

    for use_decl in &consumer_module.uses {
        let segments = &use_decl.prefix.segments;
        if let Some(group) = &use_decl.group {
            // A group import spells its items as bare identifiers, so it takes
            // two shapes: `use <module>.{String, Int}` names builtin types
            // and `use <module>.String.{size, trimmed}` names methods of one
            // builtin type, with the type carried by the prefix. Both bind the
            // same thing a single-name import binds, so both are collected here
            // rather than only the type-naming one.
            let group_builtin = match segments.strip_prefix(module_import_path) {
                Some([]) => None,
                Some([builtin_name]) if builtin_type_name(builtin_name).is_some() => {
                    Some(builtin_name.clone())
                }
                _ => continue,
            };
            match group_builtin {
                None => {
                    for item in group {
                        if builtin_type_name(&item.name).is_some() {
                            // Importing the type imports every method of it, so
                            // a method import of the same type cannot narrow
                            // that back down, whichever spelling came first.
                            imported.insert(item.name.clone(), None);
                        }
                    }
                }
                Some(builtin_name) => {
                    let methods = imported
                        .entry(builtin_name)
                        .or_insert_with(|| Some(BTreeSet::new()));
                    if let Some(methods) = methods {
                        for item in group {
                            methods.insert(item.name.clone());
                        }
                    }
                }
            }
            continue;
        }

        let Some(rest) = segments.strip_prefix(module_import_path) else {
            continue;
        };
        let Some(builtin_name) = rest.first() else {
            continue;
        };
        if builtin_type_name(builtin_name).is_none() {
            continue;
        }
        let Some(method_name) = rest.get(1) else {
            // Same rule as the group spelling: importing the type imports every
            // method of it, even when a method of it was imported first.
            imported.insert(builtin_name.clone(), None);
            continue;
        };
        imported
            .entry(builtin_name.clone())
            .and_modify(|methods| {
                // Importing the type imports every method of it, so a method
                // import of the same type cannot narrow that back down.
                if let Some(methods) = methods {
                    methods.insert(method_name.clone());
                }
            })
            .or_insert_with(|| Some(BTreeSet::from([method_name.clone()])));
    }

    imported
}

#[cfg(test)]
#[path = "dependency_bridge_builtin_method_forwarders_tests.rs"]
mod tests;
