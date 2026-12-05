use std::fs;
use std::path::{Path, PathBuf};

use ql_driver::{ToolchainOptions, discover_toolchain};
use serde_json::Value as JsonValue;

use super::{
    TempDir, executable_output_path, expect_empty_stderr, expect_stdout_contains_all,
    expect_success, ql_command, run_command_capture, static_library_output_path, workspace_root,
};

pub const STDLIB_PACKAGES: [(&str, &str); 5] = [
    ("std.array", "array"),
    ("std.core", "core"),
    ("std.option", "option"),
    ("std.result", "result"),
    ("std.test", "test"),
];

pub fn toolchain_available(context: &str) -> bool {
    let Ok(_toolchain) = discover_toolchain(&ToolchainOptions::default()) else {
        eprintln!(
            "skipping {context}: no clang-style compiler found via ql-driver toolchain discovery"
        );
        return false;
    };
    true
}

pub fn parse_json_output(case_name: &str, stdout: &str) -> JsonValue {
    serde_json::from_str(&stdout.replace("\r\n", "\n"))
        .unwrap_or_else(|error| panic!("[{case_name}] parse json stdout: {error}\n{stdout}"))
}

pub fn json_path(path: &Path) -> String {
    path.display().to_string().replace('\\', "/")
}

fn repo_stdlib_checked_files(stdlib_root: &Path) -> Vec<PathBuf> {
    vec![
        stdlib_root.join("packages/option/src/lib.ql"),
        stdlib_root.join("packages/core/src/lib.ql"),
        stdlib_root.join("packages/result/src/lib.ql"),
        stdlib_root.join("packages/array/src/lib.ql"),
        stdlib_root.join("packages/test/src/lib.ql"),
        stdlib_root.join("packages/memory/src/lib.ql"),
        stdlib_root.join("examples/starter/src/lib.ql"),
        stdlib_root.join("examples/starter/src/main.ql"),
    ]
}

pub fn repo_stdlib_written_interfaces(stdlib_root: &Path) -> Vec<PathBuf> {
    vec![
        stdlib_root.join("packages/option/std.option.qi"),
        stdlib_root.join("packages/core/std.core.qi"),
        stdlib_root.join("packages/memory/std.memory.qi"),
        stdlib_root.join("packages/array/std.array.qi"),
        stdlib_root.join("packages/result/std.result.qi"),
        stdlib_root.join("packages/test/std.test.qi"),
    ]
}

fn repo_stdlib_loaded_interfaces(stdlib_root: &Path) -> Vec<PathBuf> {
    vec![
        // `std.core` declares a `std.option` dependency (its `div`/`rem`
        // answer `Option[Int]`), and `std.array` now declares a `std.memory`
        // dependency for its release gate, so the traversal loads `std.option`
        // once for `core`, and `std.memory` once through each consumer of
        // `std.array` (`array` itself and `std.test`), before `core`/`array`.
        stdlib_root.join("packages/option/std.option.qi"),
        stdlib_root.join("packages/option/std.option.qi"),
        stdlib_root.join("packages/core/std.core.qi"),
        stdlib_root.join("packages/memory/std.memory.qi"),
        stdlib_root.join("packages/option/std.option.qi"),
        stdlib_root.join("packages/array/std.array.qi"),
        stdlib_root.join("packages/core/std.core.qi"),
        stdlib_root.join("packages/option/std.option.qi"),
        stdlib_root.join("packages/result/std.result.qi"),
        stdlib_root.join("packages/core/std.core.qi"),
        stdlib_root.join("packages/array/std.array.qi"),
        stdlib_root.join("packages/core/std.core.qi"),
        stdlib_root.join("packages/option/std.option.qi"),
        stdlib_root.join("packages/result/std.result.qi"),
        stdlib_root.join("packages/test/std.test.qi"),
    ]
}
fn json_path_list(paths: &[PathBuf]) -> JsonValue {
    serde_json::json!(paths.iter().map(|path| json_path(path)).collect::<Vec<_>>())
}

pub fn assert_stdlib_check_json(
    context: &str,
    check_json: &JsonValue,
    scope: &str,
    project_manifest: &Path,
    checked_files: &[PathBuf],
    stdlib_root: &Path,
) {
    assert_eq!(check_json["schema"], "ql.check.v1");
    assert_eq!(check_json["scope"], scope);
    assert_eq!(check_json["status"], "ok");
    assert_eq!(
        check_json["project_manifest_path"],
        json_path(project_manifest)
    );
    assert_eq!(check_json["diagnostic_files"], serde_json::json!([]));
    assert_eq!(check_json["failing_manifests"], serde_json::json!([]));
    assert_eq!(check_json["sync_interfaces"], false);
    assert_eq!(check_json["written_interfaces"], serde_json::json!([]));
    assert_eq!(
        check_json["checked_files"],
        json_path_list(checked_files),
        "{context} should report the initialized package sources"
    );
    assert_eq!(
        check_json["loaded_interfaces"],
        serde_json::json!([
            json_path(&stdlib_root.join("packages/array/std.array.qi")),
            json_path(&stdlib_root.join("packages/core/std.core.qi")),
            json_path(&stdlib_root.join("packages/option/std.option.qi")),
            json_path(&stdlib_root.join("packages/result/std.result.qi")),
            json_path(&stdlib_root.join("packages/test/std.test.qi")),
        ]),
        "{context} should load every initialized stdlib dependency interface"
    );
}

pub fn assert_stdlib_graph_json(
    context: &str,
    graph_json: &JsonValue,
    package_name: &str,
    manifest_path: &Path,
    interface_path: &str,
    reference_prefix: &str,
) {
    assert_eq!(graph_json["schema"], "ql.project.graph.v1");
    assert_eq!(graph_json["package_name"], package_name);
    assert_eq!(graph_json["manifest_path"], json_path(manifest_path));
    assert_eq!(graph_json["interface"]["path"], interface_path);
    assert_eq!(graph_json["interface"]["status"], "valid");
    assert_eq!(graph_json["interface"]["detail"], JsonValue::Null);
    assert_eq!(
        graph_json["interface"]["stale_reasons"],
        serde_json::json!([])
    );
    assert_eq!(graph_json["workspace_members"], serde_json::json!([]));
    assert_eq!(graph_json["workspace_packages"], serde_json::json!([]));

    for (package_name, package_dir) in STDLIB_PACKAGES {
        let reference = format!("{reference_prefix}/{package_dir}");
        assert!(
            graph_json["references"]
                .as_array()
                .unwrap_or_else(|| panic!("{context} should expose references: {graph_json}"))
                .iter()
                .any(|actual| actual == reference.as_str()),
            "{context} should expose reference `{reference}`: {graph_json}"
        );
        assert!(
            graph_json["reference_interfaces"]
                .as_array()
                .unwrap_or_else(|| {
                    panic!("{context} should expose reference interfaces: {graph_json}")
                })
                .iter()
                .any(|actual| {
                    actual["package_name"] == package_name
                        && actual["reference"] == reference
                        && actual["status"] == "valid"
                        && actual["detail"] == JsonValue::Null
                        && actual["stale_reasons"] == serde_json::json!([])
                }),
            "{context} should expose valid interface for `{package_name}`: {graph_json}"
        );
    }
}

pub fn assert_stdlib_workspace_graph_json(
    context: &str,
    graph_json: &JsonValue,
    member_manifest: &Path,
) {
    assert_stdlib_graph_json(
        context,
        graph_json,
        "app",
        member_manifest,
        "app.qi",
        "../../../stdlib/packages",
    );
}

pub fn assert_stdlib_workspace_status_json(
    context: &str,
    status_json: &JsonValue,
    project_root: &Path,
    member_root: &Path,
) {
    assert_eq!(status_json["schema"], "ql.project.status.v1");
    assert_eq!(status_json["path"], json_path(project_root));
    assert_eq!(
        status_json["project_manifest_path"],
        json_path(&project_root.join("qlang.toml"))
    );
    assert_eq!(status_json["kind"], "workspace");
    assert_eq!(status_json["status"], "ok");
    let members = status_json["members"]
        .as_array()
        .unwrap_or_else(|| panic!("{context} should expose members: {status_json}"));
    assert_eq!(members.len(), 1, "{context} should select only app member");
    let member = &members[0];
    assert_eq!(member["member"], "packages/app");
    assert_eq!(member["package_name"], "app");
    assert_eq!(
        member["manifest_path"],
        json_path(&member_root.join("qlang.toml"))
    );
    assert_eq!(
        member["interface"]["path"],
        json_path(&member_root.join("app.qi"))
    );
    assert_eq!(member["interface"]["status"], "valid");
    assert_eq!(member["interface"]["detail"], JsonValue::Null);
    assert_eq!(member["interface"]["stale_reasons"], serde_json::json!([]));

    assert_stdlib_status_member_targets(context, member);
    assert_stdlib_status_member_dependencies(context, member, "../../../stdlib/packages");
}

pub fn assert_stdlib_package_status_json(
    context: &str,
    status_json: &JsonValue,
    project_root: &Path,
) {
    assert_eq!(status_json["schema"], "ql.project.status.v1");
    assert_eq!(status_json["path"], json_path(project_root));
    assert_eq!(
        status_json["project_manifest_path"],
        json_path(&project_root.join("qlang.toml"))
    );
    assert_eq!(status_json["kind"], "package");
    assert_eq!(status_json["status"], "ok");
    let members = status_json["members"]
        .as_array()
        .unwrap_or_else(|| panic!("{context} should expose members: {status_json}"));
    assert_eq!(members.len(), 1, "{context} should expose package member");
    let member = &members[0];
    assert_eq!(member["member"], JsonValue::Null);
    assert_eq!(member["package_name"], "demo-package");
    assert_eq!(
        member["manifest_path"],
        json_path(&project_root.join("qlang.toml"))
    );
    assert_eq!(
        member["interface"]["path"],
        json_path(&project_root.join("demo-package.qi"))
    );
    assert_eq!(member["interface"]["status"], "valid");
    assert_eq!(member["interface"]["detail"], JsonValue::Null);
    assert_eq!(member["interface"]["stale_reasons"], serde_json::json!([]));

    assert_stdlib_status_member_targets(context, member);
    assert_stdlib_status_member_dependencies(context, member, "../stdlib/packages");
}

