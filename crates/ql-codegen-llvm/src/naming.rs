//! Opcode choice, backend value compatibility, symbol naming, and ordering helpers.

use ql_ast::BinaryOp;
use ql_diagnostics::{Diagnostic, Label};
use ql_hir::{self as hir};
use ql_hir::{FunctionRef, ItemId, ItemKind};
use ql_mir::{self as mir};
use ql_mir::{BodyOwner, LocalOrigin};
use ql_resolve::{BuiltinType, ResolutionMap};
use ql_span::Span;
use ql_typeck::{Ty, TyArrayLen, lower_type};
use std::collections::BTreeMap;
use std::env::consts::{ARCH, OS};

pub(crate) fn for_iterable_slot_name(block_id: mir::BasicBlockId) -> String {
    format!("%for_iterable_bb{}", block_id.index())
}

pub(crate) fn bool_match_dispatch_block_name(
    block_id: mir::BasicBlockId,
    arm_index: usize,
) -> String {
    format!("bb{}_match_dispatch{arm_index}", block_id.index())
}

pub(crate) fn bool_match_guard_block_name(block_id: mir::BasicBlockId, arm_index: usize) -> String {
    format!("bb{}_match_guard{arm_index}", block_id.index())
}

pub(crate) fn integer_match_dispatch_block_name(
    block_id: mir::BasicBlockId,
    arm_index: usize,
) -> String {
    format!("bb{}_match_dispatch{arm_index}", block_id.index())
}

pub(crate) fn integer_match_guard_block_name(
    block_id: mir::BasicBlockId,
    arm_index: usize,
) -> String {
    format!("bb{}_match_guard{arm_index}", block_id.index())
}

/// The block that stores the payload a `?` unwrapped before the success or error
/// edge continues to its MIR target.
pub(crate) fn question_payload_block_name(block_id: mir::BasicBlockId, edge: &str) -> String {
    format!("bb{}_question_{edge}", block_id.index())
}

pub(crate) fn for_await_setup_block_name(block_id: mir::BasicBlockId) -> String {
    format!("bb{}_for_await_setup", block_id.index())
}

pub(crate) fn for_await_tuple_check_block_name(
    block_id: mir::BasicBlockId,
    index: usize,
) -> String {
    format!("bb{}_for_await_tuple_check_{}", block_id.index(), index)
}

pub(crate) fn for_await_tuple_item_block_name(block_id: mir::BasicBlockId, index: usize) -> String {
    format!("bb{}_for_await_tuple_item_{}", block_id.index(), index)
}

pub(crate) fn arithmetic_opcode(op: BinaryOp, ty: &Ty) -> &'static str {
    match (op, is_float_ty(ty), integer_signedness(ty)) {
        (BinaryOp::Add, true, _) => "fadd",
        (BinaryOp::Sub, true, _) => "fsub",
        (BinaryOp::Mul, true, _) => "fmul",
        (BinaryOp::Div, true, _) => "fdiv",
        (BinaryOp::Rem, true, _) => "frem",
        (BinaryOp::Add, false, _) => "add",
        (BinaryOp::Sub, false, _) => "sub",
        (BinaryOp::Mul, false, _) => "mul",
        (BinaryOp::Div, false, Some(Signedness::Signed)) => "sdiv",
        (BinaryOp::Div, false, Some(Signedness::Unsigned)) => "udiv",
        (BinaryOp::Rem, false, Some(Signedness::Signed)) => "srem",
        (BinaryOp::Rem, false, Some(Signedness::Unsigned)) => "urem",
        _ => unreachable!("validated arithmetic should only use supported numeric types"),
    }
}

pub(crate) fn bitwise_opcode(op: BinaryOp, ty: &Ty) -> &'static str {
    match (op, integer_signedness(ty)) {
        (BinaryOp::BitAnd, Some(_)) => "and",
        (BinaryOp::BitOr, Some(_)) => "or",
        (BinaryOp::BitXor, Some(_)) => "xor",
        (BinaryOp::Shl, Some(_)) => "shl",
        (BinaryOp::Shr, Some(Signedness::Signed)) => "ashr",
        (BinaryOp::Shr, Some(Signedness::Unsigned)) => "lshr",
        _ => unreachable!("validated bitwise operations should only use integer types"),
    }
}

