mod support;

use ql_hir::{BlockId, ExprId, ExprKind, FunctionRef, ItemKind, Module, StmtKind};
use ql_resolve::ResolutionMap;

use support::resolved;

fn call_callee(module: &Module) -> ExprId {
    for &item_id in &module.items {
        let ItemKind::Function(function) = &module.item(item_id).kind else {
            continue;
        };
        let Some(body) = function.body else {
            continue;
        };
        for stmt in return_expression_statements(module, body) {
            let StmtKind::Return(Some(expr_id)) = &module.stmt(stmt).kind else {
                continue;
            };
            if matches!(module.expr(*expr_id).kind, ExprKind::Call { .. }) {
                return *expr_id;
            }
        }
    }
    panic!("module should contain a call expression");
}

fn return_expression_statements(module: &Module, block_id: BlockId) -> Vec<ql_hir::StmtId> {
    let mut statements = Vec::new();
    let mut pending = vec![block_id];
    while let Some(block_id) = pending.pop() {
        for &stmt_id in &module.block(block_id).statements {
            statements.push(stmt_id);
            match &module.stmt(stmt_id).kind {
                StmtKind::While { body, .. } | StmtKind::Loop { body } => pending.push(*body),
                StmtKind::For { body, .. } => pending.push(*body),
                _ => {}
            }
        }
    }
    statements
}

fn callee_of(module: &Module, expr_id: ExprId) -> ExprId {
    let ExprKind::Call { callee, .. } = &module.expr(expr_id).kind else {
        panic!("expected a call expression");
    };
    *callee
}

fn overload_candidates(source: &str) -> (Module, ResolutionMap, Vec<FunctionRef>) {
    let (module, resolution) = resolved(source);
    let callee = {
        let expression = call_callee(&module);
        callee_of(&module, expression)
    };
    let candidates = resolution
        .overload_candidates(callee)
        .expect("overloaded callee should carry an overload group")
        .to_vec();
    (module, resolution, candidates)
}

#[test]
fn records_every_overload_of_a_called_name() {
    let (_, _, candidates) = overload_candidates(
        r#"
fn max(left: Int, right: Int) -> Int {
    return left
}

fn max[N](values: [Int; N]) -> Int {
    return values[0]
}

fn main() -> Int {
    return max(1, 2)
}
"#,
    );

    assert_eq!(candidates.len(), 2);
}

#[test]
fn does_not_record_a_single_declaration_as_an_overload_group() {
    let (module, resolution) = resolved(
        r#"
fn identity(value: Int) -> Int {
    return value
}

fn main() -> Int {
    return identity(1)
}
"#,
    );
    let expression = call_callee(&module);
    let callee = callee_of(&module, expression);

    assert!(resolution.overload_candidates(callee).is_none());
}

#[test]
fn keeps_the_first_declaration_as_the_name_resolution() {
    let (module, resolution, candidates) = overload_candidates(
        r#"
fn max(left: Int, right: Int) -> Int {
    return left
}

fn max[N](values: [Int; N]) -> Int {
    return values[0]
}

fn main() -> Int {
    return max(1, 2)
}
"#,
    );
    let expression = call_callee(&module);
    let callee = callee_of(&module, expression);

    let Some(ql_resolve::ValueResolution::Function(function)) = resolution.expr_resolution(callee)
    else {
        panic!("an overloaded name should still resolve to a function");
    };
    assert!(candidates.contains(function));
}
