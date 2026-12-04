use super::*;

#[test]
fn specialized_body_rewrites_apply_from_unordered_input_and_ignore_outside_spans() {
    let rewrites = [
        SourceRewrite {
            span: ql_span::Span::new(30, 36),
            replacement: "two".to_owned(),
        },
        SourceRewrite {
            span: ql_span::Span::new(20, 25),
            replacement: "one".to_owned(),
        },
        SourceRewrite {
            span: ql_span::Span::new(0, 5),
            replacement: "outside".to_owned(),
        },
    ];

    assert_eq!(
        apply_specialized_body_rewrites("first() + second()", 20, &rewrites),
        "one() + two()"
    );
}
/// A specialized forwarder for a function written without `-> …` declares
/// `-> Void`, the same spelling the plain bridge uses.
#[test]
fn return_suffix_spells_an_implicit_void_return() {
    let source = "pub fn apply[T](value: T) { }\n";
    let module = ql_parser::parse_source(source).expect("source should parse");
    let function = module
        .items
        .into_iter()
        .find_map(|item| match item.kind {
            ql_ast::ItemKind::Function(function) => Some(function),
            _ => None,
        })
        .expect("source should declare a function");

    assert_eq!(
        render_dependency_bridge_return_suffix_with_substitutions(
            &function,
            source,
            &BTreeMap::new()
        ),
        " -> Void"
    );
}
