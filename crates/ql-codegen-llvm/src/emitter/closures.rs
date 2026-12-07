//! 捕获闭包与函数体准备阶段的 lowering 实现（自 `emitter` 的 `ModuleEmitter` 拆出）。
//!
//! 纯搬运：闭包发现/校验/传播（`prepare_closure`、`collect_*capturing_closure*`）、
//! 函数体准备入口 `prepare_function`/`prepare_body` 及 `prepare_body` 驱动的
//! 期望临时变量类型传播。边界按当前代码结构判定，公共 API 与行为不变。

use crate::legacy_hooks::RuntimeHook;
use ql_diagnostics::{Diagnostic, Label};
use ql_hir::{self as hir};
use ql_hir::{FunctionRef, ItemId, ItemKind, PatternKind};
use ql_mir::{self as mir};
use ql_mir::{BodyOwner, Constant, LocalOrigin, Operand, Rvalue, StatementKind, TerminatorKind};
use ql_resolve::{BuiltinType, ValueResolution};
use ql_span::Span;
use ql_typeck::Ty;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use crate::abi::{const_or_static_item_type, is_supported_capture_ty, seed_inferred_local_type};
use crate::analysis::{
    SupportedBoolGuardAnalysis,
    cleanup_expr_mentions_binding_local_outside_direct_local_capturing_closure_call,
    collect_immutable_place_aliases, const_or_static_callable_closure_target,
    control_flow_capturing_closure_block_assignment,
    direct_local_capturing_closure_assignment_source, enum_variant_index_for_pattern,
    local_item_for_import_binding, local_item_for_import_path, mir_local_for_hir_local,
    ordinary_control_flow_capturing_closure_block_reassigns_local,
    ordinary_control_flow_capturing_closure_predecessors, pattern_kind, supported_bool_guard,
    supported_bool_match_pattern, supported_integer_match_pattern, supported_string_match_pattern,
};
use crate::layout::{
    AsyncTaskHandleInfo, FunctionBodyStyle, FunctionSignature, ParamSignature, PreparedFunction,
    TypeInferenceContext, closure_llvm_name,
};
use crate::naming::{
    dedupe_diagnostics, function_body_owner, is_void_ty, transparent_backend_value_ty, unsupported,
};
use crate::shapes::{
    SupportedBoolGuard, SupportedBoolMatchArm, SupportedBoolMatchPattern,
    SupportedDestructureMatchArm, SupportedEnumMatchArm, SupportedForLoopIterableKind,
    SupportedForLoopIterableRoot, SupportedForLoopLowering, SupportedGuardOnlyMatchArm,
    SupportedGuardedIntegerMatchArm, SupportedGuardedStringMatchArm, SupportedIntegerMatchArm,
    SupportedIntegerMatchPattern, SupportedMatchLowering, SupportedOrdinaryCapturingClosureCall,
    SupportedOrdinaryGuardedStringCapturingClosureCallArm,
    SupportedOrdinaryIntegerCapturingClosureCallArm,
    SupportedOrdinaryStringCapturingClosureCallArm, SupportedStringMatchArm,
    SupportedStringMatchPattern, known_array_len,
};

use super::ModuleEmitter;

impl<'a> ModuleEmitter<'a> {
    pub(super) fn prepare_function(
        &self,
        signature: FunctionSignature,
    ) -> Result<PreparedFunction, Vec<Diagnostic>> {
        let function_ref = signature.function_ref;
        debug_assert_eq!(signature.body_style, FunctionBodyStyle::Definition);
        let body = self
            .input
            .mir
            .body_for_owner(function_body_owner(function_ref))
            .ok_or_else(|| {
                vec![
                    Diagnostic::error(format!(
                        "function `{}` has no MIR body to lower",
                        signature.name
                    ))
                    .with_label(Label::new(signature.span)),
                ]
            })?;

        self.prepare_body(signature, body)
    }

