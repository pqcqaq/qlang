mod support;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::{
    TempDir, executable_output_path, expect_empty_stdout, expect_exit_code, expect_file_exists,
    expect_silent_output, expect_stderr_contains, ql_command, run_command_capture,
    static_library_output_path, workspace_root,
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

/// A dependency may declare methods on `impl[T] SomeType[T]`. Those methods have
/// no single receiver type, so they cannot cross the package boundary as one
/// `extern "c"` forwarder per method; the consumer used to see no member at all.
/// The bridge mirrors the dependency's generic `impl` block into the consumer, so
/// one mirrored block serves every instantiation the consumer uses.
#[test]
fn run_package_path_supports_methods_on_a_dependency_generic_type() {
    if !toolchain_available("`ql run` generic dependency type method test") {
        return;
    }

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-run-generic-dependency-methods");
    let dep_root = temp.path().join("vecs");
    let project_root = temp.path().join("app");
    std::fs::create_dir_all(dep_root.join("src"))
        .expect("create dependency source tree for the generic method test");
    std::fs::create_dir_all(project_root.join("src"))
        .expect("create app source tree for the generic method test");

    temp.write(
        "vecs/qlang.toml",
        r#"
[package]
name = "vecs"
"#,
    );
    temp.write(
        "vecs/src/lib.ql",
        r#"
extern "c" {
    fn malloc(bytes: Int) -> *mut U8
}

pub struct Vec[T] {
    store: *mut T,
    length: Int,
    cap: Int,
}

impl[T] Vec[T] {
    pub fn len(self) -> Int {
        return self.length
    }

    pub fn capacity(self) -> Int {
        return self.cap
    }
}

pub fn make(length: Int) -> Vec[Int] {
    let store = malloc(8 * length) as *mut Int
    return Vec { store: store, length: length, cap: length }
}

pub fn make_bool(length: Int) -> Vec[Bool] {
    let store = malloc(8 * length) as *mut Bool
    return Vec { store: store, length: length, cap: length }
}
"#,
    );
    temp.write(
        "app/qlang.toml",
        r#"
[package]
name = "app"

[dependencies]
vecs = "../vecs"
"#,
    );
    temp.write(
        "app/src/main.ql",
        r#"
use vecs.make as make
use vecs.make_bool as make_bool
use vecs.Vec as Vec

fn main() -> Int {
    let ints: Vec[Int] = make(4)
    let flags: Vec[Bool] = make_bool(4)
    return ints.len() + flags.len() + ints.capacity() - 4 + 34
}
"#,
    );

    let dep_output = static_library_output_path(&dep_root.join("target/ql/debug"), "lib");
    let interface_output = dep_root.join("vecs.qi");
    let executable_output = executable_output_path(&project_root.join("target/ql/debug"), "main");

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["run"]).arg(&project_root);
    let output = run_command_capture(&mut command, "`ql run` generic dependency type methods");
    let (stdout, stderr) = expect_exit_code(
        "project-run-generic-dependency-methods",
        "package path run calling methods of a dependency's generic type",
        &output,
        42,
    )
    .expect("`ql run` should bridge methods declared on `impl[T] Vec[T]`");
    expect_silent_output(
        "project-run-generic-dependency-methods",
        "package path run calling methods of a dependency's generic type",
        &stdout,
        &stderr,
    )
    .expect("the generic method program should leave stdout/stderr to the program");
    expect_file_exists(
        "project-run-generic-dependency-methods",
        &interface_output,
        "synced dependency interface",
        "package path run calling methods of a dependency's generic type",
    )
    .expect("the generic method program should emit the dependency interface");
    expect_file_exists(
        "project-run-generic-dependency-methods",
        &dep_output,
        "dependency package artifact",
        "package path run calling methods of a dependency's generic type",
    )
    .expect("the generic method program should build the dependency package artifact");
    expect_file_exists(
        "project-run-generic-dependency-methods",
        &executable_output,
        "package executable",
        "package path run calling methods of a dependency's generic type",
    )
    .expect("the generic method program should emit the executable artifact");
}

/// The mirrored `impl` keeps the dependency's type parameter, so a method on a
/// type whose layout depends on that parameter (`Pair[T] { first: T }`) crosses
/// the boundary too: the consumer instantiates it like any other generic.
#[test]
fn run_package_path_supports_a_method_on_a_layout_dependent_generic_type() {
    if !toolchain_available("`ql run` layout-dependent generic type method test") {
        return;
    }

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-run-generic-layout-methods");
    let dep_root = temp.path().join("pairs");
    let project_root = temp.path().join("app");
    std::fs::create_dir_all(dep_root.join("src"))
        .expect("create dependency source tree for the layout-dependent generic method test");
    std::fs::create_dir_all(project_root.join("src"))
        .expect("create app source tree for the layout-dependent generic method test");

    temp.write(
        "pairs/qlang.toml",
        r#"
[package]
name = "pairs"
"#,
    );
    temp.write(
        "pairs/src/lib.ql",
        r#"
pub struct Pair[T] {
    first: T,
    second: Int,
}

impl[T] Pair[T] {
    pub fn second_value(self) -> Int {
        return self.second
    }
}

pub fn make(first: Int, second: Int) -> Pair[Int] {
    return Pair { first: first, second: second }
}
"#,
    );
    temp.write(
        "app/qlang.toml",
        r#"
[package]
name = "app"

[dependencies]
pairs = "../pairs"
"#,
    );
    temp.write(
        "app/src/main.ql",
        r#"
use pairs.make as make
use pairs.Pair as Pair

fn main() -> Int {
    let pair: Pair[Int] = make(39, 3)
    return pair.second_value() + 39
}
"#,
    );

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["run"]).arg(&project_root);
    let output = run_command_capture(
        &mut command,
        "`ql run` layout-dependent generic type methods",
    );
    let (stdout, stderr) = expect_exit_code(
        "project-run-generic-layout-methods",
        "package path run calling methods of a layout-dependent dependency generic type",
        &output,
        42,
    )
    .expect("a method on `Pair[T] { first: T }` should cross the package boundary");
    expect_silent_output(
        "project-run-generic-layout-methods",
        "package path run calling methods of a layout-dependent dependency generic type",
        &stdout,
        &stderr,
    )
    .expect("the layout-dependent generic program should leave stdout/stderr to the program");
}
