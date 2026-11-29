use ql_diagnostics::Diagnostic;
use ql_mir::{BodyOwner, LocalId};
use ql_span::Span;

use crate::closure::ClosureFacts;
use crate::moves::{MoveInfo, MoveReason};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BorrowckResult {
    diagnostics: Vec<Diagnostic>,
    bodies: Vec<BodyFacts>,
}

impl BorrowckResult {
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    pub fn bodies(&self) -> &[BodyFacts] {
        &self.bodies
    }

    pub(crate) fn push_body(&mut self, body: BodyFacts) {
        self.bodies.push(body);
    }

    pub(crate) fn push_diagnostic(&mut self, diagnostic: Diagnostic) {
        self.diagnostics.push(diagnostic);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BodyFacts {
    pub owner: BodyOwner,
    pub name: String,
    pub blocks: Vec<BlockFacts>,
    pub events: Vec<LocalEvent>,
    pub closures: Vec<ClosureFacts>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockFacts {
    pub block_index: usize,
    pub entry_states: Vec<LocalState>,
    pub exit_states: Vec<LocalState>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalEvent {
    pub span: Span,
    pub local: LocalId,
    pub kind: LocalEventKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LocalEventKind {
    Read,
    Write,
    Consume(MoveReason),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LocalState {
    Unavailable,
    Available,
    Moved(MoveInfo),
}
