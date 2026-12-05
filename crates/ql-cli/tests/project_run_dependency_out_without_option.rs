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

/// A bridged dependency method may return a type the dependency imports from
/// another package (`std.out.Line.write_out_line -> Option[Int]`). The consumer
/// below depends only on `std.out` and `std.string`, so the bridge has to carry
/// `std.option.Option` into the consumer as well; otherwise the signatures fail
/// to parse, the whole forwarder set for `std.string` is discarded, and using
/// `text.len()` reports `unknown member `len``.
#[test]
fn run_package_path_supports_dependency_method_returning_transitive_option() {
    if !toolchain_available("`ql run` dependency method transitive option test") {
        return;
    }

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-run-dependency-out-without-option");
    let packages = temp.path().join("stdlib/packages");
    copy_stdlib_packages(&workspace_root, &packages);
    let project_root = temp.path().join("app");
    std::fs::create_dir_all(project_root.join("src"))
        .expect("create app source tree for dependency method transitive option test");
    temp.write(
        "app/qlang.toml",
        r#"
[package]
name = "app"

[dependencies]
"std.string" = "../stdlib/packages/string"
"std.out" = "../stdlib/packages/out"
"#,
    );
    temp.write(
        "app/src/main.ql",
        r#"
use std.out.Line as Line
use std.string.String.{len}

fn main() -> Int {
    let text: String = "abcd"
    return text.len() * 10 + 2
}
"#,
    );

    let executable_output = executable_output_path(&project_root.join("target/ql/debug"), "main");
    let out_package = packages.join("out");
    let out_interface = out_package.join("std.out.qi");
    let out_output = static_library_output_path(&out_package.join("target/ql/debug"), "lib");

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["run"]).arg(&project_root);
    let output = run_command_capture(
        &mut command,
        "`ql run` dependency method returning a type of the dependency's own dependency",
    );
    let (stdout, stderr) = expect_exit_code(
        "project-run-dependency-out-without-option",
        "package path run with a bridged method returning a transitive `Option`",
        &output,
        42,
    )
    .expect("bridged method signature should carry the transitive `Option` declaration");
    expect_silent_output(
        "project-run-dependency-out-without-option",
        "package path run with a bridged method returning a transitive `Option`",
        &stdout,
        &stderr,
    )
    .expect("transitive option program should leave stdout/stderr to the program");
    expect_file_exists(
        "project-run-dependency-out-without-option",
        &executable_output,
        "app executable",
        "package path run with a bridged method returning a transitive `Option`",
    )
    .expect("transitive option program should build the app executable");
    expect_file_exists(
        "project-run-dependency-out-without-option",
        &out_interface,
        "dependency interface",
        "package path run with a bridged method returning a transitive `Option`",
    )
    .expect("transitive option program should emit the dependency interface");
    expect_file_exists(
        "project-run-dependency-out-without-option",
        &out_output,
        "dependency artifact",
        "package path run with a bridged method returning a transitive `Option`",
    )
    .expect("transitive option program should build the dependency artifact");
}