pub fn assert_stdlib_dependencies_json(
    context: &str,
    dependencies_json: &JsonValue,
    request_path: &Path,
    manifest_path: &Path,
    package_name: &str,
    dependency_prefix: &str,
    stdlib_root: &Path,
) {
    assert_eq!(dependencies_json["schema"], "ql.project.dependencies.v1");
    assert_eq!(dependencies_json["path"], json_path(request_path));
    assert_eq!(
        dependencies_json["workspace_manifest_path"],
        json_path(manifest_path)
    );
    assert_eq!(dependencies_json["package_name"], package_name);
    let dependencies = dependencies_json["dependencies"]
        .as_array()
        .unwrap_or_else(|| panic!("{context} should expose dependencies: {dependencies_json}"));
    assert_eq!(
        dependencies.len(),
        STDLIB_PACKAGES.len(),
        "{context} should expose every initialized stdlib dependency: {dependencies_json}"
    );

    for (package_name, package_dir) in STDLIB_PACKAGES {
        let dependency_path = format!("{dependency_prefix}/{package_dir}");
        let dependency_manifest = stdlib_root
            .join("packages")
            .join(package_dir)
            .join("qlang.toml");
        assert!(
            dependencies.iter().any(|actual| {
                actual["kind"] == "local"
                    && actual["member"] == JsonValue::Null
                    && actual["package_name"] == package_name
                    && actual["dependency_path"] == dependency_path
                    && actual["manifest_path"] == json_path(&dependency_manifest)
            }),
            "{context} should expose stdlib dependency `{package_name}`: {dependencies_json}"
        );
    }
}

pub fn assert_stdlib_empty_dependents_json(
    context: &str,
    dependents_json: &JsonValue,
    request_path: &Path,
    manifest_path: &Path,
    package_name: &str,
) {
    assert_eq!(dependents_json["schema"], "ql.project.dependents.v1");
    assert_eq!(dependents_json["path"], json_path(request_path));
    assert_eq!(
        dependents_json["workspace_manifest_path"],
        json_path(manifest_path)
    );
    assert_eq!(dependents_json["package_name"], package_name);
    assert_eq!(
        dependents_json["dependents"],
        serde_json::json!([]),
        "{context} should not expose package dependents"
    );
}

pub fn assert_stdlib_status_member_targets(context: &str, member: &JsonValue) {
    for (kind, path) in [("lib", "src/lib.ql"), ("bin", "src/main.ql")] {
        assert!(
            member["targets"]
                .as_array()
                .unwrap_or_else(|| panic!("{context} should expose targets: {member}"))
                .iter()
                .any(|actual| actual["kind"] == kind && actual["path"] == path),
            "{context} should expose `{kind}` target `{path}`: {member}"
        );
    }
}

pub fn assert_stdlib_status_member_dependencies(
    context: &str,
    member: &JsonValue,
    dependency_prefix: &str,
) {
    for (package_name, package_dir) in STDLIB_PACKAGES {
        let dependency_path = format!("{dependency_prefix}/{package_dir}");
        assert!(
            member["dependencies"]
                .as_array()
                .unwrap_or_else(|| panic!("{context} should expose dependencies: {member}"))
                .iter()
                .any(|actual| {
                    actual["kind"] == "local"
                        && actual["package_name"] == package_name
                        && actual["dependency_path"] == dependency_path
                }),
            "{context} should expose local dependency `{package_name}`: {member}"
        );
    }
}

pub fn expect_stdlib_starter_source(source: &str, context: &str) {
    for needle in [
        "use std.core.clamp as clamp",
        "use std.core.sum as sum",
        "use std.array.at as at",
        "use std.array.contains as contains",
        "use std.array.count as count",
        "let first_value: Int = unwrap_or(at([2, 3, 4], 0), 0)",
        "use std.option.Option as Option",
        "use std.option.unwrap_or as unwrap_or",
        "use std.result.error_to_option as error_to_option",
        "use std.result.ok_or as ok_or",
        "use std.result.to_option as to_option",
        "let repeated: [Int; 3] = [1; 3]",
        "let failed: Result[Int, Int] = ok_or(missing, 7)",
    ] {
        assert!(
            source.contains(needle),
            "{context} should contain `{needle}`\n{source}"
        );
    }
    for legacy in [
        "repeat3_array",
        "reverse3_array",
        "some_int",
        "ok_int",
        "unwrap_result_or as result_unwrap_result_or",
        "repeat_array",
        "at_array_or",
        "sum_int_array",
        "clamp_int",
        "option_some",
    ] {
        assert!(
            !source.contains(legacy),
            "{context} should not contain legacy API `{legacy}`\n{source}"
        );
    }
}

pub fn expect_stdlib_starter_main_source(source: &str, context: &str) {
    for needle in [
        "use std.array.all as all",
        "use std.array.contains as contains",
        "use std.option.unwrap_or as unwrap_or",
        "use std.result.to_option as to_option",
        "use std.result.unwrap_ok_or as unwrap_ok_or",
        "let repeated_false: [Bool; 3] = [false; 3]",
        "let repeated_enabled: [Bool; 3] = [unwrap_or(enabled, false); 3]",
    ] {
        assert!(
            source.contains(needle),
            "{context} should contain `{needle}`\n{source}"
        );
    }
    for legacy in [
        "repeat3_array",
        "reverse3_array",
        "some_bool",
        "ok_bool",
        "repeat_array",
        "all_bool_array",
        "option_unwrap_or",
    ] {
        assert!(
            !source.contains(legacy),
            "{context} should not contain legacy API `{legacy}`\n{source}"
        );
    }
}

pub fn expect_stdlib_starter_smoke_source(source: &str, context: &str) {
    for needle in [
        "use std.array.len as len",
        "use std.array.reverse as reverse",
        "use std.core.sum as sum",
        "use std.result.ok_or as ok_or",
        "use std.result.to_option as to_option",
        "use std.test.assert_eq as assert_eq",
        "use std.test.assert_err as assert_err",
        "use std.test.assert_none as assert_none",
        "use std.test.assert_ok as assert_ok",
        "use std.test.assert_some as assert_some",
        "let repeated: [Int; 3] = [2; 3]",
        "let reversed: [Int; 3] = reverse(numbers)",
        "let result_value: Result[Int, Int] = ok_or(option_value, 9)",
        "let failed: Result[Int, Int] = ok_or(missing, 4)",
        "let total = clamp(unwrap_or(to_option(result_value), 0), 0, 10)",
        "if assert_eq(total, 6) != 0 { return 1 }",
        "if assert_some(option_value) != 0 { return 7 }",
        "if assert_none(missing) != 0 { return 8 }",
        "if assert_ok(result_value) != 0 { return 9 }",
        "if assert_err(failed) != 0 { return 10 }",
        "if assert_none(option_value) != 1 { return 11 }",
        "if assert_some(missing) != 1 { return 12 }",
        "if assert_ok(failed) != 1 { return 13 }",
        "if assert_err(result_value) != 1 { return 14 }",
        "return assert_eq(total, 6)",
    ] {
        assert!(
            source.contains(needle),
            "{context} should contain `{needle}`\n{source}"
        );
    }
    assert!(
        !source.contains("result_error_to_option"),
        "{context} should not use conversion-only result assertions\n{source}"
    );
    for legacy in [
        "repeat3_array",
        "reverse3_array",
        "some_int",
        "ok_int",
        "expect_status_ok",
        "expect_",
    ] {
        assert!(
            !source.contains(legacy),
            "{context} should not contain legacy API `{legacy}`\n{source}"
        );
    }
}

pub fn expect_stdlib_starter_interface(source: &str, package_name: &str, context: &str) {
    for needle in &[
        "// qlang interface v1".to_owned(),
        format!("// package: {package_name}"),
        "// source: src/lib.ql".to_owned(),
        "use std.array.at as at".to_owned(),
        "use std.option.Option as Option".to_owned(),
        "use std.result.Result as Result".to_owned(),
        "use std.result.ok_or as ok_or".to_owned(),
        "pub fn run() -> Int".to_owned(),
    ] {
        assert!(
            source.contains(needle),
            "{context} should contain `{needle}`\n{source}"
        );
    }
    for legacy in [
        "repeat3_array",
        "reverse3_array",
        "some_int",
        "ok_int",
        "repeat_array",
        "result_ok_or",
    ] {
        assert!(
            !source.contains(legacy),
            "{context} should not contain legacy API `{legacy}`\n{source}"
        );
    }
}

pub fn expect_emit_interface_check_ok(
    case_name: &str,
    workspace_root: &Path,
    project_root: &Path,
    package_name: Option<&str>,
    interface_path: &Path,
    description: &str,
) {
    let mut command = ql_command(workspace_root);
    command
        .args(["project", "emit-interface", "--check"])
        .arg(project_root);
    if let Some(package_name) = package_name {
        command.args(["--package", package_name]);
    }
    let output = run_command_capture(&mut command, description);
    let (stdout, stderr) = expect_success(
        case_name,
        "emit interface check initialized scaffold",
        &output,
    )
    .unwrap();
    expect_empty_stderr(
        case_name,
        "emit interface check initialized scaffold",
        &stderr,
    )
    .unwrap();
    expect_stdout_contains_all(
        case_name,
        &stdout.replace('\\', "/"),
        &[&format!(
            "ok interface: {}",
            interface_path.display().to_string().replace('\\', "/")
        )],
    )
    .unwrap();
}

