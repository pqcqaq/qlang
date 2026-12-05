//! Instantiation discovery for monomorphized methods.
//!
//! A method of a generic `impl`/`extend` block is lowered once per type
//! instantiation of its target type. Which instantiations exist is a property of
//! the whole module rather than of any one body: the same `Vec[Int]` may be
//! created in `main`, passed to a helper, and stored in a struct field. The
//! backend therefore collects them up front, from the concrete types typeck
//! recorded, and then lowers the one generic MIR body once per instantiation with
//! that instantiation's substitutions applied.

use ql_hir::{self as hir, FunctionRef, ItemId, ItemKind};
use ql_mir::{self as mir, BodyOwner};
use ql_resolve::ResolutionMap;
use ql_typeck::{Ty, TyArrayLen, lower_type};
use std::collections::{BTreeMap, HashMap, VecDeque};

use crate::api::CodegenInput;

/// One instantiation of an `impl`/`extend` block or of a generic free
/// function.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ImplInstantiation {
    /// The `impl`/`extend` item this instantiation belongs to.
    pub(crate) item_id: ItemId,
    /// The block's generic parameters bound to the arguments, in declaration order.
    pub(crate) substitutions: BTreeMap<String, Ty>,
    /// The arguments themselves, kept in declaration order for symbol naming.
    pub(crate) args: Vec<Ty>,
    /// The block's target type with the arguments applied: `Pair[Int]`.
    ///
    /// `None` for a free function, whose instantiation has no receiver
    /// type: its substitutions are the whole of what the call pinned down.
    pub(crate) receiver_ty: Option<Ty>,
    /// 数组长度参数的绑定：`[T; N]` 里的 `N` 具体是多少。
    ///
    /// 和 `substitutions` 分开：长度参数不参与类型替换，`[T; N]` 的元素类型由
    /// `substitutions` 决定、长度由这里决定。自由函数的实例化会填，块的实例
    /// 化为空（块的泛型参数只能是类型参数）。
    pub(crate) lengths: BTreeMap<String, usize>,
    /// 长度实参，按声明顺序，用于符号名区分 `f[Int, 3]` 与 `f[Int, 4]`。
    pub(crate) length_args: Vec<TyArrayLen>,
}

impl ImplInstantiation {
    /// The arguments, in the block's declaration order.
    pub(crate) fn args(&self) -> &[Ty] {
        &self.args
    }
}

/// Concrete type instantiations of every generic struct/enum, by item.
///
/// Discovered from the types typeck recorded: an instantiation only exists if a
/// value of it appears somewhere, and an item nothing instantiates is not
/// emitted at all.
fn struct_instantiations(input: &CodegenInput<'_>) -> HashMap<ItemId, Vec<Vec<Ty>>> {
    let mut instantiations: HashMap<ItemId, Vec<Vec<Ty>>> = HashMap::new();

    for ty in input.typeck.known_types() {
        collect_from_ty(ty, &mut instantiations);
    }

    // Typeck records types in hash order; emitted symbols must not depend on it.
    for args_list in instantiations.values_mut() {
        args_list.sort_by_cached_key(|args| {
            args.iter()
                .map(crate::naming::ty_symbol_component)
                .collect::<Vec<_>>()
        });
    }

    instantiations
}

