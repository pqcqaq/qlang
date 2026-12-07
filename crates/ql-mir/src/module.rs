use crate::ids::{BasicBlockId, BodyId, CleanupId, ClosureId, LocalId, ScopeId, StatementId};
use ql_hir::ItemId;
use ql_span::Span;
use std::collections::HashMap;

use crate::Place;
use crate::closure::ClosureDecl;
use crate::decl::{BasicBlock, LocalDecl, Statement};
use crate::scope::{CleanupAction, MirScope};
use ql_typeck::StaticPath;

/// One tracked owning leaf of a local whose destructor is scheduled per leaf.
///
/// A local whose type has no destructor of its own but owns values through its
/// fields keeps one entry here per owning leaf instead of a single whole-value
/// destructor: each entry has its own drop flag, so moving one field out of the
/// local only clears that field's flag and the scope exit destroys exactly the
/// leaves still present.
#[derive(Clone, Debug, PartialEq)]
pub struct PartialDrop {
    /// The static path from the local to this leaf, in declaration order.
    pub path: Vec<StaticPath>,
    /// The same path as a MIR projection of the local.
    pub place: Place,
    /// The type destroyed at this leaf.
    pub ty: ql_typeck::Ty,
    /// The drop flag guarding this leaf; `true` while the leaf is present.
    pub flag: LocalId,
    /// The cleanup registered on the owning scope for this leaf, in the scope's
    /// declaration order.
    pub cleanup: CleanupId,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MirModule {
    pub(crate) body_order: Vec<BodyId>,
    pub(crate) body_data: Vec<MirBody>,
    pub(crate) body_lookup: HashMap<BodyOwner, BodyId>,
    pub(crate) static_globals: Vec<StaticGlobal>,
}

/// A module-level `static` that owns storage.
///
/// Only a static whose declared type is a scalar and whose initializer folds to
/// a literal is a storage object. Its storage is a module global initialized
/// before `main` runs (load time), so every function that names it reads and
/// writes one object instead of re-evaluating the initializer.
#[derive(Clone, Debug, PartialEq)]
pub struct StaticGlobal {
    pub item: ItemId,
    pub name: String,
    pub ty: ql_typeck::Ty,
    pub init: StaticGlobalInit,
}

/// The initializer of a [`StaticGlobal`], already folded to a literal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StaticGlobalInit {
    /// Decimal text of an integer literal, in the shape LLVM accepts.
    Integer(String),
    Bool(bool),
    /// The null pointer, the only constant a pointer static may start as.
    Null,
}

impl MirModule {
    pub fn bodies(&self) -> &[BodyId] {
        &self.body_order
    }

    /// Every `static` of this module that owns storage, in declaration order.
    pub fn static_globals(&self) -> &[StaticGlobal] {
        &self.static_globals
    }

    /// The storage of the `static` declared by `item`, when it has one.
    pub fn static_global(&self, item: ItemId) -> Option<&StaticGlobal> {
        self.static_globals
            .iter()
            .find(|global| global.item == item)
    }

    pub(crate) fn push_static_global(&mut self, global: StaticGlobal) {
        self.static_globals.push(global);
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
    /// For every local that carries a `Drop` implementation, the local holding
    /// its drop flag, keyed by the droppable local.
    pub(crate) drop_flags: HashMap<LocalId, LocalId>,
    /// For every droppable local, the `drop` method that destroys it.
    pub(crate) drop_targets: HashMap<LocalId, ql_typeck::MethodTarget>,
    /// For every droppable local, the type whose drop glue destroys it.
    ///
    /// The type can have no destructor of its own (`struct Wrapper { file:
    /// File }` without an `impl Drop`): then dropping it means dropping its
    /// fields, which the backend walks from this type.
    pub(crate) drop_types: HashMap<LocalId, ql_typeck::Ty>,
    /// For every local tracked by owning leaves, those leaves in declaration
    /// order. A local is either tracked whole (an entry in `drop_flags`) or per
    /// leaf (an entry here), never both.
    pub(crate) partial_drops: HashMap<LocalId, Vec<PartialDrop>>,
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

    /// The local holding the drop flag of `local`, when `local` is droppable.
    ///
    /// A droppable local carries a `Bool` flag that is set when the local is
    /// initialised and cleared wherever the value moves, so scope exit can skip
    /// the destructor of a value that already went somewhere else.
    pub fn drop_flag(&self, local: LocalId) -> Option<LocalId> {
        self.drop_flags.get(&local).copied()
    }

    /// Every droppable local together with the local holding its drop flag.
    pub fn drop_flags(&self) -> impl Iterator<Item = (LocalId, LocalId)> + '_ {
        self.drop_flags.iter().map(|(&local, &flag)| (local, flag))
    }

