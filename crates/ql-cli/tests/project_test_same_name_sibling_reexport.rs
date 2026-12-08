//! `ql test` regressions for a re-exported sibling definition that shares the
//! package-root wrapper's name (F1 in
//! `docs/plans/2026-12-08-b1-frontend-decisions.md`:52, task-256).
//!
//! The library unit of a `ql test` run inlines same-package sibling modules and
//! then synthesizes a public export wrapper for every public function of the
//! merged unit. When the package root declared a wrapper with the same name as
//! the sibling function it imported, both definitions kept that name, so the
//! wrapper's `use ... as inner` binding resolved to the wrapper itself: the test
//! process died with an infinite self-call (stack overflow) instead of running.
//!
//! The merge now renames the colliding sibling item
//! (`__ql_sibling_<package path>_<name>`) and rewrites the root's import path.
//! `project_build_same_name_sibling_import_ir.rs` pins that invariant for
//! `ql build`; these tests pin it for the `ql test` pipeline. The expected
//! values are chosen so the observable result can only be produced when the
//! wrapper call reaches the real sibling definition (a self-call would recurse
//! until the process crashes, and skipping the wrapper's extra step would yield
//! 42/40 instead of 43/41).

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
/// (an optional path dependency of `app`). Returns the `app` project root.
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
    let output = run_command_capture(&mut command, "`ql test` same-name sibling re-export case");
    let (stdout, stderr) =
        expect_success(case_name, "`ql test` same-name sibling re-export", &output)
            .expect("same-name sibling re-export project should pass `ql test`");
    expect_empty_stderr(case_name, "`ql test` same-name sibling re-export", &stderr)
        .expect("same-name sibling re-export project should not print stderr");
    let test_label = format!("test {test_relative} ... ok");
    expect_stdout_contains_all(
        case_name,
        &stdout.replace('\\', "/"),
        &[test_label.as_str(), "test result: ok. 1 passed; 0 failed"],
    )
    .expect("same-name sibling re-export project should report one passing test");
    let executable = executable_output_path(
        &project_root.join("target/ql/debug/tests"),
        test_relative
            .trim_start_matches("tests/")
            .trim_end_matches(".ql"),
    );
    expect_file_exists(
        case_name,
        &executable,
        "same-name sibling re-export test executable",
        "`ql test` same-name sibling re-export",
    )
    .expect("same-name sibling re-export project should emit the test executable");
}

/// One package, several modules: the package root imports the sibling module's
/// function and re-exports it under the same name, which is exactly the shape
/// `selfhost/frontend` uses at the end of its `lib.ql`.
#[test]
fn test_package_test_recovers_same_name_sibling_reexport_in_one_package() {
    if !toolchain_available("`ql test` same-name sibling re-export (one package)") {
        return;
    }
    let temp = TempDir::new("paq-test-same-name-one-pkg");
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

fn main() -> Int {
    if same_name(41) == 43 {
        return 0
    }
    return 1
}
"#,
            ),
        ],
        "",
    );

    expect_package_test_passes(
        "same-name sibling re-export (one package, several modules)",
        &project_root,
        "tests/same_name_test.ql",
    );
}

/// Two packages: `app` re-exports `dep`'s same-name function through a wrapper
/// of its own, and a test of `app` drives that wrapper through the test bridge.
/// This guards the cross-package wrapper path against resolving back to itself.
#[test]
fn test_package_test_recovers_same_name_dependency_reexport_across_packages() {
    if !toolchain_available("`ql test` same-name dependency re-export (two packages)") {
        return;
    }
    let temp = TempDir::new("paq-test-same-name-two-pkg");
    let project_root = write_app_project(
        &temp,
        &[
            (
                "app/src/lib.ql",
                r#"
package app

use dep.same_name as dep_same_name

pub fn same_name(a: Int) -> Int {
    return dep_same_name(a) + 1
}
"#,
            ),
            (
                "app/tests/same_name_test.ql",
                r#"
use app.same_name as same_name

fn main() -> Int {
    if same_name(20) == 41 {
        return 0
    }
    return 1
}
"#,
            ),
        ],
        r#"
package dep

pub fn same_name(a: Int) -> Int {
    return a * 2
}
"#,
    );

    expect_package_test_passes(
        "same-name dependency re-export (two packages)",
        &project_root,
        "tests/same_name_test.ql",
    );
}

/// Two packages, both names kept: `app` defines its own public `same_name` *and*
/// reaches `dep`'s same-named public function through a renamed import. The test
/// drives both, so the expected values can only come from each call landing on
/// its own target (the local definition for `same_name`, the dependency bridge
/// for `dep_same_name`) rather than on one shared declaration.
#[test]
fn test_package_test_keeps_local_and_dependency_same_name_apart() {
    if !toolchain_available("`ql test` local vs dependency same-name (two packages)") {
        return;
    }
    let temp = TempDir::new("paq-test-same-name-local-vs-dep");
    let project_root = write_app_project(
        &temp,
        &[
            (
                "app/src/lib.ql",
                r#"
package app

use dep.same_name as dep_same_name

pub fn same_name(a: Int) -> Int {
    return a + 1
}

pub fn doubled(a: Int) -> Int {
    return dep_same_name(a)
}
"#,
            ),
            (
                "app/tests/same_name_test.ql",
                r#"
use app.doubled as doubled
use app.same_name as local_same_name

fn main() -> Int {
    if local_same_name(20) == 21 && doubled(20) == 40 {
        return 0
    }
    return 1
}
"#,
            ),
        ],
        r#"
package dep

pub fn same_name(a: Int) -> Int {
    return a * 2
}
"#,
    );

    expect_package_test_passes(
        "local vs dependency same-name (two packages)",
        &project_root,
        "tests/same_name_test.ql",
    );
}
