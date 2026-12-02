//! Runs projects whose root package calls generic functions of a direct dependency.
//!
//! Each case covers one shape the generic bridge has to handle on its own: the
//! type parameter bound only by a parameter whose type is a struct of the
//! dependency, a module-qualified generic call, a generic body that calls a
//! concrete helper of its own package, and a struct type named qualified at the
//! call site.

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

const STRUCT_PARAMETER_DEPENDENCY: &str = r#"
pub struct Wrapper[T] {
    value: T,
}

pub fn wrap[T](value: T) -> Wrapper[T] {
    return Wrapper { value: value }
}

pub fn unwrap_value[T](wrapper: Wrapper[T]) -> T {
    return wrapper.value
}
"#;

#[test]
fn run_package_path_binds_generic_from_struct_parameter() {
    if !toolchain_available("`ql run` dependency generic struct parameter test") {
        return;
    }

    let fixture = write_dependency_run_project(
        "ql-project-run-dependency-generic-struct-parameter",
        STRUCT_PARAMETER_DEPENDENCY,
        r#"
use dep.Wrapper as Wrapper
use dep.unwrap_value as unwrap_value
use dep.wrap as wrap

fn main() -> Int {
    let wrapper: Wrapper[Int] = wrap(40)
    let value: Int = unwrap_value(wrapper)
    return value + 2
}
"#,
    );
    expect_dependency_run_project_exits(
        "project-run-dependency-generic-struct-parameter",
        "package path run with dependency generic struct parameter",
        "`ql run` dependency generic struct parameter",
        &fixture,
        42,
    );
}

#[test]
fn run_package_path_supports_module_qualified_generic_calls() {
    if !toolchain_available("`ql run` dependency generic module qualified call test") {
        return;
    }

    let fixture = write_dependency_run_project(
        "ql-project-run-dependency-generic-module-qualified-call",
        r#"
pub fn identity[T](value: T) -> T {
    return value
}

pub fn first[T, N](values: [T; N]) -> T {
    return values[0]
}
"#,
        r#"
use dep as dep

fn main() -> Int {
    let value: Int = dep.identity(7)
    let picked: Int = dep.first([5, 8, 13])
    return value + picked
}
"#,
    );
    expect_dependency_run_project_exits(
        "project-run-dependency-generic-module-qualified-call",
        "package path run with dependency generic module qualified call",
        "`ql run` dependency generic module qualified call",
        &fixture,
        12,
    );
}

#[test]
fn run_package_path_forwards_concrete_helper_called_by_generic_body() {
    if !toolchain_available("`ql run` dependency generic concrete helper test") {
        return;
    }

    let fixture = write_dependency_run_project(
        "ql-project-run-dependency-generic-concrete-helper",
        r#"
pub fn bump(value: Int) -> Int {
    return value + 1
}

pub fn twice[T](value: T) -> Int {
    return bump(20) + bump(21)
}
"#,
        r#"
use dep.twice as twice

fn main() -> Int {
    return twice(0) + 1
}
"#,
    );
    expect_dependency_run_project_exits(
        "project-run-dependency-generic-concrete-helper",
        "package path run with dependency generic concrete helper",
        "`ql run` dependency generic concrete helper",
        &fixture,
        44,
    );
}