    fn prepare_closure(
        &self,
        root_function_ref: FunctionRef,
        parent_llvm_name: &str,
        parent: &PreparedFunction,
        closure_id: mir::ClosureId,
        closure: &mir::ClosureDecl,
    ) -> Result<PreparedFunction, Vec<Diagnostic>> {
        let body = closure
            .lowered_body
            .as_deref()
            .ok_or_else(|| vec![self.cannot_lower_capturing_closure_diagnostic(closure.span)])?;
        let closure_ty = self
            .input
            .typeck
            .expr_ty(closure.expr)
            .cloned()
            .ok_or_else(|| {
                vec![unsupported(
                    closure.span,
                    "LLVM IR backend foundation could not resolve the callable type for this closure value",
                )]
            })?;
        let Ty::Callable { params, ret } = closure_ty else {
            return Err(vec![unsupported(
                closure.span,
                "LLVM IR backend foundation expected closures to lower as callable values",
            )]);
        };
        if params.len() != closure.param_locals.len() {
            return Err(vec![unsupported(
                closure.span,
                "LLVM IR backend foundation encountered a closure whose lowered parameter list no longer matches the inferred callable arity",
            )]);
        }

        let return_ty = ret.as_ref().clone();
        let return_llvm_ty =
            match self.lower_llvm_type(&return_ty, closure.span, "closure return type") {
                Ok(llvm_ty) => llvm_ty,
                Err(error) => return Err(vec![error]),
            };
        let mut param_signatures =
            Vec::with_capacity(closure.capture_bindings.len() + params.len());
        for (capture_local, capture_binding) in
            closure.captures.iter().zip(closure.capture_bindings.iter())
        {
            let Some(ty) = parent.local_types.get(&capture_local.local) else {
                return Err(vec![unsupported(
                    closure.span,
                    "LLVM IR backend foundation could not resolve a captured local type for this closure value",
                )]);
            };
            let (name, span) = match capture_binding {
                mir::CaptureBinding::Local(hir_local) => {
                    let local = self.input.hir.local(*hir_local);
                    (local.name.clone(), local.span)
                }
                mir::CaptureBinding::Param { name, span, .. } => (name.clone(), *span),
            };
            let llvm_ty = match self.lower_llvm_type(ty, span, "closure capture type") {
                Ok(llvm_ty) => llvm_ty,
                Err(error) => return Err(vec![error]),
            };
            param_signatures.push(ParamSignature {
                name: format!("capture_{name}"),
                ty: ty.clone(),
                llvm_ty,
                by_reference: false,
            });
        }
        for (local_id, ty) in closure.param_locals.iter().zip(params.iter()) {
            let local = self.input.hir.local(*local_id);
            let llvm_ty = match self.lower_llvm_type(ty, local.span, "closure parameter type") {
                Ok(llvm_ty) => llvm_ty,
                Err(error) => return Err(vec![error]),
            };
            param_signatures.push(ParamSignature {
                name: local.name.clone(),
                ty: ty.clone(),
                llvm_ty,
                by_reference: false,
            });
        }

        let mut prepared = self.prepare_body(
            FunctionSignature {
                function_ref: root_function_ref,
                impl_args: Vec::new(),
                receiver_ty: None,
                substitutions: BTreeMap::new(),
                lengths: BTreeMap::new(),
                length_args: Vec::new(),
                name: format!("{}::closure{}", parent_llvm_name, closure_id.index()),
                llvm_name: closure_llvm_name(parent_llvm_name, closure_id),
                span: closure.span,
                body_return_ty: return_ty.clone(),
                body_return_llvm_ty: return_llvm_ty.clone(),
                return_ty,
                return_llvm_ty,
                params: param_signatures,
                body_style: FunctionBodyStyle::Definition,
                is_foreign_declaration: false,
                is_async: false,
                async_body_llvm_name: None,
                async_frame_layout: None,
                async_result_layout: None,
            },
            body,
        )?;
        prepared.param_binding_locals = closure
            .capture_bindings
            .iter()
            .enumerate()
            .map(|(signature_position, binding)| match binding {
                mir::CaptureBinding::Local(hir_local) => {
                    mir_local_for_hir_local(&prepared.body, *hir_local)
                }
                mir::CaptureBinding::Param { .. } => prepared.body.local_ids().find(|local_id| {
                    matches!(
                        prepared.body.local(*local_id).origin,
                        LocalOrigin::CapturedParam { position, .. }
                            if position == signature_position
                    )
                }),
            })
            .chain(
                closure
                    .param_locals
                    .iter()
                    .map(|local_id| mir_local_for_hir_local(&prepared.body, *local_id)),
            )
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| {
                vec![unsupported(
                    closure.span,
                    "LLVM IR backend foundation could not bind a captured value to a closure body local",
                )]
            })?;
        Ok(prepared)
    }

    pub(super) fn prepare_const_closure(
        &self,
        item_id: ItemId,
        closure_expr: hir::ExprId,
    ) -> Result<PreparedFunction, Vec<Diagnostic>> {
        let (ItemKind::Const(global) | ItemKind::Static(global)) =
            &self.input.hir.item(item_id).kind
        else {
            return Err(vec![unsupported(
                self.input.hir.item(item_id).span,
                "LLVM IR backend foundation expected closure-backed callable const/static items",
            )]);
        };
        let hir::ExprKind::Closure { params, body, .. } = &self.input.hir.expr(closure_expr).kind
        else {
            return Err(vec![unsupported(
                global.span,
                "LLVM IR backend foundation expected closure-backed callable const/static items",
            )]);
        };
        let closure_ty = self
            .input
            .typeck
            .expr_ty(closure_expr)
            .cloned()
            .ok_or_else(|| {
                vec![unsupported(
                    global.span,
                    "LLVM IR backend foundation could not resolve the callable type for this const/static closure value",
                )]
            })?;
        let Ty::Callable {
            params: param_tys,
            ret,
        } = closure_ty
        else {
            return Err(vec![unsupported(
                global.span,
                "LLVM IR backend foundation expected callable const/static closure values to lower as callable values",
            )]);
        };
        if param_tys.len() != params.len() {
            return Err(vec![unsupported(
                global.span,
                "LLVM IR backend foundation encountered a const/static closure whose lowered parameter list no longer matches the inferred callable arity",
            )]);
        }

        let return_ty = ret.as_ref().clone();
        let return_llvm_ty =
            match self.lower_llvm_type(&return_ty, global.span, "closure return type") {
                Ok(llvm_ty) => llvm_ty,
                Err(error) => return Err(vec![error]),
            };
        let mut param_signatures = Vec::with_capacity(params.len());
        for (&local_id, ty) in params.iter().zip(param_tys.iter()) {
            let local = self.input.hir.local(local_id);
            let llvm_ty = match self.lower_llvm_type(ty, local.span, "closure parameter type") {
                Ok(llvm_ty) => llvm_ty,
                Err(error) => return Err(vec![error]),
            };
            param_signatures.push(ParamSignature {
                name: local.name.clone(),
                ty: ty.clone(),
                llvm_ty,
                by_reference: false,
            });
        }

        let llvm_name = format!("{}__closure0", self.symbol_name(item_id, &global.name));
        let body = ql_mir::lower_standalone_non_capturing_closure_body(
            self.input.hir,
            self.input.resolution,
            self.input.typeck,
            ql_mir::NonCapturingClosureBody {
                owner: BodyOwner::Item(item_id),
                name: format!("{}::closure0", global.name),
                span: self.input.hir.expr(closure_expr).span,
                params: params.clone(),
                body_expr: *body,
            },
        );
        let mut prepared = self.prepare_body(
            FunctionSignature {
                function_ref: FunctionRef::Item(item_id),
                impl_args: Vec::new(),
                receiver_ty: None,
                substitutions: BTreeMap::new(),
                lengths: BTreeMap::new(),
                length_args: Vec::new(),
                name: format!("{}::closure0", global.name),
                llvm_name,
                span: self.input.hir.expr(closure_expr).span,
                body_return_ty: return_ty.clone(),
                body_return_llvm_ty: return_llvm_ty.clone(),
                return_ty,
                return_llvm_ty,
                params: param_signatures,
                body_style: FunctionBodyStyle::Definition,
                is_foreign_declaration: false,
                is_async: false,
                async_body_llvm_name: None,
                async_frame_layout: None,
                async_result_layout: None,
            },
            &body,
        )?;
        prepared.param_binding_locals = params
            .iter()
            .filter_map(|local_id| mir_local_for_hir_local(&prepared.body, *local_id))
            .collect();
        Ok(prepared)
    }

    pub(super) fn collect_prepared_closures(
        &self,
        root_function_ref: FunctionRef,
        parent_llvm_name: &str,
        parent: &PreparedFunction,
        prepared: &mut Vec<PreparedFunction>,
        diagnostics: &mut Vec<Diagnostic>,
    ) {
        for closure_id in parent.body.closure_ids() {
            let closure = parent.body.closure(closure_id);
            let Some(_) = closure.lowered_body.as_ref() else {
                continue;
            };
            match self.prepare_closure(
                root_function_ref,
                parent_llvm_name,
                parent,
                closure_id,
                closure,
            ) {
                Ok(prepared_closure) => {
                    self.collect_prepared_closures(
                        root_function_ref,
                        &prepared_closure.signature.llvm_name,
                        &prepared_closure,
                        prepared,
                        diagnostics,
                    );
                    prepared.push(prepared_closure);
                }
                Err(mut errors) => diagnostics.append(&mut errors),
            }
        }
    }

    /// Diagnostic for a capturing closure whose body the MIR could not lower.
    ///
    /// This is not an escape report: the value may be called directly, but the
    /// backend has no way to represent the capture yet.
    pub(super) fn cannot_lower_capturing_closure_diagnostic(&self, span: Span) -> Diagnostic {
        unsupported(
            span,
            "cannot lower this capturing closure yet: the LLVM IR backend supports immutable captures of same-function bindings, function parameters, `String`s, and task handles; `move` closures and closures that capture mutable or pattern-bound locals are not supported yet",
        )
        .with_note("capture immutable bindings or pass the captured values as explicit parameters instead")
    }

    pub(super) fn capturing_closure_diagnostic(&self, span: Span) -> Diagnostic {
        unsupported(
            span,
            "capturing closures can only be called directly inside the function that defines them: storing one in a variable, array, tuple, or struct field, returning it, passing it to another function, reassigning it, or using it as a `go` task is not supported yet",
        )
        .with_note(
            "for now, call the closure directly at its definition or pass the captured values as explicit parameters instead",
        )
    }

    fn collect_supported_direct_local_capturing_closures(
        &self,
        body: &mir::MirBody,
        local_types: &HashMap<mir::LocalId, Ty>,
        supported_matches: &HashMap<mir::BasicBlockId, SupportedMatchLowering>,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> (
        HashMap<mir::LocalId, mir::ClosureId>,
        HashMap<(mir::BasicBlockId, mir::LocalId), SupportedOrdinaryCapturingClosureCall>,
    ) {
        let mut staged = HashMap::new();
        let mut supported = HashMap::new();
        let mut closure_spans = HashMap::new();
        let mut conflicting_temps = HashSet::new();

        for statement in body.statements() {
            let StatementKind::Assign { place, value } = &statement.kind else {
                continue;
            };
            if !place.projections.is_empty() {
                continue;
            }
            let Rvalue::Closure { closure } = value else {
                continue;
            };
            let closure_decl = body.closure(*closure);
            if closure_decl.capture_bindings.is_empty() {
                continue;
            }

            let closure_supported = closure_decl.captures.iter().all(|capture| {
                local_types
                    .get(&capture.local)
                    .is_some_and(is_supported_capture_ty)
            });
            if !closure_supported {
                diagnostics.push(self.capturing_closure_diagnostic(closure_decl.span));
                continue;
            }

            if staged.insert(place.base, *closure).is_some() {
                diagnostics.push(self.capturing_closure_diagnostic(closure_decl.span));
                continue;
            }
            closure_spans.insert(place.base, closure_decl.span);
            // The closure literal itself is a proven direct-call value at its
            // defining site: an immediate `((x) => x + n)(41)` call is lowered
            // as a direct call with the capture as the leading argument, and any
            // other use of the value is rejected below as an escape.
            supported.insert(place.base, *closure);
        }

        for statement in body.statements() {
            match &statement.kind {
                // `go` 的调度语句不携带捕获闭包值，无需在这里登记。
                StatementKind::TaskSpawnScope { .. }
                | StatementKind::TaskJoin { .. }
                | StatementKind::TaskCancel { .. }
                | StatementKind::TaskTryJoin { .. }
                | StatementKind::TaskDetach { .. }
                | StatementKind::TaskCheckCancelled { .. }
                | StatementKind::ScopeEnter { .. }
                | StatementKind::ScopeExit { .. } => {}
                StatementKind::Assign { place, value } => {
                    let forwarded_closure = if place.projections.is_empty() {
                        direct_local_capturing_closure_assignment_source(
                            value,
                            &staged,
                            &supported,
                            &closure_spans,
                        )
                    } else {
                        None
                    };
                    let temp_forwarded_closure =
                        if matches!(body.local(place.base).origin, LocalOrigin::Temp { .. }) {
                            forwarded_closure
                        } else {
                            None
                        };
                    let same_supported_forwarded_closure = matches!(
                        forwarded_closure,
                        Some((closure_id, _))
                            if supported
                                .get(&place.base)
                                .is_some_and(|current| *current == closure_id)
                    );
                    let supported_forwarded_closure = if temp_forwarded_closure.is_none() {
                        forwarded_closure.filter(|_| supported.contains_key(&place.base))
                    } else {
                        None
                    };
                    if supported.contains_key(&place.base)
                        && !matches!(value, Rvalue::Closure { .. })
                        && !same_supported_forwarded_closure
                        && temp_forwarded_closure.is_none()
                        && supported_forwarded_closure.is_none()
                    {
                        diagnostics.push(
                            self.capturing_closure_diagnostic(
                                *closure_spans
                                    .get(&place.base)
                                    .expect("capturing closure local should preserve its span"),
                            ),
                        );
                    }
                    if same_supported_forwarded_closure {
                        continue;
                    }
                    if let Some((closure_id, closure_span)) = temp_forwarded_closure {
                        match supported.get(&place.base).copied() {
                            Some(current) if current != closure_id => {
                                supported.remove(&place.base);
                                conflicting_temps.insert(place.base);
                                closure_spans.entry(place.base).or_insert(closure_span);
                            }
                            Some(_) => {}
                            None if !conflicting_temps.contains(&place.base) => {
                                supported.insert(place.base, closure_id);
                                closure_spans.insert(place.base, closure_span);
                            }
                            None => {}
                        }
                        continue;
                    }
                    if let Some((closure_id, closure_span)) = supported_forwarded_closure {
                        supported.insert(place.base, closure_id);
                        closure_spans.insert(place.base, closure_span);
                        continue;
                    }
                    self.validate_direct_local_capturing_closure_rvalue(
                        value,
                        &supported,
                        &closure_spans,
                        diagnostics,
                    );
                }
                StatementKind::BindPattern {
                    pattern, source, ..
                } => {
                    if let Operand::Place(place) = source
                        && place.projections.is_empty()
                    {
                        if let Some(closure_id) = staged
                            .get(&place.base)
                            .copied()
                            .or_else(|| supported.get(&place.base).copied())
                        {
                            let closure_span = *closure_spans.get(&place.base).expect(
                                "capturing closure source local should preserve its source span",
                            );
                            let Some(binding_local) =
                                self.binding_local_for_pattern(body, *pattern)
                            else {
                                diagnostics.push(self.capturing_closure_diagnostic(closure_span));
                                continue;
                            };
                            if supported.insert(binding_local, closure_id).is_some() {
                                diagnostics.push(self.capturing_closure_diagnostic(closure_span));
                            } else {
                                closure_spans.insert(binding_local, closure_span);
                            }
                            continue;
                        }
                    }
                    self.validate_direct_local_capturing_closure_operand(
                        source,
                        false,
                        &supported,
                        &closure_spans,
                        diagnostics,
                    );
                }
                StatementKind::Eval { value } => {
                    self.validate_direct_local_capturing_closure_rvalue(
                        value,
                        &supported,
                        &closure_spans,
                        diagnostics,
                    );
                }
                StatementKind::RegisterCleanup { cleanup }
                | StatementKind::RunCleanup { cleanup } => {
                    match &body.cleanup(*cleanup).kind {
                        mir::CleanupKind::Defer { expr } => {
                            if self.cleanup_expr_mentions_supported_capturing_closure_local(
                                *expr, body, &supported,
                            ) {
                                diagnostics.push(
                                    self.capturing_closure_diagnostic(body.cleanup(*cleanup).span),
                                );
                            }
                        }
                        // A destructor call names no expression, so it cannot mention a
                        // capturing closure local the way a `defer` body can.
                        mir::CleanupKind::Drop { .. } => {}
                        mir::CleanupKind::DropPlace { .. } => {}
                        mir::CleanupKind::DropPart { .. } => {}
                        // Remaining-element drops call the element type's destructor,
                        // never an expression of this body.
                        mir::CleanupKind::DropRemaining { .. } => {}
                    }
                }
                StatementKind::StorageLive { .. } | StatementKind::StorageDead { .. } => {}
            }
        }

        for block in body.blocks() {
            match &block.terminator.kind {
                TerminatorKind::Branch { condition, .. } => {
                    self.validate_direct_local_capturing_closure_operand(
                        condition,
                        false,
                        &supported,
                        &closure_spans,
                        diagnostics,
                    );
                }
                TerminatorKind::Match { scrutinee, .. } => {
                    self.validate_direct_local_capturing_closure_operand(
                        scrutinee,
                        false,
                        &supported,
                        &closure_spans,
                        diagnostics,
                    );
                }
                TerminatorKind::ForLoop { iterable, .. } => {
                    self.validate_direct_local_capturing_closure_operand(
                        iterable,
                        false,
                        &supported,
                        &closure_spans,
                        diagnostics,
                    );
                }
                TerminatorKind::Question { value, .. } => {
                    self.validate_direct_local_capturing_closure_operand(
                        value,
                        false,
                        &supported,
                        &closure_spans,
                        diagnostics,
                    );
                }
                TerminatorKind::Goto { .. }
                | TerminatorKind::Return
                | TerminatorKind::Terminate => {}
            }
        }

        let ordinary_control_flow_capturing_closure_calls = self
            .collect_supported_ordinary_control_flow_capturing_closure_calls(
                body,
                supported_matches,
                &staged,
                &supported,
                &mut closure_spans,
                &mut conflicting_temps,
            );
        let mut ordinary_control_flow_capturing_closure_calls =
            ordinary_control_flow_capturing_closure_calls;
        self.propagate_supported_ordinary_control_flow_capturing_closure_calls(
            body,
            &mut ordinary_control_flow_capturing_closure_calls,
            &mut conflicting_temps,
            &mut closure_spans,
        );
        self.validate_ordinary_control_flow_capturing_closure_candidates(
            body,
            &ordinary_control_flow_capturing_closure_calls,
            &conflicting_temps,
            &closure_spans,
            diagnostics,
        );

        (supported, ordinary_control_flow_capturing_closure_calls)
    }

    fn validate_direct_local_capturing_closure_rvalue(
        &self,
        value: &Rvalue,
        supported: &HashMap<mir::LocalId, mir::ClosureId>,
        closure_spans: &HashMap<mir::LocalId, Span>,
        diagnostics: &mut Vec<Diagnostic>,
    ) {
        match value {
            // `go` 实参里的捕获闭包由普通调用路径负责；句柄式 spawn 的
            // 结果类型是 `Task[T]`，不可能是闭包，因此这里不需要额外校验。
            Rvalue::TaskSpawn { .. } => {}
            Rvalue::Use(operand)
            | Rvalue::Question(operand)
            | Rvalue::Unary { operand, .. }
            | Rvalue::Cast { operand, .. } => {
                self.validate_direct_local_capturing_closure_operand(
                    operand,
                    false,
                    supported,
                    closure_spans,
                    diagnostics,
                );
            }
            Rvalue::Tuple(items) | Rvalue::Array(items) => {
                for item in items {
                    self.validate_direct_local_capturing_closure_operand(
                        item,
                        false,
                        supported,
                        closure_spans,
                        diagnostics,
                    );
                }
            }
            Rvalue::RepeatArray { value, .. } => {
                self.validate_direct_local_capturing_closure_operand(
                    value,
                    false,
                    supported,
                    closure_spans,
                    diagnostics,
                );
            }
            Rvalue::AggregateTupleStruct { items, .. } => {
                for item in items {
                    self.validate_direct_local_capturing_closure_operand(
                        item,
                        false,
                        supported,
                        closure_spans,
                        diagnostics,
                    );
                }
            }
            Rvalue::AggregateStruct { fields, .. } => {
                for field in fields {
                    self.validate_direct_local_capturing_closure_operand(
                        &field.value,
                        false,
                        supported,
                        closure_spans,
                        diagnostics,
                    );
                }
            }
            Rvalue::Call { callee, args, .. } => {
                self.validate_direct_local_capturing_closure_operand(
                    callee,
                    true,
                    supported,
                    closure_spans,
                    diagnostics,
                );
                for arg in args {
                    self.validate_direct_local_capturing_closure_operand(
                        &arg.value,
                        false,
                        supported,
                        closure_spans,
                        diagnostics,
                    );
                }
            }
            Rvalue::Binary { left, right, .. } | Rvalue::StringConcat { left, right } => {
                self.validate_direct_local_capturing_closure_operand(
                    left,
                    false,
                    supported,
                    closure_spans,
                    diagnostics,
                );
                self.validate_direct_local_capturing_closure_operand(
                    right,
                    false,
                    supported,
                    closure_spans,
                    diagnostics,
                );
            }
            Rvalue::Closure { .. } | Rvalue::SizeOf { .. } | Rvalue::OpaqueExpr(_) => {}
        }
    }

    fn validate_direct_local_capturing_closure_operand(
        &self,
        operand: &Operand,
        allow_direct_call_callee: bool,
        supported: &HashMap<mir::LocalId, mir::ClosureId>,
        closure_spans: &HashMap<mir::LocalId, Span>,
        diagnostics: &mut Vec<Diagnostic>,
    ) {
        let Operand::Place(place) = operand else {
            return;
        };
        if place.projections.is_empty()
            && supported.contains_key(&place.base)
            && !allow_direct_call_callee
        {
            diagnostics.push(
                self.capturing_closure_diagnostic(
                    *closure_spans
                        .get(&place.base)
                        .expect("capturing closure local should preserve its span"),
                ),
            );
        }
        for projection in &place.projections {
            if let mir::ProjectionElem::Index(index) = projection {
                self.validate_direct_local_capturing_closure_operand(
                    index,
                    false,
                    supported,
                    closure_spans,
                    diagnostics,
                );
            }
        }
    }

    fn collect_supported_ordinary_control_flow_capturing_closure_calls(
        &self,
        body: &mir::MirBody,
        supported_matches: &HashMap<mir::BasicBlockId, SupportedMatchLowering>,
        staged: &HashMap<mir::LocalId, mir::ClosureId>,
        supported: &HashMap<mir::LocalId, mir::ClosureId>,
        closure_spans: &mut HashMap<mir::LocalId, Span>,
        conflicting_temps: &mut HashSet<mir::LocalId>,
    ) -> HashMap<(mir::BasicBlockId, mir::LocalId), SupportedOrdinaryCapturingClosureCall> {
        let mut ordinary_calls = HashMap::new();

        for block_id in body.block_ids() {
            let block = body.block(block_id);
            match &block.terminator.kind {
                TerminatorKind::Branch {
                    condition,
                    then_target,
                    else_target,
                } => {
                    let Some((join_target, local, then_closure)) =
                        control_flow_capturing_closure_block_assignment(
                            body,
                            *then_target,
                            staged,
                            supported,
                            closure_spans,
                        )
                    else {
                        continue;
                    };
                    let Some((other_join_target, other_local, else_closure)) =
                        control_flow_capturing_closure_block_assignment(
                            body,
                            *else_target,
                            staged,
                            supported,
                            closure_spans,
                        )
                    else {
                        continue;
                    };
                    if join_target != other_join_target
                        || local != other_local
                        || !conflicting_temps.contains(&local)
                    {
                        continue;
                    }
                    self.record_supported_ordinary_control_flow_capturing_closure_call(
                        body,
                        join_target,
                        local,
                        SupportedOrdinaryCapturingClosureCall::Branch {
                            condition: condition.clone(),
                            then_closure,
                            else_closure,
                        },
                        &mut ordinary_calls,
                        conflicting_temps,
                        closure_spans,
                    );
                }
                TerminatorKind::Match { scrutinee, .. } => {
                    let Some(match_lowering) = supported_matches.get(&block_id) else {
                        continue;
                    };
                    match match_lowering {
                        SupportedMatchLowering::Bool {
                            true_target,
                            false_target,
                        } => {
                            let Some((join_target, local, true_closure)) =
                                control_flow_capturing_closure_block_assignment(
                                    body,
                                    *true_target,
                                    staged,
                                    supported,
                                    closure_spans,
                                )
                            else {
                                continue;
                            };
                            let Some((other_join_target, other_local, false_closure)) =
                                control_flow_capturing_closure_block_assignment(
                                    body,
                                    *false_target,
                                    staged,
                                    supported,
                                    closure_spans,
                                )
                            else {
                                continue;
                            };
                            if join_target != other_join_target
                                || local != other_local
                                || !conflicting_temps.contains(&local)
                            {
                                continue;
                            }
                            self.record_supported_ordinary_control_flow_capturing_closure_call(
                                body,
                                join_target,
                                local,
                                SupportedOrdinaryCapturingClosureCall::BoolMatch {
                                    scrutinee: scrutinee.clone(),
                                    true_closure,
                                    false_closure,
                                },
                                &mut ordinary_calls,
                                conflicting_temps,
                                closure_spans,
                            );
                        }
                        SupportedMatchLowering::Integer {
                            arms,
                            fallback_target,
                        } => {
                            let Some((join_target, local, fallback_closure)) =
                                control_flow_capturing_closure_block_assignment(
                                    body,
                                    *fallback_target,
                                    staged,
                                    supported,
                                    closure_spans,
                                )
                            else {
                                continue;
                            };
                            if !conflicting_temps.contains(&local) {
                                continue;
                            }

                            let mut lowered_arms = Vec::with_capacity(arms.len());
                            let mut supported_join = true;
                            for arm in arms {
                                let Some((arm_join_target, arm_local, arm_closure)) =
                                    control_flow_capturing_closure_block_assignment(
                                        body,
                                        arm.target,
                                        staged,
                                        supported,
                                        closure_spans,
                                    )
                                else {
                                    supported_join = false;
                                    break;
                                };
                                if arm_join_target != join_target || arm_local != local {
                                    supported_join = false;
                                    break;
                                }
                                lowered_arms.push(
                                    SupportedOrdinaryIntegerCapturingClosureCallArm {
                                        value: arm.value.clone(),
                                        closure_id: arm_closure,
                                    },
                                );
                            }
                            if !supported_join {
                                continue;
                            }

                            self.record_supported_ordinary_control_flow_capturing_closure_call(
                                body,
                                join_target,
                                local,
                                SupportedOrdinaryCapturingClosureCall::IntegerMatch {
                                    scrutinee: scrutinee.clone(),
                                    arms: lowered_arms,
                                    fallback_closure,
                                },
                                &mut ordinary_calls,
                                conflicting_temps,
                                closure_spans,
                            );
                        }
                        SupportedMatchLowering::String {
                            arms,
                            fallback_target,
                        } => {
                            let Some((join_target, local, fallback_closure)) =
                                control_flow_capturing_closure_block_assignment(
                                    body,
                                    *fallback_target,
                                    staged,
                                    supported,
                                    closure_spans,
                                )
                            else {
                                continue;
                            };
                            if !conflicting_temps.contains(&local) {
                                continue;
                            }

                            let mut lowered_arms = Vec::with_capacity(arms.len());
                            let mut supported_join = true;
                            for arm in arms {
                                let Some((arm_join_target, arm_local, arm_closure)) =
                                    control_flow_capturing_closure_block_assignment(
                                        body,
                                        arm.target,
                                        staged,
                                        supported,
                                        closure_spans,
                                    )
                                else {
                                    supported_join = false;
                                    break;
                                };
                                if arm_join_target != join_target || arm_local != local {
                                    supported_join = false;
                                    break;
                                }
                                lowered_arms.push(SupportedOrdinaryStringCapturingClosureCallArm {
                                    value: arm.value.clone(),
                                    closure_id: arm_closure,
                                });
                            }
                            if !supported_join {
                                continue;
                            }

                            self.record_supported_ordinary_control_flow_capturing_closure_call(
                                body,
                                join_target,
                                local,
                                SupportedOrdinaryCapturingClosureCall::StringMatch {
                                    scrutinee: scrutinee.clone(),
                                    arms: lowered_arms,
                                    fallback_closure,
                                },
                                &mut ordinary_calls,
                                conflicting_temps,
                                closure_spans,
                            );
                        }
                        SupportedMatchLowering::StringGuarded {
                            arms,
                            fallback_target,
                        } => {
                            let Some((join_target, local, fallback_closure)) =
                                control_flow_capturing_closure_block_assignment(
                                    body,
                                    *fallback_target,
                                    staged,
                                    supported,
                                    closure_spans,
                                )
                            else {
                                continue;
                            };
                            if !conflicting_temps.contains(&local) {
                                continue;
                            }

                            let mut lowered_arms = Vec::with_capacity(arms.len());
                            let mut supported_join = true;
                            for arm in arms {
                                let Some((arm_join_target, arm_local, arm_closure)) =
                                    control_flow_capturing_closure_block_assignment(
                                        body,
                                        arm.target,
                                        staged,
                                        supported,
                                        closure_spans,
                                    )
                                else {
                                    supported_join = false;
                                    break;
                                };
                                if arm_join_target != join_target || arm_local != local {
                                    supported_join = false;
                                    break;
                                }
                                lowered_arms.push(
                                    SupportedOrdinaryGuardedStringCapturingClosureCallArm {
                                        pattern: arm.pattern.clone(),
                                        binding_local: arm.binding_local,
                                        guard: arm.guard,
                                        closure_id: arm_closure,
                                    },
                                );
                            }
                            if !supported_join {
                                continue;
                            }

                            self.record_supported_ordinary_control_flow_capturing_closure_call(
                                body,
                                join_target,
                                local,
                                SupportedOrdinaryCapturingClosureCall::StringGuardedMatch {
                                    scrutinee: scrutinee.clone(),
                                    arms: lowered_arms,
                                    fallback_closure,
                                },
                                &mut ordinary_calls,
                                conflicting_temps,
                                closure_spans,
                            );
                        }
                        SupportedMatchLowering::GuardOnly { .. }
                        | SupportedMatchLowering::Destructure { .. }
                        | SupportedMatchLowering::BoolGuarded { .. }
                        | SupportedMatchLowering::IntegerGuarded { .. }
                        | SupportedMatchLowering::Enum { .. } => {}
                    }
                }
                TerminatorKind::Goto { .. }
                | TerminatorKind::Return
                | TerminatorKind::Terminate
                | TerminatorKind::ForLoop { .. }
                | TerminatorKind::Question { .. } => {}
            }
        }

        ordinary_calls
    }

    fn record_supported_ordinary_control_flow_capturing_closure_call(
        &self,
        body: &mir::MirBody,
        join_target: mir::BasicBlockId,
        local: mir::LocalId,
        lowering: SupportedOrdinaryCapturingClosureCall,
        ordinary_calls: &mut HashMap<
            (mir::BasicBlockId, mir::LocalId),
            SupportedOrdinaryCapturingClosureCall,
        >,
        conflicting_temps: &mut HashSet<mir::LocalId>,
        closure_spans: &mut HashMap<mir::LocalId, Span>,
    ) {
        ordinary_calls.insert((join_target, local), lowering.clone());

        let Some(closure_span) = closure_spans.get(&local).copied() else {
            return;
        };
        for binding_local in
            self.ordinary_control_flow_capturing_closure_binding_locals(body, join_target, local)
        {
            ordinary_calls.insert((join_target, binding_local), lowering.clone());
            conflicting_temps.insert(binding_local);
            closure_spans.insert(binding_local, closure_span);
        }
    }

    fn ordinary_control_flow_capturing_closure_binding_locals(
        &self,
        body: &mir::MirBody,
        block_id: mir::BasicBlockId,
        source_local: mir::LocalId,
    ) -> Vec<mir::LocalId> {
        let mut binding_locals = Vec::new();
        for statement_id in &body.block(block_id).statements {
            let statement = body.statement(*statement_id);
            let StatementKind::BindPattern {
                pattern, source, ..
            } = &statement.kind
            else {
                continue;
            };
            let Operand::Place(place) = source else {
                continue;
            };
            if !place.projections.is_empty() || place.base != source_local {
                continue;
            }
            let Some(binding_local) = self.binding_local_for_pattern(body, *pattern) else {
                continue;
            };
            binding_locals.push(binding_local);
        }
        binding_locals
    }

    fn validate_ordinary_control_flow_capturing_closure_candidates(
        &self,
        body: &mir::MirBody,
        ordinary_calls: &HashMap<
            (mir::BasicBlockId, mir::LocalId),
            SupportedOrdinaryCapturingClosureCall,
        >,
        conflicting_temps: &HashSet<mir::LocalId>,
        closure_spans: &HashMap<mir::LocalId, Span>,
        diagnostics: &mut Vec<Diagnostic>,
    ) {
        for block_id in body.block_ids() {
            let block = body.block(block_id);
            for statement_id in &block.statements {
                let statement = body.statement(*statement_id);
                match &statement.kind {
                    // 调度语句不参与普通控制流捕获闭包的候选登记。
                    StatementKind::TaskSpawnScope { .. }
                    | StatementKind::TaskJoin { .. }
                    | StatementKind::TaskCancel { .. }
                    | StatementKind::TaskTryJoin { .. }
                    | StatementKind::TaskDetach { .. }
                    | StatementKind::TaskCheckCancelled { .. }
                    | StatementKind::ScopeEnter { .. }
                    | StatementKind::ScopeExit { .. } => {}
                    StatementKind::Assign { value, .. } | StatementKind::Eval { value } => {
                        self.validate_ordinary_control_flow_capturing_closure_rvalue(
                            block_id,
                            value,
                            ordinary_calls,
                            conflicting_temps,
                            closure_spans,
                            diagnostics,
                        );
                    }
                    StatementKind::BindPattern {
                        pattern, source, ..
                    } => {
                        let supported_binding = if let Operand::Place(place) = source {
                            place.projections.is_empty()
                                && conflicting_temps.contains(&place.base)
                                && self.binding_local_for_pattern(body, *pattern).is_some_and(
                                    |binding_local| {
                                        ordinary_calls.contains_key(&(block_id, binding_local))
                                    },
                                )
                        } else {
                            false
                        };
                        if supported_binding {
                            continue;
                        }
                        self.validate_ordinary_control_flow_capturing_closure_operand(
                            block_id,
                            source,
                            false,
                            ordinary_calls,
                            conflicting_temps,
                            closure_spans,
                            diagnostics,
                        );
                    }
                    StatementKind::RegisterCleanup { .. }
                    | StatementKind::RunCleanup { .. }
                    | StatementKind::StorageLive { .. }
                    | StatementKind::StorageDead { .. } => {}
                }
            }

            match &block.terminator.kind {
                TerminatorKind::Branch { condition, .. } => {
                    self.validate_ordinary_control_flow_capturing_closure_operand(
                        block_id,
                        condition,
                        false,
                        ordinary_calls,
                        conflicting_temps,
                        closure_spans,
                        diagnostics,
                    );
                }
                TerminatorKind::Match { scrutinee, .. } => {
                    self.validate_ordinary_control_flow_capturing_closure_operand(
                        block_id,
                        scrutinee,
                        false,
                        ordinary_calls,
                        conflicting_temps,
                        closure_spans,
                        diagnostics,
                    );
                }
                TerminatorKind::Question { value, .. } => {
                    self.validate_ordinary_control_flow_capturing_closure_operand(
                        block_id,
                        value,
                        false,
                        ordinary_calls,
                        conflicting_temps,
                        closure_spans,
                        diagnostics,
                    );
                }
                TerminatorKind::ForLoop { iterable, .. } => {
                    self.validate_ordinary_control_flow_capturing_closure_operand(
                        block_id,
                        iterable,
                        false,
                        ordinary_calls,
                        conflicting_temps,
                        closure_spans,
                        diagnostics,
                    );
                }
                TerminatorKind::Goto { .. }
                | TerminatorKind::Return
                | TerminatorKind::Terminate => {}
            }
        }
    }

    fn propagate_supported_ordinary_control_flow_capturing_closure_calls(
        &self,
        body: &mir::MirBody,
        ordinary_calls: &mut HashMap<
            (mir::BasicBlockId, mir::LocalId),
            SupportedOrdinaryCapturingClosureCall,
        >,
        conflicting_temps: &mut HashSet<mir::LocalId>,
        closure_spans: &mut HashMap<mir::LocalId, Span>,
    ) {
        let predecessors = ordinary_control_flow_capturing_closure_predecessors(body);
        if ordinary_calls.is_empty() {
            return;
        }

        loop {
            let mut changed = false;
            let locals = ordinary_calls
                .keys()
                .map(|(_, local)| *local)
                .collect::<HashSet<_>>();
            for block_id in body.block_ids() {
                let Some(block_predecessors) = predecessors.get(&block_id) else {
                    continue;
                };
                if block_predecessors.is_empty() {
                    continue;
                }

                for local in &locals {
                    if ordinary_calls.contains_key(&(block_id, *local))
                        || ordinary_control_flow_capturing_closure_block_reassigns_local(
                            self, body, block_id, *local,
                        )
                    {
                        continue;
                    }

                    let mut propagated = None;
                    for predecessor in block_predecessors {
                        let Some(lowering) = ordinary_calls.get(&(*predecessor, *local)) else {
                            propagated = None;
                            break;
                        };
                        match &propagated {
                            Some(current) if current != lowering => {
                                propagated = None;
                                break;
                            }
                            Some(_) => {}
                            None => propagated = Some(lowering.clone()),
                        }
                    }

                    if let Some(lowering) = propagated {
                        ordinary_calls.insert((block_id, *local), lowering);
                        changed = true;
                    }
                }
            }

            for block_id in body.block_ids() {
                if self.propagate_supported_ordinary_control_flow_capturing_closure_block_bindings(
                    body,
                    block_id,
                    ordinary_calls,
                    conflicting_temps,
                    closure_spans,
                ) {
                    changed = true;
                }
            }

            if !changed {
                break;
            }
        }
    }

    fn propagate_supported_ordinary_control_flow_capturing_closure_block_bindings(
        &self,
        body: &mir::MirBody,
        block_id: mir::BasicBlockId,
        ordinary_calls: &mut HashMap<
            (mir::BasicBlockId, mir::LocalId),
            SupportedOrdinaryCapturingClosureCall,
        >,
        conflicting_temps: &mut HashSet<mir::LocalId>,
        closure_spans: &mut HashMap<mir::LocalId, Span>,
    ) -> bool {
        let mut changed = false;

        loop {
            let mut block_changed = false;
            for statement_id in &body.block(block_id).statements {
                let statement = body.statement(*statement_id);
                let StatementKind::BindPattern {
                    pattern, source, ..
                } = &statement.kind
                else {
                    continue;
                };
                let Operand::Place(place) = source else {
                    continue;
                };
                if !place.projections.is_empty() {
                    continue;
                }
                let Some(lowering) = ordinary_calls.get(&(block_id, place.base)).cloned() else {
                    continue;
                };
                let Some(binding_local) = self.binding_local_for_pattern(body, *pattern) else {
                    continue;
                };
                if ordinary_calls.contains_key(&(block_id, binding_local)) {
                    continue;
                }

                ordinary_calls.insert((block_id, binding_local), lowering);
                conflicting_temps.insert(binding_local);
                if let Some(closure_span) = closure_spans.get(&place.base).copied() {
                    closure_spans.insert(binding_local, closure_span);
                }
                block_changed = true;
                changed = true;
            }

            if !block_changed {
                break;
            }
        }

        changed
    }

    fn validate_ordinary_control_flow_capturing_closure_rvalue(
        &self,
        block_id: mir::BasicBlockId,
        value: &Rvalue,
        ordinary_calls: &HashMap<
            (mir::BasicBlockId, mir::LocalId),
            SupportedOrdinaryCapturingClosureCall,
        >,
        conflicting_temps: &HashSet<mir::LocalId>,
        closure_spans: &HashMap<mir::LocalId, Span>,
        diagnostics: &mut Vec<Diagnostic>,
    ) {
        match value {
            // `go` 的实参按普通函数值路径校验；这里不把它登记成
            // 普通控制流捕获闭包候选（保守但正确）。
            Rvalue::TaskSpawn { .. } => {}
            Rvalue::Use(operand)
            | Rvalue::Question(operand)
            | Rvalue::Unary { operand, .. }
            | Rvalue::Cast { operand, .. } => {
                self.validate_ordinary_control_flow_capturing_closure_operand(
                    block_id,
                    operand,
                    false,
                    ordinary_calls,
                    conflicting_temps,
                    closure_spans,
                    diagnostics,
                );
            }
            Rvalue::Tuple(items) | Rvalue::Array(items) => {
                for item in items {
                    self.validate_ordinary_control_flow_capturing_closure_operand(
                        block_id,
                        item,
                        false,
                        ordinary_calls,
                        conflicting_temps,
                        closure_spans,
                        diagnostics,
                    );
                }
            }
            Rvalue::RepeatArray { value, .. } => {
                self.validate_ordinary_control_flow_capturing_closure_operand(
                    block_id,
                    value,
                    false,
                    ordinary_calls,
                    conflicting_temps,
                    closure_spans,
                    diagnostics,
                );
            }
            Rvalue::AggregateTupleStruct { items, .. } => {
                for item in items {
                    self.validate_ordinary_control_flow_capturing_closure_operand(
                        block_id,
                        item,
                        false,
                        ordinary_calls,
                        conflicting_temps,
                        closure_spans,
                        diagnostics,
                    );
                }
            }
            Rvalue::AggregateStruct { fields, .. } => {
                for field in fields {
                    self.validate_ordinary_control_flow_capturing_closure_operand(
                        block_id,
                        &field.value,
                        false,
                        ordinary_calls,
                        conflicting_temps,
                        closure_spans,
                        diagnostics,
                    );
                }
            }
            Rvalue::Call { callee, args, .. } => {
                self.validate_ordinary_control_flow_capturing_closure_operand(
                    block_id,
                    callee,
                    true,
                    ordinary_calls,
                    conflicting_temps,
                    closure_spans,
                    diagnostics,
                );
                for arg in args {
                    self.validate_ordinary_control_flow_capturing_closure_operand(
                        block_id,
                        &arg.value,
                        false,
                        ordinary_calls,
                        conflicting_temps,
                        closure_spans,
                        diagnostics,
                    );
                }
            }
            Rvalue::Binary { left, right, .. } | Rvalue::StringConcat { left, right } => {
                self.validate_ordinary_control_flow_capturing_closure_operand(
                    block_id,
                    left,
                    false,
                    ordinary_calls,
                    conflicting_temps,
                    closure_spans,
                    diagnostics,
                );
                self.validate_ordinary_control_flow_capturing_closure_operand(
                    block_id,
                    right,
                    false,
                    ordinary_calls,
                    conflicting_temps,
                    closure_spans,
                    diagnostics,
                );
            }
            Rvalue::Closure { .. } | Rvalue::SizeOf { .. } | Rvalue::OpaqueExpr(_) => {}
        }
    }

    fn validate_ordinary_control_flow_capturing_closure_operand(
        &self,
        block_id: mir::BasicBlockId,
        operand: &Operand,
        allow_direct_call_callee: bool,
        ordinary_calls: &HashMap<
            (mir::BasicBlockId, mir::LocalId),
            SupportedOrdinaryCapturingClosureCall,
        >,
        conflicting_temps: &HashSet<mir::LocalId>,
        closure_spans: &HashMap<mir::LocalId, Span>,
        diagnostics: &mut Vec<Diagnostic>,
    ) {
        let Operand::Place(place) = operand else {
            return;
        };
        if place.projections.is_empty() && conflicting_temps.contains(&place.base) {
            let supported_direct_call =
                allow_direct_call_callee && ordinary_calls.contains_key(&(block_id, place.base));
            if !supported_direct_call {
                diagnostics.push(
                    self.capturing_closure_diagnostic(
                        *closure_spans
                            .get(&place.base)
                            .expect("capturing closure local should preserve its span"),
                    ),
                );
            }
        }
        for projection in &place.projections {
            if let mir::ProjectionElem::Index(index) = projection {
                self.validate_ordinary_control_flow_capturing_closure_operand(
                    block_id,
                    index,
                    false,
                    ordinary_calls,
                    conflicting_temps,
                    closure_spans,
                    diagnostics,
                );
            }
        }
    }

    fn cleanup_expr_mentions_supported_capturing_closure_local(
        &self,
        expr_id: hir::ExprId,
        body: &mir::MirBody,
        supported: &HashMap<mir::LocalId, mir::ClosureId>,
    ) -> bool {
        let body_binding_locals = supported
            .keys()
            .filter_map(|local_id| match body.local(*local_id).origin {
                LocalOrigin::Binding(hir_local) => Some(hir_local),
                _ => None,
            })
            .collect::<HashSet<_>>();
        cleanup_expr_mentions_binding_local_outside_direct_local_capturing_closure_call(
            self.input.hir,
            self.input.resolution,
            body,
            supported,
            expr_id,
            &body_binding_locals,
            &[],
        )
    }

    pub(super) fn collect_const_closure_targets_in_body(
        &self,
        body: &mir::MirBody,
        queue: &mut VecDeque<(ItemId, hir::ExprId)>,
        seen: &mut HashSet<hir::ExprId>,
    ) {
        for block in body.blocks() {
            for statement_id in &block.statements {
                match &body.statement(*statement_id).kind {
                    // `go` 的 callee 与实参里可能有 const 闭包目标。
                    StatementKind::TaskSpawnScope { callee, args, .. } => {
                        self.collect_const_closure_targets_in_operand(callee, queue, seen);
                        for arg in args {
                            self.collect_const_closure_targets_in_operand(&arg.value, queue, seen);
                        }
                    }
                    StatementKind::TaskJoin { task, .. }
                    | StatementKind::TaskCancel { task }
                    | StatementKind::TaskTryJoin { task, .. }
                    | StatementKind::TaskDetach { task }
                    | StatementKind::TaskCheckCancelled { task, .. } => {
                        self.collect_const_closure_targets_in_operand(task, queue, seen);
                    }
                    StatementKind::ScopeEnter { .. } | StatementKind::ScopeExit { .. } => {}
                    StatementKind::Assign { value, .. } | StatementKind::Eval { value } => {
                        self.collect_const_closure_targets_in_rvalue(value, queue, seen);
                    }
                    StatementKind::BindPattern { source, .. } => {
                        self.collect_const_closure_targets_in_operand(source, queue, seen);
                    }
                    StatementKind::RegisterCleanup { cleanup } => {
                        match &body.cleanup(*cleanup).kind {
                            mir::CleanupKind::Defer { expr } => {
                                let mut visited_items = HashSet::new();
                                self.collect_const_closure_targets_in_expr(
                                    *expr,
                                    queue,
                                    seen,
                                    &mut visited_items,
                                );
                            }
                            mir::CleanupKind::Drop { .. } => {}
                            mir::CleanupKind::DropPlace { .. } => {}
                            mir::CleanupKind::DropPart { .. } => {}
                            mir::CleanupKind::DropRemaining { .. } => {}
                        }
                    }
                    StatementKind::StorageLive { .. }
                    | StatementKind::StorageDead { .. }
                    | StatementKind::RunCleanup { .. } => {}
                }
            }
            if let TerminatorKind::Match { arms, .. } = &block.terminator.kind {
                for arm in arms {
                    if let Some(guard) = arm.guard {
                        let mut visited_items = HashSet::new();
                        self.collect_const_closure_targets_in_expr(
                            guard,
                            queue,
                            seen,
                            &mut visited_items,
                        );
                    }
                }
            }
        }
    }

    fn collect_const_closure_targets_in_rvalue(
        &self,
        value: &Rvalue,
        queue: &mut VecDeque<(ItemId, hir::ExprId)>,
        seen: &mut HashSet<hir::ExprId>,
    ) {
        match value {
            Rvalue::TaskSpawn { callee, args, .. } => {
                self.collect_const_closure_targets_in_operand(callee, queue, seen);
                for arg in args {
                    self.collect_const_closure_targets_in_operand(&arg.value, queue, seen);
                }
            }
            Rvalue::Use(operand) | Rvalue::Question(operand) => {
                self.collect_const_closure_targets_in_operand(operand, queue, seen);
            }
            Rvalue::Tuple(items) | Rvalue::Array(items) => {
                for item in items {
                    self.collect_const_closure_targets_in_operand(item, queue, seen);
                }
            }
            Rvalue::RepeatArray { value, .. } => {
                self.collect_const_closure_targets_in_operand(value, queue, seen);
            }
            Rvalue::Call { callee, args, .. } => {
                self.collect_const_closure_targets_in_operand(callee, queue, seen);
                for arg in args {
                    self.collect_const_closure_targets_in_operand(&arg.value, queue, seen);
                }
            }
            Rvalue::Binary { left, right, .. } | Rvalue::StringConcat { left, right } => {
                self.collect_const_closure_targets_in_operand(left, queue, seen);
                self.collect_const_closure_targets_in_operand(right, queue, seen);
            }
            Rvalue::Unary { operand, .. } | Rvalue::Cast { operand, .. } => {
                self.collect_const_closure_targets_in_operand(operand, queue, seen);
            }
            Rvalue::AggregateTupleStruct { items, .. } => {
                for item in items {
                    self.collect_const_closure_targets_in_operand(item, queue, seen);
                }
            }
            Rvalue::AggregateStruct { fields, .. } => {
                for field in fields {
                    self.collect_const_closure_targets_in_operand(&field.value, queue, seen);
                }
            }
            Rvalue::Closure { .. } | Rvalue::SizeOf { .. } | Rvalue::OpaqueExpr(_) => {}
        }
    }

    fn collect_const_closure_targets_in_operand(
        &self,
        operand: &Operand,
        queue: &mut VecDeque<(ItemId, hir::ExprId)>,
        seen: &mut HashSet<hir::ExprId>,
    ) {
        match operand {
            Operand::Constant(Constant::Item { item, .. }) => {
                let mut visited_items = HashSet::new();
                if let Some((item_id, closure_expr)) = const_or_static_callable_closure_target(
                    self.input.hir,
                    self.input.resolution,
                    *item,
                    &mut visited_items,
                ) && seen.insert(closure_expr)
                {
                    queue.push_back((item_id, closure_expr));
                }
            }
            Operand::Constant(Constant::Import(path)) => {
                let Some(item_id) = local_item_for_import_path(self.input.hir, path) else {
                    return;
                };
                let mut visited_items = HashSet::new();
                if let Some((item_id, closure_expr)) = const_or_static_callable_closure_target(
                    self.input.hir,
                    self.input.resolution,
                    item_id,
                    &mut visited_items,
                ) && seen.insert(closure_expr)
                {
                    queue.push_back((item_id, closure_expr));
                }
            }
            Operand::Place(_)
            | Operand::Constant(
                Constant::Integer { .. }
                | Constant::String { .. }
                | Constant::Bool(_)
                | Constant::None
                | Constant::Void
                | Constant::Function { .. }
                | Constant::ArrayLength(_)
                | Constant::UnresolvedName(_),
            ) => {}
        }
    }

    fn collect_const_closure_targets_in_expr(
        &self,
        expr_id: hir::ExprId,
        queue: &mut VecDeque<(ItemId, hir::ExprId)>,
        seen: &mut HashSet<hir::ExprId>,
        visited_items: &mut HashSet<ItemId>,
    ) {
        let expr = self.input.hir.expr(expr_id);
        match &expr.kind {
            hir::ExprKind::Name(_) => {
                let item_id = match self.input.resolution.expr_resolution(expr_id) {
                    Some(ValueResolution::Item(item_id)) => Some(*item_id),
                    Some(ValueResolution::Import(import_binding)) => {
                        local_item_for_import_binding(self.input.hir, import_binding)
                    }
                    _ => None,
                };
                if let Some(item_id) = item_id {
                    if let Some((item_id, closure_expr)) = const_or_static_callable_closure_target(
                        self.input.hir,
                        self.input.resolution,
                        item_id,
                        visited_items,
                    ) && seen.insert(closure_expr)
                    {
                        queue.push_back((item_id, closure_expr));
                    }
                }
            }
            hir::ExprKind::Tuple(items) | hir::ExprKind::Array(items) => {
                for &item in items {
                    self.collect_const_closure_targets_in_expr(item, queue, seen, visited_items);
                }
            }
            hir::ExprKind::RepeatArray { value, .. } => {
                self.collect_const_closure_targets_in_expr(*value, queue, seen, visited_items);
            }
            hir::ExprKind::Block(block) | hir::ExprKind::Unsafe(block) => {
                self.collect_const_closure_targets_in_block(*block, queue, seen, visited_items)
            }
            // S1 并发节点：typeck 在 codegen 之前就会拒绝，这里按调用/块继续收集。
            hir::ExprKind::Go(call) => {
                self.collect_const_closure_targets_in_expr(*call, queue, seen, visited_items)
            }
            hir::ExprKind::Scope(block) => {
                self.collect_const_closure_targets_in_block(*block, queue, seen, visited_items)
            }
            hir::ExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.collect_const_closure_targets_in_expr(*condition, queue, seen, visited_items);
                self.collect_const_closure_targets_in_block(
                    *then_branch,
                    queue,
                    seen,
                    visited_items,
                );
                if let Some(other) = else_branch {
                    self.collect_const_closure_targets_in_expr(*other, queue, seen, visited_items);
                }
            }
            hir::ExprKind::Match { value, arms } => {
                self.collect_const_closure_targets_in_expr(*value, queue, seen, visited_items);
                for arm in arms {
                    if let Some(guard) = arm.guard {
                        self.collect_const_closure_targets_in_expr(
                            guard,
                            queue,
                            seen,
                            visited_items,
                        );
                    }
                    self.collect_const_closure_targets_in_expr(
                        arm.body,
                        queue,
                        seen,
                        visited_items,
                    );
                }
            }
            hir::ExprKind::Closure { body, .. }
            | hir::ExprKind::Question(body)
            | hir::ExprKind::Cast { expr: body, .. } => {
                self.collect_const_closure_targets_in_expr(*body, queue, seen, visited_items);
            }
            hir::ExprKind::Call { callee, args } => {
                self.collect_const_closure_targets_in_expr(*callee, queue, seen, visited_items);
                for arg in args {
                    match arg {
                        hir::CallArg::Positional(value) => self
                            .collect_const_closure_targets_in_expr(
                                *value,
                                queue,
                                seen,
                                visited_items,
                            ),
                        hir::CallArg::Named { value, .. } => self
                            .collect_const_closure_targets_in_expr(
                                *value,
                                queue,
                                seen,
                                visited_items,
                            ),
                    }
                }
            }
            hir::ExprKind::Member { object, .. } => {
                self.collect_const_closure_targets_in_expr(*object, queue, seen, visited_items);
            }
            hir::ExprKind::Bracket { target, items } => {
                self.collect_const_closure_targets_in_expr(*target, queue, seen, visited_items);
                for &item in items {
                    self.collect_const_closure_targets_in_expr(item, queue, seen, visited_items);
                }
            }
            hir::ExprKind::StructLiteral { fields, .. } => {
                for field in fields {
                    self.collect_const_closure_targets_in_expr(
                        field.value,
                        queue,
                        seen,
                        visited_items,
                    );
                }
            }
            hir::ExprKind::Binary { left, right, .. } => {
                self.collect_const_closure_targets_in_expr(*left, queue, seen, visited_items);
                self.collect_const_closure_targets_in_expr(*right, queue, seen, visited_items);
            }
            hir::ExprKind::Unary { expr, .. } => {
                self.collect_const_closure_targets_in_expr(*expr, queue, seen, visited_items);
            }
            hir::ExprKind::Integer(_)
            | hir::ExprKind::String { .. }
            | hir::ExprKind::Bool(_)
            | hir::ExprKind::SizeOf { .. }
            | hir::ExprKind::NoneLiteral => {}
        }
    }

    fn collect_const_closure_targets_in_block(
        &self,
        block_id: hir::BlockId,
        queue: &mut VecDeque<(ItemId, hir::ExprId)>,
        seen: &mut HashSet<hir::ExprId>,
        visited_items: &mut HashSet<ItemId>,
    ) {
        let block = self.input.hir.block(block_id);
        for &stmt_id in &block.statements {
            match &self.input.hir.stmt(stmt_id).kind {
                hir::StmtKind::Let { value, .. } | hir::StmtKind::Defer(value) => {
                    self.collect_const_closure_targets_in_expr(*value, queue, seen, visited_items);
                }
                hir::StmtKind::Return(expr) => {
                    if let Some(expr) = expr {
                        self.collect_const_closure_targets_in_expr(
                            *expr,
                            queue,
                            seen,
                            visited_items,
                        );
                    }
                }
                hir::StmtKind::While { condition, body } => {
                    self.collect_const_closure_targets_in_expr(
                        *condition,
                        queue,
                        seen,
                        visited_items,
                    );
                    self.collect_const_closure_targets_in_block(*body, queue, seen, visited_items);
                }
                hir::StmtKind::Loop { body } => {
                    self.collect_const_closure_targets_in_block(*body, queue, seen, visited_items);
                }
                hir::StmtKind::For { iterable, body, .. } => {
                    self.collect_const_closure_targets_in_expr(
                        *iterable,
                        queue,
                        seen,
                        visited_items,
                    );
                    self.collect_const_closure_targets_in_block(*body, queue, seen, visited_items);
                }
                hir::StmtKind::Expr { expr, .. } => {
                    self.collect_const_closure_targets_in_expr(*expr, queue, seen, visited_items);
                }
                hir::StmtKind::Break | hir::StmtKind::Continue => {}
            }
        }
        if let Some(tail) = block.tail {
            self.collect_const_closure_targets_in_expr(tail, queue, seen, visited_items);
        }
    }

    fn prepare_body(
        &self,
        signature: FunctionSignature,
        body: &mir::MirBody,
    ) -> Result<PreparedFunction, Vec<Diagnostic>> {
        let mut diagnostics = Vec::new();
        let mut local_types = self.seed_local_types(body, &signature);
        let async_task_handles = self.collect_async_task_handles(body);
        let immutable_place_aliases = collect_immutable_place_aliases(self.input.hir, body);
        let task_handle_place_aliases =
            self.collect_task_handle_place_aliases(body, &local_types, &mut diagnostics);
        let mut supported_for_loops = HashMap::new();
        let mut supported_matches = HashMap::new();
        self.propagate_expected_temp_local_types(
            body,
            &mut local_types,
            &async_task_handles,
            &signature.substitutions,
            &signature.lengths,
        );

        for block_id in body.block_ids() {
            let block = body.block(block_id);
            for statement_id in &block.statements {
                let statement = body.statement(*statement_id);
                match &statement.kind {
                    StatementKind::Assign { place, value } => {
                        let expected_ty = self.assignment_place_type(
                            body,
                            place,
                            &local_types,
                            &async_task_handles,
                            statement.span,
                            &mut diagnostics,
                        );
                        let mut infer = TypeInferenceContext {
                            body,
                            local_types: &local_types,
                            async_task_handles: &async_task_handles,
                            substitutions: &signature.substitutions,
                            lengths: &signature.lengths,
                            diagnostics: &mut diagnostics,
                        };
                        if let Some(ty) = self.infer_rvalue_type(
                            value,
                            expected_ty.as_ref(),
                            &mut infer,
                            statement.span,
                        ) {
                            if place.projections.is_empty() {
                                local_types.entry(place.base).or_insert(ty);
                            }
                        }
                    }
                    StatementKind::BindPattern {
                        pattern, source, ..
                    } => {
                        self.require_supported_bind_pattern(
                            *pattern,
                            statement.span,
                            &mut diagnostics,
                        );
                        let source_ty = self.infer_operand_type(
                            body,
                            source,
                            &local_types,
                            &async_task_handles,
                            &mut diagnostics,
                            statement.span,
                        );
                        if let (Some(binding_local), Some(source_ty)) =
                            (self.binding_local_for_pattern(body, *pattern), source_ty)
                        {
                            seed_inferred_local_type(&mut local_types, binding_local, source_ty);
                        }
                    }
                    StatementKind::Eval { value } => {
                        let mut infer = TypeInferenceContext {
                            body,
                            local_types: &local_types,
                            async_task_handles: &async_task_handles,
                            substitutions: &signature.substitutions,
                            lengths: &signature.lengths,
                            diagnostics: &mut diagnostics,
                        };
                        let _ = self.infer_rvalue_type(value, None, &mut infer, statement.span);
                    }
                    StatementKind::TaskSpawnScope { callee, args, .. } => {
                        // 语句形式的 `go f(args);`：结果由运行时丢弃，实参按
                        // 调用规则求值并移动进任务环境。
                        let _ = self.infer_operand_type(
                            body,
                            callee,
                            &local_types,
                            &async_task_handles,
                            &mut diagnostics,
                            statement.span,
                        );
                        for arg in args {
                            let _ = self.infer_operand_type(
                                body,
                                &arg.value,
                                &local_types,
                                &async_task_handles,
                                &mut diagnostics,
                                statement.span,
                            );
                        }
                    }
                    StatementKind::TaskJoin { task, result } => {
                        let task_ty = self.infer_operand_type(
                            body,
                            task,
                            &local_types,
                            &async_task_handles,
                            &mut diagnostics,
                            statement.span,
                        );
                        if let Some(Ty::TaskHandle(result_ty)) = task_ty
                            && let Some(place) = result
                            && place.projections.is_empty()
                        {
                            local_types
                                .entry(place.base)
                                .or_insert((*result_ty).clone());
                        }
                    }
                    StatementKind::TaskCancel { task } => {
                        let _ = self.infer_operand_type(
                            body,
                            task,
                            &local_types,
                            &async_task_handles,
                            &mut diagnostics,
                            statement.span,
                        );
                    }
                    StatementKind::TaskTryJoin {
                        task,
                        ready,
                        result,
                        result_ty,
                    } => {
                        // 规范 T-04：`try_join()` 的结果类型是 `Option[T]`。查询
                        // 结果 temp 是 `Bool`（分支条件需要它），结果 temp 按
                        // `std.option.Option[T]` 播种，codegen 据此解析枚举布局；
                        // 材料化时需要调用点用 `use std.option.Option as Option`
                        // 提供枚举声明。
                        let task_ty = self.infer_operand_type(
                            body,
                            task,
                            &local_types,
                            &async_task_handles,
                            &mut diagnostics,
                            statement.span,
                        );
                        if let Some(Ty::TaskHandle(_)) = task_ty {
                            if ready.projections.is_empty() {
                                local_types
                                    .entry(ready.base)
                                    .or_insert(Ty::Builtin(ql_resolve::BuiltinType::Bool));
                            }
                            if let Some(result) = result
                                && result.projections.is_empty()
                            {
                                local_types.entry(result.base).or_insert(result_ty.clone());
                            }
                        }
                    }
                    StatementKind::TaskDetach { task } => {
                        let _ = self.infer_operand_type(
                            body,
                            task,
                            &local_types,
                            &async_task_handles,
                            &mut diagnostics,
                            statement.span,
                        );
                    }
                    StatementKind::TaskCheckCancelled { task, result } => {
                        let _ = self.infer_operand_type(
                            body,
                            task,
                            &local_types,
                            &async_task_handles,
                            &mut diagnostics,
                            statement.span,
                        );
                        if result.projections.is_empty() {
                            local_types
                                .entry(result.base)
                                .or_insert(Ty::Builtin(BuiltinType::Bool));
                        }
                    }
                    // nursery 的进入/退出只影响调度顺序，不产生局部量。
                    StatementKind::ScopeEnter { .. } | StatementKind::ScopeExit { .. } => {}
                    StatementKind::StorageLive { .. } | StatementKind::StorageDead { .. } => {}
                    StatementKind::RegisterCleanup { cleanup } => {
                        if !self.supports_cleanup_action(body.cleanup(*cleanup), body, &local_types)
                        {
                            diagnostics.push(unsupported(
                                statement.span,
                                "LLVM IR backend foundation does not support cleanup lowering yet",
                            ));
                        }
                    }
                    StatementKind::RunCleanup { .. } => {}
                }
            }

            match &block.terminator.kind {
                TerminatorKind::Goto { .. }
                | TerminatorKind::Return
                | TerminatorKind::Terminate => {}
                TerminatorKind::Branch { condition, .. } => {
                    let Some(condition_ty) = self.infer_operand_type(
                        body,
                        condition,
                        &local_types,
                        &async_task_handles,
                        &mut diagnostics,
                        block.terminator.span,
                    ) else {
                        continue;
                    };
                    if !condition_ty.is_bool() {
                        diagnostics.push(unsupported(
                            block.terminator.span,
                            "LLVM IR backend foundation currently requires branch conditions to lower to `Bool`",
                        ));
                    }
                }
                TerminatorKind::Match {
                    scrutinee,
                    arms,
                    else_target,
                } => {
                    let mut scratch = Vec::new();
                    let scrutinee_ty = self
                        .infer_operand_type(
                            body,
                            scrutinee,
                            &local_types,
                            &async_task_handles,
                            &mut scratch,
                            block.terminator.span,
                        )
                        // A transparent `type` alias is the type it expands to, so the
                        // lowering class must be chosen from the target: an aliased enum,
                        // struct, `Bool`, `Int` or `String` scrutinee lowers exactly
                        // like its direct spelling. Opaque aliases stay nominal.
                        .map(|ty| {
                            transparent_backend_value_ty(self.input.hir, self.input.resolution, &ty)
                        });
                    let Some(match_lowering) = (match scrutinee_ty {
                        Some(Ty::Builtin(BuiltinType::Bool)) => {
                            let mut true_target = None;
                            let mut false_target = None;
                            let mut ordered_arms = Vec::new();
                            let mut guaranteed_true = false;
                            let mut guaranteed_false = false;
                            let mut dynamic_guard_seen = false;
                            let mut supported = true;
                            for arm in arms {
                                let guard = match arm.guard {
                                    None => SupportedBoolGuard::Always,
                                    Some(guard) => match supported_bool_guard(
                                        self.input.hir,
                                        self.input.resolution,
                                        self.input.typeck,
                                        &self.signatures,
                                        body,
                                        &local_types,
                                        &immutable_place_aliases,
                                        scrutinee,
                                        arm.pattern,
                                        guard,
                                    ) {
                                        Some(SupportedBoolGuardAnalysis::Always) => {
                                            SupportedBoolGuard::Always
                                        }
                                        Some(SupportedBoolGuardAnalysis::Skip) => continue,
                                        Some(SupportedBoolGuardAnalysis::Dynamic(expr_id)) => {
                                            dynamic_guard_seen = true;
                                            SupportedBoolGuard::Dynamic(expr_id)
                                        }
                                        None => {
                                            supported = false;
                                            break;
                                        }
                                    },
                                };
                                let Some(pattern) = supported_bool_match_pattern(
                                    self.input.hir,
                                    self.input.resolution,
                                    arm.pattern,
                                ) else {
                                    supported = false;
                                    break;
                                };

                                if matches!(guard, SupportedBoolGuard::Always) {
                                    match pattern {
                                        SupportedBoolMatchPattern::True => {
                                            true_target.get_or_insert(arm.target);
                                            guaranteed_true = true;
                                        }
                                        SupportedBoolMatchPattern::False => {
                                            false_target.get_or_insert(arm.target);
                                            guaranteed_false = true;
                                        }
                                        SupportedBoolMatchPattern::CatchAll => {
                                            true_target.get_or_insert(arm.target);
                                            false_target.get_or_insert(arm.target);
                                            guaranteed_true = true;
                                            guaranteed_false = true;
                                        }
                                    }
                                }

                                ordered_arms.push(SupportedBoolMatchArm {
                                    pattern,
                                    binding_local: match pattern_kind(self.input.hir, arm.pattern) {
                                        PatternKind::Binding(local) => Some(*local),
                                        _ => None,
                                    },
                                    guard,
                                    target: arm.target,
                                });

                                if dynamic_guard_seen {
                                    if guaranteed_true && guaranteed_false {
                                        break;
                                    }
                                } else if true_target.is_some() && false_target.is_some() {
                                    break;
                                }
                            }

                            if supported {
                                if dynamic_guard_seen {
                                    Some(SupportedMatchLowering::BoolGuarded {
                                        arms: ordered_arms,
                                        fallback_target: *else_target,
                                    })
                                } else {
                                    Some(SupportedMatchLowering::Bool {
                                        true_target: true_target.unwrap_or(*else_target),
                                        false_target: false_target.unwrap_or(*else_target),
                                    })
                                }
                            } else {
                                None
                            }
                        }
                        Some(Ty::Builtin(BuiltinType::Int)) => {
                            let mut lowered_arms = Vec::new();
                            let mut ordered_arms = Vec::new();
                            let mut fallback_target = *else_target;
                            let mut dynamic_guard_seen = false;
                            let mut supported = true;

                            for arm in arms {
                                let guard = match arm.guard {
                                    None => SupportedBoolGuard::Always,
                                    Some(guard) => match supported_bool_guard(
                                        self.input.hir,
                                        self.input.resolution,
                                        self.input.typeck,
                                        &self.signatures,
                                        body,
                                        &local_types,
                                        &immutable_place_aliases,
                                        scrutinee,
                                        arm.pattern,
                                        guard,
                                    ) {
                                        Some(SupportedBoolGuardAnalysis::Always) => {
                                            SupportedBoolGuard::Always
                                        }
                                        Some(SupportedBoolGuardAnalysis::Skip) => continue,
                                        Some(SupportedBoolGuardAnalysis::Dynamic(expr_id)) => {
                                            dynamic_guard_seen = true;
                                            SupportedBoolGuard::Dynamic(expr_id)
                                        }
                                        None => {
                                            supported = false;
                                            break;
                                        }
                                    },
                                };
                                match pattern_kind(self.input.hir, arm.pattern) {
                                    PatternKind::Integer(_) | PatternKind::Path(_) => {
                                        let Some(value) = supported_integer_match_pattern(
                                            self.input.hir,
                                            self.input.resolution,
                                            arm.pattern,
                                        ) else {
                                            supported = false;
                                            break;
                                        };
                                        ordered_arms.push(SupportedGuardedIntegerMatchArm {
                                            pattern: SupportedIntegerMatchPattern::Literal(value),
                                            binding_local: None,
                                            guard,
                                            target: arm.target,
                                        });
                                    }
                                    PatternKind::Binding(local) => {
                                        if matches!(guard, SupportedBoolGuard::Always) {
                                            fallback_target = arm.target;
                                            break;
                                        }
                                        ordered_arms.push(SupportedGuardedIntegerMatchArm {
                                            pattern: SupportedIntegerMatchPattern::CatchAll,
                                            binding_local: Some(*local),
                                            guard,
                                            target: arm.target,
                                        });
                                    }
                                    PatternKind::Wildcard => {
                                        if matches!(guard, SupportedBoolGuard::Always) {
                                            fallback_target = arm.target;
                                            break;
                                        }
                                        ordered_arms.push(SupportedGuardedIntegerMatchArm {
                                            pattern: SupportedIntegerMatchPattern::CatchAll,
                                            binding_local: None,
                                            guard,
                                            target: arm.target,
                                        });
                                    }
                                    _ => {
                                        supported = false;
                                        break;
                                    }
                                }
                            }

                            if supported {
                                if dynamic_guard_seen {
                                    Some(SupportedMatchLowering::IntegerGuarded {
                                        arms: ordered_arms,
                                        fallback_target,
                                    })
                                } else {
                                    lowered_arms.extend(ordered_arms.into_iter().map(|arm| {
                                        SupportedIntegerMatchArm {
                                            value: match arm.pattern {
                                                SupportedIntegerMatchPattern::Literal(value) => value,
                                                SupportedIntegerMatchPattern::CatchAll => unreachable!(
                                                    "non-dynamic integer match lowering should stop at the first unguarded catch-all arm"
                                                ),
                                            },
                                            target: arm.target,
                                        }
                                    }));
                                    Some(SupportedMatchLowering::Integer {
                                        arms: lowered_arms,
                                        fallback_target,
                                    })
                                }
                            } else {
                                None
                            }
                        }
                        Some(Ty::Builtin(BuiltinType::String)) => {
                            let mut lowered_arms = Vec::new();
                            let mut ordered_arms = Vec::new();
                            let mut fallback_target = *else_target;
                            let mut dynamic_guard_seen = false;
                            let mut supported = true;

                            for arm in arms {
                                let guard = match arm.guard {
                                    None => SupportedBoolGuard::Always,
                                    Some(guard) => match supported_bool_guard(
                                        self.input.hir,
                                        self.input.resolution,
                                        self.input.typeck,
                                        &self.signatures,
                                        body,
                                        &local_types,
                                        &immutable_place_aliases,
                                        scrutinee,
                                        arm.pattern,
                                        guard,
                                    ) {
                                        Some(SupportedBoolGuardAnalysis::Always) => {
                                            SupportedBoolGuard::Always
                                        }
                                        Some(SupportedBoolGuardAnalysis::Skip) => continue,
                                        Some(SupportedBoolGuardAnalysis::Dynamic(expr_id)) => {
                                            dynamic_guard_seen = true;
                                            SupportedBoolGuard::Dynamic(expr_id)
                                        }
                                        None => {
                                            supported = false;
                                            break;
                                        }
                                    },
                                };
                                match pattern_kind(self.input.hir, arm.pattern) {
                                    PatternKind::String(_) | PatternKind::Path(_) => {
                                        let Some(value) = supported_string_match_pattern(
                                            self.input.hir,
                                            self.input.resolution,
                                            arm.pattern,
                                        ) else {
                                            supported = false;
                                            break;
                                        };
                                        ordered_arms.push(SupportedGuardedStringMatchArm {
                                            pattern: SupportedStringMatchPattern::Literal(value),
                                            binding_local: None,
                                            guard,
                                            target: arm.target,
                                        });
                                    }
                                    PatternKind::Binding(local) => {
                                        if matches!(guard, SupportedBoolGuard::Always) {
                                            fallback_target = arm.target;
                                            break;
                                        }
                                        ordered_arms.push(SupportedGuardedStringMatchArm {
                                            pattern: SupportedStringMatchPattern::CatchAll,
                                            binding_local: Some(*local),
                                            guard,
                                            target: arm.target,
                                        });
                                    }
                                    PatternKind::Wildcard => {
                                        if matches!(guard, SupportedBoolGuard::Always) {
                                            fallback_target = arm.target;
                                            break;
                                        }
                                        ordered_arms.push(SupportedGuardedStringMatchArm {
                                            pattern: SupportedStringMatchPattern::CatchAll,
                                            binding_local: None,
                                            guard,
                                            target: arm.target,
                                        });
                                    }
                                    _ => {
                                        supported = false;
                                        break;
                                    }
                                }
                            }

                            if supported {
                                if dynamic_guard_seen {
                                    Some(SupportedMatchLowering::StringGuarded {
                                        arms: ordered_arms,
                                        fallback_target,
                                    })
                                } else {
                                    lowered_arms.extend(ordered_arms.into_iter().map(|arm| {
                                        SupportedStringMatchArm {
                                            value: match arm.pattern {
                                                SupportedStringMatchPattern::Literal(value) => value,
                                                SupportedStringMatchPattern::CatchAll => unreachable!(
                                                    "non-dynamic string match lowering should stop at the first unguarded catch-all arm"
                                                ),
                                            },
                                            target: arm.target,
                                        }
                                    }));
                                    Some(SupportedMatchLowering::String {
                                        arms: lowered_arms,
                                        fallback_target,
                                    })
                                }
                            } else {
                                None
                            }
                        }
                        Some(scrutinee_ty) => {
                            if matches!(
                                scrutinee_ty,
                                Ty::Item { item_id, .. }
                                    if matches!(&self.input.hir.item(item_id).kind, ItemKind::Enum(_))
                            ) {
                                let mut ordered_arms = Vec::new();
                                let mut fallback_target = *else_target;
                                let mut supported = true;

                                for arm in arms {
                                    let guard = match arm.guard {
                                        None => SupportedBoolGuard::Always,
                                        Some(guard) => match supported_bool_guard(
                                            self.input.hir,
                                            self.input.resolution,
                                            self.input.typeck,
                                            &self.signatures,
                                            body,
                                            &local_types,
                                            &immutable_place_aliases,
                                            scrutinee,
                                            arm.pattern,
                                            guard,
                                        ) {
                                            Some(SupportedBoolGuardAnalysis::Always) => {
                                                SupportedBoolGuard::Always
                                            }
                                            Some(SupportedBoolGuardAnalysis::Skip) => continue,
                                            Some(SupportedBoolGuardAnalysis::Dynamic(expr_id)) => {
                                                SupportedBoolGuard::Dynamic(expr_id)
                                            }
                                            None => {
                                                supported = false;
                                                break;
                                            }
                                        },
                                    };

                                    match pattern_kind(self.input.hir, arm.pattern) {
                                        PatternKind::Binding(_) | PatternKind::Wildcard => {
                                            if matches!(guard, SupportedBoolGuard::Always) {
                                                fallback_target = arm.target;
                                                break;
                                            }
                                            ordered_arms.push(SupportedEnumMatchArm {
                                                variant_index: None,
                                                nested_pattern: false,
                                                pattern: arm.pattern,
                                                guard,
                                                target: arm.target,
                                            });
                                        }
                                        PatternKind::Path(_)
                                        | PatternKind::TupleStruct { .. }
                                        | PatternKind::Struct { .. } => {
                                            // An enum arm only tests the variant tag,
                                            // so a literal nested in the payload would
                                            // silently never be compared. Keep those
                                            // rejected instead of matching every
                                            // payload of the variant.
                                            if !self.enum_payload_pattern_is_supported(arm.pattern)
                                            {
                                                supported = false;
                                                break;
                                            }
                                            let Some(variant_index) =
                                                enum_variant_index_for_pattern(
                                                    self.input.hir,
                                                    self.input.resolution,
                                                    &scrutinee_ty,
                                                    arm.pattern,
                                                )
                                            else {
                                                supported = false;
                                                break;
                                            };
                                            ordered_arms.push(SupportedEnumMatchArm {
                                                variant_index: Some(variant_index),
                                                nested_pattern: self
                                                    .enum_arm_tests_nested_variant(arm.pattern),
                                                pattern: arm.pattern,
                                                guard,
                                                target: arm.target,
                                            });
                                        }
                                        _ => {
                                            supported = false;
                                            break;
                                        }
                                    }
                                }

                                supported.then_some(SupportedMatchLowering::Enum {
                                    arms: ordered_arms,
                                    fallback_target,
                                })
                            } else {
                                let mut ordered_arms = Vec::new();
                                let mut fallback_target = *else_target;
                                let mut supported = true;

                                // Arms either destructure their scrutinee without testing
                                // anything (`GuardOnly`), or additionally compare
                                // literal sub-patterns (`Destructure`). The class is
                                // decided per arm and the first tested arm switches the
                                // whole match to `Destructure`.
                                let mut destructured_arms = Vec::new();
                                let mut test_seen = false;

                                for arm in arms {
                                    let guard = match arm.guard {
                                        None => SupportedBoolGuard::Always,
                                        Some(guard) => match supported_bool_guard(
                                            self.input.hir,
                                            self.input.resolution,
                                            self.input.typeck,
                                            &self.signatures,
                                            body,
                                            &local_types,
                                            &immutable_place_aliases,
                                            scrutinee,
                                            arm.pattern,
                                            guard,
                                        ) {
                                            Some(SupportedBoolGuardAnalysis::Always) => {
                                                SupportedBoolGuard::Always
                                            }
                                            Some(SupportedBoolGuardAnalysis::Skip) => continue,
                                            Some(SupportedBoolGuardAnalysis::Dynamic(expr_id)) => {
                                                SupportedBoolGuard::Dynamic(expr_id)
                                            }
                                            None => {
                                                supported = false;
                                                break;
                                            }
                                        },
                                    };

                                    let Some(tests) = self.match_destructure_pattern_tests(
                                        arm.pattern,
                                        &scrutinee_ty,
                                    ) else {
                                        supported = false;
                                        break;
                                    };
                                    test_seen |= tests;

                                    if matches!(guard, SupportedBoolGuard::Always) && !tests {
                                        fallback_target = arm.target;
                                        break;
                                    }
                                    ordered_arms.push(SupportedGuardOnlyMatchArm {
                                        pattern: arm.pattern,
                                        guard,
                                        target: arm.target,
                                    });
                                    destructured_arms.push(SupportedDestructureMatchArm {
                                        pattern: arm.pattern,
                                        guard,
                                        target: arm.target,
                                    });
                                }

                                supported.then_some(if test_seen {
                                    SupportedMatchLowering::Destructure {
                                        arms: destructured_arms,
                                        fallback_target,
                                    }
                                } else {
                                    SupportedMatchLowering::GuardOnly {
                                        arms: ordered_arms,
                                        fallback_target,
                                    }
                                })
                            }
                        }
                        None => None,
                    }) else {
                        diagnostics.push(unsupported(
                            block.terminator.span,
                            "LLVM IR backend foundation does not support `match` lowering yet",
                        ));
                        continue;
                    };

                    supported_matches.insert(block_id, match_lowering);
                }
                TerminatorKind::ForLoop {
                    iterable,
                    item_local,
                    is_await,
                    body_target,
                    ..
                } => {
                    let mut scratch = Vec::new();
                    let iterable_ty = self.infer_operand_type(
                        body,
                        iterable,
                        &local_types,
                        &async_task_handles,
                        &mut scratch,
                        block.terminator.span,
                    );
                    let unsupported_message = if *is_await {
                        "LLVM IR backend foundation does not support `for await` lowering yet"
                    } else {
                        "LLVM IR backend foundation does not support `for` lowering yet"
                    };
                    let Some((iterable_root, iterable_kind, element_ty, iterable_len)) =
                        (match (iterable, iterable_ty) {
                            (Operand::Place(iterable_place), Some(Ty::Array { element, len })) => {
                                known_array_len(&len).map(|len| {
                                    (
                                        SupportedForLoopIterableRoot::Place(iterable_place.clone()),
                                        SupportedForLoopIterableKind::Array,
                                        element.as_ref().clone(),
                                        len,
                                    )
                                })
                            }
                            (
                                Operand::Place(iterable_place),
                                Some(Ty::Builtin(BuiltinType::String)),
                            ) => {
                                Some((
                                    SupportedForLoopIterableRoot::Place(iterable_place.clone()),
                                    SupportedForLoopIterableKind::String,
                                    Ty::Builtin(BuiltinType::Int),
                                    // A `String` length is a runtime value, so the
                                    // lowering reads it from the value itself and
                                    // never uses this field.
                                    0,
                                ))
                            }
                            (
                                Operand::Constant(Constant::Item { item, .. }),
                                Some(Ty::Builtin(BuiltinType::String)),
                            ) if const_or_static_item_type(
                                self.input.hir,
                                self.input.resolution,
                                *item,
                            )
                            .is_some() =>
                            {
                                Some((
                                    SupportedForLoopIterableRoot::Item(*item),
                                    SupportedForLoopIterableKind::String,
                                    Ty::Builtin(BuiltinType::Int),
                                    // A `String` length is a runtime value, so the
                                    // lowering reads it from the value itself and
                                    // never uses this field.
                                    0,
                                ))
                            }
                            (
                                Operand::Constant(Constant::Import(path)),
                                Some(Ty::Builtin(BuiltinType::String)),
                            ) => local_item_for_import_path(self.input.hir, path).and_then(
                                |item_id| {
                                    const_or_static_item_type(
                                        self.input.hir,
                                        self.input.resolution,
                                        item_id,
                                    )
                                    .map(|_| {
                                        (
                                            SupportedForLoopIterableRoot::Item(item_id),
                                            SupportedForLoopIterableKind::String,
                                            Ty::Builtin(BuiltinType::Int),
                                            // A `String` length is a runtime value,
                                            // so the lowering reads it from the
                                            // value itself and never uses this field.
                                            0,
                                        )
                                    })
                                },
                            ),
                            (
                                Operand::Constant(constant @ Constant::String { .. }),
                                Some(Ty::Builtin(BuiltinType::String)),
                            ) => Some((
                                SupportedForLoopIterableRoot::Constant(constant.clone()),
                                SupportedForLoopIterableKind::String,
                                Ty::Builtin(BuiltinType::Int),
                                // A `String` length is a runtime value, so the
                                // lowering reads it from the value itself and
                                // never uses this field.
                                0,
                            )),
                            (Operand::Place(iterable_place), Some(Ty::Tuple(items)))
                                if !items.is_empty()
                                    && !items.iter().any(is_void_ty)
                                    && items.iter().skip(1).all(|item| {
                                        item.compatible_with(&items[0])
                                            && items[0].compatible_with(item)
                                    }) =>
                            {
                                Some((
                                    SupportedForLoopIterableRoot::Place(iterable_place.clone()),
                                    SupportedForLoopIterableKind::Tuple,
                                    items[0].clone(),
                                    items.len(),
                                ))
                            }
                            (
                                Operand::Constant(Constant::Item { item, .. }),
                                Some(Ty::Array { element, len }),
                            ) if const_or_static_item_type(
                                self.input.hir,
                                self.input.resolution,
                                *item,
                            )
                            .is_some() =>
                            {
                                known_array_len(&len).map(|len| {
                                    (
                                        SupportedForLoopIterableRoot::Item(*item),
                                        SupportedForLoopIterableKind::Array,
                                        element.as_ref().clone(),
                                        len,
                                    )
                                })
                            }
                            (
                                Operand::Constant(Constant::Item { item, .. }),
                                Some(Ty::Tuple(items)),
                            ) if const_or_static_item_type(
                                self.input.hir,
                                self.input.resolution,
                                *item,
                            )
                            .is_some()
                                && !items.is_empty()
                                && !items.iter().any(is_void_ty)
                                && items.iter().skip(1).all(|item| {
                                    item.compatible_with(&items[0])
                                        && items[0].compatible_with(item)
                                }) =>
                            {
                                Some((
                                    SupportedForLoopIterableRoot::Item(*item),
                                    SupportedForLoopIterableKind::Tuple,
                                    items[0].clone(),
                                    items.len(),
                                ))
                            }
                            (
                                Operand::Constant(Constant::Import(path)),
                                Some(Ty::Array { element, len }),
                            ) => local_item_for_import_path(self.input.hir, path).and_then(
                                |item_id| {
                                    const_or_static_item_type(
                                        self.input.hir,
                                        self.input.resolution,
                                        item_id,
                                    )
                                    .and_then(|_| {
                                        let len = known_array_len(&len)?;
                                        Some((
                                            SupportedForLoopIterableRoot::Item(item_id),
                                            SupportedForLoopIterableKind::Array,
                                            element.as_ref().clone(),
                                            len,
                                        ))
                                    })
                                },
                            ),
                            (Operand::Constant(Constant::Import(path)), Some(Ty::Tuple(items)))
                                if !items.is_empty()
                                    && !items.iter().any(is_void_ty)
                                    && items.iter().skip(1).all(|item| {
                                        item.compatible_with(&items[0])
                                            && items[0].compatible_with(item)
                                    }) =>
                            {
                                local_item_for_import_path(self.input.hir, path).and_then(
                                    |item_id| {
                                        const_or_static_item_type(
                                            self.input.hir,
                                            self.input.resolution,
                                            item_id,
                                        )
                                        .map(|_| {
                                            (
                                                SupportedForLoopIterableRoot::Item(item_id),
                                                SupportedForLoopIterableKind::Tuple,
                                                items[0].clone(),
                                                items.len(),
                                            )
                                        })
                                    },
                                )
                            }
                            _ => None,
                        })
                    else {
                        diagnostics.push(unsupported(block.terminator.span, unsupported_message));
                        continue;
                    };
                    if *is_await && matches!(&element_ty, Ty::TaskHandle(_)) {
                        if !self.has_runtime_hook(RuntimeHook::TaskAwait) {
                            diagnostics.push(unsupported(
                                block.terminator.span,
                                "LLVM IR backend foundation requires the `task-await` runtime hook before lowering task-backed `for await` loops",
                            ));
                            continue;
                        }
                        if !self.has_runtime_hook(RuntimeHook::TaskResultRelease) {
                            diagnostics.push(unsupported(
                                block.terminator.span,
                                "LLVM IR backend foundation requires the `task-result-release` runtime hook before lowering task-backed `for await` loops",
                            ));
                            continue;
                        }
                    }
                    let (item_ty, auto_await_task_elements) = if *is_await {
                        match &element_ty {
                            Ty::TaskHandle(result_ty) => ((**result_ty).clone(), true),
                            _ => (element_ty.clone(), false),
                        }
                    } else {
                        (element_ty.clone(), false)
                    };
                    seed_inferred_local_type(&mut local_types, *item_local, item_ty.clone());
                    supported_for_loops.insert(
                        block_id,
                        SupportedForLoopLowering {
                            iterable_root,
                            item_local: *item_local,
                            element_ty,
                            item_ty,
                            auto_await_task_elements,
                            iterable_kind,
                            iterable_len,
                            body_target: *body_target,
                        },
                    );
                }
                TerminatorKind::Question {
                    value,
                    success_variant,
                    success_local,
                    error_local,
                    ..
                } => {
                    let unsupported_message =
                        "LLVM IR backend foundation does not support `?` on this value yet";
                    let value_ty = self.infer_operand_type(
                        body,
                        value,
                        &local_types,
                        &async_task_handles,
                        &mut diagnostics,
                        block.terminator.span,
                    );
                    let Some(value_ty) = value_ty else {
                        diagnostics.push(unsupported(block.terminator.span, unsupported_message));
                        continue;
                    };
                    let Ok(enum_lowering) =
                        self.enum_lowering(&value_ty, block.terminator.span, "`?` value")
                    else {
                        diagnostics.push(unsupported(block.terminator.span, unsupported_message));
                        continue;
                    };
                    // The operator reads the success variant on one edge and the
                    // error variant on the other, so both locals are typed from the
                    // variant they receive.
                    let success_ty = enum_lowering
                        .variants
                        .get(*success_variant)
                        .and_then(|variant| variant.fields.first())
                        .map(|field| field.ty.clone());
                    let Some(success_ty) = success_ty else {
                        diagnostics.push(unsupported(block.terminator.span, unsupported_message));
                        continue;
                    };
                    seed_inferred_local_type(&mut local_types, *success_local, success_ty);
                    if let Some(error_local) = error_local {
                        let error_ty = enum_lowering
                            .variants
                            .iter()
                            .enumerate()
                            .find(|(index, _)| *index != *success_variant)
                            .and_then(|(_, variant)| variant.fields.first())
                            .map(|field| field.ty.clone());
                        match error_ty {
                            Some(error_ty) => {
                                seed_inferred_local_type(&mut local_types, *error_local, error_ty);
                            }
                            None => diagnostics
                                .push(unsupported(block.terminator.span, unsupported_message)),
                        }
                    }
                }
            }
        }

        let (direct_local_capturing_closures, ordinary_control_flow_capturing_closure_calls) = self
            .collect_supported_direct_local_capturing_closures(
                body,
                &local_types,
                &supported_matches,
                &mut diagnostics,
            );
        // 推断出来的本地类型可能还带着长度参数（比如 `[value; N]` 的类型）：
        // 这个函数体是按实例化渲染的，长度要在这里统一落成具体数字，后面的
        // 布局才能得到 `[3 x i64]` 这样的确定尺寸。
        for ty in local_types.values_mut() {
            *ty = crate::layout::substitute_generic_lengths(ty.clone(), &signature.lengths);
        }
        let should_validate_local_types = diagnostics.is_empty();
        for local_id in body.local_ids() {
            if async_task_handles.contains_key(&local_id) {
                continue;
            }
            let Some(ty) = local_types.get(&local_id) else {
                if diagnostics.is_empty() {
                    diagnostics.push(Diagnostic::error(format!(
                        "could not infer LLVM type for MIR local `{}`",
                        body.local(local_id).name
                    ))
                    .with_label(Label::new(body.local(local_id).span))
                    .with_note("this usually means the current MIR shape is not part of the P4 backend foundation support matrix"));
                }
                continue;
            };

            if !should_validate_local_types || is_void_ty(ty) {
                continue;
            }
            if let Err(error) = self.lower_llvm_type(ty, body.local(local_id).span, "local type") {
                diagnostics.push(error);
            }
        }

        if diagnostics.is_empty() {
            Ok(PreparedFunction {
                signature,
                body: body.clone(),
                local_types,
                async_task_handles,
                task_handle_place_aliases,
                supported_for_loops,
                supported_matches,
                param_binding_locals: Vec::new(),
                direct_local_capturing_closures,
                ordinary_control_flow_capturing_closure_calls,
            })
        } else {
            Err(dedupe_diagnostics(diagnostics))
        }
    }

    fn propagate_expected_temp_local_types(
        &self,
        body: &mir::MirBody,
        local_types: &mut HashMap<mir::LocalId, Ty>,
        async_task_handles: &HashMap<mir::LocalId, AsyncTaskHandleInfo>,
        substitutions: &BTreeMap<String, Ty>,
        lengths: &BTreeMap<String, usize>,
    ) {
        let max_passes = body.locals().len().max(1);
        for _ in 0..max_passes {
            let before = local_types.len();
            for block in body.blocks() {
                for statement_id in &block.statements {
                    let statement = body.statement(*statement_id);
                    self.propagate_expected_temp_types_from_statement(
                        body,
                        statement,
                        local_types,
                        async_task_handles,
                    );
                    self.propagate_inferred_local_types_from_statement(
                        body,
                        statement,
                        local_types,
                        async_task_handles,
                        substitutions,
                        lengths,
                    );
                }
            }
            if local_types.len() == before {
                break;
            }
        }
    }

    fn propagate_expected_temp_types_from_statement(
        &self,
        body: &mir::MirBody,
        statement: &mir::Statement,
        local_types: &mut HashMap<mir::LocalId, Ty>,
        async_task_handles: &HashMap<mir::LocalId, AsyncTaskHandleInfo>,
    ) {
        match &statement.kind {
            // 语句式 `go f(args);`：结果的 local 由运行时丢弃，但实参仍需按
            // 形参类型播种，和普通调用保持一致。
            StatementKind::TaskSpawnScope {
                callee,
                args,
                type_arguments,
                length_arguments,
                ..
            } => {
                self.seed_expected_temp_from_call_parts(
                    body,
                    callee,
                    args,
                    type_arguments,
                    length_arguments,
                    local_types,
                    async_task_handles,
                    statement.span,
                );
            }
            // 任务结果 local 的类型已在 `prepare_body` 里按句柄类型播种。
            StatementKind::TaskJoin { .. }
            | StatementKind::TaskCancel { .. }
            | StatementKind::TaskTryJoin { .. }
            | StatementKind::TaskDetach { .. }
            | StatementKind::TaskCheckCancelled { .. }
            | StatementKind::ScopeEnter { .. }
            | StatementKind::ScopeExit { .. } => {}
            StatementKind::Assign { place, value } => {
                let mut diagnostics = Vec::new();
                if let Some(expected_ty) = self.infer_place_type(
                    body,
                    place,
                    local_types,
                    async_task_handles,
                    &mut diagnostics,
                    statement.span,
                ) {
                    self.seed_expected_temp_from_rvalue(body, value, &expected_ty, local_types);
                }
                self.seed_expected_temp_from_call_args(
                    body,
                    value,
                    local_types,
                    async_task_handles,
                    statement.span,
                );
            }
            StatementKind::BindPattern {
                pattern, source, ..
            } => {
                if let Some(expected_ty) = self
                    .binding_local_for_pattern(body, *pattern)
                    .and_then(|binding_local| local_types.get(&binding_local).cloned())
                {
                    self.seed_expected_temp_from_operand(body, source, &expected_ty, local_types);
                }
            }
            StatementKind::Eval { value } => {
                self.seed_expected_temp_from_call_args(
                    body,
                    value,
                    local_types,
                    async_task_handles,
                    statement.span,
                );
            }
            StatementKind::StorageLive { .. }
            | StatementKind::StorageDead { .. }
            | StatementKind::RegisterCleanup { .. }
            | StatementKind::RunCleanup { .. } => {}
        }
    }

    fn propagate_inferred_local_types_from_statement(
        &self,
        body: &mir::MirBody,
        statement: &mir::Statement,
        local_types: &mut HashMap<mir::LocalId, Ty>,
        async_task_handles: &HashMap<mir::LocalId, AsyncTaskHandleInfo>,
        substitutions: &BTreeMap<String, Ty>,
        lengths: &BTreeMap<String, usize>,
    ) {
        match &statement.kind {
            // 调度语句不产生需要从 rvalue 反推类型的 temp。
            StatementKind::TaskSpawnScope { .. }
            | StatementKind::TaskJoin { .. }
            | StatementKind::TaskCancel { .. }
            | StatementKind::TaskTryJoin { .. }
            | StatementKind::TaskDetach { .. }
            | StatementKind::TaskCheckCancelled { .. }
            | StatementKind::ScopeEnter { .. }
            | StatementKind::ScopeExit { .. } => {}
            StatementKind::Assign { place, value } => {
                let mut scratch = Vec::new();
                let expected_ty = self.assignment_place_type(
                    body,
                    place,
                    local_types,
                    async_task_handles,
                    statement.span,
                    &mut scratch,
                );
                let mut infer = TypeInferenceContext {
                    body,
                    local_types,
                    async_task_handles,
                    substitutions,
                    lengths,
                    diagnostics: &mut scratch,
                };
                if let Some(ty) =
                    self.infer_rvalue_type(value, expected_ty.as_ref(), &mut infer, statement.span)
                {
                    if place.projections.is_empty() {
                        seed_inferred_local_type(local_types, place.base, ty);
                    }
                }
            }
            StatementKind::BindPattern {
                pattern, source, ..
            } => {
                let mut scratch = Vec::new();
                let source_ty = self.infer_operand_type(
                    body,
                    source,
                    local_types,
                    async_task_handles,
                    &mut scratch,
                    statement.span,
                );
                if let (Some(binding_local), Some(source_ty)) =
                    (self.binding_local_for_pattern(body, *pattern), source_ty)
                {
                    seed_inferred_local_type(local_types, binding_local, source_ty);
                }
            }
            StatementKind::Eval { .. }
            | StatementKind::StorageLive { .. }
            | StatementKind::StorageDead { .. }
            | StatementKind::RegisterCleanup { .. }
            | StatementKind::RunCleanup { .. } => {}
        }
    }

    fn seed_expected_temp_from_rvalue(
        &self,
        body: &mir::MirBody,
        value: &Rvalue,
        expected_ty: &Ty,
        local_types: &mut HashMap<mir::LocalId, Ty>,
    ) {
        match value {
            // `Task[T]` 不是可以从上下文期望类型播种的 temp 来源。
            Rvalue::TaskSpawn { .. } => {}
            Rvalue::Use(operand) => {
                self.seed_expected_temp_from_operand(body, operand, expected_ty, local_types);
            }
            Rvalue::Question(operand) => {
                self.seed_expected_temp_from_operand(body, operand, expected_ty, local_types);
            }
            Rvalue::Tuple(items) => {
                self.seed_expected_temp_from_tuple_items(body, items, expected_ty, local_types);
            }
            Rvalue::Array(items) => {
                self.seed_expected_temp_from_array_items(body, items, expected_ty, local_types);
            }
            Rvalue::RepeatArray { value, .. } => {
                if let Ty::Array { element, .. } = expected_ty {
                    self.seed_expected_temp_from_operand(body, value, element, local_types);
                }
            }
            Rvalue::AggregateTupleStruct { .. } => {}
            Rvalue::AggregateStruct { fields, .. } => {
                self.seed_expected_temp_from_struct_fields(body, fields, expected_ty, local_types);
            }
            Rvalue::Call { .. }
            | Rvalue::Binary { .. }
            | Rvalue::StringConcat { .. }
            | Rvalue::Unary { .. }
            | Rvalue::Cast { .. }
            | Rvalue::Closure { .. }
            | Rvalue::SizeOf { .. }
            | Rvalue::OpaqueExpr(_) => {}
        }
    }

    fn seed_expected_temp_from_call_args(
        &self,
        body: &mir::MirBody,
        value: &Rvalue,
        local_types: &mut HashMap<mir::LocalId, Ty>,
        async_task_handles: &HashMap<mir::LocalId, AsyncTaskHandleInfo>,
        span: Span,
    ) {
        // 普通调用与句柄式 `go` 共享同一套实参求值：两者的实参 temp 都要按
        // 目标函数形参类型提前播种，才能让空数组字面量等需要期望类型的
        // 操作数在 MIR 里拿到具体类型。
        let (callee, args, type_arguments, length_arguments) = match value {
            Rvalue::Call {
                callee,
                args,
                type_arguments,
                length_arguments,
            } => (callee, args, type_arguments, length_arguments),
            Rvalue::TaskSpawn {
                callee,
                args,
                type_arguments,
                length_arguments,
                ..
            } => (callee, args, type_arguments, length_arguments),
            _ => return,
        };
        self.seed_expected_temp_from_call_parts(
            body,
            callee,
            args,
            type_arguments,
            length_arguments,
            local_types,
            async_task_handles,
            span,
        );
    }

    /// 按「callee + 实参列表」把形参类型播种到实参 temp local 上。
    fn seed_expected_temp_from_call_parts(
        &self,
        body: &mir::MirBody,
        callee: &Operand,
        args: &[mir::CallArgument],
        type_arguments: &[Ty],
        length_arguments: &[ql_typeck::TyArrayLen],
        local_types: &mut HashMap<mir::LocalId, Ty>,
        async_task_handles: &HashMap<mir::LocalId, AsyncTaskHandleInfo>,
        span: Span,
    ) {
        if let Some(function) = self.resolve_direct_callee_function(callee)
            && let Some(signature) =
                self.signature_for_call(&function, type_arguments, length_arguments, || None, None)
            && let Some(ordered_args) = self.ordered_call_args(args, signature)
        {
            for (arg, param) in ordered_args.into_iter().zip(signature.params.iter()) {
                self.seed_expected_temp_from_operand(body, &arg.value, &param.ty, local_types);
            }
            return;
        }

        let mut diagnostics = Vec::new();
        let Some(callee_ty) = self.infer_operand_type(
            body,
            callee,
            local_types,
            async_task_handles,
            &mut diagnostics,
            span,
        ) else {
            return;
        };
        let Ty::Callable { params, .. } = callee_ty else {
            return;
        };
        if args.iter().any(|arg| arg.name.is_some()) || args.len() != params.len() {
            return;
        }

        for (arg, param_ty) in args.iter().zip(params.iter()) {
            self.seed_expected_temp_from_operand(body, &arg.value, param_ty, local_types);
        }
    }
}
