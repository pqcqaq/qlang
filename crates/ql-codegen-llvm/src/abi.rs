//! LLVM type and ABI layout computation, with the string-literal helpers built on it.

use ql_diagnostics::{Diagnostic, Label};
use ql_hir::{self as hir};
use ql_hir::{ItemId, ItemKind};
use ql_mir::{self as mir};
use ql_resolve::{BuiltinType, ResolutionMap};
use ql_span::Span;
use ql_typeck::{Ty, lower_type};
use std::collections::{HashMap, HashSet};
use std::fmt::Write;

use crate::analysis::guard_literal_int_expr;
use crate::layout::{LoadableAbiLayout, ScalarAbiLayout};
use crate::naming::{is_void_ty, unsupported};
use crate::shapes::known_array_len;

#[cfg(test)]
use crate::layout::AsyncTaskResultLayout;

pub(crate) fn llvm_string_aggregate_ty() -> &'static str {
    "{ ptr, i64 }"
}

pub(crate) fn string_loadable_abi_layout() -> LoadableAbiLayout {
    LoadableAbiLayout { size: 16, align: 8 }
}

pub(crate) fn llvm_string_literal_bytes(value: &str) -> String {
    let mut escaped = String::new();
    for byte in value.as_bytes() {
        let _ = write!(escaped, "\\{byte:02X}");
    }
    escaped.push_str("\\00");
    escaped
}

pub(crate) fn lower_llvm_type(ty: &Ty, span: Span, context: &str) -> Result<String, Diagnostic> {
    match ty {
        Ty::Array { element, len } => {
            let element_llvm_ty = lower_llvm_type(element, span, context)?;
            let Some(len) = known_array_len(len) else {
                return Err(unsupported(
                    span,
                    format!(
                        "LLVM IR backend foundation requires concrete array length for {context} `{ty}`"
                    ),
                ));
            };
            Ok(format!("[{len} x {element_llvm_ty}]"))
        }
        Ty::Builtin(BuiltinType::String) => Ok(llvm_string_aggregate_ty().to_owned()),
        Ty::Builtin(BuiltinType::Bool) => Ok("i1".to_owned()),
        Ty::Builtin(BuiltinType::Void) => Ok("void".to_owned()),
        // `Never` carries no value either: a call that returns it transfers control away instead
        // of producing a result, so the declaration is reached only through an `unreachable`.
        Ty::Builtin(BuiltinType::Never) => Ok("void".to_owned()),
        Ty::Builtin(BuiltinType::Int) | Ty::Builtin(BuiltinType::I64) => Ok("i64".to_owned()),
        Ty::Builtin(BuiltinType::UInt) | Ty::Builtin(BuiltinType::U64) => Ok("i64".to_owned()),
        Ty::Builtin(BuiltinType::I32) | Ty::Builtin(BuiltinType::U32) => Ok("i32".to_owned()),
        Ty::Builtin(BuiltinType::I16) | Ty::Builtin(BuiltinType::U16) => Ok("i16".to_owned()),
        Ty::Builtin(BuiltinType::I8) | Ty::Builtin(BuiltinType::U8) => Ok("i8".to_owned()),
        Ty::Builtin(BuiltinType::ISize) | Ty::Builtin(BuiltinType::USize) => Ok("i64".to_owned()),
        Ty::Builtin(BuiltinType::F32) => Ok("float".to_owned()),
        Ty::Builtin(BuiltinType::F64) => Ok("double".to_owned()),
        Ty::Callable { .. } => Ok("ptr".to_owned()),
        Ty::TaskHandle(_) => Ok("ptr".to_owned()),
        Ty::Pointer { .. } => Ok("ptr".to_owned()),
        Ty::Tuple(items) => {
            if items.iter().any(is_void_ty) {
                return Err(Diagnostic::error(format!(
                    "LLVM IR backend foundation does not support {context} `{ty}` yet"
                ))
                .with_label(Label::new(span)));
            }

            let field_types = items
                .iter()
                .map(|item| lower_llvm_type(item, span, context))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(format!("{{ {} }}", field_types.join(", ")))
        }
        _ => Err(Diagnostic::error(format!(
            "LLVM IR backend foundation does not support {context} `{ty}` yet"
        ))
        .with_label(Label::new(span))),
    }
}

#[cfg(test)]
pub(crate) fn build_async_task_result_layout(
    ty: &Ty,
    span: Span,
) -> Result<AsyncTaskResultLayout, Diagnostic> {
    if is_void_ty(ty) {
        return Ok(AsyncTaskResultLayout::Void);
    }

    let llvm_ty = lower_llvm_type(ty, span, "async task result type")?;
    let layout = loadable_abi_layout(ty, span, "async task result type")?;

    Ok(AsyncTaskResultLayout::Loadable {
        llvm_ty,
        _size: layout.size,
        align: layout.align,
    })
}

