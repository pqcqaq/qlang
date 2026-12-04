use std::fs;
use std::path::PathBuf;

use ql_ast::{
    BinaryOp, Block, ExprKind, ItemKind, Param, PatternKind, StmtKind, TypeExprKind, Visibility,
};
use ql_parser::parse_source;

fn fixture(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/parser")
        .join(path)
}

#[test]
fn parses_pass_fixture() {
    let source = fs::read_to_string(fixture("pass/basic.ql")).expect("read pass fixture");
    let module = parse_source(&source).expect("pass fixture should parse");

    assert_eq!(module.package.unwrap().path.segments, vec!["demo", "main"]);
    assert_eq!(module.uses.len(), 2);
    assert_eq!(module.items.len(), 5);
}

#[test]
fn parses_control_flow_fixture() {
    let source = fs::read_to_string(fixture("pass/control_flow.ql")).expect("read pass fixture");
    let module = parse_source(&source).expect("control flow fixture should parse");

    assert_eq!(
        module.package.unwrap().path.segments,
        vec!["demo", "control"]
    );
    assert_eq!(module.items.len(), 2);
}

#[test]
fn parses_phase1_declarations_fixture() {
    let source =
        fs::read_to_string(fixture("pass/phase1_declarations.ql")).expect("read pass fixture");
    let module = parse_source(&source).expect("phase1 declarations fixture should parse");

    assert_eq!(
        module.package.unwrap().path.segments,
        vec!["demo", "phase1"]
    );
    assert!(
        module
            .items
            .iter()
            .any(|item| matches!(item.kind, ItemKind::Const(_)))
    );
    assert!(
        module
            .items
            .iter()
            .any(|item| matches!(item.kind, ItemKind::Static(_)))
    );
    assert!(
        module
            .items
            .iter()
            .any(|item| matches!(&item.kind, ItemKind::TypeAlias(alias) if alias.is_opaque))
    );
    assert!(
        module
            .items
            .iter()
            .any(|item| matches!(item.kind, ItemKind::Trait(_)))
    );
    assert!(
        module
            .items
            .iter()
            .any(|item| matches!(item.kind, ItemKind::Impl(_)))
    );
    assert!(
        module
            .items
            .iter()
            .any(|item| matches!(item.kind, ItemKind::Extend(_)))
    );
    assert!(
        module
            .items
            .iter()
            .any(|item| matches!(item.kind, ItemKind::ExternBlock(_)))
    );
    assert!(
        module.items.iter().any(
            |item| matches!(&item.kind, ItemKind::Function(function) if function.abi.is_some())
        )
    );

    let extern_block = module
        .items
        .iter()
        .find_map(|item| match &item.kind {
            ItemKind::ExternBlock(block) => Some(block),
            _ => None,
        })
        .expect("phase1 fixture should contain extern block");
    assert_eq!(extern_block.visibility, Visibility::Public);
    assert!(matches!(
        extern_block.functions.first(),
        Some(function)
            if matches!(
                function.params.first(),
                Some(Param::Regular {
                    ty,
                    ..
                }) if matches!(&ty.kind, TypeExprKind::Pointer { is_const: true, inner }
                    if matches!(
                        &inner.kind,
                        TypeExprKind::Named { path, args } if path.segments.as_slice() == ["U8"] && args.is_empty()
                    ))
            )
    ));

    assert!(
        module.items.iter().any(|item| matches!(
            &item.kind,
            ItemKind::Function(function)
                if function.name == "keyword_passthrough"
                    && matches!(function.params.first(), Some(Param::Regular { name, .. }) if name == "type")
        ))
    );
}

#[test]
fn reports_fail_fixture() {
    let source = fs::read_to_string(fixture("fail/missing_name.ql")).expect("read fail fixture");
    let errors = parse_source(&source).expect_err("fail fixture should not parse");

    assert!(!errors.is_empty());
    assert!(
        errors
            .iter()
            .any(|error| error.message.contains("expected function name"))
    );
}

#[test]
fn reports_bad_match_fixture() {
    let source = fs::read_to_string(fixture("fail/bad_match.ql")).expect("read fail fixture");
    let errors = parse_source(&source).expect_err("bad match fixture should not parse");

    assert!(
        errors
            .iter()
            .any(|error| error.message.contains("expected `=>` in match arm"))
    );
}

