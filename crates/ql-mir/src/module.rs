use crate::ids::{BasicBlockId, BodyId, CleanupId, ClosureId, LocalId, ScopeId, StatementId};
use ql_hir::ItemId;
use ql_span::Span;
use std::collections::HashMap;

use crate::closure::ClosureDecl;
use crate::decl::{BasicBlock, LocalDecl, Statement};
use crate::scope::{CleanupAction, MirScope};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MirModule {
    pub(crate) body_order: Vec<BodyId>,
    pub(crate) body_data: Vec<MirBody>,
    pub(crate) body_lookup: HashMap<BodyOwner, BodyId>,
}

impl MirModule {
    pub fn bodies(&self) -> &[BodyId] {
        &self.body_order
    }

    pub fn body(&self, id: BodyId) -> &MirBody {
        &self.body_data[id.index()]
    }

    pub fn body_for_owner(&self, owner: BodyOwner) -> Option<&MirBody> {
        self.body_lookup
            .get(&owner)
            .copied()
            .map(|id| self.body(id))
    }

    pub(crate) fn alloc_body(&mut self, owner: BodyOwner, body: MirBody) -> BodyId {
        let id = BodyId::from_index(self.body_data.len());
        self.body_order.push(id);
        self.body_data.push(body);
        self.body_lookup.insert(owner, id);
        id
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BodyOwner {
    Item(ItemId),
    TraitMethod { item: ItemId, index: usize },
    ImplMethod { item: ItemId, index: usize },
    ExtendMethod { item: ItemId, index: usize },
}

#[derive(Clone, Debug, PartialEq)]
pub struct MirBody {
    pub owner: BodyOwner,
    pub name: String,
    pub span: Span,
    pub entry: BasicBlockId,
    pub return_block: BasicBlockId,
    pub return_local: LocalId,
    pub root_scope: ScopeId,
    pub(crate) local_data: Vec<LocalDecl>,
    pub(crate) block_data: Vec<BasicBlock>,
    pub(crate) statement_data: Vec<Statement>,
    pub(crate) scope_data: Vec<MirScope>,
    pub(crate) cleanup_data: Vec<CleanupAction>,
    pub(crate) closure_data: Vec<ClosureDecl>,
}

impl MirBody {
    pub fn local(&self, id: LocalId) -> &LocalDecl {
        &self.local_data[id.index()]
    }

    pub fn locals(&self) -> &[LocalDecl] {
        &self.local_data
    }

    pub fn local_ids(&self) -> impl Iterator<Item = LocalId> + '_ {
        (0..self.local_data.len()).map(LocalId::from_index)
    }

    pub fn block(&self, id: BasicBlockId) -> &BasicBlock {
        &self.block_data[id.index()]
    }

    pub fn blocks(&self) -> &[BasicBlock] {
        &self.block_data
    }

    pub fn block_ids(&self) -> impl Iterator<Item = BasicBlockId> + '_ {
        (0..self.block_data.len()).map(BasicBlockId::from_index)
    }

    pub fn statement(&self, id: StatementId) -> &Statement {
        &self.statement_data[id.index()]
    }

    pub fn statements(&self) -> &[Statement] {
        &self.statement_data
    }

    pub fn scope(&self, id: ScopeId) -> &MirScope {
        &self.scope_data[id.index()]
    }

    pub fn scopes(&self) -> &[MirScope] {
        &self.scope_data
    }

    pub fn cleanup(&self, id: CleanupId) -> &CleanupAction {
        &self.cleanup_data[id.index()]
    }

    pub fn cleanups(&self) -> &[CleanupAction] {
        &self.cleanup_data
    }

    pub fn closure(&self, id: ClosureId) -> &ClosureDecl {
        &self.closure_data[id.index()]
    }

    pub fn closures(&self) -> &[ClosureDecl] {
        &self.closure_data
    }

    pub fn closure_ids(&self) -> impl Iterator<Item = ClosureId> + '_ {
        (0..self.closure_data.len()).map(ClosureId::from_index)
    }

    pub(crate) fn alloc_local(&mut self, local: LocalDecl) -> LocalId {
        let id = LocalId::from_index(self.local_data.len());
        self.local_data.push(local);
        id
    }

    pub(crate) fn alloc_block(&mut self, block: BasicBlock) -> BasicBlockId {
        let id = BasicBlockId::from_index(self.block_data.len());
        self.block_data.push(block);
        id
    }

    pub(crate) fn block_mut(&mut self, id: BasicBlockId) -> &mut BasicBlock {
        &mut self.block_data[id.index()]
    }

    pub(crate) fn alloc_statement(&mut self, statement: Statement) -> StatementId {
        let id = StatementId::from_index(self.statement_data.len());
        self.statement_data.push(statement);
        id
    }

    pub(crate) fn alloc_scope(&mut self, scope: MirScope) -> ScopeId {
        let id = ScopeId::from_index(self.scope_data.len());
        self.scope_data.push(scope);
        id
    }

    pub(crate) fn scope_mut(&mut self, id: ScopeId) -> &mut MirScope {
        &mut self.scope_data[id.index()]
    }

    pub(crate) fn alloc_cleanup(&mut self, cleanup: CleanupAction) -> CleanupId {
        let id = CleanupId::from_index(self.cleanup_data.len());
        self.cleanup_data.push(cleanup);
        id
    }

    pub(crate) fn alloc_closure(&mut self, closure: ClosureDecl) -> ClosureId {
        let id = ClosureId::from_index(self.closure_data.len());
        self.closure_data.push(closure);
        id
    }
}
