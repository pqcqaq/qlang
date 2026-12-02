use crate::ids::{BasicBlockId, CleanupId, LocalId, ScopeId, StatementId};
use ql_hir::{ExprId, PatternId};
use ql_span::Span;

use crate::operand::{Operand, Place, Rvalue};

#[derive(Clone, Debug, PartialEq)]
pub struct LocalDecl {
    pub name: String,
    pub span: Span,
    pub mutable: bool,
    pub kind: LocalKind,
    pub origin: LocalOrigin,
    pub scope: ScopeId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LocalKind {
    Return,
    Param,
    Binding,
    Temp,
    /// The body-local view of a module-level `static` that has storage.
    ///
    /// A static with storage is a place, but its address is a module global
    /// instead of a stack slot, so it has no `alloca`, is never
    /// `storage_live`/`storage_dead`, and is not owned by the scope it is
    /// first touched in. It keeps the item so codegen can name the global.
    Static {
        item: ql_hir::ItemId,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LocalOrigin {
    ReturnSlot,
    Receiver,
    Param { index: usize },
    Binding(ql_hir::LocalId),
    Temp { ordinal: usize },
}

#[derive(Clone, Debug, PartialEq)]
pub struct BasicBlock {
    pub span: Span,
    pub statements: Vec<StatementId>,
    pub terminator: Terminator,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Statement {
    pub span: Span,
    pub kind: StatementKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum StatementKind {
    Assign {
        place: Place,
        value: Rvalue,
    },
    BindPattern {
        pattern: PatternId,
        source: Operand,
        mutable: bool,
    },
    Eval {
        value: Rvalue,
    },
    StorageLive {
        local: LocalId,
    },
    StorageDead {
        local: LocalId,
    },
    RegisterCleanup {
        cleanup: CleanupId,
    },
    RunCleanup {
        cleanup: CleanupId,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Terminator {
    pub span: Span,
    pub kind: TerminatorKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TerminatorKind {
    Goto {
        target: BasicBlockId,
    },
    Branch {
        condition: Operand,
        then_target: BasicBlockId,
        else_target: BasicBlockId,
    },
    Match {
        scrutinee: Operand,
        arms: Vec<MatchArmTarget>,
        else_target: BasicBlockId,
    },
    ForLoop {
        iterable: Operand,
        item_local: LocalId,
        is_await: bool,
        body_target: BasicBlockId,
        exit_target: BasicBlockId,
    },
    /// Reads the success payload out of a fallible value and leaves the error payload
    /// for the failure edge, which the caller turns into an early return.
    ///
    /// The operator is its own terminator because it is a branch: the success edge
    /// keeps going, the failure edge leaves the function through the ordinary scope
    /// exit sequence, and a lifted value never comes back.
    Question {
        value: Operand,
        success_variant: usize,
        /// Local that receives the success payload on the success edge.
        success_local: LocalId,
        /// The error variant the failure edge matches, when the enum carries one.
        error_variant: Option<usize>,
        /// Local that receives the error payload on the failure edge, when the
        /// fallible enum carries one.
        error_local: Option<LocalId>,
        success_target: BasicBlockId,
        error_target: BasicBlockId,
    },
    Return,
    Terminate,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MatchArmTarget {
    pub pattern: PatternId,
    pub guard: Option<ExprId>,
    pub target: BasicBlockId,
}
