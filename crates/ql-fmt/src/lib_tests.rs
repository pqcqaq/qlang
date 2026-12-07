use std::fs;
use std::path::PathBuf;

use super::format_source;

fn fixture(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/parser")
        .join(path)
}

fn fmt_fixture(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/fmt")
        .join(path)
}

/// Reading a fixture with normalized line endings, like the other `fmt`
/// fixture tests do, so the sources compare byte for byte across checkouts.
fn read_fmt_fixture(path: &str) -> String {
    fs::read_to_string(fmt_fixture(path))
        .expect("read fmt fixture")
        .replace("\r\n", "\n")
}

fn assert_format_stable(path: &str) {
    let source = fs::read_to_string(fixture(path)).expect("read pass fixture");
    let formatted = format_source(&source).expect("format first pass");
    let reformatted = format_source(&formatted).expect("format second pass");

    assert_eq!(formatted, reformatted);
}

#[test]
fn formatting_is_stable_for_basic_fixture() {
    assert_format_stable("pass/basic.ql");
}

#[test]
fn formatting_is_stable_for_control_flow_fixture() {
    assert_format_stable("pass/control_flow.ql");
}

#[test]
fn formatting_is_stable_for_phase1_declarations_fixture() {
    let source =
        fs::read_to_string(fixture("pass/phase1_declarations.ql")).expect("read pass fixture");
    let formatted = format_source(&source).expect("format first pass");
    let reformatted = format_source(&formatted).expect("format second pass");

    assert_eq!(formatted, reformatted);
    assert!(formatted.contains("pub trait Writer[T: io.Flush]"));
    assert!(formatted.contains("self.value = value"));
    assert!(formatted.contains("pub extern \"c\" {"));
    assert!(formatted.contains("fn strlen(ptr: *const U8) -> USize"));
    assert!(formatted.contains("extern \"c\" pub unsafe fn q_add"));
    assert!(formatted.contains("pub struct Tagged {\n    `type`: String,\n}"));
    assert!(formatted.contains("let _value = `type`"));
    assert!(formatted.contains("opaque type UserId = U64"));
}

#[test]
fn formatter_round_trips_extern_function_definitions() {
    let formatted = format_source(
        r#"
extern "c" pub fn q_add(left: Int, right: Int) -> Int {
return left + right
}
"#,
    )
    .expect("format extern definition");
    let reformatted = format_source(&formatted).expect("format extern definition again");

    assert_eq!(formatted, reformatted);
    assert!(formatted.contains("extern \"c\" pub fn q_add"));
    assert!(formatted.contains("{\n    return left + right\n}"));
}

#[test]
fn formatter_escapes_keyword_identifiers() {
    let formatted = format_source(
        r#"
fn keyword_passthrough(`type`: String) -> String {
let _value = `type`
return _value
}
"#,
    )
    .expect("format keyword identifiers");

    assert!(formatted.contains("fn keyword_passthrough(`type`: String) -> String"));
    assert!(formatted.contains("let _value = `type`"));
}

#[test]
fn formatter_preserves_single_element_tuples() {
    let formatted = format_source(
        r#"
fn tupled(value: (Int,)) -> (Int,) {
let single = (value,)
return single
}
"#,
    )
    .expect("format tuple forms");
    let reformatted = format_source(&formatted).expect("format tuple forms again");

    assert_eq!(formatted, reformatted);
    assert!(formatted.contains("fn tupled(value: (Int,)) -> (Int,)"));
    assert!(formatted.contains("let single = (value,)"));
}

#[test]
fn formatter_preserves_array_type_syntax() {
    let formatted = format_source(
        r#"
fn takes(values:[Int;0x3])->[Int;0x3]{
return values
}
"#,
    )
    .expect("format array types");
    let reformatted = format_source(&formatted).expect("format array types again");

    assert_eq!(formatted, reformatted);
    assert!(formatted.contains("fn takes(values: [Int; 0x3]) -> [Int; 0x3]"));
}
#[test]
fn formatter_keeps_block_shaped_statements_semicolon_free() {
    let formatted = format_source(
        r#"
fn main() -> Int {
    var s = 0
    if s == 0 { s = 1 }
    s = 2
    match s { _ => { s = 3 } }
    unsafe { s = 4 }
    { s = 5 }
    return s
}
"#,
    )
    .expect("format block-shaped statements");
    let reformatted = format_source(&formatted).expect("format block-shaped statements again");

    assert_eq!(formatted, reformatted);
    assert!(formatted.contains("    if s == 0 {\n        s = 1\n    }\n    s = 2"));
    assert!(formatted.contains("    unsafe {\n        s = 4\n    }\n    {\n        s = 5\n    }"));
    assert!(!formatted.contains("};"));
}

#[test]
fn formats_go_and_scope_concurrency_forms() {
    let source = r#"
fn helper(value:Int)->Int{return value}

fn main()->Int{
let handle=go helper(1)
let value=scope{
go helper(2);
7
}
return handle.join()+value
}
"#;
    let formatted = format_source(source).expect("format go/scope source");
    let reformatted = format_source(&formatted).expect("format go/scope source again");

    assert_eq!(formatted, reformatted, "formatting should be a fixed point");
    assert!(
        formatted.contains("let handle = go helper(1)"),
        "expected handle-form `go` on the right-hand side, got {formatted}"
    );
    assert!(
        formatted.contains("let value = scope {\n        go helper(2);\n        7\n    }"),
        "expected statement-form `go` plus block tail inside `scope`, got {formatted}"
    );
    assert!(
        formatted.contains("return handle.join() + value"),
        "expected the task first-class method to format in place, got {formatted}"
    );
}