pub(crate) fn compare_opcode(op: BinaryOp, ty: &Ty) -> &'static str {
    if is_pointer_ty(ty) {
        return match op {
            BinaryOp::EqEq => "icmp eq",
            BinaryOp::BangEq => "icmp ne",
            BinaryOp::Gt => "icmp ugt",
            BinaryOp::GtEq => "icmp uge",
            BinaryOp::Lt => "icmp ult",
            BinaryOp::LtEq => "icmp ule",
            _ => unreachable!("validated pointer compares should only use comparison operators"),
        };
    }
    if is_float_ty(ty) {
        match op {
            BinaryOp::EqEq => "fcmp oeq",
            BinaryOp::BangEq => "fcmp one",
            BinaryOp::Gt => "fcmp ogt",
            BinaryOp::GtEq => "fcmp oge",
            BinaryOp::Lt => "fcmp olt",
            BinaryOp::LtEq => "fcmp ole",
            _ => unreachable!("validated compares should only use comparison operators"),
        }
    } else {
        match (op, integer_signedness(ty)) {
            (BinaryOp::EqEq, _) => "icmp eq",
            (BinaryOp::BangEq, _) => "icmp ne",
            (BinaryOp::Gt, Some(Signedness::Signed)) => "icmp sgt",
            (BinaryOp::GtEq, Some(Signedness::Signed)) => "icmp sge",
            (BinaryOp::Lt, Some(Signedness::Signed)) => "icmp slt",
            (BinaryOp::LtEq, Some(Signedness::Signed)) => "icmp sle",
            (BinaryOp::Gt, Some(Signedness::Unsigned)) => "icmp ugt",
            (BinaryOp::GtEq, Some(Signedness::Unsigned)) => "icmp uge",
            (BinaryOp::Lt, Some(Signedness::Unsigned)) => "icmp ult",
            (BinaryOp::LtEq, Some(Signedness::Unsigned)) => "icmp ule",
            _ => unreachable!("validated compares should only use supported numeric or bool types"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Signedness {
    Signed,
    Unsigned,
}

fn integer_signedness(ty: &Ty) -> Option<Signedness> {
    match ty {
        Ty::Builtin(
            BuiltinType::Int
            | BuiltinType::I8
            | BuiltinType::I16
            | BuiltinType::I32
            | BuiltinType::I64
            | BuiltinType::ISize,
        ) => Some(Signedness::Signed),
        Ty::Builtin(
            BuiltinType::UInt
            | BuiltinType::U8
            | BuiltinType::U16
            | BuiltinType::U32
            | BuiltinType::U64
            | BuiltinType::USize,
        )
        | Ty::Builtin(BuiltinType::Bool) => Some(Signedness::Unsigned),
        _ => None,
    }
}

const MAX_TRANSPARENT_BACKEND_ALIAS_DEPTH: usize = 32;

pub(crate) fn backend_value_compatible(
    module: &hir::Module,
    resolution: &ResolutionMap,
    expected: &Ty,
    actual: &Ty,
) -> bool {
    backend_value_compatible_inner(module, resolution, expected, actual, 0)
}

fn backend_value_compatible_inner(
    module: &hir::Module,
    resolution: &ResolutionMap,
    expected: &Ty,
    actual: &Ty,
    depth: usize,
) -> bool {
    if expected.compatible_with(actual) {
        return true;
    }
    if depth >= MAX_TRANSPARENT_BACKEND_ALIAS_DEPTH {
        return false;
    }

    if let Some(expected_target) =
        transparent_backend_value_alias_target(module, resolution, expected)
        && backend_value_compatible_inner(module, resolution, &expected_target, actual, depth + 1)
    {
        return true;
    }
    if let Some(actual_target) = transparent_backend_value_alias_target(module, resolution, actual)
        && backend_value_compatible_inner(module, resolution, expected, &actual_target, depth + 1)
    {
        return true;
    }

    match (expected, actual) {
        (
            Ty::Array {
                element: expected_element,
                len: expected_len,
            },
            Ty::Array {
                element: actual_element,
                len: actual_len,
            },
        ) => {
            expected_len == actual_len
                && backend_value_compatible_inner(
                    module,
                    resolution,
                    expected_element,
                    actual_element,
                    depth + 1,
                )
        }
        (
            Ty::Item {
                item_id: expected_item,
                args: expected_args,
                ..
            },
            Ty::Item {
                item_id: actual_item,
                args: actual_args,
                ..
            },
        ) => {
            expected_item == actual_item
                && expected_args.len() == actual_args.len()
                && expected_args
                    .iter()
                    .zip(actual_args)
                    .all(|(expected, actual)| {
                        backend_value_compatible_inner(
                            module,
                            resolution,
                            expected,
                            actual,
                            depth + 1,
                        )
                    })
        }
        (
            Ty::Import {
                path: expected_path,
                args: expected_args,
            },
            Ty::Import {
                path: actual_path,
                args: actual_args,
            },
        )
        | (
            Ty::Named {
                path: expected_path,
                args: expected_args,
            },
            Ty::Named {
                path: actual_path,
                args: actual_args,
            },
        ) => {
            expected_path == actual_path
                && expected_args.len() == actual_args.len()
                && expected_args
                    .iter()
                    .zip(actual_args)
                    .all(|(expected, actual)| {
                        backend_value_compatible_inner(
                            module,
                            resolution,
                            expected,
                            actual,
                            depth + 1,
                        )
                    })
        }
        (
            Ty::Pointer {
                is_const: expected_const,
                inner: expected_inner,
            },
            Ty::Pointer {
                is_const: actual_const,
                inner: actual_inner,
            },
        ) => {
            expected_const == actual_const
                && backend_value_compatible_inner(
                    module,
                    resolution,
                    expected_inner,
                    actual_inner,
                    depth + 1,
                )
        }
        (Ty::Tuple(expected_items), Ty::Tuple(actual_items)) => {
            expected_items.len() == actual_items.len()
                && expected_items
                    .iter()
                    .zip(actual_items)
                    .all(|(expected, actual)| {
                        backend_value_compatible_inner(
                            module,
                            resolution,
                            expected,
                            actual,
                            depth + 1,
                        )
                    })
        }
        (Ty::TaskHandle(expected), Ty::TaskHandle(actual)) => {
            backend_value_compatible_inner(module, resolution, expected, actual, depth + 1)
        }
        (
            Ty::Callable {
                params: expected_params,
                ret: expected_ret,
            },
            Ty::Callable {
                params: actual_params,
                ret: actual_ret,
            },
        ) => {
            expected_params.len() == actual_params.len()
                && expected_params
                    .iter()
                    .zip(actual_params)
                    .all(|(expected, actual)| {
                        backend_value_compatible_inner(
                            module,
                            resolution,
                            expected,
                            actual,
                            depth + 1,
                        )
                    })
                && backend_value_compatible_inner(
                    module,
                    resolution,
                    expected_ret,
                    actual_ret,
                    depth + 1,
                )
        }
        _ => false,
    }
}

/// Expand one step of a transparent `type` alias, the backend's counterpart of
/// `ql_typeck`'s `transparent_value_alias_target`.
///
/// A generic alias keeps its arguments substituted, so `type WrapOnce[T] = Wrap[T]`
/// written as `WrapOnce[Int]` expands to `Wrap[Int]` instead of to the
/// unsubstituted `Wrap[T]`. Opaque aliases stay nominal: their values never
/// equal the target type, so no backend dispatch may see through them.
///
/// `None` means "not a transparent alias with a matching argument list", which
/// leaves the caller looking at the alias spelling itself.
fn transparent_backend_value_alias_target(
    module: &hir::Module,
    resolution: &ResolutionMap,
    ty: &Ty,
) -> Option<Ty> {
    let Ty::Item { item_id, args, .. } = ty else {
        return None;
    };
    let ItemKind::TypeAlias(alias) = &module.item(*item_id).kind else {
        return None;
    };
    if alias.is_opaque || alias.generics.len() != args.len() {
        return None;
    }

    let target = lower_type(module, resolution, alias.ty);
    if args.is_empty() {
        return Some(target);
    }
    let substitutions: BTreeMap<String, Ty> = alias
        .generics
        .iter()
        .zip(args.iter())
        .map(|(generic, arg)| (generic.name.clone(), arg.clone()))
        .collect();
    Some(crate::layout::substitute_generic_names(
        &target,
        &substitutions,
    ))
}

pub(crate) fn transparent_backend_value_ty(
    module: &hir::Module,
    resolution: &ResolutionMap,
    ty: &Ty,
) -> Ty {
    transparent_backend_value_ty_inner(module, resolution, ty, 0)
}

fn transparent_backend_value_ty_inner(
    module: &hir::Module,
    resolution: &ResolutionMap,
    ty: &Ty,
    depth: usize,
) -> Ty {
    if depth >= MAX_TRANSPARENT_BACKEND_ALIAS_DEPTH {
        return ty.clone();
    }

    if let Some(target) = transparent_backend_value_alias_target(module, resolution, ty) {
        transparent_backend_value_ty_inner(module, resolution, &target, depth + 1)
    } else {
        ty.clone()
    }
}

pub(crate) fn backend_value_is_bool(
    module: &hir::Module,
    resolution: &ResolutionMap,
    ty: &Ty,
) -> bool {
    transparent_backend_value_ty(module, resolution, ty).is_bool()
}

pub(crate) fn is_float_ty(ty: &Ty) -> bool {
    matches!(ty, Ty::Builtin(BuiltinType::F32 | BuiltinType::F64))
}

pub(crate) fn is_integer_ty(ty: &Ty) -> bool {
    integer_signedness(ty).is_some()
}

pub(crate) fn integer_ty_is_signed(ty: &Ty) -> bool {
    matches!(integer_signedness(ty), Some(Signedness::Signed))
}

pub(crate) fn integer_llvm_bit_width(ty: &Ty) -> Option<u32> {
    match ty {
        Ty::Builtin(
            BuiltinType::Int
            | BuiltinType::UInt
            | BuiltinType::I64
            | BuiltinType::U64
            | BuiltinType::ISize
            | BuiltinType::USize,
        ) => Some(64),
        Ty::Builtin(BuiltinType::I32 | BuiltinType::U32) => Some(32),
        Ty::Builtin(BuiltinType::I16 | BuiltinType::U16) => Some(16),
        Ty::Builtin(BuiltinType::I8 | BuiltinType::U8) => Some(8),
        _ => None,
    }
}

/// Returns the LLVM literal for the smallest signed value of `width` bits.
///
/// The runtime division check needs it to detect the `INT_MIN / -1` overflow,
/// which is undefined for `idiv` and therefore traps in Qlang.
pub(crate) fn signed_integer_min_literal(width: u32) -> Option<&'static str> {
    match width {
        64 => Some("-9223372036854775808"),
        32 => Some("-2147483648"),
        16 => Some("-32768"),
        8 => Some("-128"),
        _ => None,
    }
}

/// Returns the LLVM conversion opcode for an integer cast, `None` when the two
/// types already share a width and the value can be reused as-is.
pub(crate) fn integer_cast_opcode(source: &Ty, target: &Ty) -> Option<Option<&'static str>> {
    let source_width = integer_llvm_bit_width(source)?;
    let target_width = integer_llvm_bit_width(target)?;
    if source_width == target_width {
        return Some(None);
    }
    if target_width < source_width {
        return Some(Some("trunc"));
    }
    let signedness = integer_signedness(source)?;
    Some(Some(match signedness {
        Signedness::Signed => "sext",
        Signedness::Unsigned => "zext",
    }))
}

pub(crate) fn is_numeric_ty(ty: &Ty) -> bool {
    integer_signedness(ty).is_some() || is_float_ty(ty)
}

pub(crate) fn is_comparable_ty(ty: &Ty) -> bool {
    is_numeric_ty(ty) || matches!(ty, Ty::Builtin(BuiltinType::Bool))
}

pub(crate) fn is_pointer_ty(ty: &Ty) -> bool {
    matches!(ty, Ty::Pointer { .. })
}

/// True when `eq`/`ne` on `ty` lowers to a single scalar compare instead of
/// the component-wise walk an aggregate needs.
pub(crate) fn is_scalar_equality_ty(ty: &Ty) -> bool {
    is_pointer_ty(ty) || is_comparable_ty(ty)
}

pub(crate) fn is_pointer_equality(op: BinaryOp) -> bool {
    matches!(op, BinaryOp::EqEq | BinaryOp::BangEq)
}

/// True when both operands are raw pointers that lower to the same LLVM `ptr`, so an
/// `==`/`!=` between them is representable even though the two `Ty::Pointer` values
/// differ: constness is not part of the lowered type, and the untyped `none` null
/// constant compares against a concrete pointee.
pub(crate) fn both_raw_pointers(left: &Ty, right: &Ty) -> bool {
    match (left, right) {
        (Ty::Pointer { inner: left, .. }, Ty::Pointer { inner: right, .. }) => {
            left.is_unknown()
                || right.is_unknown()
                || left.compatible_with(right)
                || right.compatible_with(left)
        }
        _ => false,
    }
}

pub(crate) fn is_void_ty(ty: &Ty) -> bool {
    // `Never` produces no value either: control leaves through the call instead of a result,
    // so every place that would hold its value is as slot-less as a `Void` one.
    matches!(
        ty,
        Ty::Builtin(BuiltinType::Void) | Ty::Builtin(BuiltinType::Never)
    )
}

pub(crate) fn void_ty() -> Ty {
    Ty::Builtin(BuiltinType::Void)
}

pub(crate) fn unsupported(span: Span, message: impl Into<String>) -> Diagnostic {
    Diagnostic::error(message).with_label(Label::new(span))
}

pub(crate) fn dedupe_diagnostics(diagnostics: Vec<Diagnostic>) -> Vec<Diagnostic> {
    let mut unique = Vec::with_capacity(diagnostics.len());
    for diagnostic in diagnostics {
        if !unique.contains(&diagnostic) {
            unique.push(diagnostic);
        }
    }
    unique
}

pub(crate) fn default_target_triple() -> &'static str {
    match (ARCH, OS) {
        ("x86_64", "windows") => "x86_64-pc-windows-msvc",
        ("x86_64", "linux") => "x86_64-pc-linux-gnu",
        ("aarch64", "macos") => "aarch64-apple-darwin",
        ("x86_64", "macos") => "x86_64-apple-darwin",
        ("aarch64", "linux") => "aarch64-unknown-linux-gnu",
        _ => "unknown-unknown-unknown",
    }
}

