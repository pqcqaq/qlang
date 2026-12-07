//! Editor-surface requests for named arguments, contextual concurrency
//! keywords and intrinsic task-handle members.

mod common;

use common::request::{
    TempDir, completion_via_request, document_symbol_via_request, hover_via_request,
    initialized_service_with_open_documents, inlay_hint_via_request, nth_offset,
    offset_to_position, signature_help_via_request,
};
use tower_lsp::lsp_types::{
    CompletionResponse, DocumentSymbolResponse, Hover, HoverContents, InlayHintLabel,
    ParameterLabel, Range, SymbolKind, Url,
};

const NAMED_ARGUMENTS: &str = r#"
package app.demo

fn scale(value: Int, factor: Int = 2) -> Int {
    value * factor
}

fn main() -> Int {
    scale(3, factor: 4)
}
"#;

const CONCURRENCY: &str = r#"
package app.demo

fn work(value: Int) -> Int {
    value + 1
}

fn main() -> Int {
    let handle = go work(1)
    scope {
        let inner = work(2)
        inner
    }
    let _ = work(3)
    handle.join()
}
"#;

const IMPL_BLOCK: &str = r#"
package app.demo

struct Point {
    x: Int,
}

impl Point {
    fn reveal(self) -> Int {
        self.x
    }
}
"#;

async fn service_with(
    prefix: &str,
    name: &str,
    source: &str,
) -> (TempDir, Url, String, tower_lsp::LspService<ql_lsp::Backend>) {
    let temp = TempDir::new(prefix);
    let path = temp.write(name, source);
    let uri = Url::from_file_path(&path).expect("source path should convert to URI");
    let text = std::fs::read_to_string(&path).expect("source should read");
    let service = initialized_service_with_open_documents(vec![(uri.clone(), text.clone())]).await;
    (temp, uri, text, service)
}

fn hover_markup(hover: Hover) -> String {
    let HoverContents::Markup(markup) = hover.contents else {
        panic!("hover should use markdown");
    };
    markup.value
}

fn completion_labels(response: CompletionResponse) -> Vec<String> {
    let CompletionResponse::Array(items) = response else {
        panic!("keyword completion should be an array");
    };
    items.into_iter().map(|item| item.label).collect()
}

fn parameter_labels(signature: &tower_lsp::lsp_types::SignatureHelp) -> Vec<String> {
    signature.signatures[0]
        .parameters
        .as_deref()
        .unwrap_or_default()
        .iter()
        .map(|parameter| match &parameter.label {
            ParameterLabel::Simple(label) => label.clone(),
            other => panic!("expected simple parameter label, got {other:?}"),
        })
        .collect()
}

#[tokio::test(flavor = "current_thread")]
async fn signature_help_tracks_the_named_argument_being_written() {
    let (_temp, uri, source, mut service) =
        service_with("ql-lsp-named-signature", "named.ql", NAMED_ARGUMENTS).await;

    let cursor = nth_offset(&source, "factor: 4", 1) + "factor: ".len();
    let signature =
        signature_help_via_request(&mut service, uri, offset_to_position(&source, cursor))
            .await
            .expect("named argument should have signature help");
    assert_eq!(signature.active_parameter, Some(1), "{signature:?}");
    assert_eq!(
        signature.signatures[0].label,
        "fn scale(value: Int, factor: Int = 2) -> Int"
    );
    assert_eq!(
        parameter_labels(&signature),
        vec!["value: Int", "factor: Int = 2"]
    );
}

#[tokio::test(flavor = "current_thread")]
async fn inlay_hints_skip_named_arguments() {
    let (_temp, uri, source, mut service) =
        service_with("ql-lsp-named-inlay", "named.ql", NAMED_ARGUMENTS).await;

    let range = Range::new(
        offset_to_position(&source, 0),
        offset_to_position(&source, source.len()),
    );
    let hints = inlay_hint_via_request(&mut service, uri, range)
        .await
        .expect("inlay hints should be available");
    let labels = hints
        .iter()
        .map(|hint| match &hint.label {
            InlayHintLabel::String(label) => label.clone(),
            other => panic!("expected string inlay label, got {other:?}"),
        })
        .collect::<Vec<_>>();
    assert_eq!(labels, vec!["value:"], "{labels:?}");
}

