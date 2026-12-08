mod support;

use support::{
    TempDir, expect_exit_code, expect_stderr_contains, expect_success, ql_command,
    run_command_capture, workspace_root,
};

/// A consumer package must not implement `Drop` for a type that a dependency
/// declares. The destructor belongs to the package that declares the type: the
/// dependency emits the drop glue from its own layout, and a consumer-side impl
/// would either never run or run against a copy the dependency does not own. So
/// `ql check` has to refuse the impl instead of accepting it silently.
///
/// `tests/ui/` cannot pin this case: the UI snapshot harness analyzes a single
/// file without any package/dependency context
/// (`crates/ql-cli/src/check_files_context.rs` skips negative fixtures), and the
/// diagnostic only exists once the consumer's `impl Drop` meets the dependency
/// type through the bridge. Hence a two-package fixture here.
fn write_cross_package_drop_project(prefix: &str, consumer_impl: bool) -> TempDir {
    let temp = TempDir::new(prefix);
    temp.write("dep/qlang.toml", "[package]\nname = \"dep\"\n");
    temp.write(
        "dep/src/lib.ql",
        "\
pub struct Resource {
    handle: Int,
}

impl Drop for Resource {
    fn drop(move self) -> Void {
        return
    }
}

pub fn resource_new() -> Resource {
    return Resource { handle: 1 }
}
",
    );
    temp.write(
        "app/qlang.toml",
        "[package]\nname = \"app\"\n\n[dependencies]\ndep = \"../dep\"\n",
    );
    let consumer = if consumer_impl {
        "\
use dep.Resource as Resource
use dep.resource_new as resource_new

impl Drop for Resource {
    fn drop(move self) -> Void {
        return
    }
}

fn main() -> Int {
    let resource: Resource = resource_new()
    return 0
}
"
    } else {
        "\
use dep.Resource as Resource
use dep.resource_new as resource_new

fn main() -> Int {
    let resource: Resource = resource_new()
    return 0
}
"
    };
    temp.write("app/src/main.ql", consumer);
    temp
}

fn emit_dependency_interface(workspace_root: &std::path::Path, temp: &TempDir) {
    let mut command = ql_command(workspace_root);
    command.current_dir(temp.path());
    command
        .args(["project", "emit-interface"])
        .arg(temp.path().join("dep/qlang.toml"));
    let output = run_command_capture(
        &mut command,
        "`ql project emit-interface` dependency of a cross-package drop package",
    );
    expect_success(
        "emit-cross-package-drop-interface",
        "`ql project emit-interface` for the dependency of a cross-package `Drop` package",
        &output,
    )
    .expect("the dependency interface should be emitted");
}

/// `ql check` on a package that implements `Drop` for a dependency type must
/// fail with a diagnostic naming the foreign type, and keep stdout empty.
#[test]
fn check_rejects_a_drop_impl_for_a_dependency_type() {
    let workspace_root = workspace_root();
    let temp = write_cross_package_drop_project("ql-check-cross-package-drop", true);
    emit_dependency_interface(&workspace_root, &temp);

    let mut command = ql_command(&workspace_root);
    command.arg("check").arg(temp.path().join("app"));
    let output = run_command_capture(&mut command, "`ql check` cross-package drop");
    let (stdout, stderr) = expect_exit_code(
        "check-cross-package-drop",
        "`ql check` on a package implementing `Drop` for a dependency type",
        &output,
        1,
    )
    .expect("a `Drop` impl for a dependency type should fail the check");
    assert!(
        stdout.is_empty(),
        "a failing check should keep stdout empty, got {stdout:?}"
    );
    expect_stderr_contains(
        "check-cross-package-drop",
        "`ql check` on a package implementing `Drop` for a dependency type",
        &stderr,
        "`Drop` can only be implemented for a type declared in this package, not for the dependency type `dep.Resource`",
    )
    .expect("the diagnostic should name the dependency type");
    expect_stderr_contains(
        "check-cross-package-drop",
        "`ql check` on a package implementing `Drop` for a dependency type",
        &stderr,
        "this type",
    )
    .expect("the diagnostic should annotate the offending type");
}

/// Positive control for the rejection above: merely depending on and using a
/// droppable dependency type is legal — only the consumer-side `impl Drop` is
/// refused. This keeps the negative assertion from passing on a check that
/// rejects the whole two-package layout.
#[test]
fn check_accepts_using_a_droppable_dependency_type() {
    let workspace_root = workspace_root();
    let temp = write_cross_package_drop_project("ql-check-cross-package-drop-control", false);
    emit_dependency_interface(&workspace_root, &temp);

    let mut command = ql_command(&workspace_root);
    command.arg("check").arg(temp.path().join("app"));
    let output = run_command_capture(&mut command, "`ql check` droppable dependency type");
    let (stdout, _stderr) = expect_success(
        "check-droppable-dependency-type",
        "`ql check` on a package using a droppable dependency type",
        &output,
    )
    .expect("using a droppable dependency type should check cleanly");
    assert!(
        stdout.contains("ok:"),
        "expected the checked module in stdout, got {stdout:?}"
    );
}