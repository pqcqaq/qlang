//! Package-under-test bridge as one [`BridgeInstallSink`] edition.
//!
//! S3 removed the second install sequence: the package-under-test bridge used to
//! own its own `required_types_by_module_path` accumulation and its own section
//! join while the dependency bridge had already moved onto the shared engine in
//! `bridge_system_call`. The two paths render different declarations with
//! different inputs, so they cannot share renderers -- but they can share the
//! *engine*: the pass order, the requirement threading and the join are the same
//! eight-feature pipeline in both cases.
//!
//! This module supplies that pipeline's sink. Its input is the bulk declaration
//! list the bridge was always given:
//!
//! * the package name (the module import path prefix the forwarded symbols
//!   resolve through),
//! * the test unit's parsed root module (it says which of the package's symbols
//!   the test unit imports, and which top-level names are already taken),
//! * the package's parsed mirror modules (the declarations to forward), and
//! * the dependency's generic specialization modules (the real bodies generic
//!   functions are instantiated from).
//!
//! Nothing is collected per declaration any more: the test-unit bridge no longer
//! renders a `const` bridge and a forwarding shell for every function it needs
//! one at a time. The sink renders each section in one pass and hands the whole
//! section to the engine, which joins it in the order
//! [`PACKAGE_UNDER_TEST_DECLARATION_ORDER`] declares.
//!
//! Byte identity with the pre-S3 path is preserved by construction:
//!
//! * the seed the hand-written path merged before its method pass is now
//!   [`BridgeInstallSink::extra_type_requirements`], which the engine merges in
//!   the same position (after the value pass, before the function forwarders'
//!   requirements);
//! * the method pass receives the same accumulated map it always did, and its
//!   discovered requirements are merged back by the engine;
//! * the `extend` pass is handed the installer's map mutably, exactly where the
//!   old sequence recorded the copied signatures' type names into it;
//! * sections are joined with `\n\n` from the same `Vec<String>` shape as before,
//!   and the type rename table is empty (the package's own declarations are not
//!   renamed), so the source rewrite list stays exactly the function pass's.
//!
//! See `docs/plans/2026-12-08-b15-bridge-unify.md`, S3.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ql_ast::Module;

use crate::bridge_system_call::{
    BridgeInstallEdition, BridgeInstallSink, BridgeInstallSite, NameRequirements,
    PACKAGE_UNDER_TEST_DECLARATION_ORDER, SystemCall,
};
use crate::build_source_rewrites::RenderedDependencyBridgeItems;
use crate::dependency_bridge_builtin_method_forwarders::{
    RenderedDependencyExtendMethodForwarders, collect_package_under_test_builtin_method_forwarders,
};
use crate::dependency_bridge_drop_forwarders::collect_package_under_test_drop_forwarders;
use crate::dependency_bridge_imports::{
    ImportedDependencyExterns, collect_imported_dependency_externs,
    collect_top_level_definition_names, dependency_extern_is_imported,
    extend_dependency_bridge_name_requirements,
};
use crate::dependency_bridge_modules::{
    PackageBridgeModule, dependency_interface_module_import_path,
};
use crate::dependency_bridge_names::DependencyExternOwner;
use crate::dependency_bridge_public_function_errors::DependencyPublicFunctionForwarderError;
use crate::dependency_bridge_public_function_forwarders::collect_dependency_module_public_function_forwarders;
use crate::dependency_bridge_public_functions::RenderedDependencyPublicFunctionForwarders;
use crate::dependency_bridge_public_method_forwarders::collect_dependency_module_public_method_forwarders;
use crate::dependency_bridge_public_methods::RenderedDependencyPublicMethodForwarders;
use crate::dependency_bridge_public_type_declaration_collection::collect_dependency_module_public_type_declarations;
use crate::dependency_bridge_public_type_errors::DependencyPublicTypeBridgeError;
use crate::dependency_bridge_public_type_renames::DependencyTypeRenames;
use crate::dependency_bridge_public_types::{
    dependency_public_type_bridge_candidates, owned_public_trait_names,
};
use crate::dependency_bridge_public_values::RenderedDependencyPublicValueDeclarations;
use crate::dependency_bridge_trait_default_methods::RenderedDependencyTraitDefaultMethods;
use crate::dependency_generic_bridge;

