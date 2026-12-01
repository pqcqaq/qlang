mod support;

use std::fs;
use std::path::PathBuf;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::{
    TempDir, executable_output_path, expect_empty_stderr, expect_file_exists,
    expect_stdout_contains_all, expect_success, ql_command, run_command_capture,
    static_library_output_path, workspace_root,
};

struct CurrentPackageMethodProject {
    temp: TempDir,
    project_root: PathBuf,
    package_output: PathBuf,
    smoke_output: PathBuf,
}

fn toolchain_available(context: &str) -> bool {
    let Ok(_toolchain) = discover_toolchain(&ToolchainOptions::default()) else {
        eprintln!(
            "skipping {context}: no clang-style compiler found via ql-driver toolchain discovery"
        );
        return false;
    };
    true
}

fn write_current_package_method_project(
    prefix: &str,
    library_source: &str,
    smoke_source: &str,
) -> CurrentPackageMethodProject {
    let temp = TempDir::new(prefix);
    let project_root = temp.path().join("app");
    fs::create_dir_all(project_root.join("src")).expect("create package source root");
    temp.write(
        "app/qlang.toml",
        r#"
[package]
name = "app"
"#,
    );
    temp.write("app/src/lib.ql", library_source);
    temp.write("app/tests/smoke.ql", smoke_source);
    let package_output = static_library_output_path(&project_root.join("target/ql/debug"), "lib");
    let smoke_output = executable_output_path(&project_root.join("target/ql/debug/tests"), "smoke");

    CurrentPackageMethodProject {
        temp,
        project_root,
        package_output,
        smoke_output,
    }
}

fn expect_current_package_methods_pass(
    case_name: &str,
    action: &str,
    command_description: &str,
    fixture: &CurrentPackageMethodProject,
) {
    let workspace_root = workspace_root();
    let mut command = ql_command(&workspace_root);
    command.current_dir(fixture.temp.path());
    command.args(["test"]).arg(&fixture.project_root);
    let output = run_command_capture(&mut command, command_description);
    let (stdout, stderr) = expect_success(case_name, action, &output)
        .expect("package-under-test method bridge smoke project should pass `ql test`");
    expect_empty_stderr(case_name, action, &stderr)
        .expect("package-under-test method bridge smoke project should not print stderr");
    expect_stdout_contains_all(
        case_name,
        &stdout.replace('\\', "/"),
        &[
            "test tests/smoke.ql ... ok",
            "test result: ok. 1 passed; 0 failed",
        ],
    )
    .expect("package-under-test method bridge should report one passing smoke test");
    expect_file_exists(
        case_name,
        &fixture.package_output,
        "current package library",
        action,
    )
    .expect("current package library should be prebuilt for smoke tests");
    expect_file_exists(
        case_name,
        &fixture.smoke_output,
        "current package smoke executable",
        action,
    )
    .expect("package-under-test method bridge should emit the smoke executable");
}

/// A package's own tests may call a method on a value of one of the package's
/// public types. The method lives in an `impl` block the test module never
/// declares, so the package-under-test bridge has to forward it the same way the
/// dependency bridge forwards a dependency's public methods.
#[test]
fn test_package_tests_can_call_current_package_public_methods() {
    if !toolchain_available("`ql test` current package public method test") {
        return;
    }

    let fixture = write_current_package_method_project(
        "ql-project-test-current-package-method",
        r#"
pub struct Thing {
    value: Int,
}

impl Thing {
    pub fn peek(self) -> Int {
        return self.value
    }
}

pub fn make(value: Int) -> Thing {
    return Thing { value: value }
}
"#,
        r#"
use app.Thing as Thing
use app.make as make

fn main() -> Int {
    let thing: Thing = make(7)
    if thing.peek() == 7 {
        return 0
    }
    return 1
}
"#,
    );
    expect_current_package_methods_pass(
        "project-test-current-package-method",
        "package tests calling a current package public method",
        "`ql test` current package public method",
        &fixture,
    );
}

/// A receiver the method moves out of has no FFI representation difference from
/// `self`, and the bridge must emit an `impl` block for it as well.
#[test]
fn test_package_tests_can_call_current_package_move_self_methods() {
    if !toolchain_available("`ql test` current package move self method test") {
        return;
    }

    let fixture = write_current_package_method_project(
        "ql-project-test-current-package-move-self-method",
        r#"
pub struct File {
    handle: Int,
}

impl File {
    pub fn size(self) -> Int {
        return self.handle
    }

    pub fn close(move self) -> Int {
        return self.handle
    }
}

pub fn open(handle: Int) -> File {
    return File { handle: handle }
}
"#,
        r#"
use app.File as File
use app.open as open

fn main() -> Int {
    let reader: File = open(13)
    let size = reader.size()
    let closed = reader.close()
    if size + closed == 26 {
        return 0
    }
    return 1
}
"#,
    );
    expect_current_package_methods_pass(
        "project-test-current-package-move-self-method",
        "package tests calling a current package `move self` method",
        "`ql test` current package move self method",
        &fixture,
    );
}

/// A method whose receiver type is a generic aggregate is not bridgeable yet: the
/// collector skips it, and the test module's own generic specialization is what
/// keeps a *generic function* of the same package working.
#[test]
fn test_package_tests_still_support_current_package_generic_public_function() {
    if !toolchain_available("`ql test` current package generic function next to a generic impl") {
        return;
    }

    let fixture = write_current_package_method_project(
        "ql-project-test-current-package-generic-function-generic-impl",
        r#"
pub struct Vec[T] {
    value: T,
}

pub fn identity[T](value: T) -> T {
    return value
}

pub fn keep_vec[T](value: Vec[T]) -> Vec[T] {
    return value
}
"#,
        r#"
use app.Vec as Vec
use app.identity as identity
use app.keep_vec as keep_vec

fn main() -> Int {
    let number: Int = identity(7)
    let kept: Vec[Int] = keep_vec(Vec { value: 3 })
    let flag: Bool = identity(true)
    if number + kept.value == 10 && flag {
        return 0
    }
    return 1
}
"#,
    );
    expect_current_package_methods_pass(
        "project-test-current-package-generic-function-generic-impl",
        "package tests using a current package generic function next to a generic `impl`",
        "`ql test` current package generic function next to a generic impl",
        &fixture,
    );
}
