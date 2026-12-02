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

/// A dependency type with a destructor must destroy its value when the value
/// leaves a consuming package's scope.
///
/// The destructor body belongs to the exporting package and is not callable from
/// outside it, so the bridge cannot forward the method the way it forwards a
/// public one. The exporting package exports one `extern "c"` function that
/// consumes the value, the importing package declares that symbol and writes a
/// local `impl Drop` for the type, and that local implementation is what makes
/// the importing package's MIR register a drop at all.
///
/// The destructor runs when its value leaves scope, and a scope's cleanup runs
/// after its `return` value is computed, so an exit code cannot observe it. The
/// fixture therefore destroys inside one call and reads the evidence afterwards:
/// the destructor appends to a file, and `main` searches that file.
#[test]
fn run_package_path_runs_a_dependency_type_destructor() {
    if !toolchain_available("`ql run` dependency destructor test") {
        return;
    }

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-run-dependency-destructor");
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
use dep.marker_size as marker_size
use dep.open_handle as open_handle

fn open_and_leave_scope() -> Int {
    let handle: Handle = open_handle()
    return 0
}

fn main() -> Int {
    let opened = open_and_leave_scope()
    if opened != 0 {
        return 1
    }
    return marker_size()
}
",
    );

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["run"]).arg(&project_root);
    let output = run_command_capture(&mut command, "`ql run` dependency destructor");
    let (stdout, stderr) = expect_exit_code(
        "project-run-dependency-destructor",
        "package path run with a dependency destructor",
        &output,
        7,
    )
    .expect("the dependency destructor should have written its seven marker bytes");
    assert!(
        stdout.is_empty() && stderr.is_empty(),
        "expected silent output, got stdout={stdout:?} stderr={stderr:?}"
    );
}
