mod support;

use support::diagnostic_messages;

const OUTCOME: &str = r#"
enum Outcome[T, E] {
    Ok(T),
    Err(E),
}
"#;

fn source(body: &str) -> String {
    format!("{OUTCOME}\n{body}")
}

#[test]
fn accepts_a_result_propagation() {
    let diagnostics = diagnostic_messages(&source(
        r#"
fn helper() -> Outcome[Int, Int] {
    return Outcome.Ok(1)
}

fn run() -> Outcome[Int, Int] {
    let value: Int = helper()?
    return Outcome.Ok(value)
}

fn main() -> Int {
    return 0
}
"#,
    ));

    assert_eq!(diagnostics, Vec::<String>::new());
}

#[test]
fn accepts_an_option_propagation() {
    let diagnostics = diagnostic_messages(
        r#"
enum Maybe[T] {
    Some(T),
    None,
}

fn helper() -> Maybe[Int] {
    return Maybe.Some(1)
}

fn run() -> Maybe[Int] {
    let value: Int = helper()?
    return Maybe.Some(value)
}

fn main() -> Int {
    return 0
}
"#,
    );

    assert_eq!(diagnostics, Vec::<String>::new());
}

#[test]
fn rejects_question_mark_on_a_value_that_is_not_fallible() {
    let diagnostics = diagnostic_messages(&source(
        r#"
fn helper() -> Int {
    return 1
}

fn run() -> Outcome[Int, Int] {
    let value: Int = helper()?
    return Outcome.Ok(value)
}

fn main() -> Int {
    return 0
}
"#,
    ));

    assert_eq!(
        diagnostics,
        vec!["the `?` operator expects a `Result` or `Option` value, found `Int`".to_owned()]
    );
}

#[test]
fn rejects_question_mark_in_a_function_that_cannot_return_early() {
    let diagnostics = diagnostic_messages(&source(
        r#"
fn helper() -> Outcome[Int, Int] {
    return Outcome.Ok(1)
}

fn run() -> Int {
    let value: Int = helper()?
    return value
}

fn main() -> Int {
    return 0
}
"#,
    ));

    assert_eq!(
        diagnostics,
        vec![
            "the `?` operator can only be used in a function that returns a `Result` or `Option`, \
but this function returns `Int`"
                .to_owned()
        ]
    );
}

#[test]
fn rejects_question_mark_that_would_change_the_error_type() {
    let diagnostics = diagnostic_messages(&source(
        r#"
enum Failure {
    Code(Int),
}

fn helper() -> Outcome[Int, Failure] {
    return Outcome.Ok(1)
}

fn run() -> Outcome[Int, Int] {
    let value: Int = helper()?
    return Outcome.Ok(value)
}

fn main() -> Int {
    return 0
}
"#,
    ));

    assert_eq!(
        diagnostics,
        vec![
            "the `?` operator returns the error unchanged, but `Outcome[Int, Failure]` carries \
`Failure` while this function returns `Outcome[Int, Int]`, whose error type is `Int`"
                .to_owned()
        ]
    );
}

#[test]
fn rejects_question_mark_that_propagates_a_different_enum() {
    let diagnostics = diagnostic_messages(
        r#"
enum Outcome[T, E] {
    Ok(T),
    Err(E),
}

enum Maybe[T] {
    Some(T),
    None,
}

fn helper() -> Outcome[Int, Int] {
    return Outcome.Ok(1)
}

fn run() -> Maybe[Int] {
    let value: Int = helper()?
    return Maybe.Some(value)
}

fn main() -> Int {
    return 0
}
"#,
    );

    assert_eq!(
        diagnostics,
        vec![
            "the `?` operator cannot propagate `Outcome[Int, Int]` from a function that returns \
`Maybe[Int]`"
                .to_owned()
        ]
    );
}
