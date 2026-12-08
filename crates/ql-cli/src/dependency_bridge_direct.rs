//! The two startup-path editions of the direct dependency bridge, as sinks.
//!
//! S1-S3 moved the install sequence into `bridge_system_call`; S4 moved the
//! *calls* onto one `BridgeInstallSite` per startup path; S5 removed the last
//! transitional shells, so every startup path now builds its edition's sink and
//! one site itself (`project_target_build_prep`, `check_files_context`,
//! `cli_analysis`). This module therefore owns no install entry point: it only
//! supplies the reporting and the quiet renderer sets. The install sequence,
//! requirement accumulation and declaration join stay in `bridge_system_call`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::bridge_system_call::{BridgeInstallSink, NameRequirements};
use crate::build_plan::PrepareProjectTargetBuildError;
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
pub(crate) struct ReportingBridgeSink<'a> {
    command_label: &'a str,
    report_failure: bool,
    extra_type_requirements: Option<&'a NameRequirements>,
}

impl<'a> ReportingBridgeSink<'a> {
    /// The plain reporting edition: `ql build` and `ql run`, whose unit seeds no
    /// type requirements from outside its own source.
    pub(crate) fn new(command_label: &'a str, report_failure: bool) -> Self {
        Self {
            command_label,
            report_failure,
            extra_type_requirements: None,
        }
    }

    /// The `ql test` reporting edition: its unit mirrors package-under-test
    /// declarations, so the caller hands over the type requirements those copied
    /// declarations name. The installer merges them exactly like the bridge's own
    /// requirement map (after the value declarations, before the function
    /// forwarders' requirements).
    pub(crate) fn with_requirements(
        command_label: &'a str,
        report_failure: bool,
        extra_type_requirements: &'a NameRequirements,
    ) -> Self {
        Self {
            command_label,
            report_failure,
            extra_type_requirements: Some(extra_type_requirements),
        }
    }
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
pub(crate) struct QuietBridgeSink;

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

#[cfg(test)]
#[path = "dependency_bridge_direct_tests.rs"]
mod tests;
