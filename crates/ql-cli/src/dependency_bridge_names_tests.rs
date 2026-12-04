use super::*;

fn first_function(source: &str) -> ql_ast::FunctionDecl {
    let module = ql_parser::parse_source(source).expect("source should parse");
    module
        .items
        .into_iter()
        .find_map(|item| match item.kind {
            ql_ast::ItemKind::Function(function) => Some(function),
            _ => None,
        })
        .expect("source should declare a function")
}

/// The consumer's callable type and the generated `extern "c" fn` must spell
/// the same return type for a function written without `-> …`.
#[test]
fn callable_type_and_return_suffix_agree_on_an_implicit_void_return() {
    let source = "pub fn notify(text: String) { }\n";
    let function = first_function(source);

    assert_eq!(
        render_dependency_bridge_callable_type(&function, source),
        "(String) -> Void"
    );
    assert_eq!(
        render_dependency_bridge_return_suffix(&function, source),
        " -> Void"
    );
}

/// An implicit return and an explicit `-> Void` must render identically, so the
/// two spellings mean the same thing to the bridge.
#[test]
fn implicit_and_explicit_void_return_render_identically() {
    let implicit_source = "pub fn notify(text: String) { }\n";
    let explicit_source = "pub fn notify(text: String) -> Void { }\n";
    let implicit = first_function(implicit_source);
    let explicit = first_function(explicit_source);

    assert_eq!(
        render_dependency_bridge_callable_type(&implicit, implicit_source),
        render_dependency_bridge_callable_type(&explicit, explicit_source)
    );
    assert_eq!(
        render_dependency_bridge_return_suffix(&implicit, implicit_source),
        render_dependency_bridge_return_suffix(&explicit, explicit_source)
    );
}

/// A non-`Void` return type is still rendered from the source text verbatim.
#[test]
fn explicit_non_void_return_is_rendered_verbatim() {
    let source = "pub fn size(text: String) -> Int { return 0 }\n";
    let function = first_function(source);

    assert_eq!(
        render_dependency_bridge_callable_type(&function, source),
        "(String) -> Int"
    );
    assert_eq!(
        render_dependency_bridge_return_suffix(&function, source),
        " -> Int"
    );
}
