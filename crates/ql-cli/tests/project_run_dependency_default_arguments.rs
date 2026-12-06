mod support;

use ql_driver::{discover_toolchain, ToolchainOptions};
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

/// A public function that declares a parameter default is callable across the
/// package boundary with that argument omitted.
///
/// The consumer reaches a bridged function through a `const` callable value when
/// the function is bridged, and a callable type carries no parameter defaults at
/// all, so every omitted argument used to be rejected for arity before the
/// exporting package was involved. The bridge now renders the consumer-side
/// callable as a real function, whose parameter list keeps the defaults.
#[test]
fn run_package_path_supports_a_dependency_function_default_argument() {
    if !toolchain_available("run_package_path_supports_a_dependency_function_default_argument") {
        return;
    }

    let fixture = write_dependency_run_project(
        "ql-project-run-dependency-default-fn",
        r#"pub fn add(a: Int, b: Int = 3) -> Int {
    return a + b
}
"#,
        r#"use dep.add as plus
use dep as d

fn main() -> Int {
    return plus(4) + d.add(4) + plus(b: 5, a: 1)
}
"#,
    );

    // (4 + 3) + (4 + 3) + (1 + 5)
    expect_dependency_run_project_exits(
        "run",
        "build a consumer omitting a dependency function's default argument",
        "`ql run app` calling a dependency function with a defaulted parameter",
        &fixture,
        20,
    );
}

/// A method, an associated function, and a struct field declared with defaults
/// all keep them across the package boundary.
#[test]
fn run_package_path_supports_dependency_method_and_field_defaults() {
    if !toolchain_available("run_package_path_supports_dependency_method_and_field_defaults") {
        return;
    }

    let fixture = write_dependency_run_project(
        "ql-project-run-dependency-default-method",
        r#"pub struct Counter {
    pub value: Int,
    pub step: Int = 1,
}

impl Counter {
    pub fn bump(self, by: Int = 2) -> Int {
        return self.value + by
    }

    pub fn make(start: Int = 10) -> Counter {
        return Counter { value: start }
    }
}
"#,
        r#"use dep.Counter

fn main() -> Int {
    var counter: Counter = Counter.make()
    let first: Int = counter.bump()
    let second: Int = counter.bump(5)
    return first + second + counter.step
}
"#,
    );

    // (10 + 2) + (10 + 5) + 1
    expect_dependency_run_project_exits(
        "run",
        "build a consumer omitting dependency method, associated function, and field defaults",
        "`ql run app` calling a dependency method with defaulted parameters",
        &fixture,
        28,
    );
}

/// A defaulted argument and a `?` propagation compose: the omitted argument is
/// inlined where the call is lowered, and the propagated operand still types as
/// the dependency's own enum.
#[test]
fn run_package_path_supports_a_defaulted_argument_through_a_question_mark_chain() {
    if !toolchain_available(
        "run_package_path_supports_a_defaulted_argument_through_a_question_mark_chain",
    ) {
        return;
    }

    let fixture = write_dependency_run_project(
        "ql-project-run-dependency-default-question",
        r#"pub enum Outcome[T, E] {
    Ok(T),
    Err(E),
}

pub fn risky(value: Int = 4) -> Outcome[Int, Int] {
    if value > 0 {
        return Outcome.Ok(value)
    }
    return Outcome.Err(0 - value)
}
"#,
        r#"use dep.Outcome as Outcome
use dep.risky as risky

fn run() -> Outcome[Int, Int] {
    let good: Int = risky()?
    return Outcome.Ok(good + 1)
}

fn main() -> Int {
    let result: Outcome[Int, Int] = run()
    match result {
        Outcome.Ok(value) => { return value }
        Outcome.Err(_) => { return 0 }
    }
}
"#,
    );

    // risky() defaults to 4, then run() adds 1.
    expect_dependency_run_project_exits(
        "run",
        "build a consumer propagating `?` from a dependency call with a defaulted argument",
        "`ql run app` combining `?` propagation with an omitted default argument",
        &fixture,
        5,
    );
}

/// A generic function and a generic `impl` method both keep their parameter
/// defaults across the package boundary: the specializer orders the call's
/// arguments against the dependency's parameter list, so a left-out defaulted
/// parameter must neither fail the arity match nor lose the default on the
/// specialized forwarder.
#[test]
fn run_package_path_supports_generic_dependency_defaults() {
    if !toolchain_available("run_package_path_supports_generic_dependency_defaults") {
        return;
    }

    let fixture = write_dependency_run_project(
        "ql-project-run-dependency-default-generic",
        r#"pub struct Wrapper[T] {
    pub value: T,
}

impl[T] Wrapper[T] {
    pub fn with_default(self, extra: Int = 3) -> Int {
        return extra + 1
    }
}

pub fn pick[T](value: T, extra: Int = 2) -> Int {
    return extra
}
"#,
        r#"use dep.Wrapper
use dep.pick as pick

fn main() -> Int {
    let wrapper: Wrapper[Int] = Wrapper { value: 10 }
    let a: Int = wrapper.with_default()
    let b: Int = pick(7)
    return a + b
}
"#,
    );

    // (3 + 1) + 2
    expect_dependency_run_project_exits(
        "run",
        "build a consumer omitting defaults of a dependency generic function and generic method",
        "`ql run app` calling a dependency generic function and generic method with defaults",
        &fixture,
        6,
    );
}
