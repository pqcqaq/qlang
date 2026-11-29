use crate::ids::ScopeId;
use ql_diagnostics::Diagnostic;
use ql_hir::{BlockId, ExprId, FunctionRef, ItemId, PatternId, TypeId};
use ql_span::Span;
use std::collections::{HashMap, HashSet};

use crate::graph::{ScopeGraph, ScopeKind};
use crate::resolution::{TypeResolution, ValueResolution};

/// Result of the Phase 2 name-resolution pass.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResolutionMap {
    pub diagnostics: Vec<Diagnostic>,
    pub scopes: ScopeGraph,
    pub(crate) value_paths: HashMap<ExprId, ValueResolution>,
    pub(crate) type_paths: HashMap<TypeId, TypeResolution>,
    pub(crate) pattern_paths: HashMap<PatternId, ValueResolution>,
    pub(crate) struct_literal_paths: HashMap<ExprId, TypeResolution>,
    pub(crate) block_scopes: HashMap<BlockId, ScopeId>,
    pub(crate) expr_scopes: HashMap<ExprId, ScopeId>,
    pub(crate) pattern_scopes: HashMap<PatternId, ScopeId>,
    pub(crate) type_scopes: HashMap<TypeId, ScopeId>,
    pub(crate) item_scopes: HashMap<ItemId, ScopeId>,
    pub(crate) function_scopes: HashMap<Span, ScopeId>,
    pub(crate) async_function_scopes: HashSet<ScopeId>,
    pub(crate) overload_candidates: HashMap<ExprId, Vec<FunctionRef>>,
}

impl ResolutionMap {
    /// Return the resolved root binding for an expression-path use.
    ///
    /// This is intentionally conservative today: for `self.value` or `Command.Retry`,
    /// the stored resolution points at the root name (`self`, `Command`) instead of
    /// claiming that the full member path has already been semantically validated.
    pub fn expr_resolution(&self, expr_id: ExprId) -> Option<&ValueResolution> {
        self.value_paths.get(&expr_id)
    }

    /// Return the resolved root binding for a named type expression.
    pub fn type_resolution(&self, type_id: TypeId) -> Option<&TypeResolution> {
        self.type_paths.get(&type_id)
    }

    /// Return the resolved root binding for a pattern path such as `Command.Retry(...)`.
    pub fn pattern_resolution(&self, pattern_id: PatternId) -> Option<&ValueResolution> {
        self.pattern_paths.get(&pattern_id)
    }

    /// Return the resolved root type for a struct literal such as `User { ... }`.
    pub fn struct_literal_resolution(&self, expr_id: ExprId) -> Option<&TypeResolution> {
        self.struct_literal_paths.get(&expr_id)
    }

    pub fn block_scope(&self, block_id: BlockId) -> Option<ScopeId> {
        self.block_scopes.get(&block_id).copied()
    }

    pub fn expr_scope(&self, expr_id: ExprId) -> Option<ScopeId> {
        self.expr_scopes.get(&expr_id).copied()
    }

    pub fn pattern_scope(&self, pattern_id: PatternId) -> Option<ScopeId> {
        self.pattern_scopes.get(&pattern_id).copied()
    }

    pub fn type_scope(&self, type_id: TypeId) -> Option<ScopeId> {
        self.type_scopes.get(&type_id).copied()
    }

    /// Return the item-local scope allocated while resolving one top-level item.
    pub fn item_scope(&self, item_id: ItemId) -> Option<ScopeId> {
        self.item_scopes.get(&item_id).copied()
    }

    /// Return the function-local scope allocated while resolving one function or method body/signature.
    pub fn function_scope(&self, span: Span) -> Option<ScopeId> {
        self.function_scopes.get(&span).copied()
    }

    /// Return whether `scope_id` is enclosed by an `async fn` scope.
    pub fn scope_is_in_async_function(&self, scope_id: ScopeId) -> bool {
        let mut next = Some(scope_id);
        while let Some(current) = next {
            if self.async_function_scopes.contains(&current) {
                return true;
            }
            let scope = self.scopes.scope(current);
            if matches!(scope.kind, ScopeKind::Closure) {
                return false;
            }
            next = scope.parent;
        }
        false
    }

    /// Return whether the expression is enclosed by an `async fn`.
    pub fn expr_is_in_async_function(&self, expr_id: ExprId) -> bool {
        self.expr_scope(expr_id)
            .map(|scope| self.scope_is_in_async_function(scope))
            .unwrap_or(false)
    }

    /// Return every function declaration that shares the name written at `expr_id`.
    ///
    /// The value resolution of such an expression still points at one of the
    /// declarations, so code that does not care about overloading keeps working.
    /// The list is only present when the name is bound to more than one function
    /// declaration in the same scope.
    pub fn overload_candidates(&self, expr_id: ExprId) -> Option<&[FunctionRef]> {
        self.overload_candidates.get(&expr_id).map(Vec::as_slice)
    }
}
