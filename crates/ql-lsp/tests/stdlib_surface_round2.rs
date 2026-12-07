//! Round-2 stdlib surface coverage: `std.mmio`, `std.sync` and `std.array`
//! reached from an app package through real package references.
//!
//! Every fixture is copied from the real `stdlib/packages` tree, so these tests
//! exercise the interface artifacts the stdlib actually publishes (the same
//! files a consumer project sees).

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

fn copy_dir(source: &Path, target: &Path) {
    fs::create_dir_all(target).expect("create copied directory");
    for entry in fs::read_dir(source).expect("read stdlib directory") {
        let entry = entry.expect("read stdlib entry");
        let path = entry.path();
        let destination = target.join(entry.file_name());
        if path.is_dir() {
            copy_dir(&path, &destination);
        } else {
            fs::copy(&path, &destination).expect("copy stdlib file");
        }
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

/// Copy the real stdlib package tree into the fixture workspace and write an app
/// package that references `package`.
fn write_workspace(temp: &TempDir, package: &str, source: &str) -> (PathBuf, PathBuf) {
    let real_stdlib = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../stdlib/packages");
    copy_dir(
        &real_stdlib,
        &temp.path().join("workspace/stdlib/packages"),
    );
    temp.write(
        "workspace/app/qlang.toml",
        &format!(
            r#"
[package]
name = "app"

[references]
packages = ["../stdlib/packages/{package}"]
"#
        ),
    );
    let app_path = temp.write("workspace/app/src/lib.ql", source);
    (temp.path().join("workspace/app"), app_path)
}

fn stdlib_interface(temp: &TempDir, package: &str, file: &str) -> String {
    fs::read_to_string(
        temp.path()
            .join("workspace/stdlib/packages")
            .join(package)
            .join(file),
    )
    .expect("stdlib interface should have been copied")
    .replace("\r\n", "\n")
}

fn completion_labels(
    source: &str,
    analysis: &ql_analysis::Analysis,
    package: &ql_analysis::PackageAnalysis,
    position: Position,
) -> Vec<String> {
    let Some(CompletionResponse::Array(items)) =
        completion_for_package_analysis(source, analysis, package, position)
    else {
        panic!("completion should return an array");
    };
    items.into_iter().map(|item| item.label).collect()
}

fn hover_markup(
    source: &str,
    analysis: &ql_analysis::Analysis,
    package: &ql_analysis::PackageAnalysis,
    position: Position,
) -> String {
    let hover = hover_for_package_analysis(source, analysis, package, position)
        .expect("member should hover");
    let HoverContents::Markup(markup) = hover.contents else {
        panic!("dependency hover should use markdown");
    };
    markup.value
}

fn goto_location(
    app_path: &Path,
    source: &str,
    analysis: &ql_analysis::Analysis,
    package: &ql_analysis::PackageAnalysis,
    position: Position,
) -> tower_lsp::lsp_types::Location {
    let uri = Url::from_file_path(app_path).expect("app path should convert to file URL");
    let definition = definition_for_package_analysis(&uri, source, analysis, package, position)
        .expect("member should goto definition");
    let GotoDefinitionResponse::Scalar(location) = definition else {
        panic!("definition should be one location");
    };
    location
}

fn assert_defines_in(temp: &TempDir, location: &tower_lsp::lsp_types::Location, relative: &str, artifact: &str, snippet: &str) {
    let start = artifact.find(snippet).expect("snippet should exist");
    assert_eq!(
        location
            .uri
            .to_file_path()
            .expect("dependency URI should convert to a file path")
            .canonicalize()
            .expect("dependency URI path should canonicalize"),
        temp.path()
            .join("workspace/stdlib/packages")
            .join(relative)
            .canonicalize()
            .expect("interface path should canonicalize"),
    );
    assert_eq!(
        location.range,
        span_to_range(artifact, ql_span::Span::new(start, start + snippet.len())),
    );
}


#[test]
fn std_mmio_completes_hovers_and_gotos() {
    let temp = TempDir::new("ql-lsp-std-mio");
    let source = r#"
package demo.app

use std.mmio.read16

pub fn read() -> U16 {
    return read16(0)
}
"#;
    let (app_root, app_path) = write_workspace(&temp, "mmio", source);
    let package = analyze_package(&app_root).expect("package analysis should succeed");
    let analysis = analyze_source(source).expect("source should analyze");

    let call_offset = nth_offset(source, "read16(0)", 1);
    let labels = completion_labels(
        source,
        &analysis,
        &package,
        offset_to_position(source, call_offset + "read1".len()),
    );
    assert!(labels.iter().any(|label| label == "read16"), "{labels:?}");

    let hover_position = offset_to_position(source, call_offset);
    let markup = hover_markup(source, &analysis, &package, hover_position);
    assert!(markup.contains("read16(address: Int)"), "{markup}");

    let artifact = stdlib_interface(&temp, "mmio", "std.mmio.qi");
    let location = goto_location(&app_path, source, &analysis, &package, hover_position);
    assert_defines_in(
        &temp,
        &location,
        "mmio/std.mmio.qi",
        &artifact,
        "fn read16(address: Int) -> U16",
    );
}
// Method definitions in an interface artifact are anchored on the method name
// token, while free functions are anchored on the whole signature.
fn assert_defines_method_in(
    temp: &TempDir,
    location: &tower_lsp::lsp_types::Location,
    relative: &str,
    artifact: &str,
    signature: &str,
    name: &str,
) {
    let signature_start = artifact.find(signature).expect("signature should exist");
    let start = signature_start + "fn ".len();
    assert_eq!(
        location
            .uri
            .to_file_path()
            .expect("dependency URI should convert to a file path")
            .canonicalize()
            .expect("dependency URI path should canonicalize"),
        temp.path()
            .join("workspace/stdlib/packages")
            .join(relative)
            .canonicalize()
            .expect("interface path should canonicalize"),
    );
    assert_eq!(
        location.range,
        span_to_range(artifact, ql_span::Span::new(start, start + name.len())),
    );
}
#[test]
fn std_sync_wait_group_completes_members() {
    let temp = TempDir::new("ql-lsp-std-sync-members");
    let source = r#"
package demo.app

use std.sync.WaitGroup

pub fn wait_for_workers() -> Void {
    let group: WaitGroup = WaitGroup.new()
    group.add(1)
    group.done()
}
"#;
    let (app_root, _app_path) = write_workspace(&temp, "sync", source);
    let package = analyze_package(&app_root).expect("package analysis should succeed");
    let analysis = analyze_source(source).expect("source should analyze");

    let member_offset = nth_offset(source, "group.add", 1) + "group.".len();
    let labels = completion_labels(
        source,
        &analysis,
        &package,
        offset_to_position(source, member_offset),
    );
    for expected in ["add", "done", "wait", "free"] {
        assert!(
            labels.iter().any(|label| label == expected),
            "missing {expected} in {labels:?}"
        );
    }
}

#[test]
fn std_sync_wait_group_hovers_and_gotos_wait() {
    let temp = TempDir::new("ql-lsp-std-sync-wait");
    let source = r#"
package demo.app

use std.sync.WaitGroup

pub fn wait_for_workers() -> Void {
    let group: WaitGroup = WaitGroup.new()
    group.add(1)
    group.wait()
}
"#;
    let (app_root, app_path) = write_workspace(&temp, "sync", source);
    let package = analyze_package(&app_root).expect("package analysis should succeed");
    let analysis = analyze_source(source).expect("source should analyze");

    let call_offset = nth_offset(source, "group.wait", 1) + "group.".len();
    let position = offset_to_position(source, call_offset);
    let markup = hover_markup(source, &analysis, &package, position);
    assert!(markup.contains("wait(&self)"), "{markup}");

    let artifact = stdlib_interface(&temp, "sync", "std.sync.qi");
    let location = goto_location(&app_path, source, &analysis, &package, position);
    assert_defines_method_in(
        &temp,
        &location,
        "sync/std.sync.qi",
        &artifact,
        "fn wait(&self) -> Void",
        "wait",
    );
}

#[test]
fn std_sync_semaphore_members_complete() {
    let temp = TempDir::new("ql-lsp-std-sync-semaphore");
    let source = r#"
package demo.app

use std.sync.Semaphore

pub fn limit() -> Void {
    let permits: Semaphore = Semaphore.new(1)
    permits.acquire()
}
"#;
    let (app_root, _app_path) = write_workspace(&temp, "sync", source);
    let package = analyze_package(&app_root).expect("package analysis should succeed");
    let analysis = analyze_source(source).expect("source should analyze");

    let member_offset = nth_offset(source, "permits.acquire", 1) + "permits.".len();
    let labels = completion_labels(
        source,
        &analysis,
        &package,
        offset_to_position(source, member_offset),
    );
    for expected in ["acquire", "try_acquire", "release", "available"] {
        assert!(
            labels.iter().any(|label| label == expected),
            "missing {expected} in {labels:?}"
        );
    }
}

#[test]
fn std_array_vec_members_complete() {
    let temp = TempDir::new("ql-lsp-std-array-members");
    let source = r#"
package demo.app

use std.array.Vec

pub fn store() -> Void {
    var ints: Vec[Int] = Vec.new(2)
    ints.push(11)
}
"#;
    let (app_root, _app_path) = write_workspace(&temp, "array", source);
    let package = analyze_package(&app_root).expect("package analysis should succeed");
    let analysis = analyze_source(source).expect("source should analyze");

    let member_offset = nth_offset(source, "ints.push", 1) + "ints.".len();
    let labels = completion_labels(
        source,
        &analysis,
        &package,
        offset_to_position(source, member_offset),
    );
    for expected in ["get", "push", "pop", "len", "free"] {
        assert!(
            labels.iter().any(|label| label == expected),
            "missing {expected} in {labels:?}"
        );
    }
}

#[test]
fn std_array_vec_get_hovers_and_gotos_pointer_returning_method() {
    let temp = TempDir::new("ql-lsp-std-array-get");
    let source = r#"
package demo.app

use std.array.Vec

pub fn store() -> Void {
    var ints: Vec[Int] = Vec.new(2)
    let pointer: *Int = ints.get(0)
}
"#;
    let (app_root, app_path) = write_workspace(&temp, "array", source);
    let package = analyze_package(&app_root).expect("package analysis should succeed");
    let analysis = analyze_source(source).expect("source should analyze");

    let call_offset = nth_offset(source, "ints.get", 1) + "ints.".len();
    let position = offset_to_position(source, call_offset);
    let markup = hover_markup(source, &analysis, &package, position);
    assert!(markup.contains("get(&self, index: Int)"), "{markup}");

    let artifact = stdlib_interface(&temp, "array", "std.array.qi");
    let location = goto_location(&app_path, source, &analysis, &package, position);
    assert_defines_method_in(
        &temp,
        &location,
        "array/std.array.qi",
        &artifact,
        "fn get(&self, index: Int) -> *T",
        "get",
    );
}
