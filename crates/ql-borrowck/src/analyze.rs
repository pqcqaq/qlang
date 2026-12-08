use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

use ql_ast::{BinaryOp, ReceiverKind, UnaryOp, parse_i64_literal, parse_usize_literal};
use ql_diagnostics::{Diagnostic, Label};
use ql_hir::{self as hir, Function, ItemKind, Param};
use ql_mir::{
    BasicBlockId, BodyOwner, CallArgument, CleanupId, CleanupKind, ClosureId, Constant,
    LocalId as MirLocalId, LocalOrigin, MirBody, MirModule, Operand, Place, ProjectionElem, Rvalue,
    ScopeKind, StatementKind, TerminatorKind,
};
use ql_resolve::{BuiltinType, ResolutionMap, ValueResolution};
use ql_typeck::{MemberTarget, MethodTarget, Ty, TypeckResult, lower_type};

use crate::{
    BlockFacts, BodyFacts, BorrowckResult, ClosureEscape, ClosureEscapeKind, ClosureFacts,
    LocalEvent, LocalEventKind, LocalState, MoveCertainty, MoveInfo, MoveOrigin, MovePathSegment,
    MoveReason, PathMoveInfo,
};

pub fn analyze_module(
    hir: &hir::Module,
    resolution: &ResolutionMap,
    typeck: &TypeckResult,
    mir: &MirModule,
) -> BorrowckResult {
    let mut result = BorrowckResult::default();

    for &body_id in mir.bodies() {
        let body = mir.body(body_id);
        let Some(function) = function_for_owner(hir, body.owner) else {
            continue;
        };

        let analyzer = BodyAnalyzer::new(hir, resolution, typeck, body, function);
        let (facts, diagnostics) = analyzer.analyze();
        result.push_body(facts);
        for diagnostic in diagnostics {
            result.push_diagnostic(diagnostic);
        }
    }

    result
}

struct BodyAnalyzer<'a> {
    hir: &'a hir::Module,
    resolution: &'a ResolutionMap,
    typeck: &'a TypeckResult,
    body: &'a MirBody,
    function: &'a Function,
    receiver_ty: Option<Ty>,
    // MIR call rvalues retain lowered operands but not the source call ExprId, so
    // ownership needs a small HIR/typeck-derived lookup table keyed by call span.
    task_handle_call_plans: HashMap<ql_span::Span, Vec<bool>>,
    binding_locals: HashMap<hir::LocalId, MirLocalId>,
    immutable_binding_values: HashMap<hir::LocalId, hir::ExprId>,
    immutable_temp_const_items: HashMap<MirLocalId, hir::ItemId>,
    immutable_temp_places: HashMap<MirLocalId, Place>,
    param_locals: HashMap<usize, MirLocalId>,
    receiver_local: Option<MirLocalId>,
    bool_index_refinements: HashMap<MirLocalId, BoolIndexRefinement>,
    block_entry_index_refinements: Vec<Vec<IndexRefinement>>,
    block_entry_index_exclusions: Vec<Vec<IndexRefinement>>,
    consuming_for_loops: Vec<ConsumingForLoop>,
}

