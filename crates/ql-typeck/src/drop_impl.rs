//! The compiler-known `Drop` trait: shape checks and the drop glue table.
//!
//! `Drop` is not declared by any package. It is a name the compiler owns, so it
//! resolves without a declaration and cannot be redeclared. This module validates
//! every `impl Drop for X` and records, per target item, the [`MethodTarget`] of
//! its `drop` method, so later stages can call the destructor by id instead of by
//! name (`Drop::drop` deliberately does not participate in method lookup).

use std::collections::{BTreeMap, HashMap, HashSet};

use ql_ast::{Path, ReceiverKind};
use ql_diagnostics::{Diagnostic, Label};
use ql_hir::{ExprId, Function, ItemId, ItemKind, Module, Param, TypeId, TypeKind, VariantFields};
use ql_resolve::{BuiltinType, ResolutionMap};
use ql_span::Span;

use crate::checker::{MemberTarget, MethodTarget};
use crate::types::{Ty, TyArrayLen, item_display_name, lower_type, substitute_generic_ty};

/// Name of the compiler-known trait that marks a type as having a destructor.
pub(crate) const DROP_TRAIT_NAME: &str = "Drop";

/// Name of the one method a `Drop` implementation may declare.
pub(crate) const DROP_METHOD_NAME: &str = "drop";

/// What identifies one destructor: the targeted item and its type arguments.
///
/// `impl Drop for Holder[Int]` and `impl Drop for Holder[Bool]` are two
/// destructors of one item, so the item alone does not name one.
type DropKey = (ItemId, Vec<Ty>);

/// The type arguments `target_ty` carries, which complete its destructor key.
fn destructor_args(target_ty: &Ty) -> Vec<Ty> {
    match target_ty {
        Ty::Item { args, .. } => args.clone(),
        _ => Vec::new(),
    }
}

/// One statically known step into a value, starting at the value's local.
///
/// A path names an owning leaf: the smallest sub-value a destructor call can be
/// scheduled for. `Pair { first: Leaf, second: Leaf }` has two leaves,
/// `[Leaf; 2]` has two leaves, and `Leaf` itself (a type with its own `Drop`)
/// is a leaf at the root. Every part of a path is known at compile time; a
/// value only gets leaf paths when all of its offsets are static, because a
/// runtime index cannot name which flag guards which sub-value.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum StaticPath {
    /// A named field of a struct.
    Field(String),
    /// A tuple element or fixed-length array element, by constant position.
    ///
    /// MIR spells both as `ProjectionElem::Index` with an integer constant, so
    /// one variant keeps the leaf path and the lowered projection in sync.
    ConstIndex(u64),
}

/// The most owning leaves a single value may expose.
///
/// Past this bound a value keeps one whole-value destructor instead of one
/// flag per leaf: the code size of per-leaf tracking grows with the number of
/// leaves, and a value with more descendants than this is better destroyed in
/// one call. The borrow checker and the lowering share this limit, so a move
/// that the checker allows always has a flag to clear.
pub const MAX_PARTIAL_LEAVES: usize = 32;

/// Record one owning leaf, unless the value already has the maximum.
///
/// Returns `false` when the bound is exceeded, which makes the whole walk fall
/// back to a single whole-value destructor.
fn push_owning_leaf(leaves: &mut Vec<(Vec<StaticPath>, Ty)>, path: &[StaticPath], ty: &Ty) -> bool {
    if leaves.len() >= MAX_PARTIAL_LEAVES {
        return false;
    }
    leaves.push((path.to_vec(), ty.clone()));
    true
}

/// Every `impl Drop for X` in the module, keyed by the item the impl targets
/// together with that item's type arguments.
///
/// The arguments are part of the key because a destructor destroys the type it
/// is declared for: `impl Drop for Holder[Int]` describes how to destroy a
/// `Holder[Int]`, and hands a `Holder[Bool]`'s bytes to a body that writes
/// them as an `i64` if it is allowed to answer for one. A generic
/// `impl[T] Drop for Holder[T]` is only a template, so its concrete targets are
/// resolved from the types the program actually names and stored in `targets`
/// like any other destructor.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DropImpls {
    targets: HashMap<(ItemId, Vec<Ty>), MethodTarget>,
    /// The fields of every aggregate declaration, with its type parameters still
    /// named. A declaration owns something through its fields, so this is what
    /// makes `struct Wrapper { file: File }` droppable and, once substituted,
    /// what makes `struct Holder[T] { value: T }` droppable at `Holder[File]`.
    declarations: HashMap<ItemId, DeclarationGlue>,
    /// Struct fields with their names kept, so [`Self::owning_leaf_paths`] can
    /// name a leaf as `field.subfield` the way the MIR projection does.
    struct_fields: HashMap<ItemId, Vec<(String, Ty)>>,
    /// Which declaring items are enums. An enum payload is not dropped at all
    /// today (a later slice owns that), so an enum value keeps one whole-value
    /// destructor instead of exposing its payload as leaves.
    enum_items: HashSet<ItemId>,
    /// The generic `impl Drop`s before their type arguments are pinned, in
    /// declaration order. They provide a destructor for the concrete types
    /// resolved into `targets`, not for a type parameter.
    generic_targets: Vec<GenericDropTarget>,
    /// S1b 归一表：本地聚合名 → 条目。
    ///
    /// 桥接把依赖的 `struct`/`enum`（以及字段、枚举 payload 里出现的聚合）
    /// 复制成消费方的本地声明，但签名和落盘类型里仍可能保留带包前缀的拼写
    /// （`probe.p1dep.Leaf`）。同一个声明因此在 `Ty` 里出现两种拼写：
    /// 本地 `Ty::Item` 和 `Ty::Import{path:"probe.p1dep.Leaf"}`。这张表是
    /// `needs_drop`、析构目标查找与 codegen `destructor_for` 共用的唯一
    /// 归一依据——三者都先查表，才不会再出现“一处认出、另一处认不出”
    /// （a18/p22/p23 的根因）。
    aggregate_names: HashMap<String, ItemId>,
}

/// The field types of one declaration, for the transitive `needs_drop` question.
#[derive(Clone, Debug, PartialEq, Eq)]
struct DeclarationGlue {
    /// The declaration's type parameters, in order, so arguments can be pinned.
    generics: Vec<String>,
    /// Struct fields, or every enum variant's payload fields.
    fields: Vec<Ty>,
}

/// One generic `impl Drop for Item[T]`, waiting for a concrete instantiation.
#[derive(Clone, Debug, PartialEq, Eq)]
struct GenericDropTarget {
    item_id: ItemId,
    /// The implementation's type parameters, all of which the target must name.
    generics: Vec<String>,
    /// The target's type arguments as written, e.g. `[T]`.
    pattern_args: Vec<Ty>,
    target: MethodTarget,
    /// The `impl` block's span, so a second template for the same declaration can
    /// point at the first one.
    span: Span,
}

impl DropImpls {
    fn insert(&mut self, item_id: ItemId, args: Vec<Ty>, target: MethodTarget) {
        self.targets.insert((item_id, args), target);
    }

