use ql_span::{locate, slice_for_line};
use std::path::Path;

use crate::diagnostic::Diagnostic;

/// Render diagnostics into a stable text format for CLI output and tests.
pub fn render_diagnostics(path: &Path, source: &str, diagnostics: &[Diagnostic]) -> String {
    let mut output = String::new();

    for diagnostic in diagnostics {
        render_diagnostic(&mut output, path, source, diagnostic);
    }

    output
}

fn render_diagnostic(output: &mut String, path: &Path, source: &str, diagnostic: &Diagnostic) {
    let header_span = diagnostic
        .labels
        .first()
        .map(|label| {
            diagnostic
                .labels
                .iter()
                .find(|candidate| candidate.is_primary)
                .unwrap_or(label)
                .span
        })
        .unwrap_or_default();
    let header_location = locate(source, header_span);

    output.push_str(&format!(
        "{}: {}:{}:{}: {}\n",
        diagnostic.severity.as_str(),
        path.display(),
        header_location.start.line,
        header_location.start.column,
        diagnostic.message
    ));

    if !diagnostic.labels.is_empty() {
        for label in &diagnostic.labels {
            let location = locate(source, label.span);
            if let Some(line) = slice_for_line(source, location.start.line) {
                output.push_str(&format!("  {line}\n"));

                let indent = " ".repeat(location.start.column.saturating_sub(1));
                let marker = "^".repeat(label.span.len().clamp(1, 8));
                output.push_str("  ");
                output.push_str(&indent);
                output.push_str(&marker);
                if let Some(message) = &label.message {
                    output.push(' ');
                    output.push_str(message);
                }
                output.push('\n');
            }
        }
    }

    for note in &diagnostic.notes {
        output.push_str(&format!("  note: {note}\n"));
    }
}
