use ql_hir::lower_module as lower_hir;
use ql_mir::{lower_module as lower_mir, render_module};
use ql_parser::parse_source;
use ql_resolve::resolve_module;

fn rendered(source: &str) -> String {
    let ast = parse_source(source).expect("source should parse");
    let hir = lower_hir(&ast);
    let resolution = resolve_module(&hir);
    let mir = lower_mir(&hir, &resolution);
    render_module(&mir, &hir)
}

#[test]
fn omitted_parameter_default_is_inlined_as_a_named_argument() {
    let source = r#"
fn with_default(value: Int = 7) -> Int { return value }

fn main() -> Int {
    return with_default()
}
"#;
    let rendered = rendered(source);
    assert!(
        rendered.contains("with_default(value: 7)"),
        "the omitted argument should be inlined at the call site:\n{rendered}"
    );
}

#[test]
fn an_explicit_argument_is_not_duplicated_by_a_default() {
    let source = r#"
fn with_default(value: Int = 7) -> Int { return value }

fn main() -> Int {
    return with_default(3)
}
"#;
    let rendered = rendered(source);
    assert!(
        rendered.contains("with_default(3)"),
        "a supplied argument must stay the only argument:\n{rendered}"
    );
    assert!(
        !rendered.contains("value: 7"),
        "the default must not be appended when the caller supplied it:\n{rendered}"
    );
}

#[test]
fn a_named_argument_may_skip_a_defaulted_middle_parameter() {
    let source = r#"
fn pick(a: Int = 1, b: Int = 2, c: Int = 3) -> Int { return a + b + c }

fn main() -> Int {
    return pick(a: 5, c: 9)
}
"#;
    let rendered = rendered(source);
    assert!(
        rendered.contains("pick(a: 5, c: 9, b: 2)"),
        "the skipped middle parameter should be filled by name:\n{rendered}"
    );
}

#[test]
fn an_omitted_method_default_is_inlined_and_an_explicit_argument_is_kept_alone() {
    let source = r#"
struct Counter { value: Int }

impl Counter {
    fn bump(self, by: Int = 2) -> Int { return self.value + by }
}

fn main() -> Int {
    let counter = Counter { value: 10 }
    let first: Int = counter.bump(1)
    let second: Int = counter.bump()
    return first + second
}
"#;
    let rendered = rendered(source);
    assert!(
        rendered.contains("bump(l2(counter), 1)"),
        "the explicit method argument must not gain a default:\n{rendered}"
    );
    assert!(
        rendered.contains("bump(l2(counter), by: 2)"),
        "the omitted method argument should be inlined by name:\n{rendered}"
    );
}

#[test]
fn an_omitted_struct_field_default_is_inlined_in_the_literal() {
    let source = r#"
struct Config { retries: Int, timeout: Int = 30 }

fn main() -> Int {
    let config = Config { retries: 4 }
    return config.timeout
}
"#;
    let rendered = rendered(source);
    assert!(
        rendered.contains("Config { retries: 4, timeout: 30 }"),
        "the omitted field should be inlined from its default:\n{rendered}"
    );
}