pub fn assert_stdlib_dependency_build_targets(context: &str, build_json: &JsonValue) {
    let built_targets = build_json["built_targets"]
        .as_array()
        .unwrap_or_else(|| panic!("{context} should expose built targets: {build_json}"));
    for package_name in [
        "std.array",
        "std.core",
        "std.option",
        "std.result",
        "std.test",
    ] {
        assert!(
            built_targets.iter().any(|target| {
                target["package_name"] == package_name
                    && target["dependency_only"] == true
                    && target["kind"] == "lib"
                    && target["selected"] == false
            }),
            "{context} should include dependency target `{package_name}`: {build_json}"
        );
    }
}

pub fn assert_build_json_includes_target(
    context: &str,
    build_json: &JsonValue,
    expected: JsonValue,
) {
    let built_targets = build_json["built_targets"]
        .as_array()
        .unwrap_or_else(|| panic!("{context} should expose built targets: {build_json}"));
    assert!(
        built_targets.iter().any(|target| target == &expected),
        "{context} should include target {expected}: {build_json}"
    );
}

fn normalize_cli_json_path(path: &str) -> String {
    let normalized = path.replace('\\', "/");
    normalized
        .strip_prefix("//?/")
        .unwrap_or(&normalized)
        .to_owned()
}

fn repo_stdlib_artifact_path(
    stdlib_root: &Path,
    package_dir: &str,
    kind: &str,
    stem: &str,
) -> String {
    let root = stdlib_root.join(package_dir).join("target/ql/debug");
    let path = match kind {
        "staticlib" => static_library_output_path(&root, stem),
        "exe" => executable_output_path(&root, stem),
        "llvm-ir" => root.join(format!("{stem}.ll")),
        _ => panic!("unsupported stdlib artifact kind `{kind}`"),
    };
    json_path(&path)
}

pub fn assert_repo_stdlib_check_json(
    context: &str,
    check_json: &JsonValue,
    stdlib_root: &Path,
    sync_interfaces: bool,
    written_interfaces: &[PathBuf],
) {
    assert_eq!(check_json["schema"], "ql.check.v1");
    assert_eq!(check_json["scope"], "workspace");
    assert_eq!(check_json["status"], "ok");
    assert_eq!(
        check_json["project_manifest_path"],
        json_path(&stdlib_root.join("qlang.toml"))
    );
    assert_eq!(check_json["diagnostic_files"], serde_json::json!([]));
    assert_eq!(check_json["failing_manifests"], serde_json::json!([]));
    assert_eq!(check_json["sync_interfaces"], sync_interfaces);
    assert_eq!(
        check_json["checked_files"],
        json_path_list(&repo_stdlib_checked_files(stdlib_root)),
        "{context} should check every stdlib package/example source"
    );
    assert_eq!(
        check_json["loaded_interfaces"],
        json_path_list(&repo_stdlib_loaded_interfaces(stdlib_root)),
        "{context} should report loaded stdlib dependency interfaces in traversal order"
    );
    let actual_written_interfaces = check_json["written_interfaces"]
        .as_array()
        .unwrap_or_else(|| panic!("{context} should report written interface paths as an array"))
        .iter()
        .map(|path| {
            normalize_cli_json_path(
                path.as_str()
                    .unwrap_or_else(|| panic!("{context} should report string interface paths")),
            )
        })
        .collect::<Vec<_>>();
    let expected_written_interfaces = written_interfaces
        .iter()
        .map(|path| normalize_cli_json_path(&json_path(path)))
        .collect::<Vec<_>>();
    assert_eq!(
        actual_written_interfaces, expected_written_interfaces,
        "{context} should report synchronized interface artifacts"
    );
}

pub fn assert_repo_stdlib_starter_check_json(
    context: &str,
    check_json: &JsonValue,
    stdlib_root: &Path,
) {
    assert_eq!(check_json["schema"], "ql.check.v1");
    assert_eq!(check_json["scope"], "workspace");
    assert_eq!(check_json["status"], "ok");
    assert_eq!(
        check_json["project_manifest_path"],
        json_path(&stdlib_root.join("qlang.toml"))
    );
    assert_eq!(check_json["diagnostic_files"], serde_json::json!([]));
    assert_eq!(check_json["failing_manifests"], serde_json::json!([]));
    assert_eq!(check_json["sync_interfaces"], false);
    assert_eq!(check_json["written_interfaces"], serde_json::json!([]));
    let starter_member = repo_stdlib_member_of_package(stdlib_root, "stdlib.starter");
    // The selected package is checked on its own; only its direct dependency
    // interfaces are loaded (a dependency's own dependencies are not loaded
    // transitively), so the expected set follows the starter's package
    // references.
    let starter_sources: Vec<String> = repo_stdlib_member_targets(stdlib_root, &starter_member)
        .into_iter()
        .map(|(_, path)| json_path(&stdlib_root.join(&starter_member).join(path)))
        .collect();
    assert_eq!(
        check_json["checked_files"],
        serde_json::json!(starter_sources),
        "{context} should check only the selected starter package sources"
    );
    let mut dependency_interfaces: Vec<String> =
        repo_stdlib_direct_dependencies(stdlib_root, &starter_member)
            .into_iter()
            .map(|(member, package_name)| {
                json_path(&stdlib_root.join(member).join(format!("{package_name}.qi")))
            })
            .collect();
    dependency_interfaces.sort();
    let mut loaded_interfaces: Vec<String> = check_json["loaded_interfaces"]
        .as_array()
        .unwrap_or_else(|| panic!("{context} should load dependency interfaces: {check_json}"))
        .iter()
        .map(|path| {
            path.as_str()
                .unwrap_or_else(|| panic!("{context} should report string interface paths"))
                .to_owned()
        })
        .collect();
    loaded_interfaces.sort();
    assert_eq!(
        loaded_interfaces, dependency_interfaces,
        "{context} should load the starter dependency interfaces"
    );
}

pub fn assert_repo_stdlib_status_json(context: &str, status_json: &JsonValue, stdlib_root: &Path) {
    assert_eq!(status_json["schema"], "ql.project.status.v1");
    assert_eq!(status_json["kind"], "workspace");
    assert_eq!(status_json["status"], "ok");
    assert_eq!(status_json["path"], json_path(stdlib_root));
    assert_eq!(
        status_json["project_manifest_path"],
        json_path(&stdlib_root.join("qlang.toml"))
    );

    let members = status_json["members"]
        .as_array()
        .unwrap_or_else(|| panic!("{context} should expose workspace members: {status_json}"));
    assert_repo_stdlib_members_report_every_declared_member(
        context,
        members.iter().map(|member| {
            member["member"]
                .as_str()
                .unwrap_or_else(|| panic!("{context} should report member paths: {member}"))
        }),
        stdlib_root,
    );

    for member in members {
        let member_path = member["member"]
            .as_str()
            .unwrap_or_else(|| panic!("{context} should report a member path: {member}"));
        let package_name = stdlib_member_package_name(stdlib_root, member_path);
        assert_eq!(member["package_name"], package_name.as_str());
        assert_eq!(
            member["interface"]["path"],
            json_path(
                &stdlib_root
                    .join(member_path)
                    .join(format!("{package_name}.qi"))
            )
        );
        assert_eq!(member["interface"]["status"], "valid");
        assert_eq!(member["interface"]["detail"], JsonValue::Null);
        assert_eq!(member["interface"]["stale_reasons"], serde_json::json!([]));
    }
}

pub fn assert_repo_stdlib_starter_status_json(
    context: &str,
    status_json: &JsonValue,
    stdlib_root: &Path,
) {
    assert_eq!(status_json["schema"], "ql.project.status.v1");
    assert_eq!(status_json["kind"], "workspace");
    assert_eq!(status_json["status"], "ok");
    assert_eq!(status_json["path"], json_path(stdlib_root));
    assert_eq!(
        status_json["project_manifest_path"],
        json_path(&stdlib_root.join("qlang.toml"))
    );

    let members = status_json["members"].as_array().unwrap_or_else(|| {
        panic!("{context} should expose selected workspace member: {status_json}")
    });
    assert_eq!(
        members.len(),
        1,
        "{context} should expose only the selected starter member"
    );
    let starter_member = repo_stdlib_member_of_package(stdlib_root, "stdlib.starter");
    let starter = &members[0];
    assert_eq!(starter["member"], starter_member.as_str());
    assert_eq!(starter["package_name"], "stdlib.starter");
    assert_eq!(
        starter["manifest_path"],
        json_path(&stdlib_root.join(&starter_member).join("qlang.toml"))
    );
    assert_eq!(
        starter["interface"]["path"],
        json_path(&stdlib_root.join(&starter_member).join("stdlib.starter.qi"))
    );
    assert_eq!(starter["interface"]["status"], "valid");
    assert_eq!(starter["interface"]["detail"], JsonValue::Null);
    assert_eq!(starter["interface"]["stale_reasons"], serde_json::json!([]));
    assert_eq!(
        starter["targets"],
        serde_json::json!(
            repo_stdlib_member_targets(stdlib_root, &starter_member)
                .into_iter()
                .map(|(kind, path)| serde_json::json!({ "kind": kind, "path": path }))
                .collect::<Vec<_>>()
        )
    );

    let dependencies = starter["dependencies"]
        .as_array()
        .unwrap_or_else(|| panic!("{context} should expose starter dependencies: {status_json}"));
    let expected_dependencies = repo_stdlib_starter_dependencies(stdlib_root);
    assert_eq!(
        dependencies.len(),
        expected_dependencies.len(),
        "{context} should expose every starter dependency"
    );
    for (package_name, dependency_path) in &expected_dependencies {
        let member = dependency_path.trim_start_matches("../../");
        assert!(
            dependencies.iter().any(|actual| {
                actual["kind"] == "workspace"
                    && actual["package_name"] == package_name.as_str()
                    && actual["member"] == member
                    && actual["dependency_path"] == dependency_path.as_str()
                    && actual["manifest_path"]
                        == json_path(&stdlib_root.join(member).join("qlang.toml"))
            }),
            "{context} should expose dependency `{package_name}`: {status_json}"
        );
    }
}

