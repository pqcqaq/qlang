use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use ql_ast::{
    FunctionDecl, ItemKind, Module, TypeExpr, TypeExprKind, VariantFields, Visibility,
};
use ql_parser::parse_source;
use ql_project::{
    BuildTargetKind, WorkspaceBuildTargets, default_interface_path, load_interface_artifact,
    load_reference_manifests, package_name,
};

use crate::build_plan::{
    PrepareProjectTargetBuildError, report_project_build_dependency_error,
    target_prep_dependency_manifest_failure,
};
use crate::cli_utils::normalize_path;
use crate::dependency_bridge_generic_specialization_errors::{
    DependencyGenericSpecializationModuleLoadError,
    dependency_generic_specialization_module_load_error_to_target_prep_error,
    report_dependency_generic_specialization_module_load_error,
};
use crate::dependency_bridge_reporting::{
    report_package_under_test_source_parse_failure, report_package_under_test_source_read_failure,
};
use crate::dependency_bridge_imports::{
    ImportedDependencyExterns, collect_imported_dependency_externs, dependency_extern_is_imported,
};
use crate::dependency_bridge_public_types::{
    DependencyPublicTypeBridgeCandidate, DependencyPublicTypeDecl,
    collect_dependency_imported_type_expr_dependencies,
    collect_dependency_public_function_type_dependencies, dependency_module_imported_type_owners,
    dependency_public_type_bridge_candidates,
};
use crate::dependency_generic_bridge;
use crate::package_sibling_merge::render_package_sibling_source_merge;

pub(crate) struct PackageBridgeModule {
    pub(crate) source: String,
    pub(crate) module: Module,
}

pub(crate) struct DependencyGenericSpecializationSourceModule {
    pub(crate) module_import_path: Vec<String>,
    pub(crate) source: String,
    pub(crate) module: Module,
}

pub(crate) fn dependency_generic_specialization_module_refs(
    modules: &[DependencyGenericSpecializationSourceModule],
) -> Vec<dependency_generic_bridge::SpecializationModule<'_>> {
    modules
        .iter()
        .map(|module| dependency_generic_bridge::SpecializationModule {
            module_import_path: &module.module_import_path,
            contents: &module.source,
            module: &module.module,
        })
        .collect()
}

pub(crate) fn dependency_interface_module_import_paths(
    dependency_package: &str,
    modules: &[ql_project::InterfaceModule],
) -> std::collections::BTreeSet<Vec<String>> {
    modules
        .iter()
        .map(|module| dependency_interface_module_import_path(dependency_package, &module.syntax))
        .collect()
}

pub(crate) fn dependency_interface_module_import_path(
    dependency_package: &str,
    module: &Module,
) -> Vec<String> {
    module
        .package
        .as_ref()
        .map(|package| package.path.segments.clone())
        .unwrap_or_else(|| dependency_package.split('.').map(str::to_owned).collect())
}

pub(crate) fn dependency_module_source_path(
    dependency_manifest_path: &Path,
    source_path: &str,
) -> PathBuf {
    dependency_manifest_path
        .parent()
        .unwrap_or(Path::new("."))
        .join(source_path)
}

pub(crate) fn package_under_test_bridge_modules(
    command_label: &str,
    member: &WorkspaceBuildTargets,
    report_failure: bool,
) -> Result<Vec<PackageBridgeModule>, u8> {
    let mut modules = Vec::new();
    for target in &member.targets {
        if target.kind != BuildTargetKind::Library {
            continue;
        }
        let source = fs::read_to_string(&target.path).map_err(|error| {
            if report_failure {
                report_package_under_test_source_read_failure(command_label, &target.path, error);
            }
            1
        })?;
        if let Some(module) =
            sibling_merged_bridge_module(&member.member_manifest_path, &target.path, &source)
        {
            modules.push(module);
            continue;
        }
        let module = parse_source(&source).map_err(|_| {
            if report_failure {
                report_package_under_test_source_parse_failure(command_label, &target.path);
            }
            1
        })?;
        modules.push(PackageBridgeModule { source, module });
    }
    Ok(modules)
}

