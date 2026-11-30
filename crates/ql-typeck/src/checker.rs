use std::collections::{HashMap, HashSet};

use ql_diagnostics::Diagnostic;
use ql_hir::{ExprId, FunctionRef, ItemId, LocalId, Module, PatternId};
use ql_resolve::ResolutionMap;

use crate::{duplicates, typing};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FieldTarget {
    pub item_id: ItemId,
    pub field_index: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MethodTarget {
    pub item_id: ItemId,
    pub method_index: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MemberTarget {
    Field(FieldTarget),
    Method(MethodTarget),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TypeckResult {
    diagnostics: Vec<Diagnostic>,
    expr_types: HashMap<ExprId, crate::Ty>,
    pattern_types: HashMap<PatternId, crate::Ty>,
    local_types: HashMap<LocalId, crate::Ty>,
    member_targets: HashMap<ExprId, MemberTarget>,
    call_targets: HashMap<ExprId, FunctionRef>,
    nonexhaustive_matches: HashSet<ExprId>,
}

impl TypeckResult {
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    pub fn into_diagnostics(self) -> Vec<Diagnostic> {
        self.diagnostics
    }

    pub fn expr_ty(&self, expr_id: ExprId) -> Option<&crate::Ty> {
        self.expr_types.get(&expr_id)
    }

    pub fn pattern_ty(&self, pattern_id: PatternId) -> Option<&crate::Ty> {
        self.pattern_types.get(&pattern_id)
    }

    pub fn local_ty(&self, local_id: LocalId) -> Option<&crate::Ty> {
        self.local_types.get(&local_id)
    }

    pub fn member_target(&self, expr_id: ExprId) -> Option<MemberTarget> {
        self.member_targets.get(&expr_id).copied()
    }

    /// Return the overload candidate chosen for a call whose callee names an
    /// overloaded function, so later phases call the selected declaration.
    pub fn call_target(&self, callee: ExprId) -> Option<FunctionRef> {
        self.call_targets.get(&callee).copied()
    }

    /// Iterate every call whose callee names an overloaded function together
    /// with the declaration the type checker selected for it.
    pub fn call_targets(&self) -> impl Iterator<Item = (ExprId, FunctionRef)> + '_ {
        self.call_targets
            .iter()
            .map(|(&callee, &function)| (callee, function))
    }

    /// Reports whether a `match` was already diagnosed as non-exhaustive, so later stages can
    /// keep a fallthrough from reading a value that no arm produced.
    pub fn match_is_nonexhaustive(&self, expr_id: ExprId) -> bool {
        self.nonexhaustive_matches.contains(&expr_id)
    }
}

/// Run the current Phase 2 semantic checks over lowered HIR plus name-resolution data.
pub fn check_module(module: &Module, resolution: &ResolutionMap) -> Vec<Diagnostic> {
    analyze_module(module, resolution).into_diagnostics()
}

/// Run duplicate and first-pass typing checks and preserve queryable semantic results.
pub fn analyze_module(module: &Module, resolution: &ResolutionMap) -> TypeckResult {
    let typing = typing::analyze_module(module, resolution);
    let mut diagnostics = duplicates::check_module(module);
    diagnostics.extend(typing.diagnostics);

    TypeckResult {
        diagnostics,
        expr_types: typing.expr_types,
        pattern_types: typing.pattern_types,
        local_types: typing.local_types,
        member_targets: typing.member_targets,
        call_targets: typing.call_targets,
        nonexhaustive_matches: typing.nonexhaustive_matches,
    }
}
