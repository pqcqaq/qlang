//! M6b1：被丢弃的临时值在被丢弃的位置析构。
//!
//! 表达式语句（`make();`）、`let _ = value;`、以及语句位置的 `if` / `match` /
//! 块表达式都不创建绑定，作用域退出时也没有 cleanup 认识它们的值；降级必须
//! 当场发射一次 `DropPlace`，否则每次丢弃都泄漏一个所有者。这些测试同时钉住
//! 安全闸：只有能证明「值由本处求值新建」的形状才插析构。方法调用还要再看方法
//! 体的返回形状（本处构造才放行）；`&self` / `&mut self` 接收者、`extern "c"`
//! 声明与 bridge 复制出来的泛型特化一律不插——它们的返回值可能是调用方仍持有
//! 值的按位复制，插了就是双析构。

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

/// `&self` 接收者是借用闸：方法可以把调用方仍持有的值按位复制出来交回
/// （`std.array.Vec.at` 就是这种形状）。这样的返回值不能插析构，否则同一个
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

/// 方法体返回裸解引用（`unsafe { *self.raw }`）是按位复制、不是本处新建：
/// `self` / `var self` / `move self` 三种接收者都不插析构。`&self` 更在前面
/// 就被借用闸挡下（`Vec.at` 的形状）。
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

