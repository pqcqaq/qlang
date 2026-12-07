//! Semantic-preservation and idempotency harness for the formatter.
//!
//! Two properties are checked over every source file in the formatting corpus:
//!
//! 1. **Idempotency**: `fmt(fmt(source)) == fmt(source)`.
//! 2. **Semantic preservation**: the AST of the formatted text equals the AST of
//!    the input, ignoring source spans.
//!
//! Spans are ignored by comparing a normalized form of the derived `Debug`
//! representation: every field named `span`/`*_span` is dropped, which is the
//! only span-carrying shape the AST uses. A failure reports the file and the AST
//! path of the first differing node (e.g.
//! `Module.items[0].FunctionDecl.body.statements[2].Stmt.kind.Expr.expr.kind.Unary.expr.Kind.Deref`).
//!
//! The corpus is:
//! - `fixtures/fmt/*.ql` (each also checked against its `*.expected.ql`),
//! - `fixtures/codegen/pass/*.ql`,
//! - `fixtures/parser/pass/*.ql`,
//! - `ramdon_tests/executable_examples/*.ql` when that directory exists (it is
//!   optional, so a checkout without it still passes).

use std::fs;
use std::path::{Path, PathBuf};

use ql_parser::parse_source;

// ---------------------------------------------------------------------------
// Normalized Debug tree
// ---------------------------------------------------------------------------

/// One node of the derived `Debug` output of an AST value, with span fields
/// removed.
#[derive(Clone, Debug, PartialEq)]
enum Val {
    /// A bare identifier: a unit variant, `true`, a number, ...
    Atom(String),
    /// A string literal, kept as written (both sides come from `Debug`).
    Str(String),
    List(Vec<Val>),
    /// A named struct or struct variant: `Name { field: value, ... }`.
    Struct(String, Vec<(String, Val)>),
    /// A tuple variant with payload: `Name(value, ...)`.
    Tuple(String, Vec<Val>),
}

fn is_span_field(name: &str) -> bool {
    // `span`, `name_span`, `len_span`, `alias_span`, `field_span`, and the
    // per-segment `segment_spans` vector are the only source-location carriers.
    name.contains("span")
}

struct DebugParser<'a> {
    text: &'a str,
    pos: usize,
}

impl<'a> DebugParser<'a> {
    fn new(text: &'a str) -> Self {
        Self { text, pos: 0 }
    }

    fn skip_ws(&mut self) {
        while let Some(ch) = self.peek() {
            if ch.is_whitespace() {
                self.pos += ch.len_utf8();
            } else {
                break;
            }
        }
    }

    fn peek(&self) -> Option<char> {
        self.text[self.pos..].chars().next()
    }

    fn eat(&mut self, ch: char) -> bool {
        self.skip_ws();
        if self.peek() == Some(ch) {
            self.pos += ch.len_utf8();
            true
        } else {
            false
        }
    }

    fn expect(&mut self, ch: char) {
        assert!(self.eat(ch), "expected `{ch}` at offset {}", self.pos);
    }

    fn ident(&mut self) -> String {
        self.skip_ws();
        let start = self.pos;
        while let Some(ch) = self.peek() {
            if ch.is_alphanumeric() || ch == '_' {
                self.pos += ch.len_utf8();
            } else {
                break;
            }
        }
        assert!(self.pos > start, "expected identifier at offset {}", self.pos);
        self.text[start..self.pos].to_owned()
    }

    fn string(&mut self) -> String {
        self.skip_ws();
        let start = self.pos;
        self.expect('"');
        loop {
            match self.peek() {
                Some('\\') => {
                    self.pos += 1;
                    let escaped = self.peek().expect("escape at end of Debug string");
                    self.pos += escaped.len_utf8();
                }
                Some('"') => {
                    self.pos += 1;
                    break;
                }
                Some(ch) => self.pos += ch.len_utf8(),
                None => panic!("unterminated Debug string"),
            }
        }
        self.text[start..self.pos].to_owned()
    }