/// The instantiations of every generic `impl`/`extend` block, by item.
///
/// An `impl[T] Pair[T]` block is instantiated wherever `Pair[Int]` (etc.) is
/// used, so its instantiations are read off the target type's arguments.
pub(crate) fn block_instantiations(
    input: &CodegenInput<'_>,
) -> HashMap<ItemId, Vec<ImplInstantiation>> {
    let structs = struct_instantiations(input);
    let mut blocks: HashMap<ItemId, Vec<ImplInstantiation>> = HashMap::new();

    for &item_id in &input.hir.items {
        let (target, generics) = match &input.hir.item(item_id).kind {
            ItemKind::Impl(impl_block) => (impl_block.target, &impl_block.generics),
            ItemKind::Extend(extend_block) => (extend_block.target, &extend_block.generics),
            _ => continue,
        };
        let target_ty = lower_type(input.hir, input.resolution, target);
        if let Ty::Item {
            item_id: target_item,
            args,
            ..
        } = &target_ty
        {
            // 具名类型目标：原有路径，从结构体类型的实参位置读块实例化。
            if generics.is_empty() {
                continue;
            }
            let Some(struct_args) = structs.get(target_item) else {
                continue;
            };

            for args_concrete in struct_args {
                let Some(instantiation) = instantiation_from_target(
                    input.hir,
                    input.resolution,
                    item_id,
                    generics,
                    &target_ty,
                    args,
                    args_concrete,
                ) else {
                    continue;
                };
                let entry = blocks.entry(item_id).or_default();
                if entry.iter().any(|existing| {
                    existing.substitutions == instantiation.substitutions
                        && existing.lengths == instantiation.lengths
                }) {
                    continue;
                }
                entry.push(instantiation);
            }
            continue;
        }

        // 数组之类内建目标（`extend [T; N]`）：泛型可以隐式声明在目标类型里，
        // 泛型名要从目标本身读；每个具体接收者类型都反推出一次实例化。
        let block_instantiations = instantiations_from_builtin_target(input, item_id, &target_ty);
        if !block_instantiations.is_empty() {
            blocks.insert(item_id, block_instantiations);
        }
    }

    blocks
}

/// `extend` 的目标不是具名类型时，从所有具体类型反推块实例化。
///
/// `extend [T; N]` 的 `T` 和 `N` 没有写在泛型列表里，所以只能用目标类型
/// 本身去和每个具体接收者类型对齐：`[Int; 3]` 得到 `T = Int`、`N = 3`。
fn instantiations_from_builtin_target(
    input: &CodegenInput<'_>,
    item_id: ItemId,
    target_ty: &Ty,
) -> Vec<ImplInstantiation> {
    let (type_names, length_names) = ql_typeck::target_generic_names(target_ty);
    if type_names.is_empty() && length_names.is_empty() {
        return Vec::new();
    }
    let mut instantiations = Vec::new();
    for concrete in concrete_types(input) {
        let Some(bindings) = ql_typeck::match_block_target(target_ty, &concrete) else {
            continue;
        };
        if instantiations.iter().any(|existing: &ImplInstantiation| {
            existing.substitutions == bindings.substitutions && existing.lengths == bindings.lengths
        }) {
            continue;
        }
        let type_args = bindings.type_arguments();
        let length_args = bindings.length_arguments();
        let receiver_ty = bindings.receiver_ty(target_ty);
        instantiations.push(ImplInstantiation {
            item_id,
            substitutions: bindings.substitutions,
            args: type_args,
            receiver_ty: Some(receiver_ty),
            lengths: bindings.lengths,
            length_args,
        });
    }
    // 符号必须与类型的记录顺序无关。
    instantiations.sort_by_cached_key(instantiation_sort_key);
    instantiations
}

/// 类型检查记录下来的、已经完全具体的类型，去重后按固定顺序排列。
fn concrete_types(input: &CodegenInput<'_>) -> Vec<Ty> {
    let mut types: Vec<Ty> = input
        .typeck
        .known_types()
        .filter(|ty| !ty.contains_unresolved())
        .cloned()
        .collect();
    types.sort_by_cached_key(crate::naming::ty_symbol_component);
    types.dedup();
    types
}

/// 一次实例化在签名排序里的稳定键：先类型实参，后长度实参。
fn instantiation_sort_key(instantiation: &ImplInstantiation) -> Vec<String> {
    let mut key = instantiation
        .args()
        .iter()
        .map(crate::naming::ty_symbol_component)
        .collect::<Vec<_>>();
    key.extend(
        instantiation
            .length_args
            .iter()
            .map(crate::naming::length_symbol_component),
    );
    key
}

/// One direct call of a generic function, spelled in the terms of the body that
/// makes it.
struct SymbolicCall {
    callee: ItemId,
    type_arguments: Vec<Ty>,
    /// 调用点写下的长度实参，同样还拼着外层泛型体的符号长度。
    length_arguments: Vec<TyArrayLen>,
}

