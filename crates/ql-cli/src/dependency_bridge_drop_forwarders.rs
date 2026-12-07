use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use ql_parser::parse_source;
use ql_project::load_project_manifest;

use crate::build_plan::{
    PrepareProjectTargetBuildError, report_project_build_dependency_error,
    target_prep_dependency_interface_failure, target_prep_dependency_manifest_failure,
    target_prep_dependency_source_parse_failure, target_prep_dependency_source_read_failure,
};
use crate::dependency_bridge_imports::collect_top_level_definition_names;
use crate::dependency_bridge_names::DependencyExternOwner;
use crate::dependency_bridge_public_type_renames::DependencyTypeRenames;
use crate::dependency_bridge_source_modules::collect_direct_dependency_source_module_bridge_items;
use crate::project_reference_closure::load_reference_manifest_closure;

pub(crate) fn render_direct_dependency_drop_forwarders(
    command_label: &str,
    manifest_path: &Path,
    source: &str,
    required_types_by_module_path: &BTreeMap<Vec<String>, BTreeSet<String>>,
    report_failure: bool,
) -> Result<String, u8> {
    let type_renames =
        crate::dependency_bridge_public_type_renames::direct_dependency_type_renames_for_source(
            manifest_path,
            source,
        );
    let manifest = load_project_manifest(manifest_path).map_err(|error| {
        if report_failure {
            report_project_build_dependency_error(command_label, None, &error);
        }
        1
    })?;
    let direct_dependencies = load_reference_manifest_closure(&manifest).map_err(|error| {
        if report_failure {
            report_project_build_dependency_error(command_label, Some(manifest_path), &error);
        }
        1
    })?;
    let root_source_module = match parse_source(source) {
        Ok(module) => module,
        Err(_) => return Ok(String::new()),
    };
    let occupied_root_names = collect_top_level_definition_names(&root_source_module);

    let mut declarations = Vec::new();
    let mut owners_by_symbol = BTreeMap::<String, DependencyExternOwner>::new();

    collect_direct_dependency_source_module_bridge_items(
        &direct_dependencies,
        &root_source_module,
        |_dependency, error| {
            if report_failure {
                report_project_build_dependency_error(command_label, Some(manifest_path), error);
            }
            1
        },
        |_dependency, error| {
            if report_failure {
                report_project_build_dependency_error(command_label, Some(manifest_path), error);
            }
            1
        },
        |_dependency, _dependency_package, interface_path, error| {
            if report_failure {
                crate::dependency_bridge_reporting::report_dependency_interface_load_failure(
                    command_label,
                    manifest_path,
                    "dependency drop bridges",
                    interface_path,
                    error,
                );
            }
            1
        },
        |_dependency, _dependency_package, dependency_source_path| {
            fs::read_to_string(dependency_source_path).map_err(|error| {
                if report_failure {
                    crate::dependency_bridge_reporting::report_dependency_source_read_failure(
                        command_label,
                        manifest_path,
                        "dependency drop bridges",
                        dependency_source_path,
                        error,
                    );
                }
                1
            })
        },
        |_dependency, dependency_package, dependency_source_path, dependency_source| {
            parse_source(dependency_source).map_err(|_| {
                if report_failure {
                    crate::dependency_bridge_reporting::report_dependency_source_parse_failure(
                        command_label,
                        dependency_package,
                        dependency_source_path,
                        "drop bridges",
                    );
                }
                1
            })
        },
        |dependency,
         dependency_package,
         source_module,
         _dependency_source,
         imported_externs,
         module_import_path| {
            let required_type_names = required_types_by_module_path.get(module_import_path);
            collect_dependency_module_drop_forwarders(
                dependency_package,
                &dependency.manifest_path,
                module_import_path,
                source_module,
                Some(imported_externs),
                required_type_names,
                &occupied_root_names,
                &mut owners_by_symbol,
                &mut declarations,
                &type_renames,
            );
            Ok(())
        },
    )?;

    Ok(declarations.join("\n\n"))
}