/// A `for` loop that takes ownership of its iterable: the loop hands each
/// element it reaches to the body and drops the elements after it on every
/// early exit, so the iterable is moved out of its local by the loop itself.
#[derive(Clone, Debug)]
struct ConsumingForLoop {
    /// The block that falls into the loop from outside the loop.
    preheader: BasicBlockId,
    /// The local holding the iterable the loop consumes.
    iterable_base: MirLocalId,
    /// Blocks reached while executing the loop body, including nested control flow.
    body_blocks: HashSet<BasicBlockId>,
    span: ql_span::Span,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct MoveTarget {
    local: MirLocalId,
    path: Vec<MovePathSegment>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct IndexRefinement {
    target: MoveTarget,
    value: usize,
}

#[derive(Clone, Debug, Default)]
struct BoolIndexRefinement {
    when_true: Vec<IndexRefinement>,
    when_false: Vec<IndexRefinement>,
    when_true_excluded: Vec<IndexRefinement>,
    when_false_excluded: Vec<IndexRefinement>,
}

#[derive(Default)]
struct ImmutableSourceVisit {
    locals: HashSet<hir::LocalId>,
    items: HashSet<hir::ItemId>,
}

impl<'a> BodyAnalyzer<'a> {
    fn new(
        hir: &'a hir::Module,
        resolution: &'a ResolutionMap,
        typeck: &'a TypeckResult,
        body: &'a MirBody,
        function: &'a Function,
    ) -> Self {
        let receiver_ty = receiver_target_ty(hir, resolution, body.owner);
        let task_handle_call_plans =
            collect_task_handle_call_plans(hir, resolution, typeck, function);
        let mut binding_locals = HashMap::new();
        let immutable_binding_values = collect_immutable_binding_values(hir, function);
        let immutable_temp_const_items = collect_immutable_temp_const_items(hir, body);
        let immutable_temp_places = collect_immutable_temp_places(body);
        let mut param_locals = HashMap::new();
        let mut receiver_local = None;
        let consuming_for_loops = collect_consuming_for_loops(body);

        for local_id in body.local_ids() {
            let local = body.local(local_id);
            match &local.origin {
                LocalOrigin::Binding(hir_local) => {
                    binding_locals.insert(*hir_local, local_id);
                }
                LocalOrigin::Param { index } => {
                    param_locals.insert(*index, local_id);
                }
                LocalOrigin::Receiver => {
                    receiver_local = Some(local_id);
                }
                LocalOrigin::CapturedParam { .. }
                | LocalOrigin::ReturnSlot
                | LocalOrigin::Temp { .. } => {}
            }
        }

        let mut analyzer = Self {
            hir,
            resolution,
            typeck,
            body,
            function,
            receiver_ty,
            task_handle_call_plans,
            binding_locals,
            immutable_binding_values,
            immutable_temp_const_items,
            immutable_temp_places,
            param_locals,
            receiver_local,
            bool_index_refinements: HashMap::new(),
            block_entry_index_refinements: vec![Vec::new(); body.blocks().len()],
            block_entry_index_exclusions: vec![Vec::new(); body.blocks().len()],
            consuming_for_loops,
        };
        analyzer.bool_index_refinements = analyzer.collect_bool_index_refinements();
        analyzer.block_entry_index_refinements = analyzer.collect_block_entry_index_refinements();
        analyzer.block_entry_index_exclusions = analyzer.collect_block_entry_index_exclusions();
        analyzer
    }

    fn block_entry_index_refinements(&self, block_id: BasicBlockId) -> &[IndexRefinement] {
        &self.block_entry_index_refinements[block_id.index()]
    }

    fn block_entry_index_exclusions(&self, block_id: BasicBlockId) -> &[IndexRefinement] {
        &self.block_entry_index_exclusions[block_id.index()]
    }

    fn collect_bool_index_refinements(&self) -> HashMap<MirLocalId, BoolIndexRefinement> {
        let mut refinements: HashMap<MirLocalId, BoolIndexRefinement> = HashMap::new();

        for block_id in self.body.block_ids() {
            let block = self.body.block(block_id);
            for stmt_id in &block.statements {
                let StatementKind::Assign { place, value } = &self.body.statement(*stmt_id).kind
                else {
                    continue;
                };
                if !place.projections.is_empty() {
                    continue;
                }
                let Rvalue::Binary { left, op, right } = value else {
                    continue;
                };
                let Some(refinement) = self.index_refinement_for_comparison_operands(left, right)
                else {
                    continue;
                };
                let entry = refinements.entry(place.base).or_default();
                match op {
                    BinaryOp::EqEq => {
                        entry.when_true = vec![refinement.clone()];
                        entry.when_false_excluded = vec![refinement];
                    }
                    BinaryOp::BangEq => {
                        entry.when_false = vec![refinement.clone()];
                        entry.when_true_excluded = vec![refinement];
                    }
                    _ => {}
                }
            }
        }

        refinements
    }

    fn collect_block_entry_index_refinements(&self) -> Vec<Vec<IndexRefinement>> {
        let block_count = self.body.blocks().len();
        let mut entry_refinements = vec![Vec::new(); block_count];
        let mut initialized = vec![false; block_count];
        initialized[self.body.entry.index()] = true;

        let mut worklist = VecDeque::from([self.body.entry]);
        while let Some(block_id) = worklist.pop_front() {
            let incoming = entry_refinements[block_id.index()].clone();
            for (successor, successor_refinements) in
                self.successor_entry_index_refinements(block_id, &incoming)
            {
                let (merged, changed) = merge_index_refinement_vec(
                    initialized[successor.index()]
                        .then_some(entry_refinements[successor.index()].as_slice()),
                    &successor_refinements,
                );
                if changed {
                    entry_refinements[successor.index()] = merged;
                    initialized[successor.index()] = true;
                    worklist.push_back(successor);
                }
            }
        }

        entry_refinements
    }

    fn collect_block_entry_index_exclusions(&self) -> Vec<Vec<IndexRefinement>> {
        let block_count = self.body.blocks().len();
        let mut entry_exclusions = vec![Vec::new(); block_count];
        let mut initialized = vec![false; block_count];
        initialized[self.body.entry.index()] = true;

        let mut worklist = VecDeque::from([self.body.entry]);
        while let Some(block_id) = worklist.pop_front() {
            let incoming_refinements = self.block_entry_index_refinements[block_id.index()].clone();
            let incoming_exclusions = entry_exclusions[block_id.index()].clone();
            for (successor, successor_exclusions) in self.successor_entry_index_exclusions(
                block_id,
                &incoming_refinements,
                &incoming_exclusions,
            ) {
                let (merged, changed) = merge_index_exclusion_vec(
                    initialized[successor.index()]
                        .then_some(entry_exclusions[successor.index()].as_slice()),
                    &successor_exclusions,
                );
                if changed {
                    entry_exclusions[successor.index()] = merged;
                    initialized[successor.index()] = true;
                    worklist.push_back(successor);
                }
            }
        }

        entry_exclusions
    }

    fn successor_entry_index_refinements(
        &self,
        block_id: BasicBlockId,
        incoming: &[IndexRefinement],
    ) -> Vec<(BasicBlockId, Vec<IndexRefinement>)> {
        match &self.body.block(block_id).terminator.kind {
            TerminatorKind::Goto { target } => vec![(*target, incoming.to_vec())],
            TerminatorKind::Branch {
                condition,
                then_target,
                else_target,
            } => {
                let mut then_refinements = incoming.to_vec();
                let mut else_refinements = incoming.to_vec();
                if let Operand::Place(place) = condition
                    && let Some(refinement) = self.bool_index_refinements.get(&place.base)
                {
                    then_refinements =
                        apply_branch_index_refinements(&then_refinements, &refinement.when_true);
                    else_refinements =
                        apply_branch_index_refinements(&else_refinements, &refinement.when_false);
                }
                vec![
                    (*then_target, then_refinements),
                    (*else_target, else_refinements),
                ]
            }
            TerminatorKind::Match {
                arms, else_target, ..
            } => arms
                .iter()
                .map(|arm| (arm.target, incoming.to_vec()))
                .chain(std::iter::once((*else_target, incoming.to_vec())))
                .collect(),
            TerminatorKind::ForLoop {
                body_target,
                exit_target,
                ..
            } => vec![
                (*body_target, incoming.to_vec()),
                (*exit_target, incoming.to_vec()),
            ],
            // ? is a branch: the success edge keeps the current refinements and
            // the error edge leaves the function, so neither edge receives state
            // from the other.
            TerminatorKind::Question {
                success_target,
                error_target,
                ..
            } => vec![
                (*success_target, incoming.to_vec()),
                (*error_target, incoming.to_vec()),
            ],
            TerminatorKind::Return | TerminatorKind::Terminate => Vec::new(),
        }
    }

    fn successor_entry_index_exclusions(
        &self,
        block_id: BasicBlockId,
        incoming_refinements: &[IndexRefinement],
        incoming_exclusions: &[IndexRefinement],
    ) -> Vec<(BasicBlockId, Vec<IndexRefinement>)> {
        match &self.body.block(block_id).terminator.kind {
            TerminatorKind::Goto { target } => vec![(*target, incoming_exclusions.to_vec())],
            TerminatorKind::Branch {
                condition,
                then_target,
                else_target,
            } => {
                let mut then_exclusions = incoming_exclusions.to_vec();
                let mut else_exclusions = incoming_exclusions.to_vec();
                if let Operand::Place(place) = condition
                    && let Some(refinement) = self.bool_index_refinements.get(&place.base)
                {
                    then_exclusions = apply_branch_index_exclusions(
                        &then_exclusions,
                        incoming_refinements,
                        &refinement.when_true,
                        &refinement.when_true_excluded,
                    );
                    else_exclusions = apply_branch_index_exclusions(
                        &else_exclusions,
                        incoming_refinements,
                        &refinement.when_false,
                        &refinement.when_false_excluded,
                    );
                }
                vec![
                    (*then_target, then_exclusions),
                    (*else_target, else_exclusions),
                ]
            }
            TerminatorKind::Match {
                arms, else_target, ..
            } => arms
                .iter()
                .map(|arm| (arm.target, incoming_exclusions.to_vec()))
                .chain(std::iter::once((
                    *else_target,
                    incoming_exclusions.to_vec(),
                )))
                .collect(),
            TerminatorKind::ForLoop {
                body_target,
                exit_target,
                ..
            } => vec![
                (*body_target, incoming_exclusions.to_vec()),
                (*exit_target, incoming_exclusions.to_vec()),
            ],
            TerminatorKind::Question {
                success_target,
                error_target,
                ..
            } => vec![
                (*success_target, incoming_exclusions.to_vec()),
                (*error_target, incoming_exclusions.to_vec()),
            ],
            TerminatorKind::Return | TerminatorKind::Terminate => Vec::new(),
        }
    }

    fn index_refinement_for_comparison_operands(
        &self,
        left: &Operand,
        right: &Operand,
    ) -> Option<IndexRefinement> {
        self.index_refinement_for_comparison_operands_one_way(left, right)
            .or_else(|| self.index_refinement_for_comparison_operands_one_way(right, left))
    }

    fn index_refinement_for_comparison_operands_one_way(
        &self,
        target: &Operand,
        value: &Operand,
    ) -> Option<IndexRefinement> {
        let Operand::Place(place) = target else {
            return None;
        };
        let value = self.fixed_array_index_value_for_operand(value)?;
        let target = self.canonical_precise_immutable_move_target_for_place(place)?;
        Some(IndexRefinement { target, value })
    }

    fn cleanup_bool_index_refinement_for_expr(&self, expr_id: hir::ExprId) -> BoolIndexRefinement {
        let mut visiting = ImmutableSourceVisit::default();
        let normalized_expr_id = self
            .normalized_immutable_source_expr(expr_id, &mut visiting)
            .unwrap_or(expr_id);
        let hir::ExprKind::Binary { left, op, right } = &self.hir.expr(normalized_expr_id).kind
        else {
            return BoolIndexRefinement::default();
        };
        let Some(refinement) = self.index_refinement_for_comparison_exprs(*left, *right) else {
            return BoolIndexRefinement::default();
        };
        match op {
            BinaryOp::EqEq => BoolIndexRefinement {
                when_true: vec![refinement.clone()],
                when_false: Vec::new(),
                when_true_excluded: Vec::new(),
                when_false_excluded: vec![refinement],
            },
            BinaryOp::BangEq => BoolIndexRefinement {
                when_true: Vec::new(),
                when_false: vec![refinement.clone()],
                when_true_excluded: vec![refinement],
                when_false_excluded: Vec::new(),
            },
            _ => BoolIndexRefinement::default(),
        }
    }

    fn index_refinement_for_comparison_exprs(
        &self,
        left: hir::ExprId,
        right: hir::ExprId,
    ) -> Option<IndexRefinement> {
        self.index_refinement_for_comparison_exprs_one_way(left, right)
            .or_else(|| self.index_refinement_for_comparison_exprs_one_way(right, left))
    }

    fn index_refinement_for_comparison_exprs_one_way(
        &self,
        target_expr: hir::ExprId,
        value_expr: hir::ExprId,
    ) -> Option<IndexRefinement> {
        let value = self.fixed_array_index_value_for_expr(value_expr)?;
        let target = self.canonical_precise_immutable_move_target_for_expr(target_expr)?;
        Some(IndexRefinement { target, value })
    }

    fn analyze(&self) -> (BodyFacts, Vec<Diagnostic>) {
        let local_count = self.body.locals().len();
        let initial_state = vec![LocalState::Unavailable; local_count];
        let mut entry_states = vec![None; self.body.blocks().len()];
        let mut exit_states = vec![None; self.body.blocks().len()];
        entry_states[self.body.entry.index()] = Some(initial_state);

        let mut worklist = VecDeque::from([self.body.entry]);

        while let Some(block_id) = worklist.pop_front() {
            let entry_state = entry_states[block_id.index()]
                .clone()
                .unwrap_or_else(|| vec![LocalState::Unavailable; local_count]);
            let exit_state = self.transfer_block(
                block_id,
                entry_state.clone(),
                self.block_entry_index_refinements(block_id),
                self.block_entry_index_exclusions(block_id),
                None,
            );
            let changed_exit = exit_states[block_id.index()]
                .as_ref()
                .is_none_or(|previous| previous != &exit_state);
            if changed_exit {
                exit_states[block_id.index()] = Some(exit_state.clone());
            }

            for successor in successors(&self.body.block(block_id).terminator.kind) {
                let (merged, changed) =
                    merge_state_vec(entry_states[successor.index()].as_deref(), &exit_state);
                if changed {
                    entry_states[successor.index()] = Some(merged);
                    worklist.push_back(successor);
                }
            }
        }

        let mut reporter = Reporter::default();
        self.check_consuming_for_loop_entries(&exit_states, &mut reporter);
        let mut blocks = Vec::with_capacity(self.body.blocks().len());
        for (index, block_id) in self.body.block_ids().enumerate() {
            let block = self.body.block(block_id);
            let entry = entry_states[index]
                .clone()
                .unwrap_or_else(|| vec![LocalState::Unavailable; local_count]);
            let exit = self.transfer_block(
                block_id,
                entry.clone(),
                self.block_entry_index_refinements(block_id),
                self.block_entry_index_exclusions(block_id),
                Some(&mut reporter),
            );
            // Blocks the worklist never reached have no fixpoint exit state, so the
            // replay has no earlier result to reproduce for them: only reached blocks
            // are required to be stable across the two rounds. Unreached blocks keep
            // the bottom placeholder instead of leaking replay state into the facts.
            let fixpoint = exit_states[index].as_ref();
            if let Some(fixpoint) = fixpoint {
                debug_assert_eq!(&exit, fixpoint, "borrowck block transfer should be stable");
            }
            let expected = fixpoint
                .cloned()
                .unwrap_or_else(|| vec![LocalState::Unavailable; local_count]);

            blocks.push(BlockFacts {
                block_index: index,
                entry_states: entry,
                exit_states: expected,
            });

            let _ = block;
        }

        let closures = self.analyze_closure_facts();
        self.check_closure_escape_shapes(&mut reporter.diagnostics);

        (
            BodyFacts {
                owner: self.body.owner,
                name: self.body.name.clone(),
                blocks,
                events: reporter.events,
                closures,
            },
            reporter.diagnostics,
        )
    }

    fn transfer_block(
        &self,
        block_id: BasicBlockId,
        mut states: Vec<LocalState>,
        refinements: &[IndexRefinement],
        exclusions: &[IndexRefinement],
        mut reporter: Option<&mut Reporter>,
    ) -> Vec<LocalState> {
        let block = self.body.block(block_id);

        for statement_id in &block.statements {
            let statement = self.body.statement(*statement_id);
            self.apply_statement(
                block_id,
                &mut states,
                refinements,
                exclusions,
                statement.span,
                &statement.kind,
                reporter.as_deref_mut(),
            );
        }

        self.apply_terminator(
            block_id,
            &mut states,
            refinements,
            block.terminator.span,
            &block.terminator.kind,
            reporter,
        );

        states
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_statement(
        &self,
        block_id: BasicBlockId,
        states: &mut [LocalState],
        refinements: &[IndexRefinement],
        exclusions: &[IndexRefinement],
        span: ql_span::Span,
        statement: &StatementKind,
        mut reporter: Option<&mut Reporter>,
    ) {
        match statement {
            StatementKind::Assign { place, value } => {
                self.reject_write_to_consuming_iterable(
                    block_id,
                    place,
                    span,
                    reporter.as_deref_mut(),
                );
                let mut reporter = reporter;
                if let Some((target, reason)) = self
                    .classify_task_handle_return_rvalue_with_refinements(place, value, refinements)
                {
                    self.check_moved_use(
                        states,
                        target.local,
                        &target.path,
                        UseSite::normal(span),
                        reporter.as_deref_mut(),
                    );
                    self.apply_consume(
                        states,
                        target.local,
                        &target.path,
                        span,
                        reason,
                        reporter.as_deref_mut(),
                    );
                } else {
                    self.apply_rvalue(states, refinements, value, span, reporter.as_deref_mut());
                }
                if place.projections.is_empty() {
                    self.write_local(states, place.base, span, reporter.as_deref_mut());
                } else if let Some(target) =
                    self.writable_move_target_for_place_with_refinements(place, refinements)
                {
                    self.read_place_indices(
                        states,
                        refinements,
                        place,
                        span,
                        reporter.as_deref_mut(),
                    );
                    self.write_move_target(
                        states,
                        target.local,
                        &target.path,
                        span,
                        reporter.as_deref_mut(),
                    );
                } else {
                    self.read_place(states, refinements, place, span, reporter);
                }
            }
            StatementKind::BindPattern {
                pattern, source, ..
            } => {
                // Binding through a pattern takes the value by value, so a type with
                // a `Drop` implementation moves into the binding instead of copying.
                let mut reporter = reporter;
                // 枚举 payload 的搬出也发生在这里：绑定会为拿到的 payload 登记
                // 析构，而来源枚举值不登记，所以那个值会短暂地有两个所有者。
                self.reject_enum_payload_move(*pattern, source, span, reporter.as_deref_mut());
                // `match` 的模式 Binding 是从 scrutinee 副本里搬字段，带析构的
                // 字段会出现两个所有者；与枚举 payload 同理，直接拒绝这种搬出。
                self.reject_match_arm_field_move(*pattern, span, reporter.as_deref_mut());
                self.read_or_consume_operand(states, refinements, source, span, reporter);
            }
            StatementKind::Eval { value } => {
                self.apply_rvalue(states, refinements, value, span, reporter)
            }
            StatementKind::StorageLive { local } => states[local.index()] = LocalState::Available,
            StatementKind::StorageDead { local } => states[local.index()] = LocalState::Unavailable,
            StatementKind::RegisterCleanup { .. } => {}
            StatementKind::RunCleanup { cleanup } => {
                self.apply_cleanup(states, refinements, exclusions, *cleanup, reporter);
            }
            StatementKind::TaskSpawnScope { callee, args, .. } => {
                // `go f(args);` 把实参移进任务环境，语义与一次调用相同；结果
                // 由运行时丢弃，因此这里只处理 callee 与实参的读取/移动。
                // callee 是 callable 值时，任务帧持有它的副本，绑定因此被
                // 移进任务（S2 / D4）；具名函数 callee 是常量，不受影响。
                let mut reporter = reporter;
                self.read_or_consume_operand(
                    states,
                    refinements,
                    callee,
                    span,
                    reporter.as_deref_mut(),
                );
                for arg in args {
                    self.read_or_consume_operand(
                        states,
                        refinements,
                        &arg.value,
                        span,
                        reporter.as_deref_mut(),
                    );
                }
            }
            StatementKind::TaskJoin { task, result } => {
                let mut reporter = reporter;
                // join 消费句柄：第二次 join（含经由字段/静态下标投影与跨函数
                // 别名的第二次 join）会在这里报 use-after-move。
                self.consume_task_handle_operand(
                    states,
                    refinements,
                    task,
                    span,
                    MoveReason::TaskHandleJoin,
                    reporter.as_deref_mut(),
                );
                if let Some(place) = result
                    && place.projections.is_empty()
                {
                    self.write_local(states, place.base, span, reporter);
                }
            }
            StatementKind::TaskCancel { task } => {
                self.consume_task_handle_operand(
                    states,
                    refinements,
                    task,
                    span,
                    MoveReason::TaskHandleCancel,
                    reporter,
                );
            }
            StatementKind::TaskTryJoin {
                task,
                ready,
                result,
                ..
            } => {
                // 非阻塞查询本身不消费句柄；真正的消费由随后的 join 或
                // detach 分支完成（两条分支各消费一次，互斥）。
                let mut reporter = reporter;
                self.read_operand(states, refinements, task, span, reporter.as_deref_mut());
                if ready.projections.is_empty() {
                    self.write_local(states, ready.base, span, reporter.as_deref_mut());
                }
                if let Some(result) = result
                    && result.projections.is_empty()
                {
                    self.write_local(states, result.base, span, reporter);
                }
            }
            StatementKind::TaskDetach { task } => {
                self.consume_task_handle_operand(
                    states,
                    refinements,
                    task,
                    span,
                    MoveReason::TaskHandleDetach,
                    reporter,
                );
            }
            StatementKind::TaskCheckCancelled { task, result } => {
                let mut reporter = reporter;
                self.read_operand(states, refinements, task, span, reporter.as_deref_mut());
                if result.projections.is_empty() {
                    self.write_local(states, result.base, span, reporter);
                }
            }
            // nursery 的进入/退出只影响调度，不读写任何局部量。
            StatementKind::ScopeEnter { .. } | StatementKind::ScopeExit { .. } => {}
        }
    }

    fn apply_terminator(
        &self,
        block_id: BasicBlockId,
        states: &mut [LocalState],
        refinements: &[IndexRefinement],
        span: ql_span::Span,
        terminator: &TerminatorKind,
        reporter: Option<&mut Reporter>,
    ) {
        match terminator {
            TerminatorKind::Goto { .. } | TerminatorKind::Return | TerminatorKind::Terminate => {}
            TerminatorKind::Branch { condition, .. } => {
                self.read_operand(states, refinements, condition, span, reporter);
            }
            TerminatorKind::Match { scrutinee, .. } => {
                self.read_operand(states, refinements, scrutinee, span, reporter);
            }
            TerminatorKind::ForLoop { iterable, .. } => {
                if let Some(consuming) = self.consuming_for_loop_at(span) {
                    // The loop takes ownership of the iterable, so entering it
                    // moves the iterable out of its local. The move itself is
                    // reported against the loop entry edge, not here: on later
                    // fixpoint rounds the header state legitimately carries the
                    // move from the loop's own back edge.
                    if let Operand::Place(place) = iterable {
                        self.apply_consume(
                            states,
                            place.base,
                            &[],
                            span,
                            MoveReason::MoveDroppableValue,
                            reporter,
                        );
                    }
                    let _ = consuming;
                } else {
                    self.read_operand(states, refinements, iterable, span, reporter);
                }
            }
            TerminatorKind::Question { value, .. } => {
                self.read_operand(states, refinements, value, span, reporter);
            }
        }
        let _ = block_id;
    }

    fn consuming_for_loop_at(&self, span: ql_span::Span) -> Option<&ConsumingForLoop> {
        self.consuming_for_loops
            .iter()
            .find(|consuming| consuming.span == span)
    }

    fn reject_write_to_consuming_iterable(
        &self,
        block_id: BasicBlockId,
        place: &Place,
        span: ql_span::Span,
        reporter: Option<&mut Reporter>,
    ) {
        if !self.consuming_for_loops.iter().any(|consuming| {
            consuming.iterable_base == place.base && consuming.body_blocks.contains(&block_id)
        }) {
            return;
        }
        let Some(reporter) = reporter else {
            return;
        };
        let name = &self.body.local(place.base).name;
        reporter.diagnostics.push(
            Diagnostic::error(format!(
                "local `{name}` cannot be modified while it is being iterated by a `for` loop that takes ownership of it"
            ))
            .with_label(Label::new(span).with_message("write to the loop's iterable")),
        );
    }

    /// Rejects uses of an iterable after a consuming `for` loop: the loop drops
    /// every element it does not hand to the body, so a block that falls into the
    /// loop with the iterable already moved is using a moved value.
    fn check_consuming_for_loop_entries(
        &self,
        exit_states: &[Option<Vec<LocalState>>],
        reporter: &mut Reporter,
    ) {
        for consuming in &self.consuming_for_loops {
            let Some(state) = exit_states[consuming.preheader.index()].as_ref() else {
                continue;
            };
            self.check_moved_use(
                state,
                consuming.iterable_base,
                &[],
                UseSite::normal(consuming.span),
                Some(reporter),
            );
        }
    }

    fn apply_rvalue(
        &self,
        states: &mut [LocalState],
        refinements: &[IndexRefinement],
        value: &Rvalue,
        span: ql_span::Span,
        reporter: Option<&mut Reporter>,
    ) {
        match value {
            Rvalue::Use(operand) => {
                self.read_or_consume_operand(states, refinements, operand, span, reporter)
            }
            Rvalue::Tuple(items) | Rvalue::Array(items) => {
                let mut reporter = reporter;
                for item in items {
                    self.read_or_consume_operand(
                        states,
                        refinements,
                        item,
                        span,
                        reporter.as_deref_mut(),
                    );
                }
            }
            Rvalue::RepeatArray { value, .. } => {
                self.read_or_consume_operand(states, refinements, value, span, reporter);
            }
            Rvalue::TaskSpawn { callee, args, .. } => {
                // 句柄式 `go f(args)` 与调用一样按值移动实参，只是任务在
                // 另一个纤程里执行；这里按普通调用的读取/移动规则处理。
                // callee 是 callable 值时，任务帧持有它的副本，绑定因此被
                // 移进任务（S2 / D4）；具名函数 callee 是常量，不受影响。
                let mut reporter = reporter;
                self.read_or_consume_operand(
                    states,
                    refinements,
                    callee,
                    span,
                    reporter.as_deref_mut(),
                );
                for arg in args {
                    self.read_or_consume_operand(
                        states,
                        refinements,
                        &arg.value,
                        span,
                        reporter.as_deref_mut(),
                    );
                }
            }
            Rvalue::Call { callee, args, .. } => {
                let mut reporter = reporter;
                let pending_consume = self.classify_move_receiver_operand(
                    states,
                    callee,
                    args,
                    span,
                    reporter.as_deref_mut(),
                );
                if pending_consume.is_none() {
                    self.read_operand(states, refinements, callee, span, reporter.as_deref_mut());
                }
                for (index, arg) in args.iter().enumerate() {
                    if let Some((target, reason)) = self
                        .classify_task_handle_call_argument_operand_with_refinements(
                            span,
                            index,
                            &arg.value,
                            refinements,
                        )
                    {
                        self.check_moved_use(
                            states,
                            target.local,
                            &target.path,
                            UseSite::normal(span),
                            reporter.as_deref_mut(),
                        );
                        self.apply_consume(
                            states,
                            target.local,
                            &target.path,
                            span,
                            reason,
                            reporter.as_deref_mut(),
                        );
                    } else if index == 0 && self.call_receiver_is_a_reference(callee) {
                        // A `self` / `var self` receiver is a reference to the
                        // caller's place, so the call reads it rather than
                        // moving it out. Consuming it here would report a
                        // destructor-owning value as used after move even
                        // though the callee never took ownership.
                        self.read_operand(
                            states,
                            refinements,
                            &arg.value,
                            span,
                            reporter.as_deref_mut(),
                        );
                    } else {
                        // Ordinary arguments are passed by value, so a type with a
                        // `Drop` implementation moves into the callee.
                        self.read_or_consume_operand(
                            states,
                            refinements,
                            &arg.value,
                            span,
                            reporter.as_deref_mut(),
                        );
                    }
                }
                if let Some((local, reason)) = pending_consume {
                    self.apply_consume(states, local, &[], span, reason, reporter);
                }
            }
            Rvalue::Binary { left, right, .. } => {
                let mut reporter = reporter;
                self.read_operand(states, refinements, left, span, reporter.as_deref_mut());
                self.read_operand(states, refinements, right, span, reporter);
            }
            // M4.1：`String + String` 消耗两个操作数（拼接结果拥有自己的字节）。
            //
            // 这里刻意用 `read_or_consume_operand` 而不是 `read_operand`：它就是
            // 「按值交给别处」的消耗入口。当前 `String` 还不在 `Drop` 表里
            // （M6 P2 之前 `String` 是 Copy 的只读世界值），所以实际不会报
            // used-after-move；等 P2 把 `String` 变成非 Copy，这条登记自动生效，
            // 不需要再改这里。
            Rvalue::StringConcat { left, right } => {
                let mut reporter = reporter;
                self.read_or_consume_operand(
                    states,
                    refinements,
                    left,
                    span,
                    reporter.as_deref_mut(),
                );
                self.read_or_consume_operand(states, refinements, right, span, reporter);
            }
            Rvalue::Unary { op, operand } => {
                let mut reporter = reporter;
                if let Some((target, reason)) = self
                    .classify_task_handle_unary_operand_with_refinements(*op, operand, refinements)
                {
                    self.check_moved_use(
                        states,
                        target.local,
                        &target.path,
                        UseSite::normal(span),
                        reporter.as_deref_mut(),
                    );
                    self.apply_consume(states, target.local, &target.path, span, reason, reporter);
                } else {
                    if *op == UnaryOp::AddressOf {
                        self.reject_address_of_a_drop_type(operand, span, reporter.as_deref_mut());
                    }
                    self.read_operand(states, refinements, operand, span, reporter);
                }
            }
            Rvalue::Question(operand) | Rvalue::Cast { operand, .. } => {
                self.read_operand(states, refinements, operand, span, reporter)
            }
            Rvalue::AggregateTupleStruct { items, .. } => {
                let mut reporter = reporter;
                for item in items {
                    self.read_or_consume_operand(
                        states,
                        refinements,
                        item,
                        span,
                        reporter.as_deref_mut(),
                    );
                }
            }
            Rvalue::AggregateStruct { fields, .. } => {
                let mut reporter = reporter;
                for field in fields {
                    self.read_or_consume_operand(
                        states,
                        refinements,
                        &field.value,
                        span,
                        reporter.as_deref_mut(),
                    );
                }
            }
            Rvalue::Closure { closure } => {
                let closure_decl = self.body.closure(*closure);
                self.apply_closure_capture_effects(
                    states,
                    closure_decl.is_move,
                    &closure_decl.captures,
                    reporter,
                );
            }
            // `sizeof(T)` reads a layout, not a value, so it borrows nothing.
            Rvalue::SizeOf { .. } | Rvalue::OpaqueExpr(_) => {}
        }
    }

    /// 拒绝把「有主」的值的一部分从它所在的容器里搬出去。
    ///
    /// 带析构的值是一个整体：析构函数拿到的是完整值，它按约定释放自己手里的
    /// 每一个字段/元素/payload。把一个部分单独搬走，等于在容器里穿一个洞，
    /// 容器退出作用域时仍按整值析构，同一块内存就会释放两次。所以这里只有
    /// 一条规则：**这种值只能整值移动**（`let b = a`、`take(a)`、`return a`、
    /// `return self`），不能拆开搬。
    ///
    /// 触发条件不是「容器自己有 `impl Drop`」这一个事实，而是两种「容器会为
    /// 自己持有的东西负责」的情形：
    /// - 容器有 `impl Drop`：析构函数可能释放任何手工所有权字段，包括
    ///   `String`/`Bytes` 这种不进 `Drop` 表的内建（它们由调用方
    ///   `free_string` 手工释放），所以只要搬走的不是位拷贝，就是洞；
    /// - 容器自己没有 `Drop`，但字段析构链上挂着可析构类型：搬走那个字段
    ///   同样穿洞。
    ///
    /// 读可复制字段（`guard.tag` 是 `Int`）不是搬，放行。析构函数体**不是**
    /// 例外（M6a 收回了 G17 的放行）：`fn drop(move self)` 只把整值所有权
    /// 交进来一次，字段 glue 在析构体之后仍按「整值」无条件跑一遍，从 `self`
    /// 搬走一个带析构的字段会让同一块资源被释放两次（探针 38：`run=101`）。
    /// 析构体只读字段；要转移字段所有权需要后续的 `mem::take` 类 API。
    fn reject_field_move_out_of_a_drop_type(
        &self,
        source: &Operand,
        span: ql_span::Span,
        reporter: Option<&mut Reporter>,
    ) {
        let Some(reporter) = reporter else {
            return;
        };
        let Operand::Place(place) = source else {
            return;
        };
        // 走原始指针的路径命名的不是本帧拥有的值：`*self.record` 读的是指针
        // 指向的东西，没有作用域出口会析构它。
        if place
            .projections
            .iter()
            .any(|projection| matches!(projection, ProjectionElem::Deref))
        {
            return;
        }
        // 枚举 payload 的搬出走 `BindPattern`，不走投影，由
        // `reject_enum_payload_move` 负责；这里只管字段、元组槽位、数组元素。
        let Some(element) = self.moved_part_element(place) else {
            return;
        };
        let Some(moved_ty) = self.place_ty(place) else {
            return;
        };
        let Some(ty) = self.local_ty(place.base) else {
            return;
        };
        let has_own_drop = self.typeck.drop_impls().method(&ty).is_some();
        let owns_field_glue = self.typeck.drop_impls().contains_ty(&ty);
        // 容器不为自己手里的东西负责（没有 `Drop`、字段析构链也断在可复制处），
        // 搬走一部分不会留下任何会再被释放的洞。
        if !has_own_drop && !owns_field_glue {
            return;
        }
        let name = self.body.local(place.base).name.clone();
        // (G18) 借用接收者的部分搬出：这里挡住它的理由不是「容器析构洞」，而是
        // 「借来的值不能拆搬」——被调方只拿了一次借用，调用方在调用点没有交出
        // 任何部分的所有权，作用域出口仍按整值析构自己那个值。与 G15 的整值
        // 搬出同族，措辞走同一张表；`has_own_drop` 为真时仍按 `Drop` 优先规则
        // 措辞（类型自己的析构契约更强，且既有负例已锁定那套措辞）。
        if !has_own_drop && self.receiver_local == Some(place.base) {
            if let Some(kind) = self.borrowed_receiver_kind() {
                if self.typeck.drop_impls().needs_drop(&moved_ty) {
                    self.report_borrowed_receiver_partial_move(
                        place.base, kind, &element, &name, span, reporter,
                    );
                    return;
                }
            }
        }
        // 两种情形的措辞不同，因为读者要知道是哪条规则挡住了自己：
        // 有自有 `Drop` 时搬走任何非位拷贝的部分都不行（析构函数可能手工
        // 释放任何字段）；只有字段析构链时，只有搬走「带析构的那部分」才
        // 穿洞，搬可复制部分不产生第二个所有者。
        let owns = if has_own_drop {
            if self.is_copyable_part(&moved_ty) {
                return;
            }
            format!("type `{ty}` implements `Drop`")
        } else if self.typeck.drop_impls().needs_drop(&moved_ty) {
            // 静态字段/枚举槽位/定长元素路径按「每个有析构的叶子」跟踪：
            // 搬走后 MIR 清掉该叶子的 flag，容器出口只析构仍然在位的叶子，
            // 因此搬走一部分不再留下会被二次释放的洞。`owning_leaf_paths`
            // 与 lowering 登记叶子 flag 用的是同一个判据（放行必须对应一个
            // 确有 flag 可清的局部，否则 checker 与 MIR 就会脱节）。
            let static_path = place.projections.iter().all(|projection| match projection {
                ProjectionElem::Field(_) | ProjectionElem::TupleIndex(_) => true,
                ProjectionElem::Index(index) => {
                    matches!(index.as_ref(), Operand::Constant(Constant::Integer { .. }))
                }
                ProjectionElem::Deref => false,
            });
            // move self 接收者仍保守拒绝：析构体的作者可能依赖 self 在
            // 析构时还是完整的（即使这里只有字段析构链），从接收者身上搬走
            // 一部分会让「析构器看到的 self」与调用方期望的所有权转移脱节。
            // 普通局部/参数的子树搬移不受影响。
            let is_move_receiver = self.receiver_local == Some(place.base)
                && matches!(
                    self.function.params.first(),
                    Some(Param::Receiver(receiver)) if receiver.kind == ReceiverKind::Move
                );
            if static_path
                && !is_move_receiver
                && self.typeck.drop_impls().owning_leaf_paths(&ty).is_some()
                && self.body.has_partial_drops(place.base)
            {
                return;
            }
            format!("type `{ty}` owns a value of type `{moved_ty}`, which has a destructor")
        } else {
            return;
        };
        reporter.diagnostics.push(
            Diagnostic::error(format!(
                "cannot move out of {element} of `{name}` because {owns}"
            ))
            .with_label(Label::new(span).with_message(
                "this move leaves a hole in a value its destructor still expects to be whole",
            )),
        );
    }

    /// 当前 body 的接收者是不是「借来的」——`&self` / `&mut self` / `var self`
    /// （以及旧拼写里按只读引用处理的裸 `self`）。
    ///
    /// 这些接收者在 MIR 里是调用方 place 的引用，不是本帧拥有的值，退出作用域
    /// 时也不登记析构；只有 `move self` 是真正的所有权转移。
    fn borrowed_receiver_kind(&self) -> Option<ReceiverKind> {
        match self.function.params.first() {
            Some(Param::Receiver(receiver)) if receiver.kind != ReceiverKind::Move => {
                Some(receiver.kind)
            }
            _ => None,
        }
    }

    /// 拒绝从「借用的接收者」里整值搬出（G15）。
    ///
    /// `&self` / `&mut self` / `var self` 借的是调用方的 place：调用方在调用点
    /// 没有交出所有权，作用域出口仍会析构自己那个值。被调方若把这个值按值交给
    /// 参数、转发给 `move self` 方法或 `return` 出去，被调方析构一次、调用方再
    /// 析构一次——同一个值被销毁两次（`var self` 转发 `move self`、`&self` 直接
    /// `return self` 都有运行期探针实测到析构器跑两次）。
    ///
    /// 只有 `move self` 放行：调用方在调用点就知道所有权走了。返回是否报过错；
    /// 报过就不再登记这次移动，免得同一 body 里后续读 `self` 再报一串
    /// used-after-move 噪音。
    fn reject_move_of_a_borrowed_receiver(
        &self,
        local: MirLocalId,
        path: &[MovePathSegment],
        span: ql_span::Span,
        reporter: Option<&mut Reporter>,
    ) -> bool {
        let Some(reporter) = reporter else {
            return false;
        };
        if !path.is_empty() {
            return false;
        }
        if self.receiver_local != Some(local) {
            return false;
        }
        let Some(kind) = self.borrowed_receiver_kind() else {
            return false;
        };
        let Some(ty) = self.local_ty(local) else {
            return false;
        };
        if !self.typeck.drop_impls().contains_ty(&ty) {
            return false;
        }
        let Some((receiver, borrow)) = Self::borrowed_receiver_wording(kind) else {
            return false;
        };
        if !reporter.borrowed_receiver_moves.insert((local, span)) {
            return true;
        }
        reporter.diagnostics.push(
            Diagnostic::error(format!(
                "cannot move out of `self` in a {receiver} method because the receiver is \
                 {borrow} of the caller's value, which the caller still owns and destroys"
            ))
            .with_label(Label::new(span).with_message(
                "the caller owns the original, so the value would be destroyed here and again \
                 by the caller",
            )),
        );
        true
    }

    /// 借用接收者诊断里「接收者拼写 / 借用种类」的措辞表（G15 与 G18 共用）。
    ///
    /// 裸 `self`（`ReadOnly`）对无析构类型按只读引用处理；有析构类型的声明已在
    /// `check_owning_receivers` 被拒，这里兜住其余还能走到的形状。
    fn borrowed_receiver_wording(kind: ReceiverKind) -> Option<(&'static str, &'static str)> {
        match kind {
            ReceiverKind::Shared => Some(("`&self`", "a borrowed reference")),
            ReceiverKind::Exclusive => Some(("`&mut self`", "a mutably borrowed reference")),
            ReceiverKind::Mutable => Some(("`var self`", "an in-place borrow")),
            ReceiverKind::ReadOnly => Some(("`self`", "a borrowed reference")),
            ReceiverKind::Move => None,
        }
    }

    /// 借用接收者的「部分搬出」诊断（G18）。
    ///
    /// 与 G15 的整值搬出同族：两者都违反「借用不转移所有权」。区别只在搬走的
    /// 是整值还是其中一个部分，所以措辞共用一张表、去重共用同一个
    /// `borrowed_receiver_moves` 集合（同一 `(local, span)` 只报一次，避免
    /// 同一处搬出在读取路径与消费路径上各报一条）。
    fn report_borrowed_receiver_partial_move(
        &self,
        local: MirLocalId,
        kind: ReceiverKind,
        element: &str,
        name: &str,
        span: ql_span::Span,
        reporter: &mut Reporter,
    ) {
        let Some((receiver, borrow)) = Self::borrowed_receiver_wording(kind) else {
            return;
        };
        if !reporter.borrowed_receiver_moves.insert((local, span)) {
            return;
        }
        reporter.diagnostics.push(
            Diagnostic::error(format!(
                "cannot move out of {element} of `{name}` in a {receiver} method because the \
                 receiver is {borrow} of the caller's value, which the caller still owns and \
                 destroys"
            ))
            .with_label(Label::new(span).with_message(
                "this move leaves a hole in a value the caller still owns and will destroy",
            )),
        );
    }

    /// 搬出位置在诊断里的措辞（`field \`x\`` / `tuple slot 0` / `an element`）。
    ///
    /// 元组下标在 MIR 里与数组下标共用 `Index` 投影，按容器类型决定措辞：
    /// `t[0]` 说的是「tuple slot 0」而不是「an element」。前导 `Deref` 跳过：
    /// `(*p).field` 命名的是指针指向的位置，诊断里说它的字段即可。
    fn moved_part_element(&self, place: &Place) -> Option<String> {
        match place
            .projections
            .iter()
            .find(|projection| !matches!(projection, ProjectionElem::Deref))?
        {
            ProjectionElem::Field(field) => Some(format!("field `{field}`")),
            ProjectionElem::TupleIndex(index) => Some(format!("tuple slot {index}")),
            ProjectionElem::Index(index) => Some(match (self.local_ty(place.base), &**index) {
                (Some(Ty::Tuple(_)), Operand::Constant(Constant::Integer { value, .. })) => {
                    format!("tuple slot {}", value.trim())
                }
                _ => "an element".to_owned(),
            }),
            ProjectionElem::Deref => None,
        }
    }

    /// 被调函数的接收者若按引用接收（`&self`/`&mut self`/`var self`/裸 `self`），
    /// 返回它的接收者种类；`move self` 与普通函数返回 `None`。
    fn call_receiver_kind(&self, callee: &Operand) -> Option<ReceiverKind> {
        let Operand::Constant(Constant::Function { function, .. }) = callee else {
            return None;
        };
        match self.hir.function(*function).params.first() {
            Some(Param::Receiver(receiver)) if receiver.kind != ReceiverKind::Move => {
                Some(receiver.kind)
            }
            _ => None,
        }
    }

    /// 一个值能否「复制着离开」容器而不在容器里留洞。
    ///
    /// 标量、原始指针、以及不带析构的普通聚合都是位拷贝：容器里那个值仍然
    /// 完整有效，读出去不构成移动。`String`/`Bytes` 是两个特殊的内建：它们
    /// 不在 `Drop` 表里（用户不能给它们实现 `Drop`，只能 `free_string`/
    /// `release_bytes` 手工释放），但一份拷贝就是第二个所有者，所以这里按
    /// 「不可复制」处理；否则 `return self.text` 这种搬法会绕过整值移动规则。
    fn is_copyable_part(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Builtin(BuiltinType::String | BuiltinType::Bytes) => false,
            Ty::Builtin(_) | Ty::Pointer { .. } => true,
            Ty::Array { element, .. } => self.is_copyable_part(element),
            Ty::Tuple(items) => items.iter().all(|item| self.is_copyable_part(item)),
            // 「不带析构的普通聚合」在本语言里可复制（`struct Plain { value: Int }`
            // 可以连读两次），所以只有 `Drop` 表说它拥有东西时才不可复制。
            Ty::Item { .. } => !self.typeck.drop_impls().needs_drop(ty),
            Ty::Unknown
            | Ty::Generic(_)
            | Ty::Import { .. }
            | Ty::Named { .. }
            | Ty::TaskHandle(_)
            | Ty::Callable { .. } => false,
        }
    }

    /// 拒绝从枚举 payload 里搬出「有主」的值。
    ///
    /// 枚举自己没有析构 glue（见 `ql-mir` 的 `emit_aggregate_takes_ownership`：
    /// 构造枚举时不从来源局部里拿所有权，枚举值退出作用域也不销毁 payload）。
    /// 但 `match` 把 payload 绑进绑定时会按普通绑定登记析构，于是同一个值出现
    /// 两个所有者：来源局部作用域出口析构一次，绑定析构一次。按「带析构的值
    /// 只能整值移动」的规则，这种拆 payload 的搬出直接拒绝；要取出整值就把
    /// 它作为整体传进/传出，而不是从枚举里抠出来。
    ///
    /// 只看不可复制 payload（`Box[Owned]`）；`Option[String]` 的 payload 是
    /// `String`，它没有自动析构，抠出来不会二次释放，保持现状以便 stdlib 继续用。
    fn reject_enum_payload_move(
        &self,
        pattern: hir::PatternId,
        _source: &Operand,
        span: ql_span::Span,
        reporter: Option<&mut Reporter>,
    ) {
        let Some(reporter) = reporter else {
            return;
        };
        // 枚举 payload 的搬出同样是「搬零件」：析构函数体不是例外（M6a 收回
        // G17），因为析构体之后 payload glue 仍按整值无条件跑一遍。要取出整值
        // 就把枚举作为整体传进/传出。
        // 这个语句是不是在拆枚举？MIR 的 payload 绑定语句只带模式与来源，而
        // 来源通常是 match 的临时局部（没有类型记录），所以按模式的匹配类型
        // 判断：类型检查器为每个模式记下它匹配的那个值的类型，变体模式的匹配
        // 类型就是枚举本身。
        let Some(pattern_ty) = self.typeck.pattern_ty(pattern) else {
            return;
        };
        let Ty::Item { item_id, .. } = pattern_ty else {
            return;
        };
        if !matches!(self.hir.item(*item_id).kind, ItemKind::Enum(_)) {
            return;
        }
        let Some(payload_ty) = self.droppable_pattern_binding_ty(pattern) else {
            return;
        };
        // 整值绑定不是搬 payload：模式本身就是 `let whole = maybe` 这种纯绑定
        // 时，绑定拿到的所有权来自整值移动，与「从变体里抠出一个字段」无关
        // （探针 30c 曾是误报）。只有出现在变体模式（TupleStruct/Struct）里的
        // 绑定才是真正的 payload 搬出。
        if matches!(self.hir.pattern(pattern).kind, hir::PatternKind::Binding(_)) {
            return;
        }
        reporter.diagnostics.push(
            Diagnostic::error(format!(
                "cannot move a payload out of an enum value because the payload is a value of \
                 type `{payload_ty}`, which has a destructor"
            ))
            .with_label(Label::new(span).with_message(
                "the binding would own a second copy of a value the enum value still owns, so \
                 it would be destroyed twice",
            )),
        );
    }

    /// `match` 的模式绑定把带析构的字段从 scrutinee 里搬出来。
    ///
    /// MIR 降级会先把 scrutinee materialize 成一个临时局部（复制），再从这个
    /// **副本**里摘字段：副本是临时局部，不登记析构；来源局部的 drop flag 也没
    /// 有在搬出时被清掉。arm 的绑定却照常登记析构，于是同一个值有两个所有者
    /// ——来源局部在作用域出口析构一次，绑定再析构一次。按「带析构的值只能整
    /// 值移动」的规则（M6a），这种拆字段直接拒绝；要拆就先 `let` 解构（那里
    /// 来源的所有权会被真正搬走），或者在模式里绑定整个值。
    ///
    /// 只针对 match arm 里的模式绑定：`let` 解构的绑定在块作用域里，MIR 的
    /// `emit_move_clears` 会清掉来源的 drop flag，所有权转移是正确的，不受影
    /// 响。可复制字段（例如 `Point { x, y }` 里的 `Int`）不登记析构，同样不受
    /// 影响。
    fn reject_match_arm_field_move(
        &self,
        pattern: hir::PatternId,
        span: ql_span::Span,
        reporter: Option<&mut Reporter>,
    ) {
        let Some(reporter) = reporter else {
            return;
        };
        // 整值绑定不是拆字段：所有权来自整值的移动。
        if matches!(self.hir.pattern(pattern).kind, hir::PatternKind::Binding(_)) {
            return;
        }
        // 只有登记在 match arm 作用域里的绑定才会在 arm 出口析构；块作用域里的
        // `let` 解构是正确转移，不拦。
        let in_match_arm = self
            .binding_pattern_mir_locals(pattern)
            .iter()
            .any(|local| {
                matches!(
                    self.body.scope(self.body.local(*local).scope).kind,
                    ScopeKind::MatchArm
                )
            });
        if !in_match_arm {
            return;
        }
        let Some(matched_ty) = self.typeck.pattern_ty(pattern) else {
            return;
        };
        // 枚举 payload 的搬出另有 `reject_enum_payload_move`，避免重复报错。
        if let Ty::Item { item_id, .. } = matched_ty {
            if matches!(self.hir.item(*item_id).kind, ItemKind::Enum(_)) {
                return;
            }
            let drop_impls = self.typeck.drop_impls();
            if !drop_impls.contains_ty(matched_ty) && drop_impls.method(matched_ty).is_none() {
                return;
            }
        } else if !self.typeck.drop_impls().contains_ty(matched_ty) {
            // 元组/数组 scrutinee：只有本身带析构 glue 才可能既拥有字段又让绑定
            // 再析构一次。
            return;
        }
        let Some(binding_ty) = self.droppable_pattern_binding_ty(pattern) else {
            return;
        };
        reporter.diagnostics.push(
            Diagnostic::error(format!(
                "cannot move a field with a destructor out of a `match` scrutinee because the \
                 bound value has type `{binding_ty}`, which has a destructor"
            ))
            .with_label(Label::new(span).with_message(
                "the match keeps ownership of the scrutinee while the pattern binding would also \
                 register a destructor for this value, so it would be destroyed twice; bind the \
                 whole value or destructure it with `let` first",
            )),
        );
    }

    /// 模式里第一个「有主」（可析构）绑定的类型，没有则 `None`。
    fn droppable_pattern_binding_ty(&self, pattern: hir::PatternId) -> Option<Ty> {
        let pattern = self.hir.pattern(pattern);
        match &pattern.kind {
            hir::PatternKind::Binding(local) => {
                let local = *self.binding_locals.get(local)?;
                let ty = self.local_ty(local)?;
                self.typeck.drop_impls().needs_drop(&ty).then_some(ty)
            }
            hir::PatternKind::Tuple(items) | hir::PatternKind::Array(items) => items
                .iter()
                .find_map(|item| self.droppable_pattern_binding_ty(*item)),
            hir::PatternKind::TupleStruct { items, .. } => items
                .iter()
                .find_map(|item| self.droppable_pattern_binding_ty(*item)),
            hir::PatternKind::Struct { fields, .. } => fields
                .iter()
                .find_map(|field| self.droppable_pattern_binding_ty(field.pattern)),
            hir::PatternKind::Path(_)
            | hir::PatternKind::Integer(_)
            | hir::PatternKind::String(_)
            | hir::PatternKind::Bool(_)
            | hir::PatternKind::NoneLiteral
            | hir::PatternKind::Wildcard => None,
        }
    }

    /// Reject taking the address of a value whose type has a destructor.
    ///
    /// A raw pointer is not tied to a scope, so a pointer into a droppable
    /// value can outlive it trivially: the value is destroyed when its block
    /// ends, and the pointer then names dead storage. Nothing in this language
    /// proves the pointer dies first, and the design keeps this conservative on
    /// purpose: a value with a destructor cannot be addressed.
    fn reject_address_of_a_drop_type(
        &self,
        source: &Operand,
        span: ql_span::Span,
        reporter: Option<&mut Reporter>,
    ) {
        let Some(reporter) = reporter else {
            return;
        };
        let Operand::Place(place) = source else {
            return;
        };
        let Some(ty) = self.place_ty(place) else {
            return;
        };
        if !self.typeck.drop_impls().needs_drop(&ty) {
            return;
        }
        // The receiver place is already borrowed storage: a `self` / `var self`
        // receiver names the caller's value rather than owning one of this frame,
        // so `&self` hands out the caller's own place and inherits the
        // receiver's lifetime instead of naming a value this frame destroys. The
        // bridge needs exactly that to forward a reference receiver without
        // copying it into a second owner.
        if place.projections.is_empty()
            && matches!(
                self.body.local(place.base).origin,
                ql_mir::LocalOrigin::Receiver
            )
        {
            return;
        }

        reporter.diagnostics.push(
            Diagnostic::error(format!(
                "cannot take the address of a value of type `{ty}` because it has a destructor"
            ))
            .with_label(Label::new(span).with_message(
                "this pointer can outlive the value, which is destroyed when its scope exits",
            )),
        );
    }

    /// Read `operand`, or move it out when its type has a destructor.
    fn read_or_consume_operand(
        &self,
        states: &mut [LocalState],
        refinements: &[IndexRefinement],
        operand: &Operand,
        span: ql_span::Span,
        reporter: Option<&mut Reporter>,
    ) {
        let mut reporter = reporter;
        // A by-value operand is the only place a value can leave a container,
        // so this is where the hole appears; whether the operand really does
        // leave a droppable container is decided by the callee.
        self.reject_field_move_out_of_a_drop_type(operand, span, reporter.as_deref_mut());
        if self.consume_droppable_place(states, refinements, operand, span, reporter.as_deref_mut())
        {
            return;
        }
        self.read_operand(states, refinements, operand, span, reporter);
    }

    /// Move the value of `operand` out of its local when that type is not
    /// copyable because it has a `Drop` implementation.
    ///
    /// Returns whether it consumed the value, so the caller does not also read it.
    fn consume_droppable_place(
        &self,
        states: &mut [LocalState],
        refinements: &[IndexRefinement],
        operand: &Operand,
        span: ql_span::Span,
        mut reporter: Option<&mut Reporter>,
    ) -> bool {
        let Operand::Place(place) = operand else {
            return false;
        };
        let Some(place_ty) = self.place_ty(place) else {
            return false;
        };
        // Reading one field of a droppable value is not a move of the value: the
        // value as a whole is what its destructor owns, and moving a field out
        // of it is rejected on its own. A destructor that reads two fields of
        // `self` must not consume `self` at the first one. (M6b2 does allow a
        // static field out of a *drop-glue-only* container; that branch below.)
        if !place.projections.is_empty() {
            let Some(root_ty) = self.local_ty(place.base) else {
                return false;
            };
            // A type with its own `Drop` still owns its fields as a whole and the
            // move stays rejected; recording it would only add noise to the
            // rejection the caller already reported.
            if self.typeck.drop_impls().method(&root_ty).is_some() {
                return false;
            }
            if !self.typeck.drop_impls().contains_ty(&root_ty) {
                return false;
            }
            if !self.typeck.drop_impls().needs_drop(&place_ty) && !place_ty.contains_generic() {
                return false;
            }
            let Some(target) = self.move_target_for_place_with_refinements(place, refinements)
            else {
                return false;
            };
            self.check_moved_use(
                states,
                target.local,
                &target.path,
                UseSite::normal(span),
                reporter.as_deref_mut(),
            );
            self.apply_consume(
                states,
                target.local,
                &target.path,
                span,
                MoveReason::MoveDroppableValue,
                reporter,
            );
            return true;
        }
        let Some(ty) = self.local_ty(place.base) else {
            return false;
        };
        if !self.typeck.drop_impls().contains_ty(&ty) {
            return false;
        }

        self.check_moved_use(
            states,
            place.base,
            &[],
            UseSite::normal(span),
            reporter.as_deref_mut(),
        );
        self.apply_consume(
            states,
            place.base,
            &[],
            span,
            MoveReason::MoveDroppableValue,
            reporter,
        );
        true
    }

    fn read_operand(
        &self,
        states: &mut [LocalState],
        refinements: &[IndexRefinement],
        operand: &Operand,
        span: ql_span::Span,
        reporter: Option<&mut Reporter>,
    ) {
        match operand {
            Operand::Place(place) => self.read_place(states, refinements, place, span, reporter),
            Operand::Constant(constant) => {
                self.read_constant(states, refinements, constant, span, reporter)
            }
        }
    }

    fn read_constant(
        &self,
        states: &mut [LocalState],
        refinements: &[IndexRefinement],
        constant: &Constant,
        span: ql_span::Span,
        reporter: Option<&mut Reporter>,
    ) {
        let _ = (states, refinements, span, reporter, constant);
    }

    fn read_place(
        &self,
        states: &mut [LocalState],
        refinements: &[IndexRefinement],
        place: &Place,
        span: ql_span::Span,
        reporter: Option<&mut Reporter>,
    ) {
        let mut reporter = reporter;
        let (local, path) = if let Some(target) = self
            .task_handle_target_for_operand_with_refinements(
                &Operand::Place(place.clone()),
                refinements,
            ) {
            (target.local, target.path)
        } else if place.projections.is_empty() {
            (place.base, Vec::new())
        } else {
            (
                place.base,
                self.move_target_for_place_with_refinements(place, refinements)
                    .map(|target| target.path)
                    .unwrap_or_default(),
            )
        };
        self.check_moved_use(
            states,
            local,
            &path,
            UseSite::normal(span),
            reporter.as_deref_mut(),
        );
        self.record_event(reporter.as_deref_mut(), span, local, LocalEventKind::Read);

        for projection in &place.projections {
            if let ProjectionElem::Index(operand) = projection {
                self.read_operand(states, refinements, operand, span, reporter.as_deref_mut());
            }
        }
    }

    /// 判断归一化后的移动路径能否被精确跟踪。
    ///
    /// 动态下标（`tasks[index]`）在没有索引细化的上下文里只能退化成
    /// 「动态下标」段，消费这类路径会误伤合法的「先读后原地重建」写法，
    /// 因此只做读取，并把该子集作为已知缺口记录在报告里。
    fn is_precise_task_handle_move_path(path: &[MovePathSegment]) -> bool {
        !path.iter().any(|segment| {
            matches!(
                segment,
                MovePathSegment::DynamicArrayIndexLocal(_)
                    | MovePathSegment::DynamicArrayIndexPath { .. }
                    | MovePathSegment::DynamicArrayIndex
            )
        })
    }

    /// 归一化任务语句（`TaskJoin` / `TaskCancel`）的接收者。
    ///
    /// MIR 会把 join/cancel 的接收者先物化到临时量（保证接收者先求值），
    /// 临时量本身没有类型信息，所以这里沿 `immutable_temp_places` 回到被
    /// 物化的源 place，再走既有的 `task_handle_target_for_operand` 归一化。
    fn task_statement_operand_target(
        &self,
        operand: &Operand,
        refinements: &[IndexRefinement],
    ) -> Option<MoveTarget> {
        if let Some(target) =
            self.task_handle_target_for_operand_with_refinements(operand, refinements)
        {
            return Some(target);
        }
        let Operand::Place(place) = operand else {
            return None;
        };
        if !place.projections.is_empty() {
            return None;
        }
        let source = self.immutable_temp_places.get(&place.base)?;
        self.task_handle_target_for_operand_with_refinements(
            &Operand::Place(source.clone()),
            refinements,
        )
    }

    ///
    /// 消费 `join` / `cancel` 的接收者（T-01/T-03：句柄恰好消费一次）。
    ///
    /// 复用既有的 moved/consumed 路径判定：`task_handle_target_for_operand`
    /// 会把字段投影、元组/数组静态下标与跨调用别名归一化到「根局部 + 路径」，
    /// 第一次消费记录路径移动，第二次消费经 `check_moved_use` 报
    /// use-after-move；赋值/重新绑定由既有的 `write_move_target` 清除对应
    /// 路径，不需要另造并行检查器。
    fn consume_task_handle_operand(
        &self,
        states: &mut [LocalState],
        refinements: &[IndexRefinement],
        operand: &Operand,
        span: ql_span::Span,
        reason: MoveReason,
        reporter: Option<&mut Reporter>,
    ) {
        let mut reporter = reporter;
        let target = self
            .task_statement_operand_target(operand, refinements)
            .filter(|target| Self::is_precise_task_handle_move_path(&target.path));
        let Some(target) = target else {
            // 非 Task 操作数（typeck 已报错后的恢复路径）或无法精确归一化
            // 的动态下标：退化为只读，保持改动前的行为。
            self.read_operand(states, refinements, operand, span, reporter);
            return;
        };
        self.check_moved_use(
            states,
            target.local,
            &target.path,
            UseSite::normal(span),
            reporter.as_deref_mut(),
        );
        self.apply_consume(
            states,
            target.local,
            &target.path,
            span,
            reason,
            reporter.as_deref_mut(),
        );
    }

    fn classify_move_receiver_operand(
        &self,
        states: &[LocalState],
        callee: &Operand,
        args: &[CallArgument],
        span: ql_span::Span,
        reporter: Option<&mut Reporter>,
    ) -> Option<(MirLocalId, MoveReason)> {
        match callee {
            Operand::Place(place) => {
                // P3.2 intentionally only models direct-local receivers. Projection-sensitive
                // consumption needs a later place-aware analysis instead of ad hoc rules here.
                let Some(ProjectionElem::Field(method_name)) = place.projections.last() else {
                    return None;
                };
                if place.projections.len() != 1 {
                    return None;
                }

                let receiver_ty = self.local_ty(place.base)?;
                let reason = self.unique_move_receiver_reason(&receiver_ty, method_name)?;

                self.check_moved_use(states, place.base, &[], UseSite::normal(span), reporter);

                Some((place.base, reason))
            }
            Operand::Constant(Constant::Function { function, .. }) => {
                let function = self.hir.function(*function);
                let Some(Param::Receiver(receiver)) = function.params.first() else {
                    return None;
                };
                if receiver.kind != ReceiverKind::Move {
                    return None;
                }

                let Operand::Place(place) = &args.first()?.value else {
                    return None;
                };
                if !place.projections.is_empty() {
                    return None;
                }

                let receiver_ty = self.local_ty(place.base)?;
                let reason = self.unique_move_receiver_reason(&receiver_ty, &function.name)?;
                self.check_moved_use(states, place.base, &[], UseSite::normal(span), reporter);

                Some((place.base, reason))
            }
            Operand::Constant(_) => None,
        }
    }

    /// Whether `callee` is a method taking its receiver by reference.
    ///
    /// Only a direct `impl`/`extend` method names the receiver kind here; a
    /// call through a value or a function pointer passes every argument by value.
    fn call_receiver_is_a_reference(&self, callee: &Operand) -> bool {
        self.call_receiver_kind(callee).is_some()
    }

    fn classify_task_handle_unary_operand_with_refinements(
        &self,
        op: UnaryOp,
        operand: &Operand,
        refinements: &[IndexRefinement],
    ) -> Option<(MoveTarget, MoveReason)> {
        let target = self.task_handle_target_for_operand_with_refinements(operand, refinements)?;

        match op {
            UnaryOp::Await => Some((target, MoveReason::AwaitTaskHandle)),
            UnaryOp::Spawn => Some((target, MoveReason::SpawnTaskHandle)),
            UnaryOp::Not => None,
            UnaryOp::BitNot => None,
            UnaryOp::Neg => None,
            UnaryOp::Deref => None,
            UnaryOp::AddressOf => None,
        }
    }

    fn classify_task_handle_return_rvalue_with_refinements(
        &self,
        place: &Place,
        value: &Rvalue,
        refinements: &[IndexRefinement],
    ) -> Option<(MoveTarget, MoveReason)> {
        if !place.projections.is_empty() || place.base != self.body.return_local {
            return None;
        }
        let Rvalue::Use(operand) = value else {
            return None;
        };
        let target = self.task_handle_target_for_operand_with_refinements(operand, refinements)?;
        Some((target, MoveReason::ReturnTaskHandle))
    }

    fn apply_consume(
        &self,
        states: &mut [LocalState],
        local: MirLocalId,
        path: &[MovePathSegment],
        span: ql_span::Span,
        reason: MoveReason,
        mut reporter: Option<&mut Reporter>,
    ) {
        // 借用的接收者只能读或原地写，整个搬走会把调用方仍然拥有的值也析构掉
        // （G15）；这是所有「整值移动」的共同收口点，放在这里一次覆盖
        // `read_or_consume_operand` 与 `classify_move_receiver_operand` 两条路径。
        if self.reject_move_of_a_borrowed_receiver(local, path, span, reporter.as_deref_mut()) {
            return;
        }
        self.record_event(
            reporter,
            span,
            local,
            LocalEventKind::Consume(reason.clone()),
        );
        let origin = MoveOrigin {
            span,
            reason,
            path: path.to_vec(),
        };
        let next = match &states[local.index()] {
            LocalState::Moved(existing) => LocalState::Moved(MoveInfo {
                certainty: MoveCertainty::Definite,
                origins: merge_origins(&existing.origins, std::slice::from_ref(&origin)),
                path_moves: record_path_move(&existing.path_moves, path, &origin),
            }),
            LocalState::Unavailable | LocalState::Available => LocalState::Moved(MoveInfo {
                certainty: MoveCertainty::Definite,
                origins: vec![origin.clone()],
                path_moves: vec![PathMoveInfo {
                    path: path.to_vec(),
                    certainty: MoveCertainty::Definite,
                    origins: vec![origin],
                }],
            }),
        };
        states[local.index()] = next;
    }

    fn read_local(
        &self,
        states: &[LocalState],
        local: MirLocalId,
        use_site: UseSite,
        reporter: Option<&mut Reporter>,
    ) {
        let mut reporter = reporter;
        let target = if matches!(self.local_ty(local), Some(Ty::TaskHandle(_))) {
            self.task_handle_target_for_operand(&Operand::Place(Place {
                base: local,
                projections: Vec::new(),
            }))
        } else {
            None
        };
        let (local, path) = target
            .map(|target| (target.local, target.path))
            .unwrap_or((local, Vec::new()));
        self.check_moved_use(states, local, &path, use_site, reporter.as_deref_mut());
        self.record_event(reporter, use_site.span, local, LocalEventKind::Read);
    }

    fn write_local(
        &self,
        states: &mut [LocalState],
        local: MirLocalId,
        span: ql_span::Span,
        reporter: Option<&mut Reporter>,
    ) {
        self.record_event(reporter, span, local, LocalEventKind::Write);
        states[local.index()] = LocalState::Available;
    }

    fn write_move_target(
        &self,
        states: &mut [LocalState],
        local: MirLocalId,
        path: &[MovePathSegment],
        span: ql_span::Span,
        reporter: Option<&mut Reporter>,
    ) {
        if path.is_empty() {
            self.write_local(states, local, span, reporter);
            return;
        }

        self.record_event(reporter, span, local, LocalEventKind::Write);
        states[local.index()] = match &states[local.index()] {
            LocalState::Moved(info) => rebuild_local_state_from_path_moves(
                apply_reinitialized_path_moves(&info.path_moves, path),
            ),
            LocalState::Unavailable | LocalState::Available => LocalState::Available,
        };
    }

    fn read_place_indices(
        &self,
        states: &mut [LocalState],
        refinements: &[IndexRefinement],
        place: &Place,
        span: ql_span::Span,
        mut reporter: Option<&mut Reporter>,
    ) {
        for projection in &place.projections {
            if let ProjectionElem::Index(operand) = projection {
                self.read_operand(states, refinements, operand, span, reporter.as_deref_mut());
            }
        }
    }

    fn apply_closure_capture_effects(
        &self,
        states: &mut [LocalState],
        is_move: bool,
        captures: &[ql_mir::ClosureCapture],
        reporter: Option<&mut Reporter>,
    ) {
        let mut reporter = reporter;

        for capture in captures {
            if is_move {
                self.check_moved_use(
                    states,
                    capture.local,
                    &[],
                    UseSite::move_closure_capture(capture.span),
                    reporter.as_deref_mut(),
                );
                self.apply_consume(
                    states,
                    capture.local,
                    &[],
                    capture.span,
                    MoveReason::MoveClosureCapture,
                    reporter.as_deref_mut(),
                );
            } else {
                self.read_local(
                    states,
                    capture.local,
                    UseSite::closure_capture(capture.span),
                    reporter.as_deref_mut(),
                );
            }
        }
    }

    fn check_moved_use(
        &self,
        states: &[LocalState],
        local: MirLocalId,
        path: &[MovePathSegment],
        use_site: UseSite,
        reporter: Option<&mut Reporter>,
    ) {
        let Some(reporter) = reporter else {
            return;
        };
        let LocalState::Moved(info) = &states[local.index()] else {
            return;
        };
        let (certainty, origins) = if path.is_empty() {
            // Using the local as a whole also uses every path inside it, so a
            // partially moved container is not usable as a whole any more. The
            // empty path is a prefix of every move path, hence the summarizer
            // reports all of them.
            match summarize_overlapping_path_moves(&info.path_moves, path) {
                Some((path_certainty, path_origins)) => {
                    let certainty = if info.certainty == MoveCertainty::Definite
                        || path_certainty == MoveCertainty::Definite
                    {
                        MoveCertainty::Definite
                    } else {
                        MoveCertainty::Maybe
                    };
                    (
                        certainty,
                        merge_origins(&info.origins, path_origins.as_slice()),
                    )
                }
                None => (info.certainty, info.origins.clone()),
            }
        } else {
            summarize_overlapping_path_moves(&info.path_moves, path)
                .unwrap_or((MoveCertainty::Maybe, Vec::new()))
        };
        if origins.is_empty() {
            return;
        }

        let name = &self.body.local(local).name;
        let key = DiagnosticKey {
            local,
            use_span: use_site.span,
            certainty,
            origin_spans: origins.iter().map(|origin| origin.span).collect(),
        };
        if !reporter.emitted.insert(key) {
            return;
        }

        let mut diagnostic = match certainty {
            MoveCertainty::Definite => {
                Diagnostic::error(format!("local `{name}` was used after move"))
            }
            MoveCertainty::Maybe => Diagnostic::error(format!(
                "local `{name}` may have been moved on another control-flow path"
            )),
        }
        .with_label(Label::new(use_site.span).with_message(use_site.label));

        for origin in &origins {
            diagnostic = diagnostic.with_label(
                Label::new(origin.span)
                    .secondary()
                    .with_message(render_move_origin(origin)),
            );
        }

        if certainty == MoveCertainty::Maybe {
            diagnostic = diagnostic.with_note(
                "this local is only known to be moved on some incoming paths in the current checker",
            );
        }
        if let Some(note) = use_site.note {
            diagnostic = diagnostic.with_note(note);
        }

        reporter.diagnostics.push(diagnostic);
    }

    fn unique_move_receiver_reason(
        &self,
        receiver_ty: &Ty,
        method_name: &str,
    ) -> Option<MoveReason> {
        let mut matched_move = false;
        let mut matched_non_move = false;
        let mut total_candidates = 0usize;

        for &item_id in &self.hir.items {
            match &self.hir.item(item_id).kind {
                ItemKind::Impl(impl_block) => {
                    let target_ty = lower_type(self.hir, self.resolution, impl_block.target);
                    if receiver_ty.compatible_with(&target_ty) {
                        self.accumulate_method_candidates(
                            &impl_block.methods,
                            method_name,
                            &mut total_candidates,
                            &mut matched_move,
                            &mut matched_non_move,
                        );
                    }
                }
                ItemKind::Extend(extend_block) => {
                    let target_ty = lower_type(self.hir, self.resolution, extend_block.target);
                    if receiver_ty.compatible_with(&target_ty) {
                        self.accumulate_method_candidates(
                            &extend_block.methods,
                            method_name,
                            &mut total_candidates,
                            &mut matched_move,
                            &mut matched_non_move,
                        );
                    }
                }
                _ => {}
            }
        }

        if total_candidates == 1 && matched_move && !matched_non_move {
            Some(MoveReason::MoveSelfMethod {
                method_name: method_name.to_owned(),
            })
        } else {
            None
        }
    }

    fn accumulate_method_candidates(
        &self,
        methods: &[Function],
        method_name: &str,
        total_candidates: &mut usize,
        matched_move: &mut bool,
        matched_non_move: &mut bool,
    ) {
        for method in methods {
            if method.name != method_name {
                continue;
            }

            *total_candidates += 1;
            let is_move = matches!(
                method.params.first(),
                Some(Param::Receiver(receiver)) if receiver.kind == ReceiverKind::Move
            );
            if is_move {
                *matched_move = true;
            } else {
                *matched_non_move = true;
            }
        }
    }

    fn local_ty(&self, local: MirLocalId) -> Option<Ty> {
        match &self.body.local(local).origin {
            LocalOrigin::Binding(hir_local) => self.typeck.local_ty(*hir_local).cloned(),
            LocalOrigin::Param { index } => match &self.function.params[*index] {
                Param::Regular(param) => Some(lower_type(self.hir, self.resolution, param.ty)),
                Param::Receiver(_) => self.receiver_ty.clone(),
            },
            LocalOrigin::Receiver => self.receiver_ty.clone(),
            LocalOrigin::CapturedParam { .. } => None,
            LocalOrigin::ReturnSlot | LocalOrigin::Temp { .. } => None,
        }
    }

    fn local_for_resolution(&self, resolution: &ValueResolution) -> Option<MirLocalId> {
        match resolution {
            ValueResolution::Local(local) => self.binding_locals.get(local).copied(),
            ValueResolution::Param(binding) => self.param_locals.get(&binding.index).copied(),
            ValueResolution::SelfValue => self.receiver_local,
            ValueResolution::ArrayLengthGeneric(_) => None,
            ValueResolution::Function(_) => None,
            ValueResolution::Item(_) | ValueResolution::Import(_) => None,
        }
    }

    fn direct_local_for_expr(&self, expr_id: hir::ExprId) -> Option<MirLocalId> {
        match &self.hir.expr(expr_id).kind {
            hir::ExprKind::Name(_) => self
                .resolution
                .expr_resolution(expr_id)
                .and_then(|resolution| self.local_for_resolution(resolution)),
            _ => None,
        }
    }

    fn direct_task_handle_local(&self, local: MirLocalId) -> Option<MirLocalId> {
        let operand_ty = self.local_ty(local)?;
        if matches!(operand_ty, Ty::TaskHandle(_)) {
            Some(local)
        } else {
            None
        }
    }

    fn const_item_value_expr(&self, item_id: hir::ItemId) -> Option<hir::ExprId> {
        match &self.hir.item(item_id).kind {
            ItemKind::Const(global) | ItemKind::Static(global) => Some(global.value),
            _ => None,
        }
    }

    fn immutable_source_expr_for_local(&self, local: MirLocalId) -> Option<hir::ExprId> {
        match &self.body.local(local).origin {
            LocalOrigin::Binding(hir_local) => {
                self.immutable_binding_values.get(hir_local).copied()
            }
            LocalOrigin::Temp { .. } => self
                .immutable_temp_const_items
                .get(&local)
                .and_then(|item_id| self.const_item_value_expr(*item_id)),
            _ => None,
        }
    }

    fn move_target_for_place(&self, place: &Place) -> Option<MoveTarget> {
        self.move_target_for_place_with_refinements(place, &[])
    }

    fn move_target_for_place_with_refinements(
        &self,
        place: &Place,
        refinements: &[IndexRefinement],
    ) -> Option<MoveTarget> {
        let mut current_ty = self.local_ty(place.base)?;
        let mut path = Vec::new();

        for projection in &place.projections {
            let Some(next_ty) = self.project_place_ty_step(&current_ty, projection) else {
                return Some(MoveTarget {
                    local: place.base,
                    path: Vec::new(),
                });
            };
            match self.precise_move_path_step_with_refinements(&current_ty, projection, refinements)
            {
                Some(step) => path.push(step),
                None => {
                    return Some(MoveTarget {
                        local: place.base,
                        path: Vec::new(),
                    });
                }
            }
            current_ty = next_ty;
        }

        Some(MoveTarget {
            local: place.base,
            path,
        })
    }

    fn writable_move_target_for_place_with_refinements(
        &self,
        place: &Place,
        refinements: &[IndexRefinement],
    ) -> Option<MoveTarget> {
        let mut current_ty = self.local_ty(place.base)?;
        let mut path = Vec::new();

        for projection in &place.projections {
            let next_ty = self.project_place_ty_step(&current_ty, projection)?;
            path.push(self.precise_move_path_step_with_refinements(
                &current_ty,
                projection,
                refinements,
            )?);
            current_ty = next_ty;
        }

        Some(MoveTarget {
            local: place.base,
            path,
        })
    }

    fn precise_move_target_for_expr(&self, expr_id: hir::ExprId) -> Option<MoveTarget> {
        self.precise_move_target_for_expr_with_refinements(expr_id, &[])
    }

    fn precise_move_target_for_expr_with_refinements(
        &self,
        expr_id: hir::ExprId,
        refinements: &[IndexRefinement],
    ) -> Option<MoveTarget> {
        match &self.hir.expr(expr_id).kind {
            hir::ExprKind::Name(_) => self.direct_local_for_expr(expr_id).map(|local| MoveTarget {
                local,
                path: Vec::new(),
            }),
            hir::ExprKind::Member { object, field, .. } => {
                let mut target =
                    self.precise_move_target_for_expr_with_refinements(*object, refinements)?;
                target.path.push(MovePathSegment::Field(field.clone()));
                Some(target)
            }
            hir::ExprKind::Bracket { target, items } => {
                if items.len() != 1 {
                    return None;
                }
                let target_ty = self.typeck.expr_ty(*target)?;
                let mut target =
                    self.precise_move_target_for_expr_with_refinements(*target, refinements)?;
                target
                    .path
                    .push(match (target_ty, &self.hir.expr(items[0]).kind) {
                        (Ty::Tuple(_), hir::ExprKind::Integer(raw_index)) => {
                            MovePathSegment::TupleIndex(parse_usize_literal(raw_index)?)
                        }
                        (Ty::Array { .. }, hir::ExprKind::Integer(raw_index)) => {
                            MovePathSegment::ArrayIndex(parse_usize_literal(raw_index)?)
                        }
                        (Ty::Array { .. }, _) => self
                            .dynamic_array_move_path_step_for_expr_with_refinements(
                                items[0],
                                refinements,
                            ),
                        _ => return None,
                    });
                Some(target)
            }
            hir::ExprKind::Block(block) | hir::ExprKind::Unsafe(block) => {
                self.hir.block(*block).tail.and_then(|tail| {
                    self.precise_move_target_for_expr_with_refinements(tail, refinements)
                })
            }
            hir::ExprKind::Question(inner) | hir::ExprKind::Cast { expr: inner, .. } => {
                self.precise_move_target_for_expr_with_refinements(*inner, refinements)
            }
            _ => None,
        }
    }

    fn precise_move_path_step(
        &self,
        current_ty: &Ty,
        projection: &ProjectionElem,
    ) -> Option<MovePathSegment> {
        self.precise_move_path_step_with_refinements(current_ty, projection, &[])
    }

    fn precise_move_path_step_with_refinements(
        &self,
        current_ty: &Ty,
        projection: &ProjectionElem,
        refinements: &[IndexRefinement],
    ) -> Option<MovePathSegment> {
        match projection {
            ProjectionElem::Field(field) => Some(MovePathSegment::Field(field.clone())),
            ProjectionElem::TupleIndex(index) => match current_ty {
                Ty::Tuple(_) => Some(MovePathSegment::TupleIndex(*index)),
                _ => None,
            },
            ProjectionElem::Index(index) => match current_ty {
                Ty::Array { .. } => match &**index {
                    Operand::Constant(Constant::Integer { value: raw, .. }) => {
                        parse_usize_literal(raw).map(MovePathSegment::ArrayIndex)
                    }
                    _ => Some(
                        self.dynamic_array_move_path_step_for_operand_with_refinements(
                            index,
                            refinements,
                        ),
                    ),
                },
                Ty::Tuple(_) => match &**index {
                    Operand::Constant(Constant::Integer { value: raw, .. }) => {
                        parse_usize_literal(raw).map(MovePathSegment::TupleIndex)
                    }
                    _ => None,
                },
                _ => None,
            },
            ProjectionElem::Deref => None,
        }
    }

    fn fixed_array_index_value_for_operand(&self, operand: &Operand) -> Option<usize> {
        let mut visiting = ImmutableSourceVisit::default();
        self.fixed_array_index_value_for_operand_inner(operand, &mut visiting)
    }

    fn refined_fixed_array_index_value_for_operand(
        &self,
        operand: &Operand,
        refinements: &[IndexRefinement],
    ) -> Option<usize> {
        self.fixed_array_index_value_for_operand(operand)
            .or_else(|| self.index_refinement_value_for_operand(operand, refinements))
    }

    fn index_refinement_value_for_operand(
        &self,
        operand: &Operand,
        refinements: &[IndexRefinement],
    ) -> Option<usize> {
        let Operand::Place(place) = operand else {
            return None;
        };
        let target = self.canonical_precise_immutable_move_target_for_place(place)?;
        refinements
            .iter()
            .find(|refinement| refinement.target == target)
            .map(|refinement| refinement.value)
    }

    fn fixed_array_index_value_for_operand_inner(
        &self,
        operand: &Operand,
        visiting: &mut ImmutableSourceVisit,
    ) -> Option<usize> {
        match operand {
            Operand::Constant(Constant::Integer { value: raw, .. }) => parse_usize_literal(raw),
            Operand::Constant(Constant::Item { item, .. }) => self
                .const_item_value_expr(*item)
                .and_then(|expr_id| self.fixed_array_index_value_for_expr_inner(expr_id, visiting)),
            Operand::Constant(Constant::Import(path)) => local_item_for_import_path(self.hir, path)
                .and_then(|item_id| self.const_item_value_expr(item_id))
                .and_then(|expr_id| self.fixed_array_index_value_for_expr_inner(expr_id, visiting)),
            Operand::Place(place) => self.fixed_array_index_value_for_place(place, visiting),
            Operand::Constant(_) => None,
        }
    }

    fn fixed_array_index_value_for_place(
        &self,
        place: &Place,
        visiting: &mut ImmutableSourceVisit,
    ) -> Option<usize> {
        let mut current = self.immutable_source_expr_for_local(place.base)?;
        for projection in &place.projections {
            current = self.project_immutable_expr_for_projection(current, projection, visiting)?;
        }
        self.fixed_array_index_value_for_expr_inner(current, visiting)
    }

    fn fixed_array_index_value_for_expr(&self, expr_id: hir::ExprId) -> Option<usize> {
        let mut visiting = ImmutableSourceVisit::default();
        self.fixed_array_index_value_for_expr_inner(expr_id, &mut visiting)
    }

    fn refined_fixed_array_index_value_for_expr(
        &self,
        expr_id: hir::ExprId,
        refinements: &[IndexRefinement],
    ) -> Option<usize> {
        self.fixed_array_index_value_for_expr(expr_id)
            .or_else(|| self.index_refinement_value_for_expr(expr_id, refinements))
    }

    fn index_refinement_value_for_expr(
        &self,
        expr_id: hir::ExprId,
        refinements: &[IndexRefinement],
    ) -> Option<usize> {
        let target = self.canonical_precise_immutable_move_target_for_expr(expr_id)?;
        refinements
            .iter()
            .find(|refinement| refinement.target == target)
            .map(|refinement| refinement.value)
    }

    fn fixed_array_index_value_for_expr_inner(
        &self,
        expr_id: hir::ExprId,
        visiting: &mut ImmutableSourceVisit,
    ) -> Option<usize> {
        self.int_literal_value_for_expr(expr_id, visiting)
            .and_then(|value| usize::try_from(value).ok())
    }

    fn normalized_immutable_source_expr_for_place(
        &self,
        place: &Place,
        visiting: &mut ImmutableSourceVisit,
    ) -> Option<hir::ExprId> {
        let mut current = self.immutable_source_expr_for_local(place.base)?;
        for projection in &place.projections {
            current = self.project_immutable_expr_for_projection(current, projection, visiting)?;
        }
        self.normalized_immutable_source_expr(current, visiting)
    }

    fn normalized_immutable_source_expr(
        &self,
        expr_id: hir::ExprId,
        visiting: &mut ImmutableSourceVisit,
    ) -> Option<hir::ExprId> {
        match &self.hir.expr(expr_id).kind {
            hir::ExprKind::Name(_) => match self.resolution.expr_resolution(expr_id)? {
                ValueResolution::Local(_)
                | ValueResolution::Param(_)
                | ValueResolution::ArrayLengthGeneric(_)
                | ValueResolution::SelfValue => {
                    let local = self.direct_local_for_expr(expr_id)?;
                    let LocalOrigin::Binding(hir_local) = &self.body.local(local).origin else {
                        return Some(expr_id);
                    };
                    let Some(value) = self.immutable_binding_values.get(hir_local).copied() else {
                        return Some(expr_id);
                    };
                    if !visiting.locals.insert(*hir_local) {
                        return None;
                    }
                    let resolved = self.normalized_immutable_source_expr(value, visiting);
                    visiting.locals.remove(hir_local);
                    resolved
                }
                ValueResolution::Item(_) | ValueResolution::Import(_) => {
                    let Some(item_id) = item_id_for_value_resolution(
                        self.hir,
                        self.resolution.expr_resolution(expr_id)?,
                    ) else {
                        return Some(expr_id);
                    };
                    let (ItemKind::Const(global) | ItemKind::Static(global)) =
                        &self.hir.item(item_id).kind
                    else {
                        return Some(expr_id);
                    };
                    if !visiting.items.insert(item_id) {
                        return None;
                    }
                    let resolved = self.normalized_immutable_source_expr(global.value, visiting);
                    visiting.items.remove(&item_id);
                    resolved
                }
                ValueResolution::Function(_) => Some(expr_id),
            },
            hir::ExprKind::Block(block) | hir::ExprKind::Unsafe(block) => self
                .hir
                .block(*block)
                .tail
                .and_then(|tail| self.normalized_immutable_source_expr(tail, visiting)),
            hir::ExprKind::Question(inner) | hir::ExprKind::Cast { expr: inner, .. } => {
                self.normalized_immutable_source_expr(*inner, visiting)
            }
            hir::ExprKind::Member { object, field, .. } => {
                let object = self.normalized_immutable_source_expr(*object, visiting)?;
                if let Some(projected) = self.project_member_immutable_expr(object, field, visiting)
                {
                    self.normalized_immutable_source_expr(projected, visiting)
                } else {
                    Some(expr_id)
                }
            }
            hir::ExprKind::Bracket { target, items } if items.len() == 1 => {
                let target = self.normalized_immutable_source_expr(*target, visiting)?;
                let Some(index) = self.fixed_array_index_value_for_expr_inner(items[0], visiting)
                else {
                    return Some(expr_id);
                };
                if let Some(projected) = self.project_index_immutable_expr(target, index, visiting)
                {
                    self.normalized_immutable_source_expr(projected, visiting)
                } else {
                    Some(expr_id)
                }
            }
            hir::ExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                let selected = if self.bool_literal_value_for_expr(*condition, visiting)? {
                    self.hir.block(*then_branch).tail?
                } else {
                    (*else_branch)?
                };
                self.normalized_immutable_source_expr(selected, visiting)
            }
            hir::ExprKind::Match { value, arms } => {
                self.normalized_match_source_expr(*value, arms, visiting)
            }
            _ => Some(expr_id),
        }
    }

    fn normalized_match_source_expr(
        &self,
        value: hir::ExprId,
        arms: &[hir::MatchArm],
        visiting: &mut ImmutableSourceVisit,
    ) -> Option<hir::ExprId> {
        if let Some(scrutinee) = self.bool_literal_value_for_expr(value, visiting) {
            for arm in arms {
                let matches = match &self.hir.pattern(arm.pattern).kind {
                    hir::PatternKind::Bool(pattern) => *pattern == scrutinee,
                    hir::PatternKind::Path(_) => {
                        self.path_pattern_bool_literal(arm.pattern, visiting)? == scrutinee
                    }
                    hir::PatternKind::Binding(_) | hir::PatternKind::Wildcard => true,
                    _ => return None,
                };
                if !matches {
                    continue;
                }
                let guard = arm
                    .guard
                    .map(|guard| self.bool_literal_value_for_expr(guard, visiting))
                    .unwrap_or(Some(true))?;
                if guard {
                    return self.normalized_immutable_source_expr(arm.body, visiting);
                }
            }
            return None;
        }

        if let Some(scrutinee) = self.int_literal_value_for_expr(value, visiting) {
            for arm in arms {
                let matches = match &self.hir.pattern(arm.pattern).kind {
                    hir::PatternKind::Integer(pattern) => parse_i64_literal(pattern)? == scrutinee,
                    hir::PatternKind::Path(_) => {
                        self.path_pattern_int_literal(arm.pattern, visiting)? == scrutinee
                    }
                    hir::PatternKind::Binding(_) | hir::PatternKind::Wildcard => true,
                    _ => return None,
                };
                if !matches {
                    continue;
                }
                let guard = arm
                    .guard
                    .map(|guard| self.bool_literal_value_for_expr(guard, visiting))
                    .unwrap_or(Some(true))?;
                if guard {
                    return self.normalized_immutable_source_expr(arm.body, visiting);
                }
            }
            return None;
        }

        for arm in arms {
            match &self.hir.pattern(arm.pattern).kind {
                hir::PatternKind::Binding(_) | hir::PatternKind::Wildcard => {
                    let guard = arm
                        .guard
                        .map(|guard| self.bool_literal_value_for_expr(guard, visiting))
                        .unwrap_or(Some(true))?;
                    if guard {
                        return self.normalized_immutable_source_expr(arm.body, visiting);
                    }
                }
                _ => return None,
            }
        }

        None
    }

    fn path_pattern_bool_literal(
        &self,
        pattern_id: hir::PatternId,
        visiting: &mut ImmutableSourceVisit,
    ) -> Option<bool> {
        let item_id = item_id_for_value_resolution(
            self.hir,
            self.resolution.pattern_resolution(pattern_id)?,
        )?;
        if !visiting.items.insert(item_id) {
            return None;
        }
        let value = self
            .const_item_value_expr(item_id)
            .and_then(|expr_id| self.bool_literal_value_for_expr(expr_id, visiting));
        visiting.items.remove(&item_id);
        value
    }

    fn path_pattern_int_literal(
        &self,
        pattern_id: hir::PatternId,
        visiting: &mut ImmutableSourceVisit,
    ) -> Option<i64> {
        let item_id = item_id_for_value_resolution(
            self.hir,
            self.resolution.pattern_resolution(pattern_id)?,
        )?;
        if !visiting.items.insert(item_id) {
            return None;
        }
        let value = self
            .const_item_value_expr(item_id)
            .and_then(|expr_id| self.int_literal_value_for_expr(expr_id, visiting));
        visiting.items.remove(&item_id);
        value
    }

    fn bool_literal_value_for_expr(
        &self,
        expr_id: hir::ExprId,
        visiting: &mut ImmutableSourceVisit,
    ) -> Option<bool> {
        match &self.hir.expr(expr_id).kind {
            hir::ExprKind::Bool(value) => Some(*value),
            hir::ExprKind::Unary {
                op: UnaryOp::Not,
                expr,
            } => self
                .bool_literal_value_for_expr(*expr, visiting)
                .map(|value| !value),
            hir::ExprKind::Binary { left, op, right } => {
                if let (Some(left), Some(right)) = (
                    self.bool_literal_value_for_expr(*left, visiting),
                    self.bool_literal_value_for_expr(*right, visiting),
                ) {
                    return match op {
                        BinaryOp::OrOr => Some(left || right),
                        BinaryOp::AndAnd => Some(left && right),
                        BinaryOp::EqEq => Some(left == right),
                        BinaryOp::BangEq => Some(left != right),
                        _ => None,
                    };
                }
                let left = self.int_literal_value_for_expr(*left, visiting)?;
                let right = self.int_literal_value_for_expr(*right, visiting)?;
                match op {
                    BinaryOp::EqEq => Some(left == right),
                    BinaryOp::BangEq => Some(left != right),
                    BinaryOp::Gt => Some(left > right),
                    BinaryOp::GtEq => Some(left >= right),
                    BinaryOp::Lt => Some(left < right),
                    BinaryOp::LtEq => Some(left <= right),
                    _ => None,
                }
            }
            hir::ExprKind::Name(_)
            | hir::ExprKind::Member { .. }
            | hir::ExprKind::Bracket { .. }
            | hir::ExprKind::If { .. }
            | hir::ExprKind::Match { .. }
            | hir::ExprKind::Block(_)
            | hir::ExprKind::Unsafe(_)
            | hir::ExprKind::Question(_)
            | hir::ExprKind::Cast { expr: _, .. } => {
                let source = self.normalized_immutable_source_expr(expr_id, visiting)?;
                if source == expr_id {
                    None
                } else {
                    self.bool_literal_value_for_expr(source, visiting)
                }
            }
            _ => None,
        }
    }

    fn int_literal_value_for_expr(
        &self,
        expr_id: hir::ExprId,
        visiting: &mut ImmutableSourceVisit,
    ) -> Option<i64> {
        match &self.hir.expr(expr_id).kind {
            hir::ExprKind::Integer(value) => parse_i64_literal(value),
            hir::ExprKind::Unary {
                op: UnaryOp::Neg,
                expr,
            } => self
                .int_literal_value_for_expr(*expr, visiting)
                .and_then(|value| value.checked_neg()),
            hir::ExprKind::Binary { left, op, right } => {
                let left = self.int_literal_value_for_expr(*left, visiting)?;
                let right = self.int_literal_value_for_expr(*right, visiting)?;
                match op {
                    BinaryOp::Add => left.checked_add(right),
                    BinaryOp::Sub => left.checked_sub(right),
                    BinaryOp::Mul => left.checked_mul(right),
                    BinaryOp::Div => left.checked_div(right),
                    BinaryOp::Rem => left.checked_rem(right),
                    _ => None,
                }
            }
            hir::ExprKind::Name(_)
            | hir::ExprKind::Member { .. }
            | hir::ExprKind::Bracket { .. }
            | hir::ExprKind::If { .. }
            | hir::ExprKind::Match { .. }
            | hir::ExprKind::Block(_)
            | hir::ExprKind::Unsafe(_)
            | hir::ExprKind::Question(_)
            | hir::ExprKind::Cast { expr: _, .. } => {
                let source = self.normalized_immutable_source_expr(expr_id, visiting)?;
                if source == expr_id {
                    None
                } else {
                    self.int_literal_value_for_expr(source, visiting)
                }
            }
            _ => None,
        }
    }

    fn canonical_precise_immutable_move_target_for_place(
        &self,
        place: &Place,
    ) -> Option<MoveTarget> {
        let mut visiting = ImmutableSourceVisit::default();
        let precise = self
            .normalized_immutable_source_expr_for_place(place, &mut visiting)
            .and_then(|expr_id| {
                let target = self.precise_move_target_for_expr(expr_id)?;
                self.precise_immutable_move_target(target)
            });
        precise.or_else(|| self.canonical_precise_immutable_move_target_place_fallback(place))
    }

    fn canonical_precise_immutable_move_target_for_expr(
        &self,
        expr_id: hir::ExprId,
    ) -> Option<MoveTarget> {
        self.canonical_precise_immutable_move_target_for_expr_with_refinements(expr_id, &[])
    }

    fn canonical_precise_immutable_move_target_for_expr_with_refinements(
        &self,
        expr_id: hir::ExprId,
        refinements: &[IndexRefinement],
    ) -> Option<MoveTarget> {
        let mut visiting = ImmutableSourceVisit::default();
        let normalized_expr_id = self.normalized_immutable_source_expr(expr_id, &mut visiting)?;
        let target =
            self.precise_move_target_for_expr_with_refinements(normalized_expr_id, refinements)?;
        let precise = self.precise_immutable_move_target(target);
        let canonical = if normalized_expr_id == expr_id {
            self.canonical_precise_immutable_move_target_expr_fallback_with_refinements(
                expr_id,
                refinements,
            )
        } else {
            None
        };
        canonical.or(precise)
    }

    fn canonical_precise_immutable_move_target_expr_fallback(
        &self,
        expr_id: hir::ExprId,
    ) -> Option<MoveTarget> {
        self.canonical_precise_immutable_move_target_expr_fallback_with_refinements(expr_id, &[])
    }

    fn canonical_precise_immutable_move_target_expr_fallback_with_refinements(
        &self,
        expr_id: hir::ExprId,
        refinements: &[IndexRefinement],
    ) -> Option<MoveTarget> {
        match &self.hir.expr(expr_id).kind {
            hir::ExprKind::Name(_) => {
                let local = self.direct_local_for_expr(expr_id)?;
                if let LocalOrigin::Binding(hir_local) = &self.body.local(local).origin
                    && let Some(value) = self.immutable_binding_values.get(hir_local).copied()
                    && self
                        .precise_move_target_for_expr_with_refinements(value, refinements)
                        .is_some()
                    && let Some(target) = self
                        .canonical_precise_immutable_move_target_expr_fallback_with_refinements(
                            value,
                            refinements,
                        )
                {
                    return Some(target);
                }
                self.precise_immutable_move_target(MoveTarget {
                    local,
                    path: Vec::new(),
                })
            }
            hir::ExprKind::Member { object, field, .. } => {
                let mut target = self
                    .canonical_precise_immutable_move_target_expr_fallback_with_refinements(
                        *object,
                        refinements,
                    )
                    .or_else(|| {
                        self.canonical_precise_immutable_move_target_for_expr_with_refinements(
                            *object,
                            refinements,
                        )
                    })?;
                target.path.push(MovePathSegment::Field(field.clone()));
                self.precise_immutable_move_target(target)
            }
            hir::ExprKind::Bracket { target, items } => {
                if items.len() != 1 {
                    return None;
                }
                let target_ty = self.typeck.expr_ty(*target)?;
                let mut target = self
                    .canonical_precise_immutable_move_target_expr_fallback_with_refinements(
                        *target,
                        refinements,
                    )
                    .or_else(|| {
                        self.canonical_precise_immutable_move_target_for_expr_with_refinements(
                            *target,
                            refinements,
                        )
                    })?;
                target
                    .path
                    .push(match (target_ty, &self.hir.expr(items[0]).kind) {
                        (Ty::Tuple(_), hir::ExprKind::Integer(raw_index)) => {
                            MovePathSegment::TupleIndex(parse_usize_literal(raw_index)?)
                        }
                        (Ty::Array { .. }, hir::ExprKind::Integer(raw_index)) => {
                            MovePathSegment::ArrayIndex(parse_usize_literal(raw_index)?)
                        }
                        (Ty::Array { .. }, _) => self
                            .dynamic_array_move_path_step_for_expr_with_refinements(
                                items[0],
                                refinements,
                            ),
                        _ => return None,
                    });
                self.precise_immutable_move_target(target)
            }
            hir::ExprKind::Block(block) | hir::ExprKind::Unsafe(block) => {
                self.hir.block(*block).tail.and_then(|tail| {
                    self.canonical_precise_immutable_move_target_for_expr_with_refinements(
                        tail,
                        refinements,
                    )
                })
            }
            hir::ExprKind::Question(inner) | hir::ExprKind::Cast { expr: inner, .. } => self
                .canonical_precise_immutable_move_target_for_expr_with_refinements(
                    *inner,
                    refinements,
                ),
            _ => None,
        }
    }

    fn canonical_precise_immutable_move_target_place_fallback(
        &self,
        place: &Place,
    ) -> Option<MoveTarget> {
        let mut target = if let Some(source_place) = self.immutable_temp_places.get(&place.base) {
            self.canonical_precise_immutable_move_target_for_place(source_place)?
        } else if let Some(source_expr) = self.immutable_source_expr_for_local(place.base) {
            self.canonical_precise_immutable_move_target_expr_fallback(source_expr)
                .or_else(|| self.canonical_precise_immutable_move_target_for_expr(source_expr))?
        } else {
            self.precise_immutable_move_target(MoveTarget {
                local: place.base,
                path: Vec::new(),
            })?
        };

        let mut current_ty = self.local_ty(place.base)?;
        for projection in &place.projections {
            let next_ty = self.project_place_ty_step(&current_ty, projection)?;
            target
                .path
                .push(self.precise_move_path_step(&current_ty, projection)?);
            current_ty = next_ty;
        }

        self.precise_immutable_move_target(target)
    }

    fn canonical_task_handle_move_target_for_place_with_refinements(
        &self,
        place: &Place,
        refinements: &[IndexRefinement],
    ) -> Option<MoveTarget> {
        let mut target = if let Some(source_place) = self.immutable_temp_places.get(&place.base) {
            self.canonical_task_handle_move_target_for_place_with_refinements(
                source_place,
                refinements,
            )?
        } else if let Some(source_expr) = self.immutable_source_expr_for_local(place.base) {
            self.canonical_task_handle_move_target_expr_fallback(source_expr)
                .or_else(|| self.canonical_task_handle_move_target_for_expr(source_expr))?
        } else {
            MoveTarget {
                local: place.base,
                path: Vec::new(),
            }
        };

        let mut current_ty = self.local_ty(place.base)?;
        for projection in &place.projections {
            let next_ty = self.project_place_ty_step(&current_ty, projection)?;
            target
                .path
                .push(self.precise_move_path_step_with_refinements(
                    &current_ty,
                    projection,
                    refinements,
                )?);
            current_ty = next_ty;
        }

        Some(target)
    }

    fn canonical_task_handle_move_target_for_expr(
        &self,
        expr_id: hir::ExprId,
    ) -> Option<MoveTarget> {
        self.canonical_task_handle_move_target_for_expr_with_refinements(expr_id, &[])
    }

    fn canonical_task_handle_move_target_for_expr_with_refinements(
        &self,
        expr_id: hir::ExprId,
        refinements: &[IndexRefinement],
    ) -> Option<MoveTarget> {
        if let Some(target) = self
            .canonical_precise_immutable_move_target_for_expr_with_refinements(expr_id, refinements)
        {
            return Some(target);
        }
        self.canonical_task_handle_move_target_expr_fallback_with_refinements(expr_id, refinements)
    }

    fn canonical_task_handle_move_target_expr_fallback(
        &self,
        expr_id: hir::ExprId,
    ) -> Option<MoveTarget> {
        self.canonical_task_handle_move_target_expr_fallback_with_refinements(expr_id, &[])
    }

    fn canonical_task_handle_move_target_expr_fallback_with_refinements(
        &self,
        expr_id: hir::ExprId,
        refinements: &[IndexRefinement],
    ) -> Option<MoveTarget> {
        match &self.hir.expr(expr_id).kind {
            hir::ExprKind::Name(_) => {
                let local = self.direct_local_for_expr(expr_id)?;
                if let LocalOrigin::Binding(hir_local) = &self.body.local(local).origin
                    && let Some(value) = self.immutable_binding_values.get(hir_local).copied()
                    && self
                        .precise_move_target_for_expr_with_refinements(value, refinements)
                        .is_some()
                    && let Some(target) = self
                        .canonical_task_handle_move_target_expr_fallback_with_refinements(
                            value,
                            refinements,
                        )
                {
                    return Some(target);
                }
                Some(MoveTarget {
                    local,
                    path: Vec::new(),
                })
            }
            hir::ExprKind::Member { object, field, .. } => {
                let mut target = self
                    .canonical_task_handle_move_target_expr_fallback_with_refinements(
                        *object,
                        refinements,
                    )
                    .or_else(|| {
                        self.canonical_task_handle_move_target_for_expr_with_refinements(
                            *object,
                            refinements,
                        )
                    })?;
                target.path.push(MovePathSegment::Field(field.clone()));
                Some(target)
            }
            hir::ExprKind::Bracket { target, items } => {
                if items.len() != 1 {
                    return None;
                }
                let target_ty = self.typeck.expr_ty(*target)?;
                let mut target = self
                    .canonical_task_handle_move_target_expr_fallback_with_refinements(
                        *target,
                        refinements,
                    )
                    .or_else(|| {
                        self.canonical_task_handle_move_target_for_expr_with_refinements(
                            *target,
                            refinements,
                        )
                    })?;
                target
                    .path
                    .push(match (target_ty, &self.hir.expr(items[0]).kind) {
                        (Ty::Tuple(_), hir::ExprKind::Integer(raw_index)) => {
                            MovePathSegment::TupleIndex(parse_usize_literal(raw_index)?)
                        }
                        (Ty::Array { .. }, hir::ExprKind::Integer(raw_index)) => {
                            MovePathSegment::ArrayIndex(parse_usize_literal(raw_index)?)
                        }
                        (Ty::Array { .. }, _) => self
                            .dynamic_array_move_path_step_for_expr_with_refinements(
                                items[0],
                                refinements,
                            ),
                        _ => return None,
                    });
                Some(target)
            }
            hir::ExprKind::Block(block) | hir::ExprKind::Unsafe(block) => {
                self.hir.block(*block).tail.and_then(|tail| {
                    self.canonical_task_handle_move_target_for_expr_with_refinements(
                        tail,
                        refinements,
                    )
                })
            }
            hir::ExprKind::Question(inner) | hir::ExprKind::Cast { expr: inner, .. } => self
                .canonical_task_handle_move_target_for_expr_with_refinements(*inner, refinements),
            _ => None,
        }
    }

    fn project_immutable_expr_for_projection(
        &self,
        expr_id: hir::ExprId,
        projection: &ProjectionElem,
        visiting: &mut ImmutableSourceVisit,
    ) -> Option<hir::ExprId> {
        match projection {
            ProjectionElem::Field(field) => {
                self.project_member_immutable_expr(expr_id, field, visiting)
            }
            ProjectionElem::TupleIndex(index) => {
                self.project_index_immutable_expr(expr_id, *index, visiting)
            }
            ProjectionElem::Index(index) => {
                let constant_index =
                    self.fixed_array_index_value_for_operand_inner(index, visiting)?;
                self.project_index_immutable_expr(expr_id, constant_index, visiting)
            }
            ProjectionElem::Deref => None,
        }
    }

    fn project_member_immutable_expr(
        &self,
        expr_id: hir::ExprId,
        field: &str,
        visiting: &mut ImmutableSourceVisit,
    ) -> Option<hir::ExprId> {
        let expr_id = self.normalized_immutable_source_expr(expr_id, visiting)?;
        match &self.hir.expr(expr_id).kind {
            hir::ExprKind::StructLiteral { fields, .. } => fields
                .iter()
                .find(|candidate| candidate.name == field)
                .map(|candidate| candidate.value),
            _ => None,
        }
    }

    fn project_index_immutable_expr(
        &self,
        expr_id: hir::ExprId,
        index: usize,
        visiting: &mut ImmutableSourceVisit,
    ) -> Option<hir::ExprId> {
        let expr_id = self.normalized_immutable_source_expr(expr_id, visiting)?;
        match &self.hir.expr(expr_id).kind {
            hir::ExprKind::Array(items) | hir::ExprKind::Tuple(items) => items.get(index).copied(),
            hir::ExprKind::RepeatArray { value, .. } => Some(*value),
            _ => None,
        }
    }

    fn dynamic_array_move_path_step_for_operand_with_refinements(
        &self,
        operand: &Operand,
        refinements: &[IndexRefinement],
    ) -> MovePathSegment {
        if let Some(index) = self.refined_fixed_array_index_value_for_operand(operand, refinements)
        {
            return MovePathSegment::ArrayIndex(index);
        }
        if let Operand::Place(place) = operand
            && let Some(target) = self.canonical_precise_immutable_move_target_for_place(place)
        {
            return self.stable_dynamic_index_segment_for_target(target);
        }
        if let Operand::Place(place) = operand
            && let Some(target) = self.precise_immutable_move_target_for_place(place)
        {
            return self.stable_dynamic_index_segment_for_target(target);
        }
        MovePathSegment::DynamicArrayIndex
    }

    fn dynamic_array_move_path_step_for_expr_with_refinements(
        &self,
        expr_id: hir::ExprId,
        refinements: &[IndexRefinement],
    ) -> MovePathSegment {
        if let Some(index) = self.refined_fixed_array_index_value_for_expr(expr_id, refinements) {
            return MovePathSegment::ArrayIndex(index);
        }
        if let Some(target) = self.canonical_precise_immutable_move_target_for_expr(expr_id) {
            return self.stable_dynamic_index_segment_for_target(target);
        }
        if let Some(target) = self.precise_immutable_move_target_for_expr(expr_id) {
            return self.stable_dynamic_index_segment_for_target(target);
        }
        MovePathSegment::DynamicArrayIndex
    }

    fn precise_immutable_move_target_for_place(&self, place: &Place) -> Option<MoveTarget> {
        let target = self.move_target_for_place(place)?;
        self.precise_immutable_move_target(target)
    }

    fn precise_immutable_move_target_for_expr(&self, expr_id: hir::ExprId) -> Option<MoveTarget> {
        let target = self.precise_move_target_for_expr(expr_id)?;
        self.precise_immutable_move_target(target)
    }

    fn precise_immutable_move_target(&self, target: MoveTarget) -> Option<MoveTarget> {
        if self.body.local(target.local).mutable {
            return None;
        }
        if !target
            .path
            .iter()
            .all(|segment| self.move_path_segment_is_stably_immutable(segment))
        {
            return None;
        }
        Some(target)
    }

    fn move_path_segment_is_stably_immutable(&self, segment: &MovePathSegment) -> bool {
        match segment {
            MovePathSegment::Field(_)
            | MovePathSegment::TupleIndex(_)
            | MovePathSegment::ArrayIndex(_) => true,
            MovePathSegment::DynamicArrayIndexLocal(local) => !self.body.local(*local).mutable,
            MovePathSegment::DynamicArrayIndexPath { local, path } => {
                !self.body.local(*local).mutable
                    && path
                        .iter()
                        .all(|segment| self.move_path_segment_is_stably_immutable(segment))
            }
            MovePathSegment::DynamicArrayIndex => false,
        }
    }

    fn stable_dynamic_index_segment_for_target(&self, target: MoveTarget) -> MovePathSegment {
        if target.path.is_empty() {
            MovePathSegment::DynamicArrayIndexLocal(target.local)
        } else {
            MovePathSegment::DynamicArrayIndexPath {
                local: target.local,
                path: target.path,
            }
        }
    }

    fn task_handle_target_for_operand(&self, operand: &Operand) -> Option<MoveTarget> {
        self.task_handle_target_for_operand_with_refinements(operand, &[])
    }

    fn task_handle_target_for_operand_with_refinements(
        &self,
        operand: &Operand,
        refinements: &[IndexRefinement],
    ) -> Option<MoveTarget> {
        let Operand::Place(place) = operand else {
            return None;
        };
        if !matches!(self.place_ty(place)?, Ty::TaskHandle(_)) {
            None
        } else if let Some(target) =
            self.canonical_task_handle_move_target_for_place_with_refinements(place, refinements)
        {
            if target.path.is_empty()
                && let Some(local) = self.direct_task_handle_local(target.local)
            {
                return Some(MoveTarget {
                    local,
                    path: Vec::new(),
                });
            }
            Some(target)
        } else {
            let target = self.move_target_for_place_with_refinements(place, refinements)?;
            if target.path.is_empty()
                && let Some(local) = self.direct_task_handle_local(target.local)
            {
                return Some(MoveTarget {
                    local,
                    path: Vec::new(),
                });
            }
            Some(target)
        }
    }

    fn task_handle_target_for_expr_with_refinements(
        &self,
        expr_id: hir::ExprId,
        refinements: &[IndexRefinement],
    ) -> Option<MoveTarget> {
        if !matches!(self.typeck.expr_ty(expr_id), Some(Ty::TaskHandle(_))) {
            return None;
        }

        if let Some(target) =
            self.canonical_task_handle_move_target_for_expr_with_refinements(expr_id, refinements)
        {
            if target.path.is_empty()
                && let Some(local) = self.direct_task_handle_local(target.local)
            {
                return Some(MoveTarget {
                    local,
                    path: Vec::new(),
                });
            }
            return Some(target);
        }

        if let Some(target) =
            self.precise_move_target_for_expr_with_refinements(expr_id, refinements)
        {
            if target.path.is_empty()
                && let Some(local) = self.direct_task_handle_local(target.local)
            {
                return Some(MoveTarget {
                    local,
                    path: Vec::new(),
                });
            }
            return Some(target);
        }

        match &self.hir.expr(expr_id).kind {
            hir::ExprKind::Name(_) => self
                .direct_local_for_expr(expr_id)
                .and_then(|local| self.direct_task_handle_local(local))
                .map(|local| MoveTarget {
                    local,
                    path: Vec::new(),
                }),
            hir::ExprKind::Member { object, .. } => self
                .task_handle_target_for_expr_with_refinements(*object, refinements)
                .map(|target| MoveTarget {
                    local: target.local,
                    path: Vec::new(),
                }),
            hir::ExprKind::Bracket { target, .. } => self
                .task_handle_target_for_expr_with_refinements(*target, refinements)
                .map(|target| MoveTarget {
                    local: target.local,
                    path: Vec::new(),
                }),
            hir::ExprKind::Block(block) | hir::ExprKind::Unsafe(block) => {
                self.hir.block(*block).tail.and_then(|tail| {
                    self.task_handle_target_for_expr_with_refinements(tail, refinements)
                })
            }
            hir::ExprKind::Question(inner) | hir::ExprKind::Cast { expr: inner, .. } => {
                self.task_handle_target_for_expr_with_refinements(*inner, refinements)
            }
            _ => None,
        }
    }

    fn classify_task_handle_unary_expr_with_refinements(
        &self,
        op: UnaryOp,
        expr_id: hir::ExprId,
        refinements: &[IndexRefinement],
    ) -> Option<(MoveTarget, MoveReason)> {
        let target = self.task_handle_target_for_expr_with_refinements(expr_id, refinements)?;

        match op {
            UnaryOp::Await => Some((target, MoveReason::AwaitTaskHandle)),
            UnaryOp::Spawn => Some((target, MoveReason::SpawnTaskHandle)),
            UnaryOp::Not => None,
            UnaryOp::BitNot => None,
            UnaryOp::Neg => None,
            UnaryOp::Deref => None,
            UnaryOp::AddressOf => None,
        }
    }

    fn task_handle_call_arg_should_consume(
        &self,
        call_span: ql_span::Span,
        arg_index: usize,
    ) -> bool {
        self.task_handle_call_plans
            .get(&call_span)
            .and_then(|plan| plan.get(arg_index))
            .copied()
            .unwrap_or(false)
    }

    fn classify_task_handle_call_argument_operand_with_refinements(
        &self,
        call_span: ql_span::Span,
        arg_index: usize,
        operand: &Operand,
        refinements: &[IndexRefinement],
    ) -> Option<(MoveTarget, MoveReason)> {
        if !self.task_handle_call_arg_should_consume(call_span, arg_index) {
            return None;
        }
        let target = self.task_handle_target_for_operand_with_refinements(operand, refinements)?;
        Some((target, MoveReason::CallTaskHandleArgument))
    }

    fn classify_task_handle_call_argument_expr_with_refinements(
        &self,
        call_span: ql_span::Span,
        arg_index: usize,
        expr_id: hir::ExprId,
        refinements: &[IndexRefinement],
    ) -> Option<(MoveTarget, MoveReason)> {
        if !self.task_handle_call_arg_should_consume(call_span, arg_index) {
            return None;
        }
        let target = self.task_handle_target_for_expr_with_refinements(expr_id, refinements)?;
        Some((target, MoveReason::CallTaskHandleArgument))
    }

    fn classify_task_handle_return_expr_with_refinements(
        &self,
        expr_id: hir::ExprId,
        refinements: &[IndexRefinement],
    ) -> Option<(MoveTarget, MoveReason)> {
        let target = self.task_handle_target_for_expr_with_refinements(expr_id, refinements)?;
        Some((target, MoveReason::ReturnTaskHandle))
    }

    fn place_ty(&self, place: &Place) -> Option<Ty> {
        let mut current_ty = self.local_ty(place.base)?;

        for projection in &place.projections {
            current_ty = self.project_place_ty_step(&current_ty, projection)?;
        }

        Some(current_ty)
    }

    fn project_place_ty_step(&self, current_ty: &Ty, projection: &ProjectionElem) -> Option<Ty> {
        match projection {
            ProjectionElem::Field(field) => match current_ty {
                Ty::Item { item_id, .. } => match &self.hir.item(*item_id).kind {
                    ItemKind::Struct(struct_decl) => struct_decl
                        .fields
                        .iter()
                        .find(|candidate| candidate.name == *field)
                        .map(|candidate| lower_type(self.hir, self.resolution, candidate.ty)),
                    _ => None,
                },
                _ => None,
            },
            ProjectionElem::TupleIndex(index) => match current_ty {
                Ty::Tuple(items) => items.get(*index).cloned(),
                _ => None,
            },
            ProjectionElem::Index(index) => match current_ty {
                Ty::Array { element, .. } => Some((**element).clone()),
                Ty::Tuple(items) => match &**index {
                    Operand::Constant(Constant::Integer { value: raw, .. }) => {
                        parse_usize_literal(raw).and_then(|index| items.get(index).cloned())
                    }
                    _ => None,
                },
                _ => None,
            },
            ProjectionElem::Deref => match current_ty {
                Ty::Pointer { inner, .. } => Some((**inner).clone()),
                _ => None,
            },
        }
    }

    /// P2b2a：可以按位复制进闭包环境、不产生所有权义务的类型。
    ///
    /// 判定本身在 typeck（`DropImpls::is_copy_like_capture_ty`），这样
    /// borrowck、MIR 与 codegen 共用同一口径：标量、copy-like 字段的
    /// struct、定长数组与元组是 copy-like；`String`/`TaskHandle`（拥有型）、
    /// 指针（借用型）与 `Callable`（自带 env）不是。
    fn is_copy_like_capture_ty(&self, ty: &Ty) -> bool {
        self.typeck.drop_impls().is_copy_like_capture_ty(ty)
    }

    /// P2b2a：后端 env 能按位编码、但语义上是拥有型的捕获类型。
    ///
    /// 这两类值仍只允许非逃逸捕获（P2b1 口径），拥有型捕获的逃逸与 `move`
    /// 继续拒绝，直到 P2b2b/M6c2 给 env 加上字段析构钩子。
    fn is_owning_env_capture_ty(ty: &Ty) -> bool {
        matches!(ty, Ty::Builtin(BuiltinType::String)) || matches!(ty, Ty::TaskHandle(_))
    }

    fn closure_is_capturing(&self, closure_id: ClosureId) -> bool {
        !self.body.closure(closure_id).captures.is_empty()
    }

    /// P2b2a：闭包值是否只捕获 copy-like 值（`None` = 嵌套闭包里类型不可知，保守放行）。
    fn closure_has_only_copy_like_captures(&self, closure_id: ClosureId) -> bool {
        self.body
            .closure(closure_id)
            .captures
            .iter()
            .all(|capture| match self.local_ty(capture.local) {
                Some(ty) => self.is_copy_like_capture_ty(&ty),
                None => true,
            })
    }

    /// P2b2a：带投影的 place 接收闭包值时，闭包值以哪种形状离开函数。
    ///
    /// 最后一级投影决定形状：字段写入是 `StructField`，元组下标是
    /// `TupleElement`，定长数组下标是 `ArrayElement`；写穿指针没有对应
    /// 的新容器形状，沿用「元素」的粗分类。
    fn closure_escape_kind_for_store_place(&self, place: &Place) -> ClosureEscapeKind {
        let Some((last, prefix)) = place.projections.split_last() else {
            return ClosureEscapeKind::Return;
        };
        match last {
            ProjectionElem::Field(_) => ClosureEscapeKind::StructField,
            ProjectionElem::TupleIndex(_) => ClosureEscapeKind::TupleElement,
            ProjectionElem::Index(_) => {
                let mut container_ty = self.local_ty(place.base);
                for projection in prefix {
                    container_ty = container_ty
                        .and_then(|ty| self.project_place_ty_step(&ty, projection));
                }
                match container_ty {
                    Some(Ty::Tuple(_)) => ClosureEscapeKind::TupleElement,
                    _ => ClosureEscapeKind::ArrayElement,
                }
            }
            ProjectionElem::Deref => ClosureEscapeKind::ArrayElement,
        }
    }

    /// 与 [`Self::closure_escape_kind_for_store_place`] 配套的诊断措辞。
    fn closure_escape_context(kind: &ClosureEscapeKind) -> &'static str {
        match kind {
            ClosureEscapeKind::Return => "be returned",
            ClosureEscapeKind::CallArgument => "be passed to another function",
            ClosureEscapeKind::CallCallee => "be called through",
            ClosureEscapeKind::StructField => "be stored in a struct field",
            ClosureEscapeKind::TupleElement => "be stored in a tuple element",
            ClosureEscapeKind::ArrayElement => "be stored in an array element",
            ClosureEscapeKind::StaticItem => "be stored in a static item",
            ClosureEscapeKind::TaskSpawn => "be passed to a `go` task",
            ClosureEscapeKind::CapturedByClosure { .. } => "be captured by another closure",
        }
    }

