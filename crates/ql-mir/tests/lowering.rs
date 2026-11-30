use ql_hir::lower_module as lower_hir;
use ql_mir::{
    Constant, MirBody, MirModule, Operand, Rvalue, StatementKind, lower_module as lower_mir,
    render_module,
};
use ql_parser::parse_source;
use ql_resolve::resolve_module;

fn lower(source: &str) -> MirModule {
    let ast = parse_source(source).expect("source should parse");
    let hir = lower_hir(&ast);
    let resolution = resolve_module(&hir);
    lower_mir(&hir, &resolution)
}

fn render(source: &str) -> String {
    let ast = parse_source(source).expect("source should parse");
    let hir = lower_hir(&ast);
    let resolution = resolve_module(&hir);
    let mir = lower_mir(&hir, &resolution);
    render_module(&mir, &hir)
}

fn body_named<'a>(mir: &'a MirModule, name: &str) -> &'a MirBody {
    mir.bodies()
        .iter()
        .map(|id| mir.body(*id))
        .find(|body| body.name == name)
        .unwrap_or_else(|| panic!("expected MIR body named `{name}`"))
}

#[test]
fn lowers_linear_bindings_and_return() {
    let rendered = render(
        r#"
fn main() -> Int {
    let value = 1
    return value
}
"#,
    );

    assert!(rendered.contains("body 0 main"));
    assert!(rendered.contains("bind_pattern value <- 1"));
    assert!(rendered.contains("assign l0($return) = l"));
    assert!(rendered.contains("return"));
}

#[test]
fn lowers_defer_cleanup_in_lifo_order() {
    let rendered = render(
        r#"
fn main() -> Int {
    defer first()
    {
        defer second()
    }
    return 0
}
"#,
    );

    let inner = rendered
        .find("run_cleanup c1")
        .expect("inner cleanup should be rendered");
    let outer = rendered
        .find("run_cleanup c0")
        .expect("outer cleanup should be rendered");

    assert!(rendered.contains("register_cleanup c0"));
    assert!(rendered.contains("register_cleanup c1"));
    assert!(inner < outer, "inner defer should run before outer defer");
}

#[test]
fn lowers_loop_control_flow_edges() {
    let rendered = render(
        r#"
fn main() -> Int {
    var total = 0
    while total < 3 {
        total = total + 1
        if total == 2 {
            continue
        }
        break
    }
    return total
}
"#,
    );

    assert!(rendered.contains("branch"));
    assert!(rendered.contains("goto bb"));
    assert!(rendered.contains("storage_live"));
    assert!(rendered.contains("storage_dead"));
}

#[test]
fn keeps_match_and_for_as_structural_mir_terminators() {
    let rendered = render(
        r#"
fn main(stream: Stream, command: Command) -> Int {
    for await event in stream {
        match command {
            Command.Quit => 0,
            _ => 1,
        }
    }
    return 1
}
"#,
    );

    assert!(rendered.contains("for await"));
    assert!(rendered.contains("match "));
    assert!(rendered.contains("bind_pattern event <-"));
}

#[test]
fn keeps_await_and_spawn_as_explicit_unary_mir_rvalues() {
    let rendered = render(
        r#"
async fn worker() -> Int {
    return 1
}

async fn main() -> Int {
    spawn worker()
    return await worker()
}
"#,
    );

    assert!(rendered.contains("assign l"));
    assert!(rendered.contains("= worker()"));
    assert!(rendered.contains("= spawn l"));
    assert!(rendered.contains("= await l"));
}

#[test]
fn lowers_import_aliased_async_calls_with_import_callees() {
    let mir = lower(
        r#"
use worker as run

async fn worker() -> Int {
    return 1
}

async fn main() -> Int {
    return await run()
}
"#,
    );

    let body = body_named(&mir, "main");
    let mut saw_import_callee = false;
    let mut saw_await_of_call_result = false;

    let mut call_result_locals = std::collections::HashSet::new();
    for block in body.blocks() {
        for statement_id in &block.statements {
            let statement = body.statement(*statement_id);
            match &statement.kind {
                StatementKind::Assign { place, value } if place.projections.is_empty() => {
                    match value {
                        Rvalue::Call {
                            callee: Operand::Constant(Constant::Import(path)),
                            ..
                        } => {
                            assert_eq!(path.segments, vec!["worker".to_string()]);
                            call_result_locals.insert(place.base);
                            saw_import_callee = true;
                        }
                        Rvalue::Unary {
                            op: ql_ast::UnaryOp::Await,
                            operand: Operand::Place(place),
                        } if place.projections.is_empty() => {
                            saw_await_of_call_result = call_result_locals.contains(&place.base);
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }

    assert!(
        saw_import_callee,
        "expected import-aliased async call in MIR"
    );
    assert!(
        saw_await_of_call_result,
        "expected `await` to consume the import-call result local"
    );
}

#[test]
fn materializes_explicit_closure_capture_facts() {
    let rendered = render(
        r#"
fn main() -> Int {
    let value = 1
    let make = move (extra) => value + extra
    return 0
}
"#,
    );

    assert!(rendered.contains("[captures: value@"));
    assert!(!rendered.contains("[captures: extra@"));
}

#[test]
fn assigns_stable_closure_ids_in_mir_output() {
    let rendered = render(
        r#"
fn main() -> Int {
    let base = 1
    let add = move (x) => x + base
    return add(2)
}
"#,
    );

    assert!(rendered.contains("closures:"));
    assert!(rendered.contains("cl0 move [captures: base@"));
    assert!(rendered.contains("assign l"));
    assert!(rendered.contains("= closure cl0 move [captures: base@"));
}
#[test]
fn lowers_pointer_write_through_into_a_deref_projection() {
    let rendered = render(
        r#"
fn main() -> Int {
    var value = 1
    let pointer: *mut Int = unsafe { &value }
    unsafe {
        *pointer = 2
    }
    return value
}
"#,
    );

    assert!(
        rendered.contains(".*"),
        "expected a deref projection in the write-through place: {rendered}"
    );
}

#[test]
fn traps_instead_of_falling_through_a_nonexhaustive_match() {
    let rendered = render(
        r#"
fn choose(value: Int) -> Int {
    return match value {
        1 => 10,
        2 => 20,
    }
}
"#,
    );

    let dispatch = rendered
        .lines()
        .find(|line| line.trim_start().starts_with("match "))
        .expect("expected a match terminator");
    let else_block = dispatch
        .split("else bb")
        .nth(1)
        .expect("expected an else target")
        .trim()
        .to_owned();
    assert!(
        rendered.contains(&format!("bb{else_block}:\n      terminate")),
        "expected the match fallthrough to trap, got:\n{rendered}"
    );
}

#[test]
fn keeps_falling_through_an_exhaustive_match() {
    let rendered = render(
        r#"
fn choose(value: Int) -> Int {
    return match value {
        1 => 10,
        _ => 20,
    }
}
"#,
    );

    assert!(
        !rendered.contains("terminate"),
        "an exhaustive match should not trap, got:\n{rendered}"
    );
}
