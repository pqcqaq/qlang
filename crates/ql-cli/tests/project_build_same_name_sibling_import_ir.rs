//! LLVM IR regression for a same-name import of a same-package sibling item.
//!
//! A package build unit that declares a wrapper with the same name as the
//! sibling function it imports used to lower the wrapper's call to itself: the
//! merged unit kept the sibling's function and the wrapper side by side under
//! the same name, and the backend resolves an import binding by the last path
//! segment, so `use app.helper.same_name as same_name_inner` matched the
//! wrapper and produced an infinite self-call.
//!
//! The merge now renames the colliding sibling item and rewrites the target's
//! import path to the renamed symbol. This test pins the resulting IR: the
//! wrapper must call the renamed sibling function and must not call itself.

mod support;

use support::{TempDir, expect_success, ql_command, run_command_capture, workspace_root};

const SIBLING_SYMBOL_FRAGMENT: &str = "___ql_sibling_app_helper_same_name(";

#[test]
fn build_lowers_a_same_name_sibling_import_to_the_renamed_sibling() {
    let root = workspace_root();
    let temp = TempDir::new("ql-project-build-same-name-sibling-ir");
    let project_root = temp.path().join("app");
    temp.write(
        "app/qlang.toml",
        r#"
[package]
name = "app"

[[bin]]
path = "src/main.ql"
"#,
    );
    temp.write(
        "app/src/helper.ql",
        r#"
package app.helper

pub fn same_name(a: Int) -> Int {
    return a + 1
}
"#,
    );
    temp.write(
        "app/src/main.ql",
        r#"
package app

use app.helper.same_name as same_name_inner

pub fn same_name(a: Int) -> Int {
    return same_name_inner(a)
}

fn main() -> Int {
    return same_name(41)
}
"#,
    );

    let mut command = ql_command(&root);
    command.args(["build", &project_root.to_string_lossy()]);
    let output = run_command_capture(
        &mut command,
        "`ql build` a package whose wrapper shares its sibling's name",
    );
    expect_success("same_name_sibling_import_ir", "build", &output).expect("build should succeed");

    let ir_path = project_root
        .join("target")
        .join("ql")
        .join("debug")
        .join("main.ll");
    let ir = std::fs::read_to_string(&ir_path)
        .unwrap_or_else(|_| panic!("read generated IR `{}`", ir_path.display()));

    let wrapper_definition = ir
        .split("\ndefine ")
        .find(|definition| {
            definition
                .split('@')
                .nth(1)
                .and_then(|symbol| symbol.split('(').next())
                .is_some_and(|symbol| {
                    symbol.ends_with("same_name") && !symbol.contains("__ql_sibling")
                })
        })
        .unwrap_or_else(|| panic!("wrapper definition should be in the generated IR:\n{ir}"));
    assert!(
        ir.contains(SIBLING_SYMBOL_FRAGMENT),
        "the renamed sibling definition should be in the generated IR:\n{ir}"
    );
    let body_start = wrapper_definition
        .find('{')
        .map(|offset| offset + 1)
        .expect("wrapper definition should have a body");
    let wrapper_body = &wrapper_definition[body_start..];
    let wrapper_definition = &wrapper_definition[..body_start];
    let wrapper_symbol = wrapper_definition
        .find('@')
        .map(|at| &wrapper_definition[at..])
        .expect("wrapper definition should name its symbol");
    let wrapper_symbol = &wrapper_symbol[..wrapper_symbol
        .find('(')
        .expect("wrapper symbol should be a call signature")];

    assert!(
        wrapper_body.contains(SIBLING_SYMBOL_FRAGMENT),
        "the wrapper should call the renamed sibling function:\n{wrapper_definition}{wrapper_body}"
    );
    assert!(
        !wrapper_body.contains(&format!("{wrapper_symbol}(")),
        "the wrapper must not call itself after the sibling rename:\n{wrapper_definition}{wrapper_body}"
    );
}
