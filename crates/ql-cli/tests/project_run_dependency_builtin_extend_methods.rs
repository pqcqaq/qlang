mod support;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::project_run_dependencies::{
    expect_dependency_run_project_exits, write_dependency_run_project,
};
use support::{
    TempDir, executable_output_path, expect_exit_code, expect_file_exists, expect_silent_output,
    expect_stderr_contains, ql_command, run_command_capture, static_library_output_path,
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

/// A dependency may attach methods to a builtin receiver type with
/// `extend String { pub fn ... }`. A builtin type is shared by every package,
/// so the method has no nominal item a consumer can import; the consumer used to
/// see no member at all. The bridge forwards the method as an `extend String`
/// block of its own, which is what the consumer's method lookup reads.
#[test]
fn run_package_path_supports_a_dependency_extend_method_on_a_builtin_type() {
    if !toolchain_available("`ql run` dependency builtin extend method test") {
        return;
    }

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-run-builtin-extend-methods");
    let dep_root = temp.path().join("texts");
    let project_root = temp.path().join("app");
    std::fs::create_dir_all(dep_root.join("src"))
        .expect("create dependency source tree for the builtin extend method test");
    std::fs::create_dir_all(project_root.join("src"))
        .expect("create app source tree for the builtin extend method test");

    temp.write(
        "texts/qlang.toml",
        r#"
[package]
name = "texts"
"#,
    );
    temp.write(
        "texts/src/lib.ql",
        r#"
extend String {
    pub fn size(self) -> Int {
        return 42
    }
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
use texts.String.size

fn main() -> Int {
    let text = "hello"
    return text.size()
}
"#,
    );

    let dep_output = static_library_output_path(&dep_root.join("target/ql/debug"), "lib");
    let interface_output = dep_root.join("texts.qi");
    let executable_output = executable_output_path(&project_root.join("target/ql/debug"), "main");

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["run"]).arg(&project_root);
    let output = run_command_capture(&mut command, "`ql run` dependency builtin extend methods");
    let (stdout, stderr) = expect_exit_code(
        "project-run-builtin-extend-methods",
        "package path run calling a dependency's `extend String` method",
        &output,
        42,
    )
    .expect("`ql run` should bridge an `extend String` method declared by a dependency");
    expect_silent_output(
        "project-run-builtin-extend-methods",
        "package path run calling a dependency's `extend String` method",
        &stdout,
        &stderr,
    )
    .expect("the builtin extend method program should leave stdout/stderr to the program");
    expect_file_exists(
        "project-run-builtin-extend-methods",
        &interface_output,
        "synced dependency interface",
        "package path run calling a dependency's `extend String` method",
    )
    .expect("the builtin extend method program should emit the dependency interface");
    expect_file_exists(
        "project-run-builtin-extend-methods",
        &dep_output,
        "dependency package artifact",
        "package path run calling a dependency's `extend String` method",
    )
    .expect("the builtin extend method program should build the dependency package artifact");
    expect_file_exists(
        "project-run-builtin-extend-methods",
        &executable_output,
        "package executable",
        "package path run calling a dependency's `extend String` method",
    )
    .expect("the builtin extend method program should emit the executable artifact");
}

/// Two packages may each attach a method of the same name to the same builtin
/// type. The consumer imports both by that one name, so there is no way to pick
/// one: the bridge must say so instead of letting the first package win.
#[test]
fn run_package_path_reports_two_packages_extending_one_builtin_with_one_method() {
    if !toolchain_available("`ql run` dependency builtin extend method collision test") {
        return;
    }

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-run-builtin-extend-method-collision");
    let first_root = temp.path().join("texts");
    let second_root = temp.path().join("more_texts");
    let project_root = temp.path().join("app");
    std::fs::create_dir_all(first_root.join("src"))
        .expect("create first dependency source tree for the builtin extend method collision test");
    std::fs::create_dir_all(second_root.join("src")).expect(
        "create second dependency source tree for the builtin extend method collision test",
    );
    std::fs::create_dir_all(project_root.join("src"))
        .expect("create app source tree for the builtin extend method collision test");

    temp.write(
        "texts/qlang.toml",
        r#"
[package]
name = "texts"
"#,
    );
    temp.write(
        "texts/src/lib.ql",
        r#"
extend String {
    pub fn size(self) -> Int {
        return 42
    }
}
"#,
    );
    temp.write(
        "more_texts/qlang.toml",
        r#"
[package]
name = "more_texts"
"#,
    );
    temp.write(
        "more_texts/src/lib.ql",
        r#"
extend String {
    pub fn size(self) -> Int {
        return 7
    }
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
more_texts = "../more_texts"
"#,
    );
    temp.write(
        "app/src/main.ql",
        r#"
use texts.String.size
use more_texts.String.size as other_size

fn main() -> Int {
    let text = "hello"
    return text.size()
}
"#,
    );

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["run"]).arg(&project_root);
    let output = run_command_capture(
        &mut command,
        "`ql run` dependency builtin extend method collision",
    );
    let (_stdout, stderr) = expect_exit_code(
        "project-run-builtin-extend-method-collision",
        "package path run with two packages extending one builtin type",
        &output,
        1,
    )
    .expect("two packages extending one builtin with one method name should fail the build");
    expect_stderr_contains(
        "project-run-builtin-extend-method-collision",
        "package path run with two packages extending one builtin type",
        &stderr,
        "found conflicting direct dependency extend method imports for `String.size`",
    )
    .expect("the collision should name the shared builtin method");
    expect_stderr_contains(
        "project-run-builtin-extend-method-collision",
        "package path run with two packages extending one builtin type",
        &stderr,
        "keep direct dependency extend method names unique across packages",
    )
    .expect("the collision should tell the author how to resolve it");
}

/// A package that reshapes its builtin methods into one import line spells the
/// group form `use dep.String.{m1, m2}`. The group import names its items as
/// bare identifiers and carries the builtin type in the prefix, so the bridge has
/// to read the type out of the prefix; it used to match only the
/// type-naming group (`use dep.{String}`) and dropped every method of the
/// method-naming one, which surfaced as `unknown member`.
#[test]
fn run_package_path_supports_a_group_import_of_dependency_builtin_extend_methods() {
    if !toolchain_available("`ql run` dependency builtin extend group import test") {
        return;
    }

    let fixture = write_dependency_run_project(
        "ql-project-run-builtin-extend-method-group-import",
        r#"extend String {
    pub fn text_len(self) -> Int {
        let copy: String = self
        let view: *const *const U8 = unsafe { (&copy) as *const *const U8 }
        let length_slot: *const Int = unsafe { view as *const Int }
        let length_address: *const Int = unsafe { length_slot + 1 }
        return unsafe { *length_address }
    }
    pub fn text_byte_at(self, index: Int) -> Int {
        let copy: String = self
        let view: *const *const U8 = unsafe { (&copy) as *const *const U8 }
        let bytes: *const U8 = unsafe { *view }
        let one: *const U8 = unsafe { bytes + index }
        let byte: U8 = unsafe { *one }
        return byte as Int
    }
}
"#,
        r#"use dep.String.{text_len, text_byte_at}

fn main() -> Int {
    let s: String = "abcdef"
    return s.text_len() * 10 + s.text_byte_at(2) - 117
}
"#,
    );
    expect_dependency_run_project_exits(
        "project-run-builtin-extend-method-group-import",
        "package path run with a group import of dependency builtin extend methods",
        "`ql run` dependency builtin extend method group import",
        &fixture,
        42,
    );
}
