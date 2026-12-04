mod support;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::{
    TempDir, expect_exit_code, expect_silent_output, expect_stderr_contains, ql_command,
    run_command_capture, workspace_root,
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

fn write_private_helper_project(
    prefix: &str,
    dependency_source: &str,
    separator_value: &str,
    main_body: &str,
) -> (TempDir, String, String) {
    let temp = TempDir::new(prefix);
    let dep_root = temp.path().join("dep");
    let app_root = temp.path().join("app");
    std::fs::create_dir_all(dep_root.join("src")).expect("create dependency source tree");
    std::fs::create_dir_all(app_root.join("src")).expect("create package source tree");
    temp.write(
        "dep/qlang.toml",
        r#"
[package]
name = "gg"
"#,
    );
    temp.write("dep/src/lib.ql", dependency_source);
    temp.write(
        "app/qlang.toml",
        r#"
[package]
name = "app"

[dependencies]
"gg" = { path = "../dep" }
"#,
    );
    temp.write(
        "app/src/main.ql",
        &format!("{}{}", main_body, separator_value),
    );
    let dep_path = dep_root.to_string_lossy().replace('\\', "/");
    let app_path = app_root.to_string_lossy().replace('\\', "/");
    (temp, dep_path, app_path)
}

fn run_app(label: &str, app_path: &str) -> std::process::Output {
    let mut command = ql_command(&workspace_root());
    command.args(["run"]).arg(app_path);
    run_command_capture(&mut command, label)
}

/// Builds the consuming package and returns the text of its interface artifact.
fn app_interface(label: &str, app_path: &str, app_root: &std::path::Path) -> String {
    let mut command = ql_command(&workspace_root());
    command.args(["build"]).arg(app_path);
    let output = run_command_capture(&mut command, label);
    let (_stdout, _stderr) = expect_exit_code(label, "ql build app", &output, 0)
        .unwrap_or_else(|failure| panic!("{failure}"));
    let interface = std::fs::read_dir(app_root)
        .expect("list the consuming package")
        .filter_map(Result::ok)
        .find(|entry| {
            entry
                .path()
                .extension()
                .is_some_and(|extension| extension == "qi")
        })
        .expect("ql build writes the consuming package's interface");
    std::fs::read_to_string(interface.path()).expect("read the consuming package's interface")
}

/// The bridge pastes a dependency body into the consumer, so its declarations
/// are internal: the consumer's interface must name no copied helper. A leaked
/// pub fn would publish the dependency's internals as the consumer's API.
fn expect_no_copied_helper_in_interface(label: &str, interface: &str, helper: &str) {
    assert!(
        !interface.contains(helper),
        "[{label}] the consumer interface must not name the copied helper {helper}, got:\n{interface}"
    );
}

/// A dependency's `pub fn` generic body that calls a *private* helper of its own
/// package cannot be served by aliasing an export: the dependency library emits
/// `__ql_bridge_*` only for public functions. The helper's source is copied
/// into the consumer as a plain `fn` instead, so the copied body's bare-name
/// call resolves, without publishing a new name.
#[test]
fn run_package_copies_a_dependency_private_helper_called_by_a_generic_body() {
    if !toolchain_available("dependency generic private helper") {
        return;
    }
    let dependency_source = r#"
fn base(value: Int) -> Int {
    return value + 1
}

pub fn total[N](values: [Int; N]) -> Int {
    return base(values[0])
}
"#;
    let (_temp, _dep_path, app_path) = write_private_helper_project(
        "private-helper",
        dependency_source,
        "",
        r#"
use gg.total as total

fn main() -> Int {
    let values: [Int; 2] = [4, 5]
    return total(values)
}
"#,
    );
    let output = run_app("dependency generic private helper", &app_path);
    let (stdout, stderr) = expect_exit_code(
        "dependency-generic-private-helper",
        "ql run app",
        &output,
        5,
    )
    .expect("a private dependency helper reached by a copied generic body should be copied too");
    expect_silent_output(
        "dependency-generic-private-helper",
        "ql run app",
        &stdout,
        &stderr,
    )
    .expect("a successful run prints nothing");
    let interface = app_interface(
        "dependency-generic-private-helper",
        &app_path,
        &_temp.path().join("app"),
    );
    expect_no_copied_helper_in_interface("dependency-generic-private-helper", &interface, "base");
}

/// The copied helper is declared before its own callees are walked, so a helper
/// that calls another private helper copies both -- one level of recursion is the
/// common `outer`/`inner` split, and it must not need a second pass.
#[test]
fn run_package_copies_a_private_helper_called_by_a_copied_private_helper() {
    if !toolchain_available("dependency generic recursive private helper") {
        return;
    }
    let dependency_source = r#"
fn inner(value: Int) -> Int {
    return value + 1
}

fn outer(value: Int) -> Int {
    return inner(value) * 2
}

pub fn total[N](values: [Int; N]) -> Int {
    return outer(values[0])
}
"#;
    let (_temp, _dep_path, app_path) = write_private_helper_project(
        "private-helper-recursive",
        dependency_source,
        "",
        r#"
use gg.total as total

fn main() -> Int {
    let values: [Int; 2] = [7, 5]
    return total(values)
}
"#,
    );
    let output = run_app("dependency generic recursive private helper", &app_path);
    let (stdout, stderr) = expect_exit_code(
        "dependency-generic-recursive-private-helper",
        "ql run app",
        &output,
        16,
    )
    .expect("a private helper reached through another copied private helper should be copied too");
    expect_silent_output(
        "dependency-generic-recursive-private-helper",
        "ql run app",
        &stdout,
        &stderr,
    )
    .expect("a successful run prints nothing");
    let interface = app_interface(
        "dependency-generic-recursive-private-helper",
        &app_path,
        &_temp.path().join("app"),
    );
    for helper in ["inner", "outer"] {
        expect_no_copied_helper_in_interface(
            "dependency-generic-recursive-private-helper",
            &interface,
            helper,
        );
    }
}

/// A generic body may call a name its own module `use`d from *another* package
/// (`use std.string.join as base_join`). The consumer never sees that `use`,
/// so the name is bound to the defining package's `__ql_bridge_*` export
/// instead. The consumer links the whole reference closure, so that symbol
/// resolves even though `std.string` is only a transitive dependency here.
#[test]
fn run_package_binds_a_name_the_dependency_imported_from_another_package() {
    if !toolchain_available("dependency generic imported name") {
        return;
    }
    let temp = TempDir::new("private-helper-imported");
    let dep_root = temp.path().join("dep");
    let app_root = temp.path().join("app");
    std::fs::create_dir_all(dep_root.join("src")).expect("create dependency source tree");
    std::fs::create_dir_all(app_root.join("src")).expect("create package source tree");
    let dependency_manifest = r#"
[package]
name = "gg"

[dependencies]
"std.string" = { path = "STDLIB_STRING_PACKAGE" }
"#
    .replace("STDLIB_STRING_PACKAGE", &stdlib_string_package());
    temp.write("dep/qlang.toml", &dependency_manifest);
    temp.write(
        "dep/src/lib.ql",
        r#"
use std.string.String.{len}
use std.string.join as base_join

pub fn measure(text: String) -> Int {
    return len(text)
}

pub fn join_all[N](values: [String; N], separator: String) -> String {
    let base: *const String = unsafe {
        &values[0]
    }
    return base_join(base, N, separator)
}
"#,
    );
    temp.write(
        "app/qlang.toml",
        r#"
[package]
name = "app"

[dependencies]
"gg" = { path = "../dep" }
"#,
    );
    temp.write(
        "app/src/main.ql",
        r#"
use gg.join_all as join_all
use gg.measure as measure

fn main() -> Int {
    let values: [String; 3] = ["a", "bb", "ccc"]
    let joined: String = join_all(values, "-")
    return measure(joined) + 34
}
"#,
    );
    let app_path = app_root.to_string_lossy().replace('\\', "/");
    let mut command = ql_command(&workspace_root());
    command.current_dir(temp.path());
    command.args(["run"]).arg(&app_path);
    let output = run_command_capture(&mut command, "dependency generic imported name");
    // measure("a-bb-ccc") is 8, so the expected result is 42.
    //
    let (stdout, stderr) = expect_exit_code(
        "dependency-generic-imported-name",
        "ql run app",
        &output,
        42,
    )
    .expect("a name the dependency imported from another package should resolve in the consumer");
    expect_silent_output(
        "dependency-generic-imported-name",
        "ql run app",
        &stdout,
        &stderr,
    )
    .expect("a successful run prints nothing");
}

fn stdlib_string_package() -> String {
    let path = workspace_root()
        .join("stdlib")
        .join("packages")
        .join("string");
    path.to_string_lossy().replace('\\', "/")
}

/// Two private helpers that call each other must not copy without bound: the
/// consumer declares each name once, so the second visit sees it is already
/// declared and stops. The pair is finite because the walk is de-duplicated by
/// name, not by depth.
#[test]
fn run_package_terminates_on_mutually_recursive_private_helpers() {
    if !toolchain_available("dependency generic mutually recursive private helpers") {
        return;
    }
    let dependency_source = r#"
fn even(value: Int) -> Bool {
    if value == 0 {
        return true
    }
    return odd(value - 1)
}

fn odd(value: Int) -> Bool {
    if value == 0 {
        return false
    }
    return even(value - 1)
}

pub fn is_even[N](values: [Int; N]) -> Bool {
    return even(values[0])
}
"#;
    let (_temp, _dep_path, app_path) = write_private_helper_project(
        "private-helper-mutual",
        dependency_source,
        "",
        r#"
use gg.is_even as is_even

fn main() -> Int {
    let values: [Int; 2] = [4, 5]
    if is_even(values) {
        return 42
    }
    return 7
}
"#,
    );
    let output = run_app(
        "dependency generic mutually recursive private helpers",
        &app_path,
    );
    let (stdout, stderr) = expect_exit_code(
        "dependency-generic-mutual-private-helpers",
        "ql run app",
        &output,
        42,
    )
    .expect("mutually recursive private helpers should be copied once each and terminate");
    expect_silent_output(
        "dependency-generic-mutual-private-helpers",
        "ql run app",
        &stdout,
        &stderr,
    )
    .expect("a successful run prints nothing");
}

/// A private helper that reads a package-level `static` is deliberately *not*
/// copied: the copy would name whichever `static` of that name the consumer
/// has. The bridge reports the unresolved name instead of silently reading the
/// wrong storage.
#[test]
fn run_package_reports_a_private_helper_that_touches_package_state() {
    if !toolchain_available("dependency generic private helper package state") {
        return;
    }
    let dependency_source = r#"
static counter: Int = 0

fn bump(value: Int) -> Int {
    return value + counter
}

pub fn total[N](values: [Int; N]) -> Int {
    return bump(values[0])
}
"#;
    let (_temp, _dep_path, app_path) = write_private_helper_project(
        "private-helper-state",
        dependency_source,
        "",
        r#"
use gg.total as total

fn main() -> Int {
    let values: [Int; 2] = [4, 5]
    return total(values)
}
"#,
    );
    let output = run_app("dependency generic private helper package state", &app_path);
    let (_stdout, stderr) = expect_exit_code(
        "dependency-generic-private-helper-state",
        "ql run app",
        &output,
        1,
    )
    .expect("a helper that touches package state should stay unresolved");
    expect_stderr_contains(
        "dependency-generic-private-helper-state",
        "ql run app",
        &stderr,
        "unresolved value `bump`",
    )
    .expect("the diagnostic should name the helper the bridge declined to copy");
}