#[test]
fn reports_bad_extern_fixture() {
    let source = fs::read_to_string(fixture("fail/bad_extern.ql")).expect("read fail fixture");
    let errors = parse_source(&source).expect_err("bad extern fixture should not parse");

    assert!(
        errors
            .iter()
            .any(|error| error.message.contains("expected `fn` in extern block"))
    );
}

#[test]
fn parses_top_level_extern_function_definitions() {
    let source = r#"
extern "c" pub fn q_add(left: Int, right: Int) -> Int {
    return left + right
}
"#;
    let module = parse_source(source).expect("extern definition fixture should parse");
    let function = match &module.items[0].kind {
        ItemKind::Function(function) => function,
        other => panic!("expected function item, got {other:?}"),
    };

    assert_eq!(function.abi.as_deref(), Some("c"));
    assert!(matches!(function.visibility, Visibility::Public));
    assert!(
        function.body.is_some(),
        "extern function definition should keep its body"
    );
}

#[test]
fn parses_control_flow_heads_without_struct_literal_bias() {
    let source = r#"
fn probe() {
    if ready {}
    while ready {}
    for item in ready {}
    match ready {
        _ => {}
    }
}
"#;
    let module = parse_source(source).expect("control-flow heads should parse");
    let function = match &module.items[0].kind {
        ItemKind::Function(function) => function,
        other => panic!("expected function item, got {other:?}"),
    };
    let body = function.body.as_ref().expect("function should have a body");

    assert!(matches!(
        &body.statements[0].kind,
        StmtKind::Expr { expr, .. }
            if matches!(
                &expr.kind,
                ExprKind::If { condition, .. }
                    if matches!(&condition.kind, ExprKind::Name(name) if name == "ready")
            )
    ));
    assert!(matches!(
        &body.statements[1].kind,
        StmtKind::While { condition, .. }
            if matches!(&condition.kind, ExprKind::Name(name) if name == "ready")
    ));
    assert!(matches!(
        &body.statements[2].kind,
        StmtKind::For { iterable, .. }
            if matches!(&iterable.kind, ExprKind::Name(name) if name == "ready")
    ));
    assert!(matches!(
        body.tail.as_deref(),
        Some(expr)
            if matches!(
                &expr.kind,
                ExprKind::Match { value, .. }
                    if matches!(&value.kind, ExprKind::Name(name) if name == "ready")
            )
    ));
}

#[test]
fn parses_for_heads_with_unparenthesized_struct_literal_iterables() {
    let source = r#"
struct Payload {
    values: [Int; 2],
}

async fn probe() {
    for value in Payload { values: [1, 2] }.values {}
    for await value in Payload { values: [3, 4] }.values {}
}
"#;
    let module = parse_source(source).expect("for heads should allow struct literal iterables");
    let function = match &module.items[1].kind {
        ItemKind::Function(function) => function,
        other => panic!("expected function item, got {other:?}"),
    };
    let body = function.body.as_ref().expect("function should have a body");

    assert!(matches!(
        &body.statements[0].kind,
        StmtKind::For {
            is_await: false,
            iterable,
            ..
        } if matches!(
            &iterable.kind,
            ExprKind::Member { object, field, .. }
                if field == "values"
                    && matches!(
                        &object.kind,
                        ExprKind::StructLiteral { path, .. }
                            if path.segments.as_slice() == ["Payload"]
                    )
        )
    ));
    assert!(matches!(
        &body.statements[1].kind,
        StmtKind::For {
            is_await: true,
            iterable,
            ..
        } if matches!(
            &iterable.kind,
            ExprKind::Member { object, field, .. }
                if field == "values"
                    && matches!(
                        &object.kind,
                        ExprKind::StructLiteral { path, .. }
                            if path.segments.as_slice() == ["Payload"]
                    )
        )
    ));
}