/// Parses a library target as the sibling-merged unit the build path compiles.
///
/// The package-under-test bridge mirrors declarations of the package's `src/`
/// library, so it must parse the same unit shape a `ql build` target sees: the
/// package's own sibling modules inlined. A declaration living in a sibling
/// module is otherwise absent from the mirror, and an imported sibling type
/// (an enum or struct declared next to the facade) has no declaration to
/// resolve against in the test unit.
///
/// Returns `None` when the target does not merge (a non-library layout, a
/// package without sibling modules, or a merge error); the caller then falls
/// back to the plain target source, which is the behavior before this bridge
/// learned about sibling modules.
fn sibling_merged_bridge_module(
    manifest_path: &Path,
    target_path: &Path,
    source: &str,
) -> Option<PackageBridgeModule> {
    let merged = render_package_sibling_source_merge(manifest_path, target_path, source)
        .ok()
        .flatten()?;
    let module = parse_source(&merged).ok()?;
    Some(PackageBridgeModule {
        source: merged,
        module,
    })
}

/// Collects the dependency type requirements the package-under-test bridge
/// needs beyond the ones it derives from the test source.
///
/// The bridge copies declarations of the package's own types into the test
/// unit. A copied declaration's fields may name a type imported from a direct
/// dependency (`Vec` from `std.array`, for example); the bridge's own
/// requirement walk only sees types named in bridged signatures, so those field
/// types arrive undeclared. This walks the declarations the bridge can copy
/// (the types reachable from the test's imports and bridged functions) down to
/// their imported field-type leaves, and returns the dependency module path /
/// type name requirements the direct dependency bridge must satisfy.
///
/// The result is keyed the same way the direct dependency bridge keys its
/// declaration requirements: owner module path (the path the dependency's `use`
/// names) to type names, so the caller can hand it over unchanged.
pub(crate) fn package_under_test_imported_type_requirements(
    command_label: &str,
    member: &WorkspaceBuildTargets,
    root_source: &str,
    report_failure: bool,
) -> Result<BTreeMap<Vec<String>, BTreeSet<String>>, u8> {
    let bridge_modules = package_under_test_bridge_modules(command_label, member, report_failure)?;
    let Ok(root_module) = parse_source(root_source) else {
        return Ok(BTreeMap::new());
    };
    let module_paths = bridge_modules
        .iter()
        .map(|bridge| {
            dependency_interface_module_import_path(&member.package_name, &bridge.module)
        })
        .collect();
    let imported_externs = collect_imported_dependency_externs(&root_module, &module_paths);
    let mut requirements = BTreeMap::new();
    for bridge in &bridge_modules {
        let module_path =
            dependency_interface_module_import_path(&member.package_name, &bridge.module);
        let candidates = dependency_public_type_bridge_candidates(&bridge.module);
        let imported_type_owners = dependency_module_imported_type_owners(&bridge.module);
        let mut roots = BTreeSet::new();
        for name in candidates.keys() {
            if dependency_extern_is_imported(&imported_externs, &module_path, name) {
                roots.insert(name.clone());
            }
        }
        for item in &bridge.module.items {
            match &item.kind {
                ItemKind::Function(function) => collect_bridged_function_declaration_roots(
                    function,
                    &module_path,
                    &imported_externs,
                    &candidates,
                    &mut roots,
                ),
                ItemKind::Impl(impl_block) => {
                    for method in &impl_block.methods {
                        collect_bridged_function_declaration_roots(
                            method,
                            &module_path,
                            &imported_externs,
                            &candidates,
                            &mut roots,
                        );
                    }
                }
                _ => {}
            }
        }
        for root in roots {
            collect_candidate_declaration_type_requirements(
                &root,
                &candidates,
                &imported_type_owners,
                &module_path,
                &mut requirements,
            );
        }
    }
    Ok(requirements)
}

/// Adds the declaration types of a bridged function signature as roots.
fn collect_bridged_function_declaration_roots(
    function: &FunctionDecl,
    module_path: &[String],
    imported_externs: &ImportedDependencyExterns,
    candidates: &BTreeMap<String, DependencyPublicTypeBridgeCandidate<'_>>,
    roots: &mut BTreeSet<String>,
) {
    if function.visibility != Visibility::Public
        || !dependency_extern_is_imported(imported_externs, module_path, &function.name)
    {
        return;
    }
    roots.extend(collect_dependency_public_function_type_dependencies(
        function, candidates,
    ));
}

