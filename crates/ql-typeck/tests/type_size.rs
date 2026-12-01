mod support;

use support::diagnostic_messages;

#[test]
fn reports_a_struct_that_embeds_itself_by_value() {
    let diagnostics = diagnostic_messages(
        r#"
struct S { s: S }
"#,
    );

    assert_eq!(
        diagnostics,
        vec!["recursive type `S` has infinite size; the cycle is S.s -> S"]
    );
}

#[test]
fn reports_by_value_mutual_recursion_once() {
    let diagnostics = diagnostic_messages(
        r#"
struct A { b: B }
struct B { a: A }
"#,
    );

    assert_eq!(
        diagnostics,
        vec!["recursive type `A` has infinite size; the cycle is A.b -> B.a -> A"]
    );
}

#[test]
fn reports_an_enum_variant_that_embeds_its_enum_by_value() {
    let diagnostics = diagnostic_messages(
        r#"
enum E { Leaf, Next(E) }
"#,
    );

    assert_eq!(
        diagnostics,
        vec!["recursive type `E` has infinite size; the cycle is E.Next -> E"]
    );
}

#[test]
fn reports_a_cycle_through_a_generic_wrapper() {
    let diagnostics = diagnostic_messages(
        r#"
struct Wrap[T] { value: T }
struct A { w: Wrap[A] }
"#,
    );

    assert_eq!(
        diagnostics,
        vec!["recursive type `A` has infinite size; the cycle is A.w -> Wrap.value -> A"]
    );
}

#[test]
fn reports_a_cycle_hidden_under_an_array_or_tuple_field() {
    let diagnostics = diagnostic_messages(
        r#"
struct S { pairs: [(S, Int); 4] }
"#,
    );

    assert_eq!(
        diagnostics,
        vec!["recursive type `S` has infinite size; the cycle is S.pairs -> S"]
    );
}

#[test]
fn accepts_recursion_through_a_raw_pointer() {
    let diagnostics = diagnostic_messages(
        r#"
struct Node { next: *mut Node, value: Int }
struct AlsoNode { next: *const AlsoNode }
"#,
    );

    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn accepts_recursion_through_a_task_handle() {
    let diagnostics = diagnostic_messages(
        r#"
struct Spawner { inner: Task[Int] }
"#,
    );

    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn accepts_by_value_nesting_that_does_not_loop() {
    let diagnostics = diagnostic_messages(
        r#"
struct Inner { value: Int }
struct Middle { inner: Inner }
struct Outer { middle: Middle, more: [Inner; 8] }
"#,
    );

    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}
