mod support;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::{
    TempDir, executable_output_path, expect_exit_code, expect_file_exists, expect_silent_output,
    ql_command, run_command_capture, static_library_output_path, workspace_root,
};

fn toolchain_available(context: &str) -> bool {
    let Ok(_toolchain) = discover_toolchain(&ToolchainOptions::default()) else {
        eprintln!(
            "skipping {context}: no clang-style compiler found via ql-driver toolchain discovery"
        );
        return false;
    };
    true
}

/// A dependency's public signature may return an aggregate type it imported
/// instead of one it declares. The consumer never depends on the package that
/// declares that type directly, so the type declaration has to travel through the
/// dependency bridge for the wrapper to be lowerable.
#[test]
fn run_package_path_supports_transitive_dependency_aggregate_return_types() {
    if !toolchain_available("`ql run` transitive dependency aggregate return type test") {
        return;
    }

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-run-transitive-aggregate-return");
    let helper_root = temp.path().join("helper");
    let dep_root = temp.path().join("dep");
    let project_root = temp.path().join("app");
    std::fs::create_dir_all(helper_root.join("src"))
        .expect("create helper source tree for transitive aggregate return test");
    std::fs::create_dir_all(dep_root.join("src"))
        .expect("create dependency source tree for transitive aggregate return test");
    std::fs::create_dir_all(project_root.join("src"))
        .expect("create app source tree for transitive aggregate return test");

    temp.write(
        "helper/qlang.toml",
        r#"
[package]
name = "helper"
"#,
    );
    temp.write(
        "helper/src/lib.ql",
        r#"
pub enum Choice[T] {
    Picked(T),
    Empty,
}

pub fn split(value: Int) -> (Int, Bool) {
    return (value, value > 0)
}
"#,
    );
    temp.write(
        "dep/qlang.toml",
        r#"
[package]
name = "dep"

[dependencies]
helper = "../helper"
"#,
    );
    temp.write(
        "dep/src/lib.ql",
        r#"
use helper.Choice as Choice
use helper.split as split

pub fn pick(value: Int) -> Choice[Int] {
    if value > 0 {
        return Choice.Picked(value)
    }
    return Choice.Empty
}

pub fn unwrap_or(choice: Choice[Int], fallback: Int) -> Int {
    return match choice {
        Choice.Picked(inner) => inner,
        Choice.Empty => fallback,
    }
}

pub fn split_across(value: Int) -> (Int, Bool) {
    return split(value)
}
"#,
    );
    temp.write(
        "app/qlang.toml",
        r#"
[package]
name = "app"

[dependencies]
dep = "../dep"
"#,
    );
    temp.write(
        "app/src/main.ql",
        r#"
use dep.pick as pick
use dep.split_across as split_across
use dep.unwrap_or as unwrap_or

fn main() -> Int {
    let probe = pick(41)
    let (halved, positive) = split_across(84)
    if positive {
        return unwrap_or(probe, 0) + halved - 83
    }
    return 1
}
"#,
    );

    let helper_output = static_library_output_path(&helper_root.join("target/ql/debug"), "lib");
    let dep_output = static_library_output_path(&dep_root.join("target/ql/debug"), "lib");
    let interface_output = dep_root.join("dep.qi");
    let executable_output = executable_output_path(&project_root.join("target/ql/debug"), "main");

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["run"]).arg(&project_root);
    let output = run_command_capture(
        &mut command,
        "`ql run` transitive dependency aggregate return types",
    );
    let (stdout, stderr) = expect_exit_code(
        "project-run-transitive-aggregate-return",
        "package path run with a transitive aggregate return type",
        &output,
        42,
    )
    .expect("package-path `ql run` should bridge aggregates declared by a transitive dependency");
    expect_silent_output(
        "project-run-transitive-aggregate-return",
        "package path run with a transitive aggregate return type",
        &stdout,
        &stderr,
    )
    .expect("transitive aggregate return program should leave stdout/stderr to the program");
    expect_file_exists(
        "project-run-transitive-aggregate-return",
        &interface_output,
        "synced dependency interface",
        "package path run with a transitive aggregate return type",
    )
    .expect("transitive aggregate return program should emit the dependency interface");
    expect_file_exists(
        "project-run-transitive-aggregate-return",
        &dep_output,
        "dependency package artifact",
        "package path run with a transitive aggregate return type",
    )
    .expect("transitive aggregate return program should build the dependency package artifact");
    expect_file_exists(
        "project-run-transitive-aggregate-return",
        &helper_output,
        "transitive helper package artifact",
        "package path run with a transitive aggregate return type",
    )
    .expect("transitive aggregate return program should build the helper package artifact");
    expect_file_exists(
        "project-run-transitive-aggregate-return",
        &executable_output,
        "package executable",
        "package path run with a transitive aggregate return type",
    )
    .expect("transitive aggregate return program should emit the executable artifact");
}
