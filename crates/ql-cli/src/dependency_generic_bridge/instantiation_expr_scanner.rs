use ql_ast::{self, CallArg, Expr, ExprKind, MatchArm, StructLiteralField, TypeExpr, TypeExprKind};

use super::call_args::call_arg_expr;
use super::expr_inference::infer_dependency_generic_expr_type;
use super::inferred_types::InferredType;
use super::instantiation_block_scanner::collect_dependency_generic_function_instantiations_from_block;
use super::instantiation_call_scanner::scan_call_instantiation;
use super::instantiation_scan_context::InstantiationScanContext;
use super::struct_bindings::struct_literal_field_expected_types;
use super::value_bindings::{ValueTypeBindings, record_pattern_inferred_type_bindings};

pub(super) fn collect_dependency_generic_function_instantiations_from_expr(
    expr: &Expr,
    expected_ty: Option<&TypeExpr>,
    return_expected_ty: Option<&TypeExpr>,
    bindings: &ValueTypeBindings,
    context: &mut InstantiationScanContext<'_>,
) {
    let mut scanner = ExprInstantiationScanner { context };
    scanner.scan_expr(expr, expected_ty, return_expected_ty, bindings);
}

struct ExprInstantiationScanner<'context, 'scan> {
    context: &'context mut InstantiationScanContext<'scan>,
}

