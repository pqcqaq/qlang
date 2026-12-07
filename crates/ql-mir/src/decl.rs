use crate::ids::{BasicBlockId, CleanupId, LocalId, ScopeId, StatementId};
use ql_hir::{ExprId, PatternId};
use ql_span::Span;

use crate::operand::{CallArgument, Operand, Place, Rvalue};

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
    Param {
        index: usize,
    },
    /// A parameter of the enclosing function, bound inside a closure body.
    ///
    /// `index` is the parameter index in the enclosing function, so a nested
    /// closure that captures the binding again forwards the same index.
    /// `position` is this capture's position in the closure's lowered
    /// signature, which is where its type comes from.
    CapturedParam {
        index: usize,
        position: usize,
    },
    Binding(ql_hir::LocalId),
    Temp {
        ordinal: usize,
    },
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
    /// 语句式 `go f(args);`：任务挂到最内层 nursery，结果由运行时丢弃（C-04）。
    ///
    /// 与句柄式的区别只在结果是否被接收，这里单独成一条语句，后端直接调用
    /// `qlrt_scope_spawn`，不会退化成同步调用（E-01）。
    TaskSpawnScope {
        callee: Operand,
        args: Vec<CallArgument>,
        type_arguments: Vec<ql_typeck::Ty>,
        length_arguments: Vec<ql_typeck::TyArrayLen>,
        /// 任务返回类型；语句式 go 丢弃它，但后端仍需要它的尺寸来分配
        /// 结果缓冲区（`qlrt_scope_spawn` 的 `out_size` 参数）。
        result_ty: ql_typeck::Ty,
    },
    /// `t.join()`：阻塞等待任务完成，读回结果并释放句柄（T-02/T-03）。
    ///
    /// `qlrt_task_join` 只返回结果缓冲区指针，不释放句柄；本语句在同一个
    /// 语句里紧接着调用 `qlrt_task_free`，因此不额外引入“未释放句柄”的
    /// 中间状态，也不需要在 MIR 里保存裸指针临时量。
    TaskJoin {
        task: Operand,
        /// 结果落点；任务返回 `void` 时为 `None`（只 join + free）。
        result: Option<Place>,
    },
    /// `t.cancel()`：置取消标志，并把任务转后台（T-04/A-03）。
    TaskCancel {
        task: Operand,
    },
    /// `t.try_join()` 的非阻塞查询：只读任务是否已结束，不消费句柄
    /// （`qlrt_task_try_join`，T-04）。真正的消费由后续 join/detach 分支完成。
    TaskTryJoin {
        task: Operand,
        /// 查询结果（`Bool`）：任务是否已结束。
        ready: Place,
        /// `Option[T]` 的落点；结果被丢弃时是 `None`，此时不材料化枚举值
        /// （单文件程序里没有 `Option` 的枚举声明，无法构造它的值）。
        result: Option<Place>,
        /// 结果类型 `Option[T]`；codegen 据此解析枚举布局并材料化值。
        result_ty: ql_typeck::Ty,
    },
    /// 把已完成或未完成的任务转后台：所有权交给运行时，结果丢弃，
    /// 任务结束后由运行时释放记录、栈与结果缓冲（T-04/A-03/detach）。
    TaskDetach {
        task: Operand,
    },
    /// `t.check_cancelled()`：读取任务的取消标志（T-05）。
    TaskCheckCancelled {
        task: Operand,
        result: Place,
    },
    /// 进入一个 nursery：`qlrt_scope_enter()` 并把返回的 `QlScope *` 存起来，
    /// 供配对的 [`StatementKind::ScopeExit`] 使用。
    ScopeEnter {
        scope: ScopeId,
    },
    /// 退出 nursery：`qlrt_scope_exit(scope)`，运行时按 spawn 顺序 join 全部
    /// 挂靠任务再释放（C-06/C-07）。
    ScopeExit {
        scope: ScopeId,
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
        /// The block that falls into this loop, so analyses can tell the entry
        /// edge apart from the loop's own back edges.
        preheader: BasicBlockId,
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
