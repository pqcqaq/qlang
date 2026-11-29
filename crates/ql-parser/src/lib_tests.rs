//! Precedence and shape tests for bitwise and shift expressions.

use super::parse_source;
use ql_ast::{BinaryOp, Expr, ExprKind, ItemKind, StmtKind, UnaryOp};

fn return_expr(source: &str) -> Expr {
    let module = parse_source(source).expect("source should parse");
    let body = module
        .items
        .iter()
        .find_map(|item| match &item.kind {
            ItemKind::Function(function) => function.body.as_ref(),
            _ => None,
        })
        .expect("source should contain a function body");
    let statement = body
        .statements
        .first()
        .expect("function body should contain a return statement");
    let StmtKind::Return(Some(expr)) = &statement.kind else {
        panic!("function body should start with a return statement carrying an expression");
    };
    expr.clone()
}

fn binary(expr: &Expr) -> (BinaryOp, Expr, Expr) {
    let ExprKind::Binary { left, op, right } = &expr.kind else {
        panic!("expected a binary expression, found {:?}", expr.kind);
    };
    (*op, (**left).clone(), (**right).clone())
}

#[test]
fn binds_bitwise_operators_by_c_style_precedence() {
    let expr = return_expr("fn f() -> Int {\n    return 1 | 2 ^ 3 & 4\n}\n");
    let (op, left, right) = binary(&expr);
    assert_eq!(op, BinaryOp::BitOr);
    assert!(matches!(left.kind, ExprKind::Integer(_)));

    let (op, left, right) = binary(&right);
    assert_eq!(op, BinaryOp::BitXor);
    assert!(matches!(left.kind, ExprKind::Integer(_)));

    let (op, _, _) = binary(&right);
    assert_eq!(op, BinaryOp::BitAnd);
}

#[test]
fn binds_shifts_tighter_than_bitwise_and_but_looser_than_addition() {
    let expr = return_expr("fn f() -> Int {\n    return 1 | 2 + 3 << 4\n}\n");
    let (op, _, right) = binary(&expr);
    assert_eq!(op, BinaryOp::BitOr);

    let (op, left, right) = binary(&right);
    assert_eq!(op, BinaryOp::Shl);
    let (op, _, _) = binary(&left);
    assert_eq!(op, BinaryOp::Add);
    assert!(matches!(right.kind, ExprKind::Integer(_)));
}

#[test]
fn binds_shifts_tighter_than_logical_operators() {
    let expr = return_expr(
        "fn f(left: Int, right: Int) -> Bool {\n    return left > 0 && right << 1 > 0\n}\n",
    );
    let (op, _, right) = binary(&expr);
    assert_eq!(op, BinaryOp::AndAnd);

    let (op, left, _) = binary(&right);
    assert_eq!(op, BinaryOp::Gt);
    let (op, _, _) = binary(&left);
    assert_eq!(op, BinaryOp::Shl);
}

#[test]
fn parses_bitwise_negation_as_a_prefix_operator() {
    let expr = return_expr("fn f(value: Int) -> Int {\n    return ~value & 3\n}\n");
    let (op, left, _) = binary(&expr);
    assert_eq!(op, BinaryOp::BitAnd);
    let ExprKind::Unary { op, expr } = &left.kind else {
        panic!("expected a unary expression, found {:?}", left.kind);
    };
    assert_eq!(*op, UnaryOp::BitNot);
    assert!(matches!(expr.kind, ExprKind::Name(_)));
}

fn cast(expr: &Expr) -> (&Expr, &ql_ast::TypeExpr) {
    let ExprKind::Cast { expr, ty } = &expr.kind else {
        panic!("expected a cast expression, found {:?}", expr.kind);
    };
    (expr, ty)
}

#[test]
fn parses_as_a_postfix_cast_binder() {
    let expr = return_expr("fn f(value: Int) -> U8 {\n    return value as U8\n}\n");
    let (operand, ty) = cast(&expr);
    assert!(matches!(operand.kind, ExprKind::Name(_)));
    let ql_ast::TypeExprKind::Named { path, .. } = &ty.kind else {
        panic!("expected a named cast target, found {:?}", ty.kind);
    };
    assert_eq!(
        path.segments.last().map(|segment| segment.as_str()),
        Some("U8")
    );
}

#[test]
fn chains_as_casts_from_left_to_right() {
    let expr = return_expr("fn f(value: Int) -> Int {\n    return value as U8 as Int\n}\n");
    let (inner, outer_ty) = cast(&expr);
    let ql_ast::TypeExprKind::Named { path, .. } = &outer_ty.kind else {
        panic!("expected the outermost cast target to be named");
    };
    assert_eq!(
        path.segments.last().map(|segment| segment.as_str()),
        Some("Int")
    );
    let (operand, inner_ty) = cast(inner);
    let ql_ast::TypeExprKind::Named { path, .. } = &inner_ty.kind else {
        panic!("expected the inner cast target to be named");
    };
    assert_eq!(
        path.segments.last().map(|segment| segment.as_str()),
        Some("U8")
    );
    assert!(matches!(operand.kind, ExprKind::Name(_)));
}

#[test]
fn binds_as_tighter_than_comparison_but_looser_than_addition() {
    let expr = return_expr("fn f(value: Int) -> Bool {\n    return value as U8 > 3\n}\n");
    let (op, left, right) = binary(&expr);
    assert_eq!(op, BinaryOp::Gt);
    let (operand, _) = cast(&left);
    assert!(matches!(operand.kind, ExprKind::Name(_)));
    assert!(matches!(right.kind, ExprKind::Integer(_)));

    let expr = return_expr("fn f(value: Int) -> Int {\n    return value + 1 as U8\n}\n");
    let (op, _, right) = binary(&expr);
    assert_eq!(op, BinaryOp::Add);
    cast(&right);
}

#[test]
fn binds_as_tighter_than_bitwise_operators() {
    let expr = return_expr("fn f(value: Int) -> Int {\n    return value as U8 | 1\n}\n");
    let (op, left, right) = binary(&expr);
    assert_eq!(op, BinaryOp::BitOr);
    cast(&left);
    assert!(matches!(right.kind, ExprKind::Integer(_)));
}