    /// P2b2a：把捕获闭包值形状的非法情况从 codegen 前移到 `ql check`。
    ///
    /// 合法集合 = 只捕获 copy-like 值（标量、copy-like 字段的 struct、定长
    /// 数组、元组）的闭包值，可以返回/传参/跨包/局部保存/进 struct 字段/
    /// 定长数组/元组/重赋值；可变捕获、拥有型捕获的 `move`、拥有型捕获的
    /// 逃逸、`go` + 闭包值、以及跨 C 函数指针边界的捕获闭包仍拒绝。
    fn check_closure_escape_shapes(&self, diagnostics: &mut Vec<Diagnostic>) {
        let mut emitted: HashSet<(ClosureId, usize, u8)> = HashSet::new();

        for closure_id in self.body.closure_ids() {
            let closure = self.body.closure(closure_id);
            for capture in &closure.captures {
                let local = self.body.local(capture.local);
                if local.mutable {
                    diagnostics.push(
                        Diagnostic::error(format!(
                            "closures cannot capture the mutable local `{}` yet",
                            local.name
                        ))
                        .with_label(
                            Label::new(capture.span).with_message("this local is declared `var`"),
                        )
                        .with_note(
                            "capture an immutable binding declared with `let`, or pass the value as an explicit parameter instead",
                        ),
                    );
                    continue;
                }
                let Some(ty) = self.local_ty(capture.local) else {
                    continue;
                };
                let copy_like = self.is_copy_like_capture_ty(&ty);
                if !copy_like && !Self::is_owning_env_capture_ty(&ty) {
                    diagnostics.push(
                        Diagnostic::error(
                            "this closure captures a value that cannot be stored in a closure environment yet",
                        )
                        .with_label(
                            Label::new(capture.span)
                                .with_message("only copy-like values, `String`s and task handles can be captured"),
                        )
                        .with_note(
                            "copy-like captures are scalars, fixed arrays/tuples of copy-like values, and drop-free structs whose fields are copy-like; owning captures of other values arrive with the P2b2 owning-capture lowering",
                        ),
                    );
                } else if closure.is_move && !copy_like {
                    diagnostics.push(
                        Diagnostic::error(
                            "`move` closures can only capture copy-like values yet",
                        )
                        .with_label(Label::new(capture.span).with_message("this `move` capture owns a value"))
                        .with_note(
                            "owning `move` captures arrive with the P2b2 owning-capture lowering; capture the value by a non-`move` closure or pass it as a parameter for now",
                        ),
                    );
                }
            }
        }

        // 值流数据流：与闭包逃逸分析共用转移函数，只在最终回放里报诊断。
        let local_count = self.body.locals().len();
        let mut entry_states = vec![None; self.body.blocks().len()];
        entry_states[self.body.entry.index()] = Some(vec![BTreeSet::new(); local_count]);
        let mut worklist = VecDeque::from([self.body.entry]);
        while let Some(block_id) = worklist.pop_front() {
            let entry = entry_states[block_id.index()]
                .clone()
                .unwrap_or_else(|| vec![BTreeSet::new(); local_count]);
            let exit = self.transfer_closure_block(block_id, entry, None);
            for successor in successors(&self.body.block(block_id).terminator.kind) {
                let (merged, changed) =
                    merge_closure_state_vec(entry_states[successor.index()].as_deref(), &exit);
                if changed {
                    entry_states[successor.index()] = Some(merged);
                    worklist.push_back(successor);
                }
            }
        }

        for (index, block_id) in self.body.block_ids().enumerate() {
            let mut states = entry_states[index]
                .clone()
                .unwrap_or_else(|| vec![BTreeSet::new(); local_count]);
            let block = self.body.block(block_id);
            for statement_id in &block.statements {
                let statement = self.body.statement(*statement_id);
                self.check_closure_statement_escapes(
                    &mut states,
                    statement.span,
                    &statement.kind,
                    diagnostics,
                    &mut emitted,
                );
            }
        }
    }

