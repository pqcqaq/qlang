//! Robustness harness for malformed and adversarial input.
//!
//! The parser is a hand-written recursive descent. This suite pins down the
//! error-recovery contract for input the language does not accept:
//!
//! * no panic (and no stack overflow: the parse runs on a reserved stack),
//! * bounded time,
//! * every failure is a non-empty diagnostic with an in-range span.
//!
//! It doubles as the registry for the diagnostic *category* each corpus entry
//! must produce, so a recovery change that turns a useful diagnostic into a
//! generic one fails here instead of silently degrading editor feedback.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::{Duration, Instant};

use ql_parser::{parse_interface_source, parse_source, ParseError};

/// One malformed input and the diagnostic fragment it must produce.
struct Case {
    name: &'static str,
    category: Category,
    source: &'static str,
    /// Substring the *first* diagnostic must contain.
    expected: &'static str,
}

/// Coarse diagnostic categories; the corpus has to cover all of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Category {
    /// Input ends in the middle of a construct.
    Truncation,
    /// Delimiters that do not pair up.
    Unbalanced,
    /// Operator or keyword with no operand / in an impossible position.
    StrayToken,
    /// Literal text the lexer cannot decode.
    BadLiteral,
    /// Misplaced `=` / `;` / `,` / `->`.
    MisplacedPunctuation,
    /// Broken pattern syntax.
    BadPattern,
    /// Cascaded / repeated diagnostics.
    Recovery,
}