    /// Record the field types of every declaration, so `needs_drop` can answer
    /// for an aggregate that declares no destructor of its own.
    ///
    /// This is a property of the declaration, so it holds for every
    /// instantiation: `struct Holder[T] { file: File, tag: T }` owns a file
    /// whatever `T` is. An `impl Drop` is not a property of the declaration but
    /// of one type, so it is kept in `targets` instead.
    fn collect_declarations(&mut self, module: &Module, resolution: &ResolutionMap) {
        self.declarations.clear();
        self.struct_fields.clear();
        self.enum_items.clear();
        self.aggregate_names.clear();
        for &item_id in &module.items {
            let (generics, fields) = match &module.item(item_id).kind {
                ItemKind::Struct(struct_decl) => {
                    self.aggregate_names
                        .insert(struct_decl.name.clone(), item_id);
                    let generics = struct_decl
                        .generics
                        .iter()
                        .map(|generic| generic.name.clone())
                        .collect::<Vec<_>>();
                    let fields = struct_decl
                        .fields
                        .iter()
                        .map(|field| (field.name.clone(), lower_type(module, resolution, field.ty)))
                        .collect::<Vec<_>>();
                    self.struct_fields.insert(item_id, fields.clone());
                    (
                        generics,
                        fields.into_iter().map(|(_, ty)| ty).collect::<Vec<_>>(),
                    )
                }
                ItemKind::Enum(enum_decl) => {
                    self.enum_items.insert(item_id);
                    self.aggregate_names.insert(enum_decl.name.clone(), item_id);
                    let mut fields = Vec::new();
                    for variant in &enum_decl.variants {
                        match &variant.fields {
                            VariantFields::Struct(variant_fields) => fields.extend(
                                variant_fields
                                    .iter()
                                    .map(|field| lower_type(module, resolution, field.ty)),
                            ),
                            VariantFields::Tuple(items) => fields.extend(
                                items
                                    .iter()
                                    .map(|&item| lower_type(module, resolution, item)),
                            ),
                            VariantFields::Unit => {}
                        }
                    }
                    (
                        enum_decl
                            .generics
                            .iter()
                            .map(|generic| generic.name.clone())
                            .collect::<Vec<_>>(),
                        fields,
                    )
                }
                _ => continue,
            };
            self.declarations
                .insert(item_id, DeclarationGlue { generics, fields });
        }
    }

    /// The substitution pinning `item_id`'s type parameters to `args`.
    fn substitutions(&self, item_id: ItemId, args: &[Ty]) -> Option<BTreeMap<String, Ty>> {
        let declaration = self.declarations.get(&item_id)?;
        if declaration.generics.len() != args.len() {
            return None;
        }
        Some(
            declaration
                .generics
                .iter()
                .cloned()
                .zip(args.iter().cloned())
                .collect(),
        )
    }

    /// S1b：把一个带包前缀的类型拼写归一成桥接后的本地聚合类型。
    ///
    /// `Ty::Import`（单段裸导入未解析时）与 `Ty::Named`（多段限定名）都可能
    /// 写成 `probe.p1dep.Leaf`，而桥接复制到消费方的声明是本地 `Leaf`。
    /// 按最后一段名字查 [`Self::aggregate_names`]：桥接保证同名本地声明就是
    /// 该依赖声明的副本。类型实参递归归一，`Splat[dep.Leaf]` 与
    /// `Splat[Leaf]` 才会落到同一个析构键上。查不到的拼写原样保留，交给上层
    /// 报“没有可达的析构实现”。
    pub fn canonical_ty(&self, ty: &Ty) -> Ty {
        match ty {
            Ty::Item {
                item_id,
                name,
                args,
            } => Ty::Item {
                item_id: *item_id,
                name: name.clone(),
                args: args.iter().map(|arg| self.canonical_ty(arg)).collect(),
            },
            Ty::Import { path, args } => self.canonical_path_ty(path, args, false),
            Ty::Named { path, args } => self.canonical_path_ty(path, args, true),
            Ty::Array { element, len } => Ty::Array {
                element: Box::new(self.canonical_ty(element)),
                len: len.clone(),
            },
            Ty::Tuple(items) => Ty::Tuple(items.iter().map(|item| self.canonical_ty(item)).collect()),
            Ty::Pointer { is_const, inner } => Ty::Pointer {
                is_const: *is_const,
                inner: Box::new(self.canonical_ty(inner)),
            },
            Ty::TaskHandle(inner) => Ty::TaskHandle(Box::new(self.canonical_ty(inner))),
            Ty::Callable { params, ret } => Ty::Callable {
                params: params.iter().map(|param| self.canonical_ty(param)).collect(),
                ret: Box::new(self.canonical_ty(ret)),
            },
            Ty::Generic(_) | Ty::Builtin(_) | Ty::Unknown => ty.clone(),
        }
    }

    fn canonical_path_ty(&self, path: &str, args: &[Ty], named: bool) -> Ty {
        let args = args
            .iter()
            .map(|arg| self.canonical_ty(arg))
            .collect::<Vec<_>>();
        let last = path.rsplit('.').next().unwrap_or(path);
        if let Some(&item_id) = self.aggregate_names.get(last) {
            return Ty::Item {
                item_id,
                name: last.to_owned(),
                args,
            };
        }
        if named {
            Ty::Named {
                path: path.to_owned(),
                args,
            }
        } else {
            Ty::Import {
                path: path.to_owned(),
                args,
            }
        }
    }

    /// The field kinds of one declaration, with `item_id`'s type parameters
    /// pinned to `args`, for the S1b/S1d recursive glue questions.
    fn pinned_fields(&self, item_id: ItemId, args: &[Ty]) -> Option<Vec<Ty>> {
        let substitutions = self.substitutions(item_id, args)?;
        Some(
            self.declarations[&item_id]
                .fields
                .iter()
                .map(|field| substitute_generic_ty(field.clone(), &substitutions))
                .collect(),
        )
    }

    /// Whether `item_id` declares an `impl Drop` for any type arguments.
    pub fn contains_item(&self, item_id: ItemId) -> bool {
        self.targets
            .keys()
            .any(|(candidate, _)| *candidate == item_id)
            || self
                .generic_targets
                .iter()
                .any(|generic| generic.item_id == item_id)
    }

    /// Whether `ty` owns something, so leaving a scope must destroy it.
    ///
    /// This is the transitive question, not "does the type declare a
    /// destructor": `struct Wrapper { file: File }` owns a file even with no
    /// `impl Drop` of its own, because its field does. A local of such a type
    /// is dropped field by field at scope exit.
    pub fn contains_ty(&self, ty: &Ty) -> bool {
        self.needs_drop(ty)
    }

    /// Whether `ty` owns something, so a value of it must be destroyed.
    ///
    /// An array or tuple owns whatever its elements own, so a local of one is
    /// destroyed element by element. An array of unknown length has no layout to
    /// walk, so it claims nothing.
    pub fn needs_drop(&self, ty: &Ty) -> bool {
        self.needs_drop_inner(ty, &mut HashSet::new())
    }