/// Symbol of one Qlang item inside `module_identity`.
///
/// The module identity is part of the symbol because two modules of one program
/// are separate translation units: their `ItemId`s both start at zero, so the
/// item index alone would make `drop` of `File` in one library and `drop` of
/// some unrelated type in a consumer link as one definition of `ql_6_drop`.
/// The identity is the emitting module's fully-qualified name (package name plus
/// source file stem, see `ql_driver::BuildOptions::module_identity`), which is
/// stable per source file and independent of the compilation order.
pub(crate) fn llvm_symbol_name(module_identity: &str, item_id: ItemId, name: &str) -> String {
    format!(
        "ql_{}_{}_{}",
        sanitize_symbol(module_identity),
        item_id.index(),
        sanitize_symbol(name)
    )
}

/// Symbol of one instantiation of a generic item: the plain symbol plus the
/// type arguments and array lengths the body was specialized at.
///
/// The type names, not the LLVM types, keep the symbol stable across backends and
/// readable in `ql mir`/`ql ownership` output; `Vec[Int]` and `Vec[Bool]` must
/// never share a symbol because their layouts differ. Array lengths are part of
/// the layout of a `[T; N]` parameter, so `f[Int, 3]` and `f[Int, 4]` must not
/// share one either.
pub(crate) fn instantiated_symbol_name(
    base: &str,
    impl_args: &[Ty],
    length_args: &[TyArrayLen],
) -> String {
    let mut name = base.to_owned();
    name.push_str("__inst");
    for arg in impl_args {
        name.push('_');
        name.push_str(&sanitize_symbol(&ty_symbol_component(arg)));
    }
    // 长度实参接在类型实参之后：`f[Int, 3]` 和 `f[Int, 4]` 必须落到不同的符号，
    // 否则两个不同布局的函数体会被链接成同一个定义。
    for len in length_args {
        name.push('_');
        name.push_str(&sanitize_symbol(&length_symbol_component(len)));
    }
    name
}