const CORPUS: &[Case] = &[
    // --- truncation -------------------------------------------------------
    Case {
        name: "item-mid-fn",
        category: Category::Truncation,
        source: "fn",
        expected: "expected",
    },
    Case {
        name: "item-mid-name",
        category: Category::Truncation,
        source: "fn f(",
        expected: "expected",
    },
    Case {
        name: "item-mid-return-type",
        category: Category::Truncation,
        source: "fn f() ->",
        expected: "expected",
    },
    Case {
        name: "item-mid-body",
        category: Category::Truncation,
        source: "fn f() { let x =",
        expected: "expected expression",
    },
    Case {
        name: "struct-mid-field",
        category: Category::Truncation,
        source: "struct S {",
        expected: "expected",
    },
    Case {
        name: "enum-mid-variant",
        category: Category::Truncation,
        source: "enum E { A(",
        expected: "expected",
    },
    Case {
        name: "match-mid-arm-body",
        category: Category::Truncation,
        source: "fn f() { match x { _ =>",
        expected: "expected expression",
    },
    Case {
        name: "const-mid-type",
        category: Category::Truncation,
        source: "const C: Int",
        expected: "expected",
    },
    Case {
        name: "static-mid-value",
        category: Category::Truncation,
        source: "static S: Int =",
        expected: "expected expression",
    },
    // --- unbalanced delimiters --------------------------------------------
    Case {
        name: "close-paren-only",
        category: Category::Unbalanced,
        source: ")",
        expected: "expected item declaration",
    },
    Case {
        name: "close-brace-only",
        category: Category::Unbalanced,
        source: "}",
        expected: "expected item declaration",
    },
    Case {
        name: "unclosed-parens",
        category: Category::Unbalanced,
        source: "fn f() { let x = ((((1; }",
        expected: "expected",
    },
    Case {
        name: "unclosed-brackets",
        category: Category::Unbalanced,
        source: "fn f() { let x = [1, 2 }",
        expected: "expected",
    },
    Case {
        name: "extra-close-in-block",
        category: Category::Unbalanced,
        source: "fn f() { return 1 } }",
        expected: "expected item declaration",
    },
    Case {
        name: "extra-close-paren-after-item",
        category: Category::Unbalanced,
        source: "fn f() { return 1 } )",
        expected: "expected item declaration",
    },
    Case {
        name: "missing-close-brace",
        category: Category::Unbalanced,
        source: "fn f() { return 1",
        expected: "expected",
    },
    // --- stray operators / keywords ---------------------------------------
    Case {
        name: "stray-plus",
        category: Category::StrayToken,
        source: "fn f() { let x = 1 + }",
        expected: "expected expression",
    },
    Case {
        name: "stray-star",
        category: Category::StrayToken,
        source: "fn f() { let x = 1 * }",
        expected: "expected expression",
    },
    Case {
        name: "stray-where",
        category: Category::StrayToken,
        source: "fn f() where T: {}",
        expected: "expected",
    },
    Case {
        name: "stray-impl-for",
        category: Category::StrayToken,
        source: "impl for X {}",
        expected: "expected",
    },
    Case {
        name: "stray-extend",
        category: Category::StrayToken,
        source: "extend X",
        expected: "expected `{` after extend",
    },
    Case {
        name: "stray-return-outside-fn",
        category: Category::StrayToken,
        source: "return 1",
        expected: "expected item declaration",
    },
    Case {
        name: "stray-use-alone",
        category: Category::StrayToken,
        source: "use",
        expected: "expected",
    },
    Case {
        name: "stray-as-without-type",
        category: Category::StrayToken,
        source: "fn f() -> Int { return 1 as }",
        expected: "expected",
    },
    Case {
        name: "operator-as-item",
        category: Category::StrayToken,
        source: "->",
        expected: "expected item declaration",
    },
    // --- bad literals -----------------------------------------------------
    Case {
        name: "unterminated-string",
        category: Category::BadLiteral,
        source: "fn f() { let x = \"abc }",
        expected: "unterminated",
    },
    Case {
        name: "unterminated-string-newline",
        category: Category::BadLiteral,
        source: "fn f() { let x = \"abc\n}",
        expected: "unterminated",
    },
    Case {
        name: "bad-escape",
        category: Category::BadLiteral,
        source: "fn f() { let x = \"\\q\"; }",
        expected: "escape",
    },
    Case {
        name: "truncated-unicode-escape",
        category: Category::BadLiteral,
        source: "fn f() { let x = \"\\x\"; }",
        expected: "escape",
    },
    Case {
        name: "unterminated-char",
        category: Category::BadLiteral,
        source: "fn f() { let x = 'a; }",
        expected: "unexpected character",
    },
    Case {
        name: "unterminated-block-comment",
        category: Category::BadLiteral,
        source: "/* unterminated",
        expected: "unterminated",
    },
    Case {
        name: "bad-hex-literal",
        category: Category::BadLiteral,
        source: "fn f() -> Int { return 0x }",
        expected: "hex",
    },
    Case {
        name: "bad-binary-literal",
        category: Category::BadLiteral,
        source: "fn f() -> Int { return 0b }",
        expected: "binary",
    },
    Case {
        name: "suffixed-integer",
        category: Category::BadLiteral,
        source: "fn f() -> Int { return 123abc }",
        expected: "suffix",
    },
    // --- misplaced punctuation -------------------------------------------
    Case {
        name: "equals-as-item",
        category: Category::MisplacedPunctuation,
        source: "=",
        expected: "expected item declaration",
    },
    Case {
        name: "semicolon-as-item",
        category: Category::MisplacedPunctuation,
        source: ";",
        expected: "expected item declaration",
    },
    Case {
        name: "comma-as-item",
        category: Category::MisplacedPunctuation,
        source: ",",
        expected: "expected item declaration",
    },
    Case {
        name: "double-semicolon-in-block",
        category: Category::MisplacedPunctuation,
        source: "fn f() { return 1; ; }",
        expected: "expected",
    },
    Case {
        name: "semicolon-after-item",
        category: Category::MisplacedPunctuation,
        source: "fn f() { let x = 1 };",
        expected: "expected item declaration",
    },
    Case {
        name: "comma-in-empty-params",
        category: Category::MisplacedPunctuation,
        source: "fn f(,) {}",
        expected: "expected",
    },
    Case {
        name: "missing-type-after-colon",
        category: Category::MisplacedPunctuation,
        source: "fn f(a: ) {}",
        expected: "expected",
    },
    Case {
        name: "arrow-in-return-type",
        category: Category::MisplacedPunctuation,
        source: "fn f() -> (Int -> ) {}",
        expected: "expected",
    },
    Case {
        name: "assign-without-rhs",
        category: Category::MisplacedPunctuation,
        source: "a = ",
        expected: "expected item declaration",
    },
    // --- broken patterns --------------------------------------------------
    Case {
        name: "pattern-missing-element",
        category: Category::BadPattern,
        source: "fn f() { let (a, = 1 }",
        expected: "expected",
    },
    Case {
        name: "struct-pattern-missing-value",
        category: Category::BadPattern,
        source: "fn f() { let S { a: } = 1 }",
        expected: "expected",
    },
    Case {
        name: "match-arm-pattern-missing-value",
        category: Category::BadPattern,
        source: "fn f() { match x { S { a: } => 1 } }",
        expected: "expected",
    },
    Case {
        name: "match-arm-missing-body",
        category: Category::BadPattern,
        source: "fn f() { match x { _ if => 1 } }",
        expected: "expected",
    },
    Case {
        name: "match-arm-missing-expr",
        category: Category::BadPattern,
        source: "fn f() { match x { _ => } }",
        expected: "expected expression",
    },
    // --- pattern completeness: malformed or / range patterns -----------------
    Case {
        name: "match-arm-range-leading-non-integer",
        category: Category::BadPattern,
        source: "fn f() { match x { ..y => 1, _ => 0 } }",
        expected: "expected integer after `..`",
    },
    Case {
        name: "match-arm-range-double-dot",
        category: Category::BadPattern,
        source: "fn f() { match x { 1..2..3 => 1, _ => 0 } }",
        expected: "expected `=>` in match arm",
    },
    // --- recovery: several independent errors -----------------------------
    Case {
        name: "two-broken-items",
        category: Category::Recovery,
        source: "fn f() {}\nfn () {}\nfn g() { return 1 }",
        expected: "expected function name",
    },
    Case {
        name: "broken-item-between-valid-items",
        category: Category::Recovery,
        source: "fn f() {} struct { } fn g() {}",
        expected: "expected",
    },
    Case {
        name: "value-among-items",
        category: Category::Recovery,
        source: "fn f() {} 123 fn g() {}",
        expected: "expected item declaration",
    },
    // --- stack: recursion depth guard -------------------------------------
    Case {
        name: "depth-parens",
        category: Category::StrayToken,
        source: "fn f() { let x = (((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((1; }",
        expected: "nested too deeply",
    },
    Case {
        name: "depth-blocks",
        category: Category::StrayToken,
        source: "fn f() { {{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{{ }",
        expected: "nested too deeply",
    },
];