pub(crate) fn render_direct_dependency_drop_forwarders_quiet(
    manifest_path: &Path,
    source: &str,
    required_types_by_module_path: &BTreeMap<Vec<String>, BTreeSet<String>>,
) -> Result<String, PrepareProjectTargetBuildError> {
    let type_renames =
        crate::dependency_bridge_public_type_renames::direct_dependency_type_renames_for_source(
            manifest_path,
            source,
        );
    let manifest = load_project_manifest(manifest_path)
        .map_err(|error| target_prep_dependency_manifest_failure(None, &error))?;
    let root_source_module = match parse_source(source) {
        Ok(module) => module,
        Err(_) => return Ok(String::new()),
    };
    let occupied_root_names = collect_top_level_definition_names(&root_source_module);
    let dependencies = load_reference_manifest_closure(&manifest)
        .map_err(|error| target_prep_dependency_manifest_failure(None, &error))?;

    let mut declarations = Vec::new();
    let mut owners_by_symbol = BTreeMap::<String, DependencyExternOwner>::new();

    collect_direct_dependency_source_module_bridge_items(
        &dependencies,
        &root_source_module,
        |dependency_manifest, error| {
            target_prep_dependency_manifest_failure(Some(&dependency_manifest.manifest_path), error)
        },
        |dependency_manifest, error| {
            target_prep_dependency_manifest_failure(Some(&dependency_manifest.manifest_path), error)
        },
        |dependency_manifest, dependency_package, interface_path, error| {
            target_prep_dependency_interface_failure(
                &dependency_manifest.manifest_path,
                dependency_package,
                interface_path,
                error,
            )
        },
        |dependency_manifest, dependency_package, dependency_source_path| {
            fs::read_to_string(dependency_source_path).map_err(|error| {
                target_prep_dependency_source_read_failure(
                    &dependency_manifest.manifest_path,
                    dependency_package,
                    dependency_source_path,
                    error,
                )
            })
        },
        |dependency_manifest, dependency_package, dependency_source_path, dependency_source| {
            parse_source(dependency_source).map_err(|_| {
                target_prep_dependency_source_parse_failure(
                    &dependency_manifest.manifest_path,
                    dependency_package,
                    dependency_source_path,
                    "drop bridges",
                )
            })
        },
        |dependency,
         dependency_package,
         source_module,
         _dependency_source,
         imported_externs,
         module_import_path| {
            let required_type_names = required_types_by_module_path.get(module_import_path);
            collect_dependency_module_drop_forwarders(
                dependency_package,
                &dependency.manifest_path,
                module_import_path,
                source_module,
                Some(imported_externs),
                required_type_names,
                &occupied_root_names,
                &mut owners_by_symbol,
                &mut declarations,
                &type_renames,
            );
            Ok(())
        },
    )?;

    Ok(declarations.join("\n\n"))
}

/// Renders the destructor bridges a package's own test module needs for the
/// library modules of that same package.
///
/// `ql test <package>` compiles the package's `tests/` module against the
/// package's own `lib.lib`, so every library type reaches the test module
/// through the same bridge a dependency's types do: the test module only holds
/// the bridged declaration and the exported symbol. A bridged declaration does
/// not carry the destructor, though. Without the forwarding `impl Drop` the
/// test module's MIR sees a type with no local destructor, registers no drop,
/// and the package's `impl Drop` never runs — even though the library did
/// export `__ql_bridge_drop_<module>_<type>`. The direct-dependency path
/// renders exactly this forwarding impl; the package-under-test path has to
/// render it too.
pub(crate) fn collect_package_under_test_drop_forwarders(
    package_name: &str,
    manifest_path: &Path,
    root_source_module: &ql_ast::Module,
    bridge_modules: &[crate::dependency_bridge_modules::PackageBridgeModule],
    required_types_by_module_path: &BTreeMap<Vec<String>, BTreeSet<String>>,
) -> Vec<String> {
    let module_import_paths = bridge_modules
        .iter()
        .map(|module| {
            crate::dependency_bridge_modules::dependency_interface_module_import_path(
                package_name,
                &module.module,
            )
        })
        .collect::<BTreeSet<_>>();
    let imported_externs = crate::dependency_bridge_imports::collect_imported_dependency_externs(
        root_source_module,
        &module_import_paths,
    );
    let occupied_root_names = collect_top_level_definition_names(root_source_module);

    let mut declarations = Vec::new();
    let mut owners_by_symbol = BTreeMap::<String, DependencyExternOwner>::new();
    for module in bridge_modules {
        let module_import_path =
            crate::dependency_bridge_modules::dependency_interface_module_import_path(
                package_name,
                &module.module,
            );
        collect_dependency_module_drop_forwarders(
            package_name,
            manifest_path,
            &module_import_path,
            &module.module,
            Some(&imported_externs),
            required_types_by_module_path.get(&module_import_path),
            &occupied_root_names,
            &mut owners_by_symbol,
            &mut declarations,
            &crate::dependency_bridge_public_type_renames::DependencyTypeRenames::empty(),
        );
    }
    declarations
}

