//! `?` on a fallible enum that came from another package.
//!
//! The dependency bridge copies a dependency's public enum into the consuming
//! module as a `pub extern enum` declaration, so the type checker meets it as a
//! module item exactly like a locally declared enum. These cases pin the plan the
//! operator builds from such a declaration: the variant indices and the payload
//! types with the caller's arguments substituted, and the unchanged diagnostic
//! for a value that is not fallible at all.

use ql_hir::{Block, ExprId, ExprKind, ItemId, ItemKind, Module, StmtKind};
use ql_resolve::BuiltinType;
use ql_typeck::{FallibleEnum, QuestionPlan, Ty, analyze_module};

/// The declaration the bridge injects for `std.result.Result`.
const EXTERN_RESULT: &str = r#"
pub extern enum Result[T, E] {
    Ok(T),
    Err(E),
}
"#;

fn analyze_clean(source: &str) -> (Module, Vec<QuestionPlan>) {
    let ast = ql_parser::parse_source(source).expect("source should parse");
    let module = ql_hir::lower_module(&ast);
    let resolution = ql_resolve::resolve_module(&module);
    let result = analyze_module(&module, &resolution);
    assert!(
        result.diagnostics().is_empty(),
        "expected no diagnostics, got {:?}",
        result
            .diagnostics()
            .iter()
            .map(|diagnostic| diagnostic.message.as_str())
            .collect::<Vec<_>>()
    );

    let plans = question_plan_exprs(&module)
        .into_iter()
        .map(|expr_id| {
            result
                .question_plan(expr_id)
                .unwrap_or_else(|| panic!("`?` in `{}` has no plan", module.expr(expr_id).span))
                .clone()
        })
        .collect();
    (module, plans)
}

/// Every `let value = expr?` in declaration order.
fn question_plan_exprs(module: &Module) -> Vec<ExprId> {
    let mut found = Vec::new();
    for &item_id in &module.items {
        let ItemKind::Function(function) = &module.item(item_id).kind else {
            continue;
        };
        let Some(body) = function.body else {
            continue;
        };
        collect_question_exprs(module, body, &mut found);
    }
    found
}

fn collect_question_exprs(module: &Module, body: ql_hir::BlockId, found: &mut Vec<ExprId>) {
    let Block {
        statements, tail, ..
    } = module.block(body);
    for &stmt_id in statements {
        if let StmtKind::Let { value, .. } = module.stmt(stmt_id).kind {
            if matches!(module.expr(value).kind, ExprKind::Question(_)) {
                found.push(value);
            }
        }
    }
    if let Some(tail) = *tail {
        if matches!(module.expr(tail).kind, ExprKind::Question(_)) {
            found.push(tail);
        }
    }
}

fn enum_item_id(module: &Module, name: &str) -> ItemId {
    module
        .items
        .iter()
        .copied()
        .find(|item_id| match &module.item(*item_id).kind {
            ItemKind::Enum(enum_decl) => enum_decl.name == name,
            _ => false,
        })
        .unwrap_or_else(|| panic!("expected an enum item named `{name}`"))
}

#[test]
fn plans_a_result_declared_by_another_package() {
    let source = format!(
        r#"{EXTERN_RESULT}
fn half(value: Int) -> Result[Int, Int] {{
    return Result.Ok(value)
}}

fn run(value: Int) -> Result[Int, Int] {{
    let halved: Int = half(value)?
    return Result.Ok(halved)
}}
"#
    );

    let (module, plans) = analyze_clean(&source);

    assert_eq!(plans.len(), 1, "expected exactly one `?`");
    let plan = &plans[0];
    assert_eq!(
        plan.fallible,
        FallibleEnum::Local(enum_item_id(&module, "Result"))
    );
    assert_eq!(plan.success_variant, 0);
    assert_eq!(plan.error_variant, Some(1));
    assert_eq!(plan.success, Ty::Builtin(BuiltinType::Int));
    assert_eq!(plan.error, Some(Ty::Builtin(BuiltinType::Int)));
}

#[test]
fn plans_an_option_declared_by_another_package() {
    let source = r#"
pub extern enum Option[T] {
    Some(T),
    None,
}

fn maybe(value: Int) -> Option[Int] {
    return Option.Some(value)
}

fn run(value: Int) -> Option[Int] {
    let inner: Int = maybe(value)?
    return Option.Some(inner)
}
"#;

    let (module, plans) = analyze_clean(source);

    assert_eq!(plans.len(), 1, "expected exactly one `?`");
    let plan = &plans[0];
    assert_eq!(
        plan.fallible,
        FallibleEnum::Local(enum_item_id(&module, "Option"))
    );
    assert_eq!(plan.success_variant, 0);
    // `None` is the failure variant; the payload, not the index, says it is empty.
    assert_eq!(plan.error_variant, Some(1));
    assert_eq!(plan.success, Ty::Builtin(BuiltinType::Int));
    assert_eq!(plan.error, None);
}

