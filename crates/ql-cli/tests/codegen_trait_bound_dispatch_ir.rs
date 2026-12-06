//! Bound trait method calls (M2-S1) in the LLVM IR backend: a call written
//! through a generic bound must lower to the concrete impl/extend method of the
//! instantiated receiver type, without a vtable or an indirect call.
//!
//! These cases turn the CLI textual specialization path off
//! (`QLANG_LEGACY_LOCAL_GENERIC_SPECIALIZATION=off`) so the golden files pin
//! the backend's own monomorphization: each generic body appears once per
//! instantiation (`__inst_User` / `__inst_Pair`) and every bound call becomes a
//! direct `call` of a concrete method.

mod support;

use support::codegen::{PassCase, run_pass_case_with_env};
use support::workspace_root;

const LEGACY_SPECIALIZATION_OFF: &[(&str, &str)] =
    &[("QLANG_LEGACY_LOCAL_GENERIC_SPECIALIZATION", "off")];

/// Bound calls in every bound position (inline bound, `where` bound,
/// multi-bound, forwarded through another generic function) lower to the
/// concrete impl method of the instantiated type.
#[test]
fn bound_method_calls_dispatch_to_concrete_impl_methods() {
    run_trait_dispatch_case(
        "trait_bound_static_dispatch_llvm_ir",
        "fixtures/codegen/pass/trait_bound_static_dispatch.ql",
        "tests/codegen/pass/trait_bound_static_dispatch.ll",
        "trait bound static dispatch",
    );
}

/// Trait default methods reached through a bound resolve by method name and
/// instantiated receiver type to the CLI forwarder copy (`extend Type`), and
/// the copy's own calls are walked into the reachable set (RFC §5.6).
#[test]
fn bound_default_method_calls_dispatch_to_forwarder_copies() {
    run_trait_dispatch_case(
        "trait_bound_default_dispatch_llvm_ir",
        "fixtures/codegen/pass/trait_bound_default_dispatch.ql",
        "tests/codegen/pass/trait_bound_default_dispatch.ll",
        "trait bound default dispatch",
    );
}

fn run_trait_dispatch_case(
    name: &'static str,
    source_relative: &'static str,
    expected_relative: &'static str,
    context: &'static str,
) {
    let workspace_root = workspace_root();
    let case = PassCase {
        name,
        source_relative,
        emit: "llvm-ir",
        expected_relative,
        mock_compiler: false,
        mock_archiver: false,
        archiver_style: None,
        header_surface: None,
        expected_header_relative: None,
    };
    if let Err(message) = run_pass_case_with_env(&workspace_root, &case, LEGACY_SPECIALIZATION_OFF)
    {
        panic!("{context} LLVM IR regression:\n\n{message}");
    }
}
