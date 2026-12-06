use crate::ids::{CleanupId, LocalId, ScopeId};
use crate::Place;
use ql_hir::ExprId;
use ql_span::Span;
use ql_typeck::Ty;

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
    /// 该作用域是否是 fiber 任务的 nursery（C-06/C-07）。
    ///
    /// 函数体根作用域在体内出现 `go`/`scope` 时成为隐式 nursery；显式
    /// `scope { ... }` 块自身是显式 nursery。进入时调用 `qlrt_scope_enter`，
    /// 退出前按登记顺序 join 并释放挂靠任务（`qlrt_scope_exit`），且 join 必须
    /// 早于本作用域的 `defer`/析构，避免任务还在引用即将销毁的值。
    pub nursery: bool,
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
    /// The destructor of the value at a projected place, run inline by the
    /// assignment that overwrites it.
    ///
    /// Unlike [`CleanupKind::Drop`], the place may carry field or element
    /// projections: `slot.leaf = ...` overwrites one field, not a whole local.
    /// The cleanup is not registered on any scope; the assignment emits one
    /// `RunCleanup` right before the store, so it runs exactly once on every
    /// path that reaches the store. The type travels with the cleanup because a
    /// projected place has no drop flag or drop-type entry of its own.
    DropPlace {
        place: Place,
        ty: Ty,
    },
}
