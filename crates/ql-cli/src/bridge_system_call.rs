//! Single install entry for the direct-dependency bridge.
//!
//! Every startup path resolves the direct dependency bridge once per compiled
//! unit: `ql build` / `ql run` / `ql test` through the reporting edition and
//! `ql check` through the quiet one. Before this module both editions lived in
//! `dependency_bridge_direct.rs` as two hand-copied sequences of the same eight
//! feature passes -- the same order, the same `required_types_by_module_path`
//! accumulation, the same declaration concatenation -- differing only in their
//! error type and in whether the caller seeds extra type requirements.
//!
//! The sequence now lives once, here: [`install_direct_dependency_bridge`] walks
//! the passes and pulls each one through a [`BridgeInstallSink`], whose edition
//! only supplies the renderers. [`SystemCall::ALL`] is the single source of the
//! order the consumer's unit sees, so a rendered section can never be
//! concatenated in a different order than the one it was rendered in.
//!
//! This is deliberately not a name-keyed hook registry. The eight passes have
//! eight different input and output types; a `Box<dyn Any>`-style registry would
//! move those type checks from compile time to run time for no gain.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::build_source_rewrites::{
    RenderedDependencyBridgeItems, join_dependency_bridge_sections,
};
use crate::dependency_bridge_builtin_method_forwarders::RenderedDependencyExtendMethodForwarders;
use crate::dependency_bridge_imports::extend_dependency_bridge_name_requirements;
use crate::dependency_bridge_public_functions::RenderedDependencyPublicFunctionForwarders;
use crate::dependency_bridge_public_methods::RenderedDependencyPublicMethodForwarders;
use crate::dependency_bridge_public_type_renames::{
    DependencyTypeRenames, direct_dependency_type_renames_for_source,
};
use crate::dependency_bridge_public_values::RenderedDependencyPublicValueDeclarations;
use crate::dependency_bridge_trait_default_methods::RenderedDependencyTraitDefaultMethods;

/// Owner module path -> type names required from it.
pub(crate) type NameRequirements = BTreeMap<Vec<String>, BTreeSet<String>>;

/// The install-time passes of the direct dependency bridge.
///
/// The variants name the existing renderers one for one; the variant set, not a
/// string key, is what a new pass extends. [`SystemCall::ALL`] is the order the
/// passes are concatenated in, so declaration order has a single source.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SystemCall {
    PublicValueDeclarations,
    PublicFunctionForwarders,
    PublicMethodForwarders,
    TraitDefaultMethods,
    ExtendMethodForwarders,
    PublicTypeDeclarations,
    ExternDeclarations,
    DropForwarders,
}

impl SystemCall {
    /// The declaration join order, and the only place it is written down.
    ///
    /// Rendering order is data-flow order and differs from this one (a pass that
    /// needs the accumulated type requirements must render after its producers),
    /// so a section is looked up by feature instead of being joined positionally.
    pub(crate) const ALL: [SystemCall; 8] = [
        Self::PublicTypeDeclarations,
        Self::PublicValueDeclarations,
        Self::ExternDeclarations,
        Self::DropForwarders,
        Self::PublicFunctionForwarders,
        Self::PublicMethodForwarders,
        Self::TraitDefaultMethods,
        Self::ExtendMethodForwarders,
    ];
}

/// Supplies the eight bridge renderers for one edition of the startup paths.
///
/// The reporting edition (`ql build` / `ql run` / `ql test`) renders with a
/// command label and a failure-reporting flag and fails with the CLI exit code;
/// the quiet edition (`ql check`) renders silently and fails with the prepared
/// build error. Everything else -- the pass order, the requirement threading, the
/// declaration join -- is owned by [`install_direct_dependency_bridge`].
pub(crate) trait BridgeInstallSink {
    type Error;

    fn public_value_declarations(
        &self,
        manifest_path: &Path,
        source: &str,
    ) -> Result<RenderedDependencyPublicValueDeclarations, Self::Error>;

    fn public_function_forwarders(
        &self,
        manifest_path: &Path,
        source: &str,
        required_functions_by_module_path: &BTreeMap<Vec<String>, BTreeSet<String>>,
    ) -> Result<RenderedDependencyPublicFunctionForwarders, Self::Error>;

    fn public_method_forwarders(
        &self,
        manifest_path: &Path,
        source: &str,
        required_types_by_module_path: &BTreeMap<Vec<String>, BTreeSet<String>>,
    ) -> Result<RenderedDependencyPublicMethodForwarders, Self::Error>;

    fn trait_default_methods(
        &self,
        manifest_path: &Path,
        source: &str,
        required_types_by_module_path: &BTreeMap<Vec<String>, BTreeSet<String>>,
    ) -> Result<RenderedDependencyTraitDefaultMethods, Self::Error>;

    fn extend_method_forwarders(
        &self,
        manifest_path: &Path,
        source: &str,
        type_renames: &DependencyTypeRenames,
    ) -> Result<RenderedDependencyExtendMethodForwarders, Self::Error>;

    fn public_type_declarations(
        &self,
        manifest_path: &Path,
        source: &str,
        required_types_by_module_path: &BTreeMap<Vec<String>, BTreeSet<String>>,
    ) -> Result<String, Self::Error>;

    fn extern_declarations(
        &self,
        manifest_path: &Path,
        source: &str,
    ) -> Result<String, Self::Error>;

