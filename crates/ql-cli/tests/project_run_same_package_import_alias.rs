mod support;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::{
    TempDir, expect_exit_code, expect_silent_output, ql_command, run_command_capture,
    workspace_root,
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

/// `use <own package> as <alias>` leaves `<alias>.<symbol>` member reads in the
/// build unit, and the backend lowers the alias base as an imported value. The
/// inlining pass rewrites those reads to the bare symbol, which the same unit
/// now declares.
#[test]
fn run_package_path_lowers_a_same_package_module_alias_call() {
    if !toolchain_available("`ql run` same-package module alias test") {
        return;
    }

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-run-same-package-module-alias");
    let project_root = temp.path().join("app");
    std::fs::create_dir_all(project_root.join("src"))
        .expect("create same-package module alias source tree");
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
pub fn twice(value: Int) -> Int {
    return value * 2
}
"#,
    );
    temp.write(
        "app/src/main.ql",
        r#"
use app as root

fn main() -> Int {
    return root.twice(21)
}
"#,
    );

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["run"]).arg(&project_root);
    let output = run_command_capture(&mut command, "`ql run` same-package module alias");
    let (stdout, stderr) = expect_exit_code(
        "project-run-same-package-module-alias",
        "package path run of a same-package module alias call",
        &output,
        42,
    )
    .expect("`ql run` should lower a same-package module alias call");
    expect_silent_output(
        "project-run-same-package-module-alias",
        "package path run of a same-package module alias call",
        &stdout,
        &stderr,
    )
    .expect("same-package module alias program should leave stdout/stderr to the program");
}
