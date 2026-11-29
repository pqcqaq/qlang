use std::path::Path;

use ql_span::Span;

use super::{Diagnostic, Label, render_diagnostics};

#[test]
fn render_diagnostics_marks_primary_span_and_note() {
    let diagnostic = Diagnostic::error("duplicate binding")
        .with_label(Label::new(Span::new(4, 5)).with_message("duplicate here"))
        .with_note("rename one side of the pattern");

    let rendered = render_diagnostics(Path::new("sample.ql"), "let a = value;\n", &[diagnostic]);

    assert!(rendered.contains("error: sample.ql:1:5: duplicate binding"));
    assert!(rendered.contains("^ duplicate here"));
    assert!(rendered.contains("note: rename one side of the pattern"));
}

#[test]
fn render_diagnostics_preserves_notes_without_labels() {
    let diagnostic = Diagnostic::warning("semantic warning").with_note("details survive");
    let rendered = render_diagnostics(Path::new("sample.ql"), "fn main() {}\n", &[diagnostic]);

    assert!(rendered.contains("warning: sample.ql:1:1: semantic warning"));
    assert!(rendered.contains("note: details survive"));
}

#[test]
fn render_diagnostics_uses_primary_label_for_header_location() {
    let diagnostic = Diagnostic::error("duplicate item")
        .with_label(
            Label::new(Span::new(0, 2))
                .secondary()
                .with_message("first seen here"),
        )
        .with_label(Label::new(Span::new(10, 12)).with_message("duplicate here"));
    let rendered = render_diagnostics(Path::new("sample.ql"), "aa\nbbbbbbbb\ncc\n", &[diagnostic]);

    assert!(rendered.contains("error: sample.ql:2:8: duplicate item"));
}
