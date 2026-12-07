mod support;

use support::codegen::{PassCase, run_pass_case};
use support::workspace_root;

fn run_case(name: &str, fixture: &str, expected: &str) {
    let workspace_root = workspace_root();
    let case = PassCase {
        name,
        source_relative: fixture,
        emit: "llvm-ir",
        expected_relative: expected,
        mock_compiler: false,
        mock_archiver: false,
        archiver_style: None,
        header_surface: None,
        expected_header_relative: None,
    };

    if let Err(message) = run_pass_case(&workspace_root, &case) {
        panic!("partial move drop completeness IR regression:\n\n{message}");
    }
}

/// Moving one field out of a struct that has no destructor of its own leaves
/// the other fields to the scope exit: each owning field gets its own drop flag
/// and its own guarded destructor call, and moving `first` clears only `first`'s
/// flag.
#[test]
fn partial_move_drop_field_ir_matches() {
    run_case(
        "partial_move_drop_field_build",
        "fixtures/codegen/pass/partial_move_drop_field.ql",
        "tests/codegen/pass/partial_move_drop_field.ll",
    );
}

/// Moving one element out of a fixed-length array: every element is a tracked
/// leaf, so the moved element is cleared and the remaining element is still
/// destroyed at scope exit.
#[test]
fn partial_move_drop_array_element_ir_matches() {
    run_case(
        "partial_move_drop_array_element_build",
        "fixtures/codegen/pass/partial_move_drop_array_element.ql",
        "tests/codegen/pass/partial_move_drop_array_element.ll",
    );
}

/// Overwriting a field that was moved out: the store restores that leaf's flag
/// so the new value is destroyed exactly once, while the moved value stays
/// destroyed by its new owner.
#[test]
fn overwrite_after_move_ir_matches() {
    run_case(
        "overwrite_after_move_build",
        "fixtures/codegen/pass/overwrite_after_move.ql",
        "tests/codegen/pass/overwrite_after_move.ll",
    );
}

/// A nested owning field is tracked by its full field path, so moving
/// `o.inner.first` clears only that leaf and `o.inner.second` still runs.
#[test]
fn nested_field_ir_matches() {
    run_case(
        "nested_field_build",
        "fixtures/codegen/pass/nested_field.ql",
        "tests/codegen/pass/nested_field.ll",
    );
}

/// The owning leaves of a generic struct are computed from the type at the
/// instantiation, not the generic definition: `Box[Leaf]` tracks both fields,
/// and a leaf that is a type parameter is destroyed through its instantiated
/// type.
#[test]
fn generic_instantiation_ir_matches() {
    run_case(
        "generic_instantiation_build",
        "fixtures/codegen/pass/generic_instantiation.ql",
        "tests/codegen/pass/generic_instantiation.ll",
    );
}
