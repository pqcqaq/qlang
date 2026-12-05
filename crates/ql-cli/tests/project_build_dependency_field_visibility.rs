mod support;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::{
    TempDir, expect_exit_code, expect_stderr_contains, ql_command, run_command_capture,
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

/// A package's struct with a non-`pub` field is the RAII shape: the consumer
/// may hold a `Handle` but only the declaring package may build one, so a
/// handle can never come from anywhere but a constructor.
///
/// The two rejections are what makes that real: reading the field across the
/// package boundary, and writing the whole literal across the boundary (which
/// would otherwise construct a value that never came from a constructor).
#[test]
fn build_package_path_rejects_a_dependency_private_field() {
    if !toolchain_available("`ql build` dependency private field test") {
        return;
    }

    let workspace_root = workspace_root();

    for (case_name, consumer_body, expected_error) in [
        (
            "private-field-read",
            "fn main() -> Int {\n    let handle: Handle = make()\n    let raw: *mut U8 = handle.raw\n    return 0\n}\n",
            "field `raw` is private to the package that declares `Handle`",
        ),
        (
            "private-field-literal",
            "fn main() -> Int {\n    let handle: Handle = Handle { raw: none }\n    return 0\n}\n",
            "cannot construct `Handle` outside the package that declares it: field `raw` is private",
        ),
    ] {
        let temp = TempDir::new(&format!("ql-project-private-field-{case_name}"));
        let dependency_root = temp.path().join("privpkg");
        let project_root = temp.path().join("app");
        std::fs::create_dir_all(dependency_root.join("src"))
            .expect("create dependency source tree for private field test");
        std::fs::create_dir_all(project_root.join("src"))
            .expect("create app source tree for private field test");

        temp.write(
            "privpkg/qlang.toml",
            r#"
[package]
name = "privpkg"
"#,
        );
        temp.write(
            "privpkg/src/lib.ql",
            r#"
pub struct Handle {
    opaque raw: *mut U8,
}

pub fn make() -> Handle {
    return Handle { raw: none }
}

pub fn raw_of(handle: Handle) -> *mut U8 {
    return handle.raw
}
"#,
        );
        temp.write(
            "app/qlang.toml",
            r#"
[package]
name = "app"

[dependencies]
privpkg = "../privpkg"
"#,
        );
        temp.write(
            "app/src/main.ql",
            &format!("use privpkg.make as make\nuse privpkg.Handle as Handle\n\n{consumer_body}"),
        );

        let mut command = ql_command(&workspace_root);
        command.current_dir(temp.path());
        command.args(["build"]).arg(&project_root);
        let output = run_command_capture(&mut command, "`ql build` dependency private field");
        let (stdout, stderr) = expect_exit_code(
            case_name,
            "package path build reading a dependency's private field",
            &output,
            1,
        )
        .expect("a dependency's private field should be rejected across the package boundary");
        assert!(
            !stdout.contains("error:"),
            "[{case_name}] expected stdout to carry no diagnostics, got:\n{stdout}"
        );
        expect_stderr_contains(
            case_name,
            "package path build reading a dependency's private field",
            &stderr,
            expected_error,
        )
        .expect("the private field should be named in the diagnostic");
    }
}

/// The declaring package keeps its own field reachable, and a struct whose
/// fields are all `pub` stays constructible and readable from another package.
#[test]
fn build_package_path_allows_public_dependency_fields() {
    if !toolchain_available("`ql build` dependency public field test") {
        return;
    }

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-public-field");
    let dependency_root = temp.path().join("pubpkg");
    let project_root = temp.path().join("app");
    std::fs::create_dir_all(dependency_root.join("src"))
        .expect("create dependency source tree for public field test");
    std::fs::create_dir_all(project_root.join("src"))
        .expect("create app source tree for public field test");

    temp.write(
        "pubpkg/qlang.toml",
        r#"
[package]
name = "pubpkg"
"#,
    );
    temp.write(
        "pubpkg/src/lib.ql",
        r#"
pub struct Pair {
    left: Int,
    right: Int,
}

pub fn pair() -> Pair {
    return Pair { left: 1, right: 2 }
}
"#,
    );
    temp.write(
        "app/qlang.toml",
        r#"
[package]
name = "app"

[dependencies]
pubpkg = "../pubpkg"
"#,
    );
    temp.write(
        "app/src/main.ql",
        r#"
use pubpkg.pair as pair
use pubpkg.Pair as Pair

fn main() -> Int {
    let value: Pair = Pair { left: 3, right: 4 }
    let made: Pair = pair()
    return value.left + made.right
}
"#,
    );

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["build"]).arg(&project_root);
    let output = run_command_capture(&mut command, "`ql build` dependency public field");
    let (_stdout, stderr) = expect_exit_code(
        "project-public-field",
        "package path build constructing a dependency's all-public struct",
        &output,
        0,
    )
    .expect("an all-public struct should stay constructible from another package");
    assert!(
        stderr.is_empty(),
        "expected a silent build on stderr, got:\n{stderr}"
    );
}
