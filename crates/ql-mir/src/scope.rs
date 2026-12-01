use crate::ids::{CleanupId, LocalId, ScopeId};
use ql_hir::ExprId;
use ql_span::Span;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MirScope {
    pub span: Span,
    pub kind: ScopeKind,
    pub parent: Option<ScopeId>,
    pub locals: Vec<LocalId>,
    pub cleanups: Vec<CleanupId>,
    /// Automatic destructor calls of this scope, in declaration order. They run
    /// after every `defer` of the scope and before its `StorageDead`, so a
    /// cleanup always observes the scope's values intact.
    pub drops: Vec<CleanupId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopeKind {
    Function,
    Block,
    UnsafeBlock,
    MatchArm,
    ForLoop,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CleanupAction {
    pub span: Span,
    pub scope: ScopeId,
    pub kind: CleanupKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum CleanupKind {
    Defer {
        expr: ExprId,
    },
    /// The automatic destructor of one local that carries a `Drop`
    /// implementation, reached through the type's `MethodTarget` rather than
    /// through name lookup.
    Drop {
        local: LocalId,
    },
}
