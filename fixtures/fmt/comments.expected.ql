// A leading file comment: it introduces the whole file.
// It spans two source lines and must come back on two lines.
package demo.comments

// A comment between the package and the use block.

use std.option.Option as Option

// A `///` doc comment above a public function.

/// Reads the first value, if there is one.
///
/// The second paragraph is separated by a `///` line holding only slashes.
pub fn first_or(values: [Int; 4], fallback: Int) -> Int {
    // A comment above a statement inside a function body.
    let head: Option[Int] = Option.Some(values[0])
    // And one above the following statement.
    return unwrap_or(head, fallback)
}

// A comment between two items.
pub fn unwrap_or(value: Option[Int], fallback: Int) -> Int {
    return match value {
        Option.Some(inner) => inner,
        Option.None => fallback,
    }
}

/* A block comment spanning
   several lines: its internal
   line breaks must survive. */
pub fn uses_block_comment() -> Int {
    return 0
}

// A comment after the last item, before the end of the file.

/* A trailing block comment at end of file. */
