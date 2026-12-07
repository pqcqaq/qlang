//! Type checking and the type representation used by every later pass.
//!
//! [`analyze_module`] returns a [`TypeckResult`] holding diagnostics plus the type of
//! every expression, pattern, and local. [`Ty`] is the type itself.

mod checker;
mod drop_impl;
mod duplicates;
mod imported_methods;
/// 用户类型操作符协议（M4.2a）：`a + b` 何时等于 `a.op_add(b)`。
///
/// 作为门的公开面很小：协议表（`protocol_for`）、协议记录与签名问题类型。
/// 真正的解析在 `typing.rs`，诊断文本也由本模块构造（见模块文档）。
pub mod operator_protocol;
mod trait_impls;
mod type_size;
mod types;
mod typing;

pub use checker::{
    FallibleEnum, FieldTarget, MemberTarget, MethodTarget, QuestionPlan, TypeckResult,
    analyze_module, analyze_module_with_imported_methods, check_module,
};
pub use drop_impl::{DropImpls, MAX_PARTIAL_LEAVES, StaticPath, check_module as check_drop_module};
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
