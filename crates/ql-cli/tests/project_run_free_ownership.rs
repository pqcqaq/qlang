//! End-to-end regression for the ownership gate on the published release
//! entry points.
//!
//! `free_string` / `release_bytes` / `vec_release` used to pass any pointer they
//! were given straight to the CRT's `free`. `Vec.free` takes `move self`, so a
//! second `free` of one binding is a compile error (`used after move`); the raw
//! `vec_release` entry point that the method forwards to keeps the runtime gate.
//! A `String` is a 16-byte
//! `{ ptr, len }` value with no ownership marker, and a string literal's cell
//! points into the module's read only data, so `free_string("abc")` corrupted
//! the UCRT heap and killed the process with
//! `0xC0000374` (STATUS_HEAP_CORRUPTION) *inside* `free`. The same crash covered
//! a double free. The fix is `std.memory.block_is_owned`
//! (`HeapValidate(GetProcessHeap(), 0, block)` behind `*mut U8`): when the
//! pointer is not a live block of this process's heap the release returns a
//! non-zero status and touches no memory.
//!
//! Each case below is a separate program built and run against the *real*
//! `stdlib/packages/*` packages, following the plain `ql run <dir>` shape of
//! `project_run_examples_pipeline.rs`. The expected exit code is the program's
//! own assertion result, so a regression turns into a non-zero exit instead of
//! a dead test process: the old behaviour is exactly what this file must not
//! observe.

mod support;

use std::path::Path;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::{
    TempDir, expect_exit_code, expect_silent_output, ql_command, run_command_capture,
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

/// The dependency block every fixture uses: absolute paths into the checked out
/// standard library, so the test always runs the packages under test rather than
/// a copied snapshot. Windows accepts the forward slashes.
fn stdlib_dependencies(workspace_root: &Path) -> String {
    let packages = workspace_root.join("stdlib/packages");
    let mut manifest = String::from("[dependencies]\n");
    for name in ["string", "option", "result", "io", "memory", "array"] {
        let path = packages.join(name);
        let path = path
            .to_str()
            .expect("the standard library path is valid UTF-8")
            .replace('\\', "/");
        manifest.push_str(&format!("\"std.{name}\" = \"{path}\"\n"));
    }
    manifest
}

/// Writes an `app` project and runs it, asserting the exit code the program
/// itself chose and that neither side writes anything to stdout/stderr.
fn run_fixture(prefix: &str, context: &str, source: &str, expected_exit: i32) {
    if !toolchain_available(context) {
        return;
    }
    let workspace_root = workspace_root();
    let temp = TempDir::new(prefix);
    let project_root = temp.path().join("app");
    std::fs::create_dir_all(project_root.join("src")).expect("create fixture source tree");
    temp.write(
        "app/qlang.toml",
        &format!(
            "[package]\nname = \"free-ownership-{prefix}\"\n\n{}",
            stdlib_dependencies(&workspace_root)
        ),
    );
    temp.write("app/src/main.ql", source);

    let mut command = ql_command(&workspace_root);
    command.args(["run"]).arg(&project_root);
    let output = run_command_capture(&mut command, format!("`ql run` {context}"));
    let (stdout, stderr) =
        expect_exit_code(prefix, context, &output, expected_exit).unwrap_or_else(|message| {
            panic!("{context} should build and run, exiting {expected_exit}: {message}")
        });
    expect_silent_output(prefix, context, &stdout, &stderr)
        .unwrap_or_else(|message| panic!("{context} should stay silent: {message}"));
}

#[test]
fn run_free_string_of_literal_is_refused_without_killing_the_process() {
    run_fixture(
        "ql-free-ownership-literal",
        "`free_string` on a string literal",
        r#"
use std.io.free_string as free_string

fn main() -> Int {
    let text: String = "abc"
    return free_string(text)
}
"#,
        1,
    );
}

#[test]
fn run_free_string_of_struct_field_literal_is_refused() {
    run_fixture(
        "ql-free-ownership-field",
        "`free_string` on a literal stored in a struct field",
        r#"
use std.io.free_string as free_string

struct Holder {
    text: String,
}

fn main() -> Int {
    let holder: Holder = Holder { text: "field" }
    return free_string(holder.text)
}
"#,
        1,
    );
}

#[test]
fn run_free_string_second_release_is_refused() {
    run_fixture(
        "ql-free-ownership-twice",
        "the second `free_string` of one allocation",
        r#"
use std.io.free_string as free_string
use std.io.join_path as join_path

fn main() -> Int {
    let allocated: String = join_path("a", "b")
    let first: Int = free_string(allocated)
    if first != 0 {
        return 10
    }
    return free_string(allocated)
}
"#,
        1,
    );
}

#[test]
fn run_release_bytes_of_literal_cell_is_refused() {
    run_fixture(
        "ql-free-ownership-release-bytes",
        "`release_bytes` on a literal's cell",
        r#"
use std.memory.release_bytes as release_bytes
use std.string.String.{cell}

fn main() -> Int {
    let text: String = "abc"
    let raw: *mut U8 = text.cell() as *mut U8
    return release_bytes(raw)
}
"#,
        1,
    );
}

#[test]
fn run_vec_free_twice_is_a_compile_error() {
    if !toolchain_available("double `Vec.free`") {
        return;
    }
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-free-ownership-vec-twice");
    temp.write(
        "app/qlang.toml",
        &format!(
            "[package]\nname = \"free-ownership-vec-twice\"\n\n{}",
            stdlib_dependencies(&workspace_root)
        ),
    );
    // `Vec.free` takes `move self`: the second call reads a moved binding, so the
    // checker rejects the program before it can reach the runtime gate.
    temp.write(
        "app/src/main.ql",
        r#"
use std.array.Vec as Vec

fn main() -> Int {
    let values: Vec[Int] = Vec.new(2)
    values.free()
    values.free()
    return 0
}
"#,
    );

    let mut command = ql_command(&workspace_root);
    command.arg("run").arg(temp.path().join("app"));
    let output = run_command_capture(&mut command, "`ql run` after a double `Vec.free`");
    assert!(
        !output.status.success(),
        "double `Vec.free` should be rejected before the program starts, got: {output:?}"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        format!("{stderr}{stdout}").contains("was used after move"),
        "the diagnostic should explain the moved binding, got stderr: {stderr} stdout: {stdout}"
    );
}

#[test]
fn run_alloc_free_chain_still_releases_owned_blocks() {
    run_fixture(
        "ql-free-ownership-live",
        "the normal alloc/free chain",
        r#"
use std.array.Vec as Vec
use std.io.free_string as free_string
use std.io.join_path as join_path
use std.memory.alloc_bytes as alloc_bytes
use std.memory.block_new as block_new
use std.memory.block_release as block_release
use std.memory.release_bytes as release_bytes

struct Holder {
    text: String,
}

fn main() -> Int {
    let bytes: *mut U8 = alloc_bytes(16)
    if release_bytes(bytes) != 0 {
        return 10
    }
    let joined: String = join_path("a", "b")
    if free_string(joined) != 0 {
        return 11
    }
    var values: Vec[Int] = Vec.new(2)
    values.push(24)
    if values.len() != 1 {
        return 12
    }
    values.free()
    let address: *mut U8 = alloc_bytes(8)
    let block = block_new(address, 8)
    if block_release(block) != 0 {
        return 13
    }
    let holder: Holder = Holder { text: "field" }
    if free_string(holder.text) != 1 {
        return 14
    }
    return 42
}
"#,
        42,
    );
}