/// Parse without letting a panic escape the harness, and enforce the contract
/// every failure has to satisfy.
fn parse_checked(source: &str, interface: bool) -> (Result<(), Vec<ParseError>>, Duration) {
    let start = Instant::now();
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        if interface {
            parse_interface_source(source).map(|_| ())
        } else {
            parse_source(source).map(|_| ())
        }
    }))
    .unwrap_or_else(|payload| {
        let message = payload
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
            .unwrap_or_else(|| "<non-string panic payload>".to_owned());
        panic!("parsing panicked for {source:?}: {message}");
    });
    let elapsed = start.elapsed();
    assert!(
        elapsed < Duration::from_secs(5),
        "parsing {source:?} took {elapsed:?}"
    );

    if let Err(errors) = &outcome {
        assert!(
            !errors.is_empty(),
            "parsing failed without a diagnostic for {source:?}"
        );
        for error in errors {
            assert!(
                !error.message.trim().is_empty(),
                "empty diagnostic message for {source:?}"
            );
            assert!(
                error.span.start <= error.span.end && error.span.end <= source.len(),
                "diagnostic span {:?} is out of range for {source:?} (len {})",
                error.span,
                source.len()
            );
            assert!(
                source.is_char_boundary(error.span.start)
                    && source.is_char_boundary(error.span.end),
                "diagnostic span {:?} splits a UTF-8 sequence in {source:?}",
                error.span
            );
        }
    }
    (outcome, elapsed)
}

/// Assert that a malformed case fails with the expected diagnostic category.
fn assert_case(case: &Case, interface: bool) {
    let (outcome, _) = parse_checked(case.source, interface);
    let errors = match outcome {
        Ok(()) => panic!(
            "[{}] malformed input parsed successfully ({:?})",
            case.name, case.source
        ),
        Err(errors) => errors,
    };
    assert!(
        errors[0].message.contains(case.expected),
        "[{}] expected diagnostic containing {:?}, got {:?} (category {:?})",
        case.name,
        case.expected,
        errors[0].message,
        case.category
    );
}