#[cfg(test)]
fn loadable_abi_layout(
    ty: &Ty,
    span: Span,
    context: &str,
) -> Result<LoadableAbiLayout, Diagnostic> {
    match ty {
        Ty::Array { element, len } => {
            let element = loadable_abi_layout(element, span, context)?;
            let Some(len) = known_array_len(len) else {
                return Err(unsupported(
                    span,
                    format!(
                        "LLVM IR backend foundation requires concrete array length for {context} `{ty}`"
                    ),
                ));
            };
            Ok(LoadableAbiLayout {
                size: element.size * (len as u64),
                align: element.align,
            })
        }
        Ty::Builtin(BuiltinType::String) => Ok(string_loadable_abi_layout()),
        Ty::Tuple(items) => {
            if items.iter().any(is_void_ty) {
                return Err(Diagnostic::error(format!(
                    "LLVM IR backend foundation does not support {context} `{ty}` yet"
                ))
                .with_label(Label::new(span)));
            }

            let mut size = 0;
            let mut align = 1;
            for item in items {
                let layout = loadable_abi_layout(item, span, context)?;
                size = align_to(size, layout.align);
                size += layout.size;
                align = align.max(layout.align);
            }
            Ok(LoadableAbiLayout {
                size: align_to(size, align),
                align,
            })
        }
        _ => {
            let layout = scalar_abi_layout(ty, span, context)?;
            Ok(LoadableAbiLayout {
                size: layout.size,
                align: layout.align,
            })
        }
    }
}

pub(crate) fn scalar_abi_layout(
    ty: &Ty,
    span: Span,
    context: &str,
) -> Result<ScalarAbiLayout, Diagnostic> {
    match ty {
        Ty::Builtin(BuiltinType::Bool)
        | Ty::Builtin(BuiltinType::I8)
        | Ty::Builtin(BuiltinType::U8) => Ok(ScalarAbiLayout { size: 1, align: 1 }),
        Ty::Builtin(BuiltinType::I16) | Ty::Builtin(BuiltinType::U16) => {
            Ok(ScalarAbiLayout { size: 2, align: 2 })
        }
        Ty::Builtin(BuiltinType::I32)
        | Ty::Builtin(BuiltinType::U32)
        | Ty::Builtin(BuiltinType::F32) => Ok(ScalarAbiLayout { size: 4, align: 4 }),
        Ty::Builtin(BuiltinType::Int)
        | Ty::Builtin(BuiltinType::UInt)
        | Ty::Builtin(BuiltinType::I64)
        | Ty::Builtin(BuiltinType::U64)
        | Ty::Builtin(BuiltinType::ISize)
        | Ty::Builtin(BuiltinType::USize)
        | Ty::Builtin(BuiltinType::F64)
        | Ty::TaskHandle(_)
        | Ty::Pointer { .. } => Ok(ScalarAbiLayout { size: 8, align: 8 }),
        Ty::Builtin(BuiltinType::String) => Ok(ScalarAbiLayout { size: 16, align: 8 }),
        _ => Err(Diagnostic::error(format!(
            "LLVM IR backend foundation does not support {context} `{ty}` yet"
        ))
        .with_label(Label::new(span))),
    }
}

pub(crate) fn is_supported_capture_ty(ty: &Ty) -> bool {
    matches!(
        ty,
        Ty::Builtin(BuiltinType::String)
            | Ty::Builtin(BuiltinType::Bool)
            | Ty::Builtin(BuiltinType::Int)
            | Ty::Builtin(BuiltinType::UInt)
            | Ty::Builtin(BuiltinType::I8)
            | Ty::Builtin(BuiltinType::I16)
            | Ty::Builtin(BuiltinType::I32)
            | Ty::Builtin(BuiltinType::I64)
            | Ty::Builtin(BuiltinType::ISize)
            | Ty::Builtin(BuiltinType::U8)
            | Ty::Builtin(BuiltinType::U16)
            | Ty::Builtin(BuiltinType::U32)
            | Ty::Builtin(BuiltinType::U64)
            | Ty::Builtin(BuiltinType::USize)
            | Ty::Builtin(BuiltinType::F32)
            | Ty::Builtin(BuiltinType::F64)
            | Ty::TaskHandle(_)
    )
}

pub(crate) fn align_to(value: u64, align: u64) -> u64 {
    debug_assert!(align > 0);
    let remainder = value % align;
    if remainder == 0 {
        value
    } else {
        value + (align - remainder)
    }
}

pub(crate) fn seed_inferred_local_type(
    local_types: &mut HashMap<mir::LocalId, Ty>,
    local_id: mir::LocalId,
    ty: Ty,
) {
    if ty.is_unknown() {
        return;
    }
    match local_types.get(&local_id) {
        Some(existing) if !existing.is_unknown() => {}
        _ => {
            local_types.insert(local_id, ty);
        }
    }
}

pub(crate) fn const_or_static_item_type(
    module: &hir::Module,
    resolution: &ResolutionMap,
    item_id: ItemId,
) -> Option<Ty> {
    match &module.item(item_id).kind {
        ItemKind::Const(global) | ItemKind::Static(global) => {
            Some(lower_type(module, resolution, global.ty))
        }
        _ => None,
    }
}

pub(crate) fn const_or_static_item_integer_literal(
    module: &hir::Module,
    resolution: &ResolutionMap,
    item_id: ItemId,
) -> Option<i64> {
    let global = match &module.item(item_id).kind {
        ItemKind::Const(global) | ItemKind::Static(global) => global,
        _ => return None,
    };
    let mut visited = HashSet::new();
    guard_literal_int_expr(module, resolution, global.value, &mut visited)
}

pub(crate) fn for_await_index_slot_name(block_id: mir::BasicBlockId) -> String {
    format!("%for_await_index_bb{}", block_id.index())
}

/// The runtime length of a `String` iterable, loaded once before the loop's first
/// iteration because a `String` length is a value, not a type.
pub(crate) fn for_await_len_slot_name(block_id: mir::BasicBlockId) -> String {
    format!("%for_await_len_bb{}", block_id.index())
}
