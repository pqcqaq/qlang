mod support;

use support::diagnostic_messages;

#[test]
fn accepts_same_name_functions_with_different_parameter_types() {
    let diagnostics = diagnostic_messages(
        r#"
pub fn describe(value: Int) -> Int {
    return 1
}

pub fn describe(value: Bool) -> Int {
    return 2
}

fn main() -> Int {
    return describe(1) + describe(true)
}
"#,
    );

    assert_eq!(diagnostics, Vec::<String>::new());
}

#[test]
fn accepts_same_name_functions_with_different_parameter_counts() {
    let diagnostics = diagnostic_messages(
        r#"
pub fn max(left: Int, right: Int) -> Int {
    return left
}

pub fn max[N](values: [Int; N]) -> Int {
    return values[0]
}

fn main() -> Int {
    return max(1, 2) + max([1, 2, 3])
}
"#,
    );

    assert_eq!(diagnostics, Vec::<String>::new());
}

#[test]
fn rejects_overloads_that_only_differ_in_return_type() {
    let diagnostics = diagnostic_messages(
        r#"
pub fn pick(value: Int) -> Int {
    return value
}

pub fn pick(value: Int) -> Bool {
    return true
}
"#,
    );

    assert!(diagnostics.contains(
        &"duplicate overload of `pick`: parameter types are the same `(Int)`; overloads must differ in parameter types or parameter count".to_string()
    ));
}

#[test]
fn duplicate_reports_the_rendered_parameter_list() {
    let diagnostics = diagnostic_messages(
        r#"
pub fn combine(left: Int, right: [Bool; 2]) -> Int {
    return left
}

pub fn combine(left: Int, right: [Bool; 2]) -> Bool {
    return true
}
"#,
    );

    assert!(diagnostics.iter().any(|message| message.contains(
        "duplicate overload of `combine`: parameter types are the same `(Int, [Bool; 2])`"
    )));
}

#[test]
fn reports_no_matching_overload_with_candidate_signatures() {
    let diagnostics = diagnostic_messages(
        r#"
pub fn max(left: Int, right: Int) -> Int {
    return left
}

pub fn max[N](values: [Int; N]) -> Int {
    return values[0]
}

fn main() -> Int {
    return max(true, false)
}
"#,
    );

    assert!(diagnostics.contains(
        &"no overload of `max` accepts arguments `(Bool, Bool)`; candidates are `max(Int, Int)` and `max[N]([Int; N])`".to_string()
    ));
}

#[test]
fn reports_ambiguous_call_when_several_overloads_match() {
    let diagnostics = diagnostic_messages(
        r#"
pub fn pick(value: Int) -> Int {
    return value
}

pub fn pick(value: Int) -> Bool {
    return true
}

fn main() -> Int {
    return pick(1)
}
"#,
    );

    assert!(diagnostics.contains(&"ambiguous call to `pick`".to_string()));
}

#[test]
fn prefers_concrete_overload_over_generic_fallback() {
    let diagnostics = diagnostic_messages(
        r#"
pub fn pick(value: Int) -> Int {
    return 10
}

pub fn pick[T](value: T) -> Int {
    return 20
}

fn main() -> Int {
    return pick(3)
}
"#,
    );

    assert_eq!(diagnostics, Vec::<String>::new());
}

#[test]
fn uses_generic_overload_when_no_concrete_overload_matches() {
    let diagnostics = diagnostic_messages(
        r#"
pub fn pick(value: Int) -> Int {
    return 10
}

pub fn pick[T](value: T) -> Int {
    return 20
}

fn main() -> Int {
    return pick(true)
}
"#,
    );

    assert_eq!(diagnostics, Vec::<String>::new());
}

#[test]
fn rejects_overloaded_name_used_as_a_value() {
    let diagnostics = diagnostic_messages(
        r#"
pub fn max(left: Int, right: Int) -> Int {
    return left
}

pub fn max[N](values: [Int; N]) -> Int {
    return values[0]
}

fn main() -> Int {
    let chosen = max
    return 0
}
"#,
    );

    assert!(diagnostics.contains(
        &"overloaded function `max` must be called; candidates are `max(Int, Int)` and `max[N]([Int; N])`".to_string()
    ));
}

#[test]
fn keeps_reporting_duplicates_for_non_function_items() {
    let diagnostics = diagnostic_messages(
        r#"
struct User {}
fn User() {}
"#,
    );

    assert!(diagnostics.contains(&"duplicate top-level definition `User`".to_string()));
}

