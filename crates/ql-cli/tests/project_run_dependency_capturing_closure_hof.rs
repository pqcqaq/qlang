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

/// P2b1: a non-destruct scalar capturing closure crosses the package boundary
/// by value: the dependency can return one and consume one through a
/// higher-order function, and the app can both consume the dependency's
/// closure and pass its own closure into the dependency's HOF.
#[test]
fn run_package_path_supports_capturing_closures_across_the_package_boundary() {
    if !toolchain_available(
        "run_package_path_supports_capturing_closures_across_the_package_boundary",
    ) {
        return;
    }

    let fixture = write_dependency_run_project(
        "ql-project-run-dependency-capturing-closure-hof",
        r#"pub fn make_adder(step: Int) -> (Int) -> Int {
    return (x: Int) => x + step
}

pub fn apply_twice(f: (Int) -> Int, value: Int) -> Int {
    return f(f(value))
}
"#,
        r#"use dep.apply_twice as apply_twice
use dep.make_adder as make_adder

fn main() -> Int {
    let plus_five = make_adder(5)
    let k: Int = 2
    return apply_twice(plus_five, apply_twice((x: Int) => x + k, 31))
}
"#,
    );

    expect_dependency_run_project_exits(
        "run",
        "capturing closures as values across the package boundary",
        "`ql run app` with dependency HOF round-tripping capturing closures",
        &fixture,
        45,
    );
}
