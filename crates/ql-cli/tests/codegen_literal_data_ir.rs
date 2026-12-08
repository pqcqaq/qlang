//! Locks the literal discipline of the LLVM IR backend: string literal bytes live
//! in read-only, deduplicated module globals and integer literals lower to
//! immediates instead of global memory.

mod support;

use std::path::Path;

use support::{
    TempDir, expect_empty_stderr, expect_success, ql_command, read_normalized_file,
    run_command_capture, workspace_root,
};

/// Builds one checked-in fixture to LLVM IR and returns the generated module text.
fn build_llvm_ir(workspace_root: &Path, source_relative: &str, case_name: &str) -> String {
    let temp = TempDir::new(case_name);
    let output_path = temp.path().join("module.ll");
    let mut command = ql_command(workspace_root);
    command.arg("build");
    command.arg(source_relative);
    command.arg("--emit");
    command.arg("llvm-ir");
    command.arg("--output");
    command.arg(&output_path);
    let output = run_command_capture(
        &mut command,
        format!("`ql build {source_relative} --emit llvm-ir`"),
    );
    let (_, stderr) = expect_success(case_name, "successful build", &output)
        .unwrap_or_else(|message| panic!("{message}"));
    expect_empty_stderr(case_name, "successful build", &stderr)
        .unwrap_or_else(|message| panic!("{message}"));
    read_normalized_file(&output_path, "generated LLVM IR")
}

fn module_globals(ir: &str) -> Vec<&str> {
    ir.lines()
        .filter(|line| line.starts_with('@'))
        .collect::<Vec<_>>()
}

#[test]
fn string_literal_globals_are_read_only_deduplicated_and_integer_literals_are_immediates() {
    let ir = build_llvm_ir(
        &workspace_root(),
        "fixtures/codegen/pass/aggregate_equality.ql",
        "string_literal_read_only_ir",
    );

    // "hello" is written twice in the source and must be defined exactly once,
    // as read-only data, with every use reading it through a gep.
    let globals = module_globals(&ir);
    assert_eq!(
        globals.len(),
        1,
        "expected a single module global for the literal data, found: {globals:?}"
    );
    assert_eq!(
        globals[0],
        r#"@ql_str_0 = private unnamed_addr constant [6 x i8] c"\68\65\6C\6C\6F\00""#
    );
    assert_eq!(
        ir.matches(r#"c"\68\65\6C\6C\6F\00""#).count(),
        1,
        "identical literal contents must be defined once, not once per use"
    );
    assert_eq!(
        ir.matches("getelementptr inbounds [6 x i8], ptr @ql_str_0, i32 0, i32 0")
            .count(),
        2
    );
    assert!(
        !ir.contains("alloca [6 x i8]"),
        "a string literal must never be copied into a writable stack buffer"
    );

    // Integer literals lower to LLVM immediates, never to global memory.
    assert!(ir.contains("insertvalue { ptr, i64 } %"));
    assert!(ir.contains("i64 5, 1"));
}

#[test]
fn string_literals_shared_across_const_static_and_match_patterns_are_read_only() {
    let ir = build_llvm_ir(
        &workspace_root(),
        "fixtures/codegen/pass/cleanup_string_match_build.ql",
        "string_literal_shared_ir",
    );

    // Each of the four literal contents is defined exactly once even though the
    // const, the static, the `let` binding and the match scrutinee/patterns all
    // reference them.
    for (text, encoded) in [
        ("alpha", r#"c"\61\6C\70\68\61\00""#),
        ("beta", r#"c"\62\65\74\61\00""#),
        ("gamma", r#"c"\67\61\6D\6D\61\00""#),
        ("delta", r#"c"\64\65\6C\74\61\00""#),
    ] {
        assert_eq!(
            ir.matches(encoded).count(),
            1,
            "literal `{text}` must be defined exactly once"
        );
    }
    assert_eq!(
        ir.matches("x i8] c\"").count(),
        4,
        "only the four literal byte arrays may be emitted"
    );

    // No writable global may carry literal bytes; the literal globals all live in
    // `private unnamed_addr constant`.
    for global in module_globals(&ir) {
        if global.contains("c\"") {
            assert!(
                global.contains(" private unnamed_addr constant "),
                "literal bytes must never land in writable data: {global}"
            );
        }
    }
    assert!(
        !ir.contains("alloca [6 x i8]"),
        "a string literal must never be copied into a writable stack buffer"
    );
}