/// Every direct call of a generic function, by the MIR body that makes it.
fn symbolic_calls(input: &CodegenInput<'_>) -> HashMap<BodyOwner, Vec<SymbolicCall>> {
    let mut calls: HashMap<BodyOwner, Vec<SymbolicCall>> = HashMap::new();

    for &body_id in input.mir.bodies() {
        let body = input.mir.body(body_id);
        for block in body.blocks() {
            for &statement_id in &block.statements {
                let mir::StatementKind::Assign { value, .. } = &body.statement(statement_id).kind
                else {
                    continue;
                };
                let mir::Rvalue::Call {
                    callee,
                    type_arguments,
                    length_arguments,
                    ..
                } = value
                else {
                    continue;
                };
                if type_arguments.is_empty() && length_arguments.is_empty() {
                    continue;
                }
                let mir::Operand::Constant(mir::Constant::Function { function, .. }) = callee
                else {
                    continue;
                };
                let FunctionRef::Item(item_id) = *function else {
                    continue;
                };
                if generic_function(input, item_id).is_none() {
                    continue;
                }
                calls.entry(body.owner).or_default().push(SymbolicCall {
                    callee: item_id,
                    type_arguments: type_arguments.clone(),
                    length_arguments: length_arguments.clone(),
                });
            }
        }
    }

    calls
}

/// The instantiation a call spelled `type_arguments` names.
///
/// `None` while one of the arguments is still unresolved: an enclosing generic
/// body pins it down when it is itself instantiated, and the call is expanded
/// again from that instantiation's substitutions.
fn concrete_instantiation(
    input: &CodegenInput<'_>,
    item_id: ItemId,
    type_arguments: &[Ty],
    length_arguments: &[TyArrayLen],
) -> Option<ImplInstantiation> {
    let function_item = generic_function(input, item_id)?;
    let (type_names, length_names) = function_generic_names(input, function_item);
    if type_arguments.len() != type_names.len() || length_arguments.len() != length_names.len() {
        return None;
    }
    let mut substitutions = BTreeMap::new();
    for (name, argument) in type_names.iter().zip(type_arguments) {
        if is_unresolved(argument) {
            return None;
        }
        substitutions.insert((*name).to_string(), argument.clone());
    }
    let mut lengths = BTreeMap::new();
    let mut concrete_lengths = Vec::with_capacity(length_names.len());
    for (name, argument) in length_names.iter().zip(length_arguments) {
        // 还没有变成具体数字的长度说明外层实例化还没把它钉死：现在不建实例。
        let TyArrayLen::Known(len) = argument else {
            return None;
        };
        lengths.insert((*name).to_string(), *len);
        concrete_lengths.push(TyArrayLen::Known(*len));
    }
    Some(ImplInstantiation {
        item_id,
        substitutions,
        args: type_arguments.to_vec(),
        receiver_ty: None,
        lengths,
        length_args: concrete_lengths,
    })
}

/// 函数声明的类型参数与长度参数，各自按声明顺序。
///
/// 两类参数共用 `function.generics`，但调用点记录分成两条通道，这里按同一套
/// 规则拆开：出现在数组长度位置上的名字是长度参数，其余是类型参数。
fn function_generic_names<'a>(
    input: &CodegenInput<'_>,
    function: &'a hir::Function,
) -> (Vec<&'a str>, Vec<&'a str>) {
    let length_names =
        ql_typeck::function_array_length_generics(input.hir, input.resolution, function);
    let mut type_names = Vec::new();
    let mut lengths = Vec::new();
    for generic in &function.generics {
        if length_names.contains(&generic.name) {
            lengths.push(generic.name.as_str());
        } else {
            type_names.push(generic.name.as_str());
        }
    }
    (type_names, lengths)
}

/// Read a body's call in the terms of one instantiation of the enclosing body.
fn substitute_call(
    input: &CodegenInput<'_>,
    call: &SymbolicCall,
    instantiation: &ImplInstantiation,
) -> Option<ImplInstantiation> {
    let type_arguments = call
        .type_arguments
        .iter()
        .map(|argument| {
            crate::layout::substitute_generic_names(argument, &instantiation.substitutions)
        })
        .collect::<Vec<_>>();
    let length_arguments = call
        .length_arguments
        .iter()
        .map(|argument| crate::layout::specialize_length_argument(argument, &instantiation.lengths))
        .collect::<Vec<_>>();
    concrete_instantiation(input, call.callee, &type_arguments, &length_arguments)
}

