//! Read-only analysis of guards, patterns, closures, and cleanups over HIR/MIR.

use ql_ast::{BinaryOp, UnaryOp};
use ql_hir::{self as hir};
use ql_hir::{FunctionRef, ItemId, ItemKind, PatternKind};
use ql_mir::{self as mir};
use ql_mir::{Constant, LocalOrigin, Operand, Place, Rvalue, StatementKind, TerminatorKind};
use ql_resolve::{BuiltinType, ImportBinding, ResolutionMap, ValueResolution};
use ql_span::Span;
use ql_typeck::{Ty, TypeckResult, lower_type};
use std::collections::{HashMap, HashSet};

use crate::abi::{const_or_static_item_type, is_supported_closure_capture_ty};
use crate::emitter::ModuleEmitter;
use crate::layout::{FunctionSignature, SignatureTable, callable_ty_from_signature};
use crate::literals::llvm_integer_literal;
use crate::naming::{is_void_ty, transparent_backend_value_ty};
use crate::shapes::{
    CleanupCapturingClosureAssignment, CleanupCapturingClosureBinding,
    CleanupCapturingClosureBindingValue, CleanupDirectCapturingClosureExpr,
    CleanupIntegerCapturingClosureMatchArm, SupportedBoolMatchPattern,
    SupportedCleanupSharedLocalIfBinding, SupportedCleanupSharedLocalMatchBinding,
    SupportedIntegerMatchPattern, SupportedStringMatchPattern, cleanup_for_iterable_shape,
};

pub(crate) fn pattern_kind(module: &hir::Module, pattern: hir::PatternId) -> &PatternKind {
    &module.pattern(pattern).kind
}

pub(crate) fn guard_literal_bool(
    module: &hir::Module,
    resolution: &ResolutionMap,
    expr_id: hir::ExprId,
) -> Option<bool> {
    let mut visited = HashSet::new();
    guard_literal_bool_expr(module, resolution, expr_id, &mut visited)
}

pub(crate) fn guard_literal_int(
    module: &hir::Module,
    resolution: &ResolutionMap,
    expr_id: hir::ExprId,
) -> Option<i64> {
    let mut visited = HashSet::new();
    guard_literal_int_expr(module, resolution, expr_id, &mut visited)
}

pub(crate) fn pattern_literal_bool(
    module: &hir::Module,
    resolution: &ResolutionMap,
    pattern: hir::PatternId,
) -> Option<bool> {
    let source = pattern_literal_source_expr(module, resolution, pattern)?;
    let mut visited = HashSet::new();
    guard_literal_bool_expr(module, resolution, source, &mut visited)
}

pub(crate) fn pattern_literal_int(
    module: &hir::Module,
    resolution: &ResolutionMap,
    pattern: hir::PatternId,
) -> Option<i64> {
    let source = pattern_literal_source_expr(module, resolution, pattern)?;
    let mut visited = HashSet::new();
    guard_literal_int_expr(module, resolution, source, &mut visited)
}

pub(crate) fn pattern_literal_string(
    module: &hir::Module,
    resolution: &ResolutionMap,
    pattern: hir::PatternId,
) -> Option<String> {
    let source = pattern_literal_source_expr(module, resolution, pattern)?;
    let mut visited = HashSet::new();
    guard_literal_string_expr(module, resolution, source, &mut visited)
}

fn pattern_literal_source_expr(
    module: &hir::Module,
    resolution: &ResolutionMap,
    pattern: hir::PatternId,
) -> Option<hir::ExprId> {
    let item_id = local_item_for_value_resolution(module, resolution.pattern_resolution(pattern)?)?;
    let mut visited = HashSet::new();
    guard_literal_source_item(module, resolution, item_id, &mut visited)
}

