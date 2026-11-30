use std::fs;
use std::path::{Path, PathBuf};

use ql_driver::{ToolchainOptions, discover_toolchain};
use serde_json::Value as JsonValue;

use super::{
    TempDir, executable_output_path, expect_empty_stderr, expect_stdout_contains_all,
    expect_success, ql_command, run_command_capture, static_library_output_path,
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
        stdlib_root.join("packages/core/src/lib.ql"),
        stdlib_root.join("packages/option/src/lib.ql"),
        stdlib_root.join("packages/result/src/lib.ql"),
        stdlib_root.join("packages/array/src/lib.ql"),
        stdlib_root.join("packages/test/src/lib.ql"),
        stdlib_root.join("examples/starter/src/lib.ql"),
        stdlib_root.join("examples/starter/src/main.ql"),
    ]
}

pub fn repo_stdlib_written_interfaces(stdlib_root: &Path) -> Vec<PathBuf> {
    vec![
        stdlib_root.join("packages/option/std.option.qi"),
        stdlib_root.join("packages/core/std.core.qi"),
        stdlib_root.join("packages/array/std.array.qi"),
        stdlib_root.join("packages/result/std.result.qi"),
        stdlib_root.join("packages/test/std.test.qi"),
    ]
}

fn repo_stdlib_loaded_interfaces(stdlib_root: &Path) -> Vec<PathBuf> {
    vec![
        stdlib_root.join("packages/option/std.option.qi"),
        stdlib_root.join("packages/core/std.core.qi"),
        stdlib_root.join("packages/option/std.option.qi"),
        stdlib_root.join("packages/array/std.array.qi"),
        stdlib_root.join("packages/core/std.core.qi"),
        stdlib_root.join("packages/option/std.option.qi"),
        stdlib_root.join("packages/result/std.result.qi"),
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
        "use std.array.first_or as first_or",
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
    assert_eq!(
        check_json["checked_files"],
        serde_json::json!([
            json_path(&stdlib_root.join("examples/starter/src/lib.ql")),
            json_path(&stdlib_root.join("examples/starter/src/main.ql")),
        ]),
        "{context} should check only the selected starter package sources"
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
    assert_eq!(
        members.len(),
        6,
        "{context} should expose every stdlib member"
    );

    for (member_path, package_name, interface_path) in [
        ("packages/core", "std.core", "std.core.qi"),
        ("packages/option", "std.option", "std.option.qi"),
        ("packages/result", "std.result", "std.result.qi"),
        ("packages/array", "std.array", "std.array.qi"),
        ("packages/test", "std.test", "std.test.qi"),
        ("examples/starter", "stdlib.starter", "stdlib.starter.qi"),
    ] {
        let member = members
            .iter()
            .find(|actual| actual["member"] == member_path)
            .unwrap_or_else(|| panic!("{context} should expose member `{member_path}`"));
        assert_eq!(member["package_name"], package_name);
        assert_eq!(
            member["interface"]["path"],
            json_path(&stdlib_root.join(member_path).join(interface_path))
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
    let starter = &members[0];
    assert_eq!(starter["member"], "examples/starter");
    assert_eq!(starter["package_name"], "stdlib.starter");
    assert_eq!(
        starter["manifest_path"],
        json_path(&stdlib_root.join("examples/starter/qlang.toml"))
    );
    assert_eq!(
        starter["interface"]["path"],
        json_path(&stdlib_root.join("examples/starter/stdlib.starter.qi"))
    );
    assert_eq!(starter["interface"]["status"], "valid");
    assert_eq!(starter["interface"]["detail"], JsonValue::Null);
    assert_eq!(starter["interface"]["stale_reasons"], serde_json::json!([]));
    assert_eq!(
        starter["targets"],
        serde_json::json!([
            {
                "kind": "lib",
                "path": "src/lib.ql",
            },
            {
                "kind": "bin",
                "path": "src/main.ql",
            }
        ])
    );

    let dependencies = starter["dependencies"]
        .as_array()
        .unwrap_or_else(|| panic!("{context} should expose starter dependencies: {status_json}"));
    assert_eq!(
        dependencies.len(),
        5,
        "{context} should expose every starter dependency"
    );
    for (package_name, member, dependency_path) in [
        ("std.array", "packages/array", "../../packages/array"),
        ("std.core", "packages/core", "../../packages/core"),
        ("std.option", "packages/option", "../../packages/option"),
        ("std.result", "packages/result", "../../packages/result"),
        ("std.test", "packages/test", "../../packages/test"),
    ] {
        assert!(
            dependencies.iter().any(|actual| {
                actual["kind"] == "workspace"
                    && actual["package_name"] == package_name
                    && actual["member"] == member
                    && actual["dependency_path"] == dependency_path
                    && actual["manifest_path"]
                        == json_path(&stdlib_root.join(format!("{member}/qlang.toml")))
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
    assert_eq!(
        graph_json["workspace_members"],
        serde_json::json!([
            "packages/core",
            "packages/option",
            "packages/result",
            "packages/array",
            "packages/test",
            "examples/starter"
        ])
    );

    let packages = graph_json["workspace_packages"]
        .as_array()
        .unwrap_or_else(|| panic!("{context} should expose workspace packages: {graph_json}"));
    assert_eq!(
        packages.len(),
        6,
        "{context} should expose every stdlib workspace package"
    );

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
        serde_json::json!([
            "../../packages/array",
            "../../packages/core",
            "../../packages/option",
            "../../packages/result",
            "../../packages/test"
        ])
    );
    for (package_name, reference) in [
        ("std.array", "../../packages/array"),
        ("std.core", "../../packages/core"),
        ("std.option", "../../packages/option"),
        ("std.result", "../../packages/result"),
        ("std.test", "../../packages/test"),
    ] {
        let references = starter["reference_interfaces"]
            .as_array()
            .unwrap_or_else(|| panic!("{context} should expose starter reference interfaces"));
        assert!(
            references.iter().any(|actual| {
                actual["package_name"] == package_name
                    && actual["reference"] == reference
                    && actual["status"] == "valid"
                    && actual["detail"] == JsonValue::Null
                    && actual["stale_reasons"] == serde_json::json!([])
                    && actual["transitive_reference_failures"]["count"] == 0
                    && actual["transitive_reference_failures"]["first_failure"] == JsonValue::Null
            }),
            "{context} should expose valid starter dependency `{package_name}`: {graph_json}"
        );
    }
}

pub fn assert_repo_stdlib_starter_graph_json(
    context: &str,
    graph_json: &JsonValue,
    stdlib_root: &Path,
) {
    assert_eq!(graph_json["schema"], "ql.project.graph.v1");
    assert_eq!(
        graph_json["manifest_path"],
        json_path(&stdlib_root.join("examples/starter/qlang.toml"))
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
        serde_json::json!([
            "../../packages/array",
            "../../packages/core",
            "../../packages/option",
            "../../packages/result",
            "../../packages/test",
        ])
    );

    let reference_interfaces = graph_json["reference_interfaces"]
        .as_array()
        .unwrap_or_else(|| panic!("{context} should expose reference interfaces: {graph_json}"));
    assert_eq!(
        reference_interfaces.len(),
        5,
        "{context} should expose every starter reference interface"
    );
    for (package_name, reference, manifest_path, interface_path) in [
        (
            "std.array",
            "../../packages/array",
            "packages/array/qlang.toml",
            "packages/array/std.array.qi",
        ),
        (
            "std.core",
            "../../packages/core",
            "packages/core/qlang.toml",
            "packages/core/std.core.qi",
        ),
        (
            "std.option",
            "../../packages/option",
            "packages/option/qlang.toml",
            "packages/option/std.option.qi",
        ),
        (
            "std.result",
            "../../packages/result",
            "packages/result/qlang.toml",
            "packages/result/std.result.qi",
        ),
        (
            "std.test",
            "../../packages/test",
            "packages/test/qlang.toml",
            "packages/test/std.test.qi",
        ),
    ] {
        assert!(
            reference_interfaces.iter().any(|actual| {
                actual["package_name"] == package_name
                    && actual["reference"] == reference
                    && actual["manifest_path"] == manifest_path
                    && actual["path"] == interface_path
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
    assert_eq!(
        targets_json["members"],
        serde_json::json!([
            {
                "manifest_path": json_path(&stdlib_root.join("examples/starter/qlang.toml")),
                "package_name": "stdlib.starter",
                "targets": [
                    {
                        "kind": "lib",
                        "path": "src/lib.ql",
                    },
                    {
                        "kind": "bin",
                        "path": "src/main.ql",
                    }
                ],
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

    let interfaces = build_json["interfaces"]
        .as_array()
        .unwrap_or_else(|| panic!("{context} should expose interface writes: {build_json}"));
    assert_eq!(
        interfaces.len(),
        6,
        "{context} should rewrite every stdlib interface"
    );
    for (package_name, package_dir, interface_file) in [
        ("std.core", "packages/core", "std.core.qi"),
        ("std.option", "packages/option", "std.option.qi"),
        ("std.result", "packages/result", "std.result.qi"),
        ("std.array", "packages/array", "std.array.qi"),
        ("std.test", "packages/test", "std.test.qi"),
        ("stdlib.starter", "examples/starter", "stdlib.starter.qi"),
    ] {
        assert!(
            interfaces.iter().any(|actual| {
                actual["manifest_path"]
                    == json_path(&stdlib_root.join(format!("{package_dir}/qlang.toml")))
                    && actual["package_name"] == package_name
                    && actual["path"]
                        == json_path(&stdlib_root.join(format!("{package_dir}/{interface_file}")))
                    && actual["selected"] == true
                    && actual["status"] == "wrote"
            }),
            "{context} should report interface write for `{package_name}`: {build_json}"
        );
    }

    let built_targets = build_json["built_targets"]
        .as_array()
        .unwrap_or_else(|| panic!("{context} should expose built targets: {build_json}"));
    assert_eq!(
        built_targets.len(),
        7,
        "{context} should build every stdlib lib target and starter bin"
    );
    for (package_name, package_dir) in [
        ("std.core", "packages/core"),
        ("std.option", "packages/option"),
        ("std.result", "packages/result"),
        ("std.array", "packages/array"),
        ("std.test", "packages/test"),
        ("stdlib.starter", "examples/starter"),
    ] {
        assert!(
            built_targets.iter().any(|actual| {
                actual["manifest_path"]
                    == json_path(&stdlib_root.join(format!("{package_dir}/qlang.toml")))
                    && actual["package_name"] == package_name
                    && actual["selected"] == true
                    && actual["dependency_only"] == false
                    && actual["kind"] == "lib"
                    && actual["path"] == "src/lib.ql"
                    && actual["emit"] == "staticlib"
                    && actual["profile"] == "debug"
                    && actual["artifact_path"]
                        == repo_stdlib_artifact_path(stdlib_root, package_dir, "staticlib", "lib")
                    && actual["c_header_path"] == JsonValue::Null
            }),
            "{context} should include lib build target for `{package_name}`: {build_json}"
        );
    }
    assert!(
        built_targets.iter().any(|actual| {
            actual["manifest_path"] == json_path(&stdlib_root.join("examples/starter/qlang.toml"))
                && actual["package_name"] == "stdlib.starter"
                && actual["selected"] == true
                && actual["dependency_only"] == false
                && actual["kind"] == "bin"
                && actual["path"] == "src/main.ql"
                && actual["emit"] == "llvm-ir"
                && actual["profile"] == "debug"
                && actual["artifact_path"]
                    == repo_stdlib_artifact_path(stdlib_root, "examples/starter", "llvm-ir", "main")
                && actual["c_header_path"] == JsonValue::Null
        }),
        "{context} should include starter bin llvm-ir target: {build_json}"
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

    assert_eq!(
        build_json["interfaces"],
        serde_json::json!([
            {
                "manifest_path": json_path(&stdlib_root.join("examples/starter/qlang.toml")),
                "package_name": "stdlib.starter",
                "path": json_path(&stdlib_root.join("examples/starter/stdlib.starter.qi")),
                "selected": true,
                "status": "wrote",
            }
        ]),
        "{context} should write only the selected starter interface"
    );

    let built_targets = build_json["built_targets"]
        .as_array()
        .unwrap_or_else(|| panic!("{context} should expose built targets: {build_json}"));
    assert_eq!(
        built_targets.len(),
        7,
        "{context} should build the selected starter plus dependency closure"
    );
    for (package_name, package_dir) in [
        ("std.array", "packages/array"),
        ("std.core", "packages/core"),
        ("std.option", "packages/option"),
        ("std.result", "packages/result"),
        ("std.test", "packages/test"),
    ] {
        assert!(
            built_targets.iter().any(|actual| {
                actual["manifest_path"]
                    == json_path(&stdlib_root.join(format!("{package_dir}/qlang.toml")))
                    && actual["package_name"] == package_name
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
    for (kind, path, emit, artifact_kind, stem) in [
        ("lib", "src/lib.ql", "staticlib", "staticlib", "lib"),
        ("bin", "src/main.ql", "llvm-ir", "llvm-ir", "main"),
    ] {
        assert!(
            built_targets.iter().any(|actual| {
                actual["manifest_path"]
                    == json_path(&stdlib_root.join("examples/starter/qlang.toml"))
                    && actual["package_name"] == "stdlib.starter"
                    && actual["selected"] == true
                    && actual["dependency_only"] == false
                    && actual["kind"] == kind
                    && actual["path"] == path
                    && actual["emit"] == emit
                    && actual["profile"] == "debug"
                    && actual["artifact_path"]
                        == repo_stdlib_artifact_path(
                            stdlib_root,
                            "examples/starter",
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
    assert_eq!(
        members.len(),
        6,
        "{context} should expose every stdlib target member"
    );

    for (package_name, manifest_path, expected_targets) in [
        (
            "std.core",
            json_path(&stdlib_root.join("packages/core/qlang.toml")),
            vec![("lib", "src/lib.ql")],
        ),
        (
            "std.option",
            json_path(&stdlib_root.join("packages/option/qlang.toml")),
            vec![("lib", "src/lib.ql")],
        ),
        (
            "std.result",
            json_path(&stdlib_root.join("packages/result/qlang.toml")),
            vec![("lib", "src/lib.ql")],
        ),
        (
            "std.array",
            json_path(&stdlib_root.join("packages/array/qlang.toml")),
            vec![("lib", "src/lib.ql")],
        ),
        (
            "std.test",
            json_path(&stdlib_root.join("packages/test/qlang.toml")),
            vec![("lib", "src/lib.ql")],
        ),
        (
            "stdlib.starter",
            json_path(&stdlib_root.join("examples/starter/qlang.toml")),
            vec![("lib", "src/lib.ql"), ("bin", "src/main.ql")],
        ),
    ] {
        let member = members
            .iter()
            .find(|actual| actual["package_name"] == package_name)
            .unwrap_or_else(|| panic!("{context} should expose targets for `{package_name}`"));
        assert_eq!(member["manifest_path"], manifest_path);
        let targets = member["targets"]
            .as_array()
            .unwrap_or_else(|| panic!("{context} should expose targets for `{package_name}`"));
        assert_eq!(
            targets.len(),
            expected_targets.len(),
            "{context} should expose expected target count for `{package_name}`"
        );
        for (kind, path) in expected_targets {
            assert!(
                targets
                    .iter()
                    .any(|actual| actual["kind"] == kind && actual["path"] == path),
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
    assert_eq!(
        targets_json["members"],
        serde_json::json!([
            {
                "manifest_path": json_path(&stdlib_root.join("examples/starter/qlang.toml")),
                "package_name": "stdlib.starter",
                "targets": [
                    {
                        "kind": "bin",
                        "path": "src/main.ql",
                    }
                ],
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
    assert_eq!(
        members.len(),
        6,
        "{context} should expose every stdlib workspace member"
    );

    for (package_name, manifest_path, expected_targets) in [
        (
            "std.core",
            json_path(&stdlib_root.join("packages/core/qlang.toml")),
            Vec::<(&str, &str)>::new(),
        ),
        (
            "std.option",
            json_path(&stdlib_root.join("packages/option/qlang.toml")),
            Vec::new(),
        ),
        (
            "std.result",
            json_path(&stdlib_root.join("packages/result/qlang.toml")),
            Vec::new(),
        ),
        (
            "std.array",
            json_path(&stdlib_root.join("packages/array/qlang.toml")),
            Vec::new(),
        ),
        (
            "std.test",
            json_path(&stdlib_root.join("packages/test/qlang.toml")),
            Vec::new(),
        ),
        (
            "stdlib.starter",
            json_path(&stdlib_root.join("examples/starter/qlang.toml")),
            vec![("bin", "src/main.ql")],
        ),
    ] {
        let member = members
            .iter()
            .find(|actual| actual["package_name"] == package_name)
            .unwrap_or_else(|| panic!("{context} should expose run-list member `{package_name}`"));
        assert_eq!(member["manifest_path"], manifest_path);
        let targets = member["targets"].as_array().unwrap_or_else(|| {
            panic!("{context} should expose runnable targets for `{package_name}`")
        });
        assert_eq!(
            targets.len(),
            expected_targets.len(),
            "{context} should expose runnable target count for `{package_name}`"
        );
        for (kind, path) in expected_targets {
            assert!(
                targets
                    .iter()
                    .any(|actual| actual["kind"] == kind && actual["path"] == path),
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
    expected_targets: &[&str],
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
                        "path": *path,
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
    assert_eq!(
        dependencies.len(),
        5,
        "{context} should expose every stdlib starter dependency"
    );
    for (package_name, member, dependency_path) in [
        ("std.array", "packages/array", "../../packages/array"),
        ("std.core", "packages/core", "../../packages/core"),
        ("std.option", "packages/option", "../../packages/option"),
        ("std.result", "packages/result", "../../packages/result"),
        ("std.test", "packages/test", "../../packages/test"),
    ] {
        assert!(
            dependencies.iter().any(|actual| {
                actual["kind"] == "workspace"
                    && actual["package_name"] == package_name
                    && actual["member"] == member
                    && actual["dependency_path"] == dependency_path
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
    expected_dependents: &[(&str, &str)],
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
    assert_eq!(
        dependents.len(),
        expected_dependents.len(),
        "{context} should expose expected dependent count for `{package_name}`"
    );

    for (dependent_name, member_path) in expected_dependents {
        assert!(
            dependents.iter().any(|actual| {
                actual["package_name"] == *dependent_name
                    && actual["member"] == *member_path
                    && actual["manifest_path"]
                        == json_path(&stdlib_root.join(format!("{member_path}/qlang.toml")))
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
            "packages/core/qlang.toml",
            "packages/option/qlang.toml",
            "packages/result/qlang.toml",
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
        6,
        "{context} should lock every repo stdlib package"
    );

    for (package_name, manifest_path, dependencies, targets) in [
        (
            "std.core",
            "packages/core/qlang.toml",
            Vec::<&str>::new(),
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
                "packages/option/qlang.toml",
            ],
            vec![("lib", "packages/array/src/lib.ql")],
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

pub fn write_repo_stdlib_fixture(temp: &TempDir, repo_root: &Path) -> PathBuf {
    let source_root = repo_root.join("stdlib");
    for relative in [
        "qlang.toml",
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
        "examples/starter/qlang.toml",
        "examples/starter/src/lib.ql",
        "examples/starter/src/main.ql",
        "examples/starter/tests/smoke.ql",
    ] {
        let source_path = source_root.join(relative);
        let contents = fs::read_to_string(&source_path).unwrap_or_else(|error| {
            panic!("read stdlib fixture `{}`: {error}", source_path.display())
        });
        temp.write(&format!("stdlib/{relative}"), &contents);
    }
    temp.path().join("stdlib")
}