fn enqueue_new(
    functions: &mut HashMap<ItemId, Vec<ImplInstantiation>>,
    queue: &mut VecDeque<ImplInstantiation>,
    instantiation: ImplInstantiation,
) {
    let entry = functions.entry(instantiation.item_id).or_default();
    if entry.iter().any(|existing| {
        existing.substitutions == instantiation.substitutions
            && existing.lengths == instantiation.lengths
    }) {
        return;
    }
    entry.push(instantiation.clone());
    queue.push_back(instantiation);
}

/// The instantiations of every generic free function, by item.
///
/// A generic function has no target type whose instantiations could be read off
/// the types in use, so its instantiations come from its call sites: typeck
/// records the type arguments each call pinned down, and MIR carries them on
/// the call. A call inside another generic body is spelled with that body's
/// type parameters, so it only names an instantiation once the enclosing body
/// is itself instantiated. Discovery is therefore a worklist: seed it with the
/// calls of bodies that are lowered as written (non-generic functions, and
/// methods of generic blocks under each block instantiation), then expand each
/// discovered instantiation's body through its own substitutions until no new
/// instantiation appears.
///
/// A generic function nothing calls concretely has no entry, and is then not
/// emitted at all - the same rule a generic struct follows.
pub(crate) fn function_instantiations(
    input: &CodegenInput<'_>,
    blocks: &HashMap<ItemId, Vec<ImplInstantiation>>,
) -> HashMap<ItemId, Vec<ImplInstantiation>> {
    let calls = symbolic_calls(input);
    let mut functions: HashMap<ItemId, Vec<ImplInstantiation>> = HashMap::new();
    let mut queue: VecDeque<ImplInstantiation> = VecDeque::new();

    for (owner, body_calls) in &calls {
        match *owner {
            // A non-generic body is lowered once, so its calls are concrete as
            // spelled.
            BodyOwner::Item(item_id) if generic_function(input, item_id).is_none() => {
                for call in body_calls {
                    let Some(instantiation) = concrete_instantiation(
                        input,
                        call.callee,
                        &call.type_arguments,
                        &call.length_arguments,
                    ) else {
                        continue;
                    };
                    enqueue_new(&mut functions, &mut queue, instantiation);
                }
            }
            // A method of a generic block is lowered once per block
            // instantiation: its body's calls are read through that
            // instantiation's substitutions.
            BodyOwner::ImplMethod { item, .. } | BodyOwner::ExtendMethod { item, .. } => {
                let Some(block_instantiations) = blocks.get(&item) else {
                    continue;
                };
                for block_instantiation in block_instantiations {
                    for call in body_calls {
                        let Some(instantiation) = substitute_call(input, call, block_instantiation)
                        else {
                            continue;
                        };
                        enqueue_new(&mut functions, &mut queue, instantiation);
                    }
                }
            }
            _ => {}
        }
    }

    while let Some(instantiation) = queue.pop_front() {
        let Some(body) = input
            .mir
            .body_for_owner(BodyOwner::Item(instantiation.item_id))
        else {
            continue;
        };
        let Some(body_calls) = calls.get(&body.owner) else {
            continue;
        };
        for call in body_calls {
            let Some(next) = substitute_call(input, call, &instantiation) else {
                continue;
            };
            enqueue_new(&mut functions, &mut queue, next);
        }
    }

    for instantiations in functions.values_mut() {
        instantiations.sort_by_cached_key(|instantiation| {
            let mut key = instantiation
                .args()
                .iter()
                .map(crate::naming::ty_symbol_component)
                .collect::<Vec<_>>();
            // 长度实参接在类型实参之后排序，没有长度参数的实例顺序与原来一致。
            key.extend(
                instantiation
                    .length_args
                    .iter()
                    .map(crate::naming::length_symbol_component),
            );
            key
        });
    }

    functions
}

