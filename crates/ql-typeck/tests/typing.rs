mod support;

use support::diagnostic_messages;

#[test]
fn accepts_generic_fixed_array_length_in_function_signatures() {
    let diagnostics = diagnostic_messages(
        r#"
fn first[T, N](values: [T; N]) -> T {
    return values[0]
}

fn main() -> Int {
    return first([1, 2, 3])
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_array_length_generic_as_int_expression() {
    let diagnostics = diagnostic_messages(
        r#"
fn len_array[T, N](values: [T; N]) -> Int {
    return N
}

fn main() -> Int {
    return len_array([1, 2, 3])
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected array length generic value expression to type-check, got {diagnostics:?}"
    );
}

#[test]
fn accepts_repeat_array_literals_with_known_and_generic_lengths() {
    let diagnostics = diagnostic_messages(
        r#"
fn repeat_known(value: Int) -> [Int; 3] {
    return [value; 3]
}

fn repeat_generic[T, N](value: T, source: [T; N]) -> [T; N] {
    return [value; N]
}

fn main() -> Int {
    let known: [Int; 3] = repeat_known(4)
    let generic: [Bool; 2] = repeat_generic(false, [true, false])
    if generic[0] {
        return known[0]
    }
    return known[2]
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected repeat array literals to type-check, got {diagnostics:?}"
    );
}

#[test]
fn reports_repeat_array_literal_length_mismatch() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> [Int; 2] {
    return [1; 3]
}
"#,
    );

    assert!(
        diagnostics.contains(&"array repeat length mismatch: expected `2`, found `3`".to_string()),
        "expected repeat array length mismatch diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn reports_repeat_array_literal_non_length_generic() {
    let diagnostics = diagnostic_messages(
        r#"
fn repeat_bad[T, N](value: T) -> [T; 3] {
    return [value; N]
}
"#,
    );

    assert!(
        diagnostics
            .contains(&"array repeat length `N` must be an array length generic".to_string()),
        "expected non-length generic diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn accepts_const_backed_repeat_array_lengths() {
    let diagnostics = diagnostic_messages(
        r#"
const CAP: Int = 3

fn repeated() -> Int {
    let values: [Int; CAP] = [7; CAP]
    return values[0] + CAP
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected integer-literal `const` to resolve as a repeat array length, got {diagnostics:?}"
    );
}

#[test]
fn reports_non_literal_const_repeat_array_length() {
    let diagnostics = diagnostic_messages(
        r#"
const CAP: Int = 1 + 2

fn repeated() -> Int {
    let values: [Int; 3] = [7; CAP]
    return values[0]
}
"#,
    );

    assert!(
        diagnostics.iter().any(|message| message
            == "array repeat length `CAP` must be an array length generic；这个 `const` 的初值不是整数字面量，长度位置只能直接使用整数字面量或整数字面量 `const`"),
        "expected the non-literal `const` length diagnostic to explain the limit, got {diagnostics:?}"
    );
}

#[test]
fn accepts_discarded_if_statement_branch_values_without_unifying_types() {
    let diagnostics = diagnostic_messages(
        r#"
fn main(flag: Bool) -> String {
    if flag {
        1
    } else {
        "ignored"
    }
    return "ok"
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected discarded if statement branch values to type-check independently, got {diagnostics:?}"
    );
}

#[test]
fn accepts_discarded_if_statement_branch_values_in_loop_bodies() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    var total: Int = 0
    var flag: Bool = true
    while total < 3 {
        if total < 3 {
            total = total + 1
        } else {
            flag = false
        }
    }
    for value in [1, 2, 3] {
        if value > 0 {
            total = total + value
        } else {
            flag = false
        }
    }
    return total
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected loop-body tail `if` statements to type-check like statement-position `if`, got {diagnostics:?}"
    );
}

#[test]
fn reports_value_position_if_branch_type_mismatch() {
    let diagnostics = diagnostic_messages(
        r#"
fn pick(flag: Bool) -> Int {
    let value: Int = if flag { 1 } else { true }
    return value
}
"#,
    );

    assert!(
        diagnostics.iter().any(|message| message
            .starts_with("if branches must produce a consistent type, found `Int` and `Bool`")),
        "expected value-position `if` branches to still require one type, got {diagnostics:?}"
    );
}

#[test]
fn accepts_const_backed_array_lengths_in_type_positions() {
    let diagnostics = diagnostic_messages(
        r#"
const CAP: Int = 4

struct Holder {
    items: [Int; CAP],
}

fn last(values: [Int; CAP]) -> Int {
    return values[CAP - 1]
}

fn main() -> Int {
    let holder: Holder = Holder { items: [1, 2, 3, 4] }
    return last(holder.items)
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected const backed array lengths to resolve in struct fields and signatures, got {diagnostics:?}"
    );
}

#[test]
fn reports_const_backed_array_length_mismatch_in_struct_literal() {
    let diagnostics = diagnostic_messages(
        r#"
const CAP: Int = 4

struct Holder {
    items: [Int; CAP],
}

fn main() -> Int {
    let holder: Holder = Holder { items: [1, 2, 3] }
    return holder.items[0]
}
"#,
    );

    assert!(
        diagnostics.contains(
            &"array literal has length mismatch: expected 4 item(s), found 3".to_string()
        ),
        "expected the folded `const` length to drive array literal checking, got {diagnostics:?}"
    );
}

#[test]
fn reports_undeclared_generic_fixed_array_length_in_function_signatures() {
    let diagnostics = diagnostic_messages(
        r#"
fn first[T](values: [T; N]) -> T {
    return values[0]
}
"#,
    );

    assert!(
        diagnostics.contains(
            &"array length generic `N` must be declared in the function generic parameter list"
                .to_string()
        ),
        "expected undeclared generic array length diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn accepts_direct_closures_for_callable_parameters() {
    let diagnostics = diagnostic_messages(
        r#"
fn apply(f: (Int) -> Int, value: Int) -> Int {
    return f(value)
}

fn main() -> Int {
    return apply((x) => x + 1, 2)
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_block_closures_with_explicit_return_when_callable_return_matches() {
    let diagnostics = diagnostic_messages(
        r#"
fn apply(f: () -> Int) -> Int {
    return f()
}

fn main() -> Int {
    return apply(() => {
        return 1
    })
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn closure_block_returns_are_checked_against_callable_return_type() {
    let diagnostics = diagnostic_messages(
        r#"
fn apply(f: () -> String) -> String {
    return f()
}

fn main() -> Int {
    let value = apply(() => {
        return 1
    })
    return 0
}
"#,
    );

    assert!(
        diagnostics.contains(
            &"return value has type mismatch: expected `String`, found `Int`".to_string()
        ),
        "expected closure return mismatch diagnostic, got {diagnostics:?}"
    );
    assert!(
        !diagnostics.contains(
            &"closure body has type mismatch: expected `String`, found `Void`".to_string()
        ),
        "did not expect fallback closure-body void mismatch, got {diagnostics:?}"
    );
}

#[test]
fn nested_closure_returns_do_not_force_outer_closure_callable_return() {
    let diagnostics = diagnostic_messages(
        r#"
fn apply(f: () -> Int) -> Int {
    return f()
}

fn main() -> Int {
    let value = apply(() => {
        let inner = () => {
            return 1
        }
    })
    return 0
}
"#,
    );

    assert!(
        diagnostics.contains(
            &"call argument has type mismatch: expected `() -> Int`, found `() -> Void`"
                .to_string()
        ),
        "expected outer closure callable mismatch, got {diagnostics:?}"
    );
}

#[test]
fn reports_function_bodies_that_can_fall_through_without_returning() {
    let diagnostics = diagnostic_messages(
        r#"
fn maybe(flag: Bool) -> Int {
    if flag {
        return 1
    }
}
"#,
    );

    assert!(
        diagnostics
            .contains(&"function body has type mismatch: expected `Int`, found `Void`".to_string()),
        "expected missing function return diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn accepts_function_bodies_whose_if_expression_returns_on_all_paths() {
    let diagnostics = diagnostic_messages(
        r#"
fn choose(flag: Bool) -> Int {
    if flag {
        return 1
    } else {
        return 2
    }
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_function_bodies_with_if_true_statements_that_return_on_all_paths() {
    let diagnostics = diagnostic_messages(
        r#"
fn choose() -> Int {
    if true {
        return 1
    }
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_function_bodies_with_if_false_else_paths_that_return_on_all_paths() {
    let diagnostics = diagnostic_messages(
        r#"
fn choose() -> Int {
    if false {
        return 1
    } else {
        return 2
    }
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_if_branches_when_only_one_side_falls_through() {
    let diagnostics = diagnostic_messages(
        r#"
fn choose(flag: Bool) -> Int {
    var value = 1
    if flag {
        value = 2
    } else {
        return 0
    }
    return value
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected non-returning if branch to be ignored for branch value unification, got {diagnostics:?}"
    );
}

#[test]
fn reports_if_false_then_only_bodies_as_non_returning() {
    let diagnostics = diagnostic_messages(
        r#"
fn choose() -> Int {
    if false {
        return 1
    }
}
"#,
    );

    assert!(
        diagnostics
            .contains(&"function body has type mismatch: expected `Int`, found `Void`".to_string()),
        "expected missing function return diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn accepts_function_matches_with_catch_all_returning_on_all_paths() {
    let diagnostics = diagnostic_messages(
        r#"
fn choose(flag: Bool) -> Int {
    match flag {
        true => {
            return 1
        }
        _ => {
            return 2
        }
    }
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_function_matches_with_binding_catch_all_returning_on_all_paths() {
    let diagnostics = diagnostic_messages(
        r#"
fn choose(flag: Bool) -> Int {
    match flag {
        true => {
            return 1
        }
        other => {
            if other {
                return 2
            }
            return 0
        }
    }
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_function_matches_over_bool_when_both_cases_return() {
    let diagnostics = diagnostic_messages(
        r#"
fn choose(flag: Bool) -> Int {
    match flag {
        true => {
            return 1
        }
        false => {
            return 0
        }
    }
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_function_matches_over_int_with_binding_catch_all_returning_on_all_paths() {
    let diagnostics = diagnostic_messages(
        r#"
fn choose(value: Int) -> Int {
    match value {
        1 => {
            return 1
        }
        other => {
            return other
        }
    }
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_function_matches_over_bool_literals_when_reachable_arm_returns() {
    let diagnostics = diagnostic_messages(
        r#"
fn choose() -> Int {
    match true {
        true => {
            return 1
        }
    }
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_function_matches_over_bool_literals_with_literal_guarded_reachable_arm_returns() {
    let diagnostics = diagnostic_messages(
        r#"
fn choose() -> Int {
    match false {
        false if true => {
            return 0
        }
    }
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn reports_function_matches_over_bool_literals_when_no_reachable_arm_returns() {
    let diagnostics = diagnostic_messages(
        r#"
fn choose() -> Int {
    match true {
        false => {
            return 0
        }
    }
}
"#,
    );

    assert!(
        diagnostics
            .contains(&"function body has type mismatch: expected `Int`, found `Void`".to_string()),
        "expected missing function return diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn reports_function_matches_over_bool_literals_when_literal_guard_blocks_only_reachable_arm() {
    let diagnostics = diagnostic_messages(
        r#"
fn choose() -> Int {
    match true {
        true if false => {
            return 1
        }
    }
}
"#,
    );

    assert!(
        diagnostics
            .contains(&"function body has type mismatch: expected `Int`, found `Void`".to_string()),
        "expected missing function return diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn reports_guarded_bool_matches_as_non_exhaustive_for_function_returns() {
    let diagnostics = diagnostic_messages(
        r#"
fn choose(flag: Bool) -> Int {
    match flag {
        true if flag => {
            return 1
        }
        false => {
            return 0
        }
    }
}
"#,
    );

    assert!(
        diagnostics
            .contains(&"function body has type mismatch: expected `Int`, found `Void`".to_string()),
        "expected missing function return diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn accepts_bool_matches_with_literal_true_guards_as_exhaustive_for_function_returns() {
    let diagnostics = diagnostic_messages(
        r#"
fn choose(flag: Bool) -> Int {
    match flag {
        true if true => {
            return 1
        }
        false if true => {
            return 0
        }
    }
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_bool_matches_with_const_bool_guards_as_exhaustive_for_function_returns() {
    let diagnostics = diagnostic_messages(
        r#"
const ENABLE: Bool = true
const DISABLE: Bool = false

fn choose(flag: Bool) -> Int {
    match flag {
        true if DISABLE => {
            return 1
        }
        false if ENABLE => {
            return 0
        }
        other if ENABLE => {
            if other {
                return 2
            }
            return 3
        }
    }
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_bool_matches_with_import_alias_const_bool_guards_as_exhaustive_for_function_returns() {
    let diagnostics = diagnostic_messages(
        r#"
use ENABLE as ON
use DISABLE as OFF

const ENABLE: Bool = true
const DISABLE: Bool = false

fn choose(flag: Bool) -> Int {
    match flag {
        true if OFF => {
            return 1
        }
        false if ON => {
            return 0
        }
        other if ON => {
            if other {
                return 2
            }
            return 3
        }
    }
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_bool_matches_with_const_bool_comparison_guards_as_exhaustive_for_function_returns() {
    let diagnostics = diagnostic_messages(
        r#"
const ENABLE: Bool = true
const DISABLE: Bool = false

fn choose(flag: Bool) -> Int {
    match flag {
        true if DISABLE == true => {
            return 1
        }
        false if ENABLE == true => {
            return 0
        }
        other if ENABLE != false => {
            if other {
                return 2
            }
            return 3
        }
    }
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_bool_matches_with_const_int_comparison_guards_as_exhaustive_for_function_returns() {
    let diagnostics = diagnostic_messages(
        r#"
use LIMIT as TOP

const LIMIT: Int = 2
const BASE: Int = 1

fn choose(flag: Bool) -> Int {
    match flag {
        true if TOP > BASE => {
            return 1
        }
        false if BASE == 1 => {
            return 0
        }
        other if LIMIT != BASE => {
            if other {
                return 2
            }
            return 3
        }
    }
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_bool_matches_with_const_projected_int_comparison_guards_as_exhaustive() {
    let diagnostics = diagnostic_messages(
        r#"
struct Slot {
    value: Int,
}

struct State {
    slot: Slot,
    pair: (Int, Int),
    limits: [Int; 2],
}

const STATE: State = State {
    slot: Slot { value: 2 },
    pair: (0, 2),
    limits: [1, 4],
}

fn choose(flag: Bool) -> Int {
    match flag {
        true if STATE.pair[1] == STATE.slot.value => {
            return 1
        }
        false if STATE.limits[0] < STATE.slot.value => {
            return 0
        }
        other if STATE.slot.value >= STATE.pair[1] => {
            if other {
                return 2
            }
            return 3
        }
    }
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_bool_matches_with_alias_const_projected_int_comparison_guards_as_exhaustive() {
    let diagnostics = diagnostic_messages(
        r#"
use STATE as CURRENT

struct Slot {
    value: Int,
}

struct State {
    slot: Slot,
    pair: (Int, Int),
    limits: [Int; 2],
}

const STATE: State = State {
    slot: Slot { value: 2 },
    pair: (0, 2),
    limits: [1, 4],
}

fn choose(flag: Bool) -> Int {
    match flag {
        true if CURRENT.pair[1] == CURRENT.slot.value => {
            return 1
        }
        false if CURRENT.limits[0] < CURRENT.slot.value => {
            return 0
        }
        other if CURRENT.slot.value >= CURRENT.pair[1] => {
            if other {
                return 2
            }
            return 3
        }
    }
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_bool_matches_with_negated_bool_guards_as_exhaustive() {
    let diagnostics = diagnostic_messages(
        r#"
struct Flags {
    ready: Bool,
}

fn choose(flag: Bool, flags: Flags, gate: Bool) -> Int {
    let closed = !flags.ready
    match flag {
        true if !flags.ready => {
            return 1
        }
        false if !gate => {
            return 0
        }
        other if !(other == closed) => {
            if other {
                return 2
            }
            return 3
        }
        _ => {
            return 4
        }
    }
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_guarded_catch_all_matches_with_literal_true_guards_as_exhaustive() {
    let diagnostics = diagnostic_messages(
        r#"
fn choose(flag: Bool) -> Int {
    match flag {
        true if flag => {
            return 1
        }
        _ if true => {
            return 0
        }
    }
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn reports_guarded_catch_all_matches_with_literal_false_guards_as_non_exhaustive() {
    let diagnostics = diagnostic_messages(
        r#"
fn choose(flag: Bool) -> Int {
    match flag {
        true => {
            return 1
        }
        _ if false => {
            return 0
        }
    }
}
"#,
    );

    assert!(
        diagnostics
            .contains(&"function body has type mismatch: expected `Int`, found `Void`".to_string()),
        "expected missing function return diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn accepts_function_matches_over_enum_when_all_variants_return() {
    let diagnostics = diagnostic_messages(
        r#"
enum Command {
    Quit,
    Value(Int),
    Config {
        retries: Int,
    },
}

fn run(command: Command) -> Int {
    match command {
        Command.Quit => {
            return 0
        }
        Command.Value(value) => {
            return value
        }
        Command.Config { retries } => {
            return retries
        }
    }
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_function_matches_over_enum_with_literal_true_guards_as_exhaustive() {
    let diagnostics = diagnostic_messages(
        r#"
enum Command {
    Quit,
    Value(Int),
}

fn run(command: Command) -> Int {
    match command {
        Command.Quit if true => {
            return 0
        }
        Command.Value(value) if true => {
            return value
        }
    }
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_function_matches_over_import_aliased_enum_when_all_variants_return() {
    let diagnostics = diagnostic_messages(
        r#"
use Command as Cmd

enum Command {
    Quit,
    Value(Int),
}

fn run(command: Command) -> Int {
    match command {
        Cmd.Quit => {
            return 0
        }
        Cmd.Value(value) => {
            return value
        }
    }
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_closure_bodies_whose_bool_match_returns_on_all_paths() {
    let diagnostics = diagnostic_messages(
        r#"
fn apply(f: (Bool) -> Int, flag: Bool) -> Int {
    return f(flag)
}

fn main() -> Int {
    return apply((flag) => match flag {
        true => {
            return 1
        }
        false => {
            return 0
        }
    }, true)
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_function_bodies_with_loop_statements_that_return_on_all_paths() {
    let diagnostics = diagnostic_messages(
        r#"
fn run() -> Int {
    loop {
        return 1
    }
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_function_bodies_with_while_true_statements_that_return_on_all_paths() {
    let diagnostics = diagnostic_messages(
        r#"
fn run() -> Int {
    while true {
        return 1
    }
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn reports_loop_bodies_with_break_before_return_as_non_returning() {
    let diagnostics = diagnostic_messages(
        r#"
fn run() -> Int {
    loop {
        break
        return 1
    }
}
"#,
    );

    assert!(
        diagnostics
            .contains(&"function body has type mismatch: expected `Int`, found `Void`".to_string()),
        "expected missing function return diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn reports_while_true_bodies_with_break_before_return_as_non_returning() {
    let diagnostics = diagnostic_messages(
        r#"
fn run() -> Int {
    while true {
        break
        return 1
    }
}
"#,
    );

    assert!(
        diagnostics
            .contains(&"function body has type mismatch: expected `Int`, found `Void`".to_string()),
        "expected missing function return diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn reports_returns_after_non_breaking_loops_as_non_returning() {
    let diagnostics = diagnostic_messages(
        r#"
fn run() -> Int {
    loop {
    }
    return 1
}
"#,
    );

    assert!(
        diagnostics
            .contains(&"function body has type mismatch: expected `Int`, found `Void`".to_string()),
        "expected unreachable trailing return to stay outside guaranteed-return analysis, got {diagnostics:?}"
    );
}

#[test]
fn reports_returns_after_non_breaking_while_true_loops_as_non_returning() {
    let diagnostics = diagnostic_messages(
        r#"
fn run() -> Int {
    while true {
    }
    return 1
}
"#,
    );

    assert!(
        diagnostics
            .contains(&"function body has type mismatch: expected `Int`, found `Void`".to_string()),
        "expected unreachable trailing return to stay outside guaranteed-return analysis, got {diagnostics:?}"
    );
}

#[test]
fn reports_while_false_bodies_as_non_returning() {
    let diagnostics = diagnostic_messages(
        r#"
fn run() -> Int {
    while false {
        return 1
    }
}
"#,
    );

    assert!(
        diagnostics
            .contains(&"function body has type mismatch: expected `Int`, found `Void`".to_string()),
        "expected while-false body to stay outside guaranteed-return analysis, got {diagnostics:?}"
    );
}

#[test]
fn accepts_closure_bodies_with_loop_statements_that_return_on_all_paths() {
    let diagnostics = diagnostic_messages(
        r#"
fn apply(f: () -> Int) -> Int {
    return f()
}

fn main() -> Int {
    return apply(() => {
        loop {
            return 1
        }
    })
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_closure_bodies_with_while_true_statements_that_return_on_all_paths() {
    let diagnostics = diagnostic_messages(
        r#"
fn apply(f: () -> Int) -> Int {
    return f()
}

fn main() -> Int {
    return apply(() => {
        while true {
            return 1
        }
    })
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn reports_closure_bodies_that_can_fall_through_without_returning() {
    let diagnostics = diagnostic_messages(
        r#"
fn apply(f: (Bool) -> Int, flag: Bool) -> Int {
    return f(flag)
}

fn main() -> Int {
    let value = apply((flag) => {
        if flag {
            return 1
        }
    }, true)
    return 0
}
"#,
    );

    assert!(
        diagnostics
            .contains(&"closure body has type mismatch: expected `Int`, found `Void`".to_string()),
        "expected missing closure return diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn accepts_closure_bodies_whose_if_expression_returns_on_all_paths() {
    let diagnostics = diagnostic_messages(
        r#"
fn apply(f: (Bool) -> Int, flag: Bool) -> Int {
    return f(flag)
}

fn main() -> Int {
    return apply((flag) => if flag {
        return 1
    } else {
        return 2
    }, true)
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_closure_bodies_with_bool_literal_matches_when_reachable_arm_returns() {
    let diagnostics = diagnostic_messages(
        r#"
fn apply(f: () -> Int) -> Int {
    return f()
}

fn main() -> Int {
    return apply(() => match true {
        true => {
            return 1
        }
    })
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_closure_bodies_with_if_true_statements_that_return_on_all_paths() {
    let diagnostics = diagnostic_messages(
        r#"
fn apply(f: () -> Int) -> Int {
    return f()
}

fn main() -> Int {
    return apply(() => if true {
        return 1
    })
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_tuple_multi_return_destructuring() {
    let diagnostics = diagnostic_messages(
        r#"
fn div_rem(left: Int, right: Int) -> (Int, Int) {
    return (left / right, left % right)
}

fn main() -> Int {
    let (q, r) = div_rem(10, 3)
    return q + r
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_struct_literals_that_use_default_fields() {
    let diagnostics = diagnostic_messages(
        r#"
struct User {
    name: String,
    age: Int = 0,
}

fn make(name: String) -> User {
    return User { name }
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn reports_return_type_mismatches() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    return "oops"
}
"#,
    );

    assert!(
        diagnostics.contains(
            &"return value has type mismatch: expected `Int`, found `String`".to_string()
        )
    );
}

#[test]
fn reports_non_bool_conditions() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    while 1 {
        break
    }
    return 0
}
"#,
    );

    assert!(
        diagnostics.contains(&"while condition must have type `Bool`, found `Int`".to_string())
    );
}

#[test]
fn accepts_short_circuit_bool_expressions() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let left = true
    let right = false
    let both = left && right
    let either = left || right

    if both || either {
        return 1
    }

    while both && either {
        return 2
    }

    return 0
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn reports_non_bool_logical_operands() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let broken = 1 && true
    if broken {
        return 1
    }
    return 0
}
"#,
    );

    assert!(
        diagnostics.contains(
            &"logical operator `&&` expects `Bool` operands, found `Int` and `Bool`".to_string()
        ),
        "expected logical-operand diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn reports_break_and_continue_outside_loops() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    break
    continue
    return 0
}
"#,
    );

    assert!(
        diagnostics.contains(&"`break` is only allowed inside loop bodies".to_string()),
        "expected break-outside-loop diagnostic, got {diagnostics:?}"
    );
    assert!(
        diagnostics.contains(&"`continue` is only allowed inside loop bodies".to_string()),
        "expected continue-outside-loop diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn allows_break_and_continue_inside_loop_bodies() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    loop {
        break
    }

    while true {
        continue
    }

    for value in [1, 2, 3] {
        break
    }

    for value in (4, 5, 6) {
        break
    }

    return 0
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn closures_do_not_inherit_loop_control_contexts() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    loop {
        let stop = () => {
            break
        }
        let skip = () => {
            continue
        }
        break
    }
    return 0
}
"#,
    );

    assert!(
        diagnostics.contains(&"`break` is only allowed inside loop bodies".to_string()),
        "expected closure break diagnostic, got {diagnostics:?}"
    );
    assert!(
        diagnostics.contains(&"`continue` is only allowed inside loop bodies".to_string()),
        "expected closure continue diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn reports_tuple_pattern_arity_mismatches() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let (left, right, extra) = (1, 2)
    return left + right
}
"#,
    );

    assert!(diagnostics.contains(&"tuple pattern expects 3 item(s), found 2".to_string()));
}

#[test]
fn reports_tuple_pattern_type_mismatches() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let (left, right) = 1
    return 0
}
"#,
    );

    assert!(diagnostics.contains(&"tuple pattern requires a tuple value, found `Int`".to_string()));
}

#[test]
fn reports_call_arity_mismatches() {
    let diagnostics = diagnostic_messages(
        r#"
fn add(left: Int, right: Int) -> Int {
    return left + right
}

fn main() -> Int {
    return add(1)
}
"#,
    );

    assert!(diagnostics.contains(&"expected 2 argument(s), found 1".to_string()));
}

#[test]
fn reports_call_argument_type_mismatches() {
    let diagnostics = diagnostic_messages(
        r#"
fn add(left: Int, right: Int) -> Int {
    return left + right
}

fn main() -> Int {
    return add(1, "x")
}
"#,
    );

    assert!(
        diagnostics.contains(
            &"call argument has type mismatch: expected `Int`, found `String`".to_string()
        )
    );
}

#[test]
fn reports_call_argument_type_mismatches_through_const_callable_values() {
    let diagnostics = diagnostic_messages(
        r#"
const APPLY: (Int) -> Int = (value) => value + 1

fn main() -> Int {
    return APPLY("x")
}
"#,
    );

    assert!(
        diagnostics.contains(
            &"call argument has type mismatch: expected `Int`, found `String`".to_string()
        )
    );
}

#[test]
fn reports_call_argument_type_mismatches_through_imported_function_aliases() {
    let diagnostics = diagnostic_messages(
        r#"
use add as plus

fn add(left: Int, right: Int) -> Int {
    return left + right
}

fn main() -> Int {
    return plus(1, "x")
}
"#,
    );

    assert!(
        diagnostics.contains(
            &"call argument has type mismatch: expected `Int`, found `String`".to_string()
        )
    );
}

#[test]
fn reports_named_call_argument_type_mismatches_through_imported_function_aliases() {
    let diagnostics = diagnostic_messages(
        r#"
use add as plus

fn add(left: Int, right: Int) -> Int {
    return left + right
}

fn main() -> Int {
    return plus(left: 1, right: true)
}
"#,
    );

    assert!(diagnostics.contains(
        &"named call argument has type mismatch: expected `Int`, found `Bool`".to_string()
    ));
}

#[test]
fn reports_call_argument_type_mismatches_through_imported_const_callable_aliases() {
    let diagnostics = diagnostic_messages(
        r#"
use APPLY as run

const APPLY: (Int) -> Int = (value) => value + 1

fn main() -> Int {
    return run("x")
}
"#,
    );

    assert!(
        diagnostics.contains(
            &"call argument has type mismatch: expected `Int`, found `String`".to_string()
        )
    );
}

#[test]
fn reports_call_argument_type_mismatches_for_extern_block_functions() {
    let diagnostics = diagnostic_messages(
        r#"
extern "c" {
    fn q_add(left: Int, right: Int) -> Int
}

fn main() -> Int {
    return q_add(true, 2)
}
"#,
    );

    assert!(
        diagnostics
            .contains(&"call argument has type mismatch: expected `Int`, found `Bool`".to_string())
    );
}

#[test]
fn reports_non_callable_values() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let value = 1
    return value()
}
"#,
    );

    assert!(diagnostics.contains(&"cannot call value of type `Int`".to_string()));
}

#[test]
fn reports_non_callable_import_alias_values() {
    let diagnostics = diagnostic_messages(
        r#"
use VALUE as current

const VALUE: Int = 1

fn main() -> Int {
    return current()
}
"#,
    );

    assert!(diagnostics.contains(&"cannot call value of type `Int`".to_string()));
}

#[test]
fn reports_invalid_member_access_on_non_item_values() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let value = 1
    value.name
    return 0
}
"#,
    );

    assert!(diagnostics.contains(&"unknown member `name` on type `Int`".to_string()));
}

#[test]
fn invalid_member_receivers_do_not_reuse_root_function_signatures_for_calls() {
    let diagnostics = diagnostic_messages(
        r#"
use ping as Op

fn ping(value: Int) -> Int {
    return value
}

fn main() -> Int {
    let direct = ping.scope(true)
    let alias = Op.scope(true)
    return 0
}
"#,
    );

    assert_eq!(
        diagnostics
            .iter()
            .filter(|message| {
                message == &&"unknown member `scope` on type `(Int) -> Int`".to_string()
            })
            .count(),
        2,
        "expected both invalid member receivers to be diagnosed, got {diagnostics:?}"
    );
    assert!(
        !diagnostics
            .iter()
            .any(|message| message.contains("call argument has type mismatch")),
        "invalid member receivers should not reuse root function signatures for deeper path calls, got {diagnostics:?}"
    );
}

#[test]
fn reports_invalid_index_access_on_non_indexable_values() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let value = 1
    value[0]
    return 0
}
"#,
    );

    assert!(
        diagnostics.contains(
            &"indexing is not supported on type `Int`; only arrays and tuples are indexable"
                .to_string()
        )
    );
}

#[test]
fn accepts_array_literals_and_array_indexing() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let values = [1, 2, 3]
    return values[0] + values[1]
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_string_indexing_as_int_bytes() {
    let diagnostics = diagnostic_messages(
        r#"
fn first(text: String) -> Int {
    return text[0]
}

fn main() -> Int {
    let text = "abc"
    let head: Int = text[0]
    let tail: Int = first(text)
    return head + tail
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn reports_string_index_with_non_int_index() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let text = "abc"
    return text[true]
}
"#,
    );

    assert!(
        diagnostics.contains(&"string index must have type `Int`, found `Bool`".to_string()),
        "expected the string index diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn reports_negative_string_index() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let text = "abc"
    return text[-1]
}
"#,
    );

    assert!(
        diagnostics.contains(&"string index `-1` is negative".to_string()),
        "expected the negative string index diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn accepts_iterating_a_string_as_int_bytes() {
    let diagnostics = diagnostic_messages(
        r#"
fn sum_bytes(text: String) -> Int {
    var total = 0
    for byte in text {
        let value: Int = byte
        total = total + value
    }
    return total
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn reports_iterating_a_non_iterable_value() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    for value in 1 {
        return value
    }
    return 0
}
"#,
    );

    assert!(
        diagnostics.contains(&"cannot iterate over a value of type `Int`".to_string()),
        "expected the iteration diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn reports_iterating_a_heterogeneous_tuple() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let pair = (1, true)
    for value in pair {
        let count: Int = 1
    }
    return 0
}
"#,
    );

    assert!(
        diagnostics.contains(&"cannot iterate over a value of type `(Int, Bool)`".to_string()),
        "expected the iteration diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn accepts_assignment_to_mutable_bindings() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    var (left, right) = (1, 2)
    left = right
    return left
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_assignment_to_mutable_receiver_self() {
    let diagnostics = diagnostic_messages(
        r#"
struct Counter {
    value: Int,
}

impl Counter {
    fn replace(var self, next: Counter) -> Counter {
        self = next
        return self
    }
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn reports_assignment_to_immutable_local_bindings() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let value = 1
    value = 2
    return value
}
"#,
    );

    assert!(
        diagnostics.contains(
            &"cannot assign to immutable local `value`; declare it with `var`".to_string()
        )
    );
}

#[test]
fn reports_assignment_to_immutable_parameters() {
    let diagnostics = diagnostic_messages(
        r#"
fn main(value: Int) -> Int {
    value = 2
    return value
}
"#,
    );

    assert!(diagnostics.contains(&"cannot assign to immutable parameter `value`".to_string()));
}

#[test]
fn reports_assignment_to_immutable_receiver_self() {
    let diagnostics = diagnostic_messages(
        r#"
struct Counter {
    value: Int,
}

impl Counter {
    fn replace(self, next: Counter) -> Counter {
        self = next
        return self
    }
}
"#,
    );

    assert!(
        diagnostics
            .contains(&"cannot assign to immutable receiver `self`; use `var self`".to_string())
    );
}

#[test]
fn accepts_var_self_receiver_on_mutable_binding() {
    let diagnostics = diagnostic_messages(
        r#"
struct Bag {
    total: Int,
}

impl Bag {
    fn bump(var self, amount: Int) -> Int {
        self.total = self.total + amount
        return self.total
    }
}

fn main() -> Int {
    var bag = Bag { total: 1 }
    return bag.bump(40)
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_var_self_receiver_through_mutable_member_and_element_places() {
    let diagnostics = diagnostic_messages(
        r#"
struct Bag {
    total: Int,
}

struct Holder {
    bag: Bag,
}

impl Bag {
    fn bump(var self, amount: Int) -> Int {
        self.total = self.total + amount
        return self.total
    }
}

fn main() -> Int {
    var holder = Holder { bag: Bag { total: 1 } }
    var items = [Bag { total: 1 }]
    let first = holder.bag.bump(40)
    let second = items[0].bump(40)
    return first + second
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn reports_var_self_receiver_on_immutable_binding() {
    let diagnostics = diagnostic_messages(
        r#"
struct Bag {
    total: Int,
}

impl Bag {
    fn bump(var self, amount: Int) -> Int {
        self.total = self.total + amount
        return self.total
    }
}

fn main() -> Int {
    let bag = Bag { total: 1 }
    return bag.bump(40)
}
"#,
    );

    assert!(
        diagnostics
            .iter()
            .any(|message| message
                == "cannot call a `var self` method through immutable binding `bag`; declare it with `var`"),
        "expected an immutable receiver diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn accepts_ref_mut_self_receiver_as_a_var_self_spelling() {
    let diagnostics = diagnostic_messages(
        r#"
struct Bag {
    total: Int,
}

impl Bag {
    fn bump(&mut self, amount: Int) -> Int {
        self.total = self.total + amount
        return self.total
    }
}

fn main() -> Int {
    var bag = Bag { total: 1 }
    return bag.bump(40)
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn reports_ref_mut_self_receiver_on_immutable_binding() {
    let diagnostics = diagnostic_messages(
        r#"
struct Bag {
    total: Int,
}

impl Bag {
    fn bump(&mut self, amount: Int) -> Int {
        self.total = self.total + amount
        return self.total
    }
}

fn main() -> Int {
    let bag = Bag { total: 1 }
    return bag.bump(40)
}
"#,
    );

    assert!(
        diagnostics
            .iter()
            .any(|message| message
                == "cannot call a `var self` method through immutable binding `bag`; declare it with `var`"),
        "expected an immutable receiver diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn accepts_ref_self_receiver_through_an_immutable_binding() {
    let diagnostics = diagnostic_messages(
        r#"
struct Bag {
    total: Int,
}

impl Bag {
    fn peek(&self) -> Int {
        return self.total
    }
}

fn main() -> Int {
    let bag = Bag { total: 1 }
    return bag.peek()
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_ref_self_receiver_on_a_temporary_value() {
    let diagnostics = diagnostic_messages(
        r#"
struct Bag {
    total: Int,
}

impl Bag {
    fn peek(&self) -> Int {
        return self.total
    }
}

fn make_bag() -> Bag {
    return Bag { total: 1 }
}

fn main() -> Int {
    return make_bag().peek()
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "a `&self` receiver only reads, so a temporary value may call it, got {diagnostics:?}"
    );
}

#[test]
fn reports_ref_self_receiver_write_through_self() {
    let diagnostics = diagnostic_messages(
        r#"
struct Bag {
    total: Int,
}

impl Bag {
    fn set(&self, amount: Int) {
        self.total = amount
    }
}

fn main() {
    let bag = Bag { total: 1 }
    bag.set(2)
}
"#,
    );

    assert!(
        diagnostics
            .iter()
            .any(|message| message.starts_with("cannot assign to immutable receiver `self`")),
        "expected an immutable receiver diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn reports_var_self_receiver_on_temporary_value() {
    let diagnostics = diagnostic_messages(
        r#"
struct Bag {
    total: Int,
}

impl Bag {
    fn bump(var self, amount: Int) -> Int {
        self.total = self.total + amount
        return self.total
    }
}

fn make_bag() -> Bag {
    return Bag { total: 1 }
}

fn main() -> Int {
    return make_bag().bump(40)
}
"#,
    );

    assert!(
        diagnostics.iter().any(|message| message
            == "cannot call a `var self` method on a temporary value; bind it to a mutable variable first"),
        "expected a temporary receiver diagnostic, got {diagnostics:?}"
    );
}
#[test]
fn reports_assignment_to_top_level_values() {
    let diagnostics = diagnostic_messages(
        r#"
const limit: Int = 1

fn main() -> Int {
    limit = 2;
    return limit
}
"#,
    );

    assert!(diagnostics.contains(&"cannot assign to constant `limit`".to_string()));
}

#[test]
fn accepts_assignment_to_a_scalar_static_with_storage() {
    let diagnostics = diagnostic_messages(
        r#"
static total: Int = 0
static ready: Bool = false

fn main() -> Int {
    total = 3;
    ready = true;
    return total
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "a scalar static with a constant initializer owns storage, got {diagnostics:?}"
    );
}

#[test]
fn reports_assignment_to_a_static_without_storage() {
    let diagnostics = diagnostic_messages(
        r#"
fn seed() -> Int {
    return 1
}

static totals: [Int; 2] = [1, 2]
static seeded: Int = seed()

fn main() -> Int {
    totals = [3, 4];
    seeded = 5;
    return totals[0]
}
"#,
    );

    assert!(
        diagnostics
            .iter()
            .filter(|message| message.starts_with("cannot assign to static `totals`"))
            .count()
            == 1,
        "an aggregate static has no storage, got {diagnostics:?}"
    );
    assert!(
        diagnostics
            .iter()
            .filter(|message| message.starts_with("cannot assign to static `seeded`"))
            .count()
            == 1,
        "a static with a non-constant initializer has no storage, got {diagnostics:?}"
    );
}

#[test]
fn reports_assignment_to_functions() {
    let diagnostics = diagnostic_messages(
        r#"
fn add(left: Int, right: Int) -> Int {
    return left + right
}

fn main() -> Int {
    add = add
    return add(1, 2)
}
"#,
    );

    assert!(diagnostics.contains(&"cannot assign to function `add`".to_string()));
}

#[test]
fn reports_assignment_to_imported_bindings() {
    let diagnostics = diagnostic_messages(
        r#"
use source_value as source

const source_value: Int = 1

fn main() -> Int {
    source = 2
    return source_value
}
"#,
    );

    assert!(diagnostics.contains(&"cannot assign to imported binding `source`".to_string()));
}

#[test]
fn accepts_member_assignment_targets_on_mutable_locals() {
    let diagnostics = diagnostic_messages(
        r#"
struct Counter {
    value: Int,
}

fn main() -> Int {
    var counter = Counter { value: 1 }
    counter.value = 2
    return counter.value
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected mutable member assignment to type-check, got {diagnostics:?}"
    );
}

#[test]
fn accepts_tuple_index_assignment_targets_on_mutable_locals() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    var pair = (1, 2)
    pair[0] = 4
    return pair[0]
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected mutable tuple-index assignment to type-check, got {diagnostics:?}"
    );
}

#[test]
fn accepts_fixed_array_literal_index_assignment_targets_on_mutable_locals() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    var values = [1, 2, 3]
    values[0] = 4
    return values[0]
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected mutable fixed-array literal-index assignment to type-check, got {diagnostics:?}"
    );
}

#[test]
fn accepts_nested_call_root_projected_assignment_targets() {
    let diagnostics = diagnostic_messages(
        r#"
struct Pair {
    value: Int,
    values: [Int; 2],
}

struct Holder {
    pair: Pair,
}

struct Env {
    holder: Holder,
}

fn make_env() -> Env {
    return Env { holder: Holder { pair: Pair { value: 1, values: [2, 3] } } }
}

fn main() -> Int {
    let first = make_env().holder.pair.value = 4
    let second = make_env().holder.pair.values[1] = 9
    return first + second
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected nested call-root projected assignment to type-check, got {diagnostics:?}"
    );
}

#[test]
fn accepts_foldable_const_backed_and_local_alias_tuple_assignment_targets() {
    let diagnostics = diagnostic_messages(
        r#"
use INDEXES as ALIAS

struct Slots {
    left: Int,
    right: Int,
}

const BASE: Int = 0
const NEXT: Int = BASE + 1
const INDEXES: Slots = Slots { left: BASE, right: NEXT }
static EDGE: Int = NEXT

fn main() -> Int {
    var pair = (1, 2)
    let left = ALIAS.left + 0
    let right = EDGE - 0
    let first = pair[left] = 7
    let second = pair[right] = first + 2
    return pair[NEXT - 1] + second
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected foldable const-backed and direct immutable-local tuple read/write indexing to type-check, got {diagnostics:?}"
    );
}

#[test]
fn accepts_dynamic_array_index_assignment_targets_on_non_task_arrays() {
    let diagnostics = diagnostic_messages(
        r#"
fn main(index: Int) -> Int {
    var values = [1, 2, 3]
    values[index] = 4
    return values[index]
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected mutable dynamic array-index assignment on non-task elements to type-check, got {diagnostics:?}"
    );
}

#[test]
fn accepts_nested_dynamic_array_index_assignment_targets_on_non_task_arrays() {
    let diagnostics = diagnostic_messages(
        r#"
fn main(row: Int, col: Int) -> Int {
    var matrix = [[1, 2, 3], [4, 5, 6]]
    matrix[row][col] = 9
    return matrix[row][col]
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected mutable nested dynamic array-index assignment on non-task elements to type-check, got {diagnostics:?}"
    );
}

#[test]
fn accepts_declared_array_types_in_function_signatures() {
    let diagnostics = diagnostic_messages(
        r#"
fn take_first(values: [Int; 3]) -> Int {
    return values[0]
}

fn main() -> Int {
    return take_first([1, 2, 3])
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_tuple_indexing_with_integer_literals() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let pair = (1, "ql")
    let first = pair[0]
    return first
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_tuple_indexing_with_hexadecimal_integer_literals() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let pair = (1, 2)
    let second = pair[0x1]
    return second
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn reports_array_literal_item_type_mismatches() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let values = [1, "x"]
    return 0
}
"#,
    );

    assert!(diagnostics.contains(
        &"array literal item has type mismatch: expected `Int`, found `String`".to_string()
    ));
}

#[test]
fn reports_array_literal_item_type_mismatches_against_declared_array_types() {
    let diagnostics = diagnostic_messages(
        r#"
fn take(values: [Int; 2]) -> Int {
    return values[0]
}

fn main() -> Int {
    return take(["x", "y"])
}
"#,
    );

    assert!(diagnostics.contains(
        &"array literal item has type mismatch: expected `Int`, found `String`".to_string()
    ));
}

#[test]
fn reports_declared_array_length_mismatches() {
    let diagnostics = diagnostic_messages(
        r#"
fn take_first(values: [Int; 3]) -> Int {
    return values[0]
}

fn main() -> Int {
    return take_first([1, 2])
}
"#,
    );

    assert!(diagnostics.contains(
        &"call argument has type mismatch: expected `[Int; 3]`, found `[Int; 2]`".to_string()
    ));
}

#[test]
fn reports_non_int_array_indices() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let values = [1, 2, 3]
    return values["x"]
}
"#,
    );

    assert!(diagnostics.contains(&"array index must have type `Int`, found `String`".to_string()));
}

#[test]
fn reports_array_index_out_of_bounds() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let values: [Int; 3] = [1, 2, 3]
    return values[7]
}
"#,
    );

    assert!(
        diagnostics.contains(&"array index `7` is out of bounds for array of length 3".to_string())
    );
}

#[test]
fn reports_array_index_at_the_declared_length() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let values: [Int; 3] = [1, 2, 3]
    return values[3]
}
"#,
    );

    assert!(
        diagnostics.contains(&"array index `3` is out of bounds for array of length 3".to_string())
    );
}

#[test]
fn reports_negative_array_index_out_of_bounds() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let values: [Int; 3] = [1, 2, 3]
    return values[0 - 1]
}
"#,
    );

    assert!(
        diagnostics
            .contains(&"array index `-1` is out of bounds for array of length 3".to_string())
    );
}

#[test]
fn keeps_dynamic_and_generic_length_array_indexing_deferred() {
    let diagnostics = diagnostic_messages(
        r#"
fn first[T, N](values: [T; N]) -> T {
    return values[0]
}

fn main(index: Int) -> Int {
    let values: [Int; 3] = [1, 2, 3]
    return values[index] + first(values)
}
"#,
    );

    assert!(
        diagnostics
            .iter()
            .all(|diagnostic| !diagnostic.contains("is out of bounds")),
        "dynamic and generic length array indexing should not report bounds, got {diagnostics:?}"
    );
}

#[test]
fn reports_tuple_index_out_of_bounds() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let pair = (1, 2)
    return pair[2]
}
"#,
    );

    assert!(
        diagnostics.contains(&"tuple index `2` is out of bounds for tuple of length 2".to_string())
    );
}

#[test]
fn keeps_dynamic_tuple_indexing_deferred() {
    let diagnostics = diagnostic_messages(
        r#"
fn main(index: Int) -> Int {
    let pair = (1, 2)
    pair[index]
    return 0
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "dynamic tuple indexing should stay deferred for now, got {diagnostics:?}"
    );
}

#[test]
fn accepts_branch_selected_const_tuple_assignment_indices() {
    let diagnostics = diagnostic_messages(
        r#"
use INDEXES as ALIAS

struct Slots {
    left: Int,
    right: Int,
}

const BASE: Int = 0
const NEXT: Int = BASE + 1
const INDEXES: Slots = Slots { left: BASE, right: NEXT }
static EDGE: Int = NEXT
const PICKED: Slots = if NEXT == 1 {
    ALIAS
} else {
    Slots { left: EDGE, right: BASE }
}
static SELECTED_RIGHT: Int = match NEXT {
    1 if PICKED.right == 1 => PICKED.right,
    _ => BASE,
}

fn main() -> Int {
    var pair = (1, 2)
    let left = PICKED.left + 0
    let right = SELECTED_RIGHT - 0
    let first = pair[left] = 7
    let second = pair[right] = first + 6
    return pair[SELECTED_RIGHT - 1] + second
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "branch-selected const tuple assignment indices should be accepted, got {diagnostics:?}"
    );
}

#[test]
fn reports_unknown_struct_members() {
    let diagnostics = diagnostic_messages(
        r#"
struct User {
    name: String,
}

fn main() -> Int {
    let user = User { name: "ql" }
    user.age
    return 0
}
"#,
    );

    assert!(diagnostics.contains(&"unknown member `age` on type `User`".to_string()));
}

#[test]
fn reports_ambiguous_impl_method_selection() {
    let diagnostics = diagnostic_messages(
        r#"
struct Counter {
    value: Int,
}

impl Counter {
    fn ping(self) -> Int {
        return self.value
    }
}

impl Counter {
    fn ping(self, delta: Int) -> Int {
        return self.value + delta
    }
}

fn main(counter: Counter) -> Int {
    return counter.ping()
}
"#,
    );

    assert!(diagnostics.contains(
        &"ambiguous method `ping` on type `Counter`; multiple matching methods found".to_string()
    ));
    assert!(
        !diagnostics
            .iter()
            .any(|message| message.contains("cannot call value of type"))
    );
}

#[test]
fn reports_ambiguous_extend_method_selection() {
    let diagnostics = diagnostic_messages(
        r#"
struct Counter {
    value: Int,
}

extend Counter {
    fn ping(self) -> Int {
        return self.value
    }
}

extend Counter {
    fn ping(self, delta: Int) -> Int {
        return self.value + delta
    }
}

fn main(counter: Counter) -> Int {
    return counter.ping()
}
"#,
    );

    assert!(diagnostics.contains(
        &"ambiguous method `ping` on type `Counter`; multiple matching methods found".to_string()
    ));
    assert!(
        !diagnostics
            .iter()
            .any(|message| message.contains("cannot call value of type"))
    );
}

#[test]
fn accepts_method_selection_without_field_false_positives() {
    let diagnostics = diagnostic_messages(
        r#"
struct Counter {
    value: Int,
}

impl Counter {
    fn get(self) -> Int {
        return self.value
    }

    fn next(self) -> Int {
        return self.get()
    }
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn reports_method_call_argument_type_mismatches_for_unique_member_selection() {
    let diagnostics = diagnostic_messages(
        r#"
struct Counter {
    value: Int,
}

impl Counter {
    fn add(self, delta: Int) -> Int {
        return self.value + delta
    }
}

fn main() -> Int {
    let counter = Counter { value: 1 }
    return counter.add(true)
}
"#,
    );

    assert!(
        diagnostics
            .contains(&"call argument has type mismatch: expected `Int`, found `Bool`".to_string())
    );
}

#[test]
fn prefers_impl_methods_over_extend_candidates() {
    let diagnostics = diagnostic_messages(
        r#"
struct Counter {
    value: Int,
}

impl Counter {
    fn read(self, delta: Int) -> Int {
        return self.value + delta
    }
}

extend Counter {
    fn read(self) -> Int {
        return self.value
    }
}

fn main() -> Int {
    let counter = Counter { value: 1 }
    return counter.read(true)
}
"#,
    );

    assert!(
        diagnostics
            .contains(&"call argument has type mismatch: expected `Int`, found `Bool`".to_string()),
        "expected impl method to win over extend candidate, got {diagnostics:?}"
    );
}

#[test]
fn deferred_multi_segment_member_targets_do_not_attach_to_concrete_local_items() {
    let diagnostics = diagnostic_messages(
        r#"
struct Counter {
    value: Int,
}

impl Counter.Scope.Config {
    fn read(self) -> Int {
        return 1
    }
}

extend Counter.Scope.Config {
    fn extra(self) -> Int {
        return 1
    }
}

fn main(counter: Counter) -> Int {
    return counter.read() + counter.extra()
}
"#,
    );

    assert!(
        diagnostics.contains(&"unknown member `read` on type `Counter`".to_string()),
        "expected deferred impl target to stay detached from concrete local item, got {diagnostics:?}"
    );
    assert!(
        diagnostics.contains(&"unknown member `extra` on type `Counter`".to_string()),
        "expected deferred extend target to stay detached from concrete local item, got {diagnostics:?}"
    );
    assert!(
        !diagnostics
            .iter()
            .any(|message| message.contains("ambiguous method")),
        "expected detached deferred targets instead of fake method matches, got {diagnostics:?}"
    );
}

#[test]
fn reports_struct_literal_shape_and_field_type_errors() {
    let diagnostics = diagnostic_messages(
        r#"
struct User {
    name: String,
    age: Int = 0,
}

fn main() -> User {
    return User { age: "old", missing: 1 }
}
"#,
    );

    assert!(diagnostics.contains(
        &"struct literal field has type mismatch: expected `Int`, found `String`".to_string()
    ));
    assert!(diagnostics.contains(&"unknown field `missing` in struct literal".to_string()));
    assert!(diagnostics.contains(&"missing required field `name` in struct literal".to_string()));
}

#[test]
fn reports_invalid_struct_literal_roots() {
    let diagnostics = diagnostic_messages(
        r#"
enum Command {
    Config {
        retries: Int,
    },
    Value(Int),
}

fn main() -> Int {
    let builtin_value = Int { value: 1 }
    let enum_value = Command { value: 1 }
    let tuple_variant = Command.Value { value: 1 }
    return 0
}
"#,
    );

    assert!(diagnostics.contains(&"struct literal syntax is not supported for `Int`".to_string()));
    assert!(
        diagnostics.contains(&"struct literal syntax is not supported for `Command`".to_string())
    );
    assert!(
        diagnostics
            .contains(&"struct literal syntax is not supported for `Command.Value`".to_string())
    );
}

#[test]
fn reports_invalid_struct_literal_roots_through_same_file_import_aliases() {
    let diagnostics = diagnostic_messages(
        r#"
use Command as Cmd

enum Command {
    Config {
        retries: Int,
    },
}

fn main() -> Int {
    let value = Cmd { retries: 1 }
    return 0
}
"#,
    );

    assert!(diagnostics.contains(&"struct literal syntax is not supported for `Cmd`".to_string()));
}

#[test]
fn reports_invalid_generic_struct_literal_roots() {
    let diagnostics = diagnostic_messages(
        r#"
fn build[T]() -> Int {
    let value = T { field: 1 }
    return 0
}
"#,
    );

    assert!(diagnostics.contains(&"struct literal syntax is not supported for `T`".to_string()));
}

#[test]
fn accepts_contextual_generic_aggregate_construction_and_projection() {
    let diagnostics = diagnostic_messages(
        r#"
struct Box[T] {
    value: T,
}

enum Maybe[T] {
    Some(T),
    None,
}

enum Pair[T] {
    Both {
        left: T,
        right: T,
    },
}

fn make_box(value: Int) -> Box[Int] {
    return Box { value: value }
}

fn read_box(value: Box[Int]) -> Int {
    return value.value
}

fn destructure_box(value: Box[Int]) -> Int {
    let Box { value } = value
    return value
}

fn make_some(value: Int) -> Maybe[Int] {
    return Maybe.Some(value)
}

fn make_none() -> Maybe[Int] {
    return Maybe.None
}

fn read_maybe(value: Maybe[Int]) -> Int {
    match value {
        Maybe.Some(item) => item,
        Maybe.None => 0,
    }
}

fn make_pair(value: Int) -> Pair[Int] {
    return Pair.Both { left: value, right: value }
}

fn read_pair(value: Pair[Int]) -> Int {
    match value {
        Pair.Both { left, right } => left + right,
    }
}

fn main() -> Int {
    let boxed: Box[Int] = Box { value: 7 }
    return read_box(boxed) + destructure_box(make_box(2)) + read_maybe(make_some(3)) + read_maybe(make_none()) + read_pair(make_pair(4))
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn reports_contextual_generic_aggregate_type_mismatches() {
    let diagnostics = diagnostic_messages(
        r#"
struct Box[T] {
    value: T,
}

enum Maybe[T] {
    Some(T),
}

fn make_box() -> Box[Int] {
    return Box { value: "bad" }
}

fn read_box(value: Box[Int]) -> String {
    return value.value
}

fn make_some() -> Maybe[Int] {
    return Maybe.Some("bad")
}
"#,
    );

    assert!(diagnostics.contains(
        &"struct literal field has type mismatch: expected `Int`, found `String`".to_string()
    ));
    assert!(
        diagnostics.contains(
            &"return value has type mismatch: expected `String`, found `Int`".to_string()
        )
    );
    assert!(
        diagnostics.contains(
            &"call argument has type mismatch: expected `Int`, found `String`".to_string()
        )
    );
}

#[test]
fn accepts_struct_literals_through_same_file_import_aliases() {
    let diagnostics = diagnostic_messages(
        r#"
use User as Person

struct User {
    name: String,
    age: Int = 0,
}

fn main() -> User {
    return Person { name: "ql" }
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn reports_struct_literal_shape_errors_through_same_file_import_aliases() {
    let diagnostics = diagnostic_messages(
        r#"
use User as Person

struct User {
    name: String,
    age: Int = 0,
}

fn main() -> User {
    return Person { age: "old", missing: 1 }
}
"#,
    );

    assert!(diagnostics.contains(
        &"struct literal field has type mismatch: expected `Int`, found `String`".to_string()
    ));
    assert!(diagnostics.contains(&"unknown field `missing` in struct literal".to_string()));
    assert!(diagnostics.contains(&"missing required field `name` in struct literal".to_string()));
}

#[test]
fn accepts_enum_struct_variant_literals() {
    let diagnostics = diagnostic_messages(
        r#"
enum Command {
    Config {
        retries: Int,
        enabled: Bool,
    },
}

fn main() -> Command {
    return Command.Config { retries: 3, enabled: false }
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_enum_struct_variant_literals_through_same_file_import_aliases() {
    let diagnostics = diagnostic_messages(
        r#"
use Command as Cmd

enum Command {
    Config {
        retries: Int,
        enabled: Bool,
    },
}

fn main() -> Command {
    return Cmd.Config { retries: 3, enabled: false }
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn reports_enum_struct_variant_literal_shape_and_field_type_errors() {
    let diagnostics = diagnostic_messages(
        r#"
enum Command {
    Config {
        retries: Int,
        name: String,
        enabled: Bool,
    },
}

fn main() -> Command {
    return Command.Config { retries: "old", missing: 1 }
}
"#,
    );

    assert!(diagnostics.contains(
        &"struct literal field has type mismatch: expected `Int`, found `String`".to_string()
    ));
    assert!(diagnostics.contains(&"unknown field `missing` in struct literal".to_string()));
    assert!(diagnostics.contains(&"missing required field `name` in struct literal".to_string()));
}

#[test]
fn reports_enum_struct_variant_literal_shape_errors_through_same_file_import_aliases() {
    let diagnostics = diagnostic_messages(
        r#"
use Command as Cmd

enum Command {
    Config {
        retries: Int,
        name: String,
        enabled: Bool,
    },
}

fn main() -> Command {
    return Cmd.Config { retries: "old", missing: 1 }
}
"#,
    );

    assert!(diagnostics.contains(
        &"struct literal field has type mismatch: expected `Int`, found `String`".to_string()
    ));
    assert!(diagnostics.contains(&"unknown field `missing` in struct literal".to_string()));
    assert!(diagnostics.contains(&"missing required field `name` in struct literal".to_string()));
}

#[test]
fn reports_unknown_enum_struct_variant_literals() {
    let diagnostics = diagnostic_messages(
        r#"
enum Command {
    Config {
        retries: Int,
    },
}

fn main() -> Command {
    return Command.Missing { retries: 3 }
}
"#,
    );

    assert_eq!(
        diagnostics,
        vec!["unknown variant `Missing` in enum `Command`".to_string()]
    );
}

#[test]
fn reports_unknown_enum_struct_variant_literals_through_same_file_import_aliases() {
    let diagnostics = diagnostic_messages(
        r#"
use Command as Cmd

enum Command {
    Config {
        retries: Int,
    },
}

fn main() -> Command {
    return Cmd.Missing { retries: 3 }
}
"#,
    );

    assert_eq!(
        diagnostics,
        vec!["unknown variant `Missing` in enum `Command`".to_string()]
    );
}

#[test]
fn keeps_deeper_enum_struct_literal_paths_deferred() {
    let diagnostics = diagnostic_messages(
        r#"
use Command as Cmd

enum Command {
    Config {
        retries: Int,
    },
}

fn main() -> Command {
    let direct = Command.Scope.Config { retries: 3 }
    return Cmd.Scope.Missing { retries: 4 }
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "deeper enum-like struct literal paths should stay deferred for now, got {diagnostics:?}"
    );
}

#[test]
fn invalid_struct_literal_roots_do_not_cascade_into_return_mismatches() {
    let diagnostics = diagnostic_messages(
        r#"
enum Command {
    Value(Int),
}

fn main() -> Bool {
    return Command.Value { value: 1 }
}
"#,
    );

    assert_eq!(
        diagnostics,
        vec!["struct literal syntax is not supported for `Command.Value`".to_string()]
    );
}

#[test]
fn deferred_struct_literal_roots_do_not_cascade_into_return_mismatches() {
    let diagnostics = diagnostic_messages(
        r#"
use Command as Cmd

enum Command {
    Config {
        retries: Int,
    },
}

fn main() -> Bool {
    return Cmd.Scope.Config { retries: 1 }
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "deferred struct literal roots should not force return mismatches, got {diagnostics:?}"
    );
}

#[test]
fn deferred_multi_segment_import_alias_types_do_not_canonicalize_to_local_items() {
    let diagnostics = diagnostic_messages(
        r#"
use Command as Cmd

enum Command {
    Config {
        retries: Int,
    },
}

fn expects(value: Cmd.Scope.Config) -> Int {
    return 0
}

fn returns(value: Command) -> Cmd.Scope.Config {
    return value
}

fn main(command: Command) -> Int {
    return expects(command)
}
"#,
    );

    assert!(diagnostics.contains(
        &"return value has type mismatch: expected `Cmd.Scope.Config`, found `Command`".to_string()
    ));
    assert!(
        diagnostics.contains(
            &"call argument has type mismatch: expected `Cmd.Scope.Config`, found `Command`"
                .to_string()
        )
    );
}

#[test]
fn accepts_non_opaque_type_alias_values_at_function_boundaries() {
    let diagnostics = diagnostic_messages(
        r#"
type Count = Int
type Score = Count

fn make_count(value: Int) -> Count {
    return value
}

fn lift_score(value: Count) -> Score {
    return value
}

fn read_count(value: Count) -> Int {
    return value
}

fn main() -> Int {
    return read_count(lift_score(make_count(3)))
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected non-opaque alias values to be compatible at function boundaries, got {diagnostics:?}"
    );
}

#[test]
fn accepts_non_opaque_type_alias_values_in_value_expressions() {
    let diagnostics = diagnostic_messages(
        r#"
type Count = Int

fn choose(flag: Bool, value: Count) -> Count {
    if flag {
        return value + 1
    } else {
        return 0
    }
}

fn main(count: Count) -> Int {
    let values: [Count; 2] = [count, 2]
    if values[0] == 2 {
        return choose(true, values[1])
    }
    return count
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected non-opaque alias values to be compatible in ordinary value expressions, got {diagnostics:?}"
    );
}

#[test]
fn opaque_type_alias_values_remain_distinct() {
    let diagnostics = diagnostic_messages(
        r#"
opaque type UserId = Int

fn make_user_id(value: Int) -> UserId {
    return value
}

fn reveal_user_id(value: UserId) -> Int {
    return value
}
"#,
    );

    assert!(
        diagnostics.contains(
            &"return value has type mismatch: expected `UserId`, found `Int`".to_string()
        ),
        "expected opaque alias constructor mismatch, got {diagnostics:?}"
    );
    assert!(
        diagnostics.contains(
            &"return value has type mismatch: expected `Int`, found `UserId`".to_string()
        ),
        "expected opaque alias projection mismatch, got {diagnostics:?}"
    );
}

#[test]
fn non_opaque_type_aliases_are_transparent_for_member_lookup() {
    let diagnostics = diagnostic_messages(
        r#"
struct Meter {
    value: Int,
}

type Distance = Meter

impl Meter {
    fn read(self) -> Int {
        return self.value
    }
}

extend Meter {
    fn scaled(self) -> Int {
        return self.value * 2
    }
}

fn unwrap(value: Distance) -> Meter {
    return value
}

fn main(value: Distance) -> Int {
    return value.read() + value.scaled() + value.value
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected alias member lookup to see through to `Meter`, got {diagnostics:?}"
    );
}

#[test]
fn opaque_aliases_still_hide_target_members() {
    let diagnostics = diagnostic_messages(
        r#"
struct Meter {
    value: Int,
}

opaque type Distance = Meter

fn main(value: Distance) -> Int {
    return value.value
}
"#,
    );

    assert!(
        diagnostics
            .iter()
            .any(|message| message.starts_with("unknown member `value` on type `Distance`")),
        "expected opaque alias member lookup to stay hidden, got {diagnostics:?}"
    );
}

#[test]
fn array_type_alias_is_indexable() {
    let diagnostics = diagnostic_messages(
        r#"
type A = [Int; 3]

fn main() -> Int {
    let v: A = [11, 22, 33]
    return v[1] + 20
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected array alias to be indexable, got {diagnostics:?}"
    );
}

#[test]
fn tuple_type_alias_is_indexable() {
    let diagnostics = diagnostic_messages(
        r#"
type Pair = (Int, Bool)

fn main() -> Int {
    let p: Pair = (7, true)
    return p[0]
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected tuple alias to be indexable, got {diagnostics:?}"
    );
}

#[test]
fn multi_layer_type_alias_is_transparent() {
    let diagnostics = diagnostic_messages(
        r#"
struct S {
    a: Int,
}

type A = S
type B = A

fn main() -> Int {
    let v = S { a: 40 }
    let w: B = v
    return w.a + 2
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected nested aliases to stay transparent, got {diagnostics:?}"
    );
}

#[test]
fn generic_type_alias_is_transparent() {
    let diagnostics = diagnostic_messages(
        r#"
type Pair[T] = (T, T)

fn make() -> Pair[Int] {
    return (1, 2)
}

fn first(pair: Pair[Int]) -> Int {
    return pair[0]
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected generic alias to expand with substituted arguments, got {diagnostics:?}"
    );
}

#[test]
fn cyclic_type_aliases_are_reported_once() {
    let diagnostics = diagnostic_messages(
        r#"
type A = B
type B = A

fn main() -> Int {
    return 0
}
"#,
    );

    assert_eq!(
        diagnostics.len(),
        1,
        "expected exactly one cycle diagnostic, got {diagnostics:?}"
    );
    assert!(
        diagnostics[0].starts_with("cyclic type alias "),
        "expected a cyclic alias diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn self_referential_type_alias_is_reported() {
    let diagnostics = diagnostic_messages(
        r#"
type A = A

fn main() -> Int {
    return 0
}
"#,
    );

    assert_eq!(
        diagnostics.len(),
        1,
        "expected exactly one cycle diagnostic, got {diagnostics:?}"
    );
    assert!(
        diagnostics[0].starts_with("cyclic type alias "),
        "expected a cyclic alias diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn type_alias_cycle_through_a_container_is_reported() {
    let diagnostics = diagnostic_messages(
        r#"
type A = [A; 3]

fn main() -> Int {
    return 0
}
"#,
    );

    assert_eq!(
        diagnostics.len(),
        1,
        "expected exactly one cycle diagnostic, got {diagnostics:?}"
    );
    assert!(
        diagnostics[0].starts_with("cyclic type alias "),
        "expected a cyclic alias diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn long_type_alias_chain_still_expands() {
    let diagnostics = diagnostic_messages(
        r#"
struct S {
    a: Int,
}

type L0 = S
type L1 = L0
type L2 = L1
type L3 = L2
type L4 = L3
type L5 = L4

fn main() -> Int {
    let v = S { a: 9 }
    let w: L5 = v
    return w.a
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected a long alias chain to expand, got {diagnostics:?}"
    );
}

#[test]
fn reports_pattern_root_type_mismatches() {
    let diagnostics = diagnostic_messages(
        r#"
struct User {
    name: String,
}

struct Point {
    x: Int,
}

fn main() -> Int {
    let Point { x } = User { name: "ql" }
    return x
}
"#,
    );

    assert!(
        diagnostics.contains(
            &"struct pattern has type mismatch: expected `User`, found `Point`".to_string()
        )
    );
}

#[test]
fn accepts_struct_patterns_through_same_file_import_aliases() {
    let diagnostics = diagnostic_messages(
        r#"
use Point as P

struct Point {
    x: Int,
    y: Int,
}

fn main(point: Point) -> Int {
    match point {
        P { x, y } => x + y,
    }
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn reports_unknown_struct_pattern_fields() {
    let diagnostics = diagnostic_messages(
        r#"
struct Point {
    x: Int,
}

fn main(point: Point) -> Int {
    match point {
        Point { missing } => 0,
    }
}
"#,
    );

    assert!(diagnostics.contains(&"unknown field `missing` in struct pattern".to_string()));
}

#[test]
fn reports_pattern_root_type_mismatches_through_same_file_import_aliases() {
    let diagnostics = diagnostic_messages(
        r#"
use Point as P

struct User {
    name: String,
}

struct Point {
    x: Int,
}

fn main() -> Int {
    let P { x } = User { name: "ql" }
    return x
}
"#,
    );

    assert!(
        diagnostics.contains(
            &"struct pattern has type mismatch: expected `User`, found `Point`".to_string()
        )
    );
}

#[test]
fn reports_unknown_struct_pattern_fields_through_same_file_import_aliases() {
    let diagnostics = diagnostic_messages(
        r#"
use Point as P

struct Point {
    x: Int,
}

fn main(point: Point) -> Int {
    match point {
        P { missing } => 0,
    }
}
"#,
    );

    assert!(diagnostics.contains(&"unknown field `missing` in struct pattern".to_string()));
}

#[test]
fn reports_invalid_pattern_roots() {
    let diagnostics = diagnostic_messages(
        r#"
struct Point {
    x: Int,
}

enum Result {
    Named {
        value: Int,
    },
    Value(Int),
    Empty,
}

fn main(point: Point, result: Result) -> Int {
    let Point(x) = point
    let Result.Named(named_value) = result
    let Result.Value { value: tuple_value } = result
    let Result { value: root_value } = result
    let Result.Empty { value: empty_value } = result
    return 0
}
"#,
    );

    assert!(
        diagnostics
            .contains(&"tuple-struct pattern syntax is not supported for `Point`".to_string())
    );
    assert!(
        diagnostics.contains(
            &"tuple-struct pattern syntax is not supported for `Result.Named`".to_string()
        )
    );
    assert!(
        diagnostics
            .contains(&"struct pattern syntax is not supported for `Result.Value`".to_string())
    );
    assert!(
        diagnostics.contains(&"struct pattern syntax is not supported for `Result`".to_string())
    );
    assert!(
        diagnostics
            .contains(&"struct pattern syntax is not supported for `Result.Empty`".to_string())
    );
}

#[test]
fn reports_invalid_pattern_roots_through_same_file_import_aliases() {
    let diagnostics = diagnostic_messages(
        r#"
use Point as P
use Result as Res

struct Point {
    x: Int,
}

enum Result {
    Named {
        value: Int,
    },
    Value(Int),
}

fn main(point: Point, result: Result) -> Int {
    let P(x) = point
    let Res.Named(named_value) = result
    let Res.Value { value: tuple_value } = result
    let Res { value: root_value } = result
    return 0
}
"#,
    );

    assert!(
        diagnostics.contains(&"tuple-struct pattern syntax is not supported for `P`".to_string())
    );
    assert!(
        diagnostics
            .contains(&"tuple-struct pattern syntax is not supported for `Res.Named`".to_string())
    );
    assert!(
        diagnostics.contains(&"struct pattern syntax is not supported for `Res.Value`".to_string())
    );
    assert!(diagnostics.contains(&"struct pattern syntax is not supported for `Res`".to_string()));
}

#[test]
fn accepts_unit_variant_path_patterns() {
    let diagnostics = diagnostic_messages(
        r#"
enum Command {
    Quit,
    Value(Int),
}

fn main(command: Command) -> Int {
    match command {
        Command.Quit => 1,
        _ => 0,
    }
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_unit_variant_path_patterns_through_same_file_import_aliases() {
    let diagnostics = diagnostic_messages(
        r#"
use Command as Cmd

enum Command {
    Quit,
    Value(Int),
}

fn main(command: Command) -> Int {
    match command {
        Cmd.Quit => 1,
        _ => 0,
    }
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn reports_invalid_path_pattern_roots() {
    let diagnostics = diagnostic_messages(
        r#"
struct Point {
    x: Int,
}

enum Result {
    Empty,
    Value(Int),
    Named {
        value: Int,
    },
}

fn main(point: Point, result: Result) -> Int {
    let Point = point
    let Result = result
    let Result.Value = result
    let Result.Named = result
    return 0
}
"#,
    );

    assert!(diagnostics.contains(&"path pattern syntax is not supported for `Point`".to_string()));
    assert!(diagnostics.contains(&"path pattern syntax is not supported for `Result`".to_string()));
    assert!(
        diagnostics
            .contains(&"path pattern syntax is not supported for `Result.Value`".to_string())
    );
    assert!(
        diagnostics
            .contains(&"path pattern syntax is not supported for `Result.Named`".to_string())
    );
}

#[test]
fn reports_invalid_path_pattern_roots_through_same_file_import_aliases() {
    let diagnostics = diagnostic_messages(
        r#"
use Point as P
use Result as Res

struct Point {
    x: Int,
}

enum Result {
    Empty,
    Value(Int),
    Named {
        value: Int,
    },
}

fn main(point: Point, result: Result) -> Int {
    let P = point
    let Res = result
    let Res.Value = result
    let Res.Named = result
    return 0
}
"#,
    );

    assert!(diagnostics.contains(&"path pattern syntax is not supported for `P`".to_string()));
    assert!(diagnostics.contains(&"path pattern syntax is not supported for `Res`".to_string()));
    assert!(
        diagnostics.contains(&"path pattern syntax is not supported for `Res.Value`".to_string())
    );
    assert!(
        diagnostics.contains(&"path pattern syntax is not supported for `Res.Named`".to_string())
    );
}

#[test]
fn accepts_const_static_path_patterns() {
    let diagnostics = diagnostic_messages(
        r#"
const LIMIT: Int = 1
static TOTAL: Int = 2

fn main(value: Int) -> Int {
    match value {
        LIMIT => 1,
        TOTAL => 2,
        _ => 0,
    }
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected const/static path patterns to be accepted, got {diagnostics:?}"
    );
}

#[test]
fn accepts_const_static_path_patterns_through_same_file_import_aliases() {
    let diagnostics = diagnostic_messages(
        r#"
use LIMIT as Bound
use TOTAL as Count

const LIMIT: Int = 1
static TOTAL: Int = 2

fn main(value: Int) -> Int {
    match value {
        Bound => 1,
        Count => 2,
        _ => 0,
    }
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected imported const/static path patterns to be accepted, got {diagnostics:?}"
    );
}

#[test]
fn reports_unknown_enum_variant_patterns() {
    let diagnostics = diagnostic_messages(
        r#"
enum Result {
    Named {
        value: Int,
    },
    Value(Int),
    Empty,
}

fn main(result: Result) -> Int {
    let Result.Missing(value) = result
    let Result.Other { value } = result
    let Result.Unknown = result
    return 0
}
"#,
    );

    assert_eq!(
        diagnostics,
        vec![
            "unknown variant `Missing` in enum `Result`".to_string(),
            "unknown variant `Other` in enum `Result`".to_string(),
            "unknown variant `Unknown` in enum `Result`".to_string(),
        ]
    );
}

#[test]
fn reports_unknown_enum_variant_patterns_through_same_file_import_aliases() {
    let diagnostics = diagnostic_messages(
        r#"
use Result as Res

enum Result {
    Named {
        value: Int,
    },
    Value(Int),
    Empty,
}

fn main(result: Result) -> Int {
    let Res.Missing(value) = result
    let Res.Other { value } = result
    let Res.Unknown = result
    return 0
}
"#,
    );

    assert_eq!(
        diagnostics,
        vec![
            "unknown variant `Missing` in enum `Result`".to_string(),
            "unknown variant `Other` in enum `Result`".to_string(),
            "unknown variant `Unknown` in enum `Result`".to_string(),
        ]
    );
}

#[test]
fn keeps_deeper_enum_pattern_paths_deferred() {
    let diagnostics = diagnostic_messages(
        r#"
use Result as Res

enum Result {
    Named {
        value: Int,
    },
    Value(Int),
    Empty,
}

fn main(result: Result) -> Int {
    let Result.Scope.Value(value) = result
    let Res.Scope.Named { value } = result
    let Res.Scope.Empty = result
    return 0
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "deeper enum-like pattern paths should stay deferred for now, got {diagnostics:?}"
    );
}

#[test]
fn reports_variant_pattern_type_mismatches() {
    let diagnostics = diagnostic_messages(
        r#"
struct User {
    name: String,
}

enum Result {
    Ok(Int),
    Err(String),
}

fn main() -> Int {
    let user = User { name: "ql" }
    match user {
        Result.Ok(value) => value,
        _ => 0,
    }
}
"#,
    );

    assert!(diagnostics.contains(
        &"tuple-struct pattern has type mismatch: expected `User`, found `Result`".to_string()
    ));
}

#[test]
fn accepts_variant_struct_patterns_through_same_file_import_aliases() {
    let diagnostics = diagnostic_messages(
        r#"
use Result as Res

enum Result {
    Ok {
        value: Int,
    },
    Err {
        code: Int,
    },
}

fn main(result: Result) -> Int {
    match result {
        Res.Ok { value } => value,
        Res.Err { code } => code,
    }
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn reports_unknown_variant_struct_pattern_fields_through_same_file_import_aliases() {
    let diagnostics = diagnostic_messages(
        r#"
use Result as Res

enum Result {
    Ok {
        value: Int,
    },
    Err {
        code: Int,
    },
}

fn main(result: Result) -> Int {
    match result {
        Res.Ok { missing } => 0,
        _ => 0,
    }
}
"#,
    );

    assert!(diagnostics.contains(&"unknown field `missing` in struct pattern".to_string()));
}

#[test]
fn reports_variant_pattern_type_mismatches_through_same_file_import_aliases() {
    let diagnostics = diagnostic_messages(
        r#"
use Result as Res

struct User {
    name: String,
}

enum Result {
    Ok(Int),
    Err(String),
}

fn main() -> Int {
    let user = User { name: "ql" }
    match user {
        Res.Ok(value) => value,
        _ => 0,
    }
}
"#,
    );

    assert!(diagnostics.contains(
        &"tuple-struct pattern has type mismatch: expected `User`, found `Result`".to_string()
    ));
}

#[test]
fn accepts_comparison_for_compatible_numeric_operands() {
    let diagnostics = diagnostic_messages(
        r#"
fn main(left: Int, right: Int) -> Bool {
    return left < right
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn reports_comparison_operand_mismatches_for_incompatible_numeric_types() {
    let diagnostics = diagnostic_messages(
        r#"
fn main(left: Int, right: UInt) -> Bool {
    return left < right
}
"#,
    );

    assert!(
        diagnostics.contains(
            &"comparison operator `<` expects compatible numeric or string operands, found `Int` and `UInt`"
                .to_string()
        )
    );
}

#[test]
fn accepts_string_ordered_comparisons() {
    let diagnostics = diagnostic_messages(
        r#"
fn main(left: String, right: String) -> Bool {
    return left < right || left <= right || left > right || left >= right
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn reports_equality_operand_mismatches() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Bool {
    return 1 == "x"
}
"#,
    );

    assert!(diagnostics.contains(
        &"equality operator `==` expects compatible operands, found `Int` and `String`".to_string()
    ));
}

#[test]
fn accepts_equality_between_aggregate_values() {
    let diagnostics = diagnostic_messages(
        r#"
struct Point {
    x: Int,
    y: Int,
}

enum Shape {
    Dot,
    Circle(Int),
}

fn same_points(left: Point, right: Point) -> Bool {
    return left == right
}

fn same_tuples(left: (Int, Bool), right: (Int, Bool)) -> Bool {
    return left != right
}

fn same_arrays(left: [Int; 2], right: [Int; 2]) -> Bool {
    return left == right
}

fn same_shapes(left: Shape, right: Shape) -> Bool {
    return left == right
}

fn main() -> Int {
    return 0
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn reports_equality_between_structurally_incomparable_aggregates() {
    let diagnostics = diagnostic_messages(
        r#"
struct Holder {
    value: Int,
    nothing: Void,
}

fn main() -> Int {
    let first: Holder = Holder { value: 1, nothing: nothing() }
    let second: Holder = Holder { value: 1, nothing: nothing() }
    if first == second {
        return 1
    }
    return 0
}

fn nothing() -> Void {
}
"#,
    );

    assert!(
        diagnostics.iter().any(|message| message
            == "equality operator `==` expects structurally comparable operands, found `Holder` and `Holder`"),
        "expected a structural comparability diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn reports_equality_between_structurally_incomparable_nested_aggregates() {
    let diagnostics = diagnostic_messages(
        r#"
struct Holder {
    value: Int,
    nothing: Void,
}

struct Nested {
    holder: Holder,
    label: String,
}

fn main() -> Int {
    let first: Nested = Nested { holder: Holder { value: 1, nothing: nothing() }, label: "a" }
    let second: Nested = Nested { holder: Holder { value: 1, nothing: nothing() }, label: "a" }
    if first != second {
        return 1
    }
    return 0
}

fn nothing() -> Void {
}
"#,
    );

    assert!(
        diagnostics.iter().any(|message| message
            == "equality operator `!=` expects structurally comparable operands, found `Nested` and `Nested`"),
        "expected a structural comparability diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn reports_equality_between_enum_payload_aggregates_with_an_incomparable_variant() {
    let diagnostics = diagnostic_messages(
        r#"
enum Choice {
    Nothing,
    Value(Int),
    Holder(Void),
}

fn main() -> Int {
    let first: Choice = Choice.Value(1)
    let second: Choice = Choice.Value(1)
    if first == second {
        return 1
    }
    return 0
}
"#,
    );

    assert!(
        diagnostics.iter().any(|message| message
            == "equality operator `==` expects structurally comparable operands, found `Choice` and `Choice`"),
        "expected a structural comparability diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn accepts_equality_between_aggregates_with_comparable_leaves_only() {
    let diagnostics = diagnostic_messages(
        r#"
struct Mixed {
    text: String,
    pair: (Int, Bool),
    list: [Int; 3],
}

enum Tagged {
    Empty,
    Text(String),
    Pair { first: Int, second: Int },
}

fn same_mixed(left: Mixed, right: Mixed) -> Bool {
    return left == right
}

fn same_tagged(left: Tagged, right: Tagged) -> Bool {
    return left != right
}

fn same_tuples(left: (Mixed, Tagged), right: (Mixed, Tagged)) -> Bool {
    return left == right
}

fn main() -> Int {
    return 0
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_equality_between_aggregates_held_in_a_transparent_alias() {
    let diagnostics = diagnostic_messages(
        r#"
struct Point {
    x: Int,
    y: Int,
}

type Spot = Point

type Spots = [Point; 2]

fn same_spots(left: Spot, right: Spot) -> Bool {
    return left == right
}

fn same_lists(left: Spots, right: Spots) -> Bool {
    return left != right
}

fn main() -> Int {
    return 0
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_bitwise_and_shift_expressions_on_int_operands() {
    let diagnostics = diagnostic_messages(
        r#"
fn combine(left: Int, right: Int) -> Int {
    return (left & right) | (left ^ right) | ~left
}

fn spread(value: Int, amount: Int) -> Int {
    return (value << amount) >> 1
}

fn main() -> Int {
    return combine(6, 3) & spread(8, 2)
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn rejects_bitwise_negation_on_non_int_operands() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let bad = ~true
    return 0
}
"#,
    );

    assert!(diagnostics.contains(&"`~` requires an integer operand, found `Bool`".to_string()));
}

#[test]
fn accepts_bitwise_and_shift_expressions_on_every_integer_type() {
    for ty in integer_type_names() {
        let diagnostics = diagnostic_messages(&format!(
            r#"
fn combine(left: {ty}, right: {ty}) -> {ty} {{
    return (left & right) | (left ^ right) | ~left
}}

fn spread(value: {ty}, amount: {ty}) -> {ty} {{
    return (value << amount) >> 1
}}

fn main() -> Int {{
    return 0
}}
"#,
        ));

        assert!(
            diagnostics.is_empty(),
            "expected no diagnostics for `{ty}`, got {diagnostics:?}"
        );
    }
}

#[test]
fn bitwise_and_shift_results_keep_the_operand_type() {
    for ty in integer_type_names() {
        let diagnostics = diagnostic_messages(&format!(
            r#"
fn main() -> Int {{
    let value = 1 as {ty}
    let amount = 1 as {ty}
    let banded: {ty} = value & value
    let ored: {ty} = value | value
    let xored: {ty} = value ^ value
    let shifted_left: {ty} = value << amount
    let shifted_right: {ty} = value >> amount
    let negated: {ty} = ~value
    return 0
}}
"#,
        ));

        assert!(
            diagnostics.is_empty(),
            "expected bitwise results to keep type `{ty}`, got {diagnostics:?}"
        );
    }
}

#[test]
fn rejects_bitwise_operands_of_different_integer_types() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let wide: Int = 6
    let narrow: UInt = 3 as UInt
    let bad = wide & narrow
    return 0
}
"#,
    );

    assert!(
        diagnostics.contains(
            &"bitwise operator `&` expects two operands of the same integer type, found `Int` and `UInt`"
                .to_string()
        ),
        "got {diagnostics:?}"
    );
}

#[test]
fn rejects_shift_amount_of_a_different_integer_type() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let value: UInt = 12 as UInt
    let amount: Int = 1
    let bad = value >> amount
    return 0
}
"#,
    );

    assert!(
        diagnostics.contains(
            &"shift operator `>>` expects two operands of the same integer type, found `UInt` and `Int`"
                .to_string()
        ),
        "got {diagnostics:?}"
    );
}

#[test]
fn accepts_untyped_shift_amount_on_every_integer_type() {
    for ty in integer_type_names() {
        let diagnostics = diagnostic_messages(&format!(
            r#"
fn main() -> Int {{
    let value = 1 as {ty}
    let shifted = (value << 1) >> 1
    return 0
}}
"#,
        ));

        assert!(
            diagnostics.is_empty(),
            "expected an untyped literal amount to type as `{ty}`, got {diagnostics:?}"
        );
    }
}

#[test]
fn rejects_constant_shift_amount_at_the_operand_bit_width() {
    for (ty, width) in [
        ("Int", 64),
        ("UInt", 64),
        ("I64", 64),
        ("U64", 64),
        ("ISize", 64),
        ("USize", 64),
        ("I32", 32),
        ("U32", 32),
        ("I16", 16),
        ("U16", 16),
        ("I8", 8),
        ("U8", 8),
    ] {
        let diagnostics = diagnostic_messages(&format!(
            r#"
fn main() -> Int {{
    let value = 1 as {ty}
    let shifted = value << {width}
    return 0
}}
"#,
        ));

        assert!(
            diagnostics
                .iter()
                .any(|message| message
                    == &format!("shift amount `{width}` is out of range for `{ty}`")),
            "expected a width-specific diagnostic for `{ty}`, got {diagnostics:?}"
        );
    }
}

#[test]
fn rejects_bitwise_operators_on_non_int_operands() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let bad = "a" & 1
    return 0
}
"#,
    );

    assert!(diagnostics.contains(
        &"bitwise operator `&` expects `Int` operands, found `String` and `Int`".to_string()
    ));
}

fn integer_type_names() -> [&'static str; 12] {
    [
        "Int", "UInt", "I8", "I16", "I32", "I64", "ISize", "U8", "U16", "U32", "U64", "USize",
    ]
}

#[test]
fn accepts_the_full_integer_cast_matrix() {
    for source_ty in integer_type_names() {
        for target_ty in integer_type_names() {
            let diagnostics = diagnostic_messages(&format!(
                r#"
fn convert(value: {source_ty}) -> {target_ty} {{
    return value as {target_ty}
}}

fn main() -> Int {{
    return 0
}}
"#
            ));

            assert!(
                diagnostics.is_empty(),
                "expected `{source_ty} as {target_ty}` to type-check, got {diagnostics:?}"
            );
        }
    }
}

#[test]
fn accepts_chained_integer_casts() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let narrowed: U8 = 300 as Int as U8
    return narrowed as Int
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected chained casts to type-check, got {diagnostics:?}"
    );
}

#[test]
fn rejects_casting_from_bool() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let bad = true as Int
    return 0
}
"#,
    );

    assert!(diagnostics.contains(
        &"cast from `Bool` to `Int` is not supported by `as` yet; only integer to integer, pointer to pointer, and pointer to integer casts are supported"
            .to_string()
    ));
}

#[test]
fn rejects_casting_to_bool() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Bool {
    return 1 as Bool
}
"#,
    );

    assert!(diagnostics.contains(
        &"cast from `Int` to `Bool` is not supported by `as` yet; only integer to integer, pointer to pointer, and pointer to integer casts are supported"
            .to_string()
    ));
}

#[test]
fn rejects_casting_string_and_bytes() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let text = "a"
    let number = text as Int
    return number
}
"#,
    );

    assert!(diagnostics.contains(
        &"cast from `String` to `Int` is not supported by `as` yet; only integer to integer, pointer to pointer, and pointer to integer casts are supported"
            .to_string()
    ));
}

#[test]
fn rejects_casting_struct_and_enum_values() {
    let diagnostics = diagnostic_messages(
        r#"
struct Pair {
    left: Int,
    right: Int,
}

enum Mode {
    Ready,
}

fn main() -> Int {
    let pair = Pair { left: 1, right: 2 }
    let mode = Mode.Ready
    let bad_pair = pair as Int
    let bad_mode = mode as Int
    return 0
}
"#,
    );

    assert!(diagnostics.iter().any(|message| {
        message.starts_with("cast from `Pair` to `Int` is not supported by `as` yet")
    }));
    assert!(diagnostics.iter().any(|message| {
        message.starts_with("cast from `Mode` to `Int` is not supported by `as` yet")
    }));
}

#[test]
fn accepts_raw_pointer_casts() {
    let diagnostics = diagnostic_messages(
        r#"
extern "c" {
    fn malloc(bytes: Int) -> *mut U8;
}

fn main() -> Int {
    let block: *mut U8 = unsafe { malloc(8) }
    let typed: *mut Int = block as *mut Int
    let shared: *const Int = typed as *const Int
    let address: Int = unsafe { typed as Int }
    return address as Int - address as Int
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected raw pointer casts to type-check, got {diagnostics:?}"
    );
}

#[test]
fn rejects_casting_an_integer_to_a_raw_pointer() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let bad = 1 as *const Int
    return 0
}
"#,
    );

    assert!(diagnostics.iter().any(|message| {
        message.starts_with("cast from `Int` to `*const Int` is not supported by `as` yet")
    }));
}

#[test]
fn rejects_casting_a_raw_pointer_to_a_non_integer() {
    let diagnostics = diagnostic_messages(
        r#"
extern "c" {
    fn malloc(bytes: Int) -> *mut U8;}

fn main() -> Int {
    let block = unsafe { malloc(8) }
    let bad = block as Bool
    return 0
}
"#,
    );

    assert!(diagnostics.iter().any(|message| {
        message.starts_with("cast from `*mut U8` to `Bool` is not supported by `as` yet")
    }));
}

#[test]
fn accepts_narrow_integer_literals_that_fit() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let small: U8 = 200
    let size: USize = 8
    let offset: I32 = -5
    let hex: U8 = 0xFF
    return small as Int + size as Int + offset as Int + hex as Int
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected narrow integer literals to type-check, got {diagnostics:?}"
    );
}

#[test]
fn rejects_narrow_integer_literals_that_do_not_fit() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let too_wide: U8 = 256
    let negative: U8 = -1
    let too_small: I8 = -129
    return 0
}
"#,
    );

    assert!(diagnostics.contains(&"integer literal `256` does not fit `U8`".to_string()));
    assert!(diagnostics.contains(&"integer literal `-1` does not fit `U8`".to_string()));
    assert!(diagnostics.contains(&"integer literal `-129` does not fit `I8`".to_string()));
}

#[test]
fn accepts_hex_literals_at_the_u8_boundary() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let fits: U8 = 0xFF
    return fits as Int
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected `0xFF` to fit `U8`, got {diagnostics:?}"
    );
}

#[test]
fn rejects_hex_literals_above_the_u8_boundary() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let overflows: U8 = 0x100
    return 0
}
"#,
    );

    assert!(diagnostics.contains(&"integer literal `0x100` does not fit `U8`".to_string()));
}

#[test]
fn accepts_64_bit_literal_boundaries() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let signed_max: I64 = 9223372036854775807
    let signed_min: I64 = -9223372036854775808
    let unsigned_max: U64 = 18446744073709551615
    let unsigned_max_hex: U64 = 0xFFFFFFFFFFFFFFFF
    let size_max: USize = 18446744073709551615
    return 0
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected every 64-bit boundary literal to type-check, got {diagnostics:?}"
    );
}

#[test]
fn rejects_64_bit_literals_one_past_the_boundary() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let too_large: I64 = 9223372036854775808
    let too_small: I64 = -9223372036854775809
    let unsigned_overflow: U64 = 18446744073709551616
    let size_overflow: USize = 18446744073709551616
    let unsigned_hex_overflow: U64 = 0xFFFFFFFFFFFFFFFFF
    return 0
}
"#,
    );

    assert!(
        diagnostics
            .contains(&"integer literal `9223372036854775808` does not fit `I64`".to_string())
    );
    assert!(
        diagnostics
            .contains(&"integer literal `-9223372036854775809` does not fit `I64`".to_string())
    );
    assert!(
        diagnostics
            .contains(&"integer literal `18446744073709551616` does not fit `U64`".to_string())
    );
    assert!(
        diagnostics
            .contains(&"integer literal `18446744073709551616` does not fit `USize`".to_string())
    );
    assert!(
        diagnostics
            .contains(&"integer literal `0xFFFFFFFFFFFFFFFFF` does not fit `U64`".to_string())
    );
}

#[test]
fn rejects_integer_literals_beyond_every_integer_type() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let unannotated = 18446744073709551616
    let huge = 99999999999999999999999
    return 0
}
"#,
    );

    assert!(
        diagnostics
            .contains(&"integer literal `18446744073709551616` does not fit `Int`".to_string())
    );
    assert!(
        diagnostics
            .contains(&"integer literal `99999999999999999999999` does not fit `Int`".to_string())
    );
}

#[test]
fn rejects_integer_literals_used_as_array_indices() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let values: [Int; 3] = [11, 22, 33]
    return values[99999999999999999999999]
}
"#,
    );

    assert!(
        diagnostics
            .contains(&"integer literal `99999999999999999999999` does not fit `Int`".to_string())
    );
}

#[test]
fn accepts_raw_pointer_address_of_and_deref_inside_unsafe_blocks() {
    let diagnostics = diagnostic_messages(
        r#"
fn read(pointer: *const Int) -> Int {
    return unsafe { *pointer }
}

fn main() -> Int {
    var value: Int = 41
    let mutable: *mut Int = unsafe { &value }
    let shared: *const Int = mutable
    let direct = unsafe { *mutable }
    return read(shared) + direct - 82
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_none_as_a_raw_pointer_value() {
    let diagnostics = diagnostic_messages(
        r#"
fn empty() -> *const Int {
    return none
}

fn main() -> Int {
    let missing: *const U8 = none
    let returned: *const Int = empty()
    if missing == none && returned != none {
        return 1
    }
    return 0
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn rejects_address_of_outside_unsafe_blocks() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let value: Int = 1
    let pointer: *mut Int = &value
    return 0
}
"#,
    );

    assert!(
        diagnostics
            .contains(&"taking the address of a value requires an `unsafe` block".to_string()),
        "expected an address-of unsafe diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn rejects_deref_outside_unsafe_blocks() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let value: Int = 1
    let pointer: *mut Int = unsafe { &value }
    let read_back = *pointer
    return read_back
}
"#,
    );

    assert!(
        diagnostics.contains(&"dereferencing a raw pointer requires an `unsafe` block".to_string()),
        "expected a deref unsafe diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn rejects_deref_of_a_non_pointer() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let value: Int = 1
    let read_back = unsafe { *value }
    return read_back
}
"#,
    );

    assert!(
        diagnostics
            .iter()
            .any(|message| message.contains("only raw pointers can be dereferenced")),
        "expected a non-pointer deref diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn rejects_none_outside_pointer_contexts() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let value: Int = none
    return value
}
"#,
    );

    assert!(
        diagnostics
            .iter()
            .any(|message| message.contains("`none` is only supported as a raw pointer value")),
        "expected a non-pointer `none` diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn accepts_std_memory_element_size_trick_and_heap_allocation() {
    let diagnostics = diagnostic_messages(
        r#"
extern "c" {
    fn malloc(bytes: Int) -> *mut U8;
    fn free(block: *mut U8);
}

fn type_size[T](witness: *mut T) -> Int {
    let next: *mut T = unsafe { witness + 1 }
    let next_bytes: Int = unsafe { next as Int }
    let base_bytes: Int = unsafe { witness as Int }
    return next_bytes - base_bytes
}

fn alloc[T](witness: *mut T, count: Int) -> *mut T {
    let bytes: Int = type_size(witness) * count
    let raw: *mut U8 = unsafe { malloc(bytes) }
    return unsafe { raw as *mut T }
}

fn write[T](pointer: *mut T, value: T) -> Int {
    unsafe {
        *pointer = value;
    }
    return 0
}

fn read[T](pointer: *mut T) -> T {
    return unsafe { *pointer }
}

fn release[T](pointer: *mut T) -> Int {
    let raw: *mut U8 = unsafe { pointer as *mut U8 }
    unsafe {
        free(raw);
    }
    return 0
}

fn main() -> Int {
    let witness: *mut Int = none
    let pointer: *mut Int = alloc(witness, 1)
    let written = write(pointer, 41)
    let read_back = read(pointer)
    let released = release(pointer)
    return read_back + written + released - 41
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected the std.memory element-size trick and typed heap allocation to type-check, got {diagnostics:?}"
    );
}

#[test]
fn rejects_address_of_a_non_place_expression() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let pointer: *mut Int = unsafe { &(1 + 2) }
    return 0
}
"#,
    );

    assert!(
        diagnostics
            .iter()
            .any(|message| { message.contains("cannot take the address of this expression") }),
        "expected a non-place address-of diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn accepts_address_of_a_place_projected_from_a_binding() {
    let diagnostics = diagnostic_messages(
        r#"
struct Holder {
    value: Int
}

struct Inner {
    value: Int
}

struct Outer {
    inner: Inner
}

fn main() -> Int {
    var holder: Holder = Holder { value: 41 }
    let field: *mut Int = unsafe { &holder.value }
    let shared: *const Int = unsafe { &holder.value }
    var values: [Int; 3] = [40, 41, 42]
    let element: *mut Int = unsafe { &values[1] }
    var outer: Outer = Outer { inner: Inner { value: 7 } }
    let nested: *mut Int = unsafe { &outer.inner.value }
    var pair = (40, 41)
    let first: *mut Int = unsafe { &pair[1] }
    let read_back = unsafe { *field } + unsafe { *shared } + unsafe { *element } + unsafe { *nested } + unsafe { *first }
    return read_back - 41
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected projected places to type-check, got {diagnostics:?}"
    );
}

#[test]
fn reports_a_projected_address_of_constness_from_its_base_binding() {
    let diagnostics = diagnostic_messages(
        r#"
struct Holder {
    value: Int
}

fn main() -> Int {
    let holder = Holder { value: 41 }
    let pointer: *const Int = unsafe { &holder.value }
    return unsafe { *pointer } - 41
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected a projected address-of over a `let` binding to be `*const`, got {diagnostics:?}"
    );
}

#[test]
fn reports_a_mutable_projected_address_of_as_a_mut_pointer() {
    let diagnostics = diagnostic_messages(
        r#"
struct Holder {
    value: Int
}

fn main() -> Int {
    var holder = Holder { value: 41 }
    let pointer: *const Int = unsafe { &holder.value }
    return 0
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected `*mut Int` to coerce to a `*const Int` annotation, got {diagnostics:?}"
    );

    let diagnostics = diagnostic_messages(
        r#"
struct Holder {
    value: Int
}

fn main() -> Int {
    var holder = Holder { value: 41 }
    let pointer: *mut Int = unsafe { &holder.value }
    return 0
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected a projected address-of over a `var` binding to be `*mut`, got {diagnostics:?}"
    );
}

#[test]
fn rejects_address_of_an_element_of_a_non_place_receiver() {
    let diagnostics = diagnostic_messages(
        r#"
fn build() -> [Int; 2] {
    return [40, 41]
}

fn main() -> Int {
    let pointer: *const Int = unsafe { &build()[0] }
    return 0
}
"#,
    );

    assert!(
        diagnostics
            .iter()
            .any(|message| { message.contains("cannot take the address of this expression") }),
        "expected a non-place address-of diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn rejects_address_of_a_dynamically_indexed_tuple_element() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    var pair = (40, 41)
    var index = 1
    let pointer: *mut Int = unsafe { &pair[index] }
    return 0
}
"#,
    );

    assert!(
        diagnostics
            .iter()
            .any(|message| { message.contains("cannot take the address of this expression") }),
        "expected a non-place address-of diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn rejects_a_bare_none_escaped_from_a_local_binding() {
    let diagnostics = diagnostic_messages(
        r#"
package test.none_escape

fn take(value: Int) -> Int {
    return value
}

fn main() -> Int {
    let escaped = none
    let binding_int: Int = escaped
    let binding_u8: U8 = escaped
    let binding_string: String = escaped
    let binding_array: [Int; 1] = [escaped]
    let argument = take(escaped)
    return escaped
}
"#,
    );

    assert_eq!(
        diagnostics
            .iter()
            .filter(|message| message.contains("has type mismatch"))
            .count(),
        6,
        "{diagnostics:?}"
    );
    for message in &diagnostics {
        assert!(message.contains("`*const <unknown>`"), "{message}");
    }
}
#[test]
fn rejects_a_bare_none_inside_aggregate_and_argument_slots() {
    let diagnostics = diagnostic_messages(
        r#"
package test.none_aggregate

fn take_pair(pair: (Int, Int)) -> Int {
    return pair[0] + pair[1]
}

fn main() -> Int {
    let pair: (Int, Int) = (none, 1)
    return take_pair((none, 1)) + pair[0]
}
"#,
    );

    assert!(
        diagnostics.iter().any(
            |message| message.contains("local binding value has type mismatch")
                && message.contains("`(Int, Int)`")
                && message.contains("`(*const <unknown>, Int)`")
        ),
        "{diagnostics:?}"
    );
    assert!(
        diagnostics.iter().any(
            |message| message.contains("call argument has type mismatch")
                && message.contains("`(Int, Int)`")
                && message.contains("`(*const <unknown>, Int)`")
        ),
        "{diagnostics:?}"
    );
}

#[test]
fn accepts_a_bare_none_in_pointer_slots_and_comparisons() {
    let diagnostics = diagnostic_messages(
        r#"
package test.none_pointer_slots

extern "c" {
    fn clear(ptr: *mut U8) -> Int
}

struct Holder {
    shared: *const U8,
    exclusive: *mut Int,
}

const EMPTY: *const Int = none

fn empty() -> *const U8 {
    return none
}

fn main() -> Int {
    let missing: *const U8 = none
    let exclusive: *mut Int = none
    let returned: *const U8 = empty()
    let holder = Holder { shared: none, exclusive: none }
    if missing != none {
        return 1
    }
    if exclusive == none {
        return 2
    }
    if none == exclusive && none == none {
        return 3
    }
    if holder.shared != none {
        return 4
    }
    if EMPTY == none {
        return 5
    }
    if returned != none {
        return 6
    }
    return clear(none)
}
"#,
    );

    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn accepts_a_bare_none_flowing_through_a_local_into_a_pointer_slot() {
    let diagnostics = diagnostic_messages(
        r#"
package test.none_through_local

fn main() -> Int {
    let untyped = none
    let missing: *const U8 = untyped
    if missing != none {
        return 1
    }
    let unused: *const Int = untyped
    return 0
}
"#,
    );

    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}
#[test]
fn rejects_mut_pointer_where_const_pointer_is_required() {
    let diagnostics = diagnostic_messages(
        r#"
fn read(pointer: *const Int) -> Int {
    return unsafe { *pointer }
}

fn write(pointer: *mut Int) -> Int {
    return unsafe { *pointer }
}

fn main() -> Int {
    let value: Int = 1
    let shared: *const Int = unsafe { &value }
    return read(unsafe { &value }) + write(shared) - 2
}
"#,
    );

    assert!(
        diagnostics
            .iter()
            .any(|message| message.contains("call argument has type mismatch")),
        "expected a `*const` to `*mut` mismatch, got {diagnostics:?}"
    );
}

#[test]
fn accepts_pointer_write_through_arithmetic_and_ordered_comparisons() {
    let diagnostics = diagnostic_messages(
        r#"
fn forward(pointer: *mut Int, steps: Int) -> *mut Int {
    return unsafe { pointer + steps }
}

fn apart(first: *const Int, second: *const Int) -> Int {
    return unsafe { second - first }
}

fn main() -> Int {
    var value: Int = 1;
    let mutable: *mut Int = unsafe { &value };
    unsafe {
        *mutable = 2;
    }
    let read_back = unsafe { *mutable };
    let shared: *const Int = mutable;
    let ahead: *const Int = forward(mutable, 1);
    let gap = apart(shared, ahead);
    if unsafe { shared < ahead } && gap == 1 && read_back == 2 && value == 2 {
        return 0
    }
    return 1
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn rejects_write_through_outside_unsafe_blocks() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    var value: Int = 1;
    let pointer: *mut Int = unsafe { &value };
    *pointer = 2;
    return value
}
"#,
    );

    assert!(
        diagnostics
            .contains(&"writing through a raw pointer requires an `unsafe` block".to_string()),
        "expected a write-through unsafe diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn rejects_write_through_a_const_pointer() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    var value: Int = 1;
    let pointer: *const Int = unsafe { &value };
    unsafe {
        *pointer = 2
    }
    return value
}
"#,
    );

    assert!(
        diagnostics
            .iter()
            .any(|message| message.contains("cannot write through a `*const` pointer")),
        "expected a `*const` write-through diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn rejects_write_through_a_non_pointer() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    var value: Int = 1;
    unsafe {
        *value = 2
    }
    return value
}
"#,
    );

    assert!(
        diagnostics
            .iter()
            .any(|message| message.contains("only raw pointers can be written through")),
        "expected a non-pointer write-through diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn rejects_write_through_with_a_mismatched_value() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    var value: Int = 1;
    let pointer: *mut Int = unsafe { &value };
    unsafe {
        *pointer = "text"
    }
    return value
}
"#,
    );

    assert!(
        diagnostics
            .iter()
            .any(|message| message.contains("assignment has type mismatch")),
        "expected a write-through value mismatch, got {diagnostics:?}"
    );
}

#[test]
fn rejects_pointer_arithmetic_outside_unsafe_blocks() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    var value: Int = 1;
    let pointer: *mut Int = unsafe { &value };
    let ahead = pointer + 1;
    return 0
}
"#,
    );

    assert!(
        diagnostics.contains(&"raw pointer arithmetic requires an `unsafe` block".to_string()),
        "expected a pointer arithmetic unsafe diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn rejects_pointer_offsets_by_a_non_integer() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    var value: Int = 1;
    let pointer: *mut Int = unsafe { &value };
    let ahead = unsafe { pointer + "one" };
    return 0
}
"#,
    );

    assert!(
        diagnostics
            .iter()
            .any(|message| message.contains("pointer arithmetic expects an integer offset")),
        "expected an integer offset requirement, got {diagnostics:?}"
    );
}

#[test]
fn rejects_ordered_comparison_of_incompatible_pointer_constness() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    var value: Int = 1;
    let mutable: *mut Int = unsafe { &value };
    let shared: *const Int = mutable;
    if shared < mutable {
        return 1
    }
    return 0
}
"#,
    );

    assert!(
        diagnostics
            .iter()
            .any(|message| message.contains("comparison operator `<` expects compatible")),
        "expected a pointer comparison mismatch, got {diagnostics:?}"
    );
}

#[test]
fn rejects_pointer_comparison_outside_unsafe_blocks() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    var value: Int = 1;
    let first: *const Int = unsafe { &value };
    let second: *const Int = first;
    if first < second {
        return 1
    }
    return 0
}
"#,
    );

    assert!(
        diagnostics.contains(&"comparing raw pointers requires an `unsafe` block".to_string()),
        "expected a pointer comparison unsafe diagnostic, got {diagnostics:?}"
    );
}
#[test]
fn rejects_pointer_multiplication_and_integer_first_offsets() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    var value: Int = 1;
    let pointer: *mut Int = unsafe { &value };
    let scaled = unsafe { pointer * 2 };
    let flipped = unsafe { 1 + pointer };
    return 0
}
"#,
    );

    assert!(
        diagnostics
            .iter()
            .any(|message| message.contains("binary operator `*` expects numeric operands")),
        "expected pointer multiplication to stay rejected, got {diagnostics:?}"
    );
    assert!(
        diagnostics
            .iter()
            .any(|message| message.contains("binary operator `+` expects numeric operands")),
        "expected `Int + pointer` to stay rejected, got {diagnostics:?}"
    );
}

#[test]
fn rejects_adding_two_raw_pointers() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    var value: Int = 1;
    let first: *mut Int = unsafe { &value };
    let second: *mut Int = first;
    let joined = unsafe { first + second };
    return 0
}
"#,
    );

    assert!(
        diagnostics
            .iter()
            .any(|message| message.contains("binary operator `+` expects numeric operands")),
        "expected `p + q` to stay rejected, got {diagnostics:?}"
    );
}

#[test]
fn accepts_extend_methods_on_builtin_int_receivers() {
    let diagnostics = diagnostic_messages(
        r#"
extend Int {
    pub fn doubled(self) -> Int {
        return self + self
    }

    pub fn clamp_to(self, low: Int, high: Int) -> Int {
        if self < low {
            return low
        }
        if self > high {
            return high
        }
        return self
    }
}

fn main() -> Int {
    let value: Int = 21
    let literal = (21).doubled()
    let bare = 21.doubled()
    let clamped = value.clamp_to(3, 5)
    return value.doubled() + literal + bare + clamped
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_extend_methods_on_array_receivers() {
    let diagnostics = diagnostic_messages(
        r#"
extend [Int; 3] {
    pub fn first(self) -> Int {
        return self[0]
    }
}

extend [Int; 3] {
    pub fn total(self) -> Int {
        return self[0] + self[1] + self[2]
    }
}

fn main() -> Int {
    let values: [Int; 3] = [7, 8, 9]
    return values.first() + values.total()
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_extend_methods_on_string_receivers() {
    let diagnostics = diagnostic_messages(
        r#"
extend String {
    pub fn is_empty_text(self) -> Bool {
        return false
    }
}

fn main() -> Bool {
    let text = "abc"
    return text.is_empty_text()
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_generic_extend_block_with_implicit_parameters() {
    let diagnostics = diagnostic_messages(
        r#"
extend [T; N] {
    pub fn first_generic(self) -> T {
        return self[0]
    }

    pub fn count(self) -> Int {
        return N
    }
}

fn main() -> Int {
    let values: [Int; 3] = [7, 8, 9]
    let first_value: Int = values.first_generic()
    return first_value + values.count()
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn reports_unknown_extend_method_on_builtin_receiver() {
    let diagnostics = diagnostic_messages(
        r#"
extend Int {
    pub fn doubled(self) -> Int {
        return self + self
    }
}

fn main() -> Int {
    let value: Int = 21
    return value.nonexistent()
}
"#,
    );

    assert!(diagnostics.contains(&"unknown member `nonexistent` on type `Int`".to_string()));
}

#[test]
fn reports_ambiguous_extend_method_on_builtin_receiver() {
    let diagnostics = diagnostic_messages(
        r#"
extend Int {
    pub fn doubled(self) -> Int {
        return self + self
    }
}

extend Int {
    pub fn doubled(self) -> Int {
        return self * self
    }
}

fn main() -> Int {
    let value: Int = 21
    return value.doubled()
}
"#,
    );

    assert!(diagnostics.contains(
        &"ambiguous method `doubled` on type `Int`; multiple matching methods found".to_string()
    ));
}

#[test]
fn reports_extend_method_argument_type_mismatch_on_builtin_receiver() {
    let diagnostics = diagnostic_messages(
        r#"
extend Int {
    pub fn clamp_to(self, low: Int, high: Int) -> Int {
        return self
    }
}

fn main() -> Int {
    let value: Int = 21
    return value.clamp_to("a", "b")
}
"#,
    );

    assert!(
        diagnostics.contains(
            &"call argument has type mismatch: expected `Int`, found `String`".to_string()
        )
    );
}

#[test]
fn impl_methods_are_selected_before_extend_methods_on_the_same_target() {
    let diagnostics = diagnostic_messages(
        r#"
struct Counter {
    total: Int,
}

impl Counter {
    fn doubled(self) -> Int {
        return self.total * 2
    }
}

extend Counter {
    fn doubled(self) -> Int {
        return self.total * 100
    }
}

fn main(counter: Counter) -> Int {
    return counter.doubled()
}
"#,
    );

    assert!(
        !diagnostics
            .iter()
            .any(|message| message.contains("ambiguous method")),
        "an `impl` method must win over an `extend` method, got {diagnostics:?}"
    );
}

#[test]
fn rejects_constant_division_by_zero() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    return 7 / 0
}
"#,
    );

    assert!(
        diagnostics
            .iter()
            .any(|message| message.contains("division by zero")),
        "expected a division-by-zero diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn rejects_constant_remainder_by_zero() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    return 7 % 0
}
"#,
    );

    assert!(
        diagnostics
            .iter()
            .any(|message| message.contains("remainder by zero")),
        "expected a remainder-by-zero diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn rejects_constant_shift_amount_at_bit_width() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    return 1 << 64
}
"#,
    );

    assert!(
        diagnostics
            .iter()
            .any(|message| message.contains("shift amount `64` is out of range")),
        "expected a shift-amount diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn rejects_constant_negative_shift_amount() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    return 1 << (0 - 1)
}
"#,
    );

    assert!(
        diagnostics
            .iter()
            .any(|message| message.contains("shift amount `-1` is out of range")),
        "expected a negative shift-amount diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn accepts_dynamic_division_and_shift_operands() {
    let diagnostics = diagnostic_messages(
        r#"
fn divide(left: Int, right: Int) -> Int {
    return left / right
}

fn shift(left: Int, right: Int) -> Int {
    return left << right
}

fn main() -> Int {
    let zero = 0
    return divide(7, zero) + shift(1, zero)
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "dynamic divisors and shift amounts trap at runtime, got {diagnostics:?}"
    );
}

#[test]
fn accepts_matches_with_catch_all_arms_as_exhaustive() {
    let diagnostics = diagnostic_messages(
        r#"
enum Command {
    Quit,
    Value(Int),
}

fn run(command: Command, other: Int) -> Int {
    let first = match command {
        Command.Quit => 0,
        Command.Value(count) => count,
    }
    let second = match other {
        1 => 10,
        _ => 20,
    }
    return first + second
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn rejects_integer_matches_without_catch_all_arms() {
    let diagnostics = diagnostic_messages(
        r#"
fn choose(value: Int) -> Int {
    return match value {
        1 => 10,
        2 => 20,
    }
}
"#,
    );

    assert!(
        diagnostics.iter().any(|message| message
            == "match is not exhaustive: `Int` is not exhaustively matchable without a catch-all arm"),
        "expected a non-exhaustive `Int` diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn rejects_enum_matches_that_omit_variants() {
    let diagnostics = diagnostic_messages(
        r#"
enum Command {
    Quit,
    Value(Int),
    Config { retries: Int },
}

fn run(command: Command) -> Int {
    return match command {
        Command.Quit => 0,
        Command.Value(count) => count,
    }
}
"#,
    );

    assert!(
        diagnostics.iter().any(|message| message
            == "match is not exhaustive: enum `Command` variant `Config` is not covered by any arm"),
        "expected a missing-variant diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn rejects_enum_matches_with_guarded_arms_as_non_exhaustive() {
    let diagnostics = diagnostic_messages(
        r#"
enum Command {
    Quit,
    Value(Int),
}

fn run(command: Command, ready: Bool) -> Int {
    return match command {
        Command.Quit if ready => 0,
        Command.Value(count) if ready => count,
    }
}
"#,
    );

    assert!(
        diagnostics.iter().any(|message| message
            == "match is not exhaustive: enum `Command` variants `Quit`, `Value` are not covered by any arm"),
        "expected guarded arms to leave variants uncovered, got {diagnostics:?}"
    );
}

#[test]
fn accepts_nested_enum_payload_patterns_that_cover_every_inner_variant() {
    let diagnostics = diagnostic_messages(
        r#"
enum Inner {
    Empty,
    Full,
}

enum Outer {
    Wrap(Inner),
    Alone,
}

fn classify(value: Outer) -> Int {
    return match value {
        Outer.Wrap(Inner.Empty) => 42,
        Outer.Wrap(Inner.Full) => 1,
        Outer.Alone => 2,
    }
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn rejects_nested_enum_payload_patterns_that_omit_inner_variants() {
    let diagnostics = diagnostic_messages(
        r#"
enum Inner {
    Empty,
    Full,
}

enum Outer {
    Wrap(Inner),
    Alone,
}

fn classify(value: Outer) -> Int {
    return match value {
        Outer.Wrap(Inner.Empty) => 42,
        Outer.Alone => 2,
    }
}
"#,
    );

    assert!(
        diagnostics.iter().any(|message| message
            == "match is not exhaustive: enum `Outer` variant `Wrap` is not covered by any arm"),
        "expected the uncovered `Wrap` diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn const_cycle_detection_reports_self_and_mutual_references() {
    let direct = diagnostic_messages(
        r#"
const A: Int = A
"#,
    );
    assert!(
        direct
            .iter()
            .any(|message| message.contains("cyclic constant definition `A`")),
        "expected a self-referential constant to be reported, got {direct:?}"
    );

    let mutual = diagnostic_messages(
        r#"
const A: Int = B
const B: Int = A
"#,
    );
    assert!(
        mutual
            .iter()
            .any(|message| message.contains("cyclic constant definition `A`"))
            && mutual
                .iter()
                .any(|message| message.contains("cyclic constant definition `B`")),
        "expected both sides of a mutual constant cycle to be reported, got {mutual:?}"
    );
}

#[test]
fn const_cycle_detection_accepts_acyclic_references() {
    let messages = diagnostic_messages(
        r#"
const BASE: Int = 2
const DOUBLE: Int = BASE
const CHAIN: Int = DOUBLE
"#,
    );
    assert!(
        messages.is_empty(),
        "expected an acyclic constant chain to stay accepted, got {messages:?}"
    );
}

#[test]
fn rejects_mutable_pointer_borrowed_from_immutable_binding() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let value: Int = 1
    let pointer: *mut Int = unsafe { &value }
    return pointer as Int
}
"#,
    );

    assert!(
        diagnostics.iter().any(|message| message
            == "local binding value has type mismatch: expected `*mut Int`, found `*const Int`"),
        "expected `&immutable` to yield `*const Int`, got {diagnostics:?}"
    );
}

#[test]
fn accepts_pointer_borrows_that_match_binding_mutability() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let value: Int = 1
    var other: Int = 2
    let shared: *const Int = unsafe { &value }
    let mutable: *mut Int = unsafe { &other }
    let widened: *const Int = mutable
    return 0
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected `&let` to be `*const` and `&var` to be `*mut`, got {diagnostics:?}"
    );
}

#[test]
fn accepts_raw_pointer_equality_in_both_operand_orders() {
    let diagnostics = diagnostic_messages(
        r#"
fn shared() -> *const Int {
    return none
}

fn mutable() -> *mut Int {
    return none
}

fn main() -> Int {
    if shared() == mutable() {
        return 1
    }
    if mutable() == shared() {
        return 2
    }
    if shared() != mutable() {
        return 3
    }
    return 0
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "equality should not depend on operand order, got {diagnostics:?}"
    );
}

#[test]
fn rejects_none_equality_against_non_pointer_in_both_operand_orders() {
    for source in [
        r#"
fn main() -> Int {
    let value: Int = 1
    if value == none {
        return 1
    }
    return 0
}
"#,
        r#"
fn main() -> Int {
    let value: Int = 1
    if none == value {
        return 1
    }
    return 0
}
"#,
    ] {
        let diagnostics = diagnostic_messages(source);
        assert!(
            diagnostics.iter().any(|message| message
                == "`none` can only be compared against a raw pointer, found `Int`"),
            "expected `none` against `Int` to be rejected in both orders, got {diagnostics:?}"
        );
    }
}

#[test]
fn accepts_mutable_pointer_where_alias_pointee_const_pointer_is_expected() {
    let diagnostics = diagnostic_messages(
        r#"
type Alias = Int

struct Holder {
    pointer: *const Alias,
}

fn take(pointer: *const Alias) -> *const Alias {
    return pointer
}

fn main() -> Int {
    var value: Int = 1
    let mutable: *mut Int = unsafe { &value }
    let holder = Holder { pointer: mutable }
    let from_call = take(mutable)
    let items: [*const Alias; 2] = [mutable, mutable]
    let local: *const Alias = mutable
    return 0
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected `*mut Int` to coerce to `*const Alias` in every position, got {diagnostics:?}"
    );
}

#[test]
fn rejects_const_pointer_where_alias_pointee_mutable_pointer_is_expected() {
    let diagnostics = diagnostic_messages(
        r#"
type Alias = Int

struct Holder {
    pointer: *mut Alias,
}

fn take(pointer: *mut Alias) -> *mut Alias {
    return pointer
}

fn main() -> Int {
    let value: Int = 1
    let shared: *const Int = unsafe { &value }
    let holder = Holder { pointer: shared }
    let from_call = take(shared)
    let items: [*mut Alias; 2] = [shared, shared]
    let local: *mut Alias = shared
    return 0
}
"#,
    );

    assert!(
        diagnostics
            .iter()
            .filter(|message| message.contains("type mismatch"))
            .count()
            >= 4,
        "expected `*const Int` to be rejected for `*mut Alias` in every position, got {diagnostics:?}"
    );
}

#[test]
fn accepts_an_all_diverging_if_as_a_bottom_typed_binding() {
    let diagnostics = diagnostic_messages(
        r#"
fn pick(flag: Bool) -> Int {
    let value: Int = if flag {
        return 1
    } else {
        return 2
    }
    return value
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected the both-diverging `if` to type as a bottom value, got {diagnostics:?}"
    );
}

#[test]
fn accepts_an_all_diverging_match_as_a_bottom_typed_binding() {
    let diagnostics = diagnostic_messages(
        r#"
fn pick(flag: Bool) -> Int {
    let value: Int = match flag {
        true => { return 1 },
        false => { return 2 },
    }
    return value
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected the all-diverging `match` to type as a bottom value, got {diagnostics:?}"
    );
}

#[test]
fn accepts_a_match_with_one_diverging_arm_as_the_value_arms_type() {
    let diagnostics = diagnostic_messages(
        r#"
fn pick(flag: Bool) -> Int {
    return match flag {
        true => { return 7 },
        false => 42,
    }
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected the diverging arm to unify with the value arm, got {diagnostics:?}"
    );
}

#[test]
fn accepts_a_never_returning_call_arm_next_to_a_value_arm() {
    let diagnostics = diagnostic_messages(
        r#"
extern "c" fn exit(code: Int) -> Never

fn halt(code: Int) -> Never {
    exit(code);
}

fn pick(flag: Bool) -> Int {
    return match flag {
        true => halt(1),
        false => 42,
    }
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected a `Never`-returning arm to unify with the value arm, got {diagnostics:?}"
    );
}

#[test]
fn reports_two_live_match_arms_of_different_types() {
    let diagnostics = diagnostic_messages(
        r#"
fn pick(flag: Bool) -> Int {
    return match flag {
        true => 1,
        false => "two",
    }
}
"#,
    );

    assert!(
        diagnostics
            .iter()
            .any(|message| message.contains("match arms must produce a consistent type")),
        "expected the live-arm mismatch diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn accepts_sizeof_and_alignof_of_scalar_struct_and_pointer_types() {
    let diagnostics = diagnostic_messages(
        r#"
struct Pair {
    first: Int,
    second: U8,
}

fn main() -> Int {
    let a: Int = sizeof(Int)
    let b: Int = sizeof(U8)
    let c: Int = sizeof(Pair)
    let d: Int = sizeof(*mut Int)
    let e: Int = alignof(U16)
    let f: Int = alignof(Pair)
    return a + b + c + d + e + f
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected `sizeof`/`alignof` to type as `Int`, got {diagnostics:?}"
    );
}

#[test]
fn accepts_sizeof_of_a_generic_parameter() {
    let diagnostics = diagnostic_messages(
        r#"
fn width[T](value: T) -> Int {
    let unused: T = value
    return sizeof(T)
}

fn main() -> Int {
    return width(1) + width(true)
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected `sizeof(T)` inside a generic body to type as `Int`, got {diagnostics:?}"
    );
}

#[test]
fn accepts_sizeof_and_alignof_of_the_unit_type() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let size: Int = sizeof(())
    let align: Int = alignof(())
    return size + align
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected `sizeof(())` to type as `Int` (the unit type is a real empty tuple), got {diagnostics:?}"
    );
}

#[test]
fn rejects_sizeof_of_a_type_without_a_stored_value() {
    let messages = diagnostic_messages(
        r#"
fn main() -> Int {
    return sizeof(Never)
}
"#,
    );

    assert!(
        messages.iter().any(|message| message
            .contains("`sizeof` does not accept a type without a layout, found `Never`")),
        "expected the no-layout diagnostic for `sizeof(Never)`, got {messages:?}"
    );
}

#[test]
fn rejects_alignof_of_the_void_builtin_type() {
    let messages = diagnostic_messages(
        r#"
fn main() -> Int {
    return alignof(Void)
}
"#,
    );

    assert!(
        messages.iter().any(|message| message
            .contains("`alignof` does not accept a type without a layout, found `Void`")),
        "expected the no-layout diagnostic for `alignof(Void)`, got {messages:?}"
    );
}

#[test]
fn rejects_sizeof_of_a_callable_type() {
    let messages = diagnostic_messages(
        r#"
fn main() -> Int {
    return sizeof((Int) -> Int)
}
"#,
    );

    assert!(
        messages.iter().any(|message| message
            .contains("`sizeof` does not accept a type without a layout, found `(Int) -> Int`")),
        "expected the no-layout diagnostic for `sizeof((Int) -> Int)`, got {messages:?}"
    );
}

#[test]
fn accepts_unit_value_for_a_void_enum_payload() {
    let diagnostics = diagnostic_messages(
        r#"
enum Result[V, E] {
    Ok(V),
    Err(E),
}

fn ok() -> Result[Void, Int] {
    return Result.Ok(())
}

fn main() -> Int {
    return match ok() {
        Result.Ok(unit) => 42,
        Result.Err(reason) => reason,
    }
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics for `() -> Void` in an enum payload, got {diagnostics:?}"
    );
}

#[test]
fn rejects_mismatched_enum_payload_for_a_void_variant() {
    let diagnostics = diagnostic_messages(
        r#"
enum Result[V, E] {
    Ok(V),
    Err(E),
}

fn ok() -> Result[Void, Int] {
    return Result.Ok(1)
}

fn main() -> Int {
    return 42
}
"#,
    );

    assert!(
        diagnostics.iter().any(|diagnostic| diagnostic
            .contains("call argument has type mismatch: expected `Void`, found `Int`")),
        "expected a `Void`/`Int` payload mismatch, got {diagnostics:?}"
    );
}

#[test]
fn rejects_unit_value_for_a_void_local() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let unit: Void = ()
    return 42
}
"#,
    );

    assert!(
        diagnostics.iter().any(|diagnostic| diagnostic
            .contains("local binding value has type mismatch: expected `Void`, found `()`")),
        "expected the local binding diagnostic to stay, got {diagnostics:?}"
    );
}