#[test]
fn parses_projected_struct_literals_in_control_flow_heads_without_paren_wrappers() {
    let source = r#"
struct FlagState {
    ready: Bool,
}

struct PairPayload {
    values: (Int, Int),
}

fn probe() {
    if FlagState { ready: true }.ready {}
    while FlagState { ready: false }.ready {}
    let value = match PairPayload { values: (1, 2) }.values[0] {
        1 => 42,
        _ => 0,
    }
}
"#;
    let module = parse_source(source).expect("projected control-flow heads should parse");
    let function = match &module.items[2].kind {
        ItemKind::Function(function) => function,
        other => panic!("expected function item, got {other:?}"),
    };
    let body = function.body.as_ref().expect("function should have a body");

    assert!(matches!(
        &body.statements[0].kind,
        StmtKind::Expr { expr, .. }
            if matches!(
                &expr.kind,
                ExprKind::If { condition, .. }
                    if matches!(
                        &condition.kind,
                        ExprKind::Member { object, field, .. }
                            if field == "ready"
                                && matches!(
                                    &object.kind,
                                    ExprKind::StructLiteral { path, .. }
                                        if path.segments.as_slice() == ["FlagState"]
                                )
                    )
            )
    ));
    assert!(matches!(
        &body.statements[1].kind,
        StmtKind::While { condition, .. }
            if matches!(
                &condition.kind,
                ExprKind::Member { object, field, .. }
                    if field == "ready"
                        && matches!(
                            &object.kind,
                            ExprKind::StructLiteral { path, .. }
                                if path.segments.as_slice() == ["FlagState"]
                        )
            )
    ));
    assert!(matches!(
        &body.statements[2].kind,
        StmtKind::Let { value, .. }
            if matches!(
                &value.kind,
                ExprKind::Match { value, .. }
                    if matches!(
                        &value.kind,
                        ExprKind::Bracket { target, items }
                            if items.len() == 1
                                && matches!(&items[0].kind, ExprKind::Integer(index) if index == "0")
                                && matches!(
                                    &target.kind,
                                    ExprKind::Member { object, field, .. }
                                        if field == "values"
                                            && matches!(
                                                &object.kind,
                                                ExprKind::StructLiteral { path, .. }
                                                    if path.segments.as_slice() == ["PairPayload"]
                                            )
                                )
                    )
            )
    ));
}

#[test]
fn preserves_single_element_tuple_types() {
    let source = "fn takes_one(value: (Int,)) -> (Int,) { return value }";
    let module = parse_source(source).expect("single-element tuple types should parse");
    let function = match &module.items[0].kind {
        ItemKind::Function(function) => function,
        other => panic!("expected function item, got {other:?}"),
    };

    assert!(matches!(
        function.params.first(),
        Some(Param::Regular { ty, .. })
            if matches!(&ty.kind, TypeExprKind::Tuple(items) if items.len() == 1)
    ));
    assert!(matches!(
        function.return_type.as_ref(),
        Some(ty)
            if matches!(&ty.kind, TypeExprKind::Tuple(items) if items.len() == 1)
    ));
}

#[test]
fn parses_array_types_in_function_signatures() {
    let source = "fn takes(values: [Int; 0b11]) -> [String; 0x1] { return [\"ok\"] }";
    let module = parse_source(source).expect("array types should parse");
    let function = match &module.items[0].kind {
        ItemKind::Function(function) => function,
        other => panic!("expected function item, got {other:?}"),
    };

    assert!(matches!(
        function.params.first(),
        Some(Param::Regular { ty, .. })
            if matches!(
                &ty.kind,
                TypeExprKind::Array { element, len }
                    if len == "0b11"
                        && matches!(
                            &element.kind,
                            TypeExprKind::Named { path, args }
                                if path.segments.as_slice() == ["Int"] && args.is_empty()
                        )
            )
    ));
    assert!(matches!(
        function.return_type.as_ref(),
        Some(ty)
            if matches!(
                &ty.kind,
                TypeExprKind::Array { element, len }
                    if len == "0x1"
                        && matches!(
                            &element.kind,
                            TypeExprKind::Named { path, args }
                                if path.segments.as_slice() == ["String"] && args.is_empty()
                        )
            )
    ));
}

#[test]
fn parses_generic_array_length_types_in_function_signatures() {
    let source = "fn first[T, N](values: [T; N]) -> T { return values[0] }";
    let module = parse_source(source).expect("generic array length types should parse");
    let function = match &module.items[0].kind {
        ItemKind::Function(function) => function,
        other => panic!("expected function item, got {other:?}"),
    };

    assert_eq!(function.generics.len(), 2);
    assert_eq!(function.generics[0].name, "T");
    assert_eq!(function.generics[1].name, "N");
    assert!(matches!(
        function.params.first(),
        Some(Param::Regular { ty, .. })
            if matches!(
                &ty.kind,
                TypeExprKind::Array { element, len }
                    if len == "N"
                        && matches!(
                            &element.kind,
                            TypeExprKind::Named { path, args }
                                if path.segments.as_slice() == ["T"] && args.is_empty()
                        )
            )
    ));
}

