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
fn finds_a_method_of_a_generic_impl_block_through_an_instantiated_receiver() {
    assert_no_diagnostics(
        r#"
struct Pair[T] {
    first: T,
    second: T,
}

impl[T] Pair[T] {
    pub fn tag(self) -> Int {
        return 1
    }
}

fn main() -> Int {
    let pair: Pair[Int] = Pair { first: 1, second: 2 }
    return pair.tag()
}
"#,
    );
}

#[test]
fn accepts_a_generic_impl_method_whose_return_type_is_the_block_parameter() {
    assert_no_diagnostics(
        r#"
struct Pair[T] {
    first: T,
    second: T,
}

impl[T] Pair[T] {
    pub fn first_of(self) -> T {
        return self.first
    }
}

fn main() -> Int {
    let pair: Pair[Int] = Pair { first: 41, second: 2 }
    let value: Int = pair.first_of()
    return value + 1
}
"#,
    );
}

#[test]
fn accepts_a_generic_impl_method_that_assigns_through_a_typed_parameter() {
    assert_no_diagnostics(
        r#"
struct Pair[T] {
    first: T,
    second: T,
}

impl[T] Pair[T] {
    pub fn replace_first(var self, value: T) {
        self.first = value
    }
}

fn main() -> Int {
    var pair: Pair[Int] = Pair { first: 1, second: 2 }
    pair.replace_first(41);
    return pair.first + 1
}
"#,
    );
}

#[test]
fn finds_the_generic_impl_method_at_two_instantiations_of_one_type() {
    assert_no_diagnostics(
        r#"
struct Pair[T] {
    first: T,
    second: T,
}

impl[T] Pair[T] {
    pub fn tag(self) -> Int {
        return 1
    }
}

fn main() -> Int {
    let numbers: Pair[Int] = Pair { first: 1, second: 2 }
    let flags: Pair[Bool] = Pair { first: true, second: false }
    return numbers.tag() + flags.tag()
}
"#,
    );
}

#[test]
fn rejects_a_generic_impl_method_call_at_an_uninstantiated_receiver() {
    let messages = diagnostic_messages(
        r#"
struct Pair[T] {
    first: T,
    second: T,
}

impl[T] Pair[T] {
    pub fn tag(self) -> Int {
        return 1
    }
}

fn main() -> Int {
    let pair = Pair { first: 1, second: 2 }
    return pair.tag()
}
"#,
    );
    assert!(
        messages
            .iter()
            .any(|message| message.contains("unknown member `tag`")),
        "{messages:#?}"
    );
}

#[test]
fn substitutes_the_block_parameter_into_a_method_call_return_type() {
    assert_no_diagnostics(
        r#"
struct Pair[T] {
    first: T,
    second: T,
}

impl[T] Pair[T] {
    pub fn first_of(self) -> T {
        return self.first
    }
}

fn main() -> Int {
    let pair: Pair[Int] = Pair { first: 41, second: 2 }
    return pair.first_of() + 1
}
"#,
    );
}
