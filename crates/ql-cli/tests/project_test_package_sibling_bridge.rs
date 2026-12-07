mod support;

use std::path::{Path, PathBuf};

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::{
    TempDir, executable_output_path, expect_empty_stderr, expect_file_exists,
    expect_stdout_contains_all, expect_success, ql_command, run_command_capture, workspace_root,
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

/// Writes a two-package project: `app` (the package under test) and `dep`
/// (a path dependency of `app`). Returns the `app` project root.
fn write_app_project(temp: &TempDir, app_sources: &[(&str, &str)], dep_source: &str) -> PathBuf {
    temp.write(
        "dep/qlang.toml",
        r#"
[package]
name = "dep"
"#,
    );
    temp.write("dep/src/lib.ql", dep_source);
    temp.write(
        "app/qlang.toml",
        r#"
[package]
name = "app"

[dependencies]
dep = "../dep"
"#,
    );
    for (relative, source) in app_sources {
        temp.write(relative, source);
    }
    temp.path().join("app")
}

fn expect_package_test_passes(case_name: &str, project_root: &Path, test_relative: &str) {
    let workspace_root = workspace_root();
    let mut command = ql_command(&workspace_root);
    command.current_dir(project_root);
    command.args(["test"]).arg(project_root);
    let output = run_command_capture(&mut command, "`ql test` package sibling bridge case");
    let (stdout, stderr) = expect_success(
        case_name,
        "`ql test` package sibling bridge",
        &output,
    )
    .expect("package sibling bridge project should pass `ql test`");
    expect_empty_stderr(case_name, "`ql test` package sibling bridge", &stderr)
        .expect("package sibling bridge project should not print stderr");
    let test_label = format!("test {test_relative} ... ok");
    expect_stdout_contains_all(
        case_name,
        &stdout.replace('\\', "/"),
        &[test_label.as_str(), "test result: ok. 1 passed; 0 failed"],
    )
    .expect("package sibling bridge project should report one passing test");
    let executable = executable_output_path(
        &project_root.join("target/ql/debug/tests"),
        test_relative
            .trim_start_matches("tests/")
            .trim_end_matches(".ql"),
    );
    expect_file_exists(
        case_name,
        &executable,
        "package sibling bridge test executable",
        "`ql test` package sibling bridge",
    )
    .expect("package sibling bridge project should emit the test executable");
}

#[test]
fn test_package_test_bridge_mirrors_sibling_module_enum_declarations() {
    if !toolchain_available("`ql test` sibling module enum bridge test") {
        return;
    }
    let temp = TempDir::new("paq-sibling-enum");
    let project_root = write_app_project(
        &temp,
        &[
            (
                "app/src/lib.ql",
                r#"
package app

use app.token.TokenKind as TokenKind
use app.token.is_word as token_is_word
use app.token.word_kind as token_word_kind

pub fn word_kind() -> TokenKind {
    return token_word_kind()
}

pub fn is_word(kind: TokenKind) -> Bool {
    return token_is_word(kind)
}
"#,
            ),
            (
                "app/src/token.ql",
                r#"
package app.token

pub enum TokenKind {
    Word,
    Punctuation,
}

pub fn word_kind() -> TokenKind {
    return TokenKind.Word
}

pub fn is_word(kind: TokenKind) -> Bool {
    return kind == TokenKind.Word
}
"#,
            ),
            (
                "app/tests/token_test.ql",
                r#"
use app.TokenKind as TokenKind
use app.is_word as is_word
use app.word_kind as word_kind

fn main() -> Int {
    let kind: TokenKind = word_kind()
    if is_word(kind) {
        return 0
    }
    return 1
}
"#,
            ),
        ],
        "",
    );

    expect_package_test_passes(
        "sibling enum declaration bridge",
        &project_root,
        "tests/token_test.ql",
    );
}

#[test]
fn test_package_test_bridge_transfers_sibling_struct_field_type_requirements() {
    if !toolchain_available("`ql test` sibling struct field type requirement bridge test") {
        return;
    }
    let temp = TempDir::new("paq-sibling-field");
    let project_root = write_app_project(
        &temp,
        &[
            (
                "app/src/lib.ql",
                r#"
package app

use app.holder.Holder as Holder
use app.holder.holder_new as holder_new
use app.holder.holder_size as holder_size

pub fn build_holder() -> Holder {
    return holder_new()
}

pub fn holder_bytes(holder: Holder) -> Int {
    return holder_size(holder)
}
"#,
            ),
            (
                "app/src/holder.ql",
                r#"
package app.holder

use dep.Kind as Kind

pub struct Holder {
    pub kind: Kind,
    pub size: Int,
}

pub fn holder_new() -> Holder {
    return Holder {
        kind: Kind.Word,
        size: 1,
    }
}

pub fn holder_size(holder: Holder) -> Int {
    return holder.size
}
"#,
            ),
            (
                "app/tests/holder_test.ql",
                r#"
use app.Holder as Holder
use app.build_holder as build_holder
use app.holder_bytes as holder_bytes

fn main() -> Int {
    let holder: Holder = build_holder()
    return holder_bytes(holder) - 1
}
"#,
            ),
        ],
        r#"
package dep

pub enum Kind {
    Word,
    Punctuation,
}

pub fn word_kind() -> Kind {
    return Kind.Word
}
"#,
    );

    expect_package_test_passes(
        "sibling struct field type requirement bridge",
        &project_root,
        "tests/holder_test.ql",
    );
}

#[test]
fn test_package_test_bridge_mirrors_sibling_module_impl_methods() {
    if !toolchain_available("`ql test` sibling module impl bridge test") {
        return;
    }
    let temp = TempDir::new("paq-sibling-impl");
    let project_root = write_app_project(
        &temp,
        &[
            (
                "app/src/lib.ql",
                r#"
package app

use app.holder.Holder as Holder
use app.holder.holder_new as holder_new

pub fn build_holder() -> Holder {
    return holder_new()
}
"#,
            ),
            (
                "app/src/holder.ql",
                r#"
package app.holder

use dep.Kind as Kind

pub struct Holder {
    pub kind: Kind,
    pub size: Int,
}

impl Holder {
    pub fn count(self) -> Int {
        return self.size
    }
}

pub fn holder_new() -> Holder {
    return Holder {
        kind: Kind.Word,
        size: 1,
    }
}
"#,
            ),
            (
                "app/tests/holder_method_test.ql",
                r#"
use app.Holder as Holder
use app.build_holder as build_holder

fn main() -> Int {
    let holder: Holder = build_holder()
    return holder.count() - 1
}
"#,
            ),
        ],
        r#"
package dep

pub enum Kind {
    Word,
    Punctuation,
}
"#,
    );

    expect_package_test_passes(
        "sibling module impl method bridge",
        &project_root,
        "tests/holder_method_test.ql",
    );
}
