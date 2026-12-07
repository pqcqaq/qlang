mod support;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::{
    TempDir, expect_empty_stderr, expect_exit_code, expect_stdout_contains_all, expect_success,
    ql_command, run_command_capture, workspace_root,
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

const ENUM_HELPER: &str = r#"
package enumimp.helper

pub enum E {
    Ea,
    Eb(Int),
}

pub fn make() -> E {
    return E.Ea
}
"#;

/// A package module imports an enum from a sibling module of the SAME package.
/// `ql check` analyzed each module alone, so `use enumimp.helper.E` stayed an
/// imported path: `E.Ea` typed as `<unknown>` and `x == E.Ea` was rejected as
/// "expects structurally comparable operands". `ql build` inlines the sibling
/// modules, so it accepted the same source; the checks now analyze the same
/// merged copy and must accept it too.
#[test]
fn check_accepts_same_package_imported_enum_variant_and_equality() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-check-same-package-imported-enum");
    let project_root = temp.path().join("app");
    std::fs::create_dir_all(project_root.join("src"))
        .expect("create same-package enum source tree");
    temp.write(
        "app/qlang.toml",
        r#"
[package]
name = "enumimp"
"#,
    );
    temp.write("app/src/helper.ql", ENUM_HELPER);
    temp.write(
        "app/src/main.ql",
        r#"
use enumimp.helper.{E as E, make as make}

fn main(argc: Int, argv: *mut *mut U8) -> Int {
    let a: E = make()
    let b: E = make()
    if a == b {
        return 42
    }
    if b == E.Ea {
        return 42
    }
    return 1
}
"#,
    );

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.arg("check").arg(&project_root);
    let output = run_command_capture(&mut command, "`ql check` same-package imported enum");
    let (stdout, stderr) = expect_success(
        "project-check-same-package-imported-enum",
        "package check of a same-package imported enum",
        &output,
    )
    .expect("same-package imported enum should pass `ql check`");
    expect_stdout_contains_all(
        "project-check-same-package-imported-enum",
        &stdout,
        &["ok:", "helper.ql", "main.ql"],
    )
    .expect("both modules should be reported checked");
    expect_empty_stderr(
        "project-check-same-package-imported-enum",
        "package check of a same-package imported enum",
        &stderr,
    )
    .expect("same-package imported enum should not report errors");
}

/// The imported variant must be a real value at runtime, not only a type that
/// passes the checker: `E.Ea` has to construct the sibling module's variant and
/// two values of that type have to compare equal.
#[test]
fn run_package_path_compares_same_package_imported_enum_values() {
    if !toolchain_available("`ql run` same-package imported enum test") {
        return;
    }

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-run-same-package-imported-enum");
    let project_root = temp.path().join("app");
    std::fs::create_dir_all(project_root.join("src"))
        .expect("create same-package enum source tree");
    temp.write(
        "app/qlang.toml",
        r#"
[package]
name = "enumimp"
"#,
    );
    temp.write("app/src/helper.ql", ENUM_HELPER);
    temp.write(
        "app/src/main.ql",
        r#"
use enumimp.helper.{E as E, make as make}

fn main(argc: Int, argv: *mut *mut U8) -> Int {
    let a: E = make()
    let b: E = E.Ea
    if a == b {
        return 42
    }
    return 1
}
"#,
    );

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["run"]).arg(&project_root);
    let output = run_command_capture(&mut command, "`ql run` same-package imported enum");
    let (_stdout, stderr) = expect_exit_code(
        "project-run-same-package-imported-enum",
        "package path run of a same-package imported enum",
        &output,
        42,
    )
    .expect("same-package imported enum values should compare equal at runtime");
    expect_empty_stderr(
        "project-run-same-package-imported-enum",
        "package path run of a same-package imported enum",
        &stderr,
    )
    .expect("same-package imported enum run should keep stderr empty");
}