    fn needs_drop_inner(&self, ty: &Ty, visiting: &mut HashSet<ItemId>) -> bool {
        // S1b：先做跨包拼写归一。桥接复制到消费方的声明是本地 `Leaf`，
        // 而签名/落盘类型里仍可能是 `probe.p1dep.Leaf`；不归一就会在这里
        // 落到 `_ => false`，让依赖泛型、枚举 payload、数组元素里的所有者
        // 被静默当成“无需析构”（p22/p23/a18 的根因）。
        let ty = self.canonical_ty(ty);
        let ty = &ty;
        match ty {
            Ty::Item { item_id, args, .. } => {
                if self.targets.contains_key(&(*item_id, args.clone())) {
                    return true;
                }
                if self.generic_target(*item_id, args).is_some() {
                    return true;
                }
                if !visiting.insert(*item_id) {
                    // Declarations cannot contain themselves by value, so a cycle
                    // here means a poisoned table; claiming "no drop" is safe
                    // because a real owner was already found on the way down.
                    return false;
                }
                let owns = self
                    .substitutions(*item_id, args)
                    .map(|substitutions| {
                        self.declarations[item_id].fields.iter().any(|field| {
                            self.needs_drop_inner(
                                &substitute_generic_ty(field.clone(), &substitutions),
                                visiting,
                            )
                        })
                    })
                    .unwrap_or(false);
                visiting.remove(item_id);
                owns
            }
            Ty::Array { element, len } => {
                len.as_known().is_some() && self.needs_drop_inner(element, visiting)
            }
            Ty::Tuple(items) => items
                .iter()
                .any(|item| self.needs_drop_inner(item, visiting)),
            // P2a：闭包值持有一段堆分配的捕获 env（无捕获时为 null），
            // 因此它是所有者，作用域出口要 `free(env)`。值本身 affine：move 清
            // drop flag，所以每个 env 只释放一次。
            Ty::Callable { .. } => true,
            _ => false,
        }
    }

    /// P2b2a：`ty` 能否按位复制进闭包环境，且复制后不产生任何所有权义务。
    ///
    /// 这是 [`Self::needs_drop`] 的补充问句（不析构 + 可安全复制）：算量类型
    /// 与 `Bool`/`Char` 直接可复制；定长数组、元组按元素递归；没有 `impl Drop`
    /// 且替换类型实参后每个字段都是 copy-like 的 struct 也算 copy-like。
    /// 拥有型（`String`/`TaskHandle`）、借用型（指针）、自带 `env` 所有权的
    /// `Callable`、枚举 payload、别名与未知类型一律保守判否：前两类要走 P2b2
    /// 的拥有型捕获，后三类留给后续 slice。
    pub fn is_copy_like_capture_ty(&self, ty: &Ty) -> bool {
        self.is_copy_like_capture_ty_inner(ty, &mut HashSet::new())
    }

    fn is_copy_like_capture_ty_inner(&self, ty: &Ty, visiting: &mut HashSet<ItemId>) -> bool {
        // S1b：与 needs_drop 共用同一张归一表，否则“能否按位复制”会和
        // “是否需要析构”对同一个值给出矛盾答案。
        let ty = self.canonical_ty(ty);
        let ty = &ty;
        match ty {
            Ty::Builtin(BuiltinType::Bool) | Ty::Builtin(BuiltinType::Char) => true,
            Ty::Builtin(_) => ty.is_numeric(),
            Ty::Array { element, len } => {
                // 长度未知的数组没有静态布局，不能按位复制。
                len.as_known().is_some()
                    && self.is_copy_like_capture_ty_inner(element, visiting)
            }
            Ty::Tuple(items) => items
                .iter()
                .all(|item| self.is_copy_like_capture_ty_inner(item, visiting)),
            Ty::Item { item_id, args, .. } => {
                if self.enum_items.contains(item_id) || self.needs_drop(ty) {
                    return false;
                }
                if !visiting.insert(*item_id) {
                    // 声明不可能按值包含自己；出现环说明表被污染，保守判否。
                    return false;
                }
                let copy_like = self
                    .substitutions(*item_id, args)
                    .and_then(|substitutions| {
                        self.struct_fields.get(item_id).map(|fields| {
                            fields.iter().all(|(_, field)| {
                                self.is_copy_like_capture_ty_inner(
                                    &substitute_generic_ty(field.clone(), &substitutions),
                                    visiting,
                                )
                            })
                        })
                    })
                    .unwrap_or(false);
                visiting.remove(item_id);
                copy_like
            }
            _ => false,
        }
    }

    /// The owning leaves of `ty`, each with the static path that names it.
    ///
    /// A leaf is where a destructor call can be scheduled: a type that declares
    /// `Drop` itself, a callable (whose captured environment it frees), or a
    /// type parameter / otherwise opaque owner that must be destroyed whole.
    /// Aggregates without a destructor of their own are walked through their
    /// fields, tuple elements and fixed-array elements.
    ///
    /// `None` means "this value cannot be tracked by leaves": it is an enum
    /// (payload dropping is a different slice), an array whose length is not
    /// known at compile time, or a value with more than [`MAX_PARTIAL_LEAVES`]
    /// leaves. The caller keeps a single whole-value destructor for it, which is
    /// exactly the behaviour before per-leaf tracking existed.
    pub fn owning_leaf_paths(&self, ty: &Ty) -> Option<Vec<(Vec<StaticPath>, Ty)>> {
        let mut leaves = Vec::new();
        if self.collect_owning_leaves(ty, &mut Vec::new(), &mut leaves, &mut HashSet::new()) {
            Some(leaves)
        } else {
            None
        }
    }

    fn collect_owning_leaves(
        &self,
        ty: &Ty,
        path: &mut Vec<StaticPath>,
        leaves: &mut Vec<(Vec<StaticPath>, Ty)>,
        visiting: &mut HashSet<ItemId>,
    ) -> bool {
        // S1b：叶子切分和 needs_drop 用同一套归一，跨包拼写的聚合才会被
        // 拆成字段叶子，而不是当作一个“没有析构”的不透明值跳过。
        let ty = self.canonical_ty(ty);
        let ty = &ty;
        // A destructor of its own is never subdivided: the destructor decides
        // what it owns, and the fields are destroyed from inside it.
        if self.method(ty).is_some() {
            return push_owning_leaf(leaves, path, ty);
        }
        match ty {
            Ty::Item { item_id, args, .. } => {
                if self.enum_items.contains(item_id) {
                    return false;
                }
                let Some(fields) = self.struct_fields.get(item_id) else {
                    return self.push_or_skip_opaque(ty, path, leaves);
                };
                if !self.needs_drop_inner(ty, &mut HashSet::new()) && !ty.contains_generic() {
                    return true;
                }
                let Some(substitutions) = self.substitutions(*item_id, args) else {
                    return self.push_or_skip_opaque(ty, path, leaves);
                };
                if !visiting.insert(*item_id) {
                    // Declarations cannot contain themselves by value; a cycle
                    // here is a poisoned table, and claiming the whole value is
                    // one leaf keeps every byte destroyed exactly once.
                    return push_owning_leaf(leaves, path, ty);
                }
                for (name, field_ty) in fields {
                    let field_ty = substitute_generic_ty(field_ty.clone(), &substitutions);
                    path.push(StaticPath::Field(name.clone()));
                    if !self.collect_owning_leaves(&field_ty, path, leaves, visiting) {
                        visiting.remove(item_id);
                        return false;
                    }
                    path.pop();
                }
                visiting.remove(item_id);
                true
            }
            Ty::Array { element, len } => {
                if !self.needs_drop_inner(element, &mut HashSet::new())
                    && !element.contains_generic()
                {
                    return true;
                }
                let Some(length) = len.as_known() else {
                    return false;
                };
                for index in 0..length {
                    path.push(StaticPath::ConstIndex(index as u64));
                    if !self.collect_owning_leaves(element, path, leaves, visiting) {
                        return false;
                    }
                    path.pop();
                }
                true
            }
            Ty::Tuple(items) => {
                if !items.iter().any(|item| {
                    self.needs_drop_inner(item, &mut HashSet::new()) || item.contains_generic()
                }) {
                    return true;
                }
                for (index, item) in items.iter().enumerate() {
                    path.push(StaticPath::ConstIndex(index as u64));
                    if !self.collect_owning_leaves(item, path, leaves, visiting) {
                        return false;
                    }
                    path.pop();
                }
                true
            }
            _ => self.push_or_skip_opaque(ty, path, leaves),
        }
    }