/// The bulk input the package-under-test bridge installs from.
///
/// One value carries everything the sink needs, so a renderer no longer takes a
/// distinct `&[PackageBridgeModule]` / `&Module` / `&[SpecializationModule]`
/// argument per declaration kind. `Copy` because it is only borrowed.
#[derive(Clone, Copy)]
pub(crate) struct PackageUnderTestBridgeInputs<'a> {
    /// Package name the mirrored modules belong to; prefixes every module import
    /// path the forwarded declarations resolve through.
    pub(crate) package_name: &'a str,
    /// The test unit's root module, as parsed from its own source.
    pub(crate) root_source_module: &'a Module,
    /// The package's modules as mirrored for the test unit.
    pub(crate) bridge_modules: &'a [PackageBridgeModule],
    /// The dependency's generic modules the specialized bodies are rendered
    /// from.
    pub(crate) specialization_modules: &'a [dependency_generic_bridge::SpecializationModule<'a>],
}

/// Failure of either rendering pass of the package-under-test bridge.
///
/// Mirrors the two error kinds the hand-written collection reported; the caller
/// maps them to the two existing test-unit reports, so the user-facing message
/// does not change.
pub(crate) enum PackageUnderTestBridgeError {
    Function(DependencyPublicFunctionForwarderError),
    Type(DependencyPublicTypeBridgeError),
}

/// Renders every declaration the test unit needs from the package under test.
///
/// This is the package-under-test counterpart of the reporting-edition bridge
/// ([`crate::dependency_bridge_direct::ReportingBridgeSink`]): same engine, a
/// sink whose passes mirror the package's own modules instead of a dependency's
/// interface. S4 起它也是同一安装点的一个 edition：调用方构造
/// [`BridgeInstallSite`]（`PackageUnderTest`，声明顺序 drop 在最后）并安装一次；
/// S5 删掉 reporting/quiet 的转发壳后，reporting 侧同样由 prep 层直接构造 sink
/// 与 site。
/// The engine's `source` parameter is only read by sinks that rewrite the
/// consumer's source text and by the default
/// [`BridgeInstallSink::type_renames`]; this sink does neither -- it was handed
/// the already-parsed root module and overrides the rename table -- so it passes
/// the empty source and never reparses it.
pub(crate) fn install_package_under_test_bridge(
    manifest_path: &Path,
    inputs: PackageUnderTestBridgeInputs<'_>,
) -> Result<RenderedDependencyBridgeItems, PackageUnderTestBridgeError> {
    let sink = PackageUnderTestBridgeSink::new(inputs);
    BridgeInstallSite::new(
        &sink,
        BridgeInstallEdition::PackageUnderTest,
        manifest_path,
        "",
    )
    .install()
}

/// The package-under-test edition of the install engine.
///
/// Holds the inputs and the two read-only views of the test unit the passes
/// share (what it imports, what names it already owns, which traits it declares,
/// so the package's own trait defaults are not forwarded twice).
struct PackageUnderTestBridgeSink<'a> {
    inputs: PackageUnderTestBridgeInputs<'a>,
    imported_externs: ImportedDependencyExterns,
    occupied_root_names: BTreeSet<String>,
    excluded_traits: BTreeSet<String>,
}

impl<'a> PackageUnderTestBridgeSink<'a> {
    fn new(inputs: PackageUnderTestBridgeInputs<'a>) -> Self {
        let module_import_paths = inputs
            .bridge_modules
            .iter()
            .map(|module| {
                dependency_interface_module_import_path(inputs.package_name, &module.module)
            })
            .collect::<BTreeSet<_>>();
        let imported_externs =
            collect_imported_dependency_externs(inputs.root_source_module, &module_import_paths);
        let occupied_root_names = collect_top_level_definition_names(inputs.root_source_module);
        // The package's own traits are already in scope inside its own modules;
        // the test unit only declares the traits it spells itself, so forwarding
        // a default method for one of them would duplicate the symbol.
        let modules = inputs
            .bridge_modules
            .iter()
            .map(|module| module.module.clone())
            .collect::<Vec<_>>();
        let excluded_traits = owned_public_trait_names(&modules);
        Self {
            inputs,
            imported_externs,
            occupied_root_names,
            excluded_traits,
        }
    }