    fn check_closure_statement_escapes(
        &self,
        states: &mut [BTreeSet<ClosureId>],
        span: ql_span::Span,
        statement: &StatementKind,
        diagnostics: &mut Vec<Diagnostic>,
        emitted: &mut HashSet<(ClosureId, usize, u8)>,
    ) {
        match statement {
            StatementKind::Assign { place, value } => {
                let tracked = self.check_closure_rvalue_escapes(
                    states,
                    value,
                    span,
                    diagnostics,
                    emitted,
                );
                if place.projections.is_empty() {
                    if place.base == self.body.return_local {
                        self.report_escaping_owning_captures(
                            &tracked,
                            span,
                            "be returned",
                            diagnostics,
                            emitted,
                        );
                    } else if matches!(
                        self.body.local(place.base).kind,
                        ql_mir::LocalKind::Static { .. }
                    ) {
                        // P2b2a：写进模块级 static 的闭包值会活到程序结束。
                        self.report_escaping_owning_captures(
                            &tracked,
                            span,
                            Self::closure_escape_context(&ClosureEscapeKind::StaticItem),
                            diagnostics,
                            emitted,
                        );
                    }
                    states[place.base.index()] = tracked;
                } else {
                    let kind = self.closure_escape_kind_for_store_place(place);
                    self.report_escaping_owning_captures(
                        &tracked,
                        span,
                        Self::closure_escape_context(&kind),
                        diagnostics,
                        emitted,
                    );
                }
            }
            StatementKind::BindPattern {
                pattern, source, ..
            } => {
                let tracked = self.closure_ids_in_operand(states, source);
                for local in self.binding_pattern_mir_locals(*pattern) {
                    states[local.index()] = tracked.clone();
                }
            }
            StatementKind::Eval { value } => {
                let tracked = self.check_closure_rvalue_escapes(
                    states,
                    value,
                    span,
                    diagnostics,
                    emitted,
                );
                self.report_escaping_owning_captures(
                    &tracked,
                    span,
                    "be discarded",
                    diagnostics,
                    emitted,
                );
            }
            StatementKind::TaskSpawnScope { callee, args, .. } => {
                let callee_ids = self.closure_ids_in_operand(states, callee);
                self.report_spawned_closure(&callee_ids, span, diagnostics, emitted);
                for arg in args {
                    let arg_ids = self.closure_ids_in_operand(states, &arg.value);
                    self.report_escaping_owning_captures(
                        &arg_ids,
                        span,
                        "be passed to a `go` task",
                        diagnostics,
                        emitted,
                    );
                }
            }
            StatementKind::TaskJoin { task, result } => {
                let _ = self.closure_ids_in_operand(states, task);
                if let Some(place) = result
                    && place.projections.is_empty()
                {
                    states[place.base.index()] = BTreeSet::new();
                }
            }
            StatementKind::StorageLive { local } | StatementKind::StorageDead { local } => {
                states[local.index()].clear();
            }
            _ => {}
        }
    }

