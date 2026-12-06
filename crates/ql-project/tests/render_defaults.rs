//! `.qi` artifacts record parameter and field default values.

use ql_parser::{parse_interface_source, parse_source};
use ql_project::render_module_interface;

fn render(source: &str) -> String {
    let module = match parse_source(source) {
        Ok(module) => module,
        Err(errors) => panic!("source should parse: {errors:?}"),
    };
    render_module_interface(&module, source).expect("module should render an interface")
}

#[test]
fn renders_parameter_default_values() {
    let rendered = render(
        r#"
pub fn connect(host: Int, port: Int = 8080, label: String = "local", enabled: Bool = true) -> Int {
    return host
}
"#,
    );
    assert!(
        rendered.contains("pub fn connect(host: Int, port: Int = 8080, label: String = \"local\", enabled: Bool = true) -> Int"),
        "rendered interface was:\n{rendered}"
    );
}

#[test]
fn renders_negative_and_unit_variant_default_values() {
    let rendered = render(
        r#"
pub enum Mode {
    Fast,
    Slow,
}

pub fn shift(by: Int = -3, mode: Mode = Mode.Fast) -> Int {
    return by
}
"#,
    );
    assert!(
        rendered.contains("pub fn shift(by: Int = -3, mode: Mode = Mode.Fast) -> Int"),
        "rendered interface was:\n{rendered}"
    );
}

#[test]
fn renders_struct_field_default_values() {
    let rendered = render(
        r#"
pub struct Config {
    pub retries: Int,
    pub mode: Mode = Mode.Slow,
    opaque secret: Int = 7,
}

pub enum Mode {
    Fast,
    Slow,
}
"#,
    );
    assert!(
        rendered.contains(
            "    retries: Int,\n    mode: Mode = Mode.Slow,\n    opaque secret: Int = 7,"
        ),
        "rendered interface was:\n{rendered}"
    );
}

#[test]
fn renders_enum_struct_variant_field_default_values() {
    let rendered = render(
        r#"
pub enum Command {
    Retry {
        times: Int,
        delay: Int = 5,
    },
}
"#,
    );
    assert!(
        rendered.contains("        times: Int,\n        delay: Int = 5,"),
        "rendered interface was:\n{rendered}"
    );
}

#[test]
fn interface_without_defaults_is_unchanged() {
    let rendered = render(
        r#"
pub fn add(left: Int, right: Int) -> Int {
    return left + right
}
"#,
    );
    assert_eq!(
        rendered, "pub fn add(left: Int, right: Int) -> Int\n",
        "rendered interface was:\n{rendered}"
    );
}

#[test]
fn rendered_interface_parses_back() {
    let rendered = render(
        r#"
pub struct Config {
    pub retries: Int = 2,
}

pub fn connect(host: Int, port: Int = 8080) -> Int {
    return host
}
"#,
    );
    // The artifact is QL syntax: the same parser that reads committed `.qi`
    // files must accept the defaults it writes, so an old artifact stays
    // readable and a new one round-trips.
    let reparsed = parse_interface_source(&rendered).expect("rendered interface should parse");
    let rerendered =
        render_module_interface(&reparsed, &rendered).expect("reparsed interface should render again");
    assert!(
        rerendered.contains("    retries: Int = 2,"),
        "reparsed interface was:\n{rerendered}"
    );
    assert!(
        rerendered.contains("pub fn connect(host: Int, port: Int = 8080) -> Int"),
        "reparsed interface was:\n{rerendered}"
    );
}

