use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use ql_ast::{BinaryOp, Path};
use ql_diagnostics::{Diagnostic, Label};
use ql_hir::{
    BlockId, CallArg, EnumVariant, ExprId, ExprKind, Function, FunctionRef, ItemId, ItemKind,
    LocalId, MatchArm, Module, Param, PatternId, PatternKind, RegularParam, StmtId, StmtKind,
    TypeId, TypeKind, VariantFields,
};
use ql_resolve::{BuiltinType, ParamBinding, ResolutionMap, TypeResolution, ValueResolution};
use ql_span::Span;

use crate::checker::{
    FallibleEnum, FieldTarget, MemberTarget, MethodTarget, QuestionPlan, WellKnownFallibleEnum,
    well_known_fallible_enum,
};
use crate::imported_methods::{ImportedMemberSelection, ImportedMethod, ImportedMethodTable};
use crate::operator_protocol;
use crate::types::{
    GenericBindings, Ty, TyArrayLen, function_array_length_generics, generic_type_substitutions,
    infer_deferred_generic_bindings, infer_generic_bindings, integer_bit_width, integer_value_fits,
    integer_value_fits_i128, item_display_name, local_item_for_import_binding, lower_type,
    match_block_target, never_ty, none_null_pointer_ty, same_valueless_value,
    structurally_comparable, substitute_generic_bindings, substitute_generic_lengths,
    substitute_generic_ty, void_ty,
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct TypingResult {
    pub diagnostics: Vec<Diagnostic>,
    pub expr_types: HashMap<ExprId, Ty>,
    pub pattern_types: HashMap<PatternId, Ty>,
    pub local_types: HashMap<LocalId, Ty>,
    pub member_targets: HashMap<ExprId, MemberTarget>,
    pub call_targets: HashMap<ExprId, FunctionRef>,
    pub call_type_arguments: HashMap<ExprId, Vec<Ty>>,
    /// 每个泛型调用点钉死的数组长度实参，按被调函数声明的长度参数顺序。
    ///
    /// 和 `call_type_arguments` 分开存放：长度参数绑定的是长度而不是类型，
    /// 后端给每个具体长度实例生成一份函数体，必须能拿到数字。
    pub call_array_lengths: HashMap<ExprId, Vec<TyArrayLen>>,
    pub nonexhaustive_matches: HashSet<ExprId>,
    pub question_plans: HashMap<ExprId, QuestionPlan>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ControlFlowSummary {
    falls_through: bool,
    returns: bool,
    breaks: bool,
    continues: bool,
    /// A path left through a call whose callee returns `Never`, so control never comes back to
    /// this frame. Tracked apart from the other flags because a body that only diverges through
    /// such a call is a bottom value, while a `loop` that cannot break keeps the older
    /// "no guaranteed return" classification the type checker has always used.
    diverged: bool,
}

/// The fallible-enum shape `?` needs: the enum's identity, its display name, the success
/// payload the operator evaluates to, and the error payload it returns unchanged (`None` for
/// `Option`, which has no error value to carry).
impl ControlFlowSummary {
    fn diverges() -> Self {
        Self::default()
    }

    fn normal() -> Self {
        Self {
            falls_through: true,
            ..Self::default()
        }
    }

    /// One path left through a call whose callee returns `Never`, so nothing comes back to this
    /// frame on it.
    fn diverged() -> Self {
        Self {
            diverged: true,
            ..Self::default()
        }
    }

    fn returns() -> Self {
        Self {
            returns: true,
            ..Self::default()
        }
    }

    fn breaks() -> Self {
        Self {
            breaks: true,
            ..Self::default()
        }
    }

    fn continues() -> Self {
        Self {
            continues: true,
            ..Self::default()
        }
    }

    fn union(self, other: Self) -> Self {
        Self {
            falls_through: self.falls_through || other.falls_through,
            returns: self.returns || other.returns,
            breaks: self.breaks || other.breaks,
            continues: self.continues || other.continues,
            diverged: self.diverged || other.diverged,
        }
    }

    fn then(self, next: Self) -> Self {
        if !self.falls_through {
            return self;
        }

        Self {
            falls_through: next.falls_through,
            returns: self.returns || next.returns,
            breaks: self.breaks || next.breaks,
            continues: self.continues || next.continues,
            diverged: self.diverged || next.diverged,
        }
    }

    fn guarantees_return(self) -> bool {
        self.returns && !self.falls_through && !self.breaks && !self.continues
    }

    /// A body that never hands control back to its caller on any path: nothing falls through, no
    /// `break`/`continue` escapes to an enclosing loop, and at least one path leaves through a call
    /// whose callee returns `Never`. Such a body is a bottom value and satisfies any declared
    /// return type — including a body that diverges on some paths and returns on others, where
    /// `guarantees_return` is false because nothing needs to be returned on the diverging paths.
    fn never_falls_through(self) -> bool {
        self.diverged && !self.falls_through && !self.breaks && !self.continues
    }
}

/// Run the first-pass typing checks over lowered HIR plus name-resolution data.
pub(crate) fn analyze_module(
    module: &Module,
    resolution: &ResolutionMap,
    ignored_impls: &HashSet<ItemId>,
    imported_methods: &ImportedMethodTable,
) -> TypingResult {
    let mut checker = Checker::new(module, resolution, ignored_impls, imported_methods);
    checker.check_module();
    // S1.5 起 `go`/`scope` 已由 MIR 与 LLVM 后端降级到 fiber task ABI，
    // typeck 不再补「lowering 未实现」的占位诊断；并发语法只受仿射句柄
    // 规则（T-01/T-03）约束。
    let mut diagnostics = cyclic_global_diagnostics(module, resolution);
    diagnostics.extend(checker.diagnostics);
    TypingResult {
        diagnostics,
        expr_types: checker.expr_types,
        pattern_types: checker.pattern_types,
        local_types: checker.local_types,
        member_targets: checker.member_targets,
        call_targets: checker.call_targets,
        call_type_arguments: checker.call_type_arguments,
        call_array_lengths: checker.call_array_lengths,
        nonexhaustive_matches: checker.nonexhaustive_matches,
        question_plans: checker.question_plans,
    }
}

struct Checker<'a> {
    module: &'a Module,
    resolution: &'a ResolutionMap,
    diagnostics: Vec<Diagnostic>,
    expr_types: HashMap<ExprId, Ty>,
    pattern_types: HashMap<PatternId, Ty>,
    local_types: HashMap<LocalId, Ty>,
    immutable_local_values: HashMap<LocalId, ExprId>,
    mutable_locals: HashSet<LocalId>,
    member_targets: HashMap<ExprId, MemberTarget>,
    call_targets: HashMap<ExprId, FunctionRef>,
    /// The concrete type arguments each generic call pinned down, by callee
    /// expression, in the callee's declaration order. Recorded only when every
    /// declared type parameter is bound to a concrete type, because only then is
    /// the callee one instantiation the backend can lower as its own function;
    /// see `ql_codegen_llvm::mono::function_instantiations`.
    call_type_arguments: HashMap<ExprId, Vec<Ty>>,
    /// 每个泛型调用点钉死的数组长度实参，按长度参数声明顺序；和
    /// `call_type_arguments` 一样只在全部长度参数都推断出来时记录。
    call_array_lengths: HashMap<ExprId, Vec<TyArrayLen>>,
    param_types: HashMap<ParamBinding, Ty>,
    /// Bindings of the `&T` parameters of the function being checked.
    ///
    /// A borrow parameter is typed as a `*const T` pointer (that is its HIR
    /// type and its ABI), so the parameter list alone cannot tell it apart from
    /// a hand-written raw pointer parameter. This set is what lets the checker
    /// grant a borrow its two privileges — reading through it without an
    /// `unsafe` block, and being passed as a borrow at a call site — while
    /// keeping every raw pointer rule unchanged everywhere else.
    borrow_params: HashSet<ParamBinding>,
    self_type: Option<Ty>,
    self_is_mutable: bool,
    current_array_length_generics: HashSet<String>,
    current_return: Option<Ty>,
    in_async_function: bool,
    loop_depth: usize,
    unsafe_depth: usize,
    /// Nonzero while a parent expression owns the range diagnostic of a nested literal.
    literal_range_suppression: usize,
    /// impl blocks a later duplicate shadows; their methods must not be
    /// selectable, so the surviving implementation keeps resolving.
    ignored_impls: &'a HashSet<ItemId>,
    /// Public methods the loaded dependency packages declare for their types.
    /// Empty without dependency interfaces, which keeps a bare source build
    /// unchanged.
    imported_methods: &'a ImportedMethodTable,
    /// The trait bounds the function being checked declares, by type parameter
    /// name, as the trait items they name. A receiver whose type is still a
    /// type parameter has no `impl` block of its own, so its member lookup goes
    /// through the bounds.
    current_generic_bounds: BTreeMap<String, Vec<ItemId>>,
    nonexhaustive_matches: HashSet<ExprId>,
    question_plans: HashMap<ExprId, QuestionPlan>,
    /// 当前函数/闭包体的嵌套深度；`go` 只允许出现在这些体内（C-10）。
    body_depth: usize,
    /// 按块作用域记录仍未消费的任务句柄，块退出时统一检查仿射性。
    task_handle_scopes: Vec<Vec<PendingTaskHandle>>,
    /// 已经被消费或转移走的句柄局部变量。
    ///
    /// 句柄可以来自函数参数、字段/数组投影或别的句柄的转移，这些形态
    /// 不进入待消费表（它们不属于本函数创建的责任）。若之后对被消费过的
    /// 名字再消费一次，仍需按 T-01 报错，因此用这份集合记住历史。
    task_handle_consumed: HashSet<LocalId>,
}

/// 一个块作用域内尚未消费的任务句柄。
///
/// 仿射性（规范 T-01）要求每条控制流上恰好消费一次：这里按块记录
/// `let t = go f()` 绑定的句柄，块退出时若既没被 join/try_join/cancel
/// 也没被带出作用域，就报错。句柄被带出（返回、传参、绑定、块尾值）视为
/// 所有权转移，由接收方负责消费（T-08）。
#[derive(Clone, Debug)]
struct PendingTaskHandle {
    local: LocalId,
    span: Span,
}

impl<'a> Checker<'a> {
    const MAX_TRANSPARENT_ALIAS_DEPTH: usize = 32;

    fn new(
        module: &'a Module,
        resolution: &'a ResolutionMap,
        ignored_impls: &'a HashSet<ItemId>,
        imported_methods: &'a ImportedMethodTable,
    ) -> Self {
        Self {
            module,
            resolution,
            diagnostics: Vec::new(),
            expr_types: HashMap::new(),
            pattern_types: HashMap::new(),
            local_types: HashMap::new(),
            immutable_local_values: HashMap::new(),
            mutable_locals: HashSet::new(),
            member_targets: HashMap::new(),
            call_targets: HashMap::new(),
            call_type_arguments: HashMap::new(),
            call_array_lengths: HashMap::new(),
            param_types: HashMap::new(),
            borrow_params: HashSet::new(),
            self_type: None,
            self_is_mutable: false,
            current_array_length_generics: HashSet::new(),
            current_return: None,
            in_async_function: false,
            loop_depth: 0,
            unsafe_depth: 0,
            literal_range_suppression: 0,
            nonexhaustive_matches: HashSet::new(),
            question_plans: HashMap::new(),
            body_depth: 0,
            task_handle_scopes: Vec::new(),
            task_handle_consumed: HashSet::new(),
            current_generic_bounds: BTreeMap::new(),
            imported_methods,
            ignored_impls,
        }
    }

    fn value_compatible(&self, expected: &Ty, actual: &Ty) -> bool {
        self.value_compatible_inner(expected, actual, 0)
    }

    /// Equality reads no operand as the expected type, so it has to be symmetric:
    /// `a == b` and `b == a` must reach the same verdict. Assignment and call
    /// arguments keep the directed `value_compatible` rules.
    ///
    /// Both operands must also be structurally comparable: the backend lowers
    /// `==` on an aggregate by comparing it component by component, so a pair of
    /// value types it cannot take apart (a struct with a `Void` field, a
    /// function value) would type check here and only fail in code generation.
    /// Asking the backend's own predicate keeps the two passes agreeing.
    fn equality_compatible(&self, left: &Ty, right: &Ty) -> bool {
        (self.value_compatible(left, right) || self.value_compatible(right, left))
            && structurally_comparable(self.module, self.resolution, left)
            && structurally_comparable(self.module, self.resolution, right)
    }

    /// `none` is a raw pointer value only, so comparing it against a non-pointer is
    /// rejected here instead of being accepted by the type checker and then failing in
    /// codegen on two different lowered types. Returns true when it reported, so the
    /// caller can stop for this operator.
    fn report_none_equality_without_pointer(
        &mut self,
        left: ExprId,
        right: ExprId,
        left_ty: &Ty,
        right_ty: &Ty,
    ) -> bool {
        let pairs = [(left, right_ty), (right, left_ty)];
        let mut reported = false;
        for (expr_id, other_ty) in pairs {
            if !matches!(self.module.expr(expr_id).kind, ExprKind::NoneLiteral) {
                continue;
            }
            if matches!(other_ty, Ty::Pointer { .. }) || other_ty.is_unknown() {
                continue;
            }
            self.diagnostics.push(
                Diagnostic::error(format!(
                    "`none` can only be compared against a raw pointer, found `{other_ty}`"
                ))
                .with_label(
                    Label::new(self.module.expr(expr_id).span).with_message("`none` compared here"),
                ),
            );
            reported = true;
        }
        reported
    }

    fn value_compatible_inner(&self, expected: &Ty, actual: &Ty, depth: usize) -> bool {
        if expected.compatible_with(actual) {
            return true;
        }
        if depth >= Self::MAX_TRANSPARENT_ALIAS_DEPTH {
            return false;
        }

        if let Some(expected_target) = self.transparent_value_alias_target(expected)
            && self.value_compatible_inner(&expected_target, actual, depth + 1)
        {
            return true;
        }
        if let Some(actual_target) = self.transparent_value_alias_target(actual)
            && self.value_compatible_inner(expected, &actual_target, depth + 1)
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
                expected_len.compatible_with(actual_len)
                    && self.value_compatible_inner(expected_element, actual_element, depth + 1)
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
                            self.value_compatible_inner(expected, actual, depth + 1)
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
                            self.value_compatible_inner(expected, actual, depth + 1)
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
                // Keep this in sync with `Ty::compatible_with`: a `*mut T` value coerces
                // to `*const T` but never the reverse.
                (!*actual_const || *expected_const)
                    && self.value_compatible_inner(expected_inner, actual_inner, depth + 1)
            }
            (Ty::Tuple(expected_items), Ty::Tuple(actual_items)) => {
                expected_items.len() == actual_items.len()
                    && expected_items
                        .iter()
                        .zip(actual_items)
                        .all(|(expected, actual)| {
                            self.value_compatible_inner(expected, actual, depth + 1)
                        })
            }
            (Ty::TaskHandle(expected), Ty::TaskHandle(actual)) => {
                self.value_compatible_inner(expected, actual, depth + 1)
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
                            self.value_compatible_inner(expected, actual, depth + 1)
                        })
                    && self.value_compatible_inner(expected_ret, actual_ret, depth + 1)
            }
            _ => false,
        }
    }

    /// Receiver matching for `impl`/`extend` method lookup. Aliases are
    /// transparent here, so a method declared on `S` also applies to `type A = S`
    /// while every other receiver rule stays exact.
    fn receiver_compatible(&self, object_ty: &Ty, target_ty: &Ty) -> bool {
        object_ty.compatible_with(target_ty)
            || self
                .transparent_receiver_ty(object_ty)
                .compatible_with(&self.transparent_receiver_ty(target_ty))
    }

    /// Expand one step of a non-opaque `type` alias. Generic aliases keep their
    /// arguments substituted so `Pair[Int]` expands to the concrete target.
    /// Opaque aliases stay nominal: their values never equal the target type.
    fn transparent_value_alias_target(&self, ty: &Ty) -> Option<Ty> {
        let Ty::Item { item_id, args, .. } = ty else {
            return None;
        };

        let ItemKind::TypeAlias(alias) = &self.module.item(*item_id).kind else {
            return None;
        };
        if alias.is_opaque || alias.generics.len() != args.len() {
            return None;
        }

        let substitutions = generic_type_substitutions(&alias.generics, args)?;
        Some(substitute_generic_ty(
            lower_type(self.module, self.resolution, alias.ty),
            &substitutions,
        ))
    }

    /// Expand aliases once more than `value_compatible` needs: member lookup and
    /// indexing see through aliases, while diagnostics keep the alias spelling
    /// captured in `Ty::Item::name`.
    fn transparent_receiver_ty(&self, ty: &Ty) -> Ty {
        self.transparent_value_ty(ty)
    }

    /// Report every alias cycle once, anchored at the alias declaration that
    /// closes it, so a cyclic declaration fails in bounded steps instead of
    /// recursing until the depth guard silently stops expanding. Cycles are found
    /// through the whole type structure, so a cycle that only shows up under an
    /// array, pointer or tuple (`type A = [A; 3]`) is caught as well.
    fn check_alias_cycles(&mut self) {
        for &item_id in &self.module.items {
            let ItemKind::TypeAlias(alias) = &self.module.item(item_id).kind else {
                continue;
            };
            if alias.is_opaque {
                continue;
            }

            let Some(chain) = self.alias_cycle_chain(item_id) else {
                continue;
            };
            // Every alias of a cycle finds the same cycle; only the smallest
            // member reports it so one broken declaration yields one diagnostic.
            let members = &chain[..chain.len() - 1];
            if members
                .iter()
                .any(|member| member.index() < item_id.index())
            {
                continue;
            }
            let first = chain[0];
            let Some(position) = chain.iter().position(|member| *member == first) else {
                continue;
            };
            self.report_alias_cycle(&chain[position..]);
        }
    }

    /// The alias chain that closes a cycle reachable from `item_id`, for example
    /// `A -> B -> A`. Containers are looked through so a cycle hidden under an
    /// array, pointer or tuple is found too.
    fn alias_cycle_chain(&self, item_id: ItemId) -> Option<Vec<ItemId>> {
        let mut path = Vec::new();
        self.alias_cycle_inner(item_id, &mut path)
    }

    fn alias_cycle_inner(&self, item_id: ItemId, path: &mut Vec<ItemId>) -> Option<Vec<ItemId>> {
        if path.contains(&item_id) {
            let mut chain = path.clone();
            chain.push(item_id);
            return Some(chain);
        }

        let ItemKind::TypeAlias(alias) = &self.module.item(item_id).kind else {
            return None;
        };
        if alias.is_opaque {
            return None;
        }

        path.push(item_id);
        let target = lower_type(self.module, self.resolution, alias.ty);
        let mut nested = Vec::new();
        self.collect_alias_items_in_type(&target, &mut nested);
        let mut found = None;
        for nested_item in nested {
            if let Some(chain) = self.alias_cycle_inner(nested_item, path) {
                found = Some(chain);
                break;
            }
        }
        path.pop();
        found
    }

    /// Every alias item mentioned anywhere in `ty`, including inside containers.
    fn collect_alias_items_in_type(&self, ty: &Ty, out: &mut Vec<ItemId>) {
        match ty {
            Ty::Item { item_id, args, .. } => {
                if matches!(self.module.item(*item_id).kind, ItemKind::TypeAlias(_)) {
                    out.push(*item_id);
                }
                for arg in args {
                    self.collect_alias_items_in_type(arg, out);
                }
            }
            Ty::Array { element, .. } => self.collect_alias_items_in_type(element, out),
            Ty::Tuple(items) => {
                for item in items {
                    self.collect_alias_items_in_type(item, out);
                }
            }
            Ty::Pointer { inner, .. } | Ty::TaskHandle(inner) => {
                self.collect_alias_items_in_type(inner, out);
            }
            Ty::Import { args, .. } | Ty::Named { args, .. } => {
                for arg in args {
                    self.collect_alias_items_in_type(arg, out);
                }
            }
            Ty::Callable { params, ret } => {
                for param in params {
                    self.collect_alias_items_in_type(param, out);
                }
                self.collect_alias_items_in_type(ret, out);
            }
            Ty::Builtin(_) | Ty::Generic(_) | Ty::Unknown => {}
        }
    }

    fn report_alias_cycle(&mut self, chain: &[ItemId]) {
        let start = chain[0];
        let closing = *chain.last().unwrap();
        let ItemKind::TypeAlias(closing_alias) = &self.module.item(closing).kind else {
            return;
        };
        let names = chain
            .iter()
            .map(|member| item_display_name(self.module, *member))
            .collect::<Vec<_>>()
            .join(" -> ");
        self.diagnostics.push(
            Diagnostic::error(format!(
                "cyclic type alias `{}`; the chain is {names}",
                item_display_name(self.module, start)
            ))
            .with_label(Label::new(closing_alias.name_span).with_message("cyclic alias here")),
        );
    }

    fn transparent_value_ty(&self, ty: &Ty) -> Ty {
        self.transparent_value_ty_inner(ty, 0)
    }

    fn transparent_value_ty_inner(&self, ty: &Ty, depth: usize) -> Ty {
        if depth >= Self::MAX_TRANSPARENT_ALIAS_DEPTH {
            return ty.clone();
        }

        if let Some(target) = self.transparent_value_alias_target(ty) {
            self.transparent_value_ty_inner(&target, depth + 1)
        } else {
            ty.clone()
        }
    }

    fn value_is_bool(&self, ty: &Ty) -> bool {
        self.transparent_value_ty(ty).is_bool()
    }

    fn value_is_numeric(&self, ty: &Ty) -> bool {
        self.transparent_value_ty(ty).is_numeric()
    }

    fn value_is_string(&self, ty: &Ty) -> bool {
        self.transparent_value_ty(ty) == Ty::Builtin(ql_resolve::BuiltinType::String)
    }

    fn value_pointer(&self, ty: &Ty) -> Option<(bool, Ty)> {
        match self.transparent_value_ty(ty) {
            Ty::Pointer { is_const, inner } => Some((is_const, *inner)),
            _ => None,
        }
    }

    fn value_is_integer(&self, ty: &Ty) -> bool {
        matches!(
            self.transparent_value_ty(ty),
            Ty::Builtin(
                ql_resolve::BuiltinType::Int
                    | ql_resolve::BuiltinType::UInt
                    | ql_resolve::BuiltinType::I8
                    | ql_resolve::BuiltinType::I16
                    | ql_resolve::BuiltinType::I32
                    | ql_resolve::BuiltinType::I64
                    | ql_resolve::BuiltinType::ISize
                    | ql_resolve::BuiltinType::U8
                    | ql_resolve::BuiltinType::U16
                    | ql_resolve::BuiltinType::U32
                    | ql_resolve::BuiltinType::U64
                    | ql_resolve::BuiltinType::USize
            )
        )
    }

    /// Raw pointer arithmetic keeps the pointer type: `*mut T + Int` is a `*mut T` whose offset
    /// is measured in `T` elements, matching `getelementptr` on the lowered form.
    fn pointer_arithmetic_result_ty(&self, pointer_ty: &Ty, offset_ty: &Ty) -> Option<Ty> {
        let (is_const, pointee) = self.value_pointer(pointer_ty)?;
        if !self.value_is_integer(offset_ty) && !offset_ty.is_unknown() {
            return None;
        }
        Some(Ty::Pointer {
            is_const,
            inner: Box::new(pointee),
        })
    }

    fn has_comparable_pointer_operands(&self, left_ty: &Ty, right_ty: &Ty) -> bool {
        let Some((left_const, left_inner)) = self.value_pointer(left_ty) else {
            return false;
        };
        let Some((right_const, right_inner)) = self.value_pointer(right_ty) else {
            return false;
        };
        left_const == right_const
            && (left_inner.is_unknown() || self.value_compatible(&left_inner, &right_inner))
    }

    /// Type checks `*p = value`, which stores through a raw pointer instead of assigning to a
    /// place. The pointee type is the assignment's expected value type, and `*const T` is rejected
    /// because it promises read-only access.
    fn check_pointer_write_through(
        &mut self,
        expr_id: ExprId,
        target: ExprId,
        pointee_expr: ExprId,
        value: ExprId,
    ) -> Ty {
        let pointer_ty = self.check_expr(pointee_expr, None);
        if !self.require_unsafe_context(
            expr_id,
            "writing through a raw pointer requires an `unsafe` block",
            "raw pointer write here",
        ) {
            return Ty::Unknown;
        }
        let Some((is_const, pointee_ty)) = self.value_pointer(&pointer_ty) else {
            self.diagnostics.push(
                Diagnostic::error(format!(
                    "cannot write through `{pointer_ty}`; only raw pointers can be written through"
                ))
                .with_label(
                    Label::new(self.module.expr(target).span).with_message("write target here"),
                ),
            );
            return Ty::Unknown;
        };
        if is_const {
            self.diagnostics.push(
                Diagnostic::error(
                    "cannot write through a `*const` pointer; it was not declared `*mut`",
                )
                .with_label(
                    Label::new(self.module.expr(target).span).with_message("write target here"),
                ),
            );
            return Ty::Unknown;
        }
        let value_ty = self.check_expr(value, Some(&pointee_ty));
        self.report_type_mismatch(value, &pointee_ty, &value_ty, "assignment");
        self.expr_types.insert(target, pointee_ty.clone());
        pointee_ty
    }

    fn check_module(&mut self) {
        self.check_alias_cycles();
        self.report_never_in_non_return_positions();
        for &item_id in &self.module.items {
            match &self.module.item(item_id).kind {
                ItemKind::Function(function) => {
                    self.check_operator_protocol_method_name(function);
                    self.check_parameter_defaults(function, DefaultParameterSite::Function);
                    self.check_function(function, None);
                }
                ItemKind::Const(global) | ItemKind::Static(global) => {
                    let expected = lower_type(self.module, self.resolution, global.ty);
                    let actual = self.check_expr(global.value, Some(&expected));
                    self.report_type_mismatch(global.value, &expected, &actual, "global value");
                }
                ItemKind::Struct(struct_decl) => {
                    for field in &struct_decl.fields {
                        if let Some(default) = field.default {
                            let expected = lower_type(self.module, self.resolution, field.ty);
                            let actual = self.check_expr(default, Some(&expected));
                            self.report_type_mismatch(
                                default,
                                &expected,
                                &actual,
                                "default field value",
                            );
                        }
                    }
                }
                ItemKind::Enum(enum_decl) => {
                    for variant in &enum_decl.variants {
                        if let VariantFields::Struct(fields) = &variant.fields {
                            for field in fields {
                                if let Some(default) = field.default {
                                    let expected =
                                        lower_type(self.module, self.resolution, field.ty);
                                    let actual = self.check_expr(default, Some(&expected));
                                    self.report_type_mismatch(
                                        default,
                                        &expected,
                                        &actual,
                                        "default enum field value",
                                    );
                                }
                            }
                        }
                    }
                }
                ItemKind::Trait(trait_decl) => {
                    for method in &trait_decl.methods {
                        self.check_operator_protocol_method_name(method);
                        self.check_parameter_defaults(method, DefaultParameterSite::TraitMethod);
                        self.check_function(method, None);
                    }
                }
                ItemKind::Impl(impl_block) => {
                    let site = if impl_block.trait_ty.is_some() {
                        DefaultParameterSite::TraitImplMethod
                    } else {
                        DefaultParameterSite::InherentMethod
                    };
                    let self_ty = lower_type(self.module, self.resolution, impl_block.target);
                    for method in &impl_block.methods {
                        self.check_operator_protocol_method_name(method);
                        self.check_parameter_defaults(method, site);
                        self.check_function(method, Some(self_ty.clone()));
                    }
                }
                ItemKind::Extend(extend_block) => {
                    let self_ty = lower_type(self.module, self.resolution, extend_block.target);
                    for method in &extend_block.methods {
                        self.check_operator_protocol_method_name(method);
                        self.check_parameter_defaults(method, DefaultParameterSite::ExtendMethod);
                        self.check_function(method, Some(self_ty.clone()));
                    }
                }
                ItemKind::TypeAlias(_) => {}
                ItemKind::ExternBlock(block) => {
                    for function in &block.functions {
                        self.check_parameter_defaults(function, DefaultParameterSite::ExternFunction);
                    }
                }
            }
        }
    }

    /// Reject `op_*` method names the protocol does not know, and the names it
    /// reserves for a later milestone (`op_eq`/`op_ne`).
    ///
    /// Called for every method-like declaration (free functions, trait methods,
    /// `impl`/`extend` methods) before its body is checked, so a typo shows up
    /// once at the declaration instead of as a confusing "operator undefined"
    /// at every use site.
    fn check_operator_protocol_method_name(&mut self, function: &Function) {
        if let Some(diagnostic) =
            operator_protocol::method_name_diagnostic(function.name_span, &function.name)
        {
            self.diagnostics.push(diagnostic);
        }
    }

    /// Reject default parameter values on declarations whose calls cannot inline
    /// them, and type-check the ones that can. Defaults are constant expressions
    /// evaluated in the callee's module, so their type may not mention a generic
    /// parameter: the value has to be known before the call is instantiated.
    fn check_parameter_defaults(&mut self, function: &Function, site: DefaultParameterSite) {
        let defaults: Vec<&RegularParam> = function
            .params
            .iter()
            .filter_map(|param| match param {
                Param::Regular(param) if param.default.is_some() => Some(param),
                Param::Receiver(_) | Param::Regular(_) => None,
            })
            .collect();
        if defaults.is_empty() {
            return;
        }
        if !site.allows_default_parameters() || function.is_async || function.abi.is_some() {
            let description = if function.is_async {
                "async functions"
            } else if function.abi.is_some() {
                "extern functions"
            } else {
                site.description()
            };
            for param in defaults {
                let default = param.default.expect("filtered to parameters with defaults");
                self.diagnostics.push(
                    Diagnostic::error(format!(
                        "default parameter values are not supported on {description}"
                    ))
                    .with_label(Label::new(self.module.expr(default).span).with_message(
                        "default value here",
                    ))
                    .with_note(
                        "the value is inlined at each call site, which this declaration form cannot express",
                    ),
                );
            }
            return;
        }

        let length_generics = function_array_length_generics(self.module, self.resolution, function);
        let mut generic_names: HashSet<&str> = function
            .generics
            .iter()
            .map(|generic| generic.name.as_str())
            .collect();
        for name in &length_generics {
            generic_names.insert(name.as_str());
        }
        for param in defaults {
            let default = param.default.expect("filtered to parameters with defaults");
            if !self.is_constant_default_expr(default) {
                self.diagnostics.push(
                    Diagnostic::error("default parameter value must be a constant expression")
                        .with_label(
                            Label::new(self.module.expr(default).span)
                                .with_message("not a constant expression"),
                        )
                        .with_note(
                            "allowed: integer, string, boolean and `none` literals, negative integer literals, module-level constants and unit enum variants",
                        ),
                );
                continue;
            }
            if !generic_names.is_empty() && self.type_mentions_generic(param.ty, &generic_names) {
                self.diagnostics.push(
                    Diagnostic::error(
                        "a default parameter value cannot be used with a generic parameter type",
                    )
                    .with_label(
                        Label::new(self.module.expr(default).span)
                            .with_message("this parameter type mentions a generic parameter"),
                    ),
                );
                continue;
            }
            let expected = lower_type(self.module, self.resolution, param.ty);
            let actual = self.check_expr(default, Some(&expected));
            self.report_type_mismatch(default, &expected, &actual, "default parameter value");
        }
    }

    fn is_constant_default_expr(&self, expr_id: ExprId) -> bool {
        match &self.module.expr(expr_id).kind {
            ExprKind::Integer(_) | ExprKind::Bool(_) | ExprKind::NoneLiteral => true,
            ExprKind::String { is_format, .. } => !is_format,
            ExprKind::Unary {
                op: ql_ast::UnaryOp::Neg,
                expr,
            } => matches!(self.module.expr(*expr).kind, ExprKind::Integer(_)),
            ExprKind::Name(_) => self.default_name_resolves_to_const(expr_id),
            ExprKind::Member { .. } => self
                .enum_unit_variant_expr_ty(expr_id, None)
                .ok()
                .flatten()
                .is_some(),
            _ => false,
        }
    }

    fn default_name_resolves_to_const(&self, expr_id: ExprId) -> bool {
        let Some(resolution) = self.resolution.expr_resolution(expr_id) else {
            return false;
        };
        let Some(item_id) = self.item_id_for_value_resolution(resolution) else {
            return false;
        };
        matches!(self.module.item(item_id).kind, ItemKind::Const(_))
    }

    /// `Never` is a bottom type, so it can only describe what a call never produces: a
    /// return type of a function. A parameter or a stored place would have to hold a value,
    /// and no value of that type can exist, so those uses are rejected here with the
    /// offending type's own span.
    fn report_never_in_non_return_positions(&mut self) {
        for &item_id in &self.module.items {
            match &self.module.item(item_id).kind {
                ItemKind::Function(function) => self.report_never_in_function_params(function),
                ItemKind::Struct(struct_decl) => {
                    for field in &struct_decl.fields {
                        self.report_never_stored_type(field.ty, &field.name, "field");
                    }
                }
                ItemKind::Enum(enum_decl) => {
                    for variant in &enum_decl.variants {
                        match &variant.fields {
                            VariantFields::Unit => {}
                            VariantFields::Tuple(items) => {
                                for &item in items {
                                    self.report_never_stored_type(
                                        item,
                                        &variant.name,
                                        "variant field",
                                    );
                                }
                            }
                            VariantFields::Struct(fields) => {
                                for field in fields {
                                    self.report_never_stored_type(
                                        field.ty,
                                        &field.name,
                                        "variant field",
                                    );
                                }
                            }
                        }
                    }
                }
                ItemKind::Const(global) | ItemKind::Static(global) => {
                    self.report_never_stored_type(global.ty, &global.name, "constant");
                }
                ItemKind::Trait(trait_decl) => {
                    for method in &trait_decl.methods {
                        self.report_never_in_function_params(method);
                    }
                }
                ItemKind::Impl(impl_block) => {
                    for method in &impl_block.methods {
                        self.report_never_in_function_params(method);
                    }
                }
                ItemKind::Extend(extend_block) => {
                    for method in &extend_block.methods {
                        self.report_never_in_function_params(method);
                    }
                }
                ItemKind::TypeAlias(_) => {}
                ItemKind::ExternBlock(block) => {
                    for function in &block.functions {
                        self.report_never_in_function_params(function);
                    }
                }
            }
        }
    }

    fn report_never_in_function_params(&mut self, function: &Function) {
        for param in &function.params {
            if let Param::Regular(param) = param {
                self.report_never_stored_type(param.ty, &param.name, "parameter");
            } else if let Param::Receiver(receiver) = param {
                // `self` has the impl target's type, which a `Never` impl cannot reach.
                let _ = receiver;
            }
        }
    }

    fn report_never_stored_type(&mut self, type_id: TypeId, name: &str, position: &str) {
        let ty = self.module.ty(type_id);
        if !lower_type(self.module, self.resolution, type_id).is_never() {
            return;
        }
        self.diagnostics.push(
            Diagnostic::error(format!(
                "`Never` cannot be used as a {position} type: `Never` describes a call that never \
                 produces a value, so it may only be a function's return type"
            ))
            .with_label(Label::new(ty.span).with_message(format!("`{name}` has type `Never`")))
            .with_note(
                "a `Never` return type makes the caller diverge; a parameter or a stored place \
                 would need a value of a type that has none",
            ),
        );
    }

    fn check_function(&mut self, function: &Function, self_type: Option<Ty>) {
        let old_self = self.self_type.clone();
        let old_self_is_mutable = self.self_is_mutable;
        let old_return = self.current_return.clone();
        let old_in_async_function = self.in_async_function;
        let old_loop_depth = self.loop_depth;
        let old_unsafe_depth = self.unsafe_depth;
        let old_array_length_generics = std::mem::take(&mut self.current_array_length_generics);
        let old_param_types = std::mem::take(&mut self.param_types);
        let old_borrow_params = std::mem::take(&mut self.borrow_params);
        let old_generic_bounds = std::mem::take(&mut self.current_generic_bounds);

        self.self_type = self_type;
        self.self_is_mutable = function
            .params
            .first()
            .and_then(|param| match param {
                Param::Receiver(receiver) => {
                    Some(matches!(
                        receiver.kind,
                        ql_ast::ReceiverKind::Mutable | ql_ast::ReceiverKind::Exclusive
                    ))
                }
                Param::Regular(_) => None,
            })
            .unwrap_or(false);
        self.current_return = Some(
            function
                .return_type
                .map(|type_id| lower_type(self.module, self.resolution, type_id))
                .unwrap_or_else(void_ty),
        );
        self.in_async_function = function.is_async;
        self.loop_depth = 0;
        self.unsafe_depth = 0;
        self.current_array_length_generics = self.array_length_generics_for_function(function);
        self.current_generic_bounds = self.generic_bounds_for_function(function);

        if let Some(scope) = function_scope(function, self.resolution) {
            for (index, param) in function.params.iter().enumerate() {
                if let Param::Regular(param) = param {
                    let binding = ParamBinding { scope, index };
                    let ty = lower_type(self.module, self.resolution, param.ty);
                    self.param_types.insert(binding, ty);
                    if param.is_borrow {
                        self.borrow_params.insert(binding);
                    }
                }
            }
        }

        if let Some(body) = function.body {
            self.body_depth += 1;
            let actual = self.check_block(body);
            // A borrow has no lifetime: handing it back would let the caller
            // keep a pointer into a place that may be gone. The value can still
            // leave as an explicit raw pointer copy, which the language already
            // treats as unsafe to dereference.
            if let Some(tail) = self.module.block(body).tail {
                self.reject_borrow_escape(tail, "borrow returned here");
            }
            self.body_depth -= 1;
            let expected_return = self.current_return.clone();
            let body_flow = self.block_flow(body);
            if let Some(expected) = &expected_return {
                self.retype_diverging_body_tail(body, expected);
                if body_flow.guarantees_return() {
                    // Explicit `return` statements inside the body are checked as
                    // they are encountered, so a body that guarantees return does
                    // not need a synthetic tail-based mismatch.
                } else if body_flow.never_falls_through() {
                    // Every path leaves through a call that never returns (or a `loop`) and
                    // none of them falls through, so the body is a bottom value and
                    // satisfies the declared return type.
                } else if self.module.block(body).tail.is_some() {
                    self.report_type_mismatch_expr(
                        self.module.block(body).tail,
                        expected,
                        &actual,
                        "function body",
                    );
                } else {
                    self.report_type_mismatch_block(body, expected, &actual, "function body");
                }
            }
        }

        self.self_type = old_self;
        self.self_is_mutable = old_self_is_mutable;
        self.current_return = old_return;
        self.in_async_function = old_in_async_function;
        self.loop_depth = old_loop_depth;
        self.unsafe_depth = old_unsafe_depth;
        self.current_array_length_generics = old_array_length_generics;
        self.param_types = old_param_types;
        self.borrow_params = old_borrow_params;
        self.current_generic_bounds = old_generic_bounds;
    }

    fn array_length_generics_for_function(&self, function: &Function) -> HashSet<String> {
        let generic_names = function
            .generics
            .iter()
            .map(|generic| generic.name.as_str())
            .collect::<HashSet<_>>();
        if generic_names.is_empty() {
            return HashSet::new();
        }

        let mut output = HashSet::new();
        for param in &function.params {
            if let Param::Regular(param) = param {
                self.collect_array_length_generics(param.ty, &generic_names, &mut output);
            }
        }
        if let Some(return_type) = function.return_type {
            self.collect_array_length_generics(return_type, &generic_names, &mut output);
        }
        for predicate in &function.where_clause {
            self.collect_array_length_generics(predicate.target, &generic_names, &mut output);
        }
        output
    }

    /// The trait bounds `function` declares, by type parameter name, as the
    /// trait items they name.
    ///
    /// A receiver of type `T` has no `impl` block of its own, so this map is
    /// what lets `t.method()` inside a generic body resolve: the bound says which
    /// trait declares `method`, and the trait's declaration supplies the
    /// signature. A bound that names something other than a trait item in this
    /// module resolves to nothing and is left for [`Checker::check_call_bounds`].
    fn generic_bounds_for_function(&self, function: &Function) -> BTreeMap<String, Vec<ItemId>> {
        let mut bounds: BTreeMap<String, Vec<ItemId>> = BTreeMap::new();
        let generic_names: HashSet<&str> = function
            .generics
            .iter()
            .map(|generic| generic.name.as_str())
            .collect();
        if generic_names.is_empty() {
            return bounds;
        }

        for generic in &function.generics {
            for path in &generic.bounds {
                if let Some(trait_item) = self.trait_item_for_bound_path(path) {
                    bounds
                        .entry(generic.name.clone())
                        .or_default()
                        .push(trait_item);
                }
            }
        }
        for predicate in &function.where_clause {
            let TypeKind::Named { path, .. } = &self.module.ty(predicate.target).kind else {
                continue;
            };
            let Some(name) = path.segments.last() else {
                continue;
            };
            if !generic_names.contains(name.as_str()) {
                continue;
            }
            for bound in &predicate.bounds {
                if let Some(trait_item) = self.trait_item_for_bound_path(bound) {
                    bounds.entry(name.clone()).or_default().push(trait_item);
                }
            }
        }
        bounds
    }

    /// The trait item a bound path names, when this module declares one.
    fn trait_item_for_bound_path(&self, path: &ql_ast::Path) -> Option<ItemId> {
        let name = path.segments.last()?;
        self.module
            .items
            .iter()
            .copied()
            .find(|item_id| match &self.module.item(*item_id).kind {
                ItemKind::Trait(trait_decl) => trait_decl.name == *name,
                _ => false,
            })
    }

    /// The trait method `field` declared by one of `type_parameter`'s bounds.
    ///
    /// A bound trait declares the method its implementations must provide, so the
    /// trait's declaration is the signature a generic body types against. Only a
    /// method with a receiver is a member call.
    fn bound_method_target(&self, type_parameter: &str, field: &str) -> Option<MethodTarget> {
        let mut found = None;
        for &trait_item in self.current_generic_bounds.get(type_parameter)? {
            let ItemKind::Trait(trait_decl) = &self.module.item(trait_item).kind else {
                continue;
            };
            let Some(method_index) = trait_decl
                .methods
                .iter()
                .position(|method| method.name == field && takes_receiver(method))
            else {
                continue;
            };
            if found.is_some() {
                // Two bounds declare the method, so the call is ambiguous;
                // silently picking one would type it against a signature the
                // receiver may not have.
                return None;
            }
            found = Some(MethodTarget {
                item_id: trait_item,
                method_index,
            });
        }
        found
    }

    fn collect_array_length_generics(
        &self,
        ty: TypeId,
        generic_names: &HashSet<&str>,
        output: &mut HashSet<String>,
    ) {
        match &self.module.ty(ty).kind {
            TypeKind::Pointer { inner, .. } => {
                self.collect_array_length_generics(*inner, generic_names, output);
            }
            TypeKind::Array { element, len } => {
                if let ql_hir::ArrayLen::Generic(name) = len
                    && generic_names.contains(name.as_str())
                {
                    output.insert(name.clone());
                }
                self.collect_array_length_generics(*element, generic_names, output);
            }
            TypeKind::Named { args, .. } | TypeKind::Tuple(args) => {
                for &arg in args {
                    self.collect_array_length_generics(arg, generic_names, output);
                }
            }
            TypeKind::Callable { params, ret } => {
                for &param in params {
                    self.collect_array_length_generics(param, generic_names, output);
                }
                self.collect_array_length_generics(*ret, generic_names, output);
            }
        }
    }

    fn check_block(&mut self, block_id: BlockId) -> Ty {
        // 进入块就压入一层任务句柄表：`go` 绑定的句柄只属于它所在的最内层
        // 块（T-07），块退出时若仍未消费就触发仿射性诊断（T-01）。
        self.task_handle_scopes.push(Vec::new());
        let ty = self.check_block_inner(block_id);
        self.finish_task_handle_scope();
        ty
    }

    fn check_block_inner(&mut self, block_id: BlockId) -> Ty {
        let block = self.module.block(block_id);
        // 语句级诊断恢复边界：单条语句检查失败时只影响该语句本身——出错的值
        // 已由 `lower_type` 的保守降级记为 `Ty::Unknown`（吸收型），诊断写入
        // 结果后继续遍历后续语句。这样同一个函数体内多条独立语句的错误会全部
        // 报出，而不是在第一条错误处放弃整个函数体；恢复只在语句边界发生，
        // 不会跳过整块、不会凭错误恢复出部分 AST/MIR。
        for &stmt_id in &block.statements {
            self.check_stmt(stmt_id);
        }

        let expected_return = self.current_return.clone();
        block
            .tail
            .map(|expr_id| {
                // 块尾值把句柄带出本块属于所有权转移，不算「未消费」。
                self.note_task_handle_escape(expr_id);
                self.check_expr(expr_id, expected_return.as_ref())
            })
            .unwrap_or_else(void_ty)
    }

    fn check_stmt(&mut self, stmt_id: StmtId) {
        let stmt = self.module.stmt(stmt_id);
        match &stmt.kind {
            StmtKind::Let {
                mutable,
                pattern,
                ty,
                value,
            } => {
                let declared_ty = ty.map(|ty_id| lower_type(self.module, self.resolution, ty_id));
                // 只有由新语法 `go` 产生的句柄（以及它在绑定之间的转移）才纳入
                // 仿射检查：旧 `async`/`spawn` 的 TaskHandle 仍由 S0 的
                // await/move 语义处理，S1 期间必须保持原行为。
                let affine_source = self.is_tracked_task_handle_source(*value);
                self.note_task_handle_escape(*value);
                let value_ty = self.check_expr(*value, declared_ty.as_ref());
                if let Some(expected) = declared_ty.as_ref() {
                    self.report_type_mismatch_stmt(
                        stmt_id,
                        expected,
                        &value_ty,
                        "local binding value",
                    );
                    self.bind_pattern(*pattern, expected);
                } else {
                    self.bind_pattern(*pattern, &value_ty);
                }
                if !*mutable
                    && let PatternKind::Binding(local_id) = &self.module.pattern(*pattern).kind
                {
                    self.immutable_local_values.insert(*local_id, *value);
                }
                if *mutable {
                    self.record_mutable_pattern_bindings(*pattern);
                }
                self.check_let_pattern_is_irrefutable(*pattern, *mutable);
                // `let _ = go f();` 会让句柄立刻丢失而无人消费：T-01 要求显式
                // join/cancel/detach，或改用语句式 `go f();` 挂到 nursery。
                if matches!(&self.module.pattern(*pattern).kind, PatternKind::Wildcard)
                    && matches!(&self.module.expr(*value).kind, ExprKind::Go(_))
                {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "a task handle cannot be discarded with `_`; write `go f();` to attach the task to the enclosing scope",
                        )
                        .with_label(
                            Label::new(stmt.span).with_message("task handle discarded here"),
                        ),
                    );
                }
                // 句柄式 `go` 绑定的是仿射句柄：记到当前块，退出时若仍未
                // 消费或转移就报错（T-01）。
                if affine_source
                    && matches!(value_ty, Ty::TaskHandle(_))
                    && let PatternKind::Binding(local_id) = &self.module.pattern(*pattern).kind
                {
                    self.push_pending_task_handle(*local_id, stmt.span);
                }
            }
            StmtKind::Return(expr) => {
                let expected_return = self.current_return.clone();
                let actual = expr
                    .map(|expr_id| {
                        // 返回句柄是所有权转移（T-08）。
                        self.note_task_handle_escape(expr_id);
                        self.reject_borrow_escape(expr_id, "borrow returned here");
                        self.check_expr(expr_id, expected_return.as_ref())
                    })
                    .unwrap_or_else(void_ty);
                if let Some(expected) = &expected_return {
                    self.report_type_mismatch_stmt(stmt_id, expected, &actual, "return value");
                }
            }
            StmtKind::Defer(expr) => {
                self.check_expr(*expr, None);
            }
            StmtKind::Break => {
                if self.loop_depth == 0 {
                    self.diagnostics.push(
                        Diagnostic::error("`break` is only allowed inside loop bodies".to_string())
                            .with_label(
                                Label::new(self.module.stmt(stmt_id).span)
                                    .with_message("`break` used here"),
                            ),
                    );
                }
            }
            StmtKind::Continue => {
                if self.loop_depth == 0 {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "`continue` is only allowed inside loop bodies".to_string(),
                        )
                        .with_label(
                            Label::new(self.module.stmt(stmt_id).span)
                                .with_message("`continue` used here"),
                        ),
                    );
                }
            }
            StmtKind::While { condition, body } => {
                self.check_bool_condition(*condition, "while condition");
                self.loop_depth += 1;
                self.check_block_statement_scoped(*body);
                self.loop_depth -= 1;
            }
            StmtKind::Loop { body } => {
                self.loop_depth += 1;
                self.check_block_statement_scoped(*body);
                self.loop_depth -= 1;
            }
            StmtKind::For {
                is_await,
                pattern,
                iterable,
                body,
                ..
            } => {
                if *is_await && !self.in_async_function {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "`for await` is only allowed inside `async fn`".to_string(),
                        )
                        .with_label(
                            Label::new(self.module.stmt(stmt_id).span)
                                .with_message("`for await` used here"),
                        ),
                    );
                }
                let iterable_ty = self.check_expr(*iterable, None);
                let item_ty =
                    self.iterable_item_ty(&iterable_ty, *is_await, self.module.stmt(stmt_id).span);
                self.bind_pattern(*pattern, &item_ty);
                self.loop_depth += 1;
                self.check_block_statement_scoped(*body);
                self.loop_depth -= 1;
            }
            StmtKind::Expr { expr, .. } => {
                self.check_expr_statement(*expr);
            }
        }
    }

    fn check_expr_statement(&mut self, expr_id: ExprId) {
        match &self.module.expr(expr_id).kind {
            // 语句式 `go f();`：结果被丢弃，任务挂到最内层 nursery，由
            // scope/函数退出统一 join+free，不产生需要消费的句柄（C-04/T-07）。
            ExprKind::Go(call) => {
                let call = *call;
                self.check_go_statement(expr_id, call);
                self.insert_statement_expr_type(expr_id);
            }
            // `scope { ... };` 作为语句时块尾值被丢弃，但块内的任务仍归它的
            // nursery 所有，因此照常检查块本身。
            ExprKind::Scope(block_id) => {
                let ty = self.check_block(*block_id);
                self.expr_types.insert(expr_id, ty);
            }
            ExprKind::Block(block_id) => {
                self.check_block_statement(*block_id);
                self.insert_statement_expr_type(expr_id);
            }
            ExprKind::Unsafe(block_id) => {
                let block_id = *block_id;
                self.check_unsafe_block_statement(block_id);
                self.insert_statement_expr_type(expr_id);
            }
            ExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.check_bool_condition(*condition, "if condition");
                self.check_block_statement(*then_branch);
                if let Some(else_expr) = else_branch {
                    self.check_expr_statement(*else_expr);
                }
                self.insert_statement_expr_type(expr_id);
            }
            _ => {
                self.check_expr(expr_id, None);
            }
        }
    }

    /// Type a statement-position expression from how control flows out of it.
    ///
    /// An expression statement produces no value, so it is `Void` — unless no path through it
    /// ever hands control back to the enclosing block. Such a statement is a bottom value, and
    /// typing it `Void` would claim it produces one: a diverging `if` in statement position
    /// would then be lowered into a destination temporary that `Void` never fills, which the
    /// backend cannot give a type. `Never` says what is true — the statement leaves — and the
    /// MIR lowering for a `Never` statement stops the block there.
    fn insert_statement_expr_type(&mut self, expr_id: ExprId) {
        let ty = if self.expr_flow(expr_id).falls_through {
            void_ty()
        } else {
            never_ty()
        };
        self.expr_types.insert(expr_id, ty);
    }

    fn check_unsafe_block(&mut self, block_id: BlockId) -> Ty {
        self.unsafe_depth += 1;
        let ty = self.check_block(block_id);
        self.unsafe_depth -= 1;
        ty
    }

    fn check_unsafe_block_statement(&mut self, block_id: BlockId) {
        self.unsafe_depth += 1;
        self.check_block_statement(block_id);
        self.unsafe_depth -= 1;
    }

    /// 检查 `go` 前缀表达式（规范 C-01），返回 `Task[Ret]`。
    ///
    /// 操作数必须是一次调用：解析器已经拒绝 `go f(1) + 1` 之类的形状，这里
    /// 再拒绝方法调用——方法接收者需要被复制进任务帧，S1 只把自由函数与
    /// 函数值当作任务入口。
    fn check_go_expr(&mut self, expr_id: ExprId, call: ExprId) -> Ty {
        if self.body_depth == 0 {
            self.diagnostics.push(
                Diagnostic::error(
                    "`go` is only allowed inside a function or closure body",
                )
                .with_label(
                    Label::new(self.module.expr(expr_id).span)
                        .with_message("`go` used outside a function body"),
                ),
            );
            self.check_expr(call, None);
            return Ty::TaskHandle(Box::new(Ty::Unknown));
        }

        let (callee, args) = match &self.module.expr(call).kind {
            ExprKind::Call { callee, args } => (*callee, args.clone()),
            // 理论上解析器已保证，这里兜底以免后端收到非调用操作数。
            _ => {
                self.diagnostics.push(
                    Diagnostic::error("`go` expects a function call as its operand")
                        .with_label(
                            Label::new(self.module.expr(call).span)
                                .with_message("not a call"),
                        ),
                );
                self.check_expr(call, None);
                return Ty::TaskHandle(Box::new(Ty::Unknown));
            }
        };

        if matches!(self.module.expr(callee).kind, ExprKind::Member { .. }) {
            self.diagnostics.push(
                Diagnostic::error(
                    "`go` cannot spawn a method call; wrap it in a free function that takes the receiver as an argument",
                )
                .with_label(
                    Label::new(self.module.expr(callee).span)
                        .with_message("method callee is not a task entry"),
                ),
            );
        }

        let result_ty = self.check_call(call, callee, &args, None);
        // 直接调 check_call 绕过了 check_expr 的写入，这里补上调用表达式的
        // 类型，MIR/codegen 才能按普通调用读取它。
        self.expr_types.insert(call, result_ty.clone());
        Ty::TaskHandle(Box::new(result_ty))
    }

    /// 语句式 `go f(args);`：任务由最内层 nursery 接管（C-04/T-07），
    /// 结果被丢弃，因此这里返回 void 且不登记仿射句柄。
    fn check_go_statement(&mut self, expr_id: ExprId, call: ExprId) {
        let ty = self.check_go_expr(expr_id, call);
        // 句柄形态在语句位置被丢弃；只有 `go f();` 的丢弃是合法的。
        match ty {
            Ty::TaskHandle(_) => {
                self.expr_types.insert(expr_id, void_ty());
            }
            other => {
                self.expr_types.insert(expr_id, other);
            }
        }
    }

    /// 登记一个待消费的任务句柄。
    fn push_pending_task_handle(&mut self, local_id: LocalId, span: Span) {
        if let Some(frame) = self.task_handle_scopes.last_mut() {
            frame.push(PendingTaskHandle {
                local: local_id,
                span,
            });
        }
    }

    /// 块退出时检查本层登记的句柄是否都被消费或转移（T-01）。
    fn finish_task_handle_scope(&mut self) {
        let Some(frame) = self.task_handle_scopes.pop() else {
            return;
        };
        for pending in frame {
            let name = self.module.local(pending.local).name.clone();
            self.diagnostics.push(
                Diagnostic::error(format!(
                    "task handle `{name}` is never consumed; join, try_join, cancel or std.task.detach it"
                ))
                .with_label(
                    Label::new(pending.span).with_message("unconsumed task handle"),
                ),
            );
        }
    }

    /// 从一个表达式里取出它引用的局部变量（仅直接的名字引用）。
    fn task_handle_binding_local(&self, expr_id: ExprId) -> Option<LocalId> {
        match &self.module.expr(expr_id).kind {
            ExprKind::Name(_) => match self.resolution.expr_resolution(expr_id) {
                Some(ValueResolution::Local(local_id)) => Some(*local_id),
                _ => None,
            },
            _ => None,
        }
    }

    /// 判断一个表达式是不是「新语法产生的仿射句柄」的来源。
    ///
    /// `go f()` 本身产生新句柄；`let u = t` 这类名字转移继承句柄身份。
    /// 其他 TaskHandle 值（旧 `async` 调用、`spawn`、函数参数）不进入 S1
    /// 的仿射表，避免改变旧 async 语义。
    fn is_tracked_task_handle_source(&self, expr_id: ExprId) -> bool {
        match &self.module.expr(expr_id).kind {
            ExprKind::Go(_) => true,
            ExprKind::Name(_) => self
                .task_handle_binding_local(expr_id)
                .is_some_and(|local_id| self.has_pending_task_handle(local_id)),
            _ => false,
        }
    }

    fn has_pending_task_handle(&self, local_id: LocalId) -> bool {
        self.task_handle_scopes
            .iter()
            .rev()
            .any(|frame| frame.iter().any(|pending| pending.local == local_id))
    }

    /// 消费一个任务句柄（join/try_join/cancel，T-03）。
    ///
    /// 从待消费表里摘掉；找不到说明它属于更内层的作用域或已被消费过，
    /// 再次消费就是仿射性违规。
    fn consume_task_handle(&mut self, local_id: LocalId, span: Span) {
        if self.take_pending_task_handle(local_id).is_some() {
            self.task_handle_consumed.insert(local_id);
            return;
        }
        // 句柄可能来自参数、投影或此前的转移，这类形态不在待消费表里，
        // 消费它是合法的；只有确实被消费/转移过的名字再消费一次才报错。
        if !self.task_handle_consumed.contains(&local_id) {
            return;
        }
        let name = self.module.local(local_id).name.clone();
        self.diagnostics.push(
            Diagnostic::error(format!(
                "task handle `{name}` is used after it was already consumed or moved"
            ))
            .with_label(Label::new(span).with_message("handle used here")),
        );
    }

    /// 把句柄出现在移动位置记为所有权转移：返回、传参、绑定、块尾值。
    ///
    /// T-08 允许句柄跨函数边界转移，责任随之落到接收方；因此这里只从待
    /// 消费表里移除，不再报「未消费」。
    fn note_task_handle_escape(&mut self, expr_id: ExprId) {
        let Some(local_id) = self.task_handle_binding_local(expr_id) else {
            return;
        };
        if self.take_pending_task_handle(local_id).is_some() {
            self.task_handle_consumed.insert(local_id);
        }
    }

    /// 句柄赋值 `target = value`：把消费责任从右值转移到目标局部变量（T-01）。
    ///
    /// 目标原先持有的未消费句柄若被直接覆盖，就是一次静默丢弃，按仿射性
    /// 规则报错；目标是一个新绑定的局部变量时，它从这一行起被登记为待消费。
    /// 写进字段/数组元素的句柄属于聚合值的拥有者，不在这里登记仿射性。
    fn check_task_handle_assignment(&mut self, left: ExprId, right: ExprId) {
        let Some(local_id) = self.task_handle_binding_local(left) else {
            return;
        };
        if self.take_pending_task_handle(local_id).is_some() {
            let name = self.module.local(local_id).name.clone();
            self.diagnostics.push(
                Diagnostic::error(format!(
                    "task handle `{name}` is overwritten before it is consumed; join, try_join, cancel or std.task.detach it"
                ))
                .with_label(
                    Label::new(self.module.expr(left).span)
                        .with_message("handle overwritten here"),
                ),
            );
        }
        self.task_handle_consumed.remove(&local_id);
        // 右值来自另一个局部句柄时，所有权从它转移到这里：摘掉它的待消费
        // 记录并记为已转移，之后再用它会命中「已消费或已移动」诊断。
        if let Some(source) = self.task_handle_binding_local(right)
            && self.take_pending_task_handle(source).is_some()
        {
            self.task_handle_consumed.insert(source);
        }
        self.push_pending_task_handle(local_id, self.module.expr(left).span);
    }

    fn take_pending_task_handle(&mut self, local_id: LocalId) -> Option<Span> {
        for frame in self.task_handle_scopes.iter_mut().rev() {
            if let Some(index) = frame.iter().position(|pending| pending.local == local_id) {
                return Some(frame.remove(index).span);
            }
        }
        None
    }

    /// `try_join` 的结果类型：`Option[T]`（T-04）。
    ///
    /// 当前模块用 `use std.option.Option as Option` 导入了这个枚举时，按导入
    /// 绑定解析成真实的枚举项 `Ty::Item`：match 模式匹配需要枚举项 id 才能
    /// 判断模式覆盖了哪个变体。没有导入时保留 `Ty::Import` 拼写——结果仍然
    /// 可以丢弃（`t.try_join();`），只有需要把值材料化成 Option 时才要求导入。
    fn option_result_ty(&self, output: Ty) -> Ty {
        for scope in self.resolution.scopes.scopes() {
            for binding in &scope.type_bindings {
                let TypeResolution::Import(import_binding) = &binding.resolution else {
                    continue;
                };
                if import_binding.path.segments.join(".") != "std.option.Option" {
                    continue;
                }
                if let Some(item_id) = local_item_for_import_binding(self.module, import_binding) {
                    return Ty::Item {
                        item_id,
                        name: item_display_name(self.module, item_id),
                        args: vec![output],
                    };
                }
            }
        }
        Ty::Import {
            path: "std.option.Option".to_owned(),
            args: vec![output],
        }
    }
    /// `Task` 是编译器内建句柄类型（T-02），不是普通结构体；它的
    /// join/try_join/cancel/`__detach`/check_cancelled 在类型检查里直接处理，
    /// 不走成员查找。返回 `Some` 表示这次调用已被识别。
    fn check_task_handle_method_call(&mut self, callee: ExprId, args: &[CallArg]) -> Option<Ty> {
        let ExprKind::Member {
            object,
            field,
            field_span,
        } = &self.module.expr(callee).kind
        else {
            return None;
        };
        if !matches!(
            field.as_str(),
            "join" | "try_join" | "cancel" | "__detach" | "check_cancelled"
        ) {
            return None;
        }
        let (object, field_span, method_name) = (*object, *field_span, field.clone());
        let object_ty = self.check_expr(object, None);
        let Ty::TaskHandle(output) = object_ty else {
            return None;
        };

        if !args.is_empty() {
            self.diagnostics.push(
                Diagnostic::error(format!("`Task::{method_name}` takes no arguments"))
                    .with_label(Label::new(field_span).with_message("method declared here")),
            );
        }
        // 参数仍要定型，避免后端看到没有类型的表达式。
        for arg in args {
            match arg {
                CallArg::Positional(expr) | CallArg::Named { value: expr, .. } => {
                    self.check_expr(*expr, None);
                }
            }
        }

        let consumes = matches!(
            method_name.as_str(),
            "join" | "try_join" | "cancel" | "__detach"
        );
        if consumes && let Some(local_id) = self.task_handle_binding_local(object) {
            self.consume_task_handle(local_id, self.module.expr(object).span);
        } else if method_name == "check_cancelled"
            && let Some(local_id) = self.task_handle_binding_local(object)
        {
            // check_cancelled 借用句柄，不消费；这里什么也不做。
            let _ = local_id;
        }

        let result_ty = match method_name.as_str() {
            "join" => *output,
            "cancel" | "__detach" => void_ty(),
            "check_cancelled" => Ty::Builtin(BuiltinType::Bool),
            "try_join" => {
                // 规范 T-04：`try_join(move self) -> Option[T]`。
                self.option_result_ty((*output).clone())
            }
            _ => Ty::Unknown,
        };
        Some(result_ty)
    }

    fn check_block_statement(&mut self, block_id: BlockId) {
        let block = self.module.block(block_id);
        for &stmt_id in &block.statements {
            self.check_stmt(stmt_id);
        }
        if let Some(tail) = block.tail {
            self.check_expr_statement(tail);
        }
    }

    /// 语句位置的块不产生值：块尾表达式按语句检查（不与其他分支统一类型），
    /// 但仍按块压入/弹出任务句柄表——循环体每轮都开一个新的句柄作用域（T-07）。
    fn check_block_statement_scoped(&mut self, block_id: BlockId) {
        self.task_handle_scopes.push(Vec::new());
        self.check_block_statement(block_id);
        self.finish_task_handle_scope();
    }

    fn check_expr(&mut self, expr_id: ExprId, expected: Option<&Ty>) -> Ty {
        let expr = self.module.expr(expr_id);
        let ty = match &expr.kind {
            ExprKind::Name(_) => self.check_name_expr(expr_id),
            ExprKind::Integer(value) => self.check_integer_literal(expr_id, value, expected),
            ExprKind::String { .. } => Ty::Builtin(ql_resolve::BuiltinType::String),
            ExprKind::Bool(_) => Ty::Builtin(ql_resolve::BuiltinType::Bool),
            ExprKind::NoneLiteral => match expected {
                Some(expected) if matches!(expected, Ty::Pointer { .. }) => expected.clone(),
                Some(expected) if !expected.is_unknown() => {
                    self.diagnostics.push(
                        Diagnostic::error(format!(
                            "`none` is only supported as a raw pointer value, found `{expected}`"
                        ))
                        .with_label(
                            Label::new(self.module.expr(expr_id).span)
                                .with_message("`none` used here"),
                        ),
                    );
                    Ty::Unknown
                }
                // A bare `none` is a raw null constant. Typing it as `<unknown>` would let it
                // satisfy every expected type and reach the backend as a pointer stored into a
                // non-pointer slot, so it gets the untyped raw pointer type instead.
                _ => none_null_pointer_ty(),
            },
            ExprKind::Tuple(items) => Ty::Tuple(
                items
                    .iter()
                    .map(|&item| self.check_expr(item, None))
                    .collect(),
            ),
            ExprKind::Array(items) => self.check_array_literal(expr_id, items, expected),
            ExprKind::RepeatArray {
                value,
                len,
                len_span,
            } => self.check_repeat_array_literal(expr_id, *value, len, *len_span, expected),
            ExprKind::Block(block_id) => self.check_block(*block_id),
            ExprKind::Unsafe(block_id) => self.check_unsafe_block(*block_id),
            // 句柄式 `go f()`：普通调用的结果类型外面包一层 `Task`。类型规则
            // 完全复用普通调用检查，仿射性由块退出时统一检查（C-01/T-02）。
            ExprKind::Go(call) => {
                let call = *call;
                self.check_go_expr(expr_id, call)
            }
            // `scope { ... }` 是表达式，值就是块尾值（无尾值时是 void，C-07）。
            ExprKind::Scope(block_id) => self.check_block(*block_id),
            ExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.check_bool_condition(*condition, "if condition");
                let then_ty = self.check_block(*then_branch);
                if let Some(else_expr) = else_branch {
                    let else_ty = self.check_expr(*else_expr, expected);
                    self.unify_flowing_branch_types(
                        expr_id,
                        then_ty,
                        self.block_flow(*then_branch),
                        else_ty,
                        self.expr_flow(*else_expr),
                        "if branches",
                    )
                } else {
                    void_ty()
                }
            }
            ExprKind::Match { value, arms } => {
                let value_ty = self.check_expr(*value, None);
                self.check_match(expr_id, *value, &value_ty, arms, expected)
            }
            ExprKind::Closure { params, body, .. } => self.check_closure(params, *body, expected),
            ExprKind::Call { callee, args } => self.check_call(expr_id, *callee, args, expected),
            ExprKind::Member { object, field, .. } => {
                self.check_member(expr_id, *object, field, expected)
            }
            ExprKind::Bracket { target, items } => self.check_bracket(expr_id, *target, items),
            ExprKind::StructLiteral { .. } => self.check_struct_literal(expr_id, expected),
            ExprKind::Binary { left, op, right } => self.check_binary(expr_id, *left, *op, *right),
            ExprKind::Unary { op, expr } => self.check_unary(expr_id, *op, *expr, expected),
            ExprKind::Cast { expr, ty } => self.check_cast(expr_id, *expr, *ty),
            ExprKind::SizeOf { ty, is_align } => self.check_sizeof(expr_id, *ty, *is_align),
            ExprKind::Question(expr) => self.check_question(expr_id, *expr),
        };
        self.expr_types.insert(expr_id, ty.clone());
        ty
    }

    fn require_unsafe_context(&mut self, expr_id: ExprId, message: &str, label: &str) -> bool {
        if self.unsafe_depth > 0 {
            return true;
        }
        self.diagnostics
            .push(Diagnostic::error(message.to_string()).with_label(
                Label::new(self.module.expr(expr_id).span).with_message(label.to_string()),
            ));
        false
    }

    fn check_unary(
        &mut self,
        expr_id: ExprId,
        op: ql_ast::UnaryOp,
        operand: ExprId,
        expected: Option<&Ty>,
    ) -> Ty {
        match op {
            ql_ast::UnaryOp::Not => {
                let operand_ty =
                    self.check_expr(operand, Some(&Ty::Builtin(ql_resolve::BuiltinType::Bool)));
                if operand_ty.is_unknown() {
                    return Ty::Unknown;
                }
                if self.value_is_bool(&operand_ty) {
                    return Ty::Builtin(ql_resolve::BuiltinType::Bool);
                }

                self.diagnostics.push(
                    Diagnostic::error(format!(
                        "`!` requires a `Bool` operand, found `{operand_ty}`"
                    ))
                    .with_label(
                        Label::new(self.module.expr(expr_id).span).with_message("`!` used here"),
                    ),
                );
                Ty::Unknown
            }
            ql_ast::UnaryOp::BitNot => {
                let operand_ty = self.check_expr(operand, None);
                // `~` keeps the operand's own integer type and width.
                if let Some(ty) = self.bitwise_value_ty(&operand_ty) {
                    return ty;
                }

                let message = format!("`~` requires an integer operand, found `{operand_ty}`");
                self.diagnostics.push(Diagnostic::error(message).with_label(
                    Label::new(self.module.expr(expr_id).span).with_message("`~` used here"),
                ));
                Ty::Unknown
            }
            ql_ast::UnaryOp::Neg => self.check_negation(expr_id, operand, expected),
            ql_ast::UnaryOp::Await => {
                let operand_ty = self.check_expr(operand, None);
                if !self.in_async_function {
                    self.diagnostics.push(
                        Diagnostic::error("`await` is only allowed inside `async fn`".to_string())
                            .with_label(
                                Label::new(self.module.expr(expr_id).span)
                                    .with_message("`await` used here"),
                            ),
                    );
                    return Ty::Unknown;
                }
                if let Some(result_ty) = operand_ty.task_output() {
                    return result_ty.clone();
                }

                let diagnostic = if matches!(&self.module.expr(operand).kind, ExprKind::Call { .. })
                {
                    Diagnostic::error(
                        "`await` currently requires calling an `async fn`".to_string(),
                    )
                    .with_label(
                        Label::new(self.module.expr(expr_id).span)
                            .with_message("`await` used with a non-async call"),
                    )
                } else {
                    Diagnostic::error(
                        "`await` currently requires an async task handle operand".to_string(),
                    )
                    .with_label(
                        Label::new(self.module.expr(expr_id).span)
                            .with_message("`await` used with a non-task operand"),
                    )
                };
                self.diagnostics.push(diagnostic);
                Ty::Unknown
            }
            ql_ast::UnaryOp::Spawn => {
                let operand_ty = self.check_expr(operand, None);
                if !self.in_async_function {
                    self.diagnostics.push(
                        Diagnostic::error("`spawn` is only allowed inside `async fn`".to_string())
                            .with_label(
                                Label::new(self.module.expr(expr_id).span)
                                    .with_message("`spawn` used here"),
                            ),
                    );
                    return Ty::Unknown;
                }

                if let Some(result_ty) = operand_ty.task_output() {
                    Ty::TaskHandle(Box::new(result_ty.clone()))
                } else {
                    let diagnostic = if matches!(
                        &self.module.expr(operand).kind,
                        ExprKind::Call { .. }
                    ) {
                        Diagnostic::error(
                                "`spawn` currently requires calling an `async fn` or task-handle helper"
                                    .to_string(),
                            )
                            .with_label(
                                Label::new(self.module.expr(expr_id).span)
                                    .with_message("`spawn` used with a non-task call"),
                            )
                    } else {
                        Diagnostic::error(
                            "`spawn` currently requires an async task handle operand".to_string(),
                        )
                        .with_label(
                            Label::new(self.module.expr(expr_id).span)
                                .with_message("`spawn` used with a non-task operand"),
                        )
                    };
                    self.diagnostics.push(diagnostic);
                    Ty::Unknown
                }
            }
            ql_ast::UnaryOp::Deref => {
                let operand_ty = self.check_expr(operand, None);
                // Reading through a `&T` parameter is the whole point of the
                // borrow, and it is read-only by construction, so it does not
                // need the `unsafe` block a hand-written raw pointer does.
                if !self.is_borrow_param_expr(operand)
                    && !self.require_unsafe_context(
                        expr_id,
                        "dereferencing a raw pointer requires an `unsafe` block",
                        "raw pointer dereference here",
                    )
                {
                    return Ty::Unknown;
                }
                match self.transparent_value_ty(&operand_ty) {
                    Ty::Pointer { inner, .. } => inner.as_ref().clone(),
                    _ => {
                        self.diagnostics.push(
                            Diagnostic::error(format!(
                                "cannot dereference `{operand_ty}`; only raw pointers can be dereferenced"
                            ))
                            .with_label(
                                Label::new(self.module.expr(expr_id).span)
                                    .with_message("dereference here"),
                            ),
                        );
                        Ty::Unknown
                    }
                }
            }
            ql_ast::UnaryOp::AddressOf => {
                let operand_ty = self.check_expr(operand, None);
                if !self.require_unsafe_context(
                    expr_id,
                    "taking the address of a value requires an `unsafe` block",
                    "address-of expression here",
                ) {
                    return Ty::Unknown;
                }

                if self.address_of_place(operand) {
                    Ty::Pointer {
                        is_const: self.address_of_binding_is_const(self.address_of_base(operand)),
                        inner: Box::new(operand_ty),
                    }
                } else {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "cannot take the address of this expression; only local bindings, and fields or elements projected from them, can be borrowed into a raw pointer"
                                .to_string(),
                        )
                        .with_label(
                            Label::new(self.module.expr(expr_id).span)
                                .with_message("address-of expression here"),
                        ),
                    );
                    Ty::Unknown
                }
            }
        }
    }

    /// Whether `expr_id` names storage a raw pointer can point at.
    ///
    /// A bare local binding, parameter, or `self` names its own slot. A field or
    /// single-element index projection over such a binding names a slot *inside*
    /// that storage, so `&holder.value` and `&values[1]` borrow the caller's
    /// value rather than a temporary copy of it. Every other expression
    /// (`&(1 + 1)`, `&call()`, `&*pointer`) evaluates to a value with no slot
    /// behind it, so it stays refused.
    fn address_of_place(&self, expr_id: ExprId) -> bool {
        match &self.module.expr(expr_id).kind {
            ExprKind::Name(_) => matches!(
                self.resolution.expr_resolution(expr_id),
                Some(ValueResolution::Local(_))
                    | Some(ValueResolution::Param(_))
                    | Some(ValueResolution::SelfValue)
            ),
            // A field selects storage inside its receiver; a method does not, so
            // `holder.method` stays a function value rather than a place.
            ExprKind::Member { object, .. } => {
                matches!(
                    self.member_targets.get(&expr_id),
                    Some(MemberTarget::Field(_))
                ) && self.address_of_place(*object)
            }
            ExprKind::Bracket { target, items } if items.len() == 1 => {
                self.address_of_index_place(*target, items[0])
            }
            _ => false,
        }
    }

    /// Whether `&target[index]` names element storage.
    ///
    /// Arrays project with a run-time index, which the backend lowers with a
    /// `getelementptr` on the index operand. Tuples project by position only, so
    /// they need a non-negative literal index — the same restriction assignment
    /// through tuple indexing already applies. The element type has to be known as
    /// well, because the backend cannot lower a projection into `Unknown`.
    fn address_of_index_place(&self, target: ExprId, index: ExprId) -> bool {
        if !self.address_of_place(target) {
            return false;
        }
        let Some(target_ty) = self.expr_types.get(&target) else {
            return false;
        };
        match &self.transparent_receiver_ty(target_ty) {
            Ty::Array { element, .. } => !element.is_unknown(),
            Ty::Tuple(items) => self
                .int_literal_expr(index, &mut HashSet::new())
                .filter(|index| *index >= 0 && (*index as usize) < items.len())
                .and_then(|index| items.get(index as usize))
                .is_some_and(|item_ty| !item_ty.is_unknown()),
            _ => false,
        }
    }

    /// The binding whose slot an address-of expression ultimately borrows.
    ///
    /// A projected place borrows storage inside its base, so constness follows
    /// that base rather than the projection.
    fn address_of_base(&self, expr_id: ExprId) -> ExprId {
        match &self.module.expr(expr_id).kind {
            ExprKind::Member { object, .. } => self.address_of_base(*object),
            ExprKind::Bracket { target, .. } => self.address_of_base(*target),
            _ => expr_id,
        }
    }

    /// `&x` borrows the binding's own slot, so the pointer's constness has to follow
    /// the binding rather than default to `*mut`: only a `var` binding (or `var self`)
    /// can be written through. Parameters are never assignable, so they stay `*const`.
    ///
    /// A projection keeps its base's constness: `&holder.value` over a `var holder`
    /// is a `*mut` because the field can be written through it.
    fn address_of_binding_is_const(&self, expr_id: ExprId) -> bool {
        match self.resolution.expr_resolution(expr_id) {
            Some(ValueResolution::Local(local_id)) => !self.mutable_locals.contains(local_id),
            Some(ValueResolution::SelfValue) => !self.self_is_mutable,
            _ => true,
        }
    }

    /// Type one call argument whose parameter is declared `x: &T`.
    ///
    /// A borrow parameter is stored as a `*const T` pointer — that is its HIR
    /// type and its ABI — but the call site spells the argument as the borrow
    /// `&value`. The borrow does not need the `unsafe` block a hand-written raw
    /// pointer does: `&T` values can only be passed on to other `&T`
    /// parameters, never stored in a local, field, container or return value,
    /// so a borrow never outlives the call it is created for.
    fn check_borrow_argument(&mut self, expr_id: ExprId, expected: &Ty) -> Ty {
        let borrow_operand = match &self.module.expr(expr_id).kind {
            ExprKind::Unary {
                op: ql_ast::UnaryOp::AddressOf,
                expr: operand,
            } => Some(*operand),
            _ => None,
        };
        let Some(operand) = borrow_operand else {
            // Not a fresh borrow: the argument must already be a value of the
            // parameter's pointer type (forwarding a `&T` parameter, or a raw
            // pointer produced inside an `unsafe` block).
            let actual = self.check_expr(expr_id, Some(expected));
            if !actual.is_unknown() && !self.value_compatible(expected, &actual) {
                let expected_ty = self
                    .value_pointer(expected)
                    .map(|(_, pointee)| format!("&{pointee}"))
                    .unwrap_or_else(|| expected.to_string());
                self.diagnostics.push(
                    Diagnostic::error(format!(
                        "expected a borrow `{expected_ty}` for this argument, found `{actual}`"
                    ))
                    .with_label(
                        Label::new(self.module.expr(expr_id).span)
                            .with_message("argument passed here"),
                    ),
                );
            }
            return actual;
        };

        let operand_ty = self.check_expr(operand, None);
        // The parameter type is the raw pointer the borrow lowers to; its
        // pointee is the type the caller's place has to have.
        let Some((_, pointee)) = self.value_pointer(expected) else {
            return Ty::Unknown;
        };
        if !self.address_of_place(operand) {
            self.diagnostics.push(
                Diagnostic::error(
                    "cannot borrow this expression; only local bindings, and fields or elements projected from them, can be borrowed"
                        .to_string(),
                )
                .with_label(
                    Label::new(self.module.expr(expr_id).span)
                        .with_message("borrow argument here"),
                ),
            );
            return Ty::Unknown;
        }
        if !operand_ty.is_unknown() && !self.value_compatible(&pointee, &operand_ty) {
            self.report_type_mismatch_expr(Some(operand), &pointee, &operand_ty, "borrowed value");
        }
        let borrowed = if operand_ty.is_unknown() {
            pointee
        } else {
            operand_ty
        };
        // A borrow is always read-only, even when it borrows a `var` local, so
        // the pointer the checker records is `*const`.
        let ty = Ty::Pointer {
            is_const: true,
            inner: Box::new(borrowed),
        };
        self.expr_types.insert(expr_id, ty.clone());
        ty
    }

    /// Whether `expr_id` names a `&T` parameter binding of the enclosing function.
    fn is_borrow_param_expr(&self, expr_id: ExprId) -> bool {
        if !matches!(self.module.expr(expr_id).kind, ExprKind::Name(_)) {
            return false;
        }
        matches!(
            self.resolution.expr_resolution(expr_id),
            Some(ValueResolution::Param(binding)) if self.borrow_params.contains(binding)
        )
    }

    /// Reject handing a borrow parameter back to the caller.
    ///
    /// There is no lifetime system, so a returned `&T` could outlive the place
    /// it borrows. Only the direct return of the parameter is diagnosed: a copy
    /// of the pointer can still escape as a raw pointer value, which the
    /// language already puts on the same (unsafe to dereference) footing as any
    /// other raw pointer.
    fn reject_borrow_escape(&mut self, expr_id: ExprId, context: &str) {
        if !self.is_borrow_param_expr(expr_id) {
            return;
        }
        self.diagnostics.push(
            Diagnostic::error(
                "cannot return a borrow; borrow parameters are only valid for the duration of the call"
                    .to_string(),
            )
            .with_label(Label::new(self.module.expr(expr_id).span).with_message(context.to_string())),
        );
    }

    fn check_negation(&mut self, expr_id: ExprId, operand: ExprId, expected: Option<&Ty>) -> Ty {
        let expected_integer = expected
            .map(|ty| self.transparent_value_ty(ty))
            .and_then(|ty| match ty {
                Ty::Builtin(builtin) if integer_bit_width(builtin).is_some() => Some(builtin),
                _ => None,
            });

        // `-9223372036854775808` is only representable as a negation, so the range
        // check has to look at the sign and its operand together.
        let negated_literal = self.negated_integer_literal_value(operand);
        let operand_ty = if negated_literal.is_some() {
            self.literal_range_suppression += 1;
            let operand_ty = self.check_expr(operand, None);
            self.literal_range_suppression -= 1;
            operand_ty
        } else {
            self.check_expr(operand, None)
        };

        let default_ty = Ty::Builtin(ql_resolve::BuiltinType::Int);
        let Some(builtin) = expected_integer else {
            let Some(negated) = negated_literal else {
                return operand_ty;
            };
            if integer_value_fits_i128(ql_resolve::BuiltinType::Int, negated) {
                return default_ty;
            }
            self.report_integer_literal_out_of_range(
                expr_id,
                &negated.to_string(),
                ql_resolve::BuiltinType::Int,
            );
            return default_ty;
        };

        let negated = match negated_literal {
            Some(negated) => negated,
            None => {
                let Some(value) = self.int_literal(operand) else {
                    return operand_ty;
                };
                let Some(negated) = value.checked_neg() else {
                    return operand_ty;
                };
                i128::from(negated)
            }
        };

        if integer_value_fits_i128(builtin, negated) {
            return Ty::Builtin(builtin);
        }

        self.report_integer_literal_out_of_range(expr_id, &negated.to_string(), builtin);
        Ty::Builtin(builtin)
    }

    /// The value of `-<integer literal>` when the operand is a written literal.
    fn negated_integer_literal_value(&self, operand: ExprId) -> Option<i128> {
        let ExprKind::Integer(value) = &self.module.expr(operand).kind else {
            return None;
        };
        ql_ast::parse_i128_literal(value)?.checked_neg()
    }

    fn check_integer_literal(&mut self, expr_id: ExprId, value: &str, expected: Option<&Ty>) -> Ty {
        let default_ty = Ty::Builtin(ql_resolve::BuiltinType::Int);
        let expected_integer = expected
            .map(|ty| self.transparent_value_ty(ty))
            .and_then(|ty| match ty {
                Ty::Builtin(builtin) if integer_bit_width(builtin).is_some() => Some(builtin),
                _ => None,
            });

        // A literal that no integer type can represent is an error even where the
        // expected type is not an integer, so it never silently becomes `Int`.
        let Some(parsed) = ql_ast::parse_i128_literal(value) else {
            if self.literal_range_suppression == 0 {
                self.report_integer_literal_out_of_range(
                    expr_id,
                    value,
                    expected_integer.unwrap_or(ql_resolve::BuiltinType::Int),
                );
            }
            return default_ty;
        };

        let Some(expected_integer) = expected_integer else {
            if integer_value_fits_i128(ql_resolve::BuiltinType::Int, parsed) {
                return default_ty;
            }
            if self.literal_range_suppression == 0 {
                self.report_integer_literal_out_of_range(
                    expr_id,
                    value,
                    ql_resolve::BuiltinType::Int,
                );
            }
            return default_ty;
        };

        if integer_value_fits_i128(expected_integer, parsed) {
            return Ty::Builtin(expected_integer);
        }

        if self.literal_range_suppression == 0 {
            self.report_integer_literal_out_of_range(expr_id, value, expected_integer);
        }
        Ty::Builtin(expected_integer)
    }

    fn report_integer_literal_out_of_range(
        &mut self,
        expr_id: ExprId,
        value: &str,
        builtin: ql_resolve::BuiltinType,
    ) {
        let ty = Ty::Builtin(builtin);
        self.diagnostics.push(
            Diagnostic::error(format!("integer literal `{value}` does not fit `{ty}`")).with_label(
                Label::new(self.module.expr(expr_id).span).with_message("integer literal here"),
            ),
        );
    }

    /// Integer patterns match against `Int`, so their literal has to fit `Int`.
    fn check_integer_pattern_literal(&mut self, pattern_id: PatternId, value: &str) {
        let Some(parsed) = ql_ast::parse_i128_literal(value) else {
            self.report_integer_pattern_out_of_range(pattern_id, value);
            return;
        };
        if !integer_value_fits_i128(ql_resolve::BuiltinType::Int, parsed) {
            self.report_integer_pattern_out_of_range(pattern_id, value);
        }
    }

    fn report_integer_pattern_out_of_range(&mut self, pattern_id: PatternId, value: &str) {
        let ty = Ty::Builtin(ql_resolve::BuiltinType::Int);
        self.diagnostics.push(
            Diagnostic::error(format!("integer literal `{value}` does not fit `{ty}`")).with_label(
                Label::new(self.module.pattern(pattern_id).span)
                    .with_message("integer literal here"),
            ),
        );
    }

    fn int_literal(&self, expr_id: ExprId) -> Option<i64> {
        let mut visited = HashSet::new();
        self.int_literal_expr(expr_id, &mut visited)
    }

    fn check_cast(&mut self, expr_id: ExprId, operand: ExprId, ty: TypeId) -> Ty {
        let target_ty = lower_type(self.module, self.resolution, ty);
        let source_ty = self.check_expr(operand, None);

        if source_ty.is_unknown() || target_ty.is_unknown() {
            return target_ty;
        }

        if let (Ty::Builtin(source), Ty::Builtin(target)) = (
            self.transparent_value_ty(&source_ty),
            self.transparent_value_ty(&target_ty),
        ) && integer_bit_width(source).is_some()
            && integer_bit_width(target).is_some()
        {
            return Ty::Builtin(target);
        }

        // Raw pointers convert to each other and to an integer, which is how a
        // program reads the size of a type out of a null `getelementptr` and
        // how it hands typed storage to a byte oriented allocator.
        if cast_is_pointer_cast(&source_ty, &target_ty) {
            return target_ty;
        }

        self.diagnostics.push(
            Diagnostic::error(format!(
                "cast from `{source_ty}` to `{target_ty}` is not supported by `as` yet; only integer to integer, pointer to pointer, and pointer to integer casts are supported"
            ))
            .with_label(
                Label::new(self.module.expr(expr_id).span).with_message("`as` conversion here"),
            ),
        );
        target_ty
    }

    /// `sizeof(T)` / `alignof(T)` is always an `Int`: the ABI size or alignment
    /// of `T` is a compile-time constant.
    ///
    /// The type is still lowered so an unresolved or ill-formed name inside the
    /// parentheses reports, and so typeck can reject a type that has no ABI
    /// layout at all (`sizeof(())`): the backend would otherwise have nothing to
    /// fold to.
    fn check_sizeof(&mut self, expr_id: ExprId, ty: TypeId, is_align: bool) -> Ty {
        let operand_ty = lower_type(self.module, self.resolution, ty);
        if operand_ty.is_unknown() {
            // The unresolved type already reported while resolving it.
            return Ty::Builtin(BuiltinType::Int);
        }
        // `Void` carries no value at all and `Never` has no value on any path,
        // so neither has an ABI layout to report. A callable type is rejected
        // alongside them: a qlang function value is not one storable value with
        // a single layout, so there is nothing for the backend to measure.
        // Rejecting these here keeps the backend from being asked to fold a
        // layout it does not have. The unit type is fine: it is a real tuple
        // whose size is 0 and alignment 1.
        let valueless = operand_ty == void_ty()
            || operand_ty == never_ty()
            || matches!(operand_ty, Ty::Callable { .. });
        if valueless {
            let builtin = if is_align { "alignof" } else { "sizeof" };
            self.diagnostics.push(
                Diagnostic::error(format!(
                    "`{builtin}` does not accept a type without a layout, found `{operand_ty}`"
                ))
                .with_label(Label::new(self.module.expr(expr_id).span).with_message(
                    "this type has no single stored layout, so it has neither a size nor an alignment",
                )),
            );
        }
        Ty::Builtin(BuiltinType::Int)
    }

    /// `expr?` reads the success payload out of a fallible value and returns the error
    /// unchanged from the enclosing function, so both sides have to agree on one fallible
    /// enum: the operand's item, the enclosing return type's item, and the error payload.
    ///
    /// The success payload is still the expression's type on every rejected form, so the
    /// rest of the expression keeps checking instead of collapsing to `Unknown`. A rejected
    /// form records no plan, so later phases see no `?` to lower.
    fn check_question(&mut self, expr_id: ExprId, operand: ExprId) -> Ty {
        let span = self.module.expr(expr_id).span;
        let operand_ty = self.check_expr(operand, None);
        if operand_ty.is_unknown() {
            return operand_ty;
        }

        let Some(plan) = self.question_plan_for(&operand_ty) else {
            self.diagnostics.push(
                Diagnostic::error(format!(
                    "the `?` operator expects a `Result` or `Option` value, found `{operand_ty}`"
                ))
                .with_label(Label::new(span).with_message("`?` applied here"))
                .with_note(
                    "declare the value as a `Result` or `Option` enum, or remove the `?` to use it unchanged",
                ),
            );
            return Ty::Unknown;
        };

        let Some(return_ty) = self.current_return.clone() else {
            self.diagnostics.push(
                Diagnostic::error(
                    "the `?` operator cannot return early here because there is no enclosing function return type to return from",
                )
                .with_label(Label::new(span).with_message("`?` needs a function that returns a fallible type")),
            );
            return plan.success.clone();
        };

        let mut accepted = false;
        match self.question_plan_for(&return_ty) {
            None => self.diagnostics.push(
                Diagnostic::error(format!(
                    "the `?` operator can only be used in a function that returns a `Result` or `Option`, but this function returns `{return_ty}`"
                ))
                .with_label(Label::new(span).with_message("`?` used here")),
            ),
            Some(returned) if returned.fallible != plan.fallible => {
                self.diagnostics.push(
                    Diagnostic::error(format!(
                        "the `?` operator cannot propagate `{operand_ty}` from a function that returns `{return_ty}`"
                    ))
                    .with_label(Label::new(span).with_message(
                        "`?` returns the operand's error, so the operand and the function return type must be the same enum",
                    )),
                );
            }
            Some(returned) => {
                accepted =
                    self.report_question_error_type_mismatch(span, &operand_ty, &plan, &returned, &return_ty);
            }
        }

        if accepted {
            self.question_plans.insert(expr_id, plan.clone());
        }
        plan.success.clone()
    }

    /// The error a `?` propagates must already be the function's error type: `?` returns
    /// the value unchanged instead of converting it, so a differing error type is rejected
    /// here rather than silently reinterpreted.
    fn report_question_error_type_mismatch(
        &mut self,
        span: Span,
        operand_ty: &Ty,
        operand: &QuestionPlan,
        returned: &QuestionPlan,
        return_ty: &Ty,
    ) -> bool {
        let (operand_error, returned_error) = match (&operand.error, &returned.error) {
            (None, None) => return true,
            (Some(operand_error), Some(returned_error)) => (operand_error, returned_error),
            (Some(_), None) | (None, Some(_)) => {
                self.diagnostics.push(
                    Diagnostic::error(format!(
                        "the `?` operator cannot propagate `{operand_ty}` from a function that returns `{return_ty}`"
                    ))
                    .with_label(Label::new(span).with_message(
                        "`?` needs a function whose return type carries the same error value",
                    )),
                );
                return false;
            }
        };
        if self.value_compatible(returned_error, operand_error) {
            return true;
        }
        self.diagnostics.push(
            Diagnostic::error(format!(
                "the `?` operator returns the error unchanged, but `{operand_ty}` carries `{operand_error}` while this function returns `{return_ty}`, whose error type is `{returned_error}`"
            ))
            .with_label(Label::new(span).with_message("`?` propagates the error from here")),
        );
        false
    }

    /// The fallible-enum shape `?` understands: a two-variant enum named `Ok`/`Err` or
    /// `Some`/`None`, with the success payload and (for `Err`) the error payload after
    /// substituting the value's type arguments.
    ///
    /// A module that declares the enum itself is checked against its declaration. A module
    /// that only imports one — a single-file `ql check`, an interface emission, or a build
    /// before the dependency bridge is applied — has no local item, so the operator falls
    /// back to the well-known shape of the imported path (`std.result.Result`,
    /// `std.option.Option`). Any other imported path is not known to be fallible and is
    /// refused rather than guessed at from its name.
    fn question_plan_for(&self, ty: &Ty) -> Option<QuestionPlan> {
        if let Ty::Import { path, args } = ty {
            let shape = well_known_fallible_enum(path)?;
            return self.questions_plan_for_well_known(shape, args);
        }
        let Ty::Item { item_id, args, .. } = ty else {
            return None;
        };
        let ItemKind::Enum(enum_decl) = &self.module.item(*item_id).kind else {
            return None;
        };
        let variant_index = |name: &str| {
            enum_decl
                .variants
                .iter()
                .position(|variant| variant.name == name)
        };
        // Both fallible shapes return their second variant early, so the plan
        // always names the variant the failure edge rebuilds. A payload-less
        // `None` still has an error variant there; it just carries no payload,
        // which `error` (not `error_variant`) records.
        let (success_variant, error_variant) = match (variant_index("Ok"), variant_index("Err")) {
            (Some(success), Some(error)) => (success, Some(error)),
            _ => match (variant_index("Some"), variant_index("None")) {
                (Some(success), Some(error)) => (success, Some(error)),
                _ => return None,
            },
        };
        let substitutions = generic_type_substitutions(&enum_decl.generics, args)?;
        let payload_of = |index: usize| -> Option<Option<Ty>> {
            match &enum_decl.variants[index].fields {
                VariantFields::Unit => Some(None),
                VariantFields::Tuple(types) if types.len() == 1 => {
                    Some(Some(substitute_generic_ty(
                        lower_type(self.module, self.resolution, types[0]),
                        &substitutions,
                    )))
                }
                VariantFields::Tuple(_) | VariantFields::Struct(_) => None,
            }
        };
        let success = payload_of(success_variant)??;
        let error = match error_variant {
            Some(index) => payload_of(index)?,
            None => None,
        };
        Some(QuestionPlan {
            fallible: FallibleEnum::Local(*item_id),
            success_variant,
            error_variant,
            success,
            error,
        })
    }

    /// The plan for a well-known imported fallible enum, whose variants and payloads are
    /// fixed by its declaration in the stdlib rather than by an item in this module.
    ///
    /// `Result[T, E]` is `Ok(T)` / `Err(E)`; `Option[T]` is `Some(T)` / `None`, whose
    /// failure edge carries no payload. A type that does not carry the enum's own type
    /// arguments is not the shape the operator understands, so it keeps being refused.
    fn questions_plan_for_well_known(
        &self,
        shape: WellKnownFallibleEnum,
        args: &[Ty],
    ) -> Option<QuestionPlan> {
        if args.len() != shape.generic_arity {
            return None;
        }
        let success = args[0].clone();
        // `Result[T, E]` carries `E`; `Option[T]`'s `None` carries nothing.
        let error = args.get(1).cloned();
        Some(QuestionPlan {
            fallible: FallibleEnum::Imported {
                path: shape.path.to_owned(),
            },
            success_variant: 0,
            // Both well-known shapes fail through their second variant, and
            // `Option`'s `None` carries no payload there, so the index names
            // the variant rather than reusing the payload's presence.
            error_variant: Some(1),
            success,
            error,
        })
    }

    /// An overloaded name is only meaningful at a call site, where the argument
    /// types pick one declaration.
    fn check_name_expr(&mut self, expr_id: ExprId) -> Ty {
        if let Some((name, candidates)) = self.overload_group_at(expr_id) {
            let rendered = candidates
                .iter()
                .map(|&candidate| {
                    let function = self.module.function(candidate);
                    let signature =
                        Signature::from_function(self.module, self.resolution, function);
                    overload_signature_text(&name, function, &signature)
                })
                .collect::<Vec<_>>();
            self.diagnostics.push(
                Diagnostic::error(format!(
                    "overloaded function `{name}` must be called; candidates are {}",
                    render_candidate_list(&rendered)
                ))
                .with_label(
                    Label::new(self.module.expr(expr_id).span)
                        .with_message("overloaded name used here"),
                ),
            );
            return Ty::Unknown;
        }
        self.type_of_name(expr_id)
    }

    fn type_of_name(&self, expr_id: ExprId) -> Ty {
        match self.resolution.expr_resolution(expr_id) {
            Some(ValueResolution::Local(local_id)) => self
                .local_types
                .get(local_id)
                .cloned()
                .unwrap_or(Ty::Unknown),
            Some(ValueResolution::Param(binding)) => self
                .param_types
                .get(binding)
                .cloned()
                .unwrap_or(Ty::Unknown),
            Some(ValueResolution::ArrayLengthGeneric(_)) => {
                Ty::Builtin(ql_resolve::BuiltinType::Int)
            }
            Some(ValueResolution::SelfValue) => self.self_type.clone().unwrap_or(Ty::Unknown),
            Some(ValueResolution::Function(function_ref)) => {
                Ty::from_function_ref(self.module, self.resolution, *function_ref)
            }
            Some(resolution @ ValueResolution::Item(_))
            | Some(resolution @ ValueResolution::Import(_)) => self
                .item_id_for_value_resolution(resolution)
                .map(|item_id| self.value_item_ty(item_id))
                .unwrap_or(Ty::Unknown),
            None => Ty::Unknown,
        }
    }

    fn value_item_ty(&self, item_id: ItemId) -> Ty {
        // Same-file single-segment import aliases can reuse local item value semantics
        // without pretending the full module graph already exists.
        match &self.module.item(item_id).kind {
            ItemKind::Function(function) => {
                Ty::from_function(self.module, self.resolution, function)
            }
            ItemKind::Const(global) | ItemKind::Static(global) => {
                lower_type(self.module, self.resolution, global.ty)
            }
            _ => Ty::Unknown,
        }
    }

    fn check_bool_condition(&mut self, expr_id: ExprId, context: &str) {
        let ty = self.check_expr(expr_id, Some(&Ty::Builtin(ql_resolve::BuiltinType::Bool)));
        if !ty.is_unknown() && !self.value_is_bool(&ty) {
            self.diagnostics.push(
                Diagnostic::error(format!("{context} must have type `Bool`, found `{ty}`"))
                    .with_label(
                        Label::new(self.module.expr(expr_id).span).with_message("condition here"),
                    ),
            );
        }
    }

    fn check_array_literal(
        &mut self,
        expr_id: ExprId,
        items: &[ExprId],
        expected: Option<&Ty>,
    ) -> Ty {
        let expected_array = match expected {
            Some(Ty::Array { element, len }) => Some((element.as_ref().clone(), len.clone())),
            _ => None,
        };
        // A generic element type is what the items of the literal are meant to pin
        // down, so it is not an expectation the items are compared against: the
        // element type comes from the items instead, and items that disagree stay
        // unreported because a caller's generic parameter accepts any of them.
        let generic_element = matches!(
            expected_array.as_ref().map(|(element, _)| element),
            Some(Ty::Generic(_))
        );
        let mut element_ty = match expected_array.as_ref() {
            Some((element, _)) if !generic_element => element.clone(),
            _ => Ty::Unknown,
        };

        for &item in items {
            let item_expected = if generic_element {
                (!element_ty.is_unknown()).then_some(&element_ty)
            } else {
                expected_array
                    .as_ref()
                    .map(|(element, _)| element)
                    .or_else(|| (!element_ty.is_unknown()).then_some(&element_ty))
            };
            let item_ty = self.check_expr(item, item_expected);

            if (generic_element || expected_array.is_none()) && element_ty.is_unknown() {
                element_ty = item_ty;
                continue;
            }

            if item_ty.is_unknown() || generic_element {
                continue;
            }

            let expected_element = expected_array
                .as_ref()
                .map(|(element, _)| element)
                .unwrap_or(&element_ty);
            if !self.value_compatible(expected_element, &item_ty) {
                self.report_type_mismatch(item, expected_element, &item_ty, "array literal item");
            }
        }

        if let Some((_, expected_len)) = expected_array.as_ref()
            && let Some(expected_len) = expected_len.as_known()
            && items.len() != expected_len
        {
            self.diagnostics.push(
                Diagnostic::error(format!(
                    "array literal has length mismatch: expected {} item(s), found {}",
                    expected_len,
                    items.len()
                ))
                .with_label(
                    Label::new(self.module.expr(expr_id).span).with_message("array literal here"),
                ),
            );
        }

        Ty::Array {
            element: Box::new(element_ty),
            len: TyArrayLen::Known(items.len()),
        }
    }

    fn check_repeat_array_literal(
        &mut self,
        expr_id: ExprId,
        value: ExprId,
        len: &ql_hir::ArrayLen,
        len_span: Span,
        expected: Option<&Ty>,
    ) -> Ty {
        let expected_array = match expected {
            Some(Ty::Array { element, len }) => Some((element.as_ref().clone(), len.clone())),
            _ => None,
        };
        let element_ty = expected_array
            .as_ref()
            .map(|(element, _)| element.clone())
            .unwrap_or(Ty::Unknown);
        let value_ty = self.check_expr(value, (!element_ty.is_unknown()).then_some(&element_ty));
        if !element_ty.is_unknown()
            && !value_ty.is_unknown()
            && !self.value_compatible(&element_ty, &value_ty)
        {
            self.report_type_mismatch(value, &element_ty, &value_ty, "repeat array item");
        }

        let repeat_len = match len {
            ql_hir::ArrayLen::Known(len) => TyArrayLen::Known(*len),
            ql_hir::ArrayLen::Generic(name) => {
                if !self.is_array_length_generic_in_scope(name, len_span) {
                    let note = if self.is_non_literal_const(name) {
                        "；这个 `const` 的初值不是整数字面量，长度位置只能直接使用整数字面量或整数字面量 `const`"
                    } else {
                        ""
                    };
                    self.diagnostics.push(
                        Diagnostic::error(format!(
                            "array repeat length `{name}` must be an array length generic{note}"
                        ))
                        .with_label(Label::new(len_span).with_message("repeat length here")),
                    );
                }
                TyArrayLen::Generic(name.clone())
            }
        };

        if let Some((_, expected_len)) = expected_array.as_ref()
            && !expected_len.compatible_with(&repeat_len)
        {
            self.diagnostics.push(
                Diagnostic::error(format!(
                    "array repeat length mismatch: expected `{expected_len}`, found `{repeat_len}`"
                ))
                .with_label(
                    Label::new(self.module.expr(expr_id).span)
                        .with_message("repeat array literal here"),
                ),
            );
        }

        Ty::Array {
            element: Box::new(if element_ty.is_unknown() {
                value_ty
            } else {
                element_ty
            }),
            len: repeat_len,
        }
    }

    fn is_array_length_generic_in_scope(&self, name: &str, _span: Span) -> bool {
        self.current_array_length_generics.contains(name)
    }

    /// 这个名字是不是「存在同名 `const`、但初值不是整数字面量」。
    ///
    /// HIR lowering 只把整数字面量初值的模块级 `const` 折成具体长度，其余保留
    /// 名字；这种情况下报「必须是长度泛型」会误导（名字确实是个常量），所以
    /// 额外说清楚长度位置接受哪两种写法。
    fn is_non_literal_const(&self, name: &str) -> bool {
        self.module
            .items
            .iter()
            .any(|&item_id| match &self.module.item(item_id).kind {
                ItemKind::Const(global) => {
                    global.name == name
                        && !matches!(self.module.expr(global.value).kind, ExprKind::Integer(_))
                }
                _ => false,
            })
    }

    fn check_bracket(&mut self, expr_id: ExprId, target: ExprId, items: &[ExprId]) -> Ty {
        let target_ty = self.check_expr(target, None);
        // Aliases are transparent for indexing, so `type A = [Int; 3]` indexes
        // like `[Int; 3]` and keeps the array bounds check.
        let target_ty = self.transparent_receiver_ty(&target_ty);

        if items.len() != 1 {
            for &item in items {
                self.check_expr(item, None);
            }
            return Ty::Unknown;
        }

        let index_expr = items[0];

        match &target_ty {
            Ty::Array { element, len } => {
                let index_ty =
                    self.check_expr(index_expr, Some(&Ty::Builtin(ql_resolve::BuiltinType::Int)));
                if !index_ty.is_unknown()
                    && !self.value_compatible(&index_ty, &Ty::Builtin(ql_resolve::BuiltinType::Int))
                {
                    self.diagnostics.push(
                        Diagnostic::error(format!(
                            "array index must have type `Int`, found `{index_ty}`"
                        ))
                        .with_label(
                            Label::new(self.module.expr(index_expr).span)
                                .with_message("index expression here"),
                        ),
                    );
                    return Ty::Unknown;
                }

                // A constant index is checked against the declared length so an out-of-range
                // subscript is reported here instead of silently reading past the array.
                if let Some(index) = self.int_literal_expr(index_expr, &mut HashSet::new()) {
                    let TyArrayLen::Known(length) = len else {
                        return element.as_ref().clone();
                    };
                    let in_range = index >= 0 && (index as usize) < *length;
                    if !in_range {
                        self.diagnostics.push(
                            Diagnostic::error(format!(
                                "array index `{index}` is out of bounds for array of length {length}"
                            ))
                            .with_label(
                                Label::new(self.module.expr(expr_id).span)
                                    .with_message("index expression here"),
                            ),
                        );
                        return Ty::Unknown;
                    }
                }

                element.as_ref().clone()
            }
            Ty::Builtin(ql_resolve::BuiltinType::String) => {
                // A `String` is a byte buffer, so indexing reads one byte widened to
                // `Int` in `0..=255`. The length is a runtime value, so only a
                // negative constant index is rejected here: there is no compile-time
                // upper bound, so the backend bounds-checks every string index against
                // the runtime length and traps past the end, exactly like a runtime
                // array index.
                let index_ty =
                    self.check_expr(index_expr, Some(&Ty::Builtin(ql_resolve::BuiltinType::Int)));
                if !index_ty.is_unknown()
                    && !index_ty.compatible_with(&Ty::Builtin(ql_resolve::BuiltinType::Int))
                {
                    self.diagnostics.push(
                        Diagnostic::error(format!(
                            "string index must have type `Int`, found `{index_ty}`"
                        ))
                        .with_label(
                            Label::new(self.module.expr(index_expr).span)
                                .with_message("index expression here"),
                        ),
                    );
                    return Ty::Unknown;
                }

                if let Some(index) = self.int_literal_expr(index_expr, &mut HashSet::new())
                    && index < 0
                {
                    self.diagnostics.push(
                        Diagnostic::error(format!("string index `{index}` is negative"))
                            .with_label(
                                Label::new(self.module.expr(expr_id).span)
                                    .with_message("index expression here"),
                            ),
                    );
                    return Ty::Unknown;
                }

                Ty::Builtin(ql_resolve::BuiltinType::Int)
            }
            Ty::Tuple(tuple_items) => {
                let index_ty =
                    self.check_expr(index_expr, Some(&Ty::Builtin(ql_resolve::BuiltinType::Int)));
                if !index_ty.is_unknown()
                    && !self.value_compatible(&index_ty, &Ty::Builtin(ql_resolve::BuiltinType::Int))
                {
                    self.diagnostics.push(
                        Diagnostic::error(format!(
                            "tuple index must have type `Int`, found `{index_ty}`"
                        ))
                        .with_label(
                            Label::new(self.module.expr(index_expr).span)
                                .with_message("index expression here"),
                        ),
                    );
                    return Ty::Unknown;
                }

                let Some(index) = self
                    .int_literal_expr(index_expr, &mut HashSet::new())
                    .filter(|index| *index >= 0)
                else {
                    return Ty::Unknown;
                };
                let index = index as usize;

                if let Some(item_ty) = tuple_items.get(index) {
                    item_ty.clone()
                } else {
                    self.diagnostics.push(
                        Diagnostic::error(format!(
                            "tuple index `{index}` is out of bounds for tuple of length {}",
                            tuple_items.len()
                        ))
                        .with_label(
                            Label::new(self.module.expr(expr_id).span)
                                .with_message("index expression here"),
                        ),
                    );
                    Ty::Unknown
                }
            }
            _ => {
                for &item in items {
                    self.check_expr(item, None);
                }
                if self.should_report_invalid_index_target(&target_ty) {
                    self.diagnostics.push(
                        Diagnostic::error(format!(
                            "indexing is not supported on type `{target_ty}`; only arrays and tuples are indexable"
                        ))
                        .with_label(
                            Label::new(self.module.expr(expr_id).span)
                                .with_message("index access here"),
                        ),
                    );
                }
                Ty::Unknown
            }
        }
    }

    fn check_closure(&mut self, params: &[LocalId], body: ExprId, expected: Option<&Ty>) -> Ty {
        let expected_params = match expected {
            Some(Ty::Callable {
                params: expected_params,
                ..
            }) if expected_params.len() == params.len() => Some(expected_params),
            _ => None,
        };
        let param_types = params
            .iter()
            .enumerate()
            .map(|(index, local_id)| {
                self.module
                    .local(*local_id)
                    .ty
                    .map(|ty| lower_type(self.module, self.resolution, ty))
                    .or_else(|| expected_params.map(|params| params[index].clone()))
                    .unwrap_or(Ty::Unknown)
            })
            .collect::<Vec<_>>();

        for (&local_id, ty) in params.iter().zip(param_types.iter().cloned()) {
            self.local_types.insert(local_id, ty);
        }

        let expected_ret = match expected {
            Some(Ty::Callable { ret, .. }) => Some(ret.as_ref()),
            _ => None,
        };
        let old_return = self.current_return.clone();
        let old_in_async_function = self.in_async_function;
        let old_loop_depth = self.loop_depth;
        let old_unsafe_depth = self.unsafe_depth;
        // Closures are not `async` today, so their bodies must not inherit an outer
        // function's async context or loop-control statements.
        self.current_return = expected_ret.cloned();
        self.in_async_function = false;
        self.loop_depth = 0;
        self.unsafe_depth = 0;
        // 闭包体也是合法的 `go` 上下文（C-10）。
        self.body_depth += 1;
        let body_ty = self.check_expr(body, expected_ret);
        self.body_depth -= 1;
        self.current_return = old_return;
        self.in_async_function = old_in_async_function;
        self.loop_depth = old_loop_depth;
        self.unsafe_depth = old_unsafe_depth;
        let body_guarantees_return = self.expr_flow(body).guarantees_return();
        let closure_ret = match expected_ret {
            // Explicit `return` statements are checked against the callable
            // signature rather than the block tail type.
            Some(expected_ret) if body_guarantees_return => expected_ret.clone(),
            _ => body_ty.clone(),
        };
        if let Some(expected_ret) = expected_ret {
            if body_guarantees_return {
                // Explicit closure `return` statements already carry their own
                // diagnostics, so do not synthesize a second mismatch from the
                // block tail or expression result.
            } else {
                match &self.module.expr(body).kind {
                    ExprKind::Block(block_id) | ExprKind::Unsafe(block_id) => {
                        if self.module.block(*block_id).tail.is_some() {
                            self.report_type_mismatch_expr(
                                self.module.block(*block_id).tail,
                                expected_ret,
                                &body_ty,
                                "closure body",
                            );
                        } else {
                            self.report_type_mismatch_block(
                                *block_id,
                                expected_ret,
                                &body_ty,
                                "closure body",
                            );
                        }
                    }
                    _ => self.report_type_mismatch(body, expected_ret, &body_ty, "closure body"),
                }
            }
        }

        Ty::Callable {
            params: params
                .iter()
                .map(|local_id| {
                    self.local_types
                        .get(local_id)
                        .cloned()
                        .unwrap_or(Ty::Unknown)
                })
                .collect(),
            ret: Box::new(closure_ret),
        }
    }

    fn immutable_closure_source(&self, expr_id: ExprId) -> Option<(Vec<LocalId>, ExprId)> {
        let mut locals = Vec::new();
        let mut seen = HashSet::new();
        let mut current = expr_id;

        loop {
            match &self.module.expr(current).kind {
                ExprKind::Closure { .. } => return Some((locals, current)),
                ExprKind::Name(_) => {
                    let Some(ValueResolution::Local(local_id)) =
                        self.resolution.expr_resolution(current)
                    else {
                        return None;
                    };
                    if !seen.insert(*local_id) {
                        return None;
                    }
                    let value = *self.immutable_local_values.get(local_id)?;
                    locals.push(*local_id);
                    current = value;
                }
                _ => return None,
            }
        }
    }

    fn refine_closure_callee_type_from_args(
        &mut self,
        callee: ExprId,
        callee_ty: &Ty,
        args: &[CallArg],
    ) -> Option<Ty> {
        let needs_refinement =
            matches!(
                callee_ty,
                Ty::Callable { params, .. } if params.iter().any(Ty::is_unknown)
            ) || matches!(self.module.expr(callee).kind, ExprKind::Closure { .. });
        if !needs_refinement || args.iter().any(|arg| matches!(arg, CallArg::Named { .. })) {
            return None;
        }

        let (bound_locals, closure_expr) = self.immutable_closure_source(callee).or_else(|| {
            matches!(self.module.expr(callee).kind, ExprKind::Closure { .. })
                .then_some((Vec::new(), callee))
        })?;
        let expected = Ty::Callable {
            params: args
                .iter()
                .map(|arg| match arg {
                    CallArg::Positional(expr) => self.check_expr(*expr, None),
                    CallArg::Named { value, .. } => self.check_expr(*value, None),
                })
                .collect(),
            ret: Box::new(Ty::Unknown),
        };
        let refined = self.check_expr(closure_expr, Some(&expected));
        self.expr_types.insert(callee, refined.clone());
        for local_id in bound_locals {
            self.local_types.insert(local_id, refined.clone());
        }
        Some(refined)
    }

    fn expr_flow(&self, expr_id: ExprId) -> ControlFlowSummary {
        match &self.module.expr(expr_id).kind {
            ExprKind::Block(block_id) | ExprKind::Unsafe(block_id) => self.block_flow(*block_id),
            // `go f()` 的控制流就是操作数调用的控制流；`scope { ... }` 则跟随块。
            ExprKind::Go(call) => self.expr_flow(*call),
            ExprKind::Scope(block_id) => self.block_flow(*block_id),
            ExprKind::If {
                condition,
                then_branch,
                else_branch,
                ..
            } => {
                let then_flow = self.block_flow(*then_branch);
                let else_flow = else_branch
                    .map(|expr_id| self.expr_flow(expr_id))
                    .unwrap_or_else(ControlFlowSummary::normal);
                let branch_flow = match self.bool_literal(*condition) {
                    Some(true) => then_flow,
                    Some(false) => else_flow,
                    None => then_flow.union(else_flow),
                };
                self.expr_flow(*condition).then(branch_flow)
            }
            ExprKind::Match { value, arms } => {
                let value_ty = self.expr_types.get(value);
                let match_flow = if let Some(literal) = self.bool_literal(*value) {
                    self.literal_bool_match_flow(literal, arms)
                } else if value_ty.is_some_and(Ty::is_bool) {
                    self.bool_match_flow(arms)
                } else if let Some(Ty::Item { item_id, .. }) = value_ty {
                    if matches!(self.module.item(*item_id).kind, ItemKind::Enum(_)) {
                        self.enum_match_flow(*item_id, arms)
                    } else {
                        self.single_shape_match_flow(arms)
                    }
                } else if matches!(value_ty, Some(Ty::Tuple(_) | Ty::Array { .. })) {
                    // A struct, a tuple, and an array each have a single shape, so their
                    // arms form one ordered chain just like the arms of an enum's only
                    // variant — not a set of shape tests that union independently.
                    self.single_shape_match_flow(arms)
                } else {
                    let arms_flow = arms
                        .iter()
                        .fold(ControlFlowSummary::diverges(), |flow, arm| {
                            flow.union(self.match_arm_flow(arm))
                        });
                    if self.match_is_exhaustive(*value, arms) {
                        arms_flow
                    } else {
                        arms_flow.union(ControlFlowSummary::normal())
                    }
                };
                self.expr_flow(*value).then(match_flow)
            }
            // Nested closures are independent callable bodies, so their `return`
            // statements must not satisfy the outer function/closure body.
            ExprKind::Closure { .. } => ControlFlowSummary::normal(),
            ExprKind::Call { callee, args } => {
                let mut flow = self.expr_flow(*callee);
                for arg in args {
                    flow = flow.then(self.call_arg_flow(arg));
                }
                if self
                    .expr_types
                    .get(&expr_id)
                    .is_some_and(|ty| ty.is_never())
                {
                    // A call whose callee returns `Never` never hands control back, so the
                    // enclosing block does not fall through after it.
                    flow = flow.then(ControlFlowSummary::diverged());
                }
                flow
            }
            ExprKind::Member { object, .. } => self.expr_flow(*object),
            ExprKind::Bracket { target, items } => {
                let mut flow = self.expr_flow(*target);
                for &item in items {
                    flow = flow.then(self.expr_flow(item));
                }
                flow
            }
            ExprKind::StructLiteral { fields, .. } => {
                let mut flow = ControlFlowSummary::normal();
                for field in fields {
                    flow = flow.then(self.expr_flow(field.value));
                }
                flow
            }
            ExprKind::Binary { left, op, right } => match op {
                BinaryOp::AndAnd => {
                    let left_flow = self.expr_flow(*left);
                    let right_flow = self.expr_flow(*right);
                    match self.bool_literal(*left) {
                        Some(true) => left_flow.then(right_flow),
                        Some(false) => left_flow.then(ControlFlowSummary::normal()),
                        None => left_flow.then(right_flow.union(ControlFlowSummary::normal())),
                    }
                }
                BinaryOp::OrOr => {
                    let left_flow = self.expr_flow(*left);
                    let right_flow = self.expr_flow(*right);
                    match self.bool_literal(*left) {
                        Some(true) => left_flow.then(ControlFlowSummary::normal()),
                        Some(false) => left_flow.then(right_flow),
                        None => left_flow.then(right_flow.union(ControlFlowSummary::normal())),
                    }
                }
                _ => self.expr_flow(*left).then(self.expr_flow(*right)),
            },
            ExprKind::Unary { expr, .. }
            | ExprKind::Question(expr)
            | ExprKind::Cast { expr, .. } => self.expr_flow(*expr),
            ExprKind::Name(_)
            | ExprKind::Integer(_)
            | ExprKind::String { .. }
            | ExprKind::Bool(_)
            | ExprKind::SizeOf { .. }
            | ExprKind::NoneLiteral => ControlFlowSummary::normal(),
            ExprKind::Tuple(items) | ExprKind::Array(items) => {
                let mut flow = ControlFlowSummary::normal();
                for &item in items {
                    flow = flow.then(self.expr_flow(item));
                }
                flow
            }
            ExprKind::RepeatArray { value, .. } => self.expr_flow(*value),
        }
    }

    fn block_flow(&self, block_id: BlockId) -> ControlFlowSummary {
        let block = self.module.block(block_id);
        let mut flow = ControlFlowSummary::normal();
        for &stmt_id in &block.statements {
            flow = flow.then(self.stmt_flow(stmt_id));
        }
        if let Some(tail) = block.tail {
            flow = flow.then(self.expr_flow(tail));
        }
        flow
    }

    fn stmt_flow(&self, stmt_id: StmtId) -> ControlFlowSummary {
        match &self.module.stmt(stmt_id).kind {
            StmtKind::Return(value) => value
                .map(|expr_id| self.expr_flow(expr_id).then(ControlFlowSummary::returns()))
                .unwrap_or_else(ControlFlowSummary::returns),
            StmtKind::Let { value, .. } | StmtKind::Defer(value) => self.expr_flow(*value),
            StmtKind::While { condition, body } => {
                let condition_flow = self.expr_flow(*condition);
                let body_flow = self.block_flow(*body);
                let loop_flow = match self.bool_literal(*condition) {
                    Some(true) => ControlFlowSummary {
                        falls_through: body_flow.breaks || body_flow.continues,
                        returns: body_flow.returns,
                        ..ControlFlowSummary::default()
                    },
                    Some(false) => ControlFlowSummary::normal(),
                    None => ControlFlowSummary {
                        falls_through: true,
                        returns: body_flow.returns,
                        ..ControlFlowSummary::default()
                    },
                };
                condition_flow.then(loop_flow)
            }
            StmtKind::Loop { body } => {
                let body_flow = self.block_flow(*body);
                ControlFlowSummary {
                    falls_through: body_flow.breaks || body_flow.continues,
                    returns: body_flow.returns,
                    ..ControlFlowSummary::default()
                }
            }
            StmtKind::For { iterable, body, .. } => {
                self.expr_flow(*iterable).then(ControlFlowSummary {
                    falls_through: true,
                    returns: self.block_flow(*body).returns,
                    ..ControlFlowSummary::default()
                })
            }
            StmtKind::Expr { expr, .. } => self.expr_flow(*expr),
            StmtKind::Break => ControlFlowSummary::breaks(),
            StmtKind::Continue => ControlFlowSummary::continues(),
        }
    }

    fn call_arg_flow(&self, arg: &CallArg) -> ControlFlowSummary {
        match arg {
            CallArg::Positional(expr_id) => self.expr_flow(*expr_id),
            CallArg::Named { value, .. } => self.expr_flow(*value),
        }
    }

    fn bool_literal(&self, expr_id: ExprId) -> Option<bool> {
        let mut visited = HashSet::new();
        self.bool_literal_expr(expr_id, &mut visited)
    }

    fn bool_literal_expr(&self, expr_id: ExprId, visited: &mut HashSet<ItemId>) -> Option<bool> {
        match &self.module.expr(expr_id).kind {
            ExprKind::Bool(value) => Some(*value),
            ExprKind::Unary {
                op: ql_ast::UnaryOp::Not,
                expr,
            } => self.bool_literal_expr(*expr, visited).map(|value| !value),
            ExprKind::Binary { left, op, right } => {
                if let (Some(left), Some(right)) = (
                    self.bool_literal_expr(*left, visited),
                    self.bool_literal_expr(*right, visited),
                ) {
                    match op {
                        BinaryOp::OrOr => Some(left || right),
                        BinaryOp::AndAnd => Some(left && right),
                        BinaryOp::EqEq => Some(left == right),
                        BinaryOp::BangEq => Some(left != right),
                        _ => None,
                    }
                } else {
                    let left = self.int_literal_expr(*left, visited)?;
                    let right = self.int_literal_expr(*right, visited)?;
                    match op {
                        BinaryOp::EqEq => Some(left == right),
                        BinaryOp::BangEq => Some(left != right),
                        BinaryOp::Gt => Some(left > right),
                        BinaryOp::GtEq => Some(left >= right),
                        BinaryOp::Lt => Some(left < right),
                        BinaryOp::LtEq => Some(left <= right),
                        _ => None,
                    }
                }
            }
            ExprKind::Name(_)
            | ExprKind::Member { .. }
            | ExprKind::Bracket { .. }
            | ExprKind::If { .. }
            | ExprKind::Match { .. }
            | ExprKind::Block(_)
            | ExprKind::Unsafe(_)
            | ExprKind::Question(_) => {
                let source = self.const_source_expr(expr_id, visited)?;
                if source == expr_id {
                    None
                } else {
                    self.bool_literal_expr(source, visited)
                }
            }
            _ => None,
        }
    }

    fn int_literal_expr(&self, expr_id: ExprId, visited: &mut HashSet<ItemId>) -> Option<i64> {
        match &self.module.expr(expr_id).kind {
            ExprKind::Integer(value) => ql_ast::parse_i64_literal(value),
            ExprKind::Unary {
                op: ql_ast::UnaryOp::Neg,
                expr,
            } => self
                .int_literal_expr(*expr, visited)
                .map(|value| value.wrapping_neg()),
            ExprKind::Binary { left, op, right } => {
                let left = self.int_literal_expr(*left, visited)?;
                let right = self.int_literal_expr(*right, visited)?;
                match op {
                    // Signed integer arithmetic wraps in two's complement, matching the
                    // runtime path for the same expression.
                    BinaryOp::Add => Some(left.wrapping_add(right)),
                    BinaryOp::Sub => Some(left.wrapping_sub(right)),
                    BinaryOp::Mul => Some(left.wrapping_mul(right)),
                    // A zero divisor or `INT64_MIN / -1` traps at runtime, so these
                    // stay unfolded here.
                    BinaryOp::Div => left.checked_div(right),
                    BinaryOp::Rem => left.checked_rem(right),
                    _ => None,
                }
            }
            ExprKind::Name(_)
            | ExprKind::Member { .. }
            | ExprKind::Bracket { .. }
            | ExprKind::If { .. }
            | ExprKind::Match { .. }
            | ExprKind::Block(_)
            | ExprKind::Unsafe(_)
            | ExprKind::Question(_) => {
                let source = self.const_source_expr(expr_id, visited)?;
                if source == expr_id {
                    None
                } else {
                    self.int_literal_expr(source, visited)
                }
            }
            _ => None,
        }
    }

    fn string_literal_expr(
        &self,
        expr_id: ExprId,
        visited: &mut HashSet<ItemId>,
    ) -> Option<String> {
        match &self.module.expr(expr_id).kind {
            ExprKind::String { value, .. } => Some(value.clone()),
            ExprKind::Name(_)
            | ExprKind::Member { .. }
            | ExprKind::Bracket { .. }
            | ExprKind::If { .. }
            | ExprKind::Match { .. }
            | ExprKind::Block(_)
            | ExprKind::Unsafe(_)
            | ExprKind::Question(_) => {
                let source = self.const_source_expr(expr_id, visited)?;
                if source == expr_id {
                    None
                } else {
                    self.string_literal_expr(source, visited)
                }
            }
            _ => None,
        }
    }

    fn path_pattern_const_source_expr(&self, pattern_id: PatternId) -> Option<ExprId> {
        let item_id = self
            .resolution
            .pattern_resolution(pattern_id)
            .and_then(|resolution| self.item_id_for_value_resolution(resolution))?;
        let mut visited = HashSet::new();
        self.const_source_item(item_id, &mut visited)
    }

    fn path_pattern_bool_literal(&self, pattern_id: PatternId) -> Option<bool> {
        let source = self.path_pattern_const_source_expr(pattern_id)?;
        let mut visited = HashSet::new();
        self.bool_literal_expr(source, &mut visited)
    }

    fn path_pattern_int_literal(&self, pattern_id: PatternId) -> Option<i64> {
        let source = self.path_pattern_const_source_expr(pattern_id)?;
        let mut visited = HashSet::new();
        self.int_literal_expr(source, &mut visited)
    }

    fn path_pattern_string_literal(&self, pattern_id: PatternId) -> Option<String> {
        let source = self.path_pattern_const_source_expr(pattern_id)?;
        let mut visited = HashSet::new();
        self.string_literal_expr(source, &mut visited)
    }

    fn const_item_path_pattern_ty(&self, item_id: ItemId) -> Option<Ty> {
        let mut visited = HashSet::new();
        let source = self.const_source_item(item_id, &mut visited)?;

        let mut bool_visited = HashSet::new();
        if self.bool_literal_expr(source, &mut bool_visited).is_some() {
            return Some(Ty::Builtin(ql_resolve::BuiltinType::Bool));
        }

        let mut int_visited = HashSet::new();
        if self.int_literal_expr(source, &mut int_visited).is_some() {
            return Some(Ty::Builtin(ql_resolve::BuiltinType::Int));
        }

        let mut string_visited = HashSet::new();
        self.string_literal_expr(source, &mut string_visited)
            .map(|_| Ty::Builtin(ql_resolve::BuiltinType::String))
    }

    fn const_source_expr(&self, expr_id: ExprId, visited: &mut HashSet<ItemId>) -> Option<ExprId> {
        match &self.module.expr(expr_id).kind {
            ExprKind::Bool(_)
            | ExprKind::Integer(_)
            | ExprKind::String { .. }
            | ExprKind::Unary {
                op: ql_ast::UnaryOp::Not,
                ..
            }
            | ExprKind::Unary {
                op: ql_ast::UnaryOp::Neg,
                ..
            }
            | ExprKind::Binary {
                op:
                    BinaryOp::AndAnd
                    | BinaryOp::OrOr
                    | BinaryOp::EqEq
                    | BinaryOp::BangEq
                    | BinaryOp::Gt
                    | BinaryOp::GtEq
                    | BinaryOp::Lt
                    | BinaryOp::LtEq,
                ..
            }
            | ExprKind::Binary {
                op: BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Rem,
                ..
            }
            | ExprKind::Tuple(_)
            | ExprKind::Array(_)
            | ExprKind::RepeatArray { .. }
            | ExprKind::StructLiteral { .. } => Some(expr_id),
            ExprKind::Name(_) => match self.resolution.expr_resolution(expr_id) {
                Some(ValueResolution::Local(local_id)) => self
                    .immutable_local_values
                    .get(local_id)
                    .copied()
                    .and_then(|value| self.const_source_expr(value, visited)),
                Some(resolution) => self
                    .item_id_for_value_resolution(resolution)
                    .and_then(|item_id| self.const_source_item(item_id, visited)),
                None => None,
            },
            ExprKind::Member { object, field, .. } => {
                let object = self.const_source_expr(*object, visited)?;
                let ExprKind::StructLiteral { fields, .. } = &self.module.expr(object).kind else {
                    return None;
                };
                let value = fields
                    .iter()
                    .find(|candidate| candidate.name == *field)?
                    .value;
                self.const_source_expr(value, visited).or(Some(value))
            }
            ExprKind::Bracket { target, items } if items.len() == 1 => {
                let index = self.int_literal_expr(items[0], visited)?;
                if index < 0 {
                    return None;
                }
                let index = index as usize;
                let target = self.const_source_expr(*target, visited)?;
                let value = match &self.module.expr(target).kind {
                    ExprKind::Tuple(items) | ExprKind::Array(items) => items.get(index).copied(),
                    _ => None,
                }?;
                self.const_source_expr(value, visited).or(Some(value))
            }
            ExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => self.const_if_source_expr(*condition, *then_branch, *else_branch, visited),
            ExprKind::Match { value, arms } => self.const_match_source_expr(*value, arms, visited),
            ExprKind::Block(block_id) | ExprKind::Unsafe(block_id) => self
                .module
                .block(*block_id)
                .tail
                .and_then(|tail| self.const_source_expr(tail, visited)),
            ExprKind::Question(inner) => self.const_source_expr(*inner, visited),
            _ => None,
        }
    }

    fn const_if_source_expr(
        &self,
        condition: ExprId,
        then_branch: BlockId,
        else_branch: Option<ExprId>,
        visited: &mut HashSet<ItemId>,
    ) -> Option<ExprId> {
        if self.bool_literal_expr(condition, visited)? {
            let tail = self.module.block(then_branch).tail?;
            self.const_source_expr(tail, visited).or(Some(tail))
        } else {
            let other = else_branch?;
            self.const_source_expr(other, visited).or(Some(other))
        }
    }

    fn const_match_source_expr(
        &self,
        value: ExprId,
        arms: &[MatchArm],
        visited: &mut HashSet<ItemId>,
    ) -> Option<ExprId> {
        if let Some(scrutinee) = self.bool_literal_expr(value, visited) {
            for arm in arms {
                let matches = match self.module.pattern(arm.pattern).kind.clone() {
                    PatternKind::Bool(pattern) => pattern == scrutinee,
                    PatternKind::Path(_) => {
                        self.path_pattern_bool_literal(arm.pattern)? == scrutinee
                    }
                    PatternKind::Binding(_) | PatternKind::Wildcard => true,
                    _ => return None,
                };
                if !matches {
                    continue;
                }
                let guard = arm
                    .guard
                    .map(|guard| self.bool_literal_expr(guard, visited))
                    .unwrap_or(Some(true))?;
                if guard {
                    return self.const_source_expr(arm.body, visited).or(Some(arm.body));
                }
            }
            return None;
        }

        if let Some(scrutinee) = self.int_literal_expr(value, visited) {
            for arm in arms {
                let matches = match self.module.pattern(arm.pattern).kind.clone() {
                    PatternKind::Integer(pattern) => {
                        ql_ast::parse_i64_literal(&pattern)? == scrutinee
                    }
                    PatternKind::Path(_) => {
                        self.path_pattern_int_literal(arm.pattern)? == scrutinee
                    }
                    PatternKind::Binding(_) | PatternKind::Wildcard => true,
                    _ => return None,
                };
                if !matches {
                    continue;
                }
                let guard = arm
                    .guard
                    .map(|guard| self.bool_literal_expr(guard, visited))
                    .unwrap_or(Some(true))?;
                if guard {
                    return self.const_source_expr(arm.body, visited).or(Some(arm.body));
                }
            }
            return None;
        }

        if let Some(scrutinee) = self.string_literal_expr(value, visited) {
            for arm in arms {
                let matches = match self.module.pattern(arm.pattern).kind.clone() {
                    PatternKind::String(pattern) => pattern == scrutinee,
                    PatternKind::Path(_) => {
                        self.path_pattern_string_literal(arm.pattern)? == scrutinee
                    }
                    PatternKind::Binding(_) | PatternKind::Wildcard => true,
                    _ => return None,
                };
                if !matches {
                    continue;
                }
                let guard = arm
                    .guard
                    .map(|guard| self.bool_literal_expr(guard, visited))
                    .unwrap_or(Some(true))?;
                if guard {
                    return self.const_source_expr(arm.body, visited).or(Some(arm.body));
                }
            }
            return None;
        }

        for arm in arms {
            match &self.module.pattern(arm.pattern).kind {
                PatternKind::Binding(_) | PatternKind::Wildcard => {
                    let guard = arm
                        .guard
                        .map(|guard| self.bool_literal_expr(guard, visited))
                        .unwrap_or(Some(true))?;
                    if guard {
                        return self.const_source_expr(arm.body, visited).or(Some(arm.body));
                    }
                }
                _ => return None,
            }
        }

        None
    }

    /// Whether `builtin` is one of the integer scalar types.
    fn is_integer_scalar_builtin(builtin: BuiltinType) -> bool {
        matches!(
            builtin,
            BuiltinType::Int
                | BuiltinType::UInt
                | BuiltinType::I8
                | BuiltinType::I16
                | BuiltinType::I32
                | BuiltinType::I64
                | BuiltinType::ISize
                | BuiltinType::U8
                | BuiltinType::U16
                | BuiltinType::U32
                | BuiltinType::U64
                | BuiltinType::USize
        )
    }

    /// Whether `item` is a `static` that owns storage.
    ///
    /// This must agree with `ql-mir`'s `collect_static_globals`: a `static`
    /// owns storage when its declared type is scalar and its initializer folds to
    /// a literal. The two sides agree because they fold with the same rules
    /// (`int_literal_expr`/`bool_literal_expr` here mirror
    /// `fold_int_constant_expr`/`fold_bool_constant_expr` there).
    fn static_has_storage(&self, item_id: ItemId, ty: &Ty) -> bool {
        let ItemKind::Static(global) = &self.module.item(item_id).kind else {
            return false;
        };
        match ty {
            Ty::Builtin(BuiltinType::Bool) => {
                let mut visited = HashSet::new();
                self.bool_literal_expr(global.value, &mut visited).is_some()
            }
            Ty::Builtin(builtin) if Self::is_integer_scalar_builtin(*builtin) => {
                let mut visited = HashSet::new();
                self.int_literal_expr(global.value, &mut visited).is_some()
            }
            Ty::Pointer { .. } => {
                matches!(self.module.expr(global.value).kind, ExprKind::NoneLiteral)
            }
            _ => false,
        }
    }

    fn const_source_item(&self, item_id: ItemId, visited: &mut HashSet<ItemId>) -> Option<ExprId> {
        if !visited.insert(item_id) {
            return None;
        }

        let result = match &self.module.item(item_id).kind {
            ItemKind::Const(global) | ItemKind::Static(global) => {
                self.const_source_expr(global.value, visited)
            }
            _ => None,
        };

        visited.remove(&item_id);
        result
    }

    fn ordered_match_flow<F>(&self, arms: &[MatchArm], mut pattern_matches: F) -> ControlFlowSummary
    where
        F: FnMut(&Self, PatternId) -> bool,
    {
        let mut flow = ControlFlowSummary::diverges();
        let mut pending = true;

        for arm in arms {
            if !pending {
                break;
            }
            if !pattern_matches(self, arm.pattern) {
                continue;
            }

            let body_flow = self.expr_flow(arm.body);
            match arm.guard {
                None => {
                    flow = flow.union(body_flow);
                    pending = false;
                }
                Some(guard) => {
                    let guard_flow = self.expr_flow(guard);
                    flow = flow.union(ControlFlowSummary {
                        falls_through: false,
                        returns: guard_flow.returns,
                        breaks: guard_flow.breaks,
                        continues: guard_flow.continues,
                        diverged: guard_flow.diverged,
                    });
                    if !guard_flow.falls_through {
                        pending = false;
                        continue;
                    }

                    match self.arm_guard_literal(arm) {
                        Some(true) => {
                            flow = flow.union(body_flow);
                            pending = false;
                        }
                        Some(false) => {}
                        None => {
                            flow = flow.union(body_flow);
                        }
                    }
                }
            }
        }

        if pending {
            flow = flow.union(ControlFlowSummary::normal());
        }

        flow
    }

    fn bool_match_flow(&self, arms: &[MatchArm]) -> ControlFlowSummary {
        self.literal_bool_match_flow(true, arms)
            .union(self.literal_bool_match_flow(false, arms))
    }

    fn literal_bool_match_flow(&self, value: bool, arms: &[MatchArm]) -> ControlFlowSummary {
        self.ordered_match_flow(arms, |this, pattern_id| {
            this.pattern_matches_bool_literal(pattern_id, value)
        })
    }

    fn enum_match_flow(&self, enum_item_id: ItemId, arms: &[MatchArm]) -> ControlFlowSummary {
        let item = self.module.item(enum_item_id);
        let ItemKind::Enum(enum_decl) = &item.kind else {
            return ControlFlowSummary::normal();
        };

        enum_decl
            .variants
            .iter()
            .fold(ControlFlowSummary::diverges(), |flow, variant| {
                flow.union(self.ordered_match_flow(arms, |this, pattern_id| {
                    this.pattern_matches_enum_variant(
                        enum_item_id,
                        pattern_id,
                        variant.name.as_str(),
                    )
                }))
            })
    }

    /// Flow of a `match` over a scrutinee type with a single shape — a struct, a
    /// tuple, or an array.
    ///
    /// Such a match cannot discriminate between shapes: an arm whose pattern is
    /// refutable may run and its body may fall through, and the first unguarded arm
    /// whose pattern accepts every value ends the chain (no later arm can run). The
    /// key consequence is that a match whose arms all leave the function does not
    /// fall through, even though the arms never mention a catch-all: without that,
    /// the checker wrote a `Void` value at the match and the backend received a
    /// temporary no path ever assigns.
    fn single_shape_match_flow(&self, arms: &[MatchArm]) -> ControlFlowSummary {
        let mut flow = ControlFlowSummary::diverges();
        for arm in arms {
            let body_flow = self.expr_flow(arm.body);
            match arm.guard {
                None => {
                    flow = flow.union(body_flow);
                    if self.pattern_is_total(arm.pattern) {
                        return flow;
                    }
                }
                Some(guard) => {
                    let guard_flow = self.expr_flow(guard);
                    // The guard itself runs on every value that reaches this arm, but
                    // a false guard moves on to the next arm instead of leaving.
                    flow = flow.union(ControlFlowSummary {
                        falls_through: false,
                        returns: guard_flow.returns,
                        breaks: guard_flow.breaks,
                        continues: guard_flow.continues,
                        diverged: guard_flow.diverged,
                    });
                    match self.arm_guard_literal(arm) {
                        Some(true) => {
                            flow = flow.union(body_flow);
                            if self.pattern_is_total(arm.pattern) {
                                return flow;
                            }
                        }
                        // A literal `false` guard never runs the body; a dynamic guard
                        // may, so its flow counts while the chain keeps going.
                        Some(false) => {}
                        None => flow = flow.union(body_flow),
                    }
                }
            }
        }

        flow.union(ControlFlowSummary::normal())
    }

    fn pattern_matches_bool_literal(&self, pattern_id: PatternId, value: bool) -> bool {
        match &self.module.pattern(pattern_id).kind {
            PatternKind::Bool(pattern_value) => *pattern_value == value,
            PatternKind::Path(_) => self.path_pattern_bool_literal(pattern_id) == Some(value),
            PatternKind::Binding(_) | PatternKind::Wildcard => true,
            _ => false,
        }
    }

    fn pattern_matches_enum_variant(
        &self,
        enum_item_id: ItemId,
        pattern_id: PatternId,
        variant_name: &str,
    ) -> bool {
        match &self.module.pattern(pattern_id).kind {
            PatternKind::Binding(_) | PatternKind::Wildcard => true,
            _ => self
                .enum_variant_name_for_pattern(enum_item_id, pattern_id)
                .is_some_and(|name| name == variant_name),
        }
    }

    fn arm_guard_literal(&self, arm: &MatchArm) -> Option<bool> {
        arm.guard.and_then(|guard| self.bool_literal(guard))
    }

    fn arm_counts_for_exhaustiveness(&self, arm: &MatchArm) -> bool {
        match arm.guard {
            None => true,
            Some(_) => matches!(self.arm_guard_literal(arm), Some(true)),
        }
    }

    fn match_arm_flow(&self, arm: &MatchArm) -> ControlFlowSummary {
        let body_flow = self.expr_flow(arm.body);
        match arm.guard {
            Some(guard) => {
                let guard_flow = self.expr_flow(guard);
                match self.arm_guard_literal(arm) {
                    Some(true) => guard_flow.then(body_flow),
                    Some(false) => guard_flow.then(ControlFlowSummary::normal()),
                    None => guard_flow.then(body_flow.union(ControlFlowSummary::normal())),
                }
            }
            None => body_flow,
        }
    }

    fn match_has_catch_all_arm(&self, arms: &[MatchArm]) -> bool {
        arms.iter().any(|arm| {
            matches!(
                self.module.pattern(arm.pattern).kind,
                PatternKind::Binding(_) | PatternKind::Wildcard
            ) && self.arm_counts_for_exhaustiveness(arm)
        })
    }

    fn match_is_exhaustive(&self, value: ExprId, arms: &[MatchArm]) -> bool {
        if self.match_has_catch_all_arm(arms) {
            return true;
        }

        let Some(value_ty) = self.expr_types.get(&value) else {
            return false;
        };

        if self.value_is_bool(value_ty) {
            return self.match_covers_all_bool_patterns(arms);
        }

        let Ty::Item { item_id, .. } = value_ty else {
            return false;
        };

        self.match_covers_all_enum_variants(*item_id, arms)
    }

    fn match_covers_all_bool_patterns(&self, arms: &[MatchArm]) -> bool {
        let mut saw_true = false;
        let mut saw_false = false;

        for arm in arms {
            if !self.arm_counts_for_exhaustiveness(arm) {
                continue;
            }
            if self.pattern_matches_bool_literal(arm.pattern, true) {
                saw_true = true;
            }
            if self.pattern_matches_bool_literal(arm.pattern, false) {
                saw_false = true;
            }
        }

        saw_true && saw_false
    }

    fn match_covers_all_enum_variants(&self, enum_item_id: ItemId, arms: &[MatchArm]) -> bool {
        let item = self.module.item(enum_item_id);
        let ItemKind::Enum(enum_decl) = &item.kind else {
            return false;
        };

        let mut seen_variants = HashSet::new();
        for arm in arms {
            if !self.arm_counts_for_exhaustiveness(arm) {
                continue;
            }
            if let Some(variant_name) =
                self.enum_variant_name_for_pattern(enum_item_id, arm.pattern)
            {
                seen_variants.insert(variant_name.to_owned());
            }
        }

        enum_decl
            .variants
            .iter()
            .all(|variant| seen_variants.contains(&variant.name))
    }

    fn enum_variant_name_for_pattern(
        &self,
        enum_item_id: ItemId,
        pattern_id: PatternId,
    ) -> Option<&str> {
        let pattern = self.module.pattern(pattern_id);
        let path = match &pattern.kind {
            PatternKind::Path(path)
            | PatternKind::TupleStruct { path, .. }
            | PatternKind::Struct { path, .. } => path,
            _ => return None,
        };

        let resolved_item_id = self
            .resolution
            .pattern_resolution(pattern_id)
            .and_then(|resolution| self.item_id_for_value_resolution(resolution))?;
        if resolved_item_id != enum_item_id {
            return None;
        }

        self.enum_variant_for_item_path(enum_item_id, path)
            .ok()
            .flatten()
            .map(|variant| variant.name.as_str())
    }

    fn check_call(
        &mut self,
        expr_id: ExprId,
        callee: ExprId,
        args: &[CallArg],
        expected: Option<&Ty>,
    ) -> Ty {
        // `Task` 句柄的内建方法不走普通成员解析（T-03/T-04）。
        if let Some(ret) = self.check_task_handle_method_call(callee, args) {
            return ret;
        }
        // 把任务句柄作为实参传入属于所有权转移（T-08），接收方负责消费。
        for arg in args {
            match arg {
                CallArg::Positional(expr) | CallArg::Named { value: expr, .. } => {
                    self.note_task_handle_escape(*expr);
                }
            }
        }
        let associated_function_callee = self.callee_is_associated_function(callee);
        if let Some(signature) = match if associated_function_callee {
            Ok(None)
        } else {
            self.enum_tuple_variant_call_signature(callee, expected)
        } {
            Ok(signature) => signature,
            Err(message) => {
                self.diagnostics.push(Diagnostic::error(message).with_label(
                    Label::new(self.module.expr(callee).span).with_message("callee here"),
                ));
                for arg in args {
                    match arg {
                        CallArg::Positional(expr) => {
                            self.check_expr(*expr, None);
                        }
                        CallArg::Named { value, .. } => {
                            self.check_expr(*value, None);
                        }
                    }
                }
                return Ty::Unknown;
            }
        } {
            let return_ty = signature.ret.clone();
            self.check_call_args(expr_id, &signature, args, true);
            return return_ty;
        }

        if let Some((name, candidates)) = self.overload_group_at(callee) {
            return self.check_overloaded_call(expr_id, callee, &name, &candidates, args);
        }

        let mut callee_ty = self.check_expr(callee, None);
        if let Some(refined) = self.refine_closure_callee_type_from_args(callee, &callee_ty, args) {
            callee_ty = refined;
        }
        let signature = self.call_signature(callee, &callee_ty);
        let Some(signature) = signature else {
            if !callee_ty.is_unknown() {
                self.diagnostics.push(
                    Diagnostic::error(format!("cannot call value of type `{callee_ty}`"))
                        .with_label(
                            Label::new(self.module.expr(callee).span).with_message("callee here"),
                        ),
                );
            }
            for arg in args {
                match arg {
                    CallArg::Positional(expr) => {
                        self.check_expr(*expr, None);
                    }
                    CallArg::Named { value, .. } => {
                        self.check_expr(*value, None);
                    }
                }
            }
            return Ty::Unknown;
        };

        self.check_var_self_receiver_place(callee);
        let argument_types = self.check_call_args(expr_id, &signature, args, false);
        let mut bindings = self.call_generic_bindings(&signature, argument_types.as_deref());
        // The expected type of the call is the strongest concrete source: a
        // `let value: Int = wrap(...)` pins the callee down even when an
        // argument type is only known as a type parameter. Bind that first, so
        // the deferred fill below only supplies parameters still open.
        if let Some(expected) = expected {
            let expected_bindings = infer_generic_bindings(
                &signature.generics,
                std::slice::from_ref(&signature.ret),
                std::slice::from_ref(expected),
            );
            bindings.fill_open_types(&expected_bindings);
            bindings.fill_open_lengths(&expected_bindings);
        }
        let deferred_bindings =
            self.deferred_call_bindings(&signature, argument_types.as_deref(), expected);
        bindings.fill_open_types(&deferred_bindings);
        bindings.fill_open_lengths(&deferred_bindings);
        self.record_call_type_arguments(callee, &signature, &bindings, argument_types.as_deref());
        self.check_call_bounds(callee, args, &signature, &bindings);
        let impl_bindings = self.callee_impl_bindings(callee);
        self.call_return_ty(&signature, &bindings, &impl_bindings)
    }

    /// Report a call that violates a bound its callee declares.
    ///
    /// `fn shout[T: Named](value: T)` accepts only a `T` that implements
    /// `Named`, and the backend enforces that when it emits the call. Type
    /// checking must reach the same verdict, or `ql check` accepts a program the
    /// backend then rejects; the two stages read the same trait declaration and
    /// the same `impl` blocks, so they can agree here.
    fn check_call_bounds(
        &mut self,
        callee: ExprId,
        args: &[CallArg],
        signature: &Signature,
        bindings: &GenericBindings,
    ) {
        let Some(function) = self.callee_function(callee) else {
            return;
        };
        let requirements: Vec<(String, ItemId)> = self.bound_requirements(function);

        for (parameter, trait_item) in requirements {
            // Only a concrete argument can be held to a bound; a parameter the
            // call never pinned down stays the caller's problem.
            let Some(argument) = bindings.type_binding(&parameter) else {
                continue;
            };
            if argument.is_unknown() || matches!(argument, Ty::Generic(_)) {
                continue;
            }
            if self.implements_trait(argument, trait_item) {
                continue;
            }
            let trait_name = item_display_name(self.module, trait_item);
            let span = self
                .bound_argument_span(function, &parameter, args)
                .unwrap_or_else(|| self.module.expr(callee).span);
            self.diagnostics.push(
                Diagnostic::error(format!(
                    "type `{argument}` does not implement `{trait_name}`, which the bound on \
                     `{parameter}` requires"
                ))
                .with_label(Label::new(span).with_message("argument has no matching `impl`")),
            );
        }
        let _ = signature;
    }

    /// A function's `[T: Trait]` and `where T: Trait` requirements.
    fn bound_requirements(&self, function: &Function) -> Vec<(String, ItemId)> {
        let mut requirements = Vec::new();
        for generic in &function.generics {
            for path in &generic.bounds {
                if let Some(trait_item) = self.trait_item_for_bound_path(path) {
                    requirements.push((generic.name.clone(), trait_item));
                }
            }
        }
        for predicate in &function.where_clause {
            let TypeKind::Named { path, .. } = &self.module.ty(predicate.target).kind else {
                continue;
            };
            let Some(name) = path.segments.last() else {
                continue;
            };
            for bound in &predicate.bounds {
                if let Some(trait_item) = self.trait_item_for_bound_path(bound) {
                    requirements.push((name.clone(), trait_item));
                }
            }
        }
        requirements
    }

    /// The function a `Name` callee resolves to.
    fn callee_function(&self, callee: ExprId) -> Option<&'a Function> {
        let ExprKind::Name(_) = self.module.expr(callee).kind else {
            return None;
        };
        match self.resolution.expr_resolution(callee)? {
            ValueResolution::Function(function_ref) => Some(self.module.function(*function_ref)),
            resolution @ (ValueResolution::Item(_) | ValueResolution::Import(_)) => {
                let item_id = self.item_id_for_value_resolution(resolution)?;
                match &self.module.item(item_id).kind {
                    ItemKind::Function(function) => Some(function),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// The argument that supplies type parameter `parameter`, for a positional
    /// call only.
    fn bound_argument_span(
        &self,
        function: &Function,
        parameter: &str,
        args: &[CallArg],
    ) -> Option<ql_span::Span> {
        let index = function
            .params
            .iter()
            .filter_map(|param| match param {
                Param::Regular(param) => Some(param),
                Param::Receiver(_) => None,
            })
            .position(|param| {
                lower_type(self.module, self.resolution, param.ty)
                    == Ty::Generic(parameter.to_string())
            })?;
        let arg = args.get(index)?;
        let expr_id = match arg {
            CallArg::Positional(expr_id) => *expr_id,
            CallArg::Named { value, .. } => *value,
        };
        Some(self.module.expr(expr_id).span)
    }

    /// Whether `ty` has an `impl` of `trait_item` this module can see.
    fn implements_trait(&self, ty: &Ty, trait_item: ItemId) -> bool {
        let Some(target_item) = self.ty_item_id(ty) else {
            return false;
        };
        self.module
            .items
            .iter()
            .copied()
            .filter(|item_id| !self.ignored_impls.contains(item_id))
            .any(|item_id| {
                let ItemKind::Impl(impl_block) = &self.module.item(item_id).kind else {
                    return false;
                };
                let Some(trait_ty) = impl_block.trait_ty else {
                    return false;
                };
                let Ty::Item {
                    item_id: implemented,
                    ..
                } = lower_type(self.module, self.resolution, trait_ty)
                else {
                    return false;
                };
                implemented == trait_item
                    && self.target_item_id(impl_block.target) == Some(target_item)
            })
    }

    fn ty_item_id(&self, ty: &Ty) -> Option<ItemId> {
        match ty {
            Ty::Item { item_id, .. } => Some(*item_id),
            _ => None,
        }
    }

    /// `var self` / `&mut self` methods write through to the caller's place, so
    /// the receiver must be an assignable place instead of a temporary or a
    /// read-only binding. A `&self` method only reads it, so it takes any
    /// receiver expression and is deliberately absent from this check.
    fn check_var_self_receiver_place(&mut self, callee: ExprId) {
        let Some(MemberTarget::Method(target)) = self.member_targets.get(&callee).copied() else {
            return;
        };
        let ExprKind::Member { object, .. } = &self.module.expr(callee).kind else {
            return;
        };
        let object = *object;
        self.check_receiver_place(target, object);
    }

    /// `var self` / `&mut self` 方法的接收者必须是一个可写 place。
    ///
    /// 普通方法调用从 `ExprKind::Member` 里拿到接收者表达式；M4.2a 的操作符
    /// 路径没有成员节点（`a + b` 的左边就是接收者），所以把「取接收者」留在
    /// 调用方，这里只接收已解析的 `(target, receiver)`。两条路径共用同一份
    /// 可写性判定与文案，`a.op_add(b)` 与 `a + b` 的报错不会分叉。
    fn check_receiver_place(&mut self, target: MethodTarget, object: ExprId) {
        let Some(Param::Receiver(receiver)) = self.method(target).params.first() else {
            return;
        };
        if !matches!(
            receiver.kind,
            ql_ast::ReceiverKind::Mutable | ql_ast::ReceiverKind::Exclusive
        ) {
            return;
        }
        let place_mutability = self.receiver_place_mutability(object);
        if place_mutability == Some(true) {
            return;
        }

        let span = self.module.expr(object).span;
        let message = if place_mutability == Some(false) {
            match self.place_root_name(object) {
                Some(name) => format!(
                    "cannot call a `var self` method through immutable binding `{name}`; declare it with `var`"
                ),
                None => "cannot call a `var self` method through an immutable binding; declare it with `var`"
                    .to_string(),
            }
        } else {
            "cannot call a `var self` method on a temporary value; bind it to a mutable variable first"
                .to_string()
        };
        self.diagnostics.push(
            Diagnostic::error(message).with_label(Label::new(span).with_message("receiver here")),
        );
    }

    /// M4.2a/M4.2b：把 `a OP b` 决议成 `op_add`/`op_lt` 一类方法。
    ///
    /// 返回 `None` 表示「这条表达式不归协议管」——操作符不在协议表里
    /// （`==`/`&&`/位运算等），或左右不是名义同型的用户类型。调用方随后继续
    /// 走原有诊断，老文案不变（左右不同型、`T + T` 等仍报原来的错误）。
    ///
    /// 两条解析通道：
    /// - 同包：左右都是本地具名类型（`Ty::Item` 且 `item_id` 相同），走成员解析
    ///   的 impl/extend/trait 优先级，并记录 `MemberTarget::Method` 供 MIR 降级；
    /// - 跨包：左右都是同一个 imported 类型（`Ty::Import`，路径相同），从 `.qi`
    ///   方法表 `ImportedMethodTable` 决议，本地对导入类型写的 `extend` 仍优先。
    ///
    /// 返回 `Some(ty)` 表示协议已经接手：要么找到了方法并记录了解析结果
    /// （`ty` 是方法签名算出的返回类型），要么找到候选但签名/返回类型不合法、
    /// 已经报过更具体的错（`ty` 是 `Unknown`，调用方不再叠一条 numeric 诊断）。
    fn check_operator_protocol(
        &mut self,
        expr_id: ExprId,
        left: ExprId,
        op: BinaryOp,
        left_ty: &Ty,
        right_ty: &Ty,
    ) -> Option<Ty> {
        let protocol = operator_protocol::protocol_for(op)?;
        if operator_protocol::same_nominal_operand_ty(left_ty, right_ty) {
            return Some(
                self.check_same_package_operator_protocol(
                    expr_id, left, protocol, left_ty, right_ty,
                ),
            );
        }
        if operator_protocol::same_imported_operand_ty(left_ty, right_ty) {
            return Some(
                self.check_imported_operator_protocol(expr_id, left, protocol, left_ty, right_ty),
            );
        }
        None
    }

    /// 同包通道：`a OP b` 解析成同一模块内声明的方法。
    fn check_same_package_operator_protocol(
        &mut self,
        expr_id: ExprId,
        left: ExprId,
        protocol: operator_protocol::OperatorProtocol,
        left_ty: &Ty,
        right_ty: &Ty,
    ) -> Ty {
        let span = self.module.expr(expr_id).span;
        match self.select_member_target(left_ty, protocol.method) {
            SelectedMember::Method(target) => {
                self.check_local_operator_method(expr_id, left, protocol, left_ty, right_ty, target)
            }
            // 具名同型却没有协议方法：给出「未定义 + 怎么加」的诊断。具名字段
            // 同名（`op_add` 是字段而不是方法）也归到这里——`a OP b` 调用的
            // 只能是方法，字段同名不构成实现。
            SelectedMember::Missing | SelectedMember::Field { .. } => {
                self.diagnostics
                    .push(operator_protocol::undefined_diagnostic(
                        span, protocol, left_ty,
                    ));
                Ty::Unknown
            }
            // 多个候选（典型是多个 `extend` 块、或 trait 默认方法撞名）：不猜，
            // 直接报歧义，与成员访问的措辞保持一致。
            SelectedMember::AmbiguousMethod => {
                self.push_ambiguous_protocol_method_diagnostic(span, left_ty, protocol.method);
                Ty::Unknown
            }
        }
    }

    /// 同包方法目标：校验签名与返回类型、记录 MIR 需要的类型参数与方法目标，
    /// 再从签名算出 `a OP b` 的结果类型。
    fn check_local_operator_method(
        &mut self,
        expr_id: ExprId,
        left: ExprId,
        protocol: operator_protocol::OperatorProtocol,
        left_ty: &Ty,
        right_ty: &Ty,
        target: MethodTarget,
    ) -> Ty {
        let span = self.module.expr(expr_id).span;
        let declared = self.method(target);
        let has_receiver = matches!(declared.params.first(), Some(Param::Receiver(_)));
        let signature = Signature::from_function(self.module, self.resolution, declared);
        if let Err(problem) = operator_protocol::check_signature(
            has_receiver,
            &signature,
            right_ty,
            |expected, actual| self.value_compatible(expected, actual),
        ) {
            self.diagnostics
                .push(operator_protocol::signature_diagnostic(
                    span, protocol, &problem,
                ));
            return Ty::Unknown;
        }
        // 泛型接收者（`extend [T] Pair[T]`）：返回类型里的块泛型只能从
        // 接收者钉死——`other: Pair[T]` 的 `T` 与接收者同源，不能从实参
        // 重新推断，否则 `Pair[Int] + Pair[Int]` 的返回类型会留着泛型名。
        let impl_bindings = self.method_impl_bindings(target, left_ty);
        let argument_types = [right_ty.clone()];
        let bindings = self.call_generic_bindings(&signature, Some(&argument_types));
        // 方法自己声明的类型参数（少见但允许）按普通调用一样记录，
        // MIR 的单态化与 codegen 的泛型实例都要用到。
        self.record_call_type_arguments(expr_id, &signature, &bindings, Some(&argument_types));
        // 类型检查器与 MIR 的契约：Binary 表达式上记录的方法目标，就是
        // MIR 把这条 `+` 改走方法调用的唯一依据（见 ql-mir lower.rs 的
        // Binary 臂）。不记录的话后端会把用户类型当数值算。
        self.member_targets
            .insert(expr_id, MemberTarget::Method(target));
        self.check_receiver_place(target, left);
        let result_ty = self.call_return_ty(&signature, &bindings, &impl_bindings);
        if let Err(problem) = operator_protocol::check_return(protocol.category, &result_ty, |ty| {
            self.value_is_bool(ty)
        }) {
            self.diagnostics.push(operator_protocol::return_diagnostic(
                span, protocol, &problem,
            ));
            return Ty::Unknown;
        }
        result_ty
    }

    /// 跨包通道：左右都是同一个 imported 类型，方法来自 `.qi` `ImportedMethodTable`。
    ///
    /// 消费者侧对导入类型写的 `impl`/`extend` 仍然可见（与成员访问一致）：
    /// 本地方法与导入方法同时存在时按歧义报错，而不是静默选一个。跨包方法不
    /// 记录 `MemberTarget::Method`——它的目标不在本模块里，`ql check` 也不需要
    /// 降级；`ql run` 走依赖 bridge，导入类型在桥接模块里已经是本地 `Ty::Item`。
    fn check_imported_operator_protocol(
        &mut self,
        expr_id: ExprId,
        left: ExprId,
        protocol: operator_protocol::OperatorProtocol,
        left_ty: &Ty,
        right_ty: &Ty,
    ) -> Ty {
        let Ty::Import {
            path: type_path,
            args: type_args,
        } = left_ty
        else {
            return Ty::Unknown;
        };
        let type_path = type_path.clone();
        let type_args = type_args.clone();
        let span = self.module.expr(expr_id).span;
        let local = self.select_imported_local_method(left_ty, protocol.method);
        let table = self.imported_methods;
        let selection = match table.resolve_member(&type_path, protocol.method) {
            ImportedMemberSelection::UnknownType | ImportedMemberSelection::NoSuchMethod => {
                ImportedProtocolSelection::Missing
            }
            ImportedMemberSelection::Method(method) => {
                ImportedProtocolSelection::Unique(method.clone())
            }
            ImportedMemberSelection::Private(private) => {
                ImportedProtocolSelection::Private(private.iter().map(|m| (*m).clone()).collect())
            }
            ImportedMemberSelection::Ambiguous(candidates) => ImportedProtocolSelection::Ambiguous(
                candidates.iter().map(|m| (*m).clone()).collect(),
            ),
        };
        match selection {
            ImportedProtocolSelection::Missing => match local {
                MethodSelection::Unique(target) => self.check_local_operator_method(
                    expr_id, left, protocol, left_ty, right_ty, target,
                ),
                MethodSelection::Ambiguous => {
                    self.push_ambiguous_protocol_method_diagnostic(span, left_ty, protocol.method);
                    Ty::Unknown
                }
                MethodSelection::None => {
                    self.diagnostics
                        .push(operator_protocol::undefined_diagnostic(
                            span, protocol, left_ty,
                        ));
                    Ty::Unknown
                }
            },
            ImportedProtocolSelection::Private(private) => match local {
                // 消费者自己的同名声明是独立方法；依赖包里的私有实现无关。
                MethodSelection::Unique(target) => self.check_local_operator_method(
                    expr_id, left, protocol, left_ty, right_ty, target,
                ),
                MethodSelection::Ambiguous => {
                    self.push_ambiguous_protocol_method_diagnostic(span, left_ty, protocol.method);
                    Ty::Unknown
                }
                MethodSelection::None => {
                    let candidates: Vec<&ImportedMethod> = private.iter().collect();
                    self.push_private_imported_method_diagnostic(
                        expr_id,
                        left_ty,
                        protocol.method,
                        &candidates,
                    );
                    Ty::Unknown
                }
            },
            ImportedProtocolSelection::Ambiguous(candidates) => match local {
                MethodSelection::Unique(_) => {
                    self.push_ambiguous_imported_method_diagnostic(
                        expr_id,
                        left_ty,
                        protocol.method,
                        &[],
                    );
                    Ty::Unknown
                }
                MethodSelection::Ambiguous => {
                    self.push_ambiguous_protocol_method_diagnostic(span, left_ty, protocol.method);
                    Ty::Unknown
                }
                MethodSelection::None => {
                    let candidates: Vec<&ImportedMethod> = candidates.iter().collect();
                    self.push_ambiguous_imported_method_diagnostic(
                        expr_id,
                        left_ty,
                        protocol.method,
                        &candidates,
                    );
                    Ty::Unknown
                }
            },
            ImportedProtocolSelection::Unique(method) => match local {
                MethodSelection::Unique(_) => {
                    let candidates = [&method];
                    self.push_ambiguous_imported_method_diagnostic(
                        expr_id,
                        left_ty,
                        protocol.method,
                        &candidates,
                    );
                    Ty::Unknown
                }
                MethodSelection::Ambiguous => {
                    self.push_ambiguous_protocol_method_diagnostic(span, left_ty, protocol.method);
                    Ty::Unknown
                }
                MethodSelection::None => self.check_imported_operator_method(
                    expr_id, protocol, right_ty, &method, &type_args,
                ),
            },
        }
    }

    /// 跨包方法目标：把 `.qi` 签名实例化、校验右操作数与返回类型。
    fn check_imported_operator_method(
        &mut self,
        expr_id: ExprId,
        protocol: operator_protocol::OperatorProtocol,
        right_ty: &Ty,
        method: &ImportedMethod,
        type_args: &[Ty],
    ) -> Ty {
        let span = self.module.expr(expr_id).span;
        let package = method.origin.package.clone();
        let Ty::Callable { params, ret } = self.imported_method_callable_ty(method, type_args)
        else {
            return Ty::Unknown;
        };
        let origin_note = format!(
            "`{}.{}` is declared in package `{}` at {}:{}",
            method.origin.type_path,
            protocol.method,
            method.origin.package,
            method.origin.source_path,
            method.origin.line
        );
        if let Err(problem) =
            operator_protocol::check_imported_signature(&params, right_ty, |expected, actual| {
                self.imported_operand_compatible(&package, expected, actual)
            })
        {
            let mut diagnostic = operator_protocol::signature_diagnostic(span, protocol, &problem);
            diagnostic.notes.push(origin_note);
            self.diagnostics.push(diagnostic);
            return Ty::Unknown;
        }
        if let Err(problem) =
            operator_protocol::check_return(protocol.category, &ret, |ty| self.value_is_bool(ty))
        {
            let mut diagnostic = operator_protocol::return_diagnostic(span, protocol, &problem);
            diagnostic.notes.push(origin_note);
            self.diagnostics.push(diagnostic);
            return Ty::Unknown;
        }
        // 跨包通道只出现在 `ql check`（`.qi`）路径；`ql run` 的 bridge 会把导入
        // 类型转成本地 `Ty::Item`，因此这里不需要给 MIR 记录方法目标。
        *ret
    }

    /// `.qi` 里依赖包自己的类型按短名拼写（`other: Point`），消费者拼成
    /// `dep.Point`；两者是同一个类型，比较时先按包名补全短名再走普通兼容规则。
    fn imported_operand_compatible(&self, package: &str, expected: &Ty, actual: &Ty) -> bool {
        if self.value_compatible(expected, actual) {
            return true;
        }
        let Ty::Import { path, args } = expected else {
            return false;
        };
        if path.contains('.') {
            return false;
        }
        let qualified = Ty::Import {
            path: format!("{package}.{path}"),
            args: args.clone(),
        };
        self.value_compatible(&qualified, actual)
    }

    /// 协议解析的歧义诊断（措辞与成员访问的 `ambiguous method` 保持一致）。
    fn push_ambiguous_protocol_method_diagnostic(
        &mut self,
        span: Span,
        left_ty: &Ty,
        method: &str,
    ) {
        self.diagnostics.push(
            Diagnostic::error(format!(
                "ambiguous method `{method}` on type `{left_ty}`; multiple matching methods found"
            ))
            .with_label(Label::new(span).with_message("expression here")),
        );
    }

    /// Name of the binding a place expression is rooted at, when it has one.
    fn place_root_name(&self, expr_id: ExprId) -> Option<String> {
        match &self.module.expr(expr_id).kind {
            ExprKind::Name(name) => Some(name.clone()),
            ExprKind::Member { object, .. } | ExprKind::Bracket { target: object, .. } => {
                self.place_root_name(*object)
            }
            ExprKind::Unary {
                op: ql_ast::UnaryOp::Deref,
                expr: inner,
            } => self.place_root_name(*inner),
            _ => None,
        }
    }

    /// `Some(true)` for a place rooted at a mutable binding, `Some(false)` for a
    /// place rooted at a read-only one, and `None` when `expr_id` is not a
    /// place at all (call results, literals, and other temporaries).
    fn receiver_place_mutability(&self, expr_id: ExprId) -> Option<bool> {
        match &self.module.expr(expr_id).kind {
            ExprKind::Name(_) => Some(match self.resolution.expr_resolution(expr_id) {
                Some(ValueResolution::Local(local_id)) => self.mutable_locals.contains(local_id),
                Some(ValueResolution::SelfValue) => self.self_is_mutable,
                Some(ValueResolution::Param(_)) => false,
                _ => false,
            }),
            ExprKind::Member { object, .. } | ExprKind::Bracket { target: object, .. } => {
                self.receiver_place_mutability(*object)
            }
            ExprKind::Unary {
                op: ql_ast::UnaryOp::Deref,
                expr: inner,
            } => self.receiver_place_mutability(*inner),
            _ => None,
        }
    }

    fn check_member(
        &mut self,
        expr_id: ExprId,
        object: ExprId,
        field: &str,
        expected: Option<&Ty>,
    ) -> Ty {
        // A type name is not a value, so `Type.name` names something the type
        // owns: one of its associated functions (the `impl`/`extend` methods
        // declared without a receiver), or, on an enum, one of its variants.
        // The type-name route ends here; it must never fall through to the value
        // route below, which would treat the type itself as a value.
        if let Some(item_id) = self.type_item_id_for_expr(object) {
            return match self.check_type_owned_member(expr_id, item_id, field, expected) {
                Ok(ty) => ty,
                Err(message) => {
                    self.diagnostics.push(
                        Diagnostic::error(message).with_label(
                            Label::new(self.module.expr(expr_id).span)
                                .with_message("associated function access here"),
                        ),
                    );
                    Ty::Unknown
                }
            };
        }

        if let Some(ty) = match self.enum_unit_variant_expr_ty(expr_id, expected) {
            Ok(ty) => ty,
            Err(message) => {
                self.diagnostics.push(Diagnostic::error(message).with_label(
                    Label::new(self.module.expr(expr_id).span).with_message("enum variant here"),
                ));
                return Ty::Unknown;
            }
        } {
            return ty;
        }

        let object_ty = self.check_expr(object, None);
        // Aliases are transparent for member lookup: the receiver is expanded to its
        // target for selection while diagnostics keep the alias spelling.
        let lookup_ty = self.transparent_receiver_ty(&object_ty);
        // A generic body's receiver is a type parameter, which has no `impl`
        // block: what it can be a member of is exactly what its bounds declare.
        // Resolving that here is what keeps `ql check` and the backend in
        // agreement, instead of leaving a generic body's members to a later stage.
        if let Ty::Generic(type_parameter) = &lookup_ty
            && let Some(bounds) = self.current_generic_bounds.get(type_parameter).cloned()
            && !bounds.is_empty()
        {
            let type_parameter = type_parameter.clone();
            if let Some(target) = self.bound_method_target(&type_parameter, field) {
                self.member_targets
                    .insert(expr_id, MemberTarget::Method(target));
                return Ty::from_function(self.module, self.resolution, self.method(target));
            }
            let bound_names = bounds
                .iter()
                .map(|&trait_item| format!("`{}`", item_display_name(self.module, trait_item)))
                .collect::<Vec<_>>()
                .join(", ");
            self.diagnostics.push(
                Diagnostic::error(format!(
                    "unknown member `{field}` on type parameter `{type_parameter}`; its \
                     bound(s) {bound_names} declare no such method"
                ))
                .with_label(
                    Label::new(self.module.expr(expr_id).span).with_message("member access here"),
                ),
            );
            return Ty::Unknown;
        }
        if let Ty::Import { path, args } = &lookup_ty
            && let Some(ty) = self.resolve_imported_member(expr_id, &object_ty, path, args, field)
        {
            return ty;
        }
        if !matches!(lookup_ty, Ty::Item { .. }) && !self.supports_extend_methods(&lookup_ty) {
            // Receivers that cannot carry methods stay silent; `Ty::Unknown` is
            // deliberately included so it does not start resolving `extend`
            // methods by accident.
            return Ty::Unknown;
        }

        match self.select_member_target(&lookup_ty, field) {
            SelectedMember::Field { target, ty } => {
                if self.is_private_foreign_field(&target) {
                    self.diagnostics.push(
                        Diagnostic::error(format!(
                            "field `{field}` is private to the package that declares `{}`",
                            self.field_owner_display_name(target.item_id)
                        ))
                        .with_label(
                            Label::new(self.module.expr(expr_id).span)
                                .with_message("member access here"),
                        ),
                    );
                    return Ty::Unknown;
                }
                self.member_targets
                    .insert(expr_id, MemberTarget::Field(target));
                ty
            }
            SelectedMember::Method(target) => {
                self.member_targets
                    .insert(expr_id, MemberTarget::Method(target));
                Ty::from_function(self.module, self.resolution, self.method(target))
            }
            SelectedMember::AmbiguousMethod => {
                self.diagnostics.push(
                    Diagnostic::error(format!(
                        "ambiguous method `{field}` on type `{object_ty}`; multiple matching methods found"
                    ))
                    .with_label(
                        Label::new(self.module.expr(expr_id).span)
                            .with_message("member access here"),
                    ),
                );
                Ty::Unknown
            }
            SelectedMember::Missing => {
                self.diagnostics.push(
                    Diagnostic::error(format!("unknown member `{field}` on type `{object_ty}`"))
                        .with_label(
                            Label::new(self.module.expr(expr_id).span)
                                .with_message("member access here"),
                        ),
                );
                Ty::Unknown
            }
        }
    }

    /// Member access on a type that is only imported (`use dep.Bag`).
    ///
    /// A type import carries the defining package's public `impl`/`extend`
    /// methods, so `bag.push(value)` resolves without a per-method import.
    /// In-module declarations for the imported type (an `extend Bag` the
    /// consumer writes, or a bridged forwarder) stay visible and take part in
    /// conflict detection: when both a local declaration and an imported method
    /// match, that is a real ambiguity and gets a candidate list instead of a
    /// silent first-match. `None` means "this type is not described by any
    /// dependency interface and the module declares nothing", which keeps the
    /// historical silent behaviour for receivers the checker cannot type.
    fn resolve_imported_member(
        &mut self,
        expr_id: ExprId,
        object_ty: &Ty,
        type_path: &str,
        type_args: &[Ty],
        field: &str,
    ) -> Option<Ty> {
        let local = self.select_imported_local_method(object_ty, field);
        let table = self.imported_methods;
        match table.resolve_member(type_path, field) {
            ImportedMemberSelection::UnknownType => match local {
                MethodSelection::None => None,
                MethodSelection::Ambiguous => {
                    self.push_ambiguous_imported_method_diagnostic(expr_id, object_ty, field, &[]);
                    Some(Ty::Unknown)
                }
                MethodSelection::Unique(target) => {
                    self.member_targets
                        .insert(expr_id, MemberTarget::Method(target));
                    Some(Ty::from_function(
                        self.module,
                        self.resolution,
                        self.method(target),
                    ))
                }
            },
            ImportedMemberSelection::Method(method) => match local {
                MethodSelection::None => Some(self.imported_method_callable_ty(method, type_args)),
                _ => {
                    self.push_ambiguous_imported_method_diagnostic(
                        expr_id,
                        object_ty,
                        field,
                        &[method],
                    );
                    Some(Ty::Unknown)
                }
            },
            ImportedMemberSelection::Ambiguous(candidates) => {
                self.push_ambiguous_imported_method_diagnostic(
                    expr_id,
                    object_ty,
                    field,
                    &candidates,
                );
                Some(Ty::Unknown)
            }
            ImportedMemberSelection::Private(private) => match local {
                // A consumer-side declaration of the same name is a method in
                // its own right; the dependency's private helper is irrelevant.
                MethodSelection::Unique(target) => {
                    self.member_targets
                        .insert(expr_id, MemberTarget::Method(target));
                    Some(Ty::from_function(
                        self.module,
                        self.resolution,
                        self.method(target),
                    ))
                }
                MethodSelection::Ambiguous => {
                    self.push_ambiguous_imported_method_diagnostic(expr_id, object_ty, field, &[]);
                    Some(Ty::Unknown)
                }
                MethodSelection::None => {
                    self.push_private_imported_method_diagnostic(
                        expr_id, object_ty, field, &private,
                    );
                    Some(Ty::Unknown)
                }
            },
            ImportedMemberSelection::NoSuchMethod => match local {
                MethodSelection::Unique(target) => {
                    self.member_targets
                        .insert(expr_id, MemberTarget::Method(target));
                    Some(Ty::from_function(
                        self.module,
                        self.resolution,
                        self.method(target),
                    ))
                }
                MethodSelection::Ambiguous => {
                    self.push_ambiguous_imported_method_diagnostic(expr_id, object_ty, field, &[]);
                    Some(Ty::Unknown)
                }
                MethodSelection::None => {
                    // The interface knows the type but not the method: this is a
                    // genuinely missing member, not an unresolvable receiver.
                    self.diagnostics.push(
                        Diagnostic::error(format!(
                            "unknown member `{field}` on type `{object_ty}`"
                        ))
                        .with_label(
                            Label::new(self.module.expr(expr_id).span)
                                .with_message("member access here"),
                        ),
                    );
                    Some(Ty::Unknown)
                }
            },
        }
    }

    /// The in-module `impl`/`extend` methods declared for `object_ty`, which may
    /// be an imported type.
    fn select_imported_local_method(&self, object_ty: &Ty, field: &str) -> MethodSelection {
        match self.select_method_target(object_ty, field, MethodSource::Impl) {
            MethodSelection::None => {
                self.select_method_target(object_ty, field, MethodSource::Extend)
            }
            selection => selection,
        }
    }

    /// The callable type of an imported method, with the receiver's type
    /// arguments substituted into the signature.
    fn imported_method_callable_ty(&self, method: &ImportedMethod, type_args: &[Ty]) -> Ty {
        let bindings: BTreeMap<String, Ty> = method
            .type_generics
            .iter()
            .cloned()
            .zip(type_args.iter().cloned())
            .collect();
        Ty::Callable {
            params: method
                .params
                .iter()
                .map(|param| param.to_ty(&bindings))
                .collect(),
            ret: Box::new(match &method.ret {
                Some(ret) => ret.to_ty(&bindings),
                None => void_ty(),
            }),
        }
    }

    fn push_ambiguous_imported_method_diagnostic(
        &mut self,
        expr_id: ExprId,
        object_ty: &Ty,
        field: &str,
        candidates: &[&ImportedMethod],
    ) {
        let mut diagnostic = Diagnostic::error(format!(
            "ambiguous method `{field}` on type `{object_ty}`; multiple matching methods found"
        ))
        .with_label(Label::new(self.module.expr(expr_id).span).with_message("member access here"));
        for (index, candidate) in candidates.iter().enumerate() {
            diagnostic.notes.push(format!(
                "candidate {}: `{}.{field}` declared in package `{}` at {}:{}",
                index + 1,
                candidate.origin.type_path,
                candidate.origin.package,
                candidate.origin.source_path,
                candidate.origin.line
            ));
        }
        if let Some(first) = candidates.first() {
            diagnostic.notes.push(format!(
                "package `{}` gives `{}` two public definitions of `{field}`; keep exactly \
                 one of them, or rename one so the call has a single target",
                first.origin.package, first.origin.type_path
            ));
            diagnostic.notes.push(format!(
                "when the definitions come from different packages, an explicit method import \
                 `use <package>.{}.{field}` names the one to call",
                first.origin.type_path
            ));
        } else {
            diagnostic.notes.push(format!(
                "this module declares `{field}` for `{object_ty}` and the imported package \
                 defines it too; remove the local declaration or rename one of them. An \
                 explicit `use <package>.{object_ty}.{field}` does not resolve the conflict"
            ));
        }
        self.diagnostics.push(diagnostic);
    }

    fn push_private_imported_method_diagnostic(
        &mut self,
        expr_id: ExprId,
        object_ty: &Ty,
        field: &str,
        candidates: &[&ImportedMethod],
    ) {
        let mut diagnostic = Diagnostic::error(format!(
            "method `{field}` on type `{object_ty}` is private to package `{}`",
            candidates
                .first()
                .map(|method| method.origin.package.as_str())
                .unwrap_or("its defining package")
        ))
        .with_label(Label::new(self.module.expr(expr_id).span).with_message("member access here"));
        for candidate in candidates {
            diagnostic.notes.push(format!(
                "it is declared at {}:{}; mark it `pub` in the defining package to expose it",
                candidate.origin.source_path, candidate.origin.line
            ));
        }
        self.diagnostics.push(diagnostic);
    }

    /// Return the item a type name in expression position denotes.
    ///
    /// `Type.name` names something the type owns rather than a value the type
    /// carries, so the member check needs the item the *name* denotes. Only a
    /// bare name can do that: a place such as `self` or `x` reaches a type
    /// only through its value, and that is ordinary member access.
    fn type_item_id_for_expr(&self, expr_id: ExprId) -> Option<ItemId> {
        let ExprKind::Name(_) = &self.module.expr(expr_id).kind else {
            return None;
        };
        let item_id =
            self.item_id_for_value_resolution(self.resolution.expr_resolution(expr_id)?)?;
        matches!(
            self.module.item(item_id).kind,
            ItemKind::Struct(_) | ItemKind::Enum(_)
        )
        .then_some(item_id)
    }

    /// Check `Type.name`: the associated function of `item_id` named `field`.
    ///
    /// Associated functions are the `impl`/`extend` methods declared without a
    /// receiver. They are reached through the type name, never through a value,
    /// and they call exactly like a plain function of the same parameters.
    fn check_type_owned_member(
        &mut self,
        expr_id: ExprId,
        item_id: ItemId,
        field: &str,
        expected: Option<&Ty>,
    ) -> Result<Ty, String> {
        let type_name = item_display_name(self.module, item_id);
        match self.select_associated_function(item_id, field) {
            SelectedAssociatedFunction::Unique(target) => {
                self.member_targets
                    .insert(expr_id, MemberTarget::Method(target));
                return Ok(Ty::from_function(
                    self.module,
                    self.resolution,
                    self.method(target),
                ));
            }
            SelectedAssociatedFunction::Ambiguous => {
                return Err(format!(
                    "ambiguous associated function `{field}` on type `{type_name}`; multiple matching functions found"
                ));
            }
            SelectedAssociatedFunction::Missing => {}
        }

        // An enum spells its variants the same way, so `T.name` on an enum may
        // name a variant instead. `enum_unit_variant_expr_ty` reports the
        // "unknown variant" diagnostic for an enum that has neither.
        match self.enum_unit_variant_expr_ty(expr_id, expected)? {
            Some(ty) => Ok(ty),
            None => Err(format!(
                "unknown associated function `{field}` on type `{type_name}`"
            )),
        }
    }

    /// Whether `callee` is a `Type.name` access that names an associated
    /// function, i.e. a callee that must not go through enum-variant handling.
    fn callee_is_associated_function(&self, callee: ExprId) -> bool {
        let ExprKind::Member { object, field, .. } = &self.module.expr(callee).kind else {
            return false;
        };
        let Some(item_id) = self.type_item_id_for_expr(*object) else {
            return false;
        };
        matches!(
            self.select_associated_function(item_id, field),
            SelectedAssociatedFunction::Unique(_)
        )
    }

    /// Select the receiver-less `impl`/`extend` method `field` of `item_id`.
    fn select_associated_function(
        &self,
        item_id: ItemId,
        field: &str,
    ) -> SelectedAssociatedFunction {
        let mut matched = None;
        let mut ambiguous = false;

        for &candidate_item_id in &self.module.items {
            let methods = match &self.module.item(candidate_item_id).kind {
                ItemKind::Impl(impl_block)
                    if self.target_item_id(impl_block.target) == Some(item_id)
                        && !self.ignored_impls.contains(&candidate_item_id) =>
                {
                    &impl_block.methods
                }
                ItemKind::Extend(extend_block)
                    if self.target_item_id(extend_block.target) == Some(item_id) =>
                {
                    &extend_block.methods
                }
                _ => continue,
            };
            for (method_index, method) in methods.iter().enumerate() {
                if method.name == field && !takes_receiver(method) {
                    if matched.is_some() {
                        ambiguous = true;
                    } else {
                        matched = Some(MethodTarget {
                            item_id: candidate_item_id,
                            method_index,
                        });
                    }
                }
            }
        }

        if ambiguous {
            SelectedAssociatedFunction::Ambiguous
        } else if let Some(target) = matched {
            SelectedAssociatedFunction::Unique(target)
        } else {
            SelectedAssociatedFunction::Missing
        }
    }

    /// The nominal item an `impl`/`extend` target type names, ignoring the
    /// arguments a generic block leaves open (`impl[T] Wrapper[T]`).
    fn target_item_id(&self, target: TypeId) -> Option<ItemId> {
        let Ty::Item { item_id, .. } = lower_type(self.module, self.resolution, target) else {
            return None;
        };
        Some(item_id)
    }

    /// Receivers that may carry methods declared by `extend` blocks even though
    /// they are not nominal items. `Ty::Unknown` is excluded on purpose: it must
    /// stay silent instead of resolving to whichever `extend` block matches first.
    fn supports_extend_methods(&self, ty: &Ty) -> bool {
        matches!(
            ty,
            Ty::Builtin(_)
                | Ty::Array { .. }
                | Ty::Pointer { .. }
                | Ty::Tuple(_)
                | Ty::Callable { .. }
        )
    }

    fn should_report_invalid_index_target(&self, ty: &Ty) -> bool {
        matches!(
            ty,
            Ty::Builtin(_) | Ty::Pointer { .. } | Ty::Callable { .. } | Ty::Item { .. }
        )
    }

    fn select_member_target(&self, object_ty: &Ty, field: &str) -> SelectedMember {
        let Ty::Item { item_id, args, .. } = object_ty else {
            // Non-nominal receivers have no `impl` blocks and no fields, so only
            // `extend` methods can match them.
            if !self.supports_extend_methods(object_ty) {
                return SelectedMember::Missing;
            }
            match self.select_method_target(object_ty, field, MethodSource::Extend) {
                MethodSelection::Unique(target) => return SelectedMember::Method(target),
                MethodSelection::Ambiguous => return SelectedMember::AmbiguousMethod,
                MethodSelection::None => return SelectedMember::Missing,
            }
        };

        match self.select_method_target(object_ty, field, MethodSource::Impl) {
            MethodSelection::Unique(target) => return SelectedMember::Method(target),
            MethodSelection::Ambiguous => return SelectedMember::AmbiguousMethod,
            MethodSelection::None => {}
        }

        match self.select_method_target(object_ty, field, MethodSource::Extend) {
            MethodSelection::Unique(target) => return SelectedMember::Method(target),
            MethodSelection::Ambiguous => return SelectedMember::AmbiguousMethod,
            MethodSelection::None => {}
        }

        // A trait method that carries a body is provided by the trait, so an
        // implementation of that trait makes it a member of the receiver even
        // though the `impl` block does not mention it.
        match self.select_trait_default_method(object_ty, field) {
            MethodSelection::Unique(target) => return SelectedMember::Method(target),
            MethodSelection::Ambiguous => return SelectedMember::AmbiguousMethod,
            MethodSelection::None => {}
        }

        match &self.module.item(*item_id).kind {
            ItemKind::Struct(struct_decl) => {
                let Some(substitutions) = generic_type_substitutions(&struct_decl.generics, args)
                else {
                    return SelectedMember::Missing;
                };

                struct_decl
                    .fields
                    .iter()
                    .enumerate()
                    .find(|(_, candidate)| candidate.name == field)
                    .map(|(field_index, candidate)| SelectedMember::Field {
                        target: FieldTarget {
                            item_id: *item_id,
                            field_index,
                        },
                        ty: substitute_generic_ty(
                            lower_type(self.module, self.resolution, candidate.ty),
                            &substitutions,
                        ),
                    })
                    .unwrap_or(SelectedMember::Missing)
            }
            _ => SelectedMember::Missing,
        }
    }

    /// A trait method that carries a body, selected through an `impl` of that
    /// trait for the receiver's type.
    ///
    /// The trait provides the body, so an implementation that omits the method
    /// still makes it callable; the `impl` block is what binds the receiver's
    /// type to the trait.
    fn select_trait_default_method(&self, object_ty: &Ty, field: &str) -> MethodSelection {
        let Ty::Item { .. } = object_ty else {
            return MethodSelection::None;
        };
        let mut selected = None;
        let mut ambiguous = false;

        for &candidate_item_id in &self.module.items {
            let ItemKind::Impl(impl_block) = &self.module.item(candidate_item_id).kind else {
                continue;
            };
            if self.ignored_impls.contains(&candidate_item_id) {
                continue;
            }
            let Some(trait_ty) = impl_block.trait_ty else {
                continue;
            };
            let Ty::Item {
                item_id: trait_item,
                ..
            } = lower_type(self.module, self.resolution, trait_ty)
            else {
                continue;
            };
            let impl_target = lower_type(self.module, self.resolution, impl_block.target);
            if !self.receiver_compatible(object_ty, &impl_target) {
                continue;
            }
            let ItemKind::Trait(trait_decl) = &self.module.item(trait_item).kind else {
                continue;
            };
            let Some(method_index) = trait_decl.methods.iter().position(|method| {
                method.name == field && method.body.is_some() && takes_receiver(method)
            }) else {
                continue;
            };
            // An `impl` that restates the method owns it; `select_method_target`
            // has already had its chance, so reaching here means no `impl` method
            // of the name exists and the declared one wins.
            if impl_block.methods.iter().any(|method| method.name == field) {
                continue;
            }
            if selected.is_some() {
                ambiguous = true;
            } else {
                selected = Some(MethodTarget {
                    item_id: trait_item,
                    method_index,
                });
            }
        }

        match (selected, ambiguous) {
            (_, true) => MethodSelection::Ambiguous,
            (Some(target), false) => MethodSelection::Unique(target),
            (None, false) => MethodSelection::None,
        }
    }

    fn select_method_target(
        &self,
        object_ty: &Ty,
        field: &str,
        source: MethodSource,
    ) -> MethodSelection {
        let mut matched_method = None;
        let mut ambiguous_method = false;

        for &candidate_item_id in &self.module.items {
            match &self.module.item(candidate_item_id).kind {
                ItemKind::Impl(impl_block) if source == MethodSource::Impl => {
                    if self.ignored_impls.contains(&candidate_item_id) {
                        continue;
                    }
                    let target_ty = lower_type(self.module, self.resolution, impl_block.target);
                    if self.receiver_compatible(object_ty, &target_ty) {
                        for (method_index, method) in impl_block.methods.iter().enumerate() {
                            if method.name == field {
                                if matched_method.is_some() {
                                    ambiguous_method = true;
                                } else {
                                    matched_method = Some(MethodTarget {
                                        item_id: candidate_item_id,
                                        method_index,
                                    });
                                }
                            }
                        }
                    }
                }
                ItemKind::Extend(extend_block) if source == MethodSource::Extend => {
                    let target_ty = lower_type(self.module, self.resolution, extend_block.target);
                    if self.receiver_compatible(object_ty, &target_ty) {
                        for (method_index, method) in extend_block.methods.iter().enumerate() {
                            if method.name == field {
                                if matched_method.is_some() {
                                    ambiguous_method = true;
                                } else {
                                    matched_method = Some(MethodTarget {
                                        item_id: candidate_item_id,
                                        method_index,
                                    });
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }

        if ambiguous_method {
            MethodSelection::Ambiguous
        } else if let Some(target) = matched_method {
            MethodSelection::Unique(target)
        } else {
            MethodSelection::None
        }
    }

    fn call_signature(&self, callee: ExprId, callee_ty: &Ty) -> Option<Signature> {
        if matches!(self.module.expr(callee).kind, ExprKind::Name(_))
            && let Some(resolution) = self.resolution.expr_resolution(callee)
        {
            match resolution {
                ValueResolution::Function(function_ref) => {
                    let function = self.module.function(*function_ref);
                    return Some(Signature::from_function(
                        self.module,
                        self.resolution,
                        function,
                    ));
                }
                ValueResolution::Item(_) | ValueResolution::Import(_) => {
                    if let Some(item_id) = self.item_id_for_value_resolution(resolution)
                        && let Some(signature) = self.value_item_signature(item_id)
                    {
                        return Some(signature);
                    }
                }
                ValueResolution::Local(_)
                | ValueResolution::Param(_)
                | ValueResolution::ArrayLengthGeneric(_)
                | ValueResolution::SelfValue => {}
            }
        }
        // 操作符协议也会在 Binary 表达式上记录 `MemberTarget::Method`（M4.2a），
        // 但那个表达式没有成员节点，不是一次方法调用。`call_signature` 只服务
        // 真正的调用，必须限定在成员表达式上：否则 `(a + b)(x)` 会把 `+` 决议
        // 到的方法当成被调方的签名，报出与源码无关的错误。
        if matches!(self.module.expr(callee).kind, ExprKind::Member { .. })
            && let Some(MemberTarget::Method(target)) = self.member_targets.get(&callee).copied()
        {
            let function = self.method(target);
            return Some(Signature::from_function(
                self.module,
                self.resolution,
                function,
            ));
        }

        match callee_ty {
            Ty::Callable { params, ret } => Some(Signature {
                is_async: false,
                generics: Vec::new(),
                length_generics: Vec::new(),
                params: params
                    .iter()
                    .cloned()
                    .map(|ty| SignatureParam {
                        name: None,
                        ty,
                        has_default: false,
                        is_borrow: false,
                    })
                    .collect(),
                ret: ret.as_ref().clone(),
            }),
            _ => None,
        }
    }

    fn value_item_signature(&self, item_id: ItemId) -> Option<Signature> {
        match &self.module.item(item_id).kind {
            ItemKind::Function(function) => Some(Signature::from_function(
                self.module,
                self.resolution,
                function,
            )),
            _ => None,
        }
    }

    fn method(&self, target: MethodTarget) -> &Function {
        match &self.module.item(target.item_id).kind {
            ItemKind::Trait(trait_decl) => &trait_decl.methods[target.method_index],
            ItemKind::Impl(impl_block) => &impl_block.methods[target.method_index],
            ItemKind::Extend(extend_block) => &extend_block.methods[target.method_index],
            other => panic!("expected method-bearing item, got {other:?}"),
        }
    }

    /// Type every argument and report the usual arity and mismatch diagnostics.
    /// Returns one actual type per declared parameter when the call names every
    /// parameter exactly once, and `None` otherwise so a partial or reordered
    /// argument list is never used to infer generic parameters.
    ///
    /// `payload_argument` says the parameters are an enum variant's payload
    /// fields rather than a function signature. A payload field is stored inside
    /// the enum value, and the backend lowers a `Void` payload as a zero-sized
    /// one, so `Void` and `()` are the same value there. A function
    /// parameter is a real slot, so the equivalence stays off for it.
    fn check_call_args(
        &mut self,
        expr_id: ExprId,
        signature: &Signature,
        args: &[CallArg],
        payload_argument: bool,
    ) -> Option<Vec<Ty>> {
        let named = args.iter().any(|arg| matches!(arg, CallArg::Named { .. }));
        if !named {
            let positional = args.len();
            let has_defaults = signature.params.iter().any(|param| param.has_default);
            let mut missing_required = false;
            if positional > signature.params.len()
                || (!has_defaults && positional != signature.params.len())
            {
                self.diagnostics.push(
                    Diagnostic::error(format!(
                        "expected {} argument(s), found {}",
                        signature.params.len(),
                        positional
                    ))
                    .with_label(
                        Label::new(self.module.expr(expr_id).span).with_message("call here"),
                    ),
                );
                missing_required = !has_defaults;
            } else if positional < signature.params.len() && has_defaults {
                for param in &signature.params[positional..] {
                    if param.has_default {
                        continue;
                    }
                    let Some(name) = &param.name else {
                        continue;
                    };
                    missing_required = true;
                    self.diagnostics.push(
                        Diagnostic::error(format!("missing argument `{name}`")).with_label(
                            Label::new(self.module.expr(expr_id).span).with_message("call here"),
                        ),
                    );
                }
            }

            let mut actual_types = Vec::with_capacity(signature.params.len());
            for (arg, param) in args.iter().zip(&signature.params) {
                let CallArg::Positional(arg_expr) = arg else {
                    return None;
                };
                let actual = if param.is_borrow {
                    self.check_borrow_argument(*arg_expr, &param.ty)
                } else {
                    let actual = self.check_expr(*arg_expr, Some(&param.ty));
                    self.report_type_mismatch_or_valueless(
                        *arg_expr,
                        &param.ty,
                        &actual,
                        "call argument",
                        payload_argument,
                    );
                    actual
                };
                actual_types.push(actual);
            }
            while actual_types.len() < signature.params.len() {
                actual_types.push(Ty::Unknown);
            }
            if missing_required {
                return None;
            }
            return Some(actual_types);
        }

        let mut seen = HashSet::new();
        let mut actual_types = vec![Ty::Unknown; signature.params.len()];
        let mut aligned = true;
        for arg in args {
            let CallArg::Named {
                name,
                name_span,
                value,
            } = arg
            else {
                let expr = match arg {
                    CallArg::Positional(expr) => *expr,
                    CallArg::Named { value, .. } => *value,
                };
                self.check_expr(expr, None);
                aligned = false;
                continue;
            };

            let Some(index) = signature
                .params
                .iter()
                .position(|param| param.name.as_deref() == Some(name.as_str()))
            else {
                self.diagnostics.push(
                    Diagnostic::error(format!("unknown named argument `{name}`"))
                        .with_label(Label::new(*name_span).with_message("argument label here")),
                );
                self.check_expr(*value, None);
                aligned = false;
                continue;
            };

            seen.insert(name.clone());
            let param_ty = signature.params[index].ty.clone();
            let actual = if signature.params[index].is_borrow {
                self.check_borrow_argument(*value, &param_ty)
            } else {
                let actual = self.check_expr(*value, Some(&param_ty));
                self.report_type_mismatch_or_valueless(
                    *value,
                    &param_ty,
                    &actual,
                    "named call argument",
                    payload_argument,
                );
                actual
            };
            actual_types[index] = actual;
        }

        let mut missing = false;
        for param in &signature.params {
            if param.has_default {
                continue;
            }
            if let Some(name) = &param.name
                && !seen.contains(name)
            {
                missing = true;
                self.diagnostics.push(
                    Diagnostic::error(format!("missing argument `{name}`")).with_label(
                        Label::new(self.module.expr(expr_id).span).with_message("call here"),
                    ),
                );
            }
        }

        (aligned && !missing).then_some(actual_types)
    }

    /// Return the overload group a call callee names, when the same name is bound
    /// to more than one function declaration.
    fn overload_group_at(&self, callee: ExprId) -> Option<(String, Vec<FunctionRef>)> {
        let ExprKind::Name(name) = &self.module.expr(callee).kind else {
            return None;
        };
        if let Some(candidates) = self.resolution.overload_candidates(callee) {
            return Some((name.clone(), candidates.to_vec()));
        }
        let Some(ValueResolution::Import(binding)) = self.resolution.expr_resolution(callee) else {
            return None;
        };
        let imported_name = binding.path.segments.last()?;
        let candidates = self.local_overload_group(imported_name);
        (candidates.len() > 1).then(|| (name.clone(), candidates))
    }

    /// Collect every local declaration of `name`, used when an imported name stands
    /// for a whole overload group.
    fn local_overload_group(&self, name: &str) -> Vec<FunctionRef> {
        self.module
            .items
            .iter()
            .filter_map(|&item_id| match &self.module.item(item_id).kind {
                ItemKind::Function(function) if function.name == name => {
                    Some(FunctionRef::Item(item_id))
                }
                _ => None,
            })
            .collect()
    }

    /// Type every argument once, then pick the overload declaration whose
    /// parameters accept those argument types.
    fn check_overloaded_call(
        &mut self,
        expr_id: ExprId,
        callee: ExprId,
        name: &str,
        candidates: &[FunctionRef],
        args: &[CallArg],
    ) -> Ty {
        let argument_types = self.probe_call_argument_types(args);

        let mut matching = Vec::new();
        let mut rendered = Vec::new();
        for &candidate in candidates {
            let function = self.module.function(candidate);
            let signature = Signature::from_function(self.module, self.resolution, function);
            rendered.push(overload_signature_text(name, function, &signature));
            if self.signature_accepts_arguments(&signature, args, &argument_types) {
                matching.push(candidate);
            }
        }

        let concrete: Vec<FunctionRef> = matching
            .iter()
            .copied()
            .filter(|&candidate| self.overload_is_concrete(candidate))
            .collect();
        let ranked = if concrete.is_empty() {
            matching.clone()
        } else {
            concrete
        };

        let selected = match ranked.as_slice() {
            [selected] => Some(*selected),
            [] => {
                let arguments = render_argument_list(&argument_types);
                self.diagnostics.push(
                    Diagnostic::error(format!(
                        "no overload of `{name}` accepts arguments `{arguments}`; candidates are {}",
                        render_candidate_list(&rendered)
                    ))
                    .with_label(
                        Label::new(self.module.expr(expr_id).span).with_message("call here"),
                    ),
                );
                None
            }
            _ => {
                self.diagnostics.push(
                    Diagnostic::error(format!("ambiguous call to `{name}`")).with_label(
                        Label::new(self.module.expr(expr_id).span).with_message("call here"),
                    ),
                );
                None
            }
        };

        let Some(selected) = selected else {
            return Ty::Unknown;
        };
        self.call_targets.insert(callee, selected);
        let signature =
            Signature::from_function(self.module, self.resolution, self.module.function(selected));
        let aligned_argument_types =
            self.signature_argument_types(&signature, args, &argument_types);
        let mut bindings =
            self.call_generic_bindings(&signature, aligned_argument_types.as_deref());
        let deferred_bindings =
            self.deferred_call_bindings(&signature, aligned_argument_types.as_deref(), None);
        bindings.fill_open_types(&deferred_bindings);
        bindings.fill_open_lengths(&deferred_bindings);
        self.record_call_type_arguments(
            callee,
            &signature,
            &bindings,
            aligned_argument_types.as_deref(),
        );
        self.call_return_ty(&signature, &bindings, &ImplBindings::default())
    }

    /// Record the type arguments a call of a generic callee pinned down.
    ///
    /// The backend lowers one function per concrete instantiation, so it needs to
    /// know which instantiations exist before it lowers any body. An argument may
    /// still name a type parameter: the callee sits inside a generic body that
    /// only becomes concrete at its own call sites, so the record keeps the type
    /// parameter and the backend substitutes it when that body is instantiated.
    /// An argument that inference left `Unknown` names no instantiation and
    /// nothing is recorded. A type parameter the call site cannot pin down at all
    /// is reported: no instantiation can ever exist for that call.
    fn record_call_type_arguments(
        &mut self,
        callee: ExprId,
        signature: &Signature,
        bindings: &GenericBindings,
        argument_types: Option<&[Ty]>,
    ) {
        if signature.generics.is_empty() {
            return;
        }
        let length_generics: BTreeSet<&str> = signature
            .length_generics
            .iter()
            .map(String::as_str)
            .collect();
        let mut arguments = Vec::with_capacity(signature.generics.len());
        let mut uninferred = Vec::new();
        for name in &signature.generics {
            if length_generics.contains(name.as_str()) {
                continue;
            }
            match bindings.type_binding(name) {
                Some(ty) if ty.contains_unknown() => return,
                Some(ty) => arguments.push(ty.clone()),
                None => uninferred.push(name.clone()),
            }
        }
        let mut length_arguments = Vec::with_capacity(signature.length_generics.len());
        let mut uninferred_lengths = Vec::new();
        for name in &signature.length_generics {
            match bindings.length_binding(name) {
                Some(len) => length_arguments.push(len.clone()),
                None => uninferred_lengths.push(name.clone()),
            }
        }
        // 同一组实参把长度参数钉成两个长度时，直接说清冲突；否则这个参数会退化成
        // 「不可推断」，后端再报成整函数不可用，和真实原因差得很远。
        for (name, first, second) in bindings.length_conflicts() {
            if !length_generics.contains(name) {
                continue;
            }
            self.diagnostics.push(
                Diagnostic::error(format!(
                    "array length argument `{second}` conflicts with `{first}` for `{name}`"
                ))
                .with_label(
                    Label::new(self.module.expr(callee).span).with_message(
                        "this call pins the length parameter to two different lengths",
                    ),
                ),
            );
        }
        if uninferred.is_empty() && uninferred_lengths.is_empty() {
            if !arguments.is_empty() {
                self.call_type_arguments.insert(callee, arguments);
            }
            if !length_arguments.is_empty() {
                self.call_array_lengths.insert(callee, length_arguments);
            }
            return;
        }
        if argument_types.is_none() {
            return;
        }
        // A call that leaves a length parameter open is the `[T; N]` limitation,
        // not an uninferable type argument: stay silent and record nothing, as
        // before deferred instantiation existed. Conflicts were reported above.
        for name in uninferred {
            self.diagnostics.push(
                Diagnostic::error(format!(
                    "cannot infer type parameter `{name}` for this call"
                ))
                .with_label(
                    Label::new(self.module.expr(callee).span)
                        .with_message("this call leaves a type parameter unbound"),
                ),
            );
        }
    }

    /// The bindings a call pins down when an argument is itself still a type
    /// parameter.
    ///
    /// `inner(w)` inside `fn outer[T](w: Wrap[T])` instantiates `inner`'s `U`
    /// at `T`; the body's own instantiation makes `T` concrete later. Type
    /// checking keeps such a call's result type spelled in the enclosing
    /// parameters, so the deferred bindings are folded into the ordinary ones
    /// before the call's result type is read.
    fn deferred_call_bindings(
        &self,
        signature: &Signature,
        argument_types: Option<&[Ty]>,
        expected: Option<&Ty>,
    ) -> GenericBindings {
        let mut declared = signature
            .params
            .iter()
            .map(|param| param.ty.clone())
            .collect::<Vec<_>>();
        let mut actual = argument_types
            .map(<[Ty]>::to_vec)
            .unwrap_or_default();
        if declared.len() != actual.len() {
            declared.clear();
            actual.clear();
        }
        // The result slot pins a parameter down the same way an argument does:
        // `let got: *mut T = inner(count)` fixes `inner`'s `U` at `T`, exactly
        // like `let got: Int = identity(n)` fixes it at `Int`.
        if let Some(expected) = expected {
            declared.push(signature.ret.clone());
            actual.push(expected.clone());
        }
        if actual.is_empty() {
            return GenericBindings::default();
        }
        infer_deferred_generic_bindings(&signature.generics, &declared, &actual)
    }

    /// Infer the generic parameter bindings of one call from its declared
    /// parameter types and the actual argument types. A signature without
    /// generics, or a call whose argument types are not known, binds nothing.
    fn call_generic_bindings(
        &self,
        signature: &Signature,
        argument_types: Option<&[Ty]>,
    ) -> GenericBindings {
        let Some(argument_types) = argument_types else {
            return GenericBindings::default();
        };
        if signature.generics.is_empty() || argument_types.len() != signature.params.len() {
            return GenericBindings::default();
        }
        let param_types: Vec<Ty> = signature
            .params
            .iter()
            .map(|param| param.ty.clone())
            .collect();
        infer_generic_bindings(&signature.generics, &param_types, argument_types)
    }

    /// The type parameters of the `impl`/`extend` block a method call goes
    /// through, bound to the type arguments its receiver carries.
    ///
    /// A generic method's signature mentions the block's type parameters, and the
    /// receiver is what says what they stand for: `Pair[Int].first_of()` returns
    /// `Int`. A receiver that names the type without arguments binds nothing, so
    /// the parameter stays generic and a mismatch is reported downstream.
    ///
    /// `extend [T; N]` declares its generics implicitly in the target type, so
    /// they are read from the target and matched against the concrete receiver
    /// (`[Bool; 2]` gives `T = Bool`, `N = 2`).
    fn callee_impl_bindings(&self, callee: ExprId) -> ImplBindings {
        let Some(MemberTarget::Method(target)) = self.member_targets.get(&callee).copied() else {
            return ImplBindings::default();
        };
        let ExprKind::Member { object, .. } = &self.module.expr(callee).kind else {
            return ImplBindings::default();
        };
        let Some(receiver_ty) = self.expr_types.get(object) else {
            return ImplBindings::default();
        };
        self.method_impl_bindings(target, receiver_ty)
    }

    /// 同一个 `impl`/`extend` 块泛型替换，但接收者类型由调用方给。
    ///
    /// 普通方法调用从 `ExprKind::Member` 的 object 取接收者；M4.2a 的操作符
    /// 路径没有成员节点（`a + b` 的接收者就是左操作数本身），只能把已经算好
    /// 的 `left_ty` 直接传进来。两处共用同一份 `extend [T; N]` 隐式泛型/长度
    /// 泛型推导，泛型实例的返回类型不会因为入口不同而分叉。
    fn method_impl_bindings(&self, target: MethodTarget, receiver_ty: &Ty) -> ImplBindings {
        let (block_generics, target_ty_id) = match &self.module.item(target.item_id).kind {
            ItemKind::Impl(impl_block) => (&impl_block.generics, impl_block.target),
            ItemKind::Extend(extend_block) => (&extend_block.generics, extend_block.target),
            _ => return ImplBindings::default(),
        };
        let receiver_ty = self.transparent_receiver_ty(receiver_ty);
        // 显式类型参数 + 具名目标：按接收者的类型实参位置替换，保持原行为。
        if !block_generics.is_empty()
            && let Ty::Item { args, .. } = &receiver_ty
        {
            let types = generic_type_substitutions(block_generics, args).unwrap_or_default();
            return ImplBindings {
                types,
                lengths: BTreeMap::new(),
            };
        }
        // 目标本身带泛型（含 `extend [T; N]` 的隐式泛型）：从目标类型和具体
        // 接收者反推替换，长度泛型在这里落成具体数字。
        let target_ty = lower_type(self.module, self.resolution, target_ty_id);
        let Some(bindings) = match_block_target(&target_ty, &receiver_ty) else {
            return ImplBindings::default();
        };
        ImplBindings {
            types: bindings.substitutions,
            lengths: bindings.lengths,
        }
    }

    /// The type of a call: the declared return type with the type parameters
    /// its arguments and its receiver pinned down substituted in.
    fn call_return_ty(
        &self,
        signature: &Signature,
        bindings: &GenericBindings,
        impl_bindings: &ImplBindings,
    ) -> Ty {
        let ret = substitute_generic_bindings(signature.ret.clone(), bindings);
        let ret = substitute_generic_ty(ret, &impl_bindings.types);
        let ret = substitute_generic_lengths(ret, &impl_bindings.lengths);
        if signature.is_async {
            Ty::TaskHandle(Box::new(ret))
        } else {
            ret
        }
    }

    /// Line the probed argument types up with `signature.params`, for a call
    /// whose arguments all name a distinct parameter. Positional calls and calls
    /// that repeat or miss a parameter give `None`.
    fn signature_argument_types(
        &self,
        signature: &Signature,
        args: &[CallArg],
        argument_types: &[(ExprId, Ty)],
    ) -> Option<Vec<Ty>> {
        if !args.iter().any(|arg| matches!(arg, CallArg::Named { .. })) {
            let types: Vec<Ty> = argument_types.iter().map(|(_, ty)| ty.clone()).collect();
            return (types.len() == signature.params.len()).then_some(types);
        }

        let mut aligned = vec![Ty::Unknown; signature.params.len()];
        let mut seen = vec![false; signature.params.len()];
        for (arg, (_, ty)) in args.iter().zip(argument_types) {
            let CallArg::Named { name, .. } = arg else {
                return None;
            };
            let index = signature
                .params
                .iter()
                .position(|param| param.name.as_deref() == Some(name.as_str()))?;
            if seen[index] {
                return None;
            }
            seen[index] = true;
            aligned[index] = ty.clone();
        }
        seen.iter().all(|seen| *seen).then_some(aligned)
    }

    fn probe_call_argument_types(&mut self, args: &[CallArg]) -> Vec<(ExprId, Ty)> {
        args.iter()
            .map(|arg| {
                let expr = match arg {
                    CallArg::Positional(expr) => *expr,
                    CallArg::Named { value, .. } => *value,
                };
                let ty = self.check_expr(expr, None);
                (expr, ty)
            })
            .collect()
    }

    fn signature_accepts_arguments(
        &self,
        signature: &Signature,
        args: &[CallArg],
        argument_types: &[(ExprId, Ty)],
    ) -> bool {
        let named = args.iter().any(|arg| matches!(arg, CallArg::Named { .. }));
        if !named {
            if args.len() > signature.params.len() {
                return false;
            }
            let arguments_match = signature
                .params
                .iter()
                .zip(argument_types)
                .all(|(param, (expr, actual))| {
                    self.overload_argument_compatible(&param.ty, *expr, actual)
                });
            return arguments_match
                && signature.params[args.len()..]
                    .iter()
                    .all(|param| param.has_default);
        }

        let mut matched = vec![false; signature.params.len()];
        for (arg, (expr, actual)) in args.iter().zip(argument_types) {
            let CallArg::Named { name, .. } = arg else {
                return false;
            };
            let Some(index) = signature
                .params
                .iter()
                .position(|param| param.name.as_deref() == Some(name.as_str()))
            else {
                return false;
            };
            if matched[index] {
                return false;
            }
            matched[index] = true;
            if !self.overload_argument_compatible(&signature.params[index].ty, *expr, actual) {
                return false;
            }
        }
        signature
            .params
            .iter()
            .zip(&matched)
            .all(|(param, matched)| *matched || param.has_default)
    }

    fn overload_argument_compatible(&self, expected: &Ty, expr: ExprId, actual: &Ty) -> bool {
        if self.value_compatible(expected, actual) {
            return true;
        }
        let ExprKind::Integer(value) = &self.module.expr(expr).kind else {
            return false;
        };
        let Some(parsed) = ql_ast::parse_i64_literal(value) else {
            return false;
        };
        match self.transparent_value_ty(expected) {
            Ty::Builtin(builtin) if integer_bit_width(builtin).is_some() => {
                integer_value_fits(builtin, parsed)
            }
            _ => false,
        }
    }

    /// A candidate is concrete when none of its parameter types mentions one of its
    /// own generic parameters; concrete candidates are preferred over generic ones.
    fn overload_is_concrete(&self, candidate: FunctionRef) -> bool {
        let function = self.module.function(candidate);
        if function.generics.is_empty() {
            return true;
        }
        let names: HashSet<&str> = function
            .generics
            .iter()
            .map(|generic| generic.name.as_str())
            .collect();
        !function.params.iter().any(|param| match param {
            Param::Regular(param) => self.type_mentions_generic(param.ty, &names),
            Param::Receiver(_) => false,
        })
    }

    fn type_mentions_generic(&self, type_id: TypeId, names: &HashSet<&str>) -> bool {
        match &self.module.ty(type_id).kind {
            TypeKind::Pointer { inner, .. } => self.type_mentions_generic(*inner, names),
            TypeKind::Array { element, len } => {
                names.contains(array_length_generic_name(len).unwrap_or_default())
                    || self.type_mentions_generic(*element, names)
            }
            TypeKind::Tuple(items) => items
                .iter()
                .any(|&item| self.type_mentions_generic(item, names)),
            TypeKind::Callable { params, ret } => {
                params
                    .iter()
                    .any(|&param| self.type_mentions_generic(param, names))
                    || self.type_mentions_generic(*ret, names)
            }
            TypeKind::Named { args, path } => {
                path.segments
                    .iter()
                    .any(|segment| names.contains(segment.as_str()))
                    || args
                        .iter()
                        .any(|&arg| self.type_mentions_generic(arg, names))
            }
        }
    }

    fn expr_path(&self, expr_id: ExprId) -> Option<Path> {
        match &self.module.expr(expr_id).kind {
            ExprKind::Name(name) => Some(Path::with_spans(
                vec![name.clone()],
                vec![self.module.expr(expr_id).span],
            )),
            ExprKind::Member {
                object,
                field,
                field_span,
            } => {
                let mut path = self.expr_path(*object)?;
                path.segments.push(field.clone());
                path.segment_spans.push(*field_span);
                Some(path)
            }
            _ => None,
        }
    }

    fn enum_variant_for_expr_path(
        &self,
        expr_id: ExprId,
    ) -> Result<Option<(ItemId, &EnumVariant, Path)>, String> {
        let Some(path) = self.expr_path(expr_id) else {
            return Ok(None);
        };
        if path.segments.len() != 2 {
            return Ok(None);
        }

        let Some(item_id) = self
            .resolution
            .expr_resolution(expr_id)
            .and_then(|resolution| self.item_id_for_value_resolution(resolution))
        else {
            return Ok(None);
        };

        self.enum_variant_for_item_path(item_id, &path)
            .map(|variant| variant.map(|variant| (item_id, variant, path)))
    }

    fn item_root_ty(&self, item_id: ItemId, expected: Option<&Ty>) -> Ty {
        Ty::Item {
            item_id,
            name: item_display_name(self.module, item_id),
            args: self.expected_item_args(item_id, expected),
        }
    }

    fn expected_item_args(&self, item_id: ItemId, expected: Option<&Ty>) -> Vec<Ty> {
        let Some(expected) = expected else {
            return Vec::new();
        };
        let expected = self.transparent_value_ty(expected);
        match expected {
            Ty::Item {
                item_id: expected_item,
                args,
                ..
            } if expected_item == item_id => args,
            _ => Vec::new(),
        }
    }

    fn enum_unit_variant_expr_ty(
        &self,
        expr_id: ExprId,
        expected: Option<&Ty>,
    ) -> Result<Option<Ty>, String> {
        let Some((item_id, variant, _)) = self.enum_variant_for_expr_path(expr_id)? else {
            return Ok(None);
        };
        Ok(matches!(&variant.fields, VariantFields::Unit)
            .then(|| self.item_root_ty(item_id, expected)))
    }

    fn enum_tuple_variant_call_signature(
        &self,
        callee: ExprId,
        expected: Option<&Ty>,
    ) -> Result<Option<Signature>, String> {
        let Some((item_id, variant, _)) = self.enum_variant_for_expr_path(callee)? else {
            return Ok(None);
        };
        let VariantFields::Tuple(types) = &variant.fields else {
            return Ok(None);
        };
        let root_ty = self.item_root_ty(item_id, expected);
        let Ty::Item { args, .. } = &root_ty else {
            return Ok(None);
        };
        let ItemKind::Enum(enum_decl) = &self.module.item(item_id).kind else {
            return Ok(None);
        };
        let Some(substitutions) = generic_type_substitutions(&enum_decl.generics, args) else {
            return Ok(None);
        };

        Ok(Some(Signature {
            is_async: false,
            generics: Vec::new(),
            length_generics: Vec::new(),
            params: types
                .iter()
                .map(|&type_id| SignatureParam {
                    name: None,
                    has_default: false,
                    is_borrow: false,
                    ty: substitute_generic_ty(
                        lower_type(self.module, self.resolution, type_id),
                        &substitutions,
                    ),
                })
                .collect(),
            ret: root_ty,
        }))
    }

    fn item_id_for_value_resolution(&self, resolution: &ValueResolution) -> Option<ItemId> {
        match resolution {
            ValueResolution::Item(item_id) => Some(*item_id),
            ValueResolution::Import(import_binding) => {
                local_item_for_import_binding(self.module, import_binding)
            }
            _ => None,
        }
    }

    fn item_id_for_type_resolution(&self, resolution: &TypeResolution) -> Option<ItemId> {
        match resolution {
            TypeResolution::Item(item_id) => Some(*item_id),
            TypeResolution::Import(import_binding) => {
                local_item_for_import_binding(self.module, import_binding)
            }
            _ => None,
        }
    }

    fn check_struct_literal(&mut self, expr_id: ExprId, expected: Option<&Ty>) -> Ty {
        let expr = self.module.expr(expr_id);
        let ExprKind::StructLiteral { path, fields } = &expr.kind else {
            return Ty::Unknown;
        };
        let item_id = self
            .resolution
            .struct_literal_resolution(expr_id)
            .and_then(|resolution| self.item_id_for_type_resolution(resolution))
            .filter(|&item_id| {
                let root_ty = self.item_root_ty(item_id, expected);
                let Ty::Item { args, .. } = &root_ty else {
                    return false;
                };
                self.field_infos_for_item_path(item_id, path, args)
                    .is_some()
            });

        let Some(item_id) = item_id else {
            if let Some(message) = self.invalid_struct_literal_root_message(expr_id, path) {
                self.diagnostics.push(
                    Diagnostic::error(message)
                        .with_label(Label::new(expr.span).with_message("struct literal here")),
                );
            }
            for field in fields {
                self.check_expr(field.value, None);
            }
            return Ty::Unknown;
        };
        let root_ty = self.item_root_ty(item_id, expected);
        let Ty::Item { args, .. } = &root_ty else {
            return Ty::Unknown;
        };
        let fields_info = self
            .field_infos_for_item_path(item_id, path, args)
            .expect("supported struct literals should expose field information");

        let mut seen = HashSet::new();
        for field in fields {
            let Some(info) = fields_info.iter().find(|info| info.name == field.name) else {
                self.diagnostics.push(
                    Diagnostic::error(format!("unknown field `{}` in struct literal", field.name))
                        .with_label(Label::new(field.name_span).with_message("field here")),
                );
                self.check_expr(field.value, None);
                continue;
            };

            if info.is_foreign && !info.is_pub {
                self.diagnostics.push(
                    Diagnostic::error(format!(
                        "field `{}` is private to the package that declares `{}`",
                        field.name,
                        self.field_owner_display_name(item_id)
                    ))
                    .with_label(Label::new(field.name_span).with_message("field here")),
                );
                self.check_expr(field.value, Some(&info.ty));
                continue;
            }

            seen.insert(field.name.clone());
            let actual = self.check_expr(field.value, Some(&info.ty));
            self.report_type_mismatch(field.value, &info.ty, &actual, "struct literal field");
        }

        for info in &fields_info {
            if !info.has_default && !seen.contains(&info.name) {
                if info.is_foreign && !info.is_pub {
                    self.diagnostics.push(
                        Diagnostic::error(format!(
                            "cannot construct `{}` outside the package that declares it: field `{}` is private",
                            self.field_owner_display_name(item_id),
                            info.name
                        ))
                        .with_label(Label::new(expr.span).with_message("struct literal here")),
                    );
                    continue;
                }
                self.diagnostics.push(
                    Diagnostic::error(format!(
                        "missing required field `{}` in struct literal",
                        info.name
                    ))
                    .with_label(Label::new(expr.span).with_message("struct literal here")),
                );
            }
        }

        root_ty
    }

    /// Whether `target` names a field whose declaration came from another
    /// package's interface and that the declaring package did not mark `pub`.
    ///
    /// Only a declaration the bridge copied as `extern struct` is foreign; a
    /// struct declared in this package keeps every field reachable here, and a
    /// `pub` field is reachable from anywhere.
    fn is_private_foreign_field(&self, target: &FieldTarget) -> bool {
        match &self.module.item(target.item_id).kind {
            ItemKind::Struct(struct_decl) => {
                struct_decl.is_extern
                    && !struct_decl
                        .fields
                        .get(target.field_index)
                        .is_some_and(|field| field.is_pub)
            }
            _ => false,
        }
    }

    fn field_owner_display_name(&self, item_id: ItemId) -> String {
        match &self.module.item(item_id).kind {
            ItemKind::Struct(struct_decl) => struct_decl.name.clone(),
            ItemKind::Enum(enum_decl) => enum_decl.name.clone(),
            _ => "the declaring package".to_owned(),
        }
    }

    fn invalid_struct_literal_root_message(
        &self,
        expr_id: ExprId,
        path: &ql_ast::Path,
    ) -> Option<String> {
        let path_text = path.segments.join(".");
        let resolution = self.resolution.struct_literal_resolution(expr_id)?;
        match resolution {
            TypeResolution::Builtin(_) | TypeResolution::Generic(_) if path.segments.len() == 1 => {
                Some(format!(
                    "struct literal syntax is not supported for `{path_text}`"
                ))
            }
            TypeResolution::Builtin(_) | TypeResolution::Generic(_) => None,
            TypeResolution::Import(import_binding) => {
                local_item_for_import_binding(self.module, import_binding).and_then(|item_id| {
                    self.invalid_struct_literal_item_path_message(item_id, path)
                })
            }
            TypeResolution::Item(item_id) => {
                self.invalid_struct_literal_item_path_message(*item_id, path)
            }
        }
    }

    fn enum_variant_for_item_path(
        &self,
        item_id: ItemId,
        path: &ql_ast::Path,
    ) -> Result<Option<&EnumVariant>, String> {
        let item = self.module.item(item_id);
        let ItemKind::Enum(enum_decl) = &item.kind else {
            return Ok(None);
        };
        if path.segments.len() != 2 {
            return Ok(None);
        }
        let Some(variant_name) = path.segments.last() else {
            return Ok(None);
        };
        enum_decl
            .variants
            .iter()
            .find(|variant| &variant.name == variant_name)
            .map(Some)
            .ok_or_else(|| {
                format!(
                    "unknown variant `{variant_name}` in enum `{}`",
                    item_display_name(self.module, item_id)
                )
            })
    }

    fn invalid_struct_literal_item_path_message(
        &self,
        item_id: ItemId,
        path: &ql_ast::Path,
    ) -> Option<String> {
        let path_text = path.segments.join(".");
        match &self.module.item(item_id).kind {
            ItemKind::Struct(_) if path.segments.len() == 1 => None,
            ItemKind::Struct(_) => None,
            ItemKind::Enum(_) if path.segments.len() == 2 => {
                match self.enum_variant_for_item_path(item_id, path) {
                    Ok(Some(variant)) => match &variant.fields {
                        VariantFields::Struct(_) => None,
                        VariantFields::Tuple(_) | VariantFields::Unit => Some(format!(
                            "struct literal syntax is not supported for `{path_text}`"
                        )),
                    },
                    Err(message) => Some(message),
                    Ok(None) => None,
                }
            }
            ItemKind::Enum(_) if path.segments.len() == 1 => Some(format!(
                "struct literal syntax is not supported for `{path_text}`"
            )),
            ItemKind::Enum(_) => None,
            ItemKind::Function(_)
            | ItemKind::Const(_)
            | ItemKind::Static(_)
            | ItemKind::Trait(_)
            | ItemKind::TypeAlias(_)
            | ItemKind::Impl(_)
            | ItemKind::Extend(_)
            | ItemKind::ExternBlock(_)
                if path.segments.len() == 1 =>
            {
                Some(format!(
                    "struct literal syntax is not supported for `{path_text}`"
                ))
            }
            ItemKind::Function(_)
            | ItemKind::Const(_)
            | ItemKind::Static(_)
            | ItemKind::Trait(_)
            | ItemKind::TypeAlias(_)
            | ItemKind::Impl(_)
            | ItemKind::Extend(_)
            | ItemKind::ExternBlock(_) => None,
        }
    }

    fn check_binary(&mut self, expr_id: ExprId, left: ExprId, op: BinaryOp, right: ExprId) -> Ty {
        // `*p = v` is a write through a raw pointer rather than a read of `*p`, so it gets its
        // own unsafe message and its own pointee-type validation.
        let write_through_pointee = match &self.module.expr(left).kind {
            ExprKind::Unary {
                op: ql_ast::UnaryOp::Deref,
                expr,
            } if op == BinaryOp::Assign => Some(*expr),
            _ => None,
        };
        if let Some(pointee_expr) = write_through_pointee {
            return self.check_pointer_write_through(expr_id, left, pointee_expr, right);
        }

        let left_ty = self.check_expr(left, None);

        match op {
            BinaryOp::Assign => {
                let assignment_policy = self.check_assignment_target(left);
                let right_ty = match assignment_policy {
                    AssignmentTargetPolicy::EnforceValueType => {
                        self.check_expr(right, Some(&left_ty))
                    }
                    AssignmentTargetPolicy::SkipValueType => self.check_expr(right, None),
                };
                // 句柄赋值也是一次所有权转移（T-01/T-08）：目标变量接管右值
                // 句柄的消费责任，目标原先持有的未消费句柄必须先被消费。
                if matches!(&left_ty, Ty::TaskHandle(_))
                    || matches!(&right_ty, Ty::TaskHandle(_))
                {
                    self.check_task_handle_assignment(left, right);
                }
                if assignment_policy == AssignmentTargetPolicy::EnforceValueType {
                    self.report_type_mismatch(right, &left_ty, &right_ty, "assignment");
                    left_ty
                } else {
                    Ty::Unknown
                }
            }
            BinaryOp::OrOr | BinaryOp::AndAnd => {
                let right_ty =
                    self.check_expr(right, Some(&Ty::Builtin(ql_resolve::BuiltinType::Bool)));
                if (self.value_is_bool(&left_ty) || left_ty.is_unknown())
                    && (self.value_is_bool(&right_ty) || right_ty.is_unknown())
                {
                    Ty::Builtin(ql_resolve::BuiltinType::Bool)
                } else {
                    self.diagnostics.push(
                        Diagnostic::error(format!(
                            "logical operator `{}` expects `Bool` operands, found `{}` and `{}`",
                            op_text(op),
                            left_ty,
                            right_ty
                        ))
                        .with_label(
                            Label::new(self.module.expr(expr_id).span)
                                .with_message("expression here"),
                        ),
                    );
                    Ty::Unknown
                }
            }
            BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Rem => {
                let right_ty = self.check_expr(right, None);
                if matches!(op, BinaryOp::Add | BinaryOp::Sub) {
                    if let Some(result_ty) = self.pointer_arithmetic_result_ty(&left_ty, &right_ty)
                    {
                        if !self.require_unsafe_context(
                            expr_id,
                            "raw pointer arithmetic requires an `unsafe` block",
                            "raw pointer arithmetic here",
                        ) {
                            return Ty::Unknown;
                        }
                        return result_ty;
                    }
                    if self.value_pointer(&left_ty).is_some()
                        && self.value_pointer(&right_ty).is_none()
                        && !self.value_is_integer(&right_ty)
                        && !right_ty.is_unknown()
                    {
                        self.diagnostics.push(
                            Diagnostic::error(format!(
                                "pointer arithmetic expects an integer offset, found `{right_ty}`"
                            ))
                            .with_label(
                                Label::new(self.module.expr(expr_id).span)
                                    .with_message("expression here"),
                            ),
                        );
                        return Ty::Unknown;
                    }
                }
                if op == BinaryOp::Sub && self.has_comparable_pointer_operands(&left_ty, &right_ty)
                {
                    if !self.require_unsafe_context(
                        expr_id,
                        "raw pointer arithmetic requires an `unsafe` block",
                        "raw pointer arithmetic here",
                    ) {
                        return Ty::Unknown;
                    }
                    return Ty::Builtin(ql_resolve::BuiltinType::Int);
                }
                // `String + String` 是编译器内建的拼接（M4.1）：两段字节顺序相接，
                // 结果是一个新分配的 `String`，两个操作数被消耗。它不走数值/指针
                // 重载表，而是由 MIR 的 `Rvalue::StringConcat` 显式承接，因此这里
                // 只把类型定成 `String`，语义实现留给 lowering。
                if op == BinaryOp::Add
                    && self.value_is_string(&left_ty)
                    && self.value_is_string(&right_ty)
                {
                    return Ty::Builtin(ql_resolve::BuiltinType::String);
                }
                if let Some(result_ty) = self.compatible_numeric_result_ty(&left_ty, &right_ty) {
                    if matches!(op, BinaryOp::Div | BinaryOp::Rem)
                        && self.is_integer_value_ty(&result_ty)
                        && self.int_literal(right) == Some(0)
                    {
                        self.report_zero_divisor(expr_id, op);
                        return Ty::Unknown;
                    }
                    return result_ty;
                }
                // M4.2a：内建规则都不命中，但左右是同一个用户具名类型时，
                // `a OP b` 等价于 `a.op_add(b)`（协议名见 `operator_protocol`）。
                // 顺序是有意的：放在数值/指针/内建 `String` 之后，保证内建语义
                // 永远优先；放在报错之前，命中时不再报「expects numeric operands」。
                // 操作数类型直接复用上面检查好的 `left_ty`/`right_ty`，不重新
                // `check_expr`——重查同一个表达式会二次报错，也会破坏求值顺序。
                if let Some(result_ty) =
                    self.check_operator_protocol(expr_id, left, op, &left_ty, &right_ty)
                {
                    return result_ty;
                }
                let diagnostic = Diagnostic::error(format!(
                    "binary operator `{}` expects numeric operands, found `{}` and `{}`",
                    op_text(op),
                    left_ty,
                    right_ty
                ))
                .with_label(
                    Label::new(self.module.expr(expr_id).span).with_message("expression here"),
                );
                // `String` 只与 `String` 相加（M4.1 内建拼接）；`String - String`、
                // `String + Int` 这类组合仍走原来的"要数值操作数"诊断，不给拼接
                // note —— 那条 note 指向的写法对非 `Add`／非双 `String` 并不成立。
                self.diagnostics.push(diagnostic);

                Ty::Unknown
            }
            BinaryOp::BitAnd | BinaryOp::BitOr | BinaryOp::BitXor => {
                let right_ty = self.check_bitwise_right_operand(right, &left_ty);
                if let Some(result_ty) = self.bitwise_operand_ty(&left_ty, &right_ty) {
                    return result_ty;
                }
                let diagnostic = self.bitwise_operand_diagnostic(
                    expr_id,
                    "bitwise",
                    op_text(op),
                    &left_ty,
                    &right_ty,
                );
                self.diagnostics.push(diagnostic);
                Ty::Unknown
            }
            BinaryOp::Shl | BinaryOp::Shr => {
                let right_ty = self.check_bitwise_right_operand(right, &left_ty);
                let Some(result_ty) = self.bitwise_operand_ty(&left_ty, &right_ty) else {
                    let diagnostic = self.bitwise_operand_diagnostic(
                        expr_id,
                        "shift",
                        op_text(op),
                        &left_ty,
                        &right_ty,
                    );
                    self.diagnostics.push(diagnostic);
                    return Ty::Unknown;
                };
                // The shift amount is written in the value's own type, so its
                // range is the value's width, not `Int`'s.
                if let Some(amount) = self.int_literal(right)
                    && self.constant_shift_amount_is_out_of_range(amount, &left_ty)
                {
                    self.report_shift_amount_out_of_range(expr_id, amount, &result_ty);
                    return Ty::Unknown;
                }
                result_ty
            }
            BinaryOp::EqEq | BinaryOp::BangEq => {
                let right_ty = self.check_expr(right, None);
                if self.report_none_equality_without_pointer(left, right, &left_ty, &right_ty) {
                    return Ty::Unknown;
                }
                if self.equality_compatible(&left_ty, &right_ty) {
                    Ty::Builtin(ql_resolve::BuiltinType::Bool)
                } else {
                    // Two compatible operands the backend still cannot take
                    // apart get their own message: the operand pair is not the
                    // problem, the fact that it has no component-wise
                    // comparison is.
                    let message = if self.value_compatible(&left_ty, &right_ty)
                        || self.value_compatible(&right_ty, &left_ty)
                    {
                        format!(
                            "equality operator `{}` expects structurally comparable operands, found `{}` and `{}`",
                            op_text(op),
                            left_ty,
                            right_ty
                        )
                    } else {
                        format!(
                            "equality operator `{}` expects compatible operands, found `{}` and `{}`",
                            op_text(op),
                            left_ty,
                            right_ty
                        )
                    };
                    self.diagnostics.push(Diagnostic::error(message).with_label(
                        Label::new(self.module.expr(expr_id).span).with_message("expression here"),
                    ));
                    Ty::Unknown
                }
            }
            BinaryOp::Gt | BinaryOp::GtEq | BinaryOp::Lt | BinaryOp::LtEq => {
                let right_ty = self.check_expr(right, None);
                if self.has_compatible_numeric_operands(&left_ty, &right_ty)
                    || (self.value_is_string(&left_ty) && self.value_is_string(&right_ty))
                {
                    Ty::Builtin(ql_resolve::BuiltinType::Bool)
                } else if self.has_comparable_pointer_operands(&left_ty, &right_ty) {
                    if !self.require_unsafe_context(
                        expr_id,
                        "comparing raw pointers requires an `unsafe` block",
                        "raw pointer comparison here",
                    ) {
                        return Ty::Unknown;
                    }
                    Ty::Builtin(ql_resolve::BuiltinType::Bool)
                // M4.2b：内建数值/字符串/指针比较都不命中，但左右是同一个用户
                // 具名类型时，`a < b` 等价于 `a.op_lt(b)`（协议名见
                // `operator_protocol`）。与算术一样放在内建规则之后、报错之前。
                } else if let Some(result_ty) =
                    self.check_operator_protocol(expr_id, left, op, &left_ty, &right_ty)
                {
                    result_ty
                } else {
                    self.diagnostics.push(
                        Diagnostic::error(format!(
                            "comparison operator `{}` expects compatible numeric or string operands, found `{}` and `{}`",
                            op_text(op),
                            left_ty,
                            right_ty
                        ))
                        .with_label(
                            Label::new(self.module.expr(expr_id).span)
                                .with_message("expression here"),
                        ),
                    );
                    Ty::Unknown
                }
            }
        }
    }

    fn check_assignment_target(&mut self, expr_id: ExprId) -> AssignmentTargetPolicy {
        let anchor_span = self.module.expr(expr_id).span;
        self.check_assignment_target_with_anchor(expr_id, anchor_span, false)
    }

    fn check_assignment_target_with_anchor(
        &mut self,
        expr_id: ExprId,
        anchor_span: Span,
        allow_materialized_root: bool,
    ) -> AssignmentTargetPolicy {
        let expr = self.module.expr(expr_id);
        let unsupported_target = |checker: &mut Self, message: String| {
            checker.diagnostics.push(
                Diagnostic::error(message)
                    .with_label(Label::new(anchor_span).with_message("assignment target here")),
            );
            AssignmentTargetPolicy::SkipValueType
        };

        match &expr.kind {
            ExprKind::Name(name) => match self.resolution.expr_resolution(expr_id) {
                Some(ValueResolution::Local(local_id)) if self.mutable_locals.contains(local_id) => {
                    AssignmentTargetPolicy::EnforceValueType
                }
                Some(ValueResolution::Local(_)) => {
                    self.diagnostics.push(
                        Diagnostic::error(format!(
                            "cannot assign to immutable local `{name}`; declare it with `var`"
                        ))
                        .with_label(Label::new(anchor_span).with_message("assignment target here")),
                    );
                    AssignmentTargetPolicy::EnforceValueType
                }
                Some(ValueResolution::Param(_)) => {
                    self.diagnostics.push(
                        Diagnostic::error(format!("cannot assign to immutable parameter `{name}`"))
                            .with_label(
                                Label::new(anchor_span).with_message("assignment target here"),
                            ),
                    );
                    AssignmentTargetPolicy::EnforceValueType
                }
                Some(ValueResolution::ArrayLengthGeneric(_)) => {
                    unsupported_target(
                        self,
                        format!("cannot assign to array length generic `{name}`"),
                    )
                }
                Some(ValueResolution::SelfValue) if self.self_is_mutable => {
                    AssignmentTargetPolicy::EnforceValueType
                }
                Some(ValueResolution::SelfValue) => {
                    self.diagnostics.push(
                        Diagnostic::error(
                            "cannot assign to immutable receiver `self`; use `var self`",
                        )
                        .with_label(Label::new(anchor_span).with_message("assignment target here")),
                    );
                    AssignmentTargetPolicy::EnforceValueType
                }
                Some(ValueResolution::Function(_)) => {
                    unsupported_target(self, format!("cannot assign to function `{name}`"))
                }
                Some(ValueResolution::Item(item_id)) => match &self.module.item(*item_id).kind {
                    ItemKind::Const(_) => {
                        unsupported_target(self, format!("cannot assign to constant `{name}`"))
                    }
                    ItemKind::Static(global) => {
                        // Only a `static` that owns storage may be assigned:
                        // one whose declared type is scalar and whose
                        // initializer folds to a literal. `ql-mir` gives
                        // exactly those a module global, so the write is
                        // observable. Any other `static` is still folded to
                        // its initializer at every use, and accepting the
                        // assignment would store nowhere.
                        let target_ty = lower_type(self.module, self.resolution, global.ty);
                        if self.static_has_storage(*item_id, &target_ty) {
                            AssignmentTargetPolicy::EnforceValueType
                        } else {
                            unsupported_target(
                                self,
                                format!(
                                    "cannot assign to static `{name}`: its type is not a \
                                     scalar with a compile-time constant initializer, so it \
                                     has no storage"
                                ),
                            )
                        }
                    }
                    _ => unsupported_target(
                        self,
                        format!(
                            "cannot assign to item `{}`",
                            item_display_name(self.module, *item_id)
                        ),
                    ),
                },
                Some(ValueResolution::Import(_)) => {
                    unsupported_target(self, format!("cannot assign to imported binding `{name}`"))
                }
                None => AssignmentTargetPolicy::SkipValueType,
            },
            ExprKind::Member { object, .. } => {
                if self
                    .expr_types
                    .get(&expr_id)
                    .is_none_or(|ty| ty.is_unknown())
                {
                    AssignmentTargetPolicy::SkipValueType
                } else {
                    self.check_assignment_target_with_anchor(*object, anchor_span, true)
                }
            }
            ExprKind::Bracket { target, items } => {
                let Some(target_ty) = self.expr_types.get(target) else {
                    return AssignmentTargetPolicy::SkipValueType;
                };
                if target_ty.is_unknown() {
                    return AssignmentTargetPolicy::SkipValueType;
                }

                let target_ty = self.transparent_receiver_ty(target_ty);
                match &target_ty {
                    Ty::Tuple(_) if items.len() == 1 => {
                        let supported_index = self
                            .int_literal_expr(items[0], &mut HashSet::new())
                            .is_some_and(|index| index >= 0);
                        if supported_index {
                            self.check_assignment_target_with_anchor(*target, anchor_span, true)
                        } else {
                            unsupported_target(
                                self,
                                "assignment through tuple indexing currently requires a non-negative integer literal index or foldable same-file integer constant expression"
                                    .to_string(),
                            )
                        }
                    }
                    Ty::Array { .. } if items.len() == 1 => {
                        self.check_assignment_target_with_anchor(*target, anchor_span, true)
                    }
                    _ => unsupported_target(
                        self,
                        "assignment through indexing is not supported yet; only tuple literal-index projections and array projections can be assigned"
                            .to_string(),
                    ),
                }
            }
            _ if allow_materialized_root => AssignmentTargetPolicy::EnforceValueType,
            _ => unsupported_target(
                self,
                "this assignment target is not supported yet; only bare mutable bindings, member projections, tuple literal-index projections, and array projections can be assigned"
                    .to_string(),
            ),
        }
    }

    /// The integer type a bitwise or shift operator acts on, or `None` when the
    /// operand is not an integer value. The operand's own type *is* the result
    /// type: bitwise operators never widen or narrow, so `UInt >> 1` is `UInt`
    /// and `U8 << 1` is `U8`.
    fn bitwise_value_ty(&self, ty: &Ty) -> Option<Ty> {
        let ty = self.transparent_value_ty(ty);
        if ty.is_unknown() {
            return Some(Ty::Unknown);
        }
        if self.is_integer_value_ty(&ty) {
            return Some(ty);
        }
        None
    }

    /// Both operands must be the *same* integer type, so `Int & UInt` is still
    /// an error rather than an implicit widening. An operand whose type is still
    /// unknown takes the other operand's type, which keeps generic code that
    /// mixes a typed value with an unresolved one checking as before.
    fn bitwise_operand_ty(&self, left_ty: &Ty, right_ty: &Ty) -> Option<Ty> {
        let left_ty = self.transparent_value_ty(left_ty);
        let right_ty = self.transparent_value_ty(right_ty);
        if left_ty.is_unknown() {
            return self.bitwise_value_ty(&right_ty);
        }
        if right_ty.is_unknown() {
            return self.bitwise_value_ty(&left_ty);
        }
        self.bitwise_value_ty(&left_ty)
            .filter(|ty| self.value_compatible(ty, &right_ty))
    }

    /// The right operand of a bitwise or shift operator is typed in the left
    /// operand's integer type, so a bare literal (`value >> 1`) is an amount of
    /// the value's own type instead of defaulting to `Int`.
    fn check_bitwise_right_operand(&mut self, right: ExprId, left_ty: &Ty) -> Ty {
        match self.bitwise_value_ty(left_ty) {
            Some(expected) if !expected.is_unknown() => self.check_expr(right, Some(&expected)),
            _ => self.check_expr(right, None),
        }
    }

    fn is_integer_value_ty(&self, ty: &Ty) -> bool {
        let ty = self.transparent_value_ty(ty);
        matches!(
            &ty,
            Ty::Builtin(
                ql_resolve::BuiltinType::Int
                    | ql_resolve::BuiltinType::UInt
                    | ql_resolve::BuiltinType::I8
                    | ql_resolve::BuiltinType::I16
                    | ql_resolve::BuiltinType::I32
                    | ql_resolve::BuiltinType::I64
                    | ql_resolve::BuiltinType::ISize
                    | ql_resolve::BuiltinType::U8
                    | ql_resolve::BuiltinType::U16
                    | ql_resolve::BuiltinType::U32
                    | ql_resolve::BuiltinType::U64
                    | ql_resolve::BuiltinType::USize
            )
        )
    }

    fn integer_value_bit_width(&self, ty: &Ty) -> Option<i64> {
        let ty = self.transparent_value_ty(ty);
        match &ty {
            Ty::Builtin(
                ql_resolve::BuiltinType::Int
                | ql_resolve::BuiltinType::UInt
                | ql_resolve::BuiltinType::I64
                | ql_resolve::BuiltinType::U64
                | ql_resolve::BuiltinType::ISize
                | ql_resolve::BuiltinType::USize,
            ) => Some(64),
            Ty::Builtin(ql_resolve::BuiltinType::I32 | ql_resolve::BuiltinType::U32) => Some(32),
            Ty::Builtin(ql_resolve::BuiltinType::I16 | ql_resolve::BuiltinType::U16) => Some(16),
            Ty::Builtin(ql_resolve::BuiltinType::I8 | ql_resolve::BuiltinType::U8) => Some(8),
            _ => None,
        }
    }

    /// Reports a statically known zero divisor. Integer division and remainder by
    /// zero have no defined value, so `ql check` rejects them instead of letting
    /// the generated code trap at runtime.
    fn report_zero_divisor(&mut self, expr_id: ExprId, op: BinaryOp) {
        let message = match op {
            BinaryOp::Div => "division by zero",
            _ => "remainder by zero",
        };
        self.diagnostics
            .push(Diagnostic::error(message.to_string()).with_label(
                Label::new(self.module.expr(expr_id).span).with_message("expression here"),
            ));
    }

    /// Reports a statically known shift amount outside `0..bit_width`. The
    /// runtime path traps on the same values, so the constant path is an error.
    fn report_shift_amount_out_of_range(&mut self, expr_id: ExprId, amount: i64, ty: &Ty) {
        self.diagnostics.push(
            Diagnostic::error(format!(
                "shift amount `{amount}` is out of range for `{ty}`"
            ))
            .with_label(Label::new(self.module.expr(expr_id).span).with_message("expression here")),
        );
    }

    fn constant_shift_amount_is_out_of_range(&self, amount: i64, left_ty: &Ty) -> bool {
        let width = self.integer_value_bit_width(left_ty).unwrap_or(64);
        amount < 0 || amount >= width
    }

    /// The operands have to be one and the same integer type: bitwise operators
    /// do not widen, so `Int & UInt` stays an error instead of silently picking
    /// a width. A non-integer operand keeps the message shape it had while only
    /// `Int` was accepted; two different integer types get a message that names
    /// the same-type requirement instead.
    fn bitwise_operand_diagnostic(
        &self,
        expr_id: ExprId,
        kind: &str,
        symbol: &str,
        left_ty: &Ty,
        right_ty: &Ty,
    ) -> Diagnostic {
        let both_integers =
            self.bitwise_value_ty(left_ty).is_some() && self.bitwise_value_ty(right_ty).is_some();
        let message = if both_integers {
            format!(
                "{kind} operator `{symbol}` expects two operands of the same integer type, found `{left_ty}` and `{right_ty}`"
            )
        } else {
            format!(
                "{kind} operator `{symbol}` expects `Int` operands, found `{left_ty}` and `{right_ty}`"
            )
        };
        Diagnostic::error(message)
            .with_label(Label::new(self.module.expr(expr_id).span).with_message("expression here"))
    }

    fn compatible_numeric_result_ty(&self, left_ty: &Ty, right_ty: &Ty) -> Option<Ty> {
        if left_ty.is_unknown() && right_ty.is_unknown() {
            return Some(Ty::Unknown);
        }
        if self.value_is_numeric(left_ty)
            && self.value_is_numeric(right_ty)
            && self.value_compatible(left_ty, right_ty)
        {
            return Some(if left_ty.is_unknown() {
                self.transparent_value_ty(right_ty)
            } else {
                self.transparent_value_ty(left_ty)
            });
        }
        // An operand whose type is still unknown must not make the result look like
        // the other operand's type: the arithmetic itself is accepted, but the
        // unknown side is not evidence about the result. Naming the known side
        // here would report a later `*mut T`-shaped annotation as a mismatch
        // against a value the checker never actually typed.
        if left_ty.is_unknown() && self.value_is_numeric(right_ty) {
            return Some(Ty::Unknown);
        }
        if right_ty.is_unknown() && self.value_is_numeric(left_ty) {
            return Some(Ty::Unknown);
        }
        None
    }

    fn has_compatible_numeric_operands(&self, left_ty: &Ty, right_ty: &Ty) -> bool {
        if left_ty.is_unknown() && right_ty.is_unknown() {
            return true;
        }
        if left_ty.is_unknown() && self.value_is_numeric(right_ty) {
            return true;
        }
        if right_ty.is_unknown() && self.value_is_numeric(left_ty) {
            return true;
        }
        self.value_is_numeric(left_ty)
            && self.value_is_numeric(right_ty)
            && self.value_compatible(left_ty, right_ty)
    }

    fn check_match(
        &mut self,
        expr_id: ExprId,
        value: ExprId,
        value_ty: &Ty,
        arms: &[MatchArm],
        expected: Option<&Ty>,
    ) -> Ty {
        // The running result is the type plus the flow that produced it: an arm that never falls
        // through contributes no value, so it unifies as a bottom value instead of `Void`.
        let mut result: Option<(Ty, ControlFlowSummary)> = None;
        // 不可达分支检测：只做保守情形 —— 前一个无守卫分支是 catch-all，或重复
        // 出现同一个字面量值。保守是刻意的：这里漏报只会少一条 warning，误报会
        // 让合法程序带错，所以不尝试完整的覆盖矩阵。
        let mut covered_values: Vec<String> = Vec::new();
        let mut covered_all_values = false;
        for arm in arms {
            if arm.guard.is_none() {
                let arm_span = self.module.pattern(arm.pattern).span;
                let value_key = self.single_value_pattern_key(arm.pattern);
                let duplicate = value_key
                    .as_ref()
                    .is_some_and(|key| covered_values.contains(key));
                if covered_all_values || duplicate {
                    self.diagnostics.push(
                        Diagnostic::warning("unreachable pattern: an earlier arm already covers this value".to_owned())
                            .with_label(Label::new(arm_span).with_message("this arm can never run"))
                            .with_note("remove the arm or make the earlier arm narrower".to_owned()),
                    );
                }
                if let Some(key) = value_key {
                    covered_values.push(key);
                }
                covered_all_values |= self.pattern_is_irrefutable(arm.pattern);
            }
            self.bind_pattern(arm.pattern, value_ty);
            if let Some(guard) = arm.guard {
                self.check_bool_condition(guard, "match guard");
            }
            // A previous bottom result is not a value an arm could be checked against, so the
            // arm keeps the outer expectation instead.
            let arm_expected = expected.or_else(|| {
                result
                    .as_ref()
                    .map(|(ty, _)| ty)
                    .filter(|ty| !ty.is_never())
            });
            let arm_ty = self.check_expr(arm.body, arm_expected);
            let arm_flow = self.expr_flow(arm.body);
            result = Some(match result {
                Some((previous_ty, previous_flow)) => (
                    self.unify_flowing_branch_types(
                        expr_id,
                        previous_ty,
                        previous_flow,
                        arm_ty,
                        arm_flow,
                        "match arms",
                    ),
                    previous_flow.union(arm_flow),
                ),
                None => (arm_ty, arm_flow),
            });
        }
        self.report_match_exhaustiveness(expr_id, value, value_ty, arms);
        let Some((ty, _)) = result else {
            return Ty::Unknown;
        };
        // The arms' own flow is not the `match`'s flow: a `match` over a scrutinee the arms do
        // not cover still falls through even when every arm diverges. Ask the expression itself.
        if !self.expr_flow(expr_id).falls_through {
            never_ty()
        } else if ty.is_never() {
            // The arms all diverge but an uncovered value reaches the fall-through edge, so the
            // `match` produces no value there — not a bottom value, a `Void` one.
            void_ty()
        } else {
            ty
        }
    }

    /// Report a `match` whose arms cannot cover every value of the scrutinee type.
    ///
    /// Without this diagnostic the checker accepted a non-exhaustive `match`, so
    /// later stages generated code that fell through to an uninitialized temporary.
    fn report_match_exhaustiveness(
        &mut self,
        expr_id: ExprId,
        value: ExprId,
        value_ty: &Ty,
        arms: &[MatchArm],
    ) {
        let scrutinee_ty = self.transparent_value_ty(value_ty);
        let scrutinee_span = self.module.expr(expr_id).span;

        if scrutinee_ty.is_unknown() {
            return;
        }

        // A pattern that the checker could not type makes the arm set unknowable, so
        // stay silent instead of stacking a second diagnostic on the broken pattern.
        if arms.iter().any(|arm| {
            self.pattern_types
                .get(&arm.pattern)
                .is_none_or(|ty| ty.is_unknown())
        }) {
            return;
        }

        let missing = match &scrutinee_ty {
            Ty::Builtin(builtin) => {
                self.missing_builtin_match_cases(*builtin, value, &scrutinee_ty, arms)
            }
            Ty::Item { item_id, .. } => self.missing_item_match_cases(*item_id, arms),
            Ty::Tuple(_) => {
                if arms.iter().any(|arm| self.pattern_is_total(arm.pattern)) {
                    None
                } else {
                    Some(format!(
                        "`{}` is not exhaustively matchable without a catch-all arm",
                        scrutinee_ty
                    ))
                }
            }
            Ty::Array { .. } => {
                if arms.iter().any(|arm| self.pattern_is_total(arm.pattern)) {
                    None
                } else {
                    Some(
                        "an array is not exhaustively matchable without a catch-all arm".to_owned(),
                    )
                }
            }
            // Imported and still-generic types do not expose their variant set here.
            Ty::Unknown
            | Ty::Generic(_)
            | Ty::Import { .. }
            | Ty::Named { .. }
            | Ty::Pointer { .. }
            | Ty::TaskHandle(_)
            | Ty::Callable { .. } => return,
        };

        if let Some(missing) = missing {
            self.nonexhaustive_matches.insert(expr_id);
            self.diagnostics.push(
                Diagnostic::error(format!("match is not exhaustive: {missing}"))
                    .with_label(Label::new(scrutinee_span).with_message("this match"))
                    .with_note(
                        "add the missing arm or a `_` arm; an unmatched value has no arm to run"
                            .to_owned(),
                    ),
            );
        }
    }

    fn missing_builtin_match_cases(
        &self,
        builtin: ql_resolve::BuiltinType,
        value: ExprId,
        scrutinee_ty: &Ty,
        arms: &[MatchArm],
    ) -> Option<String> {
        if self.match_has_catch_all_arm(arms) {
            return None;
        }

        match builtin {
            ql_resolve::BuiltinType::Bool => {
                // A literal scrutinee has exactly one value, so an arm whose pattern names
                // that value leaves no other value unmatched. Guards stay out of the check
                // here because a dynamic guard is accepted for literal scrutinees today.
                if let Some(literal) = self.bool_literal(value) {
                    if arms
                        .iter()
                        .any(|arm| self.pattern_matches_bool_literal(arm.pattern, literal))
                    {
                        return None;
                    }
                    return Some(format!(
                        "`Bool` value `{literal}` is not covered by any arm"
                    ));
                }
                if self.match_covers_all_bool_patterns(arms) {
                    return None;
                }
                let mut missing = Vec::new();
                for case in [true, false] {
                    if !arms
                        .iter()
                        .any(|arm| self.pattern_matches_bool_literal(arm.pattern, case))
                    {
                        missing.push(if case { "true" } else { "false" });
                    }
                }
                if missing.is_empty() {
                    return None;
                }
                Some(format!(
                    "`Bool` value `{}` is not covered by any arm",
                    missing.join("` and `")
                ))
            }
            ql_resolve::BuiltinType::Int
            | ql_resolve::BuiltinType::UInt
            | ql_resolve::BuiltinType::I8
            | ql_resolve::BuiltinType::I16
            | ql_resolve::BuiltinType::I32
            | ql_resolve::BuiltinType::I64
            | ql_resolve::BuiltinType::ISize
            | ql_resolve::BuiltinType::U8
            | ql_resolve::BuiltinType::U16
            | ql_resolve::BuiltinType::U32
            | ql_resolve::BuiltinType::U64
            | ql_resolve::BuiltinType::USize
            | ql_resolve::BuiltinType::Char
            | ql_resolve::BuiltinType::String
            | ql_resolve::BuiltinType::Bytes
            | ql_resolve::BuiltinType::F32
            | ql_resolve::BuiltinType::F64 => Some(format!(
                "`{scrutinee_ty}` is not exhaustively matchable without a catch-all arm"
            )),
            // `Void` and `Never` have no value to leave unmatched.
            ql_resolve::BuiltinType::Void | ql_resolve::BuiltinType::Never => None,
        }
    }

    fn missing_item_match_cases(&self, item_id: ItemId, arms: &[MatchArm]) -> Option<String> {
        let item = self.module.item(item_id);
        let ItemKind::Enum(enum_decl) = &item.kind else {
            // A struct has a single shape, so it needs one arm that destructures totally.
            if arms.iter().any(|arm| self.pattern_is_total(arm.pattern)) {
                return None;
            }
            return Some(format!(
                "`{}` is not exhaustively matchable without a catch-all arm",
                item_display_name(self.module, item_id)
            ));
        };

        if self.match_has_catch_all_arm(arms) {
            return None;
        }

        let patterns = arms
            .iter()
            .filter(|arm| self.arm_counts_for_exhaustiveness(arm))
            .map(|arm| arm.pattern)
            .collect::<Vec<_>>();

        let missing = enum_decl
            .variants
            .iter()
            .filter(|variant| !self.enum_variant_is_covered(item_id, &variant.name, &patterns))
            .map(|variant| variant.name.clone())
            .collect::<Vec<_>>();

        if missing.is_empty() {
            return None;
        }

        let missing = missing
            .iter()
            .map(|name| format!("`{name}`"))
            .collect::<Vec<_>>();
        let noun = if missing.len() == 1 {
            "variant"
        } else {
            "variants"
        };
        Some(format!(
            "enum `{}` {noun} {} {} not covered by any arm",
            item_display_name(self.module, item_id),
            missing.join(", "),
            if missing.len() == 1 { "is" } else { "are" },
        ))
    }

    /// Report whether the arms cover every value of one variant of `enum_item_id`.
    ///
    /// A pattern that names the variant covers all of it when its payload
    /// sub-patterns cannot reject a value. A refutable payload makes the arm a
    /// test on the payload, so a payload that is itself an enum is covered only
    /// when those arms together cover every variant of that payload type
    /// (`Wrap(Inner.Empty)` plus `Wrap(Inner.Full)` covers `Wrap`). Any other
    /// refutable payload needs one arm that destructures it totally.
    fn enum_variant_is_covered(
        &self,
        enum_item_id: ItemId,
        variant_name: &str,
        patterns: &[PatternId],
    ) -> bool {
        if patterns.iter().any(|&pattern_id| {
            matches!(
                self.module.pattern(pattern_id).kind,
                PatternKind::Binding(_) | PatternKind::Wildcard
            )
        }) {
            return true;
        }

        let mut nested_payload: Option<(Ty, Vec<PatternId>)> = None;
        for &pattern_id in patterns {
            if self.enum_variant_name_for_pattern(enum_item_id, pattern_id) != Some(variant_name) {
                continue;
            }
            let PatternKind::TupleStruct { items, .. } = &self.module.pattern(pattern_id).kind
            else {
                // A path names a unit variant, and a struct pattern names the
                // variant together with its payload shape.
                if self.variant_payload_is_total(pattern_id) {
                    return true;
                }
                continue;
            };
            if items.iter().all(|&item| self.pattern_is_total(item)) {
                return true;
            }
            let Some((payload_ty, inner)) = self.single_nested_enum_payload(pattern_id) else {
                continue;
            };
            nested_payload
                .get_or_insert_with(|| (payload_ty, Vec::new()))
                .1
                .push(inner);
        }

        let Some((payload_ty, inner_patterns)) = nested_payload else {
            return false;
        };
        let Ty::Item {
            item_id: inner_item_id,
            ..
        } = payload_ty
        else {
            return false;
        };
        let ItemKind::Enum(inner_decl) = &self.module.item(inner_item_id).kind else {
            return false;
        };

        inner_decl.variants.iter().all(|variant| {
            self.enum_variant_is_covered(inner_item_id, &variant.name, &inner_patterns)
        })
    }

    /// The payload type and sub-pattern of a single-field tuple-struct pattern
    /// whose payload is an enum, which is the only shape this coverage recursion
    /// descends into.
    fn single_nested_enum_payload(&self, pattern_id: PatternId) -> Option<(Ty, PatternId)> {
        let PatternKind::TupleStruct { items, .. } = &self.module.pattern(pattern_id).kind else {
            return None;
        };
        let [inner] = items.as_slice() else {
            return None;
        };
        let expected = self.pattern_types.get(&pattern_id)?;
        let payload_types = self.tuple_struct_pattern_items(pattern_id, expected)?;
        let [payload_ty] = payload_types.as_slice() else {
            return None;
        };
        if !matches!(payload_ty, Ty::Item { .. }) {
            return None;
        }
        Some((payload_ty.clone(), *inner))
    }

    /// Report whether a variant arm leaves no value of that variant unmatched.
    ///
    /// The arm names one variant, so it covers that variant as long as its payload
    /// sub-patterns cannot reject a value (a literal or a nested variant can).
    fn variant_payload_is_total(&self, pattern_id: PatternId) -> bool {
        match &self.module.pattern(pattern_id).kind {
            // A path arm is the unit-variant reference the caller already resolved.
            PatternKind::Path(_) => true,
            _ => self.pattern_is_total(pattern_id),
        }
    }

    /// 把只能匹配单个常量值的模式映射成去重键，用于不可达分支检测。
    ///
    /// 只覆盖字面量与解析到常量的路径模式；其它形状返回 `None`，让检查保持保守。
    fn single_value_pattern_key(&self, pattern_id: PatternId) -> Option<String> {
        match &self.module.pattern(pattern_id).kind {
            PatternKind::Integer(value) => Some(format!("int:{value}")),
            PatternKind::String(value) => Some(format!("str:{value}")),
            PatternKind::Bool(value) => Some(format!("bool:{value}")),
            PatternKind::Path(_) => {
                if let Some(value) = self.path_pattern_bool_literal(pattern_id) {
                    Some(format!("bool:{value}"))
                } else if let Some(value) = self.path_pattern_int_literal(pattern_id) {
                    Some(format!("int:{value}"))
                } else {
                    self.path_pattern_string_literal(pattern_id)
                        .map(|value| format!("str:{value}"))
                }
            }
            _ => None,
        }
    }

    /// Report whether a pattern accepts every value of its scrutinee type without
    /// any test. This is stricter than [`Self::pattern_is_total`]: enum variants
    /// are refutable even when their payload shape is fully listed, so only
    /// bindings, wildcards, and destructuring patterns of plain structs and
    /// tuples built from irrefutable sub-patterns qualify.
    fn pattern_is_irrefutable(&self, pattern_id: PatternId) -> bool {
        match &self.module.pattern(pattern_id).kind {
            PatternKind::Binding(_) | PatternKind::Wildcard => true,
            PatternKind::Tuple(items) | PatternKind::Array(items) => {
                items.iter().all(|item| self.pattern_is_irrefutable(*item))
            }
            PatternKind::Struct { fields, .. } => {
                !self.pattern_root_is_enum_variant(pattern_id)
                    && fields
                        .iter()
                        .all(|field| self.pattern_is_irrefutable(field.pattern))
            }
            PatternKind::TupleStruct { .. }
            | PatternKind::Integer(_)
            | PatternKind::String(_)
            | PatternKind::Bool(_)
            | PatternKind::NoneLiteral
            | PatternKind::Path(_) => false,
        }
    }

    /// Report whether a struct pattern names an enum variant rather than a plain
    /// struct: enum variants are refutable even when every field is listed.
    fn pattern_root_is_enum_variant(&self, pattern_id: PatternId) -> bool {
        self.resolution
            .pattern_resolution(pattern_id)
            .and_then(|resolution| self.item_id_for_value_resolution(resolution))
            .is_some_and(|item_id| matches!(&self.module.item(item_id).kind, ItemKind::Enum(_)))
    }

    /// Report whether a pattern accepts every value of its scrutinee type.
    fn pattern_is_total(&self, pattern_id: PatternId) -> bool {
        match &self.module.pattern(pattern_id).kind {
            PatternKind::Binding(_) | PatternKind::Wildcard => true,
            PatternKind::Tuple(items) | PatternKind::Array(items) => {
                items.iter().all(|item| self.pattern_is_total(*item))
            }
            PatternKind::TupleStruct { items, .. } => {
                items.iter().all(|item| self.pattern_is_total(*item))
            }
            PatternKind::Struct { fields, .. } => fields
                .iter()
                .all(|field| self.pattern_is_total(field.pattern)),
            PatternKind::Integer(_)
            | PatternKind::String(_)
            | PatternKind::Bool(_)
            | PatternKind::NoneLiteral
            | PatternKind::Path(_) => false,
        }
    }

    /// Report a `let`/`var` whose pattern cannot accept every value.
    ///
    /// `let`/`var` introduce a binding, and `docs/design/syntax.md` restricts
    /// them to irrefutable patterns. A refutable one (a constant, an enum
    /// variant, a literal, or a struct pattern carrying such a sub-pattern)
    /// would have to skip the statement when it does not match, silently leaving
    /// the name unbound. Such a binding belongs in a `match`.
    ///
    /// Patterns whose root shape is already rejected by one of the
    /// `invalid_*_pattern_*_message` diagnostics keep that single diagnostic.
    fn check_let_pattern_is_irrefutable(&mut self, pattern_id: PatternId, mutable: bool) {
        let Some(description) = self.let_pattern_refutable_part(pattern_id) else {
            return;
        };

        if self.let_pattern_root_is_already_diagnosed(pattern_id) {
            return;
        }

        let keyword = if mutable { "var" } else { "let" };
        let span = self.module.pattern(pattern_id).span;

        self.diagnostics.push(
            Diagnostic::error(format!(
                "`{keyword}` accepts only an irrefutable pattern, but {description} can fail to match; the binding would be skipped instead. Move it into a `match`"
            ))
            .with_label(Label::new(span).with_message("this pattern can fail to match")),
        );
    }

    /// Name the first part of the pattern that can fail to match, or report
    /// `None` when the pattern is irrefutable.
    ///
    /// Unlike [`Self::pattern_is_total`], which judges totality against a known
    /// scrutinee type for `match` exhaustiveness, a `let` root must shape-match
    /// the value it destructures: only a struct declaration is irrefutable, while
    /// an enum variant (even a `Struct`-shaped one), a constant, or a literal
    /// is not.
    fn let_pattern_refutable_part(&self, pattern_id: PatternId) -> Option<String> {
        let pattern = self.module.pattern(pattern_id);
        match &pattern.kind {
            PatternKind::Binding(_) | PatternKind::Wildcard => None,
            PatternKind::Tuple(items) | PatternKind::Array(items) => items
                .iter()
                .find_map(|item| self.let_pattern_refutable_part(*item)),
            PatternKind::Struct { path, fields, .. } => {
                let path_text = path.segments.join(".");
                match self.let_pattern_root_item_kind(pattern_id, path)? {
                    ItemKind::Struct(_) => fields
                        .iter()
                        .find_map(|field| self.let_pattern_refutable_part(field.pattern)),
                    ItemKind::Enum(_) => Some(format!("struct pattern `{path_text}`")),
                    _ => None,
                }
            }
            PatternKind::Path(path) => {
                let path_text = path.segments.join(".");
                match self.let_pattern_root_item_kind(pattern_id, path)? {
                    ItemKind::Const(_) => Some(format!("constant `{path_text}`")),
                    ItemKind::Static(_) => Some(format!("static `{path_text}`")),
                    ItemKind::Enum(_) if path.segments.len() == 2 => {
                        Some(format!("enum variant `{path_text}`"))
                    }
                    _ => None,
                }
            }
            PatternKind::TupleStruct { path, .. } => {
                match self.let_pattern_root_item_kind(pattern_id, path)? {
                    ItemKind::Enum(_) if path.segments.len() == 2 => Some(format!(
                        "enum variant pattern `{}`",
                        path.segments.join(".")
                    )),
                    _ => None,
                }
            }
            PatternKind::Integer(_) => Some("an integer literal".to_string()),
            PatternKind::String(_) => Some("a string literal".to_string()),
            PatternKind::Bool(_) => Some("a boolean literal".to_string()),
            PatternKind::NoneLiteral => Some("the `none` literal".to_string()),
        }
    }

    /// Return the item a path-rooted pattern resolves to, if it resolves to one.
    ///
    /// A root path deeper than `Root.Name` (a qualified item path or a package
    /// path) and a root that resolves to nothing are left to the existing
    /// deferred pattern-resolution reporting rather than judged here.
    fn let_pattern_root_item_kind(
        &self,
        pattern_id: PatternId,
        path: &ql_ast::Path,
    ) -> Option<&ItemKind> {
        if path.segments.len() > 2 {
            return None;
        }
        let item_id = self
            .resolution
            .pattern_resolution(pattern_id)
            .and_then(|resolution| self.item_id_for_value_resolution(resolution))?;
        Some(&self.module.item(item_id).kind)
    }

    /// Report whether the pattern's root shape is rejected by an existing
    /// pattern-syntax diagnostic, which then stays the only one reported.
    fn let_pattern_root_is_already_diagnosed(&self, pattern_id: PatternId) -> bool {
        self.invalid_path_pattern_root_message(pattern_id).is_some()
            || self
                .invalid_tuple_struct_pattern_root_message(pattern_id)
                .is_some()
            || self
                .invalid_struct_pattern_root_message(pattern_id)
                .is_some()
    }

    fn iterable_item_ty(
        &mut self,
        iterable_ty: &Ty,
        auto_await_task_elements: bool,
        span: Span,
    ) -> Ty {
        match iterable_ty {
            Ty::Array { element, .. } => {
                let element_ty = element.as_ref().clone();
                if auto_await_task_elements {
                    match element_ty {
                        Ty::TaskHandle(result_ty) => *result_ty,
                        other => other,
                    }
                } else {
                    element_ty
                }
            }
            Ty::Tuple(items)
                if !items.is_empty()
                    && items.iter().skip(1).all(|item| {
                        self.value_compatible(item, &items[0])
                            && self.value_compatible(&items[0], item)
                    }) =>
            {
                let element_ty = items[0].clone();
                if auto_await_task_elements {
                    match element_ty {
                        Ty::TaskHandle(result_ty) => *result_ty,
                        other => other,
                    }
                } else {
                    element_ty
                }
            }
            // A `String` iterable yields its bytes, widened to `Int` in `0..=255`,
            // exactly like indexing it.
            Ty::Builtin(ql_resolve::BuiltinType::String) => {
                Ty::Builtin(ql_resolve::BuiltinType::Int)
            }
            // Anything else is not iterable. Before this the item type became
            // `Unknown`, so `for value in 42` passed type checking and only broke
            // later (or not at all).
            other if !other.is_unknown() && !other.is_never() => {
                self.diagnostics.push(
                    Diagnostic::error(format!("cannot iterate over a value of type `{other}`"))
                        .with_label(
                            Label::new(span)
                                .with_message("this value is not an array, a tuple, or a `String`"),
                        ),
                );
                Ty::Unknown
            }
            _ => Ty::Unknown,
        }
    }

    fn bind_pattern(&mut self, pattern_id: PatternId, expected: &Ty) {
        self.pattern_types.insert(pattern_id, expected.clone());
        let pattern = self.module.pattern(pattern_id);
        match &pattern.kind {
            PatternKind::Binding(local_id) => {
                self.local_types.insert(*local_id, expected.clone());
            }
            PatternKind::Tuple(items) => {
                if let Ty::Tuple(expected_items) = expected {
                    if expected_items.len() != items.len() {
                        self.diagnostics.push(
                            Diagnostic::error(format!(
                                "tuple pattern expects {} item(s), found {}",
                                items.len(),
                                expected_items.len()
                            ))
                            .with_label(Label::new(pattern.span).with_message("pattern here")),
                        );
                    }
                    for (&item, expected_item) in items.iter().zip(expected_items) {
                        self.bind_pattern(item, expected_item);
                    }
                    for &item in items.iter().skip(expected_items.len()) {
                        self.bind_pattern(item, &Ty::Unknown);
                    }
                } else {
                    if !expected.is_unknown() {
                        self.diagnostics.push(
                            Diagnostic::error(format!(
                                "tuple pattern requires a tuple value, found `{expected}`"
                            ))
                            .with_label(Label::new(pattern.span).with_message("pattern here")),
                        );
                    }
                    for &item in items {
                        self.bind_pattern(item, &Ty::Unknown);
                    }
                }
            }
            PatternKind::Array(items) => {
                if let Ty::Array { element, len } = expected {
                    if let Some(len) = len.as_known()
                        && len != items.len()
                    {
                        self.diagnostics.push(
                            Diagnostic::error(format!(
                                "array pattern expects {} item(s), found {}",
                                items.len(),
                                len
                            ))
                            .with_label(Label::new(pattern.span).with_message("pattern here")),
                        );
                    }
                    for &item in items {
                        self.bind_pattern(item, element);
                    }
                } else {
                    if !expected.is_unknown() {
                        self.diagnostics.push(
                            Diagnostic::error(format!(
                                "array pattern requires a fixed-array value, found `{expected}`"
                            ))
                            .with_label(Label::new(pattern.span).with_message("pattern here")),
                        );
                    }
                    for &item in items {
                        self.bind_pattern(item, &Ty::Unknown);
                    }
                }
            }
            PatternKind::TupleStruct { items, .. } => {
                let invalid_root_message =
                    self.invalid_tuple_struct_pattern_root_message(pattern_id);
                if invalid_root_message.is_none() {
                    self.check_pattern_root(pattern_id, expected, "tuple-struct pattern");
                }
                let expected_items = self.tuple_struct_pattern_items(pattern_id, expected);
                if let Some(expected_items) = expected_items {
                    if expected_items.len() != items.len() {
                        self.diagnostics.push(
                            Diagnostic::error(format!(
                                "tuple-struct pattern expects {} item(s), found {}",
                                expected_items.len(),
                                items.len()
                            ))
                            .with_label(Label::new(pattern.span).with_message("pattern here")),
                        );
                    }
                    for (&item, expected_item) in items.iter().zip(expected_items.iter()) {
                        self.bind_pattern(item, expected_item);
                    }
                    for &item in items.iter().skip(expected_items.len()) {
                        self.bind_pattern(item, &Ty::Unknown);
                    }
                } else {
                    if let Some(message) = invalid_root_message {
                        self.diagnostics.push(
                            Diagnostic::error(message)
                                .with_label(Label::new(pattern.span).with_message("pattern here")),
                        );
                    }
                    for &item in items {
                        self.bind_pattern(item, &Ty::Unknown);
                    }
                }
            }
            PatternKind::Struct {
                fields,
                has_rest,
                ..
            } => {
                let invalid_root_message = self.invalid_struct_pattern_root_message(pattern_id);
                if invalid_root_message.is_none() {
                    self.check_pattern_root(pattern_id, expected, "struct pattern");
                }
                let field_types = self.struct_pattern_fields(pattern_id, expected);
                if field_types.is_none()
                    && let Some(message) = invalid_root_message
                {
                    self.diagnostics.push(
                        Diagnostic::error(message)
                            .with_label(Label::new(pattern.span).with_message("pattern here")),
                    );
                }
                for field in fields {
                    let field_ty = if let Some(field_types) = field_types.as_ref() {
                        if let Some(info) = field_types.iter().find(|info| info.name == field.name)
                        {
                            info.ty.clone()
                        } else {
                            self.diagnostics.push(
                                Diagnostic::error(format!(
                                    "unknown field `{}` in struct pattern",
                                    field.name
                                ))
                                .with_label(Label::new(field.name_span).with_message("field here")),
                            );
                            Ty::Unknown
                        }
                    } else {
                        Ty::Unknown
                    };
                    self.bind_pattern(field.pattern, &field_ty);
                }
                // 结构模式省略字段的语义：不带 `..` 时必须列全。旧行为是默默
                // 允许省略（把缺失字段当不参与匹配），容易让读者误判语义，这里
                // 按 Rust 的习惯要求「列全或显式写 `..`」。
                if !*has_rest
                    && let Some(field_types) = field_types.as_ref()
                {
                    let missing: Vec<String> = field_types
                        .iter()
                        .filter(|info| !fields.iter().any(|field| field.name == info.name))
                        .map(|info| format!("`{}`", info.name))
                        .collect();
                    if !missing.is_empty() {
                        // 用 warning 而不是 error：这条规则是「写法完整性」提醒，
                        // 不会改变已有代码的匹配语义；仓库里已有的省略写法仍能通过
                        // `ql check`，但用户会看到明确的补全提示。
                        self.diagnostics.push(
                            Diagnostic::warning(format!(
                                "struct pattern is missing field(s) {}; list every field or add `..`",
                                missing.join(", ")
                            ))
                            .with_label(Label::new(pattern.span).with_message("pattern here")),
                        );
                    }
                }
            }
            PatternKind::Path(_) => {
                if self.path_pattern_bool_literal(pattern_id).is_some() {
                    self.check_literal_pattern(
                        pattern_id,
                        expected,
                        &Ty::Builtin(ql_resolve::BuiltinType::Bool),
                        "path pattern",
                    );
                } else if self.path_pattern_int_literal(pattern_id).is_some() {
                    self.check_literal_pattern(
                        pattern_id,
                        expected,
                        &Ty::Builtin(ql_resolve::BuiltinType::Int),
                        "path pattern",
                    );
                } else if self.path_pattern_string_literal(pattern_id).is_some() {
                    self.check_literal_pattern(
                        pattern_id,
                        expected,
                        &Ty::Builtin(ql_resolve::BuiltinType::String),
                        "path pattern",
                    );
                } else if let Some(message) = self.invalid_path_pattern_root_message(pattern_id) {
                    self.diagnostics.push(
                        Diagnostic::error(message)
                            .with_label(Label::new(pattern.span).with_message("pattern here")),
                    );
                } else {
                    self.check_pattern_root(pattern_id, expected, "path pattern");
                }
            }
            PatternKind::Integer(value) => {
                self.check_integer_pattern_literal(pattern_id, value);
                self.check_literal_pattern(
                    pattern_id,
                    expected,
                    &Ty::Builtin(ql_resolve::BuiltinType::Int),
                    "integer pattern",
                );
            }
            PatternKind::String(_) => {
                self.check_literal_pattern(
                    pattern_id,
                    expected,
                    &Ty::Builtin(ql_resolve::BuiltinType::String),
                    "string pattern",
                );
            }
            PatternKind::Bool(_) => {
                self.check_literal_pattern(
                    pattern_id,
                    expected,
                    &Ty::Builtin(ql_resolve::BuiltinType::Bool),
                    "bool pattern",
                );
            }
            PatternKind::NoneLiteral | PatternKind::Wildcard => {}
        }
    }

    fn record_mutable_pattern_bindings(&mut self, pattern_id: PatternId) {
        let pattern = self.module.pattern(pattern_id);
        match &pattern.kind {
            PatternKind::Binding(local_id) => {
                self.mutable_locals.insert(*local_id);
            }
            PatternKind::Tuple(items)
            | PatternKind::Array(items)
            | PatternKind::TupleStruct { items, .. } => {
                for &item in items {
                    self.record_mutable_pattern_bindings(item);
                }
            }
            PatternKind::Struct { fields, .. } => {
                for field in fields {
                    self.record_mutable_pattern_bindings(field.pattern);
                }
            }
            PatternKind::Path(_)
            | PatternKind::Integer(_)
            | PatternKind::String(_)
            | PatternKind::Bool(_)
            | PatternKind::NoneLiteral
            | PatternKind::Wildcard => {}
        }
    }

    fn check_pattern_root(&mut self, pattern_id: PatternId, expected: &Ty, context: &str) {
        let Some(actual) = self.pattern_root_ty(pattern_id, Some(expected)) else {
            return;
        };

        if self.value_compatible(expected, &actual) {
            return;
        }

        self.diagnostics.push(
            Diagnostic::error(format!(
                "{context} has type mismatch: expected `{expected}`, found `{actual}`"
            ))
            .with_label(
                Label::new(self.module.pattern(pattern_id).span).with_message("pattern here"),
            ),
        );
    }

    fn invalid_tuple_struct_pattern_root_message(&self, pattern_id: PatternId) -> Option<String> {
        let pattern = self.module.pattern(pattern_id);
        let PatternKind::TupleStruct { path, .. } = &pattern.kind else {
            return None;
        };
        let resolution = self.resolution.pattern_resolution(pattern_id)?;
        match resolution {
            ValueResolution::Import(import_binding) => {
                local_item_for_import_binding(self.module, import_binding).and_then(|item_id| {
                    self.invalid_tuple_struct_pattern_item_path_message(item_id, path)
                })
            }
            ValueResolution::Item(item_id) => {
                self.invalid_tuple_struct_pattern_item_path_message(*item_id, path)
            }
            ValueResolution::Local(_)
            | ValueResolution::Param(_)
            | ValueResolution::ArrayLengthGeneric(_)
            | ValueResolution::SelfValue
            | ValueResolution::Function(_) => None,
        }
    }

    fn invalid_path_pattern_root_message(&self, pattern_id: PatternId) -> Option<String> {
        let pattern = self.module.pattern(pattern_id);
        let PatternKind::Path(path) = &pattern.kind else {
            return None;
        };
        let resolution = self.resolution.pattern_resolution(pattern_id)?;
        match resolution {
            ValueResolution::Import(import_binding) => {
                local_item_for_import_binding(self.module, import_binding)
                    .and_then(|item_id| self.invalid_path_pattern_item_path_message(item_id, path))
            }
            ValueResolution::Item(item_id) => {
                self.invalid_path_pattern_item_path_message(*item_id, path)
            }
            ValueResolution::Local(_)
            | ValueResolution::Param(_)
            | ValueResolution::ArrayLengthGeneric(_)
            | ValueResolution::SelfValue
            | ValueResolution::Function(_) => None,
        }
    }

    fn invalid_path_pattern_item_path_message(
        &self,
        item_id: ItemId,
        path: &ql_ast::Path,
    ) -> Option<String> {
        let path_text = path.segments.join(".");
        match &self.module.item(item_id).kind {
            ItemKind::Enum(_) if path.segments.len() == 2 => {
                match self.enum_variant_for_item_path(item_id, path) {
                    Ok(Some(variant)) => match &variant.fields {
                        VariantFields::Unit => None,
                        VariantFields::Tuple(_) | VariantFields::Struct(_) => Some(format!(
                            "path pattern syntax is not supported for `{path_text}`"
                        )),
                    },
                    Err(message) => Some(message),
                    Ok(None) => None,
                }
            }
            ItemKind::Struct(_) | ItemKind::Enum(_) if path.segments.len() == 1 => Some(format!(
                "path pattern syntax is not supported for `{path_text}`"
            )),
            ItemKind::Struct(_) | ItemKind::Enum(_) => None,
            ItemKind::Const(_) | ItemKind::Static(_) if path.segments.len() == 1 => self
                .const_item_path_pattern_ty(item_id)
                .is_none()
                .then(|| format!("path pattern syntax is not supported for `{path_text}`")),
            ItemKind::Const(_) | ItemKind::Static(_) => None,
            ItemKind::Function(_)
            | ItemKind::Trait(_)
            | ItemKind::TypeAlias(_)
            | ItemKind::Impl(_)
            | ItemKind::Extend(_)
            | ItemKind::ExternBlock(_)
                if path.segments.len() == 1 =>
            {
                Some(format!(
                    "path pattern syntax is not supported for `{path_text}`"
                ))
            }
            ItemKind::Function(_)
            | ItemKind::Trait(_)
            | ItemKind::TypeAlias(_)
            | ItemKind::Impl(_)
            | ItemKind::Extend(_)
            | ItemKind::ExternBlock(_) => None,
        }
    }

    fn invalid_tuple_struct_pattern_item_path_message(
        &self,
        item_id: ItemId,
        path: &ql_ast::Path,
    ) -> Option<String> {
        let path_text = path.segments.join(".");
        match &self.module.item(item_id).kind {
            ItemKind::Enum(_) if path.segments.len() == 2 => {
                match self.enum_variant_for_item_path(item_id, path) {
                    Ok(Some(variant)) => match &variant.fields {
                        VariantFields::Tuple(_) => None,
                        VariantFields::Struct(_) | VariantFields::Unit => Some(format!(
                            "tuple-struct pattern syntax is not supported for `{path_text}`"
                        )),
                    },
                    Err(message) => Some(message),
                    Ok(None) => None,
                }
            }
            ItemKind::Struct(_) | ItemKind::Enum(_) if path.segments.len() == 1 => Some(format!(
                "tuple-struct pattern syntax is not supported for `{path_text}`"
            )),
            ItemKind::Struct(_) | ItemKind::Enum(_) => None,
            ItemKind::Function(_)
            | ItemKind::Const(_)
            | ItemKind::Static(_)
            | ItemKind::Trait(_)
            | ItemKind::TypeAlias(_)
            | ItemKind::Impl(_)
            | ItemKind::Extend(_)
            | ItemKind::ExternBlock(_)
                if path.segments.len() == 1 =>
            {
                Some(format!(
                    "tuple-struct pattern syntax is not supported for `{path_text}`"
                ))
            }
            ItemKind::Function(_)
            | ItemKind::Const(_)
            | ItemKind::Static(_)
            | ItemKind::Trait(_)
            | ItemKind::TypeAlias(_)
            | ItemKind::Impl(_)
            | ItemKind::Extend(_)
            | ItemKind::ExternBlock(_) => None,
        }
    }

    fn invalid_struct_pattern_root_message(&self, pattern_id: PatternId) -> Option<String> {
        let pattern = self.module.pattern(pattern_id);
        let PatternKind::Struct { path, .. } = &pattern.kind else {
            return None;
        };
        let resolution = self.resolution.pattern_resolution(pattern_id)?;
        match resolution {
            ValueResolution::Import(import_binding) => {
                local_item_for_import_binding(self.module, import_binding).and_then(|item_id| {
                    self.invalid_struct_pattern_item_path_message(item_id, path)
                })
            }
            ValueResolution::Item(item_id) => {
                self.invalid_struct_pattern_item_path_message(*item_id, path)
            }
            ValueResolution::Local(_)
            | ValueResolution::Param(_)
            | ValueResolution::ArrayLengthGeneric(_)
            | ValueResolution::SelfValue
            | ValueResolution::Function(_) => None,
        }
    }

    fn invalid_struct_pattern_item_path_message(
        &self,
        item_id: ItemId,
        path: &ql_ast::Path,
    ) -> Option<String> {
        let path_text = path.segments.join(".");
        match &self.module.item(item_id).kind {
            ItemKind::Struct(_) if path.segments.len() == 1 => None,
            ItemKind::Struct(_) => None,
            ItemKind::Enum(_) if path.segments.len() == 2 => {
                match self.enum_variant_for_item_path(item_id, path) {
                    Ok(Some(variant)) => match &variant.fields {
                        VariantFields::Struct(_) => None,
                        VariantFields::Tuple(_) | VariantFields::Unit => Some(format!(
                            "struct pattern syntax is not supported for `{path_text}`"
                        )),
                    },
                    Err(message) => Some(message),
                    Ok(None) => None,
                }
            }
            ItemKind::Enum(_) if path.segments.len() == 1 => Some(format!(
                "struct pattern syntax is not supported for `{path_text}`"
            )),
            ItemKind::Enum(_) => None,
            ItemKind::Function(_)
            | ItemKind::Const(_)
            | ItemKind::Static(_)
            | ItemKind::Trait(_)
            | ItemKind::TypeAlias(_)
            | ItemKind::Impl(_)
            | ItemKind::Extend(_)
            | ItemKind::ExternBlock(_)
                if path.segments.len() == 1 =>
            {
                Some(format!(
                    "struct pattern syntax is not supported for `{path_text}`"
                ))
            }
            ItemKind::Function(_)
            | ItemKind::Const(_)
            | ItemKind::Static(_)
            | ItemKind::Trait(_)
            | ItemKind::TypeAlias(_)
            | ItemKind::Impl(_)
            | ItemKind::Extend(_)
            | ItemKind::ExternBlock(_) => None,
        }
    }

    fn check_literal_pattern(
        &mut self,
        pattern_id: PatternId,
        expected: &Ty,
        actual: &Ty,
        context: &str,
    ) {
        if self.value_compatible(expected, actual) {
            return;
        }

        self.diagnostics.push(
            Diagnostic::error(format!(
                "{context} has type mismatch: expected `{expected}`, found `{actual}`"
            ))
            .with_label(
                Label::new(self.module.pattern(pattern_id).span).with_message("pattern here"),
            ),
        );
    }

    fn pattern_root_ty(&self, pattern_id: PatternId, expected: Option<&Ty>) -> Option<Ty> {
        let pattern = self.module.pattern(pattern_id);
        let path = match &pattern.kind {
            PatternKind::Path(path)
            | PatternKind::TupleStruct { path, .. }
            | PatternKind::Struct { path, .. } => path,
            _ => return None,
        };

        let item_id = self
            .resolution
            .pattern_resolution(pattern_id)
            .and_then(|resolution| self.item_id_for_value_resolution(resolution))?;

        match &self.module.item(item_id).kind {
            ItemKind::Const(_) if path.segments.len() == 1 => {
                self.const_item_path_pattern_ty(item_id)
            }
            ItemKind::Struct(_) if path.segments.len() == 1 => {
                Some(self.item_root_ty(item_id, expected))
            }
            ItemKind::Enum(_) if path.segments.len() == 2 => {
                Some(self.item_root_ty(item_id, expected))
            }
            _ => None,
        }
    }

    fn tuple_struct_pattern_items(&self, pattern_id: PatternId, expected: &Ty) -> Option<Vec<Ty>> {
        let pattern = self.module.pattern(pattern_id);
        let PatternKind::TupleStruct { path, .. } = &pattern.kind else {
            return None;
        };

        let item_id = self
            .resolution
            .pattern_resolution(pattern_id)
            .and_then(|resolution| self.item_id_for_value_resolution(resolution))?;

        match &self.module.item(item_id).kind {
            ItemKind::Enum(enum_decl) if path.segments.len() == 2 => {
                let root_args = self.expected_item_args(item_id, Some(expected));
                let substitutions = generic_type_substitutions(&enum_decl.generics, &root_args)?;
                match self.enum_variant_for_item_path(item_id, path).ok()? {
                    Some(variant) => match &variant.fields {
                        VariantFields::Tuple(types) => Some(
                            types
                                .iter()
                                .map(|&type_id| {
                                    substitute_generic_ty(
                                        lower_type(self.module, self.resolution, type_id),
                                        &substitutions,
                                    )
                                })
                                .collect(),
                        ),
                        _ => None,
                    },
                    None => None,
                }
            }
            _ => None,
        }
    }

    fn struct_pattern_fields(
        &self,
        pattern_id: PatternId,
        expected: &Ty,
    ) -> Option<Vec<FieldInfo>> {
        let pattern = self.module.pattern(pattern_id);
        let PatternKind::Struct { path, .. } = &pattern.kind else {
            return None;
        };

        let item_id = self
            .resolution
            .pattern_resolution(pattern_id)
            .and_then(|resolution| self.item_id_for_value_resolution(resolution))?;

        let root_args = self.expected_item_args(item_id, Some(expected));
        self.field_infos_for_item_path(item_id, path, &root_args)
    }

    fn field_infos_for_item_path(
        &self,
        item_id: ItemId,
        path: &ql_ast::Path,
        args: &[Ty],
    ) -> Option<Vec<FieldInfo>> {
        match &self.module.item(item_id).kind {
            ItemKind::Struct(struct_decl) if path.segments.len() == 1 => {
                let substitutions = generic_type_substitutions(&struct_decl.generics, args)?;
                Some(
                    struct_decl
                        .fields
                        .iter()
                        .map(|field| FieldInfo {
                            name: field.name.clone(),
                            ty: substitute_generic_ty(
                                lower_type(self.module, self.resolution, field.ty),
                                &substitutions,
                            ),
                            has_default: field.default.is_some(),
                            is_pub: field.is_pub,
                            is_foreign: struct_decl.is_extern,
                        })
                        .collect(),
                )
            }
            ItemKind::Enum(enum_decl) if path.segments.len() == 2 => {
                let substitutions = generic_type_substitutions(&enum_decl.generics, args)?;
                match self.enum_variant_for_item_path(item_id, path).ok()? {
                    Some(variant) => match &variant.fields {
                        VariantFields::Struct(fields) => Some(
                            fields
                                .iter()
                                .map(|field| FieldInfo {
                                    name: field.name.clone(),
                                    ty: substitute_generic_ty(
                                        lower_type(self.module, self.resolution, field.ty),
                                        &substitutions,
                                    ),
                                    has_default: field.default.is_some(),
                                    is_pub: field.is_pub,
                                    is_foreign: enum_decl.is_extern,
                                })
                                .collect(),
                        ),
                        _ => None,
                    },
                    None => None,
                }
            }
            _ => None,
        }
    }

    fn unify_branch_types(&mut self, expr_id: ExprId, left: Ty, right: Ty, context: &str) -> Ty {
        if self.value_compatible(&left, &right) {
            if left.is_unknown() { right } else { left }
        } else {
            self.diagnostics.push(
                Diagnostic::error(format!(
                    "{context} must produce a consistent type, found `{left}` and `{right}`"
                ))
                .with_label(
                    Label::new(self.module.expr(expr_id).span).with_message("expression here"),
                ),
            );
            Ty::Unknown
        }
    }

    fn unify_flowing_branch_types(
        &mut self,
        expr_id: ExprId,
        left: Ty,
        left_flow: ControlFlowSummary,
        right: Ty,
        right_flow: ControlFlowSummary,
        context: &str,
    ) -> Ty {
        match (left_flow.falls_through, right_flow.falls_through) {
            (true, true) => self.unify_branch_types(expr_id, left, right, context),
            (true, false) => left,
            (false, true) => right,
            // No branch hands a value back, so the whole expression never produces one: it is a
            // bottom value, not a `Void` value. `Never` is compatible with every expected type,
            // which is what lets `let value: Int = if flag { return 1 } else { return 2 }`
            // type check even though the binding is never reached.
            (false, false) => never_ty(),
        }
    }

    fn report_type_mismatch(&mut self, expr_id: ExprId, expected: &Ty, actual: &Ty, context: &str) {
        if self.value_compatible(expected, actual) {
            return;
        }

        self.diagnostics.push(
            Diagnostic::error(format!(
                "{context} has type mismatch: expected `{expected}`, found `{actual}`"
            ))
            .with_label(Label::new(self.module.expr(expr_id).span).with_message("expression here")),
        );
    }

    /// Report a call-argument mismatch, additionally accepting `()` for `Void`
    /// and `Void` for `()` when the argument fills an enum variant payload.
    ///
    /// Both spellings are the same value — neither carries anything — but they
    /// are different slots: `()` is a size-0 tuple, `Void` has no layout at
    /// all. Only a payload field is lowered as a zero-sized value, so only a
    /// payload argument gets the equivalence; a `Void` parameter or a `Void`
    /// local keeps its own diagnostic.
    fn report_type_mismatch_or_valueless(
        &mut self,
        expr_id: ExprId,
        expected: &Ty,
        actual: &Ty,
        context: &str,
        payload_argument: bool,
    ) {
        if payload_argument && same_valueless_value(expected, actual) {
            return;
        }
        self.report_type_mismatch(expr_id, expected, actual, context);
    }

    /// Re-type a function body whose paths all leave before its tail with the declared return type.
    ///
    /// The tail of such a body has no value on any path, so on its own it types as the bottom
    /// type. That is right for type checking, but an `if`/`match` whose branches all leave is
    /// still lowered into a temporary the way a live value would be, and a bottom type leaves
    /// that temporary without a type. The body satisfies the declared type either way (`Never` is
    /// compatible with everything), so this only decides what the tail expression reports.
    fn retype_diverging_body_tail(&mut self, body: BlockId, expected: &Ty) {
        let Some(tail) = self.module.block(body).tail else {
            return;
        };
        if !matches!(
            self.module.expr(tail).kind,
            ExprKind::If { .. } | ExprKind::Match { .. }
        ) {
            return;
        }
        if self.expr_types.get(&tail).is_some_and(Ty::is_never) {
            self.expr_types.insert(tail, expected.clone());
        }
    }

    fn report_type_mismatch_expr(
        &mut self,
        expr_id: Option<ExprId>,
        expected: &Ty,
        actual: &Ty,
        context: &str,
    ) {
        let Some(expr_id) = expr_id else {
            return;
        };
        self.report_type_mismatch(expr_id, expected, actual, context);
    }

    fn report_type_mismatch_block(
        &mut self,
        block_id: BlockId,
        expected: &Ty,
        actual: &Ty,
        context: &str,
    ) {
        if self.value_compatible(expected, actual) {
            return;
        }

        self.diagnostics.push(
            Diagnostic::error(format!(
                "{context} has type mismatch: expected `{expected}`, found `{actual}`"
            ))
            .with_label(Label::new(self.module.block(block_id).span).with_message("block here")),
        );
    }

    fn report_type_mismatch_stmt(
        &mut self,
        stmt_id: ql_hir::StmtId,
        expected: &Ty,
        actual: &Ty,
        context: &str,
    ) {
        if self.value_compatible(expected, actual) {
            return;
        }

        self.diagnostics.push(
            Diagnostic::error(format!(
                "{context} has type mismatch: expected `{expected}`, found `{actual}`"
            ))
            .with_label(Label::new(self.module.stmt(stmt_id).span).with_message("statement here")),
        );
    }
}

#[derive(Clone)]
struct FieldInfo {
    name: String,
    ty: Ty,
    has_default: bool,
    is_pub: bool,
    /// The declaring struct is a declaration copied out of another package's
    /// interface, so its non-`pub` fields are not reachable here.
    is_foreign: bool,
}

enum SelectedMember {
    Field { target: FieldTarget, ty: Ty },
    Method(MethodTarget),
    AmbiguousMethod,
    Missing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MethodSource {
    Impl,
    Extend,
}

enum MethodSelection {
    None,
    Unique(MethodTarget),
    Ambiguous,
}

/// `.qi` 方法表为跨包操作符协议返回的候选，先复制成 owned 值再写诊断，
/// 这样 `resolve_member` 的借用不会和 `&mut self` 的诊断写入冲突。
enum ImportedProtocolSelection {
    Missing,
    Unique(ImportedMethod),
    Private(Vec<ImportedMethod>),
    Ambiguous(Vec<ImportedMethod>),
}

enum SelectedAssociatedFunction {
    Unique(MethodTarget),
    Ambiguous,
    Missing,
}

/// Whether `function` is declared with a receiver, that is, whether it is a
/// method reached through a value rather than an associated function.
fn takes_receiver(function: &Function) -> bool {
    matches!(function.params.first(), Some(Param::Receiver(_)))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AssignmentTargetPolicy {
    EnforceValueType,
    SkipValueType,
}

/// 方法调用接收者钉住的 `impl`/`extend` 块泛型替换。
///
/// 类型参数和长度参数分开保存：类型参数替换类型本身，长度参数把数组长度
/// 从泛型名落成具体数字（`extend [T; N]` 的 `N` 只能从接收者得到）。
#[derive(Default)]
struct ImplBindings {
    types: BTreeMap<String, Ty>,
    lengths: BTreeMap<String, usize>,
}

/// 一个函数/方法在调用点看到的形状：泛型声明、普通参数（接收者已滤掉）、返回类型。
///
/// 也对 `operator_protocol` 可见（`pub(crate)`）：操作符协议方法就是普通方法，
/// 签名校验必须读同一份结构，不能在协议模块里再拼一份「参数类型」的平行表示。
pub(crate) struct Signature {
    is_async: bool,
    /// Declared type parameter names, still unsubstituted in `params` and `ret`.
    ///
    /// 这是 `function.generics` 的完整名字列表：长度参数也列在这里，只是它们
    /// 绑定的是长度，调用点记录时要跳过，改由 `length_generics` 走长度通道。
    pub(crate) generics: Vec<String>,
    /// 声明为数组长度参数的泛型名（`[T; N]` 里的 `N`），按声明顺序。
    pub(crate) length_generics: Vec<String>,
    pub(crate) params: Vec<SignatureParam>,
    pub(crate) ret: Ty,
}

impl Signature {
    fn from_function(module: &Module, resolution: &ResolutionMap, function: &Function) -> Self {
        Self {
            is_async: function.is_async,
            generics: function
                .generics
                .iter()
                .map(|generic| generic.name.clone())
                .collect(),
            length_generics: function_array_length_generics(module, resolution, function),
            params: function
                .params
                .iter()
                .filter_map(|param| match param {
                    Param::Regular(param) => Some(SignatureParam {
                        name: Some(param.name.clone()),
                        ty: lower_type(module, resolution, param.ty),
                        has_default: param.default.is_some(),
                        is_borrow: param.is_borrow,
                    }),
                    Param::Receiver(_) => None,
                })
                .collect(),
            ret: function
                .return_type
                .map(|type_id| lower_type(module, resolution, type_id))
                .unwrap_or_else(void_ty),
        }
    }
}

pub(crate) struct SignatureParam {
    name: Option<String>,
    pub(crate) ty: Ty,
    pub(crate) has_default: bool,
    /// The parameter is declared `x: &T`: its `ty` is a `*const T` pointer, but
    /// the call site passes the borrow `&value` instead of a pointer value, and
    /// it must be checked accordingly (see [`Checker::check_borrow_argument`]).
    is_borrow: bool,
}

/// Where a function declaration can be called from, which decides whether its
/// parameters may carry default values.
#[derive(Clone, Copy)]
enum DefaultParameterSite {
    Function,
    InherentMethod,
    ExtendMethod,
    TraitMethod,
    TraitImplMethod,
    ExternFunction,
}

impl DefaultParameterSite {
    fn allows_default_parameters(self) -> bool {
        matches!(
            self,
            Self::Function | Self::InherentMethod | Self::ExtendMethod
        )
    }

    fn description(self) -> &'static str {
        match self {
            Self::Function | Self::InherentMethod | Self::ExtendMethod => "functions",
            Self::TraitMethod => "trait declarations",
            Self::TraitImplMethod => "trait implementation methods",
            Self::ExternFunction => "extern function declarations",
        }
    }
}

fn array_length_generic_name(len: &ql_hir::ArrayLen) -> Option<&str> {
    match len {
        ql_hir::ArrayLen::Generic(name) => Some(name.as_str()),
        ql_hir::ArrayLen::Known(_) => None,
    }
}

fn render_argument_list(argument_types: &[(ExprId, Ty)]) -> String {
    let joined = argument_types
        .iter()
        .map(|(_, ty)| ty.to_string())
        .collect::<Vec<_>>()
        .join(", ");
    format!("({joined})")
}

/// Render one overload candidate as `name(Param, Param)` / `name[N]([Param; N])`.
fn overload_signature_text(name: &str, function: &Function, signature: &Signature) -> String {
    let params = signature
        .params
        .iter()
        .map(|param| param.ty.to_string())
        .collect::<Vec<_>>()
        .join(", ");
    let generics = function
        .generics
        .iter()
        .map(|generic| generic.name.clone())
        .collect::<Vec<_>>()
        .join(", ");
    let prefix = if generics.is_empty() {
        name.to_owned()
    } else {
        format!("{name}[{generics}]")
    };
    format!("{prefix}({params})")
}

fn render_candidate_list(candidates: &[String]) -> String {
    match candidates {
        [] => "none".to_owned(),
        [only] => format!("`{only}`"),
        [first, second] => format!("`{first}` and `{second}`"),
        _ => {
            let mut text = String::new();
            for (index, candidate) in candidates.iter().enumerate() {
                if index > 0 {
                    text.push_str(if index == candidates.len() - 1 {
                        ", and "
                    } else {
                        ", "
                    });
                }
                text.push_str(&format!("`{candidate}`"));
            }
            text
        }
    }
}

fn function_scope(function: &Function, resolution: &ResolutionMap) -> Option<ql_resolve::ScopeId> {
    function
        .params
        .iter()
        .find_map(|param| match param {
            Param::Regular(param) => resolution.type_scope(param.ty),
            Param::Receiver(_) => None,
        })
        .or_else(|| {
            function
                .return_type
                .and_then(|type_id| resolution.type_scope(type_id))
        })
}

/// Raw pointer casts keep the address and reinterpret the pointee: `*mut T as
/// *mut U` retypes, and `*mut T as Int` exposes the address as an integer.
/// The reverse direction stays unsupported, because a fabricated address is not
/// a value the language can vouch for.
fn cast_is_pointer_cast(source: &Ty, target: &Ty) -> bool {
    match (source, target) {
        (Ty::Pointer { .. }, Ty::Pointer { .. }) => true,
        (Ty::Pointer { .. }, Ty::Builtin(builtin)) => integer_bit_width(*builtin).is_some(),
        _ => false,
    }
}

fn op_text(op: BinaryOp) -> &'static str {
    match op {
        BinaryOp::Assign => "=",
        BinaryOp::OrOr => "||",
        BinaryOp::AndAnd => "&&",
        BinaryOp::BitOr => "|",
        BinaryOp::BitXor => "^",
        BinaryOp::BitAnd => "&",
        BinaryOp::Shl => "<<",
        BinaryOp::Shr => ">>",
        BinaryOp::Add => "+",
        BinaryOp::Sub => "-",
        BinaryOp::Mul => "*",
        BinaryOp::Div => "/",
        BinaryOp::Rem => "%",
        BinaryOp::EqEq => "==",
        BinaryOp::BangEq => "!=",
        BinaryOp::Gt => ">",
        BinaryOp::GtEq => ">=",
        BinaryOp::Lt => "<",
        BinaryOp::LtEq => "<=",
    }
}

/// Report constant and static items whose initializer refers back to itself, directly
/// or through other globals. Code generation evaluates such initializers
/// recursively, so a cycle must be diagnosed before any backend runs.
pub(crate) fn cyclic_global_diagnostics(
    module: &Module,
    resolution: &ResolutionMap,
) -> Vec<Diagnostic> {
    let globals = module
        .items
        .iter()
        .copied()
        .filter(|&item_id| is_global_item(module, item_id))
        .collect::<Vec<_>>();
    let mut references: HashMap<ItemId, Vec<ItemId>> = HashMap::new();
    for &item_id in &globals {
        let (ItemKind::Const(global) | ItemKind::Static(global)) = &module.item(item_id).kind
        else {
            continue;
        };
        let mut collected = Vec::new();
        collect_global_references(module, resolution, global.value, &mut collected);
        references.insert(item_id, collected);
    }

    let mut diagnostics = Vec::new();
    for &item_id in &globals {
        if !global_reaches_itself(item_id, &references) {
            continue;
        }
        let (ItemKind::Const(global) | ItemKind::Static(global)) = &module.item(item_id).kind
        else {
            continue;
        };
        let kind = match &module.item(item_id).kind {
            ItemKind::Const(_) => "constant",
            _ => "static",
        };
        diagnostics.push(
            Diagnostic::error(format!(
                "cyclic {kind} definition `{}`: its initializer refers back to itself",
                global.name
            ))
            .with_label(
                Label::new(global.name_span).with_message("cyclic initializer defined here"),
            )
            .with_note("break the cycle by removing the reference back to this item"),
        );
    }
    diagnostics
}

fn is_global_item(module: &Module, item_id: ItemId) -> bool {
    matches!(
        &module.item(item_id).kind,
        ItemKind::Const(_) | ItemKind::Static(_)
    )
}

fn global_reaches_itself(item_id: ItemId, references: &HashMap<ItemId, Vec<ItemId>>) -> bool {
    let mut pending = Vec::new();
    let mut visited = HashSet::new();
    if let Some(edges) = references.get(&item_id) {
        pending.extend(edges.iter().copied());
    }
    while let Some(current) = pending.pop() {
        if current == item_id {
            return true;
        }
        if !visited.insert(current) {
            continue;
        }
        if let Some(edges) = references.get(&current) {
            pending.extend(edges.iter().copied());
        }
    }
    false
}

fn collect_global_references(
    module: &Module,
    resolution: &ResolutionMap,
    expr_id: ExprId,
    out: &mut Vec<ItemId>,
) {
    collect_global_references_in_expr(module, resolution, expr_id, out);
}

fn collect_global_references_in_expr(
    module: &Module,
    resolution: &ResolutionMap,
    expr_id: ExprId,
    out: &mut Vec<ItemId>,
) {
    let expr = module.expr(expr_id);
    match &expr.kind {
        ExprKind::Name(_) => {
            if let Some(ValueResolution::Item(item_id)) = resolution.expr_resolution(expr_id)
                && is_global_item(module, *item_id)
                && !out.contains(item_id)
            {
                out.push(*item_id);
            }
        }
        ExprKind::Integer(_)
        | ExprKind::String { .. }
        | ExprKind::Bool(_)
        | ExprKind::NoneLiteral => {}
        ExprKind::Tuple(items) | ExprKind::Array(items) => {
            for &item in items {
                collect_global_references_in_expr(module, resolution, item, out);
            }
        }
        ExprKind::RepeatArray { value, .. } => {
            collect_global_references_in_expr(module, resolution, *value, out);
        }
        ExprKind::Block(block_id) | ExprKind::Unsafe(block_id) => {
            collect_global_references_in_block(module, resolution, *block_id, out);
        }
        ExprKind::Go(call) => {
            collect_global_references_in_expr(module, resolution, *call, out);
        }
        ExprKind::Scope(block_id) => {
            collect_global_references_in_block(module, resolution, *block_id, out);
        }
        ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => {
            collect_global_references_in_expr(module, resolution, *condition, out);
            collect_global_references_in_block(module, resolution, *then_branch, out);
            if let Some(else_branch) = else_branch {
                collect_global_references_in_expr(module, resolution, *else_branch, out);
            }
        }
        ExprKind::Match { value, arms } => {
            collect_global_references_in_expr(module, resolution, *value, out);
            for arm in arms {
                if let Some(guard) = arm.guard {
                    collect_global_references_in_expr(module, resolution, guard, out);
                }
                collect_global_references_in_expr(module, resolution, arm.body, out);
            }
        }
        ExprKind::Closure { body, .. } => {
            collect_global_references_in_expr(module, resolution, *body, out);
        }
        ExprKind::Call { callee, args } => {
            collect_global_references_in_expr(module, resolution, *callee, out);
            for arg in args {
                let value = match arg {
                    CallArg::Positional(expr_id) => *expr_id,
                    CallArg::Named { value, .. } => *value,
                };
                collect_global_references_in_expr(module, resolution, value, out);
            }
        }
        ExprKind::Member { object, .. } => {
            collect_global_references_in_expr(module, resolution, *object, out);
        }
        ExprKind::Bracket { target, items } => {
            collect_global_references_in_expr(module, resolution, *target, out);
            for &item in items {
                collect_global_references_in_expr(module, resolution, item, out);
            }
        }
        ExprKind::StructLiteral { fields, .. } => {
            for field in fields {
                collect_global_references_in_expr(module, resolution, field.value, out);
            }
        }
        ExprKind::Binary { left, right, .. } => {
            collect_global_references_in_expr(module, resolution, *left, out);
            collect_global_references_in_expr(module, resolution, *right, out);
        }
        ExprKind::Unary { expr, .. } | ExprKind::Question(expr) | ExprKind::Cast { expr, .. } => {
            collect_global_references_in_expr(module, resolution, *expr, out);
        }
        // `sizeof(T)` names a type, and a type reference is not a value
        // reference to a `const`/`static`, so there is nothing to collect.
        ExprKind::SizeOf { .. } => {}
    }
}

fn collect_global_references_in_block(
    module: &Module,
    resolution: &ResolutionMap,
    block_id: BlockId,
    out: &mut Vec<ItemId>,
) {
    let block = module.block(block_id);
    for &stmt_id in &block.statements {
        let stmt = module.stmt(stmt_id);
        match &stmt.kind {
            StmtKind::Let { value, .. } => {
                collect_global_references_in_expr(module, resolution, *value, out);
            }
            StmtKind::Return(Some(expr_id)) | StmtKind::Defer(expr_id) => {
                collect_global_references_in_expr(module, resolution, *expr_id, out);
            }
            StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => {}
            StmtKind::While { condition, body } => {
                collect_global_references_in_expr(module, resolution, *condition, out);
                collect_global_references_in_block(module, resolution, *body, out);
            }
            StmtKind::Loop { body } => {
                collect_global_references_in_block(module, resolution, *body, out);
            }
            StmtKind::For { iterable, body, .. } => {
                collect_global_references_in_expr(module, resolution, *iterable, out);
                collect_global_references_in_block(module, resolution, *body, out);
            }
            StmtKind::Expr { expr, .. } => {
                collect_global_references_in_expr(module, resolution, *expr, out);
            }
        }
    }
    if let Some(tail) = block.tail {
        collect_global_references_in_expr(module, resolution, tail, out);
    }
}
