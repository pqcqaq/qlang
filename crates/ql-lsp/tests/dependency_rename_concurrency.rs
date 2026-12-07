//! Renaming a dependency import when the call sites live inside `go` and
//! `scope` bodies.
//!
//! The occurrence walkers only see what they traverse; a body the walker skips
//! silently drops identifiers from rename, references and highlight. These
//! tests pin the two S1-era concurrency bodies that used to be skipped.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use ql_analysis::{analyze_package, analyze_source};
use ql_lsp::bridge::{rename_for_dependency_imports, span_to_range};
use tower_lsp::lsp_types::{Position, Url};

const DEP_INTERFACE: &str = "// qlang interface v1
// package: dep

// source: src/lib.ql
package demo.dep

pub fn helper() -> Int
";

const APP_SOURCE: &str = r#"package demo.app

use demo.dep.helper

pub fn main() -> Int {
    let handle = go helper()
    let joined = handle.join()
    scope {
        helper()
    }
    return helper()
}
"#;

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock should be after unix epoch")
            .as_nanos();
        let path = std::env::temp_dir().join(format!("{prefix}-{unique}"));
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

fn offset_to_position(source: &str, offset: usize) -> Position {
    let prefix = &source[..offset];
    let line = prefix.bytes().filter(|byte| *byte == b'\n').count() as u32;
    let line_start = prefix.rfind('\n').map(|index| index + 1).unwrap_or(0);
    Position::new(line, prefix[line_start..].chars().count() as u32)
}

fn write_workspace(temp: &TempDir, source: &str) -> (PathBuf, PathBuf) {
    temp.write(
        "workspace/dep/qlang.toml",
        r#"
[package]
name = "dep"
"#,
    );
    temp.write("workspace/dep/dep.qi", DEP_INTERFACE);
    temp.write(
        "workspace/app/qlang.toml",
        r#"
[package]
name = "app"

[references]
packages = ["../dep"]
"#,
    );
    let app_path = temp.write("workspace/app/src/lib.ql", source);
    (temp.path().join("workspace/app"), app_path)
}

#[test]
fn rename_rewrites_call_sites_inside_go_and_scope_bodies() {
    let temp = TempDir::new("ql-lsp-rename-concurrency-bodies");
    let (app_root, app_path) = write_workspace(&temp, APP_SOURCE);
    let package = analyze_package(&app_root).expect("package analysis should succeed");
    let _analysis = analyze_source(APP_SOURCE).expect("source should analyze");

    let use_offset = APP_SOURCE.find("helper").expect("import should exist");
    let uri = Url::from_file_path(&app_path).expect("app path should convert to file URL");
    let edit = rename_for_dependency_imports(
        &uri,
        APP_SOURCE,
        &package,
        offset_to_position(APP_SOURCE, use_offset),
        "assist",
    )
    .expect("rename should be accepted")
    .expect("rename should produce a workspace edit");

    let changes = edit
        .changes
        .expect("workspace edit should contain direct changes");
    let mut edits = changes
        .get(&uri)
        .expect("workspace edit should target the source URI")
        .clone();
    edits.sort_by_key(|edit| (edit.range.start.line, edit.range.start.character));

    let occurrences = APP_SOURCE
        .match_indices("helper")
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    assert_eq!(
        occurrences.len(),
        4,
        "the fixture should name the import once and call it three times"
    );
    assert_eq!(edits.len(), occurrences.len(), "{edits:?}");
    for (edit, start) in edits.iter().zip(occurrences.iter()) {
        assert_eq!(
            edit.range,
            span_to_range(APP_SOURCE, ql_span::Span::new(*start, *start + "helper".len())),
        );
    }
    assert_eq!(edits[0].new_text, "helper as assist");
    for edit in &edits[1..] {
        assert_eq!(edit.new_text, "assist");
    }
}

#[test]
fn rename_rewrites_a_go_expression_nested_in_a_scope_body() {
    let source = r#"package demo.app

use demo.dep.helper

pub fn main() -> Int {
    scope {
        let nested = go helper()
        let joined = nested.join()
    }
    return 0
}
"#;
    let temp = TempDir::new("ql-lsp-rename-nested-concurrency-bodies");
    let (app_root, app_path) = write_workspace(&temp, source);
    let package = analyze_package(&app_root).expect("package analysis should succeed");

    let use_offset = source.find("helper").expect("import should exist");
    let uri = Url::from_file_path(&app_path).expect("app path should convert to file URL");
    let edit = rename_for_dependency_imports(
        &uri,
        source,
        &package,
        offset_to_position(source, use_offset),
        "assist",
    )
    .expect("rename should be accepted")
    .expect("rename should produce a workspace edit");

    let changes = edit
        .changes
        .expect("workspace edit should contain direct changes");
    let mut edits = changes
        .get(&uri)
        .expect("workspace edit should target the source URI")
        .clone();
    edits.sort_by_key(|edit| (edit.range.start.line, edit.range.start.character));

    let occurrences = source
        .match_indices("helper")
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    assert_eq!(occurrences.len(), 2);
    assert_eq!(edits.len(), occurrences.len(), "{edits:?}");
    assert_eq!(edits[0].new_text, "helper as assist");
    assert_eq!(edits[1].new_text, "assist");
    assert_eq!(
        edits[1].range,
        span_to_range(
            source,
            ql_span::Span::new(occurrences[1], occurrences[1] + "helper".len()),
        ),
    );
}
