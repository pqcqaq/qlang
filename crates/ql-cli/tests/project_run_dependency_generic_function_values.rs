mod support;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::project_run_dependencies::{
    expect_dependency_run_project_exits, write_dependency_run_project,
};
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

/// A dependency's generic function used as a *value* used to cross the package
/// boundary as nothing: the bridge only rendered one specialization per call
/// site, and a value position has no call site. The dependency value then
/// reached the backend as `Constant::Import`, which has no declaration in the
/// consumer, so it failed with
/// "`dep.is_none` has no declaration in this module".
///
/// The bridge now infers the instantiation from the expected function signature
/// (an argument the consumer passes it to, or an annotated `let`), renders the
/// specialized forwarder, and rewrites the identifier occurrence to it.
#[test]
fn run_package_path_supports_a_generic_function_as_a_call_argument() {
    if !toolchain_available("run_package_path_supports_a_generic_function_as_a_call_argument") {
        return;
    }

    let fixture = write_dependency_run_project(
        "ql-project-run-dependency-generic-function-argument",
        r#"pub enum Option[T] {
    Some(T),
    None,
}

pub fn is_none[T](value: Option[T]) -> Bool {
    return match value {
        Option.Some(_) => false,
        Option.None => true,
    }
}
"#,
        r#"use dep.Option as Option
use dep.is_none as is_none

fn check(pred: (Option[Int]) -> Bool, value: Option[Int]) -> Bool {
    return pred(value)
}

fn main() -> Int {
    if check(is_none, Option.None) {
        return 42
    }
    return 1
}
"#,
    );

    expect_dependency_run_project_exits(
        "run",
        "pass a dependency generic function as a call argument",
        "`ql run app` with a dependency generic function in value position",
        &fixture,
        42,
    );
}

/// The annotated binding shape: `let f: (Option[Int]) -> Bool = is_none`. The
/// declared type is the only source of the type arguments here, and the bridge
/// has to read the instantiation off it before the backend ever sees the value.
#[test]
fn run_package_path_supports_a_generic_function_as_an_annotated_value() {
    if !toolchain_available("run_package_path_supports_a_generic_function_as_an_annotated_value") {
        return;
    }

    let fixture = write_dependency_run_project(
        "ql-project-run-dependency-generic-function-binding",
        r#"pub enum Option[T] {
    Some(T),
    None,
}

pub fn is_none[T](value: Option[T]) -> Bool {
    return match value {
        Option.Some(_) => false,
        Option.None => true,
    }
}
"#,
        r#"use dep.Option as Option
use dep.is_none as is_none

fn main() -> Int {
    let f: (Option[Int]) -> Bool = is_none
    if f(Option.None) {
        return 42
    }
    return 1
}
"#,
    );

    expect_dependency_run_project_exits(
        "run",
        "bind a dependency generic function as an annotated value",
        "`ql run app` with an annotated binding of a dependency generic function",
        &fixture,
        42,
    );
}

/// The stdlib spelling from the supported-surface table: `use std.option.is_none`
/// followed by `check(is_none, x)`. `std.option` crosses the boundary like any
/// other dependency package once it is declared as one (the workspace copies the
/// package in, the same way `ql init` scaffolds it), so the same inference and
/// specialization path applies to the real stdlib function, not just a
/// dependency's own enum.
#[test]
fn run_package_path_supports_std_option_generic_function_as_a_value() {
    if !toolchain_available("run_package_path_supports_std_option_generic_function_as_a_value") {
        return;
    }

    let workspace_root = workspace_root();
    let stdlib_option = workspace_root.join("stdlib/packages/option");
    let temp = TempDir::new("ql-project-run-std-option-generic-function-value");
    temp.write(
        "option/qlang.toml",
        &std::fs::read_to_string(stdlib_option.join("qlang.toml"))
            .expect("read std.option package manifest"),
    );
    temp.write(
        "option/src/lib.ql",
        &std::fs::read_to_string(stdlib_option.join("src/lib.ql"))
            .expect("read std.option package source"),
    );
    temp.write(
        "app/qlang.toml",
        r#"
[package]
name = "app"

[dependencies]
"std.option" = "../option"
"#,
    );
    temp.write(
        "app/src/main.ql",
        r#"use std.option.Option
use std.option.is_none as is_none

fn check(pred: (Option[Int]) -> Bool, value: Option[Int]) -> Bool {
    return pred(value)
}

fn main() -> Int {
    if check(is_none, Option.None) {
        return 42
    }
    return 1
}
"#,
    );

    let project_root = temp.path().join("app");
    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["run"]).arg(&project_root);
    let output = run_command_capture(
        &mut command,
        "`ql run` std.option generic function as a value",
    );
    let (stdout, stderr) = expect_exit_code(
        "project-run-std-option-generic-function-value",
        "pass `std.option.is_none` as a call argument",
        &output,
        42,
    )
    .expect("`ql run` should bridge `std.option.is_none` used as a value");
    expect_silent_output(
        "project-run-std-option-generic-function-value",
        "pass `std.option.is_none` as a call argument",
        &stdout,
        &stderr,
    )
    .expect("the program should leave stdout/stderr to itself");
}