#[test]
fn substitutes_the_callers_arguments_into_the_payload_types() {
    let source = format!(
        r#"{EXTERN_RESULT}
fn load() -> Result[Bool, String] {{
    return Result.Ok(true)
}}

fn run() -> Result[Bool, String] {{
    let ok: Bool = load()?
    return Result.Ok(ok)
}}
"#
    );

    let (_, plans) = analyze_clean(&source);

    assert_eq!(plans.len(), 1, "expected exactly one `?`");
    let plan = &plans[0];
    assert_eq!(plan.success, Ty::Builtin(BuiltinType::Bool));
    assert_eq!(plan.error, Some(Ty::Builtin(BuiltinType::String)));
}

#[test]
fn plans_a_result_imported_without_a_declaration() {
    // A single-file `ql check` sees `use std.result.Result` with no dependency
    // declaration in the module, so the type stays `Ty::Import` and no local item
    // exists. The operator still has to recognize the shape from the path.
    let (_, plans) = analyze_clean(
        r#"
use std.result.Result

fn half(value: Int) -> Result[Int, Int] {
    return Result.Ok(value)
}

fn run(value: Int) -> Result[Int, Int] {
    let halved: Int = half(value)?
    return Result.Ok(halved)
}
"#,
    );

    assert_eq!(plans.len(), 1, "expected exactly one `?`");
    let plan = &plans[0];
    assert_eq!(
        plan.fallible,
        FallibleEnum::Imported {
            path: "std.result.Result".to_owned()
        }
    );
    assert_eq!(plan.success_variant, 0);
    assert_eq!(plan.error_variant, Some(1));
    assert_eq!(plan.success, Ty::Builtin(BuiltinType::Int));
    assert_eq!(plan.error, Some(Ty::Builtin(BuiltinType::Int)));
}

#[test]
fn plans_an_option_imported_without_a_declaration() {
    let (_, plans) = analyze_clean(
        r#"
use std.option.Option

fn maybe(value: Int) -> Option[Int] {
    return Option.Some(value)
}

fn run(value: Int) -> Option[Int] {
    let inner: Int = maybe(value)?
    return Option.Some(inner)
}
"#,
    );

    assert_eq!(plans.len(), 1, "expected exactly one `?`");
    let plan = &plans[0];
    assert_eq!(
        plan.fallible,
        FallibleEnum::Imported {
            path: "std.option.Option".to_owned()
        }
    );
    assert_eq!(plan.success_variant, 0);
    assert_eq!(plan.error_variant, Some(1));
    assert_eq!(plan.error, None);
}

#[test]
fn an_imported_value_that_is_not_a_well_known_enum_still_diagnoses() {
    // Only the two paths the stdlib publishes a fallible enum under are recognized;
    // any other imported path keeps the diagnostic instead of being guessed at.
    let ast = ql_parser::parse_source(
        r#"
use std.geometry.Shape

fn make(shape: Shape[Int]) -> Shape[Int] {
    return shape
}

fn run(shape: Shape[Int]) -> Shape[Int] {
    let value: Int = make(shape)?
    return shape
}
"#,
    )
    .expect("source should parse");
    let module = ql_hir::lower_module(&ast);
    let resolution = ql_resolve::resolve_module(&module);
    let result = analyze_module(&module, &resolution);

    assert_eq!(
        result
            .diagnostics()
            .iter()
            .map(|diagnostic| diagnostic.message.clone())
            .collect::<Vec<_>>(),
        vec![
            "the `?` operator expects a `Result` or `Option` value, found `std.geometry.Shape[Int]`"
                .to_owned()
        ]
    );
}

#[test]
fn a_plain_value_still_diagnoses() {
    let ast = ql_parser::parse_source(
        r#"
fn helper() -> Int {
    return 1
}

fn run() -> Int {
    let value: Int = helper()?
    return value
}
"#,
    )
    .expect("source should parse");
    let module = ql_hir::lower_module(&ast);
    let resolution = ql_resolve::resolve_module(&module);
    let result = analyze_module(&module, &resolution);

    assert_eq!(
        result
            .diagnostics()
            .iter()
            .map(|diagnostic| diagnostic.message.clone())
            .collect::<Vec<_>>(),
        vec!["the `?` operator expects a `Result` or `Option` value, found `Int`".to_owned()]
    );
}