/// Walks the declared type graph from `root` and records imported field types.
///
/// A leaf whose `use` path still points into the package under test itself is
/// recorded under the package's own module path (the merged sibling unit is one
/// package), so the copied declaration pulls its own type along from the same
/// package mirror instead of naming a module path no dependency has.
fn collect_candidate_declaration_type_requirements(
    root: &str,
    candidates: &BTreeMap<String, DependencyPublicTypeBridgeCandidate<'_>>,
    imported_type_owners: &BTreeMap<String, Vec<String>>,
    module_path: &[String],
    requirements: &mut BTreeMap<Vec<String>, BTreeSet<String>>,
) {
    let mut pending = vec![root.to_owned()];
    let mut visited = BTreeSet::new();
    while let Some(name) = pending.pop() {
        if !visited.insert(name.clone()) {
            continue;
        }
        let Some(candidate) = candidates.get(&name) else {
            continue;
        };
        for ty in candidate_declaration_type_exprs(candidate.decl) {
            let mut discovered = BTreeMap::new();
            collect_dependency_imported_type_expr_dependencies(
                ty,
                imported_type_owners,
                &mut discovered,
            );
            for (owner_path, names) in discovered {
                let owner_path = if owner_path.starts_with(module_path) {
                    module_path.to_vec()
                } else {
                    owner_path
                };
                requirements
                    .entry(owner_path)
                    .or_default()
                    .extend(names);
            }
            collect_declared_candidate_type_names(ty, candidates, &mut pending);
        }
    }
}

/// Returns the type expressions a copied declaration mentions.
fn candidate_declaration_type_exprs(decl: DependencyPublicTypeDecl<'_>) -> Vec<&TypeExpr> {
    match decl {
        DependencyPublicTypeDecl::Struct(structure) => {
            structure.fields.iter().map(|field| &field.ty).collect()
        }
        DependencyPublicTypeDecl::Enum(enumeration) => {
            let mut exprs = Vec::new();
            for variant in &enumeration.variants {
                match &variant.fields {
                    VariantFields::Unit => {}
                    VariantFields::Tuple(types) => exprs.extend(types.iter()),
                    VariantFields::Struct(fields) => {
                        exprs.extend(fields.iter().map(|field| &field.ty));
                    }
                }
            }
            exprs
        }
        DependencyPublicTypeDecl::TypeAlias(alias) => vec![&alias.ty],
    }
}

/// Collects nested type expressions that name another bridge candidate.
fn collect_declared_candidate_type_names(
    ty: &TypeExpr,
    candidates: &BTreeMap<String, DependencyPublicTypeBridgeCandidate<'_>>,
    names: &mut Vec<String>,
) {
    match &ty.kind {
        TypeExprKind::Pointer { inner, .. } => {
            collect_declared_candidate_type_names(inner, candidates, names);
        }
        TypeExprKind::Array { element, .. } => {
            collect_declared_candidate_type_names(element, candidates, names);
        }
        TypeExprKind::Named { path, args } => {
            if let [name] = path.segments.as_slice()
                && candidates.contains_key(name)
            {
                names.push(name.clone());
            }
            for arg in args {
                collect_declared_candidate_type_names(arg, candidates, names);
            }
        }
        TypeExprKind::Tuple(items) => {
            for item in items {
                collect_declared_candidate_type_names(item, candidates, names);
            }
        }
        TypeExprKind::Callable { params, ret } => {
            for param in params {
                collect_declared_candidate_type_names(param, candidates, names);
            }
            collect_declared_candidate_type_names(ret, candidates, names);
        }
    }
}

pub(crate) fn dependency_generic_specialization_modules(
    command_label: &str,
    owner_manifest: &ql_project::ProjectManifest,
    report_failure: bool,
) -> Result<Vec<DependencyGenericSpecializationSourceModule>, u8> {
    let dependencies = load_reference_manifests(owner_manifest).map_err(|error| {
        if report_failure {
            report_project_build_dependency_error(
                command_label,
                Some(&owner_manifest.manifest_path),
                &error,
            );
        }
        1
    })?;
    load_dependency_generic_specialization_modules_from_dependencies(&dependencies).map_err(
        |error| {
            if report_failure {
                report_dependency_generic_specialization_module_load_error(
                    command_label,
                    owner_manifest,
                    &error,
                );
            }
            1
        },
    )
}