#[test]
fn parses_repeat_array_literals() {
    let source = "fn fill[T, N](value: T) -> [T; N] { return [value; N] }";
    let module = parse_source(source).expect("repeat array literals should parse");
    let function = match &module.items[0].kind {
        ItemKind::Function(function) => function,
        other => panic!("expected function item, got {other:?}"),
    };
    let body = function.body.as_ref().expect("function should have a body");
    let return_stmt = body
        .statements
        .first()
        .expect("function body should contain a return");
    let ql_ast::StmtKind::Return(Some(expr)) = &return_stmt.kind else {
        panic!("expected return statement, got {return_stmt:?}");
    };

    assert!(matches!(
        &expr.kind,
        ExprKind::RepeatArray { value, len, .. }
            if len == "N" && matches!(&value.kind, ExprKind::Name(name) if name == "value")
    ));
}

#[test]
fn attaches_spans_to_nested_nodes() {
    let source = "fn main() { let value = 1 }";
    let module = parse_source(source).expect("span fixture should parse");
    let item = &module.items[0];

    assert_eq!(
        &source[item.span.start..item.span.end],
        "fn main() { let value = 1 }"
    );

    let function = match &item.kind {
        ItemKind::Function(function) => function,
        other => panic!("expected function item, got {other:?}"),
    };
    let body = function.body.as_ref().expect("function should have a body");
    assert_eq!(&source[body.span.start..body.span.end], "{ let value = 1 }");

    let stmt = &body.statements[0];
    assert_eq!(&source[stmt.span.start..stmt.span.end], "let value = 1");
    assert!(matches!(
        &stmt.kind,
        StmtKind::Let { value, .. } if &source[value.span.start..value.span.end] == "1"
    ));
}

#[test]
fn captures_precise_identifier_spans_for_semantic_nodes() {
    let source = r#"
fn sample[T](value: Int) {
    let Point { x, y: alias } = point
    Point { x, y: alias };
    run(left: 1);
    user.name;
    let closure = (item) => item
}
"#;
    let module = parse_source(source).expect("span fixture should parse");
    let function = match &module.items[0].kind {
        ItemKind::Function(function) => function,
        other => panic!("expected function item, got {other:?}"),
    };

    assert_eq!(
        &source[function.name_span.start..function.name_span.end],
        "sample"
    );
    assert_eq!(
        &source[function.generics[0].name_span.start..function.generics[0].name_span.end],
        "T"
    );
    let Param::Regular {
        name_span: param_span,
        ..
    } = &function.params[0]
    else {
        panic!("expected regular parameter");
    };
    assert_eq!(&source[param_span.start..param_span.end], "value");

    let body = function.body.as_ref().expect("function should have body");
    let StmtKind::Let { pattern, .. } = &body.statements[0].kind else {
        panic!("expected let statement");
    };
    let PatternKind::Struct { fields, .. } = &pattern.kind else {
        panic!("expected struct pattern");
    };
    assert_eq!(
        &source[fields[0].name_span.start..fields[0].name_span.end],
        "x"
    );
    assert_eq!(
        &source[fields[1].name_span.start..fields[1].name_span.end],
        "y"
    );

    let StmtKind::Expr { expr, .. } = &body.statements[1].kind else {
        panic!("expected expression statement");
    };
    let ExprKind::StructLiteral { fields, .. } = &expr.kind else {
        panic!("expected struct literal");
    };
    assert_eq!(
        &source[fields[0].name_span.start..fields[0].name_span.end],
        "x"
    );
    assert_eq!(
        &source[fields[1].name_span.start..fields[1].name_span.end],
        "y"
    );

    let StmtKind::Expr { expr, .. } = &body.statements[3].kind else {
        panic!("expected member expression statement");
    };
    let ExprKind::Member { field_span, .. } = &expr.kind else {
        panic!("expected member expression");
    };
    assert_eq!(&source[field_span.start..field_span.end], "name");

    let StmtKind::Expr { expr, .. } = &body.statements[2].kind else {
        panic!("expected call statement");
    };
    let ExprKind::Call { args, .. } = &expr.kind else {
        panic!("expected call expression");
    };
    let ql_ast::CallArg::Named { name_span, .. } = &args[0] else {
        panic!("expected named call argument");
    };
    assert_eq!(&source[name_span.start..name_span.end], "left");

    let StmtKind::Let { value, .. } = &body.statements[4].kind else {
        panic!("expected closure binding");
    };
    let ExprKind::Closure { params, .. } = &value.kind else {
        panic!("expected closure expression");
    };
    assert_eq!(&source[params[0].span.start..params[0].span.end], "item");
}

