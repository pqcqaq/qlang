use ql_hir::lower_module as lower_hir;
use ql_mir::{lower_module as lower_mir, render_module};
use ql_parser::parse_source;
use ql_resolve::resolve_module;

fn render(source: &str) -> String {
    let ast = parse_source(source).expect("source should parse");
    let hir = lower_hir(&ast);
    let resolution = resolve_module(&hir);
    let mir = lower_mir(&hir, &resolution);
    render_module(&mir, &hir)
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

/// M4.1：`String + String` 必须在 MIR 里是一个显式的 `Rvalue::StringConcat`
/// （渲染成 `a ++ b`），不能继续借数值 `Binary` 表达 —— 后端要靠这个区分
/// 「算术加法」和「分配 + 两段拷贝 + 消耗两个操作数」。
#[test]
fn lowers_string_concatenation_as_explicit_rvalue() {
    let rendered = render(
        r#"
fn join(left: String, right: String) -> String {
    return left + right
}

fn main() -> Int {
    let a = "a"
    let b = "b"
    let ab = a + b
    let chained = a + b + "c"
    return 0
}
"#,
    );

    assert!(
        rendered.contains("++"),
        "`String + String` should lower to an explicit StringConcat rvalue, got:\n{rendered}"
    );
}

/// 反例守卫：数值 `+` 仍是普通 `Binary`，不会被误降成拼接。
#[test]
fn lowers_integer_addition_as_ordinary_binary() {
    let rendered = render(
        r#"
fn main() -> Int {
    let total = 1 + 2
    return total
}
"#,
    );

    assert!(
        !rendered.contains("++"),
        "integer addition must not become a StringConcat rvalue, got:\n{rendered}"
    );
}
