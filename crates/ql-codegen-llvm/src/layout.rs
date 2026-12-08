//! Function, frame, and lowering layout records shared across the backend.

use ql_diagnostics::Diagnostic;
use ql_hir::FunctionRef;
use ql_mir::{self as mir};
use ql_span::Span;
use ql_typeck::{Ty, TyArrayLen};
use std::collections::{BTreeMap, HashMap};

use crate::shapes::{
    SupportedForLoopLowering, SupportedMatchLowering, SupportedOrdinaryCapturingClosureCall,
};
/// Every lowered signature: one entry per function, and one entry per instantiation
/// for a method of a generic `impl`/`extend` block.
///
/// A caller that only knows the `FunctionRef` gets the plain signature, or the
/// single instantiation when the build produced exactly one; a caller that knows
/// the receiver's type calls `ModuleEmitter::signature_for_call` and gets the body
/// that instantiation was lowered as.
#[derive(Debug, Default)]
pub(crate) struct SignatureTable {
    entries: HashMap<FunctionRef, Vec<FunctionSignature>>,
}

impl SignatureTable {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn insert(&mut self, signature: FunctionSignature) {
        let entry = self.entries.entry(signature.function_ref).or_default();
        if let Some(index) = entry.iter().position(|existing| {
            existing.impl_args == signature.impl_args
                && existing.length_args == signature.length_args
        }) {
            entry[index] = signature;
            return;
        }
        entry.push(signature);
    }

