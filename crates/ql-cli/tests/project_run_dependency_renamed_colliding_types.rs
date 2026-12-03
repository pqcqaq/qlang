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

/// Writes two direct dependencies that both export `pub struct Item`, plus a
/// consumer that reaches them the way the test names it in `main_source`.
fn write_renamed_package_type_project(temp: &TempDir, package_name: &str, main_source: &str) {
    for (dependency, offset) in [("depa", 0), ("depb", 100)] {
        temp.write(
            &format!("{dependency}/qlang.toml"),
            &format!(
                r#"
[package]
name = "{dependency}"
"#
            ),
        );
        temp.write(
            &format!("{dependency}/src/lib.ql"),
            &format!(
                "pub struct Item {{\n    value: Int\n}}\n\npub fn make_item(value: Int) -> Item {{\n    return Item {{ value: value + {offset} }}\n}}\n\npub fn item_value(item: Item) -> Int {{\n    return item.value\n}}\n"
            ),
        );
    }
    temp.write(
        "app/qlang.toml",
        &format!(
            r#"
[package]
name = "{package_name}"

[dependencies]
depa = "../depa"
depb = "../depb"
"#
        ),
    );
    temp.write("app/src/main.ql", main_source);
}

/// Runs `ql run` on the written project and asserts the exit code.
fn expect_type_project_exit(
    temp: &TempDir,
    workspace_root: &std::path::Path,
    context: &str,
    expected: i32,
) {
    let project_root = temp.path().join("app");
    let mut command = ql_command(workspace_root);
    command.current_dir(temp.path());
    command.args(["run"]).arg(&project_root);
    let output = run_command_capture(&mut command, context);
    let (_, stderr) = expect_exit_code(
        "project-run-renamed-colliding-types",
        context,
        &output,
        expected,
    )
    .unwrap_or_else(|error| panic!("{context}: {error}"));
    let _ = stderr;
}

/// Two direct dependencies may both export `pub struct Item` as long as the
/// consumer imports each one under its own local name.
///
/// The bridge declares one local copy per package, keyed by the name the
/// consumer binds it to, so `ItemA` and `ItemB` are two distinct types
/// instead of one name claimed twice. The declaration, the copied signatures
/// and the consumer's own literals all have to agree on that spelling, which is
/// what the `ItemA { .. }` literal and the `take_a`/`value_a` calls check.
#[test]
fn run_package_path_supports_renamed_colliding_dependency_type_imports() {
    if !toolchain_available("`ql run` renamed colliding dependency type imports test") {
        return;
    }
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-run-renamed-colliding-types");
    std::fs::create_dir_all(temp.path().join("app").join("src"))
        .expect("create package source tree");
    write_renamed_package_type_project(
        &temp,
        "app",
        "use depa.Item as ItemA\nuse depb.Item as ItemB\nuse depa.make_item as make_a\nuse depb.make_item as make_b\nuse depa.item_value as value_a\nuse depb.item_value as value_b\n\nfn take_a(item: ItemA) -> Int {\n    return item.value\n}\n\nfn main() -> Int {\n    let x: ItemA = ItemA { value: 1 }\n    let y: ItemB = make_b(2)\n    let z = make_a(3)\n    let items: [ItemA; 2] = [ItemA { value: 10 }, ItemA { value: 11 }]\n    return x.value + take_a(x) + value_a(z) + items[0].value + items[1].value\n}\n",
    );
    expect_type_project_exit(
        &temp,
        &workspace_root,
        "renamed colliding dependency type imports",
        26,
    );
}

/// The module-alias spelling of the same shape: `use depa as depa` spells the
/// type as `depa.Item`, so the copy keeps a package-qualified name and the
/// consumer's own path is pointed at it.
#[test]
fn run_package_path_supports_module_alias_types_of_colliding_dependencies() {
    if !toolchain_available("`ql run` module alias colliding dependency types test") {
        return;
    }
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-run-module-alias-colliding-types");
    std::fs::create_dir_all(temp.path().join("app").join("src"))
        .expect("create package source tree");
    write_renamed_package_type_project(
        &temp,
        "app",
        "use depa as depa\nuse depb as depb\n\nfn main() -> Int {\n    let x: depa.Item = depa.Item { value: 1 }\n    let y: depb.Item = depb.make_item(2)\n    return x.value + y.value\n}\n",
    );
    expect_type_project_exit(
        &temp,
        &workspace_root,
        "module alias colliding dependency types",
        103,
    );
}

/// The un-renamed shape keeps colliding: two packages that both bind the bare
/// name `Item` really do fight over one root-module name.
#[test]
fn run_package_path_rejects_unrenamed_colliding_dependency_type_imports() {
    if !toolchain_available("`ql run` unrenamed colliding dependency type imports test") {
        return;
    }
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-run-unrenamed-colliding-types");
    std::fs::create_dir_all(temp.path().join("app").join("src"))
        .expect("create package source tree");
    write_renamed_package_type_project(
        &temp,
        "app",
        "use depa.Item\nuse depb.Item\n\nfn main() -> Int {\n    let x: Item = Item { value: 1 }\n    return x.value\n}\n",
    );
    let project_root = temp.path().join("app");
    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["run"]).arg(&project_root);
    let output = run_command_capture(&mut command, "unrenamed colliding dependency type imports");
    expect_exit_code(
        "project-run-unrenamed-colliding-types",
        "unrenamed colliding dependency type imports",
        &output,
        1,
    )
    .expect("an unrenamed collision must still be reported");
    let (_, stderr) = support::normalized_output(&output);
    assert!(
        stderr.contains("conflicting direct dependency public type imports for `Item`"),
        "expected the type conflict diagnostic, got: {stderr}"
    );
}
