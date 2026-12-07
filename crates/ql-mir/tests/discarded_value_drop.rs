//! M6b1：被丢弃的临时值在被丢弃的位置析构。
//!
//! 表达式语句（`make();`）、`let _ = value;`、以及语句位置的 `if` / 块表达式
//! 都不创建绑定，作用域退出时也没有 cleanup 认识它们的值；降级必须当场发射
//! 一次 `DropPlace`，否则每次丢弃都泄漏一个所有者。这些测试同时钉住安全闸：
//! 只有能证明「值由本处求值新建」的形状才插析构，`&self` / `self` 接收者、
//! `extern "c"` 声明与 bridge 复制出来的泛型特化一律不插（它们的返回值可能
//! 是调用方仍持有值的按位复制，插了就是双析构）。

use ql_hir::lower_module as lower_hir;
use ql_mir::{MirModule, lower_module as lower_mir, render_module};
use ql_parser::parse_source;
use ql_resolve::resolve_module;

const FILE: &str = r#"
struct File {
    handle: Int,
}

extern "c" {
    fn release(handle: Int) -> Int
}

impl Drop for File {
    fn drop(move self) -> Void {
        let _ = release(self.handle)
        return
    }
}

fn make(handle: Int) -> File {
    return File { handle: handle }
}
"#;

fn mir(source: &str) -> (MirModule, String) {
    let ast = parse_source(source).expect("source should parse");
    let hir = lower_hir(&ast);
    let resolution = resolve_module(&hir);
    let mir = lower_mir(&hir, &resolution);
    let rendered = render_module(&mir, &hir);
    (mir, rendered)
}

/// `main` 这一个函数体的文本渲染。整份渲染里 `main` 只出现一次，切到下一个
/// `body` 头为止，其余函数（`drop` 自己就带 `release` 调用）不会混进断言。
fn main_mir(source: &str) -> String {
    let (mir, rendered) = mir(source);
    let index = mir
        .bodies()
        .iter()
        .position(|id| mir.body(*id).name == "main")
        .expect("the program should lower a `main` body");
    let header = format!("body {index} main (");
    let start = rendered
        .find(&header)
        .unwrap_or_else(|| panic!("expected the rendered `main` body:\n{rendered}"));
    let rest = &rendered[start..];
    let end = rest[header.len()..]
        .find("\nbody ")
        .map(|offset| header.len() + offset)
        .unwrap_or(rest.len());
    rest[..end].to_owned()
}

fn with_main(body: &str) -> String {
    format!("{FILE}fn main() -> Int {{\n{body}\n}}\n")
}

fn drop_place_count(main: &str) -> usize {
    main.matches("drop_place").count()
}

#[test]
fn a_discarded_call_result_is_destroyed_at_the_statement() {
    let source = with_main("    make(1);\n    return 0");
    let main = main_mir(&source);

    assert_eq!(
        drop_place_count(&main),
        1,
        "the discarded return value should get exactly one inline destructor:\n{main}"
    );
    assert!(
        main.contains("run_cleanup c"),
        "the destructor should run at the discard point:\n{main}"
    );
    assert!(
        main.contains("drops=[]"),
        "the temporary must not also be registered on the scope (that would double drop):\n{main}"
    );
}

#[test]
fn let_underscore_moves_the_binding_and_drops_it_once() {
    let source = with_main("    let file: File = make(1)\n    let _ = file\n    return 0");
    let main = main_mir(&source);

    assert_eq!(
        drop_place_count(&main),
        1,
        "`let _ = file` should destroy the moved binding exactly once:\n{main}"
    );
    assert!(
        main.contains("$drop_flag(file)) = false"),
        "the move into `_` must clear the source binding's drop flag:\n{main}"
    );
    assert!(
        main.contains("drops=[c"),
        "the scope keeps a guarded destructor for the paths that skip the move:\n{main}"
    );
}

#[test]
fn a_non_droppable_discard_emits_no_cleanup() {
    let source = "fn main() -> Int {\n    1 + 2;\n    return 0\n}\n";
    let main = main_mir(source);

    assert!(
        !main.contains("drop_place") && !main.contains("run_cleanup"),
        "a discarded `Int` must not run any destructor:\n{main}"
    );
}

#[test]
fn a_discarded_if_result_is_destroyed_after_the_branches_join() {
    let source = with_main(
        "    if 0 == 0 {\n        make(1)\n    } else {\n        make(2)\n    };\n    return 0",
    );
    let main = main_mir(&source);

    assert_eq!(
        drop_place_count(&main),
        1,
        "the value produced by the discarded `if` should be destroyed once:\n{main}"
    );
}

