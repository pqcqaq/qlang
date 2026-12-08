//! `FunctionRenderer`: per-function body rendering into textual LLVM IR.

use crate::legacy_hooks::RuntimeHook;
use ql_ast::{BinaryOp, UnaryOp};
use ql_hir::{self as hir};
use ql_hir::{FunctionRef, ItemId, ItemKind, PatternKind};
use ql_mir::{self as mir};
use ql_mir::{Constant, LocalOrigin, Operand, Place, Rvalue, StatementKind, TerminatorKind};
use ql_resolve::{BuiltinType, ValueResolution};
use ql_span::Span;
use ql_typeck::{Ty, TyArrayLen, lower_type};
use std::collections::{HashMap, HashSet};
use std::fmt::Write;

use crate::abi::{
    align_to, const_or_static_item_type, for_await_index_slot_name, for_await_len_slot_name,
    llvm_callable_aggregate_ty, llvm_string_aggregate_ty,
};
use crate::analysis::{
    callable_elided_block_tail_expr, cleanup_bound_capturing_closure_value_for_expr,
    cleanup_capturing_closure_assignment, cleanup_capturing_closure_binding_requires_runtime_eval,
    cleanup_direct_capturing_closure_callee_expr,
    cleanup_supported_capturing_closure_callee_closure,
    cleanup_supported_shared_local_if_capturing_closure_binding,
    cleanup_supported_shared_local_match_capturing_closure_binding,
    direct_local_capturing_closure_for_expr, guard_call_arg_expr, guard_direct_callee_function,
    guard_expr_place_with_ty, guard_literal_int, guard_literal_source_expr, guard_method_callee,
    local_item_for_import_binding, local_item_for_import_path, mir_local_for_hir_local,
    ordered_guard_call_args, ordered_guard_call_args_with_params, pattern_kind,
    runtime_task_backed_item_value, runtime_task_iterable_item_value, supported_bool_match_pattern,
    supported_direct_local_capturing_closure_callee_closure, supported_integer_match_pattern,
};
use crate::emitter::{ModuleEmitter, ql_scope_slot_name};
use crate::layout::{
    AsyncTaskHandleInfo, AsyncTaskResultLayout, CallableEnvField, EnumLowering,
    EnumVariantLowering, FunctionSignature, LoweredValue, PreparedFunction, ResolvedProjectionStep,
    StringLiteralKey, callable_thunk_llvm_name, callable_ty_from_signature, cleanup_call_result_ty,
    closure_llvm_name,
};
use crate::literals::llvm_integer_literal;
use crate::naming::{
    arithmetic_opcode, backend_value_compatible, bitwise_opcode, bool_match_dispatch_block_name,
    bool_match_guard_block_name, compare_opcode, for_await_setup_block_name,
    for_await_tuple_check_block_name, for_await_tuple_item_block_name, for_iterable_slot_name,
    integer_cast_opcode, integer_llvm_bit_width, integer_match_dispatch_block_name,
    integer_match_guard_block_name, integer_ty_is_signed, is_comparable_ty, is_float_ty,
    is_integer_ty, is_pointer_ty, is_scalar_equality_ty, is_void_ty, llvm_place_name,
    llvm_slot_name, question_payload_block_name, signed_integer_min_literal,
    transparent_backend_value_ty, void_ty,
};
mod guards;

use crate::shapes::{
    CleanupCapturingClosureBinding, CleanupCapturingClosureBindingValue,
    CleanupDirectCapturingClosureExpr, GuardBindingValue, SupportedBoolGuard,
    SupportedBoolMatchPattern, SupportedCleanupSharedLocalIfBinding,
    SupportedCleanupSharedLocalMatchBinding, SupportedForLoopIterableKind,
    SupportedForLoopIterableRoot, SupportedForLoopLowering, SupportedIntegerMatchPattern,
    SupportedMatchLowering, SupportedOrdinaryCapturingClosureCall, SupportedStringMatchPattern,
    cleanup_for_iterable_shape, known_array_len,
};

/// One ? terminator, as the renderer needs it.
pub(crate) struct QuestionRendering<'a> {
    pub(crate) value: &'a Operand,
    pub(crate) success_variant: usize,
    pub(crate) success_local: mir::LocalId,
    pub(crate) error_variant: Option<usize>,
    pub(crate) error_local: Option<mir::LocalId>,
    pub(crate) success_target: mir::BasicBlockId,
    pub(crate) error_target: mir::BasicBlockId,
    pub(crate) span: Span,
}

pub(crate) struct FunctionRenderer<'a, 'b> {
    pub(crate) emitter: &'a ModuleEmitter<'b>,
    pub(crate) body: &'a mir::MirBody,
    pub(crate) prepared: &'a PreparedFunction,
    pub(crate) next_temp: usize,
    pub(crate) cleanup_loop_labels: Vec<CleanupLoopLabels>,
    pub(crate) cleanup_path_open: bool,
    pub(crate) cleanup_bindings: Vec<GuardBindingValue>,
    pub(crate) cleanup_capturing_closure_bindings: Vec<CleanupCapturingClosureBinding>,
}

pub(crate) struct CleanupLoopLabels {
    continue_label: String,
    break_label: String,
}

/// `go` 调用点装进任务环境（env 缓冲）的一个实参。
struct TaskEnvArg {
    /// LLVM 类型，用于 `store` / `load` 与 thunk 内调用目标。
    llvm_ty: String,
    /// 在当前纤程里已经求值出来的 SSA 值（或按引用传入的指针）。
    repr: String,
    size: u64,
    align: u64,
}

/// `render_task_spawn` 的入参集合：`go` 调用点的实参、类型实参与结果信息。
/// 打包成结构体是为了让 spawn 降级函数的参数保持可读（否则会超过 7 个）。
struct TaskSpawnLowering<'a> {
    callee: &'a Operand,
    args: &'a [mir::CallArgument],
    type_arguments: &'a [Ty],
    length_arguments: &'a [TyArrayLen],
    result_ty: &'a Ty,
    attach_to_scope: bool,
    span: Span,
}

/// Address of a value the MIR does not name as a place.
///
/// Enum payload fields are reached through the variant tag and a pointer into
/// the payload storage, never through a MIR projection, so their drop glue
/// walks pointers instead of places.
struct ValueSlot {
    ptr: String,
    llvm_ty: String,
    ty: Ty,
}

impl<'a, 'b> FunctionRenderer<'a, 'b> {
    fn cleanup_binding(&self, local: hir::LocalId) -> Option<&LoweredValue> {
        self.cleanup_bindings
            .iter()
            .rev()
            .find(|binding| binding.local == local)
            .map(|binding| &binding.value)
    }

    fn materialize_cleanup_binding_root(
        &mut self,
        output: &mut String,
        local: hir::LocalId,
    ) -> Option<(String, Ty)> {
        let value = self.cleanup_binding(local)?.clone();
        let slot = self.fresh_temp();
        let _ = writeln!(output, "  {slot} = alloca {}", value.llvm_ty);
        let _ = writeln!(
            output,
            "  store {} {}, ptr {slot}",
            value.llvm_ty, value.repr
        );
        Some((slot, value.ty))
    }

    pub(crate) fn render_statement(
        &mut self,
        output: &mut String,
        block_id: mir::BasicBlockId,
        statement: &mir::Statement,
    ) {
        match &statement.kind {
            StatementKind::Assign { place, value } => {
                let expected_ty = self.prepared_place_type(place, statement.span);
                let target_is_void = expected_ty.as_ref().is_some_and(is_void_ty);
                if let Some(rendered) = self.render_rvalue(
                    output,
                    block_id,
                    value,
                    expected_ty.as_ref(),
                    statement.span,
                ) && !target_is_void
                    && !is_void_ty(&rendered.ty)
                {
                    let target_ptr = self.store_target_pointer(output, place, statement.span);
                    let _ = writeln!(
                        output,
                        "  store {} {}, ptr {}",
                        rendered.llvm_ty, rendered.repr, target_ptr
                    );
                }
            }
            StatementKind::BindPattern {
                pattern, source, ..
            } => match pattern_kind(self.emitter.input.hir, *pattern) {
                PatternKind::Binding(_)
                | PatternKind::Tuple(_)
                | PatternKind::Array(_)
                | PatternKind::TupleStruct { .. }
                | PatternKind::Struct { .. } => {
                    let rendered = self.render_operand(output, source, statement.span);
                    self.bind_pattern_value(output, *pattern, rendered, statement.span);
                }
                PatternKind::Path(_)
                | PatternKind::Integer(_)
                | PatternKind::String(_)
                | PatternKind::Bool(_)
                | PatternKind::Wildcard => {}
                _ => panic!("prepared patterns should only contain supported bind patterns"),
            },
            StatementKind::Eval { value } => {
                let _ = self.render_rvalue(output, block_id, value, None, statement.span);
            }
            StatementKind::StorageLive { .. } | StatementKind::StorageDead { .. } => {}
            StatementKind::RegisterCleanup { .. } => {}
            StatementKind::RunCleanup { cleanup } => {
                self.render_cleanup_action(output, *cleanup, statement.span);
            }
            StatementKind::TaskSpawnScope {
                callee,
                args,
                type_arguments,
                length_arguments,
                result_ty,
            } => {
                let spawned = self.render_task_spawn(
                    output,
                    TaskSpawnLowering {
                        callee,
                        args,
                        type_arguments,
                        length_arguments,
                        result_ty,
                        attach_to_scope: true,
                        span: statement.span,
                    },
                );
                debug_assert!(spawned.is_none(), "scope spawn produces no handle value");
            }
            StatementKind::TaskJoin { task, result } => {
                let task = self.render_operand(output, task, statement.span);
                let joined = self.fresh_temp();
                let _ = writeln!(
                    output,
                    "  {joined} = call ptr @qlrt_task_join(ptr {})",
                    task.repr
                );
                self.emitter.mark_qlrt_symbol("qlrt_task_join");
                if let Some(place) = result
                    && let Some(ty) = self.prepared_place_type(place, statement.span)
                    && !is_void_ty(&ty)
                {
                    let llvm_ty = self
                        .emitter
                        .lower_llvm_type(&ty, statement.span, "`go` result")
                        .expect("prepared `go` results should have a supported type");
                    let value = self.fresh_temp();
                    let _ = writeln!(output, "  {value} = load {llvm_ty}, ptr {joined}");
                    let target = self.store_target_pointer(output, place, statement.span);
                    let _ = writeln!(output, "  store {llvm_ty} {value}, ptr {target}");
                }
                // ABI 的 join 只交回结果缓冲，不释放任务；affine 句柄在这里
                // 被消费，所以紧接着 free。
                let _ = writeln!(output, "  call void @qlrt_task_free(ptr {})", task.repr);
                self.emitter.mark_qlrt_symbol("qlrt_task_free");
            }
            StatementKind::TaskCancel { task } => {
                let task = self.render_operand(output, task, statement.span);
                let _ = writeln!(output, "  call void @qlrt_task_cancel(ptr {})", task.repr);
                self.emitter.mark_qlrt_symbol("qlrt_task_cancel");
                // 规范 A-03：cancel 只置标志，随后把任务交给运行时收尾。
                let _ = writeln!(output, "  call void @qlrt_task_detach(ptr {})", task.repr);
                self.emitter.mark_qlrt_symbol("qlrt_task_detach");
            }
            StatementKind::TaskTryJoin { task, ready, .. } => {
                let task = self.render_operand(output, task, statement.span);
                let ready_value = self.fresh_temp();
                let _ = writeln!(
                    output,
                    "  {ready_value} = call i1 @qlrt_task_try_join(ptr {})",
                    task.repr
                );
                self.emitter.mark_qlrt_symbol("qlrt_task_try_join");
                let target = self.store_target_pointer(output, ready, statement.span);
                let _ = writeln!(output, "  store i1 {ready_value}, ptr {target}");
            }
            StatementKind::TaskDetach { task } => {
                let task = self.render_operand(output, task, statement.span);
                let _ = writeln!(output, "  call void @qlrt_task_detach(ptr {})", task.repr);
                self.emitter.mark_qlrt_symbol("qlrt_task_detach");
            }
            StatementKind::TaskCheckCancelled { task, result } => {
                let task = self.render_operand(output, task, statement.span);
                let cancelled = self.fresh_temp();
                let _ = writeln!(
                    output,
                    "  {cancelled} = call i1 @qlrt_task_cancelled(ptr {})",
                    task.repr
                );
                self.emitter.mark_qlrt_symbol("qlrt_task_cancelled");
                let target = self.store_target_pointer(output, result, statement.span);
                let _ = writeln!(output, "  store i1 {cancelled}, ptr {target}");
            }
            StatementKind::ScopeEnter { scope } => {
                let entered = self.fresh_temp();
                let _ = writeln!(output, "  {entered} = call ptr @qlrt_scope_enter()");
                let slot = ql_scope_slot_name(*scope);
                let _ = writeln!(output, "  store ptr {entered}, ptr {slot}");
                self.emitter.mark_qlrt_symbol("qlrt_scope_enter");
            }
            StatementKind::ScopeExit { scope } => {
                let slot = ql_scope_slot_name(*scope);
                let scope_ptr = self.fresh_temp();
                let _ = writeln!(output, "  {scope_ptr} = load ptr, ptr {slot}");
                let _ = writeln!(output, "  call void @qlrt_scope_exit(ptr {scope_ptr})");
                self.emitter.mark_qlrt_symbol("qlrt_scope_exit");
            }
        }
    }

    /// 把一个 `go` 调用点降级成纤维任务。
    ///
    /// 先在当前纤维里按源码顺序求值实参、装进 env 缓冲，再把 thunk
    /// （从 env 载入实参 → 调用目标 → 把结果写进 out）交给运行时。
    /// `attach_to_scope` 为真时对应语句形式 `go f(args);`：任务挂在最近的
    /// nursery 上，结果由 `qlrt_scope_exit` 统一回收，这里不返回句柄。
    fn render_task_spawn(
        &mut self,
        output: &mut String,
        request: TaskSpawnLowering<'_>,
    ) -> Option<LoweredValue> {
        let TaskSpawnLowering {
            callee,
            args,
            type_arguments,
            length_arguments,
            result_ty,
            attach_to_scope,
            span,
        } = request;
        // S2：`go` 的 callee 也可以是 callable 值（`go (move () => …)()`，或
        // `go f()` 里的 `f: fn(…)`）。callable 由代码指针 + 闭包环境指针组成，
        // 这里把整个 callable 连同实参复制进任务 env；thunk 从 env 取出
        // callable，按值调用约定（env-first）发起调用，并在任务结束时释放
        // 闭包环境（每个任务恰好一次）。运行时 ABI 不变。
        if let mir::Operand::Place(place) = callee
            && let Some(Ty::Callable { params, ret }) = self.prepared_place_type(place, span)
        {
            return self.render_callable_task_spawn(
                output,
                callee,
                args,
                &params,
                &ret,
                result_ty,
                attach_to_scope,
                span,
            );
        }
        let Some(function) = self.emitter.resolve_direct_callee_function(callee) else {
            self.emitter
                .report_renderer_diagnostic(crate::naming::unsupported(
                    span,
                    "the LLVM IR backend only lowers `go` for direct calls to named functions",
                ));
            return None;
        };
        // `go` 里的 bound 方法调用同样按 receiver 的具体类型静态派发，
        // 与普通调用保持一致（RFC §5）。
        let function = if matches!(function, FunctionRef::TraitMethod { .. }) {
            let receiver_ty = args.first().and_then(|receiver| match &receiver.value {
                mir::Operand::Place(place) => self.prepared_place_type(place, span),
                _ => None,
            });
            self.emitter
                .resolve_bound_callee(function, receiver_ty.as_ref())
        } else {
            function
        };
        let type_arguments = type_arguments
            .iter()
            .map(|argument| {
                crate::layout::substitute_generic_names(
                    argument,
                    &self.prepared.signature.substitutions,
                )
            })
            .collect::<Vec<_>>();
        let length_arguments = length_arguments
            .iter()
            .map(|argument| {
                crate::layout::specialize_length_argument(
                    argument,
                    &self.prepared.signature.lengths,
                )
            })
            .collect::<Vec<_>>();
        let Some(signature) = self.emitter.signature_for_call(
            &function,
            &type_arguments,
            &length_arguments,
            || None,
            None,
        ) else {
            self.emitter
                .report_renderer_diagnostic(crate::naming::unsupported(
                    span,
                    "the LLVM IR backend could not pick an instantiation for this `go` call",
                ));
            return None;
        };
        if signature.is_async {
            self.emitter
                .report_renderer_diagnostic(crate::naming::unsupported(
                    span,
                    "`go` cannot start an `async fn` as a fiber task yet",
                ));
            return None;
        }
        let Some(ordered_args) = self.emitter.ordered_call_args(args, signature) else {
            self.emitter.report_renderer_diagnostic(crate::naming::unsupported(
                span,
                "the LLVM IR backend could not map this `go` call's arguments to its parameters",
            ));
            return None;
        };
        // E-01：`go` 是立即入队，不是同步调用；实参因此在 spawn 之前按源码
        // 顺序在当前纤维里求值一次。
        let mut rendered_args = Vec::with_capacity(ordered_args.len());
        for (index, arg) in ordered_args.iter().enumerate() {
            let by_reference = signature
                .params
                .get(index)
                .is_some_and(|param| param.by_reference);
            if by_reference {
                let Operand::Place(place) = &arg.value else {
                    self.emitter
                        .report_renderer_diagnostic(crate::naming::unsupported(
                            span,
                            "`go` by-reference parameters should lower to places",
                        ));
                    return None;
                };
                let (ptr, _) = self.render_place_pointer(output, place, span);
                rendered_args.push(TaskEnvArg {
                    llvm_ty: "ptr".to_owned(),
                    repr: ptr,
                    size: 8,
                    align: 8,
                });
                continue;
            }
            let value = self.render_operand(output, &arg.value, span);
            if is_void_ty(&value.ty) {
                // 零大小实参在 LLVM 调用约定里没有稳定的传值形式；不支持
                // 就显式报错，绝不生成半截 IR。
                self.emitter
                    .report_renderer_diagnostic(crate::naming::unsupported(
                        span,
                        "`go` does not support unit-typed arguments yet",
                    ));
                return None;
            }
            let layout = match self
                .emitter
                .loadable_abi_layout(&value.ty, span, "`go` argument")
            {
                Ok(layout) => layout,
                Err(diagnostic) => {
                    self.emitter.report_renderer_diagnostic(diagnostic);
                    return None;
                }
            };
            rendered_args.push(TaskEnvArg {
                llvm_ty: value.llvm_ty,
                repr: value.repr,
                size: layout.size,
                align: layout.align.max(1),
            });
        }
        // 实参装进 byte 缓冲（运行时把它拷进 fiber 帧），偏移按 ABI 对齐。
        let mut offset = 0u64;
        let mut env_align = 1u64;
        let mut env_slots = Vec::with_capacity(rendered_args.len());
        for arg in rendered_args {
            let align = arg.align.max(1);
            let size = arg.size;
            offset = align_to(offset, align);
            env_align = env_align.max(align);
            env_slots.push((offset, arg));
            offset += size;
        }
        let env_size = align_to(offset, env_align).max(1);
        // 结果缓冲大小由静态结果类型决定；unit 结果不需要 out 缓冲。
        let result_void = is_void_ty(&signature.return_ty);
        let (out_size, out_align) = if result_void {
            (0u64, 1u64)
        } else {
            match self
                .emitter
                .loadable_abi_layout(&signature.return_ty, span, "`go` result")
            {
                Ok(layout) => (layout.size.max(1), layout.align.max(1)),
                Err(diagnostic) => {
                    self.emitter.report_renderer_diagnostic(diagnostic);
                    return None;
                }
            }
        };
        let env_slot = self.fresh_temp();
        let _ = writeln!(
            output,
            "  {env_slot} = alloca [{env_size} x i8], align {env_align}"
        );
        for (slot_offset, arg) in &env_slots {
            if arg.size == 0 {
                continue;
            }
            let slot = self.fresh_temp();
            let _ = writeln!(
                output,
                "  {slot} = getelementptr i8, ptr {env_slot}, i64 {slot_offset}"
            );
            let _ = writeln!(
                output,
                "  store {} {}, ptr {slot}, align {}",
                arg.llvm_ty, arg.repr, arg.align
            );
        }
        // thunk：从 env 逐字段载入实参，调用目标，再把结果写进 out。
        let callee_llvm_name = signature.llvm_name.clone();
        let return_llvm_ty = signature.return_llvm_ty.clone();
        let mut thunk_key = callee_llvm_name.clone();
        for (_, arg) in &env_slots {
            thunk_key.push('|');
            thunk_key.push_str(&arg.llvm_ty);
        }
        thunk_key.push_str("->");
        thunk_key.push_str(&return_llvm_ty);
        let thunk_name = self
            .emitter
            .concurrency_thunk(&thunk_key, &callee_llvm_name, |name| {
                let mut thunk = String::new();
                let _ = writeln!(thunk, "define internal void @{name}(ptr %env, ptr %out) {{");
                thunk.push_str("entry:\n");
                let mut loaded_args = Vec::with_capacity(env_slots.len());
                for (index, (slot_offset, arg)) in env_slots.iter().enumerate() {
                    let slot = format!("%env_arg{index}");
                    let value = format!("%arg{index}");
                    let _ = writeln!(
                        thunk,
                        "  {slot} = getelementptr i8, ptr %env, i64 {slot_offset}"
                    );
                    let _ = writeln!(
                        thunk,
                        "  {value} = load {}, ptr {slot}, align {}",
                        arg.llvm_ty, arg.align
                    );
                    loaded_args.push(format!("{} {value}", arg.llvm_ty));
                }
                let loaded_args = loaded_args.join(", ");
                if result_void {
                    let _ = writeln!(thunk, "  call void @{callee_llvm_name}({loaded_args})");
                } else {
                    let _ = writeln!(
                        thunk,
                        "  %result = call {return_llvm_ty} @{callee_llvm_name}({loaded_args})"
                    );
                    let _ = writeln!(
                        thunk,
                        "  store {return_llvm_ty} %result, ptr %out, align {out_align}"
                    );
                }
                thunk.push_str("  ret void\n}\n");
                thunk
            });
        // ABI v1.3：三个 `usize` 参数固定按平台 ABI 字宽（当前恒为 i64）声明，
        // 值本身仍是 64 位槽，所以调用点不需要插 trunc/zext。
        let word = self.emitter.input.platform.abi_word_ty();
        if attach_to_scope {
            let _ = writeln!(
                output,
                "  call ptr @qlrt_scope_spawn(ptr @{thunk_name}, ptr {env_slot}, {word} {env_size}, {word} {out_size}, {word} 0)"
            );
            self.emitter.mark_qlrt_symbol("qlrt_scope_spawn");
            None
        } else {
            let task = self.fresh_temp();
            let _ = writeln!(
                output,
                "  {task} = call ptr @qlrt_task_spawn(ptr @{thunk_name}, ptr {env_slot}, {word} {env_size}, {word} {out_size}, {word} 0)"
            );
            self.emitter.mark_qlrt_symbol("qlrt_task_spawn");
            Some(LoweredValue {
                ty: Ty::TaskHandle(Box::new(result_ty.clone())),
                llvm_ty: "ptr".to_owned(),
                repr: task,
            })
        }
    }

    /// S2：把 `go` 一个 callable 值的调用降级成纤维任务。
    ///
    /// callable 的运行时表示是 `{ ptr code, ptr env }`（P2a 调用约定：被调用
    /// 者第一个参数是闭包环境指针）。任务 env 的布局是：callable 本体占前
    /// 16 字节（align 8），随后是实参按各自 ABI 对齐的槽位。thunk 从 env
    /// 载入 callable 与实参，用 `call {ret} %code(ptr %closure_env, args...)`
    /// 发起调用，调用返回后释放闭包环境，最后把结果写进 out。运行时
    /// `qlrt_task_spawn` / `qlrt_scope_spawn` 的 ABI 不变。
    fn render_callable_task_spawn(
        &mut self,
        output: &mut String,
        callee: &mir::Operand,
        args: &[mir::CallArgument],
        params: &[Ty],
        ret: &Ty,
        result_ty: &Ty,
        attach_to_scope: bool,
        span: Span,
    ) -> Option<LoweredValue> {
        if args.iter().any(|arg| arg.name.is_some()) || args.len() != params.len() {
            self.emitter.report_renderer_diagnostic(crate::naming::unsupported(
                span,
                "`go` on a callable value requires positional arguments matching its parameters",
            ));
            return None;
        }
        let return_llvm_ty = match self
            .emitter
            .lower_llvm_type(ret, span, "`go` closure result")
        {
            Ok(return_llvm_ty) => return_llvm_ty,
            Err(diagnostic) => {
                self.emitter.report_renderer_diagnostic(diagnostic);
                return None;
            }
        };
        // E-01：`go` 立即入队而不是同步调用，callable 与实参因此在 spawn 之前
        // 在当前纤维里按源码顺序求值一次，再复制进任务 env（E-04）。
        let callable = self.render_operand(output, callee, span);
        let mut rendered_args = Vec::with_capacity(args.len());
        for arg in args {
            let value = self.render_operand(output, &arg.value, span);
            if is_void_ty(&value.ty) {
                self.emitter
                    .report_renderer_diagnostic(crate::naming::unsupported(
                        span,
                        "`go` does not support unit-typed arguments yet",
                    ));
                return None;
            }
            let layout =
                match self
                    .emitter
                    .loadable_abi_layout(&value.ty, span, "`go` closure argument")
                {
                    Ok(layout) => layout,
                    Err(diagnostic) => {
                        self.emitter.report_renderer_diagnostic(diagnostic);
                        return None;
                    }
                };
            rendered_args.push(TaskEnvArg {
                llvm_ty: value.llvm_ty,
                repr: value.repr,
                size: layout.size,
                align: layout.align.max(1),
            });
        }
        // callable 本体（16B）在偏移 0；实参槽位按 ABI 对齐跟在后面。
        let callable_ty = llvm_callable_aggregate_ty();
        let callable_size = 16u64;
        let callable_align = 8u64;
        let mut offset = callable_size;
        let mut env_align = callable_align;
        let mut env_slots = Vec::with_capacity(rendered_args.len());
        for arg in rendered_args {
            let align = arg.align.max(1);
            let size = arg.size;
            offset = align_to(offset, align);
            env_align = env_align.max(align);
            env_slots.push((offset, arg));
            offset += size;
        }
        let env_size = align_to(offset, env_align).max(1);
        // 结果缓冲大小由静态结果类型决定；unit 结果不需要 out 缓冲。
        let result_void = is_void_ty(result_ty);
        let (out_size, out_align) = if result_void {
            (0u64, 1u64)
        } else {
            match self
                .emitter
                .loadable_abi_layout(result_ty, span, "`go` result")
            {
                Ok(layout) => (layout.size.max(1), layout.align.max(1)),
                Err(diagnostic) => {
                    self.emitter.report_renderer_diagnostic(diagnostic);
                    return None;
                }
            }
        };
        let env_slot = self.fresh_temp();
        let _ = writeln!(
            output,
            "  {env_slot} = alloca [{env_size} x i8], align {env_align}"
        );
        let callable_slot = self.fresh_temp();
        let _ = writeln!(
            output,
            "  {callable_slot} = getelementptr i8, ptr {env_slot}, i64 0"
        );
        let _ = writeln!(
            output,
            "  store {callable_ty} {}, ptr {callable_slot}, align {callable_align}",
            callable.repr
        );
        for (slot_offset, arg) in &env_slots {
            if arg.size == 0 {
                continue;
            }
            let slot = self.fresh_temp();
            let _ = writeln!(
                output,
                "  {slot} = getelementptr i8, ptr {env_slot}, i64 {slot_offset}"
            );
            let _ = writeln!(
                output,
                "  store {} {}, ptr {slot}, align {}",
                arg.llvm_ty, arg.repr, arg.align
            );
        }
        // thunk：载入 callable → env-first 调用 → 释放闭包环境 → 写结果。
        let mut thunk_key = String::from("go_callable|");
        thunk_key.push_str(callable_ty);
        for (_, arg) in &env_slots {
            thunk_key.push('|');
            thunk_key.push_str(&arg.llvm_ty);
        }
        thunk_key.push_str("->");
        thunk_key.push_str(&return_llvm_ty);
        thunk_key.push_str(&format!("|out{out_align}"));
        let thunk_name = self
            .emitter
            .concurrency_thunk(&thunk_key, "go_callable", move |name| {
                let mut thunk = String::new();
                let _ = writeln!(thunk, "define internal void @{name}(ptr %env, ptr %out) {{");
                thunk.push_str("entry:\n");
                let _ = writeln!(
                    thunk,
                    "  %callable_slot = getelementptr i8, ptr %env, i64 0"
                );
                let _ = writeln!(
                    thunk,
                    "  %callable = load {callable_ty}, ptr %callable_slot, align {callable_align}"
                );
                let _ = writeln!(
                    thunk,
                    "  %closure_code = extractvalue {callable_ty} %callable, 0"
                );
                let _ = writeln!(
                    thunk,
                    "  %closure_env = extractvalue {callable_ty} %callable, 1"
                );
                let mut loaded_args = Vec::with_capacity(env_slots.len() + 1);
                loaded_args.push("ptr %closure_env".to_owned());
                for (index, (slot_offset, arg)) in env_slots.iter().enumerate() {
                    let slot = format!("%env_arg{index}");
                    let value = format!("%arg{index}");
                    let _ = writeln!(
                        thunk,
                        "  {slot} = getelementptr i8, ptr %env, i64 {slot_offset}"
                    );
                    let _ = writeln!(
                        thunk,
                        "  {value} = load {}, ptr {slot}, align {}",
                        arg.llvm_ty, arg.align
                    );
                    loaded_args.push(format!("{} {value}", arg.llvm_ty));
                }
                let loaded_args = loaded_args.join(", ");
                if result_void {
                    let _ = writeln!(thunk, "  call void %closure_code({loaded_args})");
                } else {
                    let _ = writeln!(
                        thunk,
                        "  %result = call {return_llvm_ty} %closure_code({loaded_args})"
                    );
                }
                // 闭包环境由任务帧持有（E-04 复制进来的 callable 副本），
                // 任务结束时在这里释放，恰好一次。
                thunk.push_str("  call void @free(ptr %closure_env)\n");
                if !result_void {
                    let _ = writeln!(
                        thunk,
                        "  store {return_llvm_ty} %result, ptr %out, align {out_align}"
                    );
                }
                thunk.push_str("  ret void\n}\n");
                thunk
            });
        let word = self.emitter.input.platform.abi_word_ty();
        if attach_to_scope {
            let _ = writeln!(
                output,
                "  call ptr @qlrt_scope_spawn(ptr @{thunk_name}, ptr {env_slot}, {word} {env_size}, {word} {out_size}, {word} 0)"
            );
            self.emitter.mark_qlrt_symbol("qlrt_scope_spawn");
            None
        } else {
            let task = self.fresh_temp();
            let _ = writeln!(
                output,
                "  {task} = call ptr @qlrt_task_spawn(ptr @{thunk_name}, ptr {env_slot}, {word} {env_size}, {word} {out_size}, {word} 0)"
            );
            self.emitter.mark_qlrt_symbol("qlrt_task_spawn");
            Some(LoweredValue {
                ty: Ty::TaskHandle(Box::new(result_ty.clone())),
                llvm_ty: "ptr".to_owned(),
                repr: task,
            })
        }
    }

    fn render_cleanup_action(&mut self, output: &mut String, cleanup: mir::CleanupId, span: Span) {
        self.cleanup_loop_labels.clear();
        self.cleanup_path_open = true;
        match &self.body.cleanup(cleanup).kind {
            mir::CleanupKind::Defer { expr } => self.render_cleanup_expr(output, *expr, span),
            mir::CleanupKind::Drop { local } => self.render_drop_glue(output, *local, span),
            mir::CleanupKind::DropPlace { place, ty } => {
                let ty = self.prepared.signature.specialize_ty(ty);
                self.render_value_drops(output, place, &ty, span);
            }
            // One owning leaf of a local tracked per leaf. The MIR already
            // branched on the leaf's flag, so this runs exactly when the leaf is
            // still present; the ty is the leaf's concrete type at this
            // instantiation.
            mir::CleanupKind::DropPart { place, ty, .. } => {
                let ty = self.prepared.signature.specialize_ty(ty);
                self.render_value_drops(output, place, &ty, span);
            }
            mir::CleanupKind::DropRemaining {
                place,
                element_ty,
                index_block,
            } => self.render_drop_remaining(output, place, element_ty, *index_block, span),
        }
    }

    /// Destroy the elements a `for` loop's iterable still owns.
    ///
    /// The loop moves one element into the loop item per iteration, so when the
    /// loop is abandoned by `break` or `return` the elements after the current
    /// one are still owned by the iterable: the loop cleared the iterable's drop
    /// flag and promises to destroy them here. The loop keeps the current
    /// iteration index in a slot named after its header block, so the elements
    /// before it are owned by the loop item (destroyed by the loop scope's
    /// ordinary drop) and the ones after it start at `index + 1`.
    ///
    /// The cleanup reuses that index slot as its own counter: the loop is being
    /// left, so the slot is dead after this point.
    fn render_drop_remaining(
        &mut self,
        output: &mut String,
        place: &mir::Place,
        element_ty: &Ty,
        index_block: mir::BasicBlockId,
        span: Span,
    ) {
        let (base_ptr, iterable_ty) = self.render_place_pointer(output, place, span);
        let iterable_ty = self.prepared.signature.specialize_ty(&iterable_ty);
        let element_ty = self.prepared.signature.specialize_ty(element_ty);
        let Ok(element_llvm_ty) =
            self.emitter
                .lower_llvm_type(&element_ty, span, "for-loop remaining element")
        else {
            return;
        };
        let index_slot = for_await_index_slot_name(index_block);
        let start = self.fresh_temp();
        let begin = self.fresh_temp();
        let _ = writeln!(output, "  {start} = load i64, ptr {index_slot}");
        let _ = writeln!(output, "  {begin} = add i64 {start}, 1");
        match &iterable_ty {
            // A fixed-length array's remaining elements are contiguous: walk them
            // with a runtime loop and one element pointer.
            Ty::Array { len, .. } => {
                let Some(count) = len.as_known() else {
                    return;
                };
                let cond = self.fresh_label("drop_remaining_cond");
                let body = self.fresh_label("drop_remaining_body");
                let done = self.fresh_label("drop_remaining_done");
                let _ = writeln!(output, "  store i64 {begin}, ptr {index_slot}");
                let _ = writeln!(output, "  br label %{cond}");
                let _ = writeln!(output, "  {cond}:");
                let index = self.fresh_temp();
                let _ = writeln!(output, "  {index} = load i64, ptr {index_slot}");
                let keep_going = self.fresh_temp();
                let _ = writeln!(output, "  {keep_going} = icmp slt i64 {index}, {count}");
                let _ = writeln!(output, "  br i1 {keep_going}, label %{body}, label %{done}");
                let _ = writeln!(output, "  {body}:");
                let element_ptr = self.fresh_temp();
                let _ = writeln!(
                    output,
                    "  {element_ptr} = getelementptr inbounds {element_llvm_ty}, ptr {base_ptr}, i64 {index}"
                );
                let slot = ValueSlot {
                    ptr: element_ptr,
                    llvm_ty: element_llvm_ty.clone(),
                    ty: element_ty.clone(),
                };
                self.render_value_drops_at_slot(output, &slot, span);
                let next = self.fresh_temp();
                let _ = writeln!(output, "  {next} = add i64 {index}, 1");
                let _ = writeln!(output, "  store i64 {next}, ptr {index_slot}");
                let _ = writeln!(output, "  br label %{cond}");
                let _ = writeln!(output, "  {done}:");
            }
            // A tuple's fields are separately typed, so its remaining elements are
            // unrolled: each one is destroyed when the loop index has reached it.
            Ty::Tuple(items) => {
                let count = items.len();
                let mut labels = Vec::with_capacity(count + 1);
                for _ in 0..=count {
                    labels.push(self.fresh_label("drop_remaining_tuple"));
                }
                let _ = writeln!(output, "  br label %{}", labels[0]);
                for index in 0..count {
                    let check = labels[index].clone();
                    let next_check = labels[index + 1].clone();
                    let _ = writeln!(output, "  {check}:");
                    let reached = self.fresh_temp();
                    let _ = writeln!(output, "  {reached} = icmp sle i64 {begin}, {index}");
                    let drop_label = self.fresh_label("drop_remaining_tuple_drop");
                    let _ = writeln!(
                        output,
                        "  br i1 {reached}, label %{drop_label}, label %{next_check}"
                    );
                    let _ = writeln!(output, "  {drop_label}:");
                    let mut element_place = place.clone();
                    element_place
                        .projections
                        .push(mir::ProjectionElem::TupleIndex(index));
                    let (element_ptr, _) = self.render_place_pointer(output, &element_place, span);
                    let slot = ValueSlot {
                        ptr: element_ptr,
                        llvm_ty: element_llvm_ty.clone(),
                        ty: element_ty.clone(),
                    };
                    self.render_value_drops_at_slot(output, &slot, span);
                    let _ = writeln!(output, "  br label %{next_check}");
                }
                let _ = writeln!(output, "  {}:", labels[count]);
            }
            _ => {}
        }
    }

    /// Call the destructor of `local`.
    ///
    /// This is drop glue, not a `defer` expression: it names the droppable local    /// and the type's `drop` method that destroys it, and it carries the value by
    /// value exactly like the `move self` receiver the method declares. The
    /// per-local drop flag guarded the call, so a value that moved away does not
    /// reach here and never gets destroyed twice.
    ///
    /// The type is read through the instantiation this body is being rendered
    /// for: a generic body can only decide per instantiation whether the type
    /// owns anything and which destructor answers for it.
    fn render_drop_glue(&mut self, output: &mut String, local: mir::LocalId, span: Span) {
        let place = mir::Place::local(local);
        let drop_ty = self
            .body
            .drop_type(local)
            .cloned()
            .expect("a drop cleanup should name the type of its local");
        let drop_ty = self.prepared.signature.specialize_ty(&drop_ty);
        // An aggregate that owns a droppable field but declares no destructor of
        // its own has no `drop` method to call: destroying it means destroying
        // its fields, which is what makes `struct Wrapper { file: File }` sound
        // without an `impl Drop` on the wrapper.
        if let Some(target) = self.emitter.input.typeck.drop_impls().method(&drop_ty) {
            self.render_destructor_call(output, &place, target, &drop_ty, span);
        }
        self.render_field_drops(output, &place, &drop_ty, span);
    }

    /// Drop the droppable parts of the value at `place`, recursively.
    fn render_field_drops(&mut self, output: &mut String, place: &mir::Place, ty: &Ty, span: Span) {
        // The type is spelled in the generic body's names; turn it into the type
        // of this instantiation before asking whether it owns anything.
        let ty = self.prepared.signature.specialize_ty(ty);
        match &ty {
            Ty::Array { element, len } => {
                let Some(len) = len.as_known() else {
                    return;
                };
                let element = self.prepared.signature.specialize_ty(element);
                if !self.emitter.input.typeck.drop_impls().needs_drop(&element) {
                    return;
                }
                for index in 0..len {
                    let mut element_place = place.clone();
                    // An array element is reached through an index projection, not
                    // a tuple one: the backend resolves the two differently.
                    element_place
                        .projections
                        .push(mir::ProjectionElem::Index(Box::new(
                            mir::Operand::Constant(mir::Constant::Integer {
                                value: index.to_string(),
                                ty: BuiltinType::Int,
                            }),
                        )));
                    self.render_value_drops(output, &element_place, &element, span);
                }
                return;
            }
            Ty::Tuple(items) => {
                let items = items
                    .iter()
                    .map(|item| self.prepared.signature.specialize_ty(item))
                    .collect::<Vec<_>>();
                for (index, item) in items.iter().enumerate() {
                    if !self.emitter.input.typeck.drop_impls().needs_drop(item) {
                        continue;
                    }
                    let mut item_place = place.clone();
                    item_place
                        .projections
                        .push(mir::ProjectionElem::TupleIndex(index));
                    self.render_value_drops(output, &item_place, item, span);
                }
                return;
            }
            Ty::Item { .. } => {
                if self.emitter.enum_lowering(&ty, span, "drop glue").is_ok() {
                    let (ptr, _) = self.render_place_pointer(output, place, span);
                    let llvm_ty = self
                        .emitter
                        .lower_llvm_type(&ty, span, "drop glue")
                        .unwrap_or_else(|_| "ptr".to_owned());
                    let slot = ValueSlot {
                        ptr,
                        llvm_ty,
                        ty: ty.clone(),
                    };
                    self.render_enum_drops(output, &slot, span);
                    return;
                }
            }
            // P2a：闭包值 affine —— 最后一个持有者 free 掉 env 缓冲。
            Ty::Callable { .. } => {
                let (ptr, _) = self.render_place_pointer(output, place, span);
                self.render_callable_env_free(output, &ptr);
                return;
            }
            _ => return,
        }
        let Ok(fields) = self
            .emitter
            .struct_field_lowerings(&ty, span, "destructor field")
        else {
            return;
        };
        for field in fields {
            let field_ty = self.prepared.signature.specialize_ty(&field.ty);
            if !self.emitter.input.typeck.drop_impls().needs_drop(&field_ty) {
                continue;
            }
            let mut field_place = place.clone();
            field_place
                .projections
                .push(mir::ProjectionElem::Field(field.name.clone()));
            self.render_value_drops(output, &field_place, &field_ty, span);
        }
    }

    /// Destroy the value at `place` of type `ty`, using whatever its own type
    /// declares: its destructor when it has one, its fields otherwise.
    fn render_value_drops(&mut self, output: &mut String, place: &mir::Place, ty: &Ty, span: Span) {
        if let Some(target) = self.emitter.input.typeck.drop_impls().method(ty) {
            self.render_destructor_call(output, place, target, ty, span);
        }
        self.render_field_drops(output, place, ty, span);
    }

    /// Destroy the live payload of the enum value addressed by `slot`.
    ///
    /// An enum owns only the payload of the variant its tag names, so the drop
    /// glue switches on the tag and destroys just that variant's droppable
    /// fields. Both the enum's own destructor path and its field-by-field path
    /// go through here, so the two never disagree about which fields are live.
    fn render_enum_drops(&mut self, output: &mut String, slot: &ValueSlot, span: Span) {
        let ty = self.prepared.signature.specialize_ty(&slot.ty);
        let Ok(lowering) = self.emitter.enum_lowering(&ty, span, "drop glue") else {
            return;
        };
        let mut cases = Vec::new();
        for (index, variant) in lowering.variants.iter().enumerate() {
            let keeps = variant.fields.iter().any(|field| {
                let field_ty = self.prepared.signature.specialize_ty(&field.ty);
                self.emitter.input.typeck.drop_impls().needs_drop(&field_ty)
            });
            if keeps {
                cases.push((index, variant));
            }
        }
        if cases.is_empty() {
            return;
        }
        let aggregate = self.fresh_temp();
        let _ = writeln!(
            output,
            "  {aggregate} = load {}, ptr {}",
            slot.llvm_ty, slot.ptr
        );
        let tag = self.fresh_temp();
        let _ = writeln!(
            output,
            "  {tag} = extractvalue {} {aggregate}, 0",
            slot.llvm_ty
        );
        let continue_label = self.fresh_label("enum_drop_continue");
        let mut labels = Vec::with_capacity(cases.len());
        let mut switch = format!("  switch i64 {tag}, label %{continue_label} [");
        for (index, _) in &cases {
            let label = self.fresh_label("enum_drop_variant");
            switch.push_str(&format!(" i64 {index}, label %{label}"));
            labels.push(label);
        }
        switch.push_str(" ]\n");
        output.push_str(&switch);
        for ((_, variant), label) in cases.iter().zip(labels.iter()) {
            let _ = writeln!(output, "  {label}:");
            let Some(payload_llvm_ty) = variant.payload_llvm_ty.clone() else {
                let _ = writeln!(output, "  br label %{continue_label}");
                continue;
            };
            let payload_ptr = self.fresh_temp();
            let _ = writeln!(
                output,
                "  {payload_ptr} = getelementptr inbounds {}, ptr {}, i32 0, i32 1",
                slot.llvm_ty, slot.ptr
            );
            for (field_index, field) in variant.fields.iter().enumerate() {
                let field_ty = self.prepared.signature.specialize_ty(&field.ty);
                if !self.emitter.input.typeck.drop_impls().needs_drop(&field_ty) {
                    continue;
                }
                let field_ptr = self.fresh_temp();
                let _ = writeln!(
                    output,
                    "  {field_ptr} = getelementptr inbounds {payload_llvm_ty}, ptr {payload_ptr}, i32 0, i32 {field_index}"
                );
                let loaded = self.fresh_temp();
                let _ = writeln!(
                    output,
                    "  {loaded} = load {}, ptr {field_ptr}",
                    field.llvm_ty
                );
                let field_slot = self.fresh_temp();
                let _ = writeln!(output, "  {field_slot} = alloca {}", field.llvm_ty);
                let _ = writeln!(
                    output,
                    "  store {} {loaded}, ptr {field_slot}",
                    field.llvm_ty
                );
                let field_slot = ValueSlot {
                    ptr: field_slot,
                    llvm_ty: field.llvm_ty.clone(),
                    ty: field_ty,
                };
                self.render_value_drops_at_slot(output, &field_slot, span);
            }
            let _ = writeln!(output, "  br label %{continue_label}");
        }
        let _ = writeln!(output, "  {continue_label}:");
    }

    /// Destroy the value pointed at by `slot`, whose type is `slot.ty`.
    fn render_value_drops_at_slot(&mut self, output: &mut String, slot: &ValueSlot, span: Span) {
        let ty = self.prepared.signature.specialize_ty(&slot.ty);
        if let Some(target) = self.emitter.input.typeck.drop_impls().method(&ty) {
            let function = crate::emitter::method_function_ref(self.emitter.input.hir, target);
            if let Some(signature) = self.emitter.signatures.destructor_for(function, &ty) {
                let temp = self.fresh_temp();
                let _ = writeln!(output, "  {temp} = load {}, ptr {}", slot.llvm_ty, slot.ptr);
                let value = LoweredValue {
                    ty: ty.clone(),
                    llvm_ty: slot.llvm_ty.clone(),
                    repr: temp,
                };
                self.render_destructor_call_on_value(output, value, signature);
            }
        }
        self.render_field_drops_at_slot(output, slot, span);
    }

    /// Drop the droppable parts of the value pointed at by `slot`.
    fn render_field_drops_at_slot(&mut self, output: &mut String, slot: &ValueSlot, span: Span) {
        let ty = self.prepared.signature.specialize_ty(&slot.ty);
        match &ty {
            Ty::Array { element, len } => {
                let Some(len) = len.as_known() else {
                    return;
                };
                let element = self.prepared.signature.specialize_ty(element);
                if !self.emitter.input.typeck.drop_impls().needs_drop(&element) {
                    return;
                }
                let Ok(element_llvm_ty) = self.emitter.lower_llvm_type(&element, span, "drop glue")
                else {
                    return;
                };
                for index in 0..len {
                    let element_ptr = self.fresh_temp();
                    let _ = writeln!(
                        output,
                        "  {element_ptr} = getelementptr inbounds {}, ptr {}, i64 0, i64 {index}",
                        slot.llvm_ty, slot.ptr
                    );
                    let element_slot = ValueSlot {
                        ptr: element_ptr,
                        llvm_ty: element_llvm_ty.clone(),
                        ty: element.clone(),
                    };
                    self.render_value_drops_at_slot(output, &element_slot, span);
                }
            }
            Ty::Tuple(items) => {
                let items = items
                    .iter()
                    .map(|item| self.prepared.signature.specialize_ty(item))
                    .collect::<Vec<_>>();
                for (index, item) in items.iter().enumerate() {
                    if !self.emitter.input.typeck.drop_impls().needs_drop(item) {
                        continue;
                    }
                    let Ok(item_llvm_ty) = self.emitter.lower_llvm_type(item, span, "drop glue")
                    else {
                        continue;
                    };
                    let item_ptr = self.fresh_temp();
                    let _ = writeln!(
                        output,
                        "  {item_ptr} = getelementptr inbounds {}, ptr {}, i32 0, i32 {index}",
                        slot.llvm_ty, slot.ptr
                    );
                    let item_slot = ValueSlot {
                        ptr: item_ptr,
                        llvm_ty: item_llvm_ty,
                        ty: item.clone(),
                    };
                    self.render_value_drops_at_slot(output, &item_slot, span);
                }
            }
            Ty::Item { .. } => {
                if self.emitter.enum_lowering(&ty, span, "drop glue").is_ok() {
                    self.render_enum_drops(output, slot, span);
                    return;
                }
                let Ok(fields) = self.emitter.struct_field_lowerings(&ty, span, "drop glue") else {
                    return;
                };
                for (index, field) in fields.iter().enumerate() {
                    let field_ty = self.prepared.signature.specialize_ty(&field.ty);
                    if !self.emitter.input.typeck.drop_impls().needs_drop(&field_ty) {
                        continue;
                    }
                    let field_ptr = self.fresh_temp();
                    let _ = writeln!(
                        output,
                        "  {field_ptr} = getelementptr inbounds {}, ptr {}, i32 0, i32 {index}",
                        slot.llvm_ty, slot.ptr
                    );
                    let field_slot = ValueSlot {
                        ptr: field_ptr,
                        llvm_ty: field.llvm_ty.clone(),
                        ty: field_ty,
                    };
                    self.render_value_drops_at_slot(output, &field_slot, span);
                }
            }
            // P2a：闭包值 affine —— 最后一个持有者 free 掉 env 缓冲。
            Ty::Callable { .. } => {
                self.render_callable_env_free(output, &slot.ptr);
            }
            _ => {}
        }
    }

    /// Call the destructor `target` on the value at `place`, whose type is
    /// `receiver_ty`.
    ///
    /// The value's own type picks which instantiation of the destructor runs;
    /// `SignatureTable::destructor_for` is where that match happens, and it is
    /// strict so that a value is never handed to a destructor declared for a
    /// different instantiation of its type.
    fn render_destructor_call(
        &mut self,
        output: &mut String,
        place: &mir::Place,
        target: ql_typeck::MethodTarget,
        receiver_ty: &Ty,
        span: Span,
    ) {
        let function = crate::emitter::method_function_ref(self.emitter.input.hir, target);
        let signature = self
            .emitter
            .signatures
            .destructor_for(function, receiver_ty);
        let Some(signature) = signature else {
            // `ModuleEmitter::check_drop_glue_signatures` reports every destructor
            // reachable by drop glue without a signature as a diagnostic before any
            // function is rendered, so a missing signature never reaches here.
            // Returning keeps a backend inconsistency a reported error rather than a
            // panic from inside an infallible renderer.
            return;
        };
        let value = self.render_operand(output, &mir::Operand::Place(place.clone()), span);
        self.render_destructor_call_on_value(output, value, signature);
    }

    /// Call the destructor on an already lowered receiver value.
    ///
    /// Drop glue reached through an enum payload has no MIR place for the
    /// payload field, so the receiver is loaded from a pointer instead of being
    /// projected out of a place.
    fn render_destructor_call_on_value(
        &mut self,
        output: &mut String,
        value: LoweredValue,
        signature: &crate::layout::FunctionSignature,
    ) {
        let llvm_name = signature.llvm_name.clone();
        let return_llvm_ty = signature.return_llvm_ty.clone();
        let return_is_void = is_void_ty(&signature.return_ty);
        let rendered_args = format!("{} {}", value.llvm_ty, value.repr);
        if return_is_void {
            let _ = writeln!(
                output,
                "  call {return_llvm_ty} @{llvm_name}({rendered_args})"
            );
        } else {
            let temp = self.fresh_temp();
            let _ = writeln!(
                output,
                "  {temp} = call {return_llvm_ty} @{llvm_name}({rendered_args})"
            );
        }
    }

    fn render_cleanup_block_prefix(
        &mut self,
        output: &mut String,
        block_id: hir::BlockId,
        span: Span,
    ) -> Option<hir::ExprId> {
        let block = self.emitter.input.hir.block(block_id);
        for statement_id in &block.statements {
            if !self.cleanup_path_open {
                return None;
            }
            self.render_cleanup_statement(output, *statement_id, span);
        }
        if self.cleanup_path_open {
            block.tail
        } else {
            None
        }
    }

    fn render_cleanup_block(&mut self, output: &mut String, block_id: hir::BlockId, span: Span) {
        let binding_depth = self.cleanup_bindings.len();
        let closure_binding_depth = self.cleanup_capturing_closure_bindings.len();
        if let Some(tail) = self.render_cleanup_block_prefix(output, block_id, span) {
            self.render_cleanup_expr(output, tail, span);
        }
        self.cleanup_bindings.truncate(binding_depth);
        self.cleanup_capturing_closure_bindings
            .truncate(closure_binding_depth);
    }

    fn render_cleanup_statement(
        &mut self,
        output: &mut String,
        statement_id: hir::StmtId,
        span: Span,
    ) {
        match &self.emitter.input.hir.stmt(statement_id).kind {
            hir::StmtKind::Let { pattern, value, .. } => {
                self.render_cleanup_let(output, *pattern, *value, span)
            }
            hir::StmtKind::Expr { expr, .. } => {
                if let hir::ExprKind::Binary {
                    left,
                    op: BinaryOp::Assign,
                    right,
                } = &self.emitter.input.hir.expr(*expr).kind
                    && let Some(binding) = cleanup_capturing_closure_assignment(
                        self.emitter.input.hir,
                        self.emitter.input.resolution,
                        self.body,
                        &self.prepared.direct_local_capturing_closures,
                        &self.cleanup_capturing_closure_bindings,
                        *left,
                        *right,
                    )
                {
                    self.cleanup_capturing_closure_bindings.push(
                        CleanupCapturingClosureBinding::direct(binding.local, binding.closure_id),
                    );
                    return;
                }
                self.render_cleanup_expr(output, *expr, span)
            }
            hir::StmtKind::While { condition, body } => {
                self.render_cleanup_while(output, *condition, *body, span)
            }
            hir::StmtKind::Loop { body } => self.render_cleanup_loop(output, *body, span),
            hir::StmtKind::For {
                is_await,
                pattern,
                iterable,
                body,
            } => self.render_cleanup_for(output, *is_await, *pattern, *iterable, *body, span),
            hir::StmtKind::Break => {
                let labels = self.cleanup_loop_labels.last().unwrap_or_else(|| {
                    panic!(
                        "supported cleanup lowering at {span:?} should only render `break` inside cleanup loops"
                    )
                });
                let _ = writeln!(output, "  br label %{}", labels.break_label);
                self.cleanup_path_open = false;
            }
            hir::StmtKind::Continue => {
                let labels = self.cleanup_loop_labels.last().unwrap_or_else(|| {
                    panic!(
                        "supported cleanup lowering at {span:?} should only render `continue` inside cleanup loops"
                    )
                });
                let _ = writeln!(output, "  br label %{}", labels.continue_label);
                self.cleanup_path_open = false;
            }
            hir::StmtKind::Return(_) | hir::StmtKind::Defer(_) => {
                panic!(
                    "supported cleanup lowering at {span:?} should only render let, expr, while, loop, for, break, or continue statements inside cleanup blocks"
                )
            }
        }
    }

    fn render_cleanup_let(
        &mut self,
        output: &mut String,
        pattern: hir::PatternId,
        value: hir::ExprId,
        span: Span,
    ) {
        if let PatternKind::Binding(local) = pattern_kind(self.emitter.input.hir, pattern) {
            if let Some(binding_value) = cleanup_bound_capturing_closure_value_for_expr(
                self.emitter.input.hir,
                self.emitter.input.resolution,
                &self.cleanup_capturing_closure_bindings,
                value,
            ) {
                self.cleanup_capturing_closure_bindings
                    .push(CleanupCapturingClosureBinding {
                        local: *local,
                        value: binding_value,
                    });
                return;
            }
            if let Some(callee) =
                self.supported_direct_cleanup_capturing_closure_callee_for_expr(value)
            {
                if let CleanupDirectCapturingClosureExpr::Assignment(binding) = callee {
                    self.cleanup_capturing_closure_bindings.push(
                        CleanupCapturingClosureBinding::direct(binding.local, binding.closure_id),
                    );
                }
                self.cleanup_capturing_closure_bindings.push(
                    CleanupCapturingClosureBinding::direct(*local, callee.closure_id()),
                );
                return;
            }
            if let Some(binding) = cleanup_supported_shared_local_if_capturing_closure_binding(
                self.emitter.input.hir,
                self.emitter.input.resolution,
                self.body,
                &self.prepared.direct_local_capturing_closures,
                &self.cleanup_capturing_closure_bindings,
                value,
            ) {
                let rendered_binding = self
                    .render_cleanup_shared_local_if_capturing_closure_binding(
                        output, binding, span,
                    );
                self.cleanup_capturing_closure_bindings
                    .push(CleanupCapturingClosureBinding {
                        local: binding.target_local,
                        value: rendered_binding.clone(),
                    });
                self.cleanup_capturing_closure_bindings
                    .push(CleanupCapturingClosureBinding {
                        local: *local,
                        value: rendered_binding,
                    });
                return;
            }
            if let Some(binding) = cleanup_supported_shared_local_match_capturing_closure_binding(
                self.emitter.input.hir,
                self.emitter.input.resolution,
                self.body,
                &self.prepared.direct_local_capturing_closures,
                &self.cleanup_capturing_closure_bindings,
                value,
            ) {
                let target_local = match &binding {
                    SupportedCleanupSharedLocalMatchBinding::Tagged { target_local, .. }
                    | SupportedCleanupSharedLocalMatchBinding::Bool { target_local, .. }
                    | SupportedCleanupSharedLocalMatchBinding::Integer { target_local, .. } => {
                        *target_local
                    }
                };
                let rendered_binding = self
                    .render_cleanup_shared_local_match_capturing_closure_binding(
                        output, &binding, span,
                    );
                self.cleanup_capturing_closure_bindings
                    .push(CleanupCapturingClosureBinding {
                        local: target_local,
                        value: rendered_binding.clone(),
                    });
                self.cleanup_capturing_closure_bindings
                    .push(CleanupCapturingClosureBinding {
                        local: *local,
                        value: rendered_binding,
                    });
                return;
            }
            if let Some(closure_id) = cleanup_supported_capturing_closure_callee_closure(
                self.emitter.input.hir,
                self.emitter.input.resolution,
                self.body,
                &self.prepared.direct_local_capturing_closures,
                &self.cleanup_capturing_closure_bindings,
                value,
            ) {
                if cleanup_capturing_closure_binding_requires_runtime_eval(
                    self.emitter.input.hir,
                    value,
                ) {
                    self.render_cleanup_capturing_closure_binding_expr(output, value, span);
                }
                self.cleanup_capturing_closure_bindings
                    .push(CleanupCapturingClosureBinding::direct(*local, closure_id));
                return;
            }
            if let Some(closure_id) = self.supported_direct_local_capturing_closure_for_expr(value)
            {
                self.cleanup_capturing_closure_bindings
                    .push(CleanupCapturingClosureBinding::direct(*local, closure_id));
                return;
            }
        }
        let expected_ty = self
            .emitter
            .cleanup_let_expected_ty(pattern, value)
            .cloned()
            .unwrap_or_else(|| {
                panic!(
                    "supported cleanup lowering at {span:?} should only render binding, wildcard, tuple, or struct cleanup patterns"
                )
            });
        let rendered = self.render_cleanup_value_expr(output, value, &expected_ty, span);
        self.bind_cleanup_pattern(output, pattern, rendered, span);
    }

    fn render_cleanup_shared_local_if_capturing_closure_binding(
        &mut self,
        output: &mut String,
        binding: SupportedCleanupSharedLocalIfBinding,
        span: Span,
    ) -> CleanupCapturingClosureBindingValue {
        let condition = self.render_bool_guard_expr(output, binding.condition_expr, span, None);
        let then_label = self.fresh_label("cleanup_then");
        let else_label = self.fresh_label("cleanup_else");
        let end_label = self.fresh_label("cleanup_end");
        let _ = writeln!(
            output,
            "  br i1 {}, label %{then_label}, label %{else_label}",
            condition.repr
        );

        let _ = writeln!(output, "{then_label}:");
        self.cleanup_path_open = true;
        let binding_depth = self.cleanup_bindings.len();
        let closure_binding_depth = self.cleanup_capturing_closure_bindings.len();
        if let Some(tail) = self.render_cleanup_block_prefix(output, binding.then_branch, span) {
            self.render_cleanup_capturing_closure_binding_expr(output, tail, span);
        }
        self.cleanup_bindings.truncate(binding_depth);
        self.cleanup_capturing_closure_bindings
            .truncate(closure_binding_depth);
        let _ = writeln!(output, "  br label %{end_label}");

        let _ = writeln!(output, "{else_label}:");
        self.cleanup_path_open = true;
        self.render_cleanup_capturing_closure_binding_expr(output, binding.else_expr, span);
        let _ = writeln!(output, "  br label %{end_label}");

        let _ = writeln!(output, "{end_label}:");
        self.cleanup_path_open = true;

        CleanupCapturingClosureBindingValue::IfBranch {
            condition: Some(condition),
            then_closure: binding.then_closure,
            else_closure: binding.else_closure,
        }
    }

    fn render_cleanup_capturing_closure_binding_expr(
        &mut self,
        output: &mut String,
        expr_id: hir::ExprId,
        span: Span,
    ) {
        match &self.emitter.input.hir.expr(expr_id).kind {
            hir::ExprKind::Question(inner) | hir::ExprKind::Cast { expr: inner, .. } => {
                self.render_cleanup_capturing_closure_binding_expr(output, *inner, span);
            }
            hir::ExprKind::Block(block_id) | hir::ExprKind::Unsafe(block_id) => {
                let binding_depth = self.cleanup_bindings.len();
                let closure_binding_depth = self.cleanup_capturing_closure_bindings.len();
                if let Some(tail) = self.render_cleanup_block_prefix(output, *block_id, span) {
                    self.render_cleanup_capturing_closure_binding_expr(output, tail, span);
                }
                self.cleanup_bindings.truncate(binding_depth);
                self.cleanup_capturing_closure_bindings
                    .truncate(closure_binding_depth);
            }
            hir::ExprKind::If {
                condition,
                then_branch,
                else_branch: Some(other),
            } => {
                let condition = self.render_bool_guard_expr(output, *condition, span, None);
                let then_label = self.fresh_label("cleanup_then");
                let else_label = self.fresh_label("cleanup_else");
                let end_label = self.fresh_label("cleanup_end");
                let _ = writeln!(
                    output,
                    "  br i1 {}, label %{then_label}, label %{else_label}",
                    condition.repr
                );

                let _ = writeln!(output, "{then_label}:");
                self.cleanup_path_open = true;
                let binding_depth = self.cleanup_bindings.len();
                let closure_binding_depth = self.cleanup_capturing_closure_bindings.len();
                if let Some(tail) = self.render_cleanup_block_prefix(output, *then_branch, span) {
                    self.render_cleanup_capturing_closure_binding_expr(output, tail, span);
                }
                self.cleanup_bindings.truncate(binding_depth);
                self.cleanup_capturing_closure_bindings
                    .truncate(closure_binding_depth);
                let _ = writeln!(output, "  br label %{end_label}");

                let _ = writeln!(output, "{else_label}:");
                self.cleanup_path_open = true;
                self.render_cleanup_capturing_closure_binding_expr(output, *other, span);
                let _ = writeln!(output, "  br label %{end_label}");

                let _ = writeln!(output, "{end_label}:");
                self.cleanup_path_open = true;
            }
            hir::ExprKind::Match { value, arms } => {
                self.render_cleanup_capturing_closure_binding_match_expr(
                    output, *value, arms, span, None,
                );
            }
            _ => {}
        }
    }

    fn bind_cleanup_pattern(
        &mut self,
        output: &mut String,
        pattern: hir::PatternId,
        value: LoweredValue,
        span: Span,
    ) {
        match pattern_kind(self.emitter.input.hir, pattern) {
            PatternKind::Binding(local) => {
                self.cleanup_bindings.push(GuardBindingValue {
                    local: *local,
                    value,
                });
            }
            PatternKind::Tuple(items) => {
                let Ty::Tuple(item_tys) = &value.ty else {
                    panic!(
                        "supported cleanup lowering at {span:?} should only destructure tuple cleanup values with tuple patterns"
                    );
                };
                assert_eq!(
                    items.len(),
                    item_tys.len(),
                    "supported cleanup lowering at {span:?} should only destructure tuple cleanup values with matching arity"
                );
                for (index, (item, item_ty)) in items.iter().zip(item_tys.iter()).enumerate() {
                    let item_llvm_ty = self
                        .emitter
                        .lower_llvm_type(item_ty, span, "cleanup tuple pattern item")
                        .expect(
                            "supported cleanup lowering should lower cleanup tuple pattern items",
                        );
                    let item_value = self.extract_aggregate_value(
                        output,
                        &value,
                        index,
                        item_ty.clone(),
                        item_llvm_ty,
                    );
                    self.bind_cleanup_pattern(output, *item, item_value, span);
                }
            }
            PatternKind::Array(items) => {
                let Ty::Array { element, len } = &value.ty else {
                    panic!(
                        "supported cleanup lowering at {span:?} should only destructure fixed-array cleanup values with fixed-array patterns"
                    );
                };
                let len = known_array_len(len).expect(
                    "supported cleanup lowering should only destructure concrete fixed-array values",
                );
                assert_eq!(
                    items.len(),
                    len,
                    "supported cleanup lowering at {span:?} should only destructure fixed-array cleanup values with matching arity"
                );
                let item_llvm_ty = self
                    .emitter
                    .lower_llvm_type(element, span, "cleanup fixed-array pattern item")
                    .expect(
                        "supported cleanup lowering should lower cleanup fixed-array pattern items",
                    );
                for (index, item) in items.iter().enumerate() {
                    let item_value = self.extract_aggregate_value(
                        output,
                        &value,
                        index,
                        element.as_ref().clone(),
                        item_llvm_ty.clone(),
                    );
                    self.bind_cleanup_pattern(output, *item, item_value, span);
                }
            }
            PatternKind::Struct { fields, .. } => {
                let field_layouts = self
                    .emitter
                    .struct_field_lowerings(&value.ty, span, "cleanup struct pattern")
                    .unwrap_or_else(|_| {
                        panic!(
                            "supported cleanup lowering at {span:?} should only destructure struct cleanup values with struct patterns"
                        )
                    });
                for field in fields {
                    let (index, field_layout) = field_layouts
                        .iter()
                        .enumerate()
                        .find(|(_, candidate)| candidate.name == field.name)
                        .unwrap_or_else(|| {
                            panic!(
                                "supported cleanup lowering at {span:?} should only destructure cleanup struct patterns with known fields"
                            )
                        });
                    let field_value = self.extract_aggregate_value(
                        output,
                        &value,
                        index,
                        field_layout.ty.clone(),
                        field_layout.llvm_ty.clone(),
                    );
                    self.bind_cleanup_pattern(output, field.pattern, field_value, span);
                }
            }
            PatternKind::Wildcard => {}
            _ => panic!(
                "supported cleanup lowering at {span:?} should only destructure binding, wildcard, tuple, fixed-array, or struct cleanup patterns"
            ),
        }
    }

    /// Render the test for one aggregate `match` arm pattern.
    ///
    /// The pattern's destructuring is walked exactly like [`Self::bind_pattern_value`]
    /// walks it, but every literal leaf contributes an `icmp eq` instead of a
    /// binding, and the leaf tests are combined with `and i1`. Returns `None` when
    /// the pattern has no literal leaf, i.e. when it always matches.
    fn render_destructure_pattern_condition(
        &mut self,
        output: &mut String,
        pattern: hir::PatternId,
        value: &LoweredValue,
        span: Span,
    ) -> Option<LoweredValue> {
        // The tests below compare against the value's own type, so an aliased
        // aggregate is tested as the type it expands to.
        let value = &LoweredValue {
            ty: transparent_backend_value_ty(
                self.emitter.input.hir,
                self.emitter.input.resolution,
                &value.ty,
            ),
            ..value.clone()
        };
        match pattern_kind(self.emitter.input.hir, pattern) {
            PatternKind::Integer(_) | PatternKind::Path(_) => {
                let literal = supported_integer_match_pattern(
                    self.emitter.input.hir,
                    self.emitter.input.resolution,
                    pattern,
                );
                if let Some(literal) = literal
                    && is_integer_ty(&value.ty)
                {
                    return Some(self.render_destructure_scalar_test(
                        output,
                        value.clone(),
                        literal,
                        span,
                    ));
                }
                if let Some(variant_index) = self.enum_pattern_variant_index(pattern, &value.ty) {
                    return Some(self.render_enum_tag_test(
                        output,
                        value.clone(),
                        variant_index,
                        span,
                    ));
                }
                let literal = supported_bool_match_pattern(
                    self.emitter.input.hir,
                    self.emitter.input.resolution,
                    pattern,
                );
                match literal {
                    Some(SupportedBoolMatchPattern::True) => {
                        Some(self.render_destructure_scalar_test(
                            output,
                            value.clone(),
                            "1".to_owned(),
                            span,
                        ))
                    }
                    Some(SupportedBoolMatchPattern::False) => {
                        Some(self.render_destructure_scalar_test(
                            output,
                            value.clone(),
                            "0".to_owned(),
                            span,
                        ))
                    }
                    Some(SupportedBoolMatchPattern::CatchAll) | None => None,
                }
            }
            PatternKind::Bool(literal) => {
                let literal = if *literal { "1" } else { "0" };
                Some(self.render_destructure_scalar_test(
                    output,
                    value.clone(),
                    literal.to_owned(),
                    span,
                ))
            }
            PatternKind::Tuple(items) => {
                let Ty::Tuple(item_tys) = &value.ty else {
                    panic!(
                        "supported match-pattern lowering at {span:?} should only destructure tuple values with tuple patterns"
                    );
                };
                assert_eq!(
                    items.len(),
                    item_tys.len(),
                    "supported match-pattern lowering at {span:?} should only destructure tuple values with matching arity"
                );
                let mut condition = None;
                for (index, (item, item_ty)) in items.iter().zip(item_tys.iter()).enumerate() {
                    let item_llvm_ty = self
                        .emitter
                        .lower_llvm_type(item_ty, span, "tuple pattern item")
                        .expect(
                            "supported match-pattern lowering should lower tuple pattern items",
                        );
                    let item_value = self.extract_aggregate_value(
                        output,
                        value,
                        index,
                        item_ty.clone(),
                        item_llvm_ty,
                    );
                    condition = self.render_destructure_condition_step(
                        output,
                        condition,
                        *item,
                        &item_value,
                        span,
                    );
                }
                condition
            }
            PatternKind::Array(items) => {
                let Ty::Array { element, len } = &value.ty else {
                    panic!(
                        "supported match-pattern lowering at {span:?} should only destructure fixed-array values with fixed-array patterns"
                    );
                };
                let len = known_array_len(len).expect(
                    "supported match-pattern lowering should only destructure concrete fixed-array values",
                );
                assert_eq!(
                    items.len(),
                    len,
                    "supported match-pattern lowering at {span:?} should only destructure fixed-array values with matching arity"
                );
                let item_llvm_ty = self
                    .emitter
                    .lower_llvm_type(element, span, "fixed-array pattern item")
                    .expect(
                        "supported match-pattern lowering should lower fixed-array pattern items",
                    );
                let mut condition = None;
                for (index, item) in items.iter().enumerate() {
                    let item_value = self.extract_aggregate_value(
                        output,
                        value,
                        index,
                        element.as_ref().clone(),
                        item_llvm_ty.clone(),
                    );
                    condition = self.render_destructure_condition_step(
                        output,
                        condition,
                        *item,
                        &item_value,
                        span,
                    );
                }
                condition
            }
            PatternKind::Struct { fields, .. } => {
                if matches!(
                    &value.ty,
                    Ty::Item { item_id, .. }
                        if matches!(&self.emitter.input.hir.item(*item_id).kind, ItemKind::Enum(_))
                ) {
                    let PatternKind::Struct { path, .. } =
                        pattern_kind(self.emitter.input.hir, pattern)
                    else {
                        unreachable!("checked struct pattern")
                    };
                    let Some((_, variant_index)) = self.enum_pattern_variant(path, &value.ty)
                    else {
                        panic!(
                            "supported match-pattern lowering at {span:?} should only test struct patterns on enum values with dispatchable variants"
                        );
                    };
                    let condition =
                        self.render_enum_tag_test(output, value.clone(), variant_index, span);
                    let sub_patterns = fields.iter().map(|field| field.pattern).collect::<Vec<_>>();
                    return self.render_enum_payload_field_conditions(
                        output,
                        condition,
                        pattern,
                        &sub_patterns,
                        value,
                        span,
                    );
                }
                let field_layouts = self
                    .emitter
                    .struct_field_lowerings(&value.ty, span, "struct pattern")
                    .unwrap_or_else(|_| {
                        panic!(
                            "supported match-pattern lowering at {span:?} should only destructure struct values with struct patterns"
                        )
                    });
                let mut condition = None;
                for field in fields {
                    let (index, field_layout) = field_layouts
                        .iter()
                        .enumerate()
                        .find(|(_, candidate)| candidate.name == field.name)
                        .unwrap_or_else(|| {
                            panic!(
                                "supported match-pattern lowering at {span:?} should only destructure struct patterns with known fields"
                            )
                        });
                    let field_value = self.extract_aggregate_value(
                        output,
                        value,
                        index,
                        field_layout.ty.clone(),
                        field_layout.llvm_ty.clone(),
                    );
                    condition = self.render_destructure_condition_step(
                        output,
                        condition,
                        field.pattern,
                        &field_value,
                        span,
                    );
                }
                condition
            }
            PatternKind::TupleStruct { path, items } => {
                let Some((_, variant_index)) = self.enum_pattern_variant(path, &value.ty) else {
                    panic!(
                        "supported match-pattern lowering at {span:?} should only test tuple-struct patterns on enum values"
                    );
                };
                let condition =
                    self.render_enum_tag_test(output, value.clone(), variant_index, span);
                self.render_enum_payload_field_conditions(
                    output, condition, pattern, items, value, span,
                )
            }

            PatternKind::Binding(_) | PatternKind::Wildcard => None,
            _ => panic!(
                "supported match-pattern lowering at {span:?} should only test binding, wildcard, literal, tuple, fixed-array, struct, or enum variant patterns"
            ),
        }
    }

    /// The variant index a variant pattern names on an enum value, if it names one.
    fn enum_pattern_variant_index(&self, pattern: hir::PatternId, ty: &Ty) -> Option<usize> {
        let path = match pattern_kind(self.emitter.input.hir, pattern) {
            PatternKind::Path(path) => path,
            _ => return None,
        };
        self.enum_pattern_variant(path, ty)
            .map(|(_, variant_index)| variant_index)
    }

    /// The lowered variant and its index for a variant pattern applied to an enum value.
    fn enum_pattern_variant(&self, path: &ql_ast::Path, ty: &Ty) -> Option<(EnumLowering, usize)> {
        let enum_lowering = self
            .emitter
            .enum_lowering(ty, Span::default(), "enum match pattern")
            .ok()?;
        let (variant_index, _) = self
            .emitter
            .enum_variant_lowering_for_path(
                &enum_lowering,
                path,
                ty,
                Span::default(),
                "enum match pattern",
            )
            .ok()?;
        Some((enum_lowering, variant_index))
    }

    /// Render the test of one enum value's tag against a variant index.
    fn render_enum_tag_test(
        &mut self,
        output: &mut String,
        value: LoweredValue,
        variant_index: usize,
        _span: Span,
    ) -> LoweredValue {
        let tag = self.fresh_temp();
        let _ = writeln!(
            output,
            "  {tag} = extractvalue {} {}, 0",
            value.llvm_ty, value.repr
        );
        let compare = self.fresh_temp();
        let _ = writeln!(output, "  {compare} = icmp eq i64 {tag}, {variant_index}");
        LoweredValue {
            ty: Ty::Builtin(BuiltinType::Bool),
            llvm_ty: "i1".to_owned(),
            repr: compare,
        }
    }

    /// Extend `condition` with the payload tests of an enum variant pattern.
    ///
    /// The payload fields are loaded exactly like [`Self::bind_pattern_value`]
    /// loads them, and each sub-pattern's own tests are combined with `and i1`.
    fn render_enum_payload_field_conditions(
        &mut self,
        output: &mut String,
        mut condition: LoweredValue,
        pattern: hir::PatternId,
        sub_patterns: &[hir::PatternId],
        value: &LoweredValue,
        span: Span,
    ) -> Option<LoweredValue> {
        let (enum_lowering, _) = {
            let path = match pattern_kind(self.emitter.input.hir, pattern) {
                PatternKind::Path(path)
                | PatternKind::TupleStruct { path, .. }
                | PatternKind::Struct { path, .. } => path,
                _ => panic!(
                    "supported match-pattern lowering at {span:?} should only test enum variant patterns"
                ),
            };
            self.enum_pattern_variant(path, &value.ty).expect(
                "supported match-pattern lowering should only test enum variants that lower",
            )
        };
        let variant = {
            let path = match pattern_kind(self.emitter.input.hir, pattern) {
                PatternKind::Path(path)
                | PatternKind::TupleStruct { path, .. }
                | PatternKind::Struct { path, .. } => path,
                _ => unreachable!("checked enum variant pattern"),
            };
            let (_, variant) = self
                .emitter
                .enum_variant_lowering_for_path(
                    &enum_lowering,
                    path,
                    &value.ty,
                    span,
                    "enum match pattern",
                )
                .expect("supported match-pattern lowering should only test known enum variants");
            variant
        };
        assert_eq!(
            sub_patterns.len(),
            variant.fields.len(),
            "supported match-pattern lowering at {span:?} should only test enum variant patterns with matching arity"
        );
        if sub_patterns.is_empty() {
            return Some(condition);
        }
        let enum_slot = self.materialize_loadable_value_slot(output, value);
        let payload_ptr =
            self.enum_variant_payload_ptr(output, &enum_slot, &enum_lowering, variant);
        let payload_llvm_ty = variant
            .payload_llvm_ty
            .clone()
            .expect("enum variant patterns with fields should have payloads");
        let mut current = Some(condition);
        for (index, (sub_pattern, field)) in
            sub_patterns.iter().zip(variant.fields.iter()).enumerate()
        {
            let field_ptr = self.fresh_temp();
            let _ = writeln!(
                output,
                "  {field_ptr} = getelementptr inbounds {payload_llvm_ty}, ptr {payload_ptr}, i32 0, i32 {index}"
            );
            let field_value =
                self.render_loaded_pointer_value(output, field_ptr, field.ty.clone(), span);
            current = self.render_destructure_condition_step(
                output,
                current,
                *sub_pattern,
                &field_value,
                span,
            );
        }
        condition = current.expect("enum payload conditions stay present");
        Some(condition)
    }

    fn render_destructure_condition_step(
        &mut self,
        output: &mut String,
        condition: Option<LoweredValue>,
        pattern: hir::PatternId,
        value: &LoweredValue,
        span: Span,
    ) -> Option<LoweredValue> {
        let Some(next) = self.render_destructure_pattern_condition(output, pattern, value, span)
        else {
            return condition;
        };
        let Some(previous) = condition else {
            return Some(next);
        };
        let combined = self.fresh_temp();
        let _ = writeln!(
            output,
            "  {combined} = and i1 {}, {}",
            previous.repr, next.repr
        );
        Some(LoweredValue {
            ty: Ty::Builtin(BuiltinType::Bool),
            llvm_ty: "i1".to_owned(),
            repr: combined,
        })
    }

    fn render_destructure_scalar_test(
        &mut self,
        output: &mut String,
        value: LoweredValue,
        literal: String,
        _span: Span,
    ) -> LoweredValue {
        let opcode = compare_opcode(BinaryOp::EqEq, &value.ty);
        let temp = self.fresh_temp();
        let _ = writeln!(
            output,
            "  {temp} = {opcode} {} {}, {literal}",
            value.llvm_ty, value.repr
        );
        LoweredValue {
            ty: Ty::Builtin(BuiltinType::Bool),
            llvm_ty: "i1".to_owned(),
            repr: temp,
        }
    }

    fn bind_pattern_value(
        &mut self,
        output: &mut String,
        pattern: hir::PatternId,
        mut value: LoweredValue,
        span: Span,
    ) {
        // A pattern destructures the type its value actually has, so an aliased
        // value must be destructured as its target: a `PatternKind::Struct` on an
        // aliased enum is an enum payload pattern, not a struct pattern.
        value.ty = transparent_backend_value_ty(
            self.emitter.input.hir,
            self.emitter.input.resolution,
            &value.ty,
        );
        match pattern_kind(self.emitter.input.hir, pattern) {
            PatternKind::Binding(local) => {
                let binding_local = self
                    .body
                    .local_ids()
                    .find(|candidate| {
                        matches!(
                            self.body.local(*candidate).origin,
                            LocalOrigin::Binding(hir_local) if hir_local == *local
                        )
                    })
                    .expect("binding local should exist in MIR body");
                // A `Void`-typed binding carries no value, so it has no slot to
                // store one into: the local is slot-less, exactly like the value
                // it names. This is only reachable through a destructured enum
                // payload (a `Void` local of its own is rejected earlier), and
                // the payload's zero bytes are already consumed by the GEP.
                if !is_void_ty(&value.ty) {
                    let _ = writeln!(
                        output,
                        "  store {} {}, ptr {}",
                        value.llvm_ty,
                        value.repr,
                        llvm_slot_name(self.body, binding_local)
                    );
                }
            }
            PatternKind::Tuple(items) => {
                let Ty::Tuple(item_tys) = &value.ty else {
                    panic!(
                        "supported bind-pattern lowering at {span:?} should only destructure tuple values with tuple patterns"
                    );
                };
                assert_eq!(
                    items.len(),
                    item_tys.len(),
                    "supported bind-pattern lowering at {span:?} should only destructure tuple values with matching arity"
                );
                for (index, (item, item_ty)) in items.iter().zip(item_tys.iter()).enumerate() {
                    let item_llvm_ty = self
                        .emitter
                        .lower_llvm_type(item_ty, span, "tuple pattern item")
                        .expect("supported bind-pattern lowering should lower tuple pattern items");
                    let item_value = self.extract_aggregate_value(
                        output,
                        &value,
                        index,
                        item_ty.clone(),
                        item_llvm_ty,
                    );
                    self.bind_pattern_value(output, *item, item_value, span);
                }
            }
            PatternKind::Array(items) => {
                let Ty::Array { element, len } = &value.ty else {
                    panic!(
                        "supported bind-pattern lowering at {span:?} should only destructure fixed-array values with fixed-array patterns"
                    );
                };
                let len = known_array_len(len).expect(
                    "supported bind-pattern lowering should only destructure concrete fixed-array values",
                );
                assert_eq!(
                    items.len(),
                    len,
                    "supported bind-pattern lowering at {span:?} should only destructure fixed-array values with matching arity"
                );
                let item_llvm_ty = self
                    .emitter
                    .lower_llvm_type(element, span, "fixed-array pattern item")
                    .expect(
                        "supported bind-pattern lowering should lower fixed-array pattern items",
                    );
                for (index, item) in items.iter().enumerate() {
                    let item_value = self.extract_aggregate_value(
                        output,
                        &value,
                        index,
                        element.as_ref().clone(),
                        item_llvm_ty.clone(),
                    );
                    self.bind_pattern_value(output, *item, item_value, span);
                }
            }
            PatternKind::TupleStruct { path, items } => {
                let enum_lowering = self
                    .emitter
                    .enum_lowering(&value.ty, span, "tuple-struct pattern")
                    .unwrap_or_else(|_| {
                        panic!(
                            "supported bind-pattern lowering at {span:?} should only destructure enum values with tuple-struct patterns"
                        )
                    });
                let (_, variant) = self
                    .emitter
                    .enum_variant_lowering_for_path(
                        &enum_lowering,
                        path,
                        &value.ty,
                        span,
                        "tuple-struct pattern",
                    )
                    .unwrap_or_else(|_| {
                        panic!(
                            "supported bind-pattern lowering at {span:?} should only destructure known enum variants"
                        )
                    });
                assert_eq!(
                    items.len(),
                    variant.fields.len(),
                    "supported bind-pattern lowering at {span:?} should only destructure tuple-struct patterns with matching arity"
                );
                let enum_slot = self.materialize_loadable_value_slot(output, &value);
                let payload_ptr =
                    self.enum_variant_payload_ptr(output, &enum_slot, &enum_lowering, variant);
                for (index, (item, field)) in items.iter().zip(variant.fields.iter()).enumerate() {
                    let field_ptr = self.fresh_temp();
                    let _ = writeln!(
                        output,
                        "  {field_ptr} = getelementptr inbounds {}, ptr {payload_ptr}, i32 0, i32 {index}",
                        variant
                            .payload_llvm_ty
                            .as_ref()
                            .expect("tuple enum patterns should have payloads")
                    );
                    let field_value =
                        self.render_loaded_pointer_value(output, field_ptr, field.ty.clone(), span);
                    self.bind_pattern_value(output, *item, field_value, span);
                }
            }
            PatternKind::Struct { fields, .. } => {
                if matches!(
                    &value.ty,
                    Ty::Item { item_id, .. }
                        if matches!(&self.emitter.input.hir.item(*item_id).kind, ItemKind::Enum(_))
                ) {
                    let enum_lowering = self
                        .emitter
                        .enum_lowering(&value.ty, span, "struct pattern")
                        .unwrap_or_else(|_| {
                            panic!(
                                "supported bind-pattern lowering at {span:?} should only destructure enum values with struct patterns"
                            )
                        });
                    let path = match pattern_kind(self.emitter.input.hir, pattern) {
                        PatternKind::Struct { path, .. } => path,
                        _ => unreachable!("checked struct pattern"),
                    };
                    let (_, variant) = self
                        .emitter
                        .enum_variant_lowering_for_path(
                            &enum_lowering,
                            path,
                            &value.ty,
                            span,
                            "struct pattern",
                        )
                        .unwrap_or_else(|_| {
                            panic!(
                                "supported bind-pattern lowering at {span:?} should only destructure known enum variants"
                            )
                        });
                    let enum_slot = self.materialize_loadable_value_slot(output, &value);
                    let payload_ptr =
                        self.enum_variant_payload_ptr(output, &enum_slot, &enum_lowering, variant);
                    for field in fields {
                        let (index, field_layout) = variant
                            .fields
                            .iter()
                            .enumerate()
                            .find(|(_, candidate)| candidate.name.as_deref() == Some(field.name.as_str()))
                            .unwrap_or_else(|| {
                                panic!(
                                    "supported bind-pattern lowering at {span:?} should only destructure struct patterns with known fields"
                                )
                            });
                        let field_ptr = self.fresh_temp();
                        let _ = writeln!(
                            output,
                            "  {field_ptr} = getelementptr inbounds {}, ptr {payload_ptr}, i32 0, i32 {index}",
                            variant
                                .payload_llvm_ty
                                .as_ref()
                                .expect("struct enum patterns should have payloads")
                        );
                        let field_value = self.render_loaded_pointer_value(
                            output,
                            field_ptr,
                            field_layout.ty.clone(),
                            span,
                        );
                        self.bind_pattern_value(output, field.pattern, field_value, span);
                    }
                } else {
                    let field_layouts = self
                        .emitter
                        .struct_field_lowerings(&value.ty, span, "struct pattern")
                        .unwrap_or_else(|_| {
                            panic!(
                                "supported bind-pattern lowering at {span:?} should only destructure struct values with struct patterns"
                            )
                        });
                    for field in fields {
                        let (index, field_layout) = field_layouts
                            .iter()
                            .enumerate()
                            .find(|(_, candidate)| candidate.name == field.name)
                            .unwrap_or_else(|| {
                                panic!(
                                    "supported bind-pattern lowering at {span:?} should only destructure struct patterns with known fields"
                                )
                            });
                        let field_value = self.extract_aggregate_value(
                            output,
                            &value,
                            index,
                            field_layout.ty.clone(),
                            field_layout.llvm_ty.clone(),
                        );
                        self.bind_pattern_value(output, field.pattern, field_value, span);
                    }
                }
            }
            PatternKind::Path(_)
            | PatternKind::Integer(_)
            | PatternKind::String(_)
            | PatternKind::Bool(_)
            | PatternKind::Wildcard => {}
            _ => panic!(
                "supported bind-pattern lowering at {span:?} should only destructure binding, wildcard, tuple, tuple-struct, fixed-array, or struct patterns"
            ),
        }
    }

    fn materialize_loadable_value_slot(
        &mut self,
        output: &mut String,
        value: &LoweredValue,
    ) -> String {
        let slot = self.fresh_temp();
        let _ = writeln!(output, "  {slot} = alloca {}", value.llvm_ty);
        let _ = writeln!(
            output,
            "  store {} {}, ptr {slot}",
            value.llvm_ty, value.repr
        );
        slot
    }

    fn enum_variant_payload_ptr(
        &mut self,
        output: &mut String,
        enum_slot: &str,
        enum_lowering: &EnumLowering,
        variant: &EnumVariantLowering,
    ) -> String {
        assert!(
            variant.payload_llvm_ty.is_some() && enum_lowering.storage.is_some(),
            "enum payload pointer requests should only happen for payload-bearing variants"
        );
        let payload_storage_ptr = self.fresh_temp();
        let _ = writeln!(
            output,
            "  {payload_storage_ptr} = getelementptr inbounds {}, ptr {enum_slot}, i32 0, i32 1",
            enum_lowering.llvm_ty
        );
        payload_storage_ptr
    }

    fn extract_aggregate_value(
        &mut self,
        output: &mut String,
        aggregate: &LoweredValue,
        index: usize,
        ty: Ty,
        llvm_ty: String,
    ) -> LoweredValue {
        let temp = self.fresh_temp();
        let _ = writeln!(
            output,
            "  {temp} = extractvalue {} {}, {index}",
            aggregate.llvm_ty, aggregate.repr
        );
        LoweredValue {
            ty,
            llvm_ty,
            repr: temp,
        }
    }

    fn render_cleanup_while(
        &mut self,
        output: &mut String,
        condition: hir::ExprId,
        body: hir::BlockId,
        span: Span,
    ) {
        let cond_label = self.fresh_label("cleanup_while_cond");
        let body_label = self.fresh_label("cleanup_while_body");
        let end_label = self.fresh_label("cleanup_while_end");
        let _ = writeln!(output, "  br label %{cond_label}");
        let _ = writeln!(output, "{cond_label}:");
        let condition = self.render_bool_guard_expr(output, condition, span, None);
        let _ = writeln!(
            output,
            "  br i1 {}, label %{body_label}, label %{end_label}",
            condition.repr
        );
        let _ = writeln!(output, "{body_label}:");
        self.cleanup_loop_labels.push(CleanupLoopLabels {
            continue_label: cond_label.clone(),
            break_label: end_label.clone(),
        });
        self.cleanup_path_open = true;
        self.render_cleanup_block(output, body, span);
        let body_falls_through = self.cleanup_path_open;
        self.cleanup_loop_labels.pop();
        if body_falls_through {
            let _ = writeln!(output, "  br label %{cond_label}");
        }
        let _ = writeln!(output, "{end_label}:");
        self.cleanup_path_open = true;
    }

    fn render_cleanup_loop(&mut self, output: &mut String, body: hir::BlockId, span: Span) {
        let body_label = self.fresh_label("cleanup_loop_body");
        let end_label = self.fresh_label("cleanup_loop_end");
        let _ = writeln!(output, "  br label %{body_label}");
        let _ = writeln!(output, "{body_label}:");
        self.cleanup_loop_labels.push(CleanupLoopLabels {
            continue_label: body_label.clone(),
            break_label: end_label.clone(),
        });
        self.cleanup_path_open = true;
        self.render_cleanup_block(output, body, span);
        let body_falls_through = self.cleanup_path_open;
        self.cleanup_loop_labels.pop();
        if body_falls_through {
            let _ = writeln!(output, "  br label %{body_label}");
        }
        let _ = writeln!(output, "{end_label}:");
        self.cleanup_path_open = true;
    }

    fn render_cleanup_for(
        &mut self,
        output: &mut String,
        is_await: bool,
        pattern: hir::PatternId,
        iterable: hir::ExprId,
        body: hir::BlockId,
        span: Span,
    ) {
        let iterable_ty = self
            .emitter
            .input
            .typeck
            .expr_ty(iterable)
            .cloned()
            .unwrap_or_else(|| {
                panic!("supported cleanup lowering at {span:?} should type-check cleanup `for` iterables")
            });
        let (iterable_kind, element_ty, iterable_len) =
            cleanup_for_iterable_shape(&iterable_ty).unwrap_or_else(|| {
                panic!(
                    "supported cleanup lowering at {span:?} should only render fixed-shape cleanup `for` iterables"
                )
            });
        let (item_ty, auto_await_task_elements) = if is_await {
            match &element_ty {
                Ty::TaskHandle(result_ty) => ((**result_ty).clone(), true),
                _ => (element_ty.clone(), false),
            }
        } else {
            (element_ty.clone(), false)
        };
        let rendered_iterable =
            self.render_cleanup_value_expr(output, iterable, &iterable_ty, span);
        let iterable_slot = self.fresh_temp();
        let _ = writeln!(
            output,
            "  {iterable_slot} = alloca {}",
            rendered_iterable.llvm_ty
        );
        let _ = writeln!(
            output,
            "  store {} {}, ptr {iterable_slot}",
            rendered_iterable.llvm_ty, rendered_iterable.repr
        );

        match iterable_kind {
            SupportedForLoopIterableKind::Array => {
                self.render_cleanup_array_for(
                    output,
                    iterable_slot,
                    &iterable_ty,
                    &element_ty,
                    &item_ty,
                    auto_await_task_elements,
                    iterable_len,
                    pattern,
                    body,
                    span,
                );
            }
            SupportedForLoopIterableKind::String => {
                self.render_cleanup_string_for(
                    output,
                    iterable_slot,
                    &iterable_ty,
                    &item_ty,
                    auto_await_task_elements,
                    pattern,
                    body,
                    span,
                );
            }
            SupportedForLoopIterableKind::Tuple => {
                self.render_cleanup_tuple_for(
                    output,
                    iterable_slot,
                    &iterable_ty,
                    &element_ty,
                    &item_ty,
                    auto_await_task_elements,
                    iterable_len,
                    pattern,
                    body,
                    span,
                );
            }
        }
    }

    fn render_cleanup_array_for(
        &mut self,
        output: &mut String,
        iterable_slot: String,
        iterable_ty: &Ty,
        element_ty: &Ty,
        item_ty: &Ty,
        auto_await_task_elements: bool,
        iterable_len: usize,
        pattern: hir::PatternId,
        body: hir::BlockId,
        span: Span,
    ) {
        let iterable_llvm_ty = self
            .emitter
            .lower_llvm_type(iterable_ty, span, "cleanup for iterable")
            .expect("supported cleanup lowering should lower cleanup `for` array iterables");
        let element_llvm_ty = self
            .emitter
            .lower_llvm_type(element_ty, span, "cleanup for item")
            .expect("supported cleanup lowering should lower cleanup `for` array items");
        let index_slot = self.fresh_temp();
        let cond_label = self.fresh_label("cleanup_for_cond");
        let body_label = self.fresh_label("cleanup_for_body");
        let step_label = self.fresh_label("cleanup_for_step");
        let end_label = self.fresh_label("cleanup_for_end");
        let _ = writeln!(output, "  {index_slot} = alloca i64");
        let _ = writeln!(output, "  store i64 0, ptr {index_slot}");
        let _ = writeln!(output, "  br label %{cond_label}");
        let _ = writeln!(output, "{cond_label}:");
        let index = self.fresh_temp();
        let continue_flag = self.fresh_temp();
        let _ = writeln!(output, "  {index} = load i64, ptr {index_slot}");
        let _ = writeln!(
            output,
            "  {continue_flag} = icmp ult i64 {index}, {iterable_len}"
        );
        let _ = writeln!(
            output,
            "  br i1 {continue_flag}, label %{body_label}, label %{end_label}"
        );
        let _ = writeln!(output, "{body_label}:");
        let item_ptr = self.fresh_temp();
        let item_repr = self.fresh_temp();
        let _ = writeln!(
            output,
            "  {item_ptr} = getelementptr inbounds {iterable_llvm_ty}, ptr {iterable_slot}, i64 0, i64 {index}"
        );
        let _ = writeln!(
            output,
            "  {item_repr} = load {element_llvm_ty}, ptr {item_ptr}"
        );
        self.render_cleanup_for_item(
            output,
            pattern,
            LoweredValue {
                ty: element_ty.clone(),
                llvm_ty: element_llvm_ty.clone(),
                repr: item_repr,
            },
            item_ty,
            auto_await_task_elements,
            step_label.clone(),
            end_label.clone(),
            body,
            span,
        );
        let body_falls_through = self.cleanup_path_open;
        if body_falls_through {
            let _ = writeln!(output, "  br label %{step_label}");
        }
        let _ = writeln!(output, "{step_label}:");
        let next_index = self.fresh_temp();
        let _ = writeln!(output, "  {next_index} = add i64 {index}, 1");
        let _ = writeln!(output, "  store i64 {next_index}, ptr {index_slot}");
        let _ = writeln!(output, "  br label %{cond_label}");
        let _ = writeln!(output, "{end_label}:");
        self.cleanup_path_open = true;
    }

    #[allow(clippy::too_many_arguments)]
    fn render_cleanup_string_for(
        &mut self,
        output: &mut String,
        iterable_slot: String,
        iterable_ty: &Ty,
        item_ty: &Ty,
        auto_await_task_elements: bool,
        pattern: hir::PatternId,
        body: hir::BlockId,
        span: Span,
    ) {
        let iterable_llvm_ty = self
            .emitter
            .lower_llvm_type(iterable_ty, span, "cleanup for iterable")
            .expect("supported cleanup lowering should lower cleanup `for` string iterables");
        let index_slot = self.fresh_temp();
        let len_slot = self.fresh_temp();
        let cond_label = self.fresh_label("cleanup_for_cond");
        let body_label = self.fresh_label("cleanup_for_body");
        let step_label = self.fresh_label("cleanup_for_step");
        let end_label = self.fresh_label("cleanup_for_end");
        let len_ptr_ptr = self.fresh_temp();
        let _ = writeln!(
            output,
            "  {len_ptr_ptr} = getelementptr inbounds {iterable_llvm_ty}, ptr {iterable_slot}, i32 0, i32 1"
        );
        let len = self.fresh_temp();
        let _ = writeln!(output, "  {len} = load i64, ptr {len_ptr_ptr}");
        let _ = writeln!(output, "  {index_slot} = alloca i64");
        let _ = writeln!(output, "  {len_slot} = alloca i64");
        let _ = writeln!(output, "  store i64 {len}, ptr {len_slot}");
        let _ = writeln!(output, "  store i64 0, ptr {index_slot}");
        let _ = writeln!(output, "  br label %{cond_label}");
        let _ = writeln!(output, "{cond_label}:");
        let index = self.fresh_temp();
        let continue_flag = self.fresh_temp();
        let _ = writeln!(output, "  {index} = load i64, ptr {index_slot}");
        let bound = self.fresh_temp();
        let _ = writeln!(output, "  {bound} = load i64, ptr {len_slot}");
        let _ = writeln!(output, "  {continue_flag} = icmp ult i64 {index}, {bound}");
        let _ = writeln!(
            output,
            "  br i1 {continue_flag}, label %{body_label}, label %{end_label}"
        );
        let _ = writeln!(output, "{body_label}:");
        let data_ptr_ptr = self.fresh_temp();
        let _ = writeln!(
            output,
            "  {data_ptr_ptr} = getelementptr inbounds {iterable_llvm_ty}, ptr {iterable_slot}, i32 0, i32 0"
        );
        let data_ptr = self.fresh_temp();
        let _ = writeln!(output, "  {data_ptr} = load ptr, ptr {data_ptr_ptr}");
        let byte_ptr = self.fresh_temp();
        let _ = writeln!(
            output,
            "  {byte_ptr} = getelementptr inbounds i8, ptr {data_ptr}, i64 {index}"
        );
        let byte = self.fresh_temp();
        let _ = writeln!(output, "  {byte} = load i8, ptr {byte_ptr}");
        let item_repr = self.fresh_temp();
        let _ = writeln!(output, "  {item_repr} = zext i8 {byte} to i64");
        self.render_cleanup_for_item(
            output,
            pattern,
            LoweredValue {
                ty: Ty::Builtin(BuiltinType::Int),
                llvm_ty: "i64".to_owned(),
                repr: item_repr,
            },
            item_ty,
            auto_await_task_elements,
            step_label.clone(),
            end_label.clone(),
            body,
            span,
        );
        let body_falls_through = self.cleanup_path_open;
        if body_falls_through {
            let _ = writeln!(output, "  br label %{step_label}");
        }
        let _ = writeln!(output, "{step_label}:");
        let next_index = self.fresh_temp();
        let _ = writeln!(output, "  {next_index} = add i64 {index}, 1");
        let _ = writeln!(output, "  store i64 {next_index}, ptr {index_slot}");
        let _ = writeln!(output, "  br label %{cond_label}");
        let _ = writeln!(output, "{end_label}:");
        self.cleanup_path_open = true;
    }

    fn render_cleanup_tuple_for(
        &mut self,
        output: &mut String,
        iterable_slot: String,
        iterable_ty: &Ty,
        element_ty: &Ty,
        item_ty: &Ty,
        auto_await_task_elements: bool,
        iterable_len: usize,
        pattern: hir::PatternId,
        body: hir::BlockId,
        span: Span,
    ) {
        let iterable_llvm_ty = self
            .emitter
            .lower_llvm_type(iterable_ty, span, "cleanup for iterable")
            .expect("supported cleanup lowering should lower cleanup `for` tuple iterables");
        let element_llvm_ty = self
            .emitter
            .lower_llvm_type(element_ty, span, "cleanup for item")
            .expect("supported cleanup lowering should lower cleanup `for` tuple items");
        let end_label = self.fresh_label("cleanup_for_end");
        let mut item_label = self.fresh_label("cleanup_for_tuple_item");
        let _ = writeln!(output, "  br label %{item_label}");

        for index in 0..iterable_len {
            let _ = writeln!(output, "{item_label}:");
            let item_ptr = self.fresh_temp();
            let item_repr = self.fresh_temp();
            let next_label = if index + 1 < iterable_len {
                self.fresh_label("cleanup_for_tuple_item")
            } else {
                end_label.clone()
            };
            let _ = writeln!(
                output,
                "  {item_ptr} = getelementptr inbounds {iterable_llvm_ty}, ptr {iterable_slot}, i32 0, i32 {index}"
            );
            let _ = writeln!(
                output,
                "  {item_repr} = load {element_llvm_ty}, ptr {item_ptr}"
            );
            self.render_cleanup_for_item(
                output,
                pattern,
                LoweredValue {
                    ty: element_ty.clone(),
                    llvm_ty: element_llvm_ty.clone(),
                    repr: item_repr,
                },
                item_ty,
                auto_await_task_elements,
                next_label.clone(),
                end_label.clone(),
                body,
                span,
            );
            let body_falls_through = self.cleanup_path_open;
            if body_falls_through {
                let _ = writeln!(output, "  br label %{next_label}");
            }
            item_label = next_label;
        }

        let _ = writeln!(output, "{end_label}:");
        self.cleanup_path_open = true;
    }

    fn render_cleanup_for_item(
        &mut self,
        output: &mut String,
        pattern: hir::PatternId,
        element: LoweredValue,
        item_ty: &Ty,
        auto_await_task_elements: bool,
        continue_label: String,
        break_label: String,
        body: hir::BlockId,
        span: Span,
    ) {
        let item = if auto_await_task_elements {
            let handle_info = self.task_handle_info_for_ty(&element.ty, span);
            self.render_await_handle(output, element, handle_info, span)
                .expect("prepared cleanup `for await` lowering should produce an item value")
        } else {
            element
        };
        assert!(
            item_ty.compatible_with(&item.ty),
            "supported cleanup lowering at {span:?} should only bind compatible cleanup `for` items"
        );
        let binding_depth = self.cleanup_bindings.len();
        self.bind_cleanup_pattern(output, pattern, item, span);
        self.cleanup_loop_labels.push(CleanupLoopLabels {
            continue_label,
            break_label,
        });
        self.cleanup_path_open = true;
        let closure_binding_depth = self.cleanup_capturing_closure_bindings.len();
        self.render_cleanup_block(output, body, span);
        self.cleanup_loop_labels.pop();
        self.cleanup_bindings.truncate(binding_depth);
        self.cleanup_capturing_closure_bindings
            .truncate(closure_binding_depth);
    }

    fn render_cleanup_expr(&mut self, output: &mut String, expr_id: hir::ExprId, span: Span) {
        match &self.emitter.input.hir.expr(expr_id).kind {
            hir::ExprKind::Call { callee, args } => {
                let _ = self.render_cleanup_call(output, *callee, args, span);
            }
            hir::ExprKind::Block(block_id) | hir::ExprKind::Unsafe(block_id) => {
                self.render_cleanup_block(output, *block_id, span);
            }
            hir::ExprKind::Question(inner) | hir::ExprKind::Cast { expr: inner, .. } => {
                self.render_cleanup_expr(output, *inner, span);
            }
            hir::ExprKind::Unary {
                op: UnaryOp::Await,
                expr,
            } => {
                let _ = self.render_cleanup_await_expr(output, *expr, span);
            }
            hir::ExprKind::Unary {
                op: UnaryOp::Spawn,
                expr,
            } => {
                let _ = self.render_cleanup_spawn_expr(output, *expr, span);
            }
            hir::ExprKind::Binary {
                left,
                op: BinaryOp::Assign,
                right,
            } => {
                let _ = self.render_cleanup_assignment_expr(output, *left, *right, span);
            }
            hir::ExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                let condition = self.render_bool_guard_expr(output, *condition, span, None);
                let then_label = self.fresh_label("cleanup_then");
                let else_label = self.fresh_label("cleanup_else");
                let end_label = self.fresh_label("cleanup_end");
                let _ = writeln!(
                    output,
                    "  br i1 {}, label %{then_label}, label %{else_label}",
                    condition.repr
                );
                let _ = writeln!(output, "{then_label}:");
                self.cleanup_path_open = true;
                self.render_cleanup_block(output, *then_branch, span);
                if self.cleanup_path_open {
                    let _ = writeln!(output, "  br label %{end_label}");
                }
                let _ = writeln!(output, "{else_label}:");
                self.cleanup_path_open = true;
                if let Some(other) = else_branch {
                    self.render_cleanup_expr(output, *other, span);
                }
                if self.cleanup_path_open {
                    let _ = writeln!(output, "  br label %{end_label}");
                }
                let _ = writeln!(output, "{end_label}:");
                self.cleanup_path_open = true;
            }
            hir::ExprKind::Match { value, arms } => {
                self.render_cleanup_match_expr(output, *value, arms, span);
            }
            _ => panic!("prepared functions should not contain unsupported cleanup expressions"),
        }
    }

    fn render_cleanup_assignment_expr(
        &mut self,
        output: &mut String,
        target_expr: hir::ExprId,
        value_expr: hir::ExprId,
        span: Span,
    ) -> LoweredValue {
        let (place, target_ty) = guard_expr_place_with_ty(
            self.emitter.input.hir,
            self.emitter.input.resolution,
            self.body,
            &self.prepared.local_types,
            None,
            target_expr,
        )
        .unwrap_or_else(|| {
            panic!(
                "supported cleanup lowering at {span:?} should only assign through supported cleanup local/projection places"
            )
        });
        let rendered = self.render_cleanup_value_expr(output, value_expr, &target_ty, span);
        assert!(
            target_ty.compatible_with(&rendered.ty),
            "supported cleanup lowering at {span:?} should only store compatible cleanup assignment values"
        );
        let target_ptr = self.render_place_pointer(output, &place, span).0;
        let _ = writeln!(
            output,
            "  store {} {}, ptr {}",
            rendered.llvm_ty, rendered.repr, target_ptr
        );
        rendered
    }

    fn render_cleanup_value_if_expr(
        &mut self,
        output: &mut String,
        condition_expr: hir::ExprId,
        then_branch: hir::BlockId,
        else_expr: hir::ExprId,
        expected_ty: &Ty,
        span: Span,
    ) -> LoweredValue {
        let condition = self.render_bool_guard_expr(output, condition_expr, span, None);
        let result_llvm_ty = self
            .emitter
            .lower_llvm_type(expected_ty, span, "cleanup if value")
            .expect("supported cleanup lowering should lower cleanup if values");
        let result_slot = self.fresh_temp();
        let then_label = self.fresh_label("cleanup_then");
        let else_label = self.fresh_label("cleanup_else");
        let end_label = self.fresh_label("cleanup_end");
        let _ = writeln!(output, "  {result_slot} = alloca {result_llvm_ty}");
        let _ = writeln!(
            output,
            "  br i1 {}, label %{then_label}, label %{else_label}",
            condition.repr
        );

        let _ = writeln!(output, "{then_label}:");
        self.cleanup_path_open = true;
        let binding_depth = self.cleanup_bindings.len();
        let closure_binding_depth = self.cleanup_capturing_closure_bindings.len();
        let then_tail = self
            .render_cleanup_block_prefix(output, then_branch, span)
            .unwrap_or_else(|| {
                panic!(
                    "supported cleanup lowering at {span:?} should only render valued cleanup `if` branches with tails"
                )
            });
        let then_value = self.render_cleanup_value_expr(output, then_tail, expected_ty, span);
        self.cleanup_bindings.truncate(binding_depth);
        self.cleanup_capturing_closure_bindings
            .truncate(closure_binding_depth);
        let _ = writeln!(
            output,
            "  store {} {}, ptr {result_slot}",
            then_value.llvm_ty, then_value.repr
        );
        let _ = writeln!(output, "  br label %{end_label}");

        let _ = writeln!(output, "{else_label}:");
        self.cleanup_path_open = true;
        let else_value = self.render_cleanup_value_expr(output, else_expr, expected_ty, span);
        let _ = writeln!(
            output,
            "  store {} {}, ptr {result_slot}",
            else_value.llvm_ty, else_value.repr
        );
        let _ = writeln!(output, "  br label %{end_label}");

        let _ = writeln!(output, "{end_label}:");
        self.cleanup_path_open = true;
        self.render_loaded_pointer_value(output, result_slot, expected_ty.clone(), span)
    }

    fn render_cleanup_await_expr(
        &mut self,
        output: &mut String,
        task_expr: hir::ExprId,
        span: Span,
    ) -> LoweredValue {
        let task_ty = self
            .emitter
            .input
            .typeck
            .expr_ty(task_expr)
            .cloned()
            .unwrap_or_else(|| {
                panic!(
                    "supported cleanup lowering at {span:?} should type-check awaited cleanup task values"
                )
            });
        let handle_info = self.task_handle_info_for_ty(&task_ty, span);
        let rendered = self.render_cleanup_value_expr(output, task_expr, &task_ty, span);
        self.render_await_handle(output, rendered, handle_info, span)
            .expect("prepared cleanup await lowering should produce a value")
    }

    fn render_cleanup_spawn_expr(
        &mut self,
        output: &mut String,
        task_expr: hir::ExprId,
        span: Span,
    ) -> LoweredValue {
        let task_ty = self
            .emitter
            .input
            .typeck
            .expr_ty(task_expr)
            .cloned()
            .unwrap_or_else(|| {
                panic!(
                    "supported cleanup lowering at {span:?} should type-check spawned cleanup task values"
                )
            });
        let handle_info = self.task_handle_info_for_ty(&task_ty, span);
        let rendered = self.render_cleanup_value_expr(output, task_expr, &task_ty, span);
        self.render_spawn_handle(output, rendered, handle_info.result_ty)
            .expect("prepared cleanup spawn lowering should produce a value")
    }

    fn supported_direct_local_capturing_closure_for_expr(
        &self,
        expr_id: hir::ExprId,
    ) -> Option<mir::ClosureId> {
        direct_local_capturing_closure_for_expr(
            self.emitter.input.hir,
            self.emitter.input.resolution,
            self.body,
            &self.prepared.direct_local_capturing_closures,
            &self.cleanup_capturing_closure_bindings,
            expr_id,
        )
    }

    fn supported_direct_cleanup_capturing_closure_callee_for_expr(
        &self,
        expr_id: hir::ExprId,
    ) -> Option<CleanupDirectCapturingClosureExpr> {
        cleanup_direct_capturing_closure_callee_expr(
            self.emitter.input.hir,
            self.emitter.input.resolution,
            self.body,
            &self.prepared.direct_local_capturing_closures,
            &self.cleanup_capturing_closure_bindings,
            expr_id,
        )
    }

    fn cleanup_call_callee_return_ty(&self, callee_expr: hir::ExprId, span: Span) -> Ty {
        let callee_ty = self
            .emitter
            .input
            .typeck
            .expr_ty(callee_expr)
            .cloned()
            .unwrap_or_else(|| {
                panic!(
                    "supported cleanup lowering at {span:?} should type-check callable cleanup callees"
                )
            });
        let Ty::Callable { ret, .. } = callee_ty else {
            panic!(
                "supported cleanup lowering at {span:?} should only recurse through callable cleanup callees"
            );
        };
        ret.as_ref().clone()
    }

    fn render_cleanup_call_block_expr(
        &mut self,
        output: &mut String,
        block_id: hir::BlockId,
        args: &[hir::CallArg],
        span: Span,
    ) -> Option<LoweredValue> {
        if let Some(tail) = callable_elided_block_tail_expr(
            self.emitter.input.hir,
            self.emitter.input.resolution,
            block_id,
        ) {
            return self.render_cleanup_call(output, tail, args, span);
        }

        let binding_depth = self.cleanup_bindings.len();
        let closure_binding_depth = self.cleanup_capturing_closure_bindings.len();
        let tail = self
            .render_cleanup_block_prefix(output, block_id, span)
            .unwrap_or_else(|| {
                panic!(
                    "supported cleanup lowering at {span:?} should only render callable cleanup blocks with tails"
                )
            });
        let value = self.render_cleanup_call(output, tail, args, span);
        self.cleanup_bindings.truncate(binding_depth);
        self.cleanup_capturing_closure_bindings
            .truncate(closure_binding_depth);
        value
    }

    fn render_cleanup_call_if_expr(
        &mut self,
        output: &mut String,
        condition_expr: hir::ExprId,
        then_branch: hir::BlockId,
        else_expr: hir::ExprId,
        args: &[hir::CallArg],
        return_ty: &Ty,
        span: Span,
    ) -> Option<LoweredValue> {
        let condition = self.render_bool_guard_expr(output, condition_expr, span, None);
        let return_llvm_ty = (!is_void_ty(return_ty)).then(|| {
            self.emitter
                .lower_llvm_type(return_ty, span, "cleanup call result")
                .expect("supported cleanup lowering should lower cleanup-call if results")
        });
        let result_slot = return_llvm_ty.as_ref().map(|llvm_ty| {
            let slot = self.fresh_temp();
            let _ = writeln!(output, "  {slot} = alloca {llvm_ty}");
            slot
        });
        let then_label = self.fresh_label("cleanup_call_if_then");
        let else_label = self.fresh_label("cleanup_call_if_else");
        let end_label = self.fresh_label("cleanup_call_if_end");
        let _ = writeln!(
            output,
            "  br i1 {}, label %{then_label}, label %{else_label}",
            condition.repr
        );

        let _ = writeln!(output, "{then_label}:");
        self.cleanup_path_open = true;
        let then_value = self.render_cleanup_call_block_expr(output, then_branch, args, span);
        if let Some(result_slot) = result_slot.as_ref() {
            let then_value = then_value.unwrap_or_else(|| {
                panic!(
                    "supported cleanup lowering at {span:?} should only render valued cleanup-call `if` branches"
                )
            });
            let _ = writeln!(
                output,
                "  store {} {}, ptr {result_slot}",
                then_value.llvm_ty, then_value.repr
            );
        }
        let _ = writeln!(output, "  br label %{end_label}");

        let _ = writeln!(output, "{else_label}:");
        self.cleanup_path_open = true;
        let else_value = self.render_cleanup_call(output, else_expr, args, span);
        if let Some(result_slot) = result_slot.as_ref() {
            let else_value = else_value.unwrap_or_else(|| {
                panic!(
                    "supported cleanup lowering at {span:?} should only render valued cleanup-call `if` branches"
                )
            });
            let _ = writeln!(
                output,
                "  store {} {}, ptr {result_slot}",
                else_value.llvm_ty, else_value.repr
            );
        }
        let _ = writeln!(output, "  br label %{end_label}");

        let _ = writeln!(output, "{end_label}:");
        self.cleanup_path_open = true;
        result_slot
            .map(|slot| self.render_loaded_pointer_value(output, slot, return_ty.clone(), span))
    }

    fn render_cleanup_direct_capturing_closure_call(
        &mut self,
        output: &mut String,
        closure_id: mir::ClosureId,
        args: &[hir::CallArg],
        span: Span,
    ) -> Option<LoweredValue> {
        let closure = self.body.closure(closure_id);
        let closure_ty = self
            .emitter
            .input
            .typeck
            .expr_ty(closure.expr)
            .cloned()
            .expect(
                "supported cleanup lowering should preserve direct local capturing closure callable types",
            );
        let Ty::Callable { params, ret } = &closure_ty else {
            panic!(
                "supported cleanup lowering at {span:?} should only treat callable capturing closures as cleanup callees"
            );
        };
        assert!(
            args.len() == params.len()
                && args
                    .iter()
                    .all(|arg| matches!(arg, hir::CallArg::Positional(_))),
            "supported cleanup lowering at {span:?} should only render positional capturing-closure cleanup arguments matching the callable arity"
        );

        let mut rendered_args = Vec::with_capacity(closure.captures.len() + args.len());
        for capture in &closure.captures {
            let rendered =
                self.render_operand(output, &Operand::Place(Place::local(capture.local)), span);
            rendered_args.push(format!("{} {}", rendered.llvm_ty, rendered.repr));
        }
        for (arg, param_ty) in args.iter().zip(params.iter()) {
            let rendered =
                self.render_cleanup_value_expr(output, guard_call_arg_expr(arg), param_ty, span);
            assert!(
                param_ty.compatible_with(&rendered.ty),
                "supported cleanup lowering at {span:?} should only render compatible capturing-closure cleanup arguments"
            );
            rendered_args.push(format!("{} {}", rendered.llvm_ty, rendered.repr));
        }

        let rendered_args = rendered_args.join(", ");
        let return_ty = ret.as_ref().clone();
        let return_llvm_ty = self
            .emitter
            .lower_llvm_type(&return_ty, span, "cleanup call result")
            .expect(
                "supported cleanup lowering should only emit lowered capturing-closure cleanup results",
            );
        let callee_name = closure_llvm_name(&self.prepared.signature.llvm_name, closure_id);

        if is_void_ty(&return_ty) {
            let _ = writeln!(
                output,
                "  call {return_llvm_ty} @{callee_name}({rendered_args})"
            );
            None
        } else {
            let temp = self.fresh_temp();
            let _ = writeln!(
                output,
                "  {temp} = call {return_llvm_ty} @{callee_name}({rendered_args})"
            );
            Some(LoweredValue {
                ty: return_ty,
                llvm_ty: return_llvm_ty,
                repr: temp,
            })
        }
    }

    fn render_cleanup_bound_if_capturing_closure_call(
        &mut self,
        output: &mut String,
        condition: LoweredValue,
        then_closure: mir::ClosureId,
        else_closure: mir::ClosureId,
        args: &[hir::CallArg],
        span: Span,
    ) -> Option<LoweredValue> {
        let return_ty = self
            .emitter
            .input
            .typeck
            .expr_ty(self.body.closure(then_closure).expr)
            .and_then(|ty| match ty {
                Ty::Callable { ret, .. } => Some(ret.as_ref().clone()),
                _ => None,
            })
            .expect(
                "supported cleanup lowering should preserve callable return types for shared-local control-flow bindings",
            );
        let return_llvm_ty = (!is_void_ty(&return_ty)).then(|| {
            self.emitter
                .lower_llvm_type(&return_ty, span, "cleanup call result")
                .expect("supported cleanup lowering should lower cleanup call results")
        });
        let result_slot = return_llvm_ty.as_ref().map(|llvm_ty| {
            let slot = self.fresh_temp();
            let _ = writeln!(output, "  {slot} = alloca {llvm_ty}");
            slot
        });
        let then_label = self.fresh_label("cleanup_call_if_then");
        let else_label = self.fresh_label("cleanup_call_if_else");
        let end_label = self.fresh_label("cleanup_call_if_end");
        let _ = writeln!(
            output,
            "  br i1 {}, label %{then_label}, label %{else_label}",
            condition.repr
        );

        let _ = writeln!(output, "{then_label}:");
        if let Some(value) =
            self.render_cleanup_direct_capturing_closure_call(output, then_closure, args, span)
            && let Some(result_slot) = result_slot.as_ref()
        {
            let _ = writeln!(
                output,
                "  store {} {}, ptr {result_slot}",
                value.llvm_ty, value.repr
            );
        }
        let _ = writeln!(output, "  br label %{end_label}");

        let _ = writeln!(output, "{else_label}:");
        if let Some(value) =
            self.render_cleanup_direct_capturing_closure_call(output, else_closure, args, span)
            && let Some(result_slot) = result_slot.as_ref()
        {
            let _ = writeln!(
                output,
                "  store {} {}, ptr {result_slot}",
                value.llvm_ty, value.repr
            );
        }
        let _ = writeln!(output, "  br label %{end_label}");

        let _ = writeln!(output, "{end_label}:");
        result_slot.map(|slot| self.render_loaded_pointer_value(output, slot, return_ty, span))
    }

    fn render_cleanup_call(
        &mut self,
        output: &mut String,
        callee_expr: hir::ExprId,
        args: &[hir::CallArg],
        span: Span,
    ) -> Option<LoweredValue> {
        if let Some(CleanupCapturingClosureBindingValue::TaggedMatch {
            tag: Some(tag),
            closures,
        }) = cleanup_bound_capturing_closure_value_for_expr(
            self.emitter.input.hir,
            self.emitter.input.resolution,
            &self.cleanup_capturing_closure_bindings,
            callee_expr,
        ) {
            return self.render_cleanup_bound_tagged_match_capturing_closure_call(
                output, tag, &closures, args, span,
            );
        }

        if let Some(CleanupCapturingClosureBindingValue::BoolMatch {
            scrutinee: Some(scrutinee),
            true_closure,
            false_closure,
        }) = cleanup_bound_capturing_closure_value_for_expr(
            self.emitter.input.hir,
            self.emitter.input.resolution,
            &self.cleanup_capturing_closure_bindings,
            callee_expr,
        ) {
            return self.render_cleanup_bound_if_capturing_closure_call(
                output,
                scrutinee,
                true_closure,
                false_closure,
                args,
                span,
            );
        }

        if let Some(CleanupCapturingClosureBindingValue::IntegerMatch {
            scrutinee: Some(scrutinee),
            arms,
            fallback_closure,
        }) = cleanup_bound_capturing_closure_value_for_expr(
            self.emitter.input.hir,
            self.emitter.input.resolution,
            &self.cleanup_capturing_closure_bindings,
            callee_expr,
        ) {
            return self.render_cleanup_bound_integer_match_capturing_closure_call(
                output,
                scrutinee,
                &arms,
                fallback_closure,
                args,
                span,
            );
        }

        if let Some(CleanupCapturingClosureBindingValue::IfBranch {
            condition: Some(condition),
            then_closure,
            else_closure,
        }) = cleanup_bound_capturing_closure_value_for_expr(
            self.emitter.input.hir,
            self.emitter.input.resolution,
            &self.cleanup_capturing_closure_bindings,
            callee_expr,
        ) {
            return self.render_cleanup_bound_if_capturing_closure_call(
                output,
                condition,
                then_closure,
                else_closure,
                args,
                span,
            );
        }

        if let hir::ExprKind::Block(block_id) | hir::ExprKind::Unsafe(block_id) =
            &self.emitter.input.hir.expr(callee_expr).kind
        {
            return self.render_cleanup_call_block_expr(output, *block_id, args, span);
        }

        if let hir::ExprKind::If {
            condition,
            then_branch,
            else_branch: Some(other),
        } = &self.emitter.input.hir.expr(callee_expr).kind
        {
            let return_ty = self.cleanup_call_callee_return_ty(callee_expr, span);
            return self.render_cleanup_call_if_expr(
                output,
                *condition,
                *then_branch,
                *other,
                args,
                &return_ty,
                span,
            );
        }

        if let hir::ExprKind::Match { value, arms } = &self.emitter.input.hir.expr(callee_expr).kind
        {
            let return_ty = self.cleanup_call_callee_return_ty(callee_expr, span);
            return self
                .render_cleanup_call_match_expr(output, *value, arms, args, &return_ty, span);
        }

        if let Some(function) = guard_direct_callee_function(
            self.emitter.input.hir,
            self.emitter.input.resolution,
            callee_expr,
        ) {
            let signature = self.emitter.signatures.get(&function).unwrap_or_else(|| {
                panic!(
                    "supported cleanup lowering at {span:?} should resolve cleanup-call signatures"
                )
            });
            let ordered_args = ordered_guard_call_args(args, signature).unwrap_or_else(|| {
                panic!(
                    "supported cleanup lowering at {span:?} should preserve direct cleanup-call argument mapping"
                )
            });
            let rendered_args = ordered_args
                .into_iter()
                .zip(signature.params.iter())
                .map(|(arg, param)| {
                    let expr_id = guard_call_arg_expr(arg);
                    let rendered = self.render_cleanup_value_expr(output, expr_id, &param.ty, span);
                    format!("{} {}", rendered.llvm_ty, rendered.repr)
                })
                .collect::<Vec<_>>()
                .join(", ");

            if is_void_ty(&signature.return_ty) {
                let _ = writeln!(
                    output,
                    "  call {} @{}({rendered_args})",
                    signature.return_llvm_ty, signature.llvm_name
                );
                return None;
            }

            let temp = self.fresh_temp();
            let _ = writeln!(
                output,
                "  {temp} = call {} @{}({rendered_args})",
                signature.return_llvm_ty, signature.llvm_name
            );
            return Some(LoweredValue {
                ty: cleanup_call_result_ty(signature),
                llvm_ty: signature.return_llvm_ty.clone(),
                repr: temp,
            });
        }

        // A method reached through a value lowers to a direct call with the
        // receiver as argument zero, exactly as `ql_mir` lowers it, so it must
        // not fall through to the callable-value path below. An associated
        // function reached through its type name has no receiver, so its
        // arguments map onto the whole parameter list.
        if let Some(method) = guard_method_callee(
            self.emitter.input.hir,
            self.emitter.input.typeck,
            callee_expr,
        ) {
            let signature = self
                .emitter
                .signatures
                .get(&method.function)
                .unwrap_or_else(|| {
                    panic!(
                        "supported cleanup lowering at {span:?} should resolve cleanup-method signatures"
                    )
                });
            let mut rendered_args = Vec::new();
            let param_rest = match method.object {
                Some(object) => {
                    let (receiver_param, param_rest) =
                        signature.params.split_first().unwrap_or_else(|| {
                            panic!(
                                "supported cleanup lowering at {span:?} should keep the cleanup-method receiver parameter"
                            )
                        });
                    let rendered_receiver = if receiver_param.by_reference {
                        // A by-reference receiver takes the address of the
                        // caller's place so the deferred call writes through to
                        // the caller.
                        let (place, _) = guard_expr_place_with_ty(
                            self.emitter.input.hir,
                            self.emitter.input.resolution,
                            self.body,
                            &self.prepared.local_types,
                            None,
                            object,
                        )
                        .unwrap_or_else(|| {
                            panic!(
                                "supported cleanup lowering at {span:?} should only pass by-reference cleanup-method receivers from places"
                            )
                        });
                        let (ptr, _) = self.render_place_pointer(output, &place, span);
                        format!("ptr {ptr}")
                    } else {
                        let rendered = self.render_cleanup_value_expr(
                            output,
                            object,
                            &receiver_param.ty,
                            span,
                        );
                        format!("{} {}", rendered.llvm_ty, rendered.repr)
                    };
                    rendered_args.push(rendered_receiver);
                    param_rest
                }
                None => signature.params.as_slice(),
            };
            let ordered_args =
                ordered_guard_call_args_with_params(args, param_rest).unwrap_or_else(|| {
                    panic!(
                        "supported cleanup lowering at {span:?} should preserve cleanup-method argument mapping"
                    )
                });
            rendered_args.extend(ordered_args.into_iter().zip(param_rest.iter()).map(
                |(arg, param)| {
                    let rendered = self.render_cleanup_value_expr(
                        output,
                        guard_call_arg_expr(arg),
                        &param.ty,
                        span,
                    );
                    format!("{} {}", rendered.llvm_ty, rendered.repr)
                },
            ));
            let rendered_args = rendered_args.join(", ");

            if is_void_ty(&signature.return_ty) {
                let _ = writeln!(
                    output,
                    "  call {} @{}({rendered_args})",
                    signature.return_llvm_ty, signature.llvm_name
                );
                return None;
            }

            let temp = self.fresh_temp();
            let _ = writeln!(
                output,
                "  {temp} = call {} @{}({rendered_args})",
                signature.return_llvm_ty, signature.llvm_name
            );
            return Some(LoweredValue {
                ty: cleanup_call_result_ty(signature),
                llvm_ty: signature.return_llvm_ty.clone(),
                repr: temp,
            });
        }

        if let Some(callee) =
            self.supported_direct_cleanup_capturing_closure_callee_for_expr(callee_expr)
        {
            let closure_id = match callee {
                CleanupDirectCapturingClosureExpr::Direct(closure_id) => closure_id,
                CleanupDirectCapturingClosureExpr::Assignment(binding) => {
                    self.cleanup_capturing_closure_bindings.push(
                        CleanupCapturingClosureBinding::direct(binding.local, binding.closure_id),
                    );
                    binding.closure_id
                }
            };
            return self
                .render_cleanup_direct_capturing_closure_call(output, closure_id, args, span);
        }

        if let Some(closure_id) = supported_direct_local_capturing_closure_callee_closure(
            self.emitter.input.hir,
            self.emitter.input.resolution,
            self.body,
            &self.prepared.direct_local_capturing_closures,
            &self.cleanup_capturing_closure_bindings,
            callee_expr,
        ) {
            return self
                .render_cleanup_direct_capturing_closure_call(output, closure_id, args, span);
        }

        let callee_ty = self
            .emitter
            .input
            .typeck
            .expr_ty(callee_expr)
            .cloned()
            .unwrap_or_else(|| {
                panic!(
                    "supported cleanup lowering at {span:?} should type-check callable cleanup callees"
                )
            });
        let callee = self.render_cleanup_value_expr(output, callee_expr, &callee_ty, span);
        let Ty::Callable { params, ret } = &callee.ty else {
            panic!(
                "supported cleanup lowering at {span:?} should only render direct resolved calls or callable cleanup values"
            );
        };
        assert!(
            args.len() == params.len()
                && args
                    .iter()
                    .all(|arg| matches!(arg, hir::CallArg::Positional(_))),
            "supported cleanup lowering at {span:?} should only render positional callable cleanup arguments matching the callable arity"
        );
        let rendered_args = args
            .iter()
            .zip(params.iter())
            .map(|(arg, param_ty)| {
                let rendered =
                    self.render_cleanup_value_expr(output, guard_call_arg_expr(arg), param_ty, span);
                assert!(
                    param_ty.compatible_with(&rendered.ty),
                    "supported cleanup lowering at {span:?} should only render compatible callable cleanup arguments"
                );
                format!("{} {}", rendered.llvm_ty, rendered.repr)
            })
            .collect::<Vec<_>>()
            .join(", ");
        let return_ty = ret.as_ref().clone();
        let return_llvm_ty = self
            .emitter
            .lower_llvm_type(&return_ty, span, "cleanup call result")
            .expect("supported cleanup lowering should only emit lowered callable cleanup results");

        if is_void_ty(&return_ty) {
            self.render_indirect_callable_call(output, &callee, &rendered_args, &return_llvm_ty);
            None
        } else {
            let temp = self.render_indirect_callable_call(
                output,
                &callee,
                &rendered_args,
                &return_llvm_ty,
            );
            Some(LoweredValue {
                ty: return_ty,
                llvm_ty: return_llvm_ty,
                repr: temp.expect("a valued callable cleanup call should produce a result temp"),
            })
        }
    }

    fn render_cleanup_tuple_expr(
        &mut self,
        output: &mut String,
        items: &[hir::ExprId],
        expected_ty: &Ty,
        span: Span,
    ) -> LoweredValue {
        let tuple_ty = match expected_ty {
            Ty::Tuple(items) => Ty::Tuple(items.clone()),
            other => panic!(
                "supported cleanup lowering at {span:?} should only render tuple literals with tuple expected types, found `{other}`"
            ),
        };
        let Ty::Tuple(expected_items) = &tuple_ty else {
            unreachable!();
        };
        assert_eq!(
            expected_items.len(),
            items.len(),
            "supported cleanup lowering at {span:?} should preserve cleanup tuple literal arity"
        );
        let rendered_items = items
            .iter()
            .zip(expected_items.iter())
            .map(|(item, item_ty)| self.render_cleanup_value_expr(output, *item, item_ty, span))
            .collect::<Vec<_>>();
        let llvm_ty = self
            .emitter
            .lower_llvm_type(&tuple_ty, span, "cleanup tuple value")
            .expect("supported cleanup lowering should lower cleanup tuple values");

        if rendered_items.is_empty() {
            return LoweredValue {
                ty: tuple_ty,
                llvm_ty,
                repr: "zeroinitializer".to_owned(),
            };
        }

        let mut aggregate = "undef".to_owned();
        for (index, item) in rendered_items.iter().enumerate() {
            let next = self.fresh_temp();
            let _ = writeln!(
                output,
                "  {next} = insertvalue {llvm_ty} {aggregate}, {} {}, {}",
                item.llvm_ty, item.repr, index
            );
            aggregate = next;
        }

        LoweredValue {
            ty: tuple_ty,
            llvm_ty,
            repr: aggregate,
        }
    }

    fn render_cleanup_array_expr(
        &mut self,
        output: &mut String,
        items: &[hir::ExprId],
        expected_ty: &Ty,
        span: Span,
    ) -> LoweredValue {
        let array_ty = match expected_ty {
            Ty::Array { element, len } => {
                let known_len = known_array_len(len).expect(
                    "supported cleanup lowering should only render concrete fixed-array literals",
                );
                assert_eq!(
                    known_len,
                    items.len(),
                    "supported cleanup lowering at {span:?} should preserve cleanup array literal length"
                );
                Ty::Array {
                    element: element.clone(),
                    len: len.clone(),
                }
            }
            other => panic!(
                "supported cleanup lowering at {span:?} should only render array literals with array expected types, found `{other}`"
            ),
        };
        let Ty::Array { element, .. } = &array_ty else {
            unreachable!();
        };
        let rendered_items = items
            .iter()
            .map(|item| self.render_cleanup_value_expr(output, *item, element.as_ref(), span))
            .collect::<Vec<_>>();
        let llvm_ty = self
            .emitter
            .lower_llvm_type(&array_ty, span, "cleanup array value")
            .expect("supported cleanup lowering should lower cleanup array values");

        if rendered_items.is_empty() {
            return LoweredValue {
                ty: array_ty,
                llvm_ty,
                repr: "zeroinitializer".to_owned(),
            };
        }

        let mut aggregate = "undef".to_owned();
        for (index, item) in rendered_items.iter().enumerate() {
            let next = self.fresh_temp();
            let _ = writeln!(
                output,
                "  {next} = insertvalue {llvm_ty} {aggregate}, {} {}, {}",
                item.llvm_ty, item.repr, index
            );
            aggregate = next;
        }

        LoweredValue {
            ty: array_ty,
            llvm_ty,
            repr: aggregate,
        }
    }

    fn render_cleanup_repeat_array_expr(
        &mut self,
        output: &mut String,
        value: hir::ExprId,
        len: &hir::ArrayLen,
        expected_ty: &Ty,
        span: Span,
    ) -> LoweredValue {
        let array_ty = match expected_ty {
            Ty::Array { element, len } => Ty::Array {
                element: element.clone(),
                len: len.clone(),
            },
            other => panic!(
                "supported cleanup lowering at {span:?} should only render repeat-array literals with array expected types, found `{other}`"
            ),
        };
        let Ty::Array {
            element,
            len: expected_len,
        } = &array_ty
        else {
            unreachable!();
        };
        let repeat_len = match len {
            hir::ArrayLen::Known(len) => *len,
            hir::ArrayLen::Generic(_) => known_array_len(expected_len)
                .expect("supported cleanup repeat-array lowering should use concrete lengths"),
        };
        assert!(
            known_array_len(expected_len).is_some_and(|expected| expected == repeat_len),
            "supported cleanup repeat-array lowering at {span:?} should preserve array length"
        );
        let rendered = self.render_cleanup_value_expr(output, value, element.as_ref(), span);
        let llvm_ty = self
            .emitter
            .lower_llvm_type(&array_ty, span, "cleanup repeat-array value")
            .expect("supported cleanup lowering should lower cleanup repeat-array values");

        if repeat_len == 0 {
            return LoweredValue {
                ty: array_ty,
                llvm_ty,
                repr: "zeroinitializer".to_owned(),
            };
        }

        let mut aggregate = "undef".to_owned();
        for index in 0..repeat_len {
            let next = self.fresh_temp();
            let _ = writeln!(
                output,
                "  {next} = insertvalue {llvm_ty} {aggregate}, {} {}, {}",
                rendered.llvm_ty, rendered.repr, index
            );
            aggregate = next;
        }

        LoweredValue {
            ty: array_ty,
            llvm_ty,
            repr: aggregate,
        }
    }

    fn render_cleanup_struct_expr(
        &mut self,
        output: &mut String,
        fields: &[hir::StructLiteralField],
        expected_ty: &Ty,
        span: Span,
    ) -> LoweredValue {
        let struct_ty = expected_ty.clone();
        let field_layouts = self
            .emitter
            .struct_field_lowerings(&struct_ty, span, "cleanup struct value")
            .unwrap_or_else(|_| {
                panic!(
                    "supported cleanup lowering at {span:?} should have a loadable struct literal layout"
                )
            });
        let llvm_ty = self
            .emitter
            .lower_llvm_type(&struct_ty, span, "cleanup struct value")
            .unwrap_or_else(|_| {
                panic!(
                    "supported cleanup lowering at {span:?} should have a lowered struct literal type"
                )
            });
        let mut rendered_fields = HashMap::with_capacity(fields.len());
        for field in fields {
            let field_ty = field_layouts
                .iter()
                .find(|layout| layout.name == field.name)
                .map(|layout| &layout.ty)
                .unwrap_or_else(|| {
                    panic!(
                        "supported cleanup lowering at {span:?} should provide declared struct literal field `{}`",
                        field.name
                    )
                });
            let rendered = self.render_cleanup_value_expr(output, field.value, field_ty, span);
            rendered_fields.insert(field.name.clone(), rendered);
        }

        if field_layouts.is_empty() {
            return LoweredValue {
                ty: struct_ty,
                llvm_ty,
                repr: "zeroinitializer".to_owned(),
            };
        }

        let mut aggregate = "undef".to_owned();
        for (index, field) in field_layouts.iter().enumerate() {
            let rendered = rendered_fields.remove(&field.name).unwrap_or_else(|| {
                panic!(
                    "supported cleanup lowering at {span:?} should provide every declared struct literal field"
                )
            });
            let next = self.fresh_temp();
            let _ = writeln!(
                output,
                "  {next} = insertvalue {llvm_ty} {aggregate}, {} {}, {}",
                rendered.llvm_ty, rendered.repr, index
            );
            aggregate = next;
        }

        LoweredValue {
            ty: struct_ty,
            llvm_ty,
            repr: aggregate,
        }
    }

    fn render_cleanup_projection_pointer(
        &mut self,
        output: &mut String,
        expr_id: hir::ExprId,
        span: Span,
    ) -> Option<(String, Ty)> {
        match &self.emitter.input.hir.expr(expr_id).kind {
            hir::ExprKind::Tuple(items) => {
                let tuple_ty = self.emitter.input.typeck.expr_ty(expr_id)?.clone();
                let rendered = self.render_cleanup_tuple_expr(output, items, &tuple_ty, span);
                let slot = self.fresh_temp();
                let _ = writeln!(output, "  {slot} = alloca {}", rendered.llvm_ty);
                let _ = writeln!(
                    output,
                    "  store {} {}, ptr {slot}",
                    rendered.llvm_ty, rendered.repr
                );
                Some((slot, rendered.ty))
            }
            hir::ExprKind::Array(items) => {
                let array_ty = self.emitter.input.typeck.expr_ty(expr_id)?.clone();
                let rendered = self.render_cleanup_array_expr(output, items, &array_ty, span);
                let slot = self.fresh_temp();
                let _ = writeln!(output, "  {slot} = alloca {}", rendered.llvm_ty);
                let _ = writeln!(
                    output,
                    "  store {} {}, ptr {slot}",
                    rendered.llvm_ty, rendered.repr
                );
                Some((slot, rendered.ty))
            }
            hir::ExprKind::RepeatArray { value, len, .. } => {
                let array_ty = self.emitter.input.typeck.expr_ty(expr_id)?.clone();
                let rendered =
                    self.render_cleanup_repeat_array_expr(output, *value, len, &array_ty, span);
                let slot = self.fresh_temp();
                let _ = writeln!(output, "  {slot} = alloca {}", rendered.llvm_ty);
                let _ = writeln!(
                    output,
                    "  store {} {}, ptr {slot}",
                    rendered.llvm_ty, rendered.repr
                );
                Some((slot, rendered.ty))
            }
            hir::ExprKind::StructLiteral { fields, .. } => {
                let struct_ty = self.emitter.input.typeck.expr_ty(expr_id)?.clone();
                let rendered = self.render_cleanup_struct_expr(output, fields, &struct_ty, span);
                let slot = self.fresh_temp();
                let _ = writeln!(output, "  {slot} = alloca {}", rendered.llvm_ty);
                let _ = writeln!(
                    output,
                    "  store {} {}, ptr {slot}",
                    rendered.llvm_ty, rendered.repr
                );
                Some((slot, rendered.ty))
            }
            hir::ExprKind::If {
                condition,
                then_branch,
                else_branch: Some(other),
            } => {
                let value_ty = self.emitter.input.typeck.expr_ty(expr_id)?.clone();
                let rendered = self.render_cleanup_value_if_expr(
                    output,
                    *condition,
                    *then_branch,
                    *other,
                    &value_ty,
                    span,
                );
                let slot = self.fresh_temp();
                let _ = writeln!(output, "  {slot} = alloca {}", rendered.llvm_ty);
                let _ = writeln!(
                    output,
                    "  store {} {}, ptr {slot}",
                    rendered.llvm_ty, rendered.repr
                );
                Some((slot, rendered.ty))
            }
            hir::ExprKind::Match { value, arms } => {
                let value_ty = self.emitter.input.typeck.expr_ty(expr_id)?.clone();
                let rendered =
                    self.render_cleanup_value_match_expr(output, *value, arms, &value_ty, span);
                let slot = self.fresh_temp();
                let _ = writeln!(output, "  {slot} = alloca {}", rendered.llvm_ty);
                let _ = writeln!(
                    output,
                    "  store {} {}, ptr {slot}",
                    rendered.llvm_ty, rendered.repr
                );
                Some((slot, rendered.ty))
            }
            hir::ExprKind::Binary {
                left,
                op: BinaryOp::Assign,
                right,
            } => {
                let rendered = self.render_cleanup_assignment_expr(output, *left, *right, span);
                let slot = self.fresh_temp();
                let _ = writeln!(output, "  {slot} = alloca {}", rendered.llvm_ty);
                let _ = writeln!(
                    output,
                    "  store {} {}, ptr {slot}",
                    rendered.llvm_ty, rendered.repr
                );
                Some((slot, rendered.ty))
            }
            hir::ExprKind::Unary {
                op: UnaryOp::Await,
                expr,
            } => {
                let rendered = self.render_cleanup_await_expr(output, *expr, span);
                if is_void_ty(&rendered.ty) {
                    return None;
                }
                let slot = self.fresh_temp();
                let _ = writeln!(output, "  {slot} = alloca {}", rendered.llvm_ty);
                let _ = writeln!(
                    output,
                    "  store {} {}, ptr {slot}",
                    rendered.llvm_ty, rendered.repr
                );
                Some((slot, rendered.ty))
            }
            hir::ExprKind::Member { object, field, .. } => {
                let (current_ptr, current_ty) =
                    self.render_cleanup_projection_pointer(output, *object, span)?;
                let aggregate_llvm_ty = self
                    .emitter
                    .lower_llvm_type(&current_ty, span, "projection base type")
                    .ok()?;
                let step = self
                    .emitter
                    .resolve_projection_step(
                        &current_ty,
                        &mir::ProjectionElem::Field(field.clone()),
                        span,
                    )
                    .ok()?;
                let ResolvedProjectionStep::Field { index, ty } = step else {
                    return None;
                };
                let next = self.fresh_temp();
                let _ = writeln!(
                    output,
                    "  {next} = getelementptr inbounds {aggregate_llvm_ty}, ptr {current_ptr}, i32 0, i32 {index}"
                );
                Some((next, ty))
            }
            hir::ExprKind::Bracket { target, items } => {
                let (mut current_ptr, mut current_ty) =
                    self.render_cleanup_projection_pointer(output, *target, span)?;
                for item in items {
                    let aggregate_llvm_ty = self
                        .emitter
                        .lower_llvm_type(&current_ty, span, "projection base type")
                        .ok()?;
                    match &current_ty {
                        Ty::Array { element, .. } => {
                            let rendered_index =
                                self.render_guard_scalar_expr(output, *item, span, None);
                            assert!(
                                rendered_index
                                    .ty
                                    .compatible_with(&Ty::Builtin(BuiltinType::Int)),
                                "prepared array index at {span:?} should have type Int"
                            );
                            let constant_index = guard_literal_int(
                                self.emitter.input.hir,
                                self.emitter.input.resolution,
                                *item,
                            )
                            .is_some();
                            let checked = self.render_array_index_bounds_check(
                                output,
                                &current_ty,
                                constant_index,
                                &rendered_index,
                            );
                            let next = self.fresh_temp();
                            let inbounds = if checked { "" } else { "inbounds " };
                            let _ = writeln!(
                                output,
                                "  {next} = getelementptr {inbounds}{aggregate_llvm_ty}, ptr {current_ptr}, i64 0, {} {}",
                                rendered_index.llvm_ty, rendered_index.repr
                            );
                            current_ptr = next;
                            current_ty = element.as_ref().clone();
                        }
                        Ty::Tuple(_) => {
                            let index = guard_literal_int(
                                self.emitter.input.hir,
                                self.emitter.input.resolution,
                                *item,
                            )?;
                            if index < 0 {
                                return None;
                            }
                            let step = self
                                .emitter
                                .resolve_projection_step(
                                    &current_ty,
                                    &mir::ProjectionElem::Index(Box::new(Operand::Constant(
                                        Constant::integer(index.to_string()),
                                    ))),
                                    span,
                                )
                                .ok()?;
                            let ResolvedProjectionStep::TupleIndex { index, ty } = step else {
                                return None;
                            };
                            let next = self.fresh_temp();
                            let _ = writeln!(
                                output,
                                "  {next} = getelementptr inbounds {aggregate_llvm_ty}, ptr {current_ptr}, i32 0, i32 {index}"
                            );
                            current_ptr = next;
                            current_ty = ty;
                        }
                        _ => return None,
                    }
                }
                Some((current_ptr, current_ty))
            }
            hir::ExprKind::Block(block_id) | hir::ExprKind::Unsafe(block_id) => {
                let binding_depth = self.cleanup_bindings.len();
                let closure_binding_depth = self.cleanup_capturing_closure_bindings.len();
                let projected = self
                    .render_cleanup_block_prefix(output, *block_id, span)
                    .and_then(|tail| self.render_cleanup_projection_pointer(output, tail, span));
                self.cleanup_bindings.truncate(binding_depth);
                self.cleanup_capturing_closure_bindings
                    .truncate(closure_binding_depth);
                projected
            }
            hir::ExprKind::Question(inner) | hir::ExprKind::Cast { expr: inner, .. } => {
                self.render_cleanup_projection_pointer(output, *inner, span)
            }
            _ => self.render_guard_projection_pointer(output, expr_id, span, None),
        }
    }

    fn render_cleanup_value_expr(
        &mut self,
        output: &mut String,
        expr_id: hir::ExprId,
        expected_ty: &Ty,
        span: Span,
    ) -> LoweredValue {
        if let Some(source_expr) = self.emitter.literal_source_expr(expr_id) {
            return self.render_cleanup_value_expr(output, source_expr, expected_ty, span);
        }

        match &self.emitter.input.hir.expr(expr_id).kind {
            hir::ExprKind::Call { callee, args } => {
                let rendered = self
                    .render_cleanup_call(output, *callee, args, span)
                    .expect("cleanup call arguments should produce a value");
                assert!(
                    expected_ty.compatible_with(&rendered.ty),
                    "supported cleanup lowering at {span:?} should only render compatible cleanup-call values"
                );
                rendered
            }
            hir::ExprKind::Block(block_id) | hir::ExprKind::Unsafe(block_id) => {
                let binding_depth = self.cleanup_bindings.len();
                let closure_binding_depth = self.cleanup_capturing_closure_bindings.len();
                let tail = self
                    .render_cleanup_block_prefix(output, *block_id, span)
                    .unwrap_or_else(|| {
                    panic!(
                        "supported cleanup lowering at {span:?} should only render valued cleanup blocks with tails"
                    )
                });
                let rendered = self.render_cleanup_value_expr(output, tail, expected_ty, span);
                self.cleanup_bindings.truncate(binding_depth);
                self.cleanup_capturing_closure_bindings
                    .truncate(closure_binding_depth);
                rendered
            }
            hir::ExprKind::Question(inner) | hir::ExprKind::Cast { expr: inner, .. } => {
                self.render_cleanup_value_expr(output, *inner, expected_ty, span)
            }
            hir::ExprKind::Unary {
                op: UnaryOp::Await,
                expr,
            } => {
                let rendered = self.render_cleanup_await_expr(output, *expr, span);
                assert!(
                    expected_ty.compatible_with(&rendered.ty),
                    "supported cleanup lowering at {span:?} should only render compatible cleanup await values"
                );
                rendered
            }
            hir::ExprKind::Unary {
                op: UnaryOp::Spawn,
                expr,
            } => {
                let rendered = self.render_cleanup_spawn_expr(output, *expr, span);
                assert!(
                    expected_ty.compatible_with(&rendered.ty),
                    "supported cleanup lowering at {span:?} should only render compatible cleanup spawn values"
                );
                rendered
            }
            hir::ExprKind::If {
                condition,
                then_branch,
                else_branch: Some(other),
            } => self.render_cleanup_value_if_expr(
                output,
                *condition,
                *then_branch,
                *other,
                expected_ty,
                span,
            ),
            hir::ExprKind::Match { value, arms } => {
                self.render_cleanup_value_match_expr(output, *value, arms, expected_ty, span)
            }
            hir::ExprKind::Tuple(items) => {
                let rendered = self.render_cleanup_tuple_expr(output, items, expected_ty, span);
                assert!(
                    expected_ty.compatible_with(&rendered.ty),
                    "supported cleanup lowering at {span:?} should only render compatible cleanup tuple values"
                );
                rendered
            }
            hir::ExprKind::Array(items) => {
                let rendered = self.render_cleanup_array_expr(output, items, expected_ty, span);
                assert!(
                    expected_ty.compatible_with(&rendered.ty),
                    "supported cleanup lowering at {span:?} should only render compatible cleanup array values"
                );
                rendered
            }
            hir::ExprKind::RepeatArray { value, len, .. } => {
                let rendered =
                    self.render_cleanup_repeat_array_expr(output, *value, len, expected_ty, span);
                assert!(
                    expected_ty.compatible_with(&rendered.ty),
                    "supported cleanup lowering at {span:?} should only render compatible cleanup repeat-array values"
                );
                rendered
            }
            hir::ExprKind::String { value, .. } => {
                let rendered = self.render_string_literal_value(output, value, span);
                assert!(
                    expected_ty.compatible_with(&rendered.ty),
                    "supported cleanup lowering at {span:?} should only render compatible cleanup string literals"
                );
                rendered
            }
            hir::ExprKind::StructLiteral { fields, .. } => {
                let rendered = self.render_cleanup_struct_expr(output, fields, expected_ty, span);
                assert!(
                    expected_ty.compatible_with(&rendered.ty),
                    "supported cleanup lowering at {span:?} should only render compatible cleanup struct values"
                );
                rendered
            }
            hir::ExprKind::Binary {
                left,
                op: BinaryOp::Assign,
                right,
            } => {
                let rendered = self.render_cleanup_assignment_expr(output, *left, *right, span);
                assert!(
                    expected_ty.compatible_with(&rendered.ty),
                    "supported cleanup lowering at {span:?} should only render compatible cleanup assignment values"
                );
                rendered
            }
            _ => {
                let rendered = if expected_ty.is_bool() {
                    self.render_bool_guard_expr(output, expr_id, span, None)
                } else if expected_ty.compatible_with(&Ty::Builtin(BuiltinType::Int)) {
                    self.render_guard_scalar_expr(output, expr_id, span, None)
                } else {
                    match self.render_cleanup_projection_pointer(output, expr_id, span) {
                        Some((ptr, ty)) => self.render_loaded_pointer_value(output, ptr, ty, span),
                        None => self.render_guard_loadable_expr(output, expr_id, span, None),
                    }
                };
                assert!(
                    expected_ty.compatible_with(&rendered.ty),
                    "supported cleanup lowering at {span:?} should only render compatible cleanup values"
                );
                rendered
            }
        }
    }

    /// Render one `?`: read the tag, store the unwrapped payload into the local
    /// the MIR assigned it to, then branch to the matching edge.
    fn render_question_terminator(
        &mut self,
        output: &mut String,
        block_id: mir::BasicBlockId,
        rendering: QuestionRendering<'_>,
    ) {
        let span = rendering.span;
        let value = self.render_operand(output, rendering.value, span);
        let enum_lowering = self
            .emitter
            .enum_lowering(&value.ty, span, "`?` value")
            .unwrap_or_else(|_| {
                panic!("prepared `?` at {span:?} should only unwrap a lowered enum value")
            });
        let tag = self.fresh_temp();
        let _ = writeln!(
            output,
            "  {tag} = extractvalue {} {}, 0",
            value.llvm_ty, value.repr
        );
        let compare = self.fresh_temp();
        let _ = writeln!(
            output,
            "  {compare} = icmp eq i64 {tag}, {}",
            rendering.success_variant
        );
        // The payload edges read the value out of its slot, so the slot has to
        // exist before the branch that leaves this block.
        let enum_slot = self.materialize_loadable_value_slot(output, &value);
        let _ = writeln!(
            output,
            "  br i1 {compare}, label %{success_block}, label %{error_block}",
            success_block = question_payload_block_name(block_id, "success"),
            error_block = question_payload_block_name(block_id, "error")
        );

        let _ = writeln!(
            output,
            "{}:",
            question_payload_block_name(block_id, "success")
        );
        self.store_question_payload(
            output,
            &enum_slot,
            &enum_lowering,
            rendering.success_variant,
            rendering.success_local,
            span,
        );
        let _ = writeln!(output, "  br label %bb{}", rendering.success_target.index());

        // The branch above names this label unconditionally, so the block always
        // has to exist; a variant that carries a payload also stores it here. A
        // payload-less error variant (`None`) still needs the label.
        let _ = writeln!(
            output,
            "{}:",
            question_payload_block_name(block_id, "error")
        );
        if let (Some(error_variant), Some(error_local)) =
            (rendering.error_variant, rendering.error_local)
        {
            self.store_question_payload(
                output,
                &enum_slot,
                &enum_lowering,
                error_variant,
                error_local,
                span,
            );
        }
        let _ = writeln!(output, "  br label %bb{}", rendering.error_target.index());
    }

    /// Store the single payload field of one enum variant into a MIR local's slot.
    fn store_question_payload(
        &mut self,
        output: &mut String,
        enum_slot: &str,
        enum_lowering: &EnumLowering,
        variant_index: usize,
        local: mir::LocalId,
        span: Span,
    ) {
        let variant = enum_lowering
            .variants
            .get(variant_index)
            .unwrap_or_else(|| {
                panic!("prepared `?` at {span:?} should reference a declared enum variant")
            });
        let field = variant.fields.first().unwrap_or_else(|| {
            panic!("prepared `?` at {span:?} should only unwrap a payload-bearing variant")
        });
        let payload_ty = variant.payload_llvm_ty.clone().unwrap_or_else(|| {
            panic!("prepared `?` at {span:?} should only unwrap a payload-bearing variant")
        });
        let payload_ptr = self.enum_variant_payload_ptr(output, enum_slot, enum_lowering, variant);
        let field_ptr = self.fresh_temp();
        let _ = writeln!(
            output,
            "  {field_ptr} = getelementptr inbounds {payload_ty}, ptr {payload_ptr}, i32 0, i32 0"
        );
        let rendered = self.render_loaded_pointer_value(output, field_ptr, field.ty.clone(), span);
        // A `Void` payload has no value to load, so the unwrapped local stays
        // slot-less just as the payload field stays zero-sized.
        if is_void_ty(&field.ty) {
            return;
        }
        let _ = writeln!(
            output,
            "  store {} {}, ptr {}",
            rendered.llvm_ty,
            rendered.repr,
            llvm_slot_name(self.body, local)
        );
    }

    pub(crate) fn render_terminator(
        &mut self,
        output: &mut String,
        block_id: mir::BasicBlockId,
        terminator: &mir::Terminator,
    ) {
        match &terminator.kind {
            TerminatorKind::Goto { target } => {
                if self.prepared.supported_for_loops.contains_key(target) {
                    let current = self.fresh_temp();
                    let next = self.fresh_temp();
                    let _ = writeln!(
                        output,
                        "  {current} = load i64, ptr {}",
                        for_await_index_slot_name(*target)
                    );
                    let _ = writeln!(output, "  {next} = add i64 {current}, 1");
                    let _ = writeln!(
                        output,
                        "  store i64 {next}, ptr {}",
                        for_await_index_slot_name(*target)
                    );
                }
                let _ = writeln!(output, "  br label %bb{}", target.index());
            }
            TerminatorKind::Branch {
                condition,
                then_target,
                else_target,
            } => {
                let rendered = self.render_operand(output, condition, terminator.span);
                let _ = writeln!(
                    output,
                    "  br i1 {}, label %bb{}, label %bb{}",
                    rendered.repr,
                    then_target.index(),
                    else_target.index()
                );
            }
            TerminatorKind::Return => {
                if is_void_ty(&self.prepared.signature.body_return_ty) {
                    output.push_str("  ret void\n");
                } else {
                    let temp = self.fresh_temp();
                    let slot = llvm_slot_name(self.body, self.body.return_local);
                    let _ = writeln!(
                        output,
                        "  {temp} = load {}, ptr {}",
                        self.prepared.signature.body_return_llvm_ty, slot
                    );
                    let _ = writeln!(
                        output,
                        "  ret {} {temp}",
                        self.prepared.signature.body_return_llvm_ty
                    );
                }
            }
            TerminatorKind::Terminate => {
                output.push_str("  unreachable\n");
            }
            TerminatorKind::Question {
                value,
                success_variant,
                success_local,
                error_variant,
                error_local,
                success_target,
                error_target,
            } => self.render_question_terminator(
                output,
                block_id,
                QuestionRendering {
                    value,
                    success_variant: *success_variant,
                    success_local: *success_local,
                    error_variant: *error_variant,
                    error_local: *error_local,
                    success_target: *success_target,
                    error_target: *error_target,
                    span: terminator.span,
                },
            ),
            TerminatorKind::Match { scrutinee, .. } => {
                let Some(match_lowering) = self.prepared.supported_matches.get(&block_id) else {
                    panic!(
                        "prepared `match` at block {:?} should have lowering metadata",
                        block_id
                    )
                };
                let mut rendered = self.render_operand(output, scrutinee, terminator.span);
                // The lowering class was chosen from the alias target, so the
                // scrutinee value must carry that same type here: pattern binding
                // and the string comparisons both dispatch on `LoweredValue.ty`.
                rendered.ty = transparent_backend_value_ty(
                    self.emitter.input.hir,
                    self.emitter.input.resolution,
                    &rendered.ty,
                );
                match match_lowering {
                    SupportedMatchLowering::Bool {
                        true_target,
                        false_target,
                    } => {
                        let _ = writeln!(
                            output,
                            "  br i1 {}, label %bb{}, label %bb{}",
                            rendered.repr,
                            true_target.index(),
                            false_target.index()
                        );
                    }
                    SupportedMatchLowering::GuardOnly {
                        arms,
                        fallback_target,
                    } => {
                        if arms.is_empty() {
                            let _ = writeln!(output, "  br label %bb{}", fallback_target.index());
                            return;
                        }

                        for (index, arm) in arms.iter().enumerate() {
                            if index > 0 {
                                let _ = writeln!(
                                    output,
                                    "{}:",
                                    integer_match_dispatch_block_name(block_id, index)
                                );
                            }

                            let false_target = if index + 1 == arms.len() {
                                format!("bb{}", fallback_target.index())
                            } else {
                                integer_match_dispatch_block_name(block_id, index + 1)
                            };

                            match arm.guard {
                                SupportedBoolGuard::Always => {
                                    let _ =
                                        writeln!(output, "  br label %bb{}", arm.target.index());
                                }
                                SupportedBoolGuard::Dynamic(expr_id) => {
                                    let guard_target =
                                        integer_match_guard_block_name(block_id, index);
                                    let _ = writeln!(output, "  br label %{guard_target}");
                                    let _ = writeln!(output, "{guard_target}:");
                                    self.bind_pattern_value(
                                        output,
                                        arm.pattern,
                                        rendered.clone(),
                                        terminator.span,
                                    );
                                    let condition = self.render_bool_guard_expr(
                                        output,
                                        expr_id,
                                        terminator.span,
                                        None,
                                    );
                                    let _ = writeln!(
                                        output,
                                        "  br i1 {}, label %bb{}, label %{false_target}",
                                        condition.repr,
                                        arm.target.index()
                                    );
                                }
                            }
                        }
                    }
                    SupportedMatchLowering::Destructure {
                        arms,
                        fallback_target,
                    } => {
                        if arms.is_empty() {
                            let _ = writeln!(output, "  br label %bb{}", fallback_target.index());
                            return;
                        }

                        for (index, arm) in arms.iter().enumerate() {
                            if index > 0 {
                                let _ = writeln!(
                                    output,
                                    "{}:",
                                    integer_match_dispatch_block_name(block_id, index)
                                );
                            }

                            let false_target = if index + 1 == arms.len() {
                                format!("bb{}", fallback_target.index())
                            } else {
                                integer_match_dispatch_block_name(block_id, index + 1)
                            };
                            let condition = self.render_destructure_pattern_condition(
                                output,
                                arm.pattern,
                                &rendered,
                                terminator.span,
                            );

                            match (condition, arm.guard) {
                                (Some(condition), SupportedBoolGuard::Always) => {
                                    let _ = writeln!(
                                        output,
                                        "  br i1 {}, label %bb{}, label %{false_target}",
                                        condition.repr,
                                        arm.target.index()
                                    );
                                }
                                (Some(condition), SupportedBoolGuard::Dynamic(_)) => {
                                    let guard_target =
                                        integer_match_guard_block_name(block_id, index);
                                    let _ = writeln!(
                                        output,
                                        "  br i1 {}, label %{guard_target}, label %{false_target}",
                                        condition.repr
                                    );
                                }
                                (None, SupportedBoolGuard::Always) => {
                                    let _ =
                                        writeln!(output, "  br label %bb{}", arm.target.index());
                                }
                                (None, SupportedBoolGuard::Dynamic(_)) => {
                                    let guard_target =
                                        integer_match_guard_block_name(block_id, index);
                                    let _ = writeln!(output, "  br label %{guard_target}");
                                }
                            }

                            if let SupportedBoolGuard::Dynamic(expr_id) = arm.guard {
                                let guard_target = integer_match_guard_block_name(block_id, index);
                                let _ = writeln!(output, "{guard_target}:");
                                self.bind_pattern_value(
                                    output,
                                    arm.pattern,
                                    rendered.clone(),
                                    terminator.span,
                                );
                                let condition = self.render_bool_guard_expr(
                                    output,
                                    expr_id,
                                    terminator.span,
                                    None,
                                );
                                let _ = writeln!(
                                    output,
                                    "  br i1 {}, label %bb{}, label %{false_target}",
                                    condition.repr,
                                    arm.target.index()
                                );
                            }
                        }
                    }
                    SupportedMatchLowering::BoolGuarded {
                        arms,
                        fallback_target,
                    } => {
                        if arms.is_empty() {
                            let _ = writeln!(output, "  br label %bb{}", fallback_target.index());
                            return;
                        }

                        for (index, arm) in arms.iter().enumerate() {
                            if index > 0 {
                                let _ = writeln!(
                                    output,
                                    "{}:",
                                    bool_match_dispatch_block_name(block_id, index)
                                );
                            }

                            let next_target = if index + 1 == arms.len() {
                                format!("bb{}", fallback_target.index())
                            } else {
                                bool_match_dispatch_block_name(block_id, index + 1)
                            };
                            let guard_target = match arm.guard {
                                SupportedBoolGuard::Always => format!("bb{}", arm.target.index()),
                                SupportedBoolGuard::Dynamic(_) => {
                                    bool_match_guard_block_name(block_id, index)
                                }
                            };

                            match arm.pattern {
                                SupportedBoolMatchPattern::True => {
                                    let _ = writeln!(
                                        output,
                                        "  br i1 {}, label %{guard_target}, label %{next_target}",
                                        rendered.repr
                                    );
                                }
                                SupportedBoolMatchPattern::False => {
                                    let _ = writeln!(
                                        output,
                                        "  br i1 {}, label %{next_target}, label %{guard_target}",
                                        rendered.repr
                                    );
                                }
                                SupportedBoolMatchPattern::CatchAll => match arm.guard {
                                    SupportedBoolGuard::Always => {
                                        let _ = writeln!(
                                            output,
                                            "  br label %bb{}",
                                            arm.target.index()
                                        );
                                    }
                                    SupportedBoolGuard::Dynamic(_) => {
                                        let _ = writeln!(output, "  br label %{guard_target}");
                                    }
                                },
                            }

                            if let SupportedBoolGuard::Dynamic(expr_id) = arm.guard {
                                let _ = writeln!(output, "{guard_target}:");
                                let guard_binding =
                                    arm.binding_local.map(|local| GuardBindingValue {
                                        local,
                                        value: rendered.clone(),
                                    });
                                if let Some(binding) = guard_binding.as_ref()
                                    && let Some(local) =
                                        mir_local_for_hir_local(self.body, binding.local)
                                {
                                    let _ = writeln!(
                                        output,
                                        "  store {} {}, ptr {}",
                                        binding.value.llvm_ty,
                                        binding.value.repr,
                                        llvm_slot_name(self.body, local)
                                    );
                                }
                                let condition = self.render_bool_guard_expr(
                                    output,
                                    expr_id,
                                    terminator.span,
                                    guard_binding.as_ref(),
                                );
                                let _ = writeln!(
                                    output,
                                    "  br i1 {}, label %bb{}, label %{next_target}",
                                    condition.repr,
                                    arm.target.index()
                                );
                            }
                        }
                    }
                    SupportedMatchLowering::Integer {
                        arms,
                        fallback_target,
                    } => {
                        if arms.is_empty() {
                            let _ = writeln!(output, "  br label %bb{}", fallback_target.index());
                            return;
                        }

                        let opcode = compare_opcode(BinaryOp::EqEq, &rendered.ty);
                        for (index, arm) in arms.iter().enumerate() {
                            if index > 0 {
                                let _ = writeln!(
                                    output,
                                    "{}:",
                                    integer_match_dispatch_block_name(block_id, index)
                                );
                            }
                            let compare = self.fresh_temp();
                            let _ = writeln!(
                                output,
                                "  {compare} = {opcode} {} {}, {}",
                                rendered.llvm_ty, rendered.repr, arm.value
                            );
                            let false_target = if index + 1 == arms.len() {
                                format!("bb{}", fallback_target.index())
                            } else {
                                integer_match_dispatch_block_name(block_id, index + 1)
                            };
                            let _ = writeln!(
                                output,
                                "  br i1 {compare}, label %bb{}, label %{false_target}",
                                arm.target.index()
                            );
                        }
                    }
                    SupportedMatchLowering::IntegerGuarded {
                        arms,
                        fallback_target,
                    } => {
                        if arms.is_empty() {
                            let _ = writeln!(output, "  br label %bb{}", fallback_target.index());
                            return;
                        }

                        let opcode = compare_opcode(BinaryOp::EqEq, &rendered.ty);
                        for (index, arm) in arms.iter().enumerate() {
                            if index > 0 {
                                let _ = writeln!(
                                    output,
                                    "{}:",
                                    integer_match_dispatch_block_name(block_id, index)
                                );
                            }
                            let false_target = if index + 1 == arms.len() {
                                format!("bb{}", fallback_target.index())
                            } else {
                                integer_match_dispatch_block_name(block_id, index + 1)
                            };
                            let guard_target = match arm.guard {
                                SupportedBoolGuard::Always => format!("bb{}", arm.target.index()),
                                SupportedBoolGuard::Dynamic(_) => {
                                    integer_match_guard_block_name(block_id, index)
                                }
                            };

                            match &arm.pattern {
                                SupportedIntegerMatchPattern::Literal(value) => {
                                    let compare = self.fresh_temp();
                                    let _ = writeln!(
                                        output,
                                        "  {compare} = {opcode} {} {}, {}",
                                        rendered.llvm_ty, rendered.repr, value
                                    );
                                    match arm.guard {
                                        SupportedBoolGuard::Always => {
                                            let _ = writeln!(
                                                output,
                                                "  br i1 {compare}, label %bb{}, label %{false_target}",
                                                arm.target.index()
                                            );
                                        }
                                        SupportedBoolGuard::Dynamic(_) => {
                                            let _ = writeln!(
                                                output,
                                                "  br i1 {compare}, label %{guard_target}, label %{false_target}"
                                            );
                                        }
                                    }
                                }
                                SupportedIntegerMatchPattern::CatchAll => match arm.guard {
                                    SupportedBoolGuard::Always => {
                                        let _ = writeln!(
                                            output,
                                            "  br label %bb{}",
                                            arm.target.index()
                                        );
                                    }
                                    SupportedBoolGuard::Dynamic(_) => {
                                        let _ = writeln!(output, "  br label %{guard_target}");
                                    }
                                },
                            }

                            if let SupportedBoolGuard::Dynamic(expr_id) = arm.guard {
                                let _ = writeln!(output, "{guard_target}:");
                                let guard_binding =
                                    arm.binding_local.map(|local| GuardBindingValue {
                                        local,
                                        value: rendered.clone(),
                                    });
                                if let Some(binding) = guard_binding.as_ref()
                                    && let Some(local) =
                                        mir_local_for_hir_local(self.body, binding.local)
                                {
                                    let _ = writeln!(
                                        output,
                                        "  store {} {}, ptr {}",
                                        binding.value.llvm_ty,
                                        binding.value.repr,
                                        llvm_slot_name(self.body, local)
                                    );
                                }
                                let condition = self.render_bool_guard_expr(
                                    output,
                                    expr_id,
                                    terminator.span,
                                    guard_binding.as_ref(),
                                );
                                let _ = writeln!(
                                    output,
                                    "  br i1 {}, label %bb{}, label %{false_target}",
                                    condition.repr,
                                    arm.target.index()
                                );
                            }
                        }
                    }
                    SupportedMatchLowering::String {
                        arms,
                        fallback_target,
                    } => {
                        if arms.is_empty() {
                            let _ = writeln!(output, "  br label %bb{}", fallback_target.index());
                            return;
                        }

                        for (index, arm) in arms.iter().enumerate() {
                            if index > 0 {
                                let _ = writeln!(
                                    output,
                                    "{}:",
                                    integer_match_dispatch_block_name(block_id, index)
                                );
                            }
                            let compare = self
                                .render_string_match_literal_condition(
                                    output,
                                    rendered.clone(),
                                    &arm.value,
                                    terminator.span,
                                )
                                .repr;
                            let false_target = if index + 1 == arms.len() {
                                format!("bb{}", fallback_target.index())
                            } else {
                                integer_match_dispatch_block_name(block_id, index + 1)
                            };
                            let _ = writeln!(
                                output,
                                "  br i1 {compare}, label %bb{}, label %{false_target}",
                                arm.target.index()
                            );
                        }
                    }
                    SupportedMatchLowering::StringGuarded {
                        arms,
                        fallback_target,
                    } => {
                        if arms.is_empty() {
                            let _ = writeln!(output, "  br label %bb{}", fallback_target.index());
                            return;
                        }

                        for (index, arm) in arms.iter().enumerate() {
                            if index > 0 {
                                let _ = writeln!(
                                    output,
                                    "{}:",
                                    integer_match_dispatch_block_name(block_id, index)
                                );
                            }
                            let false_target = if index + 1 == arms.len() {
                                format!("bb{}", fallback_target.index())
                            } else {
                                integer_match_dispatch_block_name(block_id, index + 1)
                            };
                            let guard_target = match arm.guard {
                                SupportedBoolGuard::Always => format!("bb{}", arm.target.index()),
                                SupportedBoolGuard::Dynamic(_) => {
                                    integer_match_guard_block_name(block_id, index)
                                }
                            };

                            match &arm.pattern {
                                SupportedStringMatchPattern::Literal(value) => {
                                    let compare = self
                                        .render_string_match_literal_condition(
                                            output,
                                            rendered.clone(),
                                            value,
                                            terminator.span,
                                        )
                                        .repr;
                                    match arm.guard {
                                        SupportedBoolGuard::Always => {
                                            let _ = writeln!(
                                                output,
                                                "  br i1 {compare}, label %bb{}, label %{false_target}",
                                                arm.target.index()
                                            );
                                        }
                                        SupportedBoolGuard::Dynamic(_) => {
                                            let _ = writeln!(
                                                output,
                                                "  br i1 {compare}, label %{guard_target}, label %{false_target}"
                                            );
                                        }
                                    }
                                }
                                SupportedStringMatchPattern::CatchAll => match arm.guard {
                                    SupportedBoolGuard::Always => {
                                        let _ = writeln!(
                                            output,
                                            "  br label %bb{}",
                                            arm.target.index()
                                        );
                                    }
                                    SupportedBoolGuard::Dynamic(_) => {
                                        let _ = writeln!(output, "  br label %{guard_target}");
                                    }
                                },
                            }

                            if let SupportedBoolGuard::Dynamic(expr_id) = arm.guard {
                                let _ = writeln!(output, "{guard_target}:");
                                let guard_binding =
                                    arm.binding_local.map(|local| GuardBindingValue {
                                        local,
                                        value: rendered.clone(),
                                    });
                                if let Some(binding) = guard_binding.as_ref()
                                    && let Some(local) =
                                        mir_local_for_hir_local(self.body, binding.local)
                                {
                                    let _ = writeln!(
                                        output,
                                        "  store {} {}, ptr {}",
                                        binding.value.llvm_ty,
                                        binding.value.repr,
                                        llvm_slot_name(self.body, local)
                                    );
                                }
                                let condition = self.render_bool_guard_expr(
                                    output,
                                    expr_id,
                                    terminator.span,
                                    guard_binding.as_ref(),
                                );
                                let _ = writeln!(
                                    output,
                                    "  br i1 {}, label %bb{}, label %{false_target}",
                                    condition.repr,
                                    arm.target.index()
                                );
                            }
                        }
                    }
                    SupportedMatchLowering::Enum {
                        arms,
                        fallback_target,
                    } => {
                        if arms.is_empty() {
                            let _ = writeln!(output, "  br label %bb{}", fallback_target.index());
                            return;
                        }

                        let tag = self.fresh_temp();
                        let _ = writeln!(
                            output,
                            "  {tag} = extractvalue {} {}, 0",
                            rendered.llvm_ty, rendered.repr
                        );

                        for (index, arm) in arms.iter().enumerate() {
                            if index > 0 {
                                let _ = writeln!(
                                    output,
                                    "{}:",
                                    integer_match_dispatch_block_name(block_id, index)
                                );
                            }
                            let false_target = if index + 1 == arms.len() {
                                format!("bb{}", fallback_target.index())
                            } else {
                                integer_match_dispatch_block_name(block_id, index + 1)
                            };
                            let guard_target = match arm.guard {
                                SupportedBoolGuard::Always => format!("bb{}", arm.target.index()),
                                SupportedBoolGuard::Dynamic(_) => {
                                    integer_match_guard_block_name(block_id, index)
                                }
                            };

                            let nested_condition = arm
                                .nested_pattern
                                .then(|| {
                                    self.render_destructure_pattern_condition(
                                        output,
                                        arm.pattern,
                                        &rendered,
                                        terminator.span,
                                    )
                                })
                                .flatten();
                            if let Some(condition) = nested_condition {
                                match arm.guard {
                                    SupportedBoolGuard::Always => {
                                        let _ = writeln!(
                                            output,
                                            "  br i1 {}, label %bb{}, label %{false_target}",
                                            condition.repr,
                                            arm.target.index()
                                        );
                                    }
                                    SupportedBoolGuard::Dynamic(_) => {
                                        let _ = writeln!(
                                            output,
                                            "  br i1 {}, label %{guard_target}, label %{false_target}",
                                            condition.repr
                                        );
                                    }
                                }
                            } else {
                                match arm.variant_index {
                                    Some(variant_index) => {
                                        let compare = self.fresh_temp();
                                        let _ = writeln!(
                                            output,
                                            "  {compare} = icmp eq i64 {tag}, {variant_index}"
                                        );
                                        match arm.guard {
                                            SupportedBoolGuard::Always => {
                                                let _ = writeln!(
                                                    output,
                                                    "  br i1 {compare}, label %bb{}, label %{false_target}",
                                                    arm.target.index()
                                                );
                                            }
                                            SupportedBoolGuard::Dynamic(_) => {
                                                let _ = writeln!(
                                                    output,
                                                    "  br i1 {compare}, label %{guard_target}, label %{false_target}"
                                                );
                                            }
                                        }
                                    }
                                    None => match arm.guard {
                                        SupportedBoolGuard::Always => {
                                            let _ = writeln!(
                                                output,
                                                "  br label %bb{}",
                                                arm.target.index()
                                            );
                                        }
                                        SupportedBoolGuard::Dynamic(_) => {
                                            let _ = writeln!(output, "  br label %{guard_target}");
                                        }
                                    },
                                }
                            }

                            if let SupportedBoolGuard::Dynamic(expr_id) = arm.guard {
                                let _ = writeln!(output, "{guard_target}:");
                                self.bind_pattern_value(
                                    output,
                                    arm.pattern,
                                    rendered.clone(),
                                    terminator.span,
                                );
                                let condition = self.render_bool_guard_expr(
                                    output,
                                    expr_id,
                                    terminator.span,
                                    None,
                                );
                                let _ = writeln!(
                                    output,
                                    "  br i1 {}, label %bb{}, label %{false_target}",
                                    condition.repr,
                                    arm.target.index()
                                );
                            }
                        }
                    }
                }
            }
            TerminatorKind::ForLoop { exit_target, .. } => {
                let loop_lowering = self
                    .prepared
                    .supported_for_loops
                    .get(&block_id)
                    .unwrap_or_else(|| {
                        panic!(
                            "prepared `for await` at block {:?} should have lowering metadata",
                            block_id
                        )
                    });
                let index = self.fresh_temp();
                let continue_flag = self.fresh_temp();
                let _ = writeln!(
                    output,
                    "  {index} = load i64, ptr {}",
                    for_await_index_slot_name(block_id)
                );
                if matches!(
                    loop_lowering.iterable_kind,
                    SupportedForLoopIterableKind::String
                ) {
                    // A place-rooted `String` is projected here rather than read in the
                    // entry block: the binding is only stored once its block runs, so an
                    // entry-block read would load an uninitialized slot. Re-reading also
                    // sees a loop body that reassigns the iterable.
                    let len = match &loop_lowering.iterable_root {
                        SupportedForLoopIterableRoot::Place(_) => {
                            let (iterable_ptr, _) = self.render_for_loop_iterable_pointer(
                                output,
                                block_id,
                                loop_lowering,
                                terminator.span,
                            );
                            let len_ptr = self.fresh_temp();
                            let _ = writeln!(
                                output,
                                "  {len_ptr} = getelementptr inbounds {llvm_string}, ptr {iterable_ptr}, i32 0, i32 1",
                                llvm_string = llvm_string_aggregate_ty()
                            );
                            let len = self.fresh_temp();
                            let _ = writeln!(output, "  {len} = load i64, ptr {len_ptr}");
                            len
                        }
                        _ => {
                            let len = self.fresh_temp();
                            let _ = writeln!(
                                output,
                                "  {len} = load i64, ptr {}",
                                for_await_len_slot_name(block_id)
                            );
                            len
                        }
                    };
                    let _ = writeln!(output, "  {continue_flag} = icmp ult i64 {index}, {len}");
                } else {
                    let _ = writeln!(
                        output,
                        "  {continue_flag} = icmp ult i64 {index}, {}",
                        loop_lowering.iterable_len
                    );
                }
                let _ = writeln!(
                    output,
                    "  br i1 {continue_flag}, label %{}, label %bb{}",
                    for_await_setup_block_name(block_id),
                    exit_target.index()
                );
            }
        }
    }

    fn render_direct_local_capturing_closure_call(
        &mut self,
        output: &mut String,
        closure_id: mir::ClosureId,
        args: &[mir::CallArgument],
        span: Span,
    ) -> Option<LoweredValue> {
        let closure = self.body.closure(closure_id);
        let closure_ty = self
            .emitter
            .input
            .typeck
            .expr_ty(closure.expr)
            .cloned()
            .expect("prepared direct local capturing-closure calls should preserve callable types");
        let Ty::Callable { params, ret } = closure_ty else {
            panic!(
                "prepared direct local capturing-closure calls at {span:?} should only target callable values"
            );
        };
        assert!(
            args.iter().all(|arg| arg.name.is_none()) && args.len() == params.len(),
            "prepared direct local capturing-closure calls at {span:?} should only contain positional arguments matching the callable arity"
        );

        let mut rendered_args = Vec::with_capacity(closure.captures.len() + args.len());
        for capture in &closure.captures {
            let value =
                self.render_operand(output, &Operand::Place(Place::local(capture.local)), span);
            rendered_args.push(format!("{} {}", value.llvm_ty, value.repr));
        }
        for (arg, param_ty) in args.iter().zip(params.iter()) {
            let value = self.render_operand(output, &arg.value, span);
            assert!(
                param_ty.compatible_with(&value.ty),
                "prepared direct local capturing-closure calls at {span:?} should preserve callable argument types"
            );
            rendered_args.push(format!("{} {}", value.llvm_ty, value.repr));
        }

        let rendered_args = rendered_args.join(", ");
        let return_ty = ret.as_ref().clone();
        let return_llvm_ty = self
            .emitter
            .lower_llvm_type(&return_ty, span, "call result")
            .expect(
                "prepared direct local capturing-closure calls should only produce lowered callable result types",
            );
        let callee_name = closure_llvm_name(&self.prepared.signature.llvm_name, closure_id);

        if is_void_ty(&return_ty) {
            let _ = writeln!(
                output,
                "  call {return_llvm_ty} @{callee_name}({rendered_args})"
            );
            None
        } else {
            let temp = self.fresh_temp();
            let _ = writeln!(
                output,
                "  {temp} = call {return_llvm_ty} @{callee_name}({rendered_args})"
            );
            Some(LoweredValue {
                ty: return_ty,
                llvm_ty: return_llvm_ty,
                repr: temp,
            })
        }
    }

    fn ordinary_control_flow_capturing_closure_call(
        &self,
        block_id: mir::BasicBlockId,
        callee: &Operand,
    ) -> Option<SupportedOrdinaryCapturingClosureCall> {
        let Operand::Place(place) = callee else {
            return None;
        };
        if !place.projections.is_empty() {
            return None;
        }
        self.prepared
            .ordinary_control_flow_capturing_closure_calls
            .get(&(block_id, place.base))
            .cloned()
    }

    fn direct_local_capturing_closure_call_return_ty(
        &self,
        closure_id: mir::ClosureId,
        span: Span,
    ) -> Ty {
        let closure = self.body.closure(closure_id);
        let closure_ty = self
            .emitter
            .input
            .typeck
            .expr_ty(closure.expr)
            .cloned()
            .unwrap_or_else(|| {
                panic!(
                    "prepared direct local capturing-closure calls at {span:?} should preserve callable types"
                )
            });
        let Ty::Callable { ret, .. } = closure_ty else {
            panic!(
                "prepared direct local capturing-closure calls at {span:?} should only target callable values"
            );
        };
        ret.as_ref().clone()
    }

    fn render_ordinary_control_flow_capturing_closure_call(
        &mut self,
        output: &mut String,
        lowering: &SupportedOrdinaryCapturingClosureCall,
        args: &[mir::CallArgument],
        span: Span,
    ) -> Option<LoweredValue> {
        match lowering {
            SupportedOrdinaryCapturingClosureCall::Branch {
                condition,
                then_closure,
                else_closure,
            } => {
                let condition = self.render_operand(output, condition, span);
                assert!(
                    condition.ty.is_bool(),
                    "prepared ordinary capturing-closure control-flow calls at {span:?} should branch on `Bool` conditions"
                );
                let return_ty =
                    self.direct_local_capturing_closure_call_return_ty(*then_closure, span);
                let return_llvm_ty = (!is_void_ty(&return_ty)).then(|| {
                    self.emitter
                        .lower_llvm_type(&return_ty, span, "call result")
                        .expect(
                            "prepared ordinary capturing-closure control-flow calls should lower callable result types",
                        )
                });
                let result_slot = return_llvm_ty.as_ref().map(|llvm_ty| {
                    let slot = self.fresh_temp();
                    let _ = writeln!(output, "  {slot} = alloca {llvm_ty}");
                    slot
                });
                let then_label = self.fresh_label("ordinary_call_if_then");
                let else_label = self.fresh_label("ordinary_call_if_else");
                let end_label = self.fresh_label("ordinary_call_if_end");
                let _ = writeln!(
                    output,
                    "  br i1 {}, label %{then_label}, label %{else_label}",
                    condition.repr
                );

                let _ = writeln!(output, "{then_label}:");
                if let Some(value) = self.render_direct_local_capturing_closure_call(
                    output,
                    *then_closure,
                    args,
                    span,
                ) && let Some(result_slot) = result_slot.as_ref()
                {
                    let _ = writeln!(
                        output,
                        "  store {} {}, ptr {result_slot}",
                        value.llvm_ty, value.repr
                    );
                }
                let _ = writeln!(output, "  br label %{end_label}");

                let _ = writeln!(output, "{else_label}:");
                if let Some(value) = self.render_direct_local_capturing_closure_call(
                    output,
                    *else_closure,
                    args,
                    span,
                ) && let Some(result_slot) = result_slot.as_ref()
                {
                    let _ = writeln!(
                        output,
                        "  store {} {}, ptr {result_slot}",
                        value.llvm_ty, value.repr
                    );
                }
                let _ = writeln!(output, "  br label %{end_label}");

                let _ = writeln!(output, "{end_label}:");
                result_slot.map(|slot| {
                    self.render_loaded_pointer_value(output, slot, return_ty.clone(), span)
                })
            }
            SupportedOrdinaryCapturingClosureCall::BoolMatch {
                scrutinee,
                true_closure,
                false_closure,
            } => self.render_ordinary_control_flow_capturing_closure_call(
                output,
                &SupportedOrdinaryCapturingClosureCall::Branch {
                    condition: scrutinee.clone(),
                    then_closure: *true_closure,
                    else_closure: *false_closure,
                },
                args,
                span,
            ),
            SupportedOrdinaryCapturingClosureCall::IntegerMatch {
                scrutinee,
                arms,
                fallback_closure,
            } => {
                let scrutinee = self.render_operand(output, scrutinee, span);
                let return_ty =
                    self.direct_local_capturing_closure_call_return_ty(*fallback_closure, span);
                let return_llvm_ty = (!is_void_ty(&return_ty)).then(|| {
                    self.emitter
                        .lower_llvm_type(&return_ty, span, "call result")
                        .expect(
                            "prepared ordinary capturing-closure control-flow calls should lower callable result types",
                        )
                });
                let result_slot = return_llvm_ty.as_ref().map(|llvm_ty| {
                    let slot = self.fresh_temp();
                    let _ = writeln!(output, "  {slot} = alloca {llvm_ty}");
                    slot
                });
                let end_label = self.fresh_label("ordinary_call_match_end");
                let fallback_label = self.fresh_label("ordinary_call_match_fallback");
                let dispatch_labels = (0..arms.len())
                    .map(|_| self.fresh_label("ordinary_call_match_dispatch"))
                    .collect::<Vec<_>>();
                let arm_labels = (0..arms.len())
                    .map(|_| self.fresh_label("ordinary_call_match_arm"))
                    .collect::<Vec<_>>();
                let opcode = compare_opcode(BinaryOp::EqEq, &scrutinee.ty);

                if arms.is_empty() {
                    let _ = writeln!(output, "  br label %{fallback_label}");
                } else {
                    for (index, arm) in arms.iter().enumerate() {
                        if index > 0 {
                            let _ = writeln!(output, "{}:", dispatch_labels[index]);
                        }
                        let compare = self.fresh_temp();
                        let _ = writeln!(
                            output,
                            "  {compare} = {opcode} {} {}, {}",
                            scrutinee.llvm_ty, scrutinee.repr, arm.value
                        );
                        let false_target = if index + 1 == arms.len() {
                            fallback_label.clone()
                        } else {
                            dispatch_labels[index + 1].clone()
                        };
                        let _ = writeln!(
                            output,
                            "  br i1 {compare}, label %{}, label %{false_target}",
                            arm_labels[index]
                        );
                    }
                }

                for (arm, arm_label) in arms.iter().zip(arm_labels.iter()) {
                    let _ = writeln!(output, "{arm_label}:");
                    if let Some(value) = self.render_direct_local_capturing_closure_call(
                        output,
                        arm.closure_id,
                        args,
                        span,
                    ) && let Some(result_slot) = result_slot.as_ref()
                    {
                        let _ = writeln!(
                            output,
                            "  store {} {}, ptr {result_slot}",
                            value.llvm_ty, value.repr
                        );
                    }
                    let _ = writeln!(output, "  br label %{end_label}");
                }

                let _ = writeln!(output, "{fallback_label}:");
                if let Some(value) = self.render_direct_local_capturing_closure_call(
                    output,
                    *fallback_closure,
                    args,
                    span,
                ) && let Some(result_slot) = result_slot.as_ref()
                {
                    let _ = writeln!(
                        output,
                        "  store {} {}, ptr {result_slot}",
                        value.llvm_ty, value.repr
                    );
                }
                let _ = writeln!(output, "  br label %{end_label}");

                let _ = writeln!(output, "{end_label}:");
                result_slot.map(|slot| {
                    self.render_loaded_pointer_value(output, slot, return_ty.clone(), span)
                })
            }
            SupportedOrdinaryCapturingClosureCall::StringMatch {
                scrutinee,
                arms,
                fallback_closure,
            } => {
                let scrutinee = self.render_operand(output, scrutinee, span);
                let return_ty =
                    self.direct_local_capturing_closure_call_return_ty(*fallback_closure, span);
                let return_llvm_ty = (!is_void_ty(&return_ty)).then(|| {
                    self.emitter
                        .lower_llvm_type(&return_ty, span, "call result")
                        .expect(
                            "prepared ordinary capturing-closure control-flow calls should lower callable result types",
                        )
                });
                let result_slot = return_llvm_ty.as_ref().map(|llvm_ty| {
                    let slot = self.fresh_temp();
                    let _ = writeln!(output, "  {slot} = alloca {llvm_ty}");
                    slot
                });
                let end_label = self.fresh_label("ordinary_call_match_end");
                let fallback_label = self.fresh_label("ordinary_call_match_fallback");
                let dispatch_labels = (0..arms.len())
                    .map(|_| self.fresh_label("ordinary_call_match_dispatch"))
                    .collect::<Vec<_>>();
                let arm_labels = (0..arms.len())
                    .map(|_| self.fresh_label("ordinary_call_match_arm"))
                    .collect::<Vec<_>>();

                if arms.is_empty() {
                    let _ = writeln!(output, "  br label %{fallback_label}");
                } else {
                    for (index, arm) in arms.iter().enumerate() {
                        if index > 0 {
                            let _ = writeln!(output, "{}:", dispatch_labels[index]);
                        }
                        let compare = self
                            .render_string_match_literal_condition(
                                output,
                                scrutinee.clone(),
                                &arm.value,
                                span,
                            )
                            .repr;
                        let false_target = if index + 1 == arms.len() {
                            fallback_label.clone()
                        } else {
                            dispatch_labels[index + 1].clone()
                        };
                        let _ = writeln!(
                            output,
                            "  br i1 {compare}, label %{}, label %{false_target}",
                            arm_labels[index]
                        );
                    }
                }

                for (arm, arm_label) in arms.iter().zip(arm_labels.iter()) {
                    let _ = writeln!(output, "{arm_label}:");
                    if let Some(value) = self.render_direct_local_capturing_closure_call(
                        output,
                        arm.closure_id,
                        args,
                        span,
                    ) && let Some(result_slot) = result_slot.as_ref()
                    {
                        let _ = writeln!(
                            output,
                            "  store {} {}, ptr {result_slot}",
                            value.llvm_ty, value.repr
                        );
                    }
                    let _ = writeln!(output, "  br label %{end_label}");
                }

                let _ = writeln!(output, "{fallback_label}:");
                if let Some(value) = self.render_direct_local_capturing_closure_call(
                    output,
                    *fallback_closure,
                    args,
                    span,
                ) && let Some(result_slot) = result_slot.as_ref()
                {
                    let _ = writeln!(
                        output,
                        "  store {} {}, ptr {result_slot}",
                        value.llvm_ty, value.repr
                    );
                }
                let _ = writeln!(output, "  br label %{end_label}");

                let _ = writeln!(output, "{end_label}:");
                result_slot.map(|slot| {
                    self.render_loaded_pointer_value(output, slot, return_ty.clone(), span)
                })
            }
            SupportedOrdinaryCapturingClosureCall::StringGuardedMatch {
                scrutinee,
                arms,
                fallback_closure,
            } => {
                let scrutinee = self.render_operand(output, scrutinee, span);
                let return_ty =
                    self.direct_local_capturing_closure_call_return_ty(*fallback_closure, span);
                let return_llvm_ty = (!is_void_ty(&return_ty)).then(|| {
                    self.emitter
                        .lower_llvm_type(&return_ty, span, "call result")
                        .expect(
                            "prepared ordinary capturing-closure control-flow calls should lower callable result types",
                        )
                });
                let result_slot = return_llvm_ty.as_ref().map(|llvm_ty| {
                    let slot = self.fresh_temp();
                    let _ = writeln!(output, "  {slot} = alloca {llvm_ty}");
                    slot
                });
                let end_label = self.fresh_label("ordinary_call_match_end");
                let fallback_label = self.fresh_label("ordinary_call_match_fallback");
                let dispatch_labels = (0..arms.len())
                    .map(|_| self.fresh_label("ordinary_call_match_dispatch"))
                    .collect::<Vec<_>>();
                let guard_labels = (0..arms.len())
                    .map(|_| self.fresh_label("ordinary_call_match_guard"))
                    .collect::<Vec<_>>();
                let arm_labels = (0..arms.len())
                    .map(|_| self.fresh_label("ordinary_call_match_arm"))
                    .collect::<Vec<_>>();

                if arms.is_empty() {
                    let _ = writeln!(output, "  br label %{fallback_label}");
                } else {
                    for (index, arm) in arms.iter().enumerate() {
                        if index > 0 {
                            let _ = writeln!(output, "{}:", dispatch_labels[index]);
                        }
                        let false_target = if index + 1 == arms.len() {
                            fallback_label.clone()
                        } else {
                            dispatch_labels[index + 1].clone()
                        };
                        let guard_target = match arm.guard {
                            SupportedBoolGuard::Always => arm_labels[index].clone(),
                            SupportedBoolGuard::Dynamic(_) => guard_labels[index].clone(),
                        };

                        match &arm.pattern {
                            SupportedStringMatchPattern::Literal(value) => {
                                let compare = self
                                    .render_string_match_literal_condition(
                                        output,
                                        scrutinee.clone(),
                                        value,
                                        span,
                                    )
                                    .repr;
                                let _ = writeln!(
                                    output,
                                    "  br i1 {compare}, label %{guard_target}, label %{false_target}"
                                );
                            }
                            SupportedStringMatchPattern::CatchAll => {
                                let _ = writeln!(output, "  br label %{guard_target}");
                            }
                        }

                        if let SupportedBoolGuard::Dynamic(expr_id) = arm.guard {
                            let _ = writeln!(output, "{}:", guard_labels[index]);
                            let guard_binding = arm.binding_local.map(|local| GuardBindingValue {
                                local,
                                value: scrutinee.clone(),
                            });
                            if let Some(binding) = guard_binding.as_ref()
                                && let Some(local) =
                                    mir_local_for_hir_local(self.body, binding.local)
                            {
                                let _ = writeln!(
                                    output,
                                    "  store {} {}, ptr {}",
                                    binding.value.llvm_ty,
                                    binding.value.repr,
                                    llvm_slot_name(self.body, local)
                                );
                            }
                            let condition = self.render_bool_guard_expr(
                                output,
                                expr_id,
                                span,
                                guard_binding.as_ref(),
                            );
                            let _ = writeln!(
                                output,
                                "  br i1 {}, label %{}, label %{false_target}",
                                condition.repr, arm_labels[index]
                            );
                        }
                    }
                }

                for (arm, arm_label) in arms.iter().zip(arm_labels.iter()) {
                    let _ = writeln!(output, "{arm_label}:");
                    if let Some(value) = self.render_direct_local_capturing_closure_call(
                        output,
                        arm.closure_id,
                        args,
                        span,
                    ) && let Some(result_slot) = result_slot.as_ref()
                    {
                        let _ = writeln!(
                            output,
                            "  store {} {}, ptr {result_slot}",
                            value.llvm_ty, value.repr
                        );
                    }
                    let _ = writeln!(output, "  br label %{end_label}");
                }

                let _ = writeln!(output, "{fallback_label}:");
                if let Some(value) = self.render_direct_local_capturing_closure_call(
                    output,
                    *fallback_closure,
                    args,
                    span,
                ) && let Some(result_slot) = result_slot.as_ref()
                {
                    let _ = writeln!(
                        output,
                        "  store {} {}, ptr {result_slot}",
                        value.llvm_ty, value.repr
                    );
                }
                let _ = writeln!(output, "  br label %{end_label}");

                let _ = writeln!(output, "{end_label}:");
                result_slot.map(|slot| {
                    self.render_loaded_pointer_value(output, slot, return_ty.clone(), span)
                })
            }
        }
    }

    fn render_rvalue(
        &mut self,
        output: &mut String,
        block_id: mir::BasicBlockId,
        value: &Rvalue,
        expected_ty: Option<&Ty>,
        span: Span,
    ) -> Option<LoweredValue> {
        match value {
            Rvalue::Use(operand) => Some(self.render_operand(output, operand, span)),
            Rvalue::Question(operand) => Some(self.render_operand(output, operand, span)),
            Rvalue::Call {
                callee,
                args,
                type_arguments,
                length_arguments,
            } => {
                if let Operand::Place(place) = callee
                    && place.projections.is_empty()
                    && let Some(closure_id) = self
                        .prepared
                        .direct_local_capturing_closures
                        .get(&place.base)
                        .copied()
                {
                    self.render_direct_local_capturing_closure_call(output, closure_id, args, span)
                } else if let Some(lowering) =
                    self.ordinary_control_flow_capturing_closure_call(block_id, callee)
                {
                    self.render_ordinary_control_flow_capturing_closure_call(
                        output, &lowering, args, span,
                    )
                } else if let Some(function) = self.emitter.resolve_direct_callee_function(callee) {
                    // 泛型体里的 bound 方法调用在 MIR 里是 `TraitMethod`。
                    // 这个 body 已经按当前实例化 prepared，receiver 的具体类型
                    // 可以从局部类型读出来；解析成功就换成具体方法，调用点
                    // 保持直接调用（RFC §5），不需要 vtable 或间接调用。
                    let function = if matches!(function, FunctionRef::TraitMethod { .. }) {
                        let receiver_ty = args.first().and_then(|receiver| match &receiver.value {
                            mir::Operand::Place(place) => self.prepared_place_type(place, span),
                            _ => None,
                        });
                        self.emitter
                            .resolve_bound_callee(function, receiver_ty.as_ref())
                    } else {
                        function
                    };
                    // The body is rendered once per instantiation, so the call's
                    // type arguments are read through this body's substitutions.
                    let type_arguments = type_arguments
                        .iter()
                        .map(|argument| {
                            crate::layout::substitute_generic_names(
                                argument,
                                &self.prepared.signature.substitutions,
                            )
                        })
                        .collect::<Vec<_>>();
                    let length_arguments = length_arguments
                        .iter()
                        .map(|argument| {
                            crate::layout::specialize_length_argument(
                                argument,
                                &self.prepared.signature.lengths,
                            )
                        })
                        .collect::<Vec<_>>();
                    let Some(signature) = self.emitter.signature_for_call(
                        &function,
                        &type_arguments,
                        &length_arguments,
                        || {
                            let receiver = args.first()?;
                            match &receiver.value {
                                mir::Operand::Place(place) => self.prepared_place_type(place, span),
                                _ => None,
                            }
                        },
                        expected_ty,
                    ) else {
                        // A direct call must have been pinned to one concrete
                        // instantiation during preparation; if it was not, the
                        // module is rejected with a diagnostic rather than
                        // panicking half-way through rendering.
                        self.emitter.report_renderer_diagnostic(crate::naming::unsupported(
                            span,
                            "LLVM IR backend foundation could not pick an instantiation for this direct call",
                        ));
                        return None;
                    };
                    let ordered_args = self
                        .emitter
                        .ordered_call_args(args, signature)
                        .expect("prepared direct calls should preserve callee argument mapping");
                    let mut rendered_args = Vec::with_capacity(ordered_args.len());
                    for (index, arg) in ordered_args.iter().enumerate() {
                        let by_reference = signature
                            .params
                            .get(index)
                            .is_some_and(|param| param.by_reference);
                        if by_reference {
                            // Pass the address of the receiver place so the method
                            // writes through to the caller's binding.
                            let Operand::Place(place) = &arg.value else {
                                panic!(
                                    "prepared by-reference receivers at {span:?} should lower to places"
                                );
                            };
                            let (ptr, _) = self.render_place_pointer(output, place, span);
                            rendered_args.push(format!("ptr {ptr}"));
                            continue;
                        }
                        let value = self.render_operand(output, &arg.value, span);
                        // P2a：`extern "c"` 声明的函数类型形参在 C 侧是裸函数
                        // 指针；QL callable 值必须在这里降成 C 约定适配器（见
                        // `render_c_fn_pointer_argument`）。
                        // 只有用户写的 `extern` 块声明才是 C ABI；跨包 bridge
                        // 转发函数同样没有 body，但形参按 QL ABI 传 16B 聚合。
                        let c_foreign_callable = signature.is_foreign_declaration
                            && signature
                                .params
                                .get(index)
                                .is_some_and(|param| matches!(param.ty, Ty::Callable { .. }));
                        if c_foreign_callable {
                            let param_ty = signature.params[index].ty.clone();
                            let rendered =
                                self.render_c_fn_pointer_argument(output, value, &param_ty, span);
                            rendered_args.push(rendered);
                            continue;
                        }
                        rendered_args.push(format!("{} {}", value.llvm_ty, value.repr));
                    }
                    let rendered_args = rendered_args.join(", ");

                    if is_void_ty(&signature.return_ty) {
                        let _ = writeln!(
                            output,
                            "  call {} @{}({rendered_args})",
                            signature.return_llvm_ty, signature.llvm_name
                        );
                        None
                    } else {
                        let temp = self.fresh_temp();
                        let _ = writeln!(
                            output,
                            "  {temp} = call {} @{}({rendered_args})",
                            signature.return_llvm_ty, signature.llvm_name
                        );
                        let ty = if signature.is_async {
                            Ty::TaskHandle(Box::new(signature.body_return_ty.clone()))
                        } else {
                            signature.return_ty.clone()
                        };
                        Some(LoweredValue {
                            ty,
                            llvm_ty: signature.return_llvm_ty.clone(),
                            repr: temp,
                        })
                    }
                } else {
                    let callee = self.render_operand(output, callee, span);
                    // 捕获闭包值在 LLVM IR 里没有运行时表示（`null` 只是一个
                    // 哨兵）。正常路径由准备阶段拦截；这里把它当内部错误，
                    // 绝不 emit `call null`（RFC §5 P0 [IR] / 最后防线）。
                    if callee.repr == "null" {
                        self.emitter.report_renderer_diagnostic(crate::naming::unsupported(
                            span,
                            "LLVM IR backend reached an indirect call through a capturing closure value, which has no runtime representation",
                        ));
                        return None;
                    }
                    let Ty::Callable { params, ret } = &callee.ty else {
                        panic!(
                            "prepared calls should only contain direct resolved callees or callable operands"
                        );
                    };
                    assert!(
                        args.iter().all(|arg| arg.name.is_none()) && args.len() == params.len(),
                        "prepared indirect calls at {span:?} should only contain positional arguments matching the callable arity"
                    );
                    let rendered_args = args
                        .iter()
                        .zip(params.iter())
                        .map(|(arg, param_ty)| {
                            let value = self.render_operand(output, &arg.value, span);
                            assert!(
                                backend_value_compatible(
                                    self.emitter.input.hir,
                                    self.emitter.input.resolution,
                                    param_ty,
                                    &value.ty,
                                ),
                                "prepared indirect calls at {span:?} should preserve callable argument types"
                            );
                            format!("{} {}", value.llvm_ty, value.repr)
                        })
                        .collect::<Vec<_>>()
                        .join(", ");
                    let return_ty = ret.as_ref().clone();
                    let return_llvm_ty = self
                        .emitter
                        .lower_llvm_type(&return_ty, span, "call result")
                        .expect(
                            "prepared indirect calls should only produce lowered callable result types",
                        );

                    if is_void_ty(&return_ty) {
                        self.render_indirect_callable_call(
                            output,
                            &callee,
                            &rendered_args,
                            &return_llvm_ty,
                        );
                        None
                    } else {
                        let temp = self.render_indirect_callable_call(
                            output,
                            &callee,
                            &rendered_args,
                            &return_llvm_ty,
                        );
                        Some(LoweredValue {
                            ty: return_ty,
                            llvm_ty: return_llvm_ty,
                            repr: temp
                                .expect("a valued indirect call should produce a result temp"),
                        })
                    }
                }
            }
            Rvalue::TaskSpawn {
                callee,
                args,
                type_arguments,
                length_arguments,
                result_ty,
            } => self.render_task_spawn(
                output,
                TaskSpawnLowering {
                    callee,
                    args,
                    type_arguments,
                    length_arguments,
                    result_ty,
                    attach_to_scope: false,
                    span,
                },
            ),
            // M4.1：`String + String` 的 lowering 只有一份 —— 分配一块新内存、
            // 把两段字节各拷一次、把结果组装成 `{ ptr, i64 }`。语义与
            // stdlib 的 `String.concat`（`concat_text`）逐条对齐：
            // 长度为 0 时也 `malloc(1)`（保证空串数据指针非空）、分配失败退化为
            // 空串、两个输入保持可用（这里没有写它们）。
            Rvalue::StringConcat { left, right } => {
                let left = self.render_operand(output, left, span);
                let right = self.render_operand(output, right, span);
                Some(self.render_string_concat(output, left, right))
            }
            Rvalue::Binary {
                left,
                op: BinaryOp::Assign,
                right,
            } => {
                let Operand::Place(place) = left else {
                    panic!(
                        "prepared assignment expressions at {span:?} should only target mutable places"
                    );
                };
                let target_ty = self.prepared_place_type(place, span).unwrap_or_else(|| {
                    panic!(
                        "prepared assignment expressions at {span:?} should have a resolved target type"
                    )
                });
                let rendered = self.render_operand(output, right, span);
                assert!(
                    backend_value_compatible(
                        self.emitter.input.hir,
                        self.emitter.input.resolution,
                        &target_ty,
                        &rendered.ty,
                    ),
                    "prepared assignment expressions at {span:?} should preserve value compatibility with the target place"
                );
                let target_ptr = self.store_target_pointer(output, place, span);
                let _ = writeln!(
                    output,
                    "  store {} {}, ptr {}",
                    rendered.llvm_ty, rendered.repr, target_ptr
                );
                Some(rendered)
            }
            Rvalue::Binary { left, op, right } => {
                let left = self.render_operand(output, left, span);
                let right = self.render_operand(output, right, span);
                self.render_binary(output, *op, left, right, span)
            }
            Rvalue::Unary { op, operand } => match op {
                UnaryOp::Not => {
                    let operand = self.render_operand(output, operand, span);
                    let temp = self.fresh_temp();
                    let _ = writeln!(output, "  {temp} = xor i1 {}, true", operand.repr);
                    Some(LoweredValue {
                        ty: Ty::Builtin(BuiltinType::Bool),
                        llvm_ty: "i1".to_owned(),
                        repr: temp,
                    })
                }
                UnaryOp::Neg => {
                    let operand = self.render_operand(output, operand, span);
                    let temp = self.fresh_temp();
                    if is_float_ty(&operand.ty) {
                        let _ = writeln!(
                            output,
                            "  {temp} = fneg {} {}",
                            operand.llvm_ty, operand.repr
                        );
                    } else {
                        let _ = writeln!(
                            output,
                            "  {temp} = sub {} 0, {}",
                            operand.llvm_ty, operand.repr
                        );
                    }
                    Some(LoweredValue {
                        ty: operand.ty,
                        llvm_ty: operand.llvm_ty,
                        repr: temp,
                    })
                }
                UnaryOp::BitNot => {
                    let operand = self.render_operand(output, operand, span);
                    let temp = self.fresh_temp();
                    let _ = writeln!(
                        output,
                        "  {temp} = xor {} {}, {}",
                        operand.llvm_ty,
                        operand.repr,
                        llvm_integer_literal("-1")
                    );
                    Some(LoweredValue {
                        ty: operand.ty,
                        llvm_ty: operand.llvm_ty,
                        repr: temp,
                    })
                }
                UnaryOp::Await => self.render_await(output, operand, span),
                UnaryOp::Spawn => self.render_spawn(output, operand, span),
                UnaryOp::Deref => {
                    let pointer = self.render_operand(output, operand, span);
                    let Ty::Pointer { inner, .. } = pointer.ty else {
                        panic!("prepared raw pointer dereferences should have a pointer operand")
                    };
                    let pointee_llvm_ty = self
                        .emitter
                        .lower_llvm_type(&inner, span, "raw pointer dereference")
                        .expect("supported raw pointer pointee types should lower to LLVM types");
                    let temp = self.fresh_temp();
                    let _ = writeln!(
                        output,
                        "  {temp} = load {pointee_llvm_ty}, ptr {}",
                        pointer.repr
                    );
                    Some(LoweredValue {
                        ty: *inner,
                        llvm_ty: pointee_llvm_ty,
                        repr: temp,
                    })
                }
                UnaryOp::AddressOf => {
                    // `&place` must name the storage behind it: copying the current
                    // value into a fresh slot would freeze the pointer on a snapshot
                    // and silently lose later writes. Type checking only admits a
                    // bare binding and field/element projections over one, so every
                    // such operand is a place and projects through
                    // `render_place_pointer` at any depth. Constant-folded
                    // operands cannot change afterwards, which keeps the copy below
                    // sound as a fallback for them.
                    if let Operand::Place(place) = operand {
                        let (slot, pointee_ty) = self.render_place_pointer(output, place, span);
                        return Some(LoweredValue {
                            ty: Ty::Pointer {
                                is_const: false,
                                inner: Box::new(pointee_ty),
                            },
                            llvm_ty: "ptr".to_owned(),
                            repr: slot,
                        });
                    }
                    let value = self.render_operand(output, operand, span);
                    let slot = self.fresh_temp();
                    let _ = writeln!(output, "  {slot} = alloca {}", value.llvm_ty);
                    let _ = writeln!(
                        output,
                        "  store {} {}, ptr {slot}",
                        value.llvm_ty, value.repr
                    );
                    Some(LoweredValue {
                        ty: Ty::Pointer {
                            is_const: false,
                            inner: Box::new(value.ty),
                        },
                        llvm_ty: "ptr".to_owned(),
                        repr: slot,
                    })
                }
            },
            Rvalue::Cast { operand, ty } => {
                let source = self.render_operand(output, operand, span);
                let llvm_ty = self
                    .emitter
                    .lower_llvm_type(ty, span, "cast target")
                    .expect("supported cast targets should lower to LLVM types");
                if let Some(repr) = self.render_pointer_cast(output, &source, ty) {
                    return Some(LoweredValue {
                        ty: ty.clone(),
                        llvm_ty,
                        repr,
                    });
                }
                let Some(opcode) = integer_cast_opcode(&source.ty, ty) else {
                    panic!("supported integer casts should map to an LLVM conversion opcode");
                };
                let Some(opcode) = opcode else {
                    return Some(LoweredValue {
                        ty: ty.clone(),
                        llvm_ty,
                        repr: source.repr,
                    });
                };
                let temp = self.fresh_temp();
                let _ = writeln!(
                    output,
                    "  {temp} = {opcode} {} {} to {llvm_ty}",
                    source.llvm_ty, source.repr
                );
                Some(LoweredValue {
                    ty: ty.clone(),
                    llvm_ty,
                    repr: temp,
                })
            }
            Rvalue::Tuple(items) => self.render_tuple_rvalue(output, items, expected_ty, span),
            Rvalue::Array(items) => self.render_array_rvalue(output, items, expected_ty, span),
            Rvalue::RepeatArray { value, len } => {
                self.render_repeat_array_rvalue(output, value, len, expected_ty, span)
            }
            Rvalue::AggregateTupleStruct { path, items } => {
                self.render_tuple_struct_rvalue(output, path, items, expected_ty, span)
            }
            Rvalue::AggregateStruct { path, fields } => {
                self.render_struct_rvalue(output, path, fields, expected_ty, span)
            }
            Rvalue::Closure { closure } => Some(self.render_closure_value(output, *closure, span)),
            Rvalue::SizeOf { ty, is_align } => {
                // The ABI layout is the same one the backend stores values with, so
                // `sizeof` cannot drift from how a struct is actually laid out.
                let measured_ty = self.prepared.signature.specialize_ty(ty);
                let layout = self
                    .emitter
                    .loadable_abi_layout(
                        &measured_ty,
                        span,
                        if *is_align { "alignof" } else { "sizeof" },
                    )
                    .expect("supported `sizeof`/`alignof` operands should lower to an ABI layout");
                let value = if *is_align { layout.align } else { layout.size };
                Some(LoweredValue {
                    ty: Ty::Builtin(BuiltinType::Int),
                    llvm_ty: "i64".to_owned(),
                    repr: value.to_string(),
                })
            }
            Rvalue::OpaqueExpr(_) => {
                panic!("prepared functions should not contain unsupported rvalues")
            }
        }
    }

    fn render_tuple_rvalue(
        &mut self,
        output: &mut String,
        items: &[Operand],
        expected_ty: Option<&Ty>,
        span: Span,
    ) -> Option<LoweredValue> {
        let rendered_items = items
            .iter()
            .map(|item| self.render_operand(output, item, span))
            .collect::<Vec<_>>();
        let ty = match expected_ty {
            Some(Ty::Tuple(expected_items)) if expected_items.len() == rendered_items.len() => {
                Ty::Tuple(expected_items.clone())
            }
            _ => Ty::Tuple(rendered_items.iter().map(|item| item.ty.clone()).collect()),
        };
        let llvm_ty = self
            .emitter
            .lower_llvm_type(&ty, span, "tuple value")
            .expect("prepared tuple values should already have supported LLVM types");

        if rendered_items.is_empty() {
            return Some(LoweredValue {
                ty,
                llvm_ty,
                repr: "zeroinitializer".to_owned(),
            });
        }

        let mut aggregate = "undef".to_owned();
        for (index, item) in rendered_items.iter().enumerate() {
            let next = self.fresh_temp();
            let _ = writeln!(
                output,
                "  {next} = insertvalue {llvm_ty} {aggregate}, {} {}, {}",
                item.llvm_ty, item.repr, index
            );
            aggregate = next;
        }

        Some(LoweredValue {
            ty,
            llvm_ty,
            repr: aggregate,
        })
    }

    fn render_array_rvalue(
        &mut self,
        output: &mut String,
        items: &[Operand],
        expected_ty: Option<&Ty>,
        span: Span,
    ) -> Option<LoweredValue> {
        let rendered_items = items
            .iter()
            .map(|item| self.render_operand(output, item, span))
            .collect::<Vec<_>>();
        let ty = if let Some(Ty::Array { .. }) = expected_ty {
            expected_ty.cloned().expect("checked array expected type")
        } else {
            let mut element_ty = Ty::Unknown;
            for item in &rendered_items {
                if element_ty.is_unknown() && !item.ty.is_unknown() {
                    element_ty = item.ty.clone();
                    continue;
                }
                if item.ty.is_unknown() {
                    continue;
                }
                assert!(
                    element_ty.compatible_with(&item.ty),
                    "prepared array literal at {span:?} should contain one compatible element type"
                );
            }
            assert!(
                !element_ty.is_unknown(),
                "prepared array literal at {span:?} should have a resolved element type"
            );
            Ty::Array {
                element: Box::new(element_ty),
                len: TyArrayLen::Known(rendered_items.len()),
            }
        };
        let llvm_ty = self
            .emitter
            .lower_llvm_type(&ty, span, "array value")
            .expect("prepared array values should already have supported LLVM types");

        if rendered_items.is_empty() {
            return Some(LoweredValue {
                ty,
                llvm_ty,
                repr: "zeroinitializer".to_owned(),
            });
        }

        let mut aggregate = "undef".to_owned();
        for (index, item) in rendered_items.iter().enumerate() {
            let next = self.fresh_temp();
            let _ = writeln!(
                output,
                "  {next} = insertvalue {llvm_ty} {aggregate}, {} {}, {}",
                item.llvm_ty, item.repr, index
            );
            aggregate = next;
        }

        Some(LoweredValue {
            ty,
            llvm_ty,
            repr: aggregate,
        })
    }

    fn render_repeat_array_rvalue(
        &mut self,
        output: &mut String,
        value: &Operand,
        len: &hir::ArrayLen,
        expected_ty: Option<&Ty>,
        span: Span,
    ) -> Option<LoweredValue> {
        let repeat_len = match len {
            hir::ArrayLen::Known(len) => *len,
            hir::ArrayLen::Generic(_) => known_array_len(match expected_ty {
                Some(Ty::Array { len, .. }) => len,
                _ => return None,
            })
            .expect("prepared repeat-array values should have concrete expected lengths"),
        };
        let rendered = self.render_operand(output, value, span);
        let element_ty = match expected_ty {
            Some(Ty::Array { element, .. }) => element.as_ref().clone(),
            _ => rendered.ty.clone(),
        };
        assert!(
            backend_value_compatible(
                self.emitter.input.hir,
                self.emitter.input.resolution,
                &element_ty,
                &rendered.ty,
            ),
            "prepared repeat-array at {span:?} should preserve compatible element type"
        );

        let ty = Ty::Array {
            element: Box::new(element_ty),
            len: TyArrayLen::Known(repeat_len),
        };
        let llvm_ty = self
            .emitter
            .lower_llvm_type(&ty, span, "repeat-array value")
            .expect("prepared repeat-array values should already have supported LLVM types");

        if repeat_len == 0 {
            return Some(LoweredValue {
                ty,
                llvm_ty,
                repr: "zeroinitializer".to_owned(),
            });
        }

        let mut aggregate = "undef".to_owned();
        for index in 0..repeat_len {
            let next = self.fresh_temp();
            let _ = writeln!(
                output,
                "  {next} = insertvalue {llvm_ty} {aggregate}, {} {}, {}",
                rendered.llvm_ty, rendered.repr, index
            );
            aggregate = next;
        }

        Some(LoweredValue {
            ty,
            llvm_ty,
            repr: aggregate,
        })
    }

    fn render_struct_rvalue(
        &mut self,
        output: &mut String,
        path: &ql_ast::Path,
        fields: &[mir::AggregateField],
        expected_ty: Option<&Ty>,
        span: Span,
    ) -> Option<LoweredValue> {
        let struct_ty = expected_ty.cloned().or_else(|| {
            panic!("prepared struct aggregate at {span:?} should have an expected lowered type")
        })?;
        if matches!(
            &struct_ty,
            Ty::Item { item_id, .. } if matches!(&self.emitter.input.hir.item(*item_id).kind, ItemKind::Enum(_))
        ) {
            return self.render_enum_struct_rvalue(output, path, fields, struct_ty, span);
        }
        let field_layouts = self
            .emitter
            .struct_field_lowerings(&struct_ty, span, "struct value")
            .unwrap_or_else(|_| panic!("prepared struct aggregate at {span:?} should have a loadable declaration layout"));
        let llvm_ty = self
            .emitter
            .lower_llvm_type(&struct_ty, span, "struct value")
            .unwrap_or_else(|_| {
                panic!("prepared struct aggregate at {span:?} should have a lowered LLVM type")
            });

        let mut rendered_fields = HashMap::with_capacity(fields.len());
        for field in fields {
            let rendered = self.render_operand(output, &field.value, span);
            rendered_fields.insert(field.name.clone(), rendered);
        }

        if field_layouts.is_empty() {
            return Some(LoweredValue {
                ty: struct_ty,
                llvm_ty,
                repr: "zeroinitializer".to_owned(),
            });
        }

        let mut aggregate = "undef".to_owned();
        for (index, field) in field_layouts.iter().enumerate() {
            let rendered = rendered_fields.remove(&field.name).unwrap_or_else(|| {
                panic!("prepared struct aggregate at {span:?} should provide every declared field")
            });
            let next = self.fresh_temp();
            let _ = writeln!(
                output,
                "  {next} = insertvalue {llvm_ty} {aggregate}, {} {}, {}",
                rendered.llvm_ty, rendered.repr, index
            );
            aggregate = next;
        }

        Some(LoweredValue {
            ty: struct_ty,
            llvm_ty,
            repr: aggregate,
        })
    }

    fn render_tuple_struct_rvalue(
        &mut self,
        output: &mut String,
        path: &ql_ast::Path,
        items: &[Operand],
        expected_ty: Option<&Ty>,
        span: Span,
    ) -> Option<LoweredValue> {
        let enum_ty = expected_ty.cloned().or_else(|| {
            panic!("prepared enum aggregate at {span:?} should have an expected lowered type")
        })?;
        self.render_enum_tuple_rvalue(output, path, items, enum_ty, span)
    }

    fn render_enum_struct_rvalue(
        &mut self,
        output: &mut String,
        path: &ql_ast::Path,
        fields: &[mir::AggregateField],
        enum_ty: Ty,
        span: Span,
    ) -> Option<LoweredValue> {
        let enum_lowering = self
            .emitter
            .enum_lowering(&enum_ty, span, "enum value")
            .unwrap_or_else(|_| {
                panic!(
                    "prepared enum aggregate at {span:?} should have a lowered declaration layout"
                )
            });
        let (variant_index, variant) = self
            .emitter
            .enum_variant_lowering_for_path(&enum_lowering, path, &enum_ty, span, "enum value")
            .unwrap_or_else(|_| {
                panic!("prepared enum aggregate at {span:?} should reference a known variant")
            });
        assert!(
            variant.fields.iter().all(|field| field.name.is_some()),
            "prepared enum aggregate at {span:?} should only use struct-style variants"
        );

        let slot = self.fresh_temp();
        let _ = writeln!(output, "  {slot} = alloca {}", enum_lowering.llvm_ty);
        let _ = writeln!(
            output,
            "  store {} zeroinitializer, ptr {slot}",
            enum_lowering.llvm_ty
        );

        let tag_ptr = self.fresh_temp();
        let _ = writeln!(
            output,
            "  {tag_ptr} = getelementptr inbounds {}, ptr {slot}, i32 0, i32 0",
            enum_lowering.llvm_ty
        );
        let _ = writeln!(output, "  store i64 {variant_index}, ptr {tag_ptr}");

        let mut rendered_fields = HashMap::with_capacity(fields.len());
        for field in fields {
            let rendered = self.render_operand(output, &field.value, span);
            rendered_fields.insert(field.name.clone(), rendered);
        }

        if !variant.fields.is_empty() {
            let payload_storage_ptr = self.fresh_temp();
            let _ = writeln!(
                output,
                "  {payload_storage_ptr} = getelementptr inbounds {}, ptr {slot}, i32 0, i32 1",
                enum_lowering.llvm_ty
            );
            let payload_ptr = payload_storage_ptr;

            for (index, field) in variant.fields.iter().enumerate() {
                let rendered = rendered_fields
                    .remove(field.name.as_ref().expect("checked named enum field"))
                    .unwrap_or_else(|| {
                        panic!(
                            "prepared enum aggregate at {span:?} should provide every declared field"
                        )
                    });
                let field_ptr = self.fresh_temp();
                let _ = writeln!(
                    output,
                    "  {field_ptr} = getelementptr inbounds {}, ptr {payload_ptr}, i32 0, i32 {index}",
                    variant
                        .payload_llvm_ty
                        .as_ref()
                        .expect("checked enum payload type")
                );
                // `void` 不能作为 LLVM 存储类型：`Option[Void]` 的 `Some(Void)`
                // 字段在布局里是空结构 `{}`，这里按空结构写零值即可。
                if rendered.llvm_ty == "void" {
                    let _ = writeln!(output, "  store {{}} zeroinitializer, ptr {field_ptr}");
                } else {
                    let _ = writeln!(
                        output,
                        "  store {} {}, ptr {field_ptr}",
                        rendered.llvm_ty, rendered.repr
                    );
                }
            }
        }

        Some(self.render_loaded_pointer_value(output, slot, enum_ty, span))
    }

    fn render_enum_tuple_rvalue(
        &mut self,
        output: &mut String,
        path: &ql_ast::Path,
        items: &[Operand],
        enum_ty: Ty,
        span: Span,
    ) -> Option<LoweredValue> {
        let enum_lowering = self
            .emitter
            .enum_lowering(&enum_ty, span, "enum value")
            .unwrap_or_else(|_| {
                panic!(
                    "prepared enum aggregate at {span:?} should have a lowered declaration layout"
                )
            });
        let (variant_index, variant) = self
            .emitter
            .enum_variant_lowering_for_path(&enum_lowering, path, &enum_ty, span, "enum value")
            .unwrap_or_else(|_| {
                panic!("prepared enum aggregate at {span:?} should reference a known variant")
            });
        assert!(
            variant.fields.iter().all(|field| field.name.is_none()),
            "prepared enum aggregate at {span:?} should only use unit/tuple-style variants"
        );
        assert_eq!(
            items.len(),
            variant.fields.len(),
            "prepared enum aggregate at {span:?} should provide every declared tuple field"
        );

        let slot = self.fresh_temp();
        let _ = writeln!(output, "  {slot} = alloca {}", enum_lowering.llvm_ty);
        let _ = writeln!(
            output,
            "  store {} zeroinitializer, ptr {slot}",
            enum_lowering.llvm_ty
        );

        let tag_ptr = self.fresh_temp();
        let _ = writeln!(
            output,
            "  {tag_ptr} = getelementptr inbounds {}, ptr {slot}, i32 0, i32 0",
            enum_lowering.llvm_ty
        );
        let _ = writeln!(output, "  store i64 {variant_index}, ptr {tag_ptr}");

        if !items.is_empty() {
            let payload_storage_ptr = self.fresh_temp();
            let _ = writeln!(
                output,
                "  {payload_storage_ptr} = getelementptr inbounds {}, ptr {slot}, i32 0, i32 1",
                enum_lowering.llvm_ty
            );
            let payload_ptr = payload_storage_ptr;

            for (index, item) in items.iter().enumerate() {
                let rendered = self.render_operand(output, item, span);
                let field_ptr = self.fresh_temp();
                let _ = writeln!(
                    output,
                    "  {field_ptr} = getelementptr inbounds {}, ptr {payload_ptr}, i32 0, i32 {index}",
                    variant
                        .payload_llvm_ty
                        .as_ref()
                        .expect("checked enum payload type")
                );
                // `void` 不能作为 LLVM 存储类型：`Option[Void]` 的 `Some(Void)`
                // 字段在布局里是空结构 `{}`，这里按空结构写零值即可。
                if rendered.llvm_ty == "void" {
                    let _ = writeln!(output, "  store {{}} zeroinitializer, ptr {field_ptr}");
                } else {
                    let _ = writeln!(
                        output,
                        "  store {} {}, ptr {field_ptr}",
                        rendered.llvm_ty, rendered.repr
                    );
                }
            }
        }

        Some(self.render_loaded_pointer_value(output, slot, enum_ty, span))
    }

    fn task_handle_info_for_local(
        &self,
        local_id: mir::LocalId,
        span: Span,
    ) -> AsyncTaskHandleInfo {
        if let Some(handle) = self.prepared.async_task_handles.get(&local_id) {
            return handle.clone();
        }

        match self.prepared.local_types.get(&local_id) {
            Some(Ty::TaskHandle(result_ty)) => AsyncTaskHandleInfo {
                result_ty: (**result_ty).clone(),
                result_layout: self.emitter.build_async_task_result_layout(result_ty, span).unwrap_or_else(
                    |_| panic!("prepared task-handle local at {span:?} should have a loadable async result layout"),
                ),
            },
            _ => panic!("prepared local at {span:?} should be an async task handle"),
        }
    }

    fn task_handle_info_for_place(&self, place: &Place, span: Span) -> AsyncTaskHandleInfo {
        if place.projections.is_empty() {
            return self.task_handle_info_for_local(place.base, span);
        }

        let mut diagnostics = Vec::new();
        let place_ty = self
            .emitter
            .infer_place_type(
                self.body,
                place,
                &self.prepared.local_types,
                &self.prepared.async_task_handles,
                &mut diagnostics,
                span,
            )
            .unwrap_or_else(|| {
                panic!("prepared task-handle place at {span:?} should have a resolved type")
            });

        match place_ty {
            Ty::TaskHandle(result_ty) => AsyncTaskHandleInfo {
                result_ty: (*result_ty).clone(),
                result_layout: self
                    .emitter
                    .build_async_task_result_layout(&result_ty, span)
                    .unwrap_or_else(|_| {
                        panic!(
                            "prepared projected task-handle place at {span:?} should have a loadable async result layout"
                        )
                    }),
            },
            other => panic!(
                "prepared projected task-handle place at {span:?} should resolve to a task handle, found `{other}`"
            ),
        }
    }

    fn task_handle_info_for_ty(&self, ty: &Ty, span: Span) -> AsyncTaskHandleInfo {
        match ty {
            Ty::TaskHandle(result_ty) => AsyncTaskHandleInfo {
                result_ty: result_ty.as_ref().clone(),
                result_layout: self
                    .emitter
                    .build_async_task_result_layout(result_ty, span)
                    .unwrap_or_else(|_| {
                        panic!(
                            "prepared task-handle value at {span:?} should have a loadable async result layout"
                        )
                    }),
            },
            other => panic!(
                "prepared task-handle value at {span:?} should resolve to a task handle, found `{other}`"
            ),
        }
    }

    fn render_await_handle(
        &mut self,
        output: &mut String,
        handle: LoweredValue,
        handle_info: AsyncTaskHandleInfo,
        _span: Span,
    ) -> Option<LoweredValue> {
        let await_hook = self
            .emitter
            .runtime_hook_signature(RuntimeHook::TaskAwait)
            .expect("prepared await lowering should require the task-await runtime hook");
        let release_hook = self
            .emitter
            .runtime_hook_signature(RuntimeHook::TaskResultRelease)
            .expect("prepared await lowering should require the task-result-release runtime hook");
        let result_ptr = self.fresh_temp();
        let _ = writeln!(
            output,
            "  {result_ptr} = call {} @{}({} {})",
            await_hook.return_type.llvm_ir(),
            await_hook.hook.symbol_name(),
            handle.llvm_ty,
            handle.repr
        );

        match &handle_info.result_layout {
            AsyncTaskResultLayout::Void => {
                let _ = writeln!(
                    output,
                    "  call {} @{}(ptr {result_ptr})",
                    release_hook.return_type.llvm_ir(),
                    release_hook.hook.symbol_name()
                );
                Some(LoweredValue {
                    ty: void_ty(),
                    llvm_ty: "void".to_owned(),
                    repr: "void".to_owned(),
                })
            }
            AsyncTaskResultLayout::Loadable { llvm_ty, .. } => {
                // INVARIANT (RuntimeHook::TaskAwait contract): result_ptr points to a
                // contiguous, naturally aligned payload of the async return type.  The
                // backend may immediately load the value before calling
                // qlrt_task_result_release.  Any runtime implementation of qlrt_task_await
                // must uphold this layout guarantee.  See RuntimeHook::TaskAwait in
                // ql-runtime/src/lib.rs for the authoritative contract documentation.
                let loaded = self.fresh_temp();
                let _ = writeln!(output, "  {loaded} = load {llvm_ty}, ptr {result_ptr}");
                let _ = writeln!(
                    output,
                    "  call {} @{}(ptr {result_ptr})",
                    release_hook.return_type.llvm_ir(),
                    release_hook.hook.symbol_name()
                );
                Some(LoweredValue {
                    ty: handle_info.result_ty.clone(),
                    llvm_ty: llvm_ty.clone(),
                    repr: loaded,
                })
            }
        }
    }

    fn render_spawn_handle(
        &mut self,
        output: &mut String,
        task: LoweredValue,
        result_ty: Ty,
    ) -> Option<LoweredValue> {
        let spawn_hook = self
            .emitter
            .runtime_hook_signature(RuntimeHook::ExecutorSpawn)
            .expect("prepared spawn lowering should require the executor-spawn runtime hook");
        let submitted = self.fresh_temp();
        let _ = writeln!(
            output,
            "  {submitted} = call {} @{}(ptr null, {} {})",
            spawn_hook.return_type.llvm_ir(),
            spawn_hook.hook.symbol_name(),
            task.llvm_ty,
            task.repr
        );
        Some(LoweredValue {
            ty: Ty::TaskHandle(Box::new(result_ty)),
            llvm_ty: "ptr".to_owned(),
            repr: submitted,
        })
    }

    fn render_await(
        &mut self,
        output: &mut String,
        operand: &Operand,
        span: Span,
    ) -> Option<LoweredValue> {
        let Operand::Place(place) = operand else {
            panic!("prepared await operands should lower through task-handle places");
        };
        let handle_info = self.task_handle_info_for_place(place, span);
        let handle = self.render_operand(output, operand, span);
        self.render_await_handle(output, handle, handle_info, span)
    }

    fn render_spawn(
        &mut self,
        output: &mut String,
        operand: &Operand,
        span: Span,
    ) -> Option<LoweredValue> {
        let Operand::Place(place) = operand else {
            panic!("prepared spawn operands should lower through task-handle places");
        };
        let handle_info = self.task_handle_info_for_place(place, span);
        let task = self.render_operand(output, operand, span);
        self.render_spawn_handle(output, task, handle_info.result_ty)
    }

    /// Emits the runtime checks for integer division and remainder.
    ///
    /// Qlang is default-safe: a zero divisor and the `INT_MIN / -1` overflow
    /// abort the process through `llvm.trap` instead of raising a hardware
    /// `SIGFPE` (and instead of producing the undefined `idiv` overflow
    /// result).
    fn render_division_by_zero_check(
        &mut self,
        output: &mut String,
        left: &LoweredValue,
        right: &LoweredValue,
    ) {
        let zero = self.fresh_temp();
        let _ = writeln!(
            output,
            "  {zero} = icmp eq {} {}, 0",
            right.llvm_ty, right.repr
        );
        let zero_trap = self.fresh_label("arith_trap");
        let not_zero = self.fresh_label("arith_cont");
        let _ = writeln!(
            output,
            "  br i1 {zero}, label %{zero_trap}, label %{not_zero}"
        );
        self.render_arithmetic_trap_block(output, &zero_trap);
        let _ = writeln!(output, "{not_zero}:");

        let overflow_min = if integer_ty_is_signed(&left.ty) {
            integer_llvm_bit_width(&left.ty).and_then(signed_integer_min_literal)
        } else {
            None
        };
        let Some(overflow_min) = overflow_min else {
            return;
        };
        let minus_one = self.fresh_temp();
        let _ = writeln!(
            output,
            "  {minus_one} = icmp eq {} {}, -1",
            right.llvm_ty, right.repr
        );
        let is_min = self.fresh_temp();
        let _ = writeln!(
            output,
            "  {is_min} = icmp eq {} {}, {overflow_min}",
            left.llvm_ty, left.repr
        );
        let overflow = self.fresh_temp();
        let _ = writeln!(output, "  {overflow} = and i1 {minus_one}, {is_min}");
        let overflow_trap = self.fresh_label("arith_trap");
        let cont = self.fresh_label("arith_cont");
        let _ = writeln!(
            output,
            "  br i1 {overflow}, label %{overflow_trap}, label %{cont}"
        );
        self.render_arithmetic_trap_block(output, &overflow_trap);
        let _ = writeln!(output, "{cont}:");
    }

    /// Emits the runtime check for a shift amount outside `0..bit_width`.
    fn render_shift_amount_check(
        &mut self,
        output: &mut String,
        left: &LoweredValue,
        right: &LoweredValue,
    ) {
        if !is_integer_ty(&left.ty) {
            return;
        }
        let Some(width) = integer_llvm_bit_width(&left.ty) else {
            return;
        };
        let negative = self.fresh_temp();
        let _ = writeln!(
            output,
            "  {negative} = icmp slt {} {}, 0",
            right.llvm_ty, right.repr
        );
        let too_large = self.fresh_temp();
        let _ = writeln!(
            output,
            "  {too_large} = icmp uge {} {}, {width}",
            right.llvm_ty, right.repr
        );
        let out_of_range = self.fresh_temp();
        let _ = writeln!(output, "  {out_of_range} = or i1 {negative}, {too_large}");
        let trap = self.fresh_label("arith_trap");
        let cont = self.fresh_label("arith_cont");
        let _ = writeln!(
            output,
            "  br i1 {out_of_range}, label %{trap}, label %{cont}"
        );
        self.render_arithmetic_trap_block(output, &trap);
        let _ = writeln!(output, "{cont}:");
    }

    fn render_arithmetic_trap_block(&self, output: &mut String, trap: &str) {
        let _ = write!(output, "{trap}:\n  call void @llvm.trap()\n  unreachable\n");
    }

    /// Emits the runtime bounds guard shared by array and `String` indexing.
    ///
    /// `length` is the bound as an LLVM `i64` operand: a literal for a
    /// fixed-length array, or a temporary holding the runtime length for a
    /// `String`. Returns `true` when a check was emitted, which means the
    /// following `getelementptr` must not be marked `inbounds` (an
    /// out-of-bounds index would then be undefined behaviour instead of a trap).
    fn render_bounds_guard(
        &mut self,
        output: &mut String,
        rendered_index: &LoweredValue,
        length: &str,
    ) -> bool {
        if !is_integer_ty(&rendered_index.ty) {
            return false;
        }
        let in_bounds = self.fresh_temp();
        let _ = writeln!(
            output,
            "  {in_bounds} = icmp ult {} {}, {length}",
            rendered_index.llvm_ty, rendered_index.repr
        );
        let trap = self.fresh_label("bounds_trap");
        let cont = self.fresh_label("bounds_cont");
        let _ = writeln!(output, "  br i1 {in_bounds}, label %{cont}, label %{trap}");
        self.render_arithmetic_trap_block(output, &trap);
        let _ = writeln!(output, "{cont}:");
        true
    }

    /// Emits the runtime bounds check for a fixed-length array index.
    ///
    /// Returns `true` when a check was emitted, which means the following
    /// `getelementptr` must not be marked `inbounds` (an out-of-bounds index
    /// would then be undefined behaviour instead of a trap).
    fn render_array_index_bounds_check(
        &mut self,
        output: &mut String,
        aggregate_ty: &Ty,
        constant_index: bool,
        rendered_index: &LoweredValue,
    ) -> bool {
        let Ty::Array { len, .. } = aggregate_ty else {
            return false;
        };
        let Some(length) = len.as_known() else {
            // A length that is only known through a generic parameter cannot be
            // checked here; the caller keeps the unchecked projection.
            return false;
        };
        if constant_index {
            // Constant indices are checked while type checking; their IR keeps the
            // plain `inbounds` projection it had before.
            return false;
        }
        if !is_integer_ty(&rendered_index.ty) {
            return false;
        }
        self.render_bounds_guard(output, rendered_index, &length.to_string())
    }

    fn render_binary(
        &mut self,
        output: &mut String,
        op: BinaryOp,
        mut left: LoweredValue,
        mut right: LoweredValue,
        span: Span,
    ) -> Option<LoweredValue> {
        left.ty = transparent_backend_value_ty(
            self.emitter.input.hir,
            self.emitter.input.resolution,
            &left.ty,
        );
        right.ty = transparent_backend_value_ty(
            self.emitter.input.hir,
            self.emitter.input.resolution,
            &right.ty,
        );
        match op {
            BinaryOp::OrOr | BinaryOp::AndAnd => {
                panic!("short-circuit boolean operators should lower structurally in MIR")
            }
            BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Rem => {
                if let Ty::Pointer { inner, .. } = left.ty.clone() {
                    if op == BinaryOp::Sub && matches!(right.ty, Ty::Pointer { .. }) {
                        return self.render_pointer_difference(output, left, right, &inner, span);
                    }
                    return self.render_pointer_offset(output, op, left, right, &inner, span);
                }
                let temp = self.fresh_temp();
                let opcode = arithmetic_opcode(op, &left.ty);
                if matches!(op, BinaryOp::Div | BinaryOp::Rem) && is_integer_ty(&left.ty) {
                    self.render_division_by_zero_check(output, &left, &right);
                }
                let _ = writeln!(
                    output,
                    "  {temp} = {opcode} {} {}, {}",
                    left.llvm_ty, left.repr, right.repr
                );
                Some(LoweredValue {
                    ty: left.ty,
                    llvm_ty: left.llvm_ty,
                    repr: temp,
                })
            }
            BinaryOp::BitAnd
            | BinaryOp::BitOr
            | BinaryOp::BitXor
            | BinaryOp::Shl
            | BinaryOp::Shr => {
                let temp = self.fresh_temp();
                let opcode = bitwise_opcode(op, &left.ty);
                if matches!(op, BinaryOp::Shl | BinaryOp::Shr) {
                    self.render_shift_amount_check(output, &left, &right);
                }
                let _ = writeln!(
                    output,
                    "  {temp} = {opcode} {} {}, {}",
                    left.llvm_ty, left.repr, right.repr
                );
                Some(LoweredValue {
                    ty: left.ty,
                    llvm_ty: left.llvm_ty,
                    repr: temp,
                })
            }
            BinaryOp::EqEq
            | BinaryOp::BangEq
            | BinaryOp::Gt
            | BinaryOp::GtEq
            | BinaryOp::Lt
            | BinaryOp::LtEq => {
                if matches!(left.ty, Ty::Builtin(BuiltinType::String)) {
                    return self.render_string_binary_comparison(output, op, left, right);
                }
                if matches!(op, BinaryOp::EqEq | BinaryOp::BangEq)
                    && !is_scalar_equality_ty(&left.ty)
                {
                    return self.render_structural_equality(output, op, left, right, span);
                }

                let temp = self.fresh_temp();
                let opcode = compare_opcode(op, &left.ty);
                let _ = writeln!(
                    output,
                    "  {temp} = {opcode} {} {}, {}",
                    left.llvm_ty, left.repr, right.repr
                );
                Some(LoweredValue {
                    ty: Ty::Builtin(BuiltinType::Bool),
                    llvm_ty: "i1".to_owned(),
                    repr: temp,
                })
            }
            BinaryOp::Assign => {
                panic!("prepared functions should not contain assignment expressions")
            }
        }
    }

    /// `==`/`!=` on a struct, enum, tuple or fixed array: the two values are
    /// equal when every component is equal. `!=` is the negation of the same
    /// comparison instead of a second walk over the components.
    fn render_structural_equality(
        &mut self,
        output: &mut String,
        op: BinaryOp,
        left: LoweredValue,
        right: LoweredValue,
        span: Span,
    ) -> Option<LoweredValue> {
        let equal = self.render_structurally_equal(output, &left, &right, span)?;
        let repr = match op {
            BinaryOp::EqEq => equal,
            BinaryOp::BangEq => {
                let temp = self.fresh_temp();
                let _ = writeln!(output, "  {temp} = xor i1 {equal}, true");
                temp
            }
            _ => unreachable!("structural equality should only render `==` and `!=`"),
        };
        Some(LoweredValue {
            ty: Ty::Builtin(BuiltinType::Bool),
            llvm_ty: "i1".to_owned(),
            repr,
        })
    }

    /// The `i1` operand holding whether both aggregates are structurally equal,
    /// or the `true` constant when the type has no components to compare.
    fn render_structurally_equal(
        &mut self,
        output: &mut String,
        left: &LoweredValue,
        right: &LoweredValue,
        span: Span,
    ) -> Option<String> {
        if matches!(left.ty, Ty::Builtin(BuiltinType::String)) {
            return Some(
                self.render_string_binary_comparison(
                    output,
                    BinaryOp::EqEq,
                    left.clone(),
                    right.clone(),
                )?
                .repr,
            );
        }

        match (&left.ty, &right.ty) {
            (Ty::Array { element, len }, Ty::Array { .. }) => {
                let len = known_array_len(len)
                    .expect("supported fixed-array values should have a concrete length");
                let element_llvm_ty = self
                    .emitter
                    .lower_llvm_type(element, span, "structural equality array element")
                    .expect("supported fixed-array elements should lower to LLVM types");
                let mut accumulated: Option<String> = None;
                for index in 0..len {
                    let left_item = self.extract_aggregate_value(
                        output,
                        left,
                        index,
                        element.as_ref().clone(),
                        element_llvm_ty.clone(),
                    );
                    let right_item = self.extract_aggregate_value(
                        output,
                        right,
                        index,
                        element.as_ref().clone(),
                        element_llvm_ty.clone(),
                    );
                    let equal =
                        self.render_structurally_equal(output, &left_item, &right_item, span)?;
                    accumulated =
                        Some(self.accumulate_equality(output, accumulated, &equal, "and"));
                }
                Some(accumulated.unwrap_or_else(|| "true".to_owned()))
            }
            (Ty::Tuple(items), Ty::Tuple(_)) => {
                let mut accumulated: Option<String> = None;
                for (index, item) in items.iter().enumerate() {
                    let item_llvm_ty = self
                        .emitter
                        .lower_llvm_type(item, span, "structural equality tuple item")
                        .expect("supported tuple items should lower to LLVM types");
                    let left_item = self.extract_aggregate_value(
                        output,
                        left,
                        index,
                        item.clone(),
                        item_llvm_ty.clone(),
                    );
                    let right_item = self.extract_aggregate_value(
                        output,
                        right,
                        index,
                        item.clone(),
                        item_llvm_ty,
                    );
                    let equal =
                        self.render_structurally_equal(output, &left_item, &right_item, span)?;
                    accumulated =
                        Some(self.accumulate_equality(output, accumulated, &equal, "and"));
                }
                Some(accumulated.unwrap_or_else(|| "true".to_owned()))
            }
            _ => {
                if let Ok(fields) =
                    self.emitter
                        .struct_field_lowerings(&left.ty, span, "structural equality")
                {
                    let mut accumulated: Option<String> = None;
                    for (index, field) in fields.iter().enumerate() {
                        let left_field = self.extract_aggregate_value(
                            output,
                            left,
                            index,
                            field.ty.clone(),
                            field.llvm_ty.clone(),
                        );
                        let right_field = self.extract_aggregate_value(
                            output,
                            right,
                            index,
                            field.ty.clone(),
                            field.llvm_ty.clone(),
                        );
                        let equal = self.render_structurally_equal(
                            output,
                            &left_field,
                            &right_field,
                            span,
                        )?;
                        accumulated =
                            Some(self.accumulate_equality(output, accumulated, &equal, "and"));
                    }
                    return Some(accumulated.unwrap_or_else(|| "true".to_owned()));
                }

                if let Ok(enum_lowering) =
                    self.emitter
                        .enum_lowering(&left.ty, span, "structural equality")
                {
                    return self.render_enum_structurally_equal(
                        output,
                        left,
                        right,
                        &enum_lowering,
                        span,
                    );
                }

                if is_pointer_ty(&left.ty) || is_comparable_ty(&left.ty) {
                    let temp = self.fresh_temp();
                    let _ = writeln!(
                        output,
                        "  {temp} = {} {} {}, {}",
                        compare_opcode(BinaryOp::EqEq, &left.ty),
                        left.llvm_ty,
                        left.repr,
                        right.repr
                    );
                    return Some(temp);
                }

                None
            }
        }
    }

    /// Two enum values are equal when their tags match and the payload of that
    /// variant compares equal field by field. Only the active variant's payload
    /// is compared: the other variants overlay the same storage, so reading them
    /// would compare unrelated bytes.
    fn render_enum_structurally_equal(
        &mut self,
        output: &mut String,
        left: &LoweredValue,
        right: &LoweredValue,
        enum_lowering: &EnumLowering,
        span: Span,
    ) -> Option<String> {
        let left_tag = self.extract_aggregate_value(
            output,
            left,
            0,
            Ty::Builtin(BuiltinType::Int),
            "i64".to_owned(),
        );
        let right_tag = self.extract_aggregate_value(
            output,
            right,
            0,
            Ty::Builtin(BuiltinType::Int),
            "i64".to_owned(),
        );
        let tags_equal = self.fresh_temp();
        let _ = writeln!(
            output,
            "  {tags_equal} = icmp eq i64 {}, {}",
            left_tag.repr, right_tag.repr
        );

        let left_slot = self.materialize_loadable_value_slot(output, left);
        let right_slot = self.materialize_loadable_value_slot(output, right);

        let mut variant_matches: Option<String> = None;
        for (index, variant) in enum_lowering.variants.iter().enumerate() {
            let active = self.fresh_temp();
            let _ = writeln!(
                output,
                "  {active} = icmp eq i64 {}, {index}",
                left_tag.repr
            );

            if variant.fields.is_empty() {
                variant_matches =
                    Some(self.accumulate_equality(output, variant_matches, &active, "or"));
                continue;
            }

            let variant_payload_llvm_ty = variant
                .payload_llvm_ty
                .as_ref()
                .expect("enum variants with fields should have a payload type")
                .clone();
            let left_payload_ptr =
                self.enum_variant_payload_ptr(output, &left_slot, enum_lowering, variant);
            let right_payload_ptr =
                self.enum_variant_payload_ptr(output, &right_slot, enum_lowering, variant);

            let mut payload_equal: Option<String> = None;
            for (field_index, field) in variant.fields.iter().enumerate() {
                let left_field_ptr = self.fresh_temp();
                let _ = writeln!(
                    output,
                    "  {left_field_ptr} = getelementptr inbounds {variant_payload_llvm_ty}, ptr {left_payload_ptr}, i32 0, i32 {field_index}"
                );
                let right_field_ptr = self.fresh_temp();
                let _ = writeln!(
                    output,
                    "  {right_field_ptr} = getelementptr inbounds {variant_payload_llvm_ty}, ptr {right_payload_ptr}, i32 0, i32 {field_index}"
                );
                let left_field = self.render_loaded_pointer_value(
                    output,
                    left_field_ptr,
                    field.ty.clone(),
                    span,
                );
                let right_field = self.render_loaded_pointer_value(
                    output,
                    right_field_ptr,
                    field.ty.clone(),
                    span,
                );
                let equal =
                    self.render_structurally_equal(output, &left_field, &right_field, span)?;
                payload_equal =
                    Some(self.accumulate_equality(output, payload_equal, &equal, "and"));
            }

            let payload_equal = payload_equal.unwrap_or_else(|| "true".to_owned());
            let variant_equal = self.fresh_temp();
            let _ = writeln!(
                output,
                "  {variant_equal} = and i1 {active}, {payload_equal}"
            );
            variant_matches =
                Some(self.accumulate_equality(output, variant_matches, &variant_equal, "or"));
        }

        match variant_matches {
            Some(variant_matches) => {
                let result = self.fresh_temp();
                let _ = writeln!(
                    output,
                    "  {result} = and i1 {tags_equal}, {variant_matches}"
                );
                Some(result)
            }
            None => Some(tags_equal),
        }
    }

    /// Fold `next` into `accumulated` with `opcode`, starting the fold from the
    /// identity of `and` (`true`) or `or` (`false`).
    fn accumulate_equality(
        &mut self,
        output: &mut String,
        accumulated: Option<String>,
        next: &str,
        opcode: &str,
    ) -> String {
        match accumulated {
            Some(previous) => {
                let temp = self.fresh_temp();
                let _ = writeln!(output, "  {temp} = {opcode} i1 {previous}, {next}");
                temp
            }
            None => next.to_owned(),
        }
    }

    /// Raw pointer arithmetic on `getelementptr`: the integer offset counts pointee-sized elements,
    /// so `p + 1` steps exactly one `T` away from `p`.
    fn render_pointer_offset(
        &mut self,
        output: &mut String,
        op: BinaryOp,
        left: LoweredValue,
        right: LoweredValue,
        pointee: &Ty,
        span: Span,
    ) -> Option<LoweredValue> {
        let pointee_llvm_ty = self
            .emitter
            .lower_llvm_type(pointee, span, "raw pointer arithmetic pointee")
            .expect("supported raw pointer pointee types should lower to LLVM types");
        let offset = match op {
            BinaryOp::Add => right,
            BinaryOp::Sub => {
                let temp = self.fresh_temp();
                let _ = writeln!(output, "  {temp} = sub {} 0, {}", right.llvm_ty, right.repr);
                LoweredValue {
                    ty: right.ty,
                    llvm_ty: right.llvm_ty,
                    repr: temp,
                }
            }
            _ => panic!("supported raw pointer arithmetic should only add or subtract an offset"),
        };
        let temp = self.fresh_temp();
        let _ = writeln!(
            output,
            "  {temp} = getelementptr inbounds {pointee_llvm_ty}, ptr {}, {} {}",
            left.repr, offset.llvm_ty, offset.repr
        );
        Some(LoweredValue {
            ty: left.ty,
            llvm_ty: "ptr".to_owned(),
            repr: temp,
        })
    }

    /// Subtracting two raw pointers yields the element count between them: the byte difference is
    /// scaled down by `sizeof(T)`, which `getelementptr T, ptr null, i32 1` exposes as a value.
    fn render_pointer_difference(
        &mut self,
        output: &mut String,
        left: LoweredValue,
        right: LoweredValue,
        pointee: &Ty,
        span: Span,
    ) -> Option<LoweredValue> {
        let pointee_llvm_ty = self
            .emitter
            .lower_llvm_type(pointee, span, "raw pointer arithmetic pointee")
            .expect("supported raw pointer pointee types should lower to LLVM types");
        let left_bytes = self.fresh_temp();
        let right_bytes = self.fresh_temp();
        let byte_delta = self.fresh_temp();
        let element_bytes_ptr = self.fresh_temp();
        let element_bytes = self.fresh_temp();
        let _ = writeln!(output, "  {left_bytes} = ptrtoint ptr {} to i64", left.repr);
        let _ = writeln!(
            output,
            "  {right_bytes} = ptrtoint ptr {} to i64",
            right.repr
        );
        let _ = writeln!(
            output,
            "  {byte_delta} = sub i64 {left_bytes}, {right_bytes}"
        );
        let _ = writeln!(
            output,
            "  {element_bytes_ptr} = getelementptr inbounds {pointee_llvm_ty}, ptr null, i32 1"
        );
        let _ = writeln!(
            output,
            "  {element_bytes} = ptrtoint ptr {element_bytes_ptr} to i64"
        );
        let temp = self.fresh_temp();
        let _ = writeln!(output, "  {temp} = sdiv i64 {byte_delta}, {element_bytes}");
        Some(LoweredValue {
            ty: Ty::Builtin(BuiltinType::Int),
            llvm_ty: "i64".to_owned(),
            repr: temp,
        })
    }

    /// Pointer casts keep the address: retyping to another pointee is a no-op
    /// in LLVM, and exposing the address as an integer is `ptrtoint`. Type
    /// checking admits exactly these two directions, so anything else here is a
    /// bug in preparation rather than an unsupported program.
    fn render_pointer_cast(
        &mut self,
        output: &mut String,
        source: &LoweredValue,
        target: &Ty,
    ) -> Option<String> {
        match (&source.ty, target) {
            (Ty::Pointer { .. }, Ty::Pointer { .. }) => Some(source.repr.clone()),
            (Ty::Pointer { .. }, target) => {
                let width = integer_llvm_bit_width(target)
                    .expect("pointer casts should target an integer width");
                let temp = self.fresh_temp();
                let _ = writeln!(
                    output,
                    "  {temp} = ptrtoint {} {} to i{width}",
                    source.llvm_ty, source.repr
                );
                Some(temp)
            }
            _ => None,
        }
    }

    /// `String + String` 的唯一 lowering。
    ///
    /// 语义逐条对齐 stdlib 的 `concat_text`（`stdlib/packages/string/src/lib.ql`）：
    ///
    /// * `total = left_len + right_len`（i64 相加，溢出按 i64 回绕，与 stdlib 的
    ///   `Int` 加法一致；回绕成负数的块按分配失败处理）；
    /// * `total > 0` 时 `malloc(total)`，`total == 0` 时 `malloc(1)`（清零不写，
    ///   只是让空串的数据指针非空），其余（负长度）与 `malloc` 返回 null 都退化为
    ///   `no_string()`：`{ null, 0 }`；
    /// * 只有长度为正的段才 `memcpy`，所以空串不会触碰内存；
    /// * 拷贝完把 `{ block, total }` 组装成结果 `String`。两个输入只读、保持可用。
    fn render_string_concat(
        &mut self,
        output: &mut String,
        left: LoweredValue,
        right: LoweredValue,
    ) -> LoweredValue {
        debug_assert!(matches!(left.ty, Ty::Builtin(BuiltinType::String)));
        debug_assert!(matches!(right.ty, Ty::Builtin(BuiltinType::String)));

        let word_ty = self.emitter.input.platform.abi_word_ty();
        let llvm_string_ty = llvm_string_aggregate_ty().to_owned();

        let left_ptr = self.fresh_temp();
        let left_len = self.fresh_temp();
        let right_ptr = self.fresh_temp();
        let right_len = self.fresh_temp();
        let _ = writeln!(
            output,
            "  {left_ptr} = extractvalue {} {}, 0",
            left.llvm_ty, left.repr
        );
        let _ = writeln!(
            output,
            "  {left_len} = extractvalue {} {}, 1",
            left.llvm_ty, left.repr
        );
        let _ = writeln!(
            output,
            "  {right_ptr} = extractvalue {} {}, 0",
            right.llvm_ty, right.repr
        );
        let _ = writeln!(
            output,
            "  {right_len} = extractvalue {} {}, 1",
            right.llvm_ty, right.repr
        );

        // reserve(total)：正数走 malloc(total)，零走 malloc(1)，负数报失败。
        let total = self.fresh_temp();
        let positive = self.fresh_temp();
        let empty = self.fresh_temp();
        let block_bytes = self.fresh_temp();
        let block_one = self.fresh_temp();
        let block = self.fresh_temp();
        let alloc_label = self.fresh_label("string_concat_alloc");
        let alloc_empty_label = self.fresh_label("string_concat_alloc_empty");
        let alloc_one_label = self.fresh_label("string_concat_alloc_one");
        let alloc_failed_label = self.fresh_label("string_concat_alloc_failed");
        let alloc_done_label = self.fresh_label("string_concat_alloc_done");

        let _ = writeln!(output, "  {total} = add {word_ty} {left_len}, {right_len}");
        let _ = writeln!(output, "  {positive} = icmp sgt {word_ty} {total}, 0");
        let _ = writeln!(
            output,
            "  br i1 {positive}, label %{alloc_label}, label %{alloc_empty_label}"
        );
        let _ = writeln!(output, "{alloc_label}:");
        let _ = writeln!(
            output,
            "  {block_bytes} = call ptr @malloc({word_ty} {total})"
        );
        let _ = writeln!(output, "  br label %{alloc_done_label}");
        let _ = writeln!(output, "{alloc_empty_label}:");
        let _ = writeln!(output, "  {empty} = icmp eq {word_ty} {total}, 0");
        let _ = writeln!(
            output,
            "  br i1 {empty}, label %{alloc_one_label}, label %{alloc_failed_label}"
        );
        let _ = writeln!(output, "{alloc_one_label}:");
        let _ = writeln!(output, "  {block_one} = call ptr @malloc({word_ty} 1)");
        let _ = writeln!(output, "  br label %{alloc_done_label}");
        let _ = writeln!(output, "{alloc_failed_label}:");
        let _ = writeln!(output, "  br label %{alloc_done_label}");
        let _ = writeln!(output, "{alloc_done_label}:");
        let _ = writeln!(
            output,
            "  {block} = phi ptr [ {block_bytes}, %{alloc_label} ], [ {block_one}, %{alloc_one_label} ], [ null, %{alloc_failed_label} ]"
        );

        // 分配失败（null）直接退回 no_string()，与 stdlib 的 `concat_text` 一致。
        let block_is_null = self.fresh_temp();
        let failed_label = self.fresh_label("string_concat_failed");
        let copy_label = self.fresh_label("string_concat_copy");
        let copy_left_label = self.fresh_label("string_concat_copy_left");
        let after_left_label = self.fresh_label("string_concat_after_left");
        let copy_right_label = self.fresh_label("string_concat_copy_right");
        let built_label = self.fresh_label("string_concat_built");
        let end_label = self.fresh_label("string_concat_end");
        let left_nonzero = self.fresh_temp();
        let right_nonzero = self.fresh_temp();
        let copied_left = self.fresh_temp();
        let tail = self.fresh_temp();
        let copied_right = self.fresh_temp();
        let result_ptr = self.fresh_temp();
        let result_len = self.fresh_temp();
        let with_ptr = self.fresh_temp();
        let with_len = self.fresh_temp();

        let _ = writeln!(output, "  {block_is_null} = icmp eq ptr {block}, null");
        let _ = writeln!(
            output,
            "  br i1 {block_is_null}, label %{failed_label}, label %{copy_label}"
        );
        let _ = writeln!(output, "{failed_label}:");
        let _ = writeln!(output, "  br label %{end_label}");
        let _ = writeln!(output, "{copy_label}:");
        let _ = writeln!(
            output,
            "  {left_nonzero} = icmp sgt {word_ty} {left_len}, 0"
        );
        let _ = writeln!(
            output,
            "  br i1 {left_nonzero}, label %{copy_left_label}, label %{after_left_label}"
        );
        let _ = writeln!(output, "{copy_left_label}:");
        let _ = writeln!(
            output,
            "  {copied_left} = call ptr @memcpy(ptr {block}, ptr {left_ptr}, {word_ty} {left_len})"
        );
        let _ = writeln!(output, "  br label %{after_left_label}");
        let _ = writeln!(output, "{after_left_label}:");
        let _ = writeln!(
            output,
            "  {right_nonzero} = icmp sgt {word_ty} {right_len}, 0"
        );
        let _ = writeln!(
            output,
            "  br i1 {right_nonzero}, label %{copy_right_label}, label %{built_label}"
        );
        let _ = writeln!(output, "{copy_right_label}:");
        let _ = writeln!(
            output,
            "  {tail} = getelementptr i8, ptr {block}, {word_ty} {left_len}"
        );
        let _ = writeln!(
            output,
            "  {copied_right} = call ptr @memcpy(ptr {tail}, ptr {right_ptr}, {word_ty} {right_len})"
        );
        let _ = writeln!(output, "  br label %{built_label}");
        let _ = writeln!(output, "{built_label}:");
        let _ = writeln!(output, "  br label %{end_label}");
        let _ = writeln!(output, "{end_label}:");
        let _ = writeln!(
            output,
            "  {result_ptr} = phi ptr [ null, %{failed_label} ], [ {block}, %{built_label} ]"
        );
        let _ = writeln!(
            output,
            "  {result_len} = phi {word_ty} [ 0, %{failed_label} ], [ {total}, %{built_label} ]"
        );
        let _ = writeln!(
            output,
            "  {with_ptr} = insertvalue {llvm_string_ty} undef, ptr {result_ptr}, 0"
        );
        let _ = writeln!(
            output,
            "  {with_len} = insertvalue {llvm_string_ty} {with_ptr}, {word_ty} {result_len}, 1"
        );

        LoweredValue {
            ty: Ty::Builtin(BuiltinType::String),
            llvm_ty: llvm_string_ty,
            repr: with_len,
        }
    }

    fn render_string_binary_comparison(
        &mut self,
        output: &mut String,
        op: BinaryOp,
        left: LoweredValue,
        right: LoweredValue,
    ) -> Option<LoweredValue> {
        debug_assert!(matches!(left.ty, Ty::Builtin(BuiltinType::String)));
        debug_assert!(matches!(
            op,
            BinaryOp::EqEq
                | BinaryOp::BangEq
                | BinaryOp::Gt
                | BinaryOp::GtEq
                | BinaryOp::Lt
                | BinaryOp::LtEq
        ));

        let left_ptr = self.fresh_temp();
        let left_len = self.fresh_temp();
        let right_ptr = self.fresh_temp();
        let right_len = self.fresh_temp();

        let _ = writeln!(
            output,
            "  {left_ptr} = extractvalue {} {}, 0",
            left.llvm_ty, left.repr
        );
        let _ = writeln!(
            output,
            "  {left_len} = extractvalue {} {}, 1",
            left.llvm_ty, left.repr
        );
        let _ = writeln!(
            output,
            "  {right_ptr} = extractvalue {} {}, 0",
            right.llvm_ty, right.repr
        );
        let _ = writeln!(
            output,
            "  {right_len} = extractvalue {} {}, 1",
            right.llvm_ty, right.repr
        );

        let temp = match op {
            BinaryOp::EqEq | BinaryOp::BangEq => {
                let len_eq = self.fresh_temp();
                let memcmp_label = self.fresh_label("string_cmp_memcmp");
                let mismatch_label = self.fresh_label("string_cmp_mismatch");
                let end_label = self.fresh_label("string_cmp_end");
                let memcmp_result = self.fresh_temp();
                let bytes_compare = self.fresh_temp();
                let temp = self.fresh_temp();
                let mismatch_value = match op {
                    BinaryOp::EqEq => "false",
                    BinaryOp::BangEq => "true",
                    _ => unreachable!("validated string comparisons should only use == or !="),
                };
                let memcmp_opcode = match op {
                    BinaryOp::EqEq => "icmp eq",
                    BinaryOp::BangEq => "icmp ne",
                    _ => unreachable!("validated string comparisons should only use == or !="),
                };

                let _ = writeln!(output, "  {len_eq} = icmp eq i64 {left_len}, {right_len}");
                let _ = writeln!(
                    output,
                    "  br i1 {len_eq}, label %{memcmp_label}, label %{mismatch_label}"
                );
                let _ = writeln!(output, "{memcmp_label}:");
                let _ = writeln!(
                    output,
                    "  {memcmp_result} = call i32 @memcmp(ptr {left_ptr}, ptr {right_ptr}, {} {left_len})",
                    self.emitter.input.platform.memcmp_length_ty()
                );
                let _ = writeln!(
                    output,
                    "  {bytes_compare} = {memcmp_opcode} i32 {memcmp_result}, 0"
                );
                let _ = writeln!(output, "  br label %{end_label}");
                let _ = writeln!(output, "{mismatch_label}:");
                let _ = writeln!(output, "  br label %{end_label}");
                let _ = writeln!(output, "{end_label}:");
                let _ = writeln!(
                    output,
                    "  {temp} = phi i1 [ {mismatch_value}, %{mismatch_label} ], [ {bytes_compare}, %{memcmp_label} ]"
                );

                temp
            }
            BinaryOp::Gt | BinaryOp::GtEq | BinaryOp::Lt | BinaryOp::LtEq => {
                let left_shorter = self.fresh_temp();
                let min_len = self.fresh_temp();
                let memcmp_result = self.fresh_temp();
                let memcmp_eq = self.fresh_temp();
                let bytes_label = self.fresh_label("string_ord_bytes");
                let len_label = self.fresh_label("string_ord_len");
                let end_label = self.fresh_label("string_ord_end");
                let bytes_compare = self.fresh_temp();
                let len_compare = self.fresh_temp();
                let temp = self.fresh_temp();
                let bytes_opcode = match op {
                    BinaryOp::Gt | BinaryOp::GtEq => "icmp sgt",
                    BinaryOp::Lt | BinaryOp::LtEq => "icmp slt",
                    _ => unreachable!(
                        "validated string comparisons should only use ordering operators"
                    ),
                };
                let len_opcode = match op {
                    BinaryOp::Gt => "icmp ugt",
                    BinaryOp::GtEq => "icmp uge",
                    BinaryOp::Lt => "icmp ult",
                    BinaryOp::LtEq => "icmp ule",
                    _ => unreachable!(
                        "validated string comparisons should only use ordering operators"
                    ),
                };

                let _ = writeln!(
                    output,
                    "  {left_shorter} = icmp ult i64 {left_len}, {right_len}"
                );
                let _ = writeln!(
                    output,
                    "  {min_len} = select i1 {left_shorter}, i64 {left_len}, i64 {right_len}"
                );
                let _ = writeln!(
                    output,
                    "  {memcmp_result} = call i32 @memcmp(ptr {left_ptr}, ptr {right_ptr}, {} {min_len})",
                    self.emitter.input.platform.memcmp_length_ty()
                );
                let _ = writeln!(output, "  {memcmp_eq} = icmp eq i32 {memcmp_result}, 0");
                let _ = writeln!(
                    output,
                    "  br i1 {memcmp_eq}, label %{len_label}, label %{bytes_label}"
                );
                let _ = writeln!(output, "{bytes_label}:");
                let _ = writeln!(
                    output,
                    "  {bytes_compare} = {bytes_opcode} i32 {memcmp_result}, 0"
                );
                let _ = writeln!(output, "  br label %{end_label}");
                let _ = writeln!(output, "{len_label}:");
                let _ = writeln!(
                    output,
                    "  {len_compare} = {len_opcode} i64 {left_len}, {right_len}"
                );
                let _ = writeln!(output, "  br label %{end_label}");
                let _ = writeln!(output, "{end_label}:");
                let _ = writeln!(
                    output,
                    "  {temp} = phi i1 [ {bytes_compare}, %{bytes_label} ], [ {len_compare}, %{len_label} ]"
                );

                temp
            }
            _ => unreachable!("validated string comparisons should only use comparison operators"),
        };

        Some(LoweredValue {
            ty: Ty::Builtin(BuiltinType::Bool),
            llvm_ty: "i1".to_owned(),
            repr: temp,
        })
    }

    fn render_item_constant(
        &mut self,
        output: &mut String,
        item_id: ItemId,
        span: Span,
    ) -> LoweredValue {
        let (ItemKind::Const(global) | ItemKind::Static(global)) =
            &self.emitter.input.hir.item(item_id).kind
        else {
            panic!(
                "prepared const item lowering at {span:?} should only materialize const/static items"
            );
        };
        let ty = lower_type(
            self.emitter.input.hir,
            self.emitter.input.resolution,
            global.ty,
        );
        // A `Constant::Item` operand is a compile-time constant position (a
        // `const` generic argument, a guard's folded literal, a pattern), so a
        // `static` folds to its initializer here. An ordinary *read* of a
        // static never reaches this function: MIR makes it a place, which
        // codegen loads from the global.
        let value = self.render_const_expr(output, global.value, Some(&ty), span);
        self.coerce_const_value(output, value, &ty, span)
    }

    /// Widen or narrow a constant position's value to the type the position declares.
    ///
    /// A constant's declared type and the width its initializer lowers to can
    /// differ: `const HIGH: U8 = 240 as U8` folds to an `i64` literal unless
    /// the cast is applied, and a store of an `i64` into an `i8` slot writes
    /// over the neighboring stack bytes. Every constant position (`const`/`static`
    /// initialization, a cast inside a constant) goes through here, so the value
    /// always carries the declared type's width.
    fn coerce_const_value(
        &mut self,
        output: &mut String,
        value: LoweredValue,
        target_ty: &Ty,
        span: Span,
    ) -> LoweredValue {
        if &value.ty == target_ty {
            return value;
        }
        let llvm_ty = self
            .emitter
            .lower_llvm_type(target_ty, span, "constant initializer")
            .expect("supported constant initializer types should lower to LLVM types");
        let Some(opcode) = integer_cast_opcode(&value.ty, target_ty) else {
            return value;
        };
        let Some(opcode) = opcode else {
            return LoweredValue {
                ty: target_ty.clone(),
                llvm_ty,
                repr: value.repr,
            };
        };
        let temp = self.fresh_temp();
        let _ = writeln!(
            output,
            "  {temp} = {opcode} {} {} to {llvm_ty}",
            value.llvm_ty, value.repr
        );
        LoweredValue {
            ty: target_ty.clone(),
            llvm_ty,
            repr: temp,
        }
    }

    fn const_integer_ty(&self, expr_id: hir::ExprId, expected_ty: Option<&Ty>) -> Ty {
        let from_typeck = self
            .emitter
            .input
            .typeck
            .expr_ty(expr_id)
            .filter(|ty| is_integer_ty(ty))
            .cloned();
        from_typeck
            .or_else(|| expected_ty.filter(|ty| is_integer_ty(ty)).cloned())
            .unwrap_or_else(|| Ty::Builtin(BuiltinType::Int))
    }

    fn render_const_expr(
        &mut self,
        output: &mut String,
        expr_id: hir::ExprId,
        expected_ty: Option<&Ty>,
        span: Span,
    ) -> LoweredValue {
        let expr = self.emitter.input.hir.expr(expr_id);
        match &expr.kind {
            hir::ExprKind::Integer(value) => {
                let ty = self.const_integer_ty(expr_id, expected_ty);
                LoweredValue {
                    llvm_ty: self
                        .emitter
                        .lower_llvm_type(&ty, span, "integer literal constant")
                        .expect("supported integer literal types should lower to LLVM types"),
                    ty,
                    repr: llvm_integer_literal(value),
                }
            }
            // 常量表达式里不可能出现 `go`/`scope`（typeck 已拒绝），给一个保守的 i32 占位，
            // 目的是让常量求值在结构上完备且不触发 ICE。
            hir::ExprKind::Go(_) | hir::ExprKind::Scope(_) => LoweredValue {
                ty: Ty::Builtin(BuiltinType::Int),
                llvm_ty: "i32".to_owned(),
                repr: "0".to_owned(),
            },
            hir::ExprKind::String { value, .. } => {
                self.render_string_literal_value(output, value, span)
            }
            hir::ExprKind::Bool(value) => LoweredValue {
                ty: Ty::Builtin(BuiltinType::Bool),
                llvm_ty: "i1".to_owned(),
                repr: if *value { "true" } else { "false" }.to_owned(),
            },
            hir::ExprKind::NoneLiteral => self.render_const_none_value(expected_ty),
            hir::ExprKind::Unary { op, expr } => match op {
                UnaryOp::Not => {
                    let operand = self.render_const_expr(output, *expr, expected_ty, span);
                    let temp = self.fresh_temp();
                    let _ = writeln!(output, "  {temp} = xor i1 {}, true", operand.repr);
                    LoweredValue {
                        ty: Ty::Builtin(BuiltinType::Bool),
                        llvm_ty: "i1".to_owned(),
                        repr: temp,
                    }
                }
                UnaryOp::Neg => {
                    let operand = self.render_const_expr(output, *expr, expected_ty, span);
                    let temp = self.fresh_temp();
                    if is_float_ty(&operand.ty) {
                        let _ = writeln!(
                            output,
                            "  {temp} = fneg {} {}",
                            operand.llvm_ty, operand.repr
                        );
                    } else {
                        let _ = writeln!(
                            output,
                            "  {temp} = sub {} 0, {}",
                            operand.llvm_ty, operand.repr
                        );
                    }
                    LoweredValue {
                        ty: operand.ty,
                        llvm_ty: operand.llvm_ty,
                        repr: temp,
                    }
                }
                UnaryOp::BitNot => {
                    let operand = self.render_const_expr(output, *expr, expected_ty, span);
                    let temp = self.fresh_temp();
                    let _ = writeln!(
                        output,
                        "  {temp} = xor {} {}, {}",
                        operand.llvm_ty,
                        operand.repr,
                        llvm_integer_literal("-1")
                    );
                    LoweredValue {
                        ty: operand.ty,
                        llvm_ty: operand.llvm_ty,
                        repr: temp,
                    }
                }
                UnaryOp::Await | UnaryOp::Spawn => panic!(
                    "prepared const item lowering at {span:?} should not contain async unary expressions"
                ),
                UnaryOp::Deref | UnaryOp::AddressOf => panic!(
                    "prepared const item lowering at {span:?} should not contain raw pointer expressions"
                ),
            },
            hir::ExprKind::Binary { left, op, right } => {
                let left = self.render_const_expr(output, *left, None, span);
                let right = self.render_const_expr(output, *right, None, span);
                self.render_binary(output, *op, left, right, span).unwrap_or_else(|| {
                    panic!(
                        "prepared const item lowering at {span:?} should only use supported binary const expressions"
                    )
                })
            }
            hir::ExprKind::Member { .. }
            | hir::ExprKind::Bracket { .. }
            | hir::ExprKind::If { .. }
            | hir::ExprKind::Match { .. } => {
                let mut visited = HashSet::new();
                let source = guard_literal_source_expr(
                    self.emitter.input.hir,
                    self.emitter.input.resolution,
                    expr_id,
                    &mut visited,
                )
                .unwrap_or_else(|| {
                    panic!(
                        "prepared const item lowering at {span:?} should only use foldable projected or branch-selected const expressions"
                    )
                });
                if source == expr_id {
                    panic!(
                        "prepared const item lowering at {span:?} should resolve projected or branch-selected const expressions to their folded source"
                    );
                }
                self.render_const_expr(output, source, expected_ty, span)
            }
            hir::ExprKind::Name(_) => {
                match self.emitter.input.resolution.expr_resolution(expr_id) {
                    Some(ValueResolution::Function(function)) => {
                        self.render_function_constant(*function, span)
                    }
                    Some(ValueResolution::Item(item_id)) => {
                        match &self.emitter.input.hir.item(*item_id).kind {
                            ItemKind::Function(_) => {
                                self.render_function_constant(FunctionRef::Item(*item_id), span)
                            }
                            ItemKind::Const(_) | ItemKind::Static(_) => {
                                self.render_item_constant(output, *item_id, span)
                            }
                            _ => panic!(
                                "prepared const item lowering at {span:?} should only reference resolved local function/const/static items"
                            ),
                        }
                    }
                    Some(ValueResolution::Import(import_binding)) => {
                        let item_id =
                            local_item_for_import_binding(self.emitter.input.hir, import_binding)
                                .unwrap_or_else(|| {
                                    panic!(
                                        "prepared const item lowering at {span:?} should only reference resolved local function/const/static imports"
                                    )
                                });
                        match &self.emitter.input.hir.item(item_id).kind {
                            ItemKind::Function(_) => {
                                self.render_function_constant(FunctionRef::Item(item_id), span)
                            }
                            ItemKind::Const(_) | ItemKind::Static(_) => {
                                self.render_item_constant(output, item_id, span)
                            }
                            _ => panic!(
                                "prepared const item lowering at {span:?} should only reference resolved local function/const/static imports"
                            ),
                        }
                    }
                    _ => panic!(
                        "prepared const item lowering at {span:?} should only reference resolved local function/const/static items"
                    ),
                }
            }
            hir::ExprKind::Block(block) | hir::ExprKind::Unsafe(block) => {
                let tail = self
                    .emitter
                    .input
                    .hir
                    .block(*block)
                    .tail
                    .unwrap_or_else(|| {
                        panic!(
                            "prepared const item lowering at {span:?} should only use block constants with tails"
                        )
                    });
                self.render_const_expr(output, tail, expected_ty, span)
            }
            hir::ExprKind::Question(inner) => {
                self.render_const_expr(output, *inner, expected_ty, span)
            }
            hir::ExprKind::SizeOf { ty, is_align } => {
                let measured_ty =
                    lower_type(self.emitter.input.hir, self.emitter.input.resolution, *ty);
                let measured_ty = self.prepared.signature.specialize_ty(&measured_ty);
                let layout = self
                    .emitter
                    .loadable_abi_layout(
                        &measured_ty,
                        span,
                        if *is_align { "alignof" } else { "sizeof" },
                    )
                    .expect("supported `sizeof`/`alignof` operands should lower to an ABI layout");
                let value = if *is_align { layout.align } else { layout.size };
                LoweredValue {
                    ty: Ty::Builtin(BuiltinType::Int),
                    llvm_ty: "i64".to_owned(),
                    repr: value.to_string(),
                }
            }
            hir::ExprKind::Cast { expr: inner, ty } => {
                let target_ty =
                    lower_type(self.emitter.input.hir, self.emitter.input.resolution, *ty);
                let value = self.render_const_expr(output, *inner, None, span);
                self.coerce_const_value(output, value, &target_ty, span)
            }
            hir::ExprKind::Call { callee, args } => {
                let rendered = self.render_cleanup_call(output, *callee, args, span).unwrap_or_else(
                    || {
                        panic!(
                            "prepared const item lowering at {span:?} should only use non-void call expressions"
                        )
                    },
                );
                if let Some(expected_ty) = expected_ty {
                    assert!(
                        expected_ty.compatible_with(&rendered.ty),
                        "prepared const item lowering at {span:?} should only render compatible call expressions"
                    );
                }
                rendered
            }
            hir::ExprKind::Closure { .. } => {
                let ty = self
                    .emitter
                    .input
                    .typeck
                    .expr_ty(expr_id)
                    .cloned()
                    .or_else(|| expected_ty.cloned())
                    .unwrap_or_else(|| {
                        panic!(
                            "prepared const item lowering at {span:?} should preserve callable types for closure-backed const/static values"
                        )
                    });
                let llvm_name = self
                    .emitter
                    .const_closure_llvm_names
                    .get(&expr_id)
                    .unwrap_or_else(|| {
                        panic!(
                            "prepared const item lowering at {span:?} should prepare closure-backed const/static values before rendering"
                        )
                    });
                LoweredValue {
                    ty,
                    llvm_ty: "ptr".to_owned(),
                    repr: format!("@{llvm_name}"),
                }
            }
            hir::ExprKind::Tuple(items) => {
                self.render_const_tuple_expr(output, items, expected_ty, expr.span)
            }
            hir::ExprKind::Array(items) => {
                self.render_const_array_expr(output, items, expected_ty, expr.span)
            }
            hir::ExprKind::RepeatArray { value, len, .. } => {
                self.render_const_repeat_array_expr(output, *value, len, expected_ty, expr.span)
            }
            hir::ExprKind::StructLiteral { fields, .. } => {
                self.render_const_struct_expr(output, fields, expected_ty, expr.span)
            }
        }
    }

    /// The untyped `none` null constant lowers to a `null` of LLVM `ptr`; a `const`
    /// or `static` initializer therefore lowers without an "unsupported const
    /// expression" panic.
    fn render_const_none_value(&self, expected_ty: Option<&Ty>) -> LoweredValue {
        LoweredValue {
            ty: match expected_ty {
                Some(ty) if matches!(ty, Ty::Pointer { .. }) => ty.clone(),
                _ => Ty::Pointer {
                    is_const: true,
                    inner: Box::new(Ty::Unknown),
                },
            },
            llvm_ty: "ptr".to_owned(),
            repr: "null".to_owned(),
        }
    }

    fn render_const_tuple_expr(
        &mut self,
        output: &mut String,
        items: &[hir::ExprId],
        expected_ty: Option<&Ty>,
        span: Span,
    ) -> LoweredValue {
        let tuple_ty = match expected_ty {
            Some(Ty::Tuple(items)) => Ty::Tuple(items.clone()),
            Some(other) => panic!(
                "prepared const tuple lowering at {span:?} should have tuple expected type, found `{other}`"
            ),
            None => {
                panic!("prepared const tuple lowering at {span:?} should have an expected type")
            }
        };
        let Ty::Tuple(expected_items) = &tuple_ty else {
            unreachable!();
        };
        assert_eq!(
            expected_items.len(),
            items.len(),
            "prepared const tuple lowering at {span:?} should preserve tuple arity"
        );
        let rendered_items = items
            .iter()
            .zip(expected_items.iter())
            .map(|(item, item_ty)| self.render_const_expr(output, *item, Some(item_ty), span))
            .collect::<Vec<_>>();
        let llvm_ty = self
            .emitter
            .lower_llvm_type(&tuple_ty, span, "tuple value")
            .expect("prepared const tuple values should already have supported LLVM types");

        if rendered_items.is_empty() {
            return LoweredValue {
                ty: tuple_ty,
                llvm_ty,
                repr: "zeroinitializer".to_owned(),
            };
        }

        let mut aggregate = "undef".to_owned();
        for (index, item) in rendered_items.iter().enumerate() {
            let next = self.fresh_temp();
            let _ = writeln!(
                output,
                "  {next} = insertvalue {llvm_ty} {aggregate}, {} {}, {}",
                item.llvm_ty, item.repr, index
            );
            aggregate = next;
        }

        LoweredValue {
            ty: tuple_ty,
            llvm_ty,
            repr: aggregate,
        }
    }

    fn render_const_array_expr(
        &mut self,
        output: &mut String,
        items: &[hir::ExprId],
        expected_ty: Option<&Ty>,
        span: Span,
    ) -> LoweredValue {
        let array_ty = match expected_ty {
            Some(Ty::Array { element, len }) => {
                let known_len = known_array_len(len).expect(
                    "prepared const array lowering should only render concrete fixed-array literals",
                );
                assert_eq!(
                    known_len,
                    items.len(),
                    "prepared const array lowering at {span:?} should preserve array length"
                );
                Ty::Array {
                    element: element.clone(),
                    len: len.clone(),
                }
            }
            Some(other) => panic!(
                "prepared const array lowering at {span:?} should have array expected type, found `{other}`"
            ),
            None => {
                panic!("prepared const array lowering at {span:?} should have an expected type")
            }
        };
        let Ty::Array { element, .. } = &array_ty else {
            unreachable!();
        };
        let rendered_items = items
            .iter()
            .map(|item| self.render_const_expr(output, *item, Some(element.as_ref()), span))
            .collect::<Vec<_>>();
        let llvm_ty = self
            .emitter
            .lower_llvm_type(&array_ty, span, "array value")
            .expect("prepared const array values should already have supported LLVM types");

        if rendered_items.is_empty() {
            return LoweredValue {
                ty: array_ty,
                llvm_ty,
                repr: "zeroinitializer".to_owned(),
            };
        }

        let mut aggregate = "undef".to_owned();
        for (index, item) in rendered_items.iter().enumerate() {
            let next = self.fresh_temp();
            let _ = writeln!(
                output,
                "  {next} = insertvalue {llvm_ty} {aggregate}, {} {}, {}",
                item.llvm_ty, item.repr, index
            );
            aggregate = next;
        }

        LoweredValue {
            ty: array_ty,
            llvm_ty,
            repr: aggregate,
        }
    }

    fn render_const_repeat_array_expr(
        &mut self,
        output: &mut String,
        value: hir::ExprId,
        len: &hir::ArrayLen,
        expected_ty: Option<&Ty>,
        span: Span,
    ) -> LoweredValue {
        let array_ty = match expected_ty {
            Some(Ty::Array { element, len }) => Ty::Array {
                element: element.clone(),
                len: len.clone(),
            },
            Some(other) => panic!(
                "prepared const repeat-array lowering at {span:?} should have array expected type, found `{other}`"
            ),
            None => {
                panic!(
                    "prepared const repeat-array lowering at {span:?} should have an expected type"
                )
            }
        };
        let Ty::Array {
            element,
            len: expected_len,
        } = &array_ty
        else {
            unreachable!();
        };
        let repeat_len = match len {
            hir::ArrayLen::Known(len) => *len,
            hir::ArrayLen::Generic(_) => known_array_len(expected_len)
                .expect("prepared const repeat-array lowering should use concrete lengths"),
        };
        assert!(
            known_array_len(expected_len).is_some_and(|expected| expected == repeat_len),
            "prepared const repeat-array lowering at {span:?} should preserve array length"
        );
        let rendered = self.render_const_expr(output, value, Some(element.as_ref()), span);
        let llvm_ty = self
            .emitter
            .lower_llvm_type(&array_ty, span, "repeat-array value")
            .expect("prepared const repeat-array values should already have supported LLVM types");

        if repeat_len == 0 {
            return LoweredValue {
                ty: array_ty,
                llvm_ty,
                repr: "zeroinitializer".to_owned(),
            };
        }

        let mut aggregate = "undef".to_owned();
        for index in 0..repeat_len {
            let next = self.fresh_temp();
            let _ = writeln!(
                output,
                "  {next} = insertvalue {llvm_ty} {aggregate}, {} {}, {}",
                rendered.llvm_ty, rendered.repr, index
            );
            aggregate = next;
        }

        LoweredValue {
            ty: array_ty,
            llvm_ty,
            repr: aggregate,
        }
    }

    fn render_const_struct_expr(
        &mut self,
        output: &mut String,
        fields: &[hir::StructLiteralField],
        expected_ty: Option<&Ty>,
        span: Span,
    ) -> LoweredValue {
        let struct_ty = expected_ty.cloned().unwrap_or_else(|| {
            panic!("prepared const struct lowering at {span:?} should have an expected type")
        });
        let field_layouts = self
            .emitter
            .struct_field_lowerings(&struct_ty, span, "struct value")
            .unwrap_or_else(|_| {
                panic!("prepared const struct lowering at {span:?} should have a loadable declaration layout")
            });
        let llvm_ty = self
            .emitter
            .lower_llvm_type(&struct_ty, span, "struct value")
            .unwrap_or_else(|_| {
                panic!("prepared const struct lowering at {span:?} should have a lowered LLVM type")
            });

        let mut rendered_fields = HashMap::with_capacity(fields.len());
        for field in fields {
            let field_ty = field_layouts
                .iter()
                .find(|layout| layout.name == field.name)
                .map(|layout| &layout.ty)
                .unwrap_or_else(|| {
                    panic!(
                        "prepared const struct lowering at {span:?} should provide declared field `{}`",
                        field.name
                    )
                });
            let rendered = self.render_const_expr(output, field.value, Some(field_ty), span);
            rendered_fields.insert(field.name.clone(), rendered);
        }

        if field_layouts.is_empty() {
            return LoweredValue {
                ty: struct_ty,
                llvm_ty,
                repr: "zeroinitializer".to_owned(),
            };
        }

        let mut aggregate = "undef".to_owned();
        for (index, field) in field_layouts.iter().enumerate() {
            let rendered = rendered_fields.remove(&field.name).unwrap_or_else(|| {
                panic!(
                    "prepared const struct lowering at {span:?} should provide every declared field"
                )
            });
            let next = self.fresh_temp();
            let _ = writeln!(
                output,
                "  {next} = insertvalue {llvm_ty} {aggregate}, {} {}, {}",
                rendered.llvm_ty, rendered.repr, index
            );
            aggregate = next;
        }

        LoweredValue {
            ty: struct_ty,
            llvm_ty,
            repr: aggregate,
        }
    }

    fn render_operand(
        &mut self,
        output: &mut String,
        operand: &Operand,
        span: Span,
    ) -> LoweredValue {
        match operand {
            Operand::Place(place) => self.render_place_operand(output, place, span),
            Operand::Constant(constant) => match constant {
                Constant::Integer { value, ty } => LoweredValue {
                    ty: Ty::Builtin(*ty),
                    llvm_ty: self
                        .emitter
                        .lower_llvm_type(&Ty::Builtin(*ty), span, "integer literal constant")
                        .expect("supported integer literal types should lower to LLVM types"),
                    repr: llvm_integer_literal(value),
                },
                Constant::String { value, .. } => {
                    self.render_string_literal_value(output, value, span)
                }
                Constant::Bool(value) => LoweredValue {
                    ty: Ty::Builtin(BuiltinType::Bool),
                    llvm_ty: "i1".to_owned(),
                    repr: if *value { "true" } else { "false" }.to_owned(),
                },
                Constant::Void => LoweredValue {
                    ty: void_ty(),
                    llvm_ty: "void".to_owned(),
                    repr: "void".to_owned(),
                },
                Constant::Function { function, .. } => {
                    self.render_function_constant(*function, span)
                }
                Constant::Item { item, .. } => {
                    if let Some((value_expr, ty)) = runtime_task_backed_item_value(
                        self.emitter.input.hir,
                        self.emitter.input.resolution,
                        *item,
                    ) {
                        self.render_cleanup_value_expr(output, value_expr, &ty, span)
                    } else {
                        self.render_item_constant(output, *item, span)
                    }
                }
                Constant::None => LoweredValue {
                    ty: Ty::Pointer {
                        is_const: true,
                        inner: Box::new(Ty::Unknown),
                    },
                    llvm_ty: "ptr".to_owned(),
                    repr: "null".to_owned(),
                },
                Constant::ArrayLength(name) => {
                    // 长度参数不是运行期地址：实例化已经把它钉成具体数字，
                    // 所以 `N`、`N - 1` 这样的长度表达式在这里折成整型常量。
                    let length = self
                        .prepared
                        .signature
                        .lengths
                        .get(name.as_str())
                        .copied()
                        .unwrap_or_else(|| {
                            panic!(
                                "prepared array length operand `{name}` should be bound by an instantiation"
                            )
                        });
                    LoweredValue {
                        ty: Ty::Builtin(BuiltinType::Int),
                        llvm_ty: "i64".to_owned(),
                        repr: length.to_string(),
                    }
                }
                Constant::UnresolvedName(_) => {
                    panic!("prepared operands should not contain unsupported constants")
                }
                Constant::Import(path) => {
                    let item_id = local_item_for_import_path(self.emitter.input.hir, path)
                        .unwrap_or_else(|| {
                            panic!(
                                "prepared operands should only contain local function/const/static imports"
                            )
                        });
                    match &self.emitter.input.hir.item(item_id).kind {
                        ItemKind::Function(_) => {
                            self.render_function_constant(FunctionRef::Item(item_id), span)
                        }
                        ItemKind::Const(_) | ItemKind::Static(_) => {
                            if let Some((value_expr, ty)) = runtime_task_backed_item_value(
                                self.emitter.input.hir,
                                self.emitter.input.resolution,
                                item_id,
                            ) {
                                self.render_cleanup_value_expr(output, value_expr, &ty, span)
                            } else {
                                self.render_item_constant(output, item_id, span)
                            }
                        }
                        _ => panic!(
                            "prepared operands should only contain local function/const/static imports"
                        ),
                    }
                }
            },
        }
    }

    fn render_string_literal_value(
        &mut self,
        output: &mut String,
        value: &str,
        span: Span,
    ) -> LoweredValue {
        let key = StringLiteralKey {
            value: value.to_owned(),
        };
        let llvm_name = self
            .emitter
            .string_literal_llvm_names
            .get(&key)
            .unwrap_or_else(|| {
                panic!(
                    "prepared string literal lowering at {span:?} should predeclare the module string global"
                )
            });
        let bytes_len = value.as_bytes().len();
        let llvm_ty = llvm_string_aggregate_ty().to_owned();
        let ptr = self.fresh_temp();
        let with_ptr = self.fresh_temp();
        let with_len = self.fresh_temp();
        let _ = writeln!(
            output,
            "  {ptr} = getelementptr inbounds [{} x i8], ptr @{llvm_name}, i32 0, i32 0",
            bytes_len + 1
        );
        let _ = writeln!(
            output,
            "  {with_ptr} = insertvalue {llvm_ty} undef, ptr {ptr}, 0"
        );
        let _ = writeln!(
            output,
            "  {with_len} = insertvalue {llvm_ty} {with_ptr}, i64 {bytes_len}, 1"
        );
        LoweredValue {
            ty: Ty::Builtin(BuiltinType::String),
            llvm_ty,
            repr: with_len,
        }
    }

    // ---- P2a：`Ty::Callable = { code, env }` 的构造、env 布局与 env-first 调用 ----

    /// 把闭包捕获排进 env 缓冲：按声明顺序、各自按自身对齐。
    fn callable_env_fields(
        &mut self,
        captures: &[mir::ClosureCapture],
        span: Span,
    ) -> Vec<CallableEnvField> {
        let mut fields = Vec::with_capacity(captures.len());
        let mut offset = 0u64;
        for capture in captures {
            let ty = self.callable_local_ty(capture.local);
            let layout = self
                .emitter
                .loadable_abi_layout(&ty, span, "closure capture")
                .expect("supported closure captures should have a loadable ABI layout");
            let llvm_ty = self
                .emitter
                .lower_llvm_type(&ty, span, "closure capture")
                .expect("supported closure captures should lower to LLVM types");
            offset = align_to(offset, layout.align);
            fields.push(CallableEnvField {
                offset,
                llvm_ty,
                size: layout.size,
                align: layout.align,
                local: capture.local,
            });
            offset += layout.size;
        }
        fields
    }

    /// 捕获局部在**外层函数体**实例化后的类型。
    fn callable_local_ty(&self, local: mir::LocalId) -> Ty {
        let ty = self.prepared.local_types.get(&local).unwrap_or_else(|| {
            panic!("prepared closures should preserve a type for the captured local {local:?}")
        });
        self.prepared.signature.specialize_ty(ty)
    }

    /// 发一个 env-first 适配器：从 env 载入捕获，再按闭包体签名调用。
    ///
    /// 闭包体本身仍按「捕获 + 参数」位置调用（既有直接调用点的约定），
    /// 适配器只负责把 `{ code, env }` 的 env-first 调用翻译成该约定。
    fn register_closure_callable_thunk(
        &mut self,
        closure_name: &str,
        fields: &[CallableEnvField],
        param_llvm_tys: &[String],
        return_llvm_ty: &str,
    ) -> String {
        let thunk_name = callable_thunk_llvm_name(closure_name);
        if self.emitter.has_callable_thunk(&thunk_name) {
            return thunk_name;
        }
        let mut signature = String::from("ptr %env");
        let mut loads = String::new();
        let mut call_args = Vec::with_capacity(fields.len() + param_llvm_tys.len());
        for (index, field) in fields.iter().enumerate() {
            let _ = writeln!(
                loads,
                "  %capture{index}_slot = getelementptr i8, ptr %env, i64 {}",
                field.offset
            );
            let _ = writeln!(
                loads,
                "  %capture{index} = load {}, ptr %capture{index}_slot, align {}",
                field.llvm_ty, field.align
            );
            call_args.push(format!("{} %capture{index}", field.llvm_ty));
        }
        for (index, llvm_ty) in param_llvm_tys.iter().enumerate() {
            signature.push_str(", ");
            signature.push_str(llvm_ty);
            signature.push_str(" %arg");
            signature.push_str(&index.to_string());
            call_args.push(format!("{llvm_ty} %arg{index}"));
        }
        let call_args = call_args.join(", ");
        let adapter_body = if return_llvm_ty == "void" {
            format!("{loads}  call void @{closure_name}({call_args})\n  ret void\n")
        } else {
            format!(
                "{loads}  %result = call {return_llvm_ty} @{closure_name}({call_args})\n  ret {return_llvm_ty} %result\n"
            )
        };
        let definition = format!(
            "define linkonce_odr {return_llvm_ty} @{thunk_name}({signature}) {{\nentry:\n{adapter_body}}}\n"
        );
        self.emitter
            .register_callable_thunk(&thunk_name, definition);
        thunk_name
    }

    /// 具名函数作为一等值时的 env-first 适配器（env 不使用，直接转发）。
    fn register_named_callable_thunk(&mut self, signature: &FunctionSignature) -> String {
        let target = signature.llvm_name.clone();
        let thunk_name = callable_thunk_llvm_name(&target);
        if self.emitter.has_callable_thunk(&thunk_name) {
            return thunk_name;
        }
        let mut params = String::from("ptr %env");
        let mut call_args = Vec::with_capacity(signature.params.len());
        for (index, param) in signature.params.iter().enumerate() {
            params.push_str(&format!(", {} %arg{index}", param.llvm_ty));
            call_args.push(format!("{} %arg{index}", param.llvm_ty));
        }
        let call_args = call_args.join(", ");
        let return_llvm_ty = &signature.return_llvm_ty;
        let adapter_body = if return_llvm_ty == "void" {
            format!("  call void @{target}({call_args})\n  ret void\n")
        } else {
            format!(
                "  %result = call {return_llvm_ty} @{target}({call_args})\n  ret {return_llvm_ty} %result\n"
            )
        };
        let definition = format!(
            "define linkonce_odr {return_llvm_ty} @{thunk_name}({params}) {{\nentry:\n{adapter_body}}}\n"
        );
        self.emitter
            .register_callable_thunk(&thunk_name, definition);
        thunk_name
    }

    /// 闭包值：`{ ptr code, ptr env }`。捕获按位复制进堆分配的 env；
    /// 无捕获时 env 为 `null`。
    fn render_closure_value(
        &mut self,
        output: &mut String,
        closure_id: mir::ClosureId,
        span: Span,
    ) -> LoweredValue {
        let (expr, captures, lowered) = {
            let closure = self.body.closure(closure_id);
            (
                closure.expr,
                closure.captures.clone(),
                closure.lowered_body.is_some(),
            )
        };
        assert!(
            lowered,
            "prepared functions should only contain supported closure values"
        );
        let ty = self
            .emitter
            .input
            .typeck
            .expr_ty(expr)
            .cloned()
            .expect("prepared closure values should preserve callable types");
        let Ty::Callable { params, ret } = &ty else {
            panic!("prepared closure values should have callable types");
        };
        let callable_ty = llvm_callable_aggregate_ty();
        let return_llvm_ty = self
            .emitter
            .lower_llvm_type(ret, span, "closure result")
            .expect("supported closure results should lower to LLVM types");
        let param_llvm_tys = params
            .iter()
            .map(|param| {
                self.emitter
                    .lower_llvm_type(param, span, "closure parameter")
                    .expect("supported closure parameters should lower to LLVM types")
            })
            .collect::<Vec<_>>();
        let env_fields = self.callable_env_fields(&captures, span);
        let closure_name = closure_llvm_name(&self.prepared.signature.llvm_name, closure_id);
        let thunk_name = self.register_closure_callable_thunk(
            &closure_name,
            &env_fields,
            &param_llvm_tys,
            &return_llvm_ty,
        );
        let env = if env_fields.is_empty() {
            "null".to_owned()
        } else {
            let mut size = 0u64;
            let mut align = 1u64;
            for field in &env_fields {
                size = align_to(size, field.align) + field.size;
                align = align.max(field.align);
            }
            let size = align_to(size, align).max(1);
            let env = self.fresh_temp();
            let word = self.emitter.input.platform.abi_word_ty();
            let _ = writeln!(output, "  {env} = call ptr @malloc({word} {size})");
            for field in &env_fields {
                let value =
                    self.render_operand(output, &Operand::Place(Place::local(field.local)), span);
                let slot = self.fresh_temp();
                let _ = writeln!(
                    output,
                    "  {slot} = getelementptr i8, ptr {env}, i64 {}",
                    field.offset
                );
                let _ = writeln!(
                    output,
                    "  store {} {}, ptr {slot}, align {}",
                    value.llvm_ty, value.repr, field.align
                );
            }
            env
        };
        let with_code = self.fresh_temp();
        let _ = writeln!(
            output,
            "  {with_code} = insertvalue {callable_ty} undef, ptr @{thunk_name}, 0"
        );
        let with_env = self.fresh_temp();
        let _ = writeln!(
            output,
            "  {with_env} = insertvalue {callable_ty} {with_code}, ptr {env}, 1"
        );
        LoweredValue {
            ty,
            llvm_ty: callable_ty.to_owned(),
            repr: with_env,
        }
    }

    /// 经值发起的调用统一 env-first：`(ptr env, args...)`。
    ///
    /// 返回有值调用的结果临时名；void 调用返回 `None`。
    fn render_indirect_callable_call(
        &mut self,
        output: &mut String,
        callee: &LoweredValue,
        rendered_args: &str,
        return_llvm_ty: &str,
    ) -> Option<String> {
        let callable_ty = llvm_callable_aggregate_ty();
        let code = self.fresh_temp();
        let env = self.fresh_temp();
        let _ = writeln!(
            output,
            "  {code} = extractvalue {callable_ty} {}, 0",
            callee.repr
        );
        let _ = writeln!(
            output,
            "  {env} = extractvalue {callable_ty} {}, 1",
            callee.repr
        );
        let call_args = if rendered_args.is_empty() {
            format!("ptr {env}")
        } else {
            format!("ptr {env}, {rendered_args}")
        };
        if return_llvm_ty == "void" {
            let _ = writeln!(output, "  call void {code}({call_args})");
            None
        } else {
            let temp = self.fresh_temp();
            let _ = writeln!(
                output,
                "  {temp} = call {return_llvm_ty} {code}({call_args})"
            );
            Some(temp)
        }
    }

    /// 释放闭包值的 env 缓冲：`{ ptr code, ptr env }` 的第二个字段。
    ///
    /// 无捕获闭包的 env 是 `null`，而 `free(NULL)` 是 no-op，所以这里不需要分支。
    fn render_callable_env_free(&mut self, output: &mut String, callable_ptr: &str) {
        let callable_ty = llvm_callable_aggregate_ty();
        let env_slot = self.fresh_temp();
        let _ = writeln!(
            output,
            "  {env_slot} = getelementptr inbounds {callable_ty}, ptr {callable_ptr}, i32 0, i32 1"
        );
        let env = self.fresh_temp();
        let _ = writeln!(output, "  {env} = load ptr, ptr {env_slot}");
        let _ = writeln!(output, "  call void @free(ptr {env})");
    }

    fn render_function_constant(&mut self, function: FunctionRef, span: Span) -> LoweredValue {
        let signature = self
            .emitter
            .signatures
            .get(&function)
            .cloned()
            .unwrap_or_else(|| {
                panic!(
                    "prepared function-value lowering at {span:?} should resolve the function signature"
                )
            });
        let thunk_name = self.register_named_callable_thunk(&signature);
        LoweredValue {
            ty: callable_ty_from_signature(&signature),
            llvm_ty: llvm_callable_aggregate_ty().to_owned(),
            repr: format!("{{ ptr @{thunk_name}, ptr null }}"),
        }
    }

    /// P2a：把 QL callable 值降成 C 函数指针（`extern "c"` 声明的函数类型形参）。
    ///
    /// C 侧只认 8B 裸函数指针，而 QL callable 是 16B `{ code, env }`。对编译期
    /// 就能确定目标符号的值（具名函数 / 无捕获闭包常量），发一个 C 约定适配器
    /// `@{code}__c_abi(args...)`：它用 `null` env 调 env-first thunk，正好等价于
    /// 旧 8B 表示下「QL 具名函数 = C 函数指针」的语义。运行期才确定 code 的值
    /// （从局部变量载入）无法生成适配器，只能交出 code 字段：这只保证 IR 可
    /// 链接；真正的「运行期 callable ↔ C 函数指针」互转留给 P2b 的
    /// `to_raw_fn_ptr` 边界固化，本轮明确不做。
    fn render_c_fn_pointer_argument(
        &mut self,
        output: &mut String,
        value: LoweredValue,
        param_ty: &Ty,
        span: Span,
    ) -> String {
        let Ty::Callable { params, ret } = param_ty else {
            return format!("{} {}", value.llvm_ty, value.repr);
        };
        if let Some(symbol) = callable_constant_code_symbol(&value.repr) {
            let adapter = self.register_c_fn_pointer_adapter(&symbol, params, ret, span);
            return format!("ptr @{adapter}");
        }
        // 捕获型 callable 常量（`{ ptr @sym, ptr %env }`）把闭包环境挂在 env 上，
        // C 侧没有地方携带它：本轮只支持非捕获可调用值跨 C 函数指针边界，
        // 捕获路径保留编译期诊断（真正的 env 存储留给 P2b `to_raw_fn_ptr`）。
        if callable_constant_capturing_repr(&value.repr) {
            self.emitter.report_renderer_diagnostic(crate::naming::unsupported(
                span,
                "LLVM IR backend foundation does not support converting a capturing callable value to a C function pointer yet (requires the P2b `to_raw_fn_ptr` boundary)",
            ));
            return "ptr null".to_owned();
        }
        // 运行期才确定 code 的值（从局部变量/形参载入）：非捕获 callable 的 env
        // 恒为 null，把 `{ code, env }` 暂存到模块级槽位，再交一个 C 约定
        // trampoline 给 C 侧。trampoline 从槽位读 code，并用 `null` env 调
        // env-first thunk；若 env 非 null（捕获值绕过了常量判定）则 trap，
        // 避免静默的内存破坏。槽位/适配器按转换点独立分配，同一调用点的多个
        // 可调用实参互不覆盖；回调必须在该转换点作用域内同步触发（P2b 边界）。
        let slot = self.register_dynamic_c_fn_pointer_adapter(params, ret, span);
        let callable_ty = llvm_callable_aggregate_ty();
        let _ = writeln!(output, "  store {callable_ty} {}, ptr @{slot}", value.repr);
        format!("ptr @{slot}__c_abi")
    }

    /// P2a.1：运行期 callable → C 函数指针的槽位 + trampoline。
    ///
    /// 槽位 `@__ql_c_fn_slot_N` 存 `{ code, env }`，trampoline 以 C 约定接收
    /// 形参，读槽位里的 code 并用槽位里的 env 调用 env-first thunk（非捕获值
    /// env 为 null）；env 非 null 时走 trap，不把错误 ABI 交给 C。
    fn register_dynamic_c_fn_pointer_adapter(
        &mut self,
        params: &[Ty],
        ret: &Ty,
        span: Span,
    ) -> String {
        let slot = self.fresh_label("__ql_c_fn_slot");
        let adapter_name = format!("{slot}__c_abi");
        if self.emitter.has_callable_thunk(&adapter_name) {
            return slot;
        }
        let callable_ty = llvm_callable_aggregate_ty();
        let return_llvm_ty = self
            .emitter
            .lower_llvm_type(ret, span, "C function pointer result")
            .expect("supported C function pointer results should lower to LLVM types");
        let mut signature = String::new();
        let mut call_args = Vec::with_capacity(params.len() + 1);
        call_args.push("ptr %qlc_env".to_owned());
        for (index, param) in params.iter().enumerate() {
            let llvm_ty = self
                .emitter
                .lower_llvm_type(param, span, "C function pointer parameter")
                .expect("supported C function pointer parameters should lower to LLVM types");
            if index > 0 {
                signature.push_str(", ");
            }
            signature.push_str(&format!("{llvm_ty} %arg{index}"));
            call_args.push(format!("{llvm_ty} %arg{index}"));
        }
        let call_args = call_args.join(", ");
        let invoke = if return_llvm_ty == "void" {
            format!("invoke:\n  call void %qlc_code({call_args})\n  ret void\n")
        } else {
            format!(
                "invoke:\n  %qlc_result = call {return_llvm_ty} %qlc_code({call_args})\n  ret {return_llvm_ty} %qlc_result\n"
            )
        };
        let definition = format!(
            "@{slot} = internal global {callable_ty} zeroinitializer

define internal {return_llvm_ty} @{adapter_name}({signature}) {{\nentry:\n  %qlc_pair = load {callable_ty}, ptr @{slot}\n  %qlc_code = extractvalue {callable_ty} %qlc_pair, 0\n  %qlc_env = extractvalue {callable_ty} %qlc_pair, 1\n  %qlc_is_null = icmp eq ptr %qlc_env, null\n  br i1 %qlc_is_null, label %invoke, label %trap\n{invoke}trap:\n  call void @llvm.trap()\n  unreachable\n}}\n"
        );
        self.emitter
            .register_callable_thunk(&adapter_name, definition);
        slot
    }

    /// C 约定的 callable 适配器：`C 形参签名 -> env-first thunk(null env, 形参)`。
    fn register_c_fn_pointer_adapter(
        &mut self,
        code_symbol: &str,
        params: &[Ty],
        ret: &Ty,
        span: Span,
    ) -> String {
        let adapter_name = format!("{code_symbol}__c_abi");
        if self.emitter.has_callable_thunk(&adapter_name) {
            return adapter_name;
        }
        let return_llvm_ty = self
            .emitter
            .lower_llvm_type(ret, span, "C function pointer result")
            .expect("supported C function pointer results should lower to LLVM types");
        let mut signature = String::new();
        let mut call_args = Vec::with_capacity(params.len() + 1);
        call_args.push("ptr null".to_owned());
        for (index, param) in params.iter().enumerate() {
            let llvm_ty = self
                .emitter
                .lower_llvm_type(param, span, "C function pointer parameter")
                .expect("supported C function pointer parameters should lower to LLVM types");
            if index > 0 {
                signature.push_str(", ");
            }
            signature.push_str(&format!("{llvm_ty} %arg{index}"));
            call_args.push(format!("{llvm_ty} %arg{index}"));
        }
        let call_args = call_args.join(", ");
        let adapter_body = if return_llvm_ty == "void" {
            format!("  call void @{code_symbol}({call_args})\n  ret void\n")
        } else {
            format!(
                "  %result = call {return_llvm_ty} @{code_symbol}({call_args})\n  ret {return_llvm_ty} %result\n"
            )
        };
        let definition = format!(
            "define linkonce_odr {return_llvm_ty} @{adapter_name}({signature}) {{\nentry:\n{adapter_body}}}\n"
        );
        self.emitter
            .register_callable_thunk(&adapter_name, definition);
        adapter_name
    }

    fn render_loaded_pointer_value(
        &mut self,
        output: &mut String,
        ptr: String,
        ty: Ty,
        span: Span,
    ) -> LoweredValue {
        if is_void_ty(&ty) {
            return LoweredValue {
                ty,
                llvm_ty: "void".to_owned(),
                repr: "void".to_owned(),
            };
        }

        let llvm_ty = self
            .emitter
            .lower_llvm_type(&ty, span, "operand type")
            .expect("prepared operand types should already be supported");
        let temp = self.fresh_temp();
        let _ = writeln!(output, "  {temp} = load {llvm_ty}, ptr {ptr}");
        LoweredValue {
            ty,
            llvm_ty,
            repr: temp,
        }
    }

    fn render_place_operand(
        &mut self,
        output: &mut String,
        place: &Place,
        span: Span,
    ) -> LoweredValue {
        if place.projections.is_empty()
            && self.prepared.async_task_handles.contains_key(&place.base)
        {
            let temp = self.fresh_temp();
            let _ = writeln!(
                output,
                "  {temp} = load ptr, ptr {}",
                llvm_slot_name(self.body, place.base)
            );
            return LoweredValue {
                ty: Ty::Unknown,
                llvm_ty: "ptr".to_owned(),
                repr: temp,
            };
        }

        let (ptr, ty) = self.render_place_pointer(output, place, span);
        if is_void_ty(&ty) {
            return LoweredValue {
                ty,
                llvm_ty: "void".to_owned(),
                repr: "void".to_owned(),
            };
        }

        self.render_loaded_pointer_value(output, ptr, ty, span)
    }

    fn prepared_place_type(&self, place: &Place, span: Span) -> Option<Ty> {
        let mut diagnostics = Vec::new();
        let ty = self.emitter.infer_place_type(
            self.body,
            place,
            &self.prepared.local_types,
            &self.prepared.async_task_handles,
            &mut diagnostics,
            span,
        );
        assert!(
            diagnostics.is_empty(),
            "prepared place at {span:?} should have a resolved type without diagnostics: {diagnostics:?}"
        );
        ty
    }

    /// Slot of the receiver local when the current method takes its receiver by
    /// reference.
    fn receiver_pointer_slot(&self, local: mir::LocalId) -> Option<String> {
        let param = self.prepared.signature.params.first()?;
        if !param.by_reference {
            return None;
        }
        matches!(self.body.local(local).origin, LocalOrigin::Receiver)
            .then(|| llvm_slot_name(self.body, local))
    }

    /// Address operand of `local`: a stack slot, or the module global that
    /// backs a `static` with storage.
    fn place_name(&self, local: mir::LocalId) -> String {
        llvm_place_name(self.emitter.input.module_name, self.body, local)
    }

    /// Pointer a store into `place` must target: by-reference receivers and
    /// projected places resolve through `render_place_pointer`, while plain local
    /// slots keep their address.
    fn store_target_pointer(&mut self, output: &mut String, place: &Place, span: Span) -> String {
        if place.projections.is_empty() {
            if let Some(slot) = self.receiver_pointer_slot(place.base) {
                let ptr = self.fresh_temp();
                let _ = writeln!(output, "  {ptr} = load ptr, ptr {slot}");
                return ptr;
            }
            return self.place_name(place.base);
        }
        self.render_place_pointer(output, place, span).0
    }

    fn render_place_pointer(
        &mut self,
        output: &mut String,
        place: &Place,
        span: Span,
    ) -> (String, Ty) {
        let place = self.canonical_task_handle_alias_place(place);
        let mut current_ptr = if let Some(slot) = self.receiver_pointer_slot(place.base) {
            // A by-reference receiver receives a pointer to the caller's place,
            // so every read and write of the receiver projects through that
            // pointer.
            let ptr = self.fresh_temp();
            let _ = writeln!(output, "  {ptr} = load ptr, ptr {slot}");
            ptr
        } else {
            self.place_name(place.base)
        };
        let mut current_ty = self
            .prepared
            .local_types
            .get(&place.base)
            .cloned()
            .unwrap_or_else(|| panic!("prepared place at {span:?} should have a type"));

        for projection in &place.projections {
            // Project through the slot pointer directly so nested struct/tuple/array reads all
            // reuse one lowering path and we do not have to materialize intermediate aggregates.
            let aggregate_llvm_ty = self
                .emitter
                .lower_llvm_type(&current_ty, span, "projection base type")
                .unwrap_or_else(|_| {
                    panic!("prepared projection base at {span:?} should have a lowered LLVM type")
                });
            let step = self
                .emitter
                .resolve_projection_step(&current_ty, projection, span)
                .unwrap_or_else(|_| {
                    panic!("prepared projection at {span:?} should have a supported place type")
                });

            match (projection, &step) {
                (mir::ProjectionElem::Field(_), ResolvedProjectionStep::Field { index, .. })
                | (
                    mir::ProjectionElem::TupleIndex(_),
                    ResolvedProjectionStep::TupleIndex { index, .. },
                )
                | (
                    mir::ProjectionElem::Index(_),
                    ResolvedProjectionStep::TupleIndex { index, .. },
                ) => {
                    let next = self.fresh_temp();
                    let _ = writeln!(
                        output,
                        "  {next} = getelementptr inbounds {aggregate_llvm_ty}, ptr {current_ptr}, i32 0, i32 {index}"
                    );
                    current_ptr = next;
                }
                (mir::ProjectionElem::Index(index), ResolvedProjectionStep::ArrayIndex { .. }) => {
                    let rendered_index = self.render_operand(output, index, span);
                    assert!(
                        rendered_index
                            .ty
                            .compatible_with(&Ty::Builtin(BuiltinType::Int)),
                        "prepared array index at {span:?} should have type Int"
                    );
                    // A fixed-length array with a runtime index is bounds-checked before the
                    // address is formed: Qlang is default-safe, so reading or writing past the
                    // end aborts through `llvm.trap` instead of touching foreign memory.
                    // A literal index is already rejected by type checking when it is out of
                    // bounds, so its lowering stays exactly as before (and keeps `inbounds`).
                    let checked = self.render_array_index_bounds_check(
                        output,
                        &current_ty,
                        matches!(&**index, Operand::Constant(Constant::Integer { .. })),
                        &rendered_index,
                    );
                    let next = self.fresh_temp();
                    let inbounds = if checked { "" } else { "inbounds " };
                    let _ = writeln!(
                        output,
                        "  {next} = getelementptr {inbounds}{aggregate_llvm_ty}, ptr {current_ptr}, i64 0, {} {}",
                        rendered_index.llvm_ty, rendered_index.repr
                    );
                    current_ptr = next;
                }
                (mir::ProjectionElem::Index(index), ResolvedProjectionStep::StringByte { .. }) => {
                    // The projection's value is one widened byte, not an address into the
                    // aggregate, so materialize it in an `i64` slot the remaining
                    // projections and the load can point at.
                    let rendered_index = self.render_operand(output, index, span);
                    assert!(
                        rendered_index
                            .ty
                            .compatible_with(&Ty::Builtin(BuiltinType::Int)),
                        "prepared string index at {span:?} should have type Int"
                    );
                    // A `String` learns its length at run time, so every byte projection is
                    // bounds-checked against the loaded length: reading past the buffer
                    // aborts through `llvm.trap` instead of touching foreign memory. It
                    // reuses the same guard a fixed-array index uses. A constant index is
                    // checked too, because type checking cannot reject one without knowing
                    // the length.
                    let len_ptr = self.fresh_temp();
                    let _ = writeln!(
                        output,
                        "  {len_ptr} = getelementptr inbounds {aggregate_llvm_ty}, ptr {current_ptr}, i32 0, i32 1"
                    );
                    let len_value = self.fresh_temp();
                    let _ = writeln!(output, "  {len_value} = load i64, ptr {len_ptr}");
                    let checked = self.render_bounds_guard(output, &rendered_index, &len_value);
                    assert!(
                        checked,
                        "a string index at {span:?} should lower to an integer bound"
                    );
                    let data_ptr_ptr = self.fresh_temp();
                    let _ = writeln!(
                        output,
                        "  {data_ptr_ptr} = getelementptr inbounds {aggregate_llvm_ty}, ptr {current_ptr}, i32 0, i32 0"
                    );
                    let data_ptr = self.fresh_temp();
                    let _ = writeln!(output, "  {data_ptr} = load ptr, ptr {data_ptr_ptr}");
                    let byte_ptr = self.fresh_temp();
                    let _ = writeln!(
                        output,
                        "  {byte_ptr} = getelementptr i8, ptr {data_ptr}, {} {}",
                        rendered_index.llvm_ty, rendered_index.repr
                    );
                    let byte = self.fresh_temp();
                    let _ = writeln!(output, "  {byte} = load i8, ptr {byte_ptr}");
                    let widened = self.fresh_temp();
                    let _ = writeln!(output, "  {widened} = zext i8 {byte} to i64");
                    let slot = self.fresh_temp();
                    let _ = writeln!(output, "  {slot} = alloca i64");
                    let _ = writeln!(output, "  store i64 {widened}, ptr {slot}");
                    current_ptr = slot;
                }
                (mir::ProjectionElem::Deref, ResolvedProjectionStep::PointerDeref { .. }) => {
                    // The place slot holds the raw pointer value, so loading it yields the
                    // address the remaining projections (and the store) apply to.
                    let next = self.fresh_temp();
                    let _ = writeln!(output, "  {next} = load ptr, ptr {current_ptr}");
                    current_ptr = next;
                }
                _ => {
                    panic!("prepared projection at {span:?} should lower through a matching step")
                }
            }

            current_ty = step.output_ty();
        }

        (current_ptr, current_ty)
    }

    fn canonical_task_handle_alias_place(&self, place: &Place) -> Place {
        let mut canonical = place.clone();
        while let Some(source_place) = self.prepared.task_handle_place_aliases.get(&canonical.base)
        {
            let mut projections = source_place.projections.clone();
            projections.extend(canonical.projections);
            canonical = Place {
                base: source_place.base,
                projections,
            };
        }
        canonical
    }

    fn fresh_temp(&mut self) -> String {
        let index = self.next_temp;
        self.next_temp += 1;
        format!("%t{index}")
    }

    fn fresh_label(&mut self, prefix: &str) -> String {
        let index = self.next_temp;
        self.next_temp += 1;
        format!("{prefix}_{index}")
    }

    pub(crate) fn render_for_loop_iterable_initialization(
        &mut self,
        output: &mut String,
        block_id: mir::BasicBlockId,
        loop_lowering: &SupportedForLoopLowering,
    ) {
        let span = self.body.block(block_id).terminator.span;
        match &loop_lowering.iterable_root {
            SupportedForLoopIterableRoot::Item(item_id) => {
                let rendered = self.render_for_loop_item_root_value(output, *item_id, span);
                let _ = writeln!(
                    output,
                    "  store {} {}, ptr {}",
                    rendered.llvm_ty,
                    rendered.repr,
                    for_iterable_slot_name(block_id)
                );
            }
            SupportedForLoopIterableRoot::Constant(constant) => {
                let rendered =
                    self.render_operand(output, &Operand::Constant(constant.clone()), span);
                let _ = writeln!(
                    output,
                    "  store {} {}, ptr {}",
                    rendered.llvm_ty,
                    rendered.repr,
                    for_iterable_slot_name(block_id)
                );
            }
            SupportedForLoopIterableRoot::Place(_) => {}
        }
        if !matches!(
            loop_lowering.iterable_kind,
            SupportedForLoopIterableKind::String
        ) {
            return;
        }
        // A `String` length is a value. `Item`/`Constant` roots are fixed and are read
        // once here; a `Place` root is not, because its binding is stored by its own
        // block and may be reassigned, so the loop header projects it every iteration.
        if matches!(
            loop_lowering.iterable_root,
            SupportedForLoopIterableRoot::Place(_)
        ) {
            return;
        }
        let (iterable_ptr, _) =
            self.render_for_loop_iterable_pointer(output, block_id, loop_lowering, span);
        let len_ptr = self.fresh_temp();
        let _ = writeln!(
            output,
            "  {len_ptr} = getelementptr inbounds {llvm_string}, ptr {iterable_ptr}, i32 0, i32 1",
            llvm_string = llvm_string_aggregate_ty()
        );
        let len = self.fresh_temp();
        let _ = writeln!(output, "  {len} = load i64, ptr {len_ptr}");
        let _ = writeln!(
            output,
            "  store i64 {len}, ptr {}",
            for_await_len_slot_name(block_id)
        );
    }

    fn render_for_loop_item_root_value(
        &mut self,
        output: &mut String,
        item_id: ItemId,
        span: Span,
    ) -> LoweredValue {
        let Some((value_expr, ty)) = runtime_task_iterable_item_value(
            self.emitter.input.hir,
            self.emitter.input.resolution,
            item_id,
        ) else {
            return self.render_item_constant(output, item_id, span);
        };
        self.render_cleanup_value_expr(output, value_expr, &ty, span)
    }

    fn render_for_loop_iterable_pointer(
        &mut self,
        output: &mut String,
        block_id: mir::BasicBlockId,
        loop_lowering: &SupportedForLoopLowering,
        span: Span,
    ) -> (String, Ty) {
        match &loop_lowering.iterable_root {
            SupportedForLoopIterableRoot::Place(place) => {
                self.render_place_pointer(output, place, span)
            }
            SupportedForLoopIterableRoot::Item(item_id) => (
                for_iterable_slot_name(block_id),
                const_or_static_item_type(
                    self.emitter.input.hir,
                    self.emitter.input.resolution,
                    *item_id,
                )
                .unwrap_or_else(|| {
                    panic!(
                        "prepared `for` lowering at {span:?} should only materialize const/static iterable roots"
                    )
                }),
            ),
            SupportedForLoopIterableRoot::Constant(_) => (
                for_iterable_slot_name(block_id),
                Ty::Builtin(BuiltinType::String),
            ),
        }
    }

    pub(crate) fn render_for_await_setup_block(
        &mut self,
        output: &mut String,
        block_id: mir::BasicBlockId,
        loop_lowering: &SupportedForLoopLowering,
    ) {
        let span = self.body.block(block_id).terminator.span;
        let _ = writeln!(output, "{}:", for_await_setup_block_name(block_id));
        let index = self.fresh_temp();
        let _ = writeln!(
            output,
            "  {index} = load i64, ptr {}",
            for_await_index_slot_name(block_id)
        );
        let (iterable_ptr, iterable_ty) =
            self.render_for_loop_iterable_pointer(output, block_id, loop_lowering, span);
        let iterable_llvm_ty = self
            .emitter
            .lower_llvm_type(&iterable_ty, span, "for-await iterable type")
            .expect("prepared for-await iterable should have a lowered LLVM type");
        let element_llvm_ty = self
            .emitter
            .lower_llvm_type(&loop_lowering.element_ty, span, "for-await item type")
            .expect("prepared for-await item should have a lowered LLVM type");

        match loop_lowering.iterable_kind {
            SupportedForLoopIterableKind::Array => {
                let element_ptr = self.fresh_temp();
                let _ = writeln!(
                    output,
                    "  {element_ptr} = getelementptr inbounds {iterable_llvm_ty}, ptr {iterable_ptr}, i64 0, i64 {index}"
                );
                let element = self.fresh_temp();
                let _ = writeln!(
                    output,
                    "  {element} = load {element_llvm_ty}, ptr {element_ptr}"
                );
                self.render_loaded_for_loop_item(
                    output,
                    loop_lowering,
                    &element_llvm_ty,
                    &element,
                    span,
                );
            }
            SupportedForLoopIterableKind::String => {
                // A `String` is `{ ptr, i64 }`: the projection takes the data
                // pointer, indexes one byte, and widens it to the `Int` item.
                let data_ptr_ptr = self.fresh_temp();
                let _ = writeln!(
                    output,
                    "  {data_ptr_ptr} = getelementptr inbounds {iterable_llvm_ty}, ptr {iterable_ptr}, i32 0, i32 0"
                );
                let data_ptr = self.fresh_temp();
                let _ = writeln!(output, "  {data_ptr} = load ptr, ptr {data_ptr_ptr}");
                let byte_ptr = self.fresh_temp();
                let _ = writeln!(
                    output,
                    "  {byte_ptr} = getelementptr inbounds i8, ptr {data_ptr}, i64 {index}"
                );
                let byte = self.fresh_temp();
                let _ = writeln!(output, "  {byte} = load i8, ptr {byte_ptr}");
                let element = self.fresh_temp();
                let _ = writeln!(output, "  {element} = zext i8 {byte} to {element_llvm_ty}");
                self.render_loaded_for_loop_item(
                    output,
                    loop_lowering,
                    &element_llvm_ty,
                    &element,
                    span,
                );
            }
            SupportedForLoopIterableKind::Tuple => {
                if loop_lowering.iterable_len == 1 {
                    let _ = writeln!(
                        output,
                        "  br label %{}",
                        for_await_tuple_item_block_name(block_id, 0)
                    );
                } else {
                    let compare = self.fresh_temp();
                    let _ = writeln!(output, "  {compare} = icmp eq i64 {index}, 0");
                    let _ = writeln!(
                        output,
                        "  br i1 {compare}, label %{}, label %{}",
                        for_await_tuple_item_block_name(block_id, 0),
                        for_await_tuple_check_block_name(block_id, 1)
                    );
                }

                for item_index in 1..loop_lowering.iterable_len {
                    let _ = writeln!(
                        output,
                        "{}:",
                        for_await_tuple_check_block_name(block_id, item_index)
                    );
                    if item_index + 1 < loop_lowering.iterable_len {
                        let compare = self.fresh_temp();
                        let _ = writeln!(output, "  {compare} = icmp eq i64 {index}, {item_index}");
                        let _ = writeln!(
                            output,
                            "  br i1 {compare}, label %{}, label %{}",
                            for_await_tuple_item_block_name(block_id, item_index),
                            for_await_tuple_check_block_name(block_id, item_index + 1)
                        );
                    } else {
                        let _ = writeln!(
                            output,
                            "  br label %{}",
                            for_await_tuple_item_block_name(block_id, item_index)
                        );
                    }
                }

                for item_index in 0..loop_lowering.iterable_len {
                    let _ = writeln!(
                        output,
                        "{}:",
                        for_await_tuple_item_block_name(block_id, item_index)
                    );
                    let element_ptr = self.fresh_temp();
                    let _ = writeln!(
                        output,
                        "  {element_ptr} = getelementptr inbounds {iterable_llvm_ty}, ptr {iterable_ptr}, i32 0, i32 {item_index}"
                    );
                    let element = self.fresh_temp();
                    let _ = writeln!(
                        output,
                        "  {element} = load {element_llvm_ty}, ptr {element_ptr}"
                    );
                    self.render_loaded_for_loop_item(
                        output,
                        loop_lowering,
                        &element_llvm_ty,
                        &element,
                        span,
                    );
                }
            }
        }
    }

    fn render_loaded_for_loop_item(
        &mut self,
        output: &mut String,
        loop_lowering: &SupportedForLoopLowering,
        element_llvm_ty: &str,
        element: &str,
        span: Span,
    ) {
        if loop_lowering.auto_await_task_elements {
            let await_hook = self
                .emitter
                .runtime_hook_signature(RuntimeHook::TaskAwait)
                .expect("prepared for-await task element lowering should require the task-await runtime hook");
            let release_hook = self
                .emitter
                .runtime_hook_signature(RuntimeHook::TaskResultRelease)
                .expect("prepared for-await task element lowering should require the task-result-release runtime hook");
            let result_layout = self
                .emitter
                .build_async_task_result_layout(&loop_lowering.item_ty, span)
                .expect(
                    "prepared for-await task element should have a supported async result layout",
                );
            let result_ptr = self.fresh_temp();
            let _ = writeln!(
                output,
                "  {result_ptr} = call {} @{}({element_llvm_ty} {element})",
                await_hook.return_type.llvm_ir(),
                await_hook.hook.symbol_name(),
            );
            match result_layout {
                AsyncTaskResultLayout::Void => {
                    let _ = writeln!(
                        output,
                        "  call {} @{}(ptr {result_ptr})",
                        release_hook.return_type.llvm_ir(),
                        release_hook.hook.symbol_name()
                    );
                }
                AsyncTaskResultLayout::Loadable { llvm_ty, .. } => {
                    let awaited = self.fresh_temp();
                    let _ = writeln!(output, "  {awaited} = load {llvm_ty}, ptr {result_ptr}");
                    let _ = writeln!(
                        output,
                        "  call {} @{}(ptr {result_ptr})",
                        release_hook.return_type.llvm_ir(),
                        release_hook.hook.symbol_name()
                    );
                    let _ = writeln!(
                        output,
                        "  store {llvm_ty} {awaited}, ptr {}",
                        llvm_slot_name(self.body, loop_lowering.item_local)
                    );
                }
            }
        } else if !is_void_ty(&loop_lowering.item_ty) {
            let _ = writeln!(
                output,
                "  store {element_llvm_ty} {element}, ptr {}",
                llvm_slot_name(self.body, loop_lowering.item_local)
            );
        }
        let _ = writeln!(
            output,
            "  br label %bb{}",
            loop_lowering.body_target.index()
        );
    }
}

/// P2a：从 callable 常量 repr 里抽出 thunk（code）符号。
///
/// callable 常量的固定形态是 `{ ptr @sym, ptr null }`；运行期值不是这个形态，
/// 返回 `None`，调用点退化成抽 code 字段（见
/// `FunctionRenderer::render_c_fn_pointer_argument`）。
fn callable_constant_capturing_repr(repr: &str) -> bool {
    repr.starts_with("{ ptr @") && !repr.ends_with(", ptr null }")
}

fn callable_constant_code_symbol(repr: &str) -> Option<String> {
    let rest = repr.strip_prefix("{ ptr @")?;
    let (symbol, tail) = rest.split_once(", ptr ")?;
    if tail == "null }" && !symbol.is_empty() {
        Some(symbol.to_owned())
    } else {
        None
    }
}
