mod support;

use support::{diagnostic_messages, rendered_diagnostics};

fn function_named<'a>(module: &'a ql_hir::Module, name: &str) -> &'a ql_hir::Function {
    for item_id in &module.items {
        let ql_hir::ItemKind::Function(function) = &module.item(*item_id).kind else {
            continue;
        };
        if function.name == name {
            return function;
        }
    }
    panic!("expected a function named `{name}`");
}

fn first_statement_expr_ty<'a>(
    module: &ql_hir::Module,
    result: &'a ql_typeck::TypeckResult,
    name: &str,
) -> &'a ql_typeck::Ty {
    let function = function_named(module, name);
    let body = module.block(function.body.expect("function body"));
    let statement = module.stmt(body.statements[0]);
    let ql_hir::StmtKind::Expr { expr, .. } = &statement.kind else {
        panic!(
            "expected an expression statement, found {:?}",
            statement.kind
        );
    };
    result.expr_ty(*expr).expect("the statement is typed")
}

#[test]
fn a_diverging_body_satisfies_a_declared_return_type() {
    let source = r#"
extern "c" fn exit(code: Int) -> Never

fn fail(code: Int) -> Never {
    exit(code);
}

fn pick(value: Int) -> Int {
    if value > 0 {
        return value
    }
    fail(3)
}

fn main() -> Int {
    return pick(5)
}
"#;
    assert_eq!(diagnostic_messages(source), Vec::<String>::new());
}

#[test]
fn a_never_call_is_accepted_as_a_match_arm_value() {
    let source = r#"
extern "c" fn exit(code: Int) -> Never

fn halt(code: Int) -> Never {
    exit(code);
}

fn unwrap(value: Option) -> Int {
    return match value {
        Some(inner) => inner,
        None => halt(1),
    }
}
"#;
    assert_eq!(diagnostic_messages(source), Vec::<String>::new());
}

#[test]
fn a_multi_field_match_over_a_single_shape_type_can_type_as_never() {
    // A `match` over a struct scrutinee has a single shape, so an unguarded pattern that
    // destructures every field is total: the first such arm ends the chain. Without that
    // rule the match looked like it could fall through, was typed `Void`, and MIR gave a
    // statement-position match a destination temporary that no arm ever assigned, which
    // the backend reported as `could not infer LLVM type for MIR local`.
    let source = r#"
struct Point { x: Int, y: Int }

fn sum_fields(p: Point) -> Int {
    match p {
        Point { x, y } => {
            return x + y
        }
    }
    return 0
}

fn main() -> Int {
    return sum_fields(Point { x: 1, y: 2 })
}
"#;
    let (module, result) = support::analyze(source);
    assert_eq!(result.diagnostics().len(), 0);

    let ty = first_statement_expr_ty(&module, &result, "sum_fields");
    assert!(
        ty.is_never(),
        "expected the diverging multi-field `match` statement to type as `Never`, found `{ty}`"
    );
}

#[test]
fn a_guarded_multi_field_arm_keeps_the_single_shape_match_chain_open() {
    // A guard makes its arm refutable: a false guard moves on to the next arm instead of
    // leaving the match, so the chain must reach the total arm that follows. The guarded
    // arm's body may itself leave the function, and the match as a whole only counts as
    // diverging because the total arm does too, for a struct, a triple-field struct and a
    // nested struct in turn.
    let source = r#"
struct Point { x: Int, y: Int }
struct Triple { a: Int, b: Int, c: Int }
struct Segment { head: Point, tail: Point }

extern "c" fn exit(code: Int) -> Never

fn fail(code: Int) -> Never {
    exit(code);
}

fn guarded(p: Point) -> Int {
    match p {
        Point { x, y } if x > y => fail(1),
        Point { x, y } => {
            return x + y
        }
    }
    return 0
}

fn sum_three(t: Triple) -> Int {
    match t {
        Triple { a, b, c } if a > b => fail(2),
        Triple { a, b, c } => {
            return a * 100 + b * 10 + c
        }
    }
    return 0
}

fn sum_segment(s: Segment) -> Int {
    match s {
        Segment { head: Point { x: hx, y: hy }, tail: Point { x: tx, y: ty } } => {
            return (hx + hy) * 10 + tx + ty
        }
    }
    return 0
}

fn main() -> Int {
    let p: Point = Point { x: 1, y: 2 }
    let Point { x: a, y: b } = p
    if a * 10 + b != 12 { return 1 }
    if guarded(p) != 3 { return 2 }
    if sum_three(Triple { a: 1, b: 2, c: 3 }) != 123 { return 3 }
    let s: Segment = Segment { head: Point { x: 1, y: 2 }, tail: Point { x: 3, y: 4 } }
    if sum_segment(s) != 37 { return 4 }
    return 42
}
"#;
    let (module, result) = support::analyze(source);
    assert_eq!(result.diagnostics().len(), 0);

    for name in ["guarded", "sum_three", "sum_segment"] {
        let ty = first_statement_expr_ty(&module, &result, name);
        assert!(
            ty.is_never(),
            "expected the diverging multi-field `match` statement in `{name}` to type as \
             `Never`, found `{ty}`"
        );
    }
}