    /// Push `ty` as one leaf when it owns something, or report that it owns
    /// nothing (`true`, no leaf) without failing the walk.
    fn push_or_skip_opaque(
        &self,
        ty: &Ty,
        path: &[StaticPath],
        leaves: &mut Vec<(Vec<StaticPath>, Ty)>,
    ) -> bool {
        if self.needs_drop_inner(ty, &mut HashSet::new()) || ty.contains_generic() {
            push_owning_leaf(leaves, path, ty)
        } else {
            true
        }
    }

    /// The `drop` method `ty` declares itself, if it declares one **for that
    /// very type**.
    ///
    /// The match is exact on the type arguments: `impl Drop for Holder[Int]` is
    /// the destructor of `Holder[Int]` and of nothing else, so a `Holder[Bool]`
    /// has no destructor and is destroyed field by field instead. A generic
    /// `impl[T] Drop for Holder[T]` answers only for the instantiations resolved
    /// into `targets`, which is where the program's concrete types are known.
    pub fn method(&self, ty: &Ty) -> Option<MethodTarget> {
        // S1b：析构目标查找与 needs_drop 共用归一表；否则会出现
        // “needs_drop 说该析构、这里却找不到析构方法”的半识别状态。
        let ty = self.canonical_ty(ty);
        let Ty::Item { item_id, args, .. } = &ty else {
            return None;
        };
        if let Some(target) = self.targets.get(&(*item_id, args.clone())) {
            return Some(*target);
        }
        self.generic_target(*item_id, args)
    }

    /// The destructor a generic `impl Drop` provides for this exact type.
    fn generic_target(&self, item_id: ItemId, args: &[Ty]) -> Option<MethodTarget> {
        for generic in &self.generic_targets {
            if generic.item_id != item_id || generic.pattern_args.len() != args.len() {
                continue;
            }
            let mut bindings = BTreeMap::new();
            let matches = generic
                .pattern_args
                .iter()
                .zip(args.iter())
                .all(|(pattern, arg)| unify_generic(pattern, arg, &mut bindings));
            if matches && bindings.len() == generic.generics.len() {
                return Some(generic.target);
            }
        }
        None
    }

    /// Every target type together with the `drop` method implementing it.
    pub fn iter(&self) -> impl Iterator<Item = (ItemId, &[Ty], MethodTarget)> + '_ {
        self.targets
            .iter()
            .map(|((item_id, args), &target)| (*item_id, args.as_slice(), target))
    }

    pub fn is_empty(&self) -> bool {
        self.targets.is_empty() && self.generic_targets.is_empty()
    }

    /// Resolve every generic `impl Drop` at the concrete types the program
    /// actually names, plus the types reachable through their fields.
    ///
    /// A generic implementation is not a destructor of any type: it becomes one
    /// at an instantiation. Instantiations are only visible where a value of the
    /// instantiated type appears, so this is the set of types the type checker
    /// assigned to expressions, patterns, and locals, closed over field, array,
    /// and tuple element types. That is exactly the set code generation can
    /// monomorphize a destructor body for, so a type outside it stays
    /// destructor-less field by field instead of referring to a missing symbol.
    fn register_generic_targets(&mut self, known_types: &[Ty]) {
        if self.generic_targets.is_empty() {
            return;
        }
        let generic_targets = self.generic_targets.clone();
        let mut work = known_types.to_vec();
        let mut seen = HashSet::new();
        while let Some(ty) = work.pop() {
            // S1b：已知类型的跨包拼写先归一，泛型 Drop 才能在
            // `Splat[probe.p1dep.Leaf]` 这种实例上登记出实例签名。
            let ty = self.canonical_ty(&ty);
            if !seen.insert(ty.clone()) {
                continue;
            }
            match &ty {
                Ty::Item { item_id, args, .. } => {
                    for generic in &generic_targets {
                        if generic.item_id != *item_id || generic.pattern_args.len() != args.len() {
                            continue;
                        }
                        let mut bindings = BTreeMap::new();
                        let matches = generic
                            .pattern_args
                            .iter()
                            .zip(args.iter())
                            .all(|(pattern, arg)| unify_generic(pattern, arg, &mut bindings));
                        if matches && bindings.len() == generic.generics.len() {
                            self.targets
                                .entry((*item_id, args.clone()))
                                .or_insert(generic.target);
                        }
                    }
                    if let Some(substitutions) = self.substitutions(*item_id, args) {
                        let fields = self.declarations[item_id].fields.clone();
                        for field in fields {
                            work.push(substitute_generic_ty(field, &substitutions));
                        }
                    }
                }
                Ty::Array { element, .. } => work.push((**element).clone()),
                Ty::Tuple(items) => work.extend(items.iter().cloned()),
                Ty::Pointer { inner, .. } => work.push((**inner).clone()),
                Ty::TaskHandle(inner) => work.push((**inner).clone()),
                _ => {}
            }
        }
    }
}

/// Bind `pattern`'s type parameters against one concrete instantiation.
///
/// Returns false as soon as the shapes differ or one parameter would have to be
/// two different types at once, so `Pair[T, T]` does not answer for
/// `Pair[Int, Bool]`.
fn unify_generic(pattern: &Ty, concrete: &Ty, bindings: &mut BTreeMap<String, Ty>) -> bool {
    match pattern {
        Ty::Generic(name) => match bindings.get(name) {
            Some(bound) => bound == concrete,
            None => {
                bindings.insert(name.clone(), concrete.clone());
                true
            }
        },
        Ty::Array { element, len } => match concrete {
            Ty::Array {
                element: concrete_element,
                len: concrete_len,
            } => {
                let length_matches = matches!(len, TyArrayLen::Generic(_)) || len == concrete_len;
                length_matches && unify_generic(element, concrete_element, bindings)
            }
            _ => false,
        },
        Ty::Item { item_id, args, .. } => match concrete {
            Ty::Item {
                item_id: concrete_item,
                args: concrete_args,
                ..
            } => {
                *item_id == *concrete_item
                    && args.len() == concrete_args.len()
                    && args
                        .iter()
                        .zip(concrete_args.iter())
                        .all(|(pattern, arg)| unify_generic(pattern, arg, bindings))
            }
            _ => false,
        },
        Ty::Pointer { inner, .. } => match concrete {
            Ty::Pointer {
                inner: concrete_inner,
                ..
            } => unify_generic(inner, concrete_inner, bindings),
            _ => false,
        },
        Ty::Tuple(items) => match concrete {
            Ty::Tuple(concrete_items) => {
                items.len() == concrete_items.len()
                    && items
                        .iter()
                        .zip(concrete_items.iter())
                        .all(|(pattern, arg)| unify_generic(pattern, arg, bindings))
            }
            _ => false,
        },
        other => other == concrete,
    }
}

