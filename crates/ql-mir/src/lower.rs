use std::collections::{HashMap, HashSet};

use ql_ast::{BinaryOp, Path, ReceiverKind, UnaryOp};
use ql_hir::{
    self as hir, BlockId, CallArg, ExprId, ExprKind, Function, ItemId, ItemKind, Param, PatternId,
    PatternKind, StmtId, StmtKind,
};
use ql_resolve::{BuiltinType, ImportBinding, ResolutionMap, ValueResolution};
use ql_typeck::{
    MemberTarget, MethodTarget, StaticPath, Ty, TypeckResult, analyze_module as analyze_types,
};

use crate::{
    AggregateField, BasicBlock, BasicBlockId, BodyOwner, CallArgument, CaptureBinding,
    CleanupAction, CleanupId, CleanupKind, ClosureCapture, ClosureDecl, Constant, LocalDecl,
    LocalId, LocalKind, LocalOrigin, MatchArmTarget, MirBody, MirModule, MirScope, Operand,
    PartialDrop, Place, ProjectionElem, Rvalue, ScopeId, ScopeKind, Statement, StatementId,
    StatementKind, StaticGlobalInit, Terminator, TerminatorKind,
};

/// 一次调用被拆开的成分：callee、实参、以及调用点钉死的泛型/长度实参。
///
/// 普通调用（`Rvalue::Call`）与 `go` 的两种形态（句柄式 `Rvalue::TaskSpawn`、
/// 语句式 `StatementKind::TaskSpawnScope`）共用这套成分降低，保证实参求值顺序、
/// 重载选择与移动清理在三处完全一致。
struct LoweredCall {
    current: BasicBlockId,
    callee: Operand,
    args: Vec<CallArgument>,
    type_arguments: Vec<ql_typeck::Ty>,
    length_arguments: Vec<ql_typeck::TyArrayLen>,
}

/// A `for` loop that takes ownership of the iterable it walks.
struct ForLoopConsume {
    iterable: Place,
    iterable_ty: Ty,
    element_ty: Ty,
}

/// `Task[T]` 上 S1 支持的内建方法（T-02..T-05）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TaskHandleMethod {
    Join,
    TryJoin,
    Cancel,
    Detach,
    CheckCancelled,
}

/// 一次任务句柄内建方法调用的调用点信息。
///
/// 参数打包成结构体，避免 `lower_task_handle_method` 的形参个数超过 clippy
/// 阈值；`result_ty` 是句柄里 `Task[T]` 的 `T`。
struct TaskHandleCall<'a> {
    expr_id: ExprId,
    method: TaskHandleMethod,
    object: ExprId,
    result_ty: &'a ql_typeck::Ty,
    discard: bool,
}

/// `Void` 与 `()` 都表示「没有值」；任务 join 的结果是它们时不需要结果落点。
fn result_ty_is_unit(ty: &ql_typeck::Ty) -> bool {
    matches!(ty, ql_typeck::Ty::Builtin(BuiltinType::Void))
        || matches!(ty, ql_typeck::Ty::Tuple(items) if items.is_empty())
}

/// Render a leaf path for a drop-flag local's name, e.g. `.first` or `[2].tag`.
fn render_static_path(path: &[StaticPath]) -> String {
    let mut text = String::new();
    for segment in path {
        match segment {
            StaticPath::Field(name) => {
                text.push('.');
                text.push_str(name);
            }
            StaticPath::ConstIndex(index) => {
                text.push('[');
                text.push_str(&index.to_string());
                text.push(']');
            }
        }
    }
    text
}

pub fn lower_module(hir: &hir::Module, resolution: &ResolutionMap) -> MirModule {
    let typeck = analyze_types(hir, resolution);
    lower_module_with_typeck(hir, resolution, &typeck)
}

pub fn lower_module_with_typeck(
    hir: &hir::Module,
    resolution: &ResolutionMap,
    typeck: &TypeckResult,
) -> MirModule {
    let mut mir = MirModule::default();
    let static_globals = collect_static_globals(hir, resolution);

    for &item_id in &hir.items {
        match &hir.item(item_id).kind {
            ItemKind::Function(function) => {
                lower_function_body(
                    &mut mir,
                    hir,
                    resolution,
                    typeck,
                    &static_globals,
                    BodyOwner::Item(item_id),
                    function,
                );
            }
            ItemKind::Trait(trait_item) => {
                for (index, method) in trait_item.methods.iter().enumerate() {
                    lower_function_body(
                        &mut mir,
                        hir,
                        resolution,
                        typeck,
                        &static_globals,
                        BodyOwner::TraitMethod {
                            item: item_id,
                            index,
                        },
                        method,
                    );
                }
            }
            ItemKind::Impl(impl_item) => {
                for (index, method) in impl_item.methods.iter().enumerate() {
                    lower_function_body(
                        &mut mir,
                        hir,
                        resolution,
                        typeck,
                        &static_globals,
                        BodyOwner::ImplMethod {
                            item: item_id,
                            index,
                        },
                        method,
                    );
                }
            }
            ItemKind::Extend(extend_item) => {
                for (index, method) in extend_item.methods.iter().enumerate() {
                    lower_function_body(
                        &mut mir,
                        hir,
                        resolution,
                        typeck,
                        &static_globals,
                        BodyOwner::ExtendMethod {
                            item: item_id,
                            index,
                        },
                        method,
                    );
                }
            }
            _ => {}
        }
    }

    for &item_id in &hir.items {
        let ItemKind::Static(global) = &hir.item(item_id).kind else {
            continue;
        };
        let Some(init) = static_globals.get(&item_id).cloned() else {
            continue;
        };
        mir.push_static_global(crate::StaticGlobal {
            item: item_id,
            name: global.name.clone(),
            ty: ql_typeck::lower_type(hir, resolution, global.ty),
            init,
        });
    }

    mir
}

/// The initializer of every `static` that owns storage, in declaration order.
///
/// A `static` owns storage when its declared type is a scalar and its
/// initializer folds to a literal. Its value then lives in one module global
/// that the loader initializes before `main` runs, so an assignment to it is
/// observable. Everything else keeps the old behaviour: a reference is
/// re-materialized from its initializer where it is used, and the type checker
/// keeps rejecting assignment to it.
fn collect_static_globals(
    module: &hir::Module,
    resolution: &ResolutionMap,
) -> HashMap<ItemId, StaticGlobalInit> {
    let mut globals = HashMap::new();
    for &item_id in &module.items {
        let ItemKind::Static(global) = &module.item(item_id).kind else {
            continue;
        };
        let ty = ql_typeck::lower_type(module, resolution, global.ty);
        let Some(init) = static_global_init(module, resolution, &ty, global.value) else {
            continue;
        };
        globals.insert(item_id, init);
    }
    globals
}

/// Fold the initializer of a scalar `static` to the literal its global stores.
///
/// `None` means "this static keeps the folding behaviour", either because its
/// declared type is not a scalar or because its initializer is not a
/// compile-time constant.
fn static_global_init(
    module: &hir::Module,
    resolution: &ResolutionMap,
    ty: &ql_typeck::Ty,
    value: ExprId,
) -> Option<StaticGlobalInit> {
    let immutable_local_values = HashMap::new();
    match ty {
        ql_typeck::Ty::Builtin(BuiltinType::Bool) => {
            let mut visited = HashSet::new();
            fold_bool_constant_expr(
                module,
                resolution,
                &immutable_local_values,
                value,
                &mut visited,
            )
            .map(StaticGlobalInit::Bool)
        }
        ql_typeck::Ty::Builtin(builtin) if is_integer_scalar(*builtin) => {
            let mut visited = HashSet::new();
            fold_int_constant_expr(
                module,
                resolution,
                &immutable_local_values,
                value,
                &mut visited,
            )
            .map(|value| StaticGlobalInit::Integer(value.to_string()))
        }
        ql_typeck::Ty::Pointer { .. } => matches!(module.expr(value).kind, ExprKind::NoneLiteral)
            .then_some(StaticGlobalInit::Null),
        _ => None,
    }
}

