use ql_hir::lower_module as lower_hir;
use ql_mir::{
    Constant, LocalKind, MirBody, MirModule, Operand, Rvalue, StatementKind,
    lower_module as lower_mir, render_module,
};
use ql_parser::parse_source;
use ql_resolve::resolve_module;

fn mir(source: &str) -> (MirModule, String) {
    let ast = parse_source(source).expect("source should parse");
    let hir = lower_hir(&ast);
    let resolution = resolve_module(&hir);
    let mir = lower_mir(&hir, &resolution);
    let rendered = render_module(&mir, &hir);
    (mir, rendered)
}

fn body_named<'a>(mir: &'a MirModule, name: &str) -> &'a MirBody {
    mir.bodies()
        .iter()
        .map(|id| mir.body(*id))
        .find(|body| body.name == name)
        .unwrap_or_else(|| panic!("expected a MIR body named `{name}`"))
}

/// 取 body 里第一条 `go` 语句（语句式或句柄式）的 callee。
fn spawn_callee(body: &MirBody) -> Operand {
    for block in body.blocks() {
        for &statement in &block.statements {
            match &body.statement(statement).kind {
                StatementKind::TaskSpawnScope { callee, .. } => return callee.clone(),
                StatementKind::Assign {
                    value: Rvalue::TaskSpawn { callee, .. },
                    ..
                }
                | StatementKind::Eval {
                    value: Rvalue::TaskSpawn { callee, .. },
                } => return callee.clone(),
                _ => {}
            }
        }
    }
    panic!("expected a `go` spawn statement");
}

/// S2：句柄式 `go (move || …)()` 的 callee 是闭包字面量降低出来的 callable
/// 临时量（不是具名函数常量）；临时量没有析构条目，所以调用者不会释放环境，
/// 环境所有权随任务转移。
#[test]
fn go_handle_over_closure_literal_lowers_callee_as_a_callable_temp() {
    let (mir, _) = mir(r#"
fn main() -> Int {
    let handle = go (move () => 42)()
    return handle.join()
}
"#);
    let main = body_named(&mir, "main");

    let Operand::Place(place) = spawn_callee(main) else {
        panic!("a closure callee should lower to a place operand");
    };
    assert_eq!(main.local(place.base).kind, LocalKind::Temp);
    assert!(
        main.drop_flag(place.base).is_none(),
        "a closure literal temp must not get a destructor cleanup (the task owns the env)"
    );
}

/// S2：语句式 `go` 同样接受 callable 值。
#[test]
fn go_statement_over_closure_literal_lowers_callee_as_a_callable_temp() {
    let (mir, rendered) = mir(r#"
fn main() -> Int {
    go (move () => 42)();
    return 42
}
"#);
    let main = body_named(&mir, "main");

    let Operand::Place(place) = spawn_callee(main) else {
        panic!("a closure callee should lower to a place operand");
    };
    assert_eq!(main.local(place.base).kind, LocalKind::Temp);
    assert!(rendered.contains("task_spawn_scope l"));
}

/// S2：`let f = move || …; go f()` 在 spawn 点把 callable 绑定整体移入任务，
/// 因此必须先清掉 `f` 的 drop flag，避免调用者与任务双释放。
#[test]
fn go_over_callable_binding_clears_its_drop_flag_before_spawning() {
    let (mir, rendered) = mir(r#"
fn main() -> Int {
    let f = move () => 40
    go f();
    return 42
}
"#);
    let main = body_named(&mir, "main");

    let Operand::Place(place) = spawn_callee(main) else {
        panic!("a callable binding callee should lower to a place operand");
    };
    assert_eq!(main.local(place.base).name, "f");
    let flag = main
        .drop_flag(place.base)
        .expect("a callable binding is droppable and carries a drop flag");
    let clear = format!("assign l{}($drop_flag(f)) = false", flag.index());
    let clear_offset = rendered
        .find(&clear)
        .unwrap_or_else(|| panic!("expected the spawn point to clear the drop flag:\n{rendered}"));
    let spawn_offset = rendered
        .find("task_spawn_scope")
        .expect("expected a spawn statement");
    assert!(
        clear_offset < spawn_offset,
        "the flag must be cleared before the task is spawned:\n{rendered}"
    );
}

/// S2 回归：具名函数直调的 `go` 仍然用函数常量，不经过 callable 路径。
#[test]
fn go_over_named_function_keeps_a_function_constant_callee() {
    let (mir, _) = mir(r#"
fn work() -> Int {
    return 42
}

fn main() -> Int {
    let handle = go work()
    return handle.join()
}
"#);
    let main = body_named(&mir, "main");

    assert!(
        matches!(
            spawn_callee(main),
            Operand::Constant(Constant::Function { .. })
        ),
        "a named function callee should stay a function constant"
    );
}