    /// One section = one rendered declaration per `\n\n`-separated group, the
    /// same shape the hand-written path joined.
    fn join(declarations: Vec<String>) -> String {
        declarations.join("\n\n")
    }
}

impl BridgeInstallSink for PackageUnderTestBridgeSink<'_> {
    type Error = PackageUnderTestBridgeError;

    /// The package-under-test unit has no value declarations of its own: the
    /// mirrored modules carry functions and types, not bridged `const`s.
    fn public_value_declarations(
        &self,
        _manifest_path: &Path,
        _source: &str,
    ) -> Result<RenderedDependencyPublicValueDeclarations, Self::Error> {
        Ok(RenderedDependencyPublicValueDeclarations::default())
    }

    /// The type requirements of the package's imported public aggregate types.
    ///
    /// This is the seed the hand-written path merged before its method pass: the
    /// function pass only records the types its signatures mention, and a test
    /// unit that imports a type directly (`use minipkg.Thing as Thing`) and calls
    /// a method on it never names a function, so the import itself has to say
    /// which type needs the method bridge. Generic types are skipped -- they
    /// cannot be bridged as a single declaration.
    fn extra_type_requirements(
        &self,
        _manifest_path: &Path,
        _source: &str,
    ) -> Result<NameRequirements, Self::Error> {
        let mut required_types_by_module_path = NameRequirements::new();
        for module in self.inputs.bridge_modules {
            let module_import_path =
                dependency_interface_module_import_path(self.inputs.package_name, &module.module);
            let required_types = required_types_by_module_path
                .entry(module_import_path.clone())
                .or_default();
            let type_candidates = dependency_public_type_bridge_candidates(&module.module);
            for (type_name, candidate) in &type_candidates {
                if candidate.decl.is_generic() {
                    continue;
                }
                if dependency_extern_is_imported(
                    &self.imported_externs,
                    &module_import_path,
                    type_name,
                ) {
                    required_types.insert(type_name.clone());
                }
            }
        }
        Ok(required_types_by_module_path)
    }

    fn public_function_forwarders(
        &self,
        manifest_path: &Path,
        _source: &str,
        _required_functions_by_module_path: &NameRequirements,
    ) -> Result<RenderedDependencyPublicFunctionForwarders, Self::Error> {
        let mut forwarders = Vec::new();
        let mut required_types_by_module_path = NameRequirements::new();
        let mut function_owners = BTreeMap::<String, DependencyExternOwner>::new();
        let mut source_rewrites = Vec::new();
        let mut rendered_specializations = BTreeSet::new();
        for module in self.inputs.bridge_modules {
            collect_dependency_module_public_function_forwarders(
                self.inputs.package_name,
                manifest_path,
                &module.module,
                &module.source,
                self.inputs.root_source_module,
                Some(&self.imported_externs),
                // Every imported function needs a forwarder; the value pass does
                // not narrow the set.
                None,
                &self.occupied_root_names,
                self.inputs.specialization_modules,
                &[],
                &mut required_types_by_module_path,
                &mut function_owners,
                &mut forwarders,
                &mut source_rewrites,
                &mut rendered_specializations,
                &DependencyTypeRenames::empty(),
            )
            .map_err(PackageUnderTestBridgeError::Function)?;
        }
        Ok(RenderedDependencyPublicFunctionForwarders {
            forwarders: Self::join(forwarders),
            source_rewrites,
            required_types_by_module_path,
        })
    }

    fn public_method_forwarders(
        &self,
        _manifest_path: &Path,
        _source: &str,
        required_types_by_module_path: &NameRequirements,
    ) -> Result<RenderedDependencyPublicMethodForwarders, Self::Error> {
        let mut accumulated = required_types_by_module_path.clone();
        let mut forwarders = Vec::new();
        for module in self.inputs.bridge_modules {
            let mut discovered_required_types = NameRequirements::new();
            collect_dependency_module_public_method_forwarders(
                self.inputs.package_name,
                &module.module,
                &module.source,
                self.inputs.root_source_module,
                &accumulated,
                &mut discovered_required_types,
                &mut forwarders,
                &DependencyTypeRenames::empty(),
                &self.excluded_traits,
            );
            extend_dependency_bridge_name_requirements(
                &mut accumulated,
                &discovered_required_types,
            );
        }
        Ok(RenderedDependencyPublicMethodForwarders {
            forwarders: Self::join(forwarders),
            required_types_by_module_path: accumulated,
        })
    }

    /// The package-under-test unit has no trait default methods to forward: the
    /// traits live in the package's own modules, and the test unit's method
    /// lookup goes through the forwarded `impl` blocks instead.
    fn trait_default_methods(
        &self,
        _manifest_path: &Path,
        _source: &str,
        _required_types_by_module_path: &NameRequirements,
    ) -> Result<RenderedDependencyTraitDefaultMethods, Self::Error> {
        Ok(RenderedDependencyTraitDefaultMethods::default())
    }

    /// The package's own `extend <builtin>` forwarders.
    ///
    /// The collector records the type names the copied signatures spell into the
    /// installer's requirement map, exactly where the hand-written sequence did,
    /// so the later type declaration pass can make those names resolvable. The
    /// returned map is empty because the mutation already reached the installer.
    fn extend_method_forwarders(
        &self,
        manifest_path: &Path,
        _source: &str,
        _type_renames: &DependencyTypeRenames,
        required_types_by_module_path: &mut NameRequirements,
    ) -> Result<RenderedDependencyExtendMethodForwarders, Self::Error> {
        let forwarders = collect_package_under_test_builtin_method_forwarders(
            self.inputs.package_name,
            manifest_path,
            self.inputs.root_source_module,
            self.inputs.bridge_modules,
            required_types_by_module_path,
        );
        Ok(RenderedDependencyExtendMethodForwarders {
            forwarders: Self::join(forwarders),
            required_types_by_module_path: NameRequirements::new(),
        })
    }

    fn public_type_declarations(
        &self,
        manifest_path: &Path,
        _source: &str,
        required_types_by_module_path: &NameRequirements,
    ) -> Result<String, Self::Error> {
        let mut declarations = Vec::new();
        let mut type_owners = BTreeMap::<String, DependencyExternOwner>::new();
        for module in self.inputs.bridge_modules {
            let module_import_path =
                dependency_interface_module_import_path(self.inputs.package_name, &module.module);
            collect_dependency_module_public_type_declarations(
                self.inputs.package_name,
                manifest_path,
                &module.module,
                &module.source,
                Some(&self.imported_externs),
                required_types_by_module_path.get(&module_import_path),
                &self.occupied_root_names,
                // A sibling library module of the package under test is the same
                // package, so its declarations stay plain `struct`s and keep
                // every field reachable in the test unit.
                false,
                &mut type_owners,
                &mut declarations,
                &DependencyTypeRenames::empty(),
            )
            .map_err(PackageUnderTestBridgeError::Type)?;
        }
        Ok(Self::join(declarations))
    }

    /// The package-under-test unit exports no `extern` declarations; the
    /// forwarded `const`/`fn` bodies resolve inside the package's own library.
    fn extern_declarations(
        &self,
        _manifest_path: &Path,
        _source: &str,
    ) -> Result<String, Self::Error> {
        Ok(String::new())
    }

    /// The package's own `impl Drop` blocks are not callable across the boundary,
    /// so the test unit needs the same forwarding `impl Drop` a dependency's
    /// types get.
    fn drop_forwarders(
        &self,
        manifest_path: &Path,
        _source: &str,
        required_types_by_module_path: &NameRequirements,
    ) -> Result<String, Self::Error> {
        let declarations = collect_package_under_test_drop_forwarders(
            self.inputs.package_name,
            manifest_path,
            self.inputs.root_source_module,
            self.inputs.bridge_modules,
            required_types_by_module_path,
        );
        Ok(Self::join(declarations))
    }

    /// The package's own declarations are not imported from another package, so
    /// there is no alias to rewrite: the empty table is what the hand-written
    /// path used, and it keeps `source_rewrites` exactly the function pass's.
    fn type_renames(&self, _manifest_path: &Path, _source: &str) -> DependencyTypeRenames {
        DependencyTypeRenames::empty()
    }

    /// Types first, then functions, methods, `extend` and `impl Drop` last; no
    /// value / extern / trait-default sections in this unit.
    fn declaration_order(&self) -> &'static [SystemCall] {
        &PACKAGE_UNDER_TEST_DECLARATION_ORDER
    }
}

#[cfg(test)]
#[path = "dependency_bridge_package_under_test_install_tests.rs"]
mod tests;
