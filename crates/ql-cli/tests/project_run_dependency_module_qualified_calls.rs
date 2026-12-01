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

/// Two dependencies may export the same public function name as long as the
/// consumer reaches each of them through its module alias (`a.len` / `b.len`).
/// Both `len` functions are generic, so the dependency bridge has to discover the
/// call sites from the module-qualified spelling and specialize each one against
/// its own package; keying the bridge on the bare symbol would either fabricate a
/// conflict or bind both calls to one package's forwarder.
#[test]
fn run_package_path_supports_module_qualified_calls_to_colliding_dependency_functions() {
    if !toolchain_available("`ql run` module-qualified dependency call test") {
        return;
    }

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-run-module-qualified-calls");
    let array_root = temp.path().join("shared");
    let text_root = temp.path().join("strings");
    let project_root = temp.path().join("app");
    std::fs::create_dir_all(array_root.join("src"))
        .expect("create first dependency source tree for module-qualified call test");
    std::fs::create_dir_all(text_root.join("src"))
        .expect("create second dependency source tree for module-qualified call test");
    std::fs::create_dir_all(project_root.join("src"))
        .expect("create app source tree for module-qualified call test");

    temp.write(
        "shared/qlang.toml",
        r#"
[package]
name = "shared"
"#,
    );
    temp.write(
        "shared/src/lib.ql",
        r#"
pub fn len[T, N](values: [T; N]) -> Int {
    return N
}
"#,
    );
    temp.write(
        "strings/qlang.toml",
        r#"
[package]
name = "strings"
"#,
    );
    temp.write(
        "strings/src/lib.ql",
        r#"
pub fn len[T](value: T) -> Int {
    return 1
}
"#,
    );
    temp.write(
        "app/qlang.toml",
        r#"
[package]
name = "app"

[dependencies]
shared = "../shared"
strings = "../strings"
"#,
    );
    temp.write(
        "app/src/main.ql",
        r#"
use shared as list
use strings as text

fn main() -> Int {
    let values: [Int; 2] = [1, 2]
    return 40 + list.len(values) + text.len(7)
}
"#,
    );

    let shared_output = static_library_output_path(&array_root.join("target/ql/debug"), "lib");
    let interface_output = array_root.join("shared.qi");
    let executable_output = executable_output_path(&project_root.join("target/ql/debug"), "main");

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["run"]).arg(&project_root);
    let output = run_command_capture(&mut command, "`ql run` module-qualified dependency calls");
    let (stdout, stderr) = expect_exit_code(
        "project-run-module-qualified-calls",
        "package path run with two colliding module-qualified dependency calls",
        &output,
        43,
    )
    .expect("package-path `ql run` should bridge each module-qualified call to its own package");
    expect_silent_output(
        "project-run-module-qualified-calls",
        "package path run with two colliding module-qualified dependency calls",
        &stdout,
        &stderr,
    )
    .expect("module-qualified call program should leave stdout/stderr to the program");
    expect_file_exists(
        "project-run-module-qualified-calls",
        &shared_output,
        "first dependency package artifact",
        "package path run with two colliding module-qualified dependency calls",
    )
    .expect("module-qualified call program should build the first dependency package artifact");
    expect_file_exists(
        "project-run-module-qualified-calls",
        &interface_output,
        "synced dependency interface",
        "package path run with two colliding module-qualified dependency calls",
    )
    .expect("module-qualified call program should emit the dependency interface");
    expect_file_exists(
        "project-run-module-qualified-calls",
        &executable_output,
        "package executable",
        "package path run with two colliding module-qualified dependency calls",
    )
    .expect("module-qualified call program should emit the executable artifact");
}