// 跨包类型的析构函数是私有符号，消费包无法直接调用，所以由定义包生成一个 `extern "c"` 导出
// `__ql_bridge_drop_<module>_<type>(receiver: T)`，消费包在自己的 `impl Drop` 里转发：不转发则消费包的
// MIR 不登记 drop（该类型在消费包看来没有析构），造成跨包泄漏。符号前缀 `__ql_bridge_` 用来区分
// "桥接生成的代码"与用户代码，也便于在 `.ll` 里审计。
/// Renders the consumer-side declaration of every dependency destructor bridge
/// the importing module needs.
///
/// A destructor is private and callable only from the value's own scope, so it
/// cannot be bridged like a public method. The exporting package instead emits
/// one `extern "c" pub fn __ql_bridge_drop_<module>_<type>(receiver: T)` that
/// consumes the value; this function declares that symbol and writes the `impl
/// Drop` that forwards the importing package's own destructor call to it. The
/// importing package then has an ordinary local destructor, so MIR registers the
/// drop, allocates the drop flag and codegen calls it like any other.
fn collect_dependency_module_drop_forwarders(
    dependency_package: &str,
    dependency_manifest_path: &Path,
    module_import_path: &[String],
    module: &ql_ast::Module,
    imported_externs: Option<&crate::dependency_bridge_imports::ImportedDependencyExterns>,
    required_type_names: Option<&BTreeSet<String>>,
    occupied_root_names: &BTreeSet<String>,
    owners_by_symbol: &mut BTreeMap<String, DependencyExternOwner>,
    declarations: &mut Vec<String>,
    type_renames: &DependencyTypeRenames,
) {
    // 桥接只搬运声明、不搬运析构：本类型在消费包里是可写的聚合声明，但没有
    // 本地 `impl Drop`。消费包的类型检查器沿字段递归找析构时看到的是"无析构"，
    // 于是不登记 drop、不生成清理。这里按"声明是否被搬进消费包"而不是"源码
    // 是否 import 该类型名"来决定转发：聚合的字段类型（以及枚举 payload 类型）
    // 也会被 `dependency_public_type_bridge_order` 一起搬进来，它们同样需要
    // 转发 impl，否则字段析构在消费包里丢失。
    let bridged_type_names =
        crate::dependency_bridge_public_types::dependency_bridged_public_type_names(
            module,
            imported_externs,
            module_import_path,
            required_type_names,
        );
    let mut emitted = BTreeSet::new();
    for item in &module.items {
        let ql_ast::ItemKind::Impl(impl_block) = &item.kind else {
            continue;
        };
        let Some(type_name) = drop_impl_target_name(impl_block) else {
            continue;
        };
        if !emitted.insert(type_name.clone()) {
            continue;
        }
        let local_name = type_renames
            .local_name(module_import_path, &type_name)
            .to_owned();
        if !bridged_type_names.contains(&type_name) || occupied_root_names.contains(&local_name) {
            continue;
        }
        let symbol = crate::dependency_bridge_names::dependency_drop_export_name(
            module_import_path,
            &type_name,
        );
        let Some(rendered) = crate::dependency_bridge_names::render_dependency_drop_forwarder(
            module_import_path,
            &type_name,
            &local_name,
        ) else {
            continue;
        };
        if crate::dependency_bridge_names::claim_dependency_extern_symbol(
            dependency_package,
            dependency_manifest_path,
            &symbol,
            owners_by_symbol,
        )
        .is_err()
        {
            continue;
        }
        declarations.push(rendered);
    }
}

/// The type a `impl Drop for T` block destroys, spelled the way the bridge's
/// type declaration spells it.
pub(crate) fn drop_impl_target_name(impl_block: &ql_ast::ImplBlock) -> Option<String> {
    let trait_ty = impl_block.trait_ty.as_ref()?;
    let ql_ast::TypeExprKind::Named { path, args } = &trait_ty.kind else {
        return None;
    };
    if !args.is_empty()
        || !path
            .segments
            .last()
            .is_some_and(|segment| segment.as_str() == "Drop")
    {
        return None;
    }
    let ql_ast::TypeExprKind::Named { path, args } = &impl_block.target.kind else {
        return None;
    };
    if !args.is_empty() {
        return None;
    }
    path.segments.last().map(|segment| segment.to_string())
}

#[cfg(test)]
#[path = "dependency_bridge_drop_forwarders_tests.rs"]
mod tests;
