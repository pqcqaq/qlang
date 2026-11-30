//! Function, frame, and lowering layout records shared across the backend.

use ql_diagnostics::Diagnostic;
use ql_hir::FunctionRef;
use ql_mir::{self as mir};
use ql_span::Span;
use ql_typeck::Ty;
use std::collections::HashMap;

use crate::shapes::{
    SupportedForLoopLowering, SupportedMatchLowering, SupportedOrdinaryCapturingClosureCall,
};

#[derive(Clone, Debug)]
pub(crate) struct FunctionSignature {
    pub(crate) function_ref: FunctionRef,
    pub(crate) name: String,
    pub(crate) llvm_name: String,
    pub(crate) span: Span,
    pub(crate) body_return_ty: Ty,
    pub(crate) body_return_llvm_ty: String,
    pub(crate) return_ty: Ty,
    pub(crate) return_llvm_ty: String,
    pub(crate) params: Vec<ParamSignature>,
    pub(crate) body_style: FunctionBodyStyle,
    pub(crate) is_async: bool,
    pub(crate) async_body_llvm_name: Option<String>,
    pub(crate) async_frame_layout: Option<AsyncFrameLayout>,
    pub(crate) async_result_layout: Option<AsyncTaskResultLayout>,
}

pub(crate) fn cleanup_call_result_ty(signature: &FunctionSignature) -> Ty {
    if signature.is_async {
        Ty::TaskHandle(Box::new(signature.body_return_ty.clone()))
    } else {
        signature.return_ty.clone()
    }
}

pub(crate) fn callable_ty_from_signature(signature: &FunctionSignature) -> Ty {
    Ty::Callable {
        params: signature
            .params
            .iter()
            .map(|param| param.ty.clone())
            .collect(),
        ret: Box::new(cleanup_call_result_ty(signature)),
    }
}

pub(crate) fn closure_llvm_name(parent_llvm_name: &str, closure: mir::ClosureId) -> String {
    format!("{parent_llvm_name}__closure{}", closure.index())
}

#[derive(Clone, Debug)]
pub(crate) struct ParamSignature {
    pub(crate) name: String,
    pub(crate) ty: Ty,
    pub(crate) llvm_ty: String,
    /// `var self` receivers are passed as a pointer to the caller's place so the
    /// method body writes through to the caller instead of mutating a copy.
    pub(crate) by_reference: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct AsyncFrameLayout {
    pub(crate) llvm_ty: String,
    pub(crate) size: u64,
    pub(crate) align: u64,
    pub(crate) fields: Vec<AsyncFrameField>,
}

#[derive(Clone, Debug)]
pub(crate) struct AsyncFrameField {
    pub(crate) param_index: usize,
    pub(crate) llvm_ty: String,
}

#[derive(Clone, Debug)]
pub(crate) enum AsyncTaskResultLayout {
    Void,
    Loadable {
        llvm_ty: String,
        _size: u64,
        align: u64,
    },
}

impl AsyncTaskResultLayout {
    pub(crate) fn body_llvm_ty(&self) -> &str {
        match self {
            Self::Void => "void",
            Self::Loadable { llvm_ty, .. } => llvm_ty,
        }
    }

    pub(crate) fn storage_size(&self) -> u64 {
        match self {
            Self::Void => 1,
            Self::Loadable { _size, .. } => (*_size).max(1),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct PreparedFunction {
    pub(crate) signature: FunctionSignature,
    pub(crate) body: mir::MirBody,
    pub(crate) local_types: HashMap<mir::LocalId, Ty>,
    pub(crate) async_task_handles: HashMap<mir::LocalId, AsyncTaskHandleInfo>,
    pub(crate) task_handle_place_aliases: HashMap<mir::LocalId, mir::Place>,
    pub(crate) supported_for_loops: HashMap<mir::BasicBlockId, SupportedForLoopLowering>,
    pub(crate) supported_matches: HashMap<mir::BasicBlockId, SupportedMatchLowering>,
    pub(crate) param_binding_locals: Vec<mir::LocalId>,
    pub(crate) direct_local_capturing_closures: HashMap<mir::LocalId, mir::ClosureId>,
    pub(crate) ordinary_control_flow_capturing_closure_calls:
        HashMap<(mir::BasicBlockId, mir::LocalId), SupportedOrdinaryCapturingClosureCall>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FunctionBodyStyle {
    Definition,
    Declaration,
}

#[derive(Clone, Debug)]
pub(crate) struct LoweredValue {
    pub(crate) ty: Ty,
    pub(crate) llvm_ty: String,
    pub(crate) repr: String,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ScalarAbiLayout {
    pub(crate) size: u64,
    pub(crate) align: u64,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct LoadableAbiLayout {
    pub(crate) size: u64,
    pub(crate) align: u64,
}

#[derive(Clone, Debug)]
pub(crate) struct StructFieldLowering {
    pub(crate) name: String,
    pub(crate) ty: Ty,
    pub(crate) llvm_ty: String,
}

#[derive(Clone, Debug)]
pub(crate) struct EnumVariantFieldLowering {
    pub(crate) name: Option<String>,
    pub(crate) ty: Ty,
    pub(crate) llvm_ty: String,
}

#[derive(Clone, Debug)]
pub(crate) struct EnumVariantLowering {
    pub(crate) name: String,
    pub(crate) fields: Vec<EnumVariantFieldLowering>,
    pub(crate) payload_llvm_ty: Option<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct EnumPayloadStorageLowering {
    pub(crate) llvm_ty: String,
    pub(crate) size: u64,
    pub(crate) align: u64,
}

#[derive(Clone, Debug)]
pub(crate) struct EnumLowering {
    pub(crate) llvm_ty: String,
    pub(crate) layout: LoadableAbiLayout,
    pub(crate) storage: Option<EnumPayloadStorageLowering>,
    pub(crate) variants: Vec<EnumVariantLowering>,
}

#[derive(Clone, Debug)]
pub(crate) struct AsyncTaskHandleInfo {
    pub(crate) result_ty: Ty,
    pub(crate) result_layout: AsyncTaskResultLayout,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct StringLiteralKey {
    pub(crate) value: String,
    pub(crate) is_format: bool,
}

#[derive(Clone, Debug)]
pub(crate) enum ResolvedProjectionStep {
    Field {
        index: usize,
        ty: Ty,
    },
    TupleIndex {
        index: usize,
        ty: Ty,
    },
    ArrayIndex {
        ty: Ty,
    },
    /// Loads the raw pointer held by the place so far and keeps projecting into the pointee.
    PointerDeref {
        ty: Ty,
    },
}

impl ResolvedProjectionStep {
    pub(crate) fn output_ty(&self) -> Ty {
        match self {
            Self::Field { ty, .. }
            | Self::TupleIndex { ty, .. }
            | Self::ArrayIndex { ty }
            | Self::PointerDeref { ty } => ty.clone(),
        }
    }
}

pub(crate) struct TypeInferenceContext<'a> {
    pub(crate) body: &'a mir::MirBody,
    pub(crate) local_types: &'a HashMap<mir::LocalId, Ty>,
    pub(crate) async_task_handles: &'a HashMap<mir::LocalId, AsyncTaskHandleInfo>,
    pub(crate) diagnostics: &'a mut Vec<Diagnostic>,
}