#[test]
fn formats_sizeof_and_alignof_as_type_operand_builtins() {
    let source = r#"
fn main()->Int{
let a:Int=sizeof(Int)
let b:Int=alignof( *mut

   Pair )
let c:Int=sizeof([U8;4])
return a+b+c
}
"#;
    let formatted = format_source(source).expect("format `sizeof`/`alignof`");
    let reformatted = format_source(&formatted).expect("format second pass");

    assert_eq!(formatted, reformatted, "formatting should be a fixed point");
    assert!(
        formatted.contains("let a: Int = sizeof(Int)"),
        "expected `sizeof(Int)` on one line, got {formatted}"
    );
    assert!(
        formatted.contains("let b: Int = alignof(*mut Pair)"),
        "expected `alignof(*mut Pair)` to keep the type operand, got {formatted}"
    );
    assert!(
        formatted.contains("let c: Int = sizeof([U8; 4])"),
        "expected `sizeof([U8; 4])` to format the array type, got {formatted}"
    );
}

#[test]
fn formatter_round_trips_string_escapes_to_the_same_bytes() {
    let source = r#"
fn pick(value: String) -> Int {
    return match value {
        "tab\there" => 1,
        _ => 0,
    }
}

fn main() -> Int {
    let text = "a\nb\tc\\d\"e\0\x41"
    return pick(text)
}
"#;
    let formatted = format_source(source).expect("format escaped literals");
    let reformatted = format_source(&formatted).expect("format escaped literals again");
    assert_eq!(formatted, reformatted, "formatting should be a fixed point");

    let (tokens, errors) = ql_lexer::lex(&formatted);
    assert!(errors.is_empty(), "formatted source should lex: {errors:?}");
    let literals: Vec<&str> = tokens
        .iter()
        .filter(|token| {
            matches!(
                token.kind,
                ql_lexer::TokenKind::String | ql_lexer::TokenKind::FormatString
            )
        })
        .map(|token| token.text.as_str())
        .collect();

    assert_eq!(literals, vec!["tab\there", "a\nb\tc\\d\"e\0A"]);
    assert!(
        formatted.contains(r#""a\nb\tc\\d\"e\0A""#),
        "formatted output should spell the escapes, got {formatted}"
    );
}

#[test]
fn formatter_keeps_parameter_default_values_stable() {
    let source = r#"
fn open_port(port: Int = 8080, host: String = "localhost", secure: Bool = false) -> Int {
    return port
}

struct Server {
    pub port: Int,
}

impl Server {
    fn with_port(self, port: Int = 8080) -> Int {
        return port
    }
}

extend Server {
    fn port_or(self, fallback: Int = 9) -> Int {
        return fallback
    }
}
"#;
    let formatted = format_source(source).expect("format parameter defaults");
    let reformatted = format_source(&formatted).expect("format parameter defaults again");
    assert_eq!(formatted, reformatted, "formatting should be a fixed point");
    assert!(formatted.contains("fn open_port(port: Int = 8080, host: String = \"localhost\", secure: Bool = false) -> Int"));
    assert!(formatted.contains("fn with_port(self, port: Int = 8080) -> Int"));
    assert!(formatted.contains("fn port_or(self, fallback: Int = 9) -> Int"));
}
#[test]
fn formatting_keeps_enum_named_field_defaults() {
    let source = r#"
enum Command {
    Retry { times: Int, delay: Int = 5, label: String = "wait" },
}
"#;
    let formatted = format_source(source).expect("format enum field defaults");
    let reformatted = format_source(&formatted).expect("format enum field defaults again");
    assert_eq!(formatted, reformatted, "formatting should be a fixed point");
    assert!(formatted.contains("delay: Int = 5,"));
    assert!(formatted.contains("label: String = \"wait\","));
}

#[test]
fn formatting_preserves_deref_member_parentheses() {
    let source = read_fmt_fixture("deref_postfix.ql");
    let expected = read_fmt_fixture("deref_postfix.expected.ql");

    let formatted = format_source(&source).expect("format deref/postfix fixture");
    let reformatted = format_source(&formatted).expect("format deref/postfix fixture again");

    assert_eq!(formatted, reformatted, "formatting should be a fixed point");
    assert_eq!(formatted, expected, "expected canonical deref layout");

    for kept in [
        "(*work).field",
        "(*work).field + 1",
        "(*work).field = value",
        "(**pp).field",
        "&*x",
        "(raw as *mut Work).field",
        "(*callback)(value)",
        "(*slot)[0]",
        "(*slot)?",
    ] {
        assert!(
            formatted.contains(kept),
            "expected {kept:?} to keep its parentheses, got:\n{formatted}"
        );
    }

    // Before the fix the printer dropped these parentheses, which re-parses to
    // a different tree: `*work.field` is `*(work.field)`.
    for broken in ["*work.field", "**pp.field", "*callback(value)", "*slot[0]", "*slot?"] {
        assert!(
            !formatted.contains(broken),
            "found the mangled form {broken:?} in:\n{formatted}"
        );
    }
}
