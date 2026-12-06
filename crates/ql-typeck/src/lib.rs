//! Type checking and the type representation used by every later pass.
//!
//! [`analyze_module`] returns a [`TypeckResult`] holding diagnostics plus the type of
//! every expression, pattern, and local. [`Ty`] is the type itself.

mod checker;
mod drop_impl;
mod duplicates;
mod imported_methods;
mod trait_impls;
mod type_size;
mod types;
mod typing;

pub use checker::{
    FallibleEnum, FieldTarget, MemberTarget, MethodTarget, QuestionPlan, TypeckResult,
    analyze_module, analyze_module_with_imported_methods, check_module,
};
pub use drop_impl::{DropImpls, check_module as check_drop_module};
pub use imported_methods::{
    ImportedMemberSelection, ImportedMethod, ImportedMethodOrigin, ImportedMethodTable,
    ImportedType,
};
pub use ql_ast::ReceiverKind;
pub use types::{
    BlockTargetBindings, Ty, TyArrayLen, builtin_type, function_array_length_generics, lower_type,
    match_block_target, same_valueless_value, structurally_comparable, substitute_generic_lengths,
    target_generic_names,
};
