//! Replays the comments the lexer kept out of the token stream.
//!
//! The formatter reprints the AST, which has no comments in it. A [`Trivia`]
//! cursor walks the source's comments in order alongside the emit functions: each
//! emit function announces the source offset it is about to print, and every
//! comment that starts before that offset is written first, at the caller's
//! indentation. The comment text itself is written exactly as the lexer captured
//! it, so `//`, `///` and `/* */` all survive byte for byte.
//!
//! Blank lines are taken from the source one at a time: a comment keeps the
//! blank line above it and the blank line the source puts between it and the
//! element it introduces, and never more than one.

use ql_lexer::Comment;

use crate::text::write_indent;

pub(crate) struct Trivia<'a> {
    comments: &'a [Comment],
    source: &'a str,
    cursor: usize,
}

impl<'a> Trivia<'a> {
    pub(crate) fn new(comments: &'a [Comment], source: &'a str) -> Self {
        Self {
            comments,
            source,
            cursor: 0,
        }
    }

    /// Write every not-yet-written comment that starts before `limit`, then move
    /// the cursor past them.
    ///
    /// Call this right before printing the element that begins at source offset
    /// `limit`, with that element's canonical indentation.
    pub(crate) fn emit_before(&mut self, limit: usize, indent: usize, out: &mut String) {
        let mut end = self.cursor;
        while end < self.comments.len() && self.comments[end].span.start < limit {
            end += 1;
        }
        if end == self.cursor {
            return;
        }

        for index in self.cursor..end {
            let comment = &self.comments[index];
            let blank = if index == self.cursor {
                blank_line_before(self.source, comment.span.start)
            } else {
                blank_between(
                    self.source,
                    self.comments[index - 1].span.end,
                    comment.span.start,
                )
            };
            if blank {
                ensure_blank_line(out);
            } else {
                ensure_line_start(out);
            }
            write_comment(comment, indent, out);
        }

        let last = &self.comments[end - 1];
        if blank_line_after(self.source, last.span.end) {
            ensure_blank_line(out);
        }
        self.cursor = end;
    }

    /// Write every remaining comment, for the end of the file.
    pub(crate) fn emit_rest(&mut self, indent: usize, out: &mut String) {
        let limit = self.source.len().saturating_add(1);
        self.emit_before(limit, indent, out);
    }
}

fn write_comment(comment: &Comment, indent: usize, out: &mut String) {
    write_indent(indent, out);
    out.push_str(&comment.text);
    out.push('\n');
}

/// Ensure `out` ends at the start of a line, with no blank line before it.
fn ensure_line_start(out: &mut String) {
    while out.ends_with("\n\n") {
        out.pop();
    }
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
}

/// Ensure `out` ends with exactly one blank line.
fn ensure_blank_line(out: &mut String) {
    if out.is_empty() {
        return;
    }
    if !out.ends_with('\n') {
        out.push('\n');
    }
    if !out.ends_with("\n\n") {
        out.push('\n');
    }
}

/// Whether the source line above `offset` is empty or holds only whitespace.
fn blank_line_before(source: &str, offset: usize) -> bool {
    let before = &source[..offset.min(source.len())];
    let Some(newline) = before.rfind('\n') else {
        return false;
    };
    let previous_line_start = before[..newline].rfind('\n').map_or(0, |index| index + 1);
    before[previous_line_start..newline].trim().is_empty()
}

/// Whether the whitespace run starting at `offset` holds at least one empty
/// line, i.e. the comment at `offset` is set off from what follows it.
fn blank_line_after(source: &str, offset: usize) -> bool {
    let rest = &source[offset.min(source.len())..];
    let whitespace = rest
        .char_indices()
        .find(|(_, ch)| !ch.is_whitespace())
        .map_or(rest.len(), |(index, _)| index);
    rest[..whitespace].chars().filter(|ch| *ch == '\n').count() >= 2
}

/// Whether `from..to` is whitespace only and holds at least one empty line.
fn blank_between(source: &str, from: usize, to: usize) -> bool {
    let (from, to) = (from.min(source.len()), to.min(source.len()));
    if from >= to {
        return false;
    }
    let gap = &source[from..to];
    if !gap.chars().all(|ch| ch.is_whitespace()) {
        return false;
    }
    gap.chars().filter(|ch| *ch == '\n').count() >= 2
}
