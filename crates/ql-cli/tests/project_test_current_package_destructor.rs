mod support;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::{
    TempDir, expect_stdout_contains_all, expect_success, ql_command, run_command_capture,
    workspace_root,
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

struct CurrentPackageDestructorProject {
    temp: TempDir,
    project_root: std::path::PathBuf,
}

fn write_current_package_destructor_project(prefix: &str) -> CurrentPackageDestructorProject {
    let workspace_root = workspace_root();
    let io_path = workspace_root.join("stdlib/packages/io");
    let result_path = workspace_root.join("stdlib/packages/result");
    let temp = TempDir::new(prefix);
    let project_root = temp.path().join("app");
    temp.write(
        "app/qlang.toml",
        &format!(
            "[package]\nname = \"app\"\n\n[dependencies]\n\"std.io\" = \"{}\"\n\"std.result\" = \"{}\"\n",
            io_path.display().to_string().replace('\\', "/"),
            result_path.display().to_string().replace('\\', "/")
        ),
    );
    temp.write(
        "app/src/lib.ql",
        "\
use std.io.File as File
use std.io.IoError as IoError
use std.io.OpenMode as OpenMode
use std.io.open as open
use std.result.Result as Result

/// A type whose destructor writes a marker, so an exit code can observe it.
pub struct Guard {
    pub slot: Int,
}

impl Drop for Guard {
    fn drop(move self) -> Void {
        write_marker()
        return
    }
}

fn write_bytes() -> Result[Int, IoError] {
    let file: File = open(\"marker.txt\", OpenMode.Append)?
    let written: Int = file.handle.write(\"dropped\")?
    let closed: Int = file.close()?
    return Result.Ok(written)
}

pub fn write_marker() -> Int {
    let stored: Result[Int, IoError] = write_bytes()
    return match stored {
        Result.Ok(inner) => inner,
        Result.Err(reason) => 0 - 1,
    }
}

pub fn open_guard() -> Guard {
    return Guard { slot: 1 }
}

fn marker_bytes() -> Result[Int, IoError] {
    let file: File = open(\"marker.txt\", OpenMode.Read)?
    let size: Int = file.handle.size()?
    let closed: Int = file.handle.close()?
    return Result.Ok(size)
}

pub fn marker_size() -> Int {
    let measured: Result[Int, IoError] = marker_bytes()
    return match measured {
        Result.Ok(inner) => inner,
        Result.Err(reason) => 0 - 1,
    }
}
",
    );
    temp.write(
        "app/tests/smoke.ql",
        "\
use app.Guard as Guard
use app.marker_size as marker_size
use app.open_guard as open_guard

fn open_and_leave_scope() -> Int {
    let guard: Guard = open_guard()
    return guard.slot
}

fn main() -> Int {
    let opened = open_and_leave_scope()
    if opened != 1 {
        return 1
    }
    let size = marker_size()
    if size != 7 {
        return 2
    }
    return 0}
",
    );

    CurrentPackageDestructorProject { temp, project_root }
}

/// The `?` early return is a second exit path out of a scope, and it must run
/// the same destructor the falling-off-the-end path does.
///
/// The fixture declares its own fallible enum, because `?` requires the
/// operand and the enclosing return type to be the same enum item and a
/// dependency package's enum is not that item here. The value with the
/// destructor is opened before the `?`, so the propagation path has to release
/// it: without a registered drop the marker stays empty.
#[test]
fn test_package_runs_a_current_package_destructor_on_question_mark_early_return() {
    let context = "`ql test` current package destructor on `?`";
    if !toolchain_available(context) {
        return;
    }

    let fixture =
        write_current_package_destructor_project("ql-project-test-current-package-drop-q");
    let smoke_path = fixture.temp.write(
        "app/tests/smoke.ql",
        "\
use app.Guard as Guard
use app.marker_size as marker_size
use app.open_guard as open_guard

enum Outcome {
    Ok(Int),
    Err(Int),
}

fn fail() -> Outcome {
    return Outcome.Err(7)
}

fn guarded() -> Outcome {
    let guard: Guard = open_guard()
    let value = fail()?
    return Outcome.Ok(value + guard.slot)
}

fn main() -> Int {
    let outcome = guarded()
    let size = marker_size()
    if size != 7 {
        return 2
    }
    return 0}",
    );
    assert!(
        smoke_path.is_file(),
        "the fixture should write the smoke test"
    );

    let workspace_root = workspace_root();
    let mut command = ql_command(&workspace_root);
    command.current_dir(fixture.temp.path());
    command.args(["test"]).arg(&fixture.project_root);
    let output = run_command_capture(&mut command, context);
    let (stdout, stderr) = expect_success(
        "project-test-current-package-destructor-question",
        "package test with a `?` early return past a destructor",
        &output,
    )
    .expect("the `?` early return should have run the current package destructor");
    assert!(
        stderr.is_empty(),
        "expected silent stderr, got stderr={stderr:?}"
    );
    expect_stdout_contains_all(
        "project-test-current-package-destructor-question",
        &stdout.replace('\\', "/"),
        &[
            "test tests/smoke.ql ... ok",
            "test result: ok. 1 passed; 0 failed",
        ],
    )
    .expect("the `?` early return destructor smoke test should pass");
}

/// A package's own `impl Drop` must run for a value that leaves the package
/// test's scope.
///
/// `ql test <package>` compiles the package's `tests/` module against its own
/// `lib.lib`, so the library's types reach the test module through the same
/// bridge a dependency's types do. A bridged declaration does not carry the
/// destructor, so the test module only registers a drop when the bridge also
/// renders the forwarding `impl Drop` for the type. Without it the package's
/// destructor silently does nothing.
///
/// The destructor appends to a file and `main` reads that file afterwards: a
/// scope's cleanup runs after its `return` value is computed, so an exit code
/// cannot observe the drop itself.
#[test]
fn test_package_runs_a_current_package_type_destructor() {
    let context = "`ql test` current package destructor";
    if !toolchain_available(context) {
        return;
    }

    let fixture = write_current_package_destructor_project("ql-project-test-current-package-drop");
    let workspace_root = workspace_root();
    let mut command = ql_command(&workspace_root);
    command.current_dir(fixture.temp.path());
    command.args(["test"]).arg(&fixture.project_root);
    let output = run_command_capture(&mut command, context);
    let (stdout, stderr) = expect_success(
        "project-test-current-package-destructor",
        "package test with a current package destructor",
        &output,
    )
    .expect("the current package destructor should have written its seven marker bytes");
    assert!(
        stderr.is_empty(),
        "expected silent stderr, got stderr={stderr:?}"
    );
    expect_stdout_contains_all(
        "project-test-current-package-destructor",
        &stdout.replace('\\', "/"),
        &[
            "test tests/smoke.ql ... ok",
            "test result: ok. 1 passed; 0 failed",
        ],
    )
    .expect("the current package destructor smoke test should pass");
}