/// 方法体自己构造返回值（`produce` 返回 `make(self.handle)` 新建的 `File`）：
/// 接收者 `self` 按值进入，返回值由方法体本处新建，丢弃点析构它唯一一次销毁。
#[test]
fn a_method_constructed_result_is_destroyed_once() {
    let source = r#"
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

struct Bag {
    handle: Int,
}

impl Bag {
    fn produce(self) -> File {
        return make(self.handle)
    }
}

fn main() -> Int {
    let bag: Bag = Bag { handle: 7 }
    bag.produce();
    return 0
}
"#;
    let main = main_mir(source);

    assert_eq!(
        drop_place_count(&main),
        1,
        "a method that constructs its result should be destroyed exactly once:\n{main}"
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

/// `Vec.pop()` 的等价形状：`var self` 方法在方法体里构造枚举变体交回 payload，
/// 丢弃整个 `Option` 值时由这一次析构销毁 payload。
#[test]
fn a_discarded_option_payload_is_destroyed_once() {
    let source = r#"
struct File {
    handle: Int,
}

impl Drop for File {
    fn drop(move self) -> Void {
        return
    }
}

enum Maybe {
    Empty,
    Full(File),
}

struct Store {
    raw: *mut File,
    filled: Bool,
}

impl Store {
    fn pop(var self) -> Maybe {
        if !self.filled {
            return Maybe.Empty
        }
        self.filled = false
        return Maybe.Full(unsafe { *self.raw })
    }
}

fn main() -> Int {
    var store: Store = Store { raw: none, filled: false }
    store.pop();
    return 0
}
"#;
    let main = main_mir(source);

    assert_eq!(
        drop_place_count(&main),
        1,
        "the payload of a discarded `Option` should be destroyed exactly once:\n{main}"
    );
}

/// 枚举元组变体构造是一次新建：`Maybe.Full(make(1));` 丢弃时析构 payload 一次。
#[test]
fn a_discarded_enum_variant_construction_is_destroyed_once() {
    let source = format!(
        "{FILE}enum Maybe {{\n    Empty,\n    Full(File),\n}}\n\nfn main() -> Int {{\n    Maybe.Full(make(1));\n    return 0\n}}\n"
    );
    let main = main_mir(&source);

    assert_eq!(
        drop_place_count(&main),
        1,
        "an enum tuple-variant construction should be destroyed exactly once:\n{main}"
    );
}

/// 语句位置的 `match`：被丢弃的值来自各分支尾表达式，两支都是本处新建的
/// `make(...)` 调用，应该在合并点析构一次。
#[test]
fn a_discarded_match_result_is_destroyed_once() {
    let source = format!(
        "{FILE}enum Flag {{\n    Off,\n    On,\n}}\n\nfn main() -> Int {{\n    let flag: Flag = Flag.Off\n    match flag {{\n        Flag.Off => make(1),\n        Flag.On => make(2),\n    }};\n    return 0\n}}\n"
    );
    let main = main_mir(&source);

    assert_eq!(
        drop_place_count(&main),
        1,
        "the value produced by the discarded `match` should be destroyed once:\n{main}"
    );
}

/// 跨包桥接的接收者类型：bridge 把依赖接口里的公开类型声明复制进消费者模块
/// 并写成 `extern struct`。它的方法体是依赖源码的复制文本，形状分析不可靠；
/// 但 `var self`（就地借用）把值交出去，`pop` 这类方法返回的是从接收者存储里
/// 取出的那一份，丢弃点必须析构它一次。
#[test]
fn a_bridge_extern_receiver_result_is_destroyed_once() {
    let source = r#"
struct File {
    handle: Int,
}

impl Drop for File {
    fn drop(move self) -> Void {
        return
    }
}

extern struct ForeignSlot {
    pub raw: *mut File
}

impl ForeignSlot {
    fn take(var self) -> File {
        return unsafe { *self.raw }
    }
}

fn main() -> Int {
    var slot: ForeignSlot = ForeignSlot { raw: none }
    slot.take();
    return 0
}
"#;
    let main = main_mir(source);

    assert_eq!(
        drop_place_count(&main),
        1,
        "a bridge receiver's own value should be destroyed exactly once:\n{main}"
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

/// 同一个 `extern` 接收者上的 `&self` 方法仍被借用闸挡下：共享借用可能只把
/// 字段按位复制出来，丢弃点不能析构，否则与接收者里的那份一起是双析构。
#[test]
fn a_bridge_extern_shared_receiver_result_is_not_dropped() {
    let source = r#"
struct File {
    handle: Int,
}

impl Drop for File {
    fn drop(move self) -> Void {
        return
    }
}

extern struct ForeignSlot {
    pub raw: *mut File
}

impl ForeignSlot {
    fn peek(&self) -> File {
        return unsafe { *self.raw }
    }
}

fn main() -> Int {
    let slot: ForeignSlot = ForeignSlot { raw: none }
    slot.peek();
    return 0
}
"#;
    let main = main_mir(source);

    assert!(
        !main.contains("drop_place") && !main.contains("run_cleanup"),
        "a shared-receiver bridge result must not be destroyed at the discard point:\n{main}"
    );
}

/// 语句位置 `if` 的两支尾值类型不一致（`Bool` / `Int`）时没有公共类型可以给
/// 共享目标临时值。降级必须按语句处理：两支各自执行自己的赋值尾表达式，不能
/// 写进同一个槽——否则槽按先到的一支定成 `i1`，另一支按 `i64` 写入，后端得到
/// `alloca i1` 收 `store i64` 的坏 IR（B14c 探针的误编译）。
#[test]
fn a_statement_if_with_mismatched_branch_values_needs_no_shared_temp() {
    let source = "\
fn main() -> Int {
    var finished: Bool = false;
    var token_index: Int = 0
    if finished {
        finished = true
    } else {
        token_index = 1
    }
    return token_index
}
";
    let main = main_mir(source);

    assert!(
        !main.contains("_t"),
        "a statement `if` with mismatched branch values must not allocate a shared temporary:\n{main}"
    );
    assert!(
        main.contains("= true") && main.contains("= 1"),
        "both branch tails still run their assignments:\n{main}"
    );
    assert_eq!(
        drop_place_count(&main),
        0,
        "`Bool` / `Int` tails are discarded without destructors:\n{main}"
    );
}

/// 类型对不上的一支有所有者、另一支没有时，仍要在**各自分支内**析构：没有共享
/// 槽可以让它在 join 之后统一析构。
#[test]
fn a_statement_if_with_mismatched_branch_values_drops_the_owner_in_its_branch() {
    let source = with_main(
        "    if 0 == 0 {\n        make(1)\n    } else {\n        0\n    };\n    return 0",
    );
    let main = main_mir(&source);

    assert_eq!(
        drop_place_count(&main),
        1,
        "only the `File` branch owns a value to destroy:\n{main}"
    );
}

/// `else if` 链上的内层 `if` 同样是语句位置：内层两支类型不一致时递归走同一
/// 条结构化路径，整条链都不需要共享槽。
#[test]
fn a_statement_if_else_chain_with_mismatched_values_needs_no_shared_temp() {
    let source = "\
fn main() -> Int {
    var flag: Bool = false;
    var other: Bool = false;
    var count: Int = 0
    if flag {
        flag = true
    } else if other {
        count = 1
    } else {
        other = false
    }
    return count
}
";
    let main = main_mir(source);

    assert!(
        !main.contains("_t"),
        "an `else if` chain with mismatched branch values must not allocate a shared temporary:\n{main}"
    );
}
