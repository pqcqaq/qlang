//! `ql test` regressions for the S3 bridge-install sink
//! (`docs/plans/2026-12-08-b15-bridge-unify.md`, task-311).
//!
//! The package-under-test bridge used to render one `const` bridge and one
//! forwarding shell per declaration the test unit needed. S3 replaces that with
//! one bulk input: the package's public functions, types, generic instantiations,
//! methods, enum variants and re-exports are all rendered by the shared install
//! engine (`bridge_system_call`), and the test unit also receives the direct
//! dependency bridge for whatever it imports from a dependency.
//!
//! These tests drive one test unit that consumes both inputs at once, so a bulk
//! input that dropped one declaration kind would fail to compile or return a
//! wrong value. Expected values are chosen so each call can only land on its real
//! target:
//!
//! * `thing_is_first` compares a *dependency* enum value inside the package's own
//!   unit, so the field's type requirement must survive the bulk install (the
//!   test unit never names `Kind` itself),
//! * `weight_plus` is a mirrored `impl` method on the package's struct,
//! * `identity` is the dependency's generic function specialized into the test
//!   unit,
//! * `first_word`/`is_alpha` exercise a mirrored enum declaration and its
//!   variants,
//! * `double` is a plain dependency function,
//! * `same_name` is the F1 same-name sibling re-export (`__ql_sibling_...`
//!   rename), which the bulk install must render exactly as before.

mod support;

