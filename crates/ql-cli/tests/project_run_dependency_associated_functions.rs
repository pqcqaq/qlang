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

/// An associated function -- an `impl`/`extend` member declared without a
/// receiver -- used to cross the package boundary as nothing at all: the
/// exporting package emitted no `extern "c"` symbol for it and the consumer
/// had no declaration to lower, so every call failed with
/// "`dep.Thing.make` has no declaration in this module".
///
/// The bridge now gives it the same two-part shape its receiver-bearing
/// siblings have: the exporting package emits `__ql_bridge_method_<module>_
/// <Type>_<name>` (carrying the function's own body), and the consumer
/// declares that symbol, binds it as a `const` per local name a `use` gives
/// it, and splices an `impl`/`extend` block holding a receiver-less `fn` of
/// the same name so `Thing.make(...)` resolves too.
#[test]
fn run_package_path_supports_a_dependency_impl_associated_function() {
    if !toolchain_available("run_package_path_supports_a_dependency_impl_associated_function") {
        return;
    }

    let fixture = write_dependency_run_project(
        "ql-project-run-dependency-assoc-impl",
        r#"pub struct Thing {
    value: Int,
}

impl Thing {
    pub fn size() -> Int {
        return 7
    }

    pub fn make(value: Int) -> Thing {
        return Thing { value: value }
    }
}
"#,
        r#"use dep.Thing
use dep.Thing.size as size_of
use dep.Thing.make as make_thing

fn main() -> Int {
    let made: Thing = make_thing(40)
    return made.value + size_of() - 5
}
"#,
    );

    // 40 + 7 - 5
    expect_dependency_run_project_exits(
        "run",
        "build a consumer calling a dependency `impl` associated function",
        "`ql run app` with a dependency `impl Thing { pub fn make }`",
        &fixture,
        42,
    );
}

/// The same shape for an `extend` block on a dependency's own public struct,
/// which is reached through the type name exactly like an `impl` method is.
#[test]
fn run_package_path_supports_a_dependency_extend_associated_function() {
    if !toolchain_available("run_package_path_supports_a_dependency_extend_associated_function") {
        return;
    }

    let fixture = write_dependency_run_project(
        "ql-project-run-dependency-assoc-extend",
        r#"pub struct Thing {
    value: Int,
}

extend Thing {
    pub fn build(value: Int) -> Thing {
        return Thing { value: value }
    }

    pub fn label() -> String {
        return "lab"
    }
}
"#,
        r#"use dep.Thing
use dep.build as build_thing
use dep.label as label_of

fn main() -> Int {
    let made: Thing = build_thing(40)
    let text: String = label_of()
    return made.value + 2
}
"#,
    );

    // 40 + 2
    expect_dependency_run_project_exits(
        "run",
        "build a consumer calling a dependency `extend` associated function",
        "`ql run app` with a dependency `extend Thing { pub fn build }`",
        &fixture,
        42,
    );
}

/// An `extend <builtin>` associated function has no member spelling to import
/// and no receiver value to call it through, so the consumer names it as a
/// plain function of the module and the exporting package's wrapper carries the
/// function's own body.
#[test]
fn run_package_path_supports_a_dependency_builtin_extend_associated_function() {
    if !toolchain_available(
        "run_package_path_supports_a_dependency_builtin_extend_associated_function",
    ) {
        return;
    }

    let fixture = write_dependency_run_project(
        "ql-project-run-dependency-assoc-builtin",
        r#"extend Int {
    pub fn answer() -> Int {
        return 42
    }

    pub fn twice(self) -> Int {
        return self * 2
    }
}
"#,
        r#"use dep.answer as answer
use dep.Int.{twice}

fn main() -> Int {
    return answer() + 21.twice() - 42
}
"#,
    );

    // 42 + 42 - 42
    expect_dependency_run_project_exits(
        "run",
        "build a consumer calling a dependency builtin `extend` associated function",
        "`ql run app` with a dependency `extend Int { pub fn answer() }`",
        &fixture,
        42,
    );
}

/// A receiver-bearing method of the same type keeps working next to the new
/// associated functions: the bridge must not turn every member of a block into
/// a receiver-less one.
#[test]
fn run_package_path_still_supports_a_dependency_receiver_method() {
    if !toolchain_available("run_package_path_still_supports_a_dependency_receiver_method") {
        return;
    }

    let fixture = write_dependency_run_project(
        "ql-project-run-dependency-assoc-mixed",
        r#"pub struct Thing {
    value: Int,
}

impl Thing {
    pub fn make(value: Int) -> Thing {
        return Thing { value: value }
    }

    pub fn peek(self) -> Int {
        return self.value
    }
}
"#,
        r#"use dep.Thing
use dep.Thing.make as make_thing

fn main() -> Int {
    let made: Thing = make_thing(40)
    return made.peek() + 2
}
"#,
    );

    // 40 + 2
    expect_dependency_run_project_exits(
        "run",
        "build a consumer calling a receiver method next to an associated function",
        "`ql run app` with a dependency holding both kinds of member",
        &fixture,
        42,
    );
}
