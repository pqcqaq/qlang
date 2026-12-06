mod support;

use support::{diagnostic_messages, rendered_diagnostics};

const TRAIT_WITH_DEFAULT: &str = r#"
trait Named {
    fn name(self) -> Int;
    fn loud(self) -> Int {
        return self.name() + 1
    }
}

struct Value {
    n: Int,
}

impl Named for Value {
    fn name(self) -> Int {
        return self.n
    }
}
"#;

#[test]
fn resolves_a_trait_default_method_on_an_implementing_type() {
    let source = format!(
        "{TRAIT_WITH_DEFAULT}

fn run(value: Value) -> Int {{
    return value.loud()
}}
"
    );

    let messages = diagnostic_messages(&source);
    assert!(messages.is_empty(), "{messages:#?}");
}

#[test]
fn resolves_a_trait_default_method_through_a_generic_bound() {
    let source = format!(
        "{TRAIT_WITH_DEFAULT}

fn run[T: Named](value: T) -> Int {{
    return value.loud()
}}
"
    );

    let messages = diagnostic_messages(&source);
    assert!(messages.is_empty(), "{messages:#?}");
}

#[test]
fn a_method_the_trait_does_not_declare_is_still_unknown() {
    let source = format!(
        "{TRAIT_WITH_DEFAULT}

fn run(value: Value) -> Int {{
    return value.quiet()
}}
"
    );

    let rendered = rendered_diagnostics(&source);
    assert!(
        rendered.contains("error: sample.ql:21:12: unknown member `quiet` on type `Value`"),
        "{rendered}"
    );
}

#[test]
fn an_implementation_that_restates_the_default_method_wins() {
    let source = r#"
trait Named {
    fn name(self) -> Int;
    fn loud(self) -> Int {
        return self.name() + 1
    }
}

struct Value {
    n: Int,
}

impl Named for Value {
    fn name(self) -> Int {
        return self.n
    }
    fn loud(self) -> Int {
        return self.n + 2
    }
}

fn run(value: Value) -> Int {
    return value.loud()
}
"#;

    let messages = diagnostic_messages(source);
    assert!(messages.is_empty(), "{messages:#?}");
}

#[test]
fn a_receiver_type_that_implements_no_trait_gets_no_default_method() {
    let source = r#"
trait Named {
    fn name(self) -> Int;
    fn loud(self) -> Int {
        return self.name() + 1
    }
}

struct Value {
    n: Int,
}

fn run(value: Value) -> Int {
    return value.loud()
}
"#;

    let rendered = rendered_diagnostics(source);
    assert!(
        rendered.contains("error: sample.ql:14:12: unknown member `loud` on type `Value`"),
        "{rendered}"
    );
}

#[test]
fn a_call_that_does_not_implement_the_bound_is_reported() {
    let source = r#"
trait Named {
    fn name(self) -> Int;
}

struct Value {
    n: Int,
}

fn shout[T: Named](value: T) -> Int {
    return value.name()
}

fn main() -> Int {
    let value: Value = Value { n: 1 }
    return shout(value)
}
"#;

    let rendered = rendered_diagnostics(source);
    assert!(
        rendered.contains(
            "error: sample.ql:16:18: type `Value` does not implement `Named`, which the bound on `T` requires"
        ),
        "{rendered}"
    );
    assert!(
        rendered.contains("argument has no matching `impl`"),
        "{rendered}"
    );
}

#[test]
fn a_call_that_implements_the_bound_is_accepted() {
    let source = r#"
trait Named {
    fn name(self) -> Int;
}

struct Value {
    n: Int,
}

impl Named for Value {
    fn name(self) -> Int {
        return self.n
    }
}

fn shout[T: Named](value: T) -> Int {
    return value.name()
}

fn main() -> Int {
    let value: Value = Value { n: 1 }
    return shout(value)
}
"#;

    let messages = diagnostic_messages(source);
    assert!(messages.is_empty(), "{messages:#?}");
}

#[test]
fn a_generic_bound_method_the_trait_does_not_declare_is_reported() {
    let source = r#"
trait Named {
    fn name(self) -> Int;
}

fn run[T: Named](value: T) -> Int {
    return value.quiet()
}
"#;

    let rendered = rendered_diagnostics(source);
    assert!(
        rendered.contains("error: sample.ql:7:12: unknown member `quiet` on type parameter `T`"),
        "{rendered}"
    );
    assert!(rendered.contains("declare no such method"), "{rendered}");
}
#[test]
fn resolves_a_generic_impl_default_method_on_its_instantiated_receiver() {
    let source = r#"
trait Named {
    fn name(self) -> Int;
    fn label(self) -> Int {
        return self.name() + 1
    }
}

struct Pair[T] {
    value: T,
}

impl[T] Named for Pair[T] {
    fn name(self) -> Int {
        return 20
    }
}

fn shout[T: Named](value: T) -> Int {
    return value.label()
}

fn main() -> Int {
    let numbers: Pair[Int] = Pair { value: 1 }
    let flags: Pair[Bool] = Pair { value: true }
    return numbers.label() + shout(flags)
}
"#;

    let messages = diagnostic_messages(source);
    assert!(messages.is_empty(), "{messages:#?}");
}

#[test]
fn a_generic_impl_that_restates_the_default_method_still_resolves() {
    let source = r#"
trait Named {
    fn name(self) -> Int;
    fn label(self) -> Int {
        return self.name() + 1
    }
}

struct Pair[T] {
    value: T,
}

impl[T] Named for Pair[T] {
    fn name(self) -> Int {
        return 20
    }
    fn label(self) -> Int {
        return self.name() + 2
    }
}

fn main() -> Int {
    let numbers: Pair[Int] = Pair { value: 1 }
    return numbers.label()
}
"#;

    let messages = diagnostic_messages(source);
    assert!(messages.is_empty(), "{messages:#?}");
}