pub fn assert_repo_stdlib_graph_json(context: &str, graph_json: &JsonValue, stdlib_root: &Path) {
    assert_eq!(graph_json["schema"], "ql.project.graph.v1");
    assert_eq!(
        graph_json["manifest_path"],
        json_path(&stdlib_root.join("qlang.toml"))
    );
    assert_eq!(graph_json["package_name"], JsonValue::Null);
    assert_eq!(graph_json["interface"], JsonValue::Null);
    assert_eq!(graph_json["references"], serde_json::json!([]));
    assert_eq!(graph_json["reference_interfaces"], serde_json::json!([]));
    assert_repo_stdlib_members_report_every_declared_member(
        context,
        graph_json["workspace_members"]
            .as_array()
            .unwrap_or_else(|| panic!("{context} should expose workspace members: {graph_json}"))
            .iter()
            .map(|member| {
                member
                    .as_str()
                    .unwrap_or_else(|| panic!("{context} should report member paths: {member}"))
            }),
        stdlib_root,
    );

    let packages = graph_json["workspace_packages"]
        .as_array()
        .unwrap_or_else(|| panic!("{context} should expose workspace packages: {graph_json}"));
    let declared_members = repo_stdlib_members(stdlib_root);
    assert_eq!(
        packages.len(),
        declared_members.len(),
        "{context} should expose every stdlib workspace package"
    );
    for member in &declared_members {
        let package_name = stdlib_member_package_name(stdlib_root, member);
        let package = packages
            .iter()
            .find(|actual| actual["package_name"] == package_name.as_str())
            .unwrap_or_else(|| {
                panic!("{context} should expose workspace package `{package_name}`")
            });
        assert_eq!(package["member"], member.as_str());
        // `ql project graph` reports a workspace package's interface path
        // relative to the member, unlike `ql project status`.
        assert_eq!(
            package["interface"]["path"],
            format!("{member}/{package_name}.qi")
        );
        assert_eq!(package["interface"]["status"], "valid");
        assert_eq!(package["interface"]["detail"], JsonValue::Null);
        assert_eq!(package["interface"]["stale_reasons"], serde_json::json!([]));
    }

    let starter = packages
        .iter()
        .find(|actual| actual["package_name"] == "stdlib.starter")
        .unwrap_or_else(|| panic!("{context} should expose the stdlib starter package"));
    assert_eq!(starter["member"], "examples/starter");
    assert_eq!(
        starter["interface"]["path"],
        "examples/starter/stdlib.starter.qi"
    );
    assert_eq!(starter["interface"]["status"], "valid");
    assert_eq!(starter["interface"]["detail"], JsonValue::Null);
    assert_eq!(starter["interface"]["stale_reasons"], serde_json::json!([]));
    assert_eq!(
        starter["references"],
        serde_json::json!(repo_stdlib_starter_references(stdlib_root))
    );
    for (package_name, reference) in repo_stdlib_starter_dependencies(stdlib_root) {
        let references = starter["reference_interfaces"]
            .as_array()
            .unwrap_or_else(|| panic!("{context} should expose starter reference interfaces"));
        assert!(
            references.iter().any(|actual| {
                actual["package_name"] == package_name.as_str()
                    && actual["reference"] == reference.as_str()
                    && actual["status"] == "valid"
                    && actual["detail"] == JsonValue::Null
                    && actual["stale_reasons"] == serde_json::json!([])
                    && actual["transitive_reference_failures"]["count"] == 0
                    && actual["transitive_reference_failures"]["first_failure"] == JsonValue::Null
            }),
            "{context} should expose valid starter dependency `{package_name}`: {graph_json}"
        );
    }
    assert_eq!(
        starter["reference_interfaces"]
            .as_array()
            .map(Vec::len)
            .unwrap_or_default(),
        repo_stdlib_starter_dependencies(stdlib_root).len(),
        "{context} should expose exactly the starter's declared dependency interfaces"
    );
}

pub fn assert_repo_stdlib_starter_graph_json(
    context: &str,
    graph_json: &JsonValue,
    stdlib_root: &Path,
) {
    assert_eq!(graph_json["schema"], "ql.project.graph.v1");
    let starter_member = repo_stdlib_member_of_package(stdlib_root, "stdlib.starter");
    assert_eq!(
        graph_json["manifest_path"],
        json_path(&stdlib_root.join(&starter_member).join("qlang.toml"))
    );
    assert_eq!(graph_json["package_name"], "stdlib.starter");
    assert_eq!(graph_json["interface"]["path"], "stdlib.starter.qi");
    assert_eq!(graph_json["interface"]["status"], "valid");
    assert_eq!(graph_json["interface"]["detail"], JsonValue::Null);
    assert_eq!(
        graph_json["interface"]["stale_reasons"],
        serde_json::json!([])
    );
    assert_eq!(graph_json["workspace_members"], serde_json::json!([]));
    assert_eq!(graph_json["workspace_packages"], serde_json::json!([]));
    assert_eq!(
        graph_json["references"],
        serde_json::json!(repo_stdlib_starter_references(stdlib_root))
    );

    let reference_interfaces = graph_json["reference_interfaces"]
        .as_array()
        .unwrap_or_else(|| panic!("{context} should expose reference interfaces: {graph_json}"));
    let expected_references = repo_stdlib_starter_dependencies(stdlib_root);
    assert_eq!(
        reference_interfaces.len(),
        expected_references.len(),
        "{context} should expose every starter reference interface"
    );
    for (package_name, reference) in &expected_references {
        let dependency_member = reference.trim_start_matches("../../");
        assert!(
            reference_interfaces.iter().any(|actual| {
                actual["package_name"] == package_name.as_str()
                    && actual["reference"] == reference.as_str()
                    && actual["manifest_path"]
                        == json_path(&Path::new(dependency_member).join("qlang.toml"))
                    && actual["path"]
                        == json_path(
                            &Path::new(dependency_member).join(format!("{package_name}.qi")),
                        )
                    && actual["status"] == "valid"
                    && actual["detail"] == JsonValue::Null
                    && actual["stale_reasons"] == serde_json::json!([])
                    && actual["transitive_reference_failures"]["count"] == 0
                    && actual["transitive_reference_failures"]["first_failure"] == JsonValue::Null
            }),
            "{context} should expose valid starter reference interface `{package_name}`: {graph_json}"
        );
    }
}

pub fn assert_repo_stdlib_starter_targets_json(
    context: &str,
    targets_json: &JsonValue,
    stdlib_root: &Path,
) {
    assert_eq!(targets_json["schema"], "ql.project.targets.v1");
    let starter_member = repo_stdlib_member_of_package(stdlib_root, "stdlib.starter");
    assert_eq!(
        targets_json["members"],
        serde_json::json!([
            {
                "manifest_path": json_path(&stdlib_root.join(&starter_member).join("qlang.toml")),
                "package_name": "stdlib.starter",
                "targets": repo_stdlib_member_targets(stdlib_root, &starter_member)
                    .into_iter()
                    .map(|(kind, path)| serde_json::json!({ "kind": kind, "path": path }))
                    .collect::<Vec<_>>(),
            }
        ]),
        "{context} should expose only the selected starter targets"
    );
}

pub fn assert_repo_stdlib_build_json(context: &str, build_json: &JsonValue, stdlib_root: &Path) {
    assert_eq!(build_json["schema"], "ql.build.v1");
    assert_eq!(build_json["scope"], "project");
    assert_eq!(build_json["path"], json_path(stdlib_root));
    assert_eq!(
        build_json["project_manifest_path"],
        json_path(&stdlib_root.join("qlang.toml"))
    );
    assert_eq!(build_json["requested_emit"], "llvm-ir");
    assert_eq!(build_json["requested_profile"], "debug");
    assert_eq!(build_json["profile_overridden"], false);
    assert_eq!(build_json["emit_interface"], false);
    assert_eq!(build_json["status"], "ok");
    assert_eq!(build_json["failure"], JsonValue::Null);

    let members = repo_stdlib_packages(stdlib_root);
    let interfaces = build_json["interfaces"]
        .as_array()
        .unwrap_or_else(|| panic!("{context} should expose interface writes: {build_json}"));
    assert_eq!(
        interfaces.len(),
        members.len(),
        "{context} should rewrite every stdlib interface"
    );
    for (member, package_name) in &members {
        assert!(
            interfaces.iter().any(|actual| {
                actual["manifest_path"] == json_path(&stdlib_root.join(member).join("qlang.toml"))
                    && actual["package_name"] == package_name.as_str()
                    && actual["path"]
                        == json_path(&stdlib_root.join(member).join(format!("{package_name}.qi")))
                    && actual["selected"] == true
                    && actual["status"] == "wrote"
            }),
            "{context} should report interface write for `{package_name}`: {build_json}"
        );
    }

    let built_targets = build_json["built_targets"]
        .as_array()
        .unwrap_or_else(|| panic!("{context} should expose built targets: {build_json}"));
    let mut expected_built_targets = 0usize;
    for (member, package_name) in &members {
        for (kind, path) in repo_stdlib_member_targets(stdlib_root, member) {
            let (emit, artifact_kind, stem) = match kind.as_str() {
                "lib" => ("staticlib", "staticlib", "lib"),
                "bin" => ("llvm-ir", "llvm-ir", "main"),
                other => panic!("unexpected stdlib target kind `{other}` for `{package_name}`"),
            };
            expected_built_targets += 1;
            assert!(
                built_targets.iter().any(|actual| {
                    actual["manifest_path"]
                        == json_path(&stdlib_root.join(member).join("qlang.toml"))
                        && actual["package_name"] == package_name.as_str()
                        && actual["selected"] == true
                        && actual["dependency_only"] == false
                        && actual["kind"] == kind.as_str()
                        && actual["path"] == path.as_str()
                        && actual["emit"] == emit
                        && actual["profile"] == "debug"
                        && actual["artifact_path"]
                            == repo_stdlib_artifact_path(stdlib_root, member, artifact_kind, stem)
                        && actual["c_header_path"] == JsonValue::Null
                }),
                "{context} should build `{kind}` target of `{package_name}`: {build_json}"
            );
        }
    }
    assert_eq!(
        built_targets.len(),
        expected_built_targets,
        "{context} should build every stdlib target"
    );
}