#[tokio::test(flavor = "current_thread")]
async fn hover_explains_contextual_concurrency_keywords() {
    let (_temp, uri, source, mut service) =
        service_with("ql-lsp-concurrency-hover", "concurrency.ql", CONCURRENCY).await;

    let go = hover_via_request(
        &mut service,
        uri.clone(),
        offset_to_position(&source, nth_offset(&source, "go work", 1)),
    )
    .await
    .expect("go should hover");
    let go = hover_markup(go);
    assert!(go.contains("concurrency keyword `go`"), "{go}");
    assert!(go.contains("`Task[T]`"), "{go}");

    let scope = hover_via_request(
        &mut service,
        uri.clone(),
        offset_to_position(&source, nth_offset(&source, "scope {", 1)),
    )
    .await
    .expect("scope should hover");
    let scope = hover_markup(scope);
    assert!(scope.contains("concurrency keyword `scope`"), "{scope}");
    assert!(scope.contains("joined before the block exits"), "{scope}");

    let discard = hover_via_request(
        &mut service,
        uri.clone(),
        offset_to_position(&source, nth_offset(&source, "let _ =", 0) + "let ".len()),
    )
    .await
    .expect("discard pattern should hover");
    let discard = hover_markup(discard);
    assert!(discard.contains("ownership keyword `_`"), "{discard}");
    assert!(discard.contains("drops the value"), "{discard}");
}

#[tokio::test(flavor = "current_thread")]
async fn keyword_completion_offers_concurrency_syntax() {
    // Keyword completion is the fallback when semantic completion has no site,
    // which for a well-formed file only happens on unsaved/broken source.
    let source = "fn main() -> Int {\n";
    let (_temp, uri, source, mut service) =
        service_with("ql-lsp-concurrency-completion", "concurrency.ql", source).await;

    let cursor = source.len();
    let response = completion_via_request(&mut service, uri, offset_to_position(&source, cursor))
        .await
        .expect("keyword completion should be available");
    let labels = completion_labels(response);
    for keyword in ["go", "scope", "Task"] {
        assert!(labels.iter().any(|label| label == keyword), "{labels:?}");
    }
}

#[tokio::test(flavor = "current_thread")]
async fn hover_shows_the_intrinsic_task_handle_signature() {
    let (_temp, uri, source, mut service) =
        service_with("ql-lsp-task-handle-hover", "concurrency.ql", CONCURRENCY).await;

    let hover = hover_via_request(
        &mut service,
        uri,
        offset_to_position(&source, nth_offset(&source, "join()", 1)),
    )
    .await
    .expect("join should hover");
    let hover = hover_markup(hover);
    assert!(hover.contains("fn join(self) -> Int"), "{hover}");
}

#[tokio::test(flavor = "current_thread")]
async fn document_symbols_surface_impl_methods() {
    let (_temp, uri, _source, mut service) =
        service_with("ql-lsp-impl-symbols", "impl.ql", IMPL_BLOCK).await;

    let response = document_symbol_via_request(&mut service, uri)
        .await
        .expect("document symbols should be available");
    let DocumentSymbolResponse::Nested(symbols) = response else {
        panic!("document symbols should be nested");
    };
    let reveal = symbols
        .iter()
        .find(|symbol| symbol.name == "reveal")
        .expect("impl method should be a document symbol");
    assert_eq!(reveal.kind, SymbolKind::METHOD);
    assert!(
        reveal
            .detail
            .as_deref()
            .unwrap_or_default()
            .contains("fn reveal(self) -> Int"),
        "{reveal:?}"
    );
}