    /// Iterate the locals whose destructor runs when `scope` exits, in the
    /// order the destructors run.
    pub fn scope_drops(&self, scope: ScopeId) -> impl Iterator<Item = LocalId> + '_ {
        self.scope(scope)
            .drops
            .iter()
            .filter_map(|cleanup| match &self.cleanup(*cleanup).kind {
                crate::CleanupKind::Drop { local } => Some(*local),
                crate::CleanupKind::DropPlace { .. } => None,
                // 逐叶子清理属于该局部自己的析构序列，由叶子表描述。
                crate::CleanupKind::DropPart { .. } => None,
                // 剩余元素清理只在提前离开循环时运行，不属于作用域正常出口的
                // 析构序列。
                crate::CleanupKind::DropRemaining { .. } => None,
                crate::CleanupKind::Defer { .. } => None,
            })
    }

    /// Whether running the exit of `scope` (up to `stop_before`) runs any
    /// cleanup or destructor.
    ///
    /// Leaving a scope emits its `defer` statements, then its destructors, then
    /// its `StorageDead` markers. The markers alone do not justify a block of
    /// their own — a scope that only has locals to forget keeps flowing inline —
    /// so only registered cleanups and destructors count as work here.
    pub fn scope_exit_has_work(&self, scope: ScopeId, stop_before: Option<ScopeId>) -> bool {
        let mut cursor = Some(scope);
        while let Some(scope_id) = cursor {
            if Some(scope_id) == stop_before {
                break;
            }
            let scope = self.scope(scope_id);
            // nursery 的退出不是纯标记：必须调用 qlrt_scope_exit join 挂靠任务，
            // 所以即使没有 defer/析构也要为退出单独生成一条路径。
            if scope.nursery || !scope.cleanups.is_empty() || !scope.drops.is_empty() {
                return true;
            }
            cursor = scope.parent;
        }
        false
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

    /// Record `flag` as the drop flag of the droppable local `local`.
    pub(crate) fn set_drop_flag(&mut self, local: LocalId, flag: LocalId) {
        self.drop_flags.insert(local, flag);
    }

    /// Record the `drop` method that destroys `local`.
    pub(crate) fn set_drop_target(&mut self, local: LocalId, target: ql_typeck::MethodTarget) {
        self.drop_targets.insert(local, target);
    }

    /// The `drop` method that destroys `local`, when it has one.
    pub fn drop_target(&self, local: LocalId) -> Option<ql_typeck::MethodTarget> {
        self.drop_targets.get(&local).copied()
    }

    /// The owning leaves of `local`, when it is tracked per leaf.
    pub fn partial_drops(&self, local: LocalId) -> &[PartialDrop] {
        self.partial_drops
            .get(&local)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// Whether `local` is tracked per owning leaf instead of whole.
    pub fn has_partial_drops(&self, local: LocalId) -> bool {
        self.partial_drops.contains_key(&local)
    }

    /// The drop flags of `local`'s owning leaves, in declaration order.
    pub fn partial_drop_flags(&self, local: LocalId) -> Vec<LocalId> {
        self.partial_drops(local)
            .iter()
            .map(|part| part.flag)
            .collect()
    }

    /// Record the owning leaves of `local`.
    pub(crate) fn set_partial_drops(&mut self, local: LocalId, parts: Vec<PartialDrop>) {
        self.partial_drops.insert(local, parts);
    }

    /// Record the type whose drop glue destroys `local`.
    pub(crate) fn set_drop_type(&mut self, local: LocalId, ty: ql_typeck::Ty) {
        self.drop_types.insert(local, ty);
    }

    /// The type whose drop glue destroys `local`, when it is droppable.
    pub fn drop_type(&self, local: LocalId) -> Option<&ql_typeck::Ty> {
        self.drop_types.get(&local)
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

    /// Forget `local`'s whole-value drop flag.
    ///
    /// A local that is tracked per leaf keeps its `drop_type` (that is what
    /// decides whether a move dismantles it), but no longer has a single flag:
    /// the leaf flags describe which parts are still present.
    pub(crate) fn remove_drop_flag(&mut self, local: LocalId) {
        self.drop_flags.remove(&local);
    }

    /// Every local tracked per owning leaf, with its leaves in declaration order.
    pub fn partial_drop_locals(&self) -> impl Iterator<Item = (LocalId, &[PartialDrop])> + '_ {
        self.partial_drops
            .iter()
            .map(|(local, parts)| (*local, parts.as_slice()))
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