/// Whether `builtin` is one of the integer scalar types.
///
/// The scalar-storage subset of `static` is exactly the set the type checker
/// accepts an assignment to, so the two agree on the same list.
pub(crate) fn is_integer_scalar(builtin: BuiltinType) -> bool {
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

pub struct NonCapturingClosureBody {
    pub owner: BodyOwner,
    pub name: String,
    pub span: ql_span::Span,
    pub params: Vec<hir::LocalId>,
    pub body_expr: ExprId,
}

pub fn lower_standalone_non_capturing_closure_body(
    hir: &hir::Module,
    resolution: &ResolutionMap,
    typeck: &TypeckResult,
    closure: NonCapturingClosureBody,
) -> MirBody {
    let static_globals = collect_static_globals(hir, resolution);
    BodyBuilder::new_closure(
        hir,
        resolution,
        typeck,
        &static_globals,
        ClosureBodySpec {
            owner: closure.owner,
            name: closure.name,
            span: closure.span,
            capture_bindings: Vec::new(),
            params: closure.params,
            body_expr: closure.body_expr,
        },
    )
    .lower()
}

struct ClosureBodySpec {
    owner: BodyOwner,
    name: String,
    span: ql_span::Span,
    capture_bindings: Vec<CaptureBinding>,
    params: Vec<hir::LocalId>,
    body_expr: ExprId,
}

fn lower_function_body(
    mir: &mut MirModule,
    hir: &hir::Module,
    resolution: &ResolutionMap,
    typeck: &TypeckResult,
    static_globals: &HashMap<ItemId, StaticGlobalInit>,
    owner: BodyOwner,
    function: &Function,
) {
    // 唯一的「必须有体」检查放在这里：调用点不必各自重复 `body.is_some()`，
    // 而 builder 内部又拿不到无体函数。
    let Some(function_body) = function.body else {
        return;
    };
    let body = BodyBuilder::new(
        hir,
        resolution,
        typeck,
        static_globals,
        owner,
        function,
        function_body,
    )
    .lower();
    mir.alloc_body(owner, body);
}

fn fold_int_constant_expr(
    module: &hir::Module,
    resolution: &ResolutionMap,
    immutable_local_values: &HashMap<hir::LocalId, ExprId>,
    expr_id: ExprId,
    visited: &mut HashSet<ItemId>,
) -> Option<i64> {
    match &module.expr(expr_id).kind {
        ExprKind::Integer(value) => ql_ast::parse_i64_literal(value),
        ExprKind::Unary {
            op: UnaryOp::Neg,
            expr,
        } => fold_int_constant_expr(module, resolution, immutable_local_values, *expr, visited)
            .map(|value| value.wrapping_neg()),
        ExprKind::Unary {
            op: UnaryOp::BitNot,
            expr,
        } => fold_int_constant_expr(module, resolution, immutable_local_values, *expr, visited)
            .map(|value| !value),
        ExprKind::Binary { left, op, right } => {
            let left =
                fold_int_constant_expr(module, resolution, immutable_local_values, *left, visited)?;
            let right = fold_int_constant_expr(
                module,
                resolution,
                immutable_local_values,
                *right,
                visited,
            )?;
            match op {
                // Integer arithmetic on signed values wraps in two's complement, so
                // constant folding uses the same wrapping semantics as the runtime path.
                BinaryOp::Add => Some(left.wrapping_add(right)),
                BinaryOp::Sub => Some(left.wrapping_sub(right)),
                BinaryOp::Mul => Some(left.wrapping_mul(right)),
                // Division and remainder trap at runtime for a zero divisor and for
                // `INT64_MIN / -1`; folding keeps those unfolded so the runtime path
                // (and its checks) stays the only behaviour.
                BinaryOp::Div => left.checked_div(right),
                BinaryOp::Rem => left.checked_rem(right),
                BinaryOp::BitAnd => Some(left & right),
                BinaryOp::BitOr => Some(left | right),
                BinaryOp::BitXor => Some(left ^ right),
                BinaryOp::Shl => constant_shift_amount(right).map(|shift| left.wrapping_shl(shift)),
                BinaryOp::Shr => constant_shift_amount(right).map(|shift| left.wrapping_shr(shift)),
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
            let source = fold_constant_source_expr(
                module,
                resolution,
                immutable_local_values,
                expr_id,
                visited,
            )?;
            if source == expr_id {
                None
            } else {
                fold_int_constant_expr(module, resolution, immutable_local_values, source, visited)
            }
        }
        ExprKind::Cast { expr, .. } => {
            fold_int_constant_expr(module, resolution, immutable_local_values, *expr, visited)
        }
        _ => None,
    }
}

/// Shift amounts outside `0..64` are rejected during type checking, so folding
/// declines them instead of inventing a wrapped amount.
fn constant_shift_amount(amount: i64) -> Option<u32> {
    if (0..64).contains(&amount) {
        Some(amount as u32)
    } else {
        None
    }
}

fn fold_bool_constant_expr(
    module: &hir::Module,
    resolution: &ResolutionMap,
    immutable_local_values: &HashMap<hir::LocalId, ExprId>,
    expr_id: ExprId,
    visited: &mut HashSet<ItemId>,
) -> Option<bool> {
    match &module.expr(expr_id).kind {
        ExprKind::Bool(value) => Some(*value),
        ExprKind::Unary {
            op: UnaryOp::Not,
            expr,
        } => fold_bool_constant_expr(module, resolution, immutable_local_values, *expr, visited)
            .map(|value| !value),
        ExprKind::Binary { left, op, right } => {
            if let (Some(left), Some(right)) = (
                fold_bool_constant_expr(module, resolution, immutable_local_values, *left, visited),
                fold_bool_constant_expr(
                    module,
                    resolution,
                    immutable_local_values,
                    *right,
                    visited,
                ),
            ) {
                match op {
                    BinaryOp::OrOr => Some(left || right),
                    BinaryOp::AndAnd => Some(left && right),
                    BinaryOp::EqEq => Some(left == right),
                    BinaryOp::BangEq => Some(left != right),
                    _ => None,
                }
            } else {
                let left = fold_int_constant_expr(
                    module,
                    resolution,
                    immutable_local_values,
                    *left,
                    visited,
                )?;
                let right = fold_int_constant_expr(
                    module,
                    resolution,
                    immutable_local_values,
                    *right,
                    visited,
                )?;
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
            let source = fold_constant_source_expr(
                module,
                resolution,
                immutable_local_values,
                expr_id,
                visited,
            )?;
            if source == expr_id {
                None
            } else {
                fold_bool_constant_expr(module, resolution, immutable_local_values, source, visited)
            }
        }
        _ => None,
    }
}

fn fold_constant_source_expr(
    module: &hir::Module,
    resolution: &ResolutionMap,
    immutable_local_values: &HashMap<hir::LocalId, ExprId>,
    expr_id: ExprId,
    visited: &mut HashSet<ItemId>,
) -> Option<ExprId> {
    match &module.expr(expr_id).kind {
        ExprKind::Bool(_)
        | ExprKind::Integer(_)
        | ExprKind::Unary {
            op: UnaryOp::Not, ..
        }
        | ExprKind::Unary {
            op: UnaryOp::Neg, ..
        }
        | ExprKind::Unary {
            op: UnaryOp::BitNot,
            ..
        }
        | ExprKind::Binary {
            op:
                BinaryOp::AndAnd
                | BinaryOp::OrOr
                | BinaryOp::BitOr
                | BinaryOp::BitXor
                | BinaryOp::BitAnd
                | BinaryOp::Shl
                | BinaryOp::Shr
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
        ExprKind::Name(_) => match resolution.expr_resolution(expr_id) {
            Some(ValueResolution::Local(local_id)) => immutable_local_values
                .get(local_id)
                .copied()
                .and_then(|value| {
                    fold_constant_source_expr(
                        module,
                        resolution,
                        immutable_local_values,
                        value,
                        visited,
                    )
                }),
            Some(value_resolution) => local_item_for_value_resolution(module, value_resolution)
                .and_then(|item_id| {
                    fold_constant_source_item(
                        module,
                        resolution,
                        immutable_local_values,
                        item_id,
                        visited,
                    )
                }),
            None => None,
        },
        ExprKind::Member { object, field, .. } => {
            let object = fold_constant_source_expr(
                module,
                resolution,
                immutable_local_values,
                *object,
                visited,
            )?;
            let ExprKind::StructLiteral { fields, .. } = &module.expr(object).kind else {
                return None;
            };
            let value = fields
                .iter()
                .find(|candidate| candidate.name == *field)?
                .value;
            fold_constant_source_expr(module, resolution, immutable_local_values, value, visited)
                .or(Some(value))
        }
        ExprKind::Bracket { target, items } if items.len() == 1 => {
            let index = fold_int_constant_expr(
                module,
                resolution,
                immutable_local_values,
                items[0],
                visited,
            )?;
            if index < 0 {
                return None;
            }
            let index = index as usize;
            let target = fold_constant_source_expr(
                module,
                resolution,
                immutable_local_values,
                *target,
                visited,
            )?;
            let value = match &module.expr(target).kind {
                ExprKind::Tuple(items) | ExprKind::Array(items) => items.get(index).copied(),
                ExprKind::RepeatArray { value, .. } => Some(*value),
                _ => None,
            }?;
            fold_constant_source_expr(module, resolution, immutable_local_values, value, visited)
                .or(Some(value))
        }
        ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => {
            if fold_bool_constant_expr(
                module,
                resolution,
                immutable_local_values,
                *condition,
                visited,
            )? {
                let tail = module.block(*then_branch).tail?;
                fold_constant_source_expr(module, resolution, immutable_local_values, tail, visited)
                    .or(Some(tail))
            } else {
                let other = (*else_branch)?;
                fold_constant_source_expr(
                    module,
                    resolution,
                    immutable_local_values,
                    other,
                    visited,
                )
                .or(Some(other))
            }
        }
        ExprKind::Match { value, arms } => {
            if let Some(scrutinee) =
                fold_bool_constant_expr(module, resolution, immutable_local_values, *value, visited)
            {
                for arm in arms {
                    let matches = match &module.pattern(arm.pattern).kind {
                        PatternKind::Bool(pattern) => *pattern == scrutinee,
                        PatternKind::Path(_) => {
                            let source = fold_path_pattern_source_expr(
                                module,
                                resolution,
                                immutable_local_values,
                                arm.pattern,
                            )?;
                            fold_bool_constant_expr(
                                module,
                                resolution,
                                immutable_local_values,
                                source,
                                visited,
                            )? == scrutinee
                        }
                        PatternKind::Binding(_) | PatternKind::Wildcard => true,
                        _ => return None,
                    };
                    if !matches {
                        continue;
                    }
                    let guard = arm
                        .guard
                        .map(|guard| {
                            fold_bool_constant_expr(
                                module,
                                resolution,
                                immutable_local_values,
                                guard,
                                visited,
                            )
                        })
                        .unwrap_or(Some(true))?;
                    if guard {
                        return fold_constant_source_expr(
                            module,
                            resolution,
                            immutable_local_values,
                            arm.body,
                            visited,
                        )
                        .or(Some(arm.body));
                    }
                }
                return None;
            }

            if let Some(scrutinee) =
                fold_int_constant_expr(module, resolution, immutable_local_values, *value, visited)
            {
                for arm in arms {
                    let matches = match &module.pattern(arm.pattern).kind {
                        PatternKind::Integer(pattern) => {
                            ql_ast::parse_i64_literal(pattern)? == scrutinee
                        }
                        PatternKind::Path(_) => {
                            let source = fold_path_pattern_source_expr(
                                module,
                                resolution,
                                immutable_local_values,
                                arm.pattern,
                            )?;
                            fold_int_constant_expr(
                                module,
                                resolution,
                                immutable_local_values,
                                source,
                                visited,
                            )? == scrutinee
                        }
                        PatternKind::Binding(_) | PatternKind::Wildcard => true,
                        _ => return None,
                    };
                    if !matches {
                        continue;
                    }
                    let guard = arm
                        .guard
                        .map(|guard| {
                            fold_bool_constant_expr(
                                module,
                                resolution,
                                immutable_local_values,
                                guard,
                                visited,
                            )
                        })
                        .unwrap_or(Some(true))?;
                    if guard {
                        return fold_constant_source_expr(
                            module,
                            resolution,
                            immutable_local_values,
                            arm.body,
                            visited,
                        )
                        .or(Some(arm.body));
                    }
                }
                return None;
            }

            for arm in arms {
                match &module.pattern(arm.pattern).kind {
                    PatternKind::Binding(_) | PatternKind::Wildcard => {
                        let guard = arm
                            .guard
                            .map(|guard| {
                                fold_bool_constant_expr(
                                    module,
                                    resolution,
                                    immutable_local_values,
                                    guard,
                                    visited,
                                )
                            })
                            .unwrap_or(Some(true))?;
                        if guard {
                            return fold_constant_source_expr(
                                module,
                                resolution,
                                immutable_local_values,
                                arm.body,
                                visited,
                            )
                            .or(Some(arm.body));
                        }
                    }
                    _ => return None,
                }
            }

            None
        }
        ExprKind::Block(block_id) | ExprKind::Unsafe(block_id) => {
            module.block(*block_id).tail.and_then(|tail| {
                fold_constant_source_expr(module, resolution, immutable_local_values, tail, visited)
            })
        }
        ExprKind::Question(inner) => {
            fold_constant_source_expr(module, resolution, immutable_local_values, *inner, visited)
        }
        _ => None,
    }
}

fn fold_constant_source_item(
    module: &hir::Module,
    resolution: &ResolutionMap,
    immutable_local_values: &HashMap<hir::LocalId, ExprId>,
    item_id: ItemId,
    visited: &mut HashSet<ItemId>,
) -> Option<ExprId> {
    if !visited.insert(item_id) {
        return None;
    }

    let result = match &module.item(item_id).kind {
        // A `static` owns storage and is a place at its *use* sites, but a
        // `const` initializer that mentions one still takes the compile-time
        // snapshot of its initializer: `const` is fixed at compile time, so
        // that is well defined, and it is what lets a `const` array length or
        // match pattern be derived from a static.
        ItemKind::Const(global) | ItemKind::Static(global) => fold_constant_source_expr(
            module,
            resolution,
            immutable_local_values,
            global.value,
            visited,
        ),
        _ => None,
    };

    visited.remove(&item_id);
    result
}

fn fold_path_pattern_source_expr(
    module: &hir::Module,
    resolution: &ResolutionMap,
    immutable_local_values: &HashMap<hir::LocalId, ExprId>,
    pattern_id: PatternId,
) -> Option<ExprId> {
    let item_id =
        local_item_for_value_resolution(module, resolution.pattern_resolution(pattern_id)?)?;
    let mut visited = HashSet::new();
    fold_constant_source_item(
        module,
        resolution,
        immutable_local_values,
        item_id,
        &mut visited,
    )
}

fn local_item_for_value_resolution(
    module: &hir::Module,
    resolution: &ValueResolution,
) -> Option<ItemId> {
    match resolution {
        ValueResolution::Item(item_id) => Some(*item_id),
        ValueResolution::Import(import_binding) => {
            local_item_for_import_binding(module, import_binding)
        }
        _ => None,
    }
}

/// Whether `function` is declared with a receiver, that is, whether it is a
/// method reached through a value rather than an associated function.
fn takes_receiver(module: &hir::Module, function: hir::FunctionRef) -> bool {
    matches!(
        module.function(function).params.first(),
        Some(hir::Param::Receiver(_))
    )
}

fn method_function_ref(module: &hir::Module, target: MethodTarget) -> hir::FunctionRef {
    match &module.item(target.item_id).kind {
        ItemKind::Trait(_) => hir::FunctionRef::TraitMethod {
            item: target.item_id,
            index: target.method_index,
        },
        ItemKind::Impl(_) => hir::FunctionRef::ImplMethod {
            item: target.item_id,
            index: target.method_index,
        },
        ItemKind::Extend(_) => hir::FunctionRef::ExtendMethod {
            item: target.item_id,
            index: target.method_index,
        },
        // typeck 只对 Trait/Impl/Extend 条目产出 `MethodTarget`，所以这里其余
        // 分支不可达。仍然保留 panic 而不是返回 `Option`：新增条目种类时应当
        // 在此处直接暴露，而不是被静默当成「没有方法」继续 lowering。
        other => panic!("MethodTarget must name a method-bearing item, got {other:?}"),
    }
}

fn local_item_for_import_binding(
    module: &hir::Module,
    import_binding: &ImportBinding,
) -> Option<ItemId> {
    let name = import_binding.path.segments.last()?;

    module
        .items
        .iter()
        .copied()
        .find(|item_id| match &module.item(*item_id).kind {
            ItemKind::Function(function) => function.name == *name,
            ItemKind::Const(global) | ItemKind::Static(global) => global.name == *name,
            ItemKind::Struct(struct_decl) => struct_decl.name == *name,
            ItemKind::Enum(enum_decl) => enum_decl.name == *name,
            ItemKind::Trait(trait_decl) => trait_decl.name == *name,
            ItemKind::TypeAlias(alias) => alias.name == *name,
            ItemKind::Impl(_) | ItemKind::Extend(_) | ItemKind::ExternBlock(_) => false,
        })
}

struct LoopFrame {
    break_target: BasicBlockId,
    continue_target: BasicBlockId,
    exit_scope_parent: Option<ScopeId>,
}

///
/// 这个 builder 正在 lowering 什么：一个「确信有函数体」的条目函数，或者
/// 一个闭包体表达式。
///
/// 函数体由枚举分支携带，而不是在 lowering 过程中再从 `Function::body` 里
/// 读出来：这样「进到 MIR lowering 的函数一定有体」由类型本身保证，不需要
/// 在使用点反复断言一个已经被调用方检查过的不变量。
#[derive(Clone, Copy)]
enum LoweredCallable<'a> {
    Function {
        function: &'a Function,
        body: BlockId,
    },
    Closure {
        body: ExprId,
    },
}

struct BodyBuilder<'a> {
    hir: &'a hir::Module,
    resolution: &'a ResolutionMap,
    typeck: &'a TypeckResult,
    static_globals: &'a HashMap<ItemId, StaticGlobalInit>,
    /// The body-local place of every static with storage this body names.
    ///
    /// Two references to the same static share one place, so a store through
    /// one is visible through the other.
    static_locals: HashMap<ItemId, LocalId>,
    callable: LoweredCallable<'a>,
    callable_name: String,
    callable_span: ql_span::Span,
    closure_capture_bindings: Vec<CaptureBinding>,
    closure_params: Vec<hir::LocalId>,
    /// Captured enclosing-function parameters, keyed by their parameter index.
    ///
    /// Type checking resolves references to those parameters as
    /// `ValueResolution::Param`, so the closure body maps them back to the local
    /// that receives the capture instead of the closure's own parameter list.
    param_capture_locals: HashMap<usize, LocalId>,
    body: MirBody,
    local_map: HashMap<hir::LocalId, LocalId>,
    immutable_local_values: HashMap<hir::LocalId, ExprId>,
    param_locals: Vec<Option<LocalId>>,
    self_local: Option<LocalId>,
    temp_counter: usize,
    flag_counter: usize,
    /// Where each whole-value drop flag was initialised.
    ///
    /// A local that turns out to be dismantled needs its leaf flags initialised at
    /// that same point: every exit path between the declaration and the move that
    /// triggers the upgrade still sees a whole value (see
    /// [`Self::install_partial_drops`]).
    /// Where a local's whole-value drop flag is initialised: the block and the
    /// statement that stores `true` into it. Keyed by statement id, not index,
    /// because an earlier dismantling in the same block inserts statements.
    flag_init_anchors: HashMap<LocalId, (BasicBlockId, StatementId)>,
    loop_stack: Vec<LoopFrame>,
}

impl<'a> BodyBuilder<'a> {
    fn new(
        hir: &'a hir::Module,
        resolution: &'a ResolutionMap,
        typeck: &'a TypeckResult,
        static_globals: &'a HashMap<ItemId, StaticGlobalInit>,
        owner: BodyOwner,
        function: &'a Function,
        function_body: BlockId,
    ) -> Self {
        let placeholder_block = BasicBlockId::from_index(0);
        let placeholder_scope = ScopeId::from_index(0);
        let placeholder_local = LocalId::from_index(0);

        Self {
            hir,
            resolution,
            typeck,
            static_globals,
            static_locals: HashMap::new(),
            callable: LoweredCallable::Function {
                function,
                body: function_body,
            },
            callable_name: function.name.clone(),
            callable_span: function.span,
            closure_capture_bindings: Vec::new(),
            closure_params: Vec::new(),
            param_capture_locals: HashMap::new(),
            body: MirBody {
                owner,
                name: function.name.clone(),
                span: function.span,
                entry: placeholder_block,
                return_block: placeholder_block,
                return_local: placeholder_local,
                root_scope: placeholder_scope,
                local_data: Vec::new(),
                block_data: Vec::new(),
                statement_data: Vec::new(),
                scope_data: Vec::new(),
                cleanup_data: Vec::new(),
                closure_data: Vec::new(),
                drop_flags: HashMap::new(),
                drop_targets: HashMap::new(),
                drop_types: HashMap::new(),
                partial_drops: HashMap::new(),
            },
            local_map: HashMap::new(),
            immutable_local_values: HashMap::new(),
            param_locals: vec![None; function.params.len()],
            self_local: None,
            temp_counter: 0,
            flag_counter: 0,
            flag_init_anchors: HashMap::new(),
            loop_stack: Vec::new(),
        }
    }

    fn new_closure(
        hir: &'a hir::Module,
        resolution: &'a ResolutionMap,
        typeck: &'a TypeckResult,
        static_globals: &'a HashMap<ItemId, StaticGlobalInit>,
        spec: ClosureBodySpec,
    ) -> Self {
        let ClosureBodySpec {
            owner,
            name,
            span,
            capture_bindings,
            params,
            body_expr,
        } = spec;
        let placeholder_block = BasicBlockId::from_index(0);
        let placeholder_scope = ScopeId::from_index(0);
        let placeholder_local = LocalId::from_index(0);

        Self {
            hir,
            resolution,
            typeck,
            static_globals,
            static_locals: HashMap::new(),
            callable: LoweredCallable::Closure { body: body_expr },
            callable_name: name.clone(),
            callable_span: span,
            closure_capture_bindings: capture_bindings,
            closure_params: params.clone(),
            param_capture_locals: HashMap::new(),
            body: MirBody {
                owner,
                name,
                span,
                entry: placeholder_block,
                return_block: placeholder_block,
                return_local: placeholder_local,
                root_scope: placeholder_scope,
                local_data: Vec::new(),
                block_data: Vec::new(),
                statement_data: Vec::new(),
                scope_data: Vec::new(),
                cleanup_data: Vec::new(),
                closure_data: Vec::new(),
                drop_flags: HashMap::new(),
                drop_targets: HashMap::new(),
                drop_types: HashMap::new(),
                partial_drops: HashMap::new(),
            },
            local_map: HashMap::new(),
            immutable_local_values: HashMap::new(),
            param_locals: vec![None; params.len()],
            self_local: None,
            temp_counter: 0,
            flag_counter: 0,
            flag_init_anchors: HashMap::new(),
            loop_stack: Vec::new(),
        }
    }

    fn lower(mut self) -> MirBody {
        let root_scope = self.alloc_scope(self.callable_span, ScopeKind::Function, None);
        // 只有体内出现 `go` 或显式 `scope` 时才把函数体根作用域升级成隐式
        // nursery（C-06）；普通函数因此不会多出 enter/exit 调用，既有 IR
        // 黄金快照保持逐字节不变。
        let root_nursery = match &self.callable {
            LoweredCallable::Function { body, .. } => self.block_contains_concurrency(*body),
            LoweredCallable::Closure { body } => self.expr_contains_concurrency(*body),
        };
        if root_nursery {
            self.body.scope_mut(root_scope).nursery = true;
        }
        let entry = self.new_block(self.callable_span);
        let return_block = self.new_block(self.callable_span);
        let return_local = self.body.alloc_local(LocalDecl {
            name: "$return".to_owned(),
            span: self.callable_span,
            mutable: false,
            kind: LocalKind::Return,
            origin: LocalOrigin::ReturnSlot,
            scope: root_scope,
        });

        self.body.root_scope = root_scope;
        self.body.entry = entry;
        self.body.return_block = return_block;
        self.body.return_local = return_local;
        self.set_terminator(return_block, self.callable_span, TerminatorKind::Return);

        self.lower_params(entry, root_scope);
        if root_nursery {
            // 隐式 nursery 必须在体内第一条语句之前进入；退出路径统一由
            // `emit_scope_exit` 在 return/? 处发射 `ScopeExit`（join 早于析构）。
            self.push_statement(
                entry,
                self.callable_span,
                StatementKind::ScopeEnter { scope: root_scope },
            );
        }

        match self.callable {
            LoweredCallable::Function { body, .. } => self.lower_scoped_block(
                body,
                entry,
                root_scope,
                Some(Place::local(return_local)),
                return_block,
            ),
            LoweredCallable::Closure { body } => self.lower_expr_into_target(
                body,
                entry,
                root_scope,
                Place::local(return_local),
                return_block,
            ),
        }

        self.body
    }

    fn lower_params(&mut self, entry: BasicBlockId, root_scope: ScopeId) {
        if let LoweredCallable::Function { function, .. } = self.callable {
            for (index, param) in function.params.iter().enumerate() {
                match param {
                    Param::Regular(param) => {
                        let local = self.alloc_local_in_scope(
                            root_scope,
                            param.name.clone(),
                            param.name_span,
                            false,
                            LocalKind::Param,
                            LocalOrigin::Param { index },
                        );
                        self.param_locals[index] = Some(local);
                        self.push_statement(
                            entry,
                            param.name_span,
                            StatementKind::StorageLive { local },
                        );
                        self.register_param_drop(entry, root_scope, local);
                    }
                    Param::Receiver(receiver) => {
                        let local = self.alloc_local_in_scope(
                            root_scope,
                            "self".to_owned(),
                            receiver.span,
                            matches!(
                                receiver.kind,
                                ReceiverKind::Mutable | ReceiverKind::Exclusive
                            ),
                            LocalKind::Param,
                            LocalOrigin::Receiver,
                        );
                        self.self_local = Some(local);
                        self.param_locals[index] = Some(local);
                        self.push_statement(
                            entry,
                            receiver.span,
                            StatementKind::StorageLive { local },
                        );
                        // A `move self` receiver owns the value and destroys it;
                        // a `self` / `var self` receiver is a reference and does
                        // not.
                        if matches!(receiver.kind, ReceiverKind::Move)
                            && !self.is_destructor_body(index)
                        {
                            self.register_param_drop(entry, root_scope, local);
                        }
                    }
                }
            }
        } else {
            for (position, capture_binding) in self
                .closure_capture_bindings
                .clone()
                .into_iter()
                .enumerate()
            {
                let (local, span) = match capture_binding {
                    CaptureBinding::Local(capture_local) => {
                        let local_decl = self.hir.local(capture_local);
                        let local = self.alloc_local_in_scope(
                            root_scope,
                            local_decl.name.clone(),
                            local_decl.span,
                            false,
                            LocalKind::Binding,
                            LocalOrigin::Binding(capture_local),
                        );
                        self.local_map.insert(capture_local, local);
                        (local, local_decl.span)
                    }
                    // A captured parameter has no HIR local, so the body binds
                    // the incoming capture value directly under the parameter
                    // index and source name.
                    CaptureBinding::Param { index, name, span } => {
                        let local = self.alloc_local_in_scope(
                            root_scope,
                            name,
                            span,
                            false,
                            LocalKind::Binding,
                            LocalOrigin::CapturedParam { index, position },
                        );
                        self.param_capture_locals.insert(index, local);
                        (local, span)
                    }
                };
                self.push_statement(entry, span, StatementKind::StorageLive { local });
            }
            for (index, local_id) in self.closure_params.clone().into_iter().enumerate() {
                let local_decl = self.hir.local(local_id);
                let local = self.alloc_local_in_scope(
                    root_scope,
                    local_decl.name.clone(),
                    local_decl.span,
                    false,
                    LocalKind::Binding,
                    LocalOrigin::Binding(local_id),
                );
                self.local_map.insert(local_id, local);
                self.param_locals[index] = Some(local);
                self.push_statement(entry, local_decl.span, StatementKind::StorageLive { local });
            }
        }
    }

    fn lower_closure_body(
        &self,
        span: ql_span::Span,
        capture_bindings: Vec<CaptureBinding>,
        params: Vec<hir::LocalId>,
        body_expr: ExprId,
    ) -> MirBody {
        BodyBuilder::new_closure(
            self.hir,
            self.resolution,
            self.typeck,
            self.static_globals,
            ClosureBodySpec {
                owner: self.body.owner,
                name: format!(
                    "{}::closure{}",
                    self.callable_name,
                    self.body.closure_ids().count()
                ),
                span,
                capture_bindings,
                params,
                body_expr,
            },
        )
        .lower()
    }

    fn lower_scoped_block(
        &mut self,
        block_id: hir::BlockId,
        entry: BasicBlockId,
        scope: ScopeId,
        tail_target: Option<Place>,
        next_target: BasicBlockId,
    ) {
        let block = self.hir.block(block_id);
        let mut current = Some(entry);

        for &stmt_id in &block.statements {
            let Some(block_id) = current else {
                break;
            };
            current = self.lower_stmt(stmt_id, block_id, scope);
        }

        let Some(current) = current else {
            return;
        };

        if let Some(expr_id) = block.tail {
            if self.expr_is_never(expr_id) {
                self.lower_diverging_expr_statement(expr_id, current, scope);
                return;
            }

            if let Some(place) = tail_target {
                // The tail expression writes its value into the caller's place,
                // but this block may still end here: its cleanups (`defer`) and
                // its destructors run before control leaves it. Lowering the
                // expression straight into the caller's block would skip them, so
                // it lands in a block of its own that the scope exit then
                // continues from — but only when there is such work: a block
                // with nothing to unwind keeps writing straight into the caller's
                // place, so it adds no empty block to the IR.
                if self
                    .body
                    .scope_exit_has_work(scope, self.body.scope(scope).parent)
                {
                    let value_block = self.new_block(self.hir.expr(expr_id).span);
                    self.lower_expr_into_target(expr_id, current, scope, place, value_block);
                    let final_block = self.emit_scope_exit(
                        value_block,
                        scope,
                        self.body.scope(scope).parent,
                        false,
                    );
                    self.set_terminator(
                        final_block,
                        block.span,
                        TerminatorKind::Goto {
                            target: next_target,
                        },
                    );
                    return;
                }

                self.lower_expr_into_target(expr_id, current, scope, place, next_target);
                return;
            }

            let final_block = self.lower_expr_statement(expr_id, current, scope);
            let final_block =
                self.emit_scope_exit(final_block, scope, self.body.scope(scope).parent, false);
            self.set_terminator(
                final_block,
                block.span,
                TerminatorKind::Goto {
                    target: next_target,
                },
            );
            return;
        }

        if let Some(place) = tail_target {
            self.push_statement(
                current,
                block.span,
                StatementKind::Assign {
                    place,
                    value: Rvalue::Use(Operand::Constant(Constant::Void)),
                },
            );
        }

        let current = self.emit_scope_exit(current, scope, self.body.scope(scope).parent, false);
        self.set_terminator(
            current,
            block.span,
            TerminatorKind::Goto {
                target: next_target,
            },
        );
    }

    fn lower_stmt(
        &mut self,
        stmt_id: hir::StmtId,
        current: BasicBlockId,
        scope: ScopeId,
    ) -> Option<BasicBlockId> {
        let stmt = self.hir.stmt(stmt_id);

        match &stmt.kind {
            StmtKind::Let {
                mutable,
                pattern,
                ty: _,
                value,
            } => {
                // A value whose type is `Never` is never produced on any path, so the
                // binding it feeds is never created either: lowering the initializer into a
                // destination temporary would give that temporary no value on any path (and
                // no type in the backend). The initializer runs as a statement instead, it
                // leaves the function, and nothing after this `let` is reachable.
                if self.expr_is_never(*value) {
                    self.lower_diverging_expr_statement(*value, current, scope);
                    return None;
                }
                let (current, operand) = self.lower_expr_to_operand(*value, current, scope);
                // M6b1：`let _ = value;` 的 wildcard 绑定不创建任何绑定，作用域
                // 退出时没有析构认识这个值。`emit_pattern_binding` 已经把整个值
                // move 进 `_`（并清掉源绑定的 drop flag），所以这里就地销毁它；
                // 普通绑定的析构仍由作用域退出负责，不在这一步插。
                let discarded = matches!(&self.hir.pattern(*pattern).kind, PatternKind::Wildcard)
                    .then(|| operand.clone());
                self.emit_pattern_binding(current, *pattern, scope, *mutable, operand);
                if !*mutable
                    && let PatternKind::Binding(local_id) = &self.hir.pattern(*pattern).kind
                {
                    self.immutable_local_values.insert(*local_id, *value);
                }
                let current = match (discarded, self.discard_needs_drop(*value)) {
                    (Some(operand), Some(ty)) => self.emit_discarded_operand_drop(
                        current,
                        scope,
                        self.hir.expr(*value).span,
                        ty,
                        operand,
                    ),
                    _ => current,
                };
                Some(current)
            }
            StmtKind::Return(expr) => {
                let current = if let Some(expr) = expr {
                    let (current, value) = self.lower_expr_to_operand(*expr, current, scope);
                    let returned = value.clone();
                    self.push_statement(
                        current,
                        stmt.span,
                        StatementKind::Assign {
                            place: Place::local(self.body.return_local),
                            value: Rvalue::Use(value),
                        },
                    );
                    // The value now belongs to the caller, so this frame's
                    // destructor for it must not also run on the way out.
                    self.emit_move_clears(current, &returned);
                    current
                } else {
                    self.push_statement(
                        current,
                        stmt.span,
                        StatementKind::Assign {
                            place: Place::local(self.body.return_local),
                            value: Rvalue::Use(Operand::Constant(Constant::Void)),
                        },
                    );
                    current
                };

                let current = self.emit_scope_exit(current, scope, None, true);
                self.set_terminator(
                    current,
                    stmt.span,
                    TerminatorKind::Goto {
                        target: self.body.return_block,
                    },
                );
                None
            }
            StmtKind::Defer(expr) => {
                let cleanup = self.body.alloc_cleanup(CleanupAction {
                    span: stmt.span,
                    scope,
                    kind: CleanupKind::Defer { expr: *expr },
                });
                self.body.scope_mut(scope).cleanups.push(cleanup);
                self.push_statement(
                    current,
                    stmt.span,
                    StatementKind::RegisterCleanup { cleanup },
                );
                Some(current)
            }
            StmtKind::Break => {
                let frame = self.loop_stack.last()?;
                let break_target = frame.break_target;
                let exit_scope_parent = frame.exit_scope_parent;
                let current = self.emit_scope_exit(current, scope, exit_scope_parent, true);
                self.set_terminator(
                    current,
                    stmt.span,
                    TerminatorKind::Goto {
                        target: break_target,
                    },
                );
                None
            }
            StmtKind::Continue => {
                let frame = self.loop_stack.last()?;
                let continue_target = frame.continue_target;
                let exit_scope_parent = frame.exit_scope_parent;
                let current = self.emit_scope_exit(current, scope, exit_scope_parent, false);
                self.set_terminator(
                    current,
                    stmt.span,
                    TerminatorKind::Goto {
                        target: continue_target,
                    },
                );
                None
            }
            StmtKind::While { condition, body } => {
                let header = self.new_block(stmt.span);
                let body_entry = self.new_block(self.hir.block(*body).span);
                let exit = self.new_block(stmt.span);
                self.set_terminator(current, stmt.span, TerminatorKind::Goto { target: header });

                let (condition_block, condition_value) =
                    self.lower_expr_to_operand(*condition, header, scope);
                self.set_terminator(
                    condition_block,
                    stmt.span,
                    TerminatorKind::Branch {
                        condition: condition_value,
                        then_target: body_entry,
                        else_target: exit,
                    },
                );

                let loop_scope =
                    self.alloc_scope(self.hir.block(*body).span, ScopeKind::Block, Some(scope));
                self.loop_stack.push(LoopFrame {
                    break_target: exit,
                    continue_target: header,
                    exit_scope_parent: Some(scope),
                });
                self.lower_scoped_block(*body, body_entry, loop_scope, None, header);
                self.loop_stack.pop();

                Some(exit)
            }
            StmtKind::Loop { body } => {
                let body_entry = self.new_block(self.hir.block(*body).span);
                let exit = self.new_block(stmt.span);
                self.set_terminator(
                    current,
                    stmt.span,
                    TerminatorKind::Goto { target: body_entry },
                );

                let loop_scope =
                    self.alloc_scope(self.hir.block(*body).span, ScopeKind::Block, Some(scope));
                self.loop_stack.push(LoopFrame {
                    break_target: exit,
                    continue_target: body_entry,
                    exit_scope_parent: Some(scope),
                });
                self.lower_scoped_block(*body, body_entry, loop_scope, None, body_entry);
                self.loop_stack.pop();

                Some(exit)
            }
            StmtKind::For {
                is_await,
                pattern,
                iterable,
                body,
            } => {
                let iterable_expr = *iterable;
                let (current, iterable) = self.lower_expr_to_operand(*iterable, current, scope);
                let (iterable, consume) = self.prepare_for_consume(
                    current,
                    scope,
                    iterable_expr,
                    iterable,
                    *pattern,
                    *is_await,
                    stmt.span,
                );
                let header = self.new_block(stmt.span);
                let body_entry = self.new_block(self.hir.block(*body).span);
                let exit = self.new_block(stmt.span);
                self.set_terminator(current, stmt.span, TerminatorKind::Goto { target: header });

                let loop_scope =
                    self.alloc_scope(self.hir.block(*body).span, ScopeKind::ForLoop, Some(scope));
                let item_local = self.alloc_temp(loop_scope, stmt.span);
                self.set_terminator(
                    header,
                    stmt.span,
                    TerminatorKind::ForLoop {
                        iterable,
                        item_local,
                        is_await: *is_await,
                        body_target: body_entry,
                        exit_target: exit,
                        preheader: current,
                    },
                );

                if let Some(plan) = consume {
                    self.emit_for_consume_setup(current, plan, loop_scope, header, stmt.span);
                }

                self.push_statement(
                    body_entry,
                    stmt.span,
                    StatementKind::StorageLive { local: item_local },
                );
                self.emit_pattern_binding(
                    body_entry,
                    *pattern,
                    loop_scope,
                    false,
                    Operand::Place(Place::local(item_local)),
                );

                self.loop_stack.push(LoopFrame {
                    break_target: exit,
                    continue_target: header,
                    exit_scope_parent: Some(scope),
                });
                self.lower_scoped_block(*body, body_entry, loop_scope, None, header);
                self.loop_stack.pop();

                Some(exit)
            }
            StmtKind::Expr { expr, .. } => {
                if self.expr_is_never(*expr) {
                    self.lower_diverging_expr_statement(*expr, current, scope);
                    None
                } else {
                    Some(self.lower_expr_statement(*expr, current, scope))
                }
            }
        }
    }

    /// The iterable of a `for` loop that owns the elements it yields, when the
    /// loop can take ownership of the whole iterable.
    ///
    /// The loop copies each element into the loop item. When the element type
    /// owns something, that copy becomes the value's only owner, so the
    /// iterable must stop owning its elements at the same time: leaving both in
    /// charge is exactly the double-drop this milestone fixes. Taking ownership
    /// is only possible for the shapes where the lowering knows how to destroy
    /// the unconsumed elements later (fixed-length arrays and homogeneous
    /// tuples) and where the iterable is a whole local whose drop flag it can
    /// clear.
    fn for_consume_plan(
        &self,
        iterable_expr: ExprId,
        iterable: &Operand,
        pattern: PatternId,
        is_await: bool,
    ) -> Option<ForLoopConsume> {
        if is_await {
            return None;
        }
        let Operand::Place(place) = iterable else {
            return None;
        };
        // A projected root (`for item in holder.items`) owns its value through
        // the container, which has no drop flag of its own to clear.
        if !place.projections.is_empty() {
            return None;
        }
        if matches!(self.body.local(place.base).kind, LocalKind::Static { .. }) {
            return None;
        }
        // A wildcard pattern drops nothing, so the iterable is already the only
        // owner of each element: the ordinary copy path is sound.
        if self.collect_binding_locals(pattern).is_empty() {
            return None;
        }
        let iterable_ty = self
            .typeck
            .expr_ty(iterable_expr)
            .cloned()
            .or_else(|| self.local_ty(place.base))?;
        let element_ty = self.iterable_element_ty(&iterable_ty)?;
        // A generic element type only owns something once an instantiation pins
        // it down; the per-instantiation decision is a later milestone, so a
        // generic body keeps the copy path.
        if element_ty.contains_generic() {
            return None;
        }
        if !self.typeck.drop_impls().contains_ty(&element_ty) {
            return None;
        }
        Some(ForLoopConsume {
            iterable: place.clone(),
            iterable_ty,
            element_ty,
        })
    }

    /// The element type a `for` loop yields for `iterable_ty`, when the
    /// lowering knows how to walk it: fixed-length arrays and homogeneous
    /// tuples.
    fn iterable_element_ty(&self, iterable_ty: &Ty) -> Option<Ty> {
        match iterable_ty {
            Ty::Array { element, len } if len.as_known().is_some() => Some(element.as_ref().clone()),
            Ty::Tuple(items)
                if !items.is_empty()
                    && items.iter().skip(1).all(|item| {
                        item.compatible_with(&items[0]) && items[0].compatible_with(item)
                    }) =>
            {
                Some(items[0].clone())
            }
            _ => None,
        }
    }

    /// The consuming plan for a projected iterable (`for item in holder.items`
    /// or `for item in self.pair`).
    ///
    /// The consume path hands a *whole local* to the loop: it clears that
    /// local's drop flag and lets `DropRemaining` finish the elements the loop
    /// never reaches from a runtime index. A projection has no flag of its own,
    /// and clearing the container's per-leaf flags from inside the loop would
    /// need a runtime index, which the static leaf paths cannot name. So the
    /// caller first moves the projected value into a fresh temporary local and
    /// then reuses the whole-local path unchanged (see `prepare_for_consume`).
    ///
    /// Only static projection paths are accepted. A dynamic index or a `Deref`
    /// names storage that a partial move cannot track, so those keep the copy
    /// path.
    fn projected_for_consume_plan(
        &self,
        iterable_expr: ExprId,
        iterable: &Operand,
        pattern: PatternId,
        is_await: bool,
    ) -> Option<ForLoopConsume> {
        if is_await {
            return None;
        }
        let Operand::Place(place) = iterable else {
            return None;
        };
        if place.projections.is_empty() {
            return None;
        }
        self.static_path_of_place(place)?;
        if matches!(self.body.local(place.base).kind, LocalKind::Static { .. }) {
            return None;
        }
        if self.collect_binding_locals(pattern).is_empty() {
            return None;
        }
        let iterable_ty = self.typeck.expr_ty(iterable_expr).cloned()?;
        let element_ty = self.iterable_element_ty(&iterable_ty)?;
        if element_ty.contains_generic() {
            return None;
        }
        if !self.typeck.drop_impls().contains_ty(&element_ty) {
            return None;
        }
        Some(ForLoopConsume {
            iterable: place.clone(),
            iterable_ty,
            element_ty,
        })
    }

    /// Plan how a `for` loop takes ownership of its iterable, materializing a
    /// projected iterable into a temporary local when needed.
    fn prepare_for_consume(
        &mut self,
        current: BasicBlockId,
        scope: ScopeId,
        iterable_expr: ExprId,
        iterable: Operand,
        pattern: PatternId,
        is_await: bool,
        span: ql_span::Span,
    ) -> (Operand, Option<ForLoopConsume>) {
        if let Some(plan) = self.for_consume_plan(iterable_expr, &iterable, pattern, is_await) {
            return (iterable, Some(plan));
        }
        let Some(plan) =
            self.projected_for_consume_plan(iterable_expr, &iterable, pattern, is_await)
        else {
            return (iterable, None);
        };
        // 投影 iterable 先整体搬进一个临时局部：后续消费路径只认整值局部。
        // 若这次搬移不合法（借用的接收者、根类型自带 `Drop`、动态下标），
        // M6b2 的部分移动诊断会在 borrowck 阶段精确拒绝它——这正是本里程碑
        // 要的结果，而不是运行期双析构。
        let moved = plan.iterable;
        let temp = self.alloc_temp(scope, span);
        self.push_statement(
            current,
            span,
            StatementKind::Assign {
                place: Place::local(temp),
                value: Rvalue::Use(Operand::Place(moved.clone())),
            },
        );
        self.emit_move_clears(current, &Operand::Place(moved));
        let iterable = Place::local(temp);
        (
            Operand::Place(iterable.clone()),
            Some(ForLoopConsume {
                iterable,
                iterable_ty: plan.iterable_ty,
                element_ty: plan.element_ty,
            }),
        )
    }

    /// Move ownership of a `for` loop's iterable into the loop.
    ///
    /// The iterable's drop flag is cleared so its scope no longer destroys the
    /// elements, and the elements the loop never reaches are destroyed by a
    /// `DropRemaining` cleanup registered on the loop scope, which only runs
    /// when the loop is abandoned by `break` or `return`.
    fn emit_for_consume_setup(
        &mut self,
        current: BasicBlockId,
        plan: ForLoopConsume,
        loop_scope: ScopeId,
        header: BasicBlockId,
        span: ql_span::Span,
    ) {
        let owner_scope = self.body.local(plan.iterable.base).scope;
        // A `let` binding already owns its value; a value materialized into a
        // temporary on the way to the loop (`for item in make_items()`) does
        // not, and would leak when the loop is abandoned early.
        self.register_drop_with_ty(
            owner_scope,
            plan.iterable.base,
            Some(plan.iterable_ty),
            span,
        );
        self.emit_move_clears(current, &Operand::Place(plan.iterable.clone()));
        let cleanup = self.body.alloc_cleanup(CleanupAction {
            span,
            scope: loop_scope,
            kind: CleanupKind::DropRemaining {
                place: plan.iterable,
                element_ty: plan.element_ty,
                index_block: header,
            },
        });
        self.body
            .scope_mut(loop_scope)
            .remainder_drops
            .push(cleanup);
    }

    fn expr_is_never(&self, expr_id: ExprId) -> bool {
        self.typeck.expr_ty(expr_id).is_some_and(|ty| ty.is_never())
    }

    /// Lower a statement-position expression whose type is `Never`. The work the expression
    /// does still runs — it is what leaves the function — but nothing after it does, so the
    /// block ends with `Terminate` and `lower_scoped_block` stops lowering the rest of the
    /// block.
    fn lower_diverging_expr_statement(
        &mut self,
        expr_id: ExprId,
        current: BasicBlockId,
        scope: ScopeId,
    ) {
        let expr = self.hir.expr(expr_id);
        let current = match &expr.kind {
            ExprKind::Call { callee, args } => {
                let (current, value) =
                    self.lower_call_rvalue(expr_id, *callee, args, current, scope);
                self.push_statement(current, expr.span, StatementKind::Eval { value });
                current
            }
            // A control-flow expression whose every arm leaves the function has no value on
            // any path, so it has no place to write one into: allocating a temporary for it
            // would give that temporary no type (`store void void` in the backend). The
            // branches are lowered as statements of their own instead, which is the shape a
            // live `if`/`match`/block already lowers to, minus the destination.
            ExprKind::If { .. }
            | ExprKind::Match { .. }
            | ExprKind::Block(_)
            | ExprKind::Unsafe(_) => self.lower_diverging_control_flow(expr_id, current, scope),
            _ => self.lower_expr_statement(expr_id, current, scope),
        };
        self.set_terminator(current, expr.span, TerminatorKind::Terminate);
    }

    /// Lower a diverging `if`/`match`/block without a destination, returning the block that
    /// its branches continue in. No branch reaches that block (they all leave the function),
    /// so the caller turns it into an unreachable one.
    fn lower_diverging_control_flow(
        &mut self,
        expr_id: ExprId,
        entry: BasicBlockId,
        scope: ScopeId,
    ) -> BasicBlockId {
        let expr = self.hir.expr(expr_id);
        let after = self.new_block(expr.span);

        match &expr.kind {
            ExprKind::Block(block_id) => {
                let child = self.alloc_scope(
                    self.hir.block(*block_id).span,
                    ScopeKind::Block,
                    Some(scope),
                );
                self.lower_scoped_block(*block_id, entry, child, None, after);
            }
            ExprKind::Unsafe(block_id) => {
                let child = self.alloc_scope(
                    self.hir.block(*block_id).span,
                    ScopeKind::UnsafeBlock,
                    Some(scope),
                );
                self.lower_scoped_block(*block_id, entry, child, None, after);
            }
            ExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                let (condition_block, condition_value) =
                    self.lower_expr_to_operand(*condition, entry, scope);
                let then_entry = self.new_block(self.hir.block(*then_branch).span);
                let else_entry = self.new_block(expr.span);
                self.set_terminator(
                    condition_block,
                    expr.span,
                    TerminatorKind::Branch {
                        condition: condition_value,
                        then_target: then_entry,
                        else_target: else_entry,
                    },
                );

                let then_scope = self.alloc_scope(
                    self.hir.block(*then_branch).span,
                    ScopeKind::Block,
                    Some(scope),
                );
                self.lower_scoped_block(*then_branch, then_entry, then_scope, None, after);

                if let Some(else_expr) = else_branch {
                    self.lower_diverging_expr_statement(*else_expr, else_entry, scope);
                } else {
                    self.set_terminator(else_entry, expr.span, TerminatorKind::Terminate);
                }
            }
            ExprKind::Match { value, arms } => {
                let (dispatch, scrutinee) = self.lower_expr_to_operand(*value, entry, scope);
                let (dispatch, scrutinee) =
                    self.materialize_operand(dispatch, scope, expr.span, scrutinee);

                let mut lowered_arms = Vec::with_capacity(arms.len());
                for arm in arms {
                    let arm_entry = self.new_block(self.hir.expr(arm.body).span);
                    let arm_scope = self.alloc_scope(
                        self.hir.expr(arm.body).span,
                        ScopeKind::MatchArm,
                        Some(scope),
                    );
                    self.emit_pattern_binding(
                        arm_entry,
                        arm.pattern,
                        arm_scope,
                        false,
                        Operand::Place(Place::local(scrutinee)),
                    );
                    self.lower_diverging_expr_statement(arm.body, arm_entry, arm_scope);
                    lowered_arms.push(MatchArmTarget {
                        pattern: arm.pattern,
                        guard: arm.guard,
                        target: arm_entry,
                    });
                }

                let else_target = if self.typeck.match_is_nonexhaustive(expr_id) {
                    let trap = self.new_block(expr.span);
                    self.set_terminator(trap, expr.span, TerminatorKind::Terminate);
                    trap
                } else {
                    after
                };
                self.set_terminator(
                    dispatch,
                    expr.span,
                    TerminatorKind::Match {
                        scrutinee: Operand::Place(Place::local(scrutinee)),
                        arms: lowered_arms,
                        else_target,
                    },
                );
            }
            _ => {
                let current = self.lower_expr_statement(expr_id, entry, scope);
                self.set_terminator(current, expr.span, TerminatorKind::Goto { target: after });
            }
        }

        after
    }

    /// 预扫描：普通块内是否出现 `go` 或 `scope`。
    ///
    /// 用于在降低之前判定函数体根作用域要不要成为隐式 nursery（C-06）。
    /// 闭包体不向下递归：闭包有独立的根作用域，判定在降低闭包体时单独做。
    fn block_contains_concurrency(&self, block: BlockId) -> bool {
        let block = self.hir.block(block);
        block
            .statements
            .iter()
            .any(|stmt| self.stmt_contains_concurrency(*stmt))
            || block
                .tail
                .is_some_and(|tail| self.expr_contains_concurrency(tail))
    }

    fn stmt_contains_concurrency(&self, stmt: StmtId) -> bool {
        match &self.hir.stmt(stmt).kind {
            StmtKind::Let { value, .. } => self.expr_contains_concurrency(*value),
            StmtKind::Return(Some(expr)) | StmtKind::Defer(expr) => {
                self.expr_contains_concurrency(*expr)
            }
            StmtKind::While { condition, body } => {
                self.expr_contains_concurrency(*condition) || self.block_contains_concurrency(*body)
            }
            StmtKind::Loop { body } => self.block_contains_concurrency(*body),
            StmtKind::For { iterable, body, .. } => {
                self.expr_contains_concurrency(*iterable) || self.block_contains_concurrency(*body)
            }
            StmtKind::Expr { expr, .. } => self.expr_contains_concurrency(*expr),
            StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => false,
        }
    }

    fn expr_contains_concurrency(&self, expr: ExprId) -> bool {
        match &self.hir.expr(expr).kind {
            ExprKind::Go(_) | ExprKind::Scope(_) => true,
            ExprKind::Tuple(items) | ExprKind::Array(items) => items
                .iter()
                .any(|item| self.expr_contains_concurrency(*item)),
            ExprKind::RepeatArray { value, .. } => self.expr_contains_concurrency(*value),
            ExprKind::Block(block) | ExprKind::Unsafe(block) => {
                self.block_contains_concurrency(*block)
            }
            ExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.expr_contains_concurrency(*condition)
                    || self.block_contains_concurrency(*then_branch)
                    || else_branch.is_some_and(|branch| self.expr_contains_concurrency(branch))
            }
            ExprKind::Match { value, arms } => {
                self.expr_contains_concurrency(*value)
                    || arms.iter().any(|arm| {
                        arm.guard
                            .is_some_and(|guard| self.expr_contains_concurrency(guard))
                            || self.expr_contains_concurrency(arm.body)
                    })
            }
            ExprKind::Call { callee, args } => {
                self.expr_contains_concurrency(*callee)
                    || args.iter().any(|arg| match arg {
                        CallArg::Positional(expr) => self.expr_contains_concurrency(*expr),
                        CallArg::Named { value, .. } => self.expr_contains_concurrency(*value),
                    })
            }
            ExprKind::Member { object, .. } => self.expr_contains_concurrency(*object),
            ExprKind::Bracket { target, items } => {
                self.expr_contains_concurrency(*target)
                    || items
                        .iter()
                        .any(|item| self.expr_contains_concurrency(*item))
            }
            ExprKind::StructLiteral { fields, .. } => fields
                .iter()
                .any(|field| self.expr_contains_concurrency(field.value)),
            ExprKind::Binary { left, right, .. } => {
                self.expr_contains_concurrency(*left) || self.expr_contains_concurrency(*right)
            }
            ExprKind::Unary { expr, .. } => self.expr_contains_concurrency(*expr),
            ExprKind::Question(inner) => self.expr_contains_concurrency(*inner),
            ExprKind::Cast { expr, .. } => self.expr_contains_concurrency(*expr),
            // 闭包体有独立的根作用域，不把外层函数变成 nursery。
            ExprKind::Closure { .. }
            | ExprKind::Name(_)
            | ExprKind::Integer(_)
            | ExprKind::String { .. }
            | ExprKind::Bool(_)
            | ExprKind::NoneLiteral
            | ExprKind::SizeOf { .. } => false,
        }
    }

    /// 识别 `Task[T]` 上的内建方法（T-02..T-05）。
    ///
    /// typeck 已经把这些名字解析成内建方法，但不会给成员表达式写入
    /// `MemberTarget`，所以 MIR 只能按「接收者类型是 `Task[T]` + 名字」识别，
    /// 否则普通调用路径会把它当成字段访问而生成坏 IR。
    fn task_handle_method(
        &self,
        callee: ExprId,
    ) -> Option<(TaskHandleMethod, ExprId, ql_typeck::Ty)> {
        let ExprKind::Member { object, field, .. } = &self.hir.expr(callee).kind else {
            return None;
        };
        let ql_typeck::Ty::TaskHandle(result_ty) = self.typeck.expr_ty(*object)? else {
            return None;
        };
        let method = match field.as_str() {
            "join" => TaskHandleMethod::Join,
            "try_join" => TaskHandleMethod::TryJoin,
            "cancel" => TaskHandleMethod::Cancel,
            "__detach" => TaskHandleMethod::Detach,
            "check_cancelled" => TaskHandleMethod::CheckCancelled,
            _ => return None,
        };
        Some((method, *object, (**result_ty).clone()))
    }

    /// 降低一次任务句柄内建方法调用。
    ///
    /// 返回 `(current, Option<Operand>)`：`cancel` 与「结果为 `()`/`Void`」的
    /// `join` 没有值；其余情况的值是已写入结果的临时量。句柄是仿射的，
    /// join/try_join/cancel 之后接收者不再出现在 MIR 里。
    fn lower_task_handle_method(
        &mut self,
        call: TaskHandleCall<'_>,
        current: BasicBlockId,
        scope: ScopeId,
    ) -> (BasicBlockId, Option<Operand>) {
        let span = self.hir.expr(call.expr_id).span;
        let (current, task) = self.lower_expr_to_operand(call.object, current, scope);
        // 句柄在任务语句里只被读一次：先物化到临时量，保证求值顺序与
        // 普通调用一致（接收者先求值），再按方法种类发射任务语句。
        let (current, task_local) = self.materialize_operand(current, scope, span, task);
        let task = Operand::Place(Place::local(task_local));
        match call.method {
            TaskHandleMethod::Join => {
                if result_ty_is_unit(call.result_ty) {
                    self.push_statement(
                        current,
                        span,
                        StatementKind::TaskJoin { task, result: None },
                    );
                    (current, Some(Operand::Constant(Constant::Void)))
                } else {
                    let local = self.alloc_temp(scope, span);
                    self.push_statement(current, span, StatementKind::StorageLive { local });
                    self.push_statement(
                        current,
                        span,
                        StatementKind::TaskJoin {
                            task,
                            result: Some(Place::local(local)),
                        },
                    );
                    (current, Some(Operand::Place(Place::local(local))))
                }
            }
            TaskHandleMethod::Cancel => {
                self.push_statement(current, span, StatementKind::TaskCancel { task });
                (current, Some(Operand::Constant(Constant::Void)))
            }
            TaskHandleMethod::Detach => {
                // 规范 T-04：`std.task.detach` 的库函数实现走这个内建方法，
                // 与 `cancel` 一样只发一条任务语句并返回 `Void`。
                self.push_statement(current, span, StatementKind::TaskDetach { task });
                (current, Some(Operand::Constant(Constant::Void)))
            }
            TaskHandleMethod::CheckCancelled => {
                let local = self.alloc_temp(scope, span);
                self.push_statement(current, span, StatementKind::StorageLive { local });
                self.push_statement(
                    current,
                    span,
                    StatementKind::TaskCheckCancelled {
                        task,
                        result: Place::local(local),
                    },
                );
                (current, Some(Operand::Place(Place::local(local))))
            }
            TaskHandleMethod::TryJoin => {
                // 规范 T-04：非阻塞 join。先用 `qlrt_task_try_join` 查询，
                // 已结束走 join 分支读回结果并释放句柄；未结束走 detach 分支
                // 把任务交给运行时收尾（A-03），两条分支在 cont 汇合。
                // 丢弃形态（`t.try_join();`）不材料化 `Option[T]`：单文件程序
                // 里没有 `Option` 的枚举声明，codegen 无从构造它的值。
                let cont = self.new_block(span);
                let join_block = self.new_block(span);
                let detach_block = self.new_block(span);
                let ready = self.alloc_temp(scope, span);
                let option = if call.discard {
                    None
                } else {
                    Some(self.alloc_temp(scope, span))
                };
                let option_ty = self
                    .typeck
                    .expr_ty(call.expr_id)
                    .cloned()
                    .unwrap_or_else(|| ql_typeck::Ty::Import {
                        path: "std.option.Option".to_owned(),
                        args: vec![call.result_ty.clone()],
                    });
                self.push_statement(current, span, StatementKind::StorageLive { local: ready });
                self.push_statement(
                    current,
                    span,
                    StatementKind::TaskTryJoin {
                        task: task.clone(),
                        ready: Place::local(ready),
                        result: option.map(Place::local),
                        result_ty: option_ty,
                    },
                );
                self.set_terminator(
                    current,
                    span,
                    TerminatorKind::Branch {
                        condition: Operand::Place(Place::local(ready)),
                        then_target: join_block,
                        else_target: detach_block,
                    },
                );
                if call.discard {
                    self.push_statement(
                        join_block,
                        span,
                        StatementKind::TaskJoin {
                            task: task.clone(),
                            result: None,
                        },
                    );
                    self.set_terminator(join_block, span, TerminatorKind::Goto { target: cont });
                    self.push_statement(detach_block, span, StatementKind::TaskDetach { task });
                    self.set_terminator(detach_block, span, TerminatorKind::Goto { target: cont });
                    return (cont, None);
                }

                // `option` 只在 discard 分支是 `None`，而 discard 已在上面提前
                // 返回；走到这里还是 `None`，说明「丢弃判定」与「结果材料化」脱节，
                // 是 lowering 自己的不变量被打破，而不是用户程序错误，所以用
                // panic 立即定位而非静默继续。
                let option = option.expect("materialized try_join must have an option place");
                if result_ty_is_unit(call.result_ty) {
                    self.push_statement(
                        join_block,
                        span,
                        StatementKind::TaskJoin {
                            task: task.clone(),
                            result: None,
                        },
                    );
                    self.push_statement(
                        join_block,
                        span,
                        StatementKind::Assign {
                            place: Place::local(option),
                            value: Rvalue::AggregateTupleStruct {
                                path: ql_ast::Path::new(vec!["Some".to_owned()]),
                                items: vec![Operand::Constant(Constant::Void)],
                            },
                        },
                    );
                } else {
                    let payload = self.alloc_temp(scope, span);
                    self.push_statement(
                        join_block,
                        span,
                        StatementKind::StorageLive { local: payload },
                    );
                    self.push_statement(
                        join_block,
                        span,
                        StatementKind::TaskJoin {
                            task: task.clone(),
                            result: Some(Place::local(payload)),
                        },
                    );
                    self.push_statement(
                        join_block,
                        span,
                        StatementKind::Assign {
                            place: Place::local(option),
                            value: Rvalue::AggregateTupleStruct {
                                path: ql_ast::Path::new(vec!["Some".to_owned()]),
                                items: vec![Operand::Place(Place::local(payload))],
                            },
                        },
                    );
                }
                self.set_terminator(join_block, span, TerminatorKind::Goto { target: cont });
                self.push_statement(detach_block, span, StatementKind::TaskDetach { task });
                self.push_statement(
                    detach_block,
                    span,
                    StatementKind::Assign {
                        place: Place::local(option),
                        value: Rvalue::AggregateTupleStruct {
                            path: ql_ast::Path::new(vec!["None".to_owned()]),
                            items: Vec::new(),
                        },
                    },
                );
                self.set_terminator(detach_block, span, TerminatorKind::Goto { target: cont });
                (cont, Some(Operand::Place(Place::local(option))))
            }
        }
    }

    /// 语句式 `go f(args);`：结果由运行时丢弃，任务挂靠最内层 nursery（C-04）。
    fn lower_go_statement(
        &mut self,
        expr_id: ExprId,
        call: ExprId,
        current: BasicBlockId,
        scope: ScopeId,
    ) -> BasicBlockId {
        let span = self.hir.expr(expr_id).span;
        let ExprKind::Call { callee, args } = &self.hir.expr(call).kind else {
            // 解析器保证 `go` 的操作数是调用；类型检查已报错，这里不再造 IR。
            return current;
        };
        let result_ty = self
            .typeck
            .expr_ty(call)
            .cloned()
            .unwrap_or(ql_typeck::Ty::Unknown);
        let lowered = self.lower_call_components(*callee, args, current, scope);
        self.transfer_go_callee_ownership(*callee, lowered.current, &lowered.callee);
        self.push_statement(
            lowered.current,
            span,
            StatementKind::TaskSpawnScope {
                callee: lowered.callee,
                args: lowered.args,
                type_arguments: lowered.type_arguments,
                length_arguments: lowered.length_arguments,
                result_ty,
            },
        );
        lowered.current
    }

    /// 句柄式 `go f(args)`：产出一个可消费的 `Task[T]` 值（C-01/T-01）。
    fn lower_go_handle(
        &mut self,
        expr_id: ExprId,
        call: ExprId,
        current: BasicBlockId,
        scope: ScopeId,
    ) -> (BasicBlockId, Operand) {
        let span = self.hir.expr(expr_id).span;
        let result_ty = match self.typeck.expr_ty(expr_id) {
            Some(ql_typeck::Ty::TaskHandle(result)) => (**result).clone(),
            _ => self
                .typeck
                .expr_ty(call)
                .cloned()
                .unwrap_or(ql_typeck::Ty::Unknown),
        };
        let ExprKind::Call { callee, args } = &self.hir.expr(call).kind else {
            return (current, Operand::Constant(Constant::Void));
        };
        let lowered = self.lower_call_components(*callee, args, current, scope);
        self.transfer_go_callee_ownership(*callee, lowered.current, &lowered.callee);
        self.materialize_rvalue(
            lowered.current,
            scope,
            span,
            Rvalue::TaskSpawn {
                callee: lowered.callee,
                args: lowered.args,
                type_arguments: lowered.type_arguments,
                length_arguments: lowered.length_arguments,
                result_ty,
            },
        )
    }

    /// `go` 的 callee 是 callable 值时（闭包字面量或函数值绑定），任务帧持有
    /// 它的副本，所以 spawn 点必须让出所有权：清掉源绑定的 drop flag，否则
    /// 调用方析构与任务帧会重复释放同一份闭包环境（E-04 / D4）。
    ///
    /// 闭包字面量先被 materialize 成临时量，临时量没有 drop flag，这一步是
    /// no-op；`let f = …; go f()` 这类绑定才有 flag 需要清。
    fn transfer_go_callee_ownership(
        &mut self,
        callee_expr: ExprId,
        current: BasicBlockId,
        callee: &Operand,
    ) {
        let callable = self
            .typeck
            .expr_ty(callee_expr)
            .is_some_and(|ty| matches!(ty, ql_typeck::Ty::Callable { .. }))
            || matches!(
                callee,
                Operand::Place(place)
                    if place.projections.is_empty()
                        && self
                            .local_ty(place.base)
                            .is_some_and(|ty| matches!(ty, ql_typeck::Ty::Callable { .. }))
            );
        if callable {
            self.emit_move_clears(current, callee);
        }
    }

    fn lower_expr_statement(
        &mut self,
        expr_id: ExprId,
        current: BasicBlockId,
        scope: ScopeId,
    ) -> BasicBlockId {
        let expr = self.hir.expr(expr_id);
        // 语句位置的 `if` 只有两支尾值类型一致时才能共用目标槽；判不出公共
        // 类型时必须按语句降低，见 [`Self::statement_if_needs_per_branch_discard`]。
        let per_branch_discard = matches!(&expr.kind, ExprKind::If { .. })
            && self.statement_if_needs_per_branch_discard(expr_id);

        match &expr.kind {
            // 语句式 `go f(args);`：结果丢弃，任务挂到最内层 nursery（C-04）。
            // typeck 把该表达式记为 Void/Never；句柄式 `go` 不应出现在纯语句
            // 位置（仿射性会被 typeck 拒绝），这里保守地按表达式降低，绝不
            // 静默丢弃句柄。
            ExprKind::Go(call) => {
                if matches!(
                    self.typeck.expr_ty(expr_id),
                    Some(ql_typeck::Ty::TaskHandle(_))
                ) {
                    let (current, _) = self.lower_go_handle(expr_id, *call, current, scope);
                    current
                } else {
                    self.lower_go_statement(expr_id, *call, current, scope)
                }
            }
            ExprKind::Call { callee, args } => {
                // `t.join();` / `t.cancel();` 等内建任务方法先于普通调用拦截。
                if let Some((method, object, result_ty)) = self.task_handle_method(*callee) {
                    let (current, _) = self.lower_task_handle_method(
                        TaskHandleCall {
                            expr_id,
                            method,
                            object,
                            result_ty: &result_ty,
                            discard: true,
                        },
                        current,
                        scope,
                    );
                    return current;
                }
                let (current, value) =
                    self.lower_call_rvalue(expr_id, *callee, args, current, scope);
                // M6b1：被丢弃的返回值在这里就地析构。语句位置没有绑定接住它，
                // 作用域退出时也没有 cleanup 认识这个临时值。是否插析构由安全闸
                // （`discard_needs_drop`）决定。
                if let Some(ty) = self.discard_needs_drop(expr_id) {
                    let (current, operand) =
                        self.materialize_rvalue(current, scope, expr.span, value);
                    return self
                        .emit_discarded_operand_drop(current, scope, expr.span, ty, operand);
                }
                self.push_statement(current, expr.span, StatementKind::Eval { value });
                current
            }
            ExprKind::Binary {
                left,
                op: BinaryOp::Assign,
                right,
            } => {
                let (current, place) = self.lower_expr_to_place(*left, current, scope);
                let (current, value) = self.lower_expr_to_operand(*right, current, scope);
                let place_ty = self.typeck.expr_ty(*left).cloned();
                let current = self.emit_reassignment_old_value_drop(
                    current,
                    scope,
                    &place,
                    place_ty.as_ref(),
                    &value,
                );
                self.push_statement(
                    current,
                    expr.span,
                    StatementKind::Assign {
                        place: place.clone(),
                        value: Rvalue::Use(value),
                    },
                );
                self.emit_reassignment_flags(current, &place);
                current
            }
            ExprKind::If { condition, then_branch, else_branch } if per_branch_discard => {
                let condition = *condition;
                let then_branch = *then_branch;
                let else_branch = *else_branch;
                self.lower_statement_if(
                    expr_id,
                    condition,
                    then_branch,
                    else_branch,
                    current,
                    scope,
                )
            }
            _ => {
                let (current, operand) = self.lower_expr_to_operand(expr_id, current, scope);
                // M6b1：`if` / 块表达式作为语句时，它的值同样被丢弃。
                // 只处置本语句新建的临时值：普通绑定的 place 在这类语句里只是被
                // 「读」（`a;` 不清 drop flag），就地析构会与作用域退出重复。
                match (self.discard_expression_needs_drop(expr_id), operand) {
                    (Some(ty), Operand::Place(place))
                        if place.projections.is_empty()
                            && matches!(self.body.local(place.base).kind, LocalKind::Temp) =>
                    {
                        self.emit_place_drop(current, scope, expr.span, ty, place)
                    }
                    (Some(ty), operand @ Operand::Constant(_)) => {
                        let (current, local) =
                            self.materialize_operand(current, scope, expr.span, operand);
                        self.emit_place_drop(current, scope, expr.span, ty, Place::local(local))
                    }
                    _ => current,
                }
            }
        }
    }

    /// 语句位置的 `if` 是否必须按「每支各自丢弃尾值」降低。
    ///
    /// 语义依据：语句位置没有值接收者，按 Go 的语句 `if` 处理——两支各自求值、
    /// 不要求尾值同类型；只有值位置才是 Rust 式的「两支必须统一到公共类型」
    /// （typeck 的 `check_expr` / `unify_flowing_branch_types` 已强制，`Never`
    /// 可发散）。`check_expr_statement` 相应把语句化 `if` 记成 `Void`，MIR 必须
    /// 与这个「无值」结论一致。
    ///
    /// 两支尾值类型一致时，值路径可以用一个共享目标临时值接住它们、在 join 后
    /// 统一析构；类型对不上（或一支有值、一支没有）时，这个临时值没有公共类型
    /// 可分配——后端只能按先到的一支给它定类型，另一支按自己的类型写入，于是
    /// 生成 `alloca i1` 收 `store i64` 的坏 IR。这种 `if` 必须按语句降低：两支
    /// 各自在分支内丢弃尾值，不需要任何共享槽。
    ///
    /// 没有 `else` 的 `if` 只有一个分支会给值路径的共享目标槽赋值：else 路径上
    /// 该槽仍是 `Void`，join 之后统一析构会销毁一个可能从未构造过的值，所以值
    /// 路径不能安全地丢弃 then 块的尾临时值。只要这个尾值本身需要析构，就必须
    /// 按语句降低，让它在 then 块自己的作用域退出时析构；尾值不需要析构时沿用
    /// 值路径，保持既有 MIR/IR 不变。
    fn statement_if_needs_per_branch_discard(&self, expr_id: ExprId) -> bool {
        let ExprKind::If {
            then_branch,
            else_branch,
            ..
        } = &self.hir.expr(expr_id).kind
        else {
            return false;
        };
        let Some(else_branch) = else_branch else {
            return self.block_tail_needs_per_branch_discard(*then_branch);
        };
        if self.discarded_expression_ty(expr_id).is_some() {
            return false;
        }
        self.block_value_ty(*then_branch).is_some()
            || self.discarded_expression_ty(*else_branch).is_some()
    }

    /// 语句位置 `if` 的结构化降低：两支各自按语句处理，不建立共享目标槽。
    ///
    /// 分支尾值是否析构由 [`Self::lower_expr_statement`] 在各支内部决定；每支
    /// 只写自己的绑定，类型不一致也不会出现两种类型写同一个槽的情况。`else`
    /// 是块时它自己的作用域与 `defer` / 析构照常运行；`else if` 递归回到本
    /// 路径（内层 `if` 同样是语句位置）。
    fn lower_statement_if(
        &mut self,
        expr_id: ExprId,
        condition: ExprId,
        then_branch: BlockId,
        else_branch: Option<ExprId>,
        current: BasicBlockId,
        scope: ScopeId,
    ) -> BasicBlockId {
        let span = self.hir.expr(expr_id).span;
        let (condition_block, condition_value) =
            self.lower_expr_to_operand(condition, current, scope);
        let then_entry = self.new_block(self.hir.block(then_branch).span);
        let join = self.new_block(span);
        let else_entry = if else_branch.is_some() {
            Some(self.new_block(span))
        } else {
            None
        };
        self.set_terminator(
            condition_block,
            span,
            TerminatorKind::Branch {
                condition: condition_value,
                then_target: then_entry,
                else_target: else_entry.unwrap_or(join),
            },
        );

        let then_scope = self.alloc_scope(
            self.hir.block(then_branch).span,
            ScopeKind::Block,
            Some(scope),
        );
        self.lower_scoped_block(then_branch, then_entry, then_scope, None, join);

        if let Some(else_expr) = else_branch {
            let else_entry = else_entry.expect("the else branch allocated its entry block");
            match &self.hir.expr(else_expr).kind {
                ExprKind::Block(block_id) => {
                    let block_id = *block_id;
                    let else_scope = self.alloc_scope(
                        self.hir.block(block_id).span,
                        ScopeKind::Block,
                        Some(scope),
                    );
                    self.lower_scoped_block(block_id, else_entry, else_scope, None, join);
                }
                ExprKind::Unsafe(block_id) => {
                    let block_id = *block_id;
                    let else_scope = self.alloc_scope(
                        self.hir.block(block_id).span,
                        ScopeKind::UnsafeBlock,
                        Some(scope),
                    );
                    self.lower_scoped_block(block_id, else_entry, else_scope, None, join);
                }
                _ => {
                    let final_block = self.lower_expr_statement(else_expr, else_entry, scope);
                    self.set_terminator(final_block, span, TerminatorKind::Goto { target: join });
                }
            }
        }

        join
    }

    fn lower_expr_to_operand(
        &mut self,
        expr_id: ExprId,
        current: BasicBlockId,
        scope: ScopeId,
    ) -> (BasicBlockId, Operand) {
        let expr = self.hir.expr(expr_id);

        // 任务句柄内建方法必须先于普通调用/字段路径拦截：typeck 不给这些
        // 成员表达式写 `MemberTarget`，落到普通路径会被当成字段访问。
        if let ExprKind::Call { callee, .. } = &expr.kind
            && let Some((method, object, result_ty)) = self.task_handle_method(*callee)
        {
            let (current, value) = self.lower_task_handle_method(
                TaskHandleCall {
                    expr_id,
                    method,
                    object,
                    result_ty: &result_ty,
                    discard: false,
                },
                current,
                scope,
            );
            return (current, value.unwrap_or(Operand::Constant(Constant::Void)));
        }

        match &expr.kind {
            ExprKind::Name(name) => (current, self.lower_name_operand(expr_id, name, scope)),
            ExprKind::Integer(value) => {
                let builtin = self
                    .typeck
                    .expr_ty(expr_id)
                    .map(|ty| match ty {
                        ql_typeck::Ty::Builtin(builtin) => *builtin,
                        _ => ql_resolve::BuiltinType::Int,
                    })
                    .unwrap_or(ql_resolve::BuiltinType::Int);
                (
                    current,
                    Operand::Constant(Constant::Integer {
                        value: value.clone(),
                        ty: builtin,
                    }),
                )
            }
            ExprKind::String { value, is_format } => (
                current,
                Operand::Constant(Constant::String {
                    value: value.clone(),
                    is_format: *is_format,
                }),
            ),
            ExprKind::Bool(value) => (current, Operand::Constant(Constant::Bool(*value))),
            ExprKind::NoneLiteral => (current, Operand::Constant(Constant::None)),
            ExprKind::Member { field, .. } => {
                if let Some(path) = self.unit_enum_variant_expr_path(expr_id) {
                    self.materialize_rvalue(
                        current,
                        scope,
                        expr.span,
                        Rvalue::AggregateTupleStruct {
                            path,
                            items: Vec::new(),
                        },
                    )
                } else if let Some(MemberTarget::Method(target)) =
                    self.typeck.member_target(expr_id)
                {
                    (
                        current,
                        Operand::Constant(Constant::Function {
                            function: method_function_ref(self.hir, target),
                            name: field.clone(),
                        }),
                    )
                } else {
                    let (current, place) = self.lower_expr_to_place(expr_id, current, scope);
                    (current, Operand::Place(place))
                }
            }
            ExprKind::Bracket { .. } => {
                let (current, place) = self.lower_expr_to_place(expr_id, current, scope);
                (current, Operand::Place(place))
            }
            ExprKind::Tuple(items) => {
                let (current, items) = self.lower_owned_operands(items, current, scope, expr_id);
                self.materialize_rvalue(current, scope, expr.span, Rvalue::Tuple(items))
            }
            ExprKind::Array(items) => {
                let (current, items) = self.lower_owned_operands(items, current, scope, expr_id);
                self.materialize_rvalue(current, scope, expr.span, Rvalue::Array(items))
            }
            ExprKind::RepeatArray { value, len, .. } => {
                let (current, value) = self.lower_expr_to_operand(*value, current, scope);
                self.emit_move_clears(current, &value);
                self.materialize_rvalue(
                    current,
                    scope,
                    expr.span,
                    Rvalue::RepeatArray {
                        value,
                        len: len.clone(),
                    },
                )
            }
            ExprKind::Call { callee, args } => {
                let (current, value) =
                    self.lower_call_rvalue(expr_id, *callee, args, current, scope);
                self.materialize_rvalue(current, scope, expr.span, value)
            }
            ExprKind::StructLiteral { path, fields } => {
                let mut current = current;
                let mut lowered = Vec::with_capacity(fields.len());
                for field in fields {
                    let (next, value) = self.lower_expr_to_operand(field.value, current, scope);
                    current = next;
                    self.emit_aggregate_takes_ownership(current, expr_id, &value);
                    lowered.push(AggregateField {
                        name: field.name.clone(),
                        value,
                    });
                }
                // 省略的字段由声明里的默认值补齐：默认值同样在字面量所在处求值，
                // 于是 codegen 总能按声明布局组装出完整的聚合体。
                for (name, default) in self.struct_literal_default_fields(expr_id) {
                    let (next, value) = self.lower_expr_to_operand(default, current, scope);
                    current = next;
                    self.emit_aggregate_takes_ownership(current, expr_id, &value);
                    lowered.push(AggregateField { name, value });
                }
                self.materialize_rvalue(
                    current,
                    scope,
                    expr.span,
                    Rvalue::AggregateStruct {
                        path: path.clone(),
                        fields: lowered,
                    },
                )
            }
            ExprKind::Binary {
                left,
                op: BinaryOp::Assign,
                right,
            } => {
                let (current, place) = self.lower_expr_to_place(*left, current, scope);
                let (current, value) = self.lower_expr_to_operand(*right, current, scope);
                let place_ty = self.typeck.expr_ty(*left).cloned();
                let current = self.emit_reassignment_old_value_drop(
                    current,
                    scope,
                    &place,
                    place_ty.as_ref(),
                    &value,
                );
                self.push_statement(
                    current,
                    expr.span,
                    StatementKind::Assign {
                        place: place.clone(),
                        value: Rvalue::Use(value.clone()),
                    },
                );
                self.emit_reassignment_flags(current, &place);
                let (current, local) = self.materialize_operand(current, scope, expr.span, value);
                (current, Operand::Place(Place::local(local)))
            }
            ExprKind::Binary {
                op: BinaryOp::AndAnd | BinaryOp::OrOr,
                ..
            } => {
                let target = self.alloc_temp(scope, expr.span);
                self.push_statement(
                    current,
                    expr.span,
                    StatementKind::StorageLive { local: target },
                );
                let join = self.new_block(expr.span);
                self.lower_expr_into_target(expr_id, current, scope, Place::local(target), join);
                (join, Operand::Place(Place::local(target)))
            }
            // M4.1：`String + String` 是内建拼接。用类型检查结果判定，而不是
            // 继续把 `+` 交给后端 —— 同一段 `+` 在数值上是算术、在这里是
            // 「分配 + 两段 memcpy + 消耗两个操作数」，MIR 显式区分开。
            ExprKind::Binary {
                left,
                op: BinaryOp::Add,
                right,
            } if matches!(
                self.typeck.expr_ty(expr_id),
                Some(ql_typeck::Ty::Builtin(BuiltinType::String))
            ) =>
            {
                let (current, left) = self.lower_expr_to_operand(*left, current, scope);
                let (current, right) = self.lower_expr_to_operand(*right, current, scope);
                self.materialize_rvalue(
                    current,
                    scope,
                    expr.span,
                    Rvalue::StringConcat { left, right },
                )
            }
            ExprKind::Binary { left, op, right } => {
                // M4.2a：这条 `+` 已被类型检查决议成用户方法（`a + b` 等价于
                // `a.op_add(b)`）。语义由方法体决定（接收者可能被消费，返回类型
                // 也可能不是数值），所以不能把操作数当算术交给后端；这里改走
                // 普通方法调用，后续的移动清理、drop 与泛型实例化与手写的
                // `a.op_add(b)` 走完全相同的路径。
                if let Some(MemberTarget::Method(target)) = self.typeck.member_target(expr_id) {
                    let lowered =
                        self.lower_operator_call(expr_id, target, *left, *right, current, scope);
                    return self.materialize_rvalue(
                        lowered.current,
                        scope,
                        expr.span,
                        Rvalue::Call {
                            callee: lowered.callee,
                            args: lowered.args,
                            type_arguments: lowered.type_arguments,
                            length_arguments: lowered.length_arguments,
                        },
                    );
                }
                let (current, left) = self.lower_expr_to_operand(*left, current, scope);
                let (current, right) = self.lower_expr_to_operand(*right, current, scope);
                self.materialize_rvalue(
                    current,
                    scope,
                    expr.span,
                    Rvalue::Binary {
                        left,
                        op: *op,
                        right,
                    },
                )
            }
            ExprKind::Unary { op, expr: inner } => {
                let (current, operand) = self.lower_expr_to_operand(*inner, current, scope);
                self.materialize_rvalue(
                    current,
                    scope,
                    expr.span,
                    Rvalue::Unary { op: *op, operand },
                )
            }
            ExprKind::Cast { expr: inner, ty } => {
                let target_ty = self
                    .typeck
                    .expr_ty(expr_id)
                    .cloned()
                    .unwrap_or_else(|| ql_typeck::lower_type(self.hir, self.resolution, *ty));
                let (current, operand) = self.lower_expr_to_operand(*inner, current, scope);
                self.materialize_rvalue(
                    current,
                    scope,
                    expr.span,
                    Rvalue::Cast {
                        operand,
                        ty: target_ty,
                    },
                )
            }
            ExprKind::SizeOf { ty, is_align } => {
                // The size is a fact about the backend's layout, so MIR keeps the
                // type unresolved and lets the backend substitute its instantiation
                // in before folding it to an integer literal.
                let measured_ty = ql_typeck::lower_type(self.hir, self.resolution, *ty);
                self.materialize_rvalue(
                    current,
                    scope,
                    expr.span,
                    Rvalue::SizeOf {
                        ty: measured_ty,
                        is_align: *is_align,
                    },
                )
            }
            ExprKind::Closure {
                is_move,
                params,
                body,
            } => {
                let captures = self.collect_closure_captures(*body);
                // P2b1：`move` 闭包也 lower body（捕获是无析构标量时可按值复制进
                // env）；拥有型捕获的 `move` 仍留给 P2b2，可变/模式绑定捕获继续
                // 返回 `None`，由后端报「无法 lower」而不是在这里硬拒绝。
                let capture_bindings = captures
                    .iter()
                    .map(|capture| {
                        let local = self.body.local(capture.local);
                        if local.mutable {
                            return None;
                        }
                        match &local.origin {
                            LocalOrigin::Binding(hir_local) => {
                                Some(CaptureBinding::Local(*hir_local))
                            }
                            LocalOrigin::Param { index }
                            | LocalOrigin::CapturedParam { index, .. } => {
                                Some(CaptureBinding::Param {
                                    index: *index,
                                    name: local.name.clone(),
                                    span: local.span,
                                })
                            }
                            _ => None,
                        }
                    })
                    .collect::<Option<Vec<_>>>()
                    .unwrap_or_default();
                // P2b2a：`move` 闭包只在捕获全是 copy-like 时才能按位复制进 env；
                // `String`/`TaskHandle` 等拥有型捕获留给 P2b2 的 owning-capture lowering。
                let move_captures_lowerable = !*is_move
                    || captures.iter().all(|capture| {
                        self.local_ty(capture.local).is_some_and(|ty| {
                            self.typeck.drop_impls().is_copy_like_capture_ty(&ty)
                        })
                    });
                let param_locals = params.clone();
                let params = params
                    .iter()
                    .map(|local_id| self.hir.local(*local_id).name.clone())
                    .collect();
                let lowered_body =
                    (move_captures_lowerable && capture_bindings.len() == captures.len()).then(
                        || {
                            Box::new(self.lower_closure_body(
                                expr.span,
                                capture_bindings.clone(),
                                param_locals.clone(),
                                *body,
                            ))
                        },
                    );
                let closure = self.body.alloc_closure(ClosureDecl {
                    expr: expr_id,
                    span: expr.span,
                    is_move: *is_move,
                    params,
                    param_locals,
                    capture_bindings,
                    captures,
                    body: *body,
                    lowered_body,
                });
                self.materialize_rvalue(current, scope, expr.span, Rvalue::Closure { closure })
            }
            ExprKind::Question(inner) => {
                let (current, operand) = self.lower_expr_to_operand(*inner, current, scope);
                let (current, scrutinee) =
                    self.materialize_operand(current, scope, expr.span, operand);
                self.lower_question(expr_id, current, scope, scrutinee, expr.span)
            }
            // 句柄式 `go f(args)` 产出 `Task[T]`；任务入口由后端生成 thunk，
            // 绝不退化成同步调用（E-01）。
            ExprKind::Go(call) => self.lower_go_handle(expr_id, *call, current, scope),
            ExprKind::Scope(block_id) => {
                let target = self.alloc_temp(scope, expr.span);
                self.push_statement(
                    current,
                    expr.span,
                    StatementKind::StorageLive { local: target },
                );
                let join = self.new_block(expr.span);
                // 显式 `scope {}` 是独立 nursery（C-07）：进入块之前先
                // `qlrt_scope_enter`，块退出时由 emit_scope_exit 统一 join。
                let child = self.alloc_nursery_scope(
                    self.hir.block(*block_id).span,
                    ScopeKind::Block,
                    Some(scope),
                );
                self.push_statement(
                    current,
                    expr.span,
                    StatementKind::ScopeEnter { scope: child },
                );
                self.lower_scoped_block(
                    *block_id,
                    current,
                    child,
                    Some(Place::local(target)),
                    join,
                );
                (join, Operand::Place(Place::local(target)))
            }
            ExprKind::Block(_)
            | ExprKind::Unsafe(_)
            | ExprKind::If { .. }
            | ExprKind::Match { .. } => {
                let target = self.alloc_temp(scope, expr.span);
                self.push_statement(
                    current,
                    expr.span,
                    StatementKind::StorageLive { local: target },
                );
                let join = self.new_block(expr.span);
                self.lower_expr_into_target(expr_id, current, scope, Place::local(target), join);
                (join, Operand::Place(Place::local(target)))
            }
        }
    }

    /// Lower `expr?` into the success/failure branch the operator means.
    ///
    /// The success edge continues with the unwrapped value; the failure edge
    /// rebuilds the function's error value out of the operand's error payload and
    /// leaves through [`Self::emit_scope_exit`], exactly like `return` does, so
    /// every `defer` and every destructor of the scopes in between still runs.
    fn lower_question(
        &mut self,
        expr_id: ExprId,
        entry: BasicBlockId,
        scope: ScopeId,
        scrutinee: LocalId,
        span: ql_span::Span,
    ) -> (BasicBlockId, Operand) {
        let scrutinee_operand = Operand::Place(Place::local(scrutinee));
        // Typeck already rejected a `?` it could not type, so there is no plan to
        // lower against and the value passes through unchanged.
        let Some(plan) = self.typeck.question_plan(expr_id).cloned() else {
            return (entry, scrutinee_operand);
        };

        let success_local = self.alloc_temp(scope, span);
        self.push_statement(
            entry,
            span,
            StatementKind::StorageLive {
                local: success_local,
            },
        );
        let error_local = plan.error_variant.and_then(|_| {
            plan.error.as_ref().map(|_| {
                let local = self.alloc_temp(scope, span);
                self.push_statement(entry, span, StatementKind::StorageLive { local });
                local
            })
        });

        let success_block = self.new_block(span);
        let error_block = self.new_block(span);
        self.set_terminator(
            entry,
            span,
            TerminatorKind::Question {
                value: scrutinee_operand,
                success_variant: plan.success_variant,
                success_local,
                error_variant: plan.error_variant,
                error_local,
                success_target: success_block,
                error_target: error_block,
            },
        );

        self.lower_question_error_path(expr_id, error_block, scope, error_local, span);
        (success_block, Operand::Place(Place::local(success_local)))
    }

    /// The failure edge of `?`: build the value the caller receives, then exit
    /// every scope in between through the ordinary scope exit sequence.
    fn lower_question_error_path(
        &mut self,
        expr_id: ExprId,
        block: BasicBlockId,
        scope: ScopeId,
        error_local: Option<LocalId>,
        span: ql_span::Span,
    ) {
        let Some(plan) = self.typeck.question_plan(expr_id).cloned() else {
            self.set_terminator(block, span, TerminatorKind::Terminate);
            return;
        };
        let Some(error_variant) = plan.error_variant else {
            self.set_terminator(block, span, TerminatorKind::Terminate);
            return;
        };
        let Some(error_variant_name) = plan.fallible.variant_name(error_variant, self.hir) else {
            self.set_terminator(block, span, TerminatorKind::Terminate);
            return;
        };

        let mut items = Vec::new();
        if let Some(error_local) = error_local {
            // The payload moves into the rebuilt error value, so its own
            // destructor must not also run on the way out.
            items.push(Operand::Place(Place::local(error_local)));
            self.emit_move_clears(block, &Operand::Place(Place::local(error_local)));
        }
        self.assign_error_value(block, scope, items, &error_variant_name, span);
    }

    /// Store the rebuilt error value into the return slot and leave.
    fn assign_error_value(
        &mut self,
        block: BasicBlockId,
        scope: ScopeId,
        items: Vec<Operand>,
        error_variant_name: &str,
        span: ql_span::Span,
    ) {
        let (current, value) = self.materialize_rvalue(
            block,
            scope,
            span,
            Rvalue::AggregateTupleStruct {
                path: Path::new(vec![error_variant_name.to_owned()]),
                items,
            },
        );
        self.push_statement(
            current,
            span,
            StatementKind::Assign {
                place: Place::local(self.body.return_local),
                value: Rvalue::Use(value.clone()),
            },
        );
        self.emit_move_clears(current, &value);
        let current = self.emit_scope_exit(current, scope, None, true);
        self.set_terminator(
            current,
            span,
            TerminatorKind::Goto {
                target: self.body.return_block,
            },
        );
    }

    fn lower_expr_into_target(
        &mut self,
        expr_id: ExprId,
        entry: BasicBlockId,
        scope: ScopeId,
        target: Place,
        join: BasicBlockId,
    ) {
        let expr = self.hir.expr(expr_id);

        // 任务方法调用作为某个目标 place 的值（else 分支尾值、match 臂尾值等）。
        if let ExprKind::Call { callee, .. } = &expr.kind
            && let Some((method, object, result_ty)) = self.task_handle_method(*callee)
        {
            let (current, value) = self.lower_task_handle_method(
                TaskHandleCall {
                    expr_id,
                    method,
                    object,
                    result_ty: &result_ty,
                    discard: false,
                },
                entry,
                scope,
            );
            if let Some(value) = value {
                self.push_statement(
                    current,
                    expr.span,
                    StatementKind::Assign {
                        place: target,
                        value: Rvalue::Use(value),
                    },
                );
            }
            self.set_terminator(current, expr.span, TerminatorKind::Goto { target: join });
            return;
        }

        match &expr.kind {
            ExprKind::Block(block_id) => {
                let child = self.alloc_scope(
                    self.hir.block(*block_id).span,
                    ScopeKind::Block,
                    Some(scope),
                );
                self.lower_scoped_block(*block_id, entry, child, Some(target), join);
            }
            ExprKind::Unsafe(block_id) => {
                let child = self.alloc_scope(
                    self.hir.block(*block_id).span,
                    ScopeKind::UnsafeBlock,
                    Some(scope),
                );
                self.lower_scoped_block(*block_id, entry, child, Some(target), join);
            }
            ExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                if else_branch.is_none() {
                    self.push_statement(
                        entry,
                        expr.span,
                        StatementKind::Assign {
                            place: target.clone(),
                            value: Rvalue::Use(Operand::Constant(Constant::Void)),
                        },
                    );
                    // 无 `else` 的 `if` 只产出 Void。then 块的尾表达式在这个位置
                    // 没有被任何绑定接住：值路径把它写进调用方的目标 place，而该
                    // place 在 else 路径上仍是 Void，join 之后统一析构会销毁一个
                    // 可能从未构造过的值。只要尾临时值本身需要析构，就改按语句
                    // 降低 then 块，让它在块作用域退出时析构——函数体尾、块尾的
                    // 同形状临时值也因此不再泄漏。
                    if self.block_tail_needs_per_branch_discard(*then_branch) {
                        let final_block = self.lower_statement_if(
                            expr_id,
                            *condition,
                            *then_branch,
                            None,
                            entry,
                            scope,
                        );
                        self.set_terminator(
                            final_block,
                            expr.span,
                            TerminatorKind::Goto { target: join },
                        );
                        return;
                    }
                }

                let (condition_block, condition_value) =
                    self.lower_expr_to_operand(*condition, entry, scope);
                let then_entry = self.new_block(self.hir.block(*then_branch).span);
                let else_entry = if else_branch.is_some() {
                    self.new_block(expr.span)
                } else {
                    join
                };
                self.set_terminator(
                    condition_block,
                    expr.span,
                    TerminatorKind::Branch {
                        condition: condition_value,
                        then_target: then_entry,
                        else_target: else_entry,
                    },
                );

                let then_scope = self.alloc_scope(
                    self.hir.block(*then_branch).span,
                    ScopeKind::Block,
                    Some(scope),
                );
                self.lower_scoped_block(
                    *then_branch,
                    then_entry,
                    then_scope,
                    Some(target.clone()),
                    join,
                );

                if let Some(else_expr) = else_branch {
                    self.lower_expr_into_target(*else_expr, else_entry, scope, target, join);
                }
            }
            ExprKind::Match { value, arms } => {
                let (dispatch, scrutinee) = self.lower_expr_to_operand(*value, entry, scope);
                let (dispatch, scrutinee) =
                    self.materialize_operand(dispatch, scope, expr.span, scrutinee);

                let mut lowered_arms = Vec::with_capacity(arms.len());
                for arm in arms {
                    let arm_entry = self.new_block(self.hir.expr(arm.body).span);
                    let arm_scope = self.alloc_scope(
                        self.hir.expr(arm.body).span,
                        ScopeKind::MatchArm,
                        Some(scope),
                    );
                    self.emit_pattern_binding(
                        arm_entry,
                        arm.pattern,
                        arm_scope,
                        false,
                        Operand::Place(Place::local(scrutinee)),
                    );
                    self.lower_expr_into_target(
                        arm.body,
                        arm_entry,
                        arm_scope,
                        target.clone(),
                        join,
                    );
                    lowered_arms.push(MatchArmTarget {
                        pattern: arm.pattern,
                        guard: arm.guard,
                        target: arm_entry,
                    });
                }

                // A match that typeck already rejected leaves no arm to run when no pattern
                // matches, so the fallthrough traps instead of reading an uninitialized local.
                let else_target = if self.typeck.match_is_nonexhaustive(expr_id) {
                    self.new_block(expr.span)
                } else {
                    join
                };
                self.set_terminator(
                    dispatch,
                    expr.span,
                    TerminatorKind::Match {
                        scrutinee: Operand::Place(Place::local(scrutinee)),
                        arms: lowered_arms,
                        else_target,
                    },
                );
            }
            ExprKind::Binary { left, op, right }
                if matches!(op, BinaryOp::AndAnd | BinaryOp::OrOr) =>
            {
                let (condition_block, left_value) = self.lower_expr_to_operand(*left, entry, scope);
                let rhs_entry = self.new_block(self.hir.expr(*right).span);
                let short_entry = self.new_block(expr.span);

                // 这个分支的守卫已经保证 `op` 只能是 `&&` 或 `||`；用二选一而不是
                // 再 match 一次，让「除短路外别无他值」由守卫承担，避免留一个永远
                // 走不到、也无法被测试触发的 unreachable。
                let (then_target, else_target, short_value) = if matches!(op, BinaryOp::AndAnd) {
                    (rhs_entry, short_entry, false)
                } else {
                    (short_entry, rhs_entry, true)
                };

                self.set_terminator(
                    condition_block,
                    expr.span,
                    TerminatorKind::Branch {
                        condition: left_value,
                        then_target,
                        else_target,
                    },
                );

                self.push_statement(
                    short_entry,
                    expr.span,
                    StatementKind::Assign {
                        place: target.clone(),
                        value: Rvalue::Use(Operand::Constant(Constant::Bool(short_value))),
                    },
                );
                self.set_terminator(
                    short_entry,
                    expr.span,
                    TerminatorKind::Goto { target: join },
                );

                self.lower_expr_into_target(*right, rhs_entry, scope, target, join);
            }
            _ => {
                let (current, value) = self.lower_expr_to_operand(expr_id, entry, scope);
                self.push_statement(
                    current,
                    expr.span,
                    StatementKind::Assign {
                        place: target,
                        value: Rvalue::Use(value),
                    },
                );
                self.set_terminator(current, expr.span, TerminatorKind::Goto { target: join });
            }
        }
    }

    fn lower_expr_to_place(
        &mut self,
        expr_id: ExprId,
        current: BasicBlockId,
        scope: ScopeId,
    ) -> (BasicBlockId, Place) {
        let expr = self.hir.expr(expr_id);

        match &expr.kind {
            ExprKind::Name(name) => match self.lower_name_operand(expr_id, name, scope) {
                Operand::Place(place) => (current, place),
                operand => {
                    let (current, local) =
                        self.materialize_operand(current, scope, expr.span, operand);
                    (current, Place::local(local))
                }
            },
            ExprKind::Member { object, field, .. } => {
                let (current, mut place) = self.lower_expr_to_place(*object, current, scope);
                place.projections.push(ProjectionElem::Field(field.clone()));
                (current, place)
            }
            ExprKind::Unary {
                op: UnaryOp::Deref,
                expr: inner,
            } => {
                let (current, mut place) = self.lower_expr_to_place(*inner, current, scope);
                place.projections.push(ProjectionElem::Deref);
                (current, place)
            }
            ExprKind::Bracket { target, items } => {
                let (mut current, mut place) = self.lower_expr_to_place(*target, current, scope);
                for item in items {
                    let folded = {
                        let mut visited = HashSet::new();
                        fold_int_constant_expr(
                            self.hir,
                            self.resolution,
                            &self.immutable_local_values,
                            *item,
                            &mut visited,
                        )
                        .filter(|value| *value >= 0)
                        .map(|value| Operand::Constant(Constant::integer(value.to_string())))
                    };
                    let (next, value) = if let Some(value) = folded {
                        (current, value)
                    } else {
                        self.lower_expr_to_operand(*item, current, scope)
                    };
                    current = next;
                    place
                        .projections
                        .push(ProjectionElem::Index(Box::new(value)));
                }
                (current, place)
            }
            _ => {
                let (current, operand) = self.lower_expr_to_operand(expr_id, current, scope);
                let (current, local) = self.materialize_operand(current, scope, expr.span, operand);
                (current, Place::local(local))
            }
        }
    }

    /// Lower the receiver of a method call whose declaration takes `var self`.
    ///
    /// A `var self` receiver is passed as the address of the caller's place, so
    /// writes inside the callee reach that place. Lowering the receiver
    /// expression *as an operand* would materialize a dereference — an
    /// `(*pointer).method()` receiver becomes a temporary holding a copy of the
    /// pointee — and the callee would then write to that discarded copy.
    /// Lowering it *as a place* keeps the `Deref` projection, so the emitter
    /// passes the address the pointer names.
    fn lower_receiver_operand(
        &mut self,
        object: ExprId,
        function: hir::FunctionRef,
        current: BasicBlockId,
        scope: ScopeId,
    ) -> (BasicBlockId, Operand) {
        // Every by-reference receiver takes the caller's place: a `var self` /
        // `&mut self` method writes through it, a `&self` method reads it. A
        // by-value receiver is an operand of its own.
        let by_reference_receiver = matches!(
            self.hir.function(function).params.first(),
            Some(hir::Param::Receiver(receiver))
                if matches!(
                    receiver.kind,
                    ReceiverKind::Mutable
                        | ReceiverKind::Exclusive
                        | ReceiverKind::Shared
                )
        );
        if by_reference_receiver {
            let (current, place) = self.lower_expr_to_place(object, current, scope);
            return (current, Operand::Place(place));
        }
        self.lower_expr_to_operand(object, current, scope)
    }

    fn lower_call_rvalue(
        &mut self,
        call_expr: ExprId,
        callee: ExprId,
        args: &[CallArg],
        current: BasicBlockId,
        scope: ScopeId,
    ) -> (BasicBlockId, Rvalue) {
        if let Some(path) = self.tuple_enum_variant_call_path(callee) {
            let aggregate_ty = self.typeck.expr_ty(call_expr).cloned();
            let mut current = current;
            let mut items = Vec::with_capacity(args.len());
            for arg in args {
                let (next, value) = match arg {
                    CallArg::Positional(expr_id) => {
                        self.lower_expr_to_operand(*expr_id, current, scope)
                    }
                    CallArg::Named { value, .. } => {
                        self.lower_expr_to_operand(*value, current, scope)
                    }
                };
                current = next;
                if aggregate_ty
                    .as_ref()
                    .is_some_and(|ty| self.typeck.drop_impls().needs_drop(ty))
                {
                    self.emit_move_clears(current, &value);
                }
                items.push(value);
            }
            return (current, Rvalue::AggregateTupleStruct { path, items });
        }

        let lowered = self.lower_call_components(callee, args, current, scope);
        (
            lowered.current,
            Rvalue::Call {
                callee: lowered.callee,
                args: lowered.args,
                type_arguments: lowered.type_arguments,
                length_arguments: lowered.length_arguments,
            },
        )
    }

    /// 把一条已决议为用户方法的二元运算降级成普通方法调用（M4.2a）。
    ///
    /// 形状与手写的 `left.op_add(right)` 完全一致：左操作数是接收者，右操作数
    /// 是唯一的位置实参。接收者用 `lower_receiver_operand`（`&self` 借、`self`
    /// 移、`var self` 取地址）——它必须拿到左操作数的表达式而不是值，否则
    /// `var self` 的写回会落在复制出来的临时值上。
    ///
    /// 实参一侧不在这里展开：交给 `lower_call_arguments`，与普通调用共用同一条
    /// 「求值 → 按签名发射移动清理 → 取方法泛型实参」的流水线。
    fn lower_operator_call(
        &mut self,
        expr_id: ExprId,
        target: MethodTarget,
        left: ExprId,
        right: ExprId,
        current: BasicBlockId,
        scope: ScopeId,
    ) -> LoweredCall {
        let function = method_function_ref(self.hir, target);
        let name = self.hir.function(function).name.clone();
        let (current, receiver) = self.lower_receiver_operand(left, function, current, scope);
        let callee = Operand::Constant(Constant::Function { function, name });
        // 接收者已经排在实参首位；源码里 `a + b` 的右操作数就是唯一的位置实参，
        // 类型检查也按这个形状（一个普通参数）校验过方法签名。
        self.lower_call_arguments(
            expr_id,
            callee,
            vec![CallArgument {
                name: None,
                value: receiver,
            }],
            &[CallArg::Positional(right)],
            current,
            scope,
        )
    }

    /// 把一次调用拆成 callee/实参/泛型实参，供普通调用与 `go` 共用。
    ///
    /// 保留原有求值顺序：先解析 callee（方法调用的接收者先求值并被移动），
    /// 再按源码顺序求值实参，最后按被调函数声明对按值形参发射移动清理；
    /// 重载选择发生在实参求值之前，与旧实现一致。
    fn lower_call_components(
        &mut self,
        callee: ExprId,
        args: &[CallArg],
        current: BasicBlockId,
        scope: ScopeId,
    ) -> LoweredCall {
        let callee_expr = callee;
        let (current, callee, lowered) =
            if let Some((member_expr, target)) = self.resolve_method_value_expr(callee) {
                let hir::ExprKind::Member { object, field, .. } = &self.hir.expr(member_expr).kind
                else {
                    // `resolve_method_value_expr` 只在成员表达式上返回 `Some`；
                    // 这里复核同一个事实。脱节时说明解析与 lowering 对「什么算方法值」
                    // 的判断不一致，继续 lower 只会产生错误的调用序列。
                    unreachable!("method value targets should lower from member expressions");
                };
                let function = method_function_ref(self.hir, target);
                // An associated function is reached through the type name instead
                // of through a value, so it has no receiver to lower or pass:
                // the callee alone carries everything the call needs.
                let (current, lowered) = if takes_receiver(self.hir, function) {
                    let (current, receiver) =
                        self.lower_receiver_operand(*object, function, current, scope);
                    (
                        current,
                        vec![CallArgument {
                            name: None,
                            value: receiver,
                        }],
                    )
                } else {
                    (current, Vec::with_capacity(args.len()))
                };
                let callee = Operand::Constant(Constant::Function {
                    function,
                    name: field.clone(),
                });
                (current, callee, lowered)
            } else {
                let (current, callee) = self.lower_expr_to_operand(callee, current, scope);
                (current, callee, Vec::with_capacity(args.len()))
            };

        self.lower_call_arguments(callee_expr, callee, lowered, args, current, scope)
    }

    /// 把「已解析的 callee + 已降低的接收者 + 实参表达式」降低成一次调用。
    ///
    /// 普通 `Rvalue::Call`、`go` 的两种形态和 M4.2a 的操作符协议（`a + b`
    /// 等价于 `a.op_add(b)`）共用这一份实现。求值顺序、重载选择、省略默认
    /// 实参的内联、按值形参的移动清理、方法泛型实参的取法必须只有一份：
    /// 任何一处特例都会让 `a + b` 和手写的 `a.op_add(b)` 在 drop 时机或
    /// 泛型单态化上悄悄分叉。
    fn lower_call_arguments(
        &mut self,
        callee_expr: ExprId,
        callee: Operand,
        mut lowered: Vec<CallArgument>,
        args: &[CallArg],
        mut current: BasicBlockId,
        scope: ScopeId,
    ) -> LoweredCall {
        // The type checker picks the overload whose parameters accept these
        // arguments, so lower the call against that declaration.
        let callee = self.select_overload_callee(callee_expr, callee);

        for arg in args {
            match arg {
                CallArg::Positional(expr_id) => {
                    let (next, value) = self.lower_expr_to_operand(*expr_id, current, scope);
                    current = next;
                    lowered.push(CallArgument { name: None, value });
                }
                CallArg::Named { name, value, .. } => {
                    let (next, value) = self.lower_expr_to_operand(*value, current, scope);
                    current = next;
                    lowered.push(CallArgument {
                        name: Some(name.clone()),
                        value,
                    });
                }
            }
        }

        // 省略的默认实参在调用点内联：按形参名补成命名实参，codegen 再按名字
        // 落位。命名形式让被省略的中间形参也能补到正确槽位，实参个数与形参
        // 一致；方法调用的接收者已经排在 `lowered` 首位，不参与这里的计数。
        let defaulted = match &callee {
            Operand::Constant(Constant::Function { function, .. }) => {
                self.omitted_default_arguments(*function, args)
            }
            _ => None,
        };
        if let Some(defaults) = defaulted {
            for (name, default) in defaults {
                let (next, value) = self.lower_expr_to_operand(default, current, scope);
                current = next;
                lowered.push(CallArgument {
                    name: Some(name),
                    value,
                });
            }
        }

        // A type with a destructor is not copyable, so every argument that passes
        // one of its values by value moves it out of the caller's local. The
        // callee now owns it and drops it there; the caller must not also drop it.
        let by_value_params = match &callee {
            Operand::Constant(Constant::Function { function, .. }) => {
                Some(self.hir.function(*function).params.clone())
            }
            _ => None,
        };
        if let Some(params) = by_value_params {
            for (index, arg) in lowered.iter().enumerate() {
                let passes_by_value = match params.get(index) {
                    Some(Param::Regular(_)) => true,
                    Some(Param::Receiver(receiver)) => receiver.kind == ReceiverKind::Move,
                    None => false,
                };
                if passes_by_value {
                    self.emit_move_clears(current, &arg.value);
                }
            }
        } else {
            // An indirect call through a callable value has no declaration to read
            // the parameter list from, so recover it from the callable type: every
            // callable parameter is passed by value, and the callee owns (and
            // drops) an owning argument such as a capturing closure value.
            let param_count = match self.typeck.expr_ty(callee_expr) {
                Some(ql_typeck::Ty::Callable { params, .. }) => params.len(),
                _ => 0,
            };
            for arg in lowered.iter().take(param_count) {
                self.emit_move_clears(current, &arg.value);
            }
        }

        let type_arguments = self
            .typeck
            .call_type_arguments(callee_expr)
            .map(<[ql_typeck::Ty]>::to_vec)
            .unwrap_or_default();
        let length_arguments = self
            .typeck
            .call_array_lengths(callee_expr)
            .map(<[ql_typeck::TyArrayLen]>::to_vec)
            .unwrap_or_default();
        LoweredCall {
            current,
            callee,
            args: lowered,
            type_arguments,
            length_arguments,
        }
    }

    /// 收集调用点省略、但声明里带默认值的形参，供调用点内联求值。
    ///
    /// 实参绑定规则与 codegen 的落位规则一致：位置实参按顺序占用普通形参，
    /// 命名实参按名字占用；剩下的形参若都有默认值，就按声明顺序返回它们的
    /// 名字与默认值表达式。方法调用的接收者不在 `args` 里（它由接收者求值
    /// 单独插到实参列表首位），所以这里不按接收者做偏移。存在省略的必填
    /// 形参时返回 `None`（该调用已被类型检查拒绝，这里不补任何实参，保持原有
    /// 的降级行为）。
    fn omitted_default_arguments(
        &self,
        function: hir::FunctionRef,
        args: &[CallArg],
    ) -> Option<Vec<(String, ExprId)>> {
        let params = &self.hir.function(function).params;
        let mut named = HashSet::new();
        let mut positional = 0usize;
        for arg in args {
            match arg {
                CallArg::Positional(_) => positional += 1,
                CallArg::Named { name, .. } => {
                    named.insert(name.as_str());
                }
            }
        }
        let mut defaults = Vec::new();
        let mut regular_index = 0usize;
        for param in params {
            let Param::Regular(param) = param else {
                continue;
            };
            let bound_by_position = regular_index < positional;
            regular_index += 1;
            if bound_by_position || named.contains(param.name.as_str()) {
                continue;
            }
            defaults.push((param.name.clone(), param.default?));
        }
        Some(defaults)
    }

    /// 结构体字面量省略、但声明里带默认值的字段，按声明顺序返回。
    ///
    /// 枚举 struct 变体的字面量同样走这里：字面量的路径最后一段就是变体名。
    /// 声明里没有默认值的缺失字段已被类型检查拒绝，因此这里不返回任何东西。
    fn struct_literal_default_fields(&self, expr_id: ExprId) -> Vec<(String, ExprId)> {
        let ExprKind::StructLiteral { path, fields } = &self.hir.expr(expr_id).kind else {
            return Vec::new();
        };
        let Some(Ty::Item { item_id, .. }) = self.typeck.expr_ty(expr_id) else {
            return Vec::new();
        };
        let declared: Vec<(&str, Option<ExprId>)> = match &self.hir.item(*item_id).kind {
            ItemKind::Struct(struct_decl) => struct_decl
                .fields
                .iter()
                .map(|field| (field.name.as_str(), field.default))
                .collect(),
            ItemKind::Enum(enum_decl) => {
                let Some(variant_name) = path.segments.last() else {
                    return Vec::new();
                };
                let Some(variant) = enum_decl
                    .variants
                    .iter()
                    .find(|variant| variant.name == *variant_name)
                else {
                    return Vec::new();
                };
                let hir::VariantFields::Struct(variant_fields) = &variant.fields else {
                    return Vec::new();
                };
                variant_fields
                    .iter()
                    .map(|field| (field.name.as_str(), field.default))
                    .collect()
            }
            _ => return Vec::new(),
        };
        let present: HashSet<&str> = fields.iter().map(|field| field.name.as_str()).collect();
        declared
            .into_iter()
            .filter_map(|(name, default)| match default {
                Some(default) if !present.contains(name) => Some((name.to_owned(), default)),
                _ => None,
            })
            .collect()
    }

    /// Replace the callee of an overloaded call with the declaration the type
    /// checker selected for it.
    fn select_overload_callee(&self, callee_expr: ExprId, callee: Operand) -> Operand {
        let Some(selected) = self.typeck.call_target(callee_expr) else {
            return callee;
        };
        let Operand::Constant(Constant::Function { function, name }) = callee else {
            return callee;
        };
        if function == selected {
            return Operand::Constant(Constant::Function { function, name });
        }
        let name = self.hir.function(selected).name.clone();
        Operand::Constant(Constant::Function {
            function: selected,
            name,
        })
    }

    fn resolve_method_value_expr(&self, expr_id: ExprId) -> Option<(ExprId, MethodTarget)> {
        let mut current = expr_id;
        let mut visited = HashSet::new();

        loop {
            if !visited.insert(current) {
                return None;
            }

            if let Some(MemberTarget::Method(target)) = self.typeck.member_target(current) {
                return Some((current, target));
            }

            current = match &self.hir.expr(current).kind {
                ExprKind::Name(_) => {
                    let ValueResolution::Local(local_id) =
                        self.resolution.expr_resolution(current)?
                    else {
                        return None;
                    };
                    *self.immutable_local_values.get(local_id)?
                }
                ExprKind::Question(inner) => *inner,
                ExprKind::Block(block_id) | ExprKind::Unsafe(block_id) => {
                    let block = self.hir.block(*block_id);
                    if !block.statements.is_empty() {
                        return None;
                    }
                    block.tail?
                }
                _ => return None,
            };
        }
    }

    fn tuple_enum_variant_call_path(&self, expr_id: ExprId) -> Option<Path> {
        let (_, variant, path) = self.enum_variant_for_expr_path(expr_id)?;
        matches!(&variant.fields, hir::VariantFields::Tuple(_)).then_some(path)
    }

    fn unit_enum_variant_expr_path(&self, expr_id: ExprId) -> Option<Path> {
        let (_, variant, path) = self.enum_variant_for_expr_path(expr_id)?;
        matches!(&variant.fields, hir::VariantFields::Unit).then_some(path)
    }

    fn enum_variant_for_expr_path(
        &self,
        expr_id: ExprId,
    ) -> Option<(ItemId, &hir::EnumVariant, Path)> {
        let path = self.expr_path(expr_id)?;
        if path.segments.len() != 2 {
            return None;
        }

        let item_id = self
            .resolution
            .expr_resolution(expr_id)
            .and_then(|resolution| self.item_id_for_value_resolution(resolution))?;
        let ItemKind::Enum(enum_decl) = &self.hir.item(item_id).kind else {
            return None;
        };
        let variant_name = path.segments.last()?;
        let variant = enum_decl
            .variants
            .iter()
            .find(|candidate| candidate.name == *variant_name)?;
        Some((item_id, variant, path))
    }

    fn item_id_for_value_resolution(&self, resolution: &ValueResolution) -> Option<ItemId> {
        match resolution {
            ValueResolution::Item(item_id) => Some(*item_id),
            ValueResolution::Import(import_binding) => {
                local_item_for_import_binding(self.hir, import_binding)
            }
            ValueResolution::Local(_)
            | ValueResolution::Param(_)
            | ValueResolution::SelfValue
            | ValueResolution::ArrayLengthGeneric(_)
            | ValueResolution::Function(_) => None,
        }
    }

    fn expr_path(&self, expr_id: ExprId) -> Option<Path> {
        match &self.hir.expr(expr_id).kind {
            ExprKind::Name(name) => Some(Path::with_spans(
                vec![name.clone()],
                vec![self.hir.expr(expr_id).span],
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

    /// Record that the aggregate built at `aggregate_expr` takes ownership of a
    /// value that was just lowered into it.
    ///
    /// A droppable value moved into a struct field, array element or tuple item
    /// leaves the local it came from: the aggregate's drop glue will destroy it,
    /// so the source must stop owning it or the value is freed twice. Only an
    /// aggregate that is itself destroyed takes ownership; an enum is not (which
    /// variant is live is a run-time fact), so a value put inside one stays with
    /// its local and is destroyed there exactly once.
    fn emit_aggregate_takes_ownership(
        &mut self,
        current: BasicBlockId,
        aggregate_expr: ExprId,
        value: &Operand,
    ) {
        let Some(aggregate_ty) = self.typeck.expr_ty(aggregate_expr) else {
            return;
        };
        if !self.typeck.drop_impls().needs_drop(aggregate_ty) {
            return;
        }
        self.emit_move_clears(current, value);
    }

    /// Lower `exprs` into operands of the aggregate built at `aggregate_expr`.
    ///
    /// A droppable value moved into an aggregate that is itself destroyed leaves
    /// the local it came from: its destructor runs on the aggregate's copy, and
    /// the source must not destroy it too. The aggregate is asked whether it owns
    /// its contents, because a tuple or array of only copyable values owns
    /// nothing and a value inside an enum is not destroyed by the enum.
    fn lower_owned_operands(
        &mut self,
        exprs: &[ExprId],
        mut current: BasicBlockId,
        scope: ScopeId,
        aggregate_expr: ExprId,
    ) -> (BasicBlockId, Vec<Operand>) {
        let mut operands = Vec::with_capacity(exprs.len());
        for expr in exprs {
            let (next, operand) = self.lower_expr_to_operand(*expr, current, scope);
            current = next;
            self.emit_aggregate_takes_ownership(current, aggregate_expr, &operand);
            operands.push(operand);
        }
        (current, operands)
    }

    fn lower_name_operand(&mut self, expr_id: ExprId, name: &str, scope: ScopeId) -> Operand {
        match self.resolution.expr_resolution(expr_id) {
            Some(ValueResolution::Local(local_id)) => {
                let local = self.ensure_binding_local(*local_id, scope, false);
                Operand::Place(Place::local(local))
            }
            Some(ValueResolution::Param(binding)) => self
                .param_capture_locals
                .get(&binding.index)
                .copied()
                .or_else(|| {
                    self.param_locals
                        .get(binding.index)
                        .and_then(|local| *local)
                })
                .map(|local| Operand::Place(Place::local(local)))
                .unwrap_or_else(|| Operand::Constant(Constant::UnresolvedName(name.to_owned()))),
            Some(ValueResolution::SelfValue) => self
                .self_local
                .map(|local| Operand::Place(Place::local(local)))
                .unwrap_or_else(|| Operand::Constant(Constant::UnresolvedName("self".to_owned()))),
            Some(ValueResolution::ArrayLengthGeneric(_)) => {
                // 长度参数在函数体里是一个值（`return N`、`xs[N - 1]` 都读它）。
                // 具体数字要等实例化时才知道，所以这里只保留名字，后端按实例化折叠。
                Operand::Constant(Constant::ArrayLength(name.to_owned()))
            }
            Some(ValueResolution::Function(function)) => Operand::Constant(Constant::Function {
                function: *function,
                name: self.hir.function(*function).name.clone(),
            }),
            Some(ValueResolution::Item(item)) => match self.static_local(*item, scope) {
                Some(local) => Operand::Place(Place::local(local)),
                None => Operand::Constant(Constant::Item {
                    item: *item,
                    name: self.item_name(*item),
                }),
            },
            Some(ValueResolution::Import(binding)) => {
                match local_item_for_import_binding(self.hir, binding)
                    .and_then(|item| self.static_local(item, scope))
                {
                    Some(local) => Operand::Place(Place::local(local)),
                    None => Operand::Constant(Constant::Import(binding.path.clone())),
                }
            }
            None => Operand::Constant(Constant::UnresolvedName(name.to_owned())),
        }
    }

    fn local_for_resolution(&self, resolution: &ValueResolution) -> Option<LocalId> {
        match resolution {
            ValueResolution::Local(local_id) => self.local_map.get(local_id).copied(),
            ValueResolution::Param(binding) => self
                .param_capture_locals
                .get(&binding.index)
                .copied()
                .or_else(|| {
                    self.param_locals
                        .get(binding.index)
                        .and_then(|local| *local)
                }),
            ValueResolution::SelfValue => self.self_local,
            ValueResolution::ArrayLengthGeneric(_) => None,
            ValueResolution::Function(_) => None,
            ValueResolution::Item(_) | ValueResolution::Import(_) => None,
        }
    }

    fn direct_local_for_expr(&self, expr_id: ExprId) -> Option<LocalId> {
        match &self.hir.expr(expr_id).kind {
            ExprKind::Name(_) => self
                .resolution
                .expr_resolution(expr_id)
                .and_then(|resolution| self.local_for_resolution(resolution)),
            _ => None,
        }
    }

    fn collect_closure_captures(&self, expr_id: ExprId) -> Vec<ClosureCapture> {
        let mut captures = Vec::new();
        let mut seen = HashSet::new();
        self.collect_expr_captures(expr_id, &mut captures, &mut seen);
        captures
    }

    fn collect_expr_captures(
        &self,
        expr_id: ExprId,
        captures: &mut Vec<ClosureCapture>,
        seen: &mut HashSet<LocalId>,
    ) {
        if let Some(local) = self.direct_local_for_expr(expr_id)
            && seen.insert(local)
        {
            captures.push(ClosureCapture {
                local,
                span: self.hir.expr(expr_id).span,
            });
        }

        match &self.hir.expr(expr_id).kind {
            ExprKind::Name(_)
            | ExprKind::Integer(_)
            | ExprKind::String { .. }
            | ExprKind::Bool(_)
            | ExprKind::SizeOf { .. }
            | ExprKind::NoneLiteral => {}
            ExprKind::Tuple(items) | ExprKind::Array(items) => {
                for item in items {
                    self.collect_expr_captures(*item, captures, seen);
                }
            }
            ExprKind::RepeatArray { value, .. } => {
                self.collect_expr_captures(*value, captures, seen);
            }
            ExprKind::Block(block_id) | ExprKind::Unsafe(block_id) => {
                self.collect_block_captures(*block_id, captures, seen);
            }
            ExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.collect_expr_captures(*condition, captures, seen);
                self.collect_block_captures(*then_branch, captures, seen);
                if let Some(else_branch) = else_branch {
                    self.collect_expr_captures(*else_branch, captures, seen);
                }
            }
            ExprKind::Match { value, arms } => {
                self.collect_expr_captures(*value, captures, seen);
                for arm in arms {
                    if let Some(guard) = arm.guard {
                        self.collect_expr_captures(guard, captures, seen);
                    }
                    self.collect_expr_captures(arm.body, captures, seen);
                }
            }
            ExprKind::Closure { body, .. } => {
                self.collect_expr_captures(*body, captures, seen);
            }
            ExprKind::Call { callee, args } => {
                self.collect_expr_captures(*callee, captures, seen);
                for arg in args {
                    match arg {
                        CallArg::Positional(value) => {
                            self.collect_expr_captures(*value, captures, seen)
                        }
                        CallArg::Named { value, .. } => {
                            self.collect_expr_captures(*value, captures, seen)
                        }
                    }
                }
            }
            ExprKind::Member { object, .. } => {
                self.collect_expr_captures(*object, captures, seen);
            }
            // 占位：类型检查已拒绝 `go`/`scope`，这里不追捕获。
            ExprKind::Go(_) | ExprKind::Scope(_) => {}
            ExprKind::Bracket { target, items } => {
                self.collect_expr_captures(*target, captures, seen);
                for item in items {
                    self.collect_expr_captures(*item, captures, seen);
                }
            }
            ExprKind::StructLiteral { fields, .. } => {
                for field in fields {
                    self.collect_expr_captures(field.value, captures, seen);
                }
            }
            ExprKind::Binary { left, right, .. } => {
                self.collect_expr_captures(*left, captures, seen);
                self.collect_expr_captures(*right, captures, seen);
            }
            ExprKind::Unary { expr, .. }
            | ExprKind::Question(expr)
            | ExprKind::Cast { expr, .. } => {
                self.collect_expr_captures(*expr, captures, seen);
            }
        }
    }

    fn collect_block_captures(
        &self,
        block_id: hir::BlockId,
        captures: &mut Vec<ClosureCapture>,
        seen: &mut HashSet<LocalId>,
    ) {
        let block = self.hir.block(block_id);
        for stmt_id in &block.statements {
            self.collect_stmt_captures(*stmt_id, captures, seen);
        }
        if let Some(tail) = block.tail {
            self.collect_expr_captures(tail, captures, seen);
        }
    }

    fn collect_stmt_captures(
        &self,
        stmt_id: hir::StmtId,
        captures: &mut Vec<ClosureCapture>,
        seen: &mut HashSet<LocalId>,
    ) {
        match &self.hir.stmt(stmt_id).kind {
            StmtKind::Let { value, .. } => self.collect_expr_captures(*value, captures, seen),
            StmtKind::Return(Some(expr)) | StmtKind::Defer(expr) => {
                self.collect_expr_captures(*expr, captures, seen);
            }
            StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => {}
            StmtKind::While { condition, body } => {
                self.collect_expr_captures(*condition, captures, seen);
                self.collect_block_captures(*body, captures, seen);
            }
            StmtKind::Loop { body } => self.collect_block_captures(*body, captures, seen),
            StmtKind::For { iterable, body, .. } => {
                self.collect_expr_captures(*iterable, captures, seen);
                self.collect_block_captures(*body, captures, seen);
            }
            StmtKind::Expr { expr, .. } => self.collect_expr_captures(*expr, captures, seen),
        }
    }

    fn emit_pattern_binding(
        &mut self,
        current: BasicBlockId,
        pattern: PatternId,
        scope: ScopeId,
        mutable: bool,
        source: Operand,
    ) {
        for hir_local in self.collect_binding_locals(pattern) {
            let local = self.ensure_binding_local(hir_local, scope, mutable);
            self.push_statement(
                current,
                self.hir.local(hir_local).span,
                StatementKind::StorageLive { local },
            );
        }

        let moved_from = source.clone();
        self.push_statement(
            current,
            self.hir.pattern(pattern).span,
            StatementKind::BindPattern {
                pattern,
                source,
                mutable,
            },
        );

        // A binding whose type has a destructor starts life owning a value, so its
        // drop flag starts set. Every later assignment to the binding re-sets it and
        // every move clears it; scope exit calls the destructor only while it is set.
        for hir_local in self.collect_binding_locals(pattern) {
            if let Some(local) = self.local_map.get(&hir_local).copied()
                && self.local_is_droppable(local)
            {
                self.register_drop(scope, local, self.body.local(local).span);
                self.emit_drop_flag_init(current, local);
            }
        }

        // Binding through a pattern moves the value into the binding, so the place
        // it came from no longer owns it when that place is itself droppable.
        // Reading it again later is a use-after-move the borrow checker reports;
        // here it only has to stop the source's destructor from double dropping.
        self.emit_move_clears(current, &moved_from);
    }

    /// Clear the drop flags of what `operand` moves its value out of.
    ///
    /// A whole-local move gives up everything the local owned, so its own flag
    /// (when it has one) and every owning-leaf flag are cleared. A move of a
    /// projected place only gives up the sub-value it names, so only the leaves
    /// underneath it are cleared and the rest of the container keeps being
    /// destroyed at scope exit.
    fn emit_move_clears(&mut self, current: BasicBlockId, operand: &Operand) {
        let Operand::Place(place) = operand else {
            return;
        };
        let Some(moved_path) = self.static_path_of_place(place) else {
            return;
        };
        let local = place.base;
        let span = self.body.local(local).span;
        // A move out of a projected place gives up one owning leaf on the first
        // such move: the local switches to one flag per leaf before the move is
        // recorded, so the scope exit can skip the leaf without destroying the
        // hole. A whole-local move keeps the single flag.
        if !moved_path.is_empty() && self.partial_move_dismantles(local, &moved_path) {
            self.install_partial_drops(local);
        }
        let mut flags = Vec::new();
        if moved_path.is_empty()
            && let Some(flag) = self.body.drop_flag(local)
        {
            flags.push(flag);
        }
        for part in self.body.partial_drops(local) {
            if part.path.starts_with(&moved_path) {
                flags.push(part.flag);
            }
        }
        for flag in flags {
            self.emit_flag_store(current, span, flag, false);
        }
    }

    fn static_path_of_place(&self, place: &Place) -> Option<Vec<StaticPath>> {
        let mut path = Vec::with_capacity(place.projections.len());
        for projection in &place.projections {
            match projection {
                ProjectionElem::Field(name) => path.push(StaticPath::Field(name.clone())),
                // MIR spells tuple and array element access the same way, so a
                // constant index is all the path keeps; the container type is
                // not needed to name the leaf.
                ProjectionElem::TupleIndex(index) => {
                    path.push(StaticPath::ConstIndex(*index as u64));
                }
                ProjectionElem::Index(index) => {
                    let Operand::Constant(Constant::Integer { value, .. }) = index.as_ref() else {
                        return None;
                    };
                    path.push(StaticPath::ConstIndex(value.parse().ok()?));
                }
                ProjectionElem::Deref => return None,
            }
        }
        Some(path)
    }

    /// The place naming `path` inside `local`.
    fn place_for_static_path(&self, local: LocalId, path: &[StaticPath]) -> Place {
        let mut place = Place::local(local);
        for segment in path {
            place.projections.push(match segment {
                StaticPath::Field(name) => ProjectionElem::Field(name.clone()),
                StaticPath::ConstIndex(index) => {
                    ProjectionElem::Index(Box::new(Operand::Constant(Constant::Integer {
                        value: index.to_string(),
                        ty: BuiltinType::Int,
                    })))
                }
            });
        }
        place
    }
    /// Write `value` into the drop flag `flag`.
    fn emit_flag_store(
        &mut self,
        current: BasicBlockId,
        span: ql_span::Span,
        flag: LocalId,
        value: bool,
    ) -> StatementId {
        self.push_statement(
            current,
            span,
            StatementKind::Assign {
                place: Place::local(flag),
                value: Rvalue::Use(Operand::Constant(Constant::Bool(value))),
            },
        )
    }

    /// Whether moving `moved_path` out of `local` gives up an owning leaf.
    ///
    /// Only then does the local have to switch from one whole-value flag to one
    /// flag per leaf: any other move (a copyable part, a move out of a value with
    /// its own `Drop` that the checker rejects, an enum payload) leaves the
    /// whole-value destructor correct.
    fn partial_move_dismantles(&self, local: LocalId, moved_path: &[StaticPath]) -> bool {
        let Some(ty) = self.body.drop_type(local) else {
            return false;
        };
        if self.typeck.drop_impls().method(ty).is_some() {
            return false;
        }
        let Some(leaves) = self.typeck.drop_impls().owning_leaf_paths(ty) else {
            return false;
        };
        leaves.iter().any(|(path, leaf_ty)| {
            path.starts_with(moved_path)
                && (self.typeck.drop_impls().needs_drop(leaf_ty) || leaf_ty.contains_generic())
        })
    }

    /// The scope-position of `local`'s whole-value destructor cleanup.
    fn drop_cleanup_position(&self, local: LocalId) -> Option<(ScopeId, usize)> {
        let mut scope = Some(self.body.local(local).scope);
        while let Some(id) = scope {
            let scope_data = self.body.scope(id);
            if let Some(index) = scope_data.drops.iter().position(|cleanup| {
                matches!(
                    self.body.cleanup(*cleanup).kind,
                    CleanupKind::Drop { local: dropped } if dropped == local
                )
            }) {
                return Some((id, index));
            }
            scope = scope_data.parent;
        }
        None
    }

    /// Insert `Assign(flag, true)` into `block` at `index`.
    fn insert_flag_store(
        &mut self,
        block: BasicBlockId,
        index: usize,
        span: ql_span::Span,
        flag: LocalId,
    ) {
        let statement = self.body.alloc_statement(Statement {
            span,
            kind: StatementKind::Assign {
                place: Place::local(flag),
                value: Rvalue::Use(Operand::Constant(Constant::Bool(true))),
            },
        });
        self.body
            .block_mut(block)
            .statements
            .insert(index, statement);
    }

    /// Switch `local` from one whole-value drop flag to one flag per owning leaf.
    ///
    /// This runs at the first move out of a projected place, not at declaration:
    /// a local that is never dismantled keeps its single flag and single
    /// destructor call, so its MIR and generated code stay byte-identical to M6a.
    ///
    /// The leaf flags are initialised where the whole-value flag was: every exit
    /// path between the declaration and this move still destroys the value as a
    /// whole, and only from here on do the leaf flags describe what is present.
    /// The whole-value cleanup is replaced in place by the leaf cleanups (in
    /// reverse leaf order, so the scope's reverse walk destroys the leaves in
    /// declaration order), keeping the destruction order relative to the scope's
    /// other cleanups unchanged.
    fn install_partial_drops(&mut self, local: LocalId) -> bool {
        if self.body.has_partial_drops(local) {
            return true;
        }
        let Some(ty) = self.body.drop_type(local).cloned() else {
            return false;
        };
        if self.typeck.drop_impls().method(&ty).is_some() {
            return false;
        }
        let Some(leaves) = self.typeck.drop_impls().owning_leaf_paths(&ty) else {
            return false;
        };
        if leaves.is_empty() {
            return false;
        }
        let Some((anchor_block, anchor_statement)) = self.flag_init_anchors.get(&local).copied()
        else {
            return false;
        };
        let Some((scope, cleanup_index)) = self.drop_cleanup_position(local) else {
            return false;
        };
        // The whole-value flag already exists and is already initialised to
        // `true` at the declaration; the first owning leaf reuses it instead of
        // leaving a dead flag local behind (a local may not be removed from a
        // body after it was allocated, and code generation infers every local's
        // LLVM type).
        let Some(whole_flag) = self.body.drop_flag(local) else {
            return false;
        };
        // The anchor is looked up by statement id so earlier dismantlings in the
        // same block (which insert statements and shift indices) do not matter.
        let Some(anchor_index) = self
            .body
            .block(anchor_block)
            .statements
            .iter()
            .position(|statement| *statement == anchor_statement)
        else {
            return false;
        };
        let span = self.body.local(local).span;
        let local_name = self.body.local(local).name.clone();
        let mut parts = Vec::with_capacity(leaves.len());
        let mut cleanups = Vec::with_capacity(leaves.len());
        // Reverse leaf order, so the scope's reverse walk destroys the leaves in
        // declaration order.
        for (index, (path, leaf_ty)) in leaves.iter().enumerate().rev() {
            let leaf_place = self.place_for_static_path(local, path);
            let flag = if index == 0 {
                whole_flag
            } else {
                let ordinal = self.flag_counter;
                self.flag_counter += 1;
                self.alloc_local_in_scope(
                    scope,
                    format!("$drop_flag({}.{})", local_name, render_static_path(path)),
                    span,
                    true,
                    LocalKind::Temp,
                    LocalOrigin::Temp { ordinal },
                )
            };
            let cleanup = self.body.alloc_cleanup(CleanupAction {
                span,
                scope,
                kind: CleanupKind::DropPart {
                    place: leaf_place.clone(),
                    ty: leaf_ty.clone(),
                    flag,
                },
            });
            cleanups.push(cleanup);
            parts.push(PartialDrop {
                path: path.clone(),
                place: leaf_place,
                ty: leaf_ty.clone(),
                flag,
                cleanup,
            });
        }
        parts.reverse();
        {
            let drops = &mut self.body.scope_mut(scope).drops;
            drops.remove(cleanup_index);
            for (offset, cleanup) in cleanups.into_iter().enumerate() {
                drops.insert(cleanup_index + offset, cleanup);
            }
        }
        // The remaining leaf flags are initialised right after the first one:
        // the leaves start out present exactly where the whole value did, so
        // every exit path between the declaration and this move still destroys
        // everything exactly once.
        for (offset, part) in parts.iter().enumerate().skip(1) {
            self.insert_flag_store(anchor_block, anchor_index + offset, span, part.flag);
        }
        // The single flag no longer exists; leaf flags take over from here on.
        self.body.remove_drop_flag(local);
        self.body.set_partial_drops(local, parts);
        true
    }

    /// Whether `local` holds a value with a `Drop` implementation, so leaving the
    /// scope must call its destructor.
    fn local_is_droppable(&self, local: LocalId) -> bool {
        let Some(ty) = self.local_ty(local) else {
            return false;
        };
        // A generic body holds values whose concrete type only the enclosing
        // instantiation pins down, so `struct Holder[T] { value: T }` can own
        // something even though `T` owns nothing here. Code generation decides
        // per instantiation and skips the destructor where the pinned type owns
        // nothing.
        self.typeck.drop_impls().contains_ty(&ty) || ty.contains_generic()
    }

    /// The type of one local, from the declaration that introduced it.
    fn local_ty(&self, local: LocalId) -> Option<ql_typeck::Ty> {
        match &self.body.local(local).origin {
            LocalOrigin::Binding(hir_local) => self.typeck.local_ty(*hir_local).cloned(),
            LocalOrigin::Param { index } => {
                let LoweredCallable::Function { function, .. } = self.callable else {
                    return None;
                };
                match &function.params[*index] {
                    Param::Regular(param) => {
                        Some(ql_typeck::lower_type(self.hir, self.resolution, param.ty))
                    }
                    Param::Receiver(_) => self.receiver_ty(),
                }
            }
            LocalOrigin::Receiver => self.receiver_ty(),
            LocalOrigin::CapturedParam { .. } => None,
            LocalOrigin::ReturnSlot | LocalOrigin::Temp { .. } => None,
        }
    }

    /// The type `self` has inside the body being lowered.
    fn receiver_ty(&self) -> Option<ql_typeck::Ty> {
        let target = match self.body.owner {
            BodyOwner::ImplMethod { item, .. } => match &self.hir.item(item).kind {
                ItemKind::Impl(impl_decl) => impl_decl.target,
                _ => return None,
            },
            BodyOwner::ExtendMethod { item, .. } => match &self.hir.item(item).kind {
                ItemKind::Extend(extend_decl) => extend_decl.target,
                _ => return None,
            },
            BodyOwner::TraitMethod { .. } | BodyOwner::Item(_) => return None,
        };
        Some(ql_typeck::lower_type(self.hir, self.resolution, target))
    }

    /// Give `local` a drop flag and a destructor cleanup in `scope`.
    ///
    /// The cleanup is registered once per local, so the scope's exit runs each
    /// destructor exactly once, in reverse declaration order.
    fn register_drop(&mut self, scope: ScopeId, local: LocalId, span: ql_span::Span) {
        let drop_ty = self.local_ty(local);
        self.register_drop_with_ty(scope, local, drop_ty, span);
    }

    /// Give `local` a drop flag and a destructor cleanup in `scope`, using
    /// `drop_ty` as the type that describes what it owns.
    ///
    /// A local declared by a `let` knows its type from that declaration. A value
    /// materialized into a temporary (`for item in make_items()`) is declared
    /// nowhere, so the caller passes the type it inferred from the expression;
    /// the temporary then owns its value exactly like a binding would.
    fn register_drop_with_ty(
        &mut self,
        scope: ScopeId,
        local: LocalId,
        drop_ty: Option<ql_typeck::Ty>,
        span: ql_span::Span,
    ) {
        if self.body.drop_flag(local).is_some() || self.body.has_partial_drops(local) {
            return;
        }
        // The local is registered as one whole value. Only a body that really moves
        // a part out of it switches it to one flag per leaf (see
        // [`Self::install_partial_drops`]), so bodies that never move a part keep
        // byte-identical MIR and generated code.
        let drop_target = drop_ty
            .as_ref()
            .and_then(|ty| self.typeck.drop_impls().method(ty));
        let ordinal = self.flag_counter;
        self.flag_counter += 1;
        let flag = self.alloc_local_in_scope(
            scope,
            format!("$drop_flag({})", self.body.local(local).name),
            span,
            true,
            LocalKind::Temp,
            LocalOrigin::Temp { ordinal },
        );
        let cleanup = self.body.alloc_cleanup(CleanupAction {
            span,
            scope,
            kind: CleanupKind::Drop { local },
        });
        self.body.scope_mut(scope).drops.push(cleanup);
        self.body.set_drop_flag(local, flag);
        if let Some(target) = drop_target {
            self.body.set_drop_target(local, target);
        }
        if let Some(ty) = drop_ty {
            self.body.set_drop_type(local, ty);
        }
    }

    /// Whether this body is the `drop` method of a `Drop` implementation.
    ///
    /// The destructor of a value takes that value by `move self`, but it does
    /// not destroy it: it is handed the value precisely so it can release what
    /// the value owns, and the storage is reclaimed by the caller. Registering a
    /// drop for `self` there would make the destructor call itself forever.
    fn is_destructor_body(&self, receiver_index: usize) -> bool {
        if receiver_index != 0 {
            return false;
        }
        let LoweredCallable::Function { function, .. } = self.callable else {
            return false;
        };
        if function.name != "drop" {
            return false;
        }
        let Some(owner) = self.method_owner_item() else {
            return false;
        };
        matches!(
            &self.hir.item(owner).kind,
            hir::ItemKind::Impl(impl_block) if impl_block.trait_ty.is_some()
        )
    }

    /// The item this body belongs to, when it is a method.
    fn method_owner_item(&self) -> Option<ItemId> {
        match self.body.owner {
            BodyOwner::ImplMethod { item, .. }
            | BodyOwner::ExtendMethod { item, .. }
            | BodyOwner::TraitMethod { item, .. } => Some(item),
            BodyOwner::Item(_) => None,
        }
    }

    /// Register the destructor of a parameter that owns its value.
    ///
    /// A parameter arrives already initialised, unlike a `let`, so it needs the
    /// flag set at entry and the cleanup registered in the function's root scope;
    /// without this every value passed by value would leak.
    fn register_param_drop(&mut self, entry: BasicBlockId, root_scope: ScopeId, local: LocalId) {
        if !self.local_is_droppable(local) {
            return;
        }
        let span = self.body.local(local).span;
        self.register_drop(root_scope, local, span);
        self.emit_drop_flag_init(entry, local);
    }

    /// The droppable local `place` assigns to wholesale, when it names one.
    fn assigned_droppable_local(&self, place: &Place) -> Option<LocalId> {
        place
            .projections
            .is_empty()
            .then_some(place.base)
            .filter(|local| self.body.drop_flag(*local).is_some())
    }

    /// Re-arm the drop flags of the place a fresh value was just assigned to.
    ///
    /// The store happens first: from then on the place owns a live value again,
    /// so its destructor sequence must run at scope exit even if an earlier
    /// value of the same place was moved out. For a whole local that means its
    /// single flag; for a local tracked per leaf it means every leaf under the
    /// assigned place.
    fn emit_reassignment_flags(&mut self, current: BasicBlockId, place: &Place) {
        let local = place.base;
        let span = self.body.local(local).span;
        let path = self.static_path_of_place(place);
        let mut flags = Vec::new();
        if path.as_ref().is_some_and(Vec::is_empty)
            && let Some(flag) = self.body.drop_flag(local)
        {
            flags.push(flag);
        }
        if let Some(path) = path.as_ref() {
            for part in self.body.partial_drops(local) {
                if part.path.starts_with(path) {
                    flags.push(part.flag);
                }
            }
        }
        for flag in flags {
            self.emit_flag_store(current, span, flag, true);
        }
    }

    /// Drop the owning leaves still present at `local`, or only those under
    /// `under` when an assignment overwrites a part of it.
    fn emit_partial_old_value_drop(
        &mut self,
        mut current: BasicBlockId,
        local: LocalId,
        span: ql_span::Span,
        under: Option<&[StaticPath]>,
    ) -> BasicBlockId {
        let mut targets = Vec::new();
        for part in self.body.partial_drops(local) {
            if under.is_none_or(|prefix| part.path.starts_with(prefix)) {
                targets.push((part.flag, part.cleanup));
            }
        }
        for (flag, cleanup) in targets {
            current = self.emit_flag_check(current, flag, span, cleanup);
        }
        current
    }

    /// Drop the value an assignment is about to overwrite.
    ///
    /// Assigning a fresh value to an initialised binding replaces the value the
    /// binding owns, so the old value's destructor has to run before the store
    /// or the resource it holds leaks. The destructor is reached through the
    /// cleanup the binding already registered, so the assignment adds no second
    /// cleanup to the scope: it runs the existing one early.
    ///
    /// The flag test keeps this mutually exclusive with a move out of the same
    /// place. A moved-from binding has its flag cleared, so the store revives it
    /// without a second destructor call; the right-hand side is lowered first,
    /// so `a = f(a)` has already cleared the flag by the time this runs, and
    /// `a = a` clears it here through the same move rule.
    fn emit_reassignment_old_value_drop(
        &mut self,
        current: BasicBlockId,
        scope: ScopeId,
        place: &Place,
        place_ty: Option<&ql_typeck::Ty>,
        value: &Operand,
    ) -> BasicBlockId {
        self.emit_move_clears(current, value);
        if !place.projections.is_empty() {
            return self.emit_projected_place_old_value_drop(current, scope, place, place_ty);
        }
        if let Some(local) = self.assigned_droppable_local(place)
            && let Some(cleanup) = self.drop_cleanup(scope, local)
        {
            return self.emit_drop_flag_check(current, local, cleanup);
        }
        if self.body.has_partial_drops(place.base) {
            let span = self.body.local(place.base).span;
            return self.emit_partial_old_value_drop(current, place.base, span, None);
        }
        current
    }

    /// Drop the old value of a field or element place an assignment overwrites.
    ///
    /// A projected place has no drop flag of its own, so the destructor is not
    /// reached through a cleanup the scope registered: the assignment pushes a
    /// `RunCleanup` that destroys the place right before the store.
    ///
    /// Whether the old value can be destroyed unconditionally depends on how the
    /// container is tracked. A container still tracked as a whole has its stored
    /// parts initialised whenever it can be assigned through a projection — a
    /// type with its own drop glue refuses to move its parts out, so the hole a
    /// moved value leaves cannot appear — and dropping the place once before the
    /// store is correct. A container tracked per leaf is a different case, and
    /// [`Self::emit_partial_old_value_drop`] handles the projections that name
    /// one of its leaves; see the body below for the run-time projection that
    /// has no leaf to scope the drop to.
    ///
    /// The cleanup names the place and its type and is not registered on the
    /// scope: the assignment runs it itself with the `RunCleanup` statement it
    /// pushes right before the store. Modelling it as a cleanup instead of an
    /// assignment keeps the old value in place; reading it as an operand would
    /// look like a move out of the container and be rejected by borrowck, which
    /// runs on MIR.
    fn emit_projected_place_old_value_drop(
        &mut self,
        current: BasicBlockId,
        scope: ScopeId,
        place: &Place,
        place_ty: Option<&ql_typeck::Ty>,
    ) -> BasicBlockId {
        // Writing through a pointer (`*p = v`) overwrites storage this body does
        // not own: whether the pointee is initialised, and who destroys the old
        // value, is the pointer owner's business.
        if place
            .projections
            .iter()
            .any(|projection| matches!(projection, ProjectionElem::Deref))
        {
            return current;
        }
        let Some(place_ty) = place_ty else {
            return current;
        };
        let span = self.body.local(place.base).span;
        // A place inside a local tracked per leaf is overwritten leaf by leaf:
        // each leaf is dropped only when its flag still says it is present. A
        // projection that names its leaf statically can reuse that accounting;
        // a run-time index (`items[i] = v`) cannot. Such an index may name the
        // hole an earlier move out left behind, and the base only carries
        // per-leaf flags, not one flag for the indexed slot, so an unconditional
        // `DropPlace` would destroy a value that has already moved out — a
        // double destruction. Nothing is dropped here in that case: at worst the
        // overwritten value leaks, while a slot that still owned its value keeps
        // its leaf flag set, so the value the store puts into it is destroyed at
        // scope exit. The whole-local path above (`place.projections` empty)
        // never reaches this code, so its unconditional drop stays as is.
        if self.body.has_partial_drops(place.base) {
            return match self.static_path_of_place(place) {
                Some(path) => {
                    self.emit_partial_old_value_drop(current, place.base, span, Some(&path))
                }
                None => current,
            };
        }
        if !self.typeck.drop_impls().needs_drop(place_ty) {
            return current;
        }
        let cleanup = self.body.alloc_cleanup(CleanupAction {
            span,
            scope,
            kind: CleanupKind::DropPlace {
                place: place.clone(),
                ty: place_ty.clone(),
            },
        });
        self.push_statement(current, span, StatementKind::RunCleanup { cleanup });
        current
    }

    /// M6b1：为一个被丢弃的值发射「就地析构」。
    ///
    /// 丢弃的方式有三种：表达式语句（`make();`）、`let _ = value;`、以及
    /// `if` / 块表达式作为语句时被丢掉的结果。被丢弃的值没有任何绑定接住，
    /// 作用域退出时也没有 cleanup 认识它，所以析构必须在这里当场发射，否则
    /// 每次都泄漏一个所有者。
    ///
    /// 复用 [`CleanupKind::DropPlace`]：它表示「就地销毁一个 place 上的值」，
    /// 与赋值覆盖旧值走同一份发射逻辑（见 [`Self::emit_projected_place_old_value_drop`]），
    /// 因此不注册 scope cleanup，只在丢弃点运行一次。codegen 对 `DropPlace`
    /// 的处理是现成的，本能力没有 codegen 改动。
    ///
    /// 安全闸在调用方（[`Self::discard_needs_drop`]）；本函数只负责发射。
    fn emit_place_drop(
        &mut self,
        current: BasicBlockId,
        scope: ScopeId,
        span: ql_span::Span,
        ty: ql_typeck::Ty,
        place: Place,
    ) -> BasicBlockId {
        let cleanup = self.body.alloc_cleanup(CleanupAction {
            span,
            scope,
            kind: CleanupKind::DropPlace { place, ty },
        });
        self.push_statement(current, span, StatementKind::RunCleanup { cleanup });
        current
    }

    /// M6b1：销毁一个被丢弃的操作数。
    ///
    /// 操作数已经是无投影的 place 时就地销毁（`let _ = make();` 的临时值、
    /// wildcard 绑定刚从源里移出来的位置）。带投影的 place 不处置：从字段或
    /// 元素读出来的值可能仍归原位置所有，安全闸已经排除了那些表达式，这里
    /// 只是防御。其余操作数（常量）先物化成临时值再造。
    fn emit_discarded_operand_drop(
        &mut self,
        current: BasicBlockId,
        scope: ScopeId,
        span: ql_span::Span,
        ty: ql_typeck::Ty,
        operand: Operand,
    ) -> BasicBlockId {
        match operand {
            Operand::Place(place) if place.projections.is_empty() => {
                self.emit_place_drop(current, scope, span, ty, place)
            }
            Operand::Place(_) => current,
            other => {
                let (current, local) = self.materialize_operand(current, scope, span, other);
                self.emit_place_drop(current, scope, span, ty, Place::local(local))
            }
        }
    }

    /// M6b1：丢弃 `expr_id` 的值时是否必须运行它的析构，返回值的类型。
    ///
    /// 两层判据，缺一不可：
    ///
    /// 1. 类型的析构不能是空操作：有 `Drop` 实现、字段里含可析构类型，或者
    ///    是函数体里的类型参数（实例化后可能是所有者，由后端逐实例决定）。
    /// 2. 这个值必须是「本处求值新建」的（安全闸，见 [`Self::expr_owns_fresh_value`]）。
    ///    判不出新建的形状一律不插析构。
    ///
    /// 判据偏保守：漏判只会泄漏一个所有者（与 M6b1 之前的行为相同），多判
    /// 会让同一份堆内存被析构两次，那是内存安全错误。
    fn discard_needs_drop(&self, expr_id: ExprId) -> Option<ql_typeck::Ty> {
        let ty = self.typeck.expr_ty(expr_id)?.clone();
        self.droppable_discard(expr_id, ty)
    }

    /// 语句位置的 `if` / 块表达式用这条判据。
    ///
    /// typeck 把语句化的 `if` 整体记成 `Void`（语句没有值），可 MIR 仍然把
    /// 分支尾表达式的值降级进一个临时值——按 `Void` 判会漏掉这个所有者。
    /// 这里沿 HIR 形状找回「被丢掉的那个值」的类型再走同一套判据。
    fn discard_expression_needs_drop(&self, expr_id: ExprId) -> Option<ql_typeck::Ty> {
        let ty = self.discarded_expression_ty(expr_id)?;
        self.droppable_discard(expr_id, ty)
    }

    /// 一个表达式被丢弃时，它的**值**是什么类型（不是 typeck 给语句记的
    /// `Void`）。形状判不出来、或两支类型对不上时返回 `None`（按保守路线
    /// 泄漏，不冒险析构）。
    fn discarded_expression_ty(&self, expr_id: ExprId) -> Option<ql_typeck::Ty> {
        match &self.hir.expr(expr_id).kind {
            ExprKind::If {
                then_branch,
                else_branch,
                ..
            } => {
                // 缺 `else` 的 `if` 产出 `()`：没有可丢的值。
                let else_branch = else_branch.as_ref()?;
                let then_ty = self.block_value_ty(*then_branch);
                let else_ty = self.discarded_expression_ty(*else_branch);
                match (then_ty, else_ty) {
                    (Some(then_ty), Some(else_ty)) if then_ty == else_ty => Some(then_ty),
                    // 一支发散（`Never`）时，值只可能来自另一支。
                    (Some(then_ty), None) if self.expr_is_never(*else_branch) => Some(then_ty),
                    (None, Some(else_ty)) if self.block_tail_is_never(*then_branch) => {
                        Some(else_ty)
                    }
                    _ => None,
                }
            }
            // `match` 被丢弃的值来自各分支尾表达式；某个分支发散（`Never`）时
            // 它不产出值，跳过它、由其余分支决定。类型对不上就是判不出形状，
            // 保守返回 `None`（泄漏，不冒险析构）。
            ExprKind::Match { arms, .. } => {
                let mut found: Option<ql_typeck::Ty> = None;
                for arm in arms {
                    match self.discarded_expression_ty(arm.body) {
                        Some(arm_ty) => match &found {
                            Some(existing) if existing != &arm_ty => return None,
                            _ => found = Some(arm_ty),
                        },
                        None if self.expr_is_never(arm.body) => {}
                        None => return None,
                    }
                }
                found
            }
            ExprKind::Block(block_id) | ExprKind::Unsafe(block_id) => {
                self.block_value_ty(*block_id)
            }
            _ => {
                let ty = self.typeck.expr_ty(expr_id)?.clone();
                (!matches!(&ty, ql_typeck::Ty::Builtin(ql_resolve::BuiltinType::Void))
                    && !ty.is_never())
                .then_some(ty)
            }
        }
    }

    /// 块表达式的值是尾表达式的值；没有尾表达式（或尾表达式发散）时 `None`。
    fn block_value_ty(&self, block_id: BlockId) -> Option<ql_typeck::Ty> {
        self.block_tail(block_id)
            .and_then(|tail| self.discarded_expression_ty(tail))
    }

    /// 块尾表达式按语句丢弃时，值路径是否处理不了它、必须按支降低。
    ///
    /// 两种情形：尾值本身在丢弃点需要析构（[`Self::discard_expression_needs_drop`]，
    /// 与表达式语句共用同一道安全闸）；或尾表达式是另一个需要按支降低的语句化
    /// `if`（两支类型不一致、或无 `else` 但它的 then 尾值需要析构——此时值路径
    /// 同样没有安全的地方接住并析构该临时值）。供无 `else` 的语句化 `if` 判断
    /// 是否必须改走按支降低，见 [`Self::statement_if_needs_per_branch_discard`]。
    fn block_tail_needs_per_branch_discard(&self, block_id: BlockId) -> bool {
        let Some(tail) = self.block_tail(block_id) else {
            return false;
        };
        if self.discard_expression_needs_drop(tail).is_some() {
            return true;
        }
        matches!(&self.hir.expr(tail).kind, ExprKind::If { .. })
            && self.statement_if_needs_per_branch_discard(tail)
    }

    fn block_tail(&self, block_id: BlockId) -> Option<ExprId> {
        self.hir.block(block_id).tail
    }

    fn block_tail_is_never(&self, block_id: BlockId) -> bool {
        self.block_tail(block_id)
            .is_some_and(|tail| self.expr_is_never(tail))
    }

    /// 类型与「本处新建」两道判据的合流点，见 [`Self::discard_needs_drop`]。
    fn droppable_discard(&self, expr_id: ExprId, ty: ql_typeck::Ty) -> Option<ql_typeck::Ty> {
        if !(self.typeck.drop_impls().needs_drop(&ty) || ty.contains_generic()) {
            return None;
        }
        self.expr_owns_fresh_value(expr_id, 0).then_some(ty)
    }

    /// M6b1 安全闸：`expr_id` 的值是否「在本处求值新建、所有权没有旁路」。
    ///
    /// 只允许能证明是新建值的形状；任何看起来像「从别处按位复制出一个值」
    /// 的形状都返回 `false`。判据只使用 MIR 降级能直接看到的事实（表达式形状、
    /// 函数有没有函数体、接收者怎么传），不依赖跨包源码里可以看到的实现细节。
    ///
    /// 允许的形状：字面量与聚合体字面量、直接调用（见
    /// [`Self::call_result_owns_fresh_value`]）、枚举变体构造、
    /// `if` / `match` / 块 / `unsafe` 块（要求每支与尾表达式同样满足）、以及
    /// 初值可追踪的不可变绑定（`let a = make(); let _ = a;`）。
    ///
    /// 排除的形状（报告 §被排除形状 有完整清单与原因）：方法调用只在方法体
    /// 里构造出返回值时才放行（见 [`Self::method_result_owns_fresh_value`]），
    /// `&self` / `&mut self` 接收者一律排除；`extern "c"` 声明、bridge 复制
    /// 出来的泛型特化、字段与索引投影、解引用、`&x`、`?` 同样排除。
    fn expr_owns_fresh_value(&self, expr_id: ExprId, depth: usize) -> bool {
        // 名字追踪的深度上限只为防御（初值链只能引用更早的绑定，正常不会成环）。
        if depth > 16 {
            return false;
        }
        match &self.hir.expr(expr_id).kind {
            // 字面量与聚合体都在本处构造：析构它是构造者唯一一次销毁。
            ExprKind::Tuple(_)
            | ExprKind::Array(_)
            | ExprKind::RepeatArray { .. }
            | ExprKind::StructLiteral { .. }
            | ExprKind::NoneLiteral => true,
            ExprKind::Call { callee, .. } => self.call_result_owns_fresh_value(*callee, depth + 1),
            // 枚举单元变体（`Option.None` / `Maybe.Empty`）是一次构造：值里
            // 没有 payload 从别处复制过来，析构它是构造者唯一一次销毁。
            ExprKind::Member { .. } => self.enum_variant_for_expr_path(expr_id).is_some(),
            // `match` 的值来自各分支尾表达式；与 `if` 同理，要求每支都新建
            // （发散分支不产出值，跳过）。
            ExprKind::Match { arms, .. } => arms.iter().all(|arm| {
                self.expr_is_never(arm.body) || self.expr_owns_fresh_value(arm.body, depth + 1)
            }),
            ExprKind::If {
                then_branch,
                else_branch,
                ..
            } => {
                self.block_tail_owns_fresh_value(*then_branch, depth)
                    && match else_branch {
                        Some(branch) => self.expr_owns_fresh_value(*branch, depth + 1),
                        // typeck 只允许缺 else 的 `if` 产出 `()`，`()` 没有析构，
                        // 走到这里说明形状比预期宽，保守放过。
                        None => true,
                    }
            }
            ExprKind::Block(block_id) | ExprKind::Unsafe(block_id) => {
                self.block_tail_owns_fresh_value(*block_id, depth)
            }
            ExprKind::Name(_) => self.name_owns_fresh_value(expr_id, depth),
            _ => false,
        }
    }

    /// 块表达式的值由尾表达式产生；没有尾表达式时是 `()`，无析构。
    fn block_tail_owns_fresh_value(&self, block_id: BlockId, depth: usize) -> bool {
        match self.hir.block(block_id).tail {
            Some(tail) => self.expr_owns_fresh_value(tail, depth + 1),
            None => true,
        }
    }

    /// 一个不可变绑定名的值能否追到「本处新建」的初值。
    ///
    /// 只追踪不可变绑定的初值：可变绑定、参数、`self`、`move` 捕获的当前
    /// 持有者从名字本身看不出来，可能在别处被赋值或传入，所以一律不追踪。
    /// 初值链由降级过程当场记录（`immutable_local_values`），不跨函数。
    fn name_owns_fresh_value(&self, expr_id: ExprId, depth: usize) -> bool {
        let Some(ValueResolution::Local(local_id)) = self.resolution.expr_resolution(expr_id)
        else {
            return false;
        };
        let Some(value) = self.immutable_local_values.get(local_id) else {
            return false;
        };
        self.expr_owns_fresh_value(*value, depth + 1)
    }

    /// 一次调用的结果是否「由被调方新建并交回」。
    ///
    /// 三种 callee 分开判：
    ///
    /// - 枚举元组变体构造（`Option.Some(x)` / `Maybe.Full(x)`）：调用现场把
    ///   参数移进新变体，payload 的所有权在此交出，析构它唯一一次销毁。判据与
    ///   [`Self::lower_call_rvalue`] 共用 [`Self::tuple_enum_variant_call_path`]。
    /// - 方法调用：接收者的传递方式只说明 `self` 怎么进方法，不说明方法返回
    ///   什么，必须看方法体的返回形状（见
    ///   [`Self::method_result_owns_fresh_value`]）。
    /// - 非接收者的关联函数退回普通函数判据（函数体可见性，见
    ///   [`Self::function_result_owns_fresh_value`]）。
    fn call_result_owns_fresh_value(&self, callee_expr: ExprId, depth: usize) -> bool {
        if depth > 16 {
            return false;
        }
        if self.tuple_enum_variant_call_path(callee_expr).is_some() {
            return true;
        }
        if let Some((_, target)) = self.resolve_method_value_expr(callee_expr) {
            return self.method_result_owns_fresh_value(target, depth + 1);
        }
        let Some(function) = self.callee_function_ref(callee_expr) else {
            return false;
        };
        self.function_result_owns_fresh_value(function)
    }

    /// 方法调用交回的值是否「方法体里本处新建」。
    ///
    /// **被丢弃值的形状**：语句位置或 `let _` 直接把一次求值的结果丢掉、没有
    /// 任何绑定接住它。这样的值只有在方法体自己把它构造出来时才可以在这里
    /// 析构——聚合体字面量、调用另一个构造者、枚举变体构造，或这些形状组成的
    /// `if` / `match` / 块尾。任何看起来像「把既有所有者按位复制出来」的返回
    /// 形状（字段、索引、解引用读取、名字、`?`、闭包调用）都拒绝，因为调用方
    /// 仍持有那份值，再析构一次就是二次销毁。
    ///
    /// 接收者先过借用闸：`&self` / `&mut self` 的返回值可能只是引用目标的按位
    /// 副本（`std.array.Vec.at` 就是这样），只在 `self` / `var self` /
    /// `move self` 这些按值或就地借用的接收者上才继续看方法体。
    fn method_result_owns_fresh_value(&self, target: MethodTarget, depth: usize) -> bool {
        if depth > 16 {
            return false;
        }
        let declaration = self.hir.function(method_function_ref(self.hir, target));
        let Some(body) = declaration.body else {
            return false;
        };
        if declaration.name.starts_with("__ql_bridge_local_")
            || declaration.name.starts_with("__ql_bridge_")
        {
            return false;
        }
        // 跨包桥接方法的保守裁量，见 [`Self::bridge_method_owns_fresh_result`]。
        // 放在名字前缀排除之后：转发包装（`__ql_bridge_*`）保持「不插析构」，
        // 只有保留原名、整块复制进来的依赖方法体走这条裁量。
        if self.bridge_method_owns_fresh_result(target, declaration) {
            return true;
        }
        let receiver_is_by_value = matches!(
            declaration.params.first(),
            Some(Param::Receiver(receiver))
                if matches!(
                    receiver.kind,
                    ReceiverKind::ReadOnly | ReceiverKind::Move | ReceiverKind::Mutable
                )
        );
        if !receiver_is_by_value {
            return false;
        }
        self.block_returns_own_fresh_value(body, depth + 1)
    }

    /// 跨包桥接方法的结果是否按「本处新建」保守放行。
    ///
    /// 桥接把依赖包落在 `impl` 块上的方法搬进消费者模块：泛型类型整块镜像
    /// 方法体，非泛型类型生成转发包装。镜像方法体保留原名（调用点看到的
    /// `pop` 就是它），转发包装的名字带 `__ql_bridge_` 前缀、仍按原规则排除；
    /// 这里的裁量只覆盖前者。这些方法的目标类型是桥接从依赖接口复制过来的
    /// `extern` 结构/枚举声明（`Struct::is_extern` / `Enum::is_extern`），
    /// 或直接以 [`Ty::Import`] 指名的外部类型——它的定义、存储布局与方法实现
    /// 都在别的包里，本模块看到的方法体是复制文本，
    /// [`Self::block_returns_own_fresh_value`] 的形状分析对它不可靠。
    ///
    /// 因此在**接收者把值交出去**的前提下保守认定返回值为新所有者：
    /// `var self` / `&mut self` / `move self` 会就地改写或整个移走接收者，
    /// 方法返回的是它从接收者存储里取出的那一份（`Vec.pop` 先减长度再交回
    /// 元素），不是接收者仍然持有的副本。`self`（按值只读）与 `&self`
    /// （共享借用）排除，理由与 [`Self::method_result_owns_fresh_value`] 的
    /// 借用闸一致：它们可能只是把字段按位复制出来（`std.array.Vec.at`）。
    ///
    /// 不会二次析构：这个判定只被 [`Self::droppable_discard`] 在「求值后直接
    /// 丢弃、没有任何绑定接住」的位置询问，值只在这一处析构一次；接收者自身
    /// 剩余的字段仍由其作用域清理负责。
    fn bridge_method_owns_fresh_result(
        &self,
        target: MethodTarget,
        declaration: &Function,
    ) -> bool {
        if !matches!(
            declaration.params.first(),
            Some(Param::Receiver(receiver))
                if matches!(
                    receiver.kind,
                    ReceiverKind::Mutable | ReceiverKind::Exclusive | ReceiverKind::Move
                )
        ) {
            return false;
        }
        let type_expr = match &self.hir.item(target.item_id).kind {
            // 只认固有 `impl`：trait impl 与 `impl Drop` 的方法语义由 trait
            // 决定，`extend` 只给内建接收者用，都不在这里裁量。
            ItemKind::Impl(implementation) if implementation.trait_ty.is_none() => {
                implementation.target
            }
            _ => return false,
        };
        match ql_typeck::lower_type(self.hir, self.resolution, type_expr) {
            Ty::Item { item_id, .. } => self.item_is_foreign_aggregate(item_id),
            // 没有复制声明、直接以导入类型出现的接收者，定义同样在别的包里。
            Ty::Import { .. } => true,
            _ => false,
        }
    }

    /// 该条目是否是从别的包接口复制出来的 `extern` 结构/枚举声明。
    fn item_is_foreign_aggregate(&self, item_id: ItemId) -> bool {
        match &self.hir.item(item_id).kind {
            ItemKind::Struct(struct_decl) => struct_decl.is_extern,
            ItemKind::Enum(enum_decl) => enum_decl.is_extern,
            _ => false,
        }
    }

    /// 方法体（块）里每个 `return` 与块尾表达式的值是否都是本处新建。
    ///
    /// 返回 `false` 只表示「判不出」，调用方按保守路线不插入析构。
    fn block_returns_own_fresh_value(&self, block_id: BlockId, depth: usize) -> bool {
        if depth > 16 {
            return false;
        }
        let block = self.hir.block(block_id);
        for statement in &block.statements {
            if !self.statement_returns_own_fresh_value(*statement, depth + 1) {
                return false;
            }
        }
        match block.tail {
            Some(tail) => self.expr_owns_fresh_value(tail, depth + 1),
            None => true,
        }
    }

    /// 一条语句是否 `return` 了非新建或判不出的值。
    fn statement_returns_own_fresh_value(&self, statement_id: StmtId, depth: usize) -> bool {
        if depth > 16 {
            return false;
        }
        match &self.hir.stmt(statement_id).kind {
            StmtKind::Return(Some(value)) => self.expr_owns_fresh_value(*value, depth + 1),
            StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => true,
            StmtKind::Let { value, .. } | StmtKind::Defer(value) => {
                self.expr_nested_returns_own_fresh_value(*value, depth + 1)
            }
            StmtKind::Expr { expr, .. } => {
                self.expr_nested_returns_own_fresh_value(*expr, depth + 1)
            }
            StmtKind::While { condition, body } => {
                self.expr_nested_returns_own_fresh_value(*condition, depth + 1)
                    && self.block_returns_own_fresh_value(*body, depth + 1)
            }
            StmtKind::Loop { body } => self.block_returns_own_fresh_value(*body, depth + 1),
            StmtKind::For { iterable, body, .. } => {
                self.expr_nested_returns_own_fresh_value(*iterable, depth + 1)
                    && self.block_returns_own_fresh_value(*body, depth + 1)
            }
        }
    }

    /// 普通表达式里嵌着的、可能包住 `return` 的结构化子表达式。
    ///
    /// 只有 `if` / `match` / 块能包住 `return`；闭包体属于另一个可调用对象，
    /// 丢弃点看不到它的返回语句。其余表达式返回 `true`（没有内嵌 `return`）。
    fn expr_nested_returns_own_fresh_value(&self, expr_id: ExprId, depth: usize) -> bool {
        if depth > 16 {
            return false;
        }
        match &self.hir.expr(expr_id).kind {
            ExprKind::Block(block_id)
            | ExprKind::Unsafe(block_id)
            | ExprKind::Scope(block_id) => self.block_returns_own_fresh_value(*block_id, depth + 1),
            ExprKind::If {
                then_branch,
                else_branch,
                ..
            } => {
                self.block_returns_own_fresh_value(*then_branch, depth + 1)
                    && match else_branch {
                        Some(branch) => {
                            self.expr_nested_returns_own_fresh_value(*branch, depth + 1)
                        }
                        None => true,
                    }
            }
            ExprKind::Match { arms, .. } => arms
                .iter()
                .all(|arm| self.expr_nested_returns_own_fresh_value(arm.body, depth + 1)),
            ExprKind::Closure { .. } => true,
            _ => true,
        }
    }

    /// 被调函数的结果是否由它本处新建。
    ///
    /// 两种情况排除：
    ///
    /// - 没有函数体：`extern "c" fn` 声明（跨包非泛型函数走这条），函数体不在
    ///   本模块里，返回值是不是调用方已有值的按位复制不可见。
    /// - 名字带 bridge 前缀：bridge 把依赖源码复制进消费者包做泛型特化，本地
    ///   泛型函数与跨包泛型函数走同一套复制、名字以外的形状看不出区别；跨包
    ///   那一侧可能把 `&self` 复制出来的字段当返回值（`std.array.at` 就是），
    ///   所以带前缀的函数统一排除。
    fn function_result_owns_fresh_value(&self, function: hir::FunctionRef) -> bool {
        let declaration = self.hir.function(function);
        if declaration.body.is_none() {
            return false;
        }
        !(declaration.name.starts_with("__ql_bridge_local_")
            || declaration.name.starts_with("__ql_bridge_"))
    }

    /// callee 表达式直接点名的函数。
    ///
    /// 与 [`Self::lower_call_arguments`] 的解析顺序一致：重载调用用类型检查
    /// 选中的声明，普通名字走求解器给出的值绑定。
    fn callee_function_ref(&self, callee_expr: ExprId) -> Option<hir::FunctionRef> {
        if let Some(function) = self.typeck.call_target(callee_expr) {
            return Some(function);
        }
        match self.resolution.expr_resolution(callee_expr)? {
            ValueResolution::Function(function) => Some(*function),
            ValueResolution::Item(item) => {
                matches!(&self.hir.item(*item).kind, ItemKind::Function(_))
                    .then_some(hir::FunctionRef::Item(*item))
            }
            ValueResolution::Import(binding) => local_item_for_import_binding(self.hir, binding)
                .filter(|item| matches!(&self.hir.item(*item).kind, ItemKind::Function(_)))
                .map(hir::FunctionRef::Item),
            _ => None,
        }
    }

    /// The destructor cleanup `local` registered, looked up from `scope` outwards.
    fn drop_cleanup(&self, scope: ScopeId, local: LocalId) -> Option<CleanupId> {
        let mut scope = Some(scope);
        while let Some(id) = scope {
            let scope_data = self.body.scope(id);
            if let Some(cleanup) = scope_data.drops.iter().copied().find(|cleanup| {
                matches!(
                    self.body.cleanup(*cleanup).kind,
                    CleanupKind::Drop { local: dropped } if dropped == local
                )
            }) {
                return Some(cleanup);
            }
            scope = scope_data.parent;
        }
        None
    }

    /// Set `local`'s drop flags, marking that it currently owns its value.
    ///
    /// A local tracked per leaf has one flag per leaf; a local destroyed whole
    /// has its single flag.
    fn emit_drop_flag_init(&mut self, current: BasicBlockId, local: LocalId) {
        let span = self.body.local(local).span;
        let Some(flag) = self.body.drop_flag(local) else {
            return;
        };
        let anchor = self.emit_flag_store(current, span, flag, true);
        self.flag_init_anchors.insert(local, (current, anchor));
    }

    /// Run a destructor when its drop flag is still set.
    ///
    /// The flag is tested at run time because whether the value was moved into
    /// somebody else before scope exit is only known then. The destructor runs in
    /// a block of its own so the value stays alive for the rest of the scope's
    /// exit; the caller continues in the block this returns.
    fn emit_flag_check(
        &mut self,
        current: BasicBlockId,
        flag: LocalId,
        span: ql_span::Span,
        cleanup: crate::CleanupId,
    ) -> BasicBlockId {
        let drop_block = self.new_block(span);
        let next = self.new_block(span);

        self.set_terminator(
            current,
            span,
            TerminatorKind::Branch {
                condition: Operand::Place(Place::local(flag)),
                then_target: drop_block,
                else_target: next,
            },
        );
        self.push_statement(drop_block, span, StatementKind::RunCleanup { cleanup });
        self.set_terminator(drop_block, span, TerminatorKind::Goto { target: next });
        next
    }

    /// Run `local`'s destructor when its drop flag is still set.
    fn emit_drop_flag_check(
        &mut self,
        current: BasicBlockId,
        local: LocalId,
        cleanup: crate::CleanupId,
    ) -> BasicBlockId {
        let Some(flag) = self.body.drop_flag(local) else {
            return current;
        };
        let span = self.body.local(local).span;
        self.emit_flag_check(current, flag, span, cleanup)
    }

    /// Run the destructors of `scope`, in reverse declaration order.
    fn emit_scope_drops(&mut self, current: BasicBlockId, scope: &MirScope) -> BasicBlockId {
        let mut current = current;
        for cleanup in scope.drops.iter().rev() {
            let span = self.body.cleanup(*cleanup).span;
            match self.body.cleanup(*cleanup).kind.clone() {
                CleanupKind::Drop { local } => {
                    current = self.emit_drop_flag_check(current, local, *cleanup);
                }
                CleanupKind::DropPart { flag, .. } => {
                    current = self.emit_flag_check(current, flag, span, *cleanup);
                }
                _ => {}
            }
        }
        current
    }

    fn collect_binding_locals(&self, pattern: PatternId) -> Vec<hir::LocalId> {
        let mut locals = Vec::new();
        self.collect_binding_locals_recursive(pattern, &mut locals);
        locals
    }

    fn collect_binding_locals_recursive(&self, pattern: PatternId, locals: &mut Vec<hir::LocalId>) {
        match &self.hir.pattern(pattern).kind {
            PatternKind::Binding(local) => locals.push(*local),
            PatternKind::Tuple(items)
            | PatternKind::Array(items)
            | PatternKind::TupleStruct { items, .. } => {
                for item in items {
                    self.collect_binding_locals_recursive(*item, locals);
                }
            }
            PatternKind::Struct { fields, .. } => {
                for field in fields {
                    self.collect_binding_locals_recursive(field.pattern, locals);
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

    /// The body-local place that stands for item when it is a static with
    /// storage, or None when this body must keep folding it.
    ///
    /// The local is allocated once per body, directly in the local arena: it is
    /// not pushed into scope.locals, so it never gets
    /// StorageLive/StorageDead, and its address is the module global
    /// rather than a stack slot. It is mut because a static is written
    /// through this very place.
    fn static_local(&mut self, item: ItemId, _scope: ScopeId) -> Option<LocalId> {
        if !self.static_globals.contains_key(&item) {
            return None;
        }
        if let Some(local) = self.static_locals.get(&item) {
            return Some(*local);
        }
        let ItemKind::Static(global) = &self.hir.item(item).kind else {
            return None;
        };
        let local = self.body.alloc_local(LocalDecl {
            name: global.name.clone(),
            span: global.span,
            mutable: true,
            kind: LocalKind::Static { item },
            origin: LocalOrigin::Temp { ordinal: 0 },
            scope: self.body.root_scope,
        });
        self.static_locals.insert(item, local);
        Some(local)
    }

    fn ensure_binding_local(
        &mut self,
        hir_local: hir::LocalId,
        scope: ScopeId,
        mutable: bool,
    ) -> LocalId {
        if let Some(local) = self.local_map.get(&hir_local) {
            return *local;
        }

        let local = self.alloc_local_in_scope(
            scope,
            self.hir.local(hir_local).name.clone(),
            self.hir.local(hir_local).span,
            mutable,
            LocalKind::Binding,
            LocalOrigin::Binding(hir_local),
        );
        self.local_map.insert(hir_local, local);
        local
    }

    /// Emit the exit sequence of `scope` and every enclosing scope up to
    /// `stop_before`.
    ///
    /// `run_remainders` says whether this exit abandons enclosing `for` loops
    /// early (`break`, `return`, `?`). Only then do the loops' remaining-element
    /// cleanups run; the normal end of a loop body has consumed every element.
    fn emit_scope_exit(
        &mut self,
        current: BasicBlockId,
        scope: ScopeId,
        stop_before: Option<ScopeId>,
        run_remainders: bool,
    ) -> BasicBlockId {
        let mut cursor = Some(scope);
        let mut current = current;
        while let Some(scope_id) = cursor {
            if Some(scope_id) == stop_before {
                break;
            }

            let scope = self.body.scope(scope_id).clone();
            // nursery 的 join 必须早于本作用域的 defer 与析构：挂靠任务可能
            // 仍引用即将销毁的值，先销毁再 join 就是 use-after-free。
            if scope.nursery {
                self.push_statement(
                    current,
                    scope.span,
                    StatementKind::ScopeExit { scope: scope_id },
                );
            }
            for cleanup in scope.cleanups.iter().rev() {
                self.push_statement(
                    current,
                    self.body.cleanup(*cleanup).span,
                    StatementKind::RunCleanup { cleanup: *cleanup },
                );
            }
            current = self.emit_scope_drops(current, &scope);
            if run_remainders {
                for cleanup in &scope.remainder_drops {
                    self.push_statement(
                        current,
                        self.body.cleanup(*cleanup).span,
                        StatementKind::RunCleanup { cleanup: *cleanup },
                    );
                }
            }
            for local in scope.locals.iter().rev() {
                self.push_statement(
                    current,
                    self.body.local(*local).span,
                    StatementKind::StorageDead { local: *local },
                );
            }
            cursor = scope.parent;
        }
        current
    }

    fn materialize_rvalue(
        &mut self,
        current: BasicBlockId,
        scope: ScopeId,
        span: ql_span::Span,
        value: Rvalue,
    ) -> (BasicBlockId, Operand) {
        let local = self.alloc_temp(scope, span);
        self.push_statement(current, span, StatementKind::StorageLive { local });
        self.push_statement(
            current,
            span,
            StatementKind::Assign {
                place: Place::local(local),
                value,
            },
        );
        (current, Operand::Place(Place::local(local)))
    }

    fn materialize_operand(
        &mut self,
        current: BasicBlockId,
        scope: ScopeId,
        span: ql_span::Span,
        operand: Operand,
    ) -> (BasicBlockId, LocalId) {
        let local = self.alloc_temp(scope, span);
        self.push_statement(current, span, StatementKind::StorageLive { local });
        self.push_statement(
            current,
            span,
            StatementKind::Assign {
                place: Place::local(local),
                value: Rvalue::Use(operand),
            },
        );
        (current, local)
    }

    fn alloc_temp(&mut self, scope: ScopeId, span: ql_span::Span) -> LocalId {
        let ordinal = self.temp_counter;
        self.temp_counter += 1;
        self.alloc_local_in_scope(
            scope,
            format!("_t{ordinal}"),
            span,
            false,
            LocalKind::Temp,
            LocalOrigin::Temp { ordinal },
        )
    }

    fn alloc_local_in_scope(
        &mut self,
        scope: ScopeId,
        name: String,
        span: ql_span::Span,
        mutable: bool,
        kind: LocalKind,
        origin: LocalOrigin,
    ) -> LocalId {
        let local = self.body.alloc_local(LocalDecl {
            name,
            span,
            mutable,
            kind,
            origin,
            scope,
        });
        self.body.scope_mut(scope).locals.push(local);
        local
    }

    fn alloc_scope(
        &mut self,
        span: ql_span::Span,
        kind: ScopeKind,
        parent: Option<ScopeId>,
    ) -> ScopeId {
        self.body.alloc_scope(MirScope {
            span,
            kind,
            parent,
            locals: Vec::new(),
            cleanups: Vec::new(),
            drops: Vec::new(),
            remainder_drops: Vec::new(),
            nursery: false,
        })
    }

    /// 分配一个显式 nursery 作用域（`scope { ... }`，C-07）。
    fn alloc_nursery_scope(
        &mut self,
        span: ql_span::Span,
        kind: ScopeKind,
        parent: Option<ScopeId>,
    ) -> ScopeId {
        let scope = self.alloc_scope(span, kind, parent);
        self.body.scope_mut(scope).nursery = true;
        scope
    }

    fn new_block(&mut self, span: ql_span::Span) -> BasicBlockId {
        self.body.alloc_block(BasicBlock {
            span,
            statements: Vec::new(),
            terminator: Terminator {
                span,
                kind: TerminatorKind::Terminate,
            },
        })
    }

    fn push_statement(
        &mut self,
        block: BasicBlockId,
        span: ql_span::Span,
        kind: StatementKind,
    ) -> StatementId {
        let statement = self.body.alloc_statement(Statement { span, kind });
        self.body.block_mut(block).statements.push(statement);
        statement
    }

    fn set_terminator(&mut self, block: BasicBlockId, span: ql_span::Span, kind: TerminatorKind) {
        self.body.block_mut(block).terminator = Terminator { span, kind };
    }

    fn item_name(&self, item: ItemId) -> String {
        match &self.hir.item(item).kind {
            ItemKind::Function(function) => function.name.clone(),
            ItemKind::Const(global) | ItemKind::Static(global) => global.name.clone(),
            ItemKind::Struct(struct_item) => struct_item.name.clone(),
            ItemKind::Enum(enum_item) => enum_item.name.clone(),
            ItemKind::Trait(trait_item) => trait_item.name.clone(),
            ItemKind::Impl(_) => "impl".to_owned(),
            ItemKind::Extend(_) => "extend".to_owned(),
            ItemKind::TypeAlias(alias) => alias.name.clone(),
            ItemKind::ExternBlock(_) => "extern".to_owned(),
        }
    }
}
