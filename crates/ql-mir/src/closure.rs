use crate::ids::LocalId;
use ql_hir::{ExprId, LocalId as HirLocalId};
use ql_span::Span;

use crate::module::MirBody;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClosureCapture {
    pub local: LocalId,
    pub span: Span,
}

/// How one captured value from the enclosing body is bound inside a closure
/// body.
///
/// A captured `let` binding keeps its HIR local id. A captured function
/// parameter has no HIR local of its own, so it is bound under the parameter
/// index and keeps the source name/span for diagnostics and parameter naming.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CaptureBinding {
    Local(HirLocalId),
    Param {
        index: usize,
        name: String,
        span: Span,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClosureDecl {
    pub expr: ExprId,
    pub span: Span,
    pub is_move: bool,
    pub params: Vec<String>,
    pub param_locals: Vec<HirLocalId>,
    pub capture_bindings: Vec<CaptureBinding>,
    pub captures: Vec<ClosureCapture>,
    pub body: ExprId,
    pub lowered_body: Option<Box<MirBody>>,
}