/// Readable spelling of an array length argument used inside a mangled symbol.
///
/// 加 `len` 前缀，避免长度 `3` 和某个类型实参的拼写撞在一起（`Int` vs `3`）。
pub(crate) fn length_symbol_component(len: &TyArrayLen) -> String {
    match len {
        TyArrayLen::Known(len) => format!("len{len}"),
        TyArrayLen::Generic(name) => format!("len{name}"),
    }
}

/// Readable spelling of a type argument used inside a mangled symbol.
pub(crate) fn ty_symbol_component(ty: &Ty) -> String {
    match ty {
        Ty::Builtin(builtin) => builtin_symbol_component(*builtin).to_owned(),
        Ty::Generic(name) => name.clone(),
        Ty::Array { element, len } => match len {
            ql_typeck::TyArrayLen::Known(len) => {
                format!("arr{len}_{}", ty_symbol_component(element))
            }
            ql_typeck::TyArrayLen::Generic(name) => {
                format!("arr{name}_{}", ty_symbol_component(element))
            }
        },
        Ty::Item { name, args, .. }
        | Ty::Import { path: name, args }
        | Ty::Named { path: name, args } => {
            let mut written = sanitize_symbol(name);
            for arg in args {
                written.push('_');
                written.push_str(&ty_symbol_component(arg));
            }
            written
        }
        Ty::Pointer { is_const, inner } => format!(
            "{}ptr_{}",
            if *is_const { "const" } else { "mut" },
            ty_symbol_component(inner)
        ),
        Ty::Tuple(items) => {
            let mut written = String::from("tuple");
            for item in items {
                written.push('_');
                written.push_str(&ty_symbol_component(item));
            }
            written
        }
        Ty::TaskHandle(output) => format!("task_{}", ty_symbol_component(output)),
        Ty::Callable { params, ret } => {
            let mut written = String::from("fn");
            for param in params {
                written.push('_');
                written.push_str(&ty_symbol_component(param));
            }
            written.push_str("_to_");
            written.push_str(&ty_symbol_component(ret));
            written
        }
        Ty::Unknown => "unknown".to_owned(),
    }
}

