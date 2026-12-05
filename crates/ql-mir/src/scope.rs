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
}
