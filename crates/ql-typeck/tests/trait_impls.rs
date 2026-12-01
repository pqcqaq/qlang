mod support;

use support::{diagnostic_messages, diagnostics, rendered_diagnostics};

#[test]
fn reports_missing_trait_method_at_impl_header() {
    let source = r#"
trait Score {
    fn score(self) -> Int
    fn bonus(self) -> Int
}

struct Counter {
    value: Int,
}

impl Score for Counter {
    fn score(self) -> Int {
        return self.value
    }
}
"#;
    let messages = diagnostic_messages(source);
    assert!(
        messages.contains(&"missing method `bonus` in `impl Score for Counter`".to_owned()),
        "{messages:#?}"
    );

    let rendered = rendered_diagnostics(source);
    assert!(
        rendered
            .contains("error: sample.ql:11:1: missing method `bonus` in `impl Score for Counter`"),
        "{rendered}"
    );
    assert!(
        rendered.contains("declared by the trait here"),
        "{rendered}"
    );
}

#[test]
fn reports_mismatched_trait_method_signature() {
    let source = r#"
trait Score {
    fn score(self) -> Int
}

struct Counter {
    value: Int,
}

impl Score for Counter {
    fn score(self) -> Bool {
        return true
    }
}
"#;
    let messages = diagnostic_messages(source);
    let mismatch = messages
        .iter()
        .find(|message| message.starts_with("method `score` in `impl Score for Counter`"))
        .unwrap_or_else(|| panic!("expected a signature mismatch, got {messages:#?}"));
    assert!(
        mismatch.contains("trait declares `fn score(self) -> Int`"),
        "{mismatch}"
    );
    assert!(
        mismatch.contains("implementation declares `fn score(self) -> Bool`"),
        "{mismatch}"
    );
}

#[test]
fn reports_mismatched_parameter_list_not_only_the_return_type() {
    let source = r#"
trait Scale {
    fn scale(self, factor: Int) -> Int
}

struct Counter {
    value: Int,
}

impl Scale for Counter {
    fn scale(self, factor: Bool) -> Int {
        return self.value
    }
}
"#;
    let messages = diagnostic_messages(source);
    assert!(
        messages.iter().any(|message| message.contains(
            "trait declares `fn scale(self, factor: Int) -> Int`, \
             implementation declares `fn scale(self, factor: Bool) -> Int`"
        )),
        "{messages:#?}"
    );
}

#[test]
fn reports_mismatched_receiver_kind() {
    let source = r#"
trait Consume {
    fn consume(move self) -> Int
}

struct Counter {
    value: Int,
}

impl Consume for Counter {
    fn consume(var self) -> Int {
        return self.value
    }
}
"#;
    let messages = diagnostic_messages(source);
    assert!(
        messages
            .iter()
            .any(|message| message.contains("trait declares `fn consume(move self) -> Int`")),
        "{messages:#?}"
    );
}

#[test]
fn reports_duplicate_impl_and_keeps_the_first_one_resolving() {
    let source = r#"
trait Score {
    fn score(self) -> Int
}

struct Counter {
    value: Int,
}

impl Score for Counter {
    fn score(self) -> Int {
        return self.value
    }
}

impl Score for Counter {
    fn score(self) -> Int {
        return self.value + 1
    }
}

fn main() -> Int {
    let counter = Counter { value: 3 }
    return counter.score()
}
"#;
    let messages = diagnostic_messages(source);
    assert!(
        messages.contains(&"conflicting implementations of `Score` for `Counter`".to_owned()),
        "{messages:#?}"
    );
    // The duplicate is reported once, at the second header: the call site must
    // still resolve against the first, now only, implementation.
    assert!(
        !messages
            .iter()
            .any(|message| message.contains("ambiguous method")),
        "a reported duplicate must not leave the call site ambiguous: {messages:#?}"
    );
    assert_eq!(
        messages
            .iter()
            .filter(|message| message.starts_with("conflicting implementations"))
            .count(),
        1,
        "{messages:#?}"
    );
}

#[test]
fn reports_duplicate_generic_impl_and_accepts_distinct_targets() {
    let source = r#"
trait Convert[T] {
    fn convert(self, value: T) -> T
}

struct Box[T] {
    inner: T,
}

struct Pair[T] {
    inner: T,
}

impl[T] Convert[T] for Box[T] {
    fn convert(self, value: T) -> T {
        return value
    }
}

impl[T] Convert[T] for Box[T] {
    fn convert(self, value: T) -> T {
        return value
    }
}
"#;
    let messages = diagnostic_messages(source);
    assert!(
        messages
            .iter()
            .any(|message| message
                .starts_with("conflicting implementations of `Convert` for `Box[T]`")),
        "{messages:#?}"
    );

    let distinct = r#"
trait Convert[T] {
    fn convert(self, value: T) -> T
}

struct Box[T] {
    inner: T,
}

struct Pair[T] {
    inner: T,
}

impl[T] Convert[T] for Box[T] {
    fn convert(self, value: T) -> T {
        return value
    }
}

impl[T] Convert[T] for Pair[T] {
    fn convert(self, value: T) -> T {
        return value
    }
}
"#;
    assert!(
        diagnostics(distinct).is_empty(),
        "one trait implemented for two distinct types is fine: {:#?}",
        diagnostic_messages(distinct)
    );
}

#[test]
fn reports_a_method_the_trait_does_not_declare() {
    let source = r#"
trait Named {
    fn name(self) -> Int
}

struct Point {}

impl Named for Point {
    fn name(self) -> Int {
        return 0
    }

    fn rename(self) -> Int {
        return 1
    }
}
"#;
    let messages = diagnostic_messages(source);
    assert!(
        messages.contains(&"method `rename` is not a member of trait `Named`".to_owned()),
        "{messages:#?}"
    );
}

#[test]
fn accepts_a_trait_method_that_carries_a_default_body() {
    // A trait method with a body is provided for free, so an implementation that
    // repeats only the bodyless methods is complete.
    let source = r#"
trait Named {
    fn name(self) -> Int
    fn tag(self) -> Int {
        return 1
    }
}

struct Point {}

impl Named for Point {
    fn name(self) -> Int {
        return 0
    }
}
"#;
    assert!(
        diagnostics(source).is_empty(),
        "{:#?}",
        diagnostic_messages(source)
    );
}

#[test]
fn reports_the_wrong_number_of_trait_generic_arguments() {
    let source = r#"
trait Convert[T] {
    fn convert(self, value: T) -> T
}

struct Box[T] {
    inner: T,
}

impl Convert for Box[Int] {
    fn convert(self, value: Int) -> Int {
        return value
    }
}
"#;
    let messages = diagnostic_messages(source);
    assert!(
        messages.contains(
            &"trait `Convert` takes 1 generic argument(s), but this implementation passes 0"
                .to_owned()
        ),
        "{messages:#?}"
    );
}

#[test]
fn accepts_a_trait_that_no_one_implements() {
    // A trait with no implementation is not an error: there is no "must be
    // used" lint.
    let source = r#"
trait Unused {
    fn unused(self) -> Int
}

fn main() -> Int {
    return 0
}
"#;
    assert!(
        diagnostics(source).is_empty(),
        "{:#?}",
        diagnostic_messages(source)
    );
}
