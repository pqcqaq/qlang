mod support;

use support::{
    TempDir, expect_exit_code, expect_stderr_contains, ql_command, run_command_capture,
    workspace_root,
};

/// Writes a workspace holding only the dependency package, and returns it with the
/// path callers hand to `ql project emit-interface`.
fn write_dependency(prefix: &str, sources: &[(&str, &str)]) -> (TempDir, std::path::PathBuf) {
    let temp = TempDir::new(prefix);
    let dependency_root = temp.path().join("dep");
    std::fs::create_dir_all(dependency_root.join("src"))
        .expect("create dependency source tree for interface visibility test");
    temp.write(
        "dep/qlang.toml",
        r#"
[package]
name = "dep"
"#,
    );
    for (relative, contents) in sources {
        temp.write(&format!("dep/src/{relative}"), contents);
    }
    (temp, dependency_root)
}

fn emit_interface(workspace_root: &std::path::Path, temp: &TempDir) -> std::process::Output {
    let mut command = ql_command(workspace_root);
    command.current_dir(temp.path());
    command.args(["project", "emit-interface"]).arg("dep");
    run_command_capture(
        &mut command,
        "`ql project emit-interface` of a package whose public surface would leak a private type",
    )
}

fn expect_private_type_rejected(
    case_name: &str,
    dependency_source: &str,
    expected_subject: &str,
    expected_type: &str,
) {
    let workspace_root = workspace_root();
    let (temp, _dependency_root) = write_dependency(
        &format!("ql-project-interface-private-type-{case_name}"),
        &[("lib.ql", dependency_source)],
    );

    let output = emit_interface(&workspace_root, &temp);
    let (stdout, stderr) = expect_exit_code(
        case_name,
        "package path interface emission leaking a private type",
        &output,
        1,
    )
    .expect("a public surface mentioning a private type should be rejected");
    assert!(
        !stdout.contains("wrote interface"),
        "[{case_name}] expected no interface artifact to be written, got:\n{stdout}"
    );
    assert!(
        !temp.path().join("dep/dep.qi").exists(),
        "[{case_name}] expected no `.qi` file to be written, so no consumer can load a half-type"
    );

    for fragment in [
        format!("`{expected_type}` is private to package `dep`"),
        format!("cannot appear in the interface of {expected_subject}"),
        format!("`{expected_type}` is declared here"),
        "a package publishes only the types it declares `pub`".to_owned(),
    ] {
        expect_stderr_contains(
            case_name,
            "package path interface emission leaking a private type",
            &stderr,
            &fragment,
        )
        .expect("the private type, the item and the visibility should all be named");
    }
}

/// A type declared without `pub` stays usable inside its own package, but the
/// moment a public surface mentions it the package would publish a half-type: an
/// artifact naming a type no consumer can resolve. Rejecting it while the
/// artifact is produced is what turns that into a diagnostic naming the item, the
/// type and the visibility.
#[test]
fn emit_interface_rejects_a_public_surface_mentioning_a_private_type() {
    for (case_name, dependency_source, expected_subject, expected_type) in [
        (
            "return-type",
            "struct Guard {
    slot: Int,
}

pub fn make_guard() -> Guard {
    return Guard { slot: 1 }
}
",
            "public function `make_guard`",
            "Guard",
        ),
        (
            "parameter-type",
            "struct Guard {
    slot: Int,
}

pub fn consume_guard(guard: Guard) -> Int {
    return guard.slot
}
",
            "public function `consume_guard`",
            "Guard",
        ),
        (
            "field-type",
            "struct Inner {
    value: Int,
}

pub struct Outer {
    opaque inner: Inner,
}
",
            "public struct `Outer`",
            "Inner",
        ),
        (
            "tuple-return-type",
            "struct Guard {
    slot: Int,
}

pub fn split() -> (Guard, Int) {
    return (Guard { slot: 1 }, 2)
}
",
            "public function `split`",
            "Guard",
        ),
        (
            "enum-variant-type",
            "struct Inner {
    value: Int,
}

pub enum Shape {
    Wrapped(Inner),
    Unit,
}
",
            "public enum `Shape`",
            "Inner",
        ),
        (
            "trait-method-type",
            "struct Inner {
    value: Int,
}

pub trait Holder {
    fn held(self) -> Inner
}
",
            "method `held` of public trait `Holder`",
            "Inner",
        ),
        (
            "type-alias-target",
            "struct Inner {
    value: Int,
}

pub type Alias = Inner
",
            "public type alias `Alias`",
            "Inner",
        ),
        (
            "impl-method-type",
            "struct Inner {
    value: Int,
}

pub struct Wrapper {
    value: Int,
}

impl Wrapper {
    pub fn unwrap_inner(self) -> Inner {
        return Inner { value: self.value }
    }
}
",
            "public method `unwrap_inner`",
            "Inner",
        ),
        (
            "constant-type",
            "struct Inner {
    value: Int,
}

