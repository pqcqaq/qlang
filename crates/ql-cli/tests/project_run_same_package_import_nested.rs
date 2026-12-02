mod support;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::{
    TempDir, executable_output_path, expect_exit_code, expect_silent_output, ql_command,
    run_command_capture, workspace_root,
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

/// A package whose `lib.ql` itself imports a nested `src/deep/core.ql` module:
/// a build unit is one source file, so the nested module's items have to be
/// inlined into the library target before the library can call them.
#[test]
fn run_package_path_lowers_a_same_package_import_from_a_nested_module() {
    if !toolchain_available("`ql run` nested same-package import test") {
        return;
    }

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-run-nested-same-package-import");
    let project_root = temp.path().join("app");
    std::fs::create_dir_all(project_root.join("src/deep"))
        .expect("create nested same-package import source tree");
    temp.write(
        "app/qlang.toml",
        r#"
[package]
name = "app"
"#,
    );
    temp.write(
        "app/src/lib.ql",
        r#"
use app.deep.core.five

pub fn fifteen() -> Int {
    return five() + five() + five()
}
"#,
    );
    temp.write(
        "app/src/deep/core.ql",
        r#"
package app.deep.core

pub fn five() -> Int {
    return 5
}
"#,
    );
    temp.write(
        "app/src/main.ql",
        r#"
use app.fifteen

fn main() -> Int {
    return fifteen()
}
"#,
    );

    let output_path = executable_output_path(&project_root.join("target/ql/debug"), "main");
    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["run"]).arg(&project_root);
    let output = run_command_capture(&mut command, "`ql run` nested same-package import");
    let (stdout, stderr) = expect_exit_code(
        "project-run-nested-same-package-import",
        "package path run of a nested same-package module import",
        &output,
        15,
    )
    .expect("`ql run` should lower a nested same-package module import");
    expect_silent_output(
        "project-run-nested-same-package-import",
        "package path run of a nested same-package module import",
        &stdout,
        &stderr,
    )
    .expect("nested same-package import program should leave stdout/stderr to the program");
    let _ = output_path;
}
