//! Runs a project whose root package imports a dependency's `extend <builtin>`
//! method **by its bare name** and uses it as a value.
//!
//! The dependency bridge used to carry such a method only as a member spelling
//! (`extend String { pub fn size(self) }`), so `apply(size, text)` named no
//! local item and the backend reported `imported value lowering`. The bridge now
//! also renders the free forwarder the bare name needs.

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

const BUILTIN_EXTEND_DEPENDENCY: &str = r#"
extend String {
    pub fn size(self) -> Int {
        return 42
    }
}
"#;

#[test]
fn run_package_path_uses_imported_extend_method_as_value() {
    if !toolchain_available("`ql run` imported extend method value test") {
        return;
    }

    let fixture = write_dependency_run_project(
        "ql-project-run-imported-extend-method-value",
        BUILTIN_EXTEND_DEPENDENCY,
        r#"
use dep.String.{size}

fn apply(transform: (String) -> Int, text: String) -> Int {
    return transform(text)
}

fn main() -> Int {
    return apply(size, "forty-two") + 0
}
"#,
    );
    expect_dependency_run_project_exits(
        "project-run-imported-extend-method-value",
        "package path run with an imported extend method as a value",
        "`ql run` imported extend method value",
        &fixture,
        42,
    );
}

#[test]
fn run_package_path_calls_imported_extend_method_by_bare_name() {
    if !toolchain_available("`ql run` imported extend method bare call test") {
        return;
    }

    let fixture = write_dependency_run_project(
        "ql-project-run-imported-extend-method-bare-call",
        BUILTIN_EXTEND_DEPENDENCY,
        r#"
use dep.String.size

fn main() -> Int {
    return size("forty-two")
}
"#,
    );
    expect_dependency_run_project_exits(
        "project-run-imported-extend-method-bare-call",
        "package path run with a bare-name call of an imported extend method",
        "`ql run` imported extend method bare call",
        &fixture,
        42,
    );
}

#[test]
fn run_package_path_uses_imported_extend_method_args_as_value() {
    if !toolchain_available("`ql run` imported extend method with params as value test") {
        return;
    }

    let fixture = write_dependency_run_project(
        "ql-project-run-imported-extend-method-params-value",
        r#"
extend String {
    pub fn plus(self, value: Int) -> Int {
        return value + 2
    }
}
"#,
        r#"
use dep.String.plus

fn apply(transform: (String, Int) -> Int, text: String, value: Int) -> Int {
    return transform(text, value)
}

fn main() -> Int {
    return apply(plus, "forty-two", 40)
}
"#,
    );
    expect_dependency_run_project_exits(
        "project-run-imported-extend-method-params-value",
        "package path run with an imported extend method with parameters as a value",
        "`ql run` imported extend method params value",
        &fixture,
        42,
    );
}

#[test]
fn run_package_path_prefers_its_own_definition_of_an_imported_extend_method_name() {
    if !toolchain_available("`ql run` imported extend method local shadow test") {
        return;
    }

    let fixture = write_dependency_run_project(
        "ql-project-run-imported-extend-method-local-shadow",
        BUILTIN_EXTEND_DEPENDENCY,
        r#"
use dep.String.{size}

fn size(text: String) -> Int {
    return 1
}

fn main() -> Int {
    return apply(size, "x")
}

fn apply(transform: (String) -> Int, text: String) -> Int {
    return transform(text)
}
"#,
    );
    expect_dependency_run_project_exits(
        "project-run-imported-extend-method-local-shadow",
        "package path run with the consumer's own definition of the imported name",
        "`ql run` imported extend method local shadow",
        &fixture,
        1,
    );
}

/// A dependency's plain free function as a value is the shape that already
/// worked before the `extend`-method half was bridged -- it keeps working, and
/// it is the control for the method cases above.
#[test]
fn run_package_path_uses_imported_free_function_as_value() {
    if !toolchain_available("`ql run` imported free function value test") {
        return;
    }

    let fixture = write_dependency_run_project(
        "ql-project-run-imported-free-function-value",
        r#"
pub fn twice(value: Int) -> Int {
    return value * 2
}
"#,
        r#"
use dep.twice

fn apply(transform: (Int) -> Int, value: Int) -> Int {
    return transform(value)
}

fn main() -> Int {
    return apply(twice, 21)
}
"#,
    );
    expect_dependency_run_project_exits(
        "project-run-imported-free-function-value",
        "package path run with an imported free function as a value",
        "`ql run` imported free function value",
        &fixture,
        42,
    );
}

/// The same free function reached through a dependency that re-exports it by an
/// alias the consumer picks.
#[test]
fn run_package_path_uses_aliased_imported_free_function_as_value() {
    if !toolchain_available("`ql run` aliased imported free function value test") {
        return;
    }

    let fixture = write_dependency_run_project(
        "ql-project-run-imported-free-function-value-alias",
        r#"
pub fn twice(value: Int) -> Int {
    return value * 2
}
"#,
        r#"
use dep.twice as double

fn apply(transform: (Int) -> Int, value: Int) -> Int {
    return transform(value)
}

fn main() -> Int {
    return apply(double, 21)
}
"#,
    );
    expect_dependency_run_project_exits(
        "project-run-imported-free-function-value-alias",
        "package path run with an aliased imported free function as a value",
        "`ql run` aliased imported free function value",
        &fixture,
        42,
    );
}
