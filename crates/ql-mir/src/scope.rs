use crate::Place;
use crate::ids::{BasicBlockId, CleanupId, LocalId, ScopeId};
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
    /// Destructors that only run when control flow *leaves* the scope early, as
    /// opposed to the end of the scope's own body.
    ///
    /// A `for` loop over an iterable that owns its elements consumes one element
    /// per iteration; the elements it never reached are still owned by the
    /// iterable when the loop is abandoned by `break` or `return`. Those
    /// remaining elements are destroyed here, after the loop item's destructor
    /// and before the scope's `StorageDead`. The normal body end does not run
    /// them: reaching it means every element was consumed.
    pub remainder_drops: Vec<CleanupId>,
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
    /// The destructor of one owning leaf of a local tracked per leaf, run when
    /// the scope exits and the leaf is still present.
    ///
    /// A local like `Pair { first: Leaf, second: Leaf }` is not destroyed by one
    /// call: each leaf has its own drop flag, and moving one field out clears
    /// only that leaf's flag. The scope registers one of these per leaf and the
    /// backend runs it behind `flag`, exactly like [`CleanupKind::Drop`] runs a
    /// whole-value destructor behind the local's flag.
    DropPart {
        place: Place,
        ty: Ty,
        flag: LocalId,
    },
    /// The destructors of the elements a `for` loop's iterable still owns when
    /// the loop is abandoned early.
    ///
    /// A loop over an iterable that owns its elements takes ownership of the
    /// whole iterable at entry: it clears the iterable's drop flag so the scope
    /// exit will not destroy the elements a second time, copies one element out
    /// per iteration into the loop item, and destroys the ones it never reached
    /// through this cleanup on every path that leaves the loop early. The
    /// cleanup is registered on the loop scope's `remainder_drops`, so the
    /// normal end of the loop body does not run it.
    ///
    /// `index_block` is the loop header block: the backend keeps the current
    /// iteration index in a slot named after it, which tells the cleanup where
    /// the unconsumed elements start.
    DropRemaining {
        place: Place,
        element_ty: Ty,
        index_block: BasicBlockId,
    },
}
