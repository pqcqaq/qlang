//! Match 与 match-arm guard 的 lowering 实现（自 `renderer` 的 `FunctionRenderer` 拆出）。
//!
//! 纯搬运：`render_guard_*` 布尔 guard 表达式 lowering、guard 调用/边界 lowering，
//! 以及发出这些 guard 的 match 臂 lowering（`render_cleanup_*match*` 家族）。
//! 边界按当前代码结构（guard 路径与其调用的 match 臂路径）判定，公共 API 与行为不变。

use ql_ast::{BinaryOp, UnaryOp};
use ql_hir::{self as hir};
use ql_hir::{FunctionRef, ItemId, ItemKind, PatternKind};
use ql_mir::{self as mir};
use ql_mir::{Constant, Operand, Place};
use ql_resolve::{BuiltinType, ValueResolution};
use ql_span::Span;
use ql_typeck::Ty;
use std::collections::HashMap;
use std::fmt::Write;

use crate::analysis::{
    GuardScalarKind, callable_elided_block_tail_expr,
    cleanup_bound_capturing_closure_value_for_expr, guard_call_arg_expr,
    guard_direct_callee_function, guard_expr_place_with_ty, guard_literal_bool, guard_literal_int,
    guard_scalar_kind_for_ty, local_item_for_import_binding, mir_local_for_hir_local,
    ordered_guard_call_args, pattern_kind, supported_bool_match_pattern,
    supported_cleanup_bool_match_pattern, supported_cleanup_integer_match_pattern,
    supported_cleanup_string_match_pattern,
    supported_direct_local_capturing_closure_callee_closure,
};
use crate::layout::{LoweredValue, ResolvedProjectionStep, closure_llvm_name};
use crate::literals::llvm_integer_literal;
use crate::naming::{compare_opcode, is_void_ty, llvm_slot_name};
use crate::shapes::{
    CleanupCapturingClosureBindingValue, CleanupIntegerCapturingClosureMatchArm, GuardBindingValue,
    SupportedBoolMatchPattern, SupportedCleanupSharedLocalMatchBinding,
    SupportedIntegerMatchPattern, SupportedStringMatchPattern, known_array_len,
};

use super::FunctionRenderer;

impl<'a, 'b> FunctionRenderer<'a, 'b> {
    pub(super) fn render_cleanup_shared_local_match_capturing_closure_binding(
        &mut self,
        output: &mut String,
        binding: &SupportedCleanupSharedLocalMatchBinding,
        span: Span,
    ) -> CleanupCapturingClosureBindingValue {
        match binding {
            SupportedCleanupSharedLocalMatchBinding::Tagged {
                expr_id, closures, ..
            } => {
                let tag_ty = Ty::Builtin(BuiltinType::Int);
                let tag_llvm_ty = self
                    .emitter
                    .lower_llvm_type(&tag_ty, span, "cleanup match tag")
                    .expect("supported cleanup lowering should lower cleanup match tags");
                let tag_slot = self.fresh_temp();
                let _ = writeln!(output, "  {tag_slot} = alloca {tag_llvm_ty}");
                let hir::ExprKind::Match { value, arms } =
                    &self.emitter.input.hir.expr(*expr_id).kind
                else {
                    panic!(
                        "supported cleanup lowering at {span:?} should preserve tagged match binding shape"
                    )
                };
                self.render_cleanup_capturing_closure_binding_match_expr(
                    output,
                    *value,
                    arms,
                    span,
                    Some(&tag_slot),
                );
                let tag = self.render_loaded_pointer_value(output, tag_slot, tag_ty, span);
                CleanupCapturingClosureBindingValue::TaggedMatch {
                    tag: Some(tag),
                    closures: closures.clone(),
                }
            }
            SupportedCleanupSharedLocalMatchBinding::Bool {
                expr_id,
                true_closure,
                false_closure,
                ..
            } => {
                let hir::ExprKind::Match { value, arms } =
                    &self.emitter.input.hir.expr(*expr_id).kind
                else {
                    panic!(
                        "supported cleanup lowering at {span:?} should preserve bool match binding shape"
                    )
                };
                let scrutinee = self.render_cleanup_value_expr(
                    output,
                    *value,
                    &Ty::Builtin(BuiltinType::Bool),
                    span,
                );
                self.render_cleanup_capturing_closure_binding_bool_match_expr(
                    output,
                    scrutinee.clone(),
                    arms,
                    span,
                    None,
                );
                CleanupCapturingClosureBindingValue::BoolMatch {
                    scrutinee: Some(scrutinee),
                    true_closure: *true_closure,
                    false_closure: *false_closure,
                }
            }
            SupportedCleanupSharedLocalMatchBinding::Integer {
                expr_id,
                arms,
                fallback_closure,
                ..
            } => {
                let hir::ExprKind::Match {
                    value,
                    arms: match_arms,
                } = &self.emitter.input.hir.expr(*expr_id).kind
                else {
                    panic!(
                        "supported cleanup lowering at {span:?} should preserve integer match binding shape"
                    )
                };
                let scrutinee = self.render_cleanup_value_expr(
                    output,
                    *value,
                    &Ty::Builtin(BuiltinType::Int),
                    span,
                );
                self.render_cleanup_capturing_closure_binding_integer_match_expr(
                    output,
                    scrutinee.clone(),
                    match_arms,
                    span,
                    None,
                );
                CleanupCapturingClosureBindingValue::IntegerMatch {
                    scrutinee: Some(scrutinee),
                    arms: arms.clone(),
                    fallback_closure: *fallback_closure,
                }
            }
        }
    }

    pub(super) fn render_cleanup_capturing_closure_binding_match_expr(
        &mut self,
        output: &mut String,
        value_expr: hir::ExprId,
        arms: &[hir::MatchArm],
        span: Span,
        match_tag_slot: Option<&str>,
    ) {
        let Some(scrutinee_ty) = self.emitter.input.typeck.expr_ty(value_expr) else {
            panic!(
                "supported cleanup lowering at {span:?} should type-check cleanup binding matches"
            )
        };

        if scrutinee_ty.is_bool() {
            let scrutinee = self.render_cleanup_value_expr(
                output,
                value_expr,
                &Ty::Builtin(BuiltinType::Bool),
                span,
            );
            self.render_cleanup_capturing_closure_binding_bool_match_expr(
                output,
                scrutinee,
                arms,
                span,
                match_tag_slot,
            );
            return;
        }

        if scrutinee_ty.compatible_with(&Ty::Builtin(BuiltinType::Int)) {
            let scrutinee = self.render_cleanup_value_expr(
                output,
                value_expr,
                &Ty::Builtin(BuiltinType::Int),
                span,
            );
            self.render_cleanup_capturing_closure_binding_integer_match_expr(
                output,
                scrutinee,
                arms,
                span,
                match_tag_slot,
            );
            return;
        }

        let scrutinee = self.render_cleanup_value_expr(output, value_expr, scrutinee_ty, span);
        self.render_cleanup_capturing_closure_binding_guard_only_match_expr(
            output,
            scrutinee,
            arms,
            span,
            match_tag_slot,
        );
    }

    fn render_cleanup_capturing_closure_binding_bool_match_expr(
        &mut self,
        output: &mut String,
        scrutinee: LoweredValue,
        arms: &[hir::MatchArm],
        span: Span,
        match_tag_slot: Option<&str>,
    ) {
        let end_label = self.fresh_label("cleanup_match_end");

        for (index, arm) in arms.iter().enumerate() {
            let pattern = supported_cleanup_bool_match_pattern(
                self.emitter.input.hir,
                self.emitter.input.resolution,
                arm.pattern,
            )
            .unwrap_or_else(|| {
                panic!(
                    "supported cleanup lowering at {span:?} should only render supported bool cleanup-match patterns"
                )
            });
            let body_label = self.fresh_label("cleanup_match_arm");
            let next_label = if index + 1 == arms.len() {
                end_label.clone()
            } else {
                self.fresh_label("cleanup_match_next")
            };

            match pattern {
                SupportedBoolMatchPattern::True | SupportedBoolMatchPattern::False => {
                    let matched_label = if arm.guard.is_some() {
                        self.fresh_label("cleanup_match_guard")
                    } else {
                        body_label.clone()
                    };
                    let condition = match pattern {
                        SupportedBoolMatchPattern::True => scrutinee.repr.clone(),
                        SupportedBoolMatchPattern::False => {
                            let temp = self.fresh_temp();
                            let _ = writeln!(
                                output,
                                "  {temp} = icmp eq {} {}, false",
                                scrutinee.llvm_ty, scrutinee.repr
                            );
                            temp
                        }
                        SupportedBoolMatchPattern::CatchAll => unreachable!(),
                    };
                    let _ = writeln!(
                        output,
                        "  br i1 {condition}, label %{matched_label}, label %{next_label}"
                    );
                    if let Some(guard) = arm.guard {
                        let _ = writeln!(output, "{matched_label}:");
                        let guard = self.render_bool_guard_expr(output, guard, span, None);
                        let _ = writeln!(
                            output,
                            "  br i1 {}, label %{body_label}, label %{next_label}",
                            guard.repr
                        );
                    }
                }
                SupportedBoolMatchPattern::CatchAll => {
                    if let Some(guard) = arm.guard {
                        let guard = self.render_bool_guard_expr(output, guard, span, None);
                        let _ = writeln!(
                            output,
                            "  br i1 {}, label %{body_label}, label %{next_label}",
                            guard.repr
                        );
                    } else {
                        let _ = writeln!(output, "  br label %{body_label}");
                    }
                }
            }

            let _ = writeln!(output, "{body_label}:");
            self.cleanup_path_open = true;
            if let Some(tag_slot) = match_tag_slot {
                let _ = writeln!(output, "  store i64 {index}, ptr {tag_slot}");
            }
            self.render_cleanup_capturing_closure_binding_expr(output, arm.body, span);
            let _ = writeln!(output, "  br label %{end_label}");

            if next_label != end_label {
                let _ = writeln!(output, "{next_label}:");
            }

            if matches!(pattern, SupportedBoolMatchPattern::CatchAll) && arm.guard.is_none() {
                break;
            }
        }

        let _ = writeln!(output, "{end_label}:");
        self.cleanup_path_open = true;
    }

    fn render_cleanup_capturing_closure_binding_integer_match_expr(
        &mut self,
        output: &mut String,
        scrutinee: LoweredValue,
        arms: &[hir::MatchArm],
        span: Span,
        match_tag_slot: Option<&str>,
    ) {
        let end_label = self.fresh_label("cleanup_match_end");

        for (index, arm) in arms.iter().enumerate() {
            let pattern = supported_cleanup_integer_match_pattern(
                self.emitter.input.hir,
                self.emitter.input.resolution,
                arm.pattern,
            )
            .unwrap_or_else(|| {
                panic!(
                    "supported cleanup lowering at {span:?} should only render supported integer cleanup-match patterns"
                )
            });
            let body_label = self.fresh_label("cleanup_match_arm");
            let next_label = if index + 1 == arms.len() {
                end_label.clone()
            } else {
                self.fresh_label("cleanup_match_next")
            };

            match &pattern {
                SupportedIntegerMatchPattern::Literal(value) => {
                    let matched_label = if arm.guard.is_some() {
                        self.fresh_label("cleanup_match_guard")
                    } else {
                        body_label.clone()
                    };
                    let condition = self.fresh_temp();
                    let _ = writeln!(
                        output,
                        "  {condition} = icmp eq {} {}, {}",
                        scrutinee.llvm_ty, scrutinee.repr, value
                    );
                    let _ = writeln!(
                        output,
                        "  br i1 {condition}, label %{matched_label}, label %{next_label}"
                    );
                    if let Some(guard) = arm.guard {
                        let _ = writeln!(output, "{matched_label}:");
                        let guard = self.render_bool_guard_expr(output, guard, span, None);
                        let _ = writeln!(
                            output,
                            "  br i1 {}, label %{body_label}, label %{next_label}",
                            guard.repr
                        );
                    }
                }
                SupportedIntegerMatchPattern::CatchAll => {
                    if let Some(guard) = arm.guard {
                        let guard = self.render_bool_guard_expr(output, guard, span, None);
                        let _ = writeln!(
                            output,
                            "  br i1 {}, label %{body_label}, label %{next_label}",
                            guard.repr
                        );
                    } else {
                        let _ = writeln!(output, "  br label %{body_label}");
                    }
                }
            }

            let _ = writeln!(output, "{body_label}:");
            self.cleanup_path_open = true;
            if let Some(tag_slot) = match_tag_slot {
                let _ = writeln!(output, "  store i64 {index}, ptr {tag_slot}");
            }
            self.render_cleanup_capturing_closure_binding_expr(output, arm.body, span);
            let _ = writeln!(output, "  br label %{end_label}");

            if next_label != end_label {
                let _ = writeln!(output, "{next_label}:");
            }

            if matches!(pattern, SupportedIntegerMatchPattern::CatchAll) && arm.guard.is_none() {
                break;
            }
        }

        let _ = writeln!(output, "{end_label}:");
        self.cleanup_path_open = true;
    }

    fn render_cleanup_capturing_closure_binding_guard_only_match_expr(
        &mut self,
        output: &mut String,
        scrutinee: LoweredValue,
        arms: &[hir::MatchArm],
        span: Span,
        match_tag_slot: Option<&str>,
    ) {
        let end_label = self.fresh_label("cleanup_match_end");

        for (index, arm) in arms.iter().enumerate() {
            let body_label = self.fresh_label("cleanup_match_arm");
            let next_label = if index + 1 == arms.len() {
                end_label.clone()
            } else {
                self.fresh_label("cleanup_match_next")
            };
            let binding_depth = self.cleanup_bindings.len();
            let closure_binding_depth = self.cleanup_capturing_closure_bindings.len();
            self.bind_cleanup_pattern(output, arm.pattern, scrutinee.clone(), span);

            if let Some(guard) = arm.guard {
                let guard = self.render_bool_guard_expr(output, guard, span, None);
                let _ = writeln!(
                    output,
                    "  br i1 {}, label %{body_label}, label %{next_label}",
                    guard.repr
                );
            } else {
                let _ = writeln!(output, "  br label %{body_label}");
            }

            let _ = writeln!(output, "{body_label}:");
            self.cleanup_path_open = true;
            if let Some(tag_slot) = match_tag_slot {
                let _ = writeln!(output, "  store i64 {index}, ptr {tag_slot}");
            }
            self.render_cleanup_capturing_closure_binding_expr(output, arm.body, span);
            let _ = writeln!(output, "  br label %{end_label}");

            self.cleanup_bindings.truncate(binding_depth);
            self.cleanup_capturing_closure_bindings
                .truncate(closure_binding_depth);

            if next_label != end_label {
                let _ = writeln!(output, "{next_label}:");
            }

            if arm.guard.is_none() {
                break;
            }
        }

        let _ = writeln!(output, "{end_label}:");
        self.cleanup_path_open = true;
    }

    pub(super) fn render_cleanup_match_expr(
        &mut self,
        output: &mut String,
        value_expr: hir::ExprId,
        arms: &[hir::MatchArm],
        span: Span,
    ) {
        let Some(scrutinee_ty) = self.emitter.input.typeck.expr_ty(value_expr) else {
            panic!("supported cleanup lowering at {span:?} should type-check cleanup matches")
        };

        if scrutinee_ty.is_bool() {
            let scrutinee = self.render_cleanup_value_expr(
                output,
                value_expr,
                &Ty::Builtin(BuiltinType::Bool),
                span,
            );
            self.render_cleanup_bool_match_expr(output, scrutinee, arms, span);
            return;
        }

        if scrutinee_ty.compatible_with(&Ty::Builtin(BuiltinType::Int)) {
            let scrutinee = self.render_cleanup_value_expr(
                output,
                value_expr,
                &Ty::Builtin(BuiltinType::Int),
                span,
            );
            self.render_cleanup_integer_match_expr(output, scrutinee, arms, span);
            return;
        }

        if scrutinee_ty.compatible_with(&Ty::Builtin(BuiltinType::String)) {
            let scrutinee = self.render_cleanup_value_expr(
                output,
                value_expr,
                &Ty::Builtin(BuiltinType::String),
                span,
            );
            self.render_cleanup_string_match_expr(output, scrutinee, arms, span);
            return;
        }

        let scrutinee = self.render_cleanup_value_expr(output, value_expr, scrutinee_ty, span);
        self.render_cleanup_guard_only_match_expr(output, scrutinee, arms, span);
    }