/// Whether `ty` mentions the type parameter `name` anywhere.
fn ty_mentions_generic(ty: &Ty, name: &str) -> bool {
    match ty {
        Ty::Generic(candidate) => candidate == name,
        Ty::Array { element, len } => {
            ty_mentions_generic(element, name)
                || matches!(len, TyArrayLen::Generic(candidate) if candidate == name)
        }
        Ty::Item { args, .. } | Ty::Import { args, .. } | Ty::Named { args, .. } => {
            args.iter().any(|arg| ty_mentions_generic(arg, name))
        }
        Ty::Pointer { inner, .. } | Ty::TaskHandle(inner) => ty_mentions_generic(inner, name),
        Ty::Tuple(items) => items.iter().any(|item| ty_mentions_generic(item, name)),
        Ty::Callable { params, ret } => {
            params.iter().any(|param| ty_mentions_generic(param, name))
                || ty_mentions_generic(ret, name)
        }
        Ty::Unknown | Ty::Builtin(_) => false,
    }
}

/// Validate every use of the compiler-known `Drop` name in `module` and collect
/// the drop glue table.
///
/// `member_targets` is what the typing pass resolved for every member access, so
/// this pass can also reject naming a destructor (`x.drop()`), which the spec
/// forbids: drop glue is reachable only through scope exit.
pub fn check_module(
    module: &Module,
    resolution: &ResolutionMap,
    member_targets: &HashMap<ExprId, MemberTarget>,
    known_types: &[Ty],
) -> (Vec<Diagnostic>, DropImpls) {
    let mut checker = Checker {
        module,
        resolution,
        member_targets,
        known_types,
        diagnostics: Vec::new(),
        drop_impls: DropImpls::default(),
        drop_target_spans: HashMap::new(),
    };
    checker.check_module();

    let mut diagnostics = std::mem::take(&mut checker.diagnostics);
    diagnostics.sort_by_key(|diagnostic| {
        diagnostic
            .labels
            .first()
            .map(|label| label.span.start)
            .unwrap_or(usize::MAX)
    });
    (diagnostics, checker.drop_impls)
}

struct Checker<'a> {
    module: &'a Module,
    resolution: &'a ResolutionMap,
    member_targets: &'a HashMap<ExprId, MemberTarget>,
    /// Every type the typing pass assigned to an expression, pattern, or local:
    /// the concrete instantiations a generic `impl Drop` can become.
    known_types: &'a [Ty],
    diagnostics: Vec<Diagnostic>,
    drop_impls: DropImpls,
    drop_target_spans: HashMap<DropKey, Span>,
}

impl<'a> Checker<'a> {
    fn check_module(&mut self) {
        self.check_trait_declarations();
        // S1b：声明表（含跨包归一表）必须先建好，`impl Drop` 的目标类型
        // 才能在登记时归一成桥接后的本地条目。
        self.drop_impls
            .collect_declarations(self.module, self.resolution);
        self.check_drop_impls();
        self.drop_impls.register_generic_targets(self.known_types);
        self.check_drop_glue_signatures();
        self.check_owning_receivers();
        self.check_inherent_drop_methods();
        self.check_drop_used_as_a_type();
        self.check_destructor_not_called();
    }

    /// S1d：把“缺实例签名就静默跳过”升级成编译错误。
    ///
    /// 已知的两个静默点：
    /// 1. 泛型 `impl Drop for X[T]` 的模板存在、程序也确实用到了某个
    ///    `X[..]` 实例，但归一表没登记出该实例的签名 —— 旧行为是析构体
    ///    不跑，程序表面通过；
    /// 2. 声明实例的字段本身需要析构（字段类型有 Drop 模板/签名），但字段
    ///    的实例签名查不到 —— 旧行为是字段被 codegen 静默跳过、资源泄漏。
    /// 两处都必须报错，而不是继续往 codegen 传一个查不到析构体的值。
    fn check_drop_glue_signatures(&mut self) {
        // 先拷出已知类型：下面要往 `diagnostics` 里写，不能同时持有
        // `self.known_types` 的借用。
        let known_types = self.known_types.to_vec();
        let mut missing: Vec<ItemId> = Vec::new();
        for generic in &self.drop_impls.generic_targets {
            let pattern = Ty::Item {
                item_id: generic.item_id,
                name: String::new(),
                args: generic.pattern_args.clone(),
            };
            for known in &known_types {
                let known = self.drop_impls.canonical_ty(known);
                let Ty::Item { item_id, .. } = &known else {
                    continue;
                };
                if *item_id != generic.item_id {
                    continue;
                }
                let mut bindings = BTreeMap::new();
                if !unify_generic(&pattern, &known, &mut bindings) {
                    continue;
                }
                if self.drop_impls.method(&known).is_none()
                    && !missing.contains(&generic.target.item_id)
                {
                    missing.push(generic.target.item_id);
                }
            }
        }
        for impl_item in missing {
            let span = self.module.item(impl_item).span;
            self.diagnostics.push(
                Diagnostic::error(format!(
                    "this `{DROP_TRAIT_NAME}` implementation has no destructor signature for a \
                     type the program uses, so its destructor would be skipped"
                ))
                .with_label(Label::new(span).with_message("this destructor")),
            );
        }

        // 字段检查：实例一旦存在，其字段的析构签名也必须查得到。
        let mut seen: Vec<ItemId> = Vec::new();
        for known in &known_types {
            let known = self.drop_impls.canonical_ty(known);
            let Ty::Item { item_id, args, .. } = &known else {
                continue;
            };
            if seen.contains(item_id) {
                continue;
            }
            seen.push(*item_id);
            let Some(fields) = self.drop_impls.pinned_fields(*item_id, args) else {
                continue;
            };
            let missing_field = fields.into_iter().any(|field| {
                let field = self.drop_impls.canonical_ty(&field);
                let Ty::Item { item_id: field_item, .. } = &field else {
                    return false;
                };
                self.drop_impls.contains_item(*field_item) && self.drop_impls.method(&field).is_none()
            });
            if !missing_field {
                continue;
            }
            let decl_span = self.module.item(*item_id).span;
            self.diagnostics.push(
                Diagnostic::error(format!(
                    "a field of `{}` needs a destructor whose instance signature was not \
                     registered, so the field would be skipped",
                    item_display_name(self.module, *item_id)
                ))
                .with_label(Label::new(decl_span).with_message("this declaration")),
            );
        }
    }

