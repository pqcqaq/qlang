use ql_mir::LocalId;
use ql_span::Span;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MoveInfo {
    pub certainty: MoveCertainty,
    pub origins: Vec<MoveOrigin>,
    pub path_moves: Vec<PathMoveInfo>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MoveCertainty {
    Definite,
    Maybe,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum MovePathSegment {
    Field(String),
    TupleIndex(usize),
    ArrayIndex(usize),
    DynamicArrayIndexLocal(LocalId),
    DynamicArrayIndexPath {
        local: LocalId,
        path: Vec<MovePathSegment>,
    },
    DynamicArrayIndex,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathMoveInfo {
    pub path: Vec<MovePathSegment>,
    pub certainty: MoveCertainty,
    pub origins: Vec<MoveOrigin>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MoveOrigin {
    pub span: Span,
    pub reason: MoveReason,
    pub path: Vec<MovePathSegment>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum MoveReason {
    MoveSelfMethod {
        method_name: String,
    },
    MoveClosureCapture,
    AwaitTaskHandle,
    SpawnTaskHandle,
    CallTaskHandleArgument,
    ReturnTaskHandle,
    // `Task[T]` 是仿射句柄：join / cancel 与「恰好消费一次」语义一致，
    // 消费接收者占位（T-01/T-03）。消费后同一路径的再读就是 use-after-move。
    TaskHandleJoin,
    TaskHandleCancel,
    /// `try_join` 未完成时走脱管分支，句柄的所有权交给运行时（T-04/A-03）。
    TaskHandleDetach,
    // A type with a Drop implementation is not copyable, so reading one of
    // its values by value moves it out of the local that held it.
    MoveDroppableValue,
}
