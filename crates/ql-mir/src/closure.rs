use crate::ids::LocalId;
use ql_hir::{ExprId, LocalId as HirLocalId};
use ql_span::Span;

use crate::module::MirBody;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClosureCapture {
    pub local: LocalId,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClosureDecl {
    pub expr: ExprId,
    pub span: Span,
    pub is_move: bool,
    pub params: Vec<String>,
    pub param_locals: Vec<HirLocalId>,
    pub capture_binding_locals: Vec<HirLocalId>,
    pub captures: Vec<ClosureCapture>,
    pub body: ExprId,
    pub lowered_body: Option<Box<MirBody>>,
}