    /// A value that owns something is not copyable, so a receiver that takes it
    /// by value would be a copy of an owned value: the copy is destroyed inside
    /// the method while the caller's original is destroyed too.
    ///
    /// A `self` receiver is a bit-copy; `move self` transfers ownership and
    /// `var self` borrows in place. Neither copies, so both stay allowed.
    fn check_owning_receivers(&mut self) {
        if self.drop_impls.is_empty() && self.drop_impls.declarations.is_empty() {
            return;
        }

        for &item_id in &self.module.items {
            let (methods, target) = match &self.module.item(item_id).kind {
                ItemKind::Impl(impl_block) => (&impl_block.methods, impl_block.target),
                ItemKind::Extend(extend_block) => (&extend_block.methods, extend_block.target),
                _ => continue,
            };
            let target_ty = lower_type(self.module, self.resolution, target);
            if !self.owns_any_instantiation(&target_ty) {
                continue;
            }
            let Some(target_item) = target_item_id(&target_ty) else {
                continue;
            };
            let display = item_display_name(self.module, target_item);

            let mut sites = Vec::new();
            for method in methods {
                let Some(Param::Receiver(receiver)) = method.params.first() else {
                    continue;
                };
                if receiver.kind != ReceiverKind::ReadOnly {
                    continue;
                }
                // A method misleadingly named `drop` is already reported as the
                // real problem; a second diagnostic about its receiver only
                // buries that one.
                if method.name == DROP_METHOD_NAME {
                    continue;
                }
                sites.push((receiver.span, method.name.clone()));
            }
            for (span, method_name) in sites {
                self.diagnostics.push(
                    Diagnostic::error(format!(
                        "`{display}` owns a value with a destructor, so the value is \
                         not copyable, and `{method_name}` takes it by value: a `self` \
                         receiver copies the owner, so the copy is destroyed while the \
                         caller still destroys the original"
                    ))
                    .with_label(Label::new(span).with_message(
                        "take the receiver by `move self` so ownership moves instead of copying",
                    )),
                );
            }
        }
    }

    /// Whether values of `target_ty` own something in an instantiation the
    /// program names.
    ///
    /// The receiver rule is checked on a declaration, but `impl[T] Holder[T] {
    /// fn peek(self) }` copies a `Holder[T]`, and whether that copy is unsound
    /// depends on what `T` becomes. So the concrete types the program uses decide
    /// it: a declaration no instantiation makes owning keeps its read-only
    /// receivers.
    fn owns_any_instantiation(&self, target_ty: &Ty) -> bool {
        // S1b：读写接收者规则与 needs_drop 同源；目标类型里的包前缀拼写
        // 先归一，否则泛型声明会被误判为“没有任何实例需要析构”。
        let target_ty = self.drop_impls.canonical_ty(target_ty);
        let target_ty = &target_ty;
        if !target_ty.contains_generic() {
            return self.drop_impls.needs_drop(target_ty);
        }
        let Ty::Item { item_id, .. } = target_ty else {
            return false;
        };
        self.known_types.iter().any(|known| {
            let known = self.drop_impls.canonical_ty(known);
            matches!(&known, Ty::Item { item_id: known_item, .. } if known_item == item_id)
                && {
                    let mut bindings = BTreeMap::new();
                    unify_generic(target_ty, &known, &mut bindings)
                }
                && self.drop_impls.needs_drop(&known)
        })
    }

    /// The destructor has no callable name: a `Drop` implementation's `drop`
    /// method is reachable only as drop glue, never as `x.drop()`.
    fn check_destructor_not_called(&mut self) {
        let drop_impl_items = self
            .drop_impls
            .iter()
            .map(|(_, _, target)| target.item_id)
            .collect::<HashSet<_>>();
        if drop_impl_items.is_empty() {
            return;
        }

        let mut sites = self
            .member_targets
            .iter()
            .filter_map(|(&expr_id, target)| {
                let MemberTarget::Method(method) = target else {
                    return None;
                };
                if !drop_impl_items.contains(&method.item_id) {
                    return None;
                }
                let ItemKind::Impl(impl_block) = &self.module.item(method.item_id).kind else {
                    return None;
                };
                let method = impl_block.methods.get(method.method_index)?;
                (method.name == DROP_METHOD_NAME).then_some(expr_id)
            })
            .collect::<Vec<_>>();
        sites.sort_by_key(|&expr_id| self.module.expr(expr_id).span.start);

        for expr_id in sites {
            self.diagnostics.push(
                Diagnostic::error(format!(
                    "the destructor `{DROP_METHOD_NAME}` cannot be called; \
                     it runs automatically when the value leaves scope"
                ))
                .with_label(
                    Label::new(self.module.expr(expr_id).span)
                        .with_message("this call of the destructor"),
                ),
            );
        }
    }

    /// `Drop` is compiler-known, so no package may declare a trait of that name.
    fn check_trait_declarations(&mut self) {
        for &item_id in &self.module.items {
            if let ItemKind::Trait(trait_decl) = &self.module.item(item_id).kind
                && trait_decl.name == DROP_TRAIT_NAME
            {
                self.diagnostics.push(
                    Diagnostic::error(format!(
                        "`{DROP_TRAIT_NAME}` is a compiler-known trait and cannot be declared"
                    ))
                    .with_label(
                        Label::new(trait_decl.name_span)
                            .with_message("this declaration redefines a compiler-known trait"),
                    ),
                );
            }
        }
    }

    fn check_drop_impls(&mut self) {
        for &item_id in &self.module.items {
            let ItemKind::Impl(impl_block) = &self.module.item(item_id).kind else {
                continue;
            };
            let Some(trait_ty) = impl_block.trait_ty else {
                continue;
            };
            if !is_drop_trait_path(self.module, trait_ty) {
                continue;
            }

            let target = impl_block.target;
            let methods_count = impl_block.methods.len();
            self.check_drop_impl(item_id, target, methods_count);
        }
    }

