mod support;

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

/// The stdlib package a fixture names by an absolute path: a relative one would
/// resolve from the temp directory back into this workspace's own `stdlib` tree.
fn stdlib_package(workspace_root: &std::path::Path, package: &str) -> String {
    workspace_root
        .join("stdlib/packages")
        .join(package)
        .display()
        .to_string()
        .replace('\\', "/")
}

/// A dependency may write `use std.string.String` to bring the builtin it
/// extends into scope. That import names the builtin `String`, not a nominal
/// type declared by the imported package, so the name has to keep resolving to
/// the builtin on both sides of the package boundary. Binding the import over
/// the builtin made every `String` the module writes the imported nominal type
/// (`std.string.String`), and the backend refused it with `LLVM IR backend
/// foundation does not support parameter type `std.string.String` yet`.
#[test]
fn run_package_path_supports_a_dependency_importing_a_builtin_type() {
    if !toolchain_available("`ql run` dependency builtin type import test") {
        return;
    }

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-run-dependency-builtin-type-import");
    let dep_root = temp.path().join("texts");
    let project_root = temp.path().join("app");
    std::fs::create_dir_all(dep_root.join("src"))
        .expect("create dependency source tree for the builtin type import test");
    std::fs::create_dir_all(project_root.join("src"))
        .expect("create app source tree for the builtin type import test");

    temp.write(
        "texts/qlang.toml",
        &format!(
            r#"
[package]
name = "texts"

[dependencies]
"std.string" = "{}"
"#,
            stdlib_package(&workspace_root, "string")
        ),
    );
    temp.write(
        "texts/src/lib.ql",
        r#"
use std.string.String

pub fn first_byte(text: String) -> Int {
    return 42
}
"#,
    );
    temp.write(
        "app/qlang.toml",
        r#"
[package]
name = "app"

[dependencies]
texts = "../texts"
"#,
    );
    temp.write(
        "app/src/main.ql",
        r#"
use texts.first_byte as first_byte

fn main() -> Int {
    return first_byte("hello")
}
"#,
    );

    let dep_output = static_library_output_path(&dep_root.join("target/ql/debug"), "lib");
    let interface_output = dep_root.join("texts.qi");
    let executable_output = executable_output_path(&project_root.join("target/ql/debug"), "main");

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["run"]).arg(&project_root);
    let output = run_command_capture(&mut command, "`ql run` dependency builtin type import");
    let (stdout, stderr) = expect_exit_code(
        "project-run-dependency-builtin-type-import",
        "package path run calling a dependency function whose `String` parameter came from a bare builtin import",
        &output,
        42,
    )
    .expect("`use std.string.String` should stay the builtin `String` across the boundary");
    expect_silent_output(
        "project-run-dependency-builtin-type-import",
        "package path run calling a dependency function whose `String` parameter came from a bare builtin import",
        &stdout,
        &stderr,
    )
    .expect("the builtin type import program should leave stdout/stderr to the program");
    expect_file_exists(
        "project-run-dependency-builtin-type-import",
        &interface_output,
        "synced dependency interface",
        "package path run calling a dependency function whose `String` parameter came from a bare builtin import",
    )
    .expect("the builtin type import program should emit the dependency interface");
    expect_file_exists(
        "project-run-dependency-builtin-type-import",
        &dep_output,
        "dependency package artifact",
        "package path run calling a dependency function whose `String` parameter came from a bare builtin import",
    )
    .expect("the builtin type import program should build the dependency package artifact");
    expect_file_exists(
        "project-run-dependency-builtin-type-import",
        &executable_output,
        "package executable",
        "package path run calling a dependency function whose `String` parameter came from a bare builtin import",
    )
    .expect("the builtin type import program should emit the executable artifact");
}

/// The fix must not fold every import into a builtin. `Option` is declared by
/// `std.option`, so `use std.option.Option as Option` stays a nominal type
/// across the package boundary: a dependency returns it, and the consumer
/// matches its variants as the exporting package declares them.
#[test]
fn run_package_path_keeps_an_imported_nominal_type_nominal() {
    if !toolchain_available("`ql run` dependency nominal type import test") {
        return;
    }

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-run-dependency-nominal-type-import");
    let dep_root = temp.path().join("shapes");
    let project_root = temp.path().join("app");
    std::fs::create_dir_all(dep_root.join("src"))
        .expect("create dependency source tree for the nominal type import test");
    std::fs::create_dir_all(project_root.join("src"))
        .expect("create app source tree for the nominal type import test");

    temp.write(
        "shapes/qlang.toml",
        &format!(
            r#"
[package]
name = "shapes"

[dependencies]
"std.option" = "{}"
"#,
            stdlib_package(&workspace_root, "option")
        ),
    );
    temp.write(
        "shapes/src/lib.ql",
        r#"
use std.option.Option as Option

pub fn some_answer(flag: Bool) -> Option[Int] {
    if flag {
        return Option.Some(42)
    }
    return Option.None
}
"#,
    );
    temp.write(
        "app/qlang.toml",
        r#"
[package]
name = "app"

[dependencies]
shapes = "../shapes"
"#,
    );
    temp.write(
        "app/src/main.ql",
        r#"
use shapes.some_answer as some_answer

fn main() -> Int {
    return match some_answer(true) {
        Option.Some(inner) => inner,
        Option.None => 0,
    }
}
"#,
    );

    let interface_output = dep_root.join("shapes.qi");

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["run"]).arg(&project_root);
    let output = run_command_capture(&mut command, "`ql run` dependency nominal type import");
    let (stdout, stderr) = expect_exit_code(
        "project-run-dependency-nominal-type-import",
        "package path run matching the variants of a dependency's imported nominal type",
        &output,
        42,
    )
    .expect("an imported nominal type should stay nominal across the boundary");
    expect_silent_output(
        "project-run-dependency-nominal-type-import",
        "package path run matching the variants of a dependency's imported nominal type",
        &stdout,
        &stderr,
    )
    .expect("the nominal type import program should leave stdout/stderr to the program");
    expect_file_exists(
        "project-run-dependency-nominal-type-import",
        &interface_output,
        "synced dependency interface",
        "package path run matching the variants of a dependency's imported nominal type",
    )
    .expect("the nominal type import program should emit the dependency interface");
}
