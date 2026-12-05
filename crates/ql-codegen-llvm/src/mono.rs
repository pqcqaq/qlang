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
use ql_typeck::{Ty, lower_type};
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
        let generics = match &input.hir.item(item_id).kind {
            ItemKind::Impl(impl_block) if !impl_block.generics.is_empty() => &impl_block.generics,
            ItemKind::Extend(extend_block) if !extend_block.generics.is_empty() => {
                &extend_block.generics
            }
            _ => continue,
        };
        let target = match &input.hir.item(item_id).kind {
            ItemKind::Impl(impl_block) => impl_block.target,
            ItemKind::Extend(extend_block) => extend_block.target,
            _ => continue,
        };
        let target_ty = lower_type(input.hir, input.resolution, target);
        let Ty::Item {
            item_id: target_item,
            args,
            ..
        } = &target_ty
        else {
            continue;
        };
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
            if entry
                .iter()
                .any(|existing| existing.substitutions == instantiation.substitutions)
            {
                continue;
            }
            entry.push(instantiation);
        }
    }

    blocks
}

/// One direct call of a generic function, spelled in the terms of the body that
/// makes it.
struct SymbolicCall {
    callee: ItemId,
    type_arguments: Vec<Ty>,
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
                    ..
                } = value
                else {
                    continue;
                };
                if type_arguments.is_empty() {
                    continue;
                }
                let mir::Operand::Constant(mir::Constant::Function { function, .. }) = callee else {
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
) -> Option<ImplInstantiation> {
    let function_item = generic_function(input, item_id)?;
    if type_arguments.len() != function_item.generics.len() {
        return None;
    }
    let mut substitutions = BTreeMap::new();
    for (parameter, argument) in function_item.generics.iter().zip(type_arguments) {
        if is_unresolved(argument) {
            return None;
        }
        substitutions.insert(parameter.name.clone(), argument.clone());
    }
    Some(ImplInstantiation {
        item_id,
        substitutions,
        args: type_arguments.to_vec(),
        receiver_ty: None,
    })
}

/// Read a body's call in the terms of one instantiation of the enclosing body.
fn substitute_call(
    input: &CodegenInput<'_>,
    call: &SymbolicCall,
    substitutions: &BTreeMap<String, Ty>,
) -> Option<ImplInstantiation> {
    let type_arguments = call
        .type_arguments
        .iter()
        .map(|argument| crate::layout::substitute_generic_names(argument, substitutions))
        .collect::<Vec<_>>();
    concrete_instantiation(input, call.callee, &type_arguments)
}

fn enqueue_new(
    functions: &mut HashMap<ItemId, Vec<ImplInstantiation>>,
    queue: &mut VecDeque<ImplInstantiation>,
    instantiation: ImplInstantiation,
) {
    let entry = functions.entry(instantiation.item_id).or_default();
    if entry
        .iter()
        .any(|existing| existing.substitutions == instantiation.substitutions)
    {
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
                    let Some(instantiation) =
                        concrete_instantiation(input, call.callee, &call.type_arguments)
                    else {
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
                        let Some(instantiation) =
                            substitute_call(input, call, &block_instantiation.substitutions)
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
            let Some(next) = substitute_call(input, call, &instantiation.substitutions) else {
                continue;
            };
            enqueue_new(&mut functions, &mut queue, next);
        }
    }

    for instantiations in functions.values_mut() {
        instantiations.sort_by_cached_key(|instantiation| {
            instantiation
                .args()
                .iter()
                .map(crate::naming::ty_symbol_component)
                .collect::<Vec<_>>()
        });
    }

    functions
}

/// The declaration of a free function that still declares generics.
fn generic_function<'a>(
    input: &'a CodegenInput<'_>,
    item_id: ItemId,
) -> Option<&'a hir::Function> {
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