#[test]
fn parses_typed_closure_parameters() {
    let source = r#"
fn main() {
    let closure = (value: Int, apply: (Int) -> Int) => apply(value);
}
"#;
    let module = parse_source(source).expect("typed closure should parse");
    let function = match &module.items[0].kind {
        ItemKind::Function(function) => function,
        other => panic!("expected function item, got {other:?}"),
    };
    let body = function.body.as_ref().expect("function should have body");
    let StmtKind::Let { value, .. } = &body.statements[0].kind else {
        panic!("expected closure binding");
    };
    let ExprKind::Closure { params, .. } = &value.kind else {
        panic!("expected closure expression");
    };

    let value_ty = params[0]
        .ty
        .as_ref()
        .expect("first closure param should have type");
    assert!(matches!(
        &value_ty.kind,
        ql_ast::TypeExprKind::Named { path, args }
        if path.segments == ["Int"] && args.is_empty()
    ));

    let apply_ty = params[1]
        .ty
        .as_ref()
        .expect("second closure param should have type");
    assert!(matches!(
        &apply_ty.kind,
        ql_ast::TypeExprKind::Callable { params, ret }
        if params.len() == 1
            && matches!(
                &params[0].kind,
                ql_ast::TypeExprKind::Named { path, args }
                if path.segments == ["Int"] && args.is_empty()
            )
            && matches!(
                &ret.kind,
                ql_ast::TypeExprKind::Named { path, args }
                if path.segments == ["Int"] && args.is_empty()
            )
    ));
}

#[test]
fn parses_local_binding_type_annotations() {
    let source = r#"
fn main() {
    let run: (Int) -> Int = (value) => value + 1;
}
"#;
    let module = parse_source(source).expect("annotated local binding should parse");
    let function = match &module.items[0].kind {
        ItemKind::Function(function) => function,
        other => panic!("expected function item, got {other:?}"),
    };
    let body = function.body.as_ref().expect("function should have body");
    let StmtKind::Let { ty, value, .. } = &body.statements[0].kind else {
        panic!("expected let statement");
    };
    let ty = ty
        .as_ref()
        .expect("local binding should preserve type annotation");
    let ql_ast::TypeExprKind::Callable { params, ret } = &ty.kind else {
        panic!("expected callable type annotation");
    };
    assert_eq!(params.len(), 1);
    assert!(matches!(params[0].kind, ql_ast::TypeExprKind::Named { .. }));
    assert!(matches!(ret.kind, ql_ast::TypeExprKind::Named { .. }));
    let ExprKind::Closure { params, .. } = &value.kind else {
        panic!("expected closure expression");
    };
    assert!(params[0].ty.is_none());
}

#[test]
fn keeps_parenthesized_expressions_after_closure_backtracking() {
    let source = r#"
fn main() {
    (1 + 2) * 3;
}
"#;
    let module = parse_source(source).expect("parenthesized expression should still parse");
    let function = match &module.items[0].kind {
        ItemKind::Function(function) => function,
        other => panic!("expected function item, got {other:?}"),
    };
    let body = function.body.as_ref().expect("function should have body");
    let StmtKind::Expr { expr, .. } = &body.statements[0].kind else {
        panic!("expected expression statement");
    };
    let ExprKind::Binary { op, .. } = &expr.kind else {
        panic!("expected binary expression");
    };
    assert_eq!(*op, ql_ast::BinaryOp::Mul);
}

#[test]
fn captures_precise_receiver_parameter_spans() {
    let source = r#"
impl Counter {
    fn read(var self) -> Int {}
}
"#;
    let module = parse_source(source).expect("receiver fixture should parse");
    let impl_block = match &module.items[0].kind {
        ItemKind::Impl(impl_block) => impl_block,
        other => panic!("expected impl item, got {other:?}"),
    };
    let function = &impl_block.methods[0];
    let Param::Receiver {
        span: receiver_span,
        ..
    } = &function.params[0]
    else {
        panic!("expected receiver parameter");
    };

    assert_eq!(&source[receiver_span.start..receiver_span.end], "var self");
}