    fn check_closure_rvalue_escapes(
        &self,
        states: &[BTreeSet<ClosureId>],
        value: &Rvalue,
        span: ql_span::Span,
        diagnostics: &mut Vec<Diagnostic>,
        emitted: &mut HashSet<(ClosureId, usize, u8)>,
    ) -> BTreeSet<ClosureId> {
        match value {
            Rvalue::Use(operand) => self.closure_ids_in_operand(states, operand),
            Rvalue::Tuple(items) | Rvalue::Array(items) => {
                let tracked = items
                    .iter()
                    .flat_map(|item| self.closure_ids_in_operand(states, item))
                    .collect::<BTreeSet<_>>();
                // P2b2a：元组与定长数组分开措辞，诊断能指出具体容器形状。
                let kind = match value {
                    Rvalue::Tuple(_) => ClosureEscapeKind::TupleElement,
                    _ => ClosureEscapeKind::ArrayElement,
                };
                self.report_escaping_owning_captures(
                    &tracked,
                    span,
                    Self::closure_escape_context(&kind),
                    diagnostics,
                    emitted,
                );
                tracked
            }
            Rvalue::RepeatArray { value, .. } => {
                let tracked = self.closure_ids_in_operand(states, value);
                self.report_escaping_owning_captures(
                    &tracked,
                    span,
                    Self::closure_escape_context(&ClosureEscapeKind::ArrayElement),
                    diagnostics,
                    emitted,
                );
                tracked
            }
            Rvalue::AggregateTupleStruct { items, .. } => {
                let tracked = items
                    .iter()
                    .flat_map(|item| self.closure_ids_in_operand(states, item))
                    .collect::<BTreeSet<_>>();
                self.report_escaping_owning_captures(
                    &tracked,
                    span,
                    Self::closure_escape_context(&ClosureEscapeKind::StructField),
                    diagnostics,
                    emitted,
                );
                tracked
            }
            Rvalue::AggregateStruct { fields, .. } => {
                let tracked = fields
                    .iter()
                    .flat_map(|field| self.closure_ids_in_operand(states, &field.value))
                    .collect::<BTreeSet<_>>();
                self.report_escaping_owning_captures(
                    &tracked,
                    span,
                    Self::closure_escape_context(&ClosureEscapeKind::StructField),
                    diagnostics,
                    emitted,
                );
                tracked
            }
            Rvalue::Binary { left, right, .. } | Rvalue::StringConcat { left, right } => {
                self.closure_ids_in_operand(states, left)
                    .into_iter()
                    .chain(self.closure_ids_in_operand(states, right))
                    .collect()
            }
            Rvalue::Unary { operand, .. }
            | Rvalue::Question(operand)
            | Rvalue::Cast { operand, .. } => self.closure_ids_in_operand(states, operand),
            Rvalue::Call { callee, args, .. } => {
                self.report_c_fn_pointer_closure_boundary(callee, args, span, states, diagnostics, emitted);
                for arg in args {
                    let arg_ids = self.closure_ids_in_operand(states, &arg.value);
                    self.report_escaping_owning_captures(
                        &arg_ids,
                        span,
                        "be passed to another function",
                        diagnostics,
                        emitted,
                    );
                }
                BTreeSet::new()
            }
            Rvalue::TaskSpawn { callee, args, .. } => {
                let callee_ids = self.closure_ids_in_operand(states, callee);
                self.report_spawned_closure(&callee_ids, span, diagnostics, emitted);
                for arg in args {
                    let arg_ids = self.closure_ids_in_operand(states, &arg.value);
                    self.report_escaping_owning_captures(
                        &arg_ids,
                        span,
                        "be passed to a `go` task",
                        diagnostics,
                        emitted,
                    );
                }
                BTreeSet::new()
            }
            Rvalue::Closure { closure } => BTreeSet::from([*closure]),
            Rvalue::SizeOf { .. } | Rvalue::OpaqueExpr(_) => BTreeSet::new(),
        }
    }

    /// P2b1：捕获型闭包值不能跨 C 函数指针边界（env 无处存放）。
    fn report_c_fn_pointer_closure_boundary(
        &self,
        callee: &Operand,
        args: &[CallArgument],
        span: ql_span::Span,
        states: &[BTreeSet<ClosureId>],
        diagnostics: &mut Vec<Diagnostic>,
        emitted: &mut HashSet<(ClosureId, usize, u8)>,
    ) {
        let Operand::Constant(Constant::Function { function, .. }) = callee else {
            return;
        };
        let target = self.hir.function(*function);
        let Some(abi) = &target.abi else {
            return;
        };
        if !abi.eq_ignore_ascii_case("c") {
            return;
        }
        for (index, param) in target.params.iter().enumerate() {
            let Param::Regular(param) = param else {
                continue;
            };
            let ty = lower_type(self.hir, self.resolution, param.ty);
            if !matches!(ty, Ty::Callable { .. }) {
                continue;
            }
            let Some(arg) = args.get(index) else {
                continue;
            };
            for closure_id in self.closure_ids_in_operand(states, &arg.value) {
                if !self.closure_is_capturing(closure_id) {
                    continue;
                }
                if !emitted.insert((closure_id, span.start, 3)) {
                    continue;
                }
                diagnostics.push(
                    Diagnostic::error(
                        "a capturing closure cannot cross the C function pointer boundary yet",
                    )
                    .with_label(
                        Label::new(span)
                            .with_message("the closure environment has no place in an 8-byte C function pointer"),
                    )
                    .with_note(
                        "the P2b `to_raw_fn_ptr` boundary will fix the environment storage; pass an explicit `env` pointer instead for now",
                    ),
                );
            }
        }
    }

    /// P2b2a：闭包值逃逸时，若它还捕获了拥有型值（`String`/`TaskHandle`/
    /// 其他非 copy-like 值）则报错；纯 copy-like 捕获可以安全逃逸。
    fn report_escaping_owning_captures(
        &self,
        closure_ids: &BTreeSet<ClosureId>,
        span: ql_span::Span,
        context: &str,
        diagnostics: &mut Vec<Diagnostic>,
        emitted: &mut HashSet<(ClosureId, usize, u8)>,
    ) {
        for &closure_id in closure_ids {
            if !self.closure_is_capturing(closure_id)
                || self.closure_has_only_copy_like_captures(closure_id)
            {
                continue;
            }
            if !emitted.insert((closure_id, span.start, 1)) {
                continue;
            }
            diagnostics.push(
                Diagnostic::error(format!(
                    "a closure that captures an owning value cannot {context} yet"
                ))
                .with_label(
                    Label::new(span)
                        .with_message("only closures over copy-like values may escape their defining function"),
                )
                .with_note(
                    "owning captures that escape arrive with the P2b2 owning-capture lowering; non-escaping closures may still capture `String`s and task handles",
                ),
            );
        }
    }

    /// S2：`go` 的 callee 可以是 callable 值（闭包字面量或函数值绑定）。
    ///
    /// D4：跨 fiber 只允许 `move` 闭包——任务帧按 E-04 复制捕获值，绝不共享
    /// 调用者栈上的环境；非 `move` 闭包会把环境留在调用者作用域里，任务可能
    /// 比它活得更久，所以在这里拒绝（E_CLOSURE_GO）。`move` 闭包再按 G1
    /// 检查捕获：只允许 copy-like 值，owning 捕获继续拒绝。
    fn report_spawned_closure(
        &self,
        closure_ids: &BTreeSet<ClosureId>,
        span: ql_span::Span,
        diagnostics: &mut Vec<Diagnostic>,
        emitted: &mut HashSet<(ClosureId, usize, u8)>,
    ) {
        for &closure_id in closure_ids {
            let is_move = self.body.closure(closure_id).is_move;
            // A non-capturing closure has no environment to outlive the caller,
            // so `move` is only required once the closure actually captures.
            if !is_move && self.closure_is_capturing(closure_id) {
                if !emitted.insert((closure_id, span.start, 2)) {
                    continue;
                }
                diagnostics.push(
                    Diagnostic::error(
                        "`go` closures must be `move`: the environment is copied into the task frame",
                    )
                    .with_label(
                        Label::new(span).with_message("this `go` call spawns a closure value"),
                    )
                    .with_note(
                        "a `go` task outlives the enclosing call, so captured values are copied into the task frame instead of shared with the caller; write `go (move () => { ... })()`",
                    ),
                );
                continue;
            }
            self.report_escaping_owning_captures(
                &BTreeSet::from([closure_id]),
                span,
                "be passed to a `go` task",
                diagnostics,
                emitted,
            );
        }
    }