    fn drop_forwarders(
        &self,
        manifest_path: &Path,
        source: &str,
        required_types_by_module_path: &BTreeMap<Vec<String>, BTreeSet<String>>,
    ) -> Result<String, Self::Error>;
}

/// Renders the direct dependency bridge: the one sequence every startup path runs.
///
/// `extra_type_requirements` is the reporting edition's seed for declarations
/// copied from sources other than the compiled unit (the package-under-test
/// caller); it is merged after the value declarations and before the function
/// forwarders' requirements, exactly where the hand-written sequence merged it.
pub(crate) fn install_direct_dependency_bridge<S: BridgeInstallSink>(
    sink: &S,
    manifest_path: &Path,
    source: &str,
    extra_type_requirements: Option<&NameRequirements>,
) -> Result<RenderedDependencyBridgeItems, S::Error> {
    let value_declarations = sink.public_value_declarations(manifest_path, source)?;
    let function_forwarders = sink.public_function_forwarders(
        manifest_path,
        source,
        &value_declarations.required_functions_by_module_path,
    )?;
    let mut required_types_by_module_path = value_declarations.required_types_by_module_path;
    if let Some(extra_type_requirements) = extra_type_requirements {
        extend_dependency_bridge_name_requirements(
            &mut required_types_by_module_path,
            extra_type_requirements,
        );
    }
    extend_dependency_bridge_name_requirements(
        &mut required_types_by_module_path,
        &function_forwarders.required_types_by_module_path,
    );
    let method_forwarders =
        sink.public_method_forwarders(manifest_path, source, &required_types_by_module_path)?;
    extend_dependency_bridge_name_requirements(
        &mut required_types_by_module_path,
        &method_forwarders.required_types_by_module_path,
    );
    let trait_default_methods =
        sink.trait_default_methods(manifest_path, source, &required_types_by_module_path)?;
    extend_dependency_bridge_name_requirements(
        &mut required_types_by_module_path,
        &trait_default_methods.required_types_by_module_path,
    );
    let type_renames = direct_dependency_type_renames_for_source(manifest_path, source);
    let extend_method_forwarders =
        sink.extend_method_forwarders(manifest_path, source, &type_renames)?;
    extend_dependency_bridge_name_requirements(
        &mut required_types_by_module_path,
        &extend_method_forwarders.required_types_by_module_path,
    );
    let type_declarations =
        sink.public_type_declarations(manifest_path, source, &required_types_by_module_path)?;
    let extern_declarations = sink.extern_declarations(manifest_path, source)?;
    let drop_forwarders =
        sink.drop_forwarders(manifest_path, source, &required_types_by_module_path)?;
    let declarations = join_declarations(&[
        (
            SystemCall::PublicTypeDeclarations,
            type_declarations.as_str(),
        ),
        (
            SystemCall::PublicValueDeclarations,
            value_declarations.declarations.as_str(),
        ),
        (SystemCall::ExternDeclarations, extern_declarations.as_str()),
        (SystemCall::DropForwarders, drop_forwarders.as_str()),
        (
            SystemCall::PublicFunctionForwarders,
            function_forwarders.forwarders.as_str(),
        ),
        (
            SystemCall::PublicMethodForwarders,
            method_forwarders.forwarders.as_str(),
        ),
        (
            SystemCall::TraitDefaultMethods,
            trait_default_methods.declarations.as_str(),
        ),
        (
            SystemCall::ExtendMethodForwarders,
            extend_method_forwarders.forwarders.as_str(),
        ),
    ]);
    let mut source_rewrites = function_forwarders.source_rewrites;
    source_rewrites.extend(type_renames.consumer_rewrites(source));
    Ok(RenderedDependencyBridgeItems {
        declarations,
        source_rewrites,
    })
}

/// Concatenates the rendered sections in [`SystemCall::ALL`] order.
///
/// The sections arrive keyed by feature, so passing them in any other order is a
/// no-op; `join_dependency_bridge_sections` keeps its existing trimming and
/// blank-line separating behaviour.
fn join_declarations(sections: &[(SystemCall, &str)]) -> String {
    let mut declarations: Option<String> = None;
    for feature in SystemCall::ALL {
        let section = sections
            .iter()
            .find(|section| section.0 == feature)
            .map(|section| section.1);
        let Some(section) = section else {
            continue;
        };
        declarations = Some(match declarations {
            None => section.trim().to_owned(),
            Some(previous) => join_dependency_bridge_sections(&previous, section),
        });
    }
    declarations.unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::{SystemCall, join_declarations};

    #[test]
    fn every_feature_is_joined_once_in_canonical_order() {
        let sections = [
            (SystemCall::ExtendMethodForwarders, "extend"),
            (SystemCall::PublicMethodForwarders, "methods"),
            (SystemCall::PublicTypeDeclarations, "types"),
            (SystemCall::DropForwarders, "drops"),
            (SystemCall::PublicValueDeclarations, "values"),
            (SystemCall::TraitDefaultMethods, "trait-defaults"),
            (SystemCall::ExternDeclarations, "externs"),
            (SystemCall::PublicFunctionForwarders, "functions"),
        ];
        assert_eq!(
            join_declarations(&sections),
            "types\n\nvalues\n\nexterns\n\ndrops\n\nfunctions\n\nmethods\n\ntrait-defaults\n\nextend"
        );
    }
}