#[test]
fn captures_precise_reference_mut_receiver_parameter_span() {
    let source = r#"
impl Counter {
    fn bump(&mut self, amount: Int) -> Int {}
}
"#;
    let module = parse_source(source).expect("receiver fixture should parse");
    let impl_block = match &module.items[0].kind {
        ItemKind::Impl(impl_block) => impl_block,
        other => panic!("expected impl item, got {other:?}"),
    };
    let function = &impl_block.methods[0];
    let Param::Receiver {
        kind,
        span: receiver_span,
    } = &function.params[0]
    else {
        panic!("expected receiver parameter");
    };

    assert_eq!(*kind, ql_ast::ReceiverKind::Exclusive);
    assert_eq!(&source[receiver_span.start..receiver_span.end], "&mut self");
}

#[test]
fn captures_precise_path_segment_spans_for_variant_uses() {
    let source = r#"
fn sample() {
    let config = Command.Config { retries: 1 }
    match config {
        Command.Retry(times) => times,
    }
}
"#;
    let module = parse_source(source).expect("variant path fixture should parse");
    let function = match &module.items[0].kind {
        ItemKind::Function(function) => function,
        other => panic!("expected function item, got {other:?}"),
    };
    let body = function.body.as_ref().expect("function should have body");

    let StmtKind::Let { value, .. } = &body.statements[0].kind else {
        panic!("expected variant struct literal binding");
    };
    let ExprKind::StructLiteral { path, .. } = &value.kind else {
        panic!("expected variant struct literal");
    };
    assert_eq!(
        &source[path.first_segment_span().expect("root span").start
            ..path.first_segment_span().expect("root span").end],
        "Command"
    );
    assert_eq!(
        &source[path.last_segment_span().expect("variant span").start
            ..path.last_segment_span().expect("variant span").end],
        "Config"
    );

    let match_expr = body
        .tail
        .as_ref()
        .expect("match expression should be block tail");
    let ExprKind::Match { arms, .. } = &match_expr.kind else {
        panic!("expected match expression");
    };
    let PatternKind::TupleStruct { path, .. } = &arms[0].pattern.kind else {
        panic!("expected tuple-struct variant pattern");
    };
    assert_eq!(
        &source[path.last_segment_span().expect("variant span").start
            ..path.last_segment_span().expect("variant span").end],
        "Retry"
    );
}

#[test]
fn captures_precise_import_name_and_alias_spans() {
    let source = r#"
use std.collections.HashMap as Map
use std.io.{Reader, Writer as StreamWriter}
"#;
    let module = parse_source(source).expect("import fixture should parse");

    let direct = &module.uses[0];
    assert_eq!(direct.alias.as_deref(), Some("Map"));
    assert_eq!(
        &source[direct.alias_span.expect("direct import alias span").start
            ..direct.alias_span.expect("direct import alias span").end],
        "Map"
    );
    assert_eq!(
        &source[direct
            .prefix
            .last_segment_span()
            .expect("direct import tail span")
            .start
            ..direct
                .prefix
                .last_segment_span()
                .expect("direct import tail span")
                .end],
        "HashMap"
    );

    let grouped = module.uses[1]
        .group
        .as_ref()
        .expect("grouped import should have members");
    assert_eq!(
        &source[grouped[0].name_span.start..grouped[0].name_span.end],
        "Reader"
    );
    assert_eq!(
        &source[grouped[1].name_span.start..grouped[1].name_span.end],
        "Writer"
    );
    assert_eq!(grouped[1].alias.as_deref(), Some("StreamWriter"));
    assert_eq!(
        &source[grouped[1]
            .alias_span
            .expect("grouped import alias span")
            .start
            ..grouped[1]
                .alias_span
                .expect("grouped import alias span")
                .end],
        "StreamWriter"
    );
}
#[test]
fn accepts_block_shaped_expression_statements_without_semicolons() {
    let source = r#"
fn main() -> Int {
    var s = 0
    var items = [1, 2, 3]
    if s == 0 { s = 1 }
    s = 2
    match s { _ => { s = 3 } }
    s = 4
    unsafe { s = 5 }
    s = 6
    { s = 7 }
    s = 8
    loop { break }
    s = 9
    for item in items { s = item }
    s = 10
    while s < 11 { s = 11 }
    s = 12
    return s
}
"#;
    let module = parse_source(source).expect("block-shaped statements should need no semicolon");
    let function = match &module.items[0].kind {
        ItemKind::Function(function) => function,
        other => panic!("expected function item, got {other:?}"),
    };
    let body = function.body.as_ref().expect("function body");

    let block_shaped = body
        .statements
        .iter()
        .filter(|stmt| match &stmt.kind {
            StmtKind::Expr { expr, terminated } => !*terminated && is_block_shaped(expr),
            _ => false,
        })
        .count();
    assert_eq!(
        block_shaped, 4,
        "`if`, `match`, `unsafe` and bare blocks are statement-terminating expressions"
    );
    assert!(
        body.statements
            .iter()
            .any(|stmt| matches!(stmt.kind, StmtKind::Loop { .. })),
        "`loop` should stay a dedicated statement"
    );
    assert!(
        body.statements
            .iter()
            .any(|stmt| matches!(stmt.kind, StmtKind::For { .. })),
        "`for` should stay a dedicated statement"
    );
    assert!(
        body.statements
            .iter()
            .any(|stmt| matches!(stmt.kind, StmtKind::While { .. })),
        "`while` should stay a dedicated statement"
    );
    assert!(
        body.statements.iter().any(|stmt| matches!(
            stmt.kind,
            StmtKind::Expr {
                terminated: false,
                ..
            }
        )),
        "the assignment after a block-shaped statement should parse as a statement"
    );
}

