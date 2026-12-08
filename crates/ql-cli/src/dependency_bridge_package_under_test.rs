use std::path::Path;

use ql_parser::parse_source;
use ql_project::{WorkspaceBuildTargets, load_project_manifest};

use crate::build_plan::report_project_build_dependency_error;
use crate::build_source_rewrites::RenderedDependencyBridgeItems;
use crate::cli_utils::normalize_path;
use crate::dependency_bridge_modules::{
    dependency_generic_specialization_module_refs, dependency_generic_specialization_modules,
    package_under_test_bridge_modules,
};
use crate::dependency_bridge_package_under_test_install::{
    PackageUnderTestBridgeError, PackageUnderTestBridgeInputs, install_package_under_test_bridge,
};
use crate::dependency_bridge_public_function_errors::report_package_under_test_function_forwarder_error;
use crate::dependency_bridge_public_type_errors::report_package_under_test_type_bridge_error;

pub(crate) fn render_package_under_test_bridge_items(
    command_label: &str,
    workspace_members: &[WorkspaceBuildTargets],
    manifest_path: &Path,
    source: &str,
    report_failure: bool,
) -> Result<RenderedDependencyBridgeItems, u8> {
    let Some(member) = workspace_members.iter().find(|member| {
        normalize_path(&member.member_manifest_path) == normalize_path(manifest_path)
    }) else {
        return Ok(RenderedDependencyBridgeItems::default());
    };
    let root_source_module = match parse_source(source) {
        Ok(module) => module,
        Err(_) => return Ok(RenderedDependencyBridgeItems::default()),
    };
    let bridge_modules = package_under_test_bridge_modules(command_label, member, report_failure)?;
    if bridge_modules.is_empty() {
        return Ok(RenderedDependencyBridgeItems::default());
    }

    let package_name = member.package_name.as_str();
    let owner_manifest = load_project_manifest(manifest_path).map_err(|error| {
        if report_failure {
            report_project_build_dependency_error(command_label, Some(manifest_path), &error);
        }
        1
    })?;
    let specialization_modules =
        dependency_generic_specialization_modules(command_label, &owner_manifest, report_failure)?;
    let specialization_modules =
        dependency_generic_specialization_module_refs(&specialization_modules);

    // S3：包测试桥不再手写「收集 → 自己累加类型需求 → 自己拼段」，而是把
    // 「包头被测试包所需的 pub 函数/类型批量清单」作为 sink 输入交给与依赖桥
    // 共用的安装引擎；段顺序（`PACKAGE_UNDER_TEST_DECLARATION_ORDER`）与拼接实现
    // 都在引擎一处，因此 test 路径字节输出不变。
    install_package_under_test_bridge(
        manifest_path,
        PackageUnderTestBridgeInputs {
            package_name,
            root_source_module: &root_source_module,
            bridge_modules: &bridge_modules,
            specialization_modules: &specialization_modules,
        },
    )
    .map_err(|error| {
        if report_failure {
            match error {
                PackageUnderTestBridgeError::Function(error) => {
                    report_package_under_test_function_forwarder_error(
                        command_label,
                        package_name,
                        error,
                    );
                }
                PackageUnderTestBridgeError::Type(error) => {
                    report_package_under_test_type_bridge_error(command_label, package_name, error);
                }
            }
        }
        1
    })
}

#[cfg(test)]
#[path = "dependency_bridge_package_under_test_tests.rs"]
mod tests;
