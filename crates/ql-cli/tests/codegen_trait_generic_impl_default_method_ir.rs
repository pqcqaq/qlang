//! Trait default methods of generic `impl` blocks (M2-S2) in the LLVM IR
//! backend: `impl[T] Named for Pair[T]` gets its default methods forwarded onto
//! a generic `extend [T] Pair[T]` block, which monomorphises once per receiver
//! instantiation, and both a direct call and a bound call land on that
//! instantiation's copy as a plain `call` - no vtable, no indirect call.
//!
//! The case turns the CLI textual specialization path off
//! (`QLANG_LEGACY_LOCAL_GENERIC_SPECIALIZATION=off`) so the golden file pins
//! the backend's own monomorphization: the forwarder copy appears once per
//! instantiation (`__inst_Int` / `__inst_Bool`) and `label` calls `name`
//! directly inside each copy.

mod support;

use support::codegen::{PassCase, run_pass_case_with_env};
use support::workspace_root;

const LEGACY_SPECIALIZATION_OFF: &[(&str, &str)] =
    &[("QLANG_LEGACY_LOCAL_GENERIC_SPECIALIZATION", "off")];

/// A generic `impl` block's un-restated default method is reachable through
/// both a concrete receiver and a generic bound, per instantiation.
#[test]
fn generic_impl_default_methods_dispatch_to_per_instantiation_copies() {
    let workspace_root = workspace_root();
    let case = PassCase {
        name: "trait_generic_impl_default_method_llvm_ir",
        source_relative: "fixtures/codegen/pass/trait_generic_impl_default_method.ql",
        emit: "llvm-ir",
        expected_relative: "tests/codegen/pass/trait_generic_impl_default_method.ll",
        mock_compiler: false,
        mock_archiver: false,
        archiver_style: None,
        header_surface: None,
        expected_header_relative: None,
    };
    if let Err(message) = run_pass_case_with_env(&workspace_root, &case, LEGACY_SPECIALIZATION_OFF)
    {
        panic!("trait generic impl default method LLVM IR regression:\n\n{message}");
    }
}