#[test]
fn accepts_block_shaped_expression_statements_before_return_and_close() {
    let source = r#"
fn before_return(flag: Bool) -> Int {
    var s = 0
    if flag { s = 1 }
    return s
}

fn before_close(flag: Bool) {
    var s = 0
    match s { _ => { s = 1 } }
}
"#;
    parse_source(source).expect("block-shaped statements before `return` and `}` should parse");
}

#[test]
fn rejects_value_statement_not_followed_by_semicolon() {
    let source = r#"
fn main() {
    var s = 0
    s
    s
}
"#;
    let errors = parse_source(source).expect_err("a value statement still needs a semicolon");
    assert!(
        errors
            .iter()
            .any(|error| error.message.contains("expected `;` or end of block")),
        "expected missing-semicolon diagnostic, got {errors:?}"
    );
}

#[test]
fn accepts_call_statements_without_semicolons() {
    let source = r#"
fn first(x: Int) -> Int { return x }

fn main() -> Int {
    first(1)
    first(2)
    return 42
}
"#;
    let module = parse_source(source).expect("a call statement should need no semicolon");
    let body = function_body(&module, "main");
    assert_eq!(
        semicolonless_expr_statements(body),
        2,
        "both calls should be expression statements without a `;`"
    );
}

#[test]
fn accepts_method_call_statements_without_semicolons() {
    let source = r#"
struct Holder { value: Int }

impl Holder {
    pub fn touch(self) -> Int { return self.value }
    pub fn poke(self) -> Int { return self.value }
}

fn first(x: Int) -> Int { return x }

fn main() -> Int {
    let holder: Holder = Holder { value: 1 }
    first(1)
    holder.touch()
    holder.poke()
    return 42
}
"#;
    let module = parse_source(source).expect("method call statements should need no semicolon");
    let body = function_body(&module, "main");
    assert_eq!(
        semicolonless_expr_statements(body),
        3,
        "the call, `holder.touch()` and `holder.poke()` are all statements"
    );
}

#[test]
fn accepts_index_statements_without_semicolons() {
    let source = r#"
fn main() -> Int {
    let values: [Int; 2] = [1, 2]
    values[0]
    values[1]
    return 42
}
"#;
    let module = parse_source(source).expect("index statements should need no semicolon");
    let body = function_body(&module, "main");
    assert_eq!(
        semicolonless_expr_statements(body),
        2,
        "`values[0]` and `values[1]` are separate index statements"
    );
}

#[test]
fn accepts_call_statement_before_a_let() {
    let source = r#"
fn first(x: Int) -> Int { return x }

fn main() -> Int {
    first(1)
    let value: Int = 2
    return 42
}
"#;
    let module =
        parse_source(source).expect("a call statement before `let` should need no semicolon");
    let body = function_body(&module, "main");
    assert!(matches!(body.statements[0].kind, StmtKind::Expr { .. }));
    assert!(matches!(body.statements[1].kind, StmtKind::Let { .. }));
}