fn builtin_symbol_component(builtin: BuiltinType) -> &'static str {
    match builtin {
        BuiltinType::Bool => "Bool",
        BuiltinType::Int => "Int",
        BuiltinType::UInt => "UInt",
        BuiltinType::I8 => "I8",
        BuiltinType::I16 => "I16",
        BuiltinType::I32 => "I32",
        BuiltinType::I64 => "I64",
        BuiltinType::ISize => "ISize",
        BuiltinType::U8 => "U8",
        BuiltinType::U16 => "U16",
        BuiltinType::U32 => "U32",
        BuiltinType::U64 => "U64",
        BuiltinType::USize => "USize",
        BuiltinType::F32 => "F32",
        BuiltinType::F64 => "F64",
        BuiltinType::String => "String",
        BuiltinType::Char => "Char",
        BuiltinType::Bytes => "Bytes",
        BuiltinType::Void => "Void",
        BuiltinType::Never => "Never",
    }
}

pub(crate) fn library_function_refs(module: &hir::Module, item_id: ItemId) -> Vec<FunctionRef> {
    match &module.item(item_id).kind {
        ItemKind::Function(function) if function.body.is_some() && function.generics.is_empty() => {
            vec![FunctionRef::Item(item_id)]
        }
        // A trait default method has no symbol of its own: the CLI copies its
        // body into `extend` forwarders per concrete receiver (RFC
        // trait-mechanism.md §5.6), and a bound call is rewritten to that copy
        // before the emitter builds signatures. Rooting the trait method here
        // would ask the backend to lower a body whose receiver type is the
        // unsized `Self`, which it must reject. The copies are roots instead.
        ItemKind::Trait(_) => Vec::new(),
        ItemKind::Impl(impl_block) => impl_block
            .methods
            .iter()
            .enumerate()
            .filter(|(_, method)| method.body.is_some() && method.generics.is_empty())
            .map(|(index, _)| FunctionRef::ImplMethod {
                item: item_id,
                index,
            })
            .collect(),
        ItemKind::Extend(extend_block) => extend_block
            .methods
            .iter()
            .enumerate()
            .filter(|(_, method)| method.body.is_some() && method.generics.is_empty())
            .map(|(index, _)| FunctionRef::ExtendMethod {
                item: item_id,
                index,
            })
            .collect(),
        _ => Vec::new(),
    }
}

