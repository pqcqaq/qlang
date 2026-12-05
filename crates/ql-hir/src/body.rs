use crate::ids::{BlockId, ExprId, LocalId, PatternId, StmtId, TypeId};
use ql_ast::{BinaryOp, Path, UnaryOp};
use ql_span::Span;

use crate::node::ArrayLen;

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub span: Span,
    pub statements: Vec<StmtId>,
    pub tail: Option<ExprId>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stmt {
    pub span: Span,
    pub kind: StmtKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum StmtKind {
    Let {
        mutable: bool,
        pattern: PatternId,
        ty: Option<TypeId>,
        value: ExprId,
    },
    Return(Option<ExprId>),
    Defer(ExprId),
    Break,
    Continue,
    While {
        condition: ExprId,
        body: BlockId,
    },
    Loop {
        body: BlockId,
    },
    For {
        is_await: bool,
        pattern: PatternId,
        iterable: ExprId,
        body: BlockId,
    },
    Expr {
        expr: ExprId,
        terminated: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pattern {
    pub span: Span,
    pub kind: PatternKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PatternKind {
    Binding(LocalId),
    Tuple(Vec<PatternId>),
    Array(Vec<PatternId>),
    Path(Path),
    TupleStruct {
        path: Path,
        items: Vec<PatternId>,
    },
    Struct {
        path: Path,
        fields: Vec<PatternField>,
        has_rest: bool,
    },
    Integer(String),
    String(String),
    Bool(bool),
    NoneLiteral,
    Wildcard,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatternField {
    pub name: String,
    pub name_span: Span,
    pub pattern: PatternId,
    pub is_shorthand: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Expr {
    pub span: Span,
    pub kind: ExprKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ExprKind {
    Name(String),
    Integer(String),
    String {
        value: String,
        is_format: bool,
    },
    Bool(bool),
    NoneLiteral,
    Tuple(Vec<ExprId>),
    Array(Vec<ExprId>),
    RepeatArray {
        value: ExprId,
        len: ArrayLen,
        len_span: Span,
    },
    Block(BlockId),
    Unsafe(BlockId),
    /// `go f(args)`：操作数是一次调用表达式（C-01）。语句式/句柄式的区分在 typeck
    /// 按使用位置决定，HIR 只保留“这里有一次异步入队”。
    Go(ExprId),
    /// `scope { ... }`：显式 nursery 块（C-07），块退出时统一 join 挂靠任务。
    Scope(BlockId),
    If {
        condition: ExprId,
        then_branch: BlockId,
        else_branch: Option<ExprId>,
    },
    Match {
        value: ExprId,
        arms: Vec<MatchArm>,
    },
    Closure {
        is_move: bool,
        params: Vec<LocalId>,
        body: ExprId,
    },
    Call {
        callee: ExprId,
        args: Vec<CallArg>,
    },
    Member {
        object: ExprId,
        field: String,
        field_span: Span,
    },
    Bracket {
        target: ExprId,
        items: Vec<ExprId>,
    },
    StructLiteral {
        path: Path,
        fields: Vec<StructLiteralField>,
    },
    Binary {
        left: ExprId,
        op: BinaryOp,
        right: ExprId,
    },
    Unary {
        op: UnaryOp,
        expr: ExprId,
    },
    Question(ExprId),
    Cast {
        expr: ExprId,
        ty: TypeId,
    },
    /// `sizeof(T)` / `alignof(T)`: a compile-time `Int` constant.
    ///
    /// Carries the type it asks about, so the value can be folded wherever the
    /// ABI layout of that type is known (the backend) instead of becoming a
    /// runtime call.
    SizeOf {
        ty: TypeId,
        is_align: bool,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct MatchArm {
    pub pattern: PatternId,
    pub guard: Option<ExprId>,
    pub body: ExprId,
}

#[derive(Clone, Debug, PartialEq)]
pub enum CallArg {
    Positional(ExprId),
    Named {
        name: String,
        name_span: Span,
        value: ExprId,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct StructLiteralField {
    pub name: String,
    pub name_span: Span,
    pub value: ExprId,
    pub is_shorthand: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Local {
    pub name: String,
    pub span: Span,
    pub ty: Option<TypeId>,
}
