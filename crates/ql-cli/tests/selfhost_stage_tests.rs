//! Regression tests that pin the self-hosted frontend stage suite.
//!
//! `ql test selfhost/frontend` is the end-to-end acceptance for the four
//! frontend stages (tokens/span/ast/hir) running on the self-hosted sources. It
//! used to be a manual check: run the command, count the tests, and trust the
//! output. These tests freeze both the discovered target list and the green
//! result so a stage regression, a lost test file, or a discovery change fails
//! `cargo test` instead of being noticed by hand.
//!
//! The run test compiles QL sources through the real toolchain, so it is
//! environment sensitive: it skips (with an explicit message) when `ql-driver`
//! toolchain discovery finds no compiler, mirroring `project_test.rs`.

mod support;

use ql_driver::{ToolchainOptions, discover_toolchain};
use serde_json::Value as JsonValue;
use support::{expect_success, ql_command, run_command_capture, workspace_root};

/// The self-hosted frontend stage suite, sorted as `ql test` discovers it.
const SELFHOST_FRONTEND_TESTS: [&str; 12] = [
    "tests/ast_stage_test.ql",
    "tests/ast_test.ql",
    "tests/dump_format_test.ql",
    "tests/hir_lower_test.ql",
    "tests/hir_test.ql",
    "tests/lexer_test.ql",
    "tests/parser_test.ql",
    "tests/parser_type_test.ql",
    "tests/sha256_test.ql",
    "tests/smoke.ql",
    "tests/span_test.ql",
    "tests/token_test.ql",
];

fn toolchain_available(context: &str) -> bool {
    let Ok(_toolchain) = discover_toolchain(&ToolchainOptions::default()) else {
        eprintln!(
            "skipping {context}: no clang-style compiler found via ql-driver toolchain discovery"
        );
        return false;
    };
    true
}

fn normalize_output_text(text: &str) -> String {
    text.replace("\r\n", "\n")
}

fn parse_json_output(case_name: &str, stdout: &str) -> JsonValue {
    serde_json::from_str(&normalize_output_text(stdout))
        .unwrap_or_else(|error| panic!("[{case_name}] parse json stdout: {error}\n{stdout}"))
}

fn expected_targets() -> JsonValue {
    JsonValue::Array(
        SELFHOST_FRONTEND_TESTS
            .iter()
            .map(|path| {
                serde_json::json!({
                    "path": path,
                    "kind": "smoke",
                    "profile": "debug",
                })
            })
            .collect(),
    )
}

fn expected_report(list_only: bool, status: &str, passed: usize) -> JsonValue {
    serde_json::json!({
        "schema": "ql.test.v1",
        "path": "selfhost/frontend",
        "requested_profile": "debug",
        "profile_overridden": false,
        "package_name": JsonValue::Null,
        "filter": JsonValue::Null,
        "list_only": list_only,
        "status": status,
        "discovered_total": 12,
        "selected_total": 12,
        "targets": expected_targets(),
        "passed": passed,
        "failed": 0,
        "failures": [],
    })
}

#[test]
fn selfhost_frontend_lists_the_twelve_stage_tests() {
    let root = workspace_root();
    let mut command = ql_command(&root);
    command.args(["test", "--list", "--json", "selfhost/frontend"]);

    let output = run_command_capture(&mut command, "`ql test --list --json selfhost/frontend`");
    let (stdout, stderr) = expect_success(
        "selfhost-frontend-list",
        "selfhost frontend test listing",
        &output,
    )
    .unwrap_or_else(|error| panic!("{error}"));

    let actual = parse_json_output("selfhost-frontend-list", &stdout);
    let expected = expected_report(true, "listed", 0);
    assert_eq!(
        actual, expected,
        "`ql test --list --json selfhost/frontend` should keep discovery stable\nstderr:\n{stderr}"
    );
}

#[test]
fn selfhost_frontend_stage_suite_is_green() {
    if !toolchain_available("`ql test selfhost/frontend`") {
        return;
    }

    let root = workspace_root();
    let mut command = ql_command(&root);
    command.args(["test", "--json", "selfhost/frontend"]);

    let output = run_command_capture(&mut command, "`ql test --json selfhost/frontend`");
    let (stdout, stderr) = expect_success(
        "selfhost-frontend-run",
        "selfhost frontend stage suite",
        &output,
    )
    .unwrap_or_else(|error| panic!("{error}"));

    let actual = parse_json_output("selfhost-frontend-run", &stdout);
    let expected = expected_report(false, "ok", 12);
    assert_eq!(
        actual, expected,
        "`ql test selfhost/frontend` should run all 12 stage tests green\nstderr:\n{stderr}"
    );

    // Keep the target list honest even if the report schema ever changes shape:
    // every discovered target path must match one of the frozen stage tests.
    let targets = actual["targets"]
        .as_array()
        .unwrap_or_else(|| panic!("report targets should be an array: {actual}"));
    assert_eq!(targets.len(), SELFHOST_FRONTEND_TESTS.len());
    for target in targets {
        let path = target["path"]
            .as_str()
            .unwrap_or_else(|| panic!("target path should be a string: {target}"));
        assert!(
            SELFHOST_FRONTEND_TESTS.contains(&path),
            "unexpected selfhost frontend test target `{path}`",
        );
    }
}