pub(crate) fn function_body_owner(function_ref: FunctionRef) -> BodyOwner {
    match function_ref {
        FunctionRef::Item(item) => BodyOwner::Item(item),
        FunctionRef::TraitMethod { item, index } => BodyOwner::TraitMethod { item, index },
        FunctionRef::ImplMethod { item, index } => BodyOwner::ImplMethod { item, index },
        FunctionRef::ExtendMethod { item, index } => BodyOwner::ExtendMethod { item, index },
        FunctionRef::ExternBlockMember { block, .. } => BodyOwner::Item(block),
    }
}

pub(crate) fn receiver_param_type(
    module: &hir::Module,
    resolution: &ResolutionMap,
    function_ref: FunctionRef,
) -> Option<Ty> {
    match function_ref {
        FunctionRef::ImplMethod { item, .. } => match &module.item(item).kind {
            ItemKind::Impl(impl_block) => Some(lower_type(module, resolution, impl_block.target)),
            _ => None,
        },
        FunctionRef::ExtendMethod { item, .. } => match &module.item(item).kind {
            ItemKind::Extend(extend_block) => {
                Some(lower_type(module, resolution, extend_block.target))
            }
            _ => None,
        },
        _ => None,
    }
}

pub(crate) fn lowered_param_index(local: &mir::LocalDecl) -> Option<usize> {
    match local.origin {
        LocalOrigin::Param { index } => Some(index),
        LocalOrigin::Receiver => Some(0),
        LocalOrigin::CapturedParam { .. }
        | LocalOrigin::ReturnSlot
        | LocalOrigin::Binding(_)
        | LocalOrigin::Temp { .. } => None,
    }
}

