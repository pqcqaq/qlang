mod support;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::project_run_dependencies::{
    expect_dependency_run_project_exits, write_dependency_run_project,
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

/// A dependency function written without `-> …` returns `Void`.
///
/// The bridge used to render the consumer's callable type for such a function as
/// `(String) -> ()` while declaring the generated `extern "c" fn` as returning
/// `Void`, so every consumer failed with `global value has type mismatch:
/// expected `(String) -> ()`, found `(String) -> Void``. Both spellings now say
/// `Void`, and the call runs.
#[test]
fn run_package_path_supports_dependency_implicit_void_function() {
    if !toolchain_available("`ql run` dependency implicit Void function test") {
        return;
    }

    let fixture = write_dependency_run_project(
        "ql-project-run-dependency-implicit-void-function",
        "pub fn notify(text: String) { }\n",
        r#"
use dep.notify

fn main() -> Int {
    notify("hi")
    return 23
}
"#,
    );
    expect_dependency_run_project_exits(
        "project-run-dependency-implicit-void-function",
        "package path run with dependency implicit Void function",
        "`ql run` dependency implicit Void function",
        &fixture,
        23,
    );
}

/// The explicit spelling of the same function, which must keep working.
#[test]
fn run_package_path_supports_dependency_explicit_void_function() {
    if !toolchain_available("`ql run` dependency explicit Void function test") {
        return;
    }

    let fixture = write_dependency_run_project(
        "ql-project-run-dependency-explicit-void-function",
        "pub fn notify(text: String) -> Void { }\n",
        r#"
use dep.notify

fn main() -> Int {
    notify("hi")
    return 24
}
"#,
    );
    expect_dependency_run_project_exits(
        "project-run-dependency-explicit-void-function",
        "package path run with dependency explicit Void function",
        "`ql run` dependency explicit Void function",
        &fixture,
        24,
    );
}

/// Binding the function as a value renders the callable type too, so an implicit
/// `Void` return has to agree there as well.
#[test]
fn run_package_path_supports_dependency_implicit_void_function_value_alias() {
    if !toolchain_available("`ql run` dependency implicit Void function value alias test") {
        return;
    }

    let fixture = write_dependency_run_project(
        "ql-project-run-dependency-implicit-void-function-value-alias",
        "pub fn notify(text: String) { }\n",
        r#"
use dep.notify

fn main() -> Int {
    let send = notify
    send("hi")
    return 25
}
"#,
    );
    expect_dependency_run_project_exits(
        "project-run-dependency-implicit-void-function-value-alias",
        "package path run with dependency implicit Void function value alias",
        "`ql run` dependency implicit Void function value alias",
        &fixture,
        25,
    );
}