pub fn assert_repo_stdlib_starter_build_json(
    context: &str,
    build_json: &JsonValue,
    stdlib_root: &Path,
) {
    assert_eq!(build_json["schema"], "ql.build.v1");
    assert_eq!(build_json["scope"], "project");
    assert_eq!(build_json["path"], json_path(stdlib_root));
    assert_eq!(
        build_json["project_manifest_path"],
        json_path(&stdlib_root.join("qlang.toml"))
    );
    assert_eq!(build_json["requested_emit"], "llvm-ir");
    assert_eq!(build_json["requested_profile"], "debug");
    assert_eq!(build_json["profile_overridden"], false);
    assert_eq!(build_json["emit_interface"], false);
    assert_eq!(build_json["status"], "ok");
    assert_eq!(build_json["failure"], JsonValue::Null);

    let starter_member = repo_stdlib_member_of_package(stdlib_root, "stdlib.starter");
    assert_eq!(
        build_json["interfaces"],
        serde_json::json!([
            {
                "manifest_path": json_path(&stdlib_root.join(&starter_member).join("qlang.toml")),
                "package_name": "stdlib.starter",
                "path": json_path(&stdlib_root.join(&starter_member).join("stdlib.starter.qi")),
                "selected": true,
                "status": "wrote",
            }
        ]),
        "{context} should write only the selected starter interface"
    );

    let built_targets = build_json["built_targets"]
        .as_array()
        .unwrap_or_else(|| panic!("{context} should expose built targets: {build_json}"));
    // The selected package is built together with its dependency closure, so both
    // sets come from the manifests rather than a fixed package list.
    let dependency_closure = repo_stdlib_dependency_closure(stdlib_root, &starter_member);
    let starter_targets = repo_stdlib_member_targets(stdlib_root, &starter_member);
    assert_eq!(
        built_targets.len(),
        dependency_closure.len() + starter_targets.len(),
        "{context} should build the selected starter plus dependency closure"
    );
    for (package_dir, package_name) in &dependency_closure {
        assert!(
            built_targets.iter().any(|actual| {
                actual["manifest_path"]
                    == json_path(&stdlib_root.join(package_dir).join("qlang.toml"))
                    && actual["package_name"] == package_name.as_str()
                    && actual["selected"] == false
                    && actual["dependency_only"] == true
                    && actual["kind"] == "lib"
                    && actual["path"] == "src/lib.ql"
                    && actual["emit"] == "staticlib"
                    && actual["profile"] == "debug"
                    && actual["artifact_path"]
                        == repo_stdlib_artifact_path(stdlib_root, package_dir, "staticlib", "lib")
                    && actual["c_header_path"] == JsonValue::Null
            }),
            "{context} should build dependency-only target for `{package_name}`: {build_json}"
        );
    }
    for (kind, path) in &starter_targets {
        let (emit, artifact_kind, stem) = match kind.as_str() {
            "lib" => ("staticlib", "staticlib", "lib"),
            "bin" => ("llvm-ir", "llvm-ir", "main"),
            other => panic!("unexpected starter target kind `{other}`"),
        };
        assert!(
            built_targets.iter().any(|actual| {
                actual["manifest_path"]
                    == json_path(&stdlib_root.join(&starter_member).join("qlang.toml"))
                    && actual["package_name"] == "stdlib.starter"
                    && actual["selected"] == true
                    && actual["dependency_only"] == false
                    && actual["kind"] == kind.as_str()
                    && actual["path"] == path.as_str()
                    && actual["emit"] == emit
                    && actual["profile"] == "debug"
                    && actual["artifact_path"]
                        == repo_stdlib_artifact_path(
                            stdlib_root,
                            &starter_member,
                            artifact_kind,
                            stem,
                        )
                    && actual["c_header_path"] == JsonValue::Null
            }),
            "{context} should build selected starter `{kind}` target: {build_json}"
        );
    }
}

pub fn assert_repo_stdlib_run_json(context: &str, run_json: &JsonValue, stdlib_root: &Path) {
    assert_eq!(run_json["schema"], "ql.run.v1");
    assert_eq!(run_json["scope"], "project");
    assert_eq!(run_json["path"], json_path(stdlib_root));
    assert_eq!(
        run_json["project_manifest_path"],
        json_path(&stdlib_root.join("qlang.toml"))
    );
    assert_eq!(run_json["requested_profile"], "debug");
    assert_eq!(run_json["profile_overridden"], false);
    assert_eq!(run_json["program_args"], serde_json::json!([]));
    assert_eq!(run_json["status"], "completed");
    assert_eq!(run_json["failure"], JsonValue::Null);
    assert_eq!(
        run_json["built_target"],
        serde_json::json!({
            "manifest_path": json_path(&stdlib_root.join("examples/starter/qlang.toml")),
            "package_name": "stdlib.starter",
            "selected": true,
            "dependency_only": false,
            "kind": "bin",
            "path": "src/main.ql",
            "emit": "exe",
            "profile": "debug",
            "artifact_path": repo_stdlib_artifact_path(
                stdlib_root,
                "examples/starter",
                "exe",
                "main"
            ),
            "c_header_path": JsonValue::Null,
        }),
        "{context} should run the stdlib starter executable"
    );
    assert_eq!(
        run_json["execution"],
        serde_json::json!({
            "exit_code": 0,
            "stdout": "",
            "stderr": "",
        })
    );
}

pub fn assert_repo_stdlib_starter_test_json(
    context: &str,
    test_json: &JsonValue,
    stdlib_root: &Path,
) {
    assert_eq!(
        test_json,
        &serde_json::json!({
            "schema": "ql.test.v1",
            "path": json_path(stdlib_root),
            "requested_profile": "debug",
            "profile_overridden": false,
            "package_name": "stdlib.starter",
            "filter": JsonValue::Null,
            "list_only": false,
            "status": "ok",
            "discovered_total": 1,
            "selected_total": 1,
            "targets": [
                {
                    "path": "examples/starter/tests/smoke.ql",
                    "kind": "smoke",
                    "profile": "debug",
                },
            ],
            "passed": 1,
            "failed": 0,
            "failures": [],
        }),
        "{context} should keep a stable starter test json contract"
    );
}

pub fn assert_repo_stdlib_targets_json(
    context: &str,
    targets_json: &JsonValue,
    stdlib_root: &Path,
) {
    assert_eq!(targets_json["schema"], "ql.project.targets.v1");
    let members = targets_json["members"]
        .as_array()
        .unwrap_or_else(|| panic!("{context} should expose target members: {targets_json}"));
    // Derived from the workspace manifest the CLI itself reads, so a package added
    // to the repo's stdlib never leaves a stale member count behind here.
    let expected_members = repo_stdlib_packages(stdlib_root);
    assert_eq!(
        members.len(),
        expected_members.len(),
        "{context} should expose every stdlib target member"
    );

    for (member_path, package_name) in &expected_members {
        let expected_targets = repo_stdlib_member_targets(stdlib_root, member_path);
        let member = members
            .iter()
            .find(|actual| actual["package_name"] == package_name.as_str())
            .unwrap_or_else(|| panic!("{context} should expose targets for `{package_name}`"));
        assert_eq!(
            member["manifest_path"],
            json_path(&stdlib_root.join(member_path).join("qlang.toml"))
        );
        let targets = member["targets"]
            .as_array()
            .unwrap_or_else(|| panic!("{context} should expose targets for `{package_name}`"));
        assert_eq!(
            targets.len(),
            expected_targets.len(),
            "{context} should expose expected target count for `{package_name}`"
        );
        for (kind, path) in &expected_targets {
            assert!(
                targets.iter().any(
                    |actual| actual["kind"] == kind.as_str() && actual["path"] == path.as_str()
                ),
                "{context} should expose `{kind}` target `{path}` for `{package_name}`: {targets_json}"
            );
        }
    }
}

pub fn assert_repo_stdlib_starter_run_list_json(
    context: &str,
    targets_json: &JsonValue,
    stdlib_root: &Path,
) {
    assert_eq!(targets_json["schema"], "ql.project.targets.v1");
    let starter_member = repo_stdlib_member_of_package(stdlib_root, "stdlib.starter");
    assert_eq!(
        targets_json["members"],
        serde_json::json!([
            {
                "manifest_path": json_path(&stdlib_root.join(&starter_member).join("qlang.toml")),
                "package_name": "stdlib.starter",
                "targets": repo_stdlib_member_runnable_targets(stdlib_root, &starter_member)
                    .into_iter()
                    .map(|(kind, path)| serde_json::json!({ "kind": kind, "path": path }))
                    .collect::<Vec<_>>(),
            }
        ]),
        "{context} should expose only the selected starter runnable target"
    );
}