#[test]
fn malformed_corpus_reports_spanned_diagnostics() {
    for case in CORPUS {
        assert_case(case, false);
    }
}

#[test]
fn interface_mode_malformed_corpus_reports_spanned_diagnostics() {
    // Interface artifacts legitimately omit bodies (`const C: Int` is a valid
    // interface declaration), so source-mode truncations may parse here. The
    // no-panic/span contract still applies to every entry, and input that is
    // lexically broken or has unpaired delimiters is invalid in both modes.
    for case in CORPUS {
        let (outcome, _) = parse_checked(case.source, true);
        if matches!(case.category, Category::BadLiteral | Category::Unbalanced) {
            assert!(
                outcome.is_err(),
                "[{}] malformed interface parsed successfully ({:?})",
                case.name,
                case.source
            );
        }
    }
}

#[test]
fn every_category_is_covered() {
    // Keep the corpus honest: it is the registry for the diagnostic categories,
    // so dropping the last case of a category is a test failure.
    for category in [
        Category::Truncation,
        Category::Unbalanced,
        Category::StrayToken,
        Category::BadLiteral,
        Category::MisplacedPunctuation,
        Category::BadPattern,
        Category::Recovery,
    ] {
        assert!(
            CORPUS.iter().any(|case| case.category == category),
            "corpus lost its {category:?} cases"
        );
    }
}

#[test]
fn recovery_reports_every_independent_error() {
    let source = "fn () {}\nfn good() { return 1 }\nstruct { }\nfn g() { let x = ; }\n";
    let (outcome, _) = parse_checked(source, false);
    let errors = outcome.expect_err("source has several independent errors");
    assert!(
        errors.len() >= 3,
        "expected recovery to keep reporting past the first error, got {errors:?}"
    );
    let mut spans: Vec<usize> = errors.iter().map(|error| error.span.start).collect();
    spans.sort_unstable();
    spans.dedup();
    assert_eq!(
        spans.len(),
        errors.len(),
        "distinct mistakes must not collapse onto one span: {errors:?}"
    );
}

#[test]
fn broken_item_does_not_swallow_following_items() {
    // `fn () {}` has no name; the following valid item must still parse and the
    // error must point at the missing name, not at the file start.
    let source = "fn () {}\nfn good() {}\n";
    let errors = parse_source(source).expect_err("missing function name");
    assert_eq!(errors.len(), 1, "unexpected cascade: {errors:?}");
    assert!(
        errors[0].span.start >= 3,
        "diagnostic should point at the missing name, got {:?}",
        errors[0].span
    );
    assert_eq!(
        source[errors[0].span.start..errors[0].span.end].trim(),
        "(",
        "diagnostic should point at the token after `fn`"
    );
}

#[test]
fn unexpected_token_diagnostic_names_the_token() {
    let source = "fn f() { if x }";
    let errors = parse_source(source).expect_err("`if` needs a block");
    assert_eq!(errors.len(), 1, "unexpected cascade: {errors:?}");
    assert!(
        errors[0].message.contains("found `}`"),
        "diagnostic should name the unexpected token: {:?}",
        errors[0].message
    );
    assert_eq!(
        errors[0].span.start,
        source.find('}').expect("brace exists"),
        "diagnostic should point at the unexpected token"
    );
}

#[test]
fn item_keyword_typo_gets_a_suggestion() {
    let errors = parse_source("fnn f() {}").expect_err("misspelled keyword");
    assert_eq!(errors.len(), 1, "unexpected cascade: {errors:?}");
    assert!(
        errors[0].message.contains("did you mean `fn`"),
        "expected a did-you-mean suggestion, got {:?}",
        errors[0].message
    );
}

#[test]
fn unclosed_delimiter_diagnostic_points_inside_the_file() {
    let source = "fn f() {\n    let x = [1, 2;\n}\n";
    let errors = parse_source(source).expect_err("unclosed bracket");
    for error in &errors {
        assert!(
            error.span.start > 0,
            "diagnostic points at the file start instead of the mistake: {error:?}"
        );
    }
}