#[test]
fn keeps_assignment_statements_as_assignments() {
    let source = r#"
struct Items { values: [Int; 2] }

fn main() -> Int {
    var scalar: Int = 0
    scalar = 1
    var items: Items = Items { values: [0, 0] }
    items.values[0] = 1
    return 42
}
"#;
    let module = parse_source(source).expect("assignments should still parse as statements");
    let body = function_body(&module, "main");
    for (index, stmt) in body.statements.iter().enumerate() {
        if let StmtKind::Expr { expr, .. } = &stmt.kind {
            assert!(
                matches!(
                    expr.kind,
                    ExprKind::Binary {
                        op: BinaryOp::Assign,
                        ..
                    }
                ),
                "statement {index} ({expr:?}) should be an assignment, not a call or an index"
            );
        }
    }
}

fn is_block_shaped(expr: &ql_ast::Expr) -> bool {
    matches!(
        expr.kind,
        ExprKind::Block(_) | ExprKind::Unsafe(_) | ExprKind::If { .. } | ExprKind::Match { .. }
    )
}

/// Body of the item named `name`, so a test can name the function it means
/// instead of counting items.
fn function_body<'a>(module: &'a ql_ast::Module, name: &str) -> &'a Block {
    let function = module
        .items
        .iter()
        .find_map(|item| match &item.kind {
            ItemKind::Function(function) if function.name == name => Some(function),
            _ => None,
        })
        .unwrap_or_else(|| panic!("expected a function named `{name}`"));
    function.body.as_ref().expect("function body")
}

/// Count the expression statements in `body` that carry no `;`.
fn semicolonless_expr_statements(body: &Block) -> usize {
    body.statements
        .iter()
        .filter(|stmt| {
            matches!(
                stmt.kind,
                StmtKind::Expr {
                    terminated: false,
                    ..
                }
            )
        })
        .count()
}

#[test]
fn parses_sizeof_and_alignof_as_type_operand_builtins() {
    let source = r#"
struct Pair {
    first: Int,
    second: U8,
}

fn main() -> Int {
    let a: Int = sizeof(Int)
    let b: Int = alignof(*mut Pair)
    let c: Int = sizeof([U8; 4])
    return a + b + c
}
"#;
    let module = parse_source(source).expect("`sizeof`/`alignof` should parse");

    let mut found = Vec::new();
    for item in &module.items {
        let ItemKind::Function(function) = &item.kind else {
            continue;
        };
        let Some(body) = &function.body else {
            continue;
        };
        for statement in &body.statements {
            let StmtKind::Let { value, .. } = &statement.kind else {
                continue;
            };
            if let ExprKind::SizeOf { ty, is_align } = &value.kind {
                found.push((*is_align, ty.clone()));
            }
        }
    }

    assert_eq!(found.len(), 3, "expected three builtin type operands");
    assert!(!found[0].0, "`sizeof` should not set the align flag");
    assert!(matches!(found[0].1.kind, TypeExprKind::Named { .. }));
    assert!(found[1].0, "`alignof` should set the align flag");
    assert!(matches!(found[1].1.kind, TypeExprKind::Pointer { .. }));
    assert!(matches!(found[2].1.kind, TypeExprKind::Array { .. }));
}

#[test]
fn rejects_a_value_where_sizeof_expects_a_type() {
    let source = r#"
fn main() -> Int {
    return sizeof(1)
}
"#;
    let errors = parse_source(source).expect_err("`sizeof(1)` should not parse");
    assert!(
        errors
            .iter()
            .any(|error| error.message.contains("`sizeof` takes a type, not a value")),
        "expected the value-as-type diagnostic, got {errors:?}"
    );
}

#[test]
fn keeps_a_bare_sizeof_name_as_an_ordinary_name() {
    let source = r#"
fn main() -> Int {
    let sizeof: Int = 1
    return sizeof
}
"#;
    let module = parse_source(source).expect("a bare `sizeof` name should still parse");

    let mut names = Vec::new();
    for item in &module.items {
        let ItemKind::Function(function) = &item.kind else {
            continue;
        };
        let Some(body) = &function.body else {
            continue;
        };
        for statement in &body.statements {
            if let StmtKind::Return(Some(value)) = &statement.kind
                && let ExprKind::Name(name) = &value.kind
            {
                names.push(name.clone());
            }
        }
    }

    assert_eq!(names, vec!["sizeof".to_owned()]);
}