pub fn assert_repo_stdlib_run_list_json(
    context: &str,
    targets_json: &JsonValue,
    stdlib_root: &Path,
) {
    assert_eq!(targets_json["schema"], "ql.project.targets.v1");
    let members = targets_json["members"].as_array().unwrap_or_else(|| {
        panic!("{context} should expose runnable target members: {targets_json}")
    });
    // Every member is listed; only those with a runnable target carry one.
    let expected_members = repo_stdlib_packages(stdlib_root);
    assert_eq!(
        members.len(),
        expected_members.len(),
        "{context} should expose every stdlib workspace member"
    );

    for (member_path, package_name) in &expected_members {
        let expected_targets = repo_stdlib_member_runnable_targets(stdlib_root, member_path);
        let member = members
            .iter()
            .find(|actual| actual["package_name"] == package_name.as_str())
            .unwrap_or_else(|| panic!("{context} should expose run-list member `{package_name}`"));
        assert_eq!(
            member["manifest_path"],
            json_path(&stdlib_root.join(member_path).join("qlang.toml"))
        );
        let targets = member["targets"].as_array().unwrap_or_else(|| {
            panic!("{context} should expose runnable targets for `{package_name}`")
        });
        assert_eq!(
            targets.len(),
            expected_targets.len(),
            "{context} should expose runnable target count for `{package_name}`"
        );
        for (kind, path) in &expected_targets {
            assert!(
                targets.iter().any(
                    |actual| actual["kind"] == kind.as_str() && actual["path"] == path.as_str()
                ),
                "{context} should expose runnable `{kind}` target `{path}` for `{package_name}`: {targets_json}"
            );
        }
    }
}

pub fn assert_repo_stdlib_test_list_json(
    context: &str,
    test_json: &JsonValue,
    stdlib_root: &Path,
    package_name: Option<&str>,
    expected_targets: &[impl AsRef<str>],
) {
    assert_eq!(test_json["schema"], "ql.test.v1");
    assert_eq!(test_json["path"], json_path(stdlib_root));
    assert_eq!(test_json["requested_profile"], "debug");
    assert_eq!(test_json["profile_overridden"], false);
    match package_name {
        Some(package_name) => assert_eq!(test_json["package_name"], package_name),
        None => assert_eq!(test_json["package_name"], JsonValue::Null),
    }
    assert_eq!(test_json["filter"], JsonValue::Null);
    assert_eq!(test_json["list_only"], true);
    assert_eq!(test_json["status"], "listed");
    assert_eq!(
        test_json["discovered_total"],
        serde_json::json!(expected_targets.len())
    );
    assert_eq!(
        test_json["selected_total"],
        serde_json::json!(expected_targets.len())
    );
    assert_eq!(
        test_json["targets"],
        JsonValue::Array(
            expected_targets
                .iter()
                .map(|path| {
                    serde_json::json!({
                        "path": path.as_ref(),
                        "kind": "smoke",
                        "profile": "debug",
                    })
                })
                .collect()
        ),
        "{context} should list the expected stdlib smoke targets"
    );
    assert_eq!(test_json["passed"], 0);
    assert_eq!(test_json["failed"], 0);
    assert_eq!(test_json["failures"], serde_json::json!([]));
}

pub fn assert_repo_stdlib_starter_dependencies_json(
    context: &str,
    dependencies_json: &JsonValue,
    stdlib_root: &Path,
) {
    assert_eq!(dependencies_json["schema"], "ql.project.dependencies.v1");
    assert_eq!(dependencies_json["path"], json_path(stdlib_root));
    assert_eq!(
        dependencies_json["workspace_manifest_path"],
        json_path(&stdlib_root.join("qlang.toml"))
    );
    assert_eq!(dependencies_json["package_name"], "stdlib.starter");

    let dependencies = dependencies_json["dependencies"]
        .as_array()
        .unwrap_or_else(|| panic!("{context} should expose dependencies: {dependencies_json}"));
    let expected_dependencies = repo_stdlib_starter_dependencies(stdlib_root);
    assert_eq!(
        dependencies.len(),
        expected_dependencies.len(),
        "{context} should expose every stdlib starter dependency"
    );
    for (package_name, dependency_path) in &expected_dependencies {
        let member = dependency_path.trim_start_matches("../../");
        assert!(
            dependencies.iter().any(|actual| {
                actual["kind"] == "workspace"
                    && actual["package_name"] == package_name.as_str()
                    && actual["member"] == member
                    && actual["dependency_path"] == dependency_path.as_str()
                    && actual["manifest_path"]
                        == json_path(&stdlib_root.join(format!("{member}/qlang.toml")))
            }),
            "{context} should expose dependency `{package_name}`: {dependencies_json}"
        );
    }
}

pub fn assert_repo_stdlib_dependents_json(
    context: &str,
    dependents_json: &JsonValue,
    stdlib_root: &Path,
    package_name: &str,
) {
    assert_eq!(dependents_json["schema"], "ql.project.dependents.v1");
    assert_eq!(dependents_json["path"], json_path(stdlib_root));
    assert_eq!(
        dependents_json["workspace_manifest_path"],
        json_path(&stdlib_root.join("qlang.toml"))
    );
    assert_eq!(dependents_json["package_name"], package_name);
    let dependents = dependents_json["dependents"]
        .as_array()
        .unwrap_or_else(|| panic!("{context} should expose dependents: {dependents_json}"));
    // Inverted from every member's `[dependencies]` table, so a package that
    // gains a new dependent never leaves a stale expected list behind here.
    let expected_dependents = repo_stdlib_dependents(stdlib_root, package_name);
    assert_eq!(
        dependents.len(),
        expected_dependents.len(),
        "{context} should expose expected dependent count for `{package_name}`"
    );

    for (dependent_name, member_path) in &expected_dependents {
        assert!(
            dependents.iter().any(|actual| {
                actual["package_name"] == dependent_name.as_str()
                    && actual["member"] == member_path.as_str()
                    && actual["manifest_path"]
                        == json_path(&stdlib_root.join(member_path).join("qlang.toml"))
            }),
            "{context} should expose dependent `{dependent_name}`: {dependents_json}"
        );
    }
}

pub fn assert_repo_stdlib_lock_json(
    context: &str,
    lock_json: &JsonValue,
    request_path: &Path,
    stdlib_root: &Path,
    check_only: bool,
    status: &str,
) {
    assert_eq!(lock_json["schema"], "ql.project.lock.result.v1");
    assert_eq!(lock_json["path"], json_path(request_path));
    assert_eq!(
        lock_json["project_manifest_path"],
        json_path(&stdlib_root.join("qlang.toml"))
    );
    assert_eq!(
        lock_json["lockfile_path"],
        json_path(&stdlib_root.join("qlang.lock"))
    );
    assert_eq!(lock_json["check_only"], check_only);
    assert_eq!(lock_json["status"], status);
    assert_eq!(lock_json["failure"], JsonValue::Null);

    let lockfile = &lock_json["lockfile"];
    assert_eq!(lockfile["schema"], "ql.project.lock.v1");
    assert_eq!(lockfile["root"]["kind"], "workspace");
    assert_eq!(lockfile["root"]["manifest_path"], "qlang.toml");
    assert_eq!(
        lockfile["workspace_members"],
        serde_json::json!([
            // Locked workspace members (and packages below) are listed in
            // dependency order, so `std.memory` sits between its dependency
            // `std.core` and its dependent `std.array`.
            "packages/option/qlang.toml",
            "packages/core/qlang.toml",
            "packages/result/qlang.toml",
            "packages/memory/qlang.toml",
            "packages/array/qlang.toml",
            "packages/test/qlang.toml",
            "examples/starter/qlang.toml",
        ])
    );

    let packages = lockfile["packages"]
        .as_array()
        .unwrap_or_else(|| panic!("{context} should expose locked packages: {lock_json}"));
    assert_eq!(
        packages.len(),
        7,
        "{context} should lock every repo stdlib package"
    );

    for (package_name, manifest_path, dependencies, targets) in [
        (
            "std.core",
            "packages/core/qlang.toml",
            vec!["packages/option/qlang.toml"],
            vec![("lib", "packages/core/src/lib.ql")],
        ),
        (
            "std.option",
            "packages/option/qlang.toml",
            Vec::new(),
            vec![("lib", "packages/option/src/lib.ql")],
        ),
        (
            "std.result",
            "packages/result/qlang.toml",
            vec!["packages/option/qlang.toml"],
            vec![("lib", "packages/result/src/lib.ql")],
        ),
        (
            "std.array",
            "packages/array/qlang.toml",
            vec![
                "packages/core/qlang.toml",
                "packages/memory/qlang.toml",
                "packages/option/qlang.toml",
            ],
            vec![("lib", "packages/array/src/lib.ql")],
        ),
        (
            "std.memory",
            "packages/memory/qlang.toml",
            vec!["packages/core/qlang.toml"],
            vec![("lib", "packages/memory/src/lib.ql")],
        ),
        (
            "std.test",
            "packages/test/qlang.toml",
            vec![
                "packages/array/qlang.toml",
                "packages/core/qlang.toml",
                "packages/option/qlang.toml",
                "packages/result/qlang.toml",
            ],
            vec![("lib", "packages/test/src/lib.ql")],
        ),
        (
            "stdlib.starter",
            "examples/starter/qlang.toml",
            vec![
                "packages/array/qlang.toml",
                "packages/core/qlang.toml",
                "packages/option/qlang.toml",
                "packages/result/qlang.toml",
                "packages/test/qlang.toml",
            ],
            vec![
                ("lib", "examples/starter/src/lib.ql"),
                ("bin", "examples/starter/src/main.ql"),
            ],
        ),
    ] {
        let package = packages
            .iter()
            .find(|actual| actual["package_name"] == package_name)
            .unwrap_or_else(|| panic!("{context} should lock package `{package_name}`"));
        assert_eq!(package["manifest_path"], manifest_path);
        assert_eq!(package["selected"], true);
        assert_eq!(package["default_profile"], JsonValue::Null);
        assert_eq!(package["dependencies"], serde_json::json!(dependencies));
        assert_eq!(
            package["targets"],
            JsonValue::Array(
                targets
                    .iter()
                    .map(|(kind, path)| {
                        serde_json::json!({
                            "kind": *kind,
                            "path": *path,
                        })
                    })
                    .collect()
            ),
            "{context} should lock expected targets for `{package_name}`"
        );
    }
}

