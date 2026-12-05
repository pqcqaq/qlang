//! Integer literal normalization for textual LLVM IR.
//!
//! Source literals keep their written form (`0xFF`, `1_000`) through the front end. LLVM
//! accepts only decimal integer constants, so every place that turns a literal into IR text
//! goes through [`llvm_integer_literal`].
//!
//! A literal that no integer type can hold never reaches rendering: [`check_integer_literals`]
//! rejects it up front with a [`Diagnostic`], so the backend never writes a written-form
//! literal into IR and lets the assembler reinterpret it.

use ql_diagnostics::{Diagnostic, Label};
use ql_hir::{self as hir, ItemKind, PatternKind};
use ql_span::Span;

/// Render a Qlang integer literal as a decimal LLVM constant.
///
/// Parsing happens at `i128` width, so 64-bit unsigned literals that do not fit
/// `i64` still become the decimal constant LLVM expects.
pub(crate) fn llvm_integer_literal(raw: &str) -> String {
    ql_ast::parse_i128_literal(raw)
        .expect("integer literals are range-checked by `check_integer_literals` before rendering")
        .to_string()
}

/// Render the initializer of a module global (`static` storage) as an LLVM
/// constant of its own type.
///
/// An integer static already carries its decimal text, a `Bool` static is
/// `true`/`false`, and a pointer static is the `null` constant.
pub(crate) fn static_global_init_text(init: &ql_mir::StaticGlobalInit) -> String {
    match init {
        ql_mir::StaticGlobalInit::Integer(text) => llvm_integer_literal(text),
        ql_mir::StaticGlobalInit::Bool(true) => "true".to_owned(),
        ql_mir::StaticGlobalInit::Bool(false) => "false".to_owned(),
        ql_mir::StaticGlobalInit::Null => "null".to_owned(),
    }
}

/// The widest range any integer type in the language can hold.
fn fits_an_integer_type(value: i128) -> bool {
    (i128::from(i64::MIN)..=i128::from(u64::MAX)).contains(&value)
}

/// Reject integer literals that no integer type can represent.
///
/// The type checker reports these too; the backend repeats the check so that a
/// literal the front end missed can never be written into IR as its source text.
pub(crate) fn check_integer_literals(module: &hir::Module) -> Vec<Diagnostic> {
    let mut checker = LiteralRangeChecker {
        module,
        diagnostics: Vec::new(),
    };
    for &item_id in &module.items {
        checker.check_item(item_id);
    }
    checker.diagnostics
}

struct LiteralRangeChecker<'a> {
    module: &'a hir::Module,
    diagnostics: Vec<Diagnostic>,
}