#[test]
fn deep_nesting_is_rejected_with_depth_diagnostic() {
    let nested = 10_000usize;
    let cases: Vec<(&str, String)> = vec![
        (
            "parens",
            format!("fn f() {{ let x = {}1; }}", "(".repeat(nested)),
        ),
        (
            "unary-minus",
            format!("fn f() -> Int {{ return {}1 }}", "-".repeat(nested)),
        ),
        (
            "brackets",
            format!("fn f() {{ let x = {}1; }}", "[".repeat(nested)),
        ),
        (
            "pointer-types",
            format!("fn f() -> {}Int {{ }}", "*".repeat(nested)),
        ),
        (
            "generic-types",
            format!("type T = {}Int", "Array[".repeat(nested)),
        ),
        ("blocks", format!("fn f() {{ {} }}", "{".repeat(nested))),
        (
            "patterns",
            format!("fn f() {{ let {}_ = 1 }}", "(".repeat(nested)),
        ),
        (
            "assignments",
            format!("fn f() {{ {}1; }}", "a = ".repeat(nested)),
        ),
        (
            "else-if",
            format!("fn f() {{ if a {{ }} {} }}", "else if a { } ".repeat(nested)),
        ),
        ("go-chain", format!("fn f() {{ {}f() }}", "go ".repeat(nested))),
    ];
    for (name, source) in cases {
        let (outcome, elapsed) = parse_checked(&source, false);
        let errors = outcome.expect_err(&format!("[{name}] deep nesting must be rejected"));
        assert!(
            errors
                .iter()
                .any(|error| error.message.contains("nested too deeply")),
            "[{name}] expected a nesting-depth diagnostic, got {errors:?}"
        );
        assert!(
            errors[0].span.start > 0,
            "[{name}] depth diagnostic should point at the offending nesting site"
        );
        assert!(
            elapsed < Duration::from_secs(2),
            "[{name}] guard took {elapsed:?}, expected a bounded stop"
        );
    }
}

#[test]
fn nesting_below_the_limit_still_parses() {
    let source = format!(
        "fn f() {{ let x = {}1{}; }}",
        "(".repeat(20),
        ")".repeat(20)
    );
    parse_source(&source).expect("20 balanced nested parens");
    let source = format!("fn f() -> {}Int {{ }}", "*".repeat(20));
    parse_source(&source).expect("20 nested pointer types");
    let source = format!("fn f() {{ {} {} }}", "{".repeat(20), "}".repeat(20));
    parse_source(&source).expect("20 nested blocks");
    let source = format!("fn f() {{ if a {{ }} {} }}", "else if a { } ".repeat(20));
    parse_source(&source).expect("20 else-if links");
}

#[test]
fn truncation_sweep_never_panics() {
    // Prefix fuzzing: every prefix of a representative source must parse or
    // fail cleanly. Covers "EOF in the middle of anything" systematically
    // instead of hand-picking one truncation point.
    let sources = [
        "package demo\nuse foo::{bar, baz}\nfn f(x: Int) -> Int { let y = (x + 1) * 2; return y; }\n",
        "struct S { a: Int, b: [Int; 4] }\ntype T = *const S\ntype U = (Int, Bool) -> Int\n",
        "fn f() { match x { S { a: n } => n, _ if a => 1, _ => { return 0; } } }\n",
        "impl Display for S { fn show(x: Int) -> String { return \"x\"; } }\n",
        "fn f() { move (a) => a } fn g() { let c = |x| x; }\n",
    ];
    for source in sources {
        for end in 0..=source.len() {
            if !source.is_char_boundary(end) {
                continue;
            }
            let _ = parse_checked(&source[..end], false);
            let _ = parse_checked(&source[..end], true);
        }
    }
}

#[test]
fn diagnostic_backlog_is_bounded() {
    // A file full of junk items must not accumulate an unbounded error list
    // (editors render every diagnostic). Recovery skips to the next item, so
    // one error per item is enough.
    let source = (0..200).map(|_| "fn () {}\n").collect::<String>();
    let (outcome, elapsed) = parse_checked(&source, false);
    let errors = outcome.expect_err("junk items are not valid");
    assert!(
        errors.len() <= 400,
        "expected roughly one diagnostic per item, got {}",
        errors.len()
    );
    assert!(elapsed < Duration::from_secs(2), "took {elapsed:?}");
}

