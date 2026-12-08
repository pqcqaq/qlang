use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::cli_scan::{ScanOptions, collect_ql_files, collect_ql_files_with_options};

struct TestDir {
    path: PathBuf,
}

impl TestDir {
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
            fs::create_dir_all(parent).expect("create test parent directory");
        }
        fs::write(&path, contents).expect("write test file");
        path
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn relative_paths(root: &Path, files: Vec<PathBuf>) -> Vec<String> {
    files
        .into_iter()
        .map(|path| {
            path.strip_prefix(root)
                .expect("file should be under test root")
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect()
}

#[test]
fn collect_ql_files_skips_tooling_and_negative_fixture_dirs() {
    let dir = TestDir::new("ql-cli-scan");
    dir.write("src/main.ql", "fn main() {}");
    dir.write("fixtures/parser/pass/good.ql", "fn good() {}");
    dir.write("fixtures/parser/fail/bad.ql", "fn");
    dir.write("ramdon_tests/scratch.ql", "fn scratch() {}");
    dir.write("target/generated.ql", "fn generated() {}");
    dir.write("node_modules/pkg/index.ql", "fn dep() {}");
    dir.write(".git/hooks/pre-commit.ql", "fn hook() {}");

    let files = collect_ql_files(dir.path()).expect("collect ql files");

    assert_eq!(relative_paths(dir.path(), files), vec!["src/main.ql"]);
}

#[test]
fn collect_ql_files_respects_explicit_negative_fixture_roots() {
    let dir = TestDir::new("ql-cli-explicit-fail");
    dir.write("fixtures/parser/fail/bad.ql", "fn");

    let root = dir.path().join("fixtures/parser/fail");
    let files = collect_ql_files(&root).expect("collect explicit fail fixture files");

    assert_eq!(relative_paths(&root, files), vec!["bad.ql"]);
}

#[test]
fn collect_ql_files_skips_ui_negatives_only_when_requested() {
    let dir = TestDir::new("ql-cli-scan-ui");
    dir.write("src/main.ql", "fn main() {}");
    dir.write("tests/ui/type_error.ql", "fn");
    dir.write("tests/api/case.ql", "fn case() {}");
    dir.write("stdlib/packages/pkg/tests/ui/nested_error.ql", "fn");

    let skip_options = ScanOptions {
        skip_ui_negatives: true,
    };
    let files = collect_ql_files_with_options(dir.path(), skip_options)
        .expect("collect ql files with UI negatives skipped");
    assert_eq!(
        relative_paths(dir.path(), files),
        vec!["src/main.ql", "tests/api/case.ql"]
    );

    let include_options = ScanOptions {
        skip_ui_negatives: false,
    };
    let files = collect_ql_files_with_options(dir.path(), include_options)
        .expect("collect ql files with UI negatives included");
    assert_eq!(
        relative_paths(dir.path(), files),
        vec![
            "src/main.ql",
            "stdlib/packages/pkg/tests/ui/nested_error.ql",
            "tests/api/case.ql",
            "tests/ui/type_error.ql",
        ]
    );
}

#[test]
fn collect_ql_files_scans_an_explicit_ui_negative_root() {
    let dir = TestDir::new("ql-cli-explicit-ui");
    dir.write("tests/ui/type_error.ql", "fn");

    let root = dir.path().join("tests/ui");
    let skip_options = ScanOptions {
        skip_ui_negatives: true,
    };
    let files = collect_ql_files_with_options(&root, skip_options)
        .expect("collect an explicit UI negative root");

    assert_eq!(relative_paths(&root, files), vec!["type_error.ql"]);
}
