use super::*;

#[test]
fn emits_first_class_function_value_local_calls() {
    let rendered = emit(
        r#"
fn add_one(value: Int) -> Int {
return value + 1
}

fn main() -> Int {
let f = add_one
return f(41)
}
"#,
    );

    assert!(rendered.contains(
        "store { ptr, ptr } { ptr @ql_test_module_0_add_one__callable_env, ptr null }, ptr %l1_f"
    ));
    assert!(rendered.contains("%t0 = load { ptr, ptr }, ptr %l1_f"));
    assert!(rendered.contains("%t3 = call i64 %t1(ptr %t2, i64 41)"));
}

#[test]
fn emits_non_capturing_closure_value_local_calls() {
    let rendered = emit(
        r#"
fn main() -> Int {
let run = () => 41
return run()
}
"#,
    );

    assert!(rendered.contains("%t0 = insertvalue { ptr, ptr } undef, ptr @ql_test_module_0_main__closure0__callable_env, 0"));
    assert!(rendered.contains("load { ptr, ptr }, ptr %l2_run"));
    assert!(rendered.contains("%t6 = call i64 %t4(ptr %t5)"));
    assert!(rendered.contains("define i64 @ql_test_module_0_main__closure0()"));
}

#[test]
fn emits_parameterized_non_capturing_closure_value_local_calls() {
    let rendered = emit(
        r#"
fn main() -> Int {
let run = (value) => value + 1
let alias = run
return alias(41)
}
"#,
    );

    assert!(rendered.contains("%t0 = insertvalue { ptr, ptr } undef, ptr @ql_test_module_0_main__closure0__callable_env, 0"));
    assert!(rendered.contains("%t2 = load { ptr, ptr }, ptr %l1__t0"));
    assert!(rendered.contains("%t7 = call i64 %t5(ptr %t6, i64 41)"));
    assert!(rendered.contains("define i64 @ql_test_module_0_main__closure0(i64 %arg0)"));
}

#[test]
fn emits_typed_non_capturing_closure_value_local_calls() {
    let rendered = emit(
        r#"
fn main() -> Int {
let run = (value: Int) => value + 1
let alias = run
return alias(41)
}
"#,
    );

    assert!(rendered.contains("%t0 = insertvalue { ptr, ptr } undef, ptr @ql_test_module_0_main__closure0__callable_env, 0"));
    assert!(rendered.contains("%t2 = load { ptr, ptr }, ptr %l1__t0"));
    assert!(rendered.contains("%t7 = call i64 %t5(ptr %t6, i64 41)"));
    assert!(rendered.contains("define i64 @ql_test_module_0_main__closure0(i64 %arg0)"));
}

#[test]
fn emits_annotated_local_non_capturing_closure_value_local_calls() {
    let rendered = emit(
        r#"
fn main() -> Int {
let run: (Int) -> Int = (value) => value + 1
let alias = run
return alias(41)
}
"#,
    );

    assert!(rendered.contains("%t0 = insertvalue { ptr, ptr } undef, ptr @ql_test_module_0_main__closure0__callable_env, 0"));
    assert!(rendered.contains("%t2 = load { ptr, ptr }, ptr %l1__t0"));
    assert!(rendered.contains("%t7 = call i64 %t5(ptr %t6, i64 41)"));
    assert!(rendered.contains("define i64 @ql_test_module_0_main__closure0(i64 %arg0)"));
}

#[test]
fn emits_direct_local_capturing_closure_calls() {
    let rendered = emit(
        r#"
fn main() -> Int {
let base = 41
let run = () => base + 1
return run()
}
"#,
    );

    assert!(!rendered.contains("store ptr null"));
    assert!(rendered.contains("define i64 @ql_test_module_0_main__closure0(i64 %arg0)"));
    assert!(rendered.contains("call i64 @ql_test_module_0_main__closure0("));
    assert!(!rendered.contains("load ptr, ptr %l2_run"));
    assert!(
        !rendered.contains("currently only supports a narrow non-`move` capturing-closure subset")
    );
}

#[test]
fn emits_immutable_alias_direct_local_capturing_closure_calls() {
    let rendered = emit(
        r#"
fn main() -> Int {
let base = 41
let capture = () => base + 1
let alias = capture
return alias()
}
"#,
    );

    assert!(!rendered.contains("store ptr null"));
    assert!(rendered.contains("define i64 @ql_test_module_0_main__closure0(i64 %arg0)"));
    assert!(rendered.contains("call i64 @ql_test_module_0_main__closure0("));
    assert!(
        !rendered.contains("currently only supports a narrow non-`move` capturing-closure subset")
    );
}

#[test]
fn emits_mutable_alias_direct_local_capturing_closure_calls() {
    let rendered = emit(
        r#"
fn main() -> Int {
let base = 41
let capture = () => base + 1
var alias = capture
return alias()
}
"#,
    );

    assert!(!rendered.contains("store ptr null"));
    assert!(rendered.contains("define i64 @ql_test_module_0_main__closure0(i64 %arg0)"));
    assert!(rendered.contains("call i64 @ql_test_module_0_main__closure0("));
    assert!(
        !rendered.contains("currently only supports a narrow non-`move` capturing-closure subset")
    );
}

