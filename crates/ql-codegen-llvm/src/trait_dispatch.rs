//! Static dispatch of single-package generic trait calls.
//!
//! RFC `docs/design/trait-mechanism.md` §5 asks for a bound call inside a
//! generic body (`fn shout[T: Named](value: T) { value.name() }`) to be resolved
//! to the concrete method of the type that instantiation is lowered for, so the
//! call stays direct: no vtable, no indirect call, no extra symbol.
//!
//! 这个解析不能像 RFC 字面写的那样放在 MIR lowering：泛型体在 MIR 里只 lower
//! 一次，receiver 的类型是符号化的 `Ty::Generic`；具体类型只有 codegen 在逐
//! 实例化 lowering 时才知道。所以解析落在这里：codegen 已知某个实例化的
//! substitutions、以及该 body 的局部类型（`seed_local_types`）时，就能还原
//! receiver 的具体类型，再把 `FunctionRef::TraitMethod` 换成具体的
//! `ImplMethod` / `ExtendMethod`。`FunctionRef` 的形状、ABI 与符号都不变。
//!
//! §5.6 的默认方法是特例：CLI 在 typeck 之前把 trait 里的默认方法复制成
//! `extend Type`（`crates/ql-cli/src/trait_default_method_forwarders.rs`），
//! 没有 impl 级实现。因此查找顺序与 typeck 的 `select_member_target` 一致：
//! 先找 impl 里的实现，再找 extend 里的副本，两者都按「方法名 + 目标类型」匹配。

use ql_hir::{self as hir, FunctionRef, ItemId, ItemKind, TypeId};
use ql_resolve::ResolutionMap;
use ql_typeck::{Ty, lower_type, match_block_target, target_generic_names};
use std::collections::HashMap;

use crate::mono::ImplInstantiation;

/// Whether a block's methods are lowered once per instantiation of its target.
///
/// 这是 emitter 与 dispatch 解析共用的判据：泛型块的方法体在 MIR 里只有一份
/// 符号化模板，具体 receiver 类型必须来自 `impl_instantiations`。
pub(crate) fn block_is_generic(
    module: &hir::Module,
    resolution: &ResolutionMap,
    item: ItemId,
) -> bool {
    match &module.item(item).kind {
        ItemKind::Impl(impl_block) => !impl_block.generics.is_empty(),
        ItemKind::Extend(extend_block) => {
            if !extend_block.generics.is_empty() {
                return true;
            }
            // 隐式泛型（`extend [T; N]`）没有写在泛型列表里，只能从目标
            // 类型本身读：只要目标里出现泛型名，这个块就按实例化发射。
            let target = lower_type(module, resolution, extend_block.target);
            let (type_names, length_names) = target_generic_names(&target);
            !type_names.is_empty() || !length_names.is_empty()
        }
        _ => false,
    }
}

/// Resolve one bound method call to the concrete method it dispatches to.
///
/// Returns `Some(function)` when the call can stay a direct call. A non-bound
/// `FunctionRef` is returned unchanged, so callers can apply this
/// unconditionally. `None` means the backend cannot statically decide the
/// target (for example a generic `impl` block this module never instantiates);
/// the caller then keeps the existing unsupported-construct diagnostics.
pub(crate) fn resolve_bound_method(
    module: &hir::Module,
    resolution: &ResolutionMap,
    impl_instantiations: &HashMap<ItemId, Vec<ImplInstantiation>>,
    function: FunctionRef,
    receiver_ty: &Ty,
) -> Option<FunctionRef> {
    let FunctionRef::TraitMethod { item, .. } = function else {
        return Some(function);
    };
    if receiver_ty.contains_unresolved() {
        return None;
    }
    let name = module.function(function).name.as_str();

    // 与 typeck 的 `select_member_target` 顺序一致：impl 里的实现优先，
    // extend 里的方法（含 §5.6 默认方法 forwarder 的副本）兜底。
    for item_id in &module.items {
        let ItemKind::Impl(impl_block) = &module.item(*item_id).kind else {
            continue;
        };
        let Some(trait_ty) = impl_block.trait_ty else {
            continue;
        };
        if !implements_trait(module, resolution, trait_ty, item) {
            continue;
        }
        let Some(index) = method_index(&impl_block.methods, name) else {
            continue;
        };
        if block_target_matches(
            module,
            resolution,
            impl_instantiations,
            *item_id,
            impl_block.target,
            receiver_ty,
        ) {
            return Some(FunctionRef::ImplMethod {
                item: *item_id,
                index,
            });
        }
    }

    for item_id in &module.items {
        let ItemKind::Extend(extend_block) = &module.item(*item_id).kind else {
            continue;
        };
        let Some(index) = method_index(&extend_block.methods, name) else {
            continue;
        };
        if block_target_matches(
            module,
            resolution,
            impl_instantiations,
            *item_id,
            extend_block.target,
            receiver_ty,
        ) {
            return Some(FunctionRef::ExtendMethod {
                item: *item_id,
                index,
            });
        }
    }

    None
}

fn implements_trait(
    module: &hir::Module,
    resolution: &ResolutionMap,
    trait_ty: TypeId,
    trait_item: ItemId,
) -> bool {
    matches!(
        lower_type(module, resolution, trait_ty),
        Ty::Item { item_id, .. } if item_id == trait_item
    )
}

fn method_index(methods: &[hir::Function], name: &str) -> Option<usize> {
    methods.iter().position(|method| method.name == name)
}

/// Whether `receiver_ty` is the target type of `item`'s block, taking the
/// block's instantiation into account.
fn block_target_matches(
    module: &hir::Module,
    resolution: &ResolutionMap,
    impl_instantiations: &HashMap<ItemId, Vec<ImplInstantiation>>,
    item: ItemId,
    target: TypeId,
    receiver_ty: &Ty,
) -> bool {
    let target = lower_type(module, resolution, target);
    if match_block_target(&target, receiver_ty).is_none() {
        return false;
    }
    if !block_is_generic(module, resolution, item) {
        return true;
    }
    // 泛型块的方法体按实例化发射，所以只有确实存在这个 receiver 类型的
    // 实例化时，调用点才有实体可以调用；否则交给既有诊断报错。
    impl_instantiations
        .get(&item)
        .is_some_and(|instantiations| {
            instantiations.iter().any(|instantiation| {
                instantiation
                    .receiver_ty
                    .as_ref()
                    .is_some_and(|instantiated| {
                        instantiated == receiver_ty
                            || match_block_target(instantiated, receiver_ty).is_some()
                    })
            })
        })
}