/// Files this fixture copies out of the repo's real `stdlib/` directory.
///
/// Deliberately fixed: the fixture models the matrix of the packages the starter
/// depends on (see `STDLIB_PACKAGES`) plus `std.memory`, which `std.array` now
/// depends on for its release gate. `std.memory` is copied as a dependency-only
/// member without tests, so the fixture's smoke-test matrix stays six tests and
/// tests keep asserting against a stable, small workspace no matter how many
/// packages the repo's own stdlib grows to.
const REPO_STDLIB_FIXTURE_FILES: [&str; 21] = [
    "packages/core/qlang.toml",
    "packages/core/src/lib.ql",
    "packages/core/tests/smoke.ql",
    "packages/array/qlang.toml",
    "packages/array/src/lib.ql",
    "packages/array/tests/smoke.ql",
    "packages/option/qlang.toml",
    "packages/option/src/lib.ql",
    "packages/option/tests/smoke.ql",
    "packages/result/qlang.toml",
    "packages/result/src/lib.ql",
    "packages/result/tests/smoke.ql",
    "packages/test/qlang.toml",
    "packages/test/src/lib.ql",
    "packages/test/tests/smoke.ql",
    "packages/memory/qlang.toml",
    "packages/memory/src/lib.ql",
    "examples/starter/qlang.toml",
    "examples/starter/src/lib.ql",
    "examples/starter/src/main.ql",
    "examples/starter/tests/smoke.ql",
];

pub fn write_repo_stdlib_fixture(temp: &TempDir, repo_root: &Path) -> PathBuf {
    let source_root = repo_root.join("stdlib");
    for relative in REPO_STDLIB_FIXTURE_FILES {
        let source_path = source_root.join(relative);
        let contents = fs::read_to_string(&source_path).unwrap_or_else(|error| {
            panic!("read stdlib fixture `{}`: {error}", source_path.display())
        });
        temp.write(&format!("stdlib/{relative}"), &contents);
    }
    let manifest = filtered_repo_stdlib_manifest(&source_root, &temp.path().join("stdlib"));
    temp.write("stdlib/qlang.toml", &manifest);
    temp.path().join("stdlib")
}

/// The repo's `stdlib/qlang.toml` is copied through a member filter.
///
/// The repo's stdlib keeps gaining packages, but `write_repo_stdlib_fixture`
/// deliberately copies only the five-package matrix this file's assertions are
/// written against. Copying the source manifest verbatim would make the temp
/// workspace declare members whose directories were never copied, so the fixture
/// would silently drift out of sync with itself. Filtering keeps the temp
/// workspace self-consistent by construction: it grows only when the copy list
/// grows, and both are derived from `REPO_STDLIB_FIXTURE_FILES`.
///
/// Every member is a quoted directory path on the single `members = [...]` line,
/// so the filter preserves the source manifest's layout, key order and quoting
/// and only drops the entries that were not copied.
fn filtered_repo_stdlib_manifest(source_root: &Path, fixture_root: &Path) -> String {
    let source_path = source_root.join("qlang.toml");
    let source = fs::read_to_string(&source_path)
        .unwrap_or_else(|error| panic!("read stdlib fixture `{}`: {error}", source_path.display()));
    let members_line = repo_stdlib_members_line(&source, &source_path);
    let kept: Vec<String> = stdlib_manifest_members(&source, &source_path)
        .into_iter()
        .filter(|member| fixture_root.join(member).is_dir())
        .map(|member| format!("\"{member}\""))
        .collect();
    let (prefix, rest) = members_line
        .split_once("members = [")
        .expect("members line should contain `members = [`");
    let (_, suffix) = rest
        .split_once(']')
        .expect("members line should close the array with `]`");
    let filtered_line = format!("{prefix}members = [{}]{suffix}", kept.join(", "));
    // Replace only the `members` line, so `[workspace]` above it, the key
    // order and the file's line endings stay exactly as the source has them.
    source.replacen(members_line, &filtered_line, 1)
}

/// A stdlib root resolved for filesystem access.
///
/// Tests over the repo's own stdlib request it as the workspace-relative path
/// `stdlib`, so reading it needs the workspace root prepended; a fixture root is
/// already absolute and is used as given.
fn repo_stdlib_root(stdlib_root: &Path) -> PathBuf {
    if stdlib_root.is_absolute() {
        stdlib_root.to_path_buf()
    } else {
        workspace_root().join(stdlib_root)
    }
}

/// The single `members = [...]` line of a stdlib workspace manifest.
fn repo_stdlib_members_line<'source>(source: &'source str, source_path: &Path) -> &'source str {
    source
        .lines()
        .find(|line| line.trim_start().starts_with("members = ["))
        .unwrap_or_else(|| {
            panic!(
                "stdlib manifest `{}` should declare a single `members = [...]` line",
                source_path.display()
            )
        })
}

/// The member paths a stdlib workspace manifest declares, in declaration order.
///
/// Tests assert against the repo's own `stdlib/qlang.toml` instead of a
/// hardcoded member list, so adding a package to the repo's stdlib cannot leave
/// a stale expectation behind in the suite.
fn stdlib_manifest_members(source: &str, source_path: &Path) -> Vec<String> {
    let members_line = repo_stdlib_members_line(source, source_path);
    let (_, rest) = members_line
        .split_once("members = [")
        .expect("members line should contain `members = [`");
    let (body, _) = rest
        .split_once(']')
        .expect("members line should close the array with `]`");
    let mut members = Vec::new();
    for member in body.split(',') {
        let member = member.trim();
        if member.is_empty() {
            continue;
        }
        let Some(relative) = member
            .strip_prefix('"')
            .and_then(|quoted| quoted.strip_suffix('"'))
        else {
            panic!("stdlib manifest member `{member}` should be a quoted path");
        };
        members.push(relative.to_owned());
    }
    members
}

/// The member paths the repo's own `stdlib/qlang.toml` declares.
pub fn repo_stdlib_members(stdlib_root: &Path) -> Vec<String> {
    let source_path = repo_stdlib_manifest_path(stdlib_root);
    let source = fs::read_to_string(&source_path).unwrap_or_else(|error| {
        panic!("read stdlib manifest `{}`: {error}", source_path.display())
    });
    stdlib_manifest_members(&source, &source_path)
}

/// Resolve a stdlib root for filesystem access.
///
/// The repo's own stdlib is requested by the tests as the workspace-relative
/// path `stdlib`, so reading it needs the workspace root prepended; a fixture
/// root is already absolute and is used as given.
fn repo_stdlib_manifest_path(stdlib_root: &Path) -> PathBuf {
    let root = if stdlib_root.is_absolute() {
        stdlib_root.to_path_buf()
    } else {
        workspace_root().join(stdlib_root)
    };
    root.join("qlang.toml")
}

/// The `[package].name` of a stdlib workspace member.
fn stdlib_member_package_name(stdlib_root: &Path, member: &str) -> String {
    let manifest_path = repo_stdlib_manifest_path(&stdlib_root.join(member));
    let manifest = fs::read_to_string(&manifest_path).unwrap_or_else(|error| {
        panic!("read stdlib member `{}`: {error}", manifest_path.display())
    });
    manifest
        .lines()
        .find_map(|line| line.trim().strip_prefix("name = "))
        .map(|value| value.trim().trim_matches('"').to_owned())
        .unwrap_or_else(|| {
            panic!(
                "stdlib member `{}` should declare `[package].name`",
                manifest_path.display()
            )
        })
}

/// Shared membership check: every declared member is reported and nothing else is.
fn assert_repo_stdlib_members_report_every_declared_member<'member>(
    context: &str,
    reported_members: impl IntoIterator<Item = &'member str>,
    stdlib_root: &Path,
) {
    let mut declared: Vec<String> = repo_stdlib_members(stdlib_root);
    let mut reported: Vec<String> = reported_members.into_iter().map(str::to_owned).collect();
    declared.sort();
    reported.sort();
    assert_eq!(
        reported, declared,
        "{context} should expose exactly the members the stdlib manifest declares"
    );
}

/// The starter's dependencies as (package name, reference) pairs.
fn repo_stdlib_starter_dependencies(stdlib_root: &Path) -> Vec<(String, String)> {
    repo_stdlib_manifest_dependencies(&repo_stdlib_manifest_path(
        &stdlib_root.join("examples/starter"),
    ))
}

/// The `[dependencies]` table of a package manifest as (package name, reference)
/// pairs, sorted by name.
///
/// Tests derive their expectations from the manifests the CLI actually reads, so a
/// new package or dependency in the repo's stdlib cannot leave a stale expected
/// list behind in the suite.
fn repo_stdlib_manifest_dependencies(manifest_path: &Path) -> Vec<(String, String)> {
    let manifest = fs::read_to_string(manifest_path).unwrap_or_else(|error| {
        panic!(
            "read stdlib manifest `{}`: {error}",
            manifest_path.display()
        )
    });
    let mut dependencies = Vec::new();
    let mut in_dependencies = false;
    for line in manifest.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_dependencies = line == "[dependencies]";
            continue;
        }
        if !in_dependencies || line.is_empty() {
            continue;
        }
        let (name, reference) = line
            .split_once('=')
            .unwrap_or_else(|| panic!("dependency `{line}` should be `name = path`"));
        dependencies.push((
            name.trim().trim_matches('"').to_owned(),
            reference.trim().trim_matches('"').to_owned(),
        ));
    }
    dependencies.sort();
    dependencies
}

/// The starter's dependency references, sorted the way `ql project graph` lists them.
fn repo_stdlib_starter_references(stdlib_root: &Path) -> Vec<String> {
    let mut references: Vec<String> = repo_stdlib_starter_dependencies(stdlib_root)
        .into_iter()
        .map(|(_, reference)| reference)
        .collect();
    references.sort();
    references
}

/// The filesystem path of a stdlib member directory.
fn repo_stdlib_member_dir(stdlib_root: &Path, member: &str) -> PathBuf {
    repo_stdlib_root(stdlib_root).join(member)
}

