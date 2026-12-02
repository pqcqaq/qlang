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

/// A consumer that builds a dependency's public struct through the
/// package-qualified path (`dep.S`) must construct the same type the unqualified
/// literal does.
///
/// The literal names its type by a path whose first segment is the imported
/// package, so the type reaches code generation as an unresolved declared name
/// rather than as a resolved item. The declaration itself is part of the consumer
/// module because the build bridged it out of the exporting package.
#[test]
fn run_package_path_supports_a_package_qualified_dependency_struct_literal() {
    if !toolchain_available("`ql run` package-qualified dependency struct literal test") {
        return;
    }

    let fixture = write_dependency_run_project(
        "ql-project-run-qualified-dependency-struct-literal",
        "pub struct S {
    pub slot: Int,
}

pub fn slot_of(value: S) -> Int {
    return value.slot
}
",
        "use dep.S as S
use dep.slot_of as slot_of

fn main() -> Int {
    let plain: S = S { slot: 2 }
    let qualified = dep.S { slot: plain.slot + 5 }
    return slot_of(qualified)
}
",
    );
    expect_dependency_run_project_exits(
        "project-run-qualified-dependency-struct-literal",
        "package path run with a package-qualified dependency struct literal",
        "`ql run` package-qualified dependency struct literal",
        &fixture,
        7,
    );
}
