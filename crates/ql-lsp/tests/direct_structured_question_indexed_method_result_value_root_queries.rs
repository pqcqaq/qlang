use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use ql_analysis::{analyze_package, analyze_package_dependencies, analyze_source};
use ql_lsp::bridge::{
    declaration_for_dependency_values, declaration_for_package_analysis,
    definition_for_dependency_values, definition_for_package_analysis, hover_for_dependency_values,
    hover_for_package_analysis, references_for_dependency_values, references_for_package_analysis,
    span_to_range,
};
use ql_span::Span;
use tower_lsp::lsp_types::request::GotoDeclarationResponse;
use tower_lsp::lsp_types::{GotoDefinitionResponse, HoverContents, Location, Position, Url};

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock should be after unix epoch")
            .as_nanos();
        let path = env::temp_dir().join(format!("{prefix}-{unique}"));
        fs::create_dir_all(&path).expect("create temporary test directory");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn write(&self, relative: &str, contents: &str) -> PathBuf {
        let path = self.path.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent directory for temp file");
        }
        fs::write(&path, contents).expect("write temp file");
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[derive(Clone, Copy)]
enum StructuredKind {
    If,
    Match,
}

impl StructuredKind {
    fn label(self) -> &'static str {
        match self {
            Self::If => "if",
            Self::Match => "match",
        }
    }

    fn receiver_expr(self) -> &'static str {
        match self {
            Self::If => "if flag { maybe_children()? } else { maybe_children()? }",
            Self::Match => {
                "match flag {\n        true => maybe_children()?,\n        false => maybe_children()?,\n    }"
            }
        }
    }
}

fn nth_offset(source: &str, needle: &str, occurrence: usize) -> usize {
    source
        .match_indices(needle)
        .nth(occurrence.saturating_sub(1))
        .map(|(start, _)| start)
        .expect("needle occurrence should exist")
}

fn offset_to_position(source: &str, offset: usize) -> Position {
    let prefix = &source[..offset];
    let line = prefix.bytes().filter(|byte| *byte == b'\n').count() as u32;
    let line_start = prefix.rfind('\n').map(|index| index + 1).unwrap_or(0);
    Position::new(line, prefix[line_start..].chars().count() as u32)
}

fn assert_dependency_location(location: &Location, dep_qi: &Path, snippet: &str) {
    let artifact = fs::read_to_string(dep_qi)
        .expect("dependency interface artifact should exist")
        .replace("\r\n", "\n");
    let start = artifact
        .find(snippet)
        .expect("dependency snippet should exist");
    assert_eq!(
        location
            .uri
            .to_file_path()
            .expect("dependency URI should convert to a file path")
            .canonicalize()
            .expect("dependency URI path should canonicalize"),
        dep_qi
            .canonicalize()
            .expect("dependency artifact path should canonicalize"),
    );
    assert_eq!(
        location.range,
        span_to_range(&artifact, Span::new(start, start + snippet.len())),
    );
}

fn dependency_qi() -> &'static str {
    r#"
// qlang interface v1
// package: dep

// source: src/lib.ql
package demo.dep

pub struct Leaf {
    value: Int,
}

pub struct Child {
    value: Int,
}

pub fn maybe_children() -> Option[[Child; 2]]

impl Child {
    pub fn leaf(self) -> Leaf
}
"#
}

fn build_source(structured: StructuredKind, broken: bool) -> String {
    let broken_line = if broken {
        "    let broken: Int = \"oops\"\n"
    } else {
        ""
    };
    format!(
        r#"
package demo.app

use demo.dep.maybe_children

pub fn read(flag: Bool) -> Int {{
    let current = ({receiver})[0].leaf()
{broken_line}    return current.value + current.value
}}
"#,
        receiver = structured.receiver_expr(),
        broken_line = broken_line,
    )
}

