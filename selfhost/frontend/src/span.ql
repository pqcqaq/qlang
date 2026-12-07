package selfhost.frontend.span

use std.out.Line as Line
use std.out.line_new as line_new

/// A byte range in one source file.
///
/// The `span` dump stage is the only consumer in this scaffold slice. The
/// finished frontend maps a byte offset to a one-based line and column pair;
/// until the position slice lands, `span_text` reports raw byte offsets.
pub struct Span {
    span_start: Int,
    span_end: Int,
}

impl Span {
    pub fn new(start: Int, end: Int) -> Span {
        return Span { span_start: start, span_end: end }
    }

    pub fn start(&self) -> Int {
        return self.span_start
    }

    pub fn end(&self) -> Int {
        return self.span_end
    }
}

/// Placeholder rendering: `<start>-<end>` byte offsets.
pub fn span_text(span: Span) -> String {
    var builder: Line = line_new()
    builder.number(span.start())
    builder.byte(45)
    builder.number(span.end())
    return builder.finish()
}

/// The zero-width span at the end of a source file.
pub fn eof_span(offset: Int) -> Span {
    return Span.new(offset, offset)
}

/// One `LINE` record of the span stage: the byte offset at which line `index`
/// starts. The record carries its own trailing newline.
pub fn line_record(index: Int, start: Int) -> String {
    var builder: Line = line_new()
    builder.text("LINE idx=")
    builder.number(index)
    builder.text(" start=")
    builder.number(start)
    builder.byte(10)
    return builder.finish()
}
