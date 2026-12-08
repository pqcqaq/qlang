//! The startup-path entry points of the dependency bridge, one per edition.
//!
//! S1-S3 moved the install sequence into `bridge_system_call`; S4 moved the
//! *calls* onto one [`BridgeInstallSite`] per startup path. This module is now
//! only the transitional shell S5 deletes: each function builds its edition's
//! sink and one site, then installs -- it does not render, accumulate or join
//! anything itself.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::bridge_system_call::{
    BridgeInstallEdition, BridgeInstallSink, BridgeInstallSite, NameRequirements,
};
use crate::build_plan::PrepareProjectTargetBuildError;
use crate::build_source_rewrites::RenderedDependencyBridgeItems;
use crate::dependency_bridge_builtin_method_forwarders::{
    RenderedDependencyExtendMethodForwarders, render_direct_dependency_extend_method_forwarders,
    render_direct_dependency_extend_method_forwarders_quiet,
};
use crate::dependency_bridge_drop_forwarders::{
    render_direct_dependency_drop_forwarders, render_direct_dependency_drop_forwarders_quiet,
};
use crate::dependency_bridge_externs::{
    render_direct_dependency_extern_declarations,
    render_direct_dependency_extern_declarations_quiet,
};
use crate::dependency_bridge_public_functions::{
    RenderedDependencyPublicFunctionForwarders,
    render_direct_dependency_public_function_forwarders,
    render_direct_dependency_public_function_forwarders_quiet,
};
use crate::dependency_bridge_public_methods::{
    RenderedDependencyPublicMethodForwarders, render_direct_dependency_public_method_forwarders,
    render_direct_dependency_public_method_forwarders_quiet,
};
use crate::dependency_bridge_public_type_declarations::{
    render_direct_dependency_public_type_declarations,
    render_direct_dependency_public_type_declarations_quiet,
};
use crate::dependency_bridge_public_type_renames::DependencyTypeRenames;
use crate::dependency_bridge_public_values::{
    RenderedDependencyPublicValueDeclarations, render_direct_dependency_public_value_declarations,
    render_direct_dependency_public_value_declarations_quiet,
};
use crate::dependency_bridge_trait_default_methods::{
    RenderedDependencyTraitDefaultMethods, render_direct_dependency_trait_default_methods,
    render_direct_dependency_trait_default_methods_quiet,
};

/// The reporting edition of the startup paths: `ql build`, `ql run` and
/// `ql test`.
///
/// It renders with the caller's command label and failure-reporting choice, and
/// fails with the CLI exit code the paths propagate. `extra_type_requirements`
/// 是调用方从「本单元源码之外」收集来的类型需求：test 单元镜像
/// package-under-test 自己的声明时，被镜像声明的字段类型可能只出现在依赖包里，
/// 这些名字不会出现在本单元源码里，所以只能由调用方交给 sink（S3）。
struct ReportingBridgeSink<'a> {
    command_label: &'a str,
    report_failure: bool,
    extra_type_requirements: Option<&'a NameRequirements>,
}