fn run_root_query_case(structured: StructuredKind, broken: bool) {
    let temp = TempDir::new(&format!(
        "ql-lsp-direct-structured-question-indexed-{}-method-result-value-root-query{}",
        structured.label(),
        if broken { "-broken" } else { "" }
    ));
    let app_root = temp.path().join("workspace").join("app");

    temp.write(
        "workspace/dep/qlang.toml",
        r#"
[package]
name = "dep"
"#,
    );
    let dep_qi = temp.write("workspace/dep/dep.qi", dependency_qi());
    temp.write(
        "workspace/app/qlang.toml",
        r#"
[package]
name = "app"

[references]
packages = ["../dep"]
"#,
    );
    let source = build_source(structured, broken);
    let app_file = temp.write("workspace/app/src/lib.ql", &source);
    let uri = Url::from_file_path(&app_file).expect("app path should convert to file URL");
    let current_usage = nth_offset(&source, "current", 2);
    let root_position = offset_to_position(&source, current_usage);

    if broken {
        assert!(analyze_package(&app_root).is_err());
        let package = analyze_package_dependencies(&app_root)
            .expect("dependency-only package analysis should succeed");

        let hover = hover_for_dependency_values(&source, &package, root_position).expect(
            "direct structured question indexed method-result value root hover should exist",
        );
        let HoverContents::Markup(markup) = hover.contents else {
            panic!("hover should use markdown")
        };
        assert!(markup.value.contains("**struct** `Leaf`"));
        assert!(markup.value.contains("struct Leaf"));

        let definition = definition_for_dependency_values(&source, &package, root_position).expect(
            "direct structured question indexed method-result value root definition should exist",
        );
        let GotoDefinitionResponse::Scalar(location) = definition else {
            panic!("definition should be one location")
        };
        assert_dependency_location(&location, &dep_qi, "pub struct Leaf {\n    value: Int,\n}");

        let declaration = declaration_for_dependency_values(&source, &package, root_position)
            .expect(
                "direct structured question indexed method-result value root declaration should exist",
            );
        let GotoDeclarationResponse::Scalar(location) = declaration else {
            panic!("declaration should be one location")
        };
        assert_dependency_location(&location, &dep_qi, "pub struct Leaf {\n    value: Int,\n}");

        let without_declaration = references_for_dependency_values(
            &uri,
            &source,
            &package,
            root_position,
            false,
        )
        .expect(
            "direct structured question indexed method-result value root references should exist",
        );
        assert_eq!(
            without_declaration,
            vec![
                Location::new(
                    uri.clone(),
                    span_to_range(
                        &source,
                        Span::new(current_usage, current_usage + "current".len()),
                    ),
                ),
                Location::new(
                    uri.clone(),
                    span_to_range(
                        &source,
                        Span::new(
                            nth_offset(&source, "current", 3),
                            nth_offset(&source, "current", 3) + "current".len(),
                        ),
                    ),
                ),
            ]
        );

        let with_declaration =
            references_for_dependency_values(&uri, &source, &package, root_position, true)
                .expect(
                    "direct structured question indexed method-result value root references with declaration should exist",
                );
        assert_eq!(with_declaration.len(), 4);
        assert_dependency_location(
            &with_declaration[0],
            &dep_qi,
            "pub struct Leaf {\n    value: Int,\n}",
        );
        assert_eq!(
            &with_declaration[1..],
            &[
                Location::new(
                    uri.clone(),
                    span_to_range(
                        &source,
                        Span::new(
                            nth_offset(&source, "current", 1),
                            nth_offset(&source, "current", 1) + "current".len(),
                        ),
                    ),
                ),
                Location::new(
                    uri.clone(),
                    span_to_range(
                        &source,
                        Span::new(current_usage, current_usage + "current".len()),
                    ),
                ),
                Location::new(
                    uri.clone(),
                    span_to_range(
                        &source,
                        Span::new(
                            nth_offset(&source, "current", 3),
                            nth_offset(&source, "current", 3) + "current".len(),
                        ),
                    ),
                ),
            ]
        );
    } else {
        let package = analyze_package(&app_root).expect("package analysis should succeed");
        let analysis = analyze_source(&source).expect("source should analyze");

        let hover = hover_for_package_analysis(&source, &analysis, &package, root_position).expect(
            "direct structured question indexed method-result value root hover should exist",
        );
        let HoverContents::Markup(markup) = hover.contents else {
            panic!("hover should use markdown")
        };
        assert!(markup.value.contains("**struct** `Leaf`"));
        assert!(markup.value.contains("struct Leaf"));

        let definition = definition_for_package_analysis(
            &uri,
            &source,
            &analysis,
            &package,
            root_position,
        )
        .expect(
            "direct structured question indexed method-result value root definition should exist",
        );
        let GotoDefinitionResponse::Scalar(location) = definition else {
            panic!("definition should be one location")
        };
        assert_dependency_location(&location, &dep_qi, "pub struct Leaf {\n    value: Int,\n}");

        let declaration = declaration_for_package_analysis(
            &uri,
            &source,
            &analysis,
            &package,
            root_position,
        )
        .expect(
            "direct structured question indexed method-result value root declaration should exist",
        );
        let GotoDeclarationResponse::Scalar(location) = declaration else {
            panic!("declaration should be one location")
        };
        assert_dependency_location(&location, &dep_qi, "pub struct Leaf {\n    value: Int,\n}");

        let without_declaration = references_for_package_analysis(
            &uri,
            &source,
            &analysis,
            &package,
            root_position,
            false,
        )
        .expect(
            "direct structured question indexed method-result value root references should exist",
        );
        assert_eq!(
            without_declaration,
            vec![
                Location::new(
                    uri.clone(),
                    span_to_range(
                        &source,
                        Span::new(current_usage, current_usage + "current".len()),
                    ),
                ),
                Location::new(
                    uri.clone(),
                    span_to_range(
                        &source,
                        Span::new(
                            nth_offset(&source, "current", 3),
                            nth_offset(&source, "current", 3) + "current".len(),
                        ),
                    ),
                ),
            ]
        );

        let with_declaration =
            references_for_package_analysis(&uri, &source, &analysis, &package, root_position, true)
                .expect(
                    "direct structured question indexed method-result value root references with declaration should exist",
                );
        assert_eq!(with_declaration.len(), 4);
        assert_dependency_location(
            &with_declaration[0],
            &dep_qi,
            "pub struct Leaf {\n    value: Int,\n}",
        );
        assert_eq!(
            &with_declaration[1..],
            &[
                Location::new(
                    uri.clone(),
                    span_to_range(
                        &source,
                        Span::new(
                            nth_offset(&source, "current", 1),
                            nth_offset(&source, "current", 1) + "current".len(),
                        ),
                    ),
                ),
                Location::new(
                    uri.clone(),
                    span_to_range(
                        &source,
                        Span::new(current_usage, current_usage + "current".len()),
                    ),
                ),
                Location::new(
                    uri.clone(),
                    span_to_range(
                        &source,
                        Span::new(
                            nth_offset(&source, "current", 3),
                            nth_offset(&source, "current", 3) + "current".len(),
                        ),
                    ),
                ),
            ]
        );
    }
}

#[test]
fn root_queries_work_on_if_direct_structured_question_indexed_method_result_value_roots() {
    run_root_query_case(StructuredKind::If, false);
}

#[test]
fn root_queries_work_on_match_direct_structured_question_indexed_method_result_value_roots() {
    run_root_query_case(StructuredKind::Match, false);
}

#[test]
fn root_queries_fallback_on_if_direct_structured_question_indexed_method_result_value_roots() {
    run_root_query_case(StructuredKind::If, true);
}

#[test]
fn root_queries_fallback_on_match_direct_structured_question_indexed_method_result_value_roots() {
    run_root_query_case(StructuredKind::Match, true);
}
