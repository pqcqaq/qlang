//! Cross-package traits reached through a dependency interface artifact.
//!
//! A dependency hands its consumer only the `.qi`. The interface artifact keeps
//! the trait declaration (default bodies included, see
//! `crates/ql-project/src/render.rs::render_trait_signature`), so the consumer
//! side must be able to complete, hover and goto the imported trait and its
//! methods. The `.qi` fixture below is written exactly the way
//! `render_module_interface` emits it.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use ql_analysis::{analyze_package, analyze_source};
use ql_lsp::bridge::{
    completion_for_package_analysis, definition_for_package_analysis,
    hover_for_package_analysis, span_to_range,
};
use tower_lsp::lsp_types::{
    CompletionResponse, GotoDefinitionResponse, HoverContents, Position, Url,
};

const DEP_INTERFACE: &str = r#"// qlang interface v1
// package: dep

// source: src/lib.ql
package demo.dep

pub trait Greeter {
    fn greet(&self) -> Int
    fn loud(&self) -> Int { self.greet() + 1 }
}

pub struct Greeting {
    value: Int,
}

impl Greeting {
    pub fn new(value: Int) -> Greeting

    pub fn value(&self) -> Int
}

impl Greeter for Greeting {
}
"#;

const APP_SOURCE: &str = r#"
package demo.app

use demo.dep.Greeter

pub struct Local {
    value: Int,
}

impl Greeter for Local {
    fn greet(&self) -> Int {
        return self.value
    }
}

pub fn describe(local: Local) -> Int {
    return local.greet()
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

fn nth_offset(source: &str, needle: &str, occurrence: usize) -> usize {
    source
        .match_indices(needle)
        .nth(occurrence - 1)
        .map(|(index, _)| index)
        .unwrap_or_else(|| panic!("occurrence {occurrence} of {needle:?} should exist"))
}

/// Writes a dependency package carrying `DEP_INTERFACE` plus an app package
/// that references it and uses `APP_SOURCE`.
fn write_workspace(temp: &TempDir) -> (PathBuf, PathBuf) {
    temp.write(
        "workspace/dep/qlang.toml",
        r#"
[package]
name = "dep"
"#,
    );
    temp.write("workspace/dep/src/lib.ql", DEP_INTERFACE);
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
    let app_path = temp.write("workspace/app/src/lib.ql", APP_SOURCE);
    (temp.path().join("workspace/app"), app_path)
}

fn dependency_interface(temp: &TempDir) -> String {
    fs::read_to_string(temp.path().join("workspace/dep/dep.qi"))
        .expect("dependency interface should exist")
        .replace("\r\n", "\n")
}

fn hover_markup(value: tower_lsp::lsp_types::Hover) -> String {
    let HoverContents::Markup(markup) = value.contents else {
        panic!("dependency hover should use markdown");
    };
    markup.value
}

fn goto_location(
    app_path: &Path,
    analysis: &ql_analysis::Analysis,
    package: &ql_analysis::PackageAnalysis,
    position: Position,
) -> tower_lsp::lsp_types::Location {
    let uri = Url::from_file_path(app_path).expect("app path should convert to file URL");
    let definition =
        definition_for_package_analysis(&uri, APP_SOURCE, analysis, package, position)
            .expect("dependency trait symbol should goto definition");
    let GotoDefinitionResponse::Scalar(location) = definition else {
        panic!("definition should be one location");
    };
    location
}

fn assert_dependency_span(
    temp: &TempDir,
    location: &tower_lsp::lsp_types::Location,
    artifact: &str,
    start: usize,
    length: usize,
) {
    assert_eq!(
        location
            .uri
            .to_file_path()
            .expect("dependency URI should convert to a file path")
            .canonicalize()
            .expect("dependency URI path should canonicalize"),
        temp.path()
            .join("workspace/dep/dep.qi")
            .canonicalize()
            .expect("interface path should canonicalize"),
    );
    assert_eq!(
        location.range,
        span_to_range(artifact, ql_span::Span::new(start, start + length)),
    );
}

#[test]
fn imported_trait_declaration_completes_at_the_import_root() {
    let temp = TempDir::new("ql-lsp-dep-trait-completion");
    let (app_root, _app_path) = write_workspace(&temp);
    let package = analyze_package(&app_root).expect("package analysis should succeed");
    let analysis = analyze_source(APP_SOURCE).expect("source should analyze");

    let offset = nth_offset(APP_SOURCE, "demo.dep.Greeter", 1) + "demo.dep.".len();
    let Some(CompletionResponse::Array(items)) = completion_for_package_analysis(
        APP_SOURCE,
        &analysis,
        &package,
        offset_to_position(APP_SOURCE, offset),
    ) else {
        panic!("dependency package root should complete");
    };
    assert!(
        items.iter().any(|item| item.label == "Greeter"),
        "{:?}",
        items.iter().map(|item| &item.label).collect::<Vec<_>>()
    );
}

#[test]
fn imported_trait_declaration_hovers_and_gotos() {
    let temp = TempDir::new("ql-lsp-dep-trait-declaration");
    let (app_root, app_path) = write_workspace(&temp);
    let package = analyze_package(&app_root).expect("package analysis should succeed");
    let analysis = analyze_source(APP_SOURCE).expect("source should analyze");

    // The second `Greeter` occurrence is the `impl Greeter for Local` path.
    let impl_offset = nth_offset(APP_SOURCE, "Greeter", 2);
    let position = offset_to_position(APP_SOURCE, impl_offset);
    let markup = hover_markup(
        hover_for_package_analysis(APP_SOURCE, &analysis, &package, position)
            .expect("imported trait declaration should hover"),
    );
    assert!(markup.contains("Greeter"), "{markup}");

    let artifact = dependency_interface(&temp);
    let location = goto_location(&app_path, &analysis, &package, position);
    let start = artifact
        .find("pub trait Greeter")
        .expect("trait declaration should exist");
    let end = artifact
        .find("}\n\npub struct Greeting")
        .expect("trait declaration end should exist")
        + 1;
    assert_dependency_span(&temp, &location, &artifact, start, end - start);
}

#[test]
fn imported_trait_required_method_hovers_and_gotos() {
    let temp = TempDir::new("ql-lsp-dep-trait-method");
    let (app_root, app_path) = write_workspace(&temp);
    let package = analyze_package(&app_root).expect("package analysis should succeed");
    let analysis = analyze_source(APP_SOURCE).expect("source should analyze");

    let call_offset = nth_offset(APP_SOURCE, "local.greet", 1) + "local.".len();
    let position = offset_to_position(APP_SOURCE, call_offset);
    let markup = hover_markup(
        hover_for_package_analysis(APP_SOURCE, &analysis, &package, position)
            .expect("imported trait method should hover"),
    );
    assert!(markup.contains("greet(&self)"), "{markup}");

    // A concrete `impl Greeter for Local` overrides the imported declaration, so
    // the call resolves to the local implementation body in the app file.
    let name_start = nth_offset(APP_SOURCE, "greet(&self)", 1);
    let location = goto_location(&app_path, &analysis, &package, position);
    assert_eq!(
        location
            .uri
            .to_file_path()
            .expect("app URI should convert to a file path")
            .canonicalize()
            .expect("app URI path should canonicalize"),
        app_path.canonicalize().expect("app path should canonicalize"),
    );
    assert_eq!(
        location.range,
        span_to_range(
            APP_SOURCE,
            ql_span::Span::new(name_start, name_start + "greet".len()),
        ),
    );
}
