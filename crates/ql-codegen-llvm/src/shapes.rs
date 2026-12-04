//! The controlled shapes the backend agrees to lower: closures, loops, matches, guards.

use ql_hir::ItemId;
use ql_hir::{self as hir};
use ql_mir::{self as mir};
use ql_mir::{Constant, Operand, Place};
use ql_resolve::BuiltinType;
use ql_typeck::{Ty, TyArrayLen};

use crate::layout::LoweredValue;
use crate::naming::is_void_ty;

#[derive(Clone, Debug)]
pub(crate) struct GuardBindingValue {
    pub(crate) local: hir::LocalId,
    pub(crate) value: LoweredValue,
}

#[derive(Clone, Debug)]
pub(crate) enum CleanupCapturingClosureBindingValue {
    Direct(mir::ClosureId),
    IfBranch {
        condition: Option<LoweredValue>,
        then_closure: mir::ClosureId,
        else_closure: mir::ClosureId,
    },
    TaggedMatch {
        tag: Option<LoweredValue>,
        closures: Vec<mir::ClosureId>,
    },
    BoolMatch {
        scrutinee: Option<LoweredValue>,
        true_closure: mir::ClosureId,
        false_closure: mir::ClosureId,
    },
    IntegerMatch {
        scrutinee: Option<LoweredValue>,
        arms: Vec<CleanupIntegerCapturingClosureMatchArm>,
        fallback_closure: mir::ClosureId,
    },
}

