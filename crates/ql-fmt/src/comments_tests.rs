use std::fs;
use std::path::PathBuf;

use super::{format_module, format_source};
use ql_parser::parse_source;

fn fmt_fixture(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/fmt")
        .join(path)
}

fn read_fixture(path: &str) -> String {
    fs::read_to_string(fmt_fixture(path))
        .expect("read fmt fixture")
        .replace("\r\n", "\n")
}

/// Every `//` or `/* */` comment the source holds, text included.
fn comment_texts(source: &str) -> Vec<String> {
    let lexed = ql_lexer::lex_with_trivia(source);
    lexed
        .trivia
        .iter()
        .map(|comment| comment.text.clone())
        .collect()
}

/// The source with every comment removed and its lines re-joined, so that two
/// files can be compared on their code alone.
fn without_comments(source: &str) -> String {
    let lexed = ql_lexer::lex_with_trivia(source);
    let mut out = String::new();
    let mut cursor = 0;
    for comment in &lexed.trivia {
        out.push_str(&source[cursor..comment.span.start]);
        cursor = comment.span.end;
    }
    out.push_str(&source[cursor..]);
    out.lines()
        .map(str::trim_end)
        .filter(|line| !line.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn formats_the_comments_fixture_to_its_canonical_layout() {
    let source = read_fixture("comments.ql");
    let expected = read_fixture("comments.expected.ql");

    let formatted = format_source(&source).expect("format fixture");

    assert_eq!(formatted, expected);
}

#[test]
fn collects_every_comment_from_the_comments_fixture() {
    // A file comment, a `//` comment, a `///` doc comment with a bare `///`
    // continuation, a comment between items, a comment above a statement, and two
    // block comments (one mid-file, one at end of file).
    let source = read_fixture("comments.ql");
    let comments = comment_texts(&source);

    assert_eq!(
        comments,
        vec![
            "// A leading file comment: it introduces the whole file.".to_owned(),
            "// It spans two source lines and must come back on two lines.".to_owned(),
            "// A comment between the package and the use block.".to_owned(),
            "// A `///` doc comment above a public function.".to_owned(),
            "/// Reads the first value, if there is one.".to_owned(),
            "///".to_owned(),
            "/// The second paragraph is separated by a `///` line holding only slashes.".to_owned(),
            "// A comment above a statement inside a function body.".to_owned(),
            "// And one above the following statement.".to_owned(),
            "// A comment between two items.".to_owned(),
            "/* A block comment spanning\n   several lines: its internal\n   line breaks must survive. */"
                .to_owned(),
            "// A comment after the last item, before the end of the file.".to_owned(),
            "/* A trailing block comment at end of file. */".to_owned(),
        ]
    );
}

#[test]
fn comment_texts_survive_formatting_byte_for_byte() {
    let source = read_fixture("comments.ql");
    let formatted = format_source(&source).expect("format fixture");

    assert_eq!(comment_texts(&formatted), comment_texts(&source));
}

#[test]
fn formatting_the_comments_fixture_is_idempotent() {
    let source = read_fixture("comments.ql");
    let formatted = format_source(&source).expect("format first pass");
    let reformatted = format_source(&formatted).expect("format second pass");

    assert_eq!(formatted, reformatted);
}

#[test]
fn formatting_keeps_the_code_the_formatter_already_produced() {
    // Reproduces the pre-comment output by formatting the AST alone: the AST has
    // no comments in it, so this is exactly what `ql fmt` used to write. Saving
    // comments must not move anything else.
    let source = read_fixture("comments.ql");
    let module = parse_source(&source).expect("parse fixture");

    let with_comments = format_source(&source).expect("format fixture");
    let ast_only = format_module(&module);

    assert_eq!(
        without_comments(&with_comments),
        without_comments(&ast_only)
    );
}

#[test]
fn comments_on_their_own_line_are_reindented_but_their_text_is_not() {
    let source =
        "fn main() -> Int {\n        // eight spaces, text untouched\n        return 1\n}\n";
    let formatted = format_source(source).expect("format source");

    assert_eq!(
        formatted,
        "fn main() -> Int {\n    // eight spaces, text untouched\n    return 1\n}\n"
    );
}

#[test]
fn a_file_of_only_comments_round_trips() {
    let source = "// one\n\n// two\n";
    let formatted = format_source(source).expect("format comment-only source");

    assert_eq!(formatted, source);
}

#[test]
fn an_unterminated_block_comment_is_reported_and_not_blanked() {
    let source = "fn main() -> Int {\n    /* open\n    return 1\n}\n";
    let lexed = ql_lexer::lex_with_trivia(source);

    assert_eq!(lexed.trivia.len(), 1);
    assert!(lexed.trivia[0].text.starts_with("/* open"));
    assert!(
        lexed
            .errors
            .iter()
            .any(|error| error.message == "unterminated block comment")
    );
}

#[test]
fn a_looser_operand_to_a_binary_operator_keeps_its_parentheses() {
    // The AST stores no parentheses, so the formatter has to put back the ones
    // the grammar needs. `(a - b) * c` and `a - b * c` are different
    // trees; saving the wrong one changes the program.
    let cases = [
        ("(1 - 2) * 3", "(1 - 2) * 3"),
        ("1 - 2 * 3", "1 - 2 * 3"),
        ("1 - (2 - 3)", "1 - (2 - 3)"),
        ("1 - 2 - 3", "1 - 2 - 3"),
        ("(1 + 2) + 3", "1 + 2 + 3"),
        ("1 + 2 * 3", "1 + 2 * 3"),
        ("(1 + 2) * 3", "(1 + 2) * 3"),
        ("(1 | 2) & 3", "(1 | 2) & 3"),
        ("1 * (2 + 3)", "1 * (2 + 3)"),
    ];

    for (source, expected) in cases {
        let formatted = format_source(&format!("fn f() -> Int {{\n    return {source}\n}}\n"))
            .expect("format binary expression");

        assert!(
            formatted.contains(&format!("return {expected}\n")),
            "`{source}` should reprint as `{expected}`, got:\n{formatted}"
        );
    }
}

#[test]
fn a_cast_of_a_prefix_operator_keeps_its_parentheses() {
    // `as` binds tighter than prefix operators, so `&value as T` re-parses as
    // `&(value as T)`: a cast of `&value` has to keep its parentheses or the
    // reformatted file is a different program.
    let source = "fn f() -> Int {\n    let value: Int = 0\n    let raw: *const Int = unsafe { (&value) as *const Int }\n    return 0\n}\n";
    let formatted = format_source(source).expect("format cast expression");

    assert!(formatted.contains("(&value) as *const Int"), "{formatted}");
}

#[test]
fn a_cast_of_a_binary_expression_keeps_its_parentheses() {
    let source = "fn f() -> Int {\n    let a: Int = 1\n    let b: Int = 2\n    let c: Int = (a + b) as Int\n    return c\n}\n";
    let formatted = format_source(source).expect("format cast of a binary expression");

    assert!(formatted.contains("(a + b) as Int"), "{formatted}");
}

#[test]
fn a_prefix_operator_over_a_binary_expression_keeps_its_parentheses() {
    let formatted =
        format_source("fn f() -> Int {\n    return -(1 + 2)\n}\n").expect("format unary");

    assert!(formatted.contains("return -(1 + 2)\n"), "{formatted}");
}