pub const SEED: Inner = Inner { value: 1 }
",
            "public constant `SEED`",
            "Inner",
        ),
    ] {
        expect_private_type_rejected(
            case_name,
            dependency_source,
            expected_subject,
            expected_type,
        );
    }
}

/// The declaring package can still use a private type freely: an internal
/// constructor, and a `pub` function that only mentions a `pub` type are fine.
#[test]
fn emit_interface_allows_a_private_type_used_only_inside_its_package() {
    let workspace_root = workspace_root();
    let (temp, _dependency_root) = write_dependency(
        "ql-project-interface-private-type-internal",
        &[(
            "lib.ql",
            "struct Guard {
    slot: Int,
}

fn build() -> Guard {
    return Guard { slot: 1 }
}

pub struct Handle {
    slot: Int,
}

pub fn make() -> Handle {
    let guard: Guard = build()
    return Handle { slot: guard.slot }
}
",
        )],
    );

    let output = emit_interface(&workspace_root, &temp);
    let (stdout, stderr) = expect_exit_code(
        "private-type-internal",
        "package path interface emission of a package using a private type internally",
        &output,
        0,
    )
    .expect("a private type used only inside its own package should stay allowed");
    assert!(
        stdout.contains("wrote interface"),
        "[private-type-internal] expected an interface artifact, got:\n{stdout}\nstderr:\n{stderr}"
    );
}

/// A destructor is published even when its type is not: the artifact has to
/// record that an exported value owns a destructor. A private type with only a
/// destructor publishes no callable surface, so it must stay allowed.
#[test]
fn emit_interface_allows_a_private_type_that_only_owns_a_destructor() {
    let workspace_root = workspace_root();
    let (temp, _dependency_root) = write_dependency(
        "ql-project-interface-private-type-destructor",
        &[(
            "lib.ql",
            "struct Guard {
    slot: Int,
}

impl Drop for Guard {
    fn drop(move self) -> Void {
    }
}

pub fn guard_slot() -> Int {
    let guard: Guard = Guard { slot: 1 }
    return guard.slot
}
",
        )],
    );

    let output = emit_interface(&workspace_root, &temp);
    let (stdout, stderr) = expect_exit_code(
        "private-type-destructor",
        "package path interface emission of a private type owning a destructor",
        &output,
        0,
    )
    .expect("a private type with only a destructor publishes no callable surface");
    assert!(
        stdout.contains("wrote interface"),
        "[private-type-destructor] expected an interface artifact, got:\n{stdout}\nstderr:\n{stderr}"
    );
}

/// The end the rule exists for: the consumer of such a package is told which
/// type is private and which item mentions it, instead of a backend error about
/// an aggregate whose struct type could not be resolved.
#[test]
fn consumer_is_told_which_type_is_private_instead_of_a_backend_error() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-interface-private-type-consumer");
    std::fs::create_dir_all(temp.path().join("dep/src")).expect("create dependency source tree");
    std::fs::create_dir_all(temp.path().join("app/src")).expect("create app source tree");
    temp.write(
        "dep/qlang.toml",
        r#"
[package]
name = "dep"
"#,
    );
    temp.write(
        "dep/src/lib.ql",
        "struct Guard {
    slot: Int,
}

pub fn make_guard() -> Guard {
    return Guard { slot: 1 }
}
",
    );
    temp.write(
        "app/qlang.toml",
        r#"
[package]
name = "app"

[dependencies]
dep = "../dep"
"#,
    );
    temp.write(
        "app/src/main.ql",
        "use dep.Guard as Guard

fn main() -> Int {
    let guard: Guard = Guard { slot: 1 }
    return guard.slot
}
",
    );

    // `ql check --sync-interfaces` prepares the dependency interface first, which
    // is exactly the step that has to report the private type; no linker runs, so
    // this needs no C toolchain.
    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command
        .args(["check", "--sync-interfaces"])
        .arg("app/qlang.toml");
    let output = run_command_capture(
        &mut command,
        "`ql check --sync-interfaces` of a consumer naming a private dependency type",
    );
    let (_stdout, stderr) = expect_exit_code(
        "consumer",
        "package path check of a consumer naming a dependency's private type",
        &output,
        1,
    )
    .expect("a consumer naming a private dependency type should fail");
    for fragment in [
        "struct `Guard` is private to package `dep`",
        "cannot appear in the interface of public function `make_guard`",
    ] {
        expect_stderr_contains(
            "consumer",
            "package path check of a consumer naming a dependency's private type",
            &stderr,
            fragment,
        )
        .expect("the consumer should be told which type is private and which item mentions it");
    }
    expect_stderr_contains(
        "consumer",
        "package path check of a consumer naming a dependency's private type",
        &stderr,
        "could not resolve the struct type",
    )
    .expect_err("the backend error must not be how the consumer learns about it");
}
