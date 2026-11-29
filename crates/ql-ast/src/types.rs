use ql_span::Span;

use crate::path::Path;

/// Surface type expressions before semantic lowering.
#[derive(Clone, Debug, PartialEq)]
pub struct TypeExpr {
    pub span: Span,
    pub kind: TypeExprKind,
}

impl TypeExpr {
    pub const fn new(span: Span, kind: TypeExprKind) -> Self {
        Self { span, kind }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum TypeExprKind {
    Pointer {
        is_const: bool,
        inner: Box<TypeExpr>,
    },
    Array {
        element: Box<TypeExpr>,
        len: String,
    },
    Named {
        path: Path,
        args: Vec<TypeExpr>,
    },
    Tuple(Vec<TypeExpr>),
    Callable {
        params: Vec<TypeExpr>,
        ret: Box<TypeExpr>,
    },
}
