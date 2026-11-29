use crate::types::{LineIndex, SourceLocation, Span};

pub fn locate(source: &str, span: Span) -> SourceLocation {
    let index = LineIndex::new(source);

    SourceLocation {
        span,
        start: index.line_col(span.start),
        end: index.line_col(span.end),
    }
}

pub fn slice_for_line(source: &str, line: usize) -> Option<&str> {
    source.lines().nth(line.saturating_sub(1))
}