impl CleanupCapturingClosureBindingValue {
    pub(crate) fn direct_closure_id(&self) -> Option<mir::ClosureId> {
        match self {
            Self::Direct(closure_id) => Some(*closure_id),
            Self::IfBranch { .. }
            | Self::TaggedMatch { .. }
            | Self::BoolMatch { .. }
            | Self::IntegerMatch { .. } => None,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct CleanupIntegerCapturingClosureMatchArm {
    pub(crate) value: String,
    pub(crate) closure_id: mir::ClosureId,
}

#[derive(Clone, Debug)]
pub(crate) struct CleanupCapturingClosureBinding {
    pub(crate) local: hir::LocalId,
    pub(crate) value: CleanupCapturingClosureBindingValue,
}

impl CleanupCapturingClosureBinding {
    pub(crate) fn direct(local: hir::LocalId, closure_id: mir::ClosureId) -> Self {
        Self {
            local,
            value: CleanupCapturingClosureBindingValue::Direct(closure_id),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct CleanupCapturingClosureAssignment {
    pub(crate) local: hir::LocalId,
    pub(crate) closure_id: mir::ClosureId,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct SupportedCleanupSharedLocalIfBinding {
    pub(crate) target_local: hir::LocalId,
    pub(crate) condition_expr: hir::ExprId,
    pub(crate) then_branch: hir::BlockId,
    pub(crate) else_expr: hir::ExprId,
    pub(crate) then_closure: mir::ClosureId,
    pub(crate) else_closure: mir::ClosureId,
}

#[derive(Clone, Debug)]
pub(crate) enum SupportedCleanupSharedLocalMatchBinding {
    Tagged {
        target_local: hir::LocalId,
        expr_id: hir::ExprId,
        closures: Vec<mir::ClosureId>,
    },
    Bool {
        target_local: hir::LocalId,
        expr_id: hir::ExprId,
        true_closure: mir::ClosureId,
        false_closure: mir::ClosureId,
    },
    Integer {
        target_local: hir::LocalId,
        expr_id: hir::ExprId,
        arms: Vec<CleanupIntegerCapturingClosureMatchArm>,
        fallback_closure: mir::ClosureId,
    },
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum CleanupDirectCapturingClosureExpr {
    Direct(mir::ClosureId),
    Assignment(CleanupCapturingClosureAssignment),
}

impl CleanupDirectCapturingClosureExpr {
    pub(crate) fn closure_id(self) -> mir::ClosureId {
        match self {
            Self::Direct(closure_id) => closure_id,
            Self::Assignment(binding) => binding.closure_id,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct SupportedForLoopLowering {
    pub(crate) iterable_root: SupportedForLoopIterableRoot,
    pub(crate) item_local: mir::LocalId,
    pub(crate) element_ty: Ty,
    pub(crate) item_ty: Ty,
    pub(crate) auto_await_task_elements: bool,
    pub(crate) iterable_kind: SupportedForLoopIterableKind,
    /// Fixed length for the `Array` and `Tuple` kinds; always `0` for `String`,
    /// whose length is a runtime value read from the iterable each iteration.
    pub(crate) iterable_len: usize,
    pub(crate) body_target: mir::BasicBlockId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SupportedForLoopIterableKind {
    Array,
    Tuple,
    String,
}

#[derive(Clone, Debug)]
pub(crate) enum SupportedForLoopIterableRoot {
    Place(Place),
    Item(ItemId),
    /// A literal root, e.g. `for byte in "abc"`: MIR keeps the literal as an
    /// operand instead of materializing a temporary place for it.
    Constant(Constant),
}

pub(crate) fn cleanup_for_iterable_shape(
    ty: &Ty,
) -> Option<(SupportedForLoopIterableKind, Ty, usize)> {
    match ty {
        // A `String` is a runtime-length byte buffer: the length is read from the
        // value, so the `usize` here is unused (see `SupportedForLoopIterableKind::String`).
        Ty::Builtin(BuiltinType::String) => Some((
            SupportedForLoopIterableKind::String,
            Ty::Builtin(BuiltinType::Int),
            0,
        )),
        Ty::Array { element, len } if !is_void_ty(element.as_ref()) => Some((
            SupportedForLoopIterableKind::Array,
            element.as_ref().clone(),
            known_array_len(len)?,
        )),
        Ty::Tuple(items)
            if !items.is_empty()
                && !items.iter().any(is_void_ty)
                && items.iter().skip(1).all(|item| {
                    item.compatible_with(&items[0]) && items[0].compatible_with(item)
                }) =>
        {
            Some((
                SupportedForLoopIterableKind::Tuple,
                items[0].clone(),
                items.len(),
            ))
        }
        _ => None,
    }
}

pub(crate) fn known_array_len(len: &TyArrayLen) -> Option<usize> {
    len.as_known()
}

#[derive(Clone, Debug)]
pub(crate) enum SupportedMatchLowering {
    Bool {
        true_target: mir::BasicBlockId,
        false_target: mir::BasicBlockId,
    },
    GuardOnly {
        arms: Vec<SupportedGuardOnlyMatchArm>,
        fallback_target: mir::BasicBlockId,
    },
    BoolGuarded {
        arms: Vec<SupportedBoolMatchArm>,
        fallback_target: mir::BasicBlockId,
    },
    Integer {
        arms: Vec<SupportedIntegerMatchArm>,
        fallback_target: mir::BasicBlockId,
    },
    IntegerGuarded {
        arms: Vec<SupportedGuardedIntegerMatchArm>,
        fallback_target: mir::BasicBlockId,
    },
    String {
        arms: Vec<SupportedStringMatchArm>,
        fallback_target: mir::BasicBlockId,
    },
    StringGuarded {
        arms: Vec<SupportedGuardedStringMatchArm>,
        fallback_target: mir::BasicBlockId,
    },
    Enum {
        arms: Vec<SupportedEnumMatchArm>,
        fallback_target: mir::BasicBlockId,
    },
    /// Arms whose patterns destructure an aggregate (struct, tuple, fixed array, or
    /// enum payload) while testing literal sub-patterns. Unlike `GuardOnly`, the
    /// dispatch compares matched field values instead of always taking the arm.
    Destructure {
        arms: Vec<SupportedDestructureMatchArm>,
        fallback_target: mir::BasicBlockId,
    },
}

#[derive(Clone, Debug)]
pub(crate) struct SupportedGuardOnlyMatchArm {
    pub(crate) pattern: hir::PatternId,
    pub(crate) guard: SupportedBoolGuard,
    pub(crate) target: mir::BasicBlockId,
}

#[derive(Clone, Debug)]
pub(crate) struct SupportedBoolMatchArm {
    pub(crate) pattern: SupportedBoolMatchPattern,
    pub(crate) binding_local: Option<hir::LocalId>,
    pub(crate) guard: SupportedBoolGuard,
    pub(crate) target: mir::BasicBlockId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SupportedBoolMatchPattern {
    True,
    False,
    CatchAll,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SupportedBoolGuard {
    Always,
    Dynamic(hir::ExprId),
}

#[derive(Clone, Debug)]
pub(crate) struct SupportedIntegerMatchArm {
    pub(crate) value: String,
    pub(crate) target: mir::BasicBlockId,
}

#[derive(Clone, Debug)]
pub(crate) struct SupportedGuardedIntegerMatchArm {
    pub(crate) pattern: SupportedIntegerMatchPattern,
    pub(crate) binding_local: Option<hir::LocalId>,
    pub(crate) guard: SupportedBoolGuard,
    pub(crate) target: mir::BasicBlockId,
}

#[derive(Clone, Debug)]
pub(crate) enum SupportedIntegerMatchPattern {
    Literal(String),
    CatchAll,
}

#[derive(Clone, Debug)]
pub(crate) struct SupportedStringMatchArm {
    pub(crate) value: String,
    pub(crate) target: mir::BasicBlockId,
}

#[derive(Clone, Debug)]
pub(crate) struct SupportedGuardedStringMatchArm {
    pub(crate) pattern: SupportedStringMatchPattern,
    pub(crate) binding_local: Option<hir::LocalId>,
    pub(crate) guard: SupportedBoolGuard,
    pub(crate) target: mir::BasicBlockId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SupportedStringMatchPattern {
    Literal(String),
    CatchAll,
}

/// One arm of a `Destructure` match: the pattern is tested field by field against
/// the scrutinee, and the arm target block binds the matched fields.
#[derive(Clone, Debug)]
pub(crate) struct SupportedDestructureMatchArm {
    pub(crate) pattern: hir::PatternId,
    pub(crate) guard: SupportedBoolGuard,
    pub(crate) target: mir::BasicBlockId,
}

#[derive(Clone, Debug)]
pub(crate) struct SupportedEnumMatchArm {
    pub(crate) variant_index: Option<usize>,
    /// The arm's payload tests a nested enum variant, so dispatch compares the
    /// payload tags with the pattern instead of the arm's own variant tag alone.
    pub(crate) nested_pattern: bool,
    pub(crate) pattern: hir::PatternId,
    pub(crate) guard: SupportedBoolGuard,
    pub(crate) target: mir::BasicBlockId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SupportedOrdinaryCapturingClosureCall {
    Branch {
        condition: Operand,
        then_closure: mir::ClosureId,
        else_closure: mir::ClosureId,
    },
    BoolMatch {
        scrutinee: Operand,
        true_closure: mir::ClosureId,
        false_closure: mir::ClosureId,
    },
    IntegerMatch {
        scrutinee: Operand,
        arms: Vec<SupportedOrdinaryIntegerCapturingClosureCallArm>,
        fallback_closure: mir::ClosureId,
    },
    StringMatch {
        scrutinee: Operand,
        arms: Vec<SupportedOrdinaryStringCapturingClosureCallArm>,
        fallback_closure: mir::ClosureId,
    },
    StringGuardedMatch {
        scrutinee: Operand,
        arms: Vec<SupportedOrdinaryGuardedStringCapturingClosureCallArm>,
        fallback_closure: mir::ClosureId,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SupportedOrdinaryIntegerCapturingClosureCallArm {
    pub(crate) value: String,
    pub(crate) closure_id: mir::ClosureId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SupportedOrdinaryStringCapturingClosureCallArm {
    pub(crate) value: String,
    pub(crate) closure_id: mir::ClosureId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SupportedOrdinaryGuardedStringCapturingClosureCallArm {
    pub(crate) pattern: SupportedStringMatchPattern,
    pub(crate) binding_local: Option<hir::LocalId>,
    pub(crate) guard: SupportedBoolGuard,
    pub(crate) closure_id: mir::ClosureId,
}
