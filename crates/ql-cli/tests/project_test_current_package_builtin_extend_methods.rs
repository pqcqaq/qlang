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

struct CurrentPackageBuiltinExtendProject {
    temp: TempDir,
    project_root: std::path::PathBuf,
}

/// A package that attaches methods to two builtin receiver types, plus two
/// methods in one `extend` block, so the fixture also covers "one block, many
/// methods" rather than reading each block as a single method.
fn write_current_package_builtin_extend_project(
    prefix: &str,
) -> CurrentPackageBuiltinExtendProject {
    let temp = TempDir::new(prefix);
    let project_root = temp.path().join("app");
    temp.write(
        "app/qlang.toml",
        r#"
[package]
name = "app"
"#,
    );
    temp.write(
        "app/src/lib.ql",
        r#"
extend String {
    pub fn first_byte(self) -> Int {
        let copy: String = self
        let view: *const *const U8 = unsafe { (&copy) as *const *const U8 }
        let value: U8 = unsafe { *(*view) }
        return (value as Int)
    }

    pub fn second_byte(self) -> Int {
        let copy: String = self
        let view: *const *const U8 = unsafe { (&copy) as *const *const U8 }
        let value: U8 = unsafe { *(*view + 1) }
        return (value as Int)
    }
}

extend Int {
    pub fn doubled(self) -> Int {
        return self + self
    }
}
"#,
    );
    temp.write(
        "app/tests/smoke.ql",
        r#"
use app.String.first_byte
use app.String.second_byte
use app.Int.doubled

fn main() -> Int {
    let text = "abcdefgh"
    if text.first_byte() != 97 {
        return 1
    }
    if text.second_byte() != 98 {
        return 2
    }
    return 0
}
"#,
    );

    CurrentPackageBuiltinExtendProject { temp, project_root }
}

/// A package's own `extend <builtin>` methods must be callable from its own
/// `tests/` module.
///
/// `ql test <package>` compiles the package's `tests/` module against its own
/// `lib.lib`, so the methods the library attaches to a builtin receiver type
/// stay in `lib.lib` and the test module's method lookup — which reads only the
/// `extend` blocks the module itself holds — sees no member at all. The library
/// does export `__ql_bridge_method_<module>_<builtin>_<method>` for every such
/// method, and the direct-dependency path renders an `extend` block forwarding
/// to that symbol; the package-under-test path has to render the same block for
/// its own library modules. Without it the call fails to build with
/// `unknown member`.
///
/// The fixture calls the methods as members here; the bare-name spelling (a free
/// function call, or the method passed as a value) is covered by
/// `test_package_passes_a_current_package_builtin_extend_method_as_a_value`,
/// which the bridge now also forwards.
#[test]
fn test_package_sees_a_current_package_builtin_extend_method() {
    let context = "`ql test` current package builtin extend methods";
    if !toolchain_available(context) {
        return;
    }

    let fixture = write_current_package_builtin_extend_project(
        "ql-project-test-current-package-builtin-extend",
    );
    let workspace_root = workspace_root();
    let mut command = ql_command(&workspace_root);
    command.current_dir(fixture.temp.path());
    command.args(["test"]).arg(&fixture.project_root);
    let output = run_command_capture(&mut command, context);
    let (stdout, stderr) = expect_success(
        "project-test-current-package-builtin-extend",
        "package test calling the package's own `extend String` method",
        &output,
    )
    .expect("the test module should reach the package's own builtin `extend` methods");
    assert!(
        stderr.is_empty(),
        "expected silent stderr, got stderr={stderr:?}"
    );
    expect_stdout_contains_all(
        "project-test-current-package-builtin-extend",
        &stdout.replace('\\', "/"),
        &[
            "test tests/smoke.ql ... ok",
            "test result: ok. 1 passed; 0 failed",
        ],
    )
    .expect("the current package builtin extend method smoke test should pass");
}

