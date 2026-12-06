//! Cross-package trait default methods (M2-S3): a dependency trait default
//! method body is carried by the dependency interface, bridged into the
//! consumer, and every caller shape resolves to the same emitted copy without
//! an indirect call.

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

const NAMED_DEPENDENCY: &str = r#"
pub trait Named {
    fn name(self) -> Int {
        return 7
    }
}

pub struct Known {
    pub value: Int,
}

impl Named for Known {}

pub fn make_known() -> Known {
    return Known { value: 3 }
}
"#;

#[test]
fn run_package_path_supports_dependency_trait_default_method_direct_calls() {
    if !toolchain_available("`ql run` dependency trait default method direct call test") {
        return;
    }

    let fixture = write_dependency_run_project(
        "ql-project-run-dependency-trait-default-direct",
        NAMED_DEPENDENCY,
        r#"
use dep.make_known as make_known
use dep.Known as Known

fn main() -> Int {
    let known: Known = make_known()
    return known.name()
}
"#,
    );
    expect_dependency_run_project_exits(
        "project-run-dependency-trait-default-direct",
        "package path run with dependency trait default method direct call",
        "`ql run` dependency trait default method direct call",
        &fixture,
        7,
    );
}

#[test]
fn run_package_path_supports_dependency_trait_default_methods_through_generic_bounds() {
    if !toolchain_available("`ql run` dependency trait default method generic bound test") {
        return;
    }

    let fixture = write_dependency_run_project(
        "ql-project-run-dependency-trait-default-generic-bound",
        NAMED_DEPENDENCY,
        r#"
use dep.make_known as make_known
use dep.Known as Known
use dep.Named as Named

fn read_name[T: Named](value: T) -> Int {
    return value.name()
}

fn main() -> Int {
    let known: Known = make_known()
    return read_name(known)
}
"#,
    );
    expect_dependency_run_project_exits(
        "project-run-dependency-trait-default-generic-bound",
        "package path run with dependency trait default method through generic bound",
        "`ql run` dependency trait default method generic bound",
        &fixture,
        7,
    );
}

#[test]
fn run_package_path_supports_generic_impl_of_dependency_trait_default_methods() {
    if !toolchain_available("`ql run` dependency trait generic impl default method test") {
        return;
    }

    let dependency_source = r#"
pub trait Named {
    fn name(self) -> Int {
        return 7
    }
}

pub struct Pair[T] {
    pub left: T,
    pub right: T,
}

impl[T] Named for Pair[T] {}

pub fn make_pair(a: Int, b: Int) -> Pair[Int] {
    return Pair { left: a, right: b }
}
"#;
    let app_source = r#"
use dep.make_pair as make_pair
use dep.Named as Named
use dep.Pair as Pair

fn read_name[T: Named](value: T) -> Int {
    return value.name()
}

fn main() -> Int {
    let pair: Pair[Int] = make_pair(1, 2)
    return read_name(pair)
}
"#;
    let fixture = write_dependency_run_project(
        "ql-project-run-dependency-trait-default-generic-impl",
        dependency_source,
        app_source,
    );
    expect_dependency_run_project_exits(
        "project-run-dependency-trait-default-generic-impl",
        "package path run with generic impl of dependency trait default method",
        "`ql run` dependency trait generic impl default method",
        &fixture,
        7,
    );
}

#[test]
fn run_package_path_prefers_restated_dependency_trait_method_over_default() {
    if !toolchain_available("`ql run` dependency trait restated method test") {
        return;
    }

    let dependency_source = r#"
pub trait Named {
    fn name(self) -> Int {
        return 7
    }
}

pub struct Special {
    pub value: Int,
}

impl Named for Special {
    fn name(self) -> Int {
        return 9
    }
}

pub fn make_special() -> Special {
    return Special { value: 1 }
}
"#;
    let app_source = r#"
use dep.make_special as make_special
use dep.Special as Special

fn main() -> Int {
    let special: Special = make_special()
    return special.name()
}
"#;
    let fixture = write_dependency_run_project(
        "ql-project-run-dependency-trait-default-restated",
        dependency_source,
        app_source,
    );
    expect_dependency_run_project_exits(
        "project-run-dependency-trait-default-restated",
        "package path run with restated dependency trait method",
        "`ql run` dependency trait restated method",
        &fixture,
        9,
    );
}

#[test]
fn run_package_path_supports_consumer_local_impl_of_dependency_trait_defaults() {
    if !toolchain_available("`ql run` consumer local impl of dependency trait default method test")
    {
        return;
    }

    let app_source = r#"
use dep.Named as Named

pub struct Local {
    pub value: Int,
}

impl Named for Local {}

fn main() -> Int {
    let local: Local = Local { value: 1 }
    return local.name()
}
"#;
    let fixture = write_dependency_run_project(
        "ql-project-run-dependency-trait-default-consumer-impl",
        NAMED_DEPENDENCY,
        app_source,
    );
    expect_dependency_run_project_exits(
        "project-run-dependency-trait-default-consumer-impl",
        "package path run with consumer local impl of dependency trait default method",
        "`ql run` consumer local impl of dependency trait default method",
        &fixture,
        7,
    );
}

#[test]
fn run_package_path_supports_dependency_trait_default_methods_calling_each_other() {
    if !toolchain_available("`ql run` dependency trait default method chain test") {
        return;
    }

    let dependency_source = r#"
pub trait Named {
    fn name(self) -> Int {
        return 7
    }

    fn twice(self) -> Int {
        return self.name() + self.name()
    }
}

pub struct Known {
    pub value: Int,
}

impl Named for Known {}

pub struct Pair[T] {
    pub left: T,
    pub right: T,
}

impl[T] Named for Pair[T] {}

pub fn make_known() -> Known {
    return Known { value: 3 }
}

pub fn make_pair(a: Int, b: Int) -> Pair[Int] {
    return Pair { left: a, right: b }
}
"#;
    let app_source = r#"
use dep.make_known as make_known
use dep.make_pair as make_pair
use dep.Known as Known
use dep.Named as Named
use dep.Pair as Pair

fn read_name[T: Named](value: T) -> Int {
    return value.name()
}

pub struct Local {
    pub value: Int,
}

impl Named for Local {}

fn main() -> Int {
    let known: Known = make_known()
    let pair: Pair[Int] = make_pair(1, 2)
    let local: Local = Local { value: 1 }
    return known.name() + read_name(known) + pair.name() + local.name() + known.twice()
}
"#;
    let fixture = write_dependency_run_project(
        "ql-project-run-dependency-trait-default-chain",
        dependency_source,
        app_source,
    );
    expect_dependency_run_project_exits(
        "project-run-dependency-trait-default-chain",
        "package path run with dependency trait default methods calling each other",
        "`ql run` dependency trait default method chain",
        &fixture,
        42,
    );
}