impl BridgeInstallSink for ReportingBridgeSink<'_> {
    type Error = u8;

    fn public_value_declarations(
        &self,
        manifest_path: &Path,
        source: &str,
    ) -> Result<RenderedDependencyPublicValueDeclarations, u8> {
        render_direct_dependency_public_value_declarations(
            self.command_label,
            manifest_path,
            source,
            self.report_failure,
        )
    }

    fn public_function_forwarders(
        &self,
        manifest_path: &Path,
        source: &str,
        required_functions_by_module_path: &BTreeMap<Vec<String>, BTreeSet<String>>,
    ) -> Result<RenderedDependencyPublicFunctionForwarders, u8> {
        render_direct_dependency_public_function_forwarders(
            self.command_label,
            manifest_path,
            source,
            required_functions_by_module_path,
            self.report_failure,
        )
    }

    fn public_method_forwarders(
        &self,
        manifest_path: &Path,
        source: &str,
        required_types_by_module_path: &BTreeMap<Vec<String>, BTreeSet<String>>,
    ) -> Result<RenderedDependencyPublicMethodForwarders, u8> {
        render_direct_dependency_public_method_forwarders(
            self.command_label,
            manifest_path,
            source,
            required_types_by_module_path,
            self.report_failure,
        )
    }

    fn trait_default_methods(
        &self,
        manifest_path: &Path,
        source: &str,
        required_types_by_module_path: &BTreeMap<Vec<String>, BTreeSet<String>>,
    ) -> Result<RenderedDependencyTraitDefaultMethods, u8> {
        render_direct_dependency_trait_default_methods(
            self.command_label,
            manifest_path,
            source,
            required_types_by_module_path,
            self.report_failure,
        )
    }

    fn extend_method_forwarders(
        &self,
        manifest_path: &Path,
        source: &str,
        type_renames: &DependencyTypeRenames,
        _required_types_by_module_path: &mut BTreeMap<Vec<String>, BTreeSet<String>>,
    ) -> Result<RenderedDependencyExtendMethodForwarders, u8> {
        render_direct_dependency_extend_method_forwarders(
            self.command_label,
            manifest_path,
            source,
            type_renames,
            self.report_failure,
        )
    }

    fn public_type_declarations(
        &self,
        manifest_path: &Path,
        source: &str,
        required_types_by_module_path: &BTreeMap<Vec<String>, BTreeSet<String>>,
    ) -> Result<String, u8> {
        render_direct_dependency_public_type_declarations(
            self.command_label,
            manifest_path,
            source,
            required_types_by_module_path,
            self.report_failure,
        )
    }

    fn extern_declarations(&self, manifest_path: &Path, source: &str) -> Result<String, u8> {
        render_direct_dependency_extern_declarations(
            self.command_label,
            manifest_path,
            source,
            self.report_failure,
        )
    }

    fn drop_forwarders(
        &self,
        manifest_path: &Path,
        source: &str,
        required_types_by_module_path: &BTreeMap<Vec<String>, BTreeSet<String>>,
    ) -> Result<String, u8> {
        render_direct_dependency_drop_forwarders(
            self.command_label,
            manifest_path,
            source,
            required_types_by_module_path,
            self.report_failure,
        )
    }

    /// S3：把调用方交来的额外类型需求作为 sink 输入交给统一安装器。
    fn extra_type_requirements(
        &self,
        _manifest_path: &Path,
        _source: &str,
    ) -> Result<NameRequirements, u8> {
        Ok(self
            .extra_type_requirements
            .map(|requirements| requirements.clone())
            .unwrap_or_default())
    }
}

/// The quiet edition of the startup paths: `ql check` and the analysis commands.
///
/// It renders without reporting failures and fails with the prepared build
/// error the analysis paths already propagate; it also never seeds extra type
/// requirements, because no caller in this edition copies a unit's own
/// declarations -- the trait's default empty requirements say exactly that.
struct QuietBridgeSink;

impl BridgeInstallSink for QuietBridgeSink {
    type Error = PrepareProjectTargetBuildError;

    fn public_value_declarations(
        &self,
        manifest_path: &Path,
        source: &str,
    ) -> Result<RenderedDependencyPublicValueDeclarations, PrepareProjectTargetBuildError> {
        render_direct_dependency_public_value_declarations_quiet(manifest_path, source)
    }

    fn public_function_forwarders(
        &self,
        manifest_path: &Path,
        source: &str,
        required_functions_by_module_path: &BTreeMap<Vec<String>, BTreeSet<String>>,
    ) -> Result<RenderedDependencyPublicFunctionForwarders, PrepareProjectTargetBuildError> {
        render_direct_dependency_public_function_forwarders_quiet(
            manifest_path,
            source,
            required_functions_by_module_path,
        )
    }

    fn public_method_forwarders(
        &self,
        manifest_path: &Path,
        source: &str,
        required_types_by_module_path: &BTreeMap<Vec<String>, BTreeSet<String>>,
    ) -> Result<RenderedDependencyPublicMethodForwarders, PrepareProjectTargetBuildError> {
        render_direct_dependency_public_method_forwarders_quiet(
            manifest_path,
            source,
            required_types_by_module_path,
        )
    }