    fn check_drop_impl(&mut self, item_id: ItemId, target: TypeId, methods_count: usize) {
        let raw_target_ty = lower_type(self.module, self.resolution, target);
        let target_span = self.module.ty(target).span;
        let impl_span = self.module.item(item_id).span;
        // S1b：`impl Drop` 的目标必须先按原始拼写校验，再统一到归一表；
        // 反过来会把“给依赖类型实现 Drop”误判成合法（桥接复制在本地表里
        // 有一个同名条目，但那是编译器注入的副本，不是本包声明）。
        if !self.check_drop_impl_target(&raw_target_ty, target_span) {
            return;
        }
        // S1b：目标类型按归一表统一跨包拼写，`impl Drop for probe.p1dep.Leaf`
        // 与 `impl Drop for Leaf` 必须落到同一个本地桥接条目上。
        let target_ty = self.drop_impls.canonical_ty(&raw_target_ty);
        let target_ty = &target_ty;

        let ItemKind::Impl(impl_block) = &self.module.item(item_id).kind else {
            return;
        };
        let generics = impl_block
            .generics
            .iter()
            .map(|generic| generic.name.clone())
            .collect::<Vec<_>>();
        let unused_generic = impl_block
            .generics
            .iter()
            .find(|generic| !ty_mentions_generic(target_ty, &generic.name))
            .map(|generic| (generic.name.clone(), generic.name_span));
        if let Some((name, span)) = unused_generic {
            self.diagnostics.push(
                Diagnostic::error(format!(
                    "the generic parameter `{name}` does not appear in the `{DROP_TRAIT_NAME}` \
                     target type, so it does not identify a destructor"
                ))
                .with_label(Label::new(span).with_message("this parameter")),
            );
            return;
        }

        let Some(target_item) = target_item_id(target_ty) else {
            return;
        };

        let drop_key = (target_item, destructor_args(target_ty));
        // S1b：泛型实现是模板，同一目标声明只允许一个 `impl[T] Drop`；否则
        // 哪个析构体生效会取决于实例，和具体类型的重复实现一样应报错。模板
        // 的类型参数名可以不同（`impl[T]` vs `impl[U]`），所以这里按“目标
        // 条目 + 参数个数”判重，而不是按写出的模式参数精确比较。
        let first_generic_span = if generics.is_empty() {
            None
        } else {
            self.drop_impls
                .generic_targets
                .iter()
                .find(|generic| {
                    generic.item_id == target_item
                        && generic.pattern_args.len() == drop_key.1.len()
                })
                .map(|generic| generic.span)
        };
        if let Some(first_span) = first_generic_span {
            self.report_duplicate_generic_target(target_item, impl_span, first_span);
            return;
        }
        if self.report_duplicate_target(target_item, &drop_key, impl_span) {
            return;
        }

        let Some(method_index) = self.check_drop_method_set(item_id, methods_count, impl_span)
        else {
            return;
        };

        let method_target = MethodTarget {
            item_id,
            method_index,
        };
        self.drop_target_spans.insert(drop_key.clone(), impl_span);
        if generics.is_empty() {
            let (item_id, args) = drop_key;
            self.drop_impls.insert(item_id, args, method_target);
        } else {
            // A generic implementation is a template: it only becomes the
            // destructor of the concretely instantiated types the program uses.
            let (item_id, pattern_args) = drop_key;
            self.drop_impls.generic_targets.push(GenericDropTarget {
                item_id,
                generics,
                pattern_args,
                target: method_target,
                span: impl_span,
            });
        }
    }

    /// Report `drop_key` already having a `Drop` implementation, if it does.
    fn report_duplicate_target(
        &mut self,
        target_item: ItemId,
        drop_key: &DropKey,
        impl_span: Span,
    ) -> bool {
        let Some(first_span) = self.drop_target_spans.get(drop_key) else {
            return false;
        };
        let display = item_display_name(self.module, target_item);
        self.diagnostics.push(
            Diagnostic::error(format!(
                "`{display}` already has a `{DROP_TRAIT_NAME}` implementation"
            ))
            .with_label(Label::new(impl_span).with_message("duplicate implementation"))
            .with_label(
                Label::new(*first_span)
                    .secondary()
                    .with_message("first implementation here"),
            ),
        );
        true
    }

    /// Report a second generic `impl[T] Drop for X[T]` on the same declaration.
    fn report_duplicate_generic_target(
        &mut self,
        target_item: ItemId,
        impl_span: Span,
        first_span: Span,
    ) {
        let display = item_display_name(self.module, target_item);
        self.diagnostics.push(
            Diagnostic::error(format!(
                "`{display}` already has a `{DROP_TRAIT_NAME}` implementation"
            ))
            .with_label(Label::new(impl_span).with_message("duplicate implementation"))
            .with_label(
                Label::new(first_span)
                    .secondary()
                    .with_message("first implementation here"),
            ),
        );
    }

    /// Reject a `Drop` implementation whose target type cannot own a destructor.
    fn check_drop_impl_target(&mut self, target_ty: &Ty, span: Span) -> bool {
        let diagnostic = match target_ty {
            Ty::Item { .. } => return true,
            Ty::Builtin(BuiltinType::String) => Diagnostic::error(format!(
                "`String` owns its memory in the caller: free it with `free_string` \
                     instead of implementing `{DROP_TRAIT_NAME}`"
            )),
            Ty::Builtin(builtin) => Diagnostic::error(format!(
                "builtin type `{builtin:?}` cannot implement `{DROP_TRAIT_NAME}`"
            )),
            Ty::Import { path, .. } => Diagnostic::error(format!(
                "`{DROP_TRAIT_NAME}` can only be implemented for a type declared in this package, \
                 not for the dependency type `{path}`"
            )),
            Ty::Generic(name) => Diagnostic::error(format!(
                "`{DROP_TRAIT_NAME}` cannot be implemented for the generic parameter \
                 `{name}` itself; implement it for the type that holds the parameter, \
                 for example `impl[T] {DROP_TRAIT_NAME} for Holder[T]`"
            )),
            Ty::Named { path, .. } if path == DROP_TRAIT_NAME => Diagnostic::error(format!(
                "`{DROP_TRAIT_NAME}` cannot implement `{DROP_TRAIT_NAME}`: it is a trait, not a type"
            )),
            _ => Diagnostic::error(format!(
                "`{DROP_TRAIT_NAME}` can only be implemented for a `data struct` or `enum` \
                 declared in this package"
            )),
        };
        self.diagnostics
            .push(diagnostic.with_label(Label::new(span).with_message("this type")));
        false
    }

    /// The method set of a `Drop` implementation is exactly
    /// `fn drop(move self) -> Void`. Returns the index of that method.
    fn check_drop_method_set(
        &mut self,
        item_id: ItemId,
        _methods_count: usize,
        impl_span: Span,
    ) -> Option<usize> {
        let ItemKind::Impl(impl_block) = &self.module.item(item_id).kind else {
            return None;
        };

        let mut drop_index = None;
        let mut ok = true;

        for (method_index, method) in impl_block.methods.iter().enumerate() {
            if method.name != DROP_METHOD_NAME {
                ok = false;
                self.diagnostics.push(
                    Diagnostic::error(format!(
                        "`{DROP_TRAIT_NAME}` has exactly one method \
                         `{DROP_METHOD_NAME}(move self)`, but this implementation also declares `{}`",
                        method.name
                    ))
                    .with_label(
                        Label::new(method.name_span)
                            .with_message("remove this method from the `Drop` implementation"),
                    ),
                );
                continue;
            }
            if drop_index.is_some() {
                ok = false;
                self.diagnostics.push(
                    Diagnostic::error(format!(
                        "duplicate `{DROP_METHOD_NAME}` in one `{DROP_TRAIT_NAME}` implementation"
                    ))
                    .with_label(Label::new(method.name_span).with_message("duplicate here")),
                );
                continue;
            }
            drop_index = Some(method_index);
            ok &= self.check_drop_method(method);
        }

        if drop_index.is_none() {
            self.diagnostics.push(
                Diagnostic::error(format!(
                    "`{DROP_TRAIT_NAME}` requires exactly one method \
                     `fn {DROP_METHOD_NAME}(move self) -> Void`; this implementation declares none"
                ))
                .with_label(Label::new(impl_span).with_message("this implementation")),
            );
            return None;
        }

        ok.then_some(drop_index.unwrap())
    }

