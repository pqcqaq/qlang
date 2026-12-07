//! P2a: closure values are affine now (`Ty::Callable` is 16 bytes and is
//! owned). These fixtures used to be valid under the old copyable-closure
//! semantics; they now exercise the borrow-checker diagnostics for moving or
//! aliasing a closure value.

mod support;

use support::{
    TempDir, expect_exit_code, expect_stderr_contains, ql_command, run_command_capture,
    workspace_root,
};

struct AffineRejectCase {
    name: &'static str,
    source_relative: &'static str,
    expected_stderr: &'static str,
}

#[test]
fn affine_closure_diagnostics_match() {
    let workspace_root = workspace_root();
    let output_dir = TempDir::new("affine_reject");
    let mut failures = Vec::new();

    for case in affine_reject_cases() {
        let output_path = output_dir.path().join(format!("{}.ll", case.name));
        let mut command = ql_command(&workspace_root);
        command
            .args([
                "build",
                case.source_relative,
                "--emit",
                "llvm-ir",
                "--output",
            ])
            .arg(&output_path);
        let output = run_command_capture(&mut command, format!("build {}", case.name));

        match expect_exit_code(case.name, "build", &output, 1) {
            Ok((_, stderr)) => {
                if let Err(message) =
                    expect_stderr_contains(case.name, "build", &stderr, case.expected_stderr)
                {
                    failures.push(message);
                }
            }
            Err(message) => failures.push(message),
        }
    }

    assert!(
        failures.is_empty(),
        "affine closure diagnostic regressions:\n\n{}",
        failures.join("\n\n")
    );
}

#[test]
fn inline_closure_use_after_move_diagnostics_match() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("affine_inline");

    let cases = [
        (
            "used_after_move_closure",
            "fn main() -> Int {\n    let f = (value: Int) => value + 1\n    let g = f\n    let first = g(1)\n    let second = f(2)\n    return first + second\n}\n",
            "local `f` was used after move",
        ),
        (
            "double_move_closure",
            "fn main() -> Int {\n    let f = (value: Int) => value + 1\n    let g = f\n    let h = f\n    return g(1) + h(2)\n}\n",
            "local `f` was used after move",
        ),
    ];

    let mut failures = Vec::new();
    for (name, source, expected_stderr) in cases {
        let source_path = temp.write(&format!("{name}.ql"), source);
        let output_path = temp.path().join(format!("{name}.ll"));
        let mut command = ql_command(&workspace_root);
        command
            .args(["build"])
            .arg(&source_path)
            .args(["--emit", "llvm-ir", "--output"])
            .arg(&output_path);
        let output = run_command_capture(&mut command, format!("build {name}"));

        match expect_exit_code(name, "build", &output, 1) {
            Ok((_, stderr)) => {
                if let Err(message) =
                    expect_stderr_contains(name, "build", &stderr, expected_stderr)
                {
                    failures.push(message);
                }
            }
            Err(message) => failures.push(message),
        }
    }

    assert!(
        failures.is_empty(),
        "inline affine closure diagnostic regressions:\n\n{}",
        failures.join("\n\n")
    );
}

