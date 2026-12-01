mod support;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::{
    TempDir, expect_exit_code, expect_file_exists, expect_silent_output, ql_command,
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

/// Writes the fixture both tests run: `std.option` declares `Option[T]`,
/// `std.array` (an intermediate dependency) re-exports a function whose return
/// type is that imported aggregate, and the app depends only on `std.array`.
///
/// The app never declares a dependency on `std.option`, so the type reached
/// through the dependency bridge has to survive whatever spelling the consumer
/// picks for the import. Returns the app source root.
fn write_group_import_fixture(
    temp: &TempDir,
    app_name: &str,
    app_source: &str,
) -> std::path::PathBuf {
    std::fs::create_dir_all(temp.path().join("option/src"))
        .expect("create option source tree for group import test");
    std::fs::create_dir_all(temp.path().join("array/src"))
        .expect("create array source tree for group import test");
    std::fs::create_dir_all(temp.path().join(app_name).join("src"))
        .expect("create app source tree for group import test");

    temp.write(
        "option/qlang.toml",
        r#"
[package]
name = "std.option"
"#,
    );
    temp.write(
        "option/src/lib.ql",
        r#"
pub enum Option[T] {
    Some(T),
    None,
}
"#,
    );
    temp.write(
        "array/qlang.toml",
        r#"
[package]
name = "std.array"

[dependencies]
"std.option" = "../option"
"#,
    );
    temp.write(
        "array/src/lib.ql",
        r#"
use std.option.Option as Option

pub fn at(values: [Int; 3], index: Int) -> Option[Int] {
    if index == 1 {
        return Option.Some(values[1])
    }
    return Option.None
}
"#,
    );
    temp.write(
        &format!("{app_name}/qlang.toml"),
        r#"
[package]
name = "app"

[dependencies]
"std.array" = "../array"
"#,
    );
    temp.write(&format!("{app_name}/src/main.ql"), app_source);

    let app_root = temp.path().join(app_name);
    let array_root = temp.path().join("array");

    let interface_output = array_root.join("std.array.qi");
    let executable_output =
        support::executable_output_path(&app_root.join("target/ql/debug"), "main");

    let mut command = ql_command(&workspace_root());
    command.current_dir(temp.path());
    command.args(["run"]).arg(&app_root);
    let output = run_command_capture(&mut command, "`ql run` group import fixture");

    let case_name = "project-run-dependency-group-imports";
    let action = format!("package path run of the {app_name} spelling");

    // The historical failure of both gaps was a *silent* non-zero exit: the
    // program's own status was indistinguishable from a bridge rejection. Assert
    // the exact status and that nothing was written to stdout/stderr, which is
    // what pins "the bridge produced a working program", not "the compiler
    // mentioned something and quit".
    let (stdout, stderr) = expect_exit_code(case_name, &action, &output, 42)
        .expect("package-path `ql run` should lower the imported aggregate through the bridge");
    expect_silent_output(case_name, &action, &stdout, &stderr)
        .expect("group-import program should leave stdout/stderr to the program");
    expect_file_exists(
        case_name,
        &interface_output,
        "synced intermediate dependency interface",
        &action,
    )
    .expect("group-import program should emit the intermediate dependency interface");
    expect_file_exists(case_name, &executable_output, "package executable", &action)
        .expect("group-import program should emit the executable artifact");

    app_root
}

/// A consumer that reaches an imported aggregate through a *group import*
/// (`use std.option.{Option}`) while depending only on the intermediate
/// package. This spelling used to be reported as broken ("imported value
/// lowering yet" / silent exit 1); on HEAD it lowers, and this pins it.
#[test]
fn run_package_path_supports_group_imported_types_from_transitive_dependency() {
    if !toolchain_available("`ql run` group import of a transitive dependency type test") {
        return;
    }

    let temp = TempDir::new("ql-project-run-dependency-group-imports");
    let _app_root = write_group_import_fixture(
        &temp,
        "app_group_import",
        r#"
use std.array.at as at
use std.option.{Option}

fn main() -> Int {
    let values: [Int; 3] = [10, 20, 30]
    let probe: Option[Int] = at(values, 1)
    match probe {
        Option.Some(value) => {
            if value == 20 {
                return 42
            }
            return 1
        }
        Option.None => {
            return 2
        }
    }
}
"#,
    );
}

/// The same program written with the *module-qualified* spelling
/// (`use std.array as array` + `array.at(...)` + `use std.option.Option as
/// Option`). Pinning both spellings side by side keeps one from being fixed
/// while the other silently rots.
#[test]
fn run_package_path_supports_module_qualified_calls_with_transitive_types() {
    if !toolchain_available("`ql run` module-qualified call with a transitive dependency type test")
    {
        return;
    }

    let temp = TempDir::new("ql-project-run-dependency-qualified-imports");
    let _app_root = write_group_import_fixture(
        &temp,
        "app_qualified_import",
        r#"
use std.array as array
use std.option.Option as Option

fn main() -> Int {
    let values: [Int; 3] = [10, 20, 30]
    let probe: Option[Int] = array.at(values, 1)
    match probe {
        Option.Some(value) => {
            if value == 20 {
                return 42
            }
            return 1
        }
        Option.None => {
            return 2
        }
    }
}
"#,
    );
}
