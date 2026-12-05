use ql_span::Span;

use crate::path::Path;
use crate::pattern::{ClosureParam, Pattern};
use crate::stmt::Block;
use crate::types::TypeExpr;

/// Expression nodes preserved by the AST before HIR lowering.
#[derive(Clone, Debug, PartialEq)]
pub struct Expr {
    pub span: Span,
    pub kind: ExprKind,
}

impl Expr {
    pub const fn new(span: Span, kind: ExprKind) -> Self {
        Self { span, kind }
    }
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
    Tuple(Vec<Expr>),
    Array(Vec<Expr>),
    RepeatArray {
        value: Box<Expr>,
        len: String,
        len_span: Span,
    },
    Block(Block),
    Unsafe(Block),
    /// `go f(args)`：把一次调用作为任务入队（S1 并发表面，见 docs/design/concurrency.md C-01）。
    ///
    /// 操作数只能是调用表达式（parser 已校验），因为任务入口必须是有确定
    /// 签名的调用；句柄式与语句式的区分留给 typeck（由使用位置决定）。
    Go(Box<Expr>),
    /// `scope { ... }`：显式 nursery 作用域，块退出时统一 join 其中挂靠的任务（C-07）。
    ///
    /// 复用块结构，因此它可以有尾值、可以嵌套，和普通块的书写形式一致。
    Scope(Block),
    If {
        condition: Box<Expr>,
        then_branch: Block,
        else_branch: Option<Box<Expr>>,
    },
    Match {
        value: Box<Expr>,
        arms: Vec<MatchArm>,
    },
    Closure {
        is_move: bool,
        params: Vec<ClosureParam>,
        body: Box<Expr>,
    },
    Call {
        callee: Box<Expr>,
        args: Vec<CallArg>,
    },
    Member {
        object: Box<Expr>,
        field: String,
        field_span: Span,
    },
    Bracket {
        target: Box<Expr>,
        items: Vec<Expr>,
    },
    StructLiteral {
        path: Path,
        fields: Vec<StructLiteralField>,
    },
    Binary {
        left: Box<Expr>,
        op: BinaryOp,
        right: Box<Expr>,
    },
    Unary {
        op: UnaryOp,
        expr: Box<Expr>,
    },
    Question(Box<Expr>),
    Cast {
        expr: Box<Expr>,
        ty: TypeExpr,
    },
    /// `sizeof(T)` / `alignof(T)`: the ABI size or alignment of `T`.
    ///
    /// The size is a property of the backend's layout, so the front end keeps
    /// the type and the flag and folds the value where the layout is known.
    SizeOf {
        ty: TypeExpr,
        is_align: bool,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct MatchArm {
    pub pattern: Pattern,
    pub guard: Option<Expr>,
    pub body: Expr,
}

#[derive(Clone, Debug, PartialEq)]
pub enum CallArg {
    Positional(Expr),
    Named {
        name: String,
        name_span: Span,
        value: Expr,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct StructLiteralField {
    pub name: String,
    pub name_span: Span,
    pub value: Option<Expr>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinaryOp {
    Assign,
    OrOr,
    AndAnd,
    BitOr,
    BitXor,
    BitAnd,
    Shl,
    Shr,
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    EqEq,
    BangEq,
    Gt,
    GtEq,
    Lt,
    LtEq,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnaryOp {
    Not,
    BitNot,
    Neg,
    Await,
    Spawn,
    Deref,
    AddressOf,
}