/// The declaration of a free function that still declares generics.
fn generic_function<'a>(input: &'a CodegenInput<'_>, item_id: ItemId) -> Option<&'a hir::Function> {
    let ItemKind::Function(function) = &input.hir.item(item_id).kind else {
        return None;
    };
    if function.generics.is_empty() {
        return None;
    }
    Some(function)
}

/// Bind a block's generic parameters from one instantiation of its target type.
fn instantiation_from_target(
    module: &hir::Module,
    resolution: &ResolutionMap,
    item_id: ItemId,
    generics: &[hir::GenericParam],
    target_ty: &Ty,
    target_args: &[Ty],
    target_args_concrete: &[Ty],
) -> Option<ImplInstantiation> {
    if target_args.len() != target_args_concrete.len() || target_args.len() != generics.len() {
        return None;
    }
    let mut substitutions = BTreeMap::new();
    let mut bound_args = Vec::new();
    for (declared, concrete) in target_args.iter().zip(target_args_concrete.iter()) {
        let Ty::Generic(name) = declared else {
            // A block that pins a type argument, e.g. `impl Pair[Int]`, cannot be
            // generic in it; only the plain generic form is an instantiation source.
            return None;
        };
        substitutions.insert(name.clone(), concrete.clone());
        bound_args.push(concrete.clone());
    }
    if substitutions
        .values()
        .any(|concrete| matches!(concrete, Ty::Generic(_) | Ty::Unknown))
    {
        return None;
    }
    let receiver_ty = crate::layout::substitute_generic_names(target_ty, &substitutions);
    let _ = (module, resolution);
    Some(ImplInstantiation {
        item_id,
        substitutions,
        args: bound_args,
        receiver_ty: Some(receiver_ty),
        lengths: BTreeMap::new(),
        length_args: Vec::new(),
    })
}

fn collect_from_ty(ty: &Ty, instantiations: &mut HashMap<ItemId, Vec<Vec<Ty>>>) {
    match ty {
        Ty::Item { item_id, args, .. } => {
            push_instantiation(*item_id, args, instantiations);
            for arg in args {
                collect_from_ty(arg, instantiations);
            }
        }
        Ty::Import { args, .. } | Ty::Named { args, .. } => {
            for arg in args {
                collect_from_ty(arg, instantiations);
            }
        }
        Ty::Array { element, .. } => collect_from_ty(element, instantiations),
        Ty::Pointer { inner, .. } | Ty::TaskHandle(inner) => collect_from_ty(inner, instantiations),
        Ty::Tuple(items) => {
            for item in items {
                collect_from_ty(item, instantiations);
            }
        }
        Ty::Callable { params, ret } => {
            for param in params {
                collect_from_ty(param, instantiations);
            }
            collect_from_ty(ret, instantiations);
        }
        Ty::Unknown | Ty::Builtin(_) | Ty::Generic(_) => {}
    }
}

fn push_instantiation(
    item_id: ItemId,
    args: &[Ty],
    instantiations: &mut HashMap<ItemId, Vec<Vec<Ty>>>,
) {
    // Only a type that actually declares generics can be instantiated; a plain
    // struct's arguments are always empty and needs no per-instantiation body.
    if args.is_empty() || args.iter().any(is_unresolved) {
        return;
    }
    let entry = instantiations.entry(item_id).or_default();
    if entry.iter().any(|existing| existing == args) {
        return;
    }
    entry.push(args.to_vec());
}

/// A `Ty::Generic` that survived typeck is not an instantiation, it is "unknown".
fn is_unresolved(ty: &Ty) -> bool {
    match ty {
        Ty::Generic(_) | Ty::Unknown => true,
        Ty::Array { element, .. } => is_unresolved(element),
        Ty::Pointer { inner, .. } | Ty::TaskHandle(inner) => is_unresolved(inner),
        Ty::Tuple(items) => items.iter().any(is_unresolved),
        Ty::Item { args, .. } | Ty::Import { args, .. } | Ty::Named { args, .. } => {
            args.iter().any(is_unresolved)
        }
        Ty::Callable { params, ret } => params.iter().any(is_unresolved) || is_unresolved(ret),
        Ty::Builtin(_) => false,
    }
}
