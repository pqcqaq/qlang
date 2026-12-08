use ql_ast::{Block, Expr, ExprKind, ItemKind, StmtKind, UnaryOp};
use ql_parser::parse_source;

fn function_body(source: &str) -> Block {
    let module = parse_source(source).expect("fixture should parse");
    module
        .items
        .iter()
        .find_map(|item| match &item.kind {
            ItemKind::Function(function) => Some(function.body.clone()),
            _ => None,
        })
        .expect("fixture should contain a function")
}

fn returned_value(source: &str) -> Expr {
    let body = function_body(source);
    assert!(
        body.tail.is_none(),
        "`return` must not leave a trailing tail expression"
    );
    let first = body
        .statements
        .first()
        .expect("function body should contain a return statement");
    match &first.kind {
        StmtKind::Return(Some(value)) => value.clone(),
        other => panic!("expected `return <expr>`, got {other:?}"),
    }
}

/// `*value` and `&place` are ordinary expression starts. Before the fix the
/// return parser only accepted a whitespace-delimited whitelist of expression
/// starts, so `return *value` became an empty `return` plus a tail expression
/// and the type checker reported `expected Int, found Void` on the deref.
#[test]
fn return_accepts_prefix_deref_and_address_of() {
    let deref = returned_value("fn total(value: &Int) -> Int {\n    return *value\n}\n");
    assert!(
        matches!(
            &deref.kind,
            ExprKind::Unary { op: UnaryOp::Deref, .. }
        ),
        "expected a deref expression, got {deref:?}"
    );

    let address = returned_value("fn address(value: &Int) -> *const Int {\n    return &value\n}\n");
    assert!(
        matches!(
            &address.kind,
            ExprKind::Unary { op: UnaryOp::AddressOf, .. }
        ),
        "expected an address-of expression, got {address:?}"
    );

    let sum = returned_value("fn sum(value: &Int) -> Int {\n    return *value + 1\n}\n");
    assert!(
        matches!(&sum.kind, ExprKind::Binary { .. }),
        "expected a binary expression, got {sum:?}"
    );
}
