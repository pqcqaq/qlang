mod support;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::{TempDir, expect_exit_code, ql_command, run_command_capture, workspace_root};

fn toolchain_available(context: &str) -> bool {
    let Ok(_toolchain) = discover_toolchain(&ToolchainOptions::default()) else {
        eprintln!(
            "skipping {context}: no clang-style compiler found via ql-driver toolchain discovery"
        );
        return false;
    };
    true
}

/// Writes two direct dependencies that both export a public function with the same
/// name, plus a consumer that imports them under distinct local names.
fn write_renamed_import_project(temp: &TempDir, package_name: &str, main_source: &str) {
    for (dependency, body) in [("depa", "return value + 1"), ("depb", "return value + 2")] {
        temp.write(
            &format!("{dependency}/qlang.toml"),
            &format!(
                r#"
[package]
name = "{dependency}"
"#
            ),
        );
        temp.write(
            &format!("{dependency}/src/lib.ql"),
            &format!("pub fn describe(value: Int) -> Int {{\n    {body}\n}}\n"),
        );
    }
    temp.write(
        "app/qlang.toml",
        &format!(
            r#"
[package]
name = "{package_name}"

[dependencies]
depa = "../depa"
depb = "../depb"
"#
        ),
    );
    temp.write("app/src/main.ql", main_source);
}

/// Two direct dependencies may both export `pub fn describe` as long as the
/// consumer imports each one under its own local name.
///
/// The bridge declares one local `const` per imported local name, so a renamed
/// import reaches its own package instead of colliding on the shared symbol
/// name. The un-renamed shape keeps colliding: two packages that both bind the
/// bare name `describe` really do fight over one root-module name.
#[test]
fn run_package_path_supports_renamed_colliding_dependency_function_imports() {
    if !toolchain_available("`ql run` renamed colliding dependency imports test") {
        return;
    }

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-run-renamed-colliding-imports");
    let project_root = temp.path().join("app");
    std::fs::create_dir_all(project_root.join("src")).expect("create package source tree");
    write_renamed_import_project(
        &temp,
        "app",
        "use depa.describe as describe_a\nuse depb.describe as describe_b\n\nfn main() -> Int {\n    return describe_a(40) + describe_b(40)\n}\n",
    );

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["run"]).arg(&project_root);
    let output = run_command_capture(
        &mut command,
        "`ql run` renamed colliding dependency function imports",
    );
    expect_exit_code(
        "project-run-renamed-colliding-imports",
        "renamed colliding dependency function imports",
        &output,
        83,
    )
    .expect("each rename should reach its own package (41 + 42)");
}

/// The module-alias spelling of the same shape: `use depa as da` keeps every
/// dependency symbol behind its own alias, so two packages that both export
/// `describe` are reachable in one consumer.
#[test]
fn run_package_path_supports_module_alias_calls_to_colliding_dependency_functions() {
    if !toolchain_available("`ql run` module alias colliding dependency imports test") {
        return;
    }

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-run-module-alias-colliding-imports");
    let project_root = temp.path().join("app");
    std::fs::create_dir_all(project_root.join("src")).expect("create package source tree");
    write_renamed_import_project(
        &temp,
        "app",
        "use depa as da\nuse depb as db\n\nfn main() -> Int {\n    return da.describe(40) + db.describe(40)\n}\n",
    );

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["run"]).arg(&project_root);
    let output = run_command_capture(
        &mut command,
        "`ql run` module alias calls to colliding dependency functions",
    );
    expect_exit_code(
        "project-run-module-alias-colliding-imports",
        "module alias calls to colliding dependency functions",
        &output,
        83,
    )
    .expect("each module alias should reach its own package (41 + 42)");
}