impl ExprInstantiationScanner<'_, '_> {
    fn scan_expr(
        &mut self,
        expr: &Expr,
        expected_ty: Option<&TypeExpr>,
        return_expected_ty: Option<&TypeExpr>,
        bindings: &ValueTypeBindings,
    ) {
        match &expr.kind {
            // S1: `go` 的操作数仍是调用，继续按调用扫描；`scope` 是块，暂不扫描。
            ExprKind::Go(call) => {
                self.scan_expr(call, expected_ty, return_expected_ty, bindings);
            }
            ExprKind::Scope(_) => {}
            ExprKind::Call { callee, args } => {
                self.scan_call_expr(callee, args, expected_ty, return_expected_ty, bindings);
            }
            ExprKind::Tuple(items) => {
                self.scan_tuple_expr(items, expected_ty, return_expected_ty, bindings);
            }
            ExprKind::Array(items) => {
                self.scan_array_expr(items, expected_ty, return_expected_ty, bindings);
            }
            ExprKind::RepeatArray { value, .. } => {
                self.scan_repeat_array_expr(value, expected_ty, return_expected_ty, bindings);
            }
            ExprKind::StructLiteral { path, fields } => {
                self.scan_struct_literal_fields(
                    path,
                    fields,
                    expected_ty,
                    return_expected_ty,
                    bindings,
                );
            }
            ExprKind::Binary { left, right, .. } => {
                self.scan_binary_expr(left, right, return_expected_ty, bindings);
            }
            ExprKind::Unary { expr, .. }
            | ExprKind::Question(expr)
            | ExprKind::Cast { expr, .. } => {
                self.scan_child_expr(expr, return_expected_ty, bindings);
            }
            ExprKind::Member { object, .. } => {
                self.scan_child_expr(object, return_expected_ty, bindings);
            }
            ExprKind::Bracket { target, items } => {
                self.scan_bracket_expr(target, items, return_expected_ty, bindings);
            }
            ExprKind::Block(block) | ExprKind::Unsafe(block) => {
                self.scan_block_expr(block, expected_ty, return_expected_ty, bindings);
            }
            ExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.scan_if_expr(
                    condition,
                    then_branch,
                    else_branch.as_deref(),
                    expected_ty,
                    return_expected_ty,
                    bindings,
                );
            }
            ExprKind::Match { value, arms } => {
                self.scan_match_expr(value, arms, expected_ty, return_expected_ty, bindings);
            }
            ExprKind::Closure { body, .. } => {
                self.scan_expr(body, None, None, bindings);
            }
            ExprKind::Integer(_)
            | ExprKind::String { .. }
            | ExprKind::Bool(_)
            | ExprKind::NoneLiteral
            | ExprKind::SizeOf { .. }
            | ExprKind::Name(_) => {}
        }
    }

    fn scan_struct_literal_fields(
        &mut self,
        path: &ql_ast::Path,
        fields: &[StructLiteralField],
        expected_ty: Option<&TypeExpr>,
        return_expected_ty: Option<&TypeExpr>,
        bindings: &ValueTypeBindings,
    ) {
        let expected_fields = expected_ty.and_then(|expected_ty| {
            struct_literal_field_expected_types(path, expected_ty, self.context.struct_bindings)
        });
        for field in fields {
            if let Some(value) = &field.value {
                let field_expected_ty = expected_fields
                    .as_ref()
                    .and_then(|fields| fields.get(&field.name));
                self.scan_expr(value, field_expected_ty, return_expected_ty, bindings);
            }
        }
    }

    fn scan_tuple_expr(
        &mut self,
        items: &[Expr],
        expected_ty: Option<&TypeExpr>,
        return_expected_ty: Option<&TypeExpr>,
        bindings: &ValueTypeBindings,
    ) {
        let Some(TypeExprKind::Tuple(expected_items)) = expected_ty.map(|ty| &ty.kind) else {
            self.scan_exprs_without_expected(items, return_expected_ty, bindings);
            return;
        };
        if expected_items.len() != items.len() {
            self.scan_exprs_without_expected(items, return_expected_ty, bindings);
            return;
        }
        for (item, item_expected_ty) in items.iter().zip(expected_items) {
            self.scan_expr(item, Some(item_expected_ty), return_expected_ty, bindings);
        }
    }

    fn scan_array_expr(
        &mut self,
        items: &[Expr],
        expected_ty: Option<&TypeExpr>,
        return_expected_ty: Option<&TypeExpr>,
        bindings: &ValueTypeBindings,
    ) {
        let Some(TypeExprKind::Array { element, .. }) = expected_ty.map(|ty| &ty.kind) else {
            self.scan_exprs_without_expected(items, return_expected_ty, bindings);
            return;
        };
        for item in items {
            self.scan_expr(item, Some(element), return_expected_ty, bindings);
        }
    }

    fn scan_repeat_array_expr(
        &mut self,
        value: &Expr,
        expected_ty: Option<&TypeExpr>,
        return_expected_ty: Option<&TypeExpr>,
        bindings: &ValueTypeBindings,
    ) {
        let Some(TypeExprKind::Array { element, .. }) = expected_ty.map(|ty| &ty.kind) else {
            self.scan_child_expr(value, return_expected_ty, bindings);
            return;
        };
        self.scan_expr(value, Some(element), return_expected_ty, bindings);
    }

    fn scan_binary_expr(
        &mut self,
        left: &Expr,
        right: &Expr,
        return_expected_ty: Option<&TypeExpr>,
        bindings: &ValueTypeBindings,
    ) {
        self.scan_child_expr(left, return_expected_ty, bindings);
        self.scan_child_expr(right, return_expected_ty, bindings);
    }

    fn scan_bracket_expr(
        &mut self,
        target: &Expr,
        items: &[Expr],
        return_expected_ty: Option<&TypeExpr>,
        bindings: &ValueTypeBindings,
    ) {
        self.scan_child_expr(target, return_expected_ty, bindings);
        self.scan_exprs_without_expected(items, return_expected_ty, bindings);
    }

    fn scan_match_expr(
        &mut self,
        value: &Expr,
        arms: &[MatchArm],
        expected_ty: Option<&TypeExpr>,
        return_expected_ty: Option<&TypeExpr>,
        bindings: &ValueTypeBindings,
    ) {
        let value_ty = infer_dependency_generic_expr_type(
            value,
            bindings,
            self.context.function_bindings,
            self.context.enum_bindings,
            self.context.struct_bindings,
        );
        self.scan_child_expr(value, return_expected_ty, bindings);
        for arm in arms {
            let arm_bindings = self.match_arm_bindings(&arm.pattern, value_ty.as_ref(), bindings);
            if let Some(guard) = &arm.guard {
                self.scan_child_expr(guard, return_expected_ty, &arm_bindings);
            }
            self.scan_expr(&arm.body, expected_ty, return_expected_ty, &arm_bindings);
        }
    }

    fn match_arm_bindings(
        &self,
        pattern: &ql_ast::Pattern,
        value_ty: Option<&InferredType>,
        bindings: &ValueTypeBindings,
    ) -> ValueTypeBindings {
        let mut arm_bindings = bindings.clone();
        if let Some(value_ty) = value_ty {
            record_pattern_inferred_type_bindings(
                pattern,
                value_ty,
                &mut arm_bindings,
                self.context.enum_bindings,
            );
        }
        arm_bindings
    }

    fn scan_call_expr(
        &mut self,
        callee: &Expr,
        args: &[CallArg],
        expected_ty: Option<&TypeExpr>,
        return_expected_ty: Option<&TypeExpr>,
        bindings: &ValueTypeBindings,
    ) {
        let ordered_arg_expected_types =
            scan_call_instantiation(callee, args, expected_ty, bindings, self.context);
        self.scan_child_expr(callee, return_expected_ty, bindings);
        for (arg, arg_expected_ty) in args.iter().zip(ordered_arg_expected_types.iter()) {
            self.scan_expr(
                call_arg_expr(arg),
                arg_expected_ty.as_ref(),
                return_expected_ty,
                bindings,
            );
        }
    }

    fn scan_if_expr(
        &mut self,
        condition: &Expr,
        then_branch: &ql_ast::Block,
        else_branch: Option<&Expr>,
        expected_ty: Option<&TypeExpr>,
        return_expected_ty: Option<&TypeExpr>,
        bindings: &ValueTypeBindings,
    ) {
        self.scan_child_expr(condition, return_expected_ty, bindings);
        self.scan_block_expr(then_branch, expected_ty, return_expected_ty, bindings);
        if let Some(else_branch) = else_branch {
            self.scan_expr(else_branch, expected_ty, return_expected_ty, bindings);
        }
    }

    fn scan_block_expr(
        &mut self,
        block: &ql_ast::Block,
        tail_expected_ty: Option<&TypeExpr>,
        return_expected_ty: Option<&TypeExpr>,
        bindings: &ValueTypeBindings,
    ) {
        let mut block_bindings = bindings.clone();
        collect_dependency_generic_function_instantiations_from_block(
            block,
            &mut block_bindings,
            self.context,
            return_expected_ty,
            tail_expected_ty,
        );
    }

    fn scan_exprs_without_expected(
        &mut self,
        exprs: &[Expr],
        return_expected_ty: Option<&TypeExpr>,
        bindings: &ValueTypeBindings,
    ) {
        for expr in exprs {
            self.scan_child_expr(expr, return_expected_ty, bindings);
        }
    }

    fn scan_child_expr(
        &mut self,
        expr: &Expr,
        return_expected_ty: Option<&TypeExpr>,
        bindings: &ValueTypeBindings,
    ) {
        self.scan_expr(expr, None, return_expected_ty, bindings);
    }
}