#[test]
fn emits_same_target_reassigned_mutable_alias_capturing_closure_calls() {
    // P2a: closure values are affine now, so this copy-heavy pattern is rejected by
    // borrowck instead of lowering; kept as a negative diagnostic case.
    let messages = analyze_diagnostics(
        r#"
fn main() -> Int {
let base = 41
let capture = () => base + 1
var alias = capture
alias = capture
return alias()
}
"#,
    );

    assert!(
        messages
            .iter()
            .any(|message| message.contains("local `capture` was used after move")),
        "expected a diagnostic containing \"local `capture` was used after move\", got: {messages:?}"
    );
}

#[test]
fn emits_different_target_mutable_alias_capturing_closure_calls() {
    // P2a: closure values are affine now, so this copy-heavy pattern is rejected by
    // borrowck instead of lowering; kept as a negative diagnostic case.
    let messages = analyze_diagnostics(
        r#"
extern "c" fn choose() -> Bool
extern "c" fn keep()

fn main() -> Int {
let target = 42
let left_run = (value: Int) => value + target
let right_run = (value: Int) => value + target + 1
let left_check = (value: Int) => value == target
let right_check = (value: Int) => value + 1 == target + 1

var direct_run = left_run
if choose() {
    direct_run = right_run;
}
var match_direct_run = left_run
match choose() {
    true => {
        match_direct_run = right_run;
    },
    false => {},
}
let chosen_run = {
    var alias = left_run
    if choose() {
        alias = right_run;
    };
    alias
}
let match_chosen_run = {
    var alias = left_run
    match choose() {
        true => {
            alias = right_run;
        },
        false => {},
    };
    alias
}

var direct_check = left_check
if choose() {
    direct_check = right_check;
}
var match_direct_check = left_check
match choose() {
    true => {
        match_direct_check = right_check;
    },
    false => {},
}
let chosen_check = {
    var alias = left_check
    if choose() {
        alias = right_check;
    };
    alias
}
let match_chosen_check = {
    var alias = left_check
    match choose() {
        true => {
            alias = right_check;
        },
        false => {},
    };
    alias
}

defer direct_run(1)
defer chosen_run(2)
defer match_direct_run(3)
defer match_chosen_run(4)
defer if direct_check(42) {
    keep()
}
defer if chosen_check(42) {
    keep()
}
defer if match_direct_check(42) {
    keep()
}
defer if match_chosen_check(42) {
    keep()
}
defer {
    var inner_run = left_run
    if choose() {
        inner_run = right_run;
    };
    inner_run(2)
    var inner_check = left_check
    if choose() {
        inner_check = right_check;
    };
    if inner_check(42) {
        keep()
    }
}

let ordinary = direct_run(5) + chosen_run(6) + match_direct_run(7) + match_chosen_run(8)
let direct_matched = match 42 {
    current if direct_check(current) => 1,
    current if chosen_check(current) => 2,
    _ => 0,
}
let match_direct_matched = match 42 {
    current if match_direct_check(current) => 3,
    _ => 0,
}
let match_bound_matched = match 42 {
    current if match_chosen_check(current) => 4,
    _ => 0,
}
let matched = direct_matched + match_direct_matched + match_bound_matched
return ordinary + matched
}
"#,
    );

    assert!(
        messages
            .iter()
            .any(|message| message.contains("local `left_run` was used after move")),
        "expected a diagnostic containing \"local `left_run` was used after move\", got: {messages:?}"
    );
}

#[test]
fn emits_same_target_control_flow_capturing_closure_calls() {
    // P2a: closure values are affine now, so this copy-heavy pattern is rejected by
    // borrowck instead of lowering; kept as a negative diagnostic case.
    let messages = analyze_diagnostics(
        r#"
fn main() -> Int {
let branch = true
let value = 1
let capture = () => value
let alias = capture
let chosen_if = if branch { capture } else { alias }
let chosen_match = match branch {
    true => alias,
    false => capture,
}
return chosen_if() + chosen_match()
}
"#,
    );

    assert!(
        messages
            .iter()
            .any(|message| message.contains("local `capture` was used after move")),
        "expected a diagnostic containing \"local `capture` was used after move\", got: {messages:?}"
    );
}

#[test]
fn emits_extended_ordinary_capturing_closure_call_roots() {
    // P2a: closure values are affine now, so this copy-heavy pattern is rejected by
    // borrowck instead of lowering; kept as a negative diagnostic case.
    let messages = analyze_diagnostics(
        r#"
fn main() -> Int {
let branch = true
let target = 42
let run = (value: Int) => value + target
var alias = run
let direct_assignment = (alias = run)(1)
let direct_control_flow_assignment = (if branch { alias = run } else { run })(2)
let direct_block_local = (match branch {
    true => {
        var local = run
        local = run;
        local
    },
    false => run,
})(3)
let chosen = if branch {
    let local = run
    local
} else {
    run
}
let left = (value: Int) => value + target
let right = (value: Int) => value + target + 1
var different_target_alias = left
let different_target_direct_control_flow_assignment =
    (if branch { different_target_alias = right } else { left })(4)
let different_target_chosen = match branch {
    true => different_target_alias = right,
    false => left,
}
let different_target_rebound = different_target_chosen
return direct_assignment
    + direct_control_flow_assignment
    + direct_block_local
    + chosen(5)
    + different_target_direct_control_flow_assignment
    + different_target_rebound(6)
}
"#,
    );

    assert!(
        messages
            .iter()
            .any(|message| message.contains("local `run` was used after move")),
        "expected a diagnostic containing \"local `run` was used after move\", got: {messages:?}"
    );
}