pub(crate) fn function_sort_key(function_ref: FunctionRef) -> (usize, usize, usize) {
    match function_ref {
        FunctionRef::Item(item_id) => (item_id.index(), 0, 0),
        FunctionRef::TraitMethod { item, index } => (item.index(), 1, index),
        FunctionRef::ImplMethod { item, index } => (item.index(), 2, index),
        FunctionRef::ExtendMethod { item, index } => (item.index(), 3, index),
        FunctionRef::ExternBlockMember { block, index } => (block.index(), 4, index),
    }
}

pub(crate) fn llvm_slot_name(body: &mir::MirBody, local_id: mir::LocalId) -> String {
    format!(
        "%l{}_{}",
        local_id.index(),
        sanitize_symbol(&body.local(local_id).name)
    )
}

/// Operand spelling of the address of `local_id`.
///
/// A `static` with storage is a place whose address is a module global, so it
/// spells as `@<symbol>`; every other local spells as its stack slot. Every
/// read and write of a place goes through this function, so a store through
/// one use is visible to the next.
pub(crate) fn llvm_place_name(
    module_identity: &str,
    body: &mir::MirBody,
    local_id: mir::LocalId,
) -> String {
    match body.local(local_id).kind {
        mir::LocalKind::Static { item } => format!(
            "@{}",
            llvm_symbol_name(module_identity, item, &body.local(local_id).name)
        ),
        mir::LocalKind::Return
        | mir::LocalKind::Param
        | mir::LocalKind::Binding
        | mir::LocalKind::Temp => llvm_slot_name(body, local_id),
    }
}

pub(crate) fn sanitize_symbol(raw: &str) -> String {
    let mut output = String::new();
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            output.push(ch);
        } else {
            output.push('_');
        }
    }

    if output.is_empty() {
        "unnamed".to_owned()
    } else {
        output
    }
}
