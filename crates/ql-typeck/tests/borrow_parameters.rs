mod support;

use support::diagnostic_messages;

fn messages(source: &str) -> String {
    diagnostic_messages(source).join("\n")
}

#[test]
fn borrow_parameter_reads_and_forwards_without_unsafe() {
    let source = r#"
fn total(value: &Int) -> Int {
    return *value + *value
}

fn forward(value: &Int) -> Int {
    return total(value) + total(value)
}

fn main() -> Int {
    var base = 21
    return forward(&base)
}
"#;

    assert_eq!(
        diagnostic_messages(source),
        Vec::<String>::new(),
        "reading through a `&T` parameter, and forwarding it to another `&T` parameter, \
         must not need an `unsafe` block"
    );
}

#[test]
fn borrow_parameter_accepts_projected_places_and_named_arguments() {
    let source = r#"
struct Pair {
    first: Int,
    second: Int,
}

fn total(value: &Int) -> Int {
    return *value
}

fn main() -> Int {
    let pair = Pair { first: 20, second: 22 }
    return total(value: &pair.first) + total(&pair.second)
}
"#;

    assert_eq!(
        diagnostic_messages(source),
        Vec::<String>::new(),
        "a `&T` argument may borrow a field projection, as a positional or a named argument"
    );
}

#[test]
fn borrow_argument_must_be_spelled_as_a_borrow() {
    let source = r#"
fn total(value: &Int) -> Int {
    return *value
}

fn main() -> Int {
    let base = 1
    return total(base)
}
"#;

    let messages = messages(source);
    assert!(
        messages.contains("expected a borrow `&Int` for this argument"),
        "expected a borrow diagnostic, got:\n{messages}"
    );
    assert!(
        messages.contains("found `Int`"),
        "the diagnostic should name the value that was passed, got:\n{messages}"
    );
}

#[test]
fn borrow_argument_must_name_a_place() {
    let source = r#"
fn total(value: &Int) -> Int {
    return *value
}

fn main() -> Int {
    return total(&41)
}
"#;

    let messages = messages(source);
    assert!(
        messages.contains("cannot borrow this expression"),
        "expected a non-place borrow diagnostic, got:\n{messages}"
    );
}

#[test]
fn borrow_parameter_cannot_be_returned() {
    let source = r#"
fn leak(value: &Int) -> *const Int {
    return value
}

fn main() -> Int {
    return 0
}
"#;

    let messages = messages(source);
    assert!(
        messages.contains("cannot return a borrow"),
        "expected a borrow escape diagnostic, got:\n{messages}"
    );
}

#[test]
fn borrow_parameter_is_not_an_owned_value() {
    let source = r#"
fn total(value: &Int) -> Int {
    return value
}
"#;

    let messages = messages(source);
    assert!(
        messages.contains("expected `Int`") && messages.contains("*const Int"),
        "a `&T` parameter must not type as `T`, got:\n{messages}"
    );
}

#[test]
fn borrow_parameter_cannot_be_passed_to_an_owned_parameter() {
    let source = r#"
fn plain(value: Int) -> Int {
    return value
}

fn forward(value: &Int) -> Int {
    return plain(value)
}
"#;

    let messages = messages(source);
    assert!(
        messages.contains("*const Int"),
        "a `&T` parameter must not be passable as an owned `T`, got:\n{messages}"
    );
}

#[test]
fn borrow_parameter_is_read_only_even_inside_unsafe() {
    let source = r#"
fn write(value: &Int) -> Int {
    unsafe {
        *value = 1;
    }
    return 0
}
"#;

    let messages = messages(source);
    assert!(
        messages.contains("cannot write through a `*const` pointer"),
        "a `&T` parameter must stay read-only, got:\n{messages}"
    );
}