#[test]
fn rejects_function_shadowing_a_non_function_top_level_name() {
    let diagnostics = diagnostic_messages(
        r#"
const LIMIT: Int = 3

fn LIMIT() -> Int {
    return 4
}
"#,
    );

    assert!(diagnostics.contains(&"duplicate top-level definition `LIMIT`".to_string()));
}

#[test]
fn reports_named_argument_overload_call() {
    let diagnostics = diagnostic_messages(
        r#"
pub fn scale(value: Int) -> Int {
    return value
}

pub fn scale(factor: Bool) -> Int {
    return 1
}

fn main() -> Int {
    return scale(factor: true)
}
"#,
    );

    assert_eq!(diagnostics, Vec::<String>::new());
}

fn call_callee_in_main(module: &ql_hir::Module) -> ql_hir::ExprId {
    for &item_id in &module.items {
        let ql_hir::ItemKind::Function(function) = &module.item(item_id).kind else {
            continue;
        };
        if function.name != "main" {
            continue;
        }
        let body = function.body.expect("main should have a body");
        for &stmt_id in &module.block(body).statements {
            if let ql_hir::StmtKind::Let { value, .. } = &module.stmt(stmt_id).kind {
                let value = *value;
                if let ql_hir::ExprKind::Call { callee, .. } = &module.expr(value).kind {
                    return *callee;
                }
            }
        }
    }
    panic!("main should call the overloaded function");
}

fn selected_overload_is_generic(source: &str) -> bool {
    let ast = ql_parser::parse_source(source).expect("source should parse");
    let hir = ql_hir::lower_module(&ast);
    let resolution = ql_resolve::resolve_module(&hir);
    let typeck = ql_typeck::analyze_module(&hir, &resolution);
    let callee = call_callee_in_main(&hir);
    let selected = typeck
        .call_target(callee)
        .expect("the call should record a selected overload");
    !hir.function(selected).generics.is_empty()
}

#[test]
fn records_the_selected_overload_for_the_lowered_call() {
    let source = r#"
pub fn pick(value: Int) -> Int {
    return 10
}

pub fn pick[T](value: T) -> Int {
    return 20
}

fn main() -> Int {
    let first = pick(3)
    return first
}
"#;

    assert!(!selected_overload_is_generic(source));
}

#[test]
fn records_the_generic_overload_when_it_is_the_only_match() {
    let source = r#"
pub fn pick(value: Int) -> Int {
    return 10
}

pub fn pick[T](value: T) -> Int {
    return 20
}

fn main() -> Int {
    let first = pick(true)
    return first
}
"#;

    assert!(selected_overload_is_generic(source));
}

fn selected_overload_name(source: &str) -> String {
    let ast = ql_parser::parse_source(source).expect("source should parse");
    let hir = ql_hir::lower_module(&ast);
    let resolution = ql_resolve::resolve_module(&hir);
    let typeck = ql_typeck::analyze_module(&hir, &resolution);
    let callee = call_callee_in_main(&hir);
    let selected = typeck
        .call_target(callee)
        .expect("the call should record a selected overload");
    let function = hir.function(selected);
    let parameter = function
        .params
        .iter()
        .find_map(|param| match param {
            ql_hir::Param::Regular(param) => Some(&hir.ty(param.ty).kind),
            ql_hir::Param::Receiver(_) => None,
        })
        .expect("the selected overload should declare a parameter");
    match parameter {
        ql_hir::TypeKind::Named { path, .. } => path
            .segments
            .last()
            .cloned()
            .unwrap_or_else(|| "?".to_owned()),
        ql_hir::TypeKind::Pointer { .. } => "*".to_owned(),
        other => format!("{other:?}"),
    }
}

#[test]
fn picks_the_bool_declaration_out_of_a_triple_overload() {
    let source = r#"
pub fn pick(value: Int) -> Int {
    return 10
}

pub fn pick(value: Bool) -> Int {
    return 20
}

pub fn pick[T](value: T) -> Int {
    return 30
}

fn main() -> Int {
    let first = pick(true)
    return first
}
"#;

    assert_eq!(selected_overload_name(source), "Bool");
}

#[test]
fn picks_the_int_declaration_out_of_a_triple_overload() {
    let source = r#"
pub fn pick(value: Int) -> Int {
    return 10
}

pub fn pick(value: Bool) -> Int {
    return 20
}

pub fn pick[T](value: T) -> Int {
    return 30
}

fn main() -> Int {
    let first = pick(40)
    return first
}
"#;

    assert_eq!(selected_overload_name(source), "Int");
}