    /// Signatures of one function: the plain one, or its instantiations.
    pub(crate) fn of(&self, function: FunctionRef) -> &[FunctionSignature] {
        self.entries
            .get(&function)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// The signature to use when only the callee is known.
    ///
    /// `None` when the callee is a method with several instantiations: guessing
    /// one of them would emit a call into the wrong specialization.
    pub(crate) fn get(&self, function: &FunctionRef) -> Option<&FunctionSignature> {
        match self.of(*function) {
            [] => None,
            [only] => Some(only),
            _ => None,
        }
    }

    /// The signature of a destructor that destroys a value of type `ty`.
    ///
    /// A destructor takes the value it destroys, so the type being destroyed is
    /// what picks the signature: the one whose receiver is exactly `ty`. That is
    /// `receiver_ty` for a generic `impl Drop` (one signature per
    /// instantiation) and the receiver parameter's type for a concrete
    /// `impl Drop for Holder[Int]`, which is never instantiated.
    ///
    /// The match is exact on purpose. Handing a `Holder[Bool]` to the
    /// destructor of `Holder[Int]` passes a narrower value than the parameter
    /// type; LLVM's verifier does not reject that, and the callee then writes
    /// through the wrong layout.
    ///
    /// S1c：接收者按“同一类型的两种拼写”比较，而不是只做字面相等。
    /// 依赖侧的 `probe.p1dep.Leaf` 与桥接复制到本包的 `Leaf` 是同一个值，
    /// 严格相等会让已登记的析构体在这里漏匹配，codegen 于是静默跳过。
    pub(crate) fn destructor_for(
        &self,
        function: FunctionRef,
        ty: &Ty,
    ) -> Option<&FunctionSignature> {
        self.of(function).iter().find(|signature| {
            signature.receiver_ty.as_ref().map_or_else(
                || {
                    signature
                        .params
                        .first()
                        .is_some_and(|param| same_receiver_ty(&param.ty, ty))
                },
                |receiver_ty| same_receiver_ty(receiver_ty, ty),
            )
        })
    }
}

/// S1c：跨包析构接收者的拼写归一比较。
///
/// 同一个类型在依赖里写作 `probe.p1dep.Leaf`、桥接到本包后写作 `Leaf`；
/// 比较时只认路径最后一段（以及递归比较类型实参），忽略包前缀。
fn same_receiver_ty(left: &Ty, right: &Ty) -> bool {
    match (left, right) {
        (Ty::Import { path, args } | Ty::Named { path, args }, other)
        | (other, Ty::Import { path, args } | Ty::Named { path, args }) => {
            same_path_ty(path, args, other)
        }
        _ => left == right,
    }
}

fn same_path_ty(path: &str, args: &[Ty], other: &Ty) -> bool {
    let last = path.rsplit('.').next().unwrap_or(path);
    let (other_name, other_args) = match other {
        Ty::Item { name, args, .. } => (name.as_str(), args.as_slice()),
        Ty::Import { path, args } | Ty::Named { path, args } => {
            (path.rsplit('.').next().unwrap_or(path), args.as_slice())
        }
        _ => return false,
    };
    last == other_name
        && args.len() == other_args.len()
        && args
            .iter()
            .zip(other_args)
            .all(|(left, right)| same_receiver_ty(left, right))
}

#[derive(Clone, Debug)]
pub(crate) struct FunctionSignature {
    pub(crate) function_ref: FunctionRef,
    /// Type arguments the enclosing `impl`/`extend` block was instantiated at.
    ///
    /// Empty for every non-generic item; one body per entry here is exactly what
    /// monomorphization means for a method of a generic type.
    pub(crate) impl_args: Vec<Ty>,
    /// The receiver type this body was lowered for, substituted out of the generic
    /// target type: `Pair[Int]` for a `Pair[T]` method instantiated at `Int`.
    pub(crate) receiver_ty: Option<Ty>,
    /// Substitutions the instantiation applies to the types written in the generic body.
    ///
    /// Every type the body mentions is spelled in terms of these generic names, so
    /// each parameter, local, and projection is read through this map.
    pub(crate) substitutions: BTreeMap<String, Ty>,
    /// 数组长度参数的绑定：`[T; N]` 里的 `N` 具体是多少。
    ///
    /// 和 `substitutions` 并列：类型名走那边，长度名走这里，泛型体的类型要经
    /// 过两套映射才是这个实例的真实布局。
    pub(crate) lengths: BTreeMap<String, usize>,
    /// 长度实参，按声明顺序，参与符号名区分 `f[Int, 3]` 与 `f[Int, 4]`。
    pub(crate) length_args: Vec<TyArrayLen>,
    pub(crate) name: String,
    pub(crate) llvm_name: String,
    pub(crate) span: Span,
    pub(crate) body_return_ty: Ty,
    pub(crate) body_return_llvm_ty: String,
    pub(crate) return_ty: Ty,
    pub(crate) return_llvm_ty: String,
    pub(crate) params: Vec<ParamSignature>,
    pub(crate) body_style: FunctionBodyStyle,
    /// 用户写的 `extern "c"` 声明：C 侧按裸函数指针（8B `ptr`）传参。
    /// 跨包 bridge 转发函数同样没有 body，但它们按 QL ABI（16B 聚合）传参，
    /// 因此不能只看 `body_style`。
    pub(crate) is_foreign_declaration: bool,
    pub(crate) is_async: bool,
    pub(crate) async_body_llvm_name: Option<String>,
    pub(crate) async_frame_layout: Option<AsyncFrameLayout>,
    pub(crate) async_result_layout: Option<AsyncTaskResultLayout>,
}

impl FunctionSignature {
    /// Rewrite a type read out of the generic body through this instantiation.
    ///
    /// Codegen re-reads expression, pattern, and local types from typeck, which
    /// always spell them with the generic names the source wrote; every one of them
    /// has to pass through here before it can become an LLVM type.
    pub(crate) fn specialize_ty(&self, ty: &Ty) -> Ty {
        if self.substitutions.is_empty() && self.lengths.is_empty() {
            return ty.clone();
        }
        let ty = if self.substitutions.is_empty() {
            ty.clone()
        } else {
            substitute_generic_names(ty, &self.substitutions)
        };
        substitute_generic_lengths(ty, &self.lengths)
    }
}

/// 把 `ty` 里的数组符号长度替换成 `lengths` 绑定的具体长度。
///
/// 长度参数不在 `substitutions` 里：`Ty::Generic` 描述类型，`[T; N]` 的 `N`
/// 是 `TyArrayLen::Generic`，要单独一套映射才能落成 LLVM 的定长数组类型。
pub(crate) fn substitute_generic_lengths(ty: Ty, lengths: &BTreeMap<String, usize>) -> Ty {
    if lengths.is_empty() {
        return ty;
    }
    match ty {
        Ty::Array { element, len } => Ty::Array {
            element: Box::new(substitute_generic_lengths(*element, lengths)),
            len: match len {
                TyArrayLen::Generic(name) => lengths
                    .get(&name)
                    .map_or(TyArrayLen::Generic(name), |len| TyArrayLen::Known(*len)),
                len => len,
            },
        },
        Ty::Item {
            item_id,
            name,
            args,
        } => Ty::Item {
            item_id,
            name,
            args: args
                .into_iter()
                .map(|arg| substitute_generic_lengths(arg, lengths))
                .collect(),
        },
        Ty::Import { path, args } => Ty::Import {
            path,
            args: args
                .into_iter()
                .map(|arg| substitute_generic_lengths(arg, lengths))
                .collect(),
        },
        Ty::Named { path, args } => Ty::Named {
            path,
            args: args
                .into_iter()
                .map(|arg| substitute_generic_lengths(arg, lengths))
                .collect(),
        },
        Ty::Pointer { is_const, inner } => Ty::Pointer {
            is_const,
            inner: Box::new(substitute_generic_lengths(*inner, lengths)),
        },
        Ty::Tuple(items) => Ty::Tuple(
            items
                .into_iter()
                .map(|item| substitute_generic_lengths(item, lengths))
                .collect(),
        ),
        Ty::TaskHandle(output) => {
            Ty::TaskHandle(Box::new(substitute_generic_lengths(*output, lengths)))
        }
        Ty::Callable { params, ret } => Ty::Callable {
            params: params
                .into_iter()
                .map(|param| substitute_generic_lengths(param, lengths))
                .collect(),
            ret: Box::new(substitute_generic_lengths(*ret, lengths)),
        },
        other => other,
    }
}

/// 把一个调用点记录的长度实参放到某个实例化的长度绑定里读出来。
///
/// 泛型体里的调用点把外层长度参数写成符号长度（`inner[N]`），外层实例化把它们
/// 换成具体数字后，内层调用才是可特化的具体实例。
pub(crate) fn specialize_length_argument(
    argument: &TyArrayLen,
    lengths: &BTreeMap<String, usize>,
) -> TyArrayLen {
    match argument {
        TyArrayLen::Generic(name) => lengths.get(name).map_or_else(
            || TyArrayLen::Generic(name.clone()),
            |len| TyArrayLen::Known(*len),
        ),
        argument => argument.clone(),
    }
}

/// Replace every `Ty::Generic` in `ty` with its binding from `substitutions`.
pub(crate) fn substitute_generic_names(ty: &Ty, substitutions: &BTreeMap<String, Ty>) -> Ty {
    match ty {
        Ty::Generic(name) => substitutions
            .get(name)
            .cloned()
            .unwrap_or_else(|| ty.clone()),
        Ty::Array { element, len } => Ty::Array {
            element: Box::new(substitute_generic_names(element, substitutions)),
            len: len.clone(),
        },
        Ty::Item {
            item_id,
            name,
            args,
        } => Ty::Item {
            item_id: *item_id,
            name: name.clone(),
            args: args
                .iter()
                .map(|arg| substitute_generic_names(arg, substitutions))
                .collect(),
        },
        Ty::Import { path, args } => Ty::Import {
            path: path.clone(),
            args: args
                .iter()
                .map(|arg| substitute_generic_names(arg, substitutions))
                .collect(),
        },
        Ty::Named { path, args } => Ty::Named {
            path: path.clone(),
            args: args
                .iter()
                .map(|arg| substitute_generic_names(arg, substitutions))
                .collect(),
        },
        Ty::Pointer { is_const, inner } => Ty::Pointer {
            is_const: *is_const,
            inner: Box::new(substitute_generic_names(inner, substitutions)),
        },
        Ty::Tuple(items) => Ty::Tuple(
            items
                .iter()
                .map(|item| substitute_generic_names(item, substitutions))
                .collect(),
        ),
        Ty::TaskHandle(inner) => {
            Ty::TaskHandle(Box::new(substitute_generic_names(inner, substitutions)))
        }
        Ty::Callable { params, ret } => Ty::Callable {
            params: params
                .iter()
                .map(|param| substitute_generic_names(param, substitutions))
                .collect(),
            ret: Box::new(substitute_generic_names(ret, substitutions)),
        },
        Ty::Unknown | Ty::Builtin(_) => ty.clone(),
    }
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

/// env-first callable 代码段（thunk / 适配器）的符号名。
///
/// 一个符号对应一个 env-first 签名：具名函数与无捕获闭包的 thunk 直接转发，
/// 捕获闭包的适配器从 env 载入捕获。名字由目标符号派生，所以同一目标只会生成
/// 一个 thunk（`ModuleEmitter::register_callable_thunk` 按名字去重）。
pub(crate) fn callable_thunk_llvm_name(target_llvm_name: &str) -> String {
    format!("{target_llvm_name}__callable_env")
}

/// 闭包捕获在 env 缓冲里的一个字段：按声明顺序排布，各字段按自身对齐。
pub(crate) struct CallableEnvField {
    /// 相对 env 起始地址的字节偏移。
    pub(crate) offset: u64,
    /// 该捕获的 IR 类型（`store` / `load` / 适配器声明都用它）。
    pub(crate) llvm_ty: String,
    pub(crate) size: u64,
    pub(crate) align: u64,
    /// 捕获值来源的 MIR 局部。
    pub(crate) local: mir::LocalId,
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

/// Identity of a string literal global. Literals are deduplicated by their
/// contents alone, so a plain literal and a format literal with the same bytes
/// share one `private unnamed_addr constant` global instead of each defining
/// its own copy of the data.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct StringLiteralKey {
    pub(crate) value: String,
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
    /// Reads one byte out of the place's `String` and widens it to `Int`, so the
    /// place's remaining projections (and the load) see an `i64` slot.
    StringByte {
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
            | Self::StringByte { ty }
            | Self::PointerDeref { ty } => ty.clone(),
        }
    }
}

pub(crate) struct TypeInferenceContext<'a> {
    pub(crate) body: &'a mir::MirBody,
    pub(crate) local_types: &'a HashMap<mir::LocalId, Ty>,
    pub(crate) async_task_handles: &'a HashMap<mir::LocalId, AsyncTaskHandleInfo>,
    /// The substitutions of the signature being lowered: the body is spelled
    /// with its generic parameter names, and every type read out of it - a call
    /// site's type arguments included - has to pass through these first.
    pub(crate) substitutions: &'a BTreeMap<String, Ty>,
    /// 当前函数体实例化的长度绑定，和 `substitutions` 一起特化体内类型。
    pub(crate) lengths: &'a BTreeMap<String, usize>,
    pub(crate) diagnostics: &'a mut Vec<Diagnostic>,
}