    fn render_cleanup_guard_only_match_expr(
        &mut self,
        output: &mut String,
        scrutinee: LoweredValue,
        arms: &[hir::MatchArm],
        span: Span,
    ) {
        let end_label = self.fresh_label("cleanup_match_end");

        for (index, arm) in arms.iter().enumerate() {
            let body_label = self.fresh_label("cleanup_match_arm");
            let next_label = if index + 1 == arms.len() {
                end_label.clone()
            } else {
                self.fresh_label("cleanup_match_next")
            };
            let binding_depth = self.cleanup_bindings.len();
            let closure_binding_depth = self.cleanup_capturing_closure_bindings.len();
            self.bind_cleanup_pattern(output, arm.pattern, scrutinee.clone(), span);

            if let Some(guard) = arm.guard {
                let guard = self.render_bool_guard_expr(output, guard, span, None);
                let _ = writeln!(
                    output,
                    "  br i1 {}, label %{body_label}, label %{next_label}",
                    guard.repr
                );
            } else {
                let _ = writeln!(output, "  br label %{body_label}");
            }

            let _ = writeln!(output, "{body_label}:");
            self.cleanup_path_open = true;
            self.render_cleanup_expr(output, arm.body, span);
            if self.cleanup_path_open {
                let _ = writeln!(output, "  br label %{end_label}");
            }

            self.cleanup_bindings.truncate(binding_depth);
            self.cleanup_capturing_closure_bindings
                .truncate(closure_binding_depth);

            if next_label != end_label {
                let _ = writeln!(output, "{next_label}:");
            }

            if arm.guard.is_none() {
                break;
            }
        }

        let _ = writeln!(output, "{end_label}:");
        self.cleanup_path_open = true;
    }

    fn render_cleanup_value_guard_only_match_expr(
        &mut self,
        output: &mut String,
        scrutinee: LoweredValue,
        arms: &[hir::MatchArm],
        expected_ty: &Ty,
        span: Span,
    ) -> LoweredValue {
        let result_llvm_ty = self
            .emitter
            .lower_llvm_type(expected_ty, span, "cleanup match value")
            .expect("supported cleanup lowering should lower cleanup match values");
        let result_slot = self.fresh_temp();
        let end_label = self.fresh_label("cleanup_match_end");
        let _ = writeln!(output, "  {result_slot} = alloca {result_llvm_ty}");

        for (index, arm) in arms.iter().enumerate() {
            let body_label = self.fresh_label("cleanup_match_arm");
            let next_label = if index + 1 == arms.len() {
                end_label.clone()
            } else {
                self.fresh_label("cleanup_match_next")
            };
            let binding_depth = self.cleanup_bindings.len();
            let closure_binding_depth = self.cleanup_capturing_closure_bindings.len();
            self.bind_cleanup_pattern(output, arm.pattern, scrutinee.clone(), span);

            if let Some(guard) = arm.guard {
                let guard = self.render_bool_guard_expr(output, guard, span, None);
                let _ = writeln!(
                    output,
                    "  br i1 {}, label %{body_label}, label %{next_label}",
                    guard.repr
                );
            } else {
                let _ = writeln!(output, "  br label %{body_label}");
            }

            let _ = writeln!(output, "{body_label}:");
            let arm_value = self.render_cleanup_value_expr(output, arm.body, expected_ty, span);
            let _ = writeln!(
                output,
                "  store {} {}, ptr {result_slot}",
                arm_value.llvm_ty, arm_value.repr
            );
            let _ = writeln!(output, "  br label %{end_label}");

            self.cleanup_bindings.truncate(binding_depth);
            self.cleanup_capturing_closure_bindings
                .truncate(closure_binding_depth);

            if next_label != end_label {
                let _ = writeln!(output, "{next_label}:");
            }

            if arm.guard.is_none() {
                break;
            }
        }

        let _ = writeln!(output, "{end_label}:");
        self.cleanup_path_open = true;
        self.render_loaded_pointer_value(output, result_slot, expected_ty.clone(), span)
    }

    pub(super) fn render_cleanup_value_match_expr(
        &mut self,
        output: &mut String,
        value_expr: hir::ExprId,
        arms: &[hir::MatchArm],
        expected_ty: &Ty,
        span: Span,
    ) -> LoweredValue {
        let Some(scrutinee_ty) = self.emitter.input.typeck.expr_ty(value_expr) else {
            panic!("supported cleanup lowering at {span:?} should type-check cleanup value matches")
        };

        if scrutinee_ty.is_bool() {
            let scrutinee = self.render_cleanup_value_expr(
                output,
                value_expr,
                &Ty::Builtin(BuiltinType::Bool),
                span,
            );
            return self.render_cleanup_value_bool_match_expr(
                output,
                scrutinee,
                arms,
                expected_ty,
                span,
            );
        }

        if scrutinee_ty.compatible_with(&Ty::Builtin(BuiltinType::Int)) {
            let scrutinee = self.render_cleanup_value_expr(
                output,
                value_expr,
                &Ty::Builtin(BuiltinType::Int),
                span,
            );
            return self.render_cleanup_value_integer_match_expr(
                output,
                scrutinee,
                arms,
                expected_ty,
                span,
            );
        }

        if scrutinee_ty.compatible_with(&Ty::Builtin(BuiltinType::String)) {
            let scrutinee = self.render_cleanup_value_expr(
                output,
                value_expr,
                &Ty::Builtin(BuiltinType::String),
                span,
            );
            return self.render_cleanup_value_string_match_expr(
                output,
                scrutinee,
                arms,
                expected_ty,
                span,
            );
        }

        let scrutinee = self.render_cleanup_value_expr(output, value_expr, scrutinee_ty, span);
        self.render_cleanup_value_guard_only_match_expr(output, scrutinee, arms, expected_ty, span)
    }

    fn render_cleanup_value_bool_match_expr(
        &mut self,
        output: &mut String,
        scrutinee: LoweredValue,
        arms: &[hir::MatchArm],
        expected_ty: &Ty,
        span: Span,
    ) -> LoweredValue {
        let result_llvm_ty = self
            .emitter
            .lower_llvm_type(expected_ty, span, "cleanup match value")
            .expect("supported cleanup lowering should lower cleanup match values");
        let result_slot = self.fresh_temp();
        let end_label = self.fresh_label("cleanup_match_end");
        let _ = writeln!(output, "  {result_slot} = alloca {result_llvm_ty}");

        for (index, arm) in arms.iter().enumerate() {
            let pattern = supported_cleanup_bool_match_pattern(
                self.emitter.input.hir,
                self.emitter.input.resolution,
                arm.pattern,
            )
            .unwrap_or_else(|| {
                panic!("supported cleanup lowering at {span:?} should only render supported bool cleanup-match patterns")
            });
            let body_label = self.fresh_label("cleanup_match_arm");
            let next_label = if index + 1 == arms.len() {
                end_label.clone()
            } else {
                self.fresh_label("cleanup_match_next")
            };
            let binding_local = match pattern_kind(self.emitter.input.hir, arm.pattern) {
                PatternKind::Binding(local) => Some(*local),
                _ => None,
            };

            if let Some(local) = binding_local {
                self.cleanup_bindings.push(GuardBindingValue {
                    local,
                    value: scrutinee.clone(),
                });
            }

            match pattern {
                SupportedBoolMatchPattern::True | SupportedBoolMatchPattern::False => {
                    let matched_label = if arm.guard.is_some() {
                        self.fresh_label("cleanup_match_guard")
                    } else {
                        body_label.clone()
                    };
                    let condition = match pattern {
                        SupportedBoolMatchPattern::True => scrutinee.repr.clone(),
                        SupportedBoolMatchPattern::False => {
                            let temp = self.fresh_temp();
                            let _ = writeln!(
                                output,
                                "  {temp} = icmp eq {} {}, false",
                                scrutinee.llvm_ty, scrutinee.repr
                            );
                            temp
                        }
                        SupportedBoolMatchPattern::CatchAll => unreachable!(
                            "bool cleanup-match rendering should have handled catch-all separately"
                        ),
                    };
                    let _ = writeln!(
                        output,
                        "  br i1 {condition}, label %{matched_label}, label %{next_label}"
                    );
                    if let Some(guard) = arm.guard {
                        let _ = writeln!(output, "{matched_label}:");
                        let guard = self.render_bool_guard_expr(output, guard, span, None);
                        let _ = writeln!(
                            output,
                            "  br i1 {}, label %{body_label}, label %{next_label}",
                            guard.repr
                        );
                    }
                }
                SupportedBoolMatchPattern::CatchAll => {
                    if let Some(guard) = arm.guard {
                        let guard = self.render_bool_guard_expr(output, guard, span, None);
                        let _ = writeln!(
                            output,
                            "  br i1 {}, label %{body_label}, label %{next_label}",
                            guard.repr
                        );
                    } else {
                        let _ = writeln!(output, "  br label %{body_label}");
                    }
                }
            }

            let _ = writeln!(output, "{body_label}:");
            self.cleanup_path_open = true;
            let arm_value = self.render_cleanup_value_expr(output, arm.body, expected_ty, span);
            let _ = writeln!(
                output,
                "  store {} {}, ptr {result_slot}",
                arm_value.llvm_ty, arm_value.repr
            );
            let _ = writeln!(output, "  br label %{end_label}");

            if binding_local.is_some() {
                self.cleanup_bindings.pop();
            }

            if next_label != end_label {
                let _ = writeln!(output, "{next_label}:");
            }

            if matches!(pattern, SupportedBoolMatchPattern::CatchAll) && arm.guard.is_none() {
                break;
            }
        }

        let _ = writeln!(output, "{end_label}:");
        self.cleanup_path_open = true;
        self.render_loaded_pointer_value(output, result_slot, expected_ty.clone(), span)
    }

    fn render_cleanup_value_integer_match_expr(
        &mut self,
        output: &mut String,
        scrutinee: LoweredValue,
        arms: &[hir::MatchArm],
        expected_ty: &Ty,
        span: Span,
    ) -> LoweredValue {
        let result_llvm_ty = self
            .emitter
            .lower_llvm_type(expected_ty, span, "cleanup match value")
            .expect("supported cleanup lowering should lower cleanup match values");
        let result_slot = self.fresh_temp();
        let end_label = self.fresh_label("cleanup_match_end");
        let _ = writeln!(output, "  {result_slot} = alloca {result_llvm_ty}");

        for (index, arm) in arms.iter().enumerate() {
            let pattern = supported_cleanup_integer_match_pattern(
                self.emitter.input.hir,
                self.emitter.input.resolution,
                arm.pattern,
            )
            .unwrap_or_else(|| {
                panic!("supported cleanup lowering at {span:?} should only render supported integer cleanup-match patterns")
            });
            let body_label = self.fresh_label("cleanup_match_arm");
            let next_label = if index + 1 == arms.len() {
                end_label.clone()
            } else {
                self.fresh_label("cleanup_match_next")
            };
            let binding_local = match pattern_kind(self.emitter.input.hir, arm.pattern) {
                PatternKind::Binding(local) => Some(*local),
                _ => None,
            };

            if let Some(local) = binding_local {
                self.cleanup_bindings.push(GuardBindingValue {
                    local,
                    value: scrutinee.clone(),
                });
            }

            match &pattern {
                SupportedIntegerMatchPattern::Literal(value) => {
                    let matched_label = if arm.guard.is_some() {
                        self.fresh_label("cleanup_match_guard")
                    } else {
                        body_label.clone()
                    };
                    let condition = self.fresh_temp();
                    let _ = writeln!(
                        output,
                        "  {condition} = icmp eq {} {}, {}",
                        scrutinee.llvm_ty, scrutinee.repr, value
                    );
                    let _ = writeln!(
                        output,
                        "  br i1 {condition}, label %{matched_label}, label %{next_label}"
                    );
                    if let Some(guard) = arm.guard {
                        let _ = writeln!(output, "{matched_label}:");
                        let guard = self.render_bool_guard_expr(output, guard, span, None);
                        let _ = writeln!(
                            output,
                            "  br i1 {}, label %{body_label}, label %{next_label}",
                            guard.repr
                        );
                    }
                }
                SupportedIntegerMatchPattern::CatchAll => {
                    if let Some(guard) = arm.guard {
                        let guard = self.render_bool_guard_expr(output, guard, span, None);
                        let _ = writeln!(
                            output,
                            "  br i1 {}, label %{body_label}, label %{next_label}",
                            guard.repr
                        );
                    } else {
                        let _ = writeln!(output, "  br label %{body_label}");
                    }
                }
            }

            let _ = writeln!(output, "{body_label}:");
            self.cleanup_path_open = true;
            let arm_value = self.render_cleanup_value_expr(output, arm.body, expected_ty, span);
            let _ = writeln!(
                output,
                "  store {} {}, ptr {result_slot}",
                arm_value.llvm_ty, arm_value.repr
            );
            let _ = writeln!(output, "  br label %{end_label}");

            if binding_local.is_some() {
                self.cleanup_bindings.pop();
            }

            if next_label != end_label {
                let _ = writeln!(output, "{next_label}:");
            }

            if matches!(pattern, SupportedIntegerMatchPattern::CatchAll) && arm.guard.is_none() {
                break;
            }
        }

        let _ = writeln!(output, "{end_label}:");
        self.cleanup_path_open = true;
        self.render_loaded_pointer_value(output, result_slot, expected_ty.clone(), span)
    }

    fn render_cleanup_value_string_match_expr(
        &mut self,
        output: &mut String,
        scrutinee: LoweredValue,
        arms: &[hir::MatchArm],
        expected_ty: &Ty,
        span: Span,
    ) -> LoweredValue {
        let result_llvm_ty = self
            .emitter
            .lower_llvm_type(expected_ty, span, "cleanup match value")
            .expect("supported cleanup lowering should lower cleanup match values");
        let result_slot = self.fresh_temp();
        let end_label = self.fresh_label("cleanup_match_end");
        let _ = writeln!(output, "  {result_slot} = alloca {result_llvm_ty}");

        for (index, arm) in arms.iter().enumerate() {
            let pattern = supported_cleanup_string_match_pattern(
                self.emitter.input.hir,
                self.emitter.input.resolution,
                arm.pattern,
            )
            .unwrap_or_else(|| {
                panic!("supported cleanup lowering at {span:?} should only render supported string cleanup-match patterns")
            });
            let body_label = self.fresh_label("cleanup_match_arm");
            let next_label = if index + 1 == arms.len() {
                end_label.clone()
            } else {
                self.fresh_label("cleanup_match_next")
            };
            let binding_local = match pattern_kind(self.emitter.input.hir, arm.pattern) {
                PatternKind::Binding(local) => Some(*local),
                _ => None,
            };

            if let Some(local) = binding_local {
                self.cleanup_bindings.push(GuardBindingValue {
                    local,
                    value: scrutinee.clone(),
                });
            }

            match &pattern {
                SupportedStringMatchPattern::Literal(value) => {
                    let matched_label = if arm.guard.is_some() {
                        self.fresh_label("cleanup_match_guard")
                    } else {
                        body_label.clone()
                    };
                    let condition = self
                        .render_string_match_literal_condition(
                            output,
                            scrutinee.clone(),
                            value,
                            span,
                        )
                        .repr;
                    let _ = writeln!(
                        output,
                        "  br i1 {condition}, label %{matched_label}, label %{next_label}"
                    );
                    if let Some(guard) = arm.guard {
                        let _ = writeln!(output, "{matched_label}:");
                        let guard = self.render_bool_guard_expr(output, guard, span, None);
                        let _ = writeln!(
                            output,
                            "  br i1 {}, label %{body_label}, label %{next_label}",
                            guard.repr
                        );
                    }
                }
                SupportedStringMatchPattern::CatchAll => {
                    if let Some(guard) = arm.guard {
                        let guard = self.render_bool_guard_expr(output, guard, span, None);
                        let _ = writeln!(
                            output,
                            "  br i1 {}, label %{body_label}, label %{next_label}",
                            guard.repr
                        );
                    } else {
                        let _ = writeln!(output, "  br label %{body_label}");
                    }
                }
            }

            let _ = writeln!(output, "{body_label}:");
            self.cleanup_path_open = true;
            let arm_value = self.render_cleanup_value_expr(output, arm.body, expected_ty, span);
            let _ = writeln!(
                output,
                "  store {} {}, ptr {result_slot}",
                arm_value.llvm_ty, arm_value.repr
            );
            let _ = writeln!(output, "  br label %{end_label}");

            if binding_local.is_some() {
                self.cleanup_bindings.pop();
            }

            if next_label != end_label {
                let _ = writeln!(output, "{next_label}:");
            }

            if matches!(pattern, SupportedStringMatchPattern::CatchAll) && arm.guard.is_none() {
                break;
            }
        }

        let _ = writeln!(output, "{end_label}:");
        self.cleanup_path_open = true;
        self.render_loaded_pointer_value(output, result_slot, expected_ty.clone(), span)
    }