    fn trait_default_methods(
        &self,
        manifest_path: &Path,
        source: &str,
        required_types_by_module_path: &BTreeMap<Vec<String>, BTreeSet<String>>,
    ) -> Result<RenderedDependencyTraitDefaultMethods, PrepareProjectTargetBuildError> {
        render_direct_dependency_trait_default_methods_quiet(
            manifest_path,
            source,
            required_types_by_module_path,
        )
    }

    fn extend_method_forwarders(
        &self,
        manifest_path: &Path,
        source: &str,
        type_renames: &DependencyTypeRenames,
        _required_types_by_module_path: &mut BTreeMap<Vec<String>, BTreeSet<String>>,
    ) -> Result<RenderedDependencyExtendMethodForwarders, PrepareProjectTargetBuildError> {
        render_direct_dependency_extend_method_forwarders_quiet(manifest_path, source, type_renames)
    }

    fn public_type_declarations(
        &self,
        manifest_path: &Path,
        source: &str,
        required_types_by_module_path: &BTreeMap<Vec<String>, BTreeSet<String>>,
    ) -> Result<String, PrepareProjectTargetBuildError> {
        render_direct_dependency_public_type_declarations_quiet(
            manifest_path,
            source,
            required_types_by_module_path,
        )
    }

    fn extern_declarations(
        &self,
        manifest_path: &Path,
        source: &str,
    ) -> Result<String, PrepareProjectTargetBuildError> {
        render_direct_dependency_extern_declarations_quiet(manifest_path, source)
    }

    fn drop_forwarders(
        &self,
        manifest_path: &Path,
        source: &str,
        required_types_by_module_path: &BTreeMap<Vec<String>, BTreeSet<String>>,
    ) -> Result<String, PrepareProjectTargetBuildError> {
        render_direct_dependency_drop_forwarders_quiet(
            manifest_path,
            source,
            required_types_by_module_path,
        )
    }
}

pub(crate) fn render_direct_dependency_bridge_items(
    command_label: &str,
    manifest_path: &Path,
    source: &str,
    report_failure: bool,
) -> Result<RenderedDependencyBridgeItems, u8> {
    render_direct_dependency_bridge_items_with_requirements(
        command_label,
        manifest_path,
        source,
        &BTreeMap::new(),
        report_failure,
    )
}

/// Renders the direct dependency bridge, seeded with type requirements the
/// caller derives from sources other than the compiled unit.
///
/// The package-under-test bridge copies declarations of the package's own types
/// into the test unit, and a copied declaration's field may name a type that is
/// not mentioned in the test source at all (`Vec` used only inside a copied
/// struct's field). Those declarations still need the dependency's extern type
/// declaration in the unit, so the caller collects the field-type leaves and
/// hands them over as the sink's `extra_type_requirements` (keyed exactly like
/// the bridge's own requirement map: owner module path to type names). S3 把这份
/// 需求从安装入口的参数改成 sink 输入，安装序列本身不再关心它来自哪条路径。
pub(crate) fn render_direct_dependency_bridge_items_with_requirements(
    command_label: &str,
    manifest_path: &Path,
    source: &str,
    extra_type_requirements: &BTreeMap<Vec<String>, BTreeSet<String>>,
    report_failure: bool,
) -> Result<RenderedDependencyBridgeItems, u8> {
    let sink = ReportingBridgeSink {
        command_label,
        report_failure,
        extra_type_requirements: Some(extra_type_requirements),
    };
    // S4：启动路径只构造一次 site（edition + 本单元），安装序列由 site 转发一次。
    // S5 会删掉这层过渡壳，让 `build` / `run` / `test` 的 prep 层直接构造 sink/site。
    BridgeInstallSite::new(
        &sink,
        BridgeInstallEdition::Reporting,
        manifest_path,
        source,
    )
    .install()
}

pub(crate) fn render_direct_dependency_bridge_items_quiet(
    manifest_path: &Path,
    source: &str,
) -> Result<RenderedDependencyBridgeItems, PrepareProjectTargetBuildError> {
    let sink = QuietBridgeSink;
    BridgeInstallSite::new(&sink, BridgeInstallEdition::Quiet, manifest_path, source).install()
}

#[cfg(test)]
#[path = "dependency_bridge_direct_tests.rs"]
mod tests;
