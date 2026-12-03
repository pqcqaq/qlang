mod support;

use support::{diagnostic_messages, rendered_diagnostics};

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
