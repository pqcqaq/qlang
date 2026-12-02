mod support;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::{TempDir, expect_exit_code, ql_command, run_command_capture, workspace_root};

fn toolchain_available(context: &str) -> bool {
    let Ok(_toolchain) = discover_toolchain(&ToolchainOptions::default()) else {
        eprintln!(
            "skipping {context}: no clang-style compiler found via ql-driver toolchain discovery"
        );
        return false;
    };
    true
}

/// `?` on a dependency's `Result` must destroy the consuming scope's locals.
///
/// This is the whole point of the operator: the early return leaves the
/// function the same way a `return` does, so the locals declared before the
/// `?` are dropped. The value here owns a destructor declared by the exporting
/// package, so the cleanup has to travel through the bridge's drop forwarder —
/// a scope that merely returns the error and forgets the local passes every
/// exit-code-shaped check and still leaks.
///
/// An exit code cannot observe a destructor: cleanup runs after the `return`
/// value is computed. The fixture therefore appends one `dropped` to a file
/// from the destructor and reads that file back, once after the normal end of
/// `stage` (one drop) and once after the `?` early return (two drops).
#[test]
fn run_package_path_drops_locals_when_a_dependency_question_mark_returns_early() {
    if !toolchain_available("`ql run` dependency question-mark destructor test") {
        return;
    }

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-run-dependency-question-mark-destructor");
    let dep_root = temp.path().join("dep");
    let project_root = temp.path().join("app");
    std::fs::create_dir_all(dep_root.join("src")).expect("create dependency source tree");
    std::fs::create_dir_all(project_root.join("src")).expect("create package source tree");
    let io_path = workspace_root.join("stdlib/packages/io");
    let result_path = workspace_root.join("stdlib/packages/result");

    temp.write(
        "dep/qlang.toml",
        &format!(
            "[package]\nname = \"dep\"\n\n[dependencies]\n\"std.io\" = \"{}\"\n\"std.result\" = \"{}\"\n",
            io_path.display().to_string().replace('\\', "/"),
            result_path.display().to_string().replace('\\', "/")
        ),
    );
    temp.write(
        "dep/src/lib.ql",
        "\
use std.io.File as File
use std.io.IoError as IoError
use std.io.OpenMode as OpenMode
use std.io.open as open
use std.result.Result as Result

pub enum Outcome[T, E] {
    Ok(T),
    Err(E),
}

pub struct Handle {
    pub open: Bool,
}

impl Drop for Handle {
    fn drop(move self) -> Void {
        write_marker(\"dropped\")
        return
    }
}

pub fn write_marker(text: String) -> Result[Int, IoError] {
    let file: File = open(\"marker.txt\", OpenMode.Append)?
    let written: Int = file.handle.write(text)?
    let closed: Int = file.close()?
    return Result.Ok(written)
}

pub fn open_handle() -> Handle {
    return Handle { open: true }
}

fn marker_bytes() -> Result[Int, IoError] {
    let file: File = open(\"marker.txt\", OpenMode.Read)?
    let size: Int = file.handle.size()?
    let closed: Int = file.close()?
    return Result.Ok(size)
}

pub fn marker_size() -> Int {
    let measured: Result[Int, IoError] = marker_bytes()
    return match measured {
        Result.Ok(inner) => inner,
        Result.Err(reason) => 0 - 1,
    }
}

pub fn risky(value: Int) -> Outcome[Int, Int] {
    if value > 0 {
        return Outcome.Ok(value)
    }
    return Outcome.Err(0 - value)
}
",
    );
    temp.write(
        "app/qlang.toml",
        "[package]\nname = \"app\"\n\n[dependencies]\ndep = \"../dep\"\n",
    );
    temp.write(
        "app/src/main.ql",
        "\
use dep.Handle as Handle
use dep.Outcome as Outcome
use dep.marker_size as marker_size
use dep.open_handle as open_handle
use dep.risky as risky

fn stage(seed: Int) -> Outcome[Int, Int] {
    let handle: Handle = open_handle()
    let value: Int = risky(seed)?
    return Outcome.Ok(value)
}

fn main() -> Int {
    // The normal end of `stage` drops its handle: one marker.
    let ok: Outcome[Int, Int] = stage(5)
    let ok_value: Int = match ok {
        Outcome.Ok(value) => value,
        Outcome.Err(code) => code,
    }
    if ok_value != 5 {
        return 2
    }
    if marker_size() != 7 {
        return 4
    }
    // `?` returns early out of `stage`; the same drop still has to run.
    let early: Outcome[Int, Int] = stage(0 - 5)
    let early_value: Int = match early {
        Outcome.Err(code) => code,
        Outcome.Ok(value) => value,
    }
    if early_value != 5 {
        return 3
    }
    if marker_size() != 14 {
        return 5
    }
    return 42
}
",
    );

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["run"]).arg(&project_root);
    let output = run_command_capture(&mut command, "`ql run` dependency question-mark destructor");
    let (stdout, stderr) = expect_exit_code(
        "project-run-dependency-question-mark-destructor",
        "package path run with a dependency destructor after `?`",
        &output,
        42,
    )
    .expect("the dependency destructor should have written seven marker bytes on both paths");
    assert!(
        stdout.is_empty() && stderr.is_empty(),
        "expected silent output, got stdout={stdout:?} stderr={stderr:?}"
    );
}