#[test]
fn a_multi_field_enum_variant_match_binding_typechecks() {
    // `Shape.Rect(w, h)` binds two payload fields in one tuple-struct pattern; the match
    // is over an enum, so its shape-based flow is unchanged and it yields `Int` here.
    let source = r#"
enum Shape {
    Rect(Int, Int),
    Dot,
}

fn area(shape: Shape) -> Int {
    return match shape {
        Shape.Rect(w, h) => w * h,
        Shape.Dot => 0,
    }
}

fn main() -> Int {
    return area(Shape.Rect(6, 7))
}
"#;
    let (module, result) = support::analyze(source);
    assert_eq!(result.diagnostics().len(), 0);

    let function = function_named(&module, "area");
    let body = module.block(function.body.expect("function body"));
    let statement = module.stmt(body.statements[0]);
    let ql_hir::StmtKind::Return(value) = &statement.kind else {
        panic!("expected a `return` statement, found {:?}", statement.kind);
    };
    let Some(value) = *value else {
        panic!("expected the `return` to carry a value");
    };
    let ty = result.expr_ty(value).expect("the returned match is typed");
    assert!(
        !ty.is_never() && format!("{ty}").contains("Int"),
        "expected the two-field variant `match` to type as `Int`, found `{ty}`"
    );
}

#[test]
fn an_unannotated_extern_call_still_reports_a_type_mismatch() {
    let source = r#"
extern "c" fn exit(code: Int)

fn fail(code: Int) -> Never {
    exit(code);
}
"#;
    let rendered = rendered_diagnostics(source);
    assert!(
        rendered.contains(
            "error: sample.ql:4:29: function body has type mismatch: expected `Never`, found `Void`"
        ),
        "{rendered}"
    );
}

#[test]
fn never_is_rejected_as_a_parameter_type() {
    let source = r#"
fn take(value: Never) -> Int {
    return 1
}
"#;
    let rendered = rendered_diagnostics(source);
    assert!(
        rendered.contains("error: sample.ql:2:16: `Never` cannot be used as a parameter type"),
        "{rendered}"
    );
    assert!(rendered.contains("`value` has type `Never`"), "{rendered}");
}

#[test]
fn never_is_rejected_as_a_field_type() {
    let source = r#"
struct Holder {
    value: Never,
}
"#;
    let rendered = rendered_diagnostics(source);
    assert!(
        rendered.contains("error: sample.ql:3:12: `Never` cannot be used as a field type"),
        "{rendered}"
    );
    assert!(rendered.contains("`value` has type `Never`"), "{rendered}");
}

#[test]
fn a_diverging_if_in_statement_position_types_as_never() {
    // A statement-position `if` produces no value, but when no branch hands control back it
    // is not a `Void` statement either: it is a bottom value. Typing it `Void` claimed it
    // produced one, and MIR then gave it a destination temporary that `Void` never filled,
    // which the backend could not type (`could not infer LLVM type for MIR local`).
    let source = r#"
extern "c" fn exit(code: Int) -> Never

fn fail(code: Int) -> Never {
    exit(code);
}

fn stop_statement(flag: Bool) -> Int {
    if flag {
        fail(2)
    } else {
        fail(3)
    }
    return 4
}
"#;
    let (module, result) = support::analyze(source);
    assert_eq!(result.diagnostics().len(), 0);

    let function = match &module.item(module.items[2]).kind {
        ql_hir::ItemKind::Function(function) => function,
        other => panic!("expected a function item, found {other:?}"),
    };
    let body = module.block(function.body.expect("function body"));
    let statement = module.stmt(body.statements[0]);
    let ql_hir::StmtKind::Expr { expr, .. } = &statement.kind else {
        panic!(
            "expected an expression statement, found {:?}",
            statement.kind
        );
    };
    let ty = result.expr_ty(*expr).expect("the statement is typed");
    assert!(
        ty.is_never(),
        "expected the diverging `if` statement to type as `Never`, found `{ty}`"
    );
}

#[test]
fn a_diverging_if_bound_by_an_unannotated_let_types_as_never() {
    let source = r#"
extern "c" fn exit(code: Int) -> Never

fn fail(code: Int) -> Never {
    exit(code);
}

fn stop_binding(flag: Bool) -> Int {
    let value = if flag { fail(5) } else { fail(6) }
    return value
}
"#;
    let (module, result) = support::analyze(source);
    assert_eq!(result.diagnostics().len(), 0);

    let function = match &module.item(module.items[2]).kind {
        ql_hir::ItemKind::Function(function) => function,
        other => panic!("expected a function item, found {other:?}"),
    };
    let body = module.block(function.body.expect("function body"));
    let statement = module.stmt(body.statements[0]);
    let ql_hir::StmtKind::Let { value, .. } = &statement.kind else {
        panic!("expected a `let` statement, found {:?}", statement.kind);
    };
    let ty = result.expr_ty(*value).expect("the initializer is typed");
    assert!(
        ty.is_never(),
        "expected the diverging `if` initializer to type as `Never`, found `{ty}`"
    );
}