    fn check_drop_method(&mut self, method: &Function) -> bool {
        let mut ok = true;

        let receiver = match method.params.first() {
            Some(Param::Receiver(receiver)) => Some(receiver),
            _ => None,
        };
        let Some(receiver) = receiver else {
            self.diagnostics.push(
                Diagnostic::error(format!(
                    "`{DROP_METHOD_NAME}` must take its value by `move self`"
                ))
                .with_label(Label::new(method.name_span).with_message("this method")),
            );
            return false;
        };
        if receiver.kind != ReceiverKind::Move {
            ok = false;
            self.diagnostics.push(
                Diagnostic::error(format!(
                    "`{DROP_METHOD_NAME}` must take its value by `move self`"
                ))
                .with_label(Label::new(receiver.span).with_message("this receiver")),
            );
        }

        for param in method.params.iter().skip(1) {
            ok = false;
            let span = match param {
                Param::Regular(param) => param.name_span,
                Param::Receiver(param) => param.span,
            };
            self.diagnostics.push(
                Diagnostic::error(format!(
                    "`{DROP_METHOD_NAME}` takes no parameters besides `self`"
                ))
                .with_label(Label::new(span).with_message("remove this parameter")),
            );
        }

        if let Some(return_type) = method.return_type {
            let return_ty = lower_type(self.module, self.resolution, return_type);
            if !matches!(return_ty, Ty::Builtin(BuiltinType::Void)) {
                ok = false;
                self.diagnostics.push(
                    Diagnostic::error(format!("`{DROP_METHOD_NAME}` must return `Void`"))
                        .with_label(
                            Label::new(self.module.ty(return_type).span)
                                .with_message("this return type"),
                        ),
                );
            }
        }

        if method.is_async {
            ok = false;
            self.diagnostics.push(
                Diagnostic::error(format!("`{DROP_METHOD_NAME}` cannot be `async`"))
                    .with_label(Label::new(method.name_span).with_message("this method")),
            );
        }

        ok
    }

    /// A type with a `Drop` implementation cannot also declare an inherent
    /// method called `drop`: the destructor is not reachable by name.
    fn check_inherent_drop_methods(&mut self) {
        if self.drop_impls.is_empty() {
            return;
        }
        let drop_targets = self
            .drop_impls
            .iter()
            .map(|(item_id, _, _)| item_id)
            .collect::<HashSet<_>>();

        for &item_id in &self.module.items {
            let (methods, target) = match &self.module.item(item_id).kind {
                ItemKind::Impl(impl_block) if impl_block.trait_ty.is_none() => {
                    (&impl_block.methods, impl_block.target)
                }
                ItemKind::Extend(extend_block) => (&extend_block.methods, extend_block.target),
                _ => continue,
            };
            let target_ty = lower_type(self.module, self.resolution, target);
            let Some(target_item) = target_item_id(&target_ty) else {
                continue;
            };
            if !drop_targets.contains(&target_item) {
                continue;
            }
            let display = item_display_name(self.module, target_item);
            for method in methods {
                if method.name == DROP_METHOD_NAME {
                    self.diagnostics.push(
                        Diagnostic::error(format!(
                            "`{display}` implements `{DROP_TRAIT_NAME}`, so it cannot also declare \
                             an inherent method `{DROP_METHOD_NAME}`"
                        ))
                        .with_label(
                            Label::new(method.name_span).with_message(
                                "rename this method; the destructor has no callable name",
                            ),
                        ),
                    );
                }
            }
        }
    }

    /// `Drop` names a trait, so it may only appear as the trait of an `impl`
    /// block. Every other use of the name is rejected here.
    fn check_drop_used_as_a_type(&mut self) {
        let mut sites = Vec::new();

        for &item_id in &self.module.items {
            match &self.module.item(item_id).kind {
                ItemKind::Struct(struct_decl) => {
                    sites.extend(struct_decl.fields.iter().map(|field| field.ty));
                }
                ItemKind::Enum(enum_decl) => {
                    for variant in &enum_decl.variants {
                        match &variant.fields {
                            VariantFields::Struct(fields) => {
                                sites.extend(fields.iter().map(|field| field.ty));
                            }
                            VariantFields::Tuple(items) => sites.extend(items.iter().copied()),
                            VariantFields::Unit => {}
                        }
                    }
                }
                ItemKind::Function(function) => self.collect_function_types(function, &mut sites),
                ItemKind::Const(global) | ItemKind::Static(global) => sites.push(global.ty),
                ItemKind::TypeAlias(alias) => sites.push(alias.ty),
                ItemKind::Trait(trait_decl) => {
                    for method in &trait_decl.methods {
                        self.collect_function_types(method, &mut sites);
                    }
                }
                ItemKind::Impl(impl_block) => {
                    for method in &impl_block.methods {
                        self.collect_function_types(method, &mut sites);
                    }
                }
                ItemKind::Extend(extend_block) => {
                    for method in &extend_block.methods {
                        self.collect_function_types(method, &mut sites);
                    }
                }
                ItemKind::ExternBlock(extern_block) => {
                    for function in &extern_block.functions {
                        self.collect_function_types(function, &mut sites);
                    }
                }
            }
        }

        for type_id in sites {
            if let Some(span) = self.drop_name_span(type_id) {
                self.diagnostics.push(
                    Diagnostic::error(format!(
                        "`{DROP_TRAIT_NAME}` is a trait, not a type; it may only appear in \
                         `impl {DROP_TRAIT_NAME} for X`"
                    ))
                    .with_label(Label::new(span).with_message("this use of the trait name")),
                );
            }
        }
    }

    fn collect_function_types(&self, function: &Function, sites: &mut Vec<TypeId>) {
        for param in &function.params {
            if let Param::Regular(param) = param {
                sites.push(param.ty);
            }
        }
        if let Some(return_type) = function.return_type {
            sites.push(return_type);
        }
    }

    /// The span of the `Drop` path inside `type_id`, if the type mentions it.
    fn drop_name_span(&self, type_id: TypeId) -> Option<Span> {
        let ty = self.module.ty(type_id);
        match &ty.kind {
            TypeKind::Named { path, args } => {
                if is_drop_trait_name(path) {
                    return Some(path.first_segment_span().unwrap_or(ty.span));
                }
                args.iter().find_map(|&arg| self.drop_name_span(arg))
            }
            TypeKind::Pointer { inner, .. } => self.drop_name_span(*inner),
            TypeKind::Array { element, .. } => self.drop_name_span(*element),
            TypeKind::Tuple(items) => items.iter().find_map(|&item| self.drop_name_span(item)),
            TypeKind::Callable { params, ret } => params
                .iter()
                .find_map(|&param| self.drop_name_span(param))
                .or_else(|| self.drop_name_span(*ret)),
        }
    }
}

/// Whether `trait_ty` names the compiler-known `Drop` trait.
fn is_drop_trait_path(module: &Module, trait_ty: TypeId) -> bool {
    match &module.ty(trait_ty).kind {
        TypeKind::Named { path, args } => is_drop_trait_name(path) && args.is_empty(),
        _ => false,
    }
}

fn is_drop_trait_name(path: &Path) -> bool {
    path.segments.len() == 1 && path.segments[0] == DROP_TRAIT_NAME
}

fn target_item_id(target_ty: &Ty) -> Option<ItemId> {
    match target_ty {
        Ty::Item { item_id, .. } => Some(*item_id),
        _ => None,
    }
}
