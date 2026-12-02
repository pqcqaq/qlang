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

/// A `var self` method reached across a package boundary must not destroy the
/// caller's value.
///
/// The bridge used to hand a `var self` receiver to the callee as a second
/// owned copy, so a type with a destructor was destroyed when the wrapper
/// returned and the caller was left holding a released record. The destructor
/// here appends to a file, so the fixture can see *when* it ran: `main` calls
/// the method, checks the marker is still empty (the value is alive), and then
/// leaves the value's scope and checks the marker holds exactly one entry.
#[test]
fn run_package_path_keeps_a_dependency_view_receiver_alive() {
    if !toolchain_available("`ql run` dependency view receiver test") {
        return;
    }

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-run-dependency-view-receiver");
    let dep_root = temp.path().join("dep");
    let project_root = temp.path().join("app");
    std::fs::create_dir_all(dep_root.join("src")).expect("create dependency source tree");
    std::fs::create_dir_all(project_root.join("src")).expect("create package source tree");
    let io_path = workspace_root.join("stdlib/packages/io");

    temp.write(
        "dep/qlang.toml",
        &format!(
            "[package]\nname = \"dep\"\n\n[dependencies]\n\"std.io\" = \"{}\"\n",
            io_path.display().to_string().replace('\\', "/")
        ),
    );
    temp.write(
        "dep/src/lib.ql",
        "\
use std.io.File as File
use std.io.OpenMode as OpenMode
use std.io.open as open

pub struct Handle {
    pub open: Bool,
}

impl Drop for Handle {
    fn drop(move self) -> Void {
        write_marker(\"dropped\")
        return
    }
}

impl Handle {
    pub fn view(var self) -> Bool {
        return self.open
    }
}

pub fn write_marker(text: String) -> Int {
    let file: File = open(\"marker.txt\", OpenMode.Append)
    if !file.handle.is_open() {
        return -1
    }
    let written = file.handle.write(text)
    file.close()
    return written
}

pub fn open_handle() -> Handle {
    return Handle { open: true }
}

pub fn reset_marker() -> Int {
    let file: File = open(\"marker.txt\", OpenMode.Write)
    file.close()
    return 0
}

pub fn marker_size() -> Int {
    let file: File = open(\"marker.txt\", OpenMode.Read)
    if !file.handle.is_open() {
        return -1
    }
    let size = file.handle.size()
    file.close()
    return size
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
use dep.reset_marker as reset_marker

fn check_view_then_leave_scope() -> Int {
    var handle: Handle = open_handle()
    let seen = handle.view()
    if !seen {
        return 1
    }
    // The destructor must not have run yet: `handle` still owns the value.
    if marker_size() != 0 {
        return 2
    }
    return 0
}

fn main() -> Int {
    let reset = reset_marker()
    if reset != 0 {
        return reset
    }
    let checked = check_view_then_leave_scope()
    if checked != 0 {
        return checked
    }
    return marker_size()
}
",
    );

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["run"]).arg(&project_root);
    let output = run_command_capture(&mut command, "`ql run` dependency view receiver");
    let (stdout, stderr) = expect_exit_code(
        "project-run-dependency-view-receiver",
        "package path run with a dependency `var self` method",
        &output,
        7,
    )
    .expect("the dependency destructor should have written its seven marker bytes exactly once");
    assert!(
        stdout.is_empty() && stderr.is_empty(),
        "expected silent output, got stdout={stdout:?} stderr={stderr:?}"
    );
}
