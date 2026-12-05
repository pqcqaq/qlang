//! Collects the callee spans of every plain-name call in a function body.
//!
//! A specialized forwarder copies the dependency function's body into the
//! consuming package, so every name that body calls has to resolve there. The
//! specialization machinery already rewrites calls to other generic functions;
//! this walk finds the calls to the package's own plain (non-generic) functions
//! so they can be pointed at that package's `extern "c"` bridge export.

use ql_ast::{Block, CallArg, Expr, ExprKind, Stmt, StmtKind};

/// One call of a bare function name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct NamedCallee {
    pub(super) name: String,
}

pub(super) fn collect_named_callees(block: &Block) -> Vec<NamedCallee> {
    let mut callees = Vec::new();
    collect_block(block, &mut callees);
    callees
}

fn collect_block(block: &Block, callees: &mut Vec<NamedCallee>) {
    for statement in &block.statements {
        collect_statement(statement, callees);
    }
    if let Some(tail) = &block.tail {
        collect_expr(tail, callees);
    }
}

fn collect_statement(statement: &Stmt, callees: &mut Vec<NamedCallee>) {
    match &statement.kind {
        StmtKind::Let { value, .. } => collect_expr(value, callees),
        StmtKind::Return(value) => {
            if let Some(value) = value {
                collect_expr(value, callees);
            }
        }
        StmtKind::Defer(expr) => collect_expr(expr, callees),
        StmtKind::While { condition, body } => {
            collect_expr(condition, callees);
            collect_block(body, callees);
        }
        StmtKind::Loop { body } => collect_block(body, callees),
        StmtKind::For { iterable, body, .. } => {
            collect_expr(iterable, callees);
            collect_block(body, callees);
        }
        StmtKind::Expr { expr, .. } => collect_expr(expr, callees),
        StmtKind::Break | StmtKind::Continue => {}
    }
}

fn collect_expr(expr: &Expr, callees: &mut Vec<NamedCallee>) {
    match &expr.kind {
        // S1: `go` 的操作数仍是调用，继续按调用扫描；`scope` 是块，暂不扫描。
        ExprKind::Go(call) => collect_expr(call, callees),
        ExprKind::Scope(_) => {}
        ExprKind::Call { callee, args } => {
            if let ExprKind::Name(name) = &callee.kind {
                callees.push(NamedCallee { name: name.clone() });
            }
            collect_expr(callee, callees);
            for arg in args {
                let value = match arg {
                    CallArg::Positional(value) | CallArg::Named { value, .. } => value,
                };
                collect_expr(value, callees);
            }
        }
        ExprKind::Tuple(items) | ExprKind::Array(items) => {
            for item in items {
                collect_expr(item, callees);
            }
        }
        ExprKind::RepeatArray { value, .. } => collect_expr(value, callees),
        ExprKind::Block(block) | ExprKind::Unsafe(block) => collect_block(block, callees),
        ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => {
            collect_expr(condition, callees);
            collect_block(then_branch, callees);
            if let Some(else_branch) = else_branch {
                collect_expr(else_branch, callees);
            }
        }
        ExprKind::Match { value, arms } => {
            collect_expr(value, callees);
            for arm in arms {
                if let Some(guard) = &arm.guard {
                    collect_expr(guard, callees);
                }
                collect_expr(&arm.body, callees);
            }
        }
        ExprKind::Closure { body, .. } => collect_expr(body, callees),
        ExprKind::Member { object, .. } => collect_expr(object, callees),
        ExprKind::Bracket { target, items } => {
            collect_expr(target, callees);
            for item in items {
                collect_expr(item, callees);
            }
        }
        ExprKind::StructLiteral { fields, .. } => {
            for field in fields {
                if let Some(value) = &field.value {
                    collect_expr(value, callees);
                }
            }
        }
        ExprKind::Binary { left, right, .. } => {
            collect_expr(left, callees);
            collect_expr(right, callees);
        }
        ExprKind::Unary { expr, .. } | ExprKind::Question(expr) | ExprKind::Cast { expr, .. } => {
            collect_expr(expr, callees)
        }
        ExprKind::Name(_)
        | ExprKind::Integer(_)
        | ExprKind::String { .. }
        | ExprKind::Bool(_)
        | ExprKind::SizeOf { .. }
        | ExprKind::NoneLiteral => {}
    }
}