impl LiteralRangeChecker<'_> {
    fn check_item(&mut self, item_id: hir::ItemId) {
        match &self.module.item(item_id).kind {
            ItemKind::Function(function) => self.check_function(function),
            ItemKind::Const(global) | ItemKind::Static(global) => self.check_expr(global.value),
            ItemKind::Struct(struct_decl) => {
                for field in &struct_decl.fields {
                    if let Some(default) = field.default {
                        self.check_expr(default);
                    }
                }
            }
            ItemKind::Enum(enum_decl) => {
                for variant in &enum_decl.variants {
                    let hir::VariantFields::Struct(fields) = &variant.fields else {
                        continue;
                    };
                    for field in fields {
                        if let Some(default) = field.default {
                            self.check_expr(default);
                        }
                    }
                }
            }
            ItemKind::Trait(trait_decl) => {
                for method in &trait_decl.methods {
                    self.check_function(method);
                }
            }
            ItemKind::Impl(impl_decl) => {
                for method in &impl_decl.methods {
                    self.check_function(method);
                }
            }
            ItemKind::Extend(extend_decl) => {
                for method in &extend_decl.methods {
                    self.check_function(method);
                }
            }
            ItemKind::TypeAlias(_) | ItemKind::ExternBlock(_) => {}
        }
    }

    fn check_function(&mut self, function: &hir::Function) {
        let Some(body) = function.body else {
            return;
        };
        self.check_block(body);
    }

    fn check_block(&mut self, block_id: hir::BlockId) {
        let block = self.module.block(block_id);
        for &statement_id in &block.statements {
            self.check_stmt(statement_id);
        }
        if let Some(tail) = block.tail {
            self.check_expr(tail);
        }
    }

    fn check_stmt(&mut self, statement_id: hir::StmtId) {
        match &self.module.stmt(statement_id).kind {
            hir::StmtKind::Let { pattern, value, .. } => {
                self.check_pattern(*pattern);
                self.check_expr(*value);
            }
            hir::StmtKind::Return(value) => {
                if let Some(value) = value {
                    self.check_expr(*value);
                }
            }
            hir::StmtKind::Defer(value) => self.check_expr(*value),
            hir::StmtKind::While { condition, body } => {
                self.check_expr(*condition);
                self.check_block(*body);
            }
            hir::StmtKind::Loop { body } => self.check_block(*body),
            hir::StmtKind::For {
                pattern,
                iterable,
                body,
                ..
            } => {
                self.check_pattern(*pattern);
                self.check_expr(*iterable);
                self.check_block(*body);
            }
            hir::StmtKind::Expr { expr, .. } => self.check_expr(*expr),
            hir::StmtKind::Break | hir::StmtKind::Continue => {}
        }
    }

    fn check_expr(&mut self, expr_id: hir::ExprId) {
        let expr = self.module.expr(expr_id);
        match &expr.kind {
            hir::ExprKind::Integer(value) => {
                let Some(parsed) = ql_ast::parse_i128_literal(value) else {
                    self.report(expr.span, value);
                    return;
                };
                if !fits_an_integer_type(parsed) {
                    self.report(expr.span, value);
                }
            }
            hir::ExprKind::Tuple(items) | hir::ExprKind::Array(items) => {
                for &item in items {
                    self.check_expr(item);
                }
            }
            hir::ExprKind::RepeatArray { value, .. } => self.check_expr(*value),
            hir::ExprKind::Block(block_id) | hir::ExprKind::Unsafe(block_id) => {
                self.check_block(*block_id);
            }
            // S1 并发节点：typeck 在 codegen 之前就会拒绝，这里按调用/块继续检查字面量。
            hir::ExprKind::Go(call) => self.check_expr(*call),
            hir::ExprKind::Scope(block_id) => self.check_block(*block_id),
            hir::ExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.check_expr(*condition);
                self.check_block(*then_branch);
                if let Some(other) = else_branch {
                    self.check_expr(*other);
                }
            }
            hir::ExprKind::Match { value, arms } => {
                self.check_expr(*value);
                for arm in arms {
                    self.check_pattern(arm.pattern);
                    if let Some(guard) = arm.guard {
                        self.check_expr(guard);
                    }
                    self.check_expr(arm.body);
                }
            }
            hir::ExprKind::Closure { body, .. }
            | hir::ExprKind::Question(body)
            | hir::ExprKind::Cast { expr: body, .. } => self.check_expr(*body),
            hir::ExprKind::Call { callee, args } => {
                self.check_expr(*callee);
                for arg in args {
                    match arg {
                        hir::CallArg::Positional(value) => self.check_expr(*value),
                        hir::CallArg::Named { value, .. } => self.check_expr(*value),
                    }
                }
            }
            hir::ExprKind::Member { object, .. } => self.check_expr(*object),
            hir::ExprKind::Bracket { target, items } => {
                self.check_expr(*target);
                for &item in items {
                    self.check_expr(item);
                }
            }
            hir::ExprKind::StructLiteral { fields, .. } => {
                for field in fields {
                    self.check_expr(field.value);
                }
            }
            hir::ExprKind::Binary { left, right, .. } => {
                self.check_expr(*left);
                self.check_expr(*right);
            }
            hir::ExprKind::Unary { expr, .. } => self.check_expr(*expr),
            hir::ExprKind::Name(_)
            | hir::ExprKind::String { .. }
            | hir::ExprKind::Bool(_)
            | hir::ExprKind::SizeOf { .. }
            | hir::ExprKind::NoneLiteral => {}
        }
    }

    fn check_pattern(&mut self, pattern_id: hir::PatternId) {
        match &self.module.pattern(pattern_id).kind {
            PatternKind::Integer(value) => {
                let Some(parsed) = ql_ast::parse_i128_literal(value) else {
                    self.report(self.module.pattern(pattern_id).span, value);
                    return;
                };
                if !fits_an_integer_type(parsed) {
                    self.report(self.module.pattern(pattern_id).span, value);
                }
            }
            PatternKind::Tuple(items)
            | PatternKind::Array(items)
            | PatternKind::TupleStruct { items, .. } => {
                for item in items {
                    self.check_pattern(*item);
                }
            }
            PatternKind::Struct { fields, .. } => {
                for field in fields {
                    self.check_pattern(field.pattern);
                }
            }
            PatternKind::Binding(_)
            | PatternKind::Path(_)
            | PatternKind::String(_)
            | PatternKind::Bool(_)
            | PatternKind::NoneLiteral
            | PatternKind::Wildcard => {}
        }
    }

    fn report(&mut self, span: Span, raw: &str) {
        self.diagnostics.push(
            Diagnostic::error(format!(
                "integer literal `{raw}` does not fit any integer type"
            ))
            .with_label(Label::new(span).with_message("integer literal here")),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::llvm_integer_literal;

    #[test]
    fn collapses_every_radix_to_decimal() {
        assert_eq!(llvm_integer_literal("255"), "255");
        assert_eq!(llvm_integer_literal("0xFF"), "255");
        assert_eq!(llvm_integer_literal("0Xff"), "255");
        assert_eq!(llvm_integer_literal("0b1010"), "10");
        assert_eq!(llvm_integer_literal("0o17"), "15");
        assert_eq!(llvm_integer_literal("1_000"), "1000");
        assert_eq!(llvm_integer_literal("0x7FFF_FFFF"), "2147483647");
        assert_eq!(llvm_integer_literal("-0x10"), "-16");
    }

    #[test]
    fn renders_the_full_unsigned_64_bit_range_as_decimal() {
        assert_eq!(
            llvm_integer_literal("0xFFFFFFFFFFFFFFFF"),
            "18446744073709551615"
        );
        assert_eq!(
            llvm_integer_literal("9223372036854775807"),
            "9223372036854775807"
        );
        assert_eq!(
            llvm_integer_literal("-9223372036854775808"),
            "-9223372036854775808"
        );
    }
}
