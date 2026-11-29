use ql_span::Span;

use crate::expr::Expr;
use crate::pattern::Pattern;
use crate::types::TypeExpr;

/// A lexical block with ordered statements and an optional tail expression.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub span: Span,
    pub statements: Vec<Stmt>,
    pub tail: Option<Box<Expr>>,
}

/// Statement forms that appear inside blocks.
#[derive(Clone, Debug, PartialEq)]
pub struct Stmt {
    pub span: Span,
    pub kind: StmtKind,
}

impl Stmt {
    pub const fn new(span: Span, kind: StmtKind) -> Self {
        Self { span, kind }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum StmtKind {
    Let {
        mutable: bool,
        pattern: Pattern,
        ty: Option<TypeExpr>,
        value: Expr,
    },
    Return(Option<Expr>),
    Defer(Expr),
    Break,
    Continue,
    While {
        condition: Expr,
        body: Block,
    },
    Loop {
        body: Block,
    },
    For {
        is_await: bool,
        pattern: Pattern,
        iterable: Expr,
        body: Block,
    },
    Expr {
        expr: Expr,
        terminated: bool,
    },
}
