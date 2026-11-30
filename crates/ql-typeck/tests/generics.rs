mod support;

use support::diagnostic_messages;

fn assert_no_diagnostics(source: &str) {
    let diagnostics = diagnostic_messages(source);
    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn substitutes_type_parameter_of_a_single_generic_call() {
    assert_no_diagnostics(
        r#"
fn pick[T](left: T, right: T) -> T {
    return left
}

fn main() -> Int {
    let a = pick(41, 0) + 1
    return a
}
"#,
    );
}

#[test]
fn substitutes_element_type_through_a_fixed_array_parameter() {
    assert_no_diagnostics(
        r#"
fn first[T, N](values: [T; N]) -> T {
    return values[0]
}

fn main() -> Int {
    let b = first([1, 2]) + 1
    return b
}
"#,
    );
}

#[test]
fn substitutes_element_type_with_a_fallback_parameter() {
    assert_no_diagnostics(
        r#"
fn first_or[T, N](values: [T; N], fallback: T) -> T {
    if N > 0 {
        return values[0]
    }
    return fallback
}

fn main() -> Int {
    let c = first_or([41, 2], 0) + 1
    return c
}
"#,
    );
}

#[test]
fn substitutes_enum_type_argument_into_the_return_type() {
    assert_no_diagnostics(
        r#"
enum Option[T] {
    None,
    Some(T),
}

fn unwrap_or[T](item: Option[T], fallback: T) -> T {
    return match item {
        Option.Some(value) => value,
        Option.None => fallback,
    }
}

fn main() -> Int {
    let filled: Option[Int] = Option.Some(41)
    let d = unwrap_or(filled, 40) + 1
    return d
}
"#,
    );
}

#[test]
fn substitutes_both_generic_arguments_into_the_return_type() {
    assert_no_diagnostics(
        r#"
enum Result[T, E] {
    Ok(T),
    Err(E),
}

fn value_or[T, E](result: Result[T, E], fallback: T) -> T {
    return match result {
        Result.Ok(value) => value,
        Result.Err(_) => fallback,
    }
}

fn main() -> Int {
    let ok: Result[Int, Bool] = Result.Ok(41)
    let v = value_or(ok, 0) + 1
    return v
}
"#,
    );
}

#[test]
fn substitutes_array_length_generic_into_a_returned_array() {
    assert_no_diagnostics(
        r#"
fn duplicate[T, N](values: [T; N]) -> [T; N] {
    return values
}

fn main() -> Int {
    let values = duplicate([1, 2, 3])
    return values[0]
}
"#,
    );
}

#[test]
fn substitutes_through_a_pointer_parameter() {
    assert_no_diagnostics(
        r#"
fn load[T](value: *const T) -> T {
    return unsafe { *value }
}

fn main() -> Int {
    let x = 41
    let p: *const Int = unsafe { &x }
    return load(p) + 1
}
"#,
    );
}

#[test]
fn substitutes_through_a_named_parameter_type() {
    assert_no_diagnostics(
        r#"
enum Option[T] {
    None,
    Some(T),
}

fn unwrap[T](item: Option[T]) -> T {
    return match item {
        Option.Some(value) => value,
        Option.None => 0,
    }
}

fn main() -> Int {
    let filled: Option[Int] = Option.Some(41)
    return unwrap(filled) + 1
}
"#,
    );
}

#[test]
fn keeps_the_type_parameter_when_the_argument_type_is_unknown() {
    let diagnostics = diagnostic_messages(
        r#"
fn pick[T](left: T, right: T) -> T {
    return left
}

fn main() -> Int {
    let a = pick(unknown_left, unknown_right)
    return a + 1
}
"#,
    );

    // Arguments whose type is unknown bind nothing, so the result keeps `T`.
    // Were it widened to `Ty::Unknown` the arithmetic would type-check
    // silently instead.
    assert!(
        diagnostics
            .iter()
            .any(|message| message.contains("found `T` and `Int`")),
        "expected the unbound type parameter to stay `T`, got {diagnostics:?}"
    );
}

#[test]
fn keeps_the_type_parameter_when_two_arguments_disagree() {
    let diagnostics = diagnostic_messages(
        r#"
fn pick[T](left: T, right: T) -> T {
    return left
}

fn main() -> Int {
    let a: Int = pick(41, true)
    return a
}
"#,
    );

    // Disagreeing arguments leave `T` unbound; `T` still accepts either
    // argument type, so this reports nothing rather than guessing one of them.
    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn keeps_the_type_parameter_of_a_generic_struct_field() {
    let diagnostics = diagnostic_messages(
        r#"
struct Box[T] {
    value: T,
}

fn make[T](value: T) -> Box[T] {
    return Box { value }
}

fn main() -> Int {
    let boxed: Box[Int] = make(41)
    return boxed.value + 1
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn substitutes_a_generic_async_return_type_inside_the_task_handle() {
    assert_no_diagnostics(
        r#"
async fn pick_async[T](left: T, right: T) -> T {
    return left
}

async fn main() -> Int {
    let a = await pick_async(41, 0)
    return a + 1
}
"#,
    );
}