pub(crate) enum SupportedBoolGuardAnalysis {
    Always,
    Skip,
    Dynamic(hir::ExprId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BoolGuardScrutineeRelation {
    Same,
    Negated,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GuardScalarKind {
    Bool,
    Int,
}

pub(crate) fn supported_bool_guard(
    module: &hir::Module,
    resolution: &ResolutionMap,
    typeck: &TypeckResult,
    signatures: &SignatureTable,
    body: &mir::MirBody,
    local_types: &HashMap<mir::LocalId, Ty>,
    immutable_place_aliases: &HashMap<mir::LocalId, mir::Place>,
    scrutinee: &Operand,
    arm_pattern: hir::PatternId,
    expr_id: hir::ExprId,
) -> Option<SupportedBoolGuardAnalysis> {
    match guard_literal_bool(module, resolution, expr_id) {
        Some(true) => Some(SupportedBoolGuardAnalysis::Always),
        Some(false) => Some(SupportedBoolGuardAnalysis::Skip),
        None => fold_bool_guard_against_scrutinee(
            module,
            resolution,
            signatures,
            body,
            local_types,
            immutable_place_aliases,
            scrutinee,
            arm_pattern,
            expr_id,
        )
        .or_else(|| {
            runtime_bool_guard_supported(
                module,
                resolution,
                typeck,
                signatures,
                body,
                local_types,
                arm_pattern,
                expr_id,
            )
            .then_some(SupportedBoolGuardAnalysis::Dynamic(expr_id))
        }),
    }
}

fn fold_bool_guard_against_scrutinee(
    module: &hir::Module,
    resolution: &ResolutionMap,
    signatures: &SignatureTable,
    body: &mir::MirBody,
    local_types: &HashMap<mir::LocalId, Ty>,
    immutable_place_aliases: &HashMap<mir::LocalId, mir::Place>,
    scrutinee: &Operand,
    arm_pattern: hir::PatternId,
    expr_id: hir::ExprId,
) -> Option<SupportedBoolGuardAnalysis> {
    let pattern = supported_bool_match_pattern(module, resolution, arm_pattern)?;
    let relation = bool_guard_relation_to_scrutinee(
        module,
        resolution,
        signatures,
        body,
        local_types,
        immutable_place_aliases,
        scrutinee,
        arm_pattern,
        expr_id,
    )?;
    match (pattern, relation) {
        (SupportedBoolMatchPattern::True, BoolGuardScrutineeRelation::Same)
        | (SupportedBoolMatchPattern::False, BoolGuardScrutineeRelation::Negated) => {
            Some(SupportedBoolGuardAnalysis::Always)
        }
        (SupportedBoolMatchPattern::True, BoolGuardScrutineeRelation::Negated)
        | (SupportedBoolMatchPattern::False, BoolGuardScrutineeRelation::Same) => {
            Some(SupportedBoolGuardAnalysis::Skip)
        }
        (SupportedBoolMatchPattern::CatchAll, _) => None,
    }
}

fn invert_bool_guard_scrutinee_relation(
    relation: BoolGuardScrutineeRelation,
) -> BoolGuardScrutineeRelation {
    match relation {
        BoolGuardScrutineeRelation::Same => BoolGuardScrutineeRelation::Negated,
        BoolGuardScrutineeRelation::Negated => BoolGuardScrutineeRelation::Same,
    }
}

fn bool_guard_relation_from_scrutinee_bool_compare(
    relation: BoolGuardScrutineeRelation,
    op: BinaryOp,
    literal: bool,
) -> Option<BoolGuardScrutineeRelation> {
    match (op, literal) {
        (BinaryOp::EqEq, true) | (BinaryOp::BangEq, false) => Some(relation),
        (BinaryOp::EqEq, false) | (BinaryOp::BangEq, true) => {
            Some(invert_bool_guard_scrutinee_relation(relation))
        }
        _ => None,
    }
}

fn bool_guard_relation_to_scrutinee(
    module: &hir::Module,
    resolution: &ResolutionMap,
    signatures: &SignatureTable,
    body: &mir::MirBody,
    local_types: &HashMap<mir::LocalId, Ty>,
    immutable_place_aliases: &HashMap<mir::LocalId, mir::Place>,
    scrutinee: &Operand,
    arm_pattern: hir::PatternId,
    expr_id: hir::ExprId,
) -> Option<BoolGuardScrutineeRelation> {
    match &module.expr(expr_id).kind {
        hir::ExprKind::Binary {
            left,
            op: op @ (BinaryOp::EqEq | BinaryOp::BangEq),
            right,
        } => {
            if let Some(relation) = bool_guard_relation_to_scrutinee(
                module,
                resolution,
                signatures,
                body,
                local_types,
                immutable_place_aliases,
                scrutinee,
                arm_pattern,
                *left,
            ) {
                let literal = guard_literal_bool(module, resolution, *right)?;
                return bool_guard_relation_from_scrutinee_bool_compare(relation, *op, literal);
            }

            if let Some(relation) = bool_guard_relation_to_scrutinee(
                module,
                resolution,
                signatures,
                body,
                local_types,
                immutable_place_aliases,
                scrutinee,
                arm_pattern,
                *right,
            ) {
                let literal = guard_literal_bool(module, resolution, *left)?;
                return bool_guard_relation_from_scrutinee_bool_compare(relation, *op, literal);
            }

            None
        }
        hir::ExprKind::Unary {
            op: UnaryOp::Not,
            expr,
        } => match bool_guard_relation_to_scrutinee(
            module,
            resolution,
            signatures,
            body,
            local_types,
            immutable_place_aliases,
            scrutinee,
            arm_pattern,
            *expr,
        )? {
            BoolGuardScrutineeRelation::Same => Some(BoolGuardScrutineeRelation::Negated),
            BoolGuardScrutineeRelation::Negated => Some(BoolGuardScrutineeRelation::Same),
        },
        hir::ExprKind::Block(block_id) | hir::ExprKind::Unsafe(block_id) => {
            module.block(*block_id).tail.and_then(|tail| {
                bool_guard_relation_to_scrutinee(
                    module,
                    resolution,
                    signatures,
                    body,
                    local_types,
                    immutable_place_aliases,
                    scrutinee,
                    arm_pattern,
                    tail,
                )
            })
        }
        hir::ExprKind::Question(inner) | hir::ExprKind::Cast { expr: inner, .. } => {
            bool_guard_relation_to_scrutinee(
                module,
                resolution,
                signatures,
                body,
                local_types,
                immutable_place_aliases,
                scrutinee,
                arm_pattern,
                *inner,
            )
        }
        _ => {
            let Operand::Place(scrutinee_place) = scrutinee else {
                return None;
            };
            let (guard_place, guard_ty) = guard_expr_place_with_ty(
                module,
                resolution,
                body,
                local_types,
                Some(arm_pattern),
                expr_id,
            )?;
            let canonical_scrutinee =
                canonicalize_immutable_place_alias(scrutinee_place, immutable_place_aliases);
            let canonical_guard =
                canonicalize_immutable_place_alias(&guard_place, immutable_place_aliases);
            (guard_ty.is_bool() && canonical_guard == canonical_scrutinee)
                .then_some(BoolGuardScrutineeRelation::Same)
        }
    }
}

fn runtime_bool_guard_supported(
    module: &hir::Module,
    resolution: &ResolutionMap,
    typeck: &TypeckResult,
    signatures: &SignatureTable,
    body: &mir::MirBody,
    local_types: &HashMap<mir::LocalId, Ty>,
    arm_pattern: hir::PatternId,
    expr_id: hir::ExprId,
) -> bool {
    match &module.expr(expr_id).kind {
        hir::ExprKind::Unary {
            op: UnaryOp::Not,
            expr,
        } => runtime_bool_guard_supported(
            module,
            resolution,
            typeck,
            signatures,
            body,
            local_types,
            arm_pattern,
            *expr,
        ),
        hir::ExprKind::Binary { left, op, right }
            if matches!(op, BinaryOp::AndAnd | BinaryOp::OrOr) =>
        {
            runtime_bool_guard_supported(
                module,
                resolution,
                typeck,
                signatures,
                body,
                local_types,
                arm_pattern,
                *left,
            ) && runtime_bool_guard_supported(
                module,
                resolution,
                typeck,
                signatures,
                body,
                local_types,
                arm_pattern,
                *right,
            )
        }
        hir::ExprKind::Binary { left, op, right } => {
            let Some(left_kind) = supported_guard_scalar_expr(
                module,
                resolution,
                typeck,
                signatures,
                body,
                local_types,
                arm_pattern,
                *left,
            ) else {
                return false;
            };
            let Some(right_kind) = supported_guard_scalar_expr(
                module,
                resolution,
                typeck,
                signatures,
                body,
                local_types,
                arm_pattern,
                *right,
            ) else {
                return false;
            };

            left_kind == right_kind
                && match left_kind {
                    GuardScalarKind::Bool => matches!(op, BinaryOp::EqEq | BinaryOp::BangEq),
                    GuardScalarKind::Int => matches!(
                        op,
                        BinaryOp::EqEq
                            | BinaryOp::BangEq
                            | BinaryOp::Gt
                            | BinaryOp::GtEq
                            | BinaryOp::Lt
                            | BinaryOp::LtEq
                    ),
                }
        }
        _ => {
            supported_guard_scalar_expr(
                module,
                resolution,
                typeck,
                signatures,
                body,
                local_types,
                arm_pattern,
                expr_id,
            ) == Some(GuardScalarKind::Bool)
        }
    }
}

fn supported_guard_scalar_expr(
    module: &hir::Module,
    resolution: &ResolutionMap,
    typeck: &TypeckResult,
    signatures: &SignatureTable,
    body: &mir::MirBody,
    local_types: &HashMap<mir::LocalId, Ty>,
    arm_pattern: hir::PatternId,
    expr_id: hir::ExprId,
) -> Option<GuardScalarKind> {
    match &module.expr(expr_id).kind {
        hir::ExprKind::Bool(_) => Some(GuardScalarKind::Bool),
        hir::ExprKind::Integer(_) => Some(GuardScalarKind::Int),
        hir::ExprKind::Binary {
            left,
            op: BinaryOp::Assign,
            right,
        } => {
            let (_, target_ty) = guard_expr_place_with_ty(
                module,
                resolution,
                body,
                local_types,
                Some(arm_pattern),
                *left,
            )?;
            let target_kind = guard_scalar_kind_for_ty(module, resolution, &target_ty)?;
            let value_kind = supported_guard_scalar_expr(
                module,
                resolution,
                typeck,
                signatures,
                body,
                local_types,
                arm_pattern,
                *right,
            )?;
            (target_kind == value_kind).then_some(target_kind)
        }
        hir::ExprKind::Binary { left, op, right }
            if matches!(
                op,
                BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Rem
            ) =>
        {
            let left_kind = supported_guard_scalar_expr(
                module,
                resolution,
                typeck,
                signatures,
                body,
                local_types,
                arm_pattern,
                *left,
            )?;
            let right_kind = supported_guard_scalar_expr(
                module,
                resolution,
                typeck,
                signatures,
                body,
                local_types,
                arm_pattern,
                *right,
            )?;
            (left_kind == GuardScalarKind::Int && right_kind == GuardScalarKind::Int)
                .then_some(GuardScalarKind::Int)
        }
        hir::ExprKind::Binary {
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
        } => runtime_bool_guard_supported(
            module,
            resolution,
            typeck,
            signatures,
            body,
            local_types,
            arm_pattern,
            expr_id,
        )
        .then_some(GuardScalarKind::Bool),
        hir::ExprKind::Unary {
            op: UnaryOp::Not,
            expr,
        } => {
            if guard_literal_bool(module, resolution, *expr).is_some()
                || runtime_bool_guard_supported(
                    module,
                    resolution,
                    typeck,
                    signatures,
                    body,
                    local_types,
                    arm_pattern,
                    *expr,
                )
            {
                Some(GuardScalarKind::Bool)
            } else {
                None
            }
        }
        hir::ExprKind::Unary {
            op: UnaryOp::Neg,
            expr,
        } => supported_guard_scalar_expr(
            module,
            resolution,
            typeck,
            signatures,
            body,
            local_types,
            arm_pattern,
            *expr,
        )
        .filter(|kind| *kind == GuardScalarKind::Int),
        hir::ExprKind::Unary {
            op: UnaryOp::Await, ..
        } => typeck
            .expr_ty(expr_id)
            .and_then(|ty| guard_scalar_kind_for_ty(module, resolution, &ty)),
        hir::ExprKind::Call { callee, args } => supported_guard_call_expr(
            module,
            resolution,
            typeck,
            signatures,
            body,
            local_types,
            arm_pattern,
            *callee,
            args,
        ),
        hir::ExprKind::Name(_) => match resolution.expr_resolution(expr_id) {
            Some(ValueResolution::Local(local_id))
                if pattern_binds_local(module, arm_pattern, *local_id) =>
            {
                let local = mir_local_for_hir_local(body, *local_id)?;
                let ty = local_types.get(&local)?;
                guard_scalar_kind_for_ty(module, resolution, ty)
            }
            Some(ValueResolution::Item(_)) | Some(ValueResolution::Import(_)) => {
                if guard_literal_bool(module, resolution, expr_id).is_some() {
                    Some(GuardScalarKind::Bool)
                } else if guard_literal_int(module, resolution, expr_id).is_some() {
                    Some(GuardScalarKind::Int)
                } else {
                    None
                }
            }
            Some(ValueResolution::Local(_))
            | Some(ValueResolution::Param(_))
            | Some(ValueResolution::ArrayLengthGeneric(_))
            | Some(ValueResolution::SelfValue)
            | Some(ValueResolution::Function(_))
            | None => guard_expr_ty(
                module,
                resolution,
                typeck,
                signatures,
                body,
                local_types,
                Some(arm_pattern),
                expr_id,
            )
            .and_then(|ty| guard_scalar_kind_for_ty(module, resolution, &ty)),
        },
        hir::ExprKind::Member { .. } | hir::ExprKind::Bracket { .. } => {
            if guard_literal_bool(module, resolution, expr_id).is_some() {
                Some(GuardScalarKind::Bool)
            } else if guard_literal_int(module, resolution, expr_id).is_some() {
                Some(GuardScalarKind::Int)
            } else {
                guard_expr_ty(
                    module,
                    resolution,
                    typeck,
                    signatures,
                    body,
                    local_types,
                    Some(arm_pattern),
                    expr_id,
                )
                .and_then(|ty| guard_scalar_kind_for_ty(module, resolution, &ty))
            }
        }
        hir::ExprKind::Block(block_id) | hir::ExprKind::Unsafe(block_id) => {
            module.block(*block_id).tail.and_then(|tail| {
                supported_guard_scalar_expr(
                    module,
                    resolution,
                    typeck,
                    signatures,
                    body,
                    local_types,
                    arm_pattern,
                    tail,
                )
            })
        }
        hir::ExprKind::Question(inner) | hir::ExprKind::Cast { expr: inner, .. } => {
            supported_guard_scalar_expr(
                module,
                resolution,
                typeck,
                signatures,
                body,
                local_types,
                arm_pattern,
                *inner,
            )
        }
        _ => None,
    }
}

fn supported_guard_call_expr(
    module: &hir::Module,
    resolution: &ResolutionMap,
    typeck: &TypeckResult,
    signatures: &SignatureTable,
    body: &mir::MirBody,
    local_types: &HashMap<mir::LocalId, Ty>,
    arm_pattern: hir::PatternId,
    callee_expr: hir::ExprId,
    args: &[hir::CallArg],
) -> Option<GuardScalarKind> {
    let (_, return_ty) = supported_guard_call(
        module,
        resolution,
        typeck,
        signatures,
        body,
        local_types,
        arm_pattern,
        callee_expr,
        args,
    )?;
    let return_kind = guard_scalar_kind_for_ty(module, resolution, &return_ty)?;
    Some(return_kind)
}

/// The guard scalar class of `ty`, seeing through a transparent `type` alias:
/// `type Flag = Bool` is a bool guard, `type Count = Int` an integer one.
pub(crate) fn guard_scalar_kind_for_ty(
    module: &hir::Module,
    resolution: &ResolutionMap,
    ty: &Ty,
) -> Option<GuardScalarKind> {
    let expanded = transparent_backend_value_ty(module, resolution, ty);
    let ty = &expanded;
    if ty.is_bool() {
        Some(GuardScalarKind::Bool)
    } else if ty.compatible_with(&Ty::Builtin(BuiltinType::Int)) {
        Some(GuardScalarKind::Int)
    } else {
        None
    }
}

pub(crate) fn supported_bool_match_pattern(
    module: &hir::Module,
    resolution: &ResolutionMap,
    pattern: hir::PatternId,
) -> Option<SupportedBoolMatchPattern> {
    match pattern_kind(module, pattern) {
        PatternKind::Bool(true) => Some(SupportedBoolMatchPattern::True),
        PatternKind::Bool(false) => Some(SupportedBoolMatchPattern::False),
        PatternKind::Path(_) => pattern_literal_bool(module, resolution, pattern).map(|value| {
            if value {
                SupportedBoolMatchPattern::True
            } else {
                SupportedBoolMatchPattern::False
            }
        }),
        PatternKind::Binding(_) | PatternKind::Wildcard => {
            Some(SupportedBoolMatchPattern::CatchAll)
        }
        _ => None,
    }
}

pub(crate) fn supported_integer_match_pattern(
    module: &hir::Module,
    resolution: &ResolutionMap,
    pattern: hir::PatternId,
) -> Option<String> {
    match pattern_kind(module, pattern) {
        PatternKind::Integer(value) => Some(llvm_integer_literal(value)),
        PatternKind::Path(_) => {
            pattern_literal_int(module, resolution, pattern).map(|value| value.to_string())
        }
        _ => None,
    }
}

pub(crate) fn supported_string_match_pattern(
    module: &hir::Module,
    resolution: &ResolutionMap,
    pattern: hir::PatternId,
) -> Option<String> {
    match pattern_kind(module, pattern) {
        PatternKind::String(value) => Some(value.clone()),
        PatternKind::Path(_) => pattern_literal_string(module, resolution, pattern),
        _ => None,
    }
}

pub(crate) fn resolved_enum_variant_index_for_pattern(
    module: &hir::Module,
    resolution: &ResolutionMap,
    pattern: hir::PatternId,
) -> Option<usize> {
    let path = match pattern_kind(module, pattern) {
        PatternKind::Path(path)
        | PatternKind::TupleStruct { path, .. }
        | PatternKind::Struct { path, .. } => path,
        _ => return None,
    };
    let item_id = local_item_for_value_resolution(module, resolution.pattern_resolution(pattern)?)?;
    let ItemKind::Enum(enum_decl) = &module.item(item_id).kind else {
        return None;
    };
    let variant_name = path.segments.last()?;
    enum_decl
        .variants
        .iter()
        .position(|variant| variant.name == *variant_name)
}

pub(crate) fn enum_variant_index_for_pattern(
    module: &hir::Module,
    resolution: &ResolutionMap,
    scrutinee_ty: &Ty,
    pattern: hir::PatternId,
) -> Option<usize> {
    let Ty::Item { item_id, .. } = scrutinee_ty else {
        return None;
    };
    let resolved_item_id =
        local_item_for_value_resolution(module, resolution.pattern_resolution(pattern)?)?;
    (resolved_item_id == *item_id)
        .then(|| resolved_enum_variant_index_for_pattern(module, resolution, pattern))
        .flatten()
}

pub(crate) fn supported_cleanup_bool_match_pattern(
    module: &hir::Module,
    resolution: &ResolutionMap,
    pattern: hir::PatternId,
) -> Option<SupportedBoolMatchPattern> {
    match pattern_kind(module, pattern) {
        PatternKind::Bool(true) => Some(SupportedBoolMatchPattern::True),
        PatternKind::Bool(false) => Some(SupportedBoolMatchPattern::False),
        PatternKind::Path(_) => pattern_literal_bool(module, resolution, pattern).map(|value| {
            if value {
                SupportedBoolMatchPattern::True
            } else {
                SupportedBoolMatchPattern::False
            }
        }),
        PatternKind::Binding(_) => Some(SupportedBoolMatchPattern::CatchAll),
        PatternKind::Wildcard => Some(SupportedBoolMatchPattern::CatchAll),
        _ => None,
    }
}

pub(crate) fn supported_cleanup_integer_match_pattern(
    module: &hir::Module,
    resolution: &ResolutionMap,
    pattern: hir::PatternId,
) -> Option<SupportedIntegerMatchPattern> {
    match pattern_kind(module, pattern) {
        PatternKind::Integer(value) => Some(SupportedIntegerMatchPattern::Literal(
            llvm_integer_literal(value),
        )),
        PatternKind::Path(_) => pattern_literal_int(module, resolution, pattern)
            .map(|value| SupportedIntegerMatchPattern::Literal(value.to_string())),
        PatternKind::Binding(_) => Some(SupportedIntegerMatchPattern::CatchAll),
        PatternKind::Wildcard => Some(SupportedIntegerMatchPattern::CatchAll),
        _ => None,
    }
}

pub(crate) fn supported_cleanup_string_match_pattern(
    module: &hir::Module,
    resolution: &ResolutionMap,
    pattern: hir::PatternId,
) -> Option<SupportedStringMatchPattern> {
    match pattern_kind(module, pattern) {
        PatternKind::String(value) => Some(SupportedStringMatchPattern::Literal(value.clone())),
        PatternKind::Path(_) => pattern_literal_string(module, resolution, pattern)
            .map(SupportedStringMatchPattern::Literal),
        PatternKind::Binding(_) => Some(SupportedStringMatchPattern::CatchAll),
        PatternKind::Wildcard => Some(SupportedStringMatchPattern::CatchAll),
        _ => None,
    }
}

fn pattern_binds_local(
    module: &hir::Module,
    pattern: hir::PatternId,
    local_id: hir::LocalId,
) -> bool {
    match pattern_kind(module, pattern) {
        PatternKind::Binding(binding_local) => *binding_local == local_id,
        PatternKind::Tuple(items)
        | PatternKind::Array(items)
        | PatternKind::TupleStruct { items, .. } => items
            .iter()
            .any(|item| pattern_binds_local(module, *item, local_id)),
        PatternKind::Struct { fields, .. } => fields
            .iter()
            .any(|field| pattern_binds_local(module, field.pattern, local_id)),
        PatternKind::Path(_)
        | PatternKind::Integer(_)
        | PatternKind::String(_)
        | PatternKind::Bool(_)
        | PatternKind::NoneLiteral
        | PatternKind::Wildcard => false,
    }
}

pub(crate) fn mir_local_for_hir_local(
    body: &mir::MirBody,
    hir_local: hir::LocalId,
) -> Option<mir::LocalId> {
    body.local_ids()
        .filter(|candidate| {
            matches!(
                body.local(*candidate).origin,
                LocalOrigin::Binding(candidate_local) if candidate_local == hir_local
            )
        })
        .last()
}

fn mir_param_local(body: &mir::MirBody, index: usize) -> Option<mir::LocalId> {
    body.local_ids().find(|candidate| {
        matches!(body.local(*candidate).origin, LocalOrigin::Param { index: candidate_index } if candidate_index == index)
    })
}

fn mir_receiver_local(body: &mir::MirBody) -> Option<mir::LocalId> {
    body.local_ids()
        .find(|candidate| matches!(body.local(*candidate).origin, LocalOrigin::Receiver))
}

pub(crate) fn collect_immutable_place_aliases(
    module: &hir::Module,
    body: &mir::MirBody,
) -> HashMap<mir::LocalId, mir::Place> {
    let mut aliases = HashMap::new();

    for block in body.blocks() {
        for statement_id in &block.statements {
            let statement = body.statement(*statement_id);
            match &statement.kind {
                StatementKind::BindPattern {
                    pattern,
                    source: Operand::Place(source_place),
                    mutable,
                } => {
                    if *mutable {
                        continue;
                    }
                    let PatternKind::Binding(local) = pattern_kind(module, *pattern) else {
                        continue;
                    };
                    let Some(binding_local) = mir_local_for_hir_local(body, *local) else {
                        continue;
                    };
                    aliases.insert(binding_local, source_place.clone());
                }
                StatementKind::Assign {
                    place,
                    value: Rvalue::Use(Operand::Place(source_place)),
                } if place.projections.is_empty()
                    && matches!(body.local(place.base).origin, LocalOrigin::Temp { .. }) =>
                {
                    aliases.insert(place.base, source_place.clone());
                }
                _ => {}
            }
        }
    }

    aliases
}

fn canonicalize_immutable_place_alias(
    place: &mir::Place,
    immutable_place_aliases: &HashMap<mir::LocalId, mir::Place>,
) -> mir::Place {
    let mut canonical = place.clone();
    while let Some(source_place) = immutable_place_aliases.get(&canonical.base) {
        let mut projections = source_place.projections.clone();
        projections.extend(canonical.projections);
        canonical = mir::Place {
            base: source_place.base,
            projections,
        };
    }
    canonical
}

pub(crate) fn guard_expr_place_with_ty(
    module: &hir::Module,
    resolution: &ResolutionMap,
    body: &mir::MirBody,
    local_types: &HashMap<mir::LocalId, Ty>,
    arm_pattern: Option<hir::PatternId>,
    expr_id: hir::ExprId,
) -> Option<(Place, Ty)> {
    match &module.expr(expr_id).kind {
        hir::ExprKind::Name(_) => {
            let (local, ty) =
                guard_expr_place_root(module, resolution, body, local_types, arm_pattern, expr_id)?;
            Some((Place::local(local), ty))
        }
        hir::ExprKind::Member { object, field, .. } => {
            let (mut place, current_ty) = guard_expr_place_with_ty(
                module,
                resolution,
                body,
                local_types,
                arm_pattern,
                *object,
            )?;
            let output_ty = guard_field_projection_ty(module, resolution, &current_ty, field)?;
            place
                .projections
                .push(mir::ProjectionElem::Field(field.clone()));
            Some((place, output_ty))
        }
        hir::ExprKind::Bracket { target, items } => {
            let (mut place, mut current_ty) = guard_expr_place_with_ty(
                module,
                resolution,
                body,
                local_types,
                arm_pattern,
                *target,
            )?;
            for item in items {
                let (index_operand, index_ty) = guard_expr_index_operand_with_ty(
                    module,
                    resolution,
                    body,
                    local_types,
                    arm_pattern,
                    *item,
                )?;
                if !index_ty.compatible_with(&Ty::Builtin(BuiltinType::Int)) {
                    return None;
                }
                current_ty = guard_index_projection_ty(&current_ty, &index_operand)?;
                place
                    .projections
                    .push(mir::ProjectionElem::Index(Box::new(index_operand)));
            }
            Some((place, current_ty))
        }
        hir::ExprKind::Block(block_id) | hir::ExprKind::Unsafe(block_id) => {
            module.block(*block_id).tail.and_then(|tail| {
                guard_expr_place_with_ty(module, resolution, body, local_types, arm_pattern, tail)
            })
        }
        // `?` is not a projection: it copies the unwrapped payload into a local
        // the MIR allocated, so the operand's place is not the result's place.
        hir::ExprKind::Cast { expr: inner, .. } => {
            guard_expr_place_with_ty(module, resolution, body, local_types, arm_pattern, *inner)
        }
        _ => None,
    }
}

fn guard_expr_ty(
    module: &hir::Module,
    resolution: &ResolutionMap,
    typeck: &TypeckResult,
    signatures: &SignatureTable,
    body: &mir::MirBody,
    local_types: &HashMap<mir::LocalId, Ty>,
    arm_pattern: Option<hir::PatternId>,
    expr_id: hir::ExprId,
) -> Option<Ty> {
    match &module.expr(expr_id).kind {
        hir::ExprKind::Name(_) => {
            guard_expr_place_root(module, resolution, body, local_types, arm_pattern, expr_id)
                .map(|(_, ty)| ty)
                .or_else(|| guard_expr_item_root_ty(module, resolution, signatures, expr_id))
        }
        hir::ExprKind::Binary {
            left,
            op: BinaryOp::Assign,
            right,
        } => {
            let (_, target_ty) = guard_expr_place_with_ty(
                module,
                resolution,
                body,
                local_types,
                arm_pattern,
                *left,
            )?;
            let value_ty = guard_expr_ty(
                module,
                resolution,
                typeck,
                signatures,
                body,
                local_types,
                arm_pattern,
                *right,
            )?;
            target_ty.compatible_with(&value_ty).then_some(target_ty)
        }
        hir::ExprKind::Member { object, field, .. } => {
            let current_ty = guard_expr_ty(
                module,
                resolution,
                typeck,
                signatures,
                body,
                local_types,
                arm_pattern,
                *object,
            )?;
            guard_field_projection_ty(module, resolution, &current_ty, field)
        }
        hir::ExprKind::Bracket { target, items } => {
            let mut current_ty = guard_expr_ty(
                module,
                resolution,
                typeck,
                signatures,
                body,
                local_types,
                arm_pattern,
                *target,
            )?;
            for item in items {
                current_ty = guard_index_expr_projection_ty(
                    module,
                    resolution,
                    typeck,
                    signatures,
                    body,
                    local_types,
                    arm_pattern,
                    &current_ty,
                    *item,
                )?;
            }
            Some(current_ty)
        }
        hir::ExprKind::Block(block_id) | hir::ExprKind::Unsafe(block_id) => {
            module.block(*block_id).tail.and_then(|tail| {
                guard_expr_ty(
                    module,
                    resolution,
                    typeck,
                    signatures,
                    body,
                    local_types,
                    arm_pattern,
                    tail,
                )
            })
        }
        hir::ExprKind::Question(inner) | hir::ExprKind::Cast { expr: inner, .. } => guard_expr_ty(
            module,
            resolution,
            typeck,
            signatures,
            body,
            local_types,
            arm_pattern,
            *inner,
        ),
        hir::ExprKind::Unary {
            op: UnaryOp::Await, ..
        } => typeck.expr_ty(expr_id).cloned(),
        hir::ExprKind::Tuple(_) | hir::ExprKind::Array(_) | hir::ExprKind::StructLiteral { .. } => {
            typeck.expr_ty(expr_id).cloned()
        }
        hir::ExprKind::Call { callee, args } => supported_guard_call(
            module,
            resolution,
            typeck,
            signatures,
            body,
            local_types,
            arm_pattern?,
            *callee,
            args,
        )
        .map(|(_, return_ty)| return_ty),
        _ => None,
    }
}

fn guard_expr_item_root_ty(
    module: &hir::Module,
    resolution: &ResolutionMap,
    signatures: &SignatureTable,
    expr_id: hir::ExprId,
) -> Option<Ty> {
    match resolution.expr_resolution(expr_id)? {
        ValueResolution::Function(function) => {
            signatures.get(function).map(callable_ty_from_signature)
        }
        ValueResolution::Item(item_id) => match &module.item(*item_id).kind {
            ItemKind::Function(_) => signatures
                .get(&FunctionRef::Item(*item_id))
                .map(callable_ty_from_signature),
            _ => const_or_static_item_type(module, resolution, *item_id),
        },
        ValueResolution::Import(import_binding) => {
            let item_id = local_item_for_import_binding(module, import_binding)?;
            match &module.item(item_id).kind {
                ItemKind::Function(_) => signatures
                    .get(&FunctionRef::Item(item_id))
                    .map(callable_ty_from_signature),
                _ => const_or_static_item_type(module, resolution, item_id),
            }
        }
        ValueResolution::Local(_)
        | ValueResolution::Param(_)
        | ValueResolution::ArrayLengthGeneric(_)
        | ValueResolution::SelfValue => None,
    }
}

fn guard_expr_place_root(
    module: &hir::Module,
    resolution: &ResolutionMap,
    body: &mir::MirBody,
    local_types: &HashMap<mir::LocalId, Ty>,
    arm_pattern: Option<hir::PatternId>,
    expr_id: hir::ExprId,
) -> Option<(mir::LocalId, Ty)> {
    match resolution.expr_resolution(expr_id)? {
        ValueResolution::Local(local_id) => {
            if arm_pattern.is_some_and(|pattern| pattern_binds_local(module, pattern, *local_id)) {
                let local = mir_local_for_hir_local(body, *local_id)?;
                let ty = local_types.get(&local)?.clone();
                return Some((local, ty));
            }
            let local = mir_local_for_hir_local(body, *local_id)?;
            let ty = local_types.get(&local)?.clone();
            Some((local, ty))
        }
        ValueResolution::Param(binding) => {
            let local = mir_param_local(body, binding.index)?;
            let ty = local_types.get(&local)?.clone();
            Some((local, ty))
        }
        ValueResolution::SelfValue => {
            let local = mir_receiver_local(body)?;
            let ty = local_types.get(&local)?.clone();
            Some((local, ty))
        }
        ValueResolution::Item(_)
        | ValueResolution::Import(_)
        | ValueResolution::Function(_)
        | ValueResolution::ArrayLengthGeneric(_) => None,
    }
}

fn guard_index_expr_projection_ty(
    module: &hir::Module,
    resolution: &ResolutionMap,
    typeck: &TypeckResult,
    signatures: &SignatureTable,
    body: &mir::MirBody,
    local_types: &HashMap<mir::LocalId, Ty>,
    arm_pattern: Option<hir::PatternId>,
    current_ty: &Ty,
    expr_id: hir::ExprId,
) -> Option<Ty> {
    match current_ty {
        Ty::Array { element, .. } => {
            let arm_pattern = arm_pattern?;
            (supported_guard_scalar_expr(
                module,
                resolution,
                typeck,
                signatures,
                body,
                local_types,
                arm_pattern,
                expr_id,
            ) == Some(GuardScalarKind::Int))
            .then_some(element.as_ref().clone())
        }
        Ty::Tuple(items) => {
            let index = guard_literal_int(module, resolution, expr_id)?;
            if index < 0 {
                return None;
            }
            items.get(index as usize).cloned()
        }
        _ => None,
    }
}

fn guard_expr_index_operand_with_ty(
    module: &hir::Module,
    resolution: &ResolutionMap,
    body: &mir::MirBody,
    local_types: &HashMap<mir::LocalId, Ty>,
    arm_pattern: Option<hir::PatternId>,
    expr_id: hir::ExprId,
) -> Option<(Operand, Ty)> {
    if let Some(value) = guard_literal_int(module, resolution, expr_id) {
        if value < 0 {
            return None;
        }
        return Some((
            Operand::Constant(Constant::integer(value.to_string())),
            Ty::Builtin(BuiltinType::Int),
        ));
    }

    match &module.expr(expr_id).kind {
        hir::ExprKind::Integer(value) => Some((
            Operand::Constant(Constant::integer(value.clone())),
            Ty::Builtin(BuiltinType::Int),
        )),
        hir::ExprKind::Name(_) => match resolution.expr_resolution(expr_id) {
            Some(ValueResolution::Item(_)) | Some(ValueResolution::Import(_)) => {
                let value = guard_literal_int(module, resolution, expr_id)?;
                Some((
                    Operand::Constant(Constant::integer(value.to_string())),
                    Ty::Builtin(BuiltinType::Int),
                ))
            }
            Some(ValueResolution::Local(_))
            | Some(ValueResolution::Param(_))
            | Some(ValueResolution::ArrayLengthGeneric(_))
            | Some(ValueResolution::SelfValue)
            | Some(ValueResolution::Function(_))
            | None => guard_expr_place_with_ty(
                module,
                resolution,
                body,
                local_types,
                arm_pattern,
                expr_id,
            )
            .map(|(place, ty)| (Operand::Place(place), ty)),
        },
        hir::ExprKind::Member { .. }
        | hir::ExprKind::Bracket { .. }
        | hir::ExprKind::Block(_)
        | hir::ExprKind::Unsafe(_)
        | hir::ExprKind::Question(_)
        | hir::ExprKind::Cast { expr: _, .. } => {
            guard_expr_place_with_ty(module, resolution, body, local_types, arm_pattern, expr_id)
                .map(|(place, ty)| (Operand::Place(place), ty))
        }
        _ => None,
    }
}

fn guard_field_projection_ty(
    module: &hir::Module,
    resolution: &ResolutionMap,
    current_ty: &Ty,
    field: &str,
) -> Option<Ty> {
    let Ty::Item { item_id, args, .. } = current_ty else {
        return None;
    };
    if !args.is_empty() {
        return None;
    }
    let item = module.item(*item_id);
    let ItemKind::Struct(struct_decl) = &item.kind else {
        return None;
    };
    if !struct_decl.generics.is_empty() {
        return None;
    }
    struct_decl
        .fields
        .iter()
        .find(|candidate| candidate.name == field)
        .map(|field| lower_type(module, resolution, field.ty))
}

fn guard_index_projection_ty(current_ty: &Ty, index: &Operand) -> Option<Ty> {
    match current_ty {
        Ty::Array { element, .. } => Some(element.as_ref().clone()),
        Ty::Tuple(items) => {
            let Operand::Constant(Constant::Integer { value: raw, .. }) = index else {
                return None;
            };
            let index = ql_ast::parse_usize_literal(raw)?;
            items.get(index).cloned()
        }
        _ => None,
    }
}

fn guard_literal_bool_expr(
    module: &hir::Module,
    resolution: &ResolutionMap,
    expr_id: hir::ExprId,
    visited: &mut HashSet<ItemId>,
) -> Option<bool> {
    match &module.expr(expr_id).kind {
        hir::ExprKind::Bool(value) => Some(*value),
        hir::ExprKind::Unary {
            op: UnaryOp::Not,
            expr,
        } => guard_literal_bool_expr(module, resolution, *expr, visited).map(|value| !value),
        hir::ExprKind::Binary { left, op, right } => {
            if let (Some(left), Some(right)) = (
                guard_literal_bool_expr(module, resolution, *left, visited),
                guard_literal_bool_expr(module, resolution, *right, visited),
            ) {
                match op {
                    BinaryOp::OrOr => Some(left || right),
                    BinaryOp::AndAnd => Some(left && right),
                    BinaryOp::EqEq => Some(left == right),
                    BinaryOp::BangEq => Some(left != right),
                    _ => None,
                }
            } else {
                let left = guard_literal_int_expr(module, resolution, *left, visited)?;
                let right = guard_literal_int_expr(module, resolution, *right, visited)?;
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
        hir::ExprKind::Name(_)
        | hir::ExprKind::Member { .. }
        | hir::ExprKind::Bracket { .. }
        | hir::ExprKind::If { .. }
        | hir::ExprKind::Match { .. }
        | hir::ExprKind::Block(_)
        | hir::ExprKind::Unsafe(_)
        | hir::ExprKind::Question(_)
        | hir::ExprKind::Cast { expr: _, .. } => {
            let source = guard_literal_source_expr(module, resolution, expr_id, visited)?;
            if source == expr_id {
                None
            } else {
                guard_literal_bool_expr(module, resolution, source, visited)
            }
        }
        _ => None,
    }
}

pub(crate) fn guard_literal_int_expr(
    module: &hir::Module,
    resolution: &ResolutionMap,
    expr_id: hir::ExprId,
    visited: &mut HashSet<ItemId>,
) -> Option<i64> {
    match &module.expr(expr_id).kind {
        hir::ExprKind::Integer(value) => ql_ast::parse_i64_literal(value),
        hir::ExprKind::Unary {
            op: UnaryOp::Neg,
            expr,
        } => guard_literal_int_expr(module, resolution, *expr, visited)
            .and_then(|value| value.checked_neg()),
        hir::ExprKind::Binary { left, op, right } => {
            let left = guard_literal_int_expr(module, resolution, *left, visited)?;
            let right = guard_literal_int_expr(module, resolution, *right, visited)?;
            match op {
                BinaryOp::Add => left.checked_add(right),
                BinaryOp::Sub => left.checked_sub(right),
                BinaryOp::Mul => left.checked_mul(right),
                BinaryOp::Div => left.checked_div(right),
                BinaryOp::Rem => left.checked_rem(right),
                _ => None,
            }
        }
        hir::ExprKind::Name(_)
        | hir::ExprKind::Member { .. }
        | hir::ExprKind::Bracket { .. }
        | hir::ExprKind::If { .. }
        | hir::ExprKind::Match { .. }
        | hir::ExprKind::Block(_)
        | hir::ExprKind::Unsafe(_)
        | hir::ExprKind::Question(_)
        | hir::ExprKind::Cast { expr: _, .. } => {
            let source = guard_literal_source_expr(module, resolution, expr_id, visited)?;
            if source == expr_id {
                None
            } else {
                guard_literal_int_expr(module, resolution, source, visited)
            }
        }
        _ => None,
    }
}

fn guard_literal_string_expr(
    module: &hir::Module,
    resolution: &ResolutionMap,
    expr_id: hir::ExprId,
    visited: &mut HashSet<ItemId>,
) -> Option<String> {
    match &module.expr(expr_id).kind {
        hir::ExprKind::String { value, .. } => Some(value.clone()),
        hir::ExprKind::Name(_)
        | hir::ExprKind::Member { .. }
        | hir::ExprKind::Bracket { .. }
        | hir::ExprKind::If { .. }
        | hir::ExprKind::Match { .. }
        | hir::ExprKind::Block(_)
        | hir::ExprKind::Unsafe(_)
        | hir::ExprKind::Question(_)
        | hir::ExprKind::Cast { expr: _, .. } => {
            let source = guard_literal_source_expr(module, resolution, expr_id, visited)?;
            if source == expr_id {
                None
            } else {
                guard_literal_string_expr(module, resolution, source, visited)
            }
        }
        _ => None,
    }
}

pub(crate) fn guard_literal_source_expr(
    module: &hir::Module,
    resolution: &ResolutionMap,
    expr_id: hir::ExprId,
    visited: &mut HashSet<ItemId>,
) -> Option<hir::ExprId> {
    match &module.expr(expr_id).kind {
        hir::ExprKind::Bool(_)
        | hir::ExprKind::Integer(_)
        | hir::ExprKind::String { .. }
        | hir::ExprKind::Unary {
            op: UnaryOp::Not, ..
        }
        | hir::ExprKind::Unary {
            op: UnaryOp::Neg, ..
        }
        | hir::ExprKind::Binary {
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
        | hir::ExprKind::Binary {
            op: BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Rem,
            ..
        }
        | hir::ExprKind::Tuple(_)
        | hir::ExprKind::Array(_)
        | hir::ExprKind::StructLiteral { .. } => Some(expr_id),
        hir::ExprKind::Name(_) => resolution
            .expr_resolution(expr_id)
            .and_then(|resolution| local_item_for_value_resolution(module, resolution))
            .and_then(|item_id| guard_literal_source_item(module, resolution, item_id, visited)),
        hir::ExprKind::Member { object, field, .. } => {
            let object = guard_literal_source_expr(module, resolution, *object, visited)?;
            let hir::ExprKind::StructLiteral { fields, .. } = &module.expr(object).kind else {
                return None;
            };
            let value = fields
                .iter()
                .find(|candidate| candidate.name == *field)?
                .value;
            guard_literal_source_expr(module, resolution, value, visited).or(Some(value))
        }
        hir::ExprKind::Bracket { target, items } if items.len() == 1 => {
            let index = guard_literal_int_expr(module, resolution, items[0], visited)?;
            if index < 0 {
                return None;
            }
            let index = index as usize;
            let target = guard_literal_source_expr(module, resolution, *target, visited)?;
            let value = match &module.expr(target).kind {
                hir::ExprKind::Tuple(items) | hir::ExprKind::Array(items) => {
                    items.get(index).copied()
                }
                _ => None,
            }?;
            guard_literal_source_expr(module, resolution, value, visited).or(Some(value))
        }
        hir::ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => guard_literal_if_source_expr(
            module,
            resolution,
            *condition,
            *then_branch,
            *else_branch,
            visited,
        ),
        hir::ExprKind::Match { value, arms } => {
            guard_literal_match_source_expr(module, resolution, *value, arms, visited)
        }
        hir::ExprKind::Block(block_id) | hir::ExprKind::Unsafe(block_id) => module
            .block(*block_id)
            .tail
            .and_then(|tail| guard_literal_source_expr(module, resolution, tail, visited)),
        hir::ExprKind::Question(inner) | hir::ExprKind::Cast { expr: inner, .. } => {
            guard_literal_source_expr(module, resolution, *inner, visited)
        }
        _ => None,
    }
}

fn guard_literal_if_source_expr(
    module: &hir::Module,
    resolution: &ResolutionMap,
    condition: hir::ExprId,
    then_branch: hir::BlockId,
    else_branch: Option<hir::ExprId>,
    visited: &mut HashSet<ItemId>,
) -> Option<hir::ExprId> {
    if guard_literal_bool_expr(module, resolution, condition, visited)? {
        let tail = module.block(then_branch).tail?;
        guard_literal_source_expr(module, resolution, tail, visited).or(Some(tail))
    } else {
        let other = else_branch?;
        guard_literal_source_expr(module, resolution, other, visited).or(Some(other))
    }
}

fn guard_literal_match_source_expr(
    module: &hir::Module,
    resolution: &ResolutionMap,
    value: hir::ExprId,
    arms: &[hir::MatchArm],
    visited: &mut HashSet<ItemId>,
) -> Option<hir::ExprId> {
    if let Some(scrutinee) = guard_literal_bool_expr(module, resolution, value, visited) {
        for arm in arms {
            let matches = match pattern_kind(module, arm.pattern) {
                PatternKind::Bool(pattern) => *pattern == scrutinee,
                PatternKind::Path(_) => {
                    pattern_literal_bool(module, resolution, arm.pattern)? == scrutinee
                }
                PatternKind::Binding(_) | PatternKind::Wildcard => true,
                _ => return None,
            };
            if !matches {
                continue;
            }
            let guard = arm
                .guard
                .map(|guard| guard_literal_bool_expr(module, resolution, guard, visited))
                .unwrap_or(Some(true))?;
            if guard {
                return guard_literal_source_expr(module, resolution, arm.body, visited)
                    .or(Some(arm.body));
            }
        }
        return None;
    }

    if let Some(scrutinee) = guard_literal_int_expr(module, resolution, value, visited) {
        for arm in arms {
            let matches = match pattern_kind(module, arm.pattern) {
                PatternKind::Integer(pattern) => ql_ast::parse_i64_literal(pattern)? == scrutinee,
                PatternKind::Path(_) => {
                    pattern_literal_int(module, resolution, arm.pattern)? == scrutinee
                }
                PatternKind::Binding(_) | PatternKind::Wildcard => true,
                _ => return None,
            };
            if !matches {
                continue;
            }
            let guard = arm
                .guard
                .map(|guard| guard_literal_bool_expr(module, resolution, guard, visited))
                .unwrap_or(Some(true))?;
            if guard {
                return guard_literal_source_expr(module, resolution, arm.body, visited)
                    .or(Some(arm.body));
            }
        }
        return None;
    }

    if let Some(scrutinee) = guard_literal_string_expr(module, resolution, value, visited) {
        for arm in arms {
            let matches = match pattern_kind(module, arm.pattern) {
                PatternKind::String(pattern) => pattern == &scrutinee,
                PatternKind::Path(_) => pattern_literal_string(module, resolution, arm.pattern)
                    .as_ref()
                    .is_some_and(|value| value == &scrutinee),
                PatternKind::Binding(_) | PatternKind::Wildcard => true,
                _ => return None,
            };
            if !matches {
                continue;
            }
            let guard = arm
                .guard
                .map(|guard| guard_literal_bool_expr(module, resolution, guard, visited))
                .unwrap_or(Some(true))?;
            if guard {
                return guard_literal_source_expr(module, resolution, arm.body, visited)
                    .or(Some(arm.body));
            }
        }
        return None;
    }

    for arm in arms {
        match pattern_kind(module, arm.pattern) {
            PatternKind::Binding(_) | PatternKind::Wildcard => {
                let guard = arm
                    .guard
                    .map(|guard| guard_literal_bool_expr(module, resolution, guard, visited))
                    .unwrap_or(Some(true))?;
                if guard {
                    return guard_literal_source_expr(module, resolution, arm.body, visited)
                        .or(Some(arm.body));
                }
            }
            _ => return None,
        }
    }

    None
}

fn guard_literal_source_item(
    module: &hir::Module,
    resolution: &ResolutionMap,
    item_id: ItemId,
    visited: &mut HashSet<ItemId>,
) -> Option<hir::ExprId> {
    if !visited.insert(item_id) {
        return None;
    }

    let result = match &module.item(item_id).kind {
        ItemKind::Const(global) | ItemKind::Static(global) => {
            guard_literal_source_expr(module, resolution, global.value, visited)
        }
        _ => None,
    };

    visited.remove(&item_id);
    result
}

pub(crate) fn runtime_task_backed_item_value(
    module: &hir::Module,
    resolution: &ResolutionMap,
    item_id: ItemId,
) -> Option<(hir::ExprId, Ty)> {
    let ty = const_or_static_item_type(module, resolution, item_id)?;
    if !ty_contains_task_handles_in_runtime_item(module, resolution, &ty) {
        return None;
    }
    let value = match &module.item(item_id).kind {
        ItemKind::Const(global) | ItemKind::Static(global) => global.value,
        _ => return None,
    };
    Some((value, ty))
}

pub(crate) fn runtime_task_iterable_item_value(
    module: &hir::Module,
    resolution: &ResolutionMap,
    item_id: ItemId,
) -> Option<(hir::ExprId, Ty)> {
    let (value, ty) = runtime_task_backed_item_value(module, resolution, item_id)?;
    cleanup_for_iterable_shape(&ty)?;
    Some((value, ty))
}

pub(crate) fn task_backed_item_root_expr(
    module: &hir::Module,
    resolution_map: &ResolutionMap,
    expr_id: hir::ExprId,
) -> Option<ItemId> {
    let hir::ExprKind::Name(_) = &module.expr(expr_id).kind else {
        return None;
    };
    let resolution = resolution_map.expr_resolution(expr_id)?;
    let item_id = local_item_for_value_resolution(module, resolution)?;
    runtime_task_backed_item_value(module, resolution_map, item_id).map(|_| item_id)
}

pub(crate) fn task_iterable_item_root_expr(
    module: &hir::Module,
    resolution_map: &ResolutionMap,
    expr_id: hir::ExprId,
) -> Option<ItemId> {
    let item_id = task_backed_item_root_expr(module, resolution_map, expr_id)?;
    runtime_task_iterable_item_value(module, resolution_map, item_id).map(|_| item_id)
}

fn ty_contains_task_handles_in_runtime_item(
    module: &hir::Module,
    resolution: &ResolutionMap,
    ty: &Ty,
) -> bool {
    ty_contains_task_handles_in_runtime_item_inner(module, resolution, ty, &mut HashSet::new())
}

/// `visited` holds the struct items on the path being walked: a field may mention
/// its own struct through a raw pointer, and unfolding that again would never end.
fn ty_contains_task_handles_in_runtime_item_inner(
    module: &hir::Module,
    resolution: &ResolutionMap,
    ty: &Ty,
    visited: &mut HashSet<ItemId>,
) -> bool {
    match ty {
        Ty::TaskHandle(_) => true,
        Ty::Array { element, .. } | Ty::Pointer { inner: element, .. } => {
            ty_contains_task_handles_in_runtime_item_inner(module, resolution, element, visited)
        }
        Ty::Tuple(items) => items.iter().any(|item| {
            ty_contains_task_handles_in_runtime_item_inner(module, resolution, item, visited)
        }),
        Ty::Item { item_id, args, .. } => {
            if !args.is_empty() || !visited.insert(*item_id) {
                return false;
            }
            let item = module.item(*item_id);
            let ItemKind::Struct(struct_decl) = &item.kind else {
                visited.remove(item_id);
                return false;
            };
            let contains = struct_decl.generics.is_empty()
                && struct_decl.fields.iter().any(|field| {
                    let field_ty = lower_type(module, resolution, field.ty);
                    ty_contains_task_handles_in_runtime_item_inner(
                        module, resolution, &field_ty, visited,
                    )
                });
            visited.remove(item_id);
            contains
        }
        _ => false,
    }
}

pub(crate) fn local_item_for_value_resolution(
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

pub(crate) fn local_item_for_import_path(
    module: &hir::Module,
    path: &ql_ast::Path,
) -> Option<ItemId> {
    let Some(name) = path.segments.last() else {
        return None;
    };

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

pub(crate) fn local_item_for_import_binding(
    module: &hir::Module,
    import_binding: &ImportBinding,
) -> Option<ItemId> {
    let Some(name) = import_binding.path.segments.last() else {
        return None;
    };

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

pub(crate) fn const_or_static_callable_function_ref(
    module: &hir::Module,
    resolution: &ResolutionMap,
    item_id: ItemId,
    visited: &mut HashSet<ItemId>,
) -> Option<FunctionRef> {
    if !visited.insert(item_id) {
        return None;
    }

    let result = match &module.item(item_id).kind {
        ItemKind::Const(global) | ItemKind::Static(global) => {
            const_expr_sync_function_ref(module, resolution, global.value, visited)
        }
        _ => None,
    };

    visited.remove(&item_id);
    result
}

pub(crate) fn const_or_static_callable_closure_target(
    module: &hir::Module,
    resolution: &ResolutionMap,
    item_id: ItemId,
    visited: &mut HashSet<ItemId>,
) -> Option<(ItemId, hir::ExprId)> {
    if !visited.insert(item_id) {
        return None;
    }

    let result = match &module.item(item_id).kind {
        ItemKind::Const(global) | ItemKind::Static(global) => {
            const_expr_sync_closure_target(module, resolution, item_id, global.value, visited)
        }
        _ => None,
    };

    visited.remove(&item_id);
    result
}

pub(crate) fn const_expr_sync_function_ref(
    module: &hir::Module,
    resolution: &ResolutionMap,
    expr_id: hir::ExprId,
    visited: &mut HashSet<ItemId>,
) -> Option<FunctionRef> {
    match &module.expr(expr_id).kind {
        hir::ExprKind::Name(_) => match resolution.expr_resolution(expr_id)? {
            ValueResolution::Function(function_ref) => Some(*function_ref),
            ValueResolution::Local(_) | ValueResolution::Param(_) | ValueResolution::SelfValue => {
                None
            }
            value_resolution => {
                let item_id = local_item_for_value_resolution(module, value_resolution)?;
                match &module.item(item_id).kind {
                    ItemKind::Function(_) => Some(FunctionRef::Item(item_id)),
                    ItemKind::Const(_) | ItemKind::Static(_) => {
                        const_or_static_callable_function_ref(module, resolution, item_id, visited)
                    }
                    _ => None,
                }
            }
        },
        hir::ExprKind::Block(block) | hir::ExprKind::Unsafe(block) => {
            let tail = module.block(*block).tail?;
            const_expr_sync_function_ref(module, resolution, tail, visited)
        }
        hir::ExprKind::Question(inner) | hir::ExprKind::Cast { expr: inner, .. } => {
            const_expr_sync_function_ref(module, resolution, *inner, visited)
        }
        _ => None,
    }
}

fn const_expr_sync_closure_target(
    module: &hir::Module,
    resolution: &ResolutionMap,
    owner_item_id: ItemId,
    expr_id: hir::ExprId,
    visited: &mut HashSet<ItemId>,
) -> Option<(ItemId, hir::ExprId)> {
    match &module.expr(expr_id).kind {
        hir::ExprKind::Closure { .. } => Some((owner_item_id, expr_id)),
        hir::ExprKind::Name(_) => match resolution.expr_resolution(expr_id)? {
            ValueResolution::Function(_)
            | ValueResolution::Local(_)
            | ValueResolution::Param(_)
            | ValueResolution::SelfValue => None,
            value_resolution => {
                let item_id = local_item_for_value_resolution(module, value_resolution)?;
                match &module.item(item_id).kind {
                    ItemKind::Const(_) | ItemKind::Static(_) => {
                        const_or_static_callable_closure_target(
                            module, resolution, item_id, visited,
                        )
                    }
                    _ => None,
                }
            }
        },
        hir::ExprKind::Block(block) | hir::ExprKind::Unsafe(block) => {
            let tail = module.block(*block).tail?;
            const_expr_sync_closure_target(module, resolution, owner_item_id, tail, visited)
        }
        hir::ExprKind::Question(inner) | hir::ExprKind::Cast { expr: inner, .. } => {
            const_expr_sync_closure_target(module, resolution, owner_item_id, *inner, visited)
        }
        _ => None,
    }
}

fn cleanup_binding_value_for_local(
    cleanup_aliases: &[CleanupCapturingClosureBinding],
    local: hir::LocalId,
) -> Option<CleanupCapturingClosureBindingValue> {
    cleanup_aliases
        .iter()
        .rev()
        .find(|binding| binding.local == local)
        .map(|binding| binding.value.clone())
}

pub(crate) fn cleanup_bound_capturing_closure_value_for_expr(
    module: &hir::Module,
    resolution: &ResolutionMap,
    cleanup_aliases: &[CleanupCapturingClosureBinding],
    expr_id: hir::ExprId,
) -> Option<CleanupCapturingClosureBindingValue> {
    match &module.expr(expr_id).kind {
        hir::ExprKind::Name(_) => {
            let ValueResolution::Local(local_id) = resolution.expr_resolution(expr_id)? else {
                return None;
            };
            cleanup_binding_value_for_local(cleanup_aliases, *local_id)
        }
        hir::ExprKind::Question(inner) | hir::ExprKind::Cast { expr: inner, .. } => {
            cleanup_bound_capturing_closure_value_for_expr(
                module,
                resolution,
                cleanup_aliases,
                *inner,
            )
        }
        hir::ExprKind::Block(block_id) | hir::ExprKind::Unsafe(block_id) => {
            let block = module.block(*block_id);
            if !block.statements.is_empty() {
                return None;
            }
            cleanup_bound_capturing_closure_value_for_expr(
                module,
                resolution,
                cleanup_aliases,
                block.tail?,
            )
        }
        _ => None,
    }
}

pub(crate) fn direct_local_capturing_closure_for_expr(
    module: &hir::Module,
    resolution: &ResolutionMap,
    body: &mir::MirBody,
    supported: &HashMap<mir::LocalId, mir::ClosureId>,
    cleanup_aliases: &[CleanupCapturingClosureBinding],
    expr_id: hir::ExprId,
) -> Option<mir::ClosureId> {
    match &module.expr(expr_id).kind {
        hir::ExprKind::Name(_) => {
            let ValueResolution::Local(local_id) = resolution.expr_resolution(expr_id)? else {
                return None;
            };
            if let Some(closure_id) = cleanup_binding_value_for_local(cleanup_aliases, *local_id)
                .and_then(|value| value.direct_closure_id())
            {
                return Some(closure_id);
            }
            let local = mir_local_for_hir_local(body, *local_id)?;
            supported.get(&local).copied()
        }
        hir::ExprKind::Question(inner) | hir::ExprKind::Cast { expr: inner, .. } => {
            direct_local_capturing_closure_for_expr(
                module,
                resolution,
                body,
                supported,
                cleanup_aliases,
                *inner,
            )
        }
        hir::ExprKind::Block(block_id) | hir::ExprKind::Unsafe(block_id) => {
            let block = module.block(*block_id);
            if !block.statements.is_empty() {
                return None;
            }
            direct_local_capturing_closure_for_expr(
                module,
                resolution,
                body,
                supported,
                cleanup_aliases,
                block.tail?,
            )
        }
        hir::ExprKind::If {
            then_branch,
            else_branch: Some(other),
            ..
        } => {
            let block = module.block(*then_branch);
            if !block.statements.is_empty() {
                return None;
            }
            let then_closure = direct_local_capturing_closure_for_expr(
                module,
                resolution,
                body,
                supported,
                cleanup_aliases,
                block.tail?,
            )?;
            let other_closure = direct_local_capturing_closure_for_expr(
                module,
                resolution,
                body,
                supported,
                cleanup_aliases,
                *other,
            )?;
            (then_closure == other_closure).then_some(then_closure)
        }
        hir::ExprKind::Match { arms, .. } => {
            let mut closure_id = None;
            for arm in arms {
                let current = direct_local_capturing_closure_for_expr(
                    module,
                    resolution,
                    body,
                    supported,
                    cleanup_aliases,
                    arm.body,
                )?;
                match closure_id {
                    Some(existing) if existing != current => return None,
                    Some(_) => {}
                    None => closure_id = Some(current),
                }
            }
            closure_id
        }
        _ => None,
    }
}

fn supported_direct_local_capturing_closure_locals_for_guard(
    module: &hir::Module,
    typeck: &TypeckResult,
    body: &mir::MirBody,
    local_types: &HashMap<mir::LocalId, Ty>,
) -> HashMap<mir::LocalId, mir::ClosureId> {
    let mut staged = HashMap::new();
    let mut supported = HashMap::new();
    let mut closure_spans = HashMap::new();

    for statement in body.statements() {
        let StatementKind::Assign { place, value } = &statement.kind else {
            continue;
        };
        if !place.projections.is_empty() {
            continue;
        }
        let Rvalue::Closure { closure } = value else {
            continue;
        };
        let closure_decl = body.closure(*closure);
        if closure_decl.capture_bindings.is_empty() {
            continue;
        }

        let closure_supported = closure_decl.captures.iter().all(|capture| {
            local_types
                .get(&capture.local)
                .is_some_and(|ty| is_supported_closure_capture_ty(typeck, ty))
        });
        if !closure_supported || staged.contains_key(&place.base) {
            continue;
        }
        staged.insert(place.base, *closure);
        closure_spans.insert(place.base, closure_decl.span);
        // Mirror the emitter's whitelist: the literal itself is callable
        // directly at its defining site.
        supported.insert(place.base, *closure);
    }

    for statement in body.statements() {
        match &statement.kind {
            StatementKind::Assign { place, value } => {
                if !place.projections.is_empty()
                    || !matches!(body.local(place.base).origin, LocalOrigin::Temp { .. })
                {
                    continue;
                }
                let Some((closure_id, closure_span)) =
                    direct_local_capturing_closure_assignment_source(
                        value,
                        &staged,
                        &supported,
                        &closure_spans,
                    )
                else {
                    continue;
                };
                match supported.get(&place.base).copied() {
                    Some(current) if current != closure_id => {}
                    Some(_) => {}
                    None => {
                        supported.insert(place.base, closure_id);
                        closure_spans.insert(place.base, closure_span);
                    }
                }
            }
            StatementKind::BindPattern {
                pattern, source, ..
            } => {
                let Operand::Place(place) = source else {
                    continue;
                };
                if !place.projections.is_empty() {
                    continue;
                }
                let Some(closure_id) = staged
                    .get(&place.base)
                    .copied()
                    .or_else(|| supported.get(&place.base).copied())
                else {
                    continue;
                };
                let Some(closure_span) = closure_spans.get(&place.base).copied() else {
                    continue;
                };
                let PatternKind::Binding(local) = pattern_kind(module, *pattern) else {
                    continue;
                };
                let Some(binding_local) = mir_local_for_hir_local(body, *local) else {
                    continue;
                };
                supported.entry(binding_local).or_insert(closure_id);
                closure_spans.entry(binding_local).or_insert(closure_span);
            }
            StatementKind::Eval { .. }
            | StatementKind::RegisterCleanup { .. }
            | StatementKind::RunCleanup { .. }
            | StatementKind::StorageLive { .. }
            | StatementKind::StorageDead { .. }
            | StatementKind::TaskSpawnScope { .. }
            | StatementKind::TaskJoin { .. }
            | StatementKind::TaskCancel { .. }
            | StatementKind::TaskTryJoin { .. }
            | StatementKind::TaskDetach { .. }
            | StatementKind::TaskCheckCancelled { .. }
            | StatementKind::ScopeEnter { .. }
            | StatementKind::ScopeExit { .. } => {}
        }
    }

    supported
}

pub(crate) fn supported_direct_local_capturing_closure_callee_closure(
    module: &hir::Module,
    resolution: &ResolutionMap,
    body: &mir::MirBody,
    supported: &HashMap<mir::LocalId, mir::ClosureId>,
    cleanup_aliases: &[CleanupCapturingClosureBinding],
    expr_id: hir::ExprId,
) -> Option<mir::ClosureId> {
    if let Some(expr) = cleanup_direct_capturing_closure_callee_expr(
        module,
        resolution,
        body,
        supported,
        cleanup_aliases,
        expr_id,
    ) {
        return Some(expr.closure_id());
    }

    if let Some(closure_id) = direct_local_capturing_closure_for_expr(
        module,
        resolution,
        body,
        supported,
        cleanup_aliases,
        expr_id,
    ) {
        return Some(closure_id);
    }

    match &module.expr(expr_id).kind {
        hir::ExprKind::Question(inner) | hir::ExprKind::Cast { expr: inner, .. } => {
            supported_direct_local_capturing_closure_callee_closure(
                module,
                resolution,
                body,
                supported,
                cleanup_aliases,
                *inner,
            )
        }
        hir::ExprKind::Block(block_id) | hir::ExprKind::Unsafe(block_id) => {
            supported_direct_local_capturing_closure_callee_block_closure(
                module,
                resolution,
                body,
                supported,
                cleanup_aliases,
                *block_id,
            )
        }
        hir::ExprKind::If {
            then_branch,
            else_branch: Some(other),
            ..
        } => {
            let then_closure = supported_direct_local_capturing_closure_callee_block_closure(
                module,
                resolution,
                body,
                supported,
                cleanup_aliases,
                *then_branch,
            )?;
            let other_closure = supported_direct_local_capturing_closure_callee_closure(
                module,
                resolution,
                body,
                supported,
                cleanup_aliases,
                *other,
            )?;
            (then_closure == other_closure).then_some(then_closure)
        }
        hir::ExprKind::Match { arms, .. } => {
            let mut closure_id = None;
            for arm in arms {
                let current = supported_direct_local_capturing_closure_callee_closure(
                    module,
                    resolution,
                    body,
                    supported,
                    cleanup_aliases,
                    arm.body,
                )?;
                match closure_id {
                    Some(existing) if existing != current => return None,
                    Some(_) => {}
                    None => closure_id = Some(current),
                }
            }
            closure_id
        }
        _ => None,
    }
}

fn supported_direct_local_capturing_closure_callee_block_closure(
    module: &hir::Module,
    resolution: &ResolutionMap,
    body: &mir::MirBody,
    supported: &HashMap<mir::LocalId, mir::ClosureId>,
    cleanup_aliases: &[CleanupCapturingClosureBinding],
    block_id: hir::BlockId,
) -> Option<mir::ClosureId> {
    let block = module.block(block_id);
    let mut scoped_aliases = cleanup_aliases.to_vec();
    let mut block_locals = HashSet::new();
    for statement_id in &block.statements {
        match &module.stmt(*statement_id).kind {
            hir::StmtKind::Let { pattern, value, .. } => {
                let PatternKind::Binding(local) = pattern_kind(module, *pattern) else {
                    return None;
                };
                if let Some(binding_value) = cleanup_bound_capturing_closure_value_for_expr(
                    module,
                    resolution,
                    &scoped_aliases,
                    *value,
                ) {
                    if binding_value.direct_closure_id().is_none() {
                        return None;
                    }
                    block_locals.insert(*local);
                    scoped_aliases.push(CleanupCapturingClosureBinding {
                        local: *local,
                        value: binding_value,
                    });
                    continue;
                }
                let mut assignment_binding = None;
                let closure_id = if let Some(expr) = cleanup_direct_capturing_closure_callee_expr(
                    module,
                    resolution,
                    body,
                    supported,
                    &scoped_aliases,
                    *value,
                ) {
                    if let CleanupDirectCapturingClosureExpr::Assignment(binding) = expr {
                        assignment_binding = Some(binding);
                    }
                    expr.closure_id()
                } else if let Some(closure_id) =
                    supported_direct_local_capturing_closure_callee_closure(
                        module,
                        resolution,
                        body,
                        supported,
                        &scoped_aliases,
                        *value,
                    )
                {
                    closure_id
                } else if let Some(closure_id) = direct_local_capturing_closure_for_expr(
                    module,
                    resolution,
                    body,
                    supported,
                    &scoped_aliases,
                    *value,
                ) {
                    closure_id
                } else {
                    return None;
                };
                if let Some(binding) = assignment_binding {
                    if !block_locals.contains(&binding.local) {
                        return None;
                    }
                    scoped_aliases.push(CleanupCapturingClosureBinding {
                        local: binding.local,
                        value: CleanupCapturingClosureBindingValue::Direct(binding.closure_id),
                    });
                }
                block_locals.insert(*local);
                scoped_aliases.push(CleanupCapturingClosureBinding {
                    local: *local,
                    value: CleanupCapturingClosureBindingValue::Direct(closure_id),
                });
            }
            hir::StmtKind::Expr { expr, .. } => {
                let hir::ExprKind::Binary {
                    left,
                    op: BinaryOp::Assign,
                    right,
                } = &module.expr(*expr).kind
                else {
                    return None;
                };
                let binding = cleanup_capturing_closure_assignment(
                    module,
                    resolution,
                    body,
                    supported,
                    &scoped_aliases,
                    *left,
                    *right,
                )?;
                if !block_locals.contains(&binding.local) {
                    return None;
                }
                scoped_aliases.push(CleanupCapturingClosureBinding {
                    local: binding.local,
                    value: CleanupCapturingClosureBindingValue::Direct(binding.closure_id),
                });
            }
            _ => return None,
        }
    }

    supported_direct_local_capturing_closure_callee_closure(
        module,
        resolution,
        body,
        supported,
        &scoped_aliases,
        block.tail?,
    )
}

pub(crate) fn direct_local_capturing_closure_assignment_source(
    value: &Rvalue,
    staged: &HashMap<mir::LocalId, mir::ClosureId>,
    supported: &HashMap<mir::LocalId, mir::ClosureId>,
    closure_spans: &HashMap<mir::LocalId, Span>,
) -> Option<(mir::ClosureId, Span)> {
    let Rvalue::Use(Operand::Place(source)) = value else {
        return None;
    };
    if !source.projections.is_empty() {
        return None;
    }
    let closure_id = staged
        .get(&source.base)
        .copied()
        .or_else(|| supported.get(&source.base).copied())?;
    let closure_span = *closure_spans
        .get(&source.base)
        .expect("capturing closure local should preserve its source span");
    Some((closure_id, closure_span))
}

pub(crate) fn control_flow_capturing_closure_block_assignment(
    body: &mir::MirBody,
    block_id: mir::BasicBlockId,
    staged: &HashMap<mir::LocalId, mir::ClosureId>,
    supported: &HashMap<mir::LocalId, mir::ClosureId>,
    closure_spans: &HashMap<mir::LocalId, Span>,
) -> Option<(mir::BasicBlockId, mir::LocalId, mir::ClosureId)> {
    let block = body.block(block_id);
    let TerminatorKind::Goto { target } = &block.terminator.kind else {
        return None;
    };

    let mut assignment = None;
    for statement_id in &block.statements {
        let statement = body.statement(*statement_id);
        match &statement.kind {
            StatementKind::Assign { place, value } => {
                if !place.projections.is_empty() {
                    return None;
                }
                let (closure_id, _) = direct_local_capturing_closure_assignment_source(
                    value,
                    staged,
                    supported,
                    closure_spans,
                )?;
                assignment = Some((place.base, closure_id));
            }
            StatementKind::BindPattern { .. }
            | StatementKind::StorageLive { .. }
            | StatementKind::StorageDead { .. } => {}
            StatementKind::Eval { .. }
            | StatementKind::RegisterCleanup { .. }
            | StatementKind::RunCleanup { .. }
            | StatementKind::TaskSpawnScope { .. }
            | StatementKind::TaskJoin { .. }
            | StatementKind::TaskCancel { .. }
            | StatementKind::TaskTryJoin { .. }
            | StatementKind::TaskDetach { .. }
            | StatementKind::TaskCheckCancelled { .. }
            | StatementKind::ScopeEnter { .. }
            | StatementKind::ScopeExit { .. } => return None,
        }
    }

    let (local, closure_id) = assignment?;
    Some((*target, local, closure_id))
}

pub(crate) fn ordinary_control_flow_capturing_closure_predecessors(
    body: &mir::MirBody,
) -> HashMap<mir::BasicBlockId, Vec<mir::BasicBlockId>> {
    let mut predecessors = body
        .block_ids()
        .map(|block_id| (block_id, Vec::new()))
        .collect::<HashMap<_, _>>();

    for block_id in body.block_ids() {
        for successor in ordinary_control_flow_capturing_closure_successors(body, block_id) {
            predecessors.entry(successor).or_default().push(block_id);
        }
    }

    predecessors
}

fn ordinary_control_flow_capturing_closure_successors(
    body: &mir::MirBody,
    block_id: mir::BasicBlockId,
) -> Vec<mir::BasicBlockId> {
    match &body.block(block_id).terminator.kind {
        TerminatorKind::Goto { target } => vec![*target],
        TerminatorKind::Branch {
            then_target,
            else_target,
            ..
        } => vec![*then_target, *else_target],
        TerminatorKind::Match {
            arms, else_target, ..
        } => {
            let mut successors = arms.iter().map(|arm| arm.target).collect::<Vec<_>>();
            successors.push(*else_target);
            successors
        }
        TerminatorKind::ForLoop {
            body_target,
            exit_target,
            ..
        } => vec![*body_target, *exit_target],
        TerminatorKind::Question {
            success_target,
            error_target,
            ..
        } => vec![*success_target, *error_target],
        TerminatorKind::Return | TerminatorKind::Terminate => Vec::new(),
    }
}

pub(crate) fn ordinary_control_flow_capturing_closure_block_reassigns_local(
    emitter: &ModuleEmitter<'_>,
    body: &mir::MirBody,
    block_id: mir::BasicBlockId,
    local: mir::LocalId,
) -> bool {
    body.block(block_id).statements.iter().any(|statement_id| {
        let statement = body.statement(*statement_id);
        match &statement.kind {
            StatementKind::Assign { place, .. } => {
                place.projections.is_empty() && place.base == local
            }
            StatementKind::BindPattern { pattern, .. } => emitter
                .binding_local_for_pattern(body, *pattern)
                .is_some_and(|binding_local| binding_local == local),
            StatementKind::TaskTryJoin { ready, result, .. } => {
                (ready.projections.is_empty() && ready.base == local)
                    || result
                        .as_ref()
                        .is_some_and(|place| place.projections.is_empty() && place.base == local)
            }
            StatementKind::TaskJoin { result, .. } => result
                .as_ref()
                .is_some_and(|place| place.projections.is_empty() && place.base == local),
            StatementKind::TaskCheckCancelled { result, .. } => {
                result.projections.is_empty() && result.base == local
            }
            StatementKind::Eval { .. }
            | StatementKind::RegisterCleanup { .. }
            | StatementKind::RunCleanup { .. }
            | StatementKind::StorageLive { .. }
            | StatementKind::StorageDead { .. }
            | StatementKind::TaskSpawnScope { .. }
            | StatementKind::TaskCancel { .. }
            | StatementKind::TaskDetach { .. }
            | StatementKind::ScopeEnter { .. }
            | StatementKind::ScopeExit { .. } => false,
        }
    })
}

pub(crate) fn cleanup_capturing_closure_assignment(
    module: &hir::Module,
    resolution: &ResolutionMap,
    body: &mir::MirBody,
    supported: &HashMap<mir::LocalId, mir::ClosureId>,
    cleanup_aliases: &[CleanupCapturingClosureBinding],
    target_expr: hir::ExprId,
    value_expr: hir::ExprId,
) -> Option<CleanupCapturingClosureAssignment> {
    let hir::ExprKind::Name(_) = &module.expr(target_expr).kind else {
        return None;
    };
    let ValueResolution::Local(local) = resolution.expr_resolution(target_expr)? else {
        return None;
    };
    let value_closure = direct_local_capturing_closure_for_expr(
        module,
        resolution,
        body,
        supported,
        cleanup_aliases,
        value_expr,
    )?;
    Some(CleanupCapturingClosureAssignment {
        local: *local,
        closure_id: value_closure,
    })
}

fn cleanup_if_branch_info_for_expr(
    module: &hir::Module,
    resolution: &ResolutionMap,
    body: &mir::MirBody,
    supported: &HashMap<mir::LocalId, mir::ClosureId>,
    cleanup_aliases: &[CleanupCapturingClosureBinding],
    expr_id: hir::ExprId,
) -> Option<CleanupDirectCapturingClosureExpr> {
    if let Some(expr) = cleanup_direct_capturing_closure_callee_expr(
        module,
        resolution,
        body,
        supported,
        cleanup_aliases,
        expr_id,
    ) {
        return Some(expr);
    }

    cleanup_supported_capturing_closure_callee_closure(
        module,
        resolution,
        body,
        supported,
        cleanup_aliases,
        expr_id,
    )
    .map(CleanupDirectCapturingClosureExpr::Direct)
}

fn cleanup_if_branch_info_for_block(
    module: &hir::Module,
    resolution: &ResolutionMap,
    body: &mir::MirBody,
    supported: &HashMap<mir::LocalId, mir::ClosureId>,
    cleanup_aliases: &[CleanupCapturingClosureBinding],
    block_id: hir::BlockId,
) -> Option<CleanupDirectCapturingClosureExpr> {
    let block = module.block(block_id);
    if !block.statements.is_empty() {
        return None;
    }
    cleanup_if_branch_info_for_expr(
        module,
        resolution,
        body,
        supported,
        cleanup_aliases,
        block.tail?,
    )
}

pub(crate) fn cleanup_supported_shared_local_if_capturing_closure_binding(
    module: &hir::Module,
    resolution: &ResolutionMap,
    body: &mir::MirBody,
    supported: &HashMap<mir::LocalId, mir::ClosureId>,
    cleanup_aliases: &[CleanupCapturingClosureBinding],
    expr_id: hir::ExprId,
) -> Option<SupportedCleanupSharedLocalIfBinding> {
    let hir::ExprKind::If {
        condition,
        then_branch,
        else_branch: Some(other),
    } = &module.expr(expr_id).kind
    else {
        return None;
    };

    let then_info = cleanup_if_branch_info_for_block(
        module,
        resolution,
        body,
        supported,
        cleanup_aliases,
        *then_branch,
    );
    let else_info = cleanup_if_branch_info_for_expr(
        module,
        resolution,
        body,
        supported,
        cleanup_aliases,
        *other,
    );
    let then_info = then_info?;
    let else_info = else_info?;

    let target_local = match (then_info, else_info) {
        (
            CleanupDirectCapturingClosureExpr::Assignment(binding),
            CleanupDirectCapturingClosureExpr::Assignment(other_binding),
        ) if binding.local == other_binding.local => binding.local,
        (CleanupDirectCapturingClosureExpr::Assignment(binding), _)
        | (_, CleanupDirectCapturingClosureExpr::Assignment(binding)) => binding.local,
        _ => return None,
    };
    let current_closure = cleanup_binding_value_for_local(cleanup_aliases, target_local)
        .and_then(|value| value.direct_closure_id())
        .or_else(|| {
            let local = mir_local_for_hir_local(body, target_local)?;
            supported.get(&local).copied()
        })?;
    let normalize = |expr: CleanupDirectCapturingClosureExpr| match expr {
        CleanupDirectCapturingClosureExpr::Direct(closure_id) if closure_id == current_closure => {
            Some(closure_id)
        }
        CleanupDirectCapturingClosureExpr::Assignment(binding) if binding.local == target_local => {
            Some(binding.closure_id)
        }
        _ => None,
    };
    let then_closure = normalize(then_info)?;
    let else_closure = normalize(else_info)?;

    Some(SupportedCleanupSharedLocalIfBinding {
        target_local,
        condition_expr: *condition,
        then_branch: *then_branch,
        else_expr: *other,
        then_closure,
        else_closure,
    })
}

fn cleanup_shared_local_match_binding_target_local(
    binding: &SupportedCleanupSharedLocalMatchBinding,
) -> hir::LocalId {
    match binding {
        SupportedCleanupSharedLocalMatchBinding::Tagged { target_local, .. }
        | SupportedCleanupSharedLocalMatchBinding::Bool { target_local, .. }
        | SupportedCleanupSharedLocalMatchBinding::Integer { target_local, .. } => *target_local,
    }
}

fn cleanup_shared_local_match_binding_value(
    binding: &SupportedCleanupSharedLocalMatchBinding,
) -> CleanupCapturingClosureBindingValue {
    match binding {
        SupportedCleanupSharedLocalMatchBinding::Tagged { closures, .. } => {
            CleanupCapturingClosureBindingValue::TaggedMatch {
                tag: None,
                closures: closures.clone(),
            }
        }
        SupportedCleanupSharedLocalMatchBinding::Bool {
            true_closure,
            false_closure,
            ..
        } => CleanupCapturingClosureBindingValue::BoolMatch {
            scrutinee: None,
            true_closure: *true_closure,
            false_closure: *false_closure,
        },
        SupportedCleanupSharedLocalMatchBinding::Integer {
            arms,
            fallback_closure,
            ..
        } => CleanupCapturingClosureBindingValue::IntegerMatch {
            scrutinee: None,
            arms: arms.clone(),
            fallback_closure: *fallback_closure,
        },
    }
}

pub(crate) fn cleanup_supported_shared_local_match_capturing_closure_binding(
    module: &hir::Module,
    resolution: &ResolutionMap,
    body: &mir::MirBody,
    supported: &HashMap<mir::LocalId, mir::ClosureId>,
    cleanup_aliases: &[CleanupCapturingClosureBinding],
    expr_id: hir::ExprId,
) -> Option<SupportedCleanupSharedLocalMatchBinding> {
    let hir::ExprKind::Match { value: _, arms } = &module.expr(expr_id).kind else {
        return None;
    };

    let mut normalized_arms = Vec::with_capacity(arms.len());
    let mut target_local = None;
    for arm in arms {
        let info = cleanup_if_branch_info_for_expr(
            module,
            resolution,
            body,
            supported,
            cleanup_aliases,
            arm.body,
        )?;
        if let CleanupDirectCapturingClosureExpr::Assignment(binding) = info {
            match target_local {
                Some(existing) if existing != binding.local => return None,
                Some(_) => {}
                None => target_local = Some(binding.local),
            }
        }
        normalized_arms.push(info);
    }
    let target_local = target_local?;
    let current_closure = cleanup_binding_value_for_local(cleanup_aliases, target_local)
        .and_then(|value| value.direct_closure_id())
        .or_else(|| {
            let local = mir_local_for_hir_local(body, target_local)?;
            supported.get(&local).copied()
        })?;
    let normalize = |expr: CleanupDirectCapturingClosureExpr| match expr {
        CleanupDirectCapturingClosureExpr::Direct(closure_id) if closure_id == current_closure => {
            Some(closure_id)
        }
        CleanupDirectCapturingClosureExpr::Assignment(binding) if binding.local == target_local => {
            Some(binding.closure_id)
        }
        _ => None,
    };
    let arm_closures = normalized_arms
        .into_iter()
        .map(normalize)
        .collect::<Option<Vec<_>>>()?;

    if arms.iter().any(|arm| arm.guard.is_some()) {
        return Some(SupportedCleanupSharedLocalMatchBinding::Tagged {
            target_local,
            expr_id,
            closures: arm_closures,
        });
    }

    let bool_patterns = arms
        .iter()
        .map(|arm| supported_cleanup_bool_match_pattern(module, resolution, arm.pattern))
        .collect::<Option<Vec<_>>>();
    if let Some(patterns) = bool_patterns {
        let mut saw_explicit = false;
        let mut true_closure = None;
        let mut false_closure = None;
        for (pattern, closure_id) in patterns.into_iter().zip(arm_closures.iter().copied()) {
            match pattern {
                SupportedBoolMatchPattern::True => {
                    saw_explicit = true;
                    true_closure.get_or_insert(closure_id);
                }
                SupportedBoolMatchPattern::False => {
                    saw_explicit = true;
                    false_closure.get_or_insert(closure_id);
                }
                SupportedBoolMatchPattern::CatchAll => {
                    true_closure.get_or_insert(closure_id);
                    false_closure.get_or_insert(closure_id);
                }
            }
            if true_closure.is_some() && false_closure.is_some() {
                break;
            }
        }
        if saw_explicit {
            return Some(SupportedCleanupSharedLocalMatchBinding::Bool {
                target_local,
                expr_id,
                true_closure: true_closure?,
                false_closure: false_closure?,
            });
        }
    }

    let int_patterns = arms
        .iter()
        .map(|arm| supported_cleanup_integer_match_pattern(module, resolution, arm.pattern))
        .collect::<Option<Vec<_>>>()?;
    let mut saw_literal = false;
    let mut seen_literals = HashSet::new();
    let mut ordered_arms = Vec::new();
    let mut fallback_closure = None;
    for (pattern, closure_id) in int_patterns.into_iter().zip(arm_closures.into_iter()) {
        match pattern {
            SupportedIntegerMatchPattern::Literal(value) => {
                saw_literal = true;
                if fallback_closure.is_none() && seen_literals.insert(value.clone()) {
                    ordered_arms.push(CleanupIntegerCapturingClosureMatchArm { value, closure_id });
                }
            }
            SupportedIntegerMatchPattern::CatchAll => {
                fallback_closure.get_or_insert(closure_id);
                break;
            }
        }
    }
    if saw_literal {
        return Some(SupportedCleanupSharedLocalMatchBinding::Integer {
            target_local,
            expr_id,
            arms: ordered_arms,
            fallback_closure: fallback_closure?,
        });
    }

    None
}

pub(crate) fn cleanup_direct_capturing_closure_callee_expr(
    module: &hir::Module,
    resolution: &ResolutionMap,
    body: &mir::MirBody,
    supported: &HashMap<mir::LocalId, mir::ClosureId>,
    cleanup_aliases: &[CleanupCapturingClosureBinding],
    expr_id: hir::ExprId,
) -> Option<CleanupDirectCapturingClosureExpr> {
    if let Some(closure_id) = direct_local_capturing_closure_for_expr(
        module,
        resolution,
        body,
        supported,
        cleanup_aliases,
        expr_id,
    ) {
        return Some(CleanupDirectCapturingClosureExpr::Direct(closure_id));
    }

    let hir::ExprKind::Binary {
        left,
        op: BinaryOp::Assign,
        right,
    } = &module.expr(expr_id).kind
    else {
        return None;
    };

    cleanup_capturing_closure_assignment(
        module,
        resolution,
        body,
        supported,
        cleanup_aliases,
        *left,
        *right,
    )
    .map(CleanupDirectCapturingClosureExpr::Assignment)
}

pub(crate) fn cleanup_supported_capturing_closure_callee_closure(
    module: &hir::Module,
    resolution: &ResolutionMap,
    body: &mir::MirBody,
    supported: &HashMap<mir::LocalId, mir::ClosureId>,
    cleanup_aliases: &[CleanupCapturingClosureBinding],
    expr_id: hir::ExprId,
) -> Option<mir::ClosureId> {
    if let Some(expr) = cleanup_direct_capturing_closure_callee_expr(
        module,
        resolution,
        body,
        supported,
        cleanup_aliases,
        expr_id,
    ) {
        return Some(expr.closure_id());
    }

    match &module.expr(expr_id).kind {
        hir::ExprKind::Question(inner) | hir::ExprKind::Cast { expr: inner, .. } => {
            cleanup_supported_capturing_closure_callee_closure(
                module,
                resolution,
                body,
                supported,
                cleanup_aliases,
                *inner,
            )
        }
        hir::ExprKind::Block(block_id) | hir::ExprKind::Unsafe(block_id) => {
            cleanup_supported_capturing_closure_callee_block_closure(
                module,
                resolution,
                body,
                supported,
                cleanup_aliases,
                *block_id,
            )
        }
        hir::ExprKind::If {
            then_branch,
            else_branch: Some(other),
            ..
        } => {
            let then_closure = cleanup_supported_capturing_closure_callee_block_closure(
                module,
                resolution,
                body,
                supported,
                cleanup_aliases,
                *then_branch,
            )?;
            let other_closure = cleanup_supported_capturing_closure_callee_closure(
                module,
                resolution,
                body,
                supported,
                cleanup_aliases,
                *other,
            )?;
            (then_closure == other_closure).then_some(then_closure)
        }
        hir::ExprKind::Match { arms, .. } => {
            let mut closure_id = None;
            for arm in arms {
                let current = cleanup_supported_capturing_closure_callee_closure(
                    module,
                    resolution,
                    body,
                    supported,
                    cleanup_aliases,
                    arm.body,
                )?;
                match closure_id {
                    Some(existing) if existing != current => return None,
                    Some(_) => {}
                    None => closure_id = Some(current),
                }
            }
            closure_id
        }
        _ => None,
    }
}

fn cleanup_supported_capturing_closure_callee_expr(
    module: &hir::Module,
    resolution: &ResolutionMap,
    body: &mir::MirBody,
    supported: &HashMap<mir::LocalId, mir::ClosureId>,
    cleanup_aliases: &[CleanupCapturingClosureBinding],
    expr_id: hir::ExprId,
) -> bool {
    if cleanup_bound_capturing_closure_value_for_expr(module, resolution, cleanup_aliases, expr_id)
        .is_some()
        || cleanup_direct_capturing_closure_callee_expr(
            module,
            resolution,
            body,
            supported,
            cleanup_aliases,
            expr_id,
        )
        .is_some()
        || cleanup_supported_capturing_closure_callee_closure(
            module,
            resolution,
            body,
            supported,
            cleanup_aliases,
            expr_id,
        )
        .is_some()
        || direct_local_capturing_closure_for_expr(
            module,
            resolution,
            body,
            supported,
            cleanup_aliases,
            expr_id,
        )
        .is_some()
    {
        return true;
    }

    match &module.expr(expr_id).kind {
        hir::ExprKind::Question(inner) | hir::ExprKind::Cast { expr: inner, .. } => {
            cleanup_supported_capturing_closure_callee_expr(
                module,
                resolution,
                body,
                supported,
                cleanup_aliases,
                *inner,
            )
        }
        hir::ExprKind::Block(block_id) | hir::ExprKind::Unsafe(block_id) => {
            if let Some(tail) = callable_elided_block_tail_expr(module, resolution, *block_id) {
                return cleanup_supported_capturing_closure_callee_expr(
                    module,
                    resolution,
                    body,
                    supported,
                    cleanup_aliases,
                    tail,
                );
            }
            cleanup_supported_capturing_closure_callee_block_expr(
                module,
                resolution,
                body,
                supported,
                cleanup_aliases,
                *block_id,
            )
        }
        hir::ExprKind::If {
            then_branch,
            else_branch: Some(other),
            ..
        } => {
            cleanup_supported_capturing_closure_callee_block_expr(
                module,
                resolution,
                body,
                supported,
                cleanup_aliases,
                *then_branch,
            ) && cleanup_supported_capturing_closure_callee_expr(
                module,
                resolution,
                body,
                supported,
                cleanup_aliases,
                *other,
            )
        }
        hir::ExprKind::Match { arms, .. } => arms.iter().all(|arm| {
            cleanup_supported_capturing_closure_callee_expr(
                module,
                resolution,
                body,
                supported,
                cleanup_aliases,
                arm.body,
            )
        }),
        _ => false,
    }
}

fn cleanup_supported_capturing_closure_callee_block_expr(
    module: &hir::Module,
    resolution: &ResolutionMap,
    body: &mir::MirBody,
    supported: &HashMap<mir::LocalId, mir::ClosureId>,
    cleanup_aliases: &[CleanupCapturingClosureBinding],
    block_id: hir::BlockId,
) -> bool {
    let block = module.block(block_id);
    let mut scoped_aliases = cleanup_aliases.to_vec();
    for statement_id in &block.statements {
        match &module.stmt(*statement_id).kind {
            hir::StmtKind::Let { pattern, value, .. } => {
                let PatternKind::Binding(local) = pattern_kind(module, *pattern) else {
                    return false;
                };
                if let Some(binding_value) = cleanup_bound_capturing_closure_value_for_expr(
                    module,
                    resolution,
                    &scoped_aliases,
                    *value,
                ) {
                    scoped_aliases.push(CleanupCapturingClosureBinding {
                        local: *local,
                        value: binding_value,
                    });
                    continue;
                }
                if let Some(binding) = cleanup_supported_shared_local_if_capturing_closure_binding(
                    module,
                    resolution,
                    body,
                    supported,
                    &scoped_aliases,
                    *value,
                ) {
                    let binding_value = CleanupCapturingClosureBindingValue::IfBranch {
                        condition: None,
                        then_closure: binding.then_closure,
                        else_closure: binding.else_closure,
                    };
                    scoped_aliases.push(CleanupCapturingClosureBinding {
                        local: binding.target_local,
                        value: binding_value.clone(),
                    });
                    scoped_aliases.push(CleanupCapturingClosureBinding {
                        local: *local,
                        value: binding_value,
                    });
                    continue;
                }
                if let Some(binding) =
                    cleanup_supported_shared_local_match_capturing_closure_binding(
                        module,
                        resolution,
                        body,
                        supported,
                        &scoped_aliases,
                        *value,
                    )
                {
                    let binding_value = cleanup_shared_local_match_binding_value(&binding);
                    scoped_aliases.push(CleanupCapturingClosureBinding {
                        local: cleanup_shared_local_match_binding_target_local(&binding),
                        value: binding_value.clone(),
                    });
                    scoped_aliases.push(CleanupCapturingClosureBinding {
                        local: *local,
                        value: binding_value,
                    });
                    continue;
                }
                let mut assignment_binding = None;
                let closure_id = if let Some(expr) = cleanup_direct_capturing_closure_callee_expr(
                    module,
                    resolution,
                    body,
                    supported,
                    &scoped_aliases,
                    *value,
                ) {
                    if let CleanupDirectCapturingClosureExpr::Assignment(binding) = expr {
                        assignment_binding = Some(binding);
                    }
                    expr.closure_id()
                } else if let Some(closure_id) = cleanup_supported_capturing_closure_callee_closure(
                    module,
                    resolution,
                    body,
                    supported,
                    &scoped_aliases,
                    *value,
                ) {
                    closure_id
                } else if let Some(closure_id) = direct_local_capturing_closure_for_expr(
                    module,
                    resolution,
                    body,
                    supported,
                    &scoped_aliases,
                    *value,
                ) {
                    closure_id
                } else {
                    return false;
                };
                if let Some(binding) = assignment_binding {
                    scoped_aliases.push(CleanupCapturingClosureBinding::direct(
                        binding.local,
                        binding.closure_id,
                    ));
                }
                scoped_aliases.push(CleanupCapturingClosureBinding::direct(*local, closure_id));
            }
            hir::StmtKind::Expr { expr, .. } => {
                let hir::ExprKind::Binary {
                    left,
                    op: BinaryOp::Assign,
                    right,
                } = &module.expr(*expr).kind
                else {
                    return false;
                };
                let Some(binding) = cleanup_capturing_closure_assignment(
                    module,
                    resolution,
                    body,
                    supported,
                    &scoped_aliases,
                    *left,
                    *right,
                ) else {
                    return false;
                };
                scoped_aliases.push(CleanupCapturingClosureBinding::direct(
                    binding.local,
                    binding.closure_id,
                ));
            }
            _ => return false,
        }
    }

    block.tail.is_some_and(|tail| {
        cleanup_supported_capturing_closure_callee_expr(
            module,
            resolution,
            body,
            supported,
            &scoped_aliases,
            tail,
        )
    })
}

fn cleanup_supported_capturing_closure_callee_block_closure(
    module: &hir::Module,
    resolution: &ResolutionMap,
    body: &mir::MirBody,
    supported: &HashMap<mir::LocalId, mir::ClosureId>,
    cleanup_aliases: &[CleanupCapturingClosureBinding],
    block_id: hir::BlockId,
) -> Option<mir::ClosureId> {
    let block = module.block(block_id);
    let mut scoped_aliases = cleanup_aliases.to_vec();
    for statement_id in &block.statements {
        match &module.stmt(*statement_id).kind {
            hir::StmtKind::Let { pattern, value, .. } => {
                let PatternKind::Binding(local) = pattern_kind(module, *pattern) else {
                    return None;
                };
                if let Some(binding_value) = cleanup_bound_capturing_closure_value_for_expr(
                    module,
                    resolution,
                    &scoped_aliases,
                    *value,
                ) {
                    if binding_value.direct_closure_id().is_none() {
                        return None;
                    }
                    scoped_aliases.push(CleanupCapturingClosureBinding {
                        local: *local,
                        value: binding_value,
                    });
                    continue;
                }
                let mut assignment_binding = None;
                let closure_id = if let Some(expr) = cleanup_direct_capturing_closure_callee_expr(
                    module,
                    resolution,
                    body,
                    supported,
                    &scoped_aliases,
                    *value,
                ) {
                    if let CleanupDirectCapturingClosureExpr::Assignment(binding) = expr {
                        assignment_binding = Some(binding);
                    }
                    expr.closure_id()
                } else if let Some(closure_id) = cleanup_supported_capturing_closure_callee_closure(
                    module,
                    resolution,
                    body,
                    supported,
                    &scoped_aliases,
                    *value,
                ) {
                    closure_id
                } else if let Some(closure_id) = direct_local_capturing_closure_for_expr(
                    module,
                    resolution,
                    body,
                    supported,
                    &scoped_aliases,
                    *value,
                ) {
                    closure_id
                } else {
                    return None;
                };
                if let Some(binding) = assignment_binding {
                    scoped_aliases.push(CleanupCapturingClosureBinding::direct(
                        binding.local,
                        binding.closure_id,
                    ));
                }
                scoped_aliases.push(CleanupCapturingClosureBinding::direct(*local, closure_id));
            }
            hir::StmtKind::Expr { expr, .. } => {
                let hir::ExprKind::Binary {
                    left,
                    op: BinaryOp::Assign,
                    right,
                } = &module.expr(*expr).kind
                else {
                    return None;
                };
                let binding = cleanup_capturing_closure_assignment(
                    module,
                    resolution,
                    body,
                    supported,
                    &scoped_aliases,
                    *left,
                    *right,
                )?;
                scoped_aliases.push(CleanupCapturingClosureBinding::direct(
                    binding.local,
                    binding.closure_id,
                ));
            }
            _ => return None,
        }
    }
    cleanup_supported_capturing_closure_callee_closure(
        module,
        resolution,
        body,
        supported,
        &scoped_aliases,
        block.tail?,
    )
}

pub(crate) fn cleanup_capturing_closure_binding_requires_runtime_eval(
    module: &hir::Module,
    expr_id: hir::ExprId,
) -> bool {
    match &module.expr(expr_id).kind {
        hir::ExprKind::If { .. } | hir::ExprKind::Match { .. } => true,
        hir::ExprKind::Question(inner) | hir::ExprKind::Cast { expr: inner, .. } => {
            cleanup_capturing_closure_binding_requires_runtime_eval(module, *inner)
        }
        hir::ExprKind::Block(block_id) | hir::ExprKind::Unsafe(block_id) => {
            let block = module.block(*block_id);
            block.tail.is_some_and(|tail| {
                cleanup_capturing_closure_binding_requires_runtime_eval(module, tail)
            })
        }
        _ => false,
    }
}

pub(crate) fn cleanup_expr_mentions_binding_local_outside_direct_local_capturing_closure_call(
    module: &hir::Module,
    resolution: &ResolutionMap,
    body: &mir::MirBody,
    supported: &HashMap<mir::LocalId, mir::ClosureId>,
    expr_id: hir::ExprId,
    binding_locals: &HashSet<hir::LocalId>,
    cleanup_aliases: &[CleanupCapturingClosureBinding],
) -> bool {
    match &module.expr(expr_id).kind {
        hir::ExprKind::Name(_) => matches!(
            resolution.expr_resolution(expr_id),
            Some(ValueResolution::Local(local_id))
                if binding_locals.contains(local_id)
                    || cleanup_aliases
                        .iter()
                        .rev()
                        .any(|binding| binding.local == *local_id)
        ),
        hir::ExprKind::Integer(_)
        | hir::ExprKind::String { .. }
        | hir::ExprKind::Bool(_)
        | hir::ExprKind::SizeOf { .. }
        | hir::ExprKind::NoneLiteral => false,
        hir::ExprKind::Tuple(items) | hir::ExprKind::Array(items) => items.iter().any(|item| {
            cleanup_expr_mentions_binding_local_outside_direct_local_capturing_closure_call(
                module,
                resolution,
                body,
                supported,
                *item,
                binding_locals,
                cleanup_aliases,
            )
        }),
        hir::ExprKind::RepeatArray { value, .. } => {
            cleanup_expr_mentions_binding_local_outside_direct_local_capturing_closure_call(
                module,
                resolution,
                body,
                supported,
                *value,
                binding_locals,
                cleanup_aliases,
            )
        }
        hir::ExprKind::Block(block_id) | hir::ExprKind::Unsafe(block_id) => {
            cleanup_block_mentions_binding_local_outside_direct_local_capturing_closure_call(
                module,
                resolution,
                body,
                supported,
                *block_id,
                binding_locals,
                cleanup_aliases,
            )
        }
        // S1 并发节点：typeck 在 codegen 之前就会拒绝，这里按调用/块递归保持遍历完备。
        hir::ExprKind::Go(call) => {
            cleanup_expr_mentions_binding_local_outside_direct_local_capturing_closure_call(
                module,
                resolution,
                body,
                supported,
                *call,
                binding_locals,
                cleanup_aliases,
            )
        }
        hir::ExprKind::Scope(block_id) => {
            cleanup_block_mentions_binding_local_outside_direct_local_capturing_closure_call(
                module,
                resolution,
                body,
                supported,
                *block_id,
                binding_locals,
                cleanup_aliases,
            )
        }
        hir::ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => {
            cleanup_expr_mentions_binding_local_outside_direct_local_capturing_closure_call(
                module,
                resolution,
                body,
                supported,
                *condition,
                binding_locals,
                cleanup_aliases,
            ) || cleanup_block_mentions_binding_local_outside_direct_local_capturing_closure_call(
                module,
                resolution,
                body,
                supported,
                *then_branch,
                binding_locals,
                cleanup_aliases,
            ) || else_branch.is_some_and(|expr_id| {
                cleanup_expr_mentions_binding_local_outside_direct_local_capturing_closure_call(
                    module,
                    resolution,
                    body,
                    supported,
                    expr_id,
                    binding_locals,
                    cleanup_aliases,
                )
            })
        }
        hir::ExprKind::Match { value, arms } => {
            cleanup_expr_mentions_binding_local_outside_direct_local_capturing_closure_call(
                module,
                resolution,
                body,
                supported,
                *value,
                binding_locals,
                cleanup_aliases,
            ) || arms.iter().any(|arm| {
                arm.guard.is_some_and(|guard| {
                    cleanup_expr_mentions_binding_local_outside_direct_local_capturing_closure_call(
                        module,
                        resolution,
                        body,
                        supported,
                        guard,
                        binding_locals,
                        cleanup_aliases,
                    )
                }) || cleanup_expr_mentions_binding_local_outside_direct_local_capturing_closure_call(
                    module,
                    resolution,
                    body,
                    supported,
                    arm.body,
                    binding_locals,
                    cleanup_aliases,
                )
            })
        }
        hir::ExprKind::Closure { body: closure_body, .. } => {
            cleanup_expr_mentions_binding_local_outside_direct_local_capturing_closure_call(
                module,
                resolution,
                body,
                supported,
                *closure_body,
                binding_locals,
                cleanup_aliases,
            )
        }
        hir::ExprKind::Call { callee, args } => {
            let callee_allowed = args.iter().all(|arg| matches!(arg, hir::CallArg::Positional(_)))
                && cleanup_supported_capturing_closure_callee_expr(
                    module,
                    resolution,
                    body,
                    supported,
                    cleanup_aliases,
                    *callee,
                );
            (!callee_allowed
                && cleanup_expr_mentions_binding_local_outside_direct_local_capturing_closure_call(
                    module,
                    resolution,
                    body,
                    supported,
                    *callee,
                    binding_locals,
                    cleanup_aliases,
                ))
                || args.iter().any(|arg| {
                    let value = match arg {
                        hir::CallArg::Positional(expr_id) => *expr_id,
                        hir::CallArg::Named { value, .. } => *value,
                    };
                    cleanup_expr_mentions_binding_local_outside_direct_local_capturing_closure_call(
                        module,
                        resolution,
                        body,
                        supported,
                        value,
                        binding_locals,
                        cleanup_aliases,
                    )
                })
        }
        hir::ExprKind::Member { object, .. } => {
            cleanup_expr_mentions_binding_local_outside_direct_local_capturing_closure_call(
                module,
                resolution,
                body,
                supported,
                *object,
                binding_locals,
                cleanup_aliases,
            )
        }
        hir::ExprKind::Bracket { target, items } => {
            cleanup_expr_mentions_binding_local_outside_direct_local_capturing_closure_call(
                module,
                resolution,
                body,
                supported,
                *target,
                binding_locals,
                cleanup_aliases,
            ) || items.iter().any(|item| {
                cleanup_expr_mentions_binding_local_outside_direct_local_capturing_closure_call(
                    module,
                    resolution,
                    body,
                    supported,
                    *item,
                    binding_locals,
                    cleanup_aliases,
                )
            })
        }
        hir::ExprKind::StructLiteral { fields, .. } => fields.iter().any(|field| {
            cleanup_expr_mentions_binding_local_outside_direct_local_capturing_closure_call(
                module,
                resolution,
                body,
                supported,
                field.value,
                binding_locals,
                cleanup_aliases,
            )
        }),
        hir::ExprKind::Binary { left, right, .. } => {
            cleanup_expr_mentions_binding_local_outside_direct_local_capturing_closure_call(
                module,
                resolution,
                body,
                supported,
                *left,
                binding_locals,
                cleanup_aliases,
            ) || cleanup_expr_mentions_binding_local_outside_direct_local_capturing_closure_call(
                module,
                resolution,
                body,
                supported,
                *right,
                binding_locals,
                cleanup_aliases,
            )
        }
        hir::ExprKind::Question(inner) | hir::ExprKind::Cast { expr: inner, .. } => {
            cleanup_expr_mentions_binding_local_outside_direct_local_capturing_closure_call(
                module,
                resolution,
                body,
                supported,
                *inner,
                binding_locals,
                cleanup_aliases,
            )
        }
        hir::ExprKind::Unary { expr, .. } => {
            cleanup_expr_mentions_binding_local_outside_direct_local_capturing_closure_call(
                module,
                resolution,
                body,
                supported,
                *expr,
                binding_locals,
                cleanup_aliases,
            )
        }
    }
}

fn cleanup_block_mentions_binding_local_outside_direct_local_capturing_closure_call(
    module: &hir::Module,
    resolution: &ResolutionMap,
    body: &mir::MirBody,
    supported: &HashMap<mir::LocalId, mir::ClosureId>,
    block_id: hir::BlockId,
    binding_locals: &HashSet<hir::LocalId>,
    cleanup_aliases: &[CleanupCapturingClosureBinding],
) -> bool {
    let block = module.block(block_id);
    let mut scoped_aliases = cleanup_aliases.to_vec();
    for statement_id in &block.statements {
        match &module.stmt(*statement_id).kind {
            hir::StmtKind::Let { pattern, value, .. } => {
                let alias_binding = match pattern_kind(module, *pattern) {
                    PatternKind::Binding(local) => {
                        if let Some(binding_value) = cleanup_bound_capturing_closure_value_for_expr(
                            module,
                            resolution,
                            &scoped_aliases,
                            *value,
                        ) {
                            Some(CleanupCapturingClosureBinding {
                                local: *local,
                                value: binding_value,
                            })
                        } else if let Some(binding) =
                            cleanup_supported_shared_local_if_capturing_closure_binding(
                                module,
                                resolution,
                                body,
                                supported,
                                &scoped_aliases,
                                *value,
                            )
                        {
                            let binding_value = CleanupCapturingClosureBindingValue::IfBranch {
                                condition: None,
                                then_closure: binding.then_closure,
                                else_closure: binding.else_closure,
                            };
                            scoped_aliases.push(CleanupCapturingClosureBinding {
                                local: binding.target_local,
                                value: binding_value.clone(),
                            });
                            Some(CleanupCapturingClosureBinding {
                                local: *local,
                                value: binding_value,
                            })
                        } else if let Some(binding) =
                            cleanup_supported_shared_local_match_capturing_closure_binding(
                                module,
                                resolution,
                                body,
                                supported,
                                &scoped_aliases,
                                *value,
                            )
                        {
                            let binding_value = cleanup_shared_local_match_binding_value(&binding);
                            scoped_aliases.push(CleanupCapturingClosureBinding {
                                local: cleanup_shared_local_match_binding_target_local(&binding),
                                value: binding_value.clone(),
                            });
                            Some(CleanupCapturingClosureBinding {
                                local: *local,
                                value: binding_value,
                            })
                        } else if let Some(expr) = cleanup_direct_capturing_closure_callee_expr(
                            module,
                            resolution,
                            body,
                            supported,
                            &scoped_aliases,
                            *value,
                        ) {
                            if let CleanupDirectCapturingClosureExpr::Assignment(binding) = expr {
                                scoped_aliases.push(CleanupCapturingClosureBinding::direct(
                                    binding.local,
                                    binding.closure_id,
                                ));
                            }
                            Some(CleanupCapturingClosureBinding::direct(
                                *local,
                                expr.closure_id(),
                            ))
                        } else if let Some(closure_id) =
                            cleanup_supported_capturing_closure_callee_closure(
                                module,
                                resolution,
                                body,
                                supported,
                                &scoped_aliases,
                                *value,
                            )
                        {
                            Some(CleanupCapturingClosureBinding::direct(*local, closure_id))
                        } else {
                            direct_local_capturing_closure_for_expr(
                                module,
                                resolution,
                                body,
                                supported,
                                &scoped_aliases,
                                *value,
                            )
                            .map(|closure_id| {
                                CleanupCapturingClosureBinding::direct(*local, closure_id)
                            })
                        }
                    }
                    _ => None,
                };
                if let Some(binding) = alias_binding {
                    scoped_aliases.push(binding);
                    continue;
                }
                if cleanup_expr_mentions_binding_local_outside_direct_local_capturing_closure_call(
                    module,
                    resolution,
                    body,
                    supported,
                    *value,
                    binding_locals,
                    &scoped_aliases,
                ) {
                    return true;
                }
            }
            hir::StmtKind::Return(expr) => {
                if expr.is_some_and(|expr_id| {
                    cleanup_expr_mentions_binding_local_outside_direct_local_capturing_closure_call(
                        module,
                        resolution,
                        body,
                        supported,
                        expr_id,
                        binding_locals,
                        &scoped_aliases,
                    )
                }) {
                    return true;
                }
            }
            hir::StmtKind::Expr { expr, .. } => {
                if let hir::ExprKind::Binary {
                    left,
                    op: BinaryOp::Assign,
                    right,
                } = &module.expr(*expr).kind
                    && let Some(binding) = cleanup_capturing_closure_assignment(
                        module,
                        resolution,
                        body,
                        supported,
                        &scoped_aliases,
                        *left,
                        *right,
                    )
                {
                    scoped_aliases.push(CleanupCapturingClosureBinding::direct(
                        binding.local,
                        binding.closure_id,
                    ));
                    continue;
                }
                if cleanup_expr_mentions_binding_local_outside_direct_local_capturing_closure_call(
                    module,
                    resolution,
                    body,
                    supported,
                    *expr,
                    binding_locals,
                    &scoped_aliases,
                ) {
                    return true;
                }
            }
            hir::StmtKind::Defer(expr) => {
                if cleanup_expr_mentions_binding_local_outside_direct_local_capturing_closure_call(
                    module,
                    resolution,
                    body,
                    supported,
                    *expr,
                    binding_locals,
                    &scoped_aliases,
                ) {
                    return true;
                }
            }
            hir::StmtKind::While {
                condition,
                body: loop_body,
            } => {
                if cleanup_expr_mentions_binding_local_outside_direct_local_capturing_closure_call(
                    module,
                    resolution,
                    body,
                    supported,
                    *condition,
                    binding_locals,
                    &scoped_aliases,
                ) || cleanup_block_mentions_binding_local_outside_direct_local_capturing_closure_call(
                    module,
                    resolution,
                    body,
                    supported,
                    *loop_body,
                    binding_locals,
                    &scoped_aliases,
                ) {
                    return true;
                }
            }
            hir::StmtKind::Loop { body: loop_body } => {
                if cleanup_block_mentions_binding_local_outside_direct_local_capturing_closure_call(
                    module,
                    resolution,
                    body,
                    supported,
                    *loop_body,
                    binding_locals,
                    &scoped_aliases,
                ) {
                    return true;
                }
            }
            hir::StmtKind::For {
                iterable,
                body: loop_body,
                ..
            } => {
                if cleanup_expr_mentions_binding_local_outside_direct_local_capturing_closure_call(
                    module,
                    resolution,
                    body,
                    supported,
                    *iterable,
                    binding_locals,
                    &scoped_aliases,
                ) || cleanup_block_mentions_binding_local_outside_direct_local_capturing_closure_call(
                    module,
                    resolution,
                    body,
                    supported,
                    *loop_body,
                    binding_locals,
                    &scoped_aliases,
                ) {
                    return true;
                }
            }
            hir::StmtKind::Break | hir::StmtKind::Continue => {}
        }
    }
    block.tail.is_some_and(|expr_id| {
        cleanup_expr_mentions_binding_local_outside_direct_local_capturing_closure_call(
            module,
            resolution,
            body,
            supported,
            expr_id,
            binding_locals,
            &scoped_aliases,
        )
    })
}

pub(crate) fn guard_direct_callee_function(
    module: &hir::Module,
    resolution: &ResolutionMap,
    callee_expr: hir::ExprId,
) -> Option<FunctionRef> {
    match resolution.expr_resolution(callee_expr)? {
        ValueResolution::Function(function_ref) => Some(*function_ref),
        ValueResolution::Item(item_id) => {
            matches!(&module.item(*item_id).kind, ItemKind::Function(_))
                .then_some(FunctionRef::Item(*item_id))
        }
        ValueResolution::Import(import_binding) => {
            let item_id = local_item_for_import_binding(module, import_binding)?;
            matches!(&module.item(item_id).kind, ItemKind::Function(_))
                .then_some(FunctionRef::Item(item_id))
        }
        ValueResolution::Local(_)
        | ValueResolution::Param(_)
        | ValueResolution::ArrayLengthGeneric(_)
        | ValueResolution::SelfValue => None,
    }
}

/// A deferred or guard call whose callee is a method of an `impl`/`extend`/
/// trait block.
///
/// `ql_mir` lowers a call through a value (`value.method(..)`) into a direct
/// call to the method with the receiver spliced in as argument zero, so the
/// cleanup and guard paths have to recognise the same shape instead of mistaking
/// the callee member expression for a first-class callable value. A callee of
/// the form `Type.name(..)` names an associated function, which has no
/// receiver and therefore no spliced argument.
#[derive(Clone, Copy, Debug)]
pub(crate) struct GuardMethodCallee {
    /// The receiver expression of a method call; `None` for an associated
    /// function reached through its type name.
    pub(crate) object: Option<hir::ExprId>,
    pub(crate) function: FunctionRef,
}

pub(crate) fn guard_method_callee(
    module: &hir::Module,
    typeck: &TypeckResult,
    callee_expr: hir::ExprId,
) -> Option<GuardMethodCallee> {
    let mut current = callee_expr;
    let mut visited = HashSet::new();

    loop {
        if !visited.insert(current) {
            return None;
        }

        if let Some(ql_typeck::MemberTarget::Method(target)) = typeck.member_target(current) {
            let hir::ExprKind::Member { object, .. } = &module.expr(current).kind else {
                return None;
            };
            let function = match &module.item(target.item_id).kind {
                ItemKind::Trait(_) => FunctionRef::TraitMethod {
                    item: target.item_id,
                    index: target.method_index,
                },
                ItemKind::Impl(_) => FunctionRef::ImplMethod {
                    item: target.item_id,
                    index: target.method_index,
                },
                ItemKind::Extend(_) => FunctionRef::ExtendMethod {
                    item: target.item_id,
                    index: target.method_index,
                },
                _ => return None,
            };
            let takes_receiver = matches!(
                module.function(function).params.first(),
                Some(hir::Param::Receiver(_))
            );
            return Some(GuardMethodCallee {
                object: takes_receiver.then_some(*object),
                function,
            });
        }

        current = match &module.expr(current).kind {
            hir::ExprKind::Question(inner) => *inner,
            hir::ExprKind::Block(block_id) | hir::ExprKind::Unsafe(block_id) => {
                let block = module.block(*block_id);
                if !block.statements.is_empty() {
                    return None;
                }
                block.tail?
            }
            _ => return None,
        };
    }
}

pub(crate) fn ordered_guard_call_args<'a>(
    args: &'a [hir::CallArg],
    signature: &FunctionSignature,
) -> Option<Vec<&'a hir::CallArg>> {
    ordered_guard_call_args_with_params(args, &signature.params)
}

pub(crate) fn ordered_guard_call_args_with_params<'a>(
    args: &'a [hir::CallArg],
    params: &[crate::layout::ParamSignature],
) -> Option<Vec<&'a hir::CallArg>> {
    if args
        .iter()
        .all(|arg| matches!(arg, hir::CallArg::Positional(_)))
    {
        return (args.len() == params.len()).then(|| args.iter().collect());
    }

    let mut ordered = vec![None; params.len()];
    let mut next_positional = 0usize;

    for arg in args {
        let index = if let hir::CallArg::Named { name, .. } = arg {
            params.iter().position(|param| param.name == *name)?
        } else {
            while next_positional < ordered.len() && ordered[next_positional].is_some() {
                next_positional += 1;
            }
            if next_positional == ordered.len() {
                return None;
            }
            next_positional
        };

        if ordered[index].is_some() {
            return None;
        }
        ordered[index] = Some(arg);
    }

    ordered.into_iter().collect()
}

fn supported_guard_value_expr_as_type(
    module: &hir::Module,
    resolution: &ResolutionMap,
    typeck: &TypeckResult,
    signatures: &SignatureTable,
    body: &mir::MirBody,
    local_types: &HashMap<mir::LocalId, Ty>,
    arm_pattern: hir::PatternId,
    expr_id: hir::ExprId,
    expected_ty: &Ty,
) -> bool {
    if is_void_ty(expected_ty) {
        return false;
    }

    if matches!(expected_ty, Ty::Callable { .. }) {
        if let hir::ExprKind::Block(block_id) | hir::ExprKind::Unsafe(block_id) =
            &module.expr(expr_id).kind
        {
            return supported_guard_callable_block_expr_as_type(
                module,
                resolution,
                typeck,
                signatures,
                body,
                local_types,
                arm_pattern,
                *block_id,
                expected_ty,
            );
        }
    }

    match &module.expr(expr_id).kind {
        hir::ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => {
            return runtime_bool_guard_supported(
                module,
                resolution,
                typeck,
                signatures,
                body,
                local_types,
                arm_pattern,
                *condition,
            ) && if matches!(expected_ty, Ty::Callable { .. }) {
                supported_guard_callable_block_expr_as_type(
                    module,
                    resolution,
                    typeck,
                    signatures,
                    body,
                    local_types,
                    arm_pattern,
                    *then_branch,
                    expected_ty,
                )
            } else {
                module.block(*then_branch).tail.is_some_and(|tail| {
                    supported_guard_value_expr_as_type(
                        module,
                        resolution,
                        typeck,
                        signatures,
                        body,
                        local_types,
                        arm_pattern,
                        tail,
                        expected_ty,
                    )
                })
            } && else_branch.is_some_and(|other| {
                supported_guard_value_expr_as_type(
                    module,
                    resolution,
                    typeck,
                    signatures,
                    body,
                    local_types,
                    arm_pattern,
                    other,
                    expected_ty,
                )
            });
        }
        hir::ExprKind::Match { value, arms } => {
            let Some(scrutinee_ty) = typeck.expr_ty(*value) else {
                return false;
            };

            if scrutinee_ty.is_bool() {
                return runtime_bool_guard_supported(
                    module,
                    resolution,
                    typeck,
                    signatures,
                    body,
                    local_types,
                    arm_pattern,
                    *value,
                ) && arms.iter().all(|arm| {
                    supported_bool_match_pattern(module, resolution, arm.pattern).is_some()
                        && arm.guard.is_none_or(|guard| {
                            runtime_bool_guard_supported(
                                module,
                                resolution,
                                typeck,
                                signatures,
                                body,
                                local_types,
                                arm_pattern,
                                guard,
                            )
                        })
                        && supported_guard_value_expr_as_type(
                            module,
                            resolution,
                            typeck,
                            signatures,
                            body,
                            local_types,
                            arm_pattern,
                            arm.body,
                            expected_ty,
                        )
                });
            }

            if scrutinee_ty.compatible_with(&Ty::Builtin(BuiltinType::Int)) {
                return supported_guard_scalar_expr(
                    module,
                    resolution,
                    typeck,
                    signatures,
                    body,
                    local_types,
                    arm_pattern,
                    *value,
                ) == Some(GuardScalarKind::Int)
                    && arms.iter().all(|arm| {
                        supported_cleanup_integer_match_pattern(module, resolution, arm.pattern)
                            .is_some()
                            && arm.guard.is_none_or(|guard| {
                                runtime_bool_guard_supported(
                                    module,
                                    resolution,
                                    typeck,
                                    signatures,
                                    body,
                                    local_types,
                                    arm_pattern,
                                    guard,
                                )
                            })
                            && supported_guard_value_expr_as_type(
                                module,
                                resolution,
                                typeck,
                                signatures,
                                body,
                                local_types,
                                arm_pattern,
                                arm.body,
                                expected_ty,
                            )
                    });
            }

            return false;
        }
        _ => {}
    }

    guard_expr_ty(
        module,
        resolution,
        typeck,
        signatures,
        body,
        local_types,
        Some(arm_pattern),
        expr_id,
    )
    .is_some_and(|actual_ty| expected_ty.compatible_with(&actual_ty))
}

pub(crate) fn callable_elided_block_tail_expr(
    module: &hir::Module,
    resolution: &ResolutionMap,
    block_id: hir::BlockId,
) -> Option<hir::ExprId> {
    let block = module.block(block_id);
    if block.statements.is_empty() {
        return None;
    }

    let mut bindings = HashMap::new();
    for statement_id in &block.statements {
        let hir::StmtKind::Let { pattern, value, .. } = &module.stmt(*statement_id).kind else {
            return None;
        };
        let PatternKind::Binding(local) = pattern_kind(module, *pattern) else {
            return None;
        };
        if !callable_binding_expr_is_elidable(module, resolution, &bindings, *value) {
            return None;
        }
        bindings.insert(*local, *value);
    }

    resolve_callable_binding_expr(module, resolution, &bindings, block.tail?)
}

fn callable_binding_expr_is_elidable(
    module: &hir::Module,
    resolution: &ResolutionMap,
    bindings: &HashMap<hir::LocalId, hir::ExprId>,
    expr_id: hir::ExprId,
) -> bool {
    resolve_callable_binding_expr(module, resolution, bindings, expr_id).is_some()
}

fn resolve_callable_binding_expr(
    module: &hir::Module,
    resolution: &ResolutionMap,
    bindings: &HashMap<hir::LocalId, hir::ExprId>,
    expr_id: hir::ExprId,
) -> Option<hir::ExprId> {
    let mut current = expr_id;
    let mut visited = HashSet::new();

    loop {
        if !visited.insert(current) {
            return None;
        }

        match &module.expr(current).kind {
            hir::ExprKind::If { .. } | hir::ExprKind::Match { .. } => return Some(current),
            hir::ExprKind::Name(_) => {
                let ValueResolution::Local(local) = resolution.expr_resolution(current)? else {
                    return None;
                };
                current = *bindings.get(local)?;
            }
            hir::ExprKind::Question(inner) | hir::ExprKind::Cast { expr: inner, .. } => {
                current = *inner
            }
            hir::ExprKind::Block(block_id) | hir::ExprKind::Unsafe(block_id) => {
                current = callable_elided_block_tail_expr(module, resolution, *block_id)?;
            }
            _ => return None,
        }
    }
}

fn supported_guard_callable_block_expr_as_type(
    module: &hir::Module,
    resolution: &ResolutionMap,
    typeck: &TypeckResult,
    signatures: &SignatureTable,
    body: &mir::MirBody,
    local_types: &HashMap<mir::LocalId, Ty>,
    arm_pattern: hir::PatternId,
    block_id: hir::BlockId,
    expected_ty: &Ty,
) -> bool {
    let block = module.block(block_id);
    if block.statements.is_empty() {
        return block.tail.is_some_and(|tail| {
            guard_expr_ty(
                module,
                resolution,
                typeck,
                signatures,
                body,
                local_types,
                Some(arm_pattern),
                tail,
            )
            .is_some_and(|actual_ty| expected_ty.compatible_with(&actual_ty))
        });
    }

    if let Some(tail) = callable_elided_block_tail_expr(module, resolution, block_id) {
        return supported_guard_value_expr_as_type(
            module,
            resolution,
            typeck,
            signatures,
            body,
            local_types,
            arm_pattern,
            tail,
            expected_ty,
        );
    }

    let supported_direct_local_capturing_closures =
        supported_direct_local_capturing_closure_locals_for_guard(
            module,
            typeck,
            body,
            local_types,
        );
    supported_direct_local_capturing_closure_callee_block_closure(
        module,
        resolution,
        body,
        &supported_direct_local_capturing_closures,
        &[],
        block_id,
    )
    .and_then(|closure_id| typeck.expr_ty(body.closure(closure_id).expr).cloned())
    .is_some_and(|actual_ty| expected_ty.compatible_with(&actual_ty))
}

fn supported_guard_call<'a>(
    module: &hir::Module,
    resolution: &ResolutionMap,
    typeck: &TypeckResult,
    signatures: &SignatureTable,
    body: &mir::MirBody,
    local_types: &HashMap<mir::LocalId, Ty>,
    arm_pattern: hir::PatternId,
    callee_expr: hir::ExprId,
    args: &'a [hir::CallArg],
) -> Option<(Vec<Ty>, Ty)> {
    let supported_direct_local_capturing_closures =
        supported_direct_local_capturing_closure_locals_for_guard(
            module,
            typeck,
            body,
            local_types,
        );

    if let Some(function) = guard_direct_callee_function(module, resolution, callee_expr) {
        let signature = signatures.get(&function)?;
        let ordered_args = ordered_guard_call_args(args, signature)?;
        for (arg, param) in ordered_args.iter().copied().zip(signature.params.iter()) {
            let expr_id = guard_call_arg_expr(arg);
            if let Some(expected_kind) = guard_scalar_kind_for_ty(module, resolution, &param.ty) {
                let actual_kind = supported_guard_scalar_expr(
                    module,
                    resolution,
                    typeck,
                    signatures,
                    body,
                    local_types,
                    arm_pattern,
                    expr_id,
                )?;
                if actual_kind != expected_kind {
                    return None;
                }
            } else {
                if !supported_guard_value_expr_as_type(
                    module,
                    resolution,
                    typeck,
                    signatures,
                    body,
                    local_types,
                    arm_pattern,
                    expr_id,
                    &param.ty,
                ) {
                    return None;
                }
            }
        }
        return Some((
            signature
                .params
                .iter()
                .map(|param| param.ty.clone())
                .collect(),
            signature.return_ty.clone(),
        ));
    }

    if let Some(closure_id) = supported_direct_local_capturing_closure_callee_closure(
        module,
        resolution,
        body,
        &supported_direct_local_capturing_closures,
        &[],
        callee_expr,
    ) {
        let closure = body.closure(closure_id);
        let closure_ty = typeck.expr_ty(closure.expr)?.clone();
        let Ty::Callable { params, ret } = &closure_ty else {
            return None;
        };
        if args.len() != params.len()
            || args
                .iter()
                .any(|arg| matches!(arg, hir::CallArg::Named { .. }))
        {
            return None;
        }
        for (arg, param_ty) in args.iter().zip(params.iter()) {
            let expr_id = guard_call_arg_expr(arg);
            if let Some(expected_kind) = guard_scalar_kind_for_ty(module, resolution, param_ty) {
                let actual_kind = supported_guard_scalar_expr(
                    module,
                    resolution,
                    typeck,
                    signatures,
                    body,
                    local_types,
                    arm_pattern,
                    expr_id,
                )?;
                if actual_kind != expected_kind {
                    return None;
                }
            } else if !supported_guard_value_expr_as_type(
                module,
                resolution,
                typeck,
                signatures,
                body,
                local_types,
                arm_pattern,
                expr_id,
                param_ty,
            ) {
                return None;
            }
        }
        return Some((params.clone(), ret.as_ref().clone()));
    }

    let callee_ty = typeck.expr_ty(callee_expr).cloned()?;
    if !supported_guard_value_expr_as_type(
        module,
        resolution,
        typeck,
        signatures,
        body,
        local_types,
        arm_pattern,
        callee_expr,
        &callee_ty,
    ) {
        return None;
    }
    let Ty::Callable { params, ret } = callee_ty else {
        return None;
    };
    if args.len() != params.len()
        || args
            .iter()
            .any(|arg| matches!(arg, hir::CallArg::Named { .. }))
    {
        return None;
    }
    for (arg, param_ty) in args.iter().zip(params.iter()) {
        let expr_id = guard_call_arg_expr(arg);
        if let Some(expected_kind) = guard_scalar_kind_for_ty(module, resolution, param_ty) {
            let actual_kind = supported_guard_scalar_expr(
                module,
                resolution,
                typeck,
                signatures,
                body,
                local_types,
                arm_pattern,
                expr_id,
            )?;
            if actual_kind != expected_kind {
                return None;
            }
        } else {
            if !supported_guard_value_expr_as_type(
                module,
                resolution,
                typeck,
                signatures,
                body,
                local_types,
                arm_pattern,
                expr_id,
                param_ty,
            ) {
                return None;
            }
        }
    }
    Some((params, ret.as_ref().clone()))
}

pub(crate) fn guard_call_arg_expr(arg: &hir::CallArg) -> hir::ExprId {
    match arg {
        hir::CallArg::Positional(expr_id) => *expr_id,
        hir::CallArg::Named { value, .. } => *value,
    }
}