#[test]
fn body_reports_every_independent_statement_error() {
    // 同一函数体内的 N 处独立解析错误必须各报一条：语句级恢复不能只报第一条
    // 就把整个 block 丢弃、交给 item 级恢复跳走。
    let source = "fn f() -> Int {\n    let = 1\n    let = 2\n    let = 3\n    return 0\n}\n";
    let errors = parse_source(source).expect_err("three broken statements");
    assert_eq!(
        errors.len(),
        3,
        "expected one diagnostic per independent statement error, got {errors:?}"
    );
    let expected_spans: Vec<usize> = source
        .match_indices('=')
        .map(|(start, _)| start)
        .take(3)
        .collect();
    let spans: Vec<usize> = errors.iter().map(|error| error.span.start).collect();
    assert_eq!(
        spans, expected_spans,
        "diagnostics should point at each `=`"
    );
    for error in &errors {
        assert!(
            error.message.contains("expected identifier path segment"),
            "unexpected diagnostic: {error:?}"
        );
    }
}

#[test]
fn statement_recovery_resumes_after_nested_block_error() {
    // 内层 block 的错误由内层语句级恢复处理（恢复停在 `}` 前且不消费它）；
    // 外层后续语句仍要继续解析并各报一条，也不能多出 "expected `}`" 级联。
    let source = "fn f() -> Void {\n    if true { let = 1 }\n    let = 2\n}\n";
    let errors = parse_source(source).expect_err("two broken statements in nested scope");
    assert_eq!(errors.len(), 2, "unexpected cascades: {errors:?}");
    assert!(
        errors[0].span.start < errors[1].span.start,
        "diagnostics should be reported in source order: {errors:?}"
    );
}

#[test]
fn statement_recovery_keeps_missing_semicolon_error_and_later_errors() {
    // 缺 `;` 的内联诊断与后面的独立语句错误都要保留。
    let source = "fn f() -> Void {\n    1 2\n    let = 3\n}\n";
    let errors = parse_source(source).expect_err("missing `;` then a broken `let`");
    assert_eq!(errors.len(), 2, "unexpected cascades: {errors:?}");
    assert!(
        errors[0].message.contains("expected `;`"),
        "first diagnostic should be the missing `;`: {errors:?}"
    );
    assert!(
        errors[1]
            .message
            .contains("expected identifier path segment"),
        "second diagnostic should survive recovery: {errors:?}"
    );
}

#[test]
fn statement_recovery_reaches_each_match_arm_body() {
    // match 的每个 arm 块体各自做语句级恢复：两个 arm 里的独立错误都要报。
    let source = "fn f(x: Int) -> Void {\n    match x {\n        _ => { let = 1 },\n        _ => { let = 2 }\n    }\n}\n";
    let errors = parse_source(source).expect_err("two broken arm bodies");
    assert_eq!(errors.len(), 2, "unexpected cascades: {errors:?}");
}

#[test]
fn adversarial_statement_junk_is_bounded() {
    // 恢复必须按 token 前进：200 条坏语句只有 200 条诊断，耗时有界（无死循环）。
    let mut source = String::from("fn f() -> Void {\n");
    for _ in 0..200 {
        source.push_str("    let = 1\n");
    }
    source.push_str("}\n");
    let (outcome, elapsed) = parse_checked(&source, false);
    let errors = outcome.expect_err("junk statements are not valid");
    assert_eq!(
        errors.len(),
        200,
        "expected one diagnostic per broken statement, got {}",
        errors.len()
    );
    assert!(elapsed < Duration::from_secs(2), "took {elapsed:?}");
}

#[test]
fn valid_program_still_parses_after_recovery_changes() {
    let source = "\
package demo

use std.io.{Reader, Writer as StreamWriter}
use std.collections.HashMap as Map

const LIMIT: Int = 1_000

struct S { a: Int, b: Bool }

fn f(x: Int) -> Int {
    let y = (x + 1) * 2;
    if y > 3 { return y; } else if y == 3 { return 0; } else { return -y; }
}
";
    if let Err(errors) = parse_source(source) {
        panic!("valid program rejected: {errors:?}");
    }
    if let Err(errors) = parse_interface_source("struct S { a: Int }\nfn f() -> Int\n") {
        panic!("valid interface rejected: {errors:?}");
    }
}
