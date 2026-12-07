mod support;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::{
    TempDir, expect_stdout_contains_all, expect_success, ql_command, run_command_capture,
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

/// A package that spells the same names in three places: module-level
/// `slice`/`trim` functions, an `extend String` block, and a declared
/// `StringView` type with `impl` methods. Its test module imports the
/// type-scoped groups (`String.{slice, trim}`, `StringView.{slice, trim}`) and
/// the module functions under different local names (`slice_view`, `trim_view`)
/// at the same time -- the shape the stdlib's `packages/string/tests/smoke.ql`
/// uses.
///
/// A type-scoped group names the type's member, so the bridge renders a bare
/// `fn slice`/`fn trim` forwarder for the builtin `extend` and `impl
/// StringView` methods. The module-level functions are needed only under their
/// renamed bindings. Before the bridge stopped reading type-scoped groups as
/// module-function bindings, the `slice`/`trim` spellings were also aliased as
/// `const slice = __ql_bridge_app_slice` next to the generated `fn slice`, and
/// the consumer root module rejected the duplicate.
fn write_colliding_bridge_project(temp: &TempDir) -> std::path::PathBuf {
    temp.write(
        "root/app/qlang.toml",
        r#"
[package]
name = "app"
"#,
    );
    temp.write(
        "root/app/src/lib.ql",
        r#"
pub struct StringView {
    start: Int,
    length: Int,
}

impl StringView {
    pub fn slice(&self, start: Int, length: Int) -> Int {
        return start + length - self.length
    }

    pub fn trim(&self) -> Int {
        return self.start
    }
}

pub fn string_view(start: Int, length: Int) -> StringView {
    return StringView { start: start, length: length }
}

pub fn slice(text: String, start: Int, length: Int) -> Int {
    return start + length
}

pub fn trim(text: String) -> Int {
    return 0
}

extend String {
    pub fn slice(self, start: Int, end: Int) -> Int {
        return end - start
    }

    pub fn trim(self) -> Int {
        return 0
    }
}
"#,
    );
    temp.write(
        "root/app/tests/smoke.ql",
        r#"
use app.StringView as StringView
use app.StringView.{slice, trim}
use app.String.{slice, trim}
use app.slice as slice_view
use app.trim as trim_view
use app.string_view as string_view

fn main() -> Int {
    let text: String = "hello"
    let text_sliced: Int = text.slice(1, 3)
    let text_trimmed: Int = text.trim()
    let view: StringView = string_view(1, 2)
    let view_sliced: Int = view.slice(1, 2)
    let view_trimmed: Int = view.trim()
    let module_sliced: Int = slice_view(text, 1, 2)
    let module_trimmed: Int = trim_view(text)
    let total: Int = text_sliced + text_trimmed + view_sliced + view_trimmed + module_sliced + module_trimmed
    if total == 7 {
        return 0
    }
    return 1
}
"#,
    );
    temp.path().join("root")
}

/// The bridge renderer must not alias a module function under the spelling a
/// type-scoped member import already owns.
///
/// `ql check` of a directory above a package renders the package-under-test
/// bridge for the package's `tests/` files, so this is the same render pass
/// that produced `duplicate top-level definition \`slice\`` for the stdlib, and
/// it runs without a toolchain.
#[test]
fn check_renders_type_scoped_member_imports_without_duplicating_module_function_names() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-check-bridge-import-name-dedupe");
    let checked_dir = write_colliding_bridge_project(&temp);

    let mut command = ql_command(&workspace_root);
    command.arg("check").arg(&checked_dir);
    let output = run_command_capture(
        &mut command,
        "`ql check` a package whose test module imports type members and renamed module functions",
    );
    let (stdout, stderr) = expect_success(
        "project-check-bridge-import-name-dedupe",
        "`ql check` a package bridging type-scoped members and renamed module functions",
        &output,
    )
    .expect("the bridge should render one binding per imported name, not a duplicate");
    assert!(
        stderr.is_empty(),
        "a de-duplicated bridge should not report diagnostics, got: {stderr}"
    );
    expect_stdout_contains_all(
        "project-check-bridge-import-name-dedupe",
        &stdout.replace('\\', "/"),
        &["ok:", "lib.ql", "smoke.ql"],
    )
    .expect("both the package library and its test module should be reported as checked");
}

/// The rendered bridge must keep working at run time: the renamed module
/// functions (`slice_view`/`trim_view`) still bind the exporting package's
/// symbols, and the type-scoped members stay callable as members.
#[test]
fn test_package_tests_call_type_scoped_members_and_renamed_module_functions() {
    let context =
        "`ql test` package tests importing type-scoped members and renamed module functions";
    if !toolchain_available(context) {
        return;
    }

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-test-bridge-import-name-dedupe");
    let root = write_colliding_bridge_project(&temp);
    let project_root = root.join("app");

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["test"]).arg(&project_root);
    let output = run_command_capture(&mut command, context);
    let (stdout, stderr) = expect_success(
        "project-test-bridge-import-name-dedupe",
        "package tests bridging type-scoped members and renamed module functions",
        &output,
    )
    .expect("the de-duplicated bridge should build and run the package's smoke test");
    assert!(
        stderr.is_empty(),
        "the de-duplicated bridge should not print stderr, got: {stderr:?}"
    );
    expect_stdout_contains_all(
        "project-test-bridge-import-name-dedupe",
        &stdout.replace('\\', "/"),
        &[
            "test tests/smoke.ql ... ok",
            "test result: ok. 1 passed; 0 failed",
        ],
    )
    .expect("the smoke test should call both the type members and the renamed module functions");
}
