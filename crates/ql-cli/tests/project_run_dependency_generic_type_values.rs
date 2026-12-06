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

/// An associated function declared on a *generic* dependency enum
/// (`impl[T, E] Res[T, E] { pub fn ok(..) -> Res[T, E] }`) used to cross the
/// boundary as nothing: the consumer's `Res.ok(..)` reported "unknown variant
/// `ok` in enum `Result`" because the generic method mirror only accepted
/// generic structs. The mirror now covers generic enums too, so one mirrored
/// `impl[T, E]` block serves every instantiation the consumer uses.
#[test]
fn run_package_path_supports_a_generic_enum_associated_function_qualified() {
    if !toolchain_available(
        "run_package_path_supports_a_generic_enum_associated_function_qualified",
    ) {
        return;
    }

    let fixture = write_dependency_run_project(
        "ql-project-run-dependency-generic-enum-assoc-qualified",
        r#"pub enum Res[T, E] {
    Ok(T),
    Err(E),
}

impl[T, E] Res[T, E] {
    pub fn ok(value: T, error: E) -> Res[T, E] {
        let _ = error
        return Res.Ok(value)
    }
}
"#,
        r#"use dep.Res as Res

fn main() -> Int {
    let r: Res[Int, String] = Res.ok(42, "e")
    return match r {
        Res.Ok(v) => v,
        Res.Err(_) => 0,
    }
}
"#,
    );

    expect_dependency_run_project_exits(
        "run",
        "call a qualified associated function on a dependency generic enum",
        "`ql run app` with `Res.ok(..)` on a dependency generic enum",
        &fixture,
        42,
    );
}

/// The bare-name import of that same associated function: `use dep.Res.ok`
/// followed by `ok(42, "e")`. The bridge binds the imported local name by
/// declaring a generic free forwarder, because a generic associated function has
/// no single instantiation a `const` alias could stand for.
#[test]
fn run_package_path_supports_a_generic_enum_associated_function_bare_import() {
    if !toolchain_available(
        "run_package_path_supports_a_generic_enum_associated_function_bare_import",
    ) {
        return;
    }

    let fixture = write_dependency_run_project(
        "ql-project-run-dependency-generic-enum-assoc-bare",
        r#"pub enum Res[T, E] {
    Ok(T),
    Err(E),
}

impl[T, E] Res[T, E] {
    pub fn ok(value: T, error: E) -> Res[T, E] {
        let _ = error
        return Res.Ok(value)
    }
}
"#,
        r#"use dep.Res as Res
use dep.Res.ok

fn main() -> Int {
    let r: Res[Int, String] = ok(42, "e")
    return match r {
        Res.Ok(v) => v,
        Res.Err(_) => 0,
    }
}
"#,
    );

    expect_dependency_run_project_exits(
        "run",
        "import a generic enum associated function by bare name",
        "`ql run app` with `use dep.Res.ok` then `ok(..)`",
        &fixture,
        42,
    );
}

/// The same bare-name import for a generic *struct* associated function. A
/// generic function has no address to alias, so without the generated forwarder
/// the imported name lowered as `Constant::Import` and failed with
/// "`dep.Box2.make` has no declaration in this module".
#[test]
fn run_package_path_supports_a_generic_struct_associated_function_bare_import() {
    if !toolchain_available(
        "run_package_path_supports_a_generic_struct_associated_function_bare_import",
    ) {
        return;
    }

    let fixture = write_dependency_run_project(
        "ql-project-run-dependency-generic-struct-assoc-bare",
        r#"pub struct Box2[T] {
    value: T,
}

impl[T] Box2[T] {
    pub fn make(value: T) -> Box2[T] {
        return Box2 { value: value }
    }

    pub fn get(self) -> T {
        return self.value
    }
}
"#,
        r#"use dep.Box2 as Box2
use dep.Box2.make as make

fn main() -> Int {
    let b: Box2[Int] = make(41)
    return b.get() + 1
}
"#,
    );

    expect_dependency_run_project_exits(
        "run",
        "import a generic struct associated function by bare name",
        "`ql run app` with `use dep.Box2.make as make` then `make(..)`",
        &fixture,
        42,
    );
}

/// A cross-package generic parameter type: the consumer declares its own generic
/// function whose type parameter flows into a dependency generic type
/// (`fn make_box[T](value: T) -> Box2[T]`). The consumer's local generic
/// instantiation has to reach the mirrored dependency block, which used to fail
/// because the consumer's own generic function had no rendered specialization.
#[test]
fn run_package_path_supports_a_consumer_generic_function_over_a_dependency_generic_type() {
    if !toolchain_available(
        "run_package_path_supports_a_consumer_generic_function_over_a_dependency_generic_type",
    ) {
        return;
    }

    let fixture = write_dependency_run_project(
        "ql-project-run-dependency-consumer-generic-over-dep-type",
        r#"pub struct Box2[T] {
    value: T,
}

impl[T] Box2[T] {
    pub fn make(value: T) -> Box2[T] {
        return Box2 { value: value }
    }

    pub fn get(self) -> T {
        return self.value
    }
}
"#,
        r#"use dep.Box2 as Box2

fn make_box[T](value: T) -> Box2[T] {
    return Box2.make(value)
}

fn main() -> Int {
    let b: Box2[Int] = make_box(41)
    return b.get() + 1
}
"#,
    );

    expect_dependency_run_project_exits(
        "run",
        "specialize a consumer generic function over a dependency generic type",
        "`ql run app` with a consumer generic function returning a dependency generic type",
        &fixture,
        42,
    );
}