#[test]
fn emits_callable_const_and_static_item_calls() {
    let rendered = emit(
        r#"
use APPLY_CONST as run_const
use APPLY_STATIC as run_static

fn add_one(value: Int) -> Int {
return value + 1
}

const APPLY_CONST: (Int) -> Int = add_one
static APPLY_STATIC: (Int) -> Int = add_one

fn main() -> Int {
let f = run_const
let g = run_static
return APPLY_CONST(10) + APPLY_STATIC(20) + f(30) + g(40)
}
"#,
    );

    assert!(rendered.contains("%t2 = call i64 %t0(ptr %t1, i64 10)"));
    assert!(rendered.contains("%t5 = call i64 %t3(ptr %t4, i64 20)"));
    assert!(rendered.contains(
        "store { ptr, ptr } { ptr @ql_test_module_0_add_one__callable_env, ptr null }, ptr %l1_f"
    ));
    assert!(rendered.contains("%t9 = load { ptr, ptr }, ptr %l1_f"));
    assert!(rendered.contains("%t0 = load i64, ptr %l1_value"));
    assert!(!rendered.contains("does not support callable const/static values yet"));
    assert!(!rendered.contains("does not support imported value lowering yet"));
}

#[test]
fn emits_cleanup_callable_const_alias_calls() {
    let rendered = emit(
        r#"
use APPLY as run

fn add_one(value: Int) -> Int {
return value + 1
}

const APPLY: (Int) -> Int = add_one

fn main() -> Int {
defer run(41)
return 0
}
"#,
    );

    assert!(rendered.contains("define i64 @ql_test_module_0_add_one(i64 %arg0)"));
    assert!(rendered.contains(
        "store { ptr, ptr } { ptr @ql_test_module_0_add_one__callable_env, ptr null }, ptr %t0"
    ));
    assert!(rendered.contains("call i64 %t"));
    assert!(rendered.contains("%t4 = call i64 %t2(ptr %t3, i64 41)"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
}

#[test]
fn emits_foldable_function_item_cleanup_and_guard_calls() {
    let rendered = emit(
        r#"
use first as first_alias
use second as second_alias
use ready as ready_alias
use idle as idle_alias

extern "c" fn first()
extern "c" fn second()

fn ready() -> Bool {
return true
}

fn idle() -> Bool {
return false
}

const PICK_BOOL: Bool = true
const PICK_INT: Int = 0

fn main() -> Int {
defer (if PICK_BOOL {
    first
} else {
    second
})()
defer (match PICK_INT {
    0 => first_alias,
    _ => second_alias,
})()
defer if (if PICK_BOOL {
    ready_alias
} else {
    idle_alias
})() {
    first()
} else {
    second()
}
return 0
}
"#,
    );

    assert!(rendered.contains("cleanup_call_if_then"));
    assert!(rendered.contains("cleanup_call_match_arm"));
    assert!(rendered.matches("call void @first()").count() >= 2);
    assert!(rendered.contains("call i1 @ql_"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(!rendered.contains("does not support imported value lowering yet"));
}

#[test]
fn emits_closure_backed_callable_const_and_static_item_calls() {
    let rendered = emit(
        r#"
use APPLY_CONST as run_const
use APPLY_STATIC as run_static

const APPLY_CONST: (Int) -> Int = (value: Int) => value + 1
static APPLY_STATIC: (Int) -> Int = (value: Int) => value + 2

fn main() -> Int {
let f = run_const
let g = run_static
return APPLY_CONST(10) + APPLY_STATIC(20) + f(30) + g(40)
}
"#,
    );

    assert!(rendered.contains("store ptr @ql_test_module_0_APPLY_CONST__closure0"));
    assert!(rendered.contains("store ptr @ql_test_module_1_APPLY_STATIC__closure0"));
    assert!(rendered.contains("%t2 = call i64 %t0(ptr %t1, i64 10)"));
    assert!(rendered.contains("%t5 = call i64 %t3(ptr %t4, i64 20)"));
    assert!(rendered.contains("%t9 = load { ptr, ptr }, ptr %l1_f"));
    assert!(rendered.contains("%t6 = load i64, ptr %l5__t0"));
    assert!(!rendered.contains("does not support callable const/static values yet"));
}

#[test]
fn emits_closure_backed_callable_globals_in_cleanup_and_match_guards() {
    let rendered = emit(
        r#"
const CHECK: (Int) -> Bool = (value: Int) => value == 42
static APPLY: (Int) -> Int = (value: Int) => value + 1

fn main() -> Int {
defer APPLY(41)
return match 42 {
    current if CHECK(current) => 1,
    _ => 0,
}
}
"#,
    );

    assert!(rendered.contains("define i1 @ql_test_module_0_CHECK__closure0(i64 %arg0)"));
    assert!(rendered.contains("define i64 @ql_test_module_1_APPLY__closure0(i64 %arg0)"));
    assert!(rendered.contains("call i1 %t"));
    assert!(rendered.contains("call i64 %t"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(!rendered.contains("does not support callable const/static values yet"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn emits_local_non_capturing_closures_in_cleanup_and_match_guards() {
    let rendered = emit(
        r#"
fn main() -> Int {
let check = (value: Int) => value == 42
let run = (value: Int) => value + 1
defer run(41)
return match 42 {
    current if check(current) => 1,
    _ => 0,
}
}
"#,
    );

    assert!(rendered.contains("define i1 @ql_test_module_0_main__closure0(i64 %arg0)"));
    assert!(rendered.contains("define i64 @ql_test_module_0_main__closure1(i64 %arg0)"));
    assert!(rendered.contains("call i1 %t"));
    assert!(rendered.contains("call i64 %t"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
    assert!(!rendered.contains("currently only supports non-capturing sync closure values"));
}

#[test]
fn emits_local_capturing_closures_in_cleanup_and_match_guards() {
    let rendered = emit(
        r#"
fn main() -> Int {
let target = 42
let check = (value: Int) => value == target
let base = 40
let run = (value: Int) => value + base + 1
defer run(1)
return match 42 {
    current if check(current) => 1,
    _ => 0,
}
}
"#,
    );

    assert!(rendered.contains("call i1 @ql_test_module_0_main__closure0("));
    assert!(rendered.contains("call i64 @ql_test_module_0_main__closure1("));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
    assert!(!rendered.contains(
        "currently only supports direct local calls for non-`move` closures that capture immutable same-function scalar bindings"
    ));
}

#[test]
fn emits_local_capturing_closures_in_cleanup_if_and_match_guards() {
    let rendered = emit(
        r#"
extern "c" fn keep()

fn main() -> Int {
let target = 42
let check = (value: Int) => value == target
defer if check(42) {
    keep()
}
defer match 42 {
    current if check(current) => keep(),
    _ => keep(),
}
return 0
}
"#,
    );

    assert!(rendered.matches("__closure0(").count() >= 3);
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(!rendered.contains(
        "currently only supports direct local calls for non-`move` closures that capture immutable same-function scalar bindings"
    ));
}

#[test]
fn emits_cleanup_block_local_capturing_closure_alias_calls() {
    let rendered = emit(
        r#"
extern "c" fn keep()

fn main() -> Int {
let target = 42
let check = (value: Int) => value == target
let base = 40
let run = (value: Int) => value + base + 1
defer {
    let alias_run = run
    let alias_check = check
    alias_run(1)
    if alias_check(42) {
        keep()
    }
}
return 0
}
"#,
    );

    assert!(rendered.matches("__closure").count() >= 2);
    assert!(rendered.contains("call i64 @"));
    assert!(rendered.contains("call i1 @"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(
        !rendered.contains("currently only supports a narrow non-`move` capturing-closure subset")
    );
}

#[test]
fn emits_cleanup_block_local_mutable_capturing_closure_reassign_calls() {
    let rendered = emit(
        r#"
extern "c" fn keep()

fn main() -> Int {
let target = 42
let check = (value: Int) => value == target
let base = 40
let run = (value: Int) => value + base + 1
defer {
    var alias_run = run
    alias_run = run;
    alias_run(1)
    var alias_check = check
    alias_check = check;
    if alias_check(42) {
        keep()
    }
}
return 0
}
"#,
    );

    assert!(rendered.matches("__closure").count() >= 2);
    assert!(rendered.contains("call i64 @"));
    assert!(rendered.contains("call i1 @"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(
        !rendered.contains("currently only supports a narrow non-`move` capturing-closure subset")
    );
}

#[test]
fn emits_cleanup_assignment_valued_capturing_closure_calls() {
    // P2a: closure values are affine now, so this copy-heavy pattern is rejected by
    // borrowck instead of lowering; kept as a negative diagnostic case.
    let messages = analyze_diagnostics(
        r#"
extern "c" fn keep()

fn main() -> Int {
let target = 42
let check = (value: Int) => value == target
var check_alias = check
let run = (value: Int) => value + target
var run_alias = run
defer (run_alias = run)(1)
defer if (check_alias = check)(42) {
    keep()
}
return 0
}
"#,
    );

    assert!(
        messages
            .iter()
            .any(|message| message.contains("local `check` was used after move")),
        "expected a diagnostic containing \"local `check` was used after move\", got: {messages:?}"
    );
}

#[test]
fn emits_cleanup_control_flow_assignment_valued_capturing_closure_calls() {
    // P2a: closure values are affine now, so this copy-heavy pattern is rejected by
    // borrowck instead of lowering; kept as a negative diagnostic case.
    let messages = analyze_diagnostics(
        r#"
extern "c" fn keep()

fn main() -> Int {
let branch = true
let target = 42
let check = (value: Int) => value == target
var check_alias = check
let run = (value: Int) => value + target
var run_alias = run
defer (if branch { run_alias = run } else { run })(1)
defer if (match branch {
    true => check_alias = check,
    false => check,
})(42) {
    keep()
}
return 0
}
"#,
    );

    assert!(
        messages
            .iter()
            .any(|message| message.contains("local `check` was used after move")),
        "expected a diagnostic containing \"local `check` was used after move\", got: {messages:?}"
    );
}

#[test]
fn emits_cleanup_block_assignment_valued_capturing_closure_bindings() {
    // P2a: closure values are affine now, so this copy-heavy pattern is rejected by
    // borrowck instead of lowering; kept as a negative diagnostic case.
    let messages = analyze_diagnostics(
        r#"
extern "c" fn keep()

fn main() -> Int {
let target = 42
let check = (value: Int) => value == target
var check_alias = check
let run = (value: Int) => value + target
var run_alias = run
defer {
    let chosen_run = run_alias = run
    let chosen_check = check_alias = check
    chosen_run(1)
    if chosen_check(42) {
        keep()
    }
}
return 0
}
"#,
    );

    assert!(
        messages
            .iter()
            .any(|message| message.contains("local `run` was used after move")),
        "expected a diagnostic containing \"local `run` was used after move\", got: {messages:?}"
    );
}

#[test]
fn emits_cleanup_block_control_flow_assignment_valued_capturing_closure_bindings() {
    // P2a: closure values are affine now, so this copy-heavy pattern is rejected by
    // borrowck instead of lowering; kept as a negative diagnostic case.
    let messages = analyze_diagnostics(
        r#"
extern "c" fn keep()

fn main() -> Int {
let branch = true
let target = 42
let check = (value: Int) => value == target
var check_alias = check
let run = (value: Int) => value + target
var run_alias = run
defer {
    let chosen_run = if branch { run_alias = run } else { run }
    let chosen_check = match branch {
        true => check_alias = check,
        false => check,
    }
    chosen_run(1)
    if chosen_check(42) {
        keep()
    }
}
return 0
}
"#,
    );

    assert!(
        messages
            .iter()
            .any(|message| message.contains("local `run` was used after move")),
        "expected a diagnostic containing \"local `run` was used after move\", got: {messages:?}"
    );
}

#[test]
fn emits_cleanup_if_shared_local_control_flow_capturing_closure_alias_chain() {
    // P2a: closure values are affine now, so this copy-heavy pattern is rejected by
    // borrowck instead of lowering; kept as a negative diagnostic case.
    let messages = analyze_diagnostics(
        r#"
fn main() -> Int {
let target = 42
let left = (value: Int) => value + target
let right = (value: Int) => value + target + 1
var alias = left
defer {
    let chosen = if true { alias = right } else { left }
    let rebound = chosen
    rebound(1)
}
return 0
}
"#,
    );

    assert!(
        messages
            .iter()
            .any(|message| message.contains("local `left` was used after move")),
        "expected a diagnostic containing \"local `left` was used after move\", got: {messages:?}"
    );
}

#[test]
fn emits_cleanup_if_shared_local_control_flow_capturing_closure_guard_alias_chain() {
    // P2a: closure values are affine now, so this copy-heavy pattern is rejected by
    // borrowck instead of lowering; kept as a negative diagnostic case.
    let messages = analyze_diagnostics(
        r#"
extern "c" fn choose() -> Bool
extern "c" fn keep()

fn main() -> Int {
let target = 42
let left = (value: Int) => value == target
let right = (value: Int) => value + 1 == target + 1
var alias = left
defer {
    let chosen = if choose() { alias = right } else { left }
    let rebound = chosen
    if rebound(42) {
        keep()
    }
}
return 0
}
"#,
    );

    assert!(
        messages
            .iter()
            .any(|message| message.contains("local `left` was used after move")),
        "expected a diagnostic containing \"local `left` was used after move\", got: {messages:?}"
    );
}

#[test]
fn emits_cleanup_match_shared_local_control_flow_capturing_closure_alias_chain() {
    // P2a: closure values are affine now, so this copy-heavy pattern is rejected by
    // borrowck instead of lowering; kept as a negative diagnostic case.
    let messages = analyze_diagnostics(
        r#"
extern "c" fn choose() -> Bool

fn main() -> Int {
let target = 42
let left = (value: Int) => value + target
let right = (value: Int) => value + target + 1
var alias = left
defer {
    let chosen = match choose() {
        true => alias = right,
        false => left,
    }
    let rebound = chosen
    rebound(1)
}
return 0
}
"#,
    );

    assert!(
        messages
            .iter()
            .any(|message| message.contains("local `left` was used after move")),
        "expected a diagnostic containing \"local `left` was used after move\", got: {messages:?}"
    );
}

#[test]
fn emits_cleanup_match_shared_local_control_flow_capturing_closure_guard_alias_chain() {
    // P2a: closure values are affine now, so this copy-heavy pattern is rejected by
    // borrowck instead of lowering; kept as a negative diagnostic case.
    let messages = analyze_diagnostics(
        r#"
extern "c" fn choose() -> Bool
extern "c" fn keep()

fn main() -> Int {
let target = 42
let left = (value: Int) => value == target
let right = (value: Int) => value + 1 == target + 1
var alias = left
defer {
    let chosen = match choose() {
        true => alias = right,
        false => left,
    }
    let rebound = chosen
    if rebound(42) {
        keep()
    }
}
return 0
}
"#,
    );

    assert!(
        messages
            .iter()
            .any(|message| message.contains("local `left` was used after move")),
        "expected a diagnostic containing \"local `left` was used after move\", got: {messages:?}"
    );
}

#[test]
fn emits_cleanup_guarded_match_shared_local_control_flow_capturing_closure_alias_chain() {
    // P2a: closure values are affine now, so this copy-heavy pattern is rejected by
    // borrowck instead of lowering; kept as a negative diagnostic case.
    let messages = analyze_diagnostics(
        r#"
extern "c" fn choose() -> Bool
extern "c" fn guard() -> Bool

fn main() -> Int {
let target = 42
let left = (value: Int) => value + target
let right = (value: Int) => value + target + 1
var alias = left
defer {
    let chosen = match choose() {
        true if guard() => alias = right,
        false => left,
        _ => left,
    }
    let rebound = chosen
    rebound(1)
}
return 0
}
"#,
    );

    assert!(
        messages
            .iter()
            .any(|message| message.contains("local `left` was used after move")),
        "expected a diagnostic containing \"local `left` was used after move\", got: {messages:?}"
    );
}

#[test]
fn emits_cleanup_guarded_match_shared_local_control_flow_capturing_closure_guard_alias_chain() {
    // P2a: closure values are affine now, so this copy-heavy pattern is rejected by
    // borrowck instead of lowering; kept as a negative diagnostic case.
    let messages = analyze_diagnostics(
        r#"
extern "c" fn choose() -> Bool
extern "c" fn guard() -> Bool
extern "c" fn keep()

fn main() -> Int {
let target = 42
let left = (value: Int) => value == target
let right = (value: Int) => value + 1 == target + 1
var alias = left
defer {
    let chosen = match choose() {
        true if guard() => alias = right,
        false => left,
        _ => left,
    }
    let rebound = chosen
    if rebound(42) {
        keep()
    }
}
return 0
}
"#,
    );

    assert!(
        messages
            .iter()
            .any(|message| message.contains("local `left` was used after move")),
        "expected a diagnostic containing \"local `left` was used after move\", got: {messages:?}"
    );
}

#[test]
fn emits_cleanup_block_control_flow_local_alias_capturing_closure_bindings() {
    let rendered = emit(
        r#"
extern "c" fn keep()

fn main() -> Int {
let branch = true
let target = 42
let check = (value: Int) => value == target
let run = (value: Int) => value + target
defer {
    let chosen_run = if branch {
        let alias = run
        alias
    } else {
        run
    }
    let chosen_check = match branch {
        true => {
            var alias = check
            alias = check;
            alias
        },
        false => check,
    }
    chosen_run(1)
    if chosen_check(42) {
        keep()
    }
}
return 0
}
"#,
    );

    assert!(rendered.matches("__closure").count() >= 2);
    assert!(rendered.contains("call i64 @"));
    assert!(rendered.contains("call i1 @"));
    assert!(rendered.contains("br i1"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(
        !rendered.contains("currently only supports a narrow non-`move` capturing-closure subset")
    );
}

#[test]
fn emits_cleanup_control_flow_local_alias_capturing_closure_call_roots() {
    let rendered = emit(
        r#"
extern "c" fn keep()

fn main() -> Int {
let branch = true
let target = 42
let check = (value: Int) => value == target
let run = (value: Int) => value + target
defer (if branch {
    let alias = run
    alias
} else {
    run
})(1)
defer if (match branch {
    true => {
        var alias = check
        alias = check;
        alias
    },
    false => check,
})(42) {
    keep()
}
return 0
}
"#,
    );

    assert!(rendered.matches("__closure").count() >= 2);
    assert!(rendered.contains("call i64 @"));
    assert!(rendered.contains("call i1 @"));
    assert!(rendered.contains("br i1"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(
        !rendered.contains("currently only supports a narrow non-`move` capturing-closure subset")
    );
}

#[test]
fn emits_cleanup_different_closure_capturing_closure_call_roots() {
    let rendered = emit(
        r#"
extern "c" fn keep()

fn main() -> Int {
let branch = true
let target = 42
let left_run = (value: Int) => value + target
let right_run = (value: Int) => value + target + 1
let left_check = (value: Int) => value == target
let right_check = (value: Int) => value + 1 == target + 1
defer (if branch { left_run } else { right_run })(1)
defer (match branch {
    true => {
        let alias = left_run
        alias
    },
    false => right_run,
})(2)
defer ({
    let chosen = if branch { left_run } else { right_run }
    let alias = chosen
    alias
})(3)
defer if (if branch { left_check } else { right_check })(42) {
    keep()
}
defer if (match branch {
    true => {
        let alias = left_check
        alias
    },
    false => right_check,
})(42) {
    keep()
}
defer if ({
    let chosen = match branch {
        true => {
            let alias = left_check
            alias
        },
        false => right_check,
    }
    let alias = chosen
    alias
})(42) {
    keep()
}
return 0
}
"#,
    );

    assert!(rendered.matches("__closure").count() >= 4);
    assert!(rendered.contains("cleanup_call_if_then"));
    assert!(rendered.contains("cleanup_call_match_arm"));
    assert!(rendered.contains("guard_call_if_then"));
    assert!(rendered.contains("guard_call_match_arm"));
    assert!(rendered.contains("call i64 @"));
    assert!(rendered.contains("call i1 @"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(
        !rendered.contains("currently only supports a narrow non-`move` capturing-closure subset")
    );
}

#[test]
fn emits_match_guard_control_flow_local_alias_capturing_closure_call_roots() {
    let rendered = emit(
        r#"
fn main() -> Int {
let branch = true
let target = 42
let check = (value: Int) => value == target
let first = match 42 {
    current if (match branch {
        true => {
            let alias = check
            alias
        },
        false => check,
    })(current) => 1,
    _ => 0,
}
let second = match 42 {
    current if (if branch {
        var alias = check
        alias = check;
        alias
    } else {
        check
    })(current) => 2,
    _ => 0,
}
return first + second
}
"#,
    );

    assert!(rendered.matches("__closure0(").count() >= 3);
    assert!(rendered.contains("call i1 @"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
    assert!(
        !rendered.contains("currently only supports a narrow non-`move` capturing-closure subset")
    );
}

#[test]
fn emits_match_guard_bound_control_flow_capturing_closure_calls() {
    // P2a: closure values are affine now, so this copy-heavy pattern is rejected by
    // borrowck instead of lowering; kept as a negative diagnostic case.
    let messages = analyze_diagnostics(
        r#"
fn main() -> Int {
let branch = true
let target = 42
let check = (value: Int) => value == target
var alias = check
let chosen = if branch {
    let local = check
    local
} else {
    check
}
let rebound = match branch {
    true => alias = check,
    false => check,
}
let first = match 42 {
    current if chosen(current) => 1,
    _ => 0,
}
let second = match 42 {
    current if rebound(current) => 2,
    _ => 0,
}
return first + second
}
"#,
    );

    assert!(
        messages
            .iter()
            .any(|message| message.contains("local `check` was used after move")),
        "expected a diagnostic containing \"local `check` was used after move\", got: {messages:?}"
    );
}

#[test]
fn emits_match_guard_block_assignment_bound_capturing_closure_calls() {
    let rendered = emit(
        r#"
fn main() -> Int {
let branch = true
let target = 42
let check = (value: Int) => value == target
let first = match 42 {
    current if ({
        var alias = check
        let chosen = alias = check
        chosen
    })(current) => 1,
    _ => 0,
}
let second = match 42 {
    current if ({
        var alias = check
        let chosen = if branch { alias = check } else { check }
        chosen
    })(current) => 2,
    _ => 0,
}
return first + second
}
"#,
    );

    assert!(rendered.matches("__closure0(").count() >= 3);
    assert!(rendered.contains("call i1 @"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
    assert!(
        !rendered.contains("currently only supports a narrow non-`move` capturing-closure subset")
    );
}

#[test]
fn emits_match_guard_different_closure_block_alias_capturing_closure_calls() {
    let rendered = emit(
        r#"
fn main() -> Int {
let branch = true
let target = 42
let left = (value: Int) => value == target
let right = (value: Int) => value + 1 == target + 1
let first = match 42 {
    current if (if branch {
        let alias = left
        alias
    } else {
        right
    })(current) => 1,
    _ => 0,
}
let second = match 42 {
    current if (match branch {
        true => {
            var alias = left
            alias = left;
            alias
        },
        false => right,
    })(current) => 2,
    _ => 0,
}
return first + second
}
"#,
    );

    assert!(rendered.matches("__closure").count() >= 2);
    assert!(rendered.contains("guard_call_if_then"));
    assert!(rendered.contains("guard_call_match_arm"));
    assert!(rendered.contains("call i1 @"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
    assert!(
        !rendered.contains("currently only supports a narrow non-`move` capturing-closure subset")
    );
}

#[test]
fn emits_match_guard_different_closure_block_binding_capturing_closure_calls() {
    let rendered = emit(
        r#"
fn main() -> Int {
let branch = true
let target = 42
let left = (value: Int) => value == target
let right = (value: Int) => value + 1 == target + 1
let first = match 42 {
    current if ({
        let chosen = if branch { left } else { right }
        chosen
    })(current) => 1,
    _ => 0,
}
let second = match 42 {
    current if ({
        let chosen = match branch {
            true => {
                let alias = left
                alias
            },
            false => right,
        }
        let alias = chosen
        alias
    })(current) => 2,
    _ => 0,
}
return first + second
}
"#,
    );

    assert!(rendered.matches("__closure").count() >= 2);
    assert!(rendered.contains("guard_call_if_then"));
    assert!(rendered.contains("guard_call_match_arm"));
    assert!(rendered.contains("call i1 @"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
    assert!(
        !rendered.contains("currently only supports a narrow non-`move` capturing-closure subset")
    );
}

#[test]
fn emits_ordinary_different_closure_control_flow_capturing_closure_calls() {
    // P2a: closure values are affine now, so this copy-heavy pattern is rejected by
    // borrowck instead of lowering; kept as a negative diagnostic case.
    let messages = analyze_diagnostics(
        r#"
fn main() -> Int {
let branch = true
let target = 42
let left = (value: Int) => value + target
let right = (value: Int) => value + target + 1
return (if branch { left } else { right })(1)
    + (match branch {
        true => {
            let alias = left
            alias
        },
        false => right,
    })(2)
}
"#,
    );

    assert!(
        messages.iter().any(|message| message
            .contains("local `left` may have been moved on another control-flow path")),
        "expected a diagnostic containing \"local `left` may have been moved on another control-flow path\", got: {messages:?}"
    );
}

#[test]
fn emits_ordinary_different_closure_control_flow_binding_root_calls() {
    // P2a: closure values are affine now, so this copy-heavy pattern is rejected by
    // borrowck instead of lowering; kept as a negative diagnostic case.
    let messages = analyze_diagnostics(
        r#"
fn main() -> Int {
let branch = true
let target = 42
let left = (value: Int) => value + target
let right = (value: Int) => value + target + 1
let chosen_if = if branch { left } else { right }
let chosen_match = match branch {
    true => {
        let alias = left
        alias
    },
    false => right,
}
let alias_if = chosen_if
let alias_match = chosen_match
return alias_if(1) + alias_match(2)
}
"#,
    );

    assert!(
        messages.iter().any(|message| message
            .contains("local `left` may have been moved on another control-flow path")),
        "expected a diagnostic containing \"local `left` may have been moved on another control-flow path\", got: {messages:?}"
    );
}

/// S2：`go` 的 callee 是 callable 值时，任务 env 存 16B callable（代码指针 +
/// 闭包环境指针），thunk 从 env 载入后用 env-first 约定调用，并在任务结束时
/// 释放闭包环境；非捕获闭包的环境是 null，free(null) 是 no-op。
#[test]
fn emits_go_over_non_capturing_move_closure_as_callable_task() {
    let rendered = emit(
        r#"
fn main() -> Int {
    let handle = go (move () => 42)()
    return handle.join()
}
"#,
    );

    let go_thunk = go_callable_thunk_body(&rendered);
    assert!(
        go_thunk.contains("%callable = load { ptr, ptr }, ptr %callable_slot, align 8"),
        "thunk should load the 16-byte callable from the task env: {go_thunk}"
    );
    assert!(
        go_thunk.contains("%closure_code = extractvalue { ptr, ptr } %callable, 0")
            && go_thunk.contains("%closure_env = extractvalue { ptr, ptr } %callable, 1"),
        "thunk should split the callable into code and environment pointers: {go_thunk}"
    );
    assert!(
        go_thunk.contains("call i64 %closure_code(ptr %closure_env)"),
        "thunk should call the callable with the env-first convention: {go_thunk}"
    );
    assert!(
        go_thunk.contains("call void @free(ptr %closure_env)"),
        "thunk should release the closure environment exactly once: {go_thunk}"
    );
    assert!(
        rendered.contains("call ptr @qlrt_task_spawn(ptr @__go_thunk_go_callable"),
        "the spawned callable task should go through qlrt_task_spawn (ABI unchanged)"
    );
    assert!(
        rendered.contains("declare void @free(ptr)"),
        "the go callable thunk's free needs a module declaration"
    );
}

/// S2：捕获 copy-like 标量的 `move` 闭包在 spawn 点把捕获值复制进闭包环境
/// （E-04），任务 env 仍然只存 16B callable；thunk 结束时释放该环境。
#[test]
fn emits_go_over_move_closure_capturing_scalars_as_callable_task() {
    let rendered = emit(
        r#"
fn main() -> Int {
    let base: Int = 40
    let offset: Int = 2
    let handle = go (move () => base + offset)()
    return handle.join()
}
"#,
    );

    let go_thunk = go_callable_thunk_body(&rendered);
    assert!(
        go_thunk.contains("%closure_code = extractvalue { ptr, ptr } %callable, 0"),
        "thunk should split the callable it loaded from the task env: {go_thunk}"
    );
    assert!(
        go_thunk.contains("call i64 %closure_code(ptr %closure_env)"),
        "captured scalars live in the callable's environment, not the task env: {go_thunk}"
    );
    assert!(
        go_thunk.contains("call void @free(ptr %closure_env)"),
        "thunk should release the closure environment once: {go_thunk}"
    );
    // 任务 env = 16B callable；两个 Int 捕获属于闭包自己的 env。
    assert!(
        rendered.contains("alloca [16 x i8], align 8"),
        "task env should hold only the 16-byte callable: {rendered}"
    );
    assert!(rendered.contains("call ptr @malloc(i64 16)"));
}

/// S2：语句式 `go` 的 callable 调度走 nursery 作用域（`qlrt_scope_spawn`），
/// 与句柄式共用同一个 callable thunk。
#[test]
fn emits_go_statement_over_move_closure_through_scope_spawn() {
    let rendered = emit(
        r#"
fn main() -> Int {
    go (move () => 42)();
    return 42
}
"#,
    );

    let go_thunk = go_callable_thunk_body(&rendered);
    assert!(go_thunk.contains("call i64 %closure_code(ptr %closure_env)"));
    assert!(
        rendered.contains("call ptr @qlrt_scope_spawn(ptr @__go_thunk_go_callable"),
        "statement-form go should attach the task to the enclosing nursery: {rendered}"
    );
}

/// 取模块里第一个 `go` callable thunk 的函数体（`define ... {` 之后到收尾 `}`）。
fn go_callable_thunk_body(rendered: &str) -> String {
    let start = rendered
        .find("define internal void @__go_thunk_go_callable")
        .expect("a go callable thunk should be emitted");
    let body = &rendered[start..];
    let end = body
        .find("\n}\n")
        .expect("the thunk should end with a closing brace");
    body[..end].to_owned()
}
