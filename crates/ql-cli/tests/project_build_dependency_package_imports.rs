mod support;

use serde_json::Value as JsonValue;
use support::{
    TempDir, expect_empty_stderr, expect_exit_code, expect_file_exists, expect_stderr_contains,
    expect_success, ql_command, run_command_capture, static_library_output_path, workspace_root,
};

fn normalize_output_text(text: &str) -> String {
    text.replace("\r\n", "\n")
}

fn parse_json_output(case_name: &str, stdout: &str) -> JsonValue {
    serde_json::from_str(&normalize_output_text(stdout))
        .unwrap_or_else(|error| panic!("[{case_name}] parse json stdout: {error}\n{stdout}"))
}

fn write_aliased_import_project(
    temp: &TempDir,
    package_name: &str,
    main_source: &str,
) -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
    let dep_root = temp.path().join("dep");
    let project_root = temp.path().join("app");
    std::fs::create_dir_all(dep_root.join("src")).expect("create dependency source tree");
    std::fs::create_dir_all(project_root.join("src")).expect("create package source tree");

    let dep_manifest = temp.write(
        "dep/qlang.toml",
        r#"
[package]
name = "dep"
"#,
    );
    temp.write(
        "dep/src/lib.ql",
        "pub fn max_int(left: Int, right: Int) -> Int {\n    if left > right {\n        return left\n    }\n    return right\n}\n",
    );
    let app_manifest = temp.write(
        "app/qlang.toml",
        &format!(
            r#"
[package]
name = "{package_name}"

[dependencies]
dep = "../dep"
"#
        ),
    );
    temp.write("app/src/main.ql", main_source);

    (dep_manifest, app_manifest, project_root)
}

#[test]
fn build_project_source_file_supports_aliased_dependency_module_function_calls() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-build-aliased-module-call");
    let (dep_manifest, app_manifest, project_root) = write_aliased_import_project(
        &temp,
        "app",
        "use dep as helpers\n\nfn main() -> Int {\n    return helpers.max_int(40, 2)\n}\n",
    );
    let app_main = temp.path().join("app/src/main.ql");
    let dep_output = static_library_output_path(&temp.path().join("dep/target/ql/debug"), "lib");
    let app_output = project_root.join("target/ql/debug/main.ll");
    let interface_output = temp.path().join("dep/dep.qi");

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["build"]).arg(&app_main).arg("--json");
    let output = run_command_capture(
        &mut command,
        "`ql build --json` aliased dependency module call",
    );
    let (stdout, stderr) = expect_success(
        "project-build-aliased-module-call",
        "aliased dependency module call json build",
        &output,
    )
    .expect("aliased dependency module calls should build");
    expect_empty_stderr(
        "project-build-aliased-module-call",
        "aliased dependency module call json build",
        &stderr,
    )
    .expect("aliased dependency module call json build should not print stderr");

    let json = parse_json_output("project-build-aliased-module-call", &stdout);
    assert_eq!(json["schema"], "ql.build.v1");
    assert_eq!(json["scope"], "project");
    assert_eq!(json["status"], "ok");
    assert_eq!(
        json["project_manifest_path"],
        app_manifest.display().to_string().replace('\\', "/")
    );
    assert_eq!(
        built_target_manifest(&json, 0),
        dep_manifest.display().to_string().replace('\\', "/")
    );

    expect_file_exists(
        "project-build-aliased-module-call",
        &dep_output,
        "dependency package artifact",
        "aliased dependency module call json build",
    )
    .expect("aliased dependency module call json build should emit dependency artifacts");
    expect_file_exists(
        "project-build-aliased-module-call",
        &app_output,
        "selected package artifact",
        "aliased dependency module call json build",
    )
    .expect("aliased dependency module call json build should emit the selected package artifact");
    expect_file_exists(
        "project-build-aliased-module-call",
        &interface_output,
        "synced dependency interface",
        "aliased dependency module call json build",
    )
    .expect("aliased dependency module call json build should keep dependency interface sync");

    let emitted = std::fs::read_to_string(&app_output).expect("read emitted llvm ir");
    assert!(
        emitted.contains("declare i64 @__ql_bridge_dep_max_int(i64, i64)"),
        "aliased module call should declare the dependency bridge symbol, got:\n{emitted}"
    );

    let mut run = ql_command(&workspace_root);
    run.current_dir(temp.path());
    run.args(["run"]).arg(&project_root);
    let output = run_command_capture(&mut run, "`ql run` aliased dependency module call");
    expect_exit_code(
        "project-build-aliased-module-call-run",
        "aliased dependency module call",
        &output,
        40,
    )
    .expect("aliased dependency module call should run the dependency function");
}

