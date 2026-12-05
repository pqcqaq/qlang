//! S1 并发表面的语法测试：`go` 前缀表达式与 `scope { .. }` 块表达式。
//!
//! `go` / `scope` 是上下文关键字：只有出现在表达式前缀位置（`go` 后跟表达式、
//! `scope` 后跟 `{`）时才当作并发语法，避免破坏已有标识符和方法名。

use ql_parser::parse_source;

#[test]
fn parses_handle_and_statement_go_forms() {
    let source = r#"
fn work(value: Int) -> Int {
    return value
}

fn main() -> Int {
    let handle = go work(1)
    go work(2);
    return handle.join()
}
"#;

    parse_source(source).expect("both `go` forms should parse");
}

#[test]
fn rejects_go_operand_that_is_not_a_call() {
    let errors = parse_source("fn main() -> Int { go 1 + 2; return 0 }")
        .expect_err("`go` must take a call operand");
    assert!(
        errors.iter().any(|error| error
            .message
            .contains("`go` expects a function call as its operand")),
        "unexpected parse errors: {errors:?}"
    );
}

#[test]
fn rejects_go_operand_with_trailing_operator() {
    // `go f(1) + 1` 必须先整体解析操作数再校验，否则会被误读成 `(go f(1)) + 1`。
    let errors = parse_source("fn main() -> Int { let value = go work(1) + 1; return value }")
        .expect_err("`go` operand must be exactly one call");
    assert!(
        errors.iter().any(|error| error
            .message
            .contains("`go` expects a function call as its operand")),
        "unexpected parse errors: {errors:?}"
    );
}

#[test]
fn parses_scope_expression_with_tail_value_and_nesting() {
    let source = r#"
fn work() -> Int {
    return 1
}

fn main() -> Int {
    let value = scope {
        go work();
        scope {
            7
        }
    }
    return value
}
"#;

    parse_source(source).expect("nested `scope` expressions should parse");
}

#[test]
fn parses_scope_statement_without_semicolon() {
    let source = r#"
fn work() -> Int {
    return 1
}

fn main() -> Int {
    scope {
        go work();
    }
    return 0
}
"#;

    parse_source(source).expect("`scope` is block-shaped and may stand as a statement");
}

#[test]
fn keeps_scope_usable_as_a_member_name() {
    let source = r#"
struct Op {
    value: Int,
}

extend Op {
    fn scope(self) -> Int {
        return self.value
    }
}

fn main() -> Int {
    let op = Op { value: 1 }
    return op.scope()
}
"#;

    parse_source(source).expect("`scope` must stay usable as a method name");
}