    fn value(&mut self) -> Val {
        self.skip_ws();
        match self.peek() {
            Some('"') => Val::Str(self.string()),
            Some('[') => {
                self.pos += 1;
                let mut items = Vec::new();
                loop {
                    self.skip_ws();
                    if self.eat(']') {
                        break;
                    }
                    items.push(self.value());
                    self.skip_ws();
                    if !self.eat(',') {
                        self.expect(']');
                        break;
                    }
                }
                Val::List(items)
            }
            Some(ch) if ch.is_ascii_digit() || ch == '-' => {
                let start = self.pos;
                self.pos += 1;
                while let Some(ch) = self.peek() {
                    if ch.is_ascii_digit() {
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
                Val::Atom(self.text[start..self.pos].to_owned())
            }
            Some(_) => {
                let name = self.ident();
                self.skip_ws();
                if self.eat('{') {
                    let mut fields = Vec::new();
                    loop {
                        self.skip_ws();
                        if self.eat('}') {
                            break;
                        }
                        let field = self.ident();
                        self.expect(':');
                        let value = self.value();
                        self.skip_ws();
                        if !is_span_field(&field) {
                            fields.push((field, value));
                        }
                        self.skip_ws();
                        if !self.eat(',') {
                            self.expect('}');
                            break;
                        }
                    }
                    Val::Struct(name, fields)
                } else if self.eat('(') {
                    let mut items = Vec::new();
                    loop {
                        self.skip_ws();
                        if self.eat(')') {
                            break;
                        }
                        items.push(self.value());
                        self.skip_ws();
                        if !self.eat(',') {
                            self.expect(')');
                            break;
                        }
                    }
                    Val::Tuple(name, items)
                } else {
                    Val::Atom(name)
                }
            }
            None => panic!("unexpected end of Debug output"),
        }
    }
}

fn normalize_debug(debug: &str) -> Val {
    let mut parser = DebugParser::new(debug);
    let value = parser.value();
    parser.skip_ws();
    assert!(
        parser.pos == debug.len(),
        "trailing Debug output at offset {}: {:?}",
        parser.pos,
        &debug[parser.pos..]
    );
    value
}

/// The AST path of the first difference between `a` and `b`, if any.
fn first_difference(a: &Val, b: &Val) -> Option<String> {
    fn walk(a: &Val, b: &Val, path: &mut Vec<String>, out: &mut Option<String>) {
        if out.is_some() {
            return;
        }
        let same = match (a, b) {
            (Val::Atom(x), Val::Atom(y)) | (Val::Str(x), Val::Str(y)) => x == y,
            (Val::List(x), Val::List(y)) => {
                if x.len() != y.len() {
                    out.get_or_insert_with(|| format!("{} (list length {} != {})", path_str(path), x.len(), y.len()));
                    return;
                }
                for (index, (left, right)) in x.iter().zip(y.iter()).enumerate() {
                    path.push(format!("[{index}]"));
                    walk(left, right, path, out);
                    path.pop();
                    if out.is_some() {
                        return;
                    }
                }
                true
            }
            (Val::Struct(name_a, fields_a), Val::Struct(name_b, fields_b)) => {
                if name_a != name_b || fields_a.len() != fields_b.len() {
                    out.get_or_insert_with(|| {
                        format!("{} (node `{name_a}` != `{name_b}`)", path_str(path))
                    });
                    return;
                }
                for ((field_a, value_a), (field_b, value_b)) in fields_a.iter().zip(fields_b.iter()) {
                    if field_a != field_b {
                        out.get_or_insert_with(|| {
                            format!("{} (field `{field_a}` != `{field_b}`)", path_str(path))
                        });
                        return;
                    }
                    path.push(format!(".{field_a}"));
                    walk(value_a, value_b, path, out);
                    path.pop();
                    if out.is_some() {
                        return;
                    }
                }
                true
            }
            (Val::Tuple(name_a, items_a), Val::Tuple(name_b, items_b)) => {
                if name_a != name_b || items_a.len() != items_b.len() {
                    out.get_or_insert_with(|| {
                        format!("{} (variant `{name_a}` != `{name_b}`)", path_str(path))
                    });
                    return;
                }
                for (index, (left, right)) in items_a.iter().zip(items_b.iter()).enumerate() {
                    path.push(format!("[{index}]"));
                    walk(left, right, path, out);
                    path.pop();
                    if out.is_some() {
                        return;
                    }
                }
                true
            }
            _ => false,
        };
        if !same {
            out.get_or_insert_with(|| {
                format!("{} ({} != {})", path_str(path), render(a), render(b))
            });
        }
    }

    let mut out = None;
    walk(a, b, &mut Vec::new(), &mut out);
    out
}

fn path_str(path: &[String]) -> String {
    let mut text = String::new();
    for part in path {
        if part.starts_with('[') || part.starts_with('.') {
            text.push_str(part);
        } else {
            if !text.is_empty() {
                text.push('.');
            }
            text.push_str(part);
        }
    }
    text
}

fn render(value: &Val) -> String {
    match value {
        Val::Atom(text) | Val::Str(text) => text.clone(),
        Val::List(items) => {
            let inner: Vec<String> = items.iter().map(render).collect();
            format!("[{}]", inner.join(", "))
        }
        Val::Struct(name, fields) => {
            let inner: Vec<String> = fields
                .iter()
                .map(|(field, value)| format!("{field}: {}", render(value)))
                .collect();
            format!("{name} {{ {} }}", inner.join(", "))
        }
        Val::Tuple(name, items) => {
            let inner: Vec<String> = items.iter().map(render).collect();
            format!("{name}({})", inner.join(", "))
        }
    }
}

fn ast_of(source: &str) -> Result<Val, String> {
    let module = parse_source(source).map_err(|errors| {
        let details: Vec<String> = errors
            .iter()
            .map(|error| format!("{}: {}", error.span.start, error.message))
            .collect();
        format!("parse error: {}", details.join("; "))
    })?;
    Ok(normalize_debug(&format!("{module:?}")))
}

// ---------------------------------------------------------------------------
// Corpus walking
// ---------------------------------------------------------------------------

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Every `.ql` source under `directory`, sorted, or an empty list when the
/// directory is absent (some corpora are optional in a fresh checkout).
fn ql_files(directory: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(directory) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("ql"))
        .collect();
    files.sort();
    files
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
}

struct Corpus {
    /// Sources checked for idempotency + AST preservation; `(label, path)`.
    plain: Vec<(String, PathBuf)>,
    /// Sources checked against an expected formatting too.
    with_expected: Vec<(String, PathBuf, PathBuf)>,
}

fn corpus(root: &Path) -> Corpus {
    let mut plain = Vec::new();
    let mut with_expected = Vec::new();

    let fmt_dir = root.join("fixtures/fmt");
    for path in ql_files(&fmt_dir) {
        let name = path.file_name().and_then(|name| name.to_str()).unwrap_or("");
        if name.ends_with(".expected.ql") {
            continue;
        }
        let expected = path.with_file_name(name.trim_end_matches(".ql")).with_extension("expected.ql");
        with_expected.push((path.display().to_string(), path.clone(), expected));
    }
    for directory in [
        "fixtures/codegen/pass",
        "fixtures/parser/pass",
        "ramdon_tests/executable_examples",
    ] {
        for path in ql_files(&root.join(directory)) {
            plain.push((path.display().to_string(), path));
        }
    }

    Corpus {
        plain,
        with_expected,
    }
}

fn check_source(label: &str, source: &str) -> Vec<String> {
    let mut failures = Vec::new();

    let Ok(formatted) = ql_fmt::format_source(source) else {
        failures.push(format!("{label}: format failed: {:?}", ql_fmt::format_source(source).err()));
        return failures;
    };
    match ql_fmt::format_source(&formatted) {
        Ok(reformatted) if reformatted == formatted => {}
        Ok(reformatted) => {
            let (line, source_line) = first_line_difference(&formatted, &reformatted);
            failures.push(format!(
                "{label}: not idempotent; first difference at formatted line {line}:\n  first : {:?}\n  second: {:?}",
                source_line.0, source_line.1
            ));
        }
        Err(errors) => failures.push(format!(
            "{label}: second formatting failed: {errors:?}"
        )),
    }

    let original_ast = ast_of(source);
    let formatted_ast = ast_of(&formatted);
    match (original_ast, formatted_ast) {
        (Ok(original), Ok(reformatted)) => {
            if let Some(difference) = first_difference(&original, &reformatted) {
                failures.push(format!(
                    "{label}: formatting changed the AST at `{difference}`\n  formatted source:\n{}",
                    formatted
                ));
            }
        }
        (Err(error), _) => failures.push(format!("{label}: input does not parse ({error})")),
        (_, Err(error)) => failures.push(format!(
            "{label}: formatted output does not parse ({error})\n  formatted source:\n{formatted}"
        )),
    }

    failures
}

fn first_line_difference<'a>(a: &'a str, b: &'a str) -> (usize, (String, String)) {
    let mut a_lines = a.lines();
    let mut b_lines = b.lines();
    for line in 1.. {
        match (a_lines.next(), b_lines.next()) {
            (Some(left), Some(right)) if left == right => continue,
            (Some(left), Some(right)) => return (line, (left.to_owned(), right.to_owned())),
            (Some(left), None) => return (line, (left.to_owned(), "<end of file>".to_owned())),
            (None, Some(right)) => return (line, ("<end of file>".to_owned(), right.to_owned())),
            (None, None) => return (line, (String::new(), String::new())),
        }
    }
    unreachable!()
}

