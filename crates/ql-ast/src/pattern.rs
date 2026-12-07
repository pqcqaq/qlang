use ql_span::Span;

use crate::path::Path;
use crate::types::TypeExpr;

/// Patterns used by bindings and match arms in the current parser slice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pattern {
    pub span: Span,
    pub kind: PatternKind,
}

impl Pattern {
    pub const fn new(span: Span, kind: PatternKind) -> Self {
        Self { span, kind }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PatternKind {
    Name(String),
    /// 或模式 `p1 | p2 | ...`：每个分支是独立模式，match 分派时按顺序短路尝试。
    Or(Vec<Pattern>),
    Tuple(Vec<Pattern>),
    Array(Vec<Pattern>),
    Path(Path),
    TupleStruct {
        path: Path,
        items: Vec<Pattern>,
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
    pub pattern: Option<Box<Pattern>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClosureParam {
    pub name: String,
    pub span: Span,
    pub ty: Option<TypeExpr>,
}
