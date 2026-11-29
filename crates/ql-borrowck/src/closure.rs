use ql_mir::ClosureId;
use ql_span::Span;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClosureFacts {
    pub closure: ClosureId,
    pub escapes: Vec<ClosureEscape>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ClosureEscape {
    pub span: Span,
    pub kind: ClosureEscapeKind,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ClosureEscapeKind {
    Return,
    CallArgument,
    CallCallee,
    CapturedByClosure { outer: ClosureId },
}