#[test]
fn formatter_preserves_ast_and_is_idempotent_on_the_corpus() {
    let root = repo_root();
    let corpus = corpus(&root);
    let total = corpus.plain.len() + corpus.with_expected.len();

    let mut failures = Vec::new();
    for (label, path) in &corpus.plain {
        let source = read(path);
        failures.extend(check_source(label, &source));
    }
    for (label, path, expected_path) in &corpus.with_expected {
        let source = read(path);
        failures.extend(check_source(label, &source));
        let formatted = ql_fmt::format_source(&source).expect("format fixture");
        match fs::read_to_string(expected_path) {
            Ok(expected) => {
                let expected = expected.replace("\r\n", "\n");
                if formatted != expected {
                    let (line, (got, want)) = first_line_difference(&formatted, &expected);
                    failures.push(format!(
                        "{label}: output differs from {} at line {line}:\n  got : {got:?}\n  want: {want:?}",
                        expected_path.display()
                    ));
                }
            }
            Err(error) => failures.push(format!(
                "{label}: cannot read expected fixture {}: {error}",
                expected_path.display()
            )),
        }
    }

    eprintln!(
        "fmt semantics harness: {total} files ({} plain, {} with expected output), {} failures",
        corpus.plain.len(),
        corpus.with_expected.len(),
        failures.len()
    );
    assert!(
        failures.is_empty(),
        "{} of {total} corpus files failed:\n\n{}",
        failures.len(),
        failures.join("\n\n")
    );
    assert!(total > 0, "the formatting corpus is empty");
}