    fn analyze_closure_facts(&self) -> Vec<ClosureFacts> {
        let local_count = self.body.locals().len();
        let empty_state = vec![BTreeSet::new(); local_count];
        let mut entry_states = vec![None; self.body.blocks().len()];
        let mut exit_states = vec![None; self.body.blocks().len()];
        entry_states[self.body.entry.index()] = Some(empty_state);

        let mut worklist = VecDeque::from([self.body.entry]);
        while let Some(block_id) = worklist.pop_front() {
            let entry_state = entry_states[block_id.index()]
                .clone()
                .unwrap_or_else(|| vec![BTreeSet::new(); local_count]);
            let exit_state = self.transfer_closure_block(block_id, entry_state, None);
            let changed_exit = exit_states[block_id.index()]
                .as_ref()
                .is_none_or(|previous| previous != &exit_state);
            if changed_exit {
                exit_states[block_id.index()] = Some(exit_state.clone());
            }

            for successor in successors(&self.body.block(block_id).terminator.kind) {
                let (merged, changed) = merge_closure_state_vec(
                    entry_states[successor.index()].as_deref(),
                    &exit_state,
                );
                if changed {
                    entry_states[successor.index()] = Some(merged);
                    worklist.push_back(successor);
                }
            }
        }

        let mut reporter = ClosureEscapeReporter::default();
        for (index, block_id) in self.body.block_ids().enumerate() {
            let entry = entry_states[index]
                .clone()
                .unwrap_or_else(|| vec![BTreeSet::new(); local_count]);
            let exit = self.transfer_closure_block(block_id, entry, Some(&mut reporter));
            // Same rule as the ownership replay: a block the worklist never reached
            // has no fixpoint exit state to reproduce, so only reached blocks are
            // required to be stable across the two rounds.
            if let Some(fixpoint) = exit_states[index].as_ref() {
                debug_assert_eq!(
                    &exit, fixpoint,
                    "closure escape block transfer should be stable"
                );
            }
        }

        reporter.finish(self.body)
    }

    fn transfer_closure_block(
        &self,
        block_id: BasicBlockId,
        mut states: Vec<BTreeSet<ClosureId>>,
        mut reporter: Option<&mut ClosureEscapeReporter>,
    ) -> Vec<BTreeSet<ClosureId>> {
        let block = self.body.block(block_id);

        for statement_id in &block.statements {
            let statement = self.body.statement(*statement_id);
            self.apply_closure_statement(
                &mut states,
                statement.span,
                &statement.kind,
                reporter.as_deref_mut(),
            );
        }

        self.apply_closure_terminator(
            &mut states,
            block.terminator.span,
            &block.terminator.kind,
            reporter,
        );

        states
    }

    fn apply_closure_statement(
        &self,
        states: &mut [BTreeSet<ClosureId>],
        span: ql_span::Span,
        statement: &StatementKind,
        reporter: Option<&mut ClosureEscapeReporter>,
    ) {
        match statement {
            StatementKind::Assign { place, value } => {
                let mut reporter = reporter;
                let tracked =
                    self.closure_ids_in_rvalue(states, value, span, reporter.as_deref_mut());
                if place.projections.is_empty() {
                    states[place.base.index()] = tracked.clone();
                    if place.base == self.body.return_local {
                        self.record_closure_escapes(
                            &tracked,
                            span,
                            ClosureEscapeKind::Return,
                            reporter,
                        );
                    } else if matches!(
                        self.body.local(place.base).kind,
                        ql_mir::LocalKind::Static { .. }
                    ) {
                        self.record_closure_escapes(
                            &tracked,
                            span,
                            ClosureEscapeKind::StaticItem,
                            reporter,
                        );
                    }
                } else {
                    // P2b2a：闭包值被写进容器字段/元素，按最后一级投影记形状。
                    let kind = self.closure_escape_kind_for_store_place(place);
                    self.record_closure_escapes(&tracked, span, kind, reporter);
                }
            }
            StatementKind::BindPattern {
                pattern, source, ..
            } => {
                let tracked = self.closure_ids_in_operand(states, source);
                for local in self.binding_pattern_mir_locals(*pattern) {
                    states[local.index()] = tracked.clone();
                }
            }
            StatementKind::Eval { value } => {
                let _ = self.closure_ids_in_rvalue(states, value, span, reporter);
            }
            StatementKind::StorageLive { local } | StatementKind::StorageDead { local } => {
                states[local.index()].clear();
            }
            StatementKind::RegisterCleanup { .. } | StatementKind::RunCleanup { .. } => {}
            StatementKind::TaskSpawnScope { callee, args, .. } => {
                let mut reporter = reporter;
                // P2b2a：`go` 任务的 callee/实参里出现闭包值，统一记成
                // `TaskSpawn` 这种逃逸形状。
                let callee_ids = self.closure_ids_in_operand(states, callee);
                self.record_closure_escapes(
                    &callee_ids,
                    span,
                    ClosureEscapeKind::TaskSpawn,
                    reporter.as_deref_mut(),
                );
                for arg in args {
                    let arg_ids = self.closure_ids_in_operand(states, &arg.value);
                    self.record_closure_escapes(
                        &arg_ids,
                        span,
                        ClosureEscapeKind::TaskSpawn,
                        reporter.as_deref_mut(),
                    );
                }
            }
            StatementKind::TaskJoin { task, result } => {
                // join 只是读取被消费的任务句柄；结果 locals 里可能装的是
                // 一个 closure 值，因此把它重置为空集合（不会逃逸）。
                let _ = self.closure_ids_in_operand(states, task);
                if let Some(place) = result
                    && place.projections.is_empty()
                {
                    states[place.base.index()] = BTreeSet::new();
                }
            }
            StatementKind::TaskCancel { task } => {
                let _ = self.closure_ids_in_operand(states, task);
            }
            StatementKind::TaskTryJoin {
                task,
                ready,
                result,
                ..
            } => {
                let _ = self.closure_ids_in_operand(states, task);
                if ready.projections.is_empty() {
                    states[ready.base.index()] = BTreeSet::new();
                }
                if let Some(result) = result
                    && result.projections.is_empty()
                {
                    states[result.base.index()] = BTreeSet::new();
                }
            }
            StatementKind::TaskDetach { task } => {
                let _ = self.closure_ids_in_operand(states, task);
            }
            StatementKind::TaskCheckCancelled { task, result } => {
                let _ = self.closure_ids_in_operand(states, task);
                if result.projections.is_empty() {
                    states[result.base.index()] = BTreeSet::new();
                }
            }
            StatementKind::ScopeEnter { .. } | StatementKind::ScopeExit { .. } => {}
        }
    }

    fn apply_closure_terminator(
        &self,
        _states: &mut [BTreeSet<ClosureId>],
        _span: ql_span::Span,
        _terminator: &TerminatorKind,
        _reporter: Option<&mut ClosureEscapeReporter>,
    ) {
    }

    fn closure_ids_in_rvalue(
        &self,
        states: &[BTreeSet<ClosureId>],
        value: &Rvalue,
        span: ql_span::Span,
        mut reporter: Option<&mut ClosureEscapeReporter>,
    ) -> BTreeSet<ClosureId> {
        match value {
            Rvalue::Use(operand) => self.closure_ids_in_operand(states, operand),
            Rvalue::Tuple(items) | Rvalue::Array(items) => {
                let tracked = items
                    .iter()
                    .flat_map(|item| self.closure_ids_in_operand(states, item))
                    .collect::<BTreeSet<_>>();
                let kind = match value {
                    Rvalue::Tuple(_) => ClosureEscapeKind::TupleElement,
                    _ => ClosureEscapeKind::ArrayElement,
                };
                self.record_closure_escapes(&tracked, span, kind, reporter.as_deref_mut());
                tracked
            }
            Rvalue::RepeatArray { value, .. } => {
                let tracked = self.closure_ids_in_operand(states, value);
                self.record_closure_escapes(
                    &tracked,
                    span,
                    ClosureEscapeKind::ArrayElement,
                    reporter.as_deref_mut(),
                );
                tracked
            }
            Rvalue::Call { callee, args, .. } => {
                let callee_ids = self.closure_ids_in_operand(states, callee);
                self.record_closure_escapes(
                    &callee_ids,
                    span,
                    ClosureEscapeKind::CallCallee,
                    reporter.as_deref_mut(),
                );
                for arg in args {
                    let arg_ids = self.closure_ids_in_operand(states, &arg.value);
                    self.record_closure_escapes(
                        &arg_ids,
                        span,
                        ClosureEscapeKind::CallArgument,
                        reporter.as_deref_mut(),
                    );
                }
                BTreeSet::new()
            }
            Rvalue::TaskSpawn { callee, args, .. } => {
                // P2b2a：`go` 闭包值（callee 或实参）记成 `TaskSpawn`。
                let callee_ids = self.closure_ids_in_operand(states, callee);
                self.record_closure_escapes(
                    &callee_ids,
                    span,
                    ClosureEscapeKind::TaskSpawn,
                    reporter.as_deref_mut(),
                );
                for arg in args {
                    let arg_ids = self.closure_ids_in_operand(states, &arg.value);
                    self.record_closure_escapes(
                        &arg_ids,
                        span,
                        ClosureEscapeKind::TaskSpawn,
                        reporter.as_deref_mut(),
                    );
                }
                BTreeSet::new()
            }
            Rvalue::Binary { left, right, .. } => self
                .closure_ids_in_operand(states, left)
                .into_iter()
                .chain(self.closure_ids_in_operand(states, right))
                .collect(),
            Rvalue::StringConcat { left, right } => self
                .closure_ids_in_operand(states, left)
                .into_iter()
                .chain(self.closure_ids_in_operand(states, right))
                .collect(),
            Rvalue::Unary { operand, .. }
            | Rvalue::Question(operand)
            | Rvalue::Cast { operand, .. } => self.closure_ids_in_operand(states, operand),
            Rvalue::AggregateTupleStruct { items, .. } => {
                let tracked = items
                    .iter()
                    .flat_map(|item| self.closure_ids_in_operand(states, item))
                    .collect::<BTreeSet<_>>();
                self.record_closure_escapes(
                    &tracked,
                    span,
                    ClosureEscapeKind::StructField,
                    reporter.as_deref_mut(),
                );
                tracked
            }
            Rvalue::AggregateStruct { fields, .. } => {
                let tracked = fields
                    .iter()
                    .flat_map(|field| self.closure_ids_in_operand(states, &field.value))
                    .collect::<BTreeSet<_>>();
                self.record_closure_escapes(
                    &tracked,
                    span,
                    ClosureEscapeKind::StructField,
                    reporter.as_deref_mut(),
                );
                tracked
            }
            Rvalue::Closure { closure } => {
                let decl = self.body.closure(*closure);
                for capture in &decl.captures {
                    let captured_ids = states[capture.local.index()].clone();
                    self.record_closure_escapes(
                        &captured_ids,
                        capture.span,
                        ClosureEscapeKind::CapturedByClosure { outer: *closure },
                        reporter.as_deref_mut(),
                    );
                }
                BTreeSet::from([*closure])
            }
            Rvalue::SizeOf { .. } | Rvalue::OpaqueExpr(_) => BTreeSet::new(),
        }
    }

    fn closure_ids_in_operand(
        &self,
        states: &[BTreeSet<ClosureId>],
        operand: &Operand,
    ) -> BTreeSet<ClosureId> {
        match operand {
            Operand::Place(place) if place.projections.is_empty() => {
                states[place.base.index()].clone()
            }
            Operand::Place(_) | Operand::Constant(_) => BTreeSet::new(),
        }
    }

    fn record_closure_escapes(
        &self,
        closures: &BTreeSet<ClosureId>,
        span: ql_span::Span,
        kind: ClosureEscapeKind,
        reporter: Option<&mut ClosureEscapeReporter>,
    ) {
        let Some(reporter) = reporter else {
            return;
        };

        for &closure in closures {
            reporter.record(
                closure,
                ClosureEscape {
                    span,
                    kind: kind.clone(),
                },
            );
        }
    }

    fn binding_pattern_mir_locals(&self, pattern_id: hir::PatternId) -> Vec<MirLocalId> {
        let mut locals = Vec::new();
        self.collect_binding_pattern_mir_locals(pattern_id, &mut locals);
        locals
    }

    fn collect_binding_pattern_mir_locals(
        &self,
        pattern_id: hir::PatternId,
        locals: &mut Vec<MirLocalId>,
    ) {
        match &self.hir.pattern(pattern_id).kind {
            hir::PatternKind::Binding(local_id) => {
                if let Some(local) = self.binding_locals.get(local_id).copied() {
                    locals.push(local);
                }
            }
            hir::PatternKind::Tuple(items)
            | hir::PatternKind::Array(items)
            | hir::PatternKind::TupleStruct { items, .. } => {
                for item in items {
                    self.collect_binding_pattern_mir_locals(*item, locals);
                }
            }
            hir::PatternKind::Struct { fields, .. } => {
                for field in fields {
                    self.collect_binding_pattern_mir_locals(field.pattern, locals);
                }
            }
            hir::PatternKind::Path(_)
            | hir::PatternKind::Integer(_)
            | hir::PatternKind::String(_)
            | hir::PatternKind::Bool(_)
            | hir::PatternKind::NoneLiteral
            | hir::PatternKind::Wildcard => {}
        }
    }

    fn classify_move_receiver_expr(
        &self,
        states: &[LocalState],
        callee: hir::ExprId,
        span: ql_span::Span,
        reporter: Option<&mut Reporter>,
        use_site: UseSite,
    ) -> Option<(MirLocalId, MoveReason)> {
        let hir::ExprKind::Member { object, field, .. } = &self.hir.expr(callee).kind else {
            return None;
        };
        let local = self.direct_local_for_expr(*object)?;
        let receiver_ty = self.local_ty(local)?;
        let reason = self.unique_move_receiver_reason(&receiver_ty, field)?;

        self.check_moved_use(states, local, &[], use_site.with_span(span), reporter);
        Some((local, reason))
    }

    fn apply_cleanup(
        &self,
        states: &mut [LocalState],
        refinements: &[IndexRefinement],
        exclusions: &[IndexRefinement],
        cleanup: CleanupId,
        reporter: Option<&mut Reporter>,
    ) {
        match &self.body.cleanup(cleanup).kind {
            CleanupKind::Defer { expr } => {
                let result = self.eval_cleanup_expr(
                    states.to_vec(),
                    *expr,
                    refinements,
                    exclusions,
                    reporter,
                    UseSite::deferred(self.hir.expr(*expr).span),
                );
                states.clone_from_slice(&result.states);
            }
            // A destructor consumes its receiver, exactly as a `move self` method
            // does. It runs at scope exit, after every use the scope can make, so
            // no later statement observes the local and no state change is needed.
            CleanupKind::Drop { local } => {
                let _ = local;
            }
            // An assignment never moves the overwritten value out: the place
            // keeps its storage and the destructor only reads it, so the store
            // that follows is not observed as a use of a moved value.
            CleanupKind::DropPlace { .. } => {}
            // One owning leaf of a local tracked per leaf. It runs at scope exit
            // behind the leaf's flag, so the move that cleared the flag already
            // accounted for the ownership transfer; nothing to update here.
            CleanupKind::DropPart { .. } => {}
            // A loop destroys the elements it never reached: the elements are
            // destroyed by pointer and the iterable itself was moved into the
            // loop, so there is no local state left to update here.
            CleanupKind::DropRemaining { .. } => {}
        }
    }

    fn eval_task_handle_operand_expr(
        &self,
        states: Vec<LocalState>,
        expr_id: hir::ExprId,
        refinements: &[IndexRefinement],
        exclusions: &[IndexRefinement],
        reporter: Option<&mut Reporter>,
        use_site: UseSite,
    ) -> CleanupEval {
        let expr = self.hir.expr(expr_id);
        match &expr.kind {
            hir::ExprKind::Name(_) => CleanupEval::cont(states),
            hir::ExprKind::Member { object, .. } => {
                if self
                    .precise_move_target_for_expr_with_refinements(expr_id, refinements)
                    .is_some()
                {
                    self.eval_task_handle_operand_expr(
                        states,
                        *object,
                        refinements,
                        exclusions,
                        reporter,
                        use_site.with_span(self.hir.expr(*object).span),
                    )
                } else {
                    self.eval_cleanup_expr(
                        states,
                        expr_id,
                        refinements,
                        exclusions,
                        reporter,
                        use_site,
                    )
                }
            }
            hir::ExprKind::Bracket { target, items } => {
                if self
                    .precise_move_target_for_expr_with_refinements(expr_id, refinements)
                    .is_none()
                {
                    return self.eval_cleanup_expr(
                        states,
                        expr_id,
                        refinements,
                        exclusions,
                        reporter,
                        use_site,
                    );
                }
                let mut reporter = reporter;
                let target_eval = self.eval_task_handle_operand_expr(
                    states,
                    *target,
                    refinements,
                    exclusions,
                    reporter.as_deref_mut(),
                    use_site.with_span(self.hir.expr(*target).span),
                );
                if !target_eval.continues {
                    return target_eval;
                }
                self.eval_cleanup_exprs(
                    target_eval.states,
                    items,
                    refinements,
                    exclusions,
                    reporter,
                    use_site,
                )
            }
            hir::ExprKind::Block(block) | hir::ExprKind::Unsafe(block) => {
                let block = self.hir.block(*block);
                let mut states = states;
                let mut reporter = reporter;
                for stmt_id in &block.statements {
                    let eval = self.eval_cleanup_stmt(
                        states,
                        *stmt_id,
                        refinements,
                        exclusions,
                        reporter.as_deref_mut(),
                        use_site,
                    );
                    if !eval.continues {
                        return eval;
                    }
                    states = eval.states;
                }

                if let Some(tail) = block.tail {
                    self.eval_task_handle_operand_expr(
                        states,
                        tail,
                        refinements,
                        exclusions,
                        reporter,
                        use_site.with_span(self.hir.expr(tail).span),
                    )
                } else {
                    CleanupEval::cont(states)
                }
            }
            hir::ExprKind::Question(inner) | hir::ExprKind::Cast { expr: inner, .. } => self
                .eval_task_handle_operand_expr(
                    states,
                    *inner,
                    refinements,
                    exclusions,
                    reporter,
                    use_site.with_span(self.hir.expr(*inner).span),
                ),
            _ => {
                self.eval_cleanup_expr(states, expr_id, refinements, exclusions, reporter, use_site)
            }
        }
    }

