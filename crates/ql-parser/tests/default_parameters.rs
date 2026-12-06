//! M3 默认参数：参数默认值的语法解析。

use ql_ast::{ExprKind, ItemKind, Param};
use ql_parser::parse_source;

fn regular_params(source: &str) -> Vec<Param> {
    let module = parse_source(source).expect("source should parse");
    let function = module
        .items
        .iter()
        .find_map(|item| match &item.kind {
            ItemKind::Function(function) => Some(function),
            _ => None,
        })
        .expect("function item");
    function.params.clone()
}

fn default_literal(param: &Param) -> Option<&ExprKind> {
    match param {
        Param::Regular { default, .. } => default.as_deref().map(|expr| &expr.kind),
        Param::Receiver { .. } => None,
    }
}

#[test]
fn parses_default_value_on_function_parameter() {
    let params = regular_params("fn open_port(port: Int = 8080) -> Int { return port }");
    assert_eq!(params.len(), 1);
    assert!(
        matches!(default_literal(&params[0]), Some(ExprKind::Integer(value)) if value == "8080")
    );
}

#[test]
fn parses_trailing_parameter_without_default() {
    let params =
        regular_params(r#"fn f(a: Int = 3, b: String = "x", c: Bool = true) -> Int { return a }"#);
    assert_eq!(params.len(), 3);
    assert!(matches!(default_literal(&params[0]), Some(ExprKind::Integer(value)) if value == "3"));
    assert!(matches!(
        default_literal(&params[1]),
        Some(ExprKind::String { value, .. }) if value == "x"
    ));
    assert!(matches!(
        default_literal(&params[2]),
        Some(ExprKind::Bool(true))
    ));
}

#[test]
fn parses_negative_and_option_defaults() {
    let params = regular_params("fn f(a: Int = -1, b: Option[Int] = none) -> Int { return a }");
    assert_eq!(params.len(), 2);
    assert!(matches!(
        default_literal(&params[0]),
        Some(ExprKind::Unary { .. })
    ));
    assert!(default_literal(&params[1]).is_some());
}

#[test]
fn parses_default_value_on_method_parameters() {
    let source = r#"
struct Server {
    pub port: Int,
}

impl Server {
    fn with_port(self, port: Int = 8080) -> Int { return port }
}

extend Server {
    fn port_or(self, fallback: Int = 9) -> Int { return fallback }
}
"#;
    let module = parse_source(source).expect("source should parse");
    let mut defaults = Vec::new();
    for item in &module.items {
        if let ItemKind::Impl(impl_decl) = &item.kind {
            for function in &impl_decl.methods {
                for param in &function.params {
                    if default_literal(param).is_some() {
                        defaults.push(function.name.clone());
                    }
                }
            }
        }
        if let ItemKind::Extend(extend_decl) = &item.kind {
            for function in &extend_decl.methods {
                for param in &function.params {
                    if default_literal(param).is_some() {
                        defaults.push(function.name.clone());
                    }
                }
            }
        }
    }
    defaults.sort();
    assert_eq!(defaults, vec!["port_or", "with_port"]);
}

#[test]
fn rejects_missing_default_expression() {
    let errors = parse_source("fn f(a: Int = ) -> Int { return 0 }")
        .expect_err("empty default must not parse");
    assert!(!errors.is_empty());
}

#[test]
fn parses_default_value_on_enum_named_field() {
    let source = r#"
enum Command {
    Retry {
        times: Int,
        delay: Int = 5,
    },
}
"#;
    let module = parse_source(source).expect("source should parse");
    let enum_decl = module
        .items
        .iter()
        .find_map(|item| match &item.kind {
            ItemKind::Enum(enum_decl) => Some(enum_decl),
            _ => None,
        })
        .expect("enum item");
    let ql_ast::VariantFields::Struct(fields) = &enum_decl.variants[0].fields else {
        panic!("expected struct-style variant fields");
    };
    assert_eq!(fields.len(), 2);
    assert!(fields[0].default.is_none());
    let default = fields[1].default.as_ref().expect("delay default");
    assert!(matches!(&default.kind, ExprKind::Integer(value) if value == "5"));
}