    fn render_cleanup_bool_match_expr(
        &mut self,
        output: &mut String,
        scrutinee: LoweredValue,
        arms: &[hir::MatchArm],
        span: Span,
    ) {
        let end_label = self.fresh_label("cleanup_match_end");

        for (index, arm) in arms.iter().enumerate() {
            let pattern = supported_cleanup_bool_match_pattern(
                self.emitter.input.hir,
                self.emitter.input.resolution,
                arm.pattern,
            )
            .unwrap_or_else(|| {
                panic!("supported cleanup lowering at {span:?} should only render supported bool cleanup-match patterns")
            });
            let body_label = self.fresh_label("cleanup_match_arm");
            let next_label = if index + 1 == arms.len() {
                end_label.clone()
            } else {
                self.fresh_label("cleanup_match_next")
            };
            let binding_local = match pattern_kind(self.emitter.input.hir, arm.pattern) {
                PatternKind::Binding(local) => Some(*local),
                _ => None,
            };

            if let Some(local) = binding_local {
                self.cleanup_bindings.push(GuardBindingValue {
                    local,
                    value: scrutinee.clone(),
                });
            }

            match pattern {
                SupportedBoolMatchPattern::True | SupportedBoolMatchPattern::False => {
                    let matched_label = if arm.guard.is_some() {
                        self.fresh_label("cleanup_match_guard")
                    } else {
                        body_label.clone()
                    };
                    let condition = match pattern {
                        SupportedBoolMatchPattern::True => scrutinee.repr.clone(),
                        SupportedBoolMatchPattern::False => {
                            let temp = self.fresh_temp();
                            let _ = writeln!(
                                output,
                                "  {temp} = icmp eq {} {}, false",
                                scrutinee.llvm_ty, scrutinee.repr
                            );
                            temp
                        }
                        SupportedBoolMatchPattern::CatchAll => unreachable!(
                            "bool cleanup-match rendering should have handled catch-all separately"
                        ),
                    };
                    let _ = writeln!(
                        output,
                        "  br i1 {condition}, label %{matched_label}, label %{next_label}"
                    );
                    if let Some(guard) = arm.guard {
                        let _ = writeln!(output, "{matched_label}:");
                        let guard = self.render_bool_guard_expr(output, guard, span, None);
                        let _ = writeln!(
                            output,
                            "  br i1 {}, label %{body_label}, label %{next_label}",
                            guard.repr
                        );
                    }
                }
                SupportedBoolMatchPattern::CatchAll => {
                    if let Some(guard) = arm.guard {
                        let guard = self.render_bool_guard_expr(output, guard, span, None);
                        let _ = writeln!(
                            output,
                            "  br i1 {}, label %{body_label}, label %{next_label}",
                            guard.repr
                        );
                    } else {
                        let _ = writeln!(output, "  br label %{body_label}");
                    }
                }
            }

            let _ = writeln!(output, "{body_label}:");
            self.cleanup_path_open = true;
            self.render_cleanup_expr(output, arm.body, span);
            if self.cleanup_path_open {
                let _ = writeln!(output, "  br label %{end_label}");
            }

            if binding_local.is_some() {
                self.cleanup_bindings.pop();
            }

            if next_label != end_label {
                let _ = writeln!(output, "{next_label}:");
            }

            if matches!(pattern, SupportedBoolMatchPattern::CatchAll) && arm.guard.is_none() {
                break;
            }
        }

        let _ = writeln!(output, "{end_label}:");
        self.cleanup_path_open = true;
    }

    fn render_cleanup_integer_match_expr(
        &mut self,
        output: &mut String,
        scrutinee: LoweredValue,
        arms: &[hir::MatchArm],
        span: Span,
    ) {
        let end_label = self.fresh_label("cleanup_match_end");

        for (index, arm) in arms.iter().enumerate() {
            let pattern = supported_cleanup_integer_match_pattern(
                self.emitter.input.hir,
                self.emitter.input.resolution,
                arm.pattern,
            )
            .unwrap_or_else(|| {
                panic!("supported cleanup lowering at {span:?} should only render supported integer cleanup-match patterns")
            });
            let body_label = self.fresh_label("cleanup_match_arm");
            let next_label = if index + 1 == arms.len() {
                end_label.clone()
            } else {
                self.fresh_label("cleanup_match_next")
            };
            let binding_local = match pattern_kind(self.emitter.input.hir, arm.pattern) {
                PatternKind::Binding(local) => Some(*local),
                _ => None,
            };

            if let Some(local) = binding_local {
                self.cleanup_bindings.push(GuardBindingValue {
                    local,
                    value: scrutinee.clone(),
                });
            }

            match &pattern {
                SupportedIntegerMatchPattern::Literal(value) => {
                    let matched_label = if arm.guard.is_some() {
                        self.fresh_label("cleanup_match_guard")
                    } else {
                        body_label.clone()
                    };
                    let condition = self.fresh_temp();
                    let _ = writeln!(
                        output,
                        "  {condition} = icmp eq {} {}, {}",
                        scrutinee.llvm_ty, scrutinee.repr, value
                    );
                    let _ = writeln!(
                        output,
                        "  br i1 {condition}, label %{matched_label}, label %{next_label}"
                    );
                    if let Some(guard) = arm.guard {
                        let _ = writeln!(output, "{matched_label}:");
                        let guard = self.render_bool_guard_expr(output, guard, span, None);
                        let _ = writeln!(
                            output,
                            "  br i1 {}, label %{body_label}, label %{next_label}",
                            guard.repr
                        );
                    }
                }
                SupportedIntegerMatchPattern::CatchAll => {
                    if let Some(guard) = arm.guard {
                        let guard = self.render_bool_guard_expr(output, guard, span, None);
                        let _ = writeln!(
                            output,
                            "  br i1 {}, label %{body_label}, label %{next_label}",
                            guard.repr
                        );
                    } else {
                        let _ = writeln!(output, "  br label %{body_label}");
                    }
                }
            }

            let _ = writeln!(output, "{body_label}:");
            self.cleanup_path_open = true;
            self.render_cleanup_expr(output, arm.body, span);
            if self.cleanup_path_open {
                let _ = writeln!(output, "  br label %{end_label}");
            }

            if binding_local.is_some() {
                self.cleanup_bindings.pop();
            }

            if next_label != end_label {
                let _ = writeln!(output, "{next_label}:");
            }

            if matches!(pattern, SupportedIntegerMatchPattern::CatchAll) && arm.guard.is_none() {
                break;
            }
        }

        let _ = writeln!(output, "{end_label}:");
        self.cleanup_path_open = true;
    }

    fn render_cleanup_string_match_expr(
        &mut self,
        output: &mut String,
        scrutinee: LoweredValue,
        arms: &[hir::MatchArm],
        span: Span,
    ) {
        let end_label = self.fresh_label("cleanup_match_end");

        for (index, arm) in arms.iter().enumerate() {
            let pattern = supported_cleanup_string_match_pattern(
                self.emitter.input.hir,
                self.emitter.input.resolution,
                arm.pattern,
            )
            .unwrap_or_else(|| {
                panic!("supported cleanup lowering at {span:?} should only render supported string cleanup-match patterns")
            });
            let body_label = self.fresh_label("cleanup_match_arm");
            let next_label = if index + 1 == arms.len() {
                end_label.clone()
            } else {
                self.fresh_label("cleanup_match_next")
            };
            let binding_local = match pattern_kind(self.emitter.input.hir, arm.pattern) {
                PatternKind::Binding(local) => Some(*local),
                _ => None,
            };

            if let Some(local) = binding_local {
                self.cleanup_bindings.push(GuardBindingValue {
                    local,
                    value: scrutinee.clone(),
                });
            }

            match &pattern {
                SupportedStringMatchPattern::Literal(value) => {
                    let matched_label = if arm.guard.is_some() {
                        self.fresh_label("cleanup_match_guard")
                    } else {
                        body_label.clone()
                    };
                    let condition = self
                        .render_string_match_literal_condition(
                            output,
                            scrutinee.clone(),
                            value,
                            span,
                        )
                        .repr;
                    let _ = writeln!(
                        output,
                        "  br i1 {condition}, label %{matched_label}, label %{next_label}"
                    );
                    if let Some(guard) = arm.guard {
                        let _ = writeln!(output, "{matched_label}:");
                        let guard = self.render_bool_guard_expr(output, guard, span, None);
                        let _ = writeln!(
                            output,
                            "  br i1 {}, label %{body_label}, label %{next_label}",
                            guard.repr
                        );
                    }
                }
                SupportedStringMatchPattern::CatchAll => {
                    if let Some(guard) = arm.guard {
                        let guard = self.render_bool_guard_expr(output, guard, span, None);
                        let _ = writeln!(
                            output,
                            "  br i1 {}, label %{body_label}, label %{next_label}",
                            guard.repr
                        );
                    } else {
                        let _ = writeln!(output, "  br label %{body_label}");
                    }
                }
            }

            let _ = writeln!(output, "{body_label}:");
            self.cleanup_path_open = true;
            self.render_cleanup_expr(output, arm.body, span);
            if self.cleanup_path_open {
                let _ = writeln!(output, "  br label %{end_label}");
            }

            if binding_local.is_some() {
                self.cleanup_bindings.pop();
            }

            if next_label != end_label {
                let _ = writeln!(output, "{next_label}:");
            }

            if matches!(pattern, SupportedStringMatchPattern::CatchAll) && arm.guard.is_none() {
                break;
            }
        }

        let _ = writeln!(output, "{end_label}:");
        self.cleanup_path_open = true;
    }

    pub(super) fn render_cleanup_call_match_expr(
        &mut self,
        output: &mut String,
        value_expr: hir::ExprId,
        arms: &[hir::MatchArm],
        args: &[hir::CallArg],
        return_ty: &Ty,
        span: Span,
    ) -> Option<LoweredValue> {
        let Some(scrutinee_ty) = self.emitter.input.typeck.expr_ty(value_expr) else {
            panic!("supported cleanup lowering at {span:?} should type-check cleanup call matches")
        };

        if scrutinee_ty.is_bool() {
            let scrutinee = self.render_cleanup_value_expr(
                output,
                value_expr,
                &Ty::Builtin(BuiltinType::Bool),
                span,
            );
            return self.render_cleanup_call_bool_match_expr(
                output, scrutinee, arms, args, return_ty, span,
            );
        }

        if scrutinee_ty.compatible_with(&Ty::Builtin(BuiltinType::Int)) {
            let scrutinee = self.render_cleanup_value_expr(
                output,
                value_expr,
                &Ty::Builtin(BuiltinType::Int),
                span,
            );
            return self.render_cleanup_call_integer_match_expr(
                output, scrutinee, arms, args, return_ty, span,
            );
        }

        if scrutinee_ty.compatible_with(&Ty::Builtin(BuiltinType::String)) {
            let scrutinee = self.render_cleanup_value_expr(
                output,
                value_expr,
                &Ty::Builtin(BuiltinType::String),
                span,
            );
            return self.render_cleanup_call_string_match_expr(
                output, scrutinee, arms, args, return_ty, span,
            );
        }

        panic!(
            "supported cleanup lowering at {span:?} should only render supported cleanup call matches"
        );
    }

    fn render_cleanup_call_bool_match_expr(
        &mut self,
        output: &mut String,
        scrutinee: LoweredValue,
        arms: &[hir::MatchArm],
        args: &[hir::CallArg],
        return_ty: &Ty,
        span: Span,
    ) -> Option<LoweredValue> {
        let result_llvm_ty = (!is_void_ty(return_ty)).then(|| {
            self.emitter
                .lower_llvm_type(return_ty, span, "cleanup call result")
                .expect("supported cleanup lowering should lower cleanup-call match results")
        });
        let result_slot = result_llvm_ty.as_ref().map(|llvm_ty| {
            let slot = self.fresh_temp();
            let _ = writeln!(output, "  {slot} = alloca {llvm_ty}");
            slot
        });
        let end_label = self.fresh_label("cleanup_call_match_end");

        for (index, arm) in arms.iter().enumerate() {
            let pattern = supported_cleanup_bool_match_pattern(
                self.emitter.input.hir,
                self.emitter.input.resolution,
                arm.pattern,
            )
            .unwrap_or_else(|| {
                panic!("supported cleanup lowering at {span:?} should only render supported bool cleanup-call match patterns")
            });
            let body_label = self.fresh_label("cleanup_call_match_arm");
            let next_label = if index + 1 == arms.len() {
                end_label.clone()
            } else {
                self.fresh_label("cleanup_call_match_next")
            };
            let binding_local = match pattern_kind(self.emitter.input.hir, arm.pattern) {
                PatternKind::Binding(local) => Some(*local),
                _ => None,
            };

            if let Some(local) = binding_local {
                self.cleanup_bindings.push(GuardBindingValue {
                    local,
                    value: scrutinee.clone(),
                });
            }

            match pattern {
                SupportedBoolMatchPattern::True | SupportedBoolMatchPattern::False => {
                    let matched_label = if arm.guard.is_some() {
                        self.fresh_label("cleanup_call_match_guard")
                    } else {
                        body_label.clone()
                    };
                    let condition = match pattern {
                        SupportedBoolMatchPattern::True => scrutinee.repr.clone(),
                        SupportedBoolMatchPattern::False => {
                            let temp = self.fresh_temp();
                            let _ = writeln!(
                                output,
                                "  {temp} = icmp eq {} {}, false",
                                scrutinee.llvm_ty, scrutinee.repr
                            );
                            temp
                        }
                        SupportedBoolMatchPattern::CatchAll => unreachable!(),
                    };
                    let _ = writeln!(
                        output,
                        "  br i1 {condition}, label %{matched_label}, label %{next_label}"
                    );
                    if let Some(guard) = arm.guard {
                        let _ = writeln!(output, "{matched_label}:");
                        let guard = self.render_bool_guard_expr(output, guard, span, None);
                        let _ = writeln!(
                            output,
                            "  br i1 {}, label %{body_label}, label %{next_label}",
                            guard.repr
                        );
                    }
                }
                SupportedBoolMatchPattern::CatchAll => {
                    if let Some(guard) = arm.guard {
                        let guard = self.render_bool_guard_expr(output, guard, span, None);
                        let _ = writeln!(
                            output,
                            "  br i1 {}, label %{body_label}, label %{next_label}",
                            guard.repr
                        );
                    } else {
                        let _ = writeln!(output, "  br label %{body_label}");
                    }
                }
            }

            let _ = writeln!(output, "{body_label}:");
            self.cleanup_path_open = true;
            let arm_value = self.render_cleanup_call(output, arm.body, args, span);
            if let Some(result_slot) = result_slot.as_ref() {
                let arm_value = arm_value.unwrap_or_else(|| {
                    panic!(
                        "supported cleanup lowering at {span:?} should only render valued cleanup-call match arms"
                    )
                });
                let _ = writeln!(
                    output,
                    "  store {} {}, ptr {result_slot}",
                    arm_value.llvm_ty, arm_value.repr
                );
            }
            let _ = writeln!(output, "  br label %{end_label}");

            if binding_local.is_some() {
                self.cleanup_bindings.pop();
            }

            if next_label != end_label {
                let _ = writeln!(output, "{next_label}:");
            }

            if matches!(pattern, SupportedBoolMatchPattern::CatchAll) && arm.guard.is_none() {
                break;
            }
        }

        let _ = writeln!(output, "{end_label}:");
        self.cleanup_path_open = true;
        result_slot
            .map(|slot| self.render_loaded_pointer_value(output, slot, return_ty.clone(), span))
    }

