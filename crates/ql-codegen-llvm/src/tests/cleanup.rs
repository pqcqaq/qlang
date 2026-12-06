use super::*;

#[test]
fn emits_simple_defer_call_cleanup_lowering() {
    let rendered = emit(
        r#"
extern "c" fn first()

fn main() -> Int {
defer first()
return 0
}
"#,
    );

    assert!(rendered.contains("define i64 @ql_test_module_1_main()"));
    assert!(rendered.contains("define i32 @main()"));
    assert!(rendered.contains("call void @first()"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
}

#[test]
fn dedupes_cleanup_and_for_lowering_diagnostics() {
    let messages = emit_error(
        r#"
extern "c" fn first()

fn main() -> Int {
defer first()
for value in [] {
    break
}
return 0
}
"#,
    );

    assert_eq!(
        messages
            .iter()
            .filter(|message| {
                message.as_str()
                    == "LLVM IR backend foundation does not support cleanup lowering yet"
            })
            .count(),
        0
    );
    assert_eq!(
        messages
            .iter()
            .filter(|message| {
                message.as_str() == "LLVM IR backend foundation does not support `for` lowering yet"
            })
            .count(),
        1
    );
    assert!(messages.iter().all(|message| {
        !message.contains("could not resolve LLVM type for local")
            && !message.contains("could not infer LLVM type for MIR local")
    }));
}

#[test]
fn emits_cleanup_match_lowering() {
    let rendered = emit(
        r#"
extern "c" fn first()
extern "c" fn second()

fn enabled() -> Bool {
return true
}

fn main() -> Int {
let flag = true
defer match flag {
    true if enabled() => first(),
    _ => second(),
}
return 0
}
"#,
    );

    assert!(rendered.contains("call void @first()"));
    assert!(rendered.contains("call void @second()"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn emits_cleanup_match_callable_guard_alias_lowering() {
    let rendered = emit(
        r#"
use READY as ready
use AMOUNT as amount

extern "c" fn sink(value: Int)
extern "c" fn second()

fn enabled() -> Bool {
return true
}

fn measure() -> Int {
return 7
}

const READY: () -> Bool = enabled
const AMOUNT: () -> Int = measure

fn main() -> Int {
let flag = true
defer match flag {
    true if ready() => sink(amount()),
    _ => second(),
}
return 0
}
"#,
    );

    assert!(rendered.contains("call i1 %t"));
    assert!(rendered.contains("call i64 %t"));
    assert!(rendered.contains("call void @sink(i64"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
}

#[test]
fn emits_cleanup_match_binding_arm_lowering() {
    let rendered = emit(
        r#"
extern "c" fn sink(value: Int)
extern "c" fn fallback()

fn main() -> Int {
let value = 42
defer match value {
    current if current == 42 => sink(current),
    _ => fallback(),
}
return 0
}
"#,
    );

    assert!(rendered.contains("icmp eq i64"));
    assert!(rendered.contains("call void @sink(i64"));
    assert!(rendered.contains("call void @fallback()"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn emits_cleanup_block_sequence_lowering() {
    let rendered = emit(
        r#"
extern "c" fn first()
extern "c" fn second()

fn main() -> Int {
defer {
    first();
    second()
}
return 0
}
"#,
    );

    assert!(rendered.contains("call void @first()"));
    assert!(rendered.contains("call void @second()"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
}

#[test]
fn emits_cleanup_block_let_bindings() {
    let rendered = emit(
        r#"
extern "c" fn sink(value: Int)

fn amount() -> Int {
return 41
}

fn main() -> Int {
defer {
    let value = amount()
    sink(value)
}
return 0
}
"#,
    );

    assert!(rendered.contains("_amount()"));
    assert!(rendered.contains("call i64 @ql_"));
    assert!(rendered.contains("call void @sink(i64"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
}

#[test]
fn emits_cleanup_block_let_destructuring() {
    let rendered = emit(
        r#"
struct Pair {
left: Int,
right: Int,
}

extern "c" fn sink(value: Int)

fn values() -> (Int, Int) {
return (4, 6)
}

fn pair_value() -> Pair {
return Pair { left: 20, right: 22 }
}

fn main() -> Int {
defer {
    let (first, _) = values();
    let Pair { left, right: current } = pair_value();
    sink(first);
    sink(left);
    sink(current)
}
return 0
}
"#,
    );

    assert!(rendered.matches("extractvalue { i64, i64 }").count() >= 2);
    assert_eq!(rendered.matches("call void @sink(i64").count(), 3);
    assert!(!rendered.contains("does not support cleanup lowering yet"));
}

#[test]
fn emits_cleanup_block_assignment_expr_lowering() {
    let rendered = emit(
        r#"
struct State {
current: Int,
pair: (Int, Int),
values: [Int; 3],
}

fn main() -> Int {
var total = 1
var index = 1
var state = State {
    current: 2,
    pair: (3, 4),
    values: [5, 6, 7],
}
defer {
    total = 8;
    state.current = total + 1;
    state.pair[0] = state.current + 1;
    state.values[index] = state.pair[0] + 1;
}
return total + state.current + state.pair[0] + state.values[1]
}
"#,
    );

    assert!(rendered.matches("store i64").count() >= 4);
    assert!(rendered.contains("getelementptr inbounds [3 x i64]"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(!rendered.contains("does not support assignment expressions yet"));
}

#[test]
fn emits_cleanup_value_assignment_expr_lowering() {
    let rendered = emit(
        r#"
struct State {
current: Int,
values: [Int; 3],
}

fn forward(value: Int) -> Int {
return value
}

fn main() -> Int {
var index = 1
var state = State {
    current: 2,
    values: [3, 4, 5],
}
defer {
    forward(state.current = 6);
    forward({
        state.values[index] = state.current + 1
    });
}
return state.current + state.values[1]
}
"#,
    );

    assert!(rendered.matches("store i64").count() >= 2);
    assert!(rendered.matches("call i64 @ql_").count() >= 2);
    assert!(rendered.contains("getelementptr inbounds [3 x i64]"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(!rendered.contains("does not support assignment expressions yet"));
}

#[test]
fn emits_cleanup_if_value_lowering() {
    let rendered = emit(
        r#"
fn forward(value: Int) -> Int {
return value
}

fn main() -> Int {
var value = 0
defer {
    forward(if value == 0 { 1 } else { 2 });
}
return 0
}
"#,
    );

    assert!(rendered.contains("cleanup_then"));
    assert!(rendered.contains("cleanup_else"));
    assert!(rendered.contains("alloca i64"));
    assert!(rendered.contains("call i64 @ql_"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
}

#[test]
fn emits_cleanup_match_value_lowering() {
    let rendered = emit(
        r#"
fn forward(value: Int) -> Int {
return value
}

fn main() -> Int {
var value = 0
defer {
    forward(match value {
        0 => 1,
        _ => 2,
    });
}
return 0
}
"#,
    );

    assert!(rendered.contains("cleanup_match_arm"));
    assert!(rendered.contains("cleanup_match_end"));
    assert!(rendered.contains("alloca i64"));
    assert!(rendered.contains("call i64 @ql_"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
}

#[test]
fn emits_assignment_expr_value_lowering() {
    let rendered = emit(
        r#"
struct State {
current: Int,
values: [Int; 3],
}

fn forward(value: Int) -> Int {
return value
}

fn main() -> Int {
var index = 1
var state = State {
    current: 2,
    values: [3, 4, 5],
}
let first = forward(state.current = 6)
let second = {
    state.values[index] = state.current + 1
}
return first + second + state.values[1]
}
"#,
    );

    assert!(rendered.matches("store i64").count() >= 2);
    assert!(rendered.matches("call i64 @ql_").count() >= 1);
    assert!(rendered.contains("getelementptr inbounds [3 x i64]"));
    assert!(!rendered.contains("does not support assignment expressions yet"));
}

#[test]
fn emits_guard_assignment_expr_lowering() {
    let rendered = emit(
        r#"
fn forward(value: Int) -> Int {
return value
}

fn main() -> Int {
var cleanup_enabled = false
defer if cleanup_enabled = true { forward(1) } else { forward(0) }
return 0
}
"#,
    );

    assert!(rendered.matches("store i1").count() >= 1);
    assert!(rendered.contains("cleanup_then"));
    assert!(rendered.contains("cleanup_else"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(!rendered.contains("does not support assignment expressions yet"));
}

#[test]
fn emits_guard_assignment_call_arg_lowering() {
    let rendered = emit(
        r#"
struct State {
value: Int,
}

fn allow(state: State) -> Bool {
return state.value == 1
}

fn main() -> Int {
var state = State { value: 0 }
return match 1 {
    1 if allow(state = State { value: 1 }) => state.value,
    _ => 0,
}
}
"#,
    );

    assert!(rendered.contains("bb0_match_guard0:"));
    assert!(rendered.contains("call i1 @ql_"));
    assert!(rendered.matches("insertvalue { i64 }").count() >= 1);
    assert!(rendered.matches("store { i64 }").count() >= 1);
    assert!(!rendered.contains("does not support `match` lowering yet"));
    assert!(!rendered.contains("does not support assignment expressions yet"));
}

#[test]
fn emits_guard_if_value_call_arg_lowering() {
    let rendered = emit(
        r#"
struct State {
value: Int,
}

fn allow(state: State) -> Bool {
return state.value == 1
}

fn main() -> Int {
let ready = true
return match 1 {
    1 if allow(if ready { State { value: 1 } } else { State { value: 2 } }) => 10,
    _ => 0,
}
}
"#,
    );

    assert!(rendered.contains("bb0_match_guard0:"));
    assert!(rendered.contains("guard_if_then"));
    assert!(rendered.contains("guard_if_else"));
    assert!(rendered.contains("call i1 @ql_"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn emits_guard_match_value_call_arg_lowering() {
    let rendered = emit(
        r#"
struct State {
value: Int,
}

fn allow(state: State) -> Bool {
return state.value == 1
}

fn main() -> Int {
let ready = true
return match 1 {
    1 if allow(match ready { true => State { value: 1 }, false => State { value: 2 } }) => 10,
    _ => 0,
}
}
"#,
    );

    assert!(rendered.contains("bb0_match_guard0:"));
    assert!(rendered.contains("guard_match_arm"));
    assert!(rendered.contains("guard_match_end"));
    assert!(rendered.contains("call i1 @ql_"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn emits_guard_if_callable_callee_lowering() {
    let rendered = emit(
        r#"
struct State {
value: Int,
}

fn allow_one(state: State) -> Bool {
return state.value == 1
}

fn allow_two(state: State) -> Bool {
return state.value == 2
}

fn main() -> Int {
let ready = true
return match 1 {
    1 if (if ready { allow_one } else { allow_two })(State { value: 1 }) => 10,
    _ => 0,
}
}
"#,
    );

    assert!(rendered.contains("bb0_match_guard0:"));
    assert!(rendered.contains("guard_call_if_then"));
    assert!(rendered.contains("guard_call_if_else"));
    assert!(rendered.matches("call i1 @ql_").count() >= 2);
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn emits_callable_control_flow_callee_roots_in_guards_and_cleanup() {
    let rendered = emit(
        r#"
use APPLY as const_alias
use APPLY_CLOSURE_CONST as closure_const
use APPLY_CLOSURE_STATIC as closure_static

fn add_one(value: Int) -> Int {
return value + 1
}

const APPLY: (Int) -> Int = add_one
const APPLY_CLOSURE_CONST: (Int) -> Int = (value: Int) => value + 2
static APPLY_CLOSURE_STATIC: (Int) -> Int = (value: Int) => value + 3

fn main() -> Int {
let branch = true
defer (if branch { const_alias } else { closure_const })(40)
defer (match branch {
    true => closure_static,
    false => const_alias,
})(1)
return match 1 {
    1 if (if branch { closure_const } else { const_alias })(1) == 3 => 10,
    1 if (match branch { true => closure_static, false => const_alias })(2) == 5 => 20,
    _ => 0,
}
}
"#,
    );

    assert!(rendered.contains("guard_call_if_then"));
    assert!(rendered.contains("guard_call_match_arm"));
    assert!(rendered.matches("call i64 %t").count() >= 4);
    assert!(!rendered.contains("does not support imported value lowering yet"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(!rendered.contains("does not support callable const/static values yet"));
}

#[test]
fn emits_cleanup_block_while_lowering() {
    let rendered = emit(
        r#"
fn running() -> Bool {
return false
}

fn step() {
return
}

fn main() -> Int {
defer {
    while running() {
        step()
    }
}
return 0
}
"#,
    );

    assert!(rendered.contains("cleanup_while_cond"));
    assert!(rendered.contains("cleanup_while_body"));
    assert!(rendered.contains("call i1 @ql_test_module_0_running()"));
    assert!(rendered.contains("call void @ql_test_module_1_step()"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
}

#[test]
fn emits_cleanup_block_while_break_continue_lowering() {
    let rendered = emit(
        r#"
extern "c" fn running() -> Bool
extern "c" fn stop() -> Bool
extern "c" fn step()
extern "c" fn after()

fn main() -> Int {
defer {
    while running() {
        if stop() {
            break
        };
        step();
        continue;
        after();
    }
}
return 0
}
"#,
    );

    assert!(rendered.contains("cleanup_while_cond"));
    assert!(rendered.contains("cleanup_while_body"));
    assert!(rendered.contains("call i1 @running()"));
    assert!(rendered.contains("call i1 @stop()"));
    assert!(rendered.contains("call void @step()"));
    assert!(!rendered.contains("call void @after()"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
}

#[test]
fn emits_cleanup_block_loop_break_continue_lowering() {
    let rendered = emit(
        r#"
extern "c" fn stop() -> Bool
extern "c" fn step()
extern "c" fn after()

fn main() -> Int {
defer {
    loop {
        if stop() {
            break
        };
        step();
        continue;
        after();
    }
}
return 0
}
"#,
    );

    assert!(rendered.contains("cleanup_loop_body"));
    assert!(rendered.contains("cleanup_loop_end"));
    assert!(rendered.contains("call i1 @stop()"));
    assert!(rendered.contains("call void @step()"));
    assert!(!rendered.contains("call void @after()"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
}

#[test]
fn emits_cleanup_block_for_lowering_for_fixed_shapes() {
    let rendered = emit(
        r#"
extern "c" fn stop() -> Bool
extern "c" fn step(value: Int)
extern "c" fn finish(value: Int)

fn main() -> Int {
defer {
    for value in [1, 2] {
        if stop() {
            break
        };
        step(value);
        continue;
        finish(value);
    }
    for item in (3, 4) {
        step(item);
        break;
        finish(item);
    }
}
return 0
}
"#,
    );

    assert!(rendered.contains("cleanup_for_cond"));
    assert!(rendered.contains("cleanup_for_tuple_item"));
    assert!(rendered.contains("call i1 @stop()"));
    assert!(rendered.contains("call void @step(i64"));
    assert!(!rendered.contains("call void @finish(i64"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(!rendered.contains("does not support `for` lowering yet"));
}

#[test]
fn emits_cleanup_block_for_lowering_for_projected_question_root() {
    let rendered = emit(
        r#"
enum Outcome[T, E] {
Ok(T),
Err(E),
}

struct Boxed {
values: [Int; 3],
}

extern "c" fn sink(value: Int)

fn helper() -> Outcome[Boxed, Int] {
return Outcome.Ok(Boxed { values: [1, 2, 3] })
}

fn drain() -> Outcome[Int, Int] {
let boxed = helper()?
defer {
    for value in boxed.values {
        sink(value);
    }
}
return Outcome.Ok(0)
}

fn main() -> Int {
return match drain() {
    Outcome.Ok(value) => value,
    Outcome.Err(code) => code,
}
}
"#,
    );

    assert!(rendered.contains("cleanup_for_cond"));
    assert!(rendered.contains("call void @sink(i64"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(!rendered.contains("does not support `for` lowering yet"));
}

#[test]
fn emits_cleanup_block_for_destructuring() {
    let rendered = emit(
        r#"
struct Pair {
left: Int,
right: Int,
}

extern "c" fn sink(value: Int)

fn pair_values() -> [Pair; 2] {
return [Pair { left: 20, right: 22 }, Pair { left: 24, right: 26 }]
}

fn main() -> Int {
defer {
    for (first, _) in ((4, 6), (8, 10)) {
        sink(first);
    }
    for Pair { left, right: current } in pair_values() {
        sink(left);
        sink(current);
    }
}
return 0
}
"#,
    );

    assert!(rendered.contains("cleanup_for_cond"));
    assert!(rendered.contains("cleanup_for_tuple_item"));
    assert!(rendered.matches("extractvalue { i64, i64 }").count() >= 6);
    assert_eq!(rendered.matches("call void @sink(i64").count(), 4);
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(!rendered.contains("does not support `for` lowering yet"));
}

#[test]
fn emits_cleanup_block_for_lowering_for_projected_and_call_roots() {
    let rendered = emit(
        r#"
struct Holder {
values: [Int; 3],
}

extern "c" fn sink(value: Int)

fn items() -> [Int; 3] {
return [4, 5, 6]
}

fn main() -> Int {
let holder = Holder { values: [1, 2, 3] }
defer {
    for value in holder.values {
        sink(value)
    }
    for item in items() {
        sink(item)
    }
}
return 0
}
"#,
    );

    assert!(rendered.contains("cleanup_for_cond"));
    assert!(rendered.contains("call i64 @ql_"));
    assert!(rendered.contains("call void @sink(i64"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(!rendered.contains("does not support `for` lowering yet"));
}

#[test]
fn emits_cleanup_block_for_lowering_for_alias_and_nested_call_roots() {
    let rendered = emit(
        r#"
use items as load_items

struct Holder {
values: [Int; 3],
}

extern "c" fn sink(value: Int)

fn items() -> [Int; 3] {
return [4, 5, 6]
}

fn holder() -> Holder {
return Holder { values: [1, 2, 3] }
}

fn main() -> Int {
defer {
    for value in holder().values {
        sink(value)
    }
    for item in load_items() {
        sink(item)
    }
}
return 0
}
"#,
    );

    assert!(rendered.contains("cleanup_for_cond"));
    assert!(rendered.contains("call i64 @ql_"));
    assert!(rendered.contains("call void @sink(i64"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(!rendered.contains("does not support `for` lowering yet"));
}

#[test]
fn emits_cleanup_block_for_lowering_for_const_and_static_roots() {
    let rendered = emit(
        r#"
use MORE as alias_more
use HOLDER as alias_holder

struct Holder {
values: [Int; 3],
}

extern "c" fn sink(value: Int)

const VALUES: [Int; 3] = [1, 2, 3]
static MORE: [Int; 3] = [4, 5, 6]
const HOLDER: Holder = Holder { values: [7, 8, 9] }

fn main() -> Int {
defer {
    for value in VALUES {
        sink(value)
    }
    for item in alias_more {
        sink(item)
    }
    for projected in alias_holder.values {
        sink(projected)
    }
}
return 0
}
"#,
    );

    assert!(rendered.contains("cleanup_for_cond"));
    assert!(rendered.contains("insertvalue [3 x i64]"));
    assert!(rendered.contains("call void @sink(i64"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(!rendered.contains("does not support `for` lowering yet"));
}

#[test]
fn emits_cleanup_block_guard_scrutinee_and_value_lowering() {
    let rendered = emit(
        r#"
extern "c" fn note()
extern "c" fn first()
extern "c" fn second()
extern "c" fn sink(value: Int)

fn enabled() -> Bool {
return true
}

fn main() -> Int {
let flag = true
defer if {
    note();
    enabled()
} {
    match {
        note();
        flag
    } {
        true => sink({
            note();
            1
        }),
        false => second(),
    }
} else {
    first()
}
return 0
}
"#,
    );

    assert!(rendered.contains("call void @note()"));
    assert!(rendered.contains("call void @first()"));
    assert!(rendered.contains("call void @second()"));
    assert!(rendered.contains("call void @sink(i64 1)"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn emits_cleanup_lowering_for_foldable_control_flow_values() {
    let rendered = emit(
        r#"
struct Pair {
left: Int,
right: Int,
}

extern "c" fn first()
extern "c" fn second()
extern "c" fn sink(value: Int)

const PICK_LEFT: Bool = true
const PICK_VALUES: Int = 0

fn main() -> Int {
defer {
    let Pair { left, right } = if PICK_LEFT {
        Pair { left: 4, right: 6 }
    } else {
        Pair { left: 8, right: 10 }
    };
    sink(left);
    sink(right);
    for value in match PICK_VALUES {
        0 => [12, 14],
        _ => [16, 18],
    } {
        sink(value);
    }
    if match PICK_VALUES {
        0 => true,
        _ => false,
    } {
        first();
    } else {
        second();
    };
}
return 0
}
"#,
    );

    assert!(rendered.contains("cleanup_for_cond"));
    assert!(rendered.matches("extractvalue { i64, i64 }").count() >= 2);
    assert!(rendered.contains("insertvalue [2 x i64]"));
    assert!(rendered.contains("call void @first()"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(!rendered.contains("does not support `for` lowering yet"));
    assert!(!rendered.contains("does not support `if` lowering yet"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn emits_match_question_mark_lowering() {
    let rendered = emit(
        r#"
enum Outcome[T, E] {
Ok(T),
Err(E),
}

fn enabled() -> Bool {
return false
}

fn helper() -> Outcome[Int, Int] {
let flag = true
return Outcome.Ok(match flag {
    true if enabled() => 1,
    false => 0,
})
}

fn caller() -> Outcome[Int, Int] {
let value = helper()?
return Outcome.Ok(value)
}

fn main() -> Int {
return match caller() {
    Outcome.Ok(value) => value,
    _ => 0,
}
}
"#,
    );

    assert!(rendered.contains("@ql_test_module_2_helper()"));
    assert!(rendered.contains("@ql_test_module_3_caller()"));
    assert!(rendered.contains("@ql_test_module_4_main()"));
    assert!(rendered.contains("extractvalue { i64, [1 x i64] }"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
    assert!(!rendered.contains("does not support `?` lowering yet"));
}

#[test]
fn emits_cleanup_and_question_mark_lowering() {
    let rendered = emit(
        r#"
enum Outcome[T, E] {
Ok(T),
Err(E),
}

extern "c" fn first()

fn helper() -> Outcome[Int, Int] {
return Outcome.Ok(1)
}

fn caller() -> Outcome[Int, Int] {
defer first()
let value = helper()?
return Outcome.Ok(value)
}

fn main() -> Int {
return match caller() {
    Outcome.Ok(value) => value,
    _ => 0,
}
}
"#,
    );

    assert!(rendered.contains("call void @first()"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(!rendered.contains("does not support `?` lowering yet"));
}

#[test]
fn refuses_question_mark_inside_defer_lowering() {
    // A `defer` fragment runs on the way out of a scope: there is no caller to
    // hand an early return to, so a `?` in there has no defined error edge. The
    // backend refuses the shape at prepare time instead of meeting a branch it has
    // no labels for at render time.
    let messages = emit_error(
        r#"
enum Outcome[T, E] {
Ok(T),
Err(E),
}

extern "c" fn first() -> Int

fn helper() -> Outcome[Int, Int] {
return Outcome.Ok(first())
}

fn caller() -> Outcome[Int, Int] {
defer helper()?
return Outcome.Ok(1)
}

fn main() -> Int {
return match caller() {
    Outcome.Ok(value) => value,
    _ => 0,
}
}
"#,
    );

    assert!(
        messages
            .iter()
            .any(|message| message
                == "LLVM IR backend foundation does not support cleanup lowering yet"),
        "expected the cleanup diagnostic, got {messages:?}"
    );
}

#[test]
fn dedupes_cleanup_and_capturing_closure_value_lowering_diagnostics() {
    let messages = emit_error(
        r#"
extern "c" fn first()

fn main() -> Int {
defer first()
let base = 1
let capture = move () => base
return capture()
}
"#,
    );

    assert_eq!(
        messages
            .iter()
            .filter(|message| {
                message.as_str()
                    == "LLVM IR backend foundation does not support cleanup lowering yet"
            })
            .count(),
        0
    );
    assert_eq!(
        messages
            .iter()
            .filter(|message| {
                message.as_str()
                    == "cannot lower this capturing closure yet: the LLVM IR backend supports immutable captures of same-function bindings, function parameters, `String`s, and task handles; `move` closures and closures that capture mutable or pattern-bound locals are not supported yet"
            })
            .count(),
        1
    );
    assert!(messages.iter().all(|message| {
        !message.contains("could not resolve LLVM type for local")
            && !message.contains("could not infer LLVM type for MIR local")
    }));
}