/// A second builtin receiver type keeps working, and its `extend` block is not
/// mixed up with the first one's.
///
/// The bridge groups forwarders by the `extend` block they came from, so
/// `extend Int { pub fn doubled }` has to reach the test module as its own
/// `extend Int` block; a forwarder rendered against the wrong receiver type
/// would report `unknown member` instead of answering 42.
#[test]
fn test_package_sees_a_current_package_builtin_extend_method_on_a_second_builtin_type() {
    let context = "`ql test` current package builtin extend methods on a second type";
    if !toolchain_available(context) {
        return;
    }

    let fixture = write_current_package_builtin_extend_project(
        "ql-project-test-current-package-builtin-extend-second",
    );
    fixture.temp.write(
        "app/tests/smoke.ql",
        r#"
use app.Int.doubled

fn main() -> Int {
    let value = 21
    if value.doubled() != 42 {
        return 1
    }
    return 0
}
"#,
    );
    let workspace_root = workspace_root();
    let mut command = ql_command(&workspace_root);
    command.current_dir(fixture.temp.path());
    command.args(["test"]).arg(&fixture.project_root);
    let output = run_command_capture(&mut command, context);
    let (stdout, stderr) = expect_success(
        "project-test-current-package-builtin-extend-second",
        "package test calling the package's own `extend Int` method",
        &output,
    )
    .expect("the test module should reach the package's own `extend Int` method");
    assert!(
        stderr.is_empty(),
        "expected silent stderr, got stderr={stderr:?}"
    );
    expect_stdout_contains_all(
        "project-test-current-package-builtin-extend-second",
        &stdout.replace('\\', "/"),
        &[
            "test tests/smoke.ql ... ok",
            "test result: ok. 1 passed; 0 failed",
        ],
    )
    .expect("the second builtin receiver type's extend method smoke test should pass");
}

/// A builtin `extend` method the test module does not import stays out of its
/// namespace.
///
/// A builtin receiver type is shared by every package, so forwarding every
/// method unconditionally would put the package's methods into every test
/// module's global method lookup. The dependency path filters by what the
/// consumer imports; the package-under-test path has to filter the same way.
#[test]
fn test_package_does_not_see_an_unimported_current_package_builtin_extend_method() {
    let context = "`ql test` unimported current package builtin extend method";
    if !toolchain_available(context) {
        return;
    }

    let fixture = write_current_package_builtin_extend_project(
        "ql-project-test-current-package-builtin-extend-unimported",
    );
    fixture.temp.write(
        "app/tests/smoke.ql",
        r#"
fn main() -> Int {
    let text = "abcdefgh"
    return text.first_byte()
}
"#,
    );
    let workspace_root = workspace_root();
    let mut command = ql_command(&workspace_root);
    command.current_dir(fixture.temp.path());
    command.args(["test"]).arg(&fixture.project_root);
    let output = run_command_capture(&mut command, context);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "an unimported builtin `extend` method should not resolve, got stdout={:?}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(
        stderr.contains("unknown member `first_byte` on type `String`"),
        "expected an unknown-member diagnostic for the unimported method, got stderr={stderr:?}"
    );
}

/// A package's own `extend <builtin>` method is usable as a **value** from its
/// own `tests/` module, not only as a member.
///
/// This is the package-under-test half of the same bridge gap: the LLVM backend
/// lowers a bare name only when the module declares an item of that name, so the
/// package-under-test collection has to render the same free forwarder the
/// direct-dependency path renders. Passing `first_byte` to `apply` exercises
/// `Constant::Import` for the method's import path rather than a member call.
#[test]
fn test_package_passes_a_current_package_builtin_extend_method_as_a_value() {
    let context = "`ql test` current package builtin extend method as a value";
    if !toolchain_available(context) {
        return;
    }

    let fixture = write_current_package_builtin_extend_project(
        "ql-project-test-current-package-builtin-extend-value",
    );
    fixture.temp.write(
        "app/tests/smoke.ql",
        r#"
use app.String.first_byte

fn apply(transform: (String) -> Int, text: String) -> Int {
    return transform(text)
}

fn main() -> Int {
    if apply(first_byte, "abcdefgh") != 97 {
        return 1
    }
    return 0
}
"#,
    );
    let workspace_root = workspace_root();
    let mut command = ql_command(&workspace_root);
    command.current_dir(fixture.temp.path());
    command.args(["test"]).arg(&fixture.project_root);
    let output = run_command_capture(&mut command, context);
    let (stdout, stderr) = expect_success(
        "project-test-current-package-builtin-extend-value",
        "package test passing the package's own `extend String` method as a value",
        &output,
    )
    .expect("the test module should be able to pass its own builtin `extend` method as a value");
    assert!(
        stderr.is_empty(),
        "expected silent stderr, got stderr={stderr:?}"
    );
    expect_stdout_contains_all(
        "project-test-current-package-builtin-extend-value",
        &stdout.replace('\\', "/"),
        &[
            "test tests/smoke.ql ... ok",
            "test result: ok. 1 passed; 0 failed",
        ],
    )
    .expect("the current package builtin extend method value smoke test should pass");
}