/// The build targets a stdlib member exposes.
///
/// The repo's stdlib manifests never declare `[lib]`/`[[bin]]`, so targets are
/// the conventional `src/lib.ql` and `src/main.ql` sources — the same rule
/// `ql-project`'s target discovery applies. A member that starts declaring
/// targets explicitly is rejected here, so this convention cannot silently rot.
fn repo_stdlib_member_targets(stdlib_root: &Path, member: &str) -> Vec<(String, String)> {
    let dir = repo_stdlib_member_dir(stdlib_root, member);
    let manifest_path = dir.join("qlang.toml");
    let manifest = fs::read_to_string(&manifest_path).unwrap_or_else(|error| {
        panic!(
            "read stdlib member manifest `{}`: {error}",
            manifest_path.display()
        )
    });
    assert!(
        !manifest
            .lines()
            .any(|line| matches!(line.trim(), "[lib]" | "[[bin]]")),
        "stdlib member `{}` declares explicit build targets; teach `repo_stdlib_member_targets` about them",
        manifest_path.display()
    );
    let mut targets = Vec::new();
    if dir.join("src/lib.ql").is_file() {
        targets.push(("lib".to_owned(), "src/lib.ql".to_owned()));
    }
    if dir.join("src/main.ql").is_file() {
        targets.push(("bin".to_owned(), "src/main.ql".to_owned()));
    }
    targets
}

/// The member path a package name belongs to.
fn repo_stdlib_member_of_package(stdlib_root: &Path, package_name: &str) -> String {
    repo_stdlib_packages(stdlib_root)
        .into_iter()
        .find(|(_, name)| name == package_name)
        .unwrap_or_else(|| panic!("repo stdlib should declare package `{package_name}`"))
        .0
}

/// The runnable targets a stdlib member exposes (`ql run --list`).
fn repo_stdlib_member_runnable_targets(stdlib_root: &Path, member: &str) -> Vec<(String, String)> {
    repo_stdlib_member_targets(stdlib_root, member)
        .into_iter()
        .filter(|(kind, _)| kind == "bin")
        .collect()
}

/// Every member's member path paired with its package name, in manifest order.
fn repo_stdlib_packages(stdlib_root: &Path) -> Vec<(String, String)> {
    repo_stdlib_members(stdlib_root)
        .into_iter()
        .map(|member| {
            let package_name = stdlib_member_package_name(stdlib_root, &member);
            (member, package_name)
        })
        .collect()
}

/// The `.ql` test files the workspace discovers, relative to the stdlib root.
///
/// Every `.ql` test file under the stdlib members' `tests/` directories, in the
/// order `ql test` lists them: dependency order (each local dependency's tests
/// are listed before its dependents'), files sorted within each member.
pub fn repo_stdlib_test_files(stdlib_root: &Path) -> Vec<String> {
    let mut files = Vec::new();
    for member in repo_stdlib_dependency_ordered_members(stdlib_root) {
        let tests_root = repo_stdlib_member_dir(stdlib_root, &member).join("tests");
        collect_repo_stdlib_test_files(stdlib_root, &tests_root, &mut files);
    }
    files
}

/// The stdlib members in the order the CLI lists build/test targets: manifest
/// order with every local dependency hoisted ahead of its dependent.
///
/// Mirrors `workspace_member_dependency_order` in `ql-project`: Kahn's algorithm
/// over the member dependency graph, always taking the first unprocessed
/// manifest member whose local dependencies have all been taken already.
fn repo_stdlib_dependency_ordered_members(stdlib_root: &Path) -> Vec<String> {
    let members = repo_stdlib_members(stdlib_root);
    let manifest_paths: Vec<PathBuf> = members
        .iter()
        .map(|member| {
            normalize_repo_stdlib_path(&repo_stdlib_manifest_path(&stdlib_root.join(member)))
        })
        .collect();
    let mut indegrees = vec![0usize; members.len()];
    let mut dependents: Vec<Vec<usize>> = vec![Vec::new(); members.len()];
    for (index, member) in members.iter().enumerate() {
        let member_dir = repo_stdlib_member_dir(stdlib_root, member);
        let manifest_path = repo_stdlib_manifest_path(&stdlib_root.join(member));
        let mut local_dependencies = std::collections::BTreeSet::new();
        for (_, reference) in repo_stdlib_manifest_dependencies(&manifest_path) {
            let dependency_manifest =
                normalize_repo_stdlib_path(&member_dir.join(&reference).join("qlang.toml"));
            let Some(dependency_index) = manifest_paths
                .iter()
                .position(|candidate| *candidate == dependency_manifest)
            else {
                continue;
            };
            if local_dependencies.insert(dependency_index) {
                indegrees[index] += 1;
                dependents[dependency_index].push(index);
            }
        }
    }

    let mut ordered = Vec::with_capacity(members.len());
    let mut processed = vec![false; members.len()];
    while let Some(next_index) =
        (0..members.len()).find(|&index| !processed[index] && indegrees[index] == 0)
    {
        processed[next_index] = true;
        ordered.push(members[next_index].clone());
        for &dependent_index in &dependents[next_index] {
            indegrees[dependent_index] -= 1;
        }
    }
    if ordered.len() != members.len() {
        panic!("repo stdlib member local dependencies should not contain a cycle");
    }
    ordered
}

/// Lexically normalize a path so manifest references like `../memory` compare
/// equal to the member paths read from the workspace manifest.
fn normalize_repo_stdlib_path(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    normalized
}

/// The `.ql` test files of one stdlib package, in `ql test --package` order.
pub fn repo_stdlib_package_test_files(stdlib_root: &Path, package_name: &str) -> Vec<String> {
    let member = repo_stdlib_member_of_package(stdlib_root, package_name);
    let mut files = Vec::new();
    collect_repo_stdlib_test_files(
        stdlib_root,
        &repo_stdlib_member_dir(stdlib_root, &member).join("tests"),
        &mut files,
    );
    files
}

fn collect_repo_stdlib_test_files(stdlib_root: &Path, path: &Path, files: &mut Vec<String>) {
    if !path.is_dir() {
        return;
    }
    let mut entries: Vec<PathBuf> = fs::read_dir(path)
        .unwrap_or_else(|error| panic!("read `{}`: {error}", path.display()))
        .map(|entry| {
            entry
                .unwrap_or_else(|error| panic!("read `{}`: {error}", path.display()))
                .path()
        })
        .collect();
    entries.sort();
    for entry in entries {
        let name = entry
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_owned();
        if name.starts_with('.') {
            continue;
        }
        if entry.is_dir() {
            if matches!(
                name.as_str(),
                "target" | "node_modules" | "dist" | "build" | "coverage" | "fixtures"
            ) {
                continue;
            }
            collect_repo_stdlib_test_files(stdlib_root, &entry, files);
            continue;
        }
        if entry.extension().and_then(|ext| ext.to_str()) != Some("ql") {
            continue;
        }
        files.push(repo_stdlib_relative_path(stdlib_root, &entry));
    }
}

/// A path under the stdlib root as a `/`-separated string.
fn repo_stdlib_relative_path(stdlib_root: &Path, path: &Path) -> String {
    let root = repo_stdlib_root(stdlib_root);
    let relative = path.strip_prefix(&root).unwrap_or(path);
    json_path(relative)
}

/// The workspace members that depend on `package_name`, as (package name, member)
/// pairs.
///
/// Inverted from every member's `[dependencies]` table, so a package that gains
/// a new dependent never leaves a stale expected list behind in the suite.
fn repo_stdlib_dependents(stdlib_root: &Path, package_name: &str) -> Vec<(String, String)> {
    let mut dependents = Vec::new();
    for (member, name) in repo_stdlib_packages(stdlib_root) {
        let manifest_path = repo_stdlib_member_dir(stdlib_root, &member).join("qlang.toml");
        let dependencies = repo_stdlib_manifest_dependencies(&manifest_path);
        if dependencies
            .iter()
            .any(|(dependency, _)| dependency == package_name)
        {
            dependents.push((name, member));
        }
    }
    dependents
}

/// The direct local dependencies of a package, as member paths.
fn repo_stdlib_direct_dependencies(stdlib_root: &Path, member: &str) -> Vec<(String, String)> {
    let packages = repo_stdlib_packages(stdlib_root);
    let manifest_path = repo_stdlib_member_dir(stdlib_root, member).join("qlang.toml");
    repo_stdlib_manifest_dependencies(&manifest_path)
        .into_iter()
        .filter_map(|(dependency, _)| {
            packages
                .iter()
                .find(|(_, package_name)| package_name == &dependency)
                .map(|(dependency_member, _)| (dependency_member.clone(), dependency))
        })
        .collect()
}

/// The transitive dependency closure of a package, as member paths.
fn repo_stdlib_dependency_closure(stdlib_root: &Path, member: &str) -> Vec<(String, String)> {
    let packages = repo_stdlib_packages(stdlib_root);
    let member_of_package = |package_name: &str| {
        packages
            .iter()
            .find(|(_, name)| name == package_name)
            .map(|(member, _)| member.clone())
    };
    let mut closure: Vec<(String, String)> = Vec::new();
    let mut pending = vec![member.to_owned()];
    let mut seen: Vec<String> = vec![member.to_owned()];
    while let Some(current) = pending.pop() {
        let manifest_path = repo_stdlib_member_dir(stdlib_root, &current).join("qlang.toml");
        for (dependency, _) in repo_stdlib_manifest_dependencies(&manifest_path) {
            let Some(dependency_member) = member_of_package(&dependency) else {
                continue;
            };
            if seen.contains(&dependency_member) {
                continue;
            }
            seen.push(dependency_member.clone());
            pending.push(dependency_member.clone());
            let package_name = stdlib_member_package_name(stdlib_root, &dependency_member);
            closure.push((dependency_member, package_name));
        }
    }
    closure
}
