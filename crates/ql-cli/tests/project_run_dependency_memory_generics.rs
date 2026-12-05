mod support;

use std::path::Path;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::{
    TempDir, executable_output_path, expect_exit_code, expect_file_exists, expect_silent_output,
    ql_command, run_command_capture, static_library_output_path, workspace_root,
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

/// Copies one standard-library package (without its build directory) into the
/// temp tree so the test exercises the repository sources without writing build
/// artifacts back into `stdlib/`.
fn copy_package(source: &Path, destination: &Path) {
    std::fs::create_dir_all(destination).expect("create copied stdlib package directory");
    for entry in std::fs::read_dir(source).expect("read stdlib package directory") {
        let entry = entry.expect("read stdlib package entry");
        let name = entry.file_name();
        if name == "target" {
            continue;
        }
        let path = entry.path();
        let target = destination.join(&name);
        if path.is_dir() {
            copy_package(&path, &target);
        } else {
            std::fs::copy(&path, &target).expect("copy stdlib package file");
        }
    }
}

/// Copies every standard-library package into the temp tree: package manifests
/// depend on their siblings (`../option`), so a single package is not a usable
/// copy on its own.
fn copy_stdlib_packages(workspace_root: &Path, destination: &Path) {
    let source_root = workspace_root.join("stdlib/packages");
    for entry in std::fs::read_dir(&source_root).expect("read repository stdlib packages") {
        let entry = entry.expect("read repository stdlib package entry");
        if !entry.path().is_dir() {
            continue;
        }
        copy_package(&entry.path(), &destination.join(entry.file_name()));
    }
}

/// A generic dependency entry point whose copied body calls a concrete helper of
/// the same package. The bridge has to publish that helper too: the consumer
/// imports the module by alias (`use std.memory as memory`) and never names
/// `alloc_bytes`, yet the pasted `alloc` body spells it bare, so without a
/// declaration plus a `const` alias the consumer fails with
/// `unresolved value `alloc_bytes``.
#[test]
fn run_package_path_supports_dependency_generic_entry_with_module_alias() {
    if !toolchain_available("`ql run` dependency generic entry test") {
        return;
    }

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-run-dependency-memory-generics");
    let packages = temp.path().join("stdlib/packages");
    copy_stdlib_packages(&workspace_root, &packages);
    let project_root = temp.path().join("app");
    std::fs::create_dir_all(project_root.join("src"))
        .expect("create app source tree for dependency generic entry test");
    temp.write(
        "app/qlang.toml",
        r#"
[package]
name = "app"

[dependencies]
"std.memory" = "../stdlib/packages/memory"
"#,
    );
    temp.write(
        "app/src/main.ql",
        r#"
use std.memory as memory

fn main() -> Int {
    let pointer: *mut Int = memory.alloc(1)
    unsafe {
        *pointer = 42
    }
    let value: Int = unsafe { *pointer }
    memory.release(pointer)
    return value
}
"#,
    );

    let executable_output = executable_output_path(&project_root.join("target/ql/debug"), "main");
    let memory_package = packages.join("memory");
    let memory_interface = memory_package.join("std.memory.qi");
    let memory_output = static_library_output_path(&memory_package.join("target/ql/debug"), "lib");

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["run"]).arg(&project_root);
    let output = run_command_capture(
        &mut command,
        "`ql run` dependency generic entry reached through a module alias",
    );
    let (stdout, stderr) = expect_exit_code(
        "project-run-dependency-memory-generics",
        "package path run with a generic dependency entry called through a module alias",
        &output,
        42,
    )
    .expect("generic dependency entry should resolve its copied body's concrete helper");
    expect_silent_output(
        "project-run-dependency-memory-generics",
        "package path run with a generic dependency entry called through a module alias",
        &stdout,
        &stderr,
    )
    .expect("generic dependency entry program should leave stdout/stderr to the program");
    expect_file_exists(
        "project-run-dependency-memory-generics",
        &executable_output,
        "app executable",
        "package path run with a generic dependency entry called through a module alias",
    )
    .expect("generic dependency entry program should build the app executable");
    expect_file_exists(
        "project-run-dependency-memory-generics",
        &memory_interface,
        "dependency interface",
        "package path run with a generic dependency entry called through a module alias",
    )
    .expect("generic dependency entry program should emit the dependency interface");
    expect_file_exists(
        "project-run-dependency-memory-generics",
        &memory_output,
        "dependency artifact",
        "package path run with a generic dependency entry called through a module alias",
    )
    .expect("generic dependency entry program should build the dependency artifact");
}