    fn render_cleanup_call_integer_match_expr(
        &mut self,
        output: &mut String,
        scrutinee: LoweredValue,
        arms: &[hir::MatchArm],
        args: &[hir::CallArg],
        return_ty: &Ty,
        span: Span,
    ) -> Option<LoweredValue> {
        let result_llvm_ty = (!is_void_ty(return_ty)).then(|| {
            self.emitter
                .lower_llvm_type(return_ty, span, "cleanup call result")
                .expect("supported cleanup lowering should lower cleanup-call match results")
        });
        let result_slot = result_llvm_ty.as_ref().map(|llvm_ty| {
            let slot = self.fresh_temp();
            let _ = writeln!(output, "  {slot} = alloca {llvm_ty}");
            slot
        });
        let end_label = self.fresh_label("cleanup_call_match_end");

        for (index, arm) in arms.iter().enumerate() {
            let pattern = supported_cleanup_integer_match_pattern(
                self.emitter.input.hir,
                self.emitter.input.resolution,
                arm.pattern,
            )
            .unwrap_or_else(|| {
                panic!("supported cleanup lowering at {span:?} should only render supported integer cleanup-call match patterns")
            });
            let body_label = self.fresh_label("cleanup_call_match_arm");
            let next_label = if index + 1 == arms.len() {
                end_label.clone()
            } else {
                self.fresh_label("cleanup_call_match_next")
            };
            let binding_local = match pattern_kind(self.emitter.input.hir, arm.pattern) {
                PatternKind::Binding(local) => Some(*local),
                _ => None,
            };

            if let Some(local) = binding_local {
                self.cleanup_bindings.push(GuardBindingValue {
                    local,
                    value: scrutinee.clone(),
                });
            }

            match &pattern {
                SupportedIntegerMatchPattern::Literal(value) => {
                    let matched_label = if arm.guard.is_some() {
                        self.fresh_label("cleanup_call_match_guard")
                    } else {
                        body_label.clone()
                    };
                    let condition = self.fresh_temp();
                    let _ = writeln!(
                        output,
                        "  {condition} = icmp eq {} {}, {}",
                        scrutinee.llvm_ty, scrutinee.repr, value
                    );
                    let _ = writeln!(
                        output,
                        "  br i1 {condition}, label %{matched_label}, label %{next_label}"
                    );
                    if let Some(guard) = arm.guard {
                        let _ = writeln!(output, "{matched_label}:");
                        let guard = self.render_bool_guard_expr(output, guard, span, None);
                        let _ = writeln!(
                            output,
                            "  br i1 {}, label %{body_label}, label %{next_label}",
                            guard.repr
                        );
                    }
                }
                SupportedIntegerMatchPattern::CatchAll => {
                    if let Some(guard) = arm.guard {
                        let guard = self.render_bool_guard_expr(output, guard, span, None);
                        let _ = writeln!(
                            output,
                            "  br i1 {}, label %{body_label}, label %{next_label}",
                            guard.repr
                        );
                    } else {
                        let _ = writeln!(output, "  br label %{body_label}");
                    }
                }
            }

            let _ = writeln!(output, "{body_label}:");
            self.cleanup_path_open = true;
            let arm_value = self.render_cleanup_call(output, arm.body, args, span);
            if let Some(result_slot) = result_slot.as_ref() {
                let arm_value = arm_value.unwrap_or_else(|| {
                    panic!(
                        "supported cleanup lowering at {span:?} should only render valued cleanup-call match arms"
                    )
                });
                let _ = writeln!(
                    output,
                    "  store {} {}, ptr {result_slot}",
                    arm_value.llvm_ty, arm_value.repr
                );
            }
            let _ = writeln!(output, "  br label %{end_label}");

            if binding_local.is_some() {
                self.cleanup_bindings.pop();
            }

            if next_label != end_label {
                let _ = writeln!(output, "{next_label}:");
            }

            if matches!(pattern, SupportedIntegerMatchPattern::CatchAll) && arm.guard.is_none() {
                break;
            }
        }

        let _ = writeln!(output, "{end_label}:");
        self.cleanup_path_open = true;
        result_slot
            .map(|slot| self.render_loaded_pointer_value(output, slot, return_ty.clone(), span))
    }

    fn render_cleanup_call_string_match_expr(
        &mut self,
        output: &mut String,
        scrutinee: LoweredValue,
        arms: &[hir::MatchArm],
        args: &[hir::CallArg],
        return_ty: &Ty,
        span: Span,
    ) -> Option<LoweredValue> {
        let result_llvm_ty = (!is_void_ty(return_ty)).then(|| {
            self.emitter
                .lower_llvm_type(return_ty, span, "cleanup call result")
                .expect("supported cleanup lowering should lower cleanup-call match results")
        });
        let result_slot = result_llvm_ty.as_ref().map(|llvm_ty| {
            let slot = self.fresh_temp();
            let _ = writeln!(output, "  {slot} = alloca {llvm_ty}");
            slot
        });
        let end_label = self.fresh_label("cleanup_call_match_end");

        for (index, arm) in arms.iter().enumerate() {
            let pattern = supported_cleanup_string_match_pattern(
                self.emitter.input.hir,
                self.emitter.input.resolution,
                arm.pattern,
            )
            .unwrap_or_else(|| {
                panic!("supported cleanup lowering at {span:?} should only render supported string cleanup-call match patterns")
            });
            let body_label = self.fresh_label("cleanup_call_match_arm");
            let next_label = if index + 1 == arms.len() {
                end_label.clone()
            } else {
                self.fresh_label("cleanup_call_match_next")
            };
            let binding_local = match pattern_kind(self.emitter.input.hir, arm.pattern) {
                PatternKind::Binding(local) => Some(*local),
                _ => None,
            };

            if let Some(local) = binding_local {
                self.cleanup_bindings.push(GuardBindingValue {
                    local,
                    value: scrutinee.clone(),
                });
            }

            match &pattern {
                SupportedStringMatchPattern::Literal(value) => {
                    let matched_label = if arm.guard.is_some() {
                        self.fresh_label("cleanup_call_match_guard")
                    } else {
                        body_label.clone()
                    };
                    let condition = self
                        .render_string_match_literal_condition(
                            output,
                            scrutinee.clone(),
                            value,
                            span,
                        )
                        .repr;
                    let _ = writeln!(
                        output,
                        "  br i1 {condition}, label %{matched_label}, label %{next_label}"
                    );
                    if let Some(guard) = arm.guard {
                        let _ = writeln!(output, "{matched_label}:");
                        let guard = self.render_bool_guard_expr(output, guard, span, None);
                        let _ = writeln!(
                            output,
                            "  br i1 {}, label %{body_label}, label %{next_label}",
                            guard.repr
                        );
                    }
                }
                SupportedStringMatchPattern::CatchAll => {
                    if let Some(guard) = arm.guard {
                        let guard = self.render_bool_guard_expr(output, guard, span, None);
                        let _ = writeln!(
                            output,
                            "  br i1 {}, label %{body_label}, label %{next_label}",
                            guard.repr
                        );
                    } else {
                        let _ = writeln!(output, "  br label %{body_label}");
                    }
                }
            }

            let _ = writeln!(output, "{body_label}:");
            self.cleanup_path_open = true;
            let arm_value = self.render_cleanup_call(output, arm.body, args, span);
            if let Some(result_slot) = result_slot.as_ref() {
                let arm_value = arm_value.unwrap_or_else(|| {
                    panic!(
                        "supported cleanup lowering at {span:?} should only render valued cleanup-call match arms"
                    )
                });
                let _ = writeln!(
                    output,
                    "  store {} {}, ptr {result_slot}",
                    arm_value.llvm_ty, arm_value.repr
                );
            }
            let _ = writeln!(output, "  br label %{end_label}");

            if binding_local.is_some() {
                self.cleanup_bindings.pop();
            }

            if next_label != end_label {
                let _ = writeln!(output, "{next_label}:");
            }

            if matches!(pattern, SupportedStringMatchPattern::CatchAll) && arm.guard.is_none() {
                break;
            }
        }

        let _ = writeln!(output, "{end_label}:");
        self.cleanup_path_open = true;
        result_slot
            .map(|slot| self.render_loaded_pointer_value(output, slot, return_ty.clone(), span))
    }