    fn eval_cleanup_expr(
        &self,
        states: Vec<LocalState>,
        expr_id: hir::ExprId,
        refinements: &[IndexRefinement],
        exclusions: &[IndexRefinement],
        reporter: Option<&mut Reporter>,
        use_site: UseSite,
    ) -> CleanupEval {
        let expr = self.hir.expr(expr_id);
        if self
            .precise_move_target_for_expr_with_refinements(expr_id, refinements)
            .is_some()
            && let Some(target) =
                self.task_handle_target_for_expr_with_refinements(expr_id, refinements)
        {
            let mut reporter = reporter;
            let eval = self.eval_task_handle_operand_expr(
                states,
                expr_id,
                refinements,
                exclusions,
                reporter.as_deref_mut(),
                use_site.with_span(expr.span),
            );
            if !eval.continues {
                return eval;
            }

            self.check_moved_use(
                &eval.states,
                target.local,
                &target.path,
                use_site.with_span(expr.span),
                reporter.as_deref_mut(),
            );
            self.record_event(reporter, expr.span, target.local, LocalEventKind::Read);
            return CleanupEval::cont(eval.states);
        }
        match &expr.kind {
            hir::ExprKind::Name(_) => {
                if let Some(local) = self.direct_local_for_expr(expr_id) {
                    self.read_local(&states, local, use_site.with_span(expr.span), reporter);
                }
                CleanupEval::cont(states)
            }
            hir::ExprKind::Integer(_)
            | hir::ExprKind::String { .. }
            | hir::ExprKind::Bool(_)
            | hir::ExprKind::SizeOf { .. }
            | hir::ExprKind::NoneLiteral
            | hir::ExprKind::Closure { .. } => CleanupEval::cont(states),
            hir::ExprKind::Tuple(items) | hir::ExprKind::Array(items) => {
                self.eval_cleanup_exprs(states, items, refinements, exclusions, reporter, use_site)
            }
            hir::ExprKind::RepeatArray { value, .. } => self.eval_cleanup_expr(
                states,
                *value,
                refinements,
                exclusions,
                reporter,
                use_site.with_span(self.hir.expr(*value).span),
            ),
            hir::ExprKind::Block(block) | hir::ExprKind::Unsafe(block) => {
                self.eval_cleanup_block(states, *block, refinements, exclusions, reporter, use_site)
            }
            // S1 的并发表面：`go` 只包一个调用表达式，`scope` 是块。
            // typeck 会在进入借用检查之前对并发节点报"lowering 未实现"并拒绝编译，
            // 这里仍按 operand/块继续求值，保证流程分析在结构上是完备的。
            hir::ExprKind::Go(call) => self.eval_cleanup_expr(
                states,
                *call,
                refinements,
                exclusions,
                reporter,
                use_site.with_span(self.hir.expr(*call).span),
            ),
            hir::ExprKind::Scope(block) => {
                self.eval_cleanup_block(states, *block, refinements, exclusions, reporter, use_site)
            }
            hir::ExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                let mut reporter = reporter;
                let condition_eval = self.eval_cleanup_expr(
                    states,
                    *condition,
                    refinements,
                    exclusions,
                    reporter.as_deref_mut(),
                    use_site.with_span(self.hir.expr(*condition).span),
                );
                if !condition_eval.continues {
                    return condition_eval;
                }
                let condition_refinement = self.cleanup_bool_index_refinement_for_expr(*condition);
                let then_impossible = branch_index_constraints_conflict(
                    refinements,
                    exclusions,
                    &condition_refinement.when_true,
                    &condition_refinement.when_true_excluded,
                );
                let else_impossible = branch_index_constraints_conflict(
                    refinements,
                    exclusions,
                    &condition_refinement.when_false,
                    &condition_refinement.when_false_excluded,
                );
                let then_refinements =
                    apply_branch_index_refinements(refinements, &condition_refinement.when_true);
                let then_exclusions = apply_branch_index_exclusions(
                    exclusions,
                    refinements,
                    &condition_refinement.when_true,
                    &condition_refinement.when_true_excluded,
                );
                let else_refinements =
                    apply_branch_index_refinements(refinements, &condition_refinement.when_false);
                let else_exclusions = apply_branch_index_exclusions(
                    exclusions,
                    refinements,
                    &condition_refinement.when_false,
                    &condition_refinement.when_false_excluded,
                );

                let then_eval = if then_impossible {
                    CleanupEval::stop(condition_eval.states.clone())
                } else {
                    self.eval_cleanup_block(
                        condition_eval.states.clone(),
                        *then_branch,
                        &then_refinements,
                        &then_exclusions,
                        reporter.as_deref_mut(),
                        use_site,
                    )
                };
                let else_eval = if let Some(else_expr) = else_branch {
                    if else_impossible {
                        CleanupEval::stop(condition_eval.states)
                    } else {
                        self.eval_cleanup_expr(
                            condition_eval.states,
                            *else_expr,
                            &else_refinements,
                            &else_exclusions,
                            reporter,
                            use_site.with_span(self.hir.expr(*else_expr).span),
                        )
                    }
                } else if else_impossible {
                    CleanupEval::stop(condition_eval.states)
                } else {
                    CleanupEval::cont(condition_eval.states)
                };
                merge_cleanup_branches(then_eval, else_eval)
            }
            hir::ExprKind::Match { value, arms } => {
                let mut reporter = reporter;
                let scrutinee_eval = self.eval_cleanup_expr(
                    states,
                    *value,
                    refinements,
                    exclusions,
                    reporter.as_deref_mut(),
                    use_site.with_span(self.hir.expr(*value).span),
                );
                if !scrutinee_eval.continues {
                    return scrutinee_eval;
                }

                let mut arm_results = Vec::with_capacity(arms.len());
                for arm in arms {
                    let mut arm_eval = CleanupEval::cont(scrutinee_eval.states.clone());
                    let mut arm_refinements = refinements.to_vec();
                    let mut arm_exclusions = exclusions.to_vec();
                    if let Some(guard) = arm.guard {
                        arm_eval = self.eval_cleanup_expr(
                            arm_eval.states,
                            guard,
                            refinements,
                            exclusions,
                            reporter.as_deref_mut(),
                            use_site.with_span(self.hir.expr(guard).span),
                        );
                        let guard_refinement = self.cleanup_bool_index_refinement_for_expr(guard);
                        if branch_index_constraints_conflict(
                            refinements,
                            exclusions,
                            &guard_refinement.when_true,
                            &guard_refinement.when_true_excluded,
                        ) {
                            arm_results.push(CleanupEval::stop(arm_eval.states));
                            continue;
                        }
                        arm_refinements = apply_branch_index_refinements(
                            refinements,
                            &guard_refinement.when_true,
                        );
                        arm_exclusions = apply_branch_index_exclusions(
                            exclusions,
                            refinements,
                            &guard_refinement.when_true,
                            &guard_refinement.when_true_excluded,
                        );
                    }
                    if arm_eval.continues {
                        arm_eval = self.eval_cleanup_expr(
                            arm_eval.states,
                            arm.body,
                            &arm_refinements,
                            &arm_exclusions,
                            reporter.as_deref_mut(),
                            use_site.with_span(self.hir.expr(arm.body).span),
                        );
                    }
                    arm_results.push(arm_eval);
                }

                merge_cleanup_branch_set(scrutinee_eval.states, arm_results)
            }
            hir::ExprKind::Call { callee, args } => {
                let mut reporter = reporter;
                let mut states = states;
                let pending_consume = self.classify_move_receiver_expr(
                    &states,
                    *callee,
                    expr.span,
                    reporter.as_deref_mut(),
                    use_site,
                );
                if pending_consume.is_none() {
                    let callee_eval = self.eval_cleanup_expr(
                        states,
                        *callee,
                        refinements,
                        exclusions,
                        reporter.as_deref_mut(),
                        use_site.with_span(self.hir.expr(*callee).span),
                    );
                    if !callee_eval.continues {
                        return callee_eval;
                    }
                    states = callee_eval.states;
                }
                for (index, arg) in args.iter().enumerate() {
                    let value = match arg {
                        hir::CallArg::Positional(value) => *value,
                        hir::CallArg::Named { value, .. } => *value,
                    };
                    let value_span = self.hir.expr(value).span;
                    if let Some((target, reason)) = self
                        .classify_task_handle_call_argument_expr_with_refinements(
                            expr.span,
                            index,
                            value,
                            refinements,
                        )
                    {
                        let arg_eval = self.eval_task_handle_operand_expr(
                            states,
                            value,
                            refinements,
                            exclusions,
                            reporter.as_deref_mut(),
                            use_site.with_span(value_span),
                        );
                        if !arg_eval.continues {
                            return arg_eval;
                        }
                        states = arg_eval.states;
                        self.check_moved_use(
                            &states,
                            target.local,
                            &target.path,
                            use_site.with_span(value_span),
                            reporter.as_deref_mut(),
                        );
                        self.apply_consume(
                            &mut states,
                            target.local,
                            &target.path,
                            value_span,
                            reason,
                            reporter.as_deref_mut(),
                        );
                        continue;
                    }
                    let arg_eval = self.eval_cleanup_expr(
                        states,
                        value,
                        refinements,
                        exclusions,
                        reporter.as_deref_mut(),
                        use_site.with_span(value_span),
                    );
                    if !arg_eval.continues {
                        return arg_eval;
                    }
                    states = arg_eval.states;
                }
                if let Some((local, reason)) = pending_consume {
                    self.apply_consume(&mut states, local, &[], expr.span, reason, reporter);
                }
                CleanupEval::cont(states)
            }
            hir::ExprKind::Member { object, .. } => self.eval_cleanup_expr(
                states,
                *object,
                refinements,
                exclusions,
                reporter,
                use_site.with_span(self.hir.expr(*object).span),
            ),
            hir::ExprKind::Bracket { target, items } => {
                let mut reporter = reporter;
                let target_eval = self.eval_cleanup_expr(
                    states,
                    *target,
                    refinements,
                    exclusions,
                    reporter.as_deref_mut(),
                    use_site.with_span(self.hir.expr(*target).span),
                );
                if !target_eval.continues {
                    return target_eval;
                }
                self.eval_cleanup_exprs(
                    target_eval.states,
                    items,
                    refinements,
                    exclusions,
                    reporter,
                    use_site,
                )
            }
            hir::ExprKind::StructLiteral { fields, .. } => self.eval_cleanup_exprs(
                states,
                &fields.iter().map(|field| field.value).collect::<Vec<_>>(),
                refinements,
                exclusions,
                reporter,
                use_site,
            ),
            hir::ExprKind::Binary {
                left,
                op: BinaryOp::Assign,
                right,
            } => {
                let mut reporter = reporter;
                let target_eval = self.eval_cleanup_assign_target(
                    states,
                    *left,
                    refinements,
                    exclusions,
                    reporter.as_deref_mut(),
                    use_site,
                );
                if !target_eval.continues {
                    return CleanupEval::stop(target_eval.states);
                }

                let mut states = target_eval.states;
                let value_eval = self.eval_cleanup_expr(
                    states,
                    *right,
                    refinements,
                    exclusions,
                    reporter.as_deref_mut(),
                    use_site.with_span(self.hir.expr(*right).span),
                );
                if !value_eval.continues {
                    return value_eval;
                }
                states = value_eval.states;
                if let Some(target) = target_eval.move_target {
                    self.write_move_target(
                        &mut states,
                        target.local,
                        &target.path,
                        expr.span,
                        reporter,
                    );
                }
                CleanupEval::cont(states)
            }
            hir::ExprKind::Binary { left, right, .. } => {
                let mut reporter = reporter;
                let left_eval = self.eval_cleanup_expr(
                    states,
                    *left,
                    refinements,
                    exclusions,
                    reporter.as_deref_mut(),
                    use_site.with_span(self.hir.expr(*left).span),
                );
                if !left_eval.continues {
                    return left_eval;
                }
                self.eval_cleanup_expr(
                    left_eval.states,
                    *right,
                    refinements,
                    exclusions,
                    reporter,
                    use_site.with_span(self.hir.expr(*right).span),
                )
            }
            hir::ExprKind::Unary { op, expr: inner } => {
                let mut reporter = reporter;
                if let Some((target, reason)) =
                    self.classify_task_handle_unary_expr_with_refinements(*op, *inner, refinements)
                {
                    let inner_eval = self.eval_task_handle_operand_expr(
                        states,
                        *inner,
                        refinements,
                        exclusions,
                        reporter.as_deref_mut(),
                        use_site.with_span(self.hir.expr(*inner).span),
                    );
                    if !inner_eval.continues {
                        return inner_eval;
                    }

                    let mut states = inner_eval.states;
                    self.check_moved_use(
                        &states,
                        target.local,
                        &target.path,
                        use_site.with_span(expr.span),
                        reporter.as_deref_mut(),
                    );
                    self.apply_consume(
                        &mut states,
                        target.local,
                        &target.path,
                        expr.span,
                        reason,
                        reporter,
                    );
                    return CleanupEval::cont(states);
                }
                self.eval_cleanup_expr(
                    states,
                    *inner,
                    refinements,
                    exclusions,
                    reporter,
                    use_site.with_span(self.hir.expr(*inner).span),
                )
            }
            hir::ExprKind::Question(inner) | hir::ExprKind::Cast { expr: inner, .. } => self
                .eval_cleanup_expr(
                    states,
                    *inner,
                    refinements,
                    exclusions,
                    reporter,
                    use_site.with_span(self.hir.expr(*inner).span),
                ),
        }
    }

    fn eval_cleanup_exprs(
        &self,
        mut states: Vec<LocalState>,
        exprs: &[hir::ExprId],
        refinements: &[IndexRefinement],
        exclusions: &[IndexRefinement],
        mut reporter: Option<&mut Reporter>,
        use_site: UseSite,
    ) -> CleanupEval {
        for expr in exprs {
            let eval = self.eval_cleanup_expr(
                states,
                *expr,
                refinements,
                exclusions,
                reporter.as_deref_mut(),
                use_site.with_span(self.hir.expr(*expr).span),
            );
            if !eval.continues {
                return eval;
            }
            states = eval.states;
        }
        CleanupEval::cont(states)
    }

    fn eval_cleanup_block(
        &self,
        mut states: Vec<LocalState>,
        block_id: hir::BlockId,
        refinements: &[IndexRefinement],
        exclusions: &[IndexRefinement],
        mut reporter: Option<&mut Reporter>,
        use_site: UseSite,
    ) -> CleanupEval {
        let block = self.hir.block(block_id);
        for stmt_id in &block.statements {
            let eval = self.eval_cleanup_stmt(
                states,
                *stmt_id,
                refinements,
                exclusions,
                reporter.as_deref_mut(),
                use_site,
            );
            if !eval.continues {
                return eval;
            }
            states = eval.states;
        }

        if let Some(tail) = block.tail {
            self.eval_cleanup_expr(
                states,
                tail,
                refinements,
                exclusions,
                reporter,
                use_site.with_span(self.hir.expr(tail).span),
            )
        } else {
            CleanupEval::cont(states)
        }
    }

    fn eval_cleanup_stmt(
        &self,
        states: Vec<LocalState>,
        stmt_id: hir::StmtId,
        refinements: &[IndexRefinement],
        exclusions: &[IndexRefinement],
        mut reporter: Option<&mut Reporter>,
        use_site: UseSite,
    ) -> CleanupEval {
        let stmt = self.hir.stmt(stmt_id);
        match &stmt.kind {
            hir::StmtKind::Let { value, .. } => self.eval_cleanup_expr(
                states,
                *value,
                refinements,
                exclusions,
                reporter,
                use_site.with_span(self.hir.expr(*value).span),
            ),
            hir::StmtKind::Return(Some(expr)) => {
                let expr_span = self.hir.expr(*expr).span;
                let mut eval = if self
                    .classify_task_handle_return_expr_with_refinements(*expr, refinements)
                    .is_some()
                {
                    self.eval_task_handle_operand_expr(
                        states,
                        *expr,
                        refinements,
                        exclusions,
                        reporter.as_deref_mut(),
                        use_site.with_span(expr_span),
                    )
                } else {
                    self.eval_cleanup_expr(
                        states,
                        *expr,
                        refinements,
                        exclusions,
                        reporter.as_deref_mut(),
                        use_site.with_span(expr_span),
                    )
                };
                if let Some((target, reason)) =
                    self.classify_task_handle_return_expr_with_refinements(*expr, refinements)
                {
                    self.check_moved_use(
                        &eval.states,
                        target.local,
                        &target.path,
                        use_site.with_span(expr_span),
                        reporter.as_deref_mut(),
                    );
                    self.apply_consume(
                        &mut eval.states,
                        target.local,
                        &target.path,
                        expr_span,
                        reason,
                        reporter.as_deref_mut(),
                    );
                }
                CleanupEval::stop(eval.states)
            }
            hir::StmtKind::Return(None) | hir::StmtKind::Break | hir::StmtKind::Continue => {
                CleanupEval::stop(states)
            }
            // Nested `defer` inside a deferred cleanup needs dedicated runtime modeling later.
            hir::StmtKind::Defer(_) => CleanupEval::cont(states),
            hir::StmtKind::While { condition, body } => {
                let condition_eval = self.eval_cleanup_expr(
                    states,
                    *condition,
                    refinements,
                    exclusions,
                    reporter.as_deref_mut(),
                    use_site.with_span(self.hir.expr(*condition).span),
                );
                if !condition_eval.continues {
                    return condition_eval;
                }
                if branch_index_constraints_conflict(
                    refinements,
                    exclusions,
                    &self
                        .cleanup_bool_index_refinement_for_expr(*condition)
                        .when_true,
                    &self
                        .cleanup_bool_index_refinement_for_expr(*condition)
                        .when_true_excluded,
                ) {
                    return CleanupEval::cont(condition_eval.states);
                }
                let condition_refinement = self.cleanup_bool_index_refinement_for_expr(*condition);
                let body_refinements =
                    apply_branch_index_refinements(refinements, &condition_refinement.when_true);
                let body_exclusions = apply_branch_index_exclusions(
                    exclusions,
                    refinements,
                    &condition_refinement.when_true,
                    &condition_refinement.when_true_excluded,
                );
                let body_eval = self.eval_cleanup_block(
                    condition_eval.states.clone(),
                    *body,
                    &body_refinements,
                    &body_exclusions,
                    reporter,
                    use_site,
                );
                CleanupEval::cont(
                    merge_state_vec(Some(&condition_eval.states), &body_eval.states).0,
                )
            }
            hir::StmtKind::Loop { body } => {
                self.eval_cleanup_block(states, *body, refinements, exclusions, reporter, use_site)
            }
            hir::StmtKind::For { iterable, body, .. } => {
                let iterable_eval = self.eval_cleanup_expr(
                    states,
                    *iterable,
                    refinements,
                    exclusions,
                    reporter.as_deref_mut(),
                    use_site.with_span(self.hir.expr(*iterable).span),
                );
                if !iterable_eval.continues {
                    return iterable_eval;
                }
                let body_eval = self.eval_cleanup_block(
                    iterable_eval.states.clone(),
                    *body,
                    refinements,
                    exclusions,
                    reporter,
                    use_site,
                );
                CleanupEval::cont(merge_state_vec(Some(&iterable_eval.states), &body_eval.states).0)
            }
            hir::StmtKind::Expr { expr, .. } => self.eval_cleanup_expr(
                states,
                *expr,
                refinements,
                exclusions,
                reporter,
                use_site.with_span(self.hir.expr(*expr).span),
            ),
        }
    }

    fn eval_cleanup_assign_target(
        &self,
        states: Vec<LocalState>,
        expr_id: hir::ExprId,
        refinements: &[IndexRefinement],
        exclusions: &[IndexRefinement],
        reporter: Option<&mut Reporter>,
        use_site: UseSite,
    ) -> CleanupAssignTarget {
        let expr = self.hir.expr(expr_id);
        match &expr.kind {
            hir::ExprKind::Name(_) => CleanupAssignTarget::cont(
                states,
                self.precise_move_target_for_expr_with_refinements(expr_id, refinements),
            ),
            hir::ExprKind::Member { object, .. } => {
                let eval = self.eval_cleanup_expr(
                    states,
                    *object,
                    refinements,
                    exclusions,
                    reporter,
                    use_site.with_span(self.hir.expr(*object).span),
                );
                CleanupAssignTarget::from_eval(
                    eval,
                    self.precise_move_target_for_expr_with_refinements(expr_id, refinements),
                )
            }
            hir::ExprKind::Bracket { target, items } => {
                let mut reporter = reporter;
                let target_eval = self.eval_cleanup_expr(
                    states,
                    *target,
                    refinements,
                    exclusions,
                    reporter.as_deref_mut(),
                    use_site.with_span(self.hir.expr(*target).span),
                );
                if !target_eval.continues {
                    return CleanupAssignTarget::from_eval(target_eval, None);
                }
                let items_eval = self.eval_cleanup_exprs(
                    target_eval.states,
                    items,
                    refinements,
                    exclusions,
                    reporter,
                    use_site,
                );
                CleanupAssignTarget::from_eval(
                    items_eval,
                    self.precise_move_target_for_expr_with_refinements(expr_id, refinements),
                )
            }
            _ => {
                let eval = self.eval_cleanup_expr(
                    states,
                    expr_id,
                    refinements,
                    exclusions,
                    reporter,
                    use_site.with_span(expr.span),
                );
                CleanupAssignTarget::from_eval(eval, None)
            }
        }
    }

    fn record_event(
        &self,
        reporter: Option<&mut Reporter>,
        span: ql_span::Span,
        local: MirLocalId,
        kind: LocalEventKind,
    ) {
        let Some(reporter) = reporter else {
            return;
        };
        reporter.events.push(LocalEvent { span, local, kind });
    }
}

#[derive(Default)]
struct Reporter {
    events: Vec<LocalEvent>,
    diagnostics: Vec<Diagnostic>,
    emitted: HashSet<DiagnosticKey>,
    // 同一个「借用的接收者整值搬出」（G15）可能被两条路径各处理一次：方法值
    // 接收者（`classify_move_receiver_operand`）和同一调用的第 0 个实参
    // （`read_or_consume_operand`）指向同一个 `self`。按（局部, span）去重，
    // 只报一条。
    borrowed_receiver_moves: HashSet<(MirLocalId, ql_span::Span)>,
}

#[derive(Default)]
struct ClosureEscapeReporter {
    escapes: HashMap<ClosureId, Vec<ClosureEscape>>,
    emitted: HashSet<(ClosureId, ClosureEscape)>,
}

impl ClosureEscapeReporter {
    fn record(&mut self, closure: ClosureId, escape: ClosureEscape) {
        if !self.emitted.insert((closure, escape.clone())) {
            return;
        }
        self.escapes.entry(closure).or_default().push(escape);
    }

    fn finish(mut self, body: &MirBody) -> Vec<ClosureFacts> {
        for escapes in self.escapes.values_mut() {
            escapes.sort_by_key(|escape| {
                (
                    escape.span.start,
                    escape.span.end,
                    render_closure_escape_sort_key(&escape.kind),
                )
            });
        }

        body.closure_ids()
            .map(|closure| ClosureFacts {
                closure,
                escapes: self.escapes.remove(&closure).unwrap_or_default(),
            })
            .collect()
    }
}

#[derive(Clone, Debug)]
struct CleanupEval {
    states: Vec<LocalState>,
    continues: bool,
}

impl CleanupEval {
    fn cont(states: Vec<LocalState>) -> Self {
        Self {
            states,
            continues: true,
        }
    }

    fn stop(states: Vec<LocalState>) -> Self {
        Self {
            states,
            continues: false,
        }
    }
}

#[derive(Clone, Debug)]
struct CleanupAssignTarget {
    states: Vec<LocalState>,
    continues: bool,
    move_target: Option<MoveTarget>,
}

impl CleanupAssignTarget {
    fn cont(states: Vec<LocalState>, move_target: Option<MoveTarget>) -> Self {
        Self {
            states,
            continues: true,
            move_target,
        }
    }

