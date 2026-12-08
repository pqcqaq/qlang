use ql_ast::{ItemKind, Param, TypeExprKind};
use ql_parser::parse_source;

fn function_params(source: &str) -> Vec<Param> {
    let module = parse_source(source).expect("borrow parameter fixture should parse");
    module
        .items
        .iter()
        .find_map(|item| match &item.kind {
            ItemKind::Function(function) => Some(function.params.clone()),
            _ => None,
        })
        .expect("fixture should contain a function")
}

#[test]
fn parses_read_only_borrow_parameter_types() {
    let params = function_params(
        r#"
fn combine(first: &Int, second: Int, third: &[Int; 2]) -> Int {
    return first
}
"#,
    );

    assert_eq!(params.len(), 3);
    assert!(
        matches!(
            &params[0],
            Param::Regular { name, is_borrow: true, ty, .. }
                if name == "first"
                    && matches!(&ty.kind, TypeExprKind::Named { path, .. }
                        if path.segments.len() == 1 && path.segments[0] == "Int")
        ),
        "first parameter should be a read-only borrow"
    );
    assert!(
        matches!(
            &params[1],
            Param::Regular { name, is_borrow: false, .. } if name == "second"
        ),
        "a plain parameter must not be marked as a borrow"
    );
    assert!(
        matches!(
            &params[2],
            Param::Regular { name, is_borrow: true, ty, .. }
                if name == "third"
                    && matches!(&ty.kind, TypeExprKind::Array { .. })
        ),
        "the `&` marker applies to the rest of the type, not to the parameter name"
    );
}

#[test]
fn rejects_mutable_borrow_parameter_types() {
    let errors = parse_source(
        r#"
fn mutate(value: &mut Int) {}
"#,
    )
    .expect_err("`&mut T` parameters are not supported yet");

    assert!(
        errors
            .iter()
            .any(|error| error.message.contains("mutable borrow types `&mut T`")),
        "expected a clear `&mut` rejection, got: {errors:?}"
    );
}

#[test]
fn rejects_borrow_types_outside_function_parameters() {
    let errors = parse_source(
        r#"
fn leak() -> &Int {
    return 0
}
"#,
    )
    .expect_err("borrow return types are not supported");

    assert!(
        errors
            .iter()
            .any(|error| error.message.contains("only allowed on function parameters")),
        "expected a borrow-position error, got: {errors:?}"
    );
}