    pub(super) fn render_cleanup_bound_integer_match_capturing_closure_call(
        &mut self,
        output: &mut String,
        scrutinee: LoweredValue,
        arms: &[CleanupIntegerCapturingClosureMatchArm],
        fallback_closure: mir::ClosureId,
        args: &[hir::CallArg],
        span: Span,
    ) -> Option<LoweredValue> {
        let return_ty = self
            .emitter
            .input
            .typeck
            .expr_ty(self.body.closure(fallback_closure).expr)
            .and_then(|ty| match ty {
                Ty::Callable { ret, .. } => Some(ret.as_ref().clone()),
                _ => None,
            })
            .expect(
                "supported cleanup lowering should preserve callable return types for shared-local match bindings",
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
        let end_label = self.fresh_label("cleanup_call_match_end");
        let fallback_label = self.fresh_label("cleanup_call_match_fallback");
        let dispatch_labels = (0..arms.len())
            .map(|_| self.fresh_label("cleanup_call_match_dispatch"))
            .collect::<Vec<_>>();
        let arm_labels = (0..arms.len())
            .map(|_| self.fresh_label("cleanup_call_match_arm"))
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
            if let Some(value) = self.render_cleanup_direct_capturing_closure_call(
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
        if let Some(value) =
            self.render_cleanup_direct_capturing_closure_call(output, fallback_closure, args, span)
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

    pub(super) fn render_cleanup_bound_tagged_match_capturing_closure_call(
        &mut self,
        output: &mut String,
        tag: LoweredValue,
        closures: &[mir::ClosureId],
        args: &[hir::CallArg],
        span: Span,
    ) -> Option<LoweredValue> {
        let fallback_closure = *closures
            .last()
            .expect("supported cleanup tagged match bindings should preserve at least one arm");
        let return_ty = self
            .emitter
            .input
            .typeck
            .expr_ty(self.body.closure(fallback_closure).expr)
            .and_then(|ty| match ty {
                Ty::Callable { ret, .. } => Some(ret.as_ref().clone()),
                _ => None,
            })
            .expect(
                "supported cleanup lowering should preserve callable return types for tagged match bindings",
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
        let end_label = self.fresh_label("cleanup_call_match_end");
        let fallback_label = self.fresh_label("cleanup_call_match_fallback");
        let dispatch_labels = (0..closures.len())
            .map(|_| self.fresh_label("cleanup_call_match_dispatch"))
            .collect::<Vec<_>>();
        let arm_labels = (0..closures.len())
            .map(|_| self.fresh_label("cleanup_call_match_arm"))
            .collect::<Vec<_>>();
        let opcode = compare_opcode(BinaryOp::EqEq, &tag.ty);

        if closures.is_empty() {
            let _ = writeln!(output, "  br label %{fallback_label}");
        } else {
            for index in 0..closures.len() {
                if index > 0 {
                    let _ = writeln!(output, "{}:", dispatch_labels[index]);
                }
                let compare = self.fresh_temp();
                let _ = writeln!(
                    output,
                    "  {compare} = {opcode} {} {}, {}",
                    tag.llvm_ty, tag.repr, index
                );
                let false_target = if index + 1 == closures.len() {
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

        for (closure_id, arm_label) in closures.iter().zip(arm_labels.iter()) {
            let _ = writeln!(output, "{arm_label}:");
            if let Some(value) =
                self.render_cleanup_direct_capturing_closure_call(output, *closure_id, args, span)
                && let Some(result_slot) = result_slot.as_ref()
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
        if let Some(value) =
            self.render_cleanup_direct_capturing_closure_call(output, fallback_closure, args, span)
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

    pub(super) fn render_string_match_literal_condition(
        &mut self,
        output: &mut String,
        scrutinee: LoweredValue,
        value: &str,
        span: Span,
    ) -> LoweredValue {
        let literal = self.render_string_literal_value(output, value, false, span);
        self.render_string_binary_comparison(output, BinaryOp::EqEq, scrutinee, literal)
            .expect("string match literal comparison should lower to Bool")
    }

    fn render_guard_await_expr(
        &mut self,
        output: &mut String,
        task_expr: hir::ExprId,
        span: Span,
        guard_binding: Option<&GuardBindingValue>,
    ) -> LoweredValue {
        let task_ty = self
            .emitter
            .input
            .typeck
            .expr_ty(task_expr)
            .cloned()
            .unwrap_or_else(|| {
                panic!(
                    "prepared bool guard lowering at {span:?} should type-check awaited guard task values"
                )
            });
        let handle_info = self.task_handle_info_for_ty(&task_ty, span);
        let rendered =
            self.render_guard_expr_as_type(output, task_expr, &task_ty, span, guard_binding);
        self.render_await_handle(output, rendered, handle_info, span)
            .expect("prepared bool guard await lowering should produce a value")
    }

    pub(super) fn render_bool_guard_expr(
        &mut self,
        output: &mut String,
        expr_id: hir::ExprId,
        span: Span,
        guard_binding: Option<&GuardBindingValue>,
    ) -> LoweredValue {
        if let Some(source_expr) = self.emitter.literal_source_expr(expr_id) {
            return self.render_bool_guard_expr(output, source_expr, span, guard_binding);
        }

        match &self.emitter.input.hir.expr(expr_id).kind {
            hir::ExprKind::Binary {
                left,
                op: BinaryOp::Assign,
                right,
            } => {
                let rendered =
                    self.render_guard_assignment_expr(output, *left, *right, span, guard_binding);
                assert!(
                    rendered.ty.is_bool(),
                    "prepared bool guard lowering at {span:?} should only render bool-valued guard assignments"
                );
                rendered
            }
            hir::ExprKind::Binary { left, op, right } => match op {
                BinaryOp::AndAnd | BinaryOp::OrOr => {
                    let left = self.render_bool_guard_expr(output, *left, span, guard_binding);
                    let right = self.render_bool_guard_expr(output, *right, span, guard_binding);
                    assert!(
                        left.ty.is_bool() && right.ty.is_bool(),
                        "prepared bool guard lowering at {span:?} should only combine bool guard expressions with &&/||"
                    );
                    let temp = self.fresh_temp();
                    let opcode = match op {
                        BinaryOp::AndAnd => "and",
                        BinaryOp::OrOr => "or",
                        _ => unreachable!("logical guard rendering should only handle &&/||"),
                    };
                    let _ = writeln!(
                        output,
                        "  {temp} = {opcode} i1 {}, {}",
                        left.repr, right.repr
                    );
                    LoweredValue {
                        ty: Ty::Builtin(BuiltinType::Bool),
                        llvm_ty: "i1".to_owned(),
                        repr: temp,
                    }
                }
                _ => {
                    let left = self.render_guard_scalar_expr(output, *left, span, guard_binding);
                    let right = self.render_guard_scalar_expr(output, *right, span, guard_binding);
                    assert_eq!(
                        left.ty, right.ty,
                        "prepared bool guard lowering at {span:?} should only compare same-typed supported guard operands"
                    );
                    let compare = self.fresh_temp();
                    let opcode = match &left.ty {
                        Ty::Builtin(BuiltinType::Bool) => match op {
                            BinaryOp::EqEq | BinaryOp::BangEq => compare_opcode(*op, &left.ty),
                            _ => panic!(
                                "prepared bool guard lowering at {span:?} should only render supported bool guard comparisons"
                            ),
                        },
                        Ty::Builtin(BuiltinType::Int) => match op {
                            BinaryOp::EqEq
                            | BinaryOp::BangEq
                            | BinaryOp::Gt
                            | BinaryOp::GtEq
                            | BinaryOp::Lt
                            | BinaryOp::LtEq => compare_opcode(*op, &left.ty),
                            _ => panic!(
                                "prepared bool guard lowering at {span:?} should only render supported integer guard comparisons"
                            ),
                        },
                        _ => panic!(
                            "prepared bool guard lowering at {span:?} should only render supported scalar guard comparisons"
                        ),
                    };
                    let _ = writeln!(
                        output,
                        "  {compare} = {opcode} {} {}, {}",
                        left.llvm_ty, left.repr, right.repr
                    );
                    LoweredValue {
                        ty: Ty::Builtin(BuiltinType::Bool),
                        llvm_ty: "i1".to_owned(),
                        repr: compare,
                    }
                }
            },
            _ => {
                let rendered = self.render_guard_scalar_expr(output, expr_id, span, guard_binding);
                assert!(
                    rendered.ty.is_bool(),
                    "prepared bool guard lowering at {span:?} should only render bool-valued guard expressions"
                );
                rendered
            }
        }
    }

    fn render_guard_assignment_expr(
        &mut self,
        output: &mut String,
        target_expr: hir::ExprId,
        value_expr: hir::ExprId,
        span: Span,
        guard_binding: Option<&GuardBindingValue>,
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
                "prepared bool guard lowering at {span:?} should only assign through supported guard places"
            )
        });
        let rendered =
            self.render_guard_expr_as_type(output, value_expr, &target_ty, span, guard_binding);
        assert!(
            target_ty.compatible_with(&rendered.ty),
            "prepared bool guard lowering at {span:?} should only store compatible guard assignment values"
        );
        let target_ptr = self.render_place_pointer(output, &place, span).0;
        let _ = writeln!(
            output,
            "  store {} {}, ptr {}",
            rendered.llvm_ty, rendered.repr, target_ptr
        );
        rendered
    }

    pub(super) fn render_guard_scalar_expr(
        &mut self,
        output: &mut String,
        expr_id: hir::ExprId,
        span: Span,
        guard_binding: Option<&GuardBindingValue>,
    ) -> LoweredValue {
        if let Some(source_expr) = self.emitter.literal_source_expr(expr_id) {
            return self.render_guard_scalar_expr(output, source_expr, span, guard_binding);
        }

        match &self.emitter.input.hir.expr(expr_id).kind {
            hir::ExprKind::Binary {
                left,
                op: BinaryOp::Assign,
                right,
            } => {
                return self.render_guard_assignment_expr(
                    output,
                    *left,
                    *right,
                    span,
                    guard_binding,
                );
            }
            hir::ExprKind::Binary { left, op, right }
                if matches!(
                    op,
                    BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Rem
                ) =>
            {
                let left = self.render_guard_scalar_expr(output, *left, span, guard_binding);
                let right = self.render_guard_scalar_expr(output, *right, span, guard_binding);
                assert!(
                    left.ty.compatible_with(&Ty::Builtin(BuiltinType::Int))
                        && right.ty.compatible_with(&Ty::Builtin(BuiltinType::Int)),
                    "prepared bool guard lowering at {span:?} should only render Int arithmetic guard expressions"
                );
                self.render_binary(output, *op, left, right, span).unwrap_or_else(|| {
                    panic!(
                        "prepared bool guard lowering at {span:?} should only render supported arithmetic guard expressions"
                    )
                })
            }
            hir::ExprKind::Binary {
                op:
                    BinaryOp::AndAnd
                    | BinaryOp::OrOr
                    | BinaryOp::EqEq
                    | BinaryOp::BangEq
                    | BinaryOp::Gt
                    | BinaryOp::GtEq
                    | BinaryOp::Lt
                    | BinaryOp::LtEq,
                ..
            } => {
                let rendered = self.render_bool_guard_expr(output, expr_id, span, guard_binding);
                assert!(
                    rendered.ty.is_bool(),
                    "prepared bool guard lowering at {span:?} should only render bool-valued binary guard expressions"
                );
                rendered
            }
            hir::ExprKind::Unary {
                op: UnaryOp::Not,
                expr,
            } => {
                let inner = self.render_bool_guard_expr(output, *expr, span, guard_binding);
                assert!(
                    inner.ty.is_bool(),
                    "prepared bool guard lowering at {span:?} should only negate bool guard expressions"
                );
                let temp = self.fresh_temp();
                let _ = writeln!(output, "  {temp} = xor i1 {}, true", inner.repr);
                LoweredValue {
                    ty: Ty::Builtin(BuiltinType::Bool),
                    llvm_ty: "i1".to_owned(),
                    repr: temp,
                }
            }
            hir::ExprKind::Unary {
                op: UnaryOp::Neg,
                expr,
            } => {
                let inner = self.render_guard_scalar_expr(output, *expr, span, guard_binding);
                assert!(
                    inner.ty.compatible_with(&Ty::Builtin(BuiltinType::Int)),
                    "prepared bool guard lowering at {span:?} should only negate Int scalar guard expressions"
                );
                let temp = self.fresh_temp();
                let _ = writeln!(output, "  {temp} = sub i64 0, {}", inner.repr);
                LoweredValue {
                    ty: Ty::Builtin(BuiltinType::Int),
                    llvm_ty: "i64".to_owned(),
                    repr: temp,
                }
            }
            hir::ExprKind::Unary {
                op: UnaryOp::Await,
                expr,
            } => {
                let rendered = self.render_guard_await_expr(output, *expr, span, guard_binding);
                assert!(
                    rendered.ty.is_bool()
                        || rendered.ty.compatible_with(&Ty::Builtin(BuiltinType::Int)),
                    "prepared bool guard lowering at {span:?} should only render scalar awaited guard expressions"
                );
                rendered
            }
            hir::ExprKind::Integer(value) => LoweredValue {
                ty: Ty::Builtin(BuiltinType::Int),
                llvm_ty: "i64".to_owned(),
                repr: llvm_integer_literal(value),
            },
            hir::ExprKind::Bool(value) => LoweredValue {
                ty: Ty::Builtin(BuiltinType::Bool),
                llvm_ty: "i1".to_owned(),
                repr: if *value { "true" } else { "false" }.to_owned(),
            },
            hir::ExprKind::Call { callee, args } => {
                let rendered =
                    self.render_guard_call_value(output, *callee, args, span, guard_binding);
                assert!(
                    rendered.ty.is_bool()
                        || rendered.ty.compatible_with(&Ty::Builtin(BuiltinType::Int)),
                    "prepared bool guard lowering at {span:?} should only render scalar guard-call results"
                );
                rendered
            }
            hir::ExprKind::Name(_) => {
                match self.emitter.input.resolution.expr_resolution(expr_id) {
                    Some(ValueResolution::Local(local))
                        if guard_binding.is_some_and(|binding| binding.local == *local) =>
                    {
                        guard_binding.expect("checked above").value.clone()
                    }
                    Some(ValueResolution::Local(local))
                        if self.cleanup_binding(*local).is_some() =>
                    {
                        self.cleanup_binding(*local).expect("checked above").clone()
                    }
                    Some(ValueResolution::Item(_)) | Some(ValueResolution::Import(_)) => {
                        if let Some(value) = guard_literal_bool(
                            self.emitter.input.hir,
                            self.emitter.input.resolution,
                            expr_id,
                        ) {
                            LoweredValue {
                                ty: Ty::Builtin(BuiltinType::Bool),
                                llvm_ty: "i1".to_owned(),
                                repr: if value { "true" } else { "false" }.to_owned(),
                            }
                        } else if let Some(value) = guard_literal_int(
                            self.emitter.input.hir,
                            self.emitter.input.resolution,
                            expr_id,
                        ) {
                            LoweredValue {
                                ty: Ty::Builtin(BuiltinType::Int),
                                llvm_ty: "i64".to_owned(),
                                repr: value.to_string(),
                            }
                        } else {
                            panic!(
                                "prepared bool guard lowering at {span:?} should only render supported item-backed guards"
                            )
                        }
                    }
                    Some(ValueResolution::Local(_))
                    | Some(ValueResolution::Param(_))
                    | Some(ValueResolution::ArrayLengthGeneric(_))
                    | Some(ValueResolution::SelfValue)
                    | Some(ValueResolution::Function(_))
                    | None => {
                        let rendered = if let Some((place, ty)) = guard_expr_place_with_ty(
                            self.emitter.input.hir,
                            self.emitter.input.resolution,
                            self.body,
                            &self.prepared.local_types,
                            None,
                            expr_id,
                        ) {
                            let rendered =
                                self.render_operand(output, &Operand::Place(place), span);
                            assert!(
                                ty.is_bool() || ty.compatible_with(&Ty::Builtin(BuiltinType::Int)),
                                "prepared bool guard lowering at {span:?} should only render bool or Int guard places"
                            );
                            rendered
                        } else {
                            let (ptr, ty) = self
                                .render_guard_projection_pointer(
                                    output,
                                    expr_id,
                                    span,
                                    guard_binding,
                                )
                                .unwrap_or_else(|| {
                                    panic!(
                                        "prepared bool guard lowering at {span:?} should only render resolved scalar guard places"
                                    )
                                });
                            assert!(
                                ty.is_bool() || ty.compatible_with(&Ty::Builtin(BuiltinType::Int)),
                                "prepared bool guard lowering at {span:?} should only render bool or Int guard places"
                            );
                            self.render_loaded_pointer_value(output, ptr, ty, span)
                        };
                        assert!(
                            rendered.ty.is_bool()
                                || rendered.ty.compatible_with(&Ty::Builtin(BuiltinType::Int)),
                            "prepared bool guard lowering at {span:?} should only render bool or Int guard places"
                        );
                        rendered
                    }
                }
            }
            hir::ExprKind::Member { .. } | hir::ExprKind::Bracket { .. } => {
                if let Some(value) = guard_literal_bool(
                    self.emitter.input.hir,
                    self.emitter.input.resolution,
                    expr_id,
                ) {
                    LoweredValue {
                        ty: Ty::Builtin(BuiltinType::Bool),
                        llvm_ty: "i1".to_owned(),
                        repr: if value { "true" } else { "false" }.to_owned(),
                    }
                } else if let Some(value) = guard_literal_int(
                    self.emitter.input.hir,
                    self.emitter.input.resolution,
                    expr_id,
                ) {
                    LoweredValue {
                        ty: Ty::Builtin(BuiltinType::Int),
                        llvm_ty: "i64".to_owned(),
                        repr: value.to_string(),
                    }
                } else {
                    let rendered = if let Some((place, ty)) = guard_expr_place_with_ty(
                        self.emitter.input.hir,
                        self.emitter.input.resolution,
                        self.body,
                        &self.prepared.local_types,
                        None,
                        expr_id,
                    ) {
                        let rendered = self.render_operand(output, &Operand::Place(place), span);
                        assert!(
                            ty.is_bool() || ty.compatible_with(&Ty::Builtin(BuiltinType::Int)),
                            "prepared bool guard lowering at {span:?} should only render bool or Int projection guards"
                        );
                        rendered
                    } else {
                        let (ptr, ty) = self
                            .render_guard_projection_pointer(
                                output,
                                expr_id,
                                span,
                                guard_binding,
                            )
                            .unwrap_or_else(|| {
                                panic!(
                                    "prepared bool guard lowering at {span:?} should only render supported scalar projection guards"
                                )
                            });
                        assert!(
                            ty.is_bool() || ty.compatible_with(&Ty::Builtin(BuiltinType::Int)),
                            "prepared bool guard lowering at {span:?} should only render bool or Int projection guards"
                        );
                        self.render_loaded_pointer_value(output, ptr, ty, span)
                    };
                    assert!(
                        rendered.ty.is_bool()
                            || rendered.ty.compatible_with(&Ty::Builtin(BuiltinType::Int)),
                        "prepared bool guard lowering at {span:?} should only render bool or Int projection guards"
                    );
                    rendered
                }
            }
            hir::ExprKind::Block(block_id) | hir::ExprKind::Unsafe(block_id) => {
                let tail = self
                    .render_cleanup_block_prefix(output, *block_id, span)
                    .unwrap_or_else(|| {
                        panic!(
                            "prepared bool guard lowering at {span:?} should only render block guard operands with tails"
                        )
                    });
                self.render_guard_scalar_expr(output, tail, span, guard_binding)
            }
            hir::ExprKind::Question(inner) | hir::ExprKind::Cast { expr: inner, .. } => {
                self.render_guard_scalar_expr(output, *inner, span, guard_binding)
            }
            _ => panic!(
                "prepared bool guard lowering at {span:?} should only render supported scalar guard expressions"
            ),
        }
    }

    pub(super) fn render_guard_loadable_expr(
        &mut self,
        output: &mut String,
        expr_id: hir::ExprId,
        span: Span,
        guard_binding: Option<&GuardBindingValue>,
    ) -> LoweredValue {
        if let Some(source_expr) = self.emitter.literal_source_expr(expr_id) {
            return self.render_guard_loadable_expr(output, source_expr, span, guard_binding);
        }

        match &self.emitter.input.hir.expr(expr_id).kind {
            hir::ExprKind::Binary {
                left,
                op: BinaryOp::Assign,
                right,
            } => {
                return self.render_guard_assignment_expr(
                    output,
                    *left,
                    *right,
                    span,
                    guard_binding,
                );
            }
            hir::ExprKind::Tuple(items) => {
                let tuple_ty = self
                    .emitter
                    .input
                    .typeck
                    .expr_ty(expr_id)
                    .cloned()
                    .unwrap_or_else(|| {
                        panic!(
                            "prepared bool guard lowering at {span:?} should have a resolved tuple literal type"
                        )
                    });
                let Ty::Tuple(expected_items) = &tuple_ty else {
                    panic!(
                        "prepared bool guard lowering at {span:?} should preserve tuple literal types"
                    );
                };
                assert_eq!(
                    expected_items.len(),
                    items.len(),
                    "prepared bool guard lowering at {span:?} should preserve tuple literal arity"
                );
                let rendered_items = items
                    .iter()
                    .zip(expected_items.iter())
                    .map(|(item, item_ty)| {
                        self.render_guard_expr_as_type(output, *item, item_ty, span, guard_binding)
                    })
                    .collect::<Vec<_>>();
                let llvm_ty = self
                    .emitter
                    .lower_llvm_type(&tuple_ty, span, "guard tuple value")
                    .expect("prepared guard tuple values should already have supported LLVM types");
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
                return LoweredValue {
                    ty: tuple_ty,
                    llvm_ty,
                    repr: aggregate,
                };
            }
            hir::ExprKind::Array(items) => {
                let array_ty = self
                    .emitter
                    .input
                    .typeck
                    .expr_ty(expr_id)
                    .cloned()
                    .unwrap_or_else(|| {
                        panic!(
                            "prepared bool guard lowering at {span:?} should have a resolved array literal type"
                        )
                    });
                let Ty::Array { element, len } = &array_ty else {
                    panic!(
                        "prepared bool guard lowering at {span:?} should preserve array literal types"
                    );
                };
                let known_len = known_array_len(len).expect(
                    "prepared bool guard lowering should only render concrete fixed-array literals",
                );
                assert_eq!(
                    known_len,
                    items.len(),
                    "prepared bool guard lowering at {span:?} should preserve array literal length"
                );
                let rendered_items = items
                    .iter()
                    .map(|item| {
                        self.render_guard_expr_as_type(
                            output,
                            *item,
                            element.as_ref(),
                            span,
                            guard_binding,
                        )
                    })
                    .collect::<Vec<_>>();
                let llvm_ty = self
                    .emitter
                    .lower_llvm_type(&array_ty, span, "guard array value")
                    .expect("prepared guard array values should already have supported LLVM types");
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
                return LoweredValue {
                    ty: array_ty,
                    llvm_ty,
                    repr: aggregate,
                };
            }
            hir::ExprKind::StructLiteral { fields, .. } => {
                let struct_ty = self
                    .emitter
                    .input
                    .typeck
                    .expr_ty(expr_id)
                    .cloned()
                    .unwrap_or_else(|| {
                        panic!(
                            "prepared bool guard lowering at {span:?} should have a resolved struct literal type"
                        )
                    });
                let field_layouts = self
                    .emitter
                    .struct_field_lowerings(&struct_ty, span, "guard struct value")
                    .unwrap_or_else(|_| {
                        panic!(
                            "prepared bool guard lowering at {span:?} should have a loadable struct literal layout"
                        )
                    });
                let llvm_ty = self
                    .emitter
                    .lower_llvm_type(&struct_ty, span, "guard struct value")
                    .unwrap_or_else(|_| {
                        panic!(
                            "prepared bool guard lowering at {span:?} should have a lowered struct literal type"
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
                                "prepared bool guard lowering at {span:?} should provide declared struct literal field `{}`",
                                field.name
                            )
                        });
                    let rendered = self.render_guard_expr_as_type(
                        output,
                        field.value,
                        field_ty,
                        span,
                        guard_binding,
                    );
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
                            "prepared bool guard lowering at {span:?} should provide every declared struct literal field"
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
                return LoweredValue {
                    ty: struct_ty,
                    llvm_ty,
                    repr: aggregate,
                };
            }
            hir::ExprKind::Block(block_id) | hir::ExprKind::Unsafe(block_id) => {
                let tail = self
                    .emitter
                    .input
                    .hir
                    .block(*block_id)
                    .tail
                    .unwrap_or_else(|| {
                        panic!(
                            "prepared bool guard lowering at {span:?} should only render block loadable guard expressions with tails"
                        )
                    });
                return self.render_guard_loadable_expr(output, tail, span, guard_binding);
            }
            hir::ExprKind::Question(inner) | hir::ExprKind::Cast { expr: inner, .. } => {
                return self.render_guard_loadable_expr(output, *inner, span, guard_binding);
            }
            hir::ExprKind::Unary {
                op: UnaryOp::Await,
                expr,
            } => {
                return self.render_guard_await_expr(output, *expr, span, guard_binding);
            }
            _ => {}
        }

        if let Some((place, ty)) = guard_expr_place_with_ty(
            self.emitter.input.hir,
            self.emitter.input.resolution,
            self.body,
            &self.prepared.local_types,
            None,
            expr_id,
        ) {
            assert!(
                !is_void_ty(&ty),
                "prepared bool guard lowering at {span:?} should only render valued loadable guard expressions"
            );
            return self.render_operand(output, &Operand::Place(place), span);
        }

        let (ptr, ty) = self
            .render_guard_projection_pointer(output, expr_id, span, guard_binding)
            .unwrap_or_else(|| {
                panic!(
                    "prepared bool guard lowering at {span:?} should only render supported loadable guard expressions"
                )
            });
        assert!(
            !is_void_ty(&ty),
            "prepared bool guard lowering at {span:?} should only render valued loadable guard expressions"
        );
        self.render_loaded_pointer_value(output, ptr, ty, span)
    }

    fn render_guard_callable_block_expr_as_type(
        &mut self,
        output: &mut String,
        block_id: hir::BlockId,
        expected_ty: &Ty,
        span: Span,
        guard_binding: Option<&GuardBindingValue>,
    ) -> LoweredValue {
        let binding_depth = self.cleanup_bindings.len();
        let closure_binding_depth = self.cleanup_capturing_closure_bindings.len();
        let tail = self
            .render_cleanup_block_prefix(output, block_id, span)
            .unwrap_or_else(|| {
                panic!(
                    "prepared bool guard lowering at {span:?} should only render callable block guard expressions with tails"
                )
            });
        let value = self.render_guard_expr_as_type(output, tail, expected_ty, span, guard_binding);
        self.cleanup_bindings.truncate(binding_depth);
        self.cleanup_capturing_closure_bindings
            .truncate(closure_binding_depth);
        value
    }

    fn render_guard_value_if_expr(
        &mut self,
        output: &mut String,
        condition_expr: hir::ExprId,
        then_branch: hir::BlockId,
        else_expr: hir::ExprId,
        expected_ty: &Ty,
        span: Span,
        guard_binding: Option<&GuardBindingValue>,
    ) -> LoweredValue {
        let condition = self.render_bool_guard_expr(output, condition_expr, span, guard_binding);
        let result_llvm_ty = self
            .emitter
            .lower_llvm_type(expected_ty, span, "guard if value")
            .expect("prepared bool guard lowering should lower guard if values");
        let result_slot = self.fresh_temp();
        let then_label = self.fresh_label("guard_if_then");
        let else_label = self.fresh_label("guard_if_else");
        let end_label = self.fresh_label("guard_if_end");
        let _ = writeln!(output, "  {result_slot} = alloca {result_llvm_ty}");
        let _ = writeln!(
            output,
            "  br i1 {}, label %{then_label}, label %{else_label}",
            condition.repr
        );

        let _ = writeln!(output, "{then_label}:");
        let binding_depth = self.cleanup_bindings.len();
        let closure_binding_depth = self.cleanup_capturing_closure_bindings.len();
        let then_tail = self
            .render_cleanup_block_prefix(output, then_branch, span)
            .unwrap_or_else(|| {
                panic!(
                    "prepared bool guard lowering at {span:?} should only render valued guard `if` branches with tails"
                )
            });
        let then_value =
            self.render_guard_expr_as_type(output, then_tail, expected_ty, span, guard_binding);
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
        let else_value =
            self.render_guard_expr_as_type(output, else_expr, expected_ty, span, guard_binding);
        let _ = writeln!(
            output,
            "  store {} {}, ptr {result_slot}",
            else_value.llvm_ty, else_value.repr
        );
        let _ = writeln!(output, "  br label %{end_label}");

        let _ = writeln!(output, "{end_label}:");
        self.render_loaded_pointer_value(output, result_slot, expected_ty.clone(), span)
    }

    fn render_guard_value_match_expr(
        &mut self,
        output: &mut String,
        value_expr: hir::ExprId,
        arms: &[hir::MatchArm],
        expected_ty: &Ty,
        span: Span,
        guard_binding: Option<&GuardBindingValue>,
    ) -> LoweredValue {
        let Some(scrutinee_ty) = self.emitter.input.typeck.expr_ty(value_expr) else {
            panic!("prepared bool guard lowering at {span:?} should type-check guard value matches")
        };

        if scrutinee_ty.is_bool() {
            let scrutinee = self.render_bool_guard_expr(output, value_expr, span, guard_binding);
            return self.render_guard_value_bool_match_expr(
                output,
                scrutinee,
                arms,
                expected_ty,
                span,
                guard_binding,
            );
        }

        if scrutinee_ty.compatible_with(&Ty::Builtin(BuiltinType::Int)) {
            let scrutinee = self.render_guard_scalar_expr(output, value_expr, span, guard_binding);
            return self.render_guard_value_integer_match_expr(
                output,
                scrutinee,
                arms,
                expected_ty,
                span,
                guard_binding,
            );
        }

        panic!("prepared functions should not contain unsupported guard value matches");
    }

    fn render_guard_value_bool_match_expr(
        &mut self,
        output: &mut String,
        scrutinee: LoweredValue,
        arms: &[hir::MatchArm],
        expected_ty: &Ty,
        span: Span,
        guard_binding: Option<&GuardBindingValue>,
    ) -> LoweredValue {
        let result_llvm_ty = self
            .emitter
            .lower_llvm_type(expected_ty, span, "guard match value")
            .expect("prepared bool guard lowering should lower guard match values");
        let result_slot = self.fresh_temp();
        let end_label = self.fresh_label("guard_match_end");
        let _ = writeln!(output, "  {result_slot} = alloca {result_llvm_ty}");

        for (index, arm) in arms.iter().enumerate() {
            let pattern = supported_bool_match_pattern(
                self.emitter.input.hir,
                self.emitter.input.resolution,
                arm.pattern,
            )
            .unwrap_or_else(|| {
                panic!("prepared bool guard lowering at {span:?} should only render supported bool guard-match patterns")
            });
            let body_label = self.fresh_label("guard_match_arm");
            let next_label = if index + 1 == arms.len() {
                end_label.clone()
            } else {
                self.fresh_label("guard_match_next")
            };
            let binding_local = match pattern_kind(self.emitter.input.hir, arm.pattern) {
                PatternKind::Binding(local) => Some(*local),
                _ => None,
            };

            if let Some(local) = binding_local {
                self.cleanup_bindings.push(GuardBindingValue {
                    local,
                    value: scrutinee.clone(),
                });
            }

            match pattern {
                SupportedBoolMatchPattern::True | SupportedBoolMatchPattern::False => {
                    let matched_label = if arm.guard.is_some() {
                        self.fresh_label("guard_match_guard")
                    } else {
                        body_label.clone()
                    };
                    let condition = match pattern {
                        SupportedBoolMatchPattern::True => scrutinee.repr.clone(),
                        SupportedBoolMatchPattern::False => {
                            let temp = self.fresh_temp();
                            let _ = writeln!(
                                output,
                                "  {temp} = icmp eq {} {}, false",
                                scrutinee.llvm_ty, scrutinee.repr
                            );
                            temp
                        }
                        SupportedBoolMatchPattern::CatchAll => unreachable!(
                            "guard match-value lowering should handle bool catch-all separately"
                        ),
                    };
                    let _ = writeln!(
                        output,
                        "  br i1 {condition}, label %{matched_label}, label %{next_label}"
                    );
                    if let Some(guard) = arm.guard {
                        let _ = writeln!(output, "{matched_label}:");
                        let guard = self.render_bool_guard_expr(output, guard, span, guard_binding);
                        let _ = writeln!(
                            output,
                            "  br i1 {}, label %{body_label}, label %{next_label}",
                            guard.repr
                        );
                    }
                }
                SupportedBoolMatchPattern::CatchAll => {
                    if let Some(guard) = arm.guard {
                        let guard = self.render_bool_guard_expr(output, guard, span, guard_binding);
                        let _ = writeln!(
                            output,
                            "  br i1 {}, label %{body_label}, label %{next_label}",
                            guard.repr
                        );
                    } else {
                        let _ = writeln!(output, "  br label %{body_label}");
                    }
                }
            }

            let _ = writeln!(output, "{body_label}:");
            let arm_value =
                self.render_guard_expr_as_type(output, arm.body, expected_ty, span, guard_binding);
            let _ = writeln!(
                output,
                "  store {} {}, ptr {result_slot}",
                arm_value.llvm_ty, arm_value.repr
            );
            let _ = writeln!(output, "  br label %{end_label}");

            if binding_local.is_some() {
                self.cleanup_bindings.pop();
            }

            if next_label != end_label {
                let _ = writeln!(output, "{next_label}:");
            }

            if matches!(pattern, SupportedBoolMatchPattern::CatchAll) && arm.guard.is_none() {
                break;
            }
        }

        let _ = writeln!(output, "{end_label}:");
        self.render_loaded_pointer_value(output, result_slot, expected_ty.clone(), span)
    }

    fn render_guard_value_integer_match_expr(
        &mut self,
        output: &mut String,
        scrutinee: LoweredValue,
        arms: &[hir::MatchArm],
        expected_ty: &Ty,
        span: Span,
        guard_binding: Option<&GuardBindingValue>,
    ) -> LoweredValue {
        let result_llvm_ty = self
            .emitter
            .lower_llvm_type(expected_ty, span, "guard match value")
            .expect("prepared bool guard lowering should lower guard match values");
        let result_slot = self.fresh_temp();
        let end_label = self.fresh_label("guard_match_end");
        let _ = writeln!(output, "  {result_slot} = alloca {result_llvm_ty}");

        for (index, arm) in arms.iter().enumerate() {
            let pattern = supported_cleanup_integer_match_pattern(
                self.emitter.input.hir,
                self.emitter.input.resolution,
                arm.pattern,
            )
            .unwrap_or_else(|| {
                panic!("prepared bool guard lowering at {span:?} should only render supported integer guard-match patterns")
            });
            let body_label = self.fresh_label("guard_match_arm");
            let next_label = if index + 1 == arms.len() {
                end_label.clone()
            } else {
                self.fresh_label("guard_match_next")
            };
            let binding_local = match pattern_kind(self.emitter.input.hir, arm.pattern) {
                PatternKind::Binding(local) => Some(*local),
                _ => None,
            };

            if let Some(local) = binding_local {
                self.cleanup_bindings.push(GuardBindingValue {
                    local,
                    value: scrutinee.clone(),
                });
            }

            match &pattern {
                SupportedIntegerMatchPattern::Literal(value) => {
                    let matched_label = if arm.guard.is_some() {
                        self.fresh_label("guard_match_guard")
                    } else {
                        body_label.clone()
                    };
                    let condition = self.fresh_temp();
                    let _ = writeln!(
                        output,
                        "  {condition} = icmp eq {} {}, {}",
                        scrutinee.llvm_ty, scrutinee.repr, value
                    );
                    let _ = writeln!(
                        output,
                        "  br i1 {condition}, label %{matched_label}, label %{next_label}"
                    );
                    if let Some(guard) = arm.guard {
                        let _ = writeln!(output, "{matched_label}:");
                        let guard = self.render_bool_guard_expr(output, guard, span, guard_binding);
                        let _ = writeln!(
                            output,
                            "  br i1 {}, label %{body_label}, label %{next_label}",
                            guard.repr
                        );
                    }
                }
                SupportedIntegerMatchPattern::CatchAll => {
                    if let Some(guard) = arm.guard {
                        let guard = self.render_bool_guard_expr(output, guard, span, guard_binding);
                        let _ = writeln!(
                            output,
                            "  br i1 {}, label %{body_label}, label %{next_label}",
                            guard.repr
                        );
                    } else {
                        let _ = writeln!(output, "  br label %{body_label}");
                    }
                }
            }

            let _ = writeln!(output, "{body_label}:");
            let arm_value =
                self.render_guard_expr_as_type(output, arm.body, expected_ty, span, guard_binding);
            let _ = writeln!(
                output,
                "  store {} {}, ptr {result_slot}",
                arm_value.llvm_ty, arm_value.repr
            );
            let _ = writeln!(output, "  br label %{end_label}");

            if binding_local.is_some() {
                self.cleanup_bindings.pop();
            }

            if next_label != end_label {
                let _ = writeln!(output, "{next_label}:");
            }

            if matches!(pattern, SupportedIntegerMatchPattern::CatchAll) && arm.guard.is_none() {
                break;
            }
        }

        let _ = writeln!(output, "{end_label}:");
        self.render_loaded_pointer_value(output, result_slot, expected_ty.clone(), span)
    }

    fn render_guard_expr_as_type(
        &mut self,
        output: &mut String,
        expr_id: hir::ExprId,
        expected_ty: &Ty,
        span: Span,
        guard_binding: Option<&GuardBindingValue>,
    ) -> LoweredValue {
        if matches!(expected_ty, Ty::Callable { .. }) {
            if let hir::ExprKind::Block(block_id) | hir::ExprKind::Unsafe(block_id) =
                &self.emitter.input.hir.expr(expr_id).kind
            {
                return self.render_guard_callable_block_expr_as_type(
                    output,
                    *block_id,
                    expected_ty,
                    span,
                    guard_binding,
                );
            }
        }

        if let hir::ExprKind::If {
            condition,
            then_branch,
            else_branch: Some(other),
        } = &self.emitter.input.hir.expr(expr_id).kind
        {
            return self.render_guard_value_if_expr(
                output,
                *condition,
                *then_branch,
                *other,
                expected_ty,
                span,
                guard_binding,
            );
        }

        if let hir::ExprKind::Match { value, arms } = &self.emitter.input.hir.expr(expr_id).kind {
            return self.render_guard_value_match_expr(
                output,
                *value,
                arms,
                expected_ty,
                span,
                guard_binding,
            );
        }

        if expected_ty.is_bool() {
            let rendered = self.render_bool_guard_expr(output, expr_id, span, guard_binding);
            assert!(
                expected_ty.compatible_with(&rendered.ty),
                "prepared bool guard lowering at {span:?} should only render compatible bool guard literal elements"
            );
            rendered
        } else if expected_ty.compatible_with(&Ty::Builtin(BuiltinType::Int)) {
            let rendered = self.render_guard_scalar_expr(output, expr_id, span, guard_binding);
            assert!(
                expected_ty.compatible_with(&rendered.ty),
                "prepared bool guard lowering at {span:?} should only render compatible Int guard literal elements"
            );
            rendered
        } else {
            let rendered = self.render_guard_loadable_expr(output, expr_id, span, guard_binding);
            assert!(
                expected_ty.compatible_with(&rendered.ty),
                "prepared bool guard lowering at {span:?} should only render compatible loadable guard literal elements"
            );
            rendered
        }
    }

    fn render_guard_call_arg(
        &mut self,
        output: &mut String,
        arg: &hir::CallArg,
        param_ty: &Ty,
        span: Span,
        guard_binding: Option<&GuardBindingValue>,
    ) -> String {
        let expr_id = guard_call_arg_expr(arg);
        let rendered = match guard_scalar_kind_for_ty(
            self.emitter.input.hir,
            self.emitter.input.resolution,
            param_ty,
        ) {
            Some(GuardScalarKind::Bool) => {
                let rendered = self.render_bool_guard_expr(output, expr_id, span, guard_binding);
                assert!(
                    rendered.ty.is_bool(),
                    "prepared bool guard lowering at {span:?} should only render compatible bool guard-call arguments"
                );
                rendered
            }
            Some(GuardScalarKind::Int) => {
                let rendered = self.render_guard_scalar_expr(output, expr_id, span, guard_binding);
                assert!(
                    rendered.ty.compatible_with(&Ty::Builtin(BuiltinType::Int)),
                    "prepared bool guard lowering at {span:?} should only render compatible Int guard-call arguments"
                );
                rendered
            }
            None => self.render_guard_expr_as_type(output, expr_id, param_ty, span, guard_binding),
        };
        assert!(
            param_ty.compatible_with(&rendered.ty),
            "prepared bool guard lowering at {span:?} should only render compatible guard-call arguments"
        );
        format!("{} {}", rendered.llvm_ty, rendered.repr)
    }

    fn render_guard_direct_capturing_closure_call(
        &mut self,
        output: &mut String,
        closure_id: mir::ClosureId,
        args: &[hir::CallArg],
        span: Span,
        guard_binding: Option<&GuardBindingValue>,
    ) -> LoweredValue {
        let closure = self.body.closure(closure_id);
        let closure_ty = self
            .emitter
            .input
            .typeck
            .expr_ty(closure.expr)
            .cloned()
            .expect(
                "prepared bool guard lowering should preserve direct local capturing closure callable types",
            );
        let Ty::Callable { params, ret } = &closure_ty else {
            panic!(
                "prepared bool guard lowering at {span:?} should only treat callable capturing closures as guard callees"
            );
        };
        assert!(
            params.len() == args.len()
                && args
                    .iter()
                    .all(|arg| matches!(arg, hir::CallArg::Positional(_))),
            "prepared bool guard lowering at {span:?} should only render positional capturing-closure guard-call arguments matching the callable arity"
        );
        let return_ty = ret.as_ref().clone();
        assert!(
            !is_void_ty(&return_ty),
            "prepared bool guard lowering at {span:?} should only render valued capturing-closure guard calls"
        );

        let mut rendered_args = Vec::with_capacity(closure.captures.len() + args.len());
        for capture in &closure.captures {
            let rendered =
                self.render_operand(output, &Operand::Place(Place::local(capture.local)), span);
            rendered_args.push(format!("{} {}", rendered.llvm_ty, rendered.repr));
        }
        for (arg, param_ty) in args.iter().zip(params.iter()) {
            rendered_args.push(self.render_guard_call_arg(
                output,
                arg,
                param_ty,
                span,
                guard_binding,
            ));
        }

        let rendered_args = rendered_args.join(", ");
        let return_llvm_ty = self
            .emitter
            .lower_llvm_type(&return_ty, span, "guard call result")
            .expect(
                "prepared bool guard lowering should only emit lowered capturing-closure guard results",
            );
        let callee_name = closure_llvm_name(&self.prepared.signature.llvm_name, closure_id);
        let temp = self.fresh_temp();
        let _ = writeln!(
            output,
            "  {temp} = call {return_llvm_ty} @{callee_name}({rendered_args})"
        );
        LoweredValue {
            ty: return_ty,
            llvm_ty: return_llvm_ty,
            repr: temp,
        }
    }

    fn render_guard_bound_if_capturing_closure_call(
        &mut self,
        output: &mut String,
        condition: LoweredValue,
        then_closure: mir::ClosureId,
        else_closure: mir::ClosureId,
        args: &[hir::CallArg],
        span: Span,
        guard_binding: Option<&GuardBindingValue>,
    ) -> LoweredValue {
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
                "prepared bool guard lowering should preserve callable return types for shared-local control-flow bindings",
            );
        let return_llvm_ty = self
            .emitter
            .lower_llvm_type(&return_ty, span, "guard call result")
            .expect("prepared bool guard lowering should only emit lowered guard call results");
        let result_slot = self.fresh_temp();
        let _ = writeln!(output, "  {result_slot} = alloca {return_llvm_ty}");
        let then_label = self.fresh_label("guard_call_if_then");
        let else_label = self.fresh_label("guard_call_if_else");
        let end_label = self.fresh_label("guard_call_if_end");
        let _ = writeln!(
            output,
            "  br i1 {}, label %{then_label}, label %{else_label}",
            condition.repr
        );

        let _ = writeln!(output, "{then_label}:");
        let then_value = self.render_guard_direct_capturing_closure_call(
            output,
            then_closure,
            args,
            span,
            guard_binding,
        );
        let _ = writeln!(
            output,
            "  store {} {}, ptr {result_slot}",
            then_value.llvm_ty, then_value.repr
        );
        let _ = writeln!(output, "  br label %{end_label}");

        let _ = writeln!(output, "{else_label}:");
        let else_value = self.render_guard_direct_capturing_closure_call(
            output,
            else_closure,
            args,
            span,
            guard_binding,
        );
        let _ = writeln!(
            output,
            "  store {} {}, ptr {result_slot}",
            else_value.llvm_ty, else_value.repr
        );
        let _ = writeln!(output, "  br label %{end_label}");

        let _ = writeln!(output, "{end_label}:");
        self.render_loaded_pointer_value(output, result_slot, return_ty, span)
    }

    fn render_guard_bound_integer_match_capturing_closure_call(
        &mut self,
        output: &mut String,
        scrutinee: LoweredValue,
        arms: &[CleanupIntegerCapturingClosureMatchArm],
        fallback_closure: mir::ClosureId,
        args: &[hir::CallArg],
        span: Span,
        guard_binding: Option<&GuardBindingValue>,
    ) -> LoweredValue {
        let return_ty = self
            .emitter
            .input
            .typeck
            .expr_ty(self.body.closure(fallback_closure).expr)
            .and_then(|ty| match ty {
                Ty::Callable { ret, .. } => Some(ret.as_ref().clone()),
                _ => None,
            })
            .expect(
                "prepared bool guard lowering should preserve callable return types for shared-local match bindings",
            );
        let return_llvm_ty = self
            .emitter
            .lower_llvm_type(&return_ty, span, "guard call result")
            .expect("prepared bool guard lowering should only emit lowered guard call results");
        let result_slot = self.fresh_temp();
        let _ = writeln!(output, "  {result_slot} = alloca {return_llvm_ty}");
        let end_label = self.fresh_label("guard_call_match_end");
        let fallback_label = self.fresh_label("guard_call_match_fallback");
        let dispatch_labels = (0..arms.len())
            .map(|_| self.fresh_label("guard_call_match_dispatch"))
            .collect::<Vec<_>>();
        let arm_labels = (0..arms.len())
            .map(|_| self.fresh_label("guard_call_match_arm"))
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
            let value = self.render_guard_direct_capturing_closure_call(
                output,
                arm.closure_id,
                args,
                span,
                guard_binding,
            );
            let _ = writeln!(
                output,
                "  store {} {}, ptr {result_slot}",
                value.llvm_ty, value.repr
            );
            let _ = writeln!(output, "  br label %{end_label}");
        }

        let _ = writeln!(output, "{fallback_label}:");
        let value = self.render_guard_direct_capturing_closure_call(
            output,
            fallback_closure,
            args,
            span,
            guard_binding,
        );
        let _ = writeln!(
            output,
            "  store {} {}, ptr {result_slot}",
            value.llvm_ty, value.repr
        );
        let _ = writeln!(output, "  br label %{end_label}");

        let _ = writeln!(output, "{end_label}:");
        self.render_loaded_pointer_value(output, result_slot, return_ty, span)
    }

    fn render_guard_bound_tagged_match_capturing_closure_call(
        &mut self,
        output: &mut String,
        tag: LoweredValue,
        closures: &[mir::ClosureId],
        args: &[hir::CallArg],
        span: Span,
        guard_binding: Option<&GuardBindingValue>,
    ) -> LoweredValue {
        let fallback_closure = *closures
            .last()
            .expect("supported cleanup tagged match bindings should preserve at least one arm");
        let return_ty = self
            .emitter
            .input
            .typeck
            .expr_ty(self.body.closure(fallback_closure).expr)
            .and_then(|ty| match ty {
                Ty::Callable { ret, .. } => Some(ret.as_ref().clone()),
                _ => None,
            })
            .expect(
                "prepared bool guard lowering should preserve callable return types for tagged match bindings",
            );
        let return_llvm_ty = self
            .emitter
            .lower_llvm_type(&return_ty, span, "guard call result")
            .expect("prepared bool guard lowering should only emit lowered guard call results");
        let result_slot = self.fresh_temp();
        let _ = writeln!(output, "  {result_slot} = alloca {return_llvm_ty}");
        let end_label = self.fresh_label("guard_call_match_end");
        let fallback_label = self.fresh_label("guard_call_match_fallback");
        let dispatch_labels = (0..closures.len())
            .map(|_| self.fresh_label("guard_call_match_dispatch"))
            .collect::<Vec<_>>();
        let arm_labels = (0..closures.len())
            .map(|_| self.fresh_label("guard_call_match_arm"))
            .collect::<Vec<_>>();
        let opcode = compare_opcode(BinaryOp::EqEq, &tag.ty);

        if closures.is_empty() {
            let _ = writeln!(output, "  br label %{fallback_label}");
        } else {
            for index in 0..closures.len() {
                if index > 0 {
                    let _ = writeln!(output, "{}:", dispatch_labels[index]);
                }
                let compare = self.fresh_temp();
                let _ = writeln!(
                    output,
                    "  {compare} = {opcode} {} {}, {}",
                    tag.llvm_ty, tag.repr, index
                );
                let false_target = if index + 1 == closures.len() {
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

        for (closure_id, arm_label) in closures.iter().zip(arm_labels.iter()) {
            let _ = writeln!(output, "{arm_label}:");
            let value = self.render_guard_direct_capturing_closure_call(
                output,
                *closure_id,
                args,
                span,
                guard_binding,
            );
            let _ = writeln!(
                output,
                "  store {} {}, ptr {result_slot}",
                value.llvm_ty, value.repr
            );
            let _ = writeln!(output, "  br label %{end_label}");
        }

        let _ = writeln!(output, "{fallback_label}:");
        let value = self.render_guard_direct_capturing_closure_call(
            output,
            fallback_closure,
            args,
            span,
            guard_binding,
        );
        let _ = writeln!(
            output,
            "  store {} {}, ptr {result_slot}",
            value.llvm_ty, value.repr
        );
        let _ = writeln!(output, "  br label %{end_label}");

        let _ = writeln!(output, "{end_label}:");
        self.render_loaded_pointer_value(output, result_slot, return_ty, span)
    }

    fn render_guard_call_value(
        &mut self,
        output: &mut String,
        callee_expr: hir::ExprId,
        args: &[hir::CallArg],
        span: Span,
        guard_binding: Option<&GuardBindingValue>,
    ) -> LoweredValue {
        if let Some(CleanupCapturingClosureBindingValue::TaggedMatch {
            tag: Some(tag),
            closures,
        }) = cleanup_bound_capturing_closure_value_for_expr(
            self.emitter.input.hir,
            self.emitter.input.resolution,
            &self.cleanup_capturing_closure_bindings,
            callee_expr,
        ) {
            return self.render_guard_bound_tagged_match_capturing_closure_call(
                output,
                tag,
                &closures,
                args,
                span,
                guard_binding,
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
            return self.render_guard_bound_if_capturing_closure_call(
                output,
                scrutinee,
                true_closure,
                false_closure,
                args,
                span,
                guard_binding,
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
            return self.render_guard_bound_integer_match_capturing_closure_call(
                output,
                scrutinee,
                &arms,
                fallback_closure,
                args,
                span,
                guard_binding,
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
            return self.render_guard_bound_if_capturing_closure_call(
                output,
                condition,
                then_closure,
                else_closure,
                args,
                span,
                guard_binding,
            );
        }

        if let hir::ExprKind::Block(block_id) | hir::ExprKind::Unsafe(block_id) =
            &self.emitter.input.hir.expr(callee_expr).kind
        {
            return self.render_guard_call_block_expr(output, *block_id, args, span, guard_binding);
        }

        if let hir::ExprKind::If {
            condition,
            then_branch,
            else_branch: Some(other),
        } = &self.emitter.input.hir.expr(callee_expr).kind
        {
            let return_ty = self
                .guard_call_callee_return_ty(callee_expr, span)
                .unwrap_or_else(|| {
                    panic!(
                        "prepared bool guard lowering at {span:?} should only recurse through callable guard-if callees"
                    )
                });
            return self.render_guard_call_if_expr(
                output,
                *condition,
                *then_branch,
                *other,
                args,
                &return_ty,
                span,
                guard_binding,
            );
        }

        if let hir::ExprKind::Match { value, arms } = &self.emitter.input.hir.expr(callee_expr).kind
        {
            let return_ty = self
                .guard_call_callee_return_ty(callee_expr, span)
                .unwrap_or_else(|| {
                    panic!(
                        "prepared bool guard lowering at {span:?} should only recurse through callable guard-match callees"
                    )
                });
            return self.render_guard_call_match_expr(
                output,
                *value,
                arms,
                args,
                &return_ty,
                span,
                guard_binding,
            );
        }

        if let Some(function) = guard_direct_callee_function(
            self.emitter.input.hir,
            self.emitter.input.resolution,
            callee_expr,
        ) {
            let signature = self.emitter.signatures.get(&function).unwrap_or_else(|| {
                panic!(
                    "prepared bool guard lowering at {span:?} should resolve guard-call signatures"
                )
            });
            assert!(
                !is_void_ty(&signature.return_ty),
                "prepared bool guard lowering at {span:?} should only render valued guard calls"
            );
            let ordered_args = ordered_guard_call_args(args, signature).unwrap_or_else(|| {
                panic!(
                    "prepared bool guard lowering at {span:?} should preserve direct guard-call argument mapping"
                )
            });
            let rendered_args = ordered_args
                .into_iter()
                .zip(signature.params.iter())
                .map(|(arg, param)| {
                    self.render_guard_call_arg(output, arg, &param.ty, span, guard_binding)
                })
                .collect::<Vec<_>>()
                .join(", ");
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
            return LoweredValue {
                ty,
                llvm_ty: signature.return_llvm_ty.clone(),
                repr: temp,
            };
        }

        if let Some(closure_id) =
            self.supported_direct_local_capturing_closure_for_expr(callee_expr)
        {
            return self.render_guard_direct_capturing_closure_call(
                output,
                closure_id,
                args,
                span,
                guard_binding,
            );
        }

        if let Some(closure_id) = supported_direct_local_capturing_closure_callee_closure(
            self.emitter.input.hir,
            self.emitter.input.resolution,
            self.body,
            &self.prepared.direct_local_capturing_closures,
            &self.cleanup_capturing_closure_bindings,
            callee_expr,
        ) {
            return self.render_guard_direct_capturing_closure_call(
                output,
                closure_id,
                args,
                span,
                guard_binding,
            );
        }

        let callee_ty = self
            .emitter
            .input
            .typeck
            .expr_ty(callee_expr)
            .cloned()
            .unwrap_or_else(|| {
                panic!(
                    "prepared bool guard lowering at {span:?} should type-check callable guard callees"
                )
            });
        let callee =
            self.render_guard_expr_as_type(output, callee_expr, &callee_ty, span, guard_binding);
        let Ty::Callable { params, ret } = &callee.ty else {
            panic!(
                "prepared bool guard lowering at {span:?} should only render direct resolved guard calls or callable guard values"
            );
        };
        assert!(
            params.len() == args.len()
                && args
                    .iter()
                    .all(|arg| matches!(arg, hir::CallArg::Positional(_))),
            "prepared bool guard lowering at {span:?} should only render positional callable guard-call arguments matching the callable arity"
        );
        let return_ty = ret.as_ref().clone();
        assert!(
            !is_void_ty(&return_ty),
            "prepared bool guard lowering at {span:?} should only render valued callable guard calls"
        );
        let rendered_args = args
            .iter()
            .zip(params.iter())
            .map(|(arg, param_ty)| {
                self.render_guard_call_arg(output, arg, param_ty, span, guard_binding)
            })
            .collect::<Vec<_>>()
            .join(", ");
        let return_llvm_ty = self
            .emitter
            .lower_llvm_type(&return_ty, span, "guard call result")
            .expect("prepared bool guard lowering should only emit lowered callable guard results");
        let temp = self
            .render_indirect_callable_call(output, &callee, &rendered_args, &return_llvm_ty)
            .expect("a valued guard call should produce a result temp");
        LoweredValue {
            ty: return_ty,
            llvm_ty: return_llvm_ty,
            repr: temp,
        }
    }

    fn guard_call_callee_return_ty(&self, callee_expr: hir::ExprId, span: Span) -> Option<Ty> {
        let callee_ty = self.emitter.input.typeck.expr_ty(callee_expr)?.clone();
        let Ty::Callable { ret, .. } = callee_ty else {
            panic!(
                "prepared bool guard lowering at {span:?} should only recurse through callable guard callees"
            );
        };
        let return_ty = ret.as_ref().clone();
        assert!(
            !is_void_ty(&return_ty),
            "prepared bool guard lowering at {span:?} should only recurse through valued guard callees"
        );
        Some(return_ty)
    }

    fn render_guard_call_block_expr(
        &mut self,
        output: &mut String,
        block_id: hir::BlockId,
        args: &[hir::CallArg],
        span: Span,
        guard_binding: Option<&GuardBindingValue>,
    ) -> LoweredValue {
        if let Some(tail) = callable_elided_block_tail_expr(
            self.emitter.input.hir,
            self.emitter.input.resolution,
            block_id,
        ) {
            return self.render_guard_call_value(output, tail, args, span, guard_binding);
        }

        let binding_depth = self.cleanup_bindings.len();
        let closure_binding_depth = self.cleanup_capturing_closure_bindings.len();
        let tail = self
            .render_cleanup_block_prefix(output, block_id, span)
            .unwrap_or_else(|| {
                panic!(
                    "prepared bool guard lowering at {span:?} should only render callable guard blocks with tails"
                )
            });
        let value = self.render_guard_call_value(output, tail, args, span, guard_binding);
        self.cleanup_bindings.truncate(binding_depth);
        self.cleanup_capturing_closure_bindings
            .truncate(closure_binding_depth);
        value
    }

    fn render_guard_call_if_expr(
        &mut self,
        output: &mut String,
        condition_expr: hir::ExprId,
        then_branch: hir::BlockId,
        else_expr: hir::ExprId,
        args: &[hir::CallArg],
        return_ty: &Ty,
        span: Span,
        guard_binding: Option<&GuardBindingValue>,
    ) -> LoweredValue {
        let condition = self.render_bool_guard_expr(output, condition_expr, span, guard_binding);
        let return_llvm_ty = self
            .emitter
            .lower_llvm_type(return_ty, span, "guard call result")
            .expect("prepared bool guard lowering should lower guard-call if results");
        let result_slot = self.fresh_temp();
        let then_label = self.fresh_label("guard_call_if_then");
        let else_label = self.fresh_label("guard_call_if_else");
        let end_label = self.fresh_label("guard_call_if_end");
        let _ = writeln!(output, "  {result_slot} = alloca {return_llvm_ty}");
        let _ = writeln!(
            output,
            "  br i1 {}, label %{then_label}, label %{else_label}",
            condition.repr
        );

        let _ = writeln!(output, "{then_label}:");
        let then_value =
            self.render_guard_call_block_expr(output, then_branch, args, span, guard_binding);
        let _ = writeln!(
            output,
            "  store {} {}, ptr {result_slot}",
            then_value.llvm_ty, then_value.repr
        );
        let _ = writeln!(output, "  br label %{end_label}");

        let _ = writeln!(output, "{else_label}:");
        let else_value = self.render_guard_call_value(output, else_expr, args, span, guard_binding);
        let _ = writeln!(
            output,
            "  store {} {}, ptr {result_slot}",
            else_value.llvm_ty, else_value.repr
        );
        let _ = writeln!(output, "  br label %{end_label}");

        let _ = writeln!(output, "{end_label}:");
        self.render_loaded_pointer_value(output, result_slot, return_ty.clone(), span)
    }

    fn render_guard_call_match_expr(
        &mut self,
        output: &mut String,
        value_expr: hir::ExprId,
        arms: &[hir::MatchArm],
        args: &[hir::CallArg],
        return_ty: &Ty,
        span: Span,
        guard_binding: Option<&GuardBindingValue>,
    ) -> LoweredValue {
        let Some(scrutinee_ty) = self.emitter.input.typeck.expr_ty(value_expr) else {
            panic!("prepared bool guard lowering at {span:?} should type-check guard call matches")
        };

        if scrutinee_ty.is_bool() {
            let scrutinee = self.render_bool_guard_expr(output, value_expr, span, guard_binding);
            return self.render_guard_call_bool_match_expr(
                output,
                scrutinee,
                arms,
                args,
                return_ty,
                span,
                guard_binding,
            );
        }

        if scrutinee_ty.compatible_with(&Ty::Builtin(BuiltinType::Int)) {
            let scrutinee = self.render_guard_scalar_expr(output, value_expr, span, guard_binding);
            return self.render_guard_call_integer_match_expr(
                output,
                scrutinee,
                arms,
                args,
                return_ty,
                span,
                guard_binding,
            );
        }

        panic!("prepared functions should not contain unsupported guard call matches");
    }

    fn render_guard_call_bool_match_expr(
        &mut self,
        output: &mut String,
        scrutinee: LoweredValue,
        arms: &[hir::MatchArm],
        args: &[hir::CallArg],
        return_ty: &Ty,
        span: Span,
        guard_binding: Option<&GuardBindingValue>,
    ) -> LoweredValue {
        let return_llvm_ty = self
            .emitter
            .lower_llvm_type(return_ty, span, "guard call result")
            .expect("prepared bool guard lowering should lower guard-call match results");
        let result_slot = self.fresh_temp();
        let end_label = self.fresh_label("guard_call_match_end");
        let _ = writeln!(output, "  {result_slot} = alloca {return_llvm_ty}");

        for (index, arm) in arms.iter().enumerate() {
            let pattern = supported_bool_match_pattern(
                self.emitter.input.hir,
                self.emitter.input.resolution,
                arm.pattern,
            )
            .unwrap_or_else(|| {
                panic!("prepared bool guard lowering at {span:?} should only render supported bool guard-call match patterns")
            });
            let body_label = self.fresh_label("guard_call_match_arm");
            let next_label = if index + 1 == arms.len() {
                end_label.clone()
            } else {
                self.fresh_label("guard_call_match_next")
            };
            let binding_local = match pattern_kind(self.emitter.input.hir, arm.pattern) {
                PatternKind::Binding(local) => Some(*local),
                _ => None,
            };

            if let Some(local) = binding_local {
                self.cleanup_bindings.push(GuardBindingValue {
                    local,
                    value: scrutinee.clone(),
                });
            }

            match pattern {
                SupportedBoolMatchPattern::True | SupportedBoolMatchPattern::False => {
                    let matched_label = if arm.guard.is_some() {
                        self.fresh_label("guard_call_match_guard")
                    } else {
                        body_label.clone()
                    };
                    let condition = match pattern {
                        SupportedBoolMatchPattern::True => scrutinee.repr.clone(),
                        SupportedBoolMatchPattern::False => {
                            let temp = self.fresh_temp();
                            let _ = writeln!(
                                output,
                                "  {temp} = icmp eq {} {}, false",
                                scrutinee.llvm_ty, scrutinee.repr
                            );
                            temp
                        }
                        SupportedBoolMatchPattern::CatchAll => unreachable!(),
                    };
                    let _ = writeln!(
                        output,
                        "  br i1 {condition}, label %{matched_label}, label %{next_label}"
                    );
                    if let Some(guard) = arm.guard {
                        let _ = writeln!(output, "{matched_label}:");
                        let guard = self.render_bool_guard_expr(output, guard, span, guard_binding);
                        let _ = writeln!(
                            output,
                            "  br i1 {}, label %{body_label}, label %{next_label}",
                            guard.repr
                        );
                    }
                }
                SupportedBoolMatchPattern::CatchAll => {
                    if let Some(guard) = arm.guard {
                        let guard = self.render_bool_guard_expr(output, guard, span, guard_binding);
                        let _ = writeln!(
                            output,
                            "  br i1 {}, label %{body_label}, label %{next_label}",
                            guard.repr
                        );
                    } else {
                        let _ = writeln!(output, "  br label %{body_label}");
                    }
                }
            }

            let _ = writeln!(output, "{body_label}:");
            let arm_value =
                self.render_guard_call_value(output, arm.body, args, span, guard_binding);
            let _ = writeln!(
                output,
                "  store {} {}, ptr {result_slot}",
                arm_value.llvm_ty, arm_value.repr
            );
            let _ = writeln!(output, "  br label %{end_label}");

            if binding_local.is_some() {
                self.cleanup_bindings.pop();
            }

            if next_label != end_label {
                let _ = writeln!(output, "{next_label}:");
            }

            if matches!(pattern, SupportedBoolMatchPattern::CatchAll) && arm.guard.is_none() {
                break;
            }
        }

        let _ = writeln!(output, "{end_label}:");
        self.render_loaded_pointer_value(output, result_slot, return_ty.clone(), span)
    }

    fn render_guard_call_integer_match_expr(
        &mut self,
        output: &mut String,
        scrutinee: LoweredValue,
        arms: &[hir::MatchArm],
        args: &[hir::CallArg],
        return_ty: &Ty,
        span: Span,
        guard_binding: Option<&GuardBindingValue>,
    ) -> LoweredValue {
        let return_llvm_ty = self
            .emitter
            .lower_llvm_type(return_ty, span, "guard call result")
            .expect("prepared bool guard lowering should lower guard-call match results");
        let result_slot = self.fresh_temp();
        let end_label = self.fresh_label("guard_call_match_end");
        let _ = writeln!(output, "  {result_slot} = alloca {return_llvm_ty}");

        for (index, arm) in arms.iter().enumerate() {
            let pattern = supported_cleanup_integer_match_pattern(
                self.emitter.input.hir,
                self.emitter.input.resolution,
                arm.pattern,
            )
            .unwrap_or_else(|| {
                panic!("prepared bool guard lowering at {span:?} should only render supported integer guard-call match patterns")
            });
            let body_label = self.fresh_label("guard_call_match_arm");
            let next_label = if index + 1 == arms.len() {
                end_label.clone()
            } else {
                self.fresh_label("guard_call_match_next")
            };
            let binding_local = match pattern_kind(self.emitter.input.hir, arm.pattern) {
                PatternKind::Binding(local) => Some(*local),
                _ => None,
            };

            if let Some(local) = binding_local {
                self.cleanup_bindings.push(GuardBindingValue {
                    local,
                    value: scrutinee.clone(),
                });
            }

            match &pattern {
                SupportedIntegerMatchPattern::Literal(value) => {
                    let matched_label = if arm.guard.is_some() {
                        self.fresh_label("guard_call_match_guard")
                    } else {
                        body_label.clone()
                    };
                    let condition = self.fresh_temp();
                    let _ = writeln!(
                        output,
                        "  {condition} = icmp eq {} {}, {}",
                        scrutinee.llvm_ty, scrutinee.repr, value
                    );
                    let _ = writeln!(
                        output,
                        "  br i1 {condition}, label %{matched_label}, label %{next_label}"
                    );
                    if let Some(guard) = arm.guard {
                        let _ = writeln!(output, "{matched_label}:");
                        let guard = self.render_bool_guard_expr(output, guard, span, guard_binding);
                        let _ = writeln!(
                            output,
                            "  br i1 {}, label %{body_label}, label %{next_label}",
                            guard.repr
                        );
                    }
                }
                SupportedIntegerMatchPattern::CatchAll => {
                    if let Some(guard) = arm.guard {
                        let guard = self.render_bool_guard_expr(output, guard, span, guard_binding);
                        let _ = writeln!(
                            output,
                            "  br i1 {}, label %{body_label}, label %{next_label}",
                            guard.repr
                        );
                    } else {
                        let _ = writeln!(output, "  br label %{body_label}");
                    }
                }
            }

            let _ = writeln!(output, "{body_label}:");
            let arm_value =
                self.render_guard_call_value(output, arm.body, args, span, guard_binding);
            let _ = writeln!(
                output,
                "  store {} {}, ptr {result_slot}",
                arm_value.llvm_ty, arm_value.repr
            );
            let _ = writeln!(output, "  br label %{end_label}");

            if binding_local.is_some() {
                self.cleanup_bindings.pop();
            }

            if next_label != end_label {
                let _ = writeln!(output, "{next_label}:");
            }

            if matches!(pattern, SupportedIntegerMatchPattern::CatchAll) && arm.guard.is_none() {
                break;
            }
        }

        let _ = writeln!(output, "{end_label}:");
        self.render_loaded_pointer_value(output, result_slot, return_ty.clone(), span)
    }

    fn materialize_guard_item_root(
        &mut self,
        output: &mut String,
        item_id: ItemId,
        span: Span,
    ) -> Option<(String, Ty)> {
        let rendered = match &self.emitter.input.hir.item(item_id).kind {
            ItemKind::Function(_) => {
                self.render_function_constant(FunctionRef::Item(item_id), span)
            }
            ItemKind::Const(_) | ItemKind::Static(_) => {
                self.render_item_constant(output, item_id, span)
            }
            _ => return None,
        };
        let slot = self.fresh_temp();
        let _ = writeln!(output, "  {slot} = alloca {}", rendered.llvm_ty);
        let _ = writeln!(
            output,
            "  store {} {}, ptr {slot}",
            rendered.llvm_ty, rendered.repr
        );
        Some((slot, rendered.ty))
    }

    pub(super) fn render_guard_projection_pointer(
        &mut self,
        output: &mut String,
        expr_id: hir::ExprId,
        span: Span,
        guard_binding: Option<&GuardBindingValue>,
    ) -> Option<(String, Ty)> {
        if let Some((place, _)) = guard_expr_place_with_ty(
            self.emitter.input.hir,
            self.emitter.input.resolution,
            self.body,
            &self.prepared.local_types,
            None,
            expr_id,
        ) {
            return Some(self.render_place_pointer(output, &place, span));
        }

        match &self.emitter.input.hir.expr(expr_id).kind {
            hir::ExprKind::Call { callee, args } => {
                let rendered =
                    self.render_guard_call_value(output, *callee, args, span, guard_binding);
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
                let rendered = self.render_guard_await_expr(output, *expr, span, guard_binding);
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
            hir::ExprKind::Tuple(_)
            | hir::ExprKind::Array(_)
            | hir::ExprKind::StructLiteral { .. } => {
                let rendered =
                    self.render_guard_loadable_expr(output, expr_id, span, guard_binding);
                let slot = self.fresh_temp();
                let _ = writeln!(output, "  {slot} = alloca {}", rendered.llvm_ty);
                let _ = writeln!(
                    output,
                    "  store {} {}, ptr {slot}",
                    rendered.llvm_ty, rendered.repr
                );
                Some((slot, rendered.ty))
            }
            hir::ExprKind::Name(_) => {
                match self.emitter.input.resolution.expr_resolution(expr_id) {
                    Some(ValueResolution::Function(function)) => {
                        let rendered = self.render_function_constant(*function, span);
                        let slot = self.fresh_temp();
                        let _ = writeln!(output, "  {slot} = alloca {}", rendered.llvm_ty);
                        let _ = writeln!(
                            output,
                            "  store {} {}, ptr {slot}",
                            rendered.llvm_ty, rendered.repr
                        );
                        Some((slot, rendered.ty))
                    }
                    Some(ValueResolution::Local(local))
                        if guard_binding.is_some_and(|binding| binding.local == *local) =>
                    {
                        let binding_local = mir_local_for_hir_local(self.body, *local)?;
                        let ty = self.prepared.local_types.get(&binding_local)?.clone();
                        Some((llvm_slot_name(self.body, binding_local), ty))
                    }
                    Some(ValueResolution::Local(local))
                        if self.cleanup_binding(*local).is_some() =>
                    {
                        self.materialize_cleanup_binding_root(output, *local)
                    }
                    Some(ValueResolution::Item(item_id)) => {
                        self.materialize_guard_item_root(output, *item_id, span)
                    }
                    Some(ValueResolution::Import(import_binding)) => {
                        let item_id =
                            local_item_for_import_binding(self.emitter.input.hir, import_binding)?;
                        self.materialize_guard_item_root(output, item_id, span)
                    }
                    _ => None,
                }
            }
            hir::ExprKind::Member { object, field, .. } => {
                let (current_ptr, current_ty) =
                    self.render_guard_projection_pointer(output, *object, span, guard_binding)?;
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
                    self.render_guard_projection_pointer(output, *target, span, guard_binding)?;
                for item in items {
                    let aggregate_llvm_ty = self
                        .emitter
                        .lower_llvm_type(&current_ty, span, "projection base type")
                        .ok()?;
                    match &current_ty {
                        Ty::Array { element, .. } => {
                            let rendered_index =
                                self.render_guard_scalar_expr(output, *item, span, guard_binding);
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
            hir::ExprKind::Block(block_id) | hir::ExprKind::Unsafe(block_id) => self
                .emitter
                .input
                .hir
                .block(*block_id)
                .tail
                .and_then(|tail| {
                    self.render_guard_projection_pointer(output, tail, span, guard_binding)
                }),
            hir::ExprKind::Question(inner) | hir::ExprKind::Cast { expr: inner, .. } => {
                self.render_guard_projection_pointer(output, *inner, span, guard_binding)
            }
            _ => None,
        }
    }
}