fn affine_reject_cases() -> &'static [AffineRejectCase] {
    &[
        AffineRejectCase {
            name: "capturing_closure_c_fn_pointer_boundary_build",
            source_relative: "fixtures/codegen/affine_reject/capturing_closure_c_fn_pointer_boundary_build.ql",
            expected_stderr: "capturing closures can only be called directly inside the function that defines them",
        },
        AffineRejectCase {
            name: "capturing_closure_mutable_alias_reassign_call_build",
            source_relative: "fixtures/codegen/affine_reject/capturing_closure_mutable_alias_reassign_call_build.ql",
            expected_stderr: "local `capture` was used after move",
        },
        AffineRejectCase {
            name: "cleanup_block_different_target_mutable_capturing_closure_reassign_build",
            source_relative: "fixtures/codegen/affine_reject/cleanup_block_different_target_mutable_capturing_closure_reassign_build.ql",
            expected_stderr: "local `left_run` was used after move",
        },
        AffineRejectCase {
            name: "capturing_closure_same_target_control_flow_build",
            source_relative: "fixtures/codegen/affine_reject/capturing_closure_same_target_control_flow_build.ql",
            expected_stderr: "local `check_base` was used after move",
        },
        AffineRejectCase {
            name: "capturing_closure_ordinary_extended_call_roots_build",
            source_relative: "fixtures/codegen/affine_reject/capturing_closure_ordinary_extended_call_roots_build.ql",
            expected_stderr: "local `run` was used after move",
        },
        AffineRejectCase {
            name: "capturing_closure_ordinary_different_closure_call_roots_build",
            source_relative: "fixtures/codegen/affine_reject/capturing_closure_ordinary_different_closure_call_roots_build.ql",
            expected_stderr: "local `left` may have been moved on another control-flow path",
        },
        AffineRejectCase {
            name: "capturing_closure_ordinary_different_closure_binding_roots_build",
            source_relative: "fixtures/codegen/affine_reject/capturing_closure_ordinary_different_closure_binding_roots_build.ql",
            expected_stderr: "local `left` may have been moved on another control-flow path",
        },
        AffineRejectCase {
            name: "capturing_closure_ordinary_string_match_call_roots_build",
            source_relative: "fixtures/codegen/affine_reject/capturing_closure_ordinary_string_match_call_roots_build.ql",
            expected_stderr: "local `left` may have been moved on another control-flow path",
        },
        AffineRejectCase {
            name: "capturing_closure_ordinary_guarded_string_match_call_roots_build",
            source_relative: "fixtures/codegen/affine_reject/capturing_closure_ordinary_guarded_string_match_call_roots_build.ql",
            expected_stderr: "local `left` may have been moved on another control-flow path",
        },
        AffineRejectCase {
            name: "capturing_closure_match_guard_bound_control_flow_build",
            source_relative: "fixtures/codegen/affine_reject/capturing_closure_match_guard_bound_control_flow_build.ql",
            expected_stderr: "local `check` was used after move",
        },
        AffineRejectCase {
            name: "cleanup_assignment_valued_capturing_closure_build",
            source_relative: "fixtures/codegen/affine_reject/cleanup_assignment_valued_capturing_closure_build.ql",
            expected_stderr: "local `check` was used after move",
        },
        AffineRejectCase {
            name: "cleanup_control_flow_assignment_valued_capturing_closure_build",
            source_relative: "fixtures/codegen/affine_reject/cleanup_control_flow_assignment_valued_capturing_closure_build.ql",
            expected_stderr: "local `check` was used after move",
        },
        AffineRejectCase {
            name: "cleanup_if_shared_local_control_flow_capturing_closure_alias_chain_build",
            source_relative: "fixtures/codegen/affine_reject/cleanup_if_shared_local_control_flow_capturing_closure_alias_chain_build.ql",
            expected_stderr: "local `left_run` was used after move",
        },
        AffineRejectCase {
            name: "cleanup_match_shared_local_control_flow_capturing_closure_alias_chain_build",
            source_relative: "fixtures/codegen/affine_reject/cleanup_match_shared_local_control_flow_capturing_closure_alias_chain_build.ql",
            expected_stderr: "local `left_run` was used after move",
        },
        AffineRejectCase {
            name: "cleanup_guarded_match_shared_local_control_flow_capturing_closure_alias_chain_build",
            source_relative: "fixtures/codegen/affine_reject/cleanup_guarded_match_shared_local_control_flow_capturing_closure_alias_chain_build.ql",
            expected_stderr: "local `left_run` was used after move",
        },
        AffineRejectCase {
            name: "cleanup_block_assignment_valued_capturing_closure_build",
            source_relative: "fixtures/codegen/affine_reject/cleanup_block_assignment_valued_capturing_closure_build.ql",
            expected_stderr: "local `run` was used after move",
        },
        AffineRejectCase {
            name: "cleanup_block_control_flow_assignment_valued_capturing_closure_build",
            source_relative: "fixtures/codegen/affine_reject/cleanup_block_control_flow_assignment_valued_capturing_closure_build.ql",
            expected_stderr: "local `run` was used after move",
        },
    ]
}