use std::path::{Path, PathBuf};

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::{
    TempDir, executable_output_path, expect_empty_stderr, expect_file_exists,
    expect_stdout_contains_all, expect_success, ql_command, run_command_capture, workspace_root,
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

/// Writes a two-package project: `app` (the package under test) and `dep`
/// (a path dependency of `app`). Returns the `app` project root.
fn write_app_project(temp: &TempDir, app_sources: &[(&str, &str)], dep_source: &str) -> PathBuf {
    temp.write(
        "dep/qlang.toml",
        r#"
[package]
name = "dep"
"#,
    );
    temp.write("dep/src/lib.ql", dep_source);
    temp.write(
        "app/qlang.toml",
        r#"
[package]
name = "app"

[dependencies]
dep = "../dep"
"#,
    );
    for (relative, source) in app_sources {
        temp.write(relative, source);
    }
    temp.path().join("app")
}

fn expect_package_test_passes(case_name: &str, project_root: &Path, test_relative: &str) {
    let workspace_root = workspace_root();
    let mut command = ql_command(&workspace_root);
    command.current_dir(project_root);
    command.args(["test"]).arg(project_root);
    let output = run_command_capture(&mut command, "`ql test` bulk bridge install case");
    let (stdout, stderr) = expect_success(case_name, "`ql test` bulk bridge install", &output)
        .expect("bulk bridge install project should pass `ql test`");
    expect_empty_stderr(case_name, "`ql test` bulk bridge install", &stderr)
        .expect("bulk bridge install project should not print stderr");
    let test_label = format!("test {test_relative} ... ok");
    expect_stdout_contains_all(
        case_name,
        &stdout.replace('\\', "/"),
        &[test_label.as_str(), "test result: ok. 1 passed; 0 failed"],
    )
    .expect("bulk bridge install project should report one passing test");
    let executable = executable_output_path(
        &project_root.join("target/ql/debug/tests"),
        test_relative
            .trim_start_matches("tests/")
            .trim_end_matches(".ql"),
    );
    expect_file_exists(
        case_name,
        &executable,
        "bulk bridge install test executable",
        "`ql test` bulk bridge install",
    )
    .expect("bulk bridge install project should emit the test executable");
}

/// One test unit over the package under test and its dependency at once: the
/// package's own functions, struct + `impl` method, enum declaration and
/// variants, a struct whose field only names a dependency type, and the
/// dependency's plain and generic functions.
#[test]
fn test_package_test_bridge_installs_bulk_package_and_dependency_inputs() {
    if !toolchain_available("`ql test` bulk package-under-test bridge test") {
        return;
    }
    let temp = TempDir::new("paq-bulk-inputs");
    let project_root = write_app_project(
        &temp,
        &[
            (
                "app/src/lib.ql",
                r#"
package app

use app.helper.Thing as Thing
use app.helper.Word as Word
use app.helper.first_word as helper_first_word
use app.helper.thing_is_first as helper_thing_is_first
use app.helper.thing_new as thing_new

pub fn build_thing() -> Thing {
    return thing_new()
}

pub fn first_word() -> Word {
    return helper_first_word()
}

pub fn is_alpha(word: Word) -> Bool {
    return word == Word.Alpha
}

pub fn thing_is_first(thing: Thing) -> Bool {
    return helper_thing_is_first(thing)
}
"#,
            ),
            (
                "app/src/helper.ql",
                r#"
package app.helper

use dep.Kind as Kind

pub enum Word {
    Alpha,
    Beta,
}

pub struct Thing {
    pub kind: Kind,
    pub weight: Int,
}

impl Thing {
    pub fn weight_plus(self) -> Int {
        return self.weight + 1
    }
}

pub fn thing_new() -> Thing {
    return Thing {
        kind: Kind.First,
        weight: 41,
    }
}

pub fn thing_is_first(thing: Thing) -> Bool {
    return thing.kind == Kind.First
}

pub fn first_word() -> Word {
    return Word.Alpha
}
"#,
            ),
            (
                "app/tests/bulk_test.ql",
                r#"
use app.Thing as Thing
use app.Word as Word
use app.build_thing as build_thing
use app.first_word as first_word
use app.is_alpha as is_alpha
use app.thing_is_first as thing_is_first
use dep.double as double
use dep.identity as identity

fn main() -> Int {
    let thing: Thing = build_thing()
    if !thing_is_first(thing) {
        return 1
    }
    if thing.weight_plus() != 42 {
        return 2
    }
    if identity(41) != 41 {
        return 3
    }
    let word: Word = first_word()
    if !is_alpha(word) {
        return 4
    }
    if double(21) != 42 {
        return 5
    }
    return 0
}
"#,
            ),
        ],
        r#"
package dep

pub enum Kind {
    First,
    Second,
}

pub fn double(a: Int) -> Int {
    return a * 2
}

pub fn identity[T](value: T) -> T {
    return value
}
"#,
    );

    expect_package_test_passes(
        "bulk package-under-test bridge inputs",
        &project_root,
        "tests/bulk_test.ql",
    );
}

/// The F1 same-name re-export (the merge renames the colliding sibling item and
/// rewrites the root's import path) rendered by the bulk install, in the same
/// test unit that also imports from a dependency. The expected values can only be
/// produced when the wrapper call reaches the real sibling definition (a
/// self-call would recurse, and skipping the wrapper's extra step would yield 21)
/// and the dependency call is forwarded separately.
#[test]
fn test_package_test_bridge_keeps_same_name_reexport_beside_dependency_input() {
    if !toolchain_available("`ql test` bulk same-name re-export bridge test") {
        return;
    }
    let temp = TempDir::new("paq-bulk-same-name");
    let project_root = write_app_project(
        &temp,
        &[
            (
                "app/src/lib.ql",
                r#"
package app

use app.helper.same_name as same_name_inner

pub fn same_name(a: Int) -> Int {
    return same_name_inner(a) + 1
}
"#,
            ),
            (
                "app/src/helper.ql",
                r#"
package app.helper

pub fn same_name(a: Int) -> Int {
    return a + 1
}
"#,
            ),
            (
                "app/tests/same_name_test.ql",
                r#"
use app.same_name as same_name
use dep.double as double

fn main() -> Int {
    if same_name(20) != 22 {
        return 1
    }
    if double(20) != 40 {
        return 2
    }
    return 0
}
"#,
            ),
        ],
        r#"
package dep

pub fn double(a: Int) -> Int {
    return a * 2
}
"#,
    );

    expect_package_test_passes(
        "bulk same-name re-export beside dependency input",
        &project_root,
        "tests/same_name_test.ql",
    );
}