/// Loads the bridge modules of every package the consumer *transitively*
/// references, nearest first, without the ones it references directly.
///
/// A dependency may spell a name as a bare call it imported from one of its own
/// dependencies (`use std.string.join as base_join`), and a generic body
/// copied into the consumer calls it under exactly that bare name. The defining
/// package is then one edge further out than the consumer's direct references,
/// so the bridge has to know its source to bind the name to the defining
/// package's own export instead of leaving the copied body unresolved.
///
/// Direct references are filtered out by manifest path because they are already
/// loaded by [`dependency_generic_specialization_modules`]: the closure walks
/// nearest-first and would otherwise report each of them twice. The closure's
/// own walk de-duplicates a cycle, so a package that references its dependent
/// cannot grow the list without bound.
pub(crate) fn dependency_reference_closure_generic_specialization_modules<E>(
    owner_manifest: &ql_project::ProjectManifest,
    direct_dependencies: &[ql_project::ProjectManifest],
    map_manifest_error: impl FnOnce(ql_project::ProjectError) -> E,
    map_module_error: impl FnOnce(DependencyGenericSpecializationModuleLoadError) -> E,
) -> Result<Vec<DependencyGenericSpecializationSourceModule>, E> {
    let direct_paths = direct_dependencies
        .iter()
        .map(|dependency| normalize_path(&dependency.manifest_path))
        .collect::<std::collections::BTreeSet<_>>();
    let closure = crate::project_reference_closure::load_reference_manifest_closure(owner_manifest)
        .map_err(map_manifest_error)?;
    let transitive = closure
        .into_iter()
        .filter(|dependency| !direct_paths.contains(&normalize_path(&dependency.manifest_path)))
        .collect::<Vec<_>>();
    if transitive.is_empty() {
        return Ok(Vec::new());
    }
    load_dependency_generic_specialization_modules_from_dependencies(&transitive)
        .map_err(map_module_error)
}

pub(crate) fn dependency_generic_specialization_modules_quiet(
    owner_manifest: &ql_project::ProjectManifest,
) -> Result<Vec<DependencyGenericSpecializationSourceModule>, PrepareProjectTargetBuildError> {
    let dependencies = load_reference_manifests(owner_manifest)
        .map_err(|error| target_prep_dependency_manifest_failure(None, &error))?;
    load_dependency_generic_specialization_modules_from_dependencies(&dependencies)
        .map_err(dependency_generic_specialization_module_load_error_to_target_prep_error)
}

fn load_dependency_generic_specialization_modules_from_dependencies(
    dependencies: &[ql_project::ProjectManifest],
) -> Result<
    Vec<DependencyGenericSpecializationSourceModule>,
    DependencyGenericSpecializationModuleLoadError,
> {
    let mut modules = Vec::new();
    for dependency in dependencies {
        let dependency_package = package_name(dependency)
            .map(str::to_owned)
            .map_err(|error| {
                DependencyGenericSpecializationModuleLoadError::DependencyManifest {
                    manifest_path: dependency.manifest_path.clone(),
                    error,
                }
            })?;
        let interface_path = default_interface_path(dependency).map_err(|error| {
            DependencyGenericSpecializationModuleLoadError::DependencyManifest {
                manifest_path: dependency.manifest_path.clone(),
                error,
            }
        })?;
        let artifact = load_interface_artifact(&interface_path).map_err(|error| {
            DependencyGenericSpecializationModuleLoadError::DependencyInterface {
                dependency_manifest_path: dependency.manifest_path.clone(),
                dependency_package: dependency_package.clone(),
                interface_path: interface_path.clone(),
                detail: error.to_string(),
            }
        })?;
        for module in &artifact.modules {
            let dependency_source_path =
                dependency_module_source_path(&dependency.manifest_path, &module.source_path);
            let source = fs::read_to_string(&dependency_source_path).map_err(|error| {
                DependencyGenericSpecializationModuleLoadError::DependencySourceRead {
                    dependency_manifest_path: dependency.manifest_path.clone(),
                    dependency_package: dependency_package.clone(),
                    source_path: dependency_source_path.clone(),
                    detail: error.to_string(),
                }
            })?;
            let parsed = parse_source(&source).map_err(|_| {
                DependencyGenericSpecializationModuleLoadError::DependencySourceParse {
                    dependency_manifest_path: dependency.manifest_path.clone(),
                    dependency_package: dependency_package.clone(),
                    source_path: dependency_source_path.clone(),
                }
            })?;
            let module_import_path =
                dependency_interface_module_import_path(&dependency_package, &parsed);
            modules.push(DependencyGenericSpecializationSourceModule {
                module_import_path,
                source,
                module: parsed,
            });
        }
    }
    Ok(modules)
}