    fn from_eval(eval: CleanupEval, move_target: Option<MoveTarget>) -> Self {
        Self {
            states: eval.states,
            continues: eval.continues,
            move_target,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct UseSite {
    span: ql_span::Span,
    label: &'static str,
    note: Option<&'static str>,
}

impl UseSite {
    fn normal(span: ql_span::Span) -> Self {
        Self {
            span,
            label: "use here",
            note: None,
        }
    }

    fn closure_capture(span: ql_span::Span) -> Self {
        Self {
            span,
            label: "captured here by closure",
            note: None,
        }
    }

    fn move_closure_capture(span: ql_span::Span) -> Self {
        Self {
            span,
            label: "captured here by `move` closure",
            note: Some("move closures consume captured locals when the closure value is created"),
        }
    }

    fn deferred(span: ql_span::Span) -> Self {
        Self {
            span,
            label: "used here when deferred cleanup runs",
            note: Some("deferred cleanup executes on scope exit in LIFO order"),
        }
    }

    fn with_span(self, span: ql_span::Span) -> Self {
        Self { span, ..self }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct DiagnosticKey {
    local: MirLocalId,
    use_span: ql_span::Span,
    certainty: MoveCertainty,
    origin_spans: Vec<ql_span::Span>,
}

fn merge_closure_state_vec(
    existing: Option<&[BTreeSet<ClosureId>]>,
    incoming: &[BTreeSet<ClosureId>],
) -> (Vec<BTreeSet<ClosureId>>, bool) {
    match existing {
        None => (incoming.to_vec(), true),
        Some(existing) => {
            let merged = existing
                .iter()
                .zip(incoming)
                .map(|(existing, incoming)| existing.union(incoming).copied().collect())
                .collect::<Vec<BTreeSet<ClosureId>>>();
            let changed = merged != existing;
            (merged, changed)
        }
    }
}

fn merge_state_vec(
    existing: Option<&[LocalState]>,
    incoming: &[LocalState],
) -> (Vec<LocalState>, bool) {
    match existing {
        None => (incoming.to_vec(), true),
        Some(existing) => {
            let merged = existing
                .iter()
                .zip(incoming)
                .map(|(existing, incoming)| merge_local_state(existing, incoming))
                .collect::<Vec<_>>();
            let changed = merged != existing;
            (merged, changed)
        }
    }
}

fn merge_index_refinement_vec(
    existing: Option<&[IndexRefinement]>,
    incoming: &[IndexRefinement],
) -> (Vec<IndexRefinement>, bool) {
    match existing {
        None => (incoming.to_vec(), true),
        Some(existing) => {
            let merged = existing
                .iter()
                .filter(|refinement| incoming.contains(refinement))
                .cloned()
                .collect::<Vec<_>>();
            let changed = merged != existing;
            (merged, changed)
        }
    }
}

fn merge_index_exclusion_vec(
    existing: Option<&[IndexRefinement]>,
    incoming: &[IndexRefinement],
) -> (Vec<IndexRefinement>, bool) {
    match existing {
        None => (incoming.to_vec(), true),
        Some(existing) => {
            let merged = existing
                .iter()
                .filter(|refinement| incoming.contains(refinement))
                .cloned()
                .collect::<Vec<_>>();
            let changed = merged != existing;
            (merged, changed)
        }
    }
}

fn apply_branch_index_refinements(
    base: &[IndexRefinement],
    incoming: &[IndexRefinement],
) -> Vec<IndexRefinement> {
    if incoming.is_empty() {
        return base.to_vec();
    }

    let mut merged = base
        .iter()
        .filter(|candidate| {
            !incoming
                .iter()
                .any(|refinement| refinement.target == candidate.target)
        })
        .cloned()
        .collect::<Vec<_>>();
    merged.extend_from_slice(incoming);
    merged.sort();
    merged.dedup();
    merged
}

fn apply_branch_index_exclusions(
    base: &[IndexRefinement],
    base_refinements: &[IndexRefinement],
    incoming_refinements: &[IndexRefinement],
    incoming_exclusions: &[IndexRefinement],
) -> Vec<IndexRefinement> {
    let mut merged = base
        .iter()
        .filter(|candidate| {
            !incoming_refinements.iter().any(|refinement| {
                refinement.target == candidate.target && refinement.value == candidate.value
            }) && !base_refinements.iter().any(|refinement| {
                refinement.target == candidate.target && refinement.value == candidate.value
            })
        })
        .cloned()
        .collect::<Vec<_>>();
    merged.extend_from_slice(incoming_exclusions);
    merged.sort();
    merged.dedup();
    merged
}

fn branch_index_constraints_conflict(
    base_refinements: &[IndexRefinement],
    base_exclusions: &[IndexRefinement],
    incoming_refinements: &[IndexRefinement],
    incoming_exclusions: &[IndexRefinement],
) -> bool {
    incoming_refinements.iter().any(|incoming| {
        base_exclusions.contains(incoming)
            || base_refinements.iter().any(|existing| {
                existing.target == incoming.target && existing.value != incoming.value
            })
    }) || incoming_exclusions
        .iter()
        .any(|incoming| base_refinements.contains(incoming))
}

fn merge_cleanup_branches(left: CleanupEval, right: CleanupEval) -> CleanupEval {
    match (left.continues, right.continues) {
        (true, true) => CleanupEval::cont(merge_state_vec(Some(&left.states), &right.states).0),
        (true, false) => CleanupEval::cont(left.states),
        (false, true) => CleanupEval::cont(right.states),
        (false, false) => CleanupEval::stop(merge_state_vec(Some(&left.states), &right.states).0),
    }
}

fn merge_cleanup_branch_set(
    base_states: Vec<LocalState>,
    results: Vec<CleanupEval>,
) -> CleanupEval {
    let mut continuing: Option<Vec<LocalState>> = None;
    let mut terminated: Option<Vec<LocalState>> = None;

    if results.is_empty() {
        return CleanupEval::cont(base_states);
    }

    for result in results {
        if result.continues {
            continuing = Some(match continuing {
                Some(existing) => merge_state_vec(Some(&existing), &result.states).0,
                None => result.states,
            });
        } else {
            terminated = Some(match terminated {
                Some(existing) => merge_state_vec(Some(&existing), &result.states).0,
                None => result.states,
            });
        }
    }

    match (continuing, terminated) {
        (Some(states), _) => CleanupEval::cont(states),
        (None, Some(states)) => CleanupEval::stop(states),
        (None, None) => CleanupEval::cont(base_states),
    }
}

fn merge_local_state(left: &LocalState, right: &LocalState) -> LocalState {
    match (left, right) {
        (LocalState::Moved(left_move), LocalState::Moved(right_move)) => {
            LocalState::Moved(MoveInfo {
                certainty: match (left_move.certainty, right_move.certainty) {
                    (MoveCertainty::Definite, MoveCertainty::Definite) => MoveCertainty::Definite,
                    _ => MoveCertainty::Maybe,
                },
                origins: merge_origins(&left_move.origins, &right_move.origins),
                path_moves: merge_path_moves(&left_move.path_moves, &right_move.path_moves),
            })
        }
        (LocalState::Moved(move_info), LocalState::Available)
        | (LocalState::Available, LocalState::Moved(move_info))
        | (LocalState::Moved(move_info), LocalState::Unavailable)
        | (LocalState::Unavailable, LocalState::Moved(move_info)) => LocalState::Moved(MoveInfo {
            certainty: MoveCertainty::Maybe,
            origins: move_info.origins.clone(),
            path_moves: downgrade_path_moves_to_maybe(&move_info.path_moves),
        }),
        // This slice only tracks moved-vs-usable facts. It deliberately does not
        // diagnose uninitialized/dead uses yet, so availability wins over absence here.
        (LocalState::Available, LocalState::Available)
        | (LocalState::Available, LocalState::Unavailable)
        | (LocalState::Unavailable, LocalState::Available) => LocalState::Available,
        (LocalState::Unavailable, LocalState::Unavailable) => LocalState::Unavailable,
    }
}

fn merge_origins(left: &[MoveOrigin], right: &[MoveOrigin]) -> Vec<MoveOrigin> {
    let mut origins = left.to_vec();
    for origin in right {
        if !origins.contains(origin) {
            origins.push(origin.clone());
        }
    }
    origins.sort_by_key(|origin| (origin.span.start, origin.span.end));
    origins
}

fn record_path_move(
    existing: &[PathMoveInfo],
    path: &[MovePathSegment],
    origin: &MoveOrigin,
) -> Vec<PathMoveInfo> {
    let mut updated = existing.to_vec();
    if let Some(info) = updated.iter_mut().find(|info| info.path == path) {
        info.certainty = MoveCertainty::Definite;
        info.origins = merge_origins(&info.origins, std::slice::from_ref(origin));
    } else {
        updated.push(PathMoveInfo {
            path: path.to_vec(),
            certainty: MoveCertainty::Definite,
            origins: vec![origin.clone()],
        });
    }
    updated.sort_by(|left, right| left.path.cmp(&right.path));
    updated
}

fn apply_reinitialized_path_moves(
    existing: &[PathMoveInfo],
    written_path: &[MovePathSegment],
) -> Vec<PathMoveInfo> {
    existing
        .iter()
        .filter_map(
            |info| match path_prefix_overlap_certainty(&info.path, written_path) {
                PathOverlapCertainty::None => Some(info.clone()),
                PathOverlapCertainty::Definite => None,
                PathOverlapCertainty::Maybe => Some(PathMoveInfo {
                    path: info.path.clone(),
                    certainty: MoveCertainty::Maybe,
                    origins: info.origins.clone(),
                }),
            },
        )
        .collect()
}

fn rebuild_local_state_from_path_moves(path_moves: Vec<PathMoveInfo>) -> LocalState {
    if path_moves.is_empty() {
        return LocalState::Available;
    }

    // A non-empty set of path moves always overlaps itself, so the summarization
    // cannot fail; fall back to a maybe-moved state over every recorded origin
    // rather than unwrapping if that invariant is ever broken upstream.
    let (certainty, origins) =
        summarize_overlapping_path_moves(&path_moves, &[]).unwrap_or_else(|| {
            let origins = path_moves.iter().fold(Vec::new(), |merged, info| {
                merge_origins(&merged, &info.origins)
            });
            (MoveCertainty::Maybe, origins)
        });
    LocalState::Moved(MoveInfo {
        certainty,
        origins,
        path_moves,
    })
}

fn downgrade_path_moves_to_maybe(path_moves: &[PathMoveInfo]) -> Vec<PathMoveInfo> {
    path_moves
        .iter()
        .map(|info| PathMoveInfo {
            path: info.path.clone(),
            certainty: MoveCertainty::Maybe,
            origins: info.origins.clone(),
        })
        .collect()
}

fn merge_path_moves(left: &[PathMoveInfo], right: &[PathMoveInfo]) -> Vec<PathMoveInfo> {
    let mut candidate_paths = left
        .iter()
        .map(|info| info.path.clone())
        .collect::<Vec<_>>();
    for info in right {
        if !candidate_paths.contains(&info.path) {
            candidate_paths.push(info.path.clone());
        }
    }
    candidate_paths.sort();

    let mut merged = Vec::new();
    for path in candidate_paths {
        let left_summary = summarize_overlapping_path_moves(left, &path);
        let right_summary = summarize_overlapping_path_moves(right, &path);
        let Some((certainty, origins)) = merge_path_move_summaries(left_summary, right_summary)
        else {
            continue;
        };
        merged.push(PathMoveInfo {
            path,
            certainty,
            origins,
        });
    }
    merged
}

fn merge_path_move_summaries(
    left: Option<(MoveCertainty, Vec<MoveOrigin>)>,
    right: Option<(MoveCertainty, Vec<MoveOrigin>)>,
) -> Option<(MoveCertainty, Vec<MoveOrigin>)> {
    match (left, right) {
        (Some((left_certainty, left_origins)), Some((right_certainty, right_origins))) => Some((
            match (left_certainty, right_certainty) {
                (MoveCertainty::Definite, MoveCertainty::Definite) => MoveCertainty::Definite,
                _ => MoveCertainty::Maybe,
            },
            merge_origins(&left_origins, &right_origins),
        )),
        (Some((_, origins)), None) | (None, Some((_, origins))) => {
            Some((MoveCertainty::Maybe, origins))
        }
        (None, None) => None,
    }
}

fn summarize_overlapping_path_moves(
    path_moves: &[PathMoveInfo],
    path: &[MovePathSegment],
) -> Option<(MoveCertainty, Vec<MoveOrigin>)> {
    let overlapping = path_moves
        .iter()
        .filter_map(|info| {
            overlapping_path_move_certainty(&info.path, path, info.certainty)
                .map(|certainty| (certainty, &info.origins))
        })
        .collect::<Vec<_>>();
    if overlapping.is_empty() {
        return None;
    }

    let certainty = if overlapping
        .iter()
        .any(|(certainty, _)| *certainty == MoveCertainty::Definite)
    {
        MoveCertainty::Definite
    } else {
        MoveCertainty::Maybe
    };

    let mut origins = Vec::new();
    for (_, info_origins) in overlapping {
        origins = merge_origins(&origins, info_origins);
    }

    Some((certainty, origins))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PathOverlapCertainty {
    None,
    Maybe,
    Definite,
}

fn path_overlap_certainty(
    left: &[MovePathSegment],
    right: &[MovePathSegment],
) -> PathOverlapCertainty {
    let mut certainty = PathOverlapCertainty::Definite;
    for (left_step, right_step) in left.iter().zip(right.iter()) {
        match move_path_segment_overlap_certainty(left_step, right_step) {
            PathOverlapCertainty::None => return PathOverlapCertainty::None,
            PathOverlapCertainty::Maybe => certainty = PathOverlapCertainty::Maybe,
            PathOverlapCertainty::Definite => {}
        }
    }
    certainty
}

fn path_prefix_overlap_certainty(
    path: &[MovePathSegment],
    prefix: &[MovePathSegment],
) -> PathOverlapCertainty {
    if prefix.len() > path.len() {
        return PathOverlapCertainty::None;
    }
    path_overlap_certainty(path, prefix)
}

fn overlapping_path_move_certainty(
    moved_path: &[MovePathSegment],
    queried_path: &[MovePathSegment],
    certainty: MoveCertainty,
) -> Option<MoveCertainty> {
    match path_overlap_certainty(moved_path, queried_path) {
        PathOverlapCertainty::None => None,
        PathOverlapCertainty::Maybe => Some(MoveCertainty::Maybe),
        PathOverlapCertainty::Definite => {
            if certainty == MoveCertainty::Maybe {
                Some(MoveCertainty::Maybe)
            } else {
                Some(MoveCertainty::Definite)
            }
        }
    }
}

fn move_path_segment_overlap_certainty(
    left: &MovePathSegment,
    right: &MovePathSegment,
) -> PathOverlapCertainty {
    match (left, right) {
        (MovePathSegment::Field(left), MovePathSegment::Field(right)) => {
            if left == right {
                PathOverlapCertainty::Definite
            } else {
                PathOverlapCertainty::None
            }
        }
        (MovePathSegment::TupleIndex(left), MovePathSegment::TupleIndex(right)) => {
            if left == right {
                PathOverlapCertainty::Definite
            } else {
                PathOverlapCertainty::None
            }
        }
        (MovePathSegment::ArrayIndex(left), MovePathSegment::ArrayIndex(right)) => {
            if left == right {
                PathOverlapCertainty::Definite
            } else {
                PathOverlapCertainty::None
            }
        }
        (
            MovePathSegment::DynamicArrayIndexLocal(left),
            MovePathSegment::DynamicArrayIndexLocal(right),
        ) => {
            if left == right {
                PathOverlapCertainty::Definite
            } else {
                PathOverlapCertainty::Maybe
            }
        }
        (
            MovePathSegment::DynamicArrayIndexPath {
                local: left_local,
                path: left_path,
            },
            MovePathSegment::DynamicArrayIndexPath {
                local: right_local,
                path: right_path,
            },
        ) => {
            if left_local == right_local && left_path == right_path {
                PathOverlapCertainty::Definite
            } else {
                PathOverlapCertainty::Maybe
            }
        }
        (MovePathSegment::ArrayIndex(_), MovePathSegment::DynamicArrayIndex)
        | (MovePathSegment::DynamicArrayIndex, MovePathSegment::ArrayIndex(_))
        | (MovePathSegment::ArrayIndex(_), MovePathSegment::DynamicArrayIndexLocal(_))
        | (MovePathSegment::DynamicArrayIndexLocal(_), MovePathSegment::ArrayIndex(_))
        | (MovePathSegment::ArrayIndex(_), MovePathSegment::DynamicArrayIndexPath { .. })
        | (MovePathSegment::DynamicArrayIndexPath { .. }, MovePathSegment::ArrayIndex(_))
        | (MovePathSegment::DynamicArrayIndexLocal(_), MovePathSegment::DynamicArrayIndex)
        | (MovePathSegment::DynamicArrayIndex, MovePathSegment::DynamicArrayIndexLocal(_))
        | (
            MovePathSegment::DynamicArrayIndexLocal(_),
            MovePathSegment::DynamicArrayIndexPath { .. },
        )
        | (
            MovePathSegment::DynamicArrayIndexPath { .. },
            MovePathSegment::DynamicArrayIndexLocal(_),
        )
        | (MovePathSegment::DynamicArrayIndexPath { .. }, MovePathSegment::DynamicArrayIndex)
        | (MovePathSegment::DynamicArrayIndex, MovePathSegment::DynamicArrayIndexPath { .. })
        | (MovePathSegment::DynamicArrayIndex, MovePathSegment::DynamicArrayIndex) => {
            PathOverlapCertainty::Maybe
        }
        _ if left == right => PathOverlapCertainty::Definite,
        _ => PathOverlapCertainty::None,
    }
}

fn render_move_origin(origin: &MoveOrigin) -> String {
    match &origin.reason {
        MoveReason::MoveSelfMethod { method_name } => {
            format!("consumed here by `move self` method `{method_name}`")
        }
        MoveReason::MoveClosureCapture => "captured here by `move` closure".to_owned(),
        MoveReason::AwaitTaskHandle => "consumed here by `await`".to_owned(),
        MoveReason::SpawnTaskHandle => "consumed here by `spawn`".to_owned(),
        MoveReason::CallTaskHandleArgument => {
            "consumed here by a `Task[...]` call argument".to_owned()
        }
        MoveReason::ReturnTaskHandle => "consumed here by `return`".to_owned(),
        MoveReason::TaskHandleJoin => "consumed here by `join`".to_owned(),
        MoveReason::TaskHandleCancel => "consumed here by `cancel`".to_owned(),
        MoveReason::TaskHandleDetach => "consumed here by `detach`".to_owned(),
        MoveReason::MoveDroppableValue => {
            "consumed here because the type has a `Drop` implementation and is not copyable"
                .to_owned()
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct CallSignatureParam {
    name: Option<String>,
    consumes_task_handle: bool,
}

fn collect_task_handle_call_plans(
    hir: &hir::Module,
    resolution: &ResolutionMap,
    typeck: &TypeckResult,
    function: &Function,
) -> HashMap<ql_span::Span, Vec<bool>> {
    // Precompute which source-order call arguments consume a direct-local Task[T].
    // Both MIR block transfer and deferred-cleanup evaluation reuse this plan.
    let mut plans = HashMap::new();
    let Some(body) = function.body else {
        return plans;
    };
    collect_task_handle_call_plans_in_block(hir, resolution, typeck, body, &mut plans);
    plans
}

fn collect_immutable_binding_values(
    hir: &hir::Module,
    function: &Function,
) -> HashMap<hir::LocalId, hir::ExprId> {
    let mut values = HashMap::new();
    let Some(body) = function.body else {
        return values;
    };
    collect_immutable_binding_values_in_block(hir, body, &mut values);
    values
}

fn collect_immutable_temp_const_items(
    hir: &hir::Module,
    body: &MirBody,
) -> HashMap<MirLocalId, hir::ItemId> {
    let mut items = HashMap::new();
    for block_id in body.block_ids() {
        let block = body.block(block_id);
        for stmt_id in &block.statements {
            let StatementKind::Assign { place, value } = &body.statement(*stmt_id).kind else {
                continue;
            };
            if !place.projections.is_empty() {
                continue;
            }
            if !matches!(body.local(place.base).origin, LocalOrigin::Temp { .. }) {
                continue;
            }
            let item_id = match value {
                Rvalue::Use(Operand::Constant(Constant::Item { item, .. })) => Some(*item),
                Rvalue::Use(Operand::Constant(Constant::Import(path))) => {
                    local_item_for_import_path(hir, path)
                }
                _ => None,
            };
            let Some(item_id) = item_id else {
                continue;
            };
            items.insert(place.base, item_id);
        }
    }
    items
}

fn collect_immutable_temp_places(body: &MirBody) -> HashMap<MirLocalId, Place> {
    let mut places = HashMap::new();
    for block_id in body.block_ids() {
        let block = body.block(block_id);
        for stmt_id in &block.statements {
            let StatementKind::Assign { place, value } = &body.statement(*stmt_id).kind else {
                continue;
            };
            if !place.projections.is_empty() {
                continue;
            }
            if !matches!(body.local(place.base).origin, LocalOrigin::Temp { .. }) {
                continue;
            }
            let Rvalue::Use(Operand::Place(source_place)) = value else {
                continue;
            };
            places.insert(place.base, source_place.clone());
        }
    }
    places
}

fn collect_immutable_binding_values_in_block(
    hir: &hir::Module,
    block_id: hir::BlockId,
    values: &mut HashMap<hir::LocalId, hir::ExprId>,
) {
    let block = hir.block(block_id);
    for stmt_id in &block.statements {
        collect_immutable_binding_values_in_stmt(hir, *stmt_id, values);
    }
    if let Some(tail) = block.tail {
        collect_immutable_binding_values_in_expr(hir, tail, values);
    }
}

fn collect_immutable_binding_values_in_stmt(
    hir: &hir::Module,
    stmt_id: hir::StmtId,
    values: &mut HashMap<hir::LocalId, hir::ExprId>,
) {
    match &hir.stmt(stmt_id).kind {
        hir::StmtKind::Let {
            mutable,
            pattern,
            ty: _,
            value,
        } => {
            if !mutable && let hir::PatternKind::Binding(local) = &hir.pattern(*pattern).kind {
                values.insert(*local, *value);
            }
            collect_immutable_binding_values_in_expr(hir, *value, values);
        }
        hir::StmtKind::Defer(value) => {
            collect_immutable_binding_values_in_expr(hir, *value, values)
        }
        hir::StmtKind::Return(value) => {
            if let Some(value) = value {
                collect_immutable_binding_values_in_expr(hir, *value, values);
            }
        }
        hir::StmtKind::While { condition, body } => {
            collect_immutable_binding_values_in_expr(hir, *condition, values);
            collect_immutable_binding_values_in_block(hir, *body, values);
        }
        hir::StmtKind::Loop { body } => {
            collect_immutable_binding_values_in_block(hir, *body, values);
        }
        hir::StmtKind::For { iterable, body, .. } => {
            collect_immutable_binding_values_in_expr(hir, *iterable, values);
            collect_immutable_binding_values_in_block(hir, *body, values);
        }
        hir::StmtKind::Expr { expr, .. } => {
            collect_immutable_binding_values_in_expr(hir, *expr, values);
        }
        hir::StmtKind::Break | hir::StmtKind::Continue => {}
    }
}

fn collect_immutable_binding_values_in_expr(
    hir: &hir::Module,
    expr_id: hir::ExprId,
    values: &mut HashMap<hir::LocalId, hir::ExprId>,
) {
    let expr = hir.expr(expr_id);
    match &expr.kind {
        hir::ExprKind::Name(_)
        | hir::ExprKind::Integer(_)
        | hir::ExprKind::String { .. }
        | hir::ExprKind::Bool(_)
        | hir::ExprKind::SizeOf { .. }
        | hir::ExprKind::NoneLiteral => {}
        hir::ExprKind::Tuple(items) | hir::ExprKind::Array(items) => {
            for item in items {
                collect_immutable_binding_values_in_expr(hir, *item, values);
            }
        }
        hir::ExprKind::RepeatArray { value, .. } => {
            collect_immutable_binding_values_in_expr(hir, *value, values);
        }
        hir::ExprKind::Block(block) | hir::ExprKind::Unsafe(block) => {
            collect_immutable_binding_values_in_block(hir, *block, values);
        }
        // 并发节点在借用检查前已被 typeck 拒绝；这里仍按调用/块递归，避免遍历不完整。
        hir::ExprKind::Go(call) => collect_immutable_binding_values_in_expr(hir, *call, values),
        hir::ExprKind::Scope(block) => {
            collect_immutable_binding_values_in_block(hir, *block, values)
        }
        hir::ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => {
            collect_immutable_binding_values_in_expr(hir, *condition, values);
            collect_immutable_binding_values_in_block(hir, *then_branch, values);
            if let Some(else_expr) = else_branch {
                collect_immutable_binding_values_in_expr(hir, *else_expr, values);
            }
        }
        hir::ExprKind::Match { value, arms } => {
            collect_immutable_binding_values_in_expr(hir, *value, values);
            for arm in arms {
                if let Some(guard) = arm.guard {
                    collect_immutable_binding_values_in_expr(hir, guard, values);
                }
                collect_immutable_binding_values_in_expr(hir, arm.body, values);
            }
        }
        hir::ExprKind::Closure { .. } => {}
        hir::ExprKind::Call { callee, args } => {
            collect_immutable_binding_values_in_expr(hir, *callee, values);
            for arg in args {
                let value = match arg {
                    hir::CallArg::Positional(value) => *value,
                    hir::CallArg::Named { value, .. } => *value,
                };
                collect_immutable_binding_values_in_expr(hir, value, values);
            }
        }
        hir::ExprKind::Member { object, .. } => {
            collect_immutable_binding_values_in_expr(hir, *object, values);
        }
        hir::ExprKind::Bracket { target, items } => {
            collect_immutable_binding_values_in_expr(hir, *target, values);
            for item in items {
                collect_immutable_binding_values_in_expr(hir, *item, values);
            }
        }
        hir::ExprKind::StructLiteral { fields, .. } => {
            for field in fields {
                collect_immutable_binding_values_in_expr(hir, field.value, values);
            }
        }
        hir::ExprKind::Binary { left, right, .. } => {
            collect_immutable_binding_values_in_expr(hir, *left, values);
            collect_immutable_binding_values_in_expr(hir, *right, values);
        }
        hir::ExprKind::Unary { expr, .. }
        | hir::ExprKind::Question(expr)
        | hir::ExprKind::Cast { expr, .. } => {
            collect_immutable_binding_values_in_expr(hir, *expr, values);
        }
    }
}

fn collect_task_handle_call_plans_in_block(
    hir: &hir::Module,
    resolution: &ResolutionMap,
    typeck: &TypeckResult,
    block_id: hir::BlockId,
    plans: &mut HashMap<ql_span::Span, Vec<bool>>,
) {
    let block = hir.block(block_id);
    for stmt_id in &block.statements {
        collect_task_handle_call_plans_in_stmt(hir, resolution, typeck, *stmt_id, plans);
    }
    if let Some(tail) = block.tail {
        collect_task_handle_call_plans_in_expr(hir, resolution, typeck, tail, plans);
    }
}

fn collect_task_handle_call_plans_in_stmt(
    hir: &hir::Module,
    resolution: &ResolutionMap,
    typeck: &TypeckResult,
    stmt_id: hir::StmtId,
    plans: &mut HashMap<ql_span::Span, Vec<bool>>,
) {
    match &hir.stmt(stmt_id).kind {
        hir::StmtKind::Let { value, .. } | hir::StmtKind::Defer(value) => {
            collect_task_handle_call_plans_in_expr(hir, resolution, typeck, *value, plans);
        }
        hir::StmtKind::Return(value) => {
            if let Some(value) = value {
                collect_task_handle_call_plans_in_expr(hir, resolution, typeck, *value, plans);
            }
        }
        hir::StmtKind::While { condition, body } => {
            collect_task_handle_call_plans_in_expr(hir, resolution, typeck, *condition, plans);
            collect_task_handle_call_plans_in_block(hir, resolution, typeck, *body, plans);
        }
        hir::StmtKind::Loop { body } => {
            collect_task_handle_call_plans_in_block(hir, resolution, typeck, *body, plans);
        }
        hir::StmtKind::For { iterable, body, .. } => {
            collect_task_handle_call_plans_in_expr(hir, resolution, typeck, *iterable, plans);
            collect_task_handle_call_plans_in_block(hir, resolution, typeck, *body, plans);
        }
        hir::StmtKind::Expr { expr, .. } => {
            collect_task_handle_call_plans_in_expr(hir, resolution, typeck, *expr, plans);
        }
        hir::StmtKind::Break | hir::StmtKind::Continue => {}
    }
}

fn collect_task_handle_call_plans_in_expr(
    hir: &hir::Module,
    resolution: &ResolutionMap,
    typeck: &TypeckResult,
    expr_id: hir::ExprId,
    plans: &mut HashMap<ql_span::Span, Vec<bool>>,
) {
    let expr = hir.expr(expr_id);
    match &expr.kind {
        hir::ExprKind::Name(_)
        | hir::ExprKind::Integer(_)
        | hir::ExprKind::String { .. }
        | hir::ExprKind::Bool(_)
        | hir::ExprKind::SizeOf { .. }
        | hir::ExprKind::NoneLiteral => {}
        hir::ExprKind::Tuple(items) | hir::ExprKind::Array(items) => {
            for item in items {
                collect_task_handle_call_plans_in_expr(hir, resolution, typeck, *item, plans);
            }
        }
        hir::ExprKind::RepeatArray { value, .. } => {
            collect_task_handle_call_plans_in_expr(hir, resolution, typeck, *value, plans);
        }
        hir::ExprKind::Block(block) | hir::ExprKind::Unsafe(block) => {
            collect_task_handle_call_plans_in_block(hir, resolution, typeck, *block, plans);
        }
        // 并发节点在借用检查前已被 typeck 拒绝；这里仍按调用/块递归，避免遍历不完整。
        hir::ExprKind::Go(call) => {
            collect_task_handle_call_plans_in_expr(hir, resolution, typeck, *call, plans)
        }
        hir::ExprKind::Scope(block) => {
            collect_task_handle_call_plans_in_block(hir, resolution, typeck, *block, plans)
        }
        hir::ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => {
            collect_task_handle_call_plans_in_expr(hir, resolution, typeck, *condition, plans);
            collect_task_handle_call_plans_in_block(hir, resolution, typeck, *then_branch, plans);
            if let Some(else_expr) = else_branch {
                collect_task_handle_call_plans_in_expr(hir, resolution, typeck, *else_expr, plans);
            }
        }
        hir::ExprKind::Match { value, arms } => {
            collect_task_handle_call_plans_in_expr(hir, resolution, typeck, *value, plans);
            for arm in arms {
                if let Some(guard) = arm.guard {
                    collect_task_handle_call_plans_in_expr(hir, resolution, typeck, guard, plans);
                }
                collect_task_handle_call_plans_in_expr(hir, resolution, typeck, arm.body, plans);
            }
        }
        hir::ExprKind::Closure { .. } => {}
        hir::ExprKind::Call { callee, args } => {
            plans.insert(
                expr.span,
                task_handle_call_plan_for_expr(hir, resolution, typeck, *callee, args),
            );
            collect_task_handle_call_plans_in_expr(hir, resolution, typeck, *callee, plans);
            for arg in args {
                let value = match arg {
                    hir::CallArg::Positional(value) => *value,
                    hir::CallArg::Named { value, .. } => *value,
                };
                collect_task_handle_call_plans_in_expr(hir, resolution, typeck, value, plans);
            }
        }
        hir::ExprKind::Member { object, .. } => {
            collect_task_handle_call_plans_in_expr(hir, resolution, typeck, *object, plans);
        }
        hir::ExprKind::Bracket { target, items } => {
            collect_task_handle_call_plans_in_expr(hir, resolution, typeck, *target, plans);
            for item in items {
                collect_task_handle_call_plans_in_expr(hir, resolution, typeck, *item, plans);
            }
        }
        hir::ExprKind::StructLiteral { fields, .. } => {
            for field in fields {
                collect_task_handle_call_plans_in_expr(hir, resolution, typeck, field.value, plans);
            }
        }
        hir::ExprKind::Binary { left, right, .. } => {
            collect_task_handle_call_plans_in_expr(hir, resolution, typeck, *left, plans);
            collect_task_handle_call_plans_in_expr(hir, resolution, typeck, *right, plans);
        }
        hir::ExprKind::Unary { expr, .. }
        | hir::ExprKind::Question(expr)
        | hir::ExprKind::Cast { expr, .. } => {
            collect_task_handle_call_plans_in_expr(hir, resolution, typeck, *expr, plans);
        }
    }
}

fn task_handle_call_plan_for_expr(
    hir: &hir::Module,
    resolution: &ResolutionMap,
    typeck: &TypeckResult,
    callee: hir::ExprId,
    args: &[hir::CallArg],
) -> Vec<bool> {
    let Some(signature) = call_signature_params(hir, resolution, typeck, callee) else {
        return vec![false; args.len()];
    };

    let named = args
        .iter()
        .any(|arg| matches!(arg, hir::CallArg::Named { .. }));
    if !named {
        return args
            .iter()
            .enumerate()
            .map(|(index, _)| {
                signature
                    .get(index)
                    .is_some_and(|param| param.consumes_task_handle)
            })
            .collect();
    }

    args.iter()
        .map(|arg| match arg {
            hir::CallArg::Positional(_) => false,
            hir::CallArg::Named { name, .. } => signature
                .iter()
                .find(|param| param.name.as_deref() == Some(name.as_str()))
                .is_some_and(|param| param.consumes_task_handle),
        })
        .collect()
}

fn call_signature_params(
    hir: &hir::Module,
    resolution: &ResolutionMap,
    typeck: &TypeckResult,
    callee: hir::ExprId,
) -> Option<Vec<CallSignatureParam>> {
    if matches!(hir.expr(callee).kind, hir::ExprKind::Name(_))
        && let Some(value_resolution) = resolution.expr_resolution(callee)
    {
        match value_resolution {
            ValueResolution::Function(function_ref) => {
                return Some(signature_params_from_function(
                    hir,
                    resolution,
                    hir.function(*function_ref),
                ));
            }
            ValueResolution::Item(_) | ValueResolution::Import(_) => {
                if let Some(item_id) = item_id_for_value_resolution(hir, value_resolution)
                    && let Some(params) = value_item_signature_params(hir, resolution, item_id)
                {
                    return Some(params);
                }
            }
            ValueResolution::Local(_)
            | ValueResolution::Param(_)
            | ValueResolution::ArrayLengthGeneric(_)
            | ValueResolution::SelfValue => {}
        }
    }

    if let Some(MemberTarget::Method(target)) = typeck.member_target(callee) {
        return Some(signature_params_from_function(
            hir,
            resolution,
            method_function(hir, target)?,
        ));
    }

    match typeck.expr_ty(callee)? {
        Ty::Callable { params, .. } => Some(
            params
                .iter()
                .map(|ty| CallSignatureParam {
                    name: None,
                    consumes_task_handle: matches!(ty, Ty::TaskHandle(_)),
                })
                .collect(),
        ),
        _ => None,
    }
}

fn signature_params_from_function(
    hir: &hir::Module,
    resolution: &ResolutionMap,
    function: &Function,
) -> Vec<CallSignatureParam> {
    function
        .params
        .iter()
        .filter_map(|param| match param {
            Param::Regular(param) => Some(CallSignatureParam {
                name: Some(param.name.clone()),
                consumes_task_handle: matches!(
                    lower_type(hir, resolution, param.ty),
                    Ty::TaskHandle(_)
                ),
            }),
            Param::Receiver(_) => None,
        })
        .collect()
}

fn value_item_signature_params(
    hir: &hir::Module,
    resolution: &ResolutionMap,
    item_id: hir::ItemId,
) -> Option<Vec<CallSignatureParam>> {
    match &hir.item(item_id).kind {
        ItemKind::Function(function) => {
            Some(signature_params_from_function(hir, resolution, function))
        }
        _ => None,
    }
}

fn method_function(hir: &hir::Module, target: MethodTarget) -> Option<&Function> {
    let methods = match &hir.item(target.item_id).kind {
        ItemKind::Trait(trait_decl) => &trait_decl.methods,
        ItemKind::Impl(impl_block) => &impl_block.methods,
        ItemKind::Extend(extend_block) => &extend_block.methods,
        _ => return None,
    };
    methods.get(target.method_index)
}

fn item_id_for_value_resolution(
    hir: &hir::Module,
    resolution: &ValueResolution,
) -> Option<hir::ItemId> {
    match resolution {
        ValueResolution::Item(item_id) => Some(*item_id),
        ValueResolution::Import(import_binding) => {
            local_item_for_import_binding(hir, import_binding)
        }
        _ => None,
    }
}

fn local_item_for_import_path(hir: &hir::Module, path: &ql_ast::Path) -> Option<hir::ItemId> {
    let [name] = path.segments.as_slice() else {
        return None;
    };

    hir.items
        .iter()
        .copied()
        .find(|item_id| match &hir.item(*item_id).kind {
            ItemKind::Function(function) => function.name == *name,
            ItemKind::Const(global) | ItemKind::Static(global) => global.name == *name,
            ItemKind::Struct(struct_decl) => struct_decl.name == *name,
            ItemKind::Enum(enum_decl) => enum_decl.name == *name,
            ItemKind::Trait(trait_decl) => trait_decl.name == *name,
            ItemKind::TypeAlias(alias) => alias.name == *name,
            ItemKind::Impl(_) | ItemKind::Extend(_) | ItemKind::ExternBlock(_) => false,
        })
}

fn local_item_for_import_binding(
    hir: &hir::Module,
    import_binding: &ql_resolve::ImportBinding,
) -> Option<hir::ItemId> {
    let [name] = import_binding.path.segments.as_slice() else {
        return None;
    };

    hir.items
        .iter()
        .copied()
        .find(|item_id| match &hir.item(*item_id).kind {
            ItemKind::Function(function) => function.name == *name,
            ItemKind::Const(global) | ItemKind::Static(global) => global.name == *name,
            ItemKind::Struct(struct_decl) => struct_decl.name == *name,
            ItemKind::Enum(enum_decl) => enum_decl.name == *name,
            ItemKind::Trait(trait_decl) => trait_decl.name == *name,
            ItemKind::TypeAlias(alias) => alias.name == *name,
            ItemKind::Impl(_) | ItemKind::Extend(_) | ItemKind::ExternBlock(_) => false,
        })
}

fn render_closure_escape_sort_key(kind: &ClosureEscapeKind) -> String {
    match kind {
        ClosureEscapeKind::Return => "return".to_owned(),
        ClosureEscapeKind::CallArgument => "call-arg".to_owned(),
        ClosureEscapeKind::CallCallee => "call-callee".to_owned(),
        ClosureEscapeKind::StructField => "struct-field".to_owned(),
        ClosureEscapeKind::TupleElement => "tuple-element".to_owned(),
        ClosureEscapeKind::ArrayElement => "array-element".to_owned(),
        ClosureEscapeKind::StaticItem => "static-item".to_owned(),
        ClosureEscapeKind::TaskSpawn => "task-spawn".to_owned(),
        ClosureEscapeKind::CapturedByClosure { outer } => {
            format!("captured-by-cl{}", outer.index())
        }
    }
}

fn successors(terminator: &TerminatorKind) -> Vec<BasicBlockId> {
    match terminator {
        TerminatorKind::Goto { target } => vec![*target],
        TerminatorKind::Branch {
            then_target,
            else_target,
            ..
        } => vec![*then_target, *else_target],
        TerminatorKind::Match {
            arms, else_target, ..
        } => arms
            .iter()
            .map(|arm| arm.target)
            .chain(std::iter::once(*else_target))
            .collect(),
        TerminatorKind::ForLoop {
            body_target,
            exit_target,
            ..
        } => vec![*body_target, *exit_target],
        TerminatorKind::Question {
            success_target,
            error_target,
            ..
        } => vec![*success_target, *error_target],
        TerminatorKind::Return | TerminatorKind::Terminate => Vec::new(),
    }
}

fn function_for_owner(hir: &hir::Module, owner: BodyOwner) -> Option<&Function> {
    match owner {
        BodyOwner::Item(item) => match &hir.item(item).kind {
            ItemKind::Function(function) => Some(function),
            _ => None,
        },
        BodyOwner::TraitMethod { item, index } => match &hir.item(item).kind {
            ItemKind::Trait(trait_item) => trait_item.methods.get(index),
            _ => None,
        },
        BodyOwner::ImplMethod { item, index } => match &hir.item(item).kind {
            ItemKind::Impl(impl_item) => impl_item.methods.get(index),
            _ => None,
        },
        BodyOwner::ExtendMethod { item, index } => match &hir.item(item).kind {
            ItemKind::Extend(extend_item) => extend_item.methods.get(index),
            _ => None,
        },
    }
}

fn receiver_target_ty(
    hir: &hir::Module,
    resolution: &ResolutionMap,
    owner: BodyOwner,
) -> Option<Ty> {
    match owner {
        BodyOwner::ImplMethod { item, .. } => match &hir.item(item).kind {
            ItemKind::Impl(impl_item) => Some(lower_type(hir, resolution, impl_item.target)),
            _ => None,
        },
        BodyOwner::ExtendMethod { item, .. } => match &hir.item(item).kind {
            ItemKind::Extend(extend_item) => Some(lower_type(hir, resolution, extend_item.target)),
            _ => None,
        },
        BodyOwner::Item(_) | BodyOwner::TraitMethod { .. } => None,
    }
}

/// Finds the `for` loops whose iterable local is consumed by the loop: MIR lowers
/// such a loop with a `DropRemaining` cleanup on the loop scope and the cleanup
/// points back at the loop header, which is the link used here to recover the
/// loop's iterable, body blocks and entry edge.
fn collect_consuming_for_loops(body: &MirBody) -> Vec<ConsumingForLoop> {
    let mut consumed: HashMap<BasicBlockId, (MirLocalId, ql_span::Span)> = HashMap::new();
    for cleanup in body.cleanups() {
        if let CleanupKind::DropRemaining {
            place, index_block, ..
        } = &cleanup.kind
        {
            consumed.insert(*index_block, (place.base, cleanup.span));
        }
    }

    let mut loops = Vec::new();
    for block_id in body.block_ids() {
        let Some((iterable_base, span)) = consumed.get(&block_id).copied() else {
            continue;
        };
        let block = body.block(block_id);
        let TerminatorKind::ForLoop {
            body_target,
            exit_target,
            preheader,
            ..
        } = &block.terminator.kind
        else {
            continue;
        };

        let mut body_blocks = HashSet::new();
        let mut worklist = VecDeque::from([*body_target]);
        while let Some(id) = worklist.pop_front() {
            if id == *exit_target || !body_blocks.insert(id) {
                continue;
            }
            match &body.block(id).terminator.kind {
                TerminatorKind::Return | TerminatorKind::Terminate => {}
                TerminatorKind::ForLoop {
                    body_target,
                    exit_target,
                    ..
                } => {
                    worklist.push_back(*body_target);
                    worklist.push_back(*exit_target);
                }
                terminator => {
                    worklist.extend(successors(terminator));
                }
            }
        }

        loops.push(ConsumingForLoop {
            preheader: *preheader,
            iterable_base,
            body_blocks,
            span,
        });
    }

    loops
}
