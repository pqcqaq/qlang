mod support;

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

const DEPENDENCY_SOURCE: &str = r#"
pub fn inner[T](count: Int) -> *mut T {
    return none
}

pub fn outer[T](count: Int) -> *mut T {
    let got: *mut T = inner(count)
    return got
}
"#;

fn write_sibling_call_project(prefix: &str, dependency_source: &str) -> (TempDir, String, String) {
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
        r#"
use gg.outer as outer

fn main() -> Int {
    let block: *mut Int = outer(1)
    if block == none {
        return 41
    }
    return 42
}
"#,
    );
    let dep_path = dep_root.to_string_lossy().replace('\\', "/");
    let app_path = app_root.to_string_lossy().replace('\\', "/");
    (temp, dep_path, app_path)
}

/// A package renders one `__ql_bridge_local_<module>_<symbol>__generic_<types>`
/// forwarder per instantiation the consumer uses, and a specialized body's call
/// site is rewritten onto the callee's specialization. A body that calls a
/// sibling generic function spells the callee's type arguments in its own generic
/// parameters (`let got: *mut T = inner(count)`), so binding `outer`'s `T` to
/// `Int` has to resolve those too; otherwise `inner` keeps rendering as the
/// `__generic_T` template the LLVM backend refuses.
#[test]
fn run_package_path_supports_a_generic_body_call_to_a_sibling_generic_function() {
    if !toolchain_available("`ql run` generic sibling call test") {
        return;
    }

    let workspace_root = workspace_root();
    let (temp, _dep_path, app_path) =
        write_sibling_call_project("ql-project-run-generic-sibling-call", DEPENDENCY_SOURCE);

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["run"]).arg(&app_path);
    let output = run_command_capture(&mut command, "`ql run` generic sibling function call");
    let (stdout, stderr) = expect_exit_code(
        "project-run-generic-sibling-call",
        "package path run calling a sibling generic function from a specialized body",
        &output,
        41,
    )
    .expect("a specialized body's sibling generic call should lower to one concrete forwarder");
    expect_silent_output(
        "project-run-generic-sibling-call",
        "package path run calling a sibling generic function from a specialized body",
        &stdout,
        &stderr,
    )
    .expect("the generic sibling call program should leave stdout/stderr to the program");
}

/// The same body may also be instantiated inside the dependency itself: a local
/// `demo()` that calls `outer(1)` specializes `outer` (and through it `inner`)
/// while the package builds, so the package can no longer export only templates.
#[test]
fn build_package_path_supports_a_local_instantiation_of_a_generic_sibling_call() {
    if !toolchain_available("`ql build` local generic sibling call test") {
        return;
    }

    let workspace_root = workspace_root();
    let (temp, dep_path, app_path) = write_sibling_call_project(
        "ql-project-build-generic-sibling-call",
        r#"
pub fn inner[T](count: Int) -> *mut T {
    return none
}

pub fn outer[T](count: Int) -> *mut T {
    let got: *mut T = inner(count)
    return got
}

pub fn demo() -> Int {
    let block: *mut Int = outer(1)
    return 41
}
"#,
    );

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["build"]).arg(&dep_path);
    let output = run_command_capture(&mut command, "`ql build` local generic sibling call");
    expect_exit_code(
        "project-build-generic-sibling-call",
        "package path build instantiating a generic sibling call locally",
        &output,
        0,
    )
    .expect("a package instantiating its own generic sibling call should build");

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["run"]).arg(&app_path);
    let output = run_command_capture(&mut command, "`ql run` generic sibling function call");
    let (stdout, stderr) = expect_exit_code(
        "project-run-generic-sibling-call",
        "package path run calling a sibling generic function from a specialized body",
        &output,
        41,
    )
    .expect("the consumer should still lower the dependency's sibling generic call");
    expect_silent_output(
        "project-run-generic-sibling-call",
        "package path run calling a sibling generic function from a specialized body",
        &stdout,
        &stderr,
    )
    .expect("the generic sibling call program should leave stdout/stderr to the program");
}