#[test]
fn a_discarded_block_result_is_destroyed() {
    let source = with_main("    {\n        make(1)\n    };\n    return 0");
    let main = main_mir(&source);

    assert_eq!(
        drop_place_count(&main),
        1,
        "the value produced by the discarded block should be destroyed once:\n{main}"
    );
}

#[test]
fn a_discarded_binding_read_is_left_to_the_scope_destructor() {
    let source = with_main("    let file: File = make(1)\n    file;\n    return 0");
    let main = main_mir(&source);

    assert_eq!(
        drop_place_count(&main),
        0,
        "a bare binding statement is a place read, not a value this statement owns, so the discard path must not add a destructor here (the binding keeps its own guarded cleanup):\n{main}"
    );
    assert!(
        main.contains("drops=[c"),
        "the binding's destructor stays registered on the scope:\n{main}"
    );
}

/// `&self` / `self` 接收者只拿到借用，方法可以把调用方仍持有的值按位复制出来
/// 交回（`std.array.Vec.at` 就是这种形状）。这样的返回值不能插析构，否则同一个
/// 所有者会被原持有者和丢弃点各析构一次。
#[test]
fn a_read_only_receiver_result_is_not_dropped() {
    let source = r#"
struct File {
    handle: Int,
}

impl Drop for File {
    fn drop(move self) -> Void {
        return
    }
}

struct Slot {
    raw: *mut File,
}

impl Slot {
    fn peek(&self) -> File {
        return unsafe { *self.raw }
    }
}

fn main() -> Int {
    let slot: Slot = Slot { raw: none }
    slot.peek();
    return 0
}
"#;
    let main = main_mir(source);

    assert!(
        !main.contains("drop_place") && !main.contains("run_cleanup"),
        "a `&self` method result may be a bit copy and must not be destroyed:\n{main}"
    );
}

/// 方法调用一律不插析构：接收者怎么传只决定借用形状，不说明返回什么。
/// `&self` 可以返回字段的按位复制（`Vec.at`），`var self` / `move self` 也可能
/// 经裸指针交回仍被别处持有的值（`Vec.pop` 只是其中「容器已不再拥有」的特例）。
#[test]
fn a_method_receiver_result_is_not_dropped() {
    let source = r#"
struct File {
    handle: Int,
}

impl Drop for File {
    fn drop(move self) -> Void {
        return
    }
}

struct Slot {
    raw: *mut File,
}

impl Slot {
    fn peek(&self) -> File {
        return unsafe { *self.raw }
    }

    fn take(var self) -> File {
        return unsafe { *self.raw }
    }

    fn consume(move self) -> File {
        return unsafe { *self.raw }
    }
}

fn main() -> Int {
    let slot: Slot = Slot { raw: none }
    slot.peek();
    var moving: Slot = Slot { raw: none }
    moving.take();
    moving.consume();
    return 0
}
"#;
    let main = main_mir(source);

    assert!(
        !main.contains("drop_place") && !main.contains("run_cleanup"),
        "no method result may be destroyed at the discard point:\n{main}"
    );
}

/// `extern "c"` 声明没有函数体：返回值是调用方给的还是被调方新建的，本模块
/// 看不见，一律不插析构。
#[test]
fn an_extern_declaration_result_is_not_dropped() {
    let source = r#"
struct File {
    handle: Int,
}

impl Drop for File {
    fn drop(move self) -> Void {
        return
    }
}

extern "c" {
    fn obtain() -> File
}

fn main() -> Int {
    obtain();
    return 0
}
"#;
    let main = main_mir(source);

    assert!(
        !main.contains("drop_place"),
        "an `extern` declaration result must not be destroyed:\n{main}"
    );
}

/// bridge 把依赖包源码复制进消费者包做泛型特化，复制出来的函数与本地函数
/// 除了名字以外看不出区别；跨包那一侧可能是按位复制的返回值，所以统一排除。
#[test]
fn a_bridge_specialization_result_is_not_dropped() {
    let source = r#"
struct File {
    handle: Int,
}

impl Drop for File {
    fn drop(move self) -> Void {
        return
    }
}

fn __ql_bridge_local_probe_generic_Int() -> File {
    return File { handle: 1 }
}

fn main() -> Int {
    __ql_bridge_local_probe_generic_Int();
    return 0
}
"#;
    let main = main_mir(source);

    assert!(
        !main.contains("drop_place") && !main.contains("run_cleanup"),
        "a bridge specialization result must not be destroyed:\n{main}"
    );
}