#[test]
fn build_project_source_file_checks_aliased_dependency_module_call_arguments() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-build-aliased-module-arity");
    write_aliased_import_project(
        &temp,
        "app",
        "use dep as helpers\n\nfn main() -> Int {\n    return helpers.max_int(40)\n}\n",
    );
    let app_main = temp.path().join("app/src/main.ql");

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["build"]).arg(&app_main);
    let output = run_command_capture(
        &mut command,
        "`ql build` aliased dependency module call with a missing argument",
    );
    let (_stdout, stderr) = expect_exit_code(
        "project-build-aliased-module-arity",
        "aliased dependency module call with a missing argument",
        &output,
        1,
    )
    .expect("aliased dependency module calls should check the argument count");
    expect_stderr_contains(
        "project-build-aliased-module-arity",
        "aliased dependency module call with a missing argument",
        &stderr,
        "expected 2 argument(s), found 1",
    )
    .expect("aliased dependency module calls should report the exported argument count");
}

#[test]
fn build_project_source_file_checks_aliased_dependency_module_call_argument_types() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-build-aliased-module-type");
    write_aliased_import_project(
        &temp,
        "app",
        "use dep as helpers\n\nfn main() -> Int {\n    return helpers.max_int(\"text\", 2)\n}\n",
    );
    let app_main = temp.path().join("app/src/main.ql");

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["build"]).arg(&app_main);
    let output = run_command_capture(
        &mut command,
        "`ql build` aliased dependency module call with a mismatched argument",
    );
    let (_stdout, stderr) = expect_exit_code(
        "project-build-aliased-module-type",
        "aliased dependency module call with a mismatched argument",
        &output,
        1,
    )
    .expect("aliased dependency module calls should check the argument types");
    expect_stderr_contains(
        "project-build-aliased-module-type",
        "aliased dependency module call with a mismatched argument",
        &stderr,
        "call argument has type mismatch: expected `Int`, found `String`",
    )
    .expect("aliased dependency module calls should report the exported argument types");
}

#[test]
fn build_project_source_file_supports_aliased_dependency_module_function_values() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-build-aliased-module-value");
    write_aliased_import_project(
        &temp,
        "app",
        "use dep as helpers\n\nfn main() -> Int {\n    let apply = helpers.max_int\n    return apply(40, 2)\n}\n",
    );
    let app_main = temp.path().join("app/src/main.ql");
    let project_root = temp.path().join("app");

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["build"]).arg(&app_main).arg("--json");
    let output = run_command_capture(
        &mut command,
        "`ql build --json` aliased dependency module function value",
    );
    let (stdout, _stderr) = expect_success(
        "project-build-aliased-module-value",
        "aliased dependency module function value json build",
        &output,
    )
    .expect("aliased dependency module function values should build");
    let json = parse_json_output("project-build-aliased-module-value", &stdout);
    assert_eq!(json["status"], "ok");

    let mut run = ql_command(&workspace_root);
    run.current_dir(temp.path());
    run.args(["run"]).arg(&project_root);
    let output = run_command_capture(
        &mut run,
        "`ql run` aliased dependency module function value",
    );
    expect_exit_code(
        "project-build-aliased-module-value-run",
        "aliased dependency module function value",
        &output,
        40,
    )
    .expect("aliased dependency module function values should run the dependency function");
}

fn built_target_manifest(json: &JsonValue, index: usize) -> String {
    json["built_targets"]
        .as_array()
        .expect("build report should expose built targets")[index]["manifest_path"]
        .as_str()
        .expect("built target should expose a manifest path")
        .to_owned()
}
