use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::*;

struct TestDir {
    path: PathBuf,
}

impl TestDir {
    fn new(prefix: &str) -> Self {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock should be after unix epoch")
            .as_nanos();
        let path = std::env::temp_dir().join(format!("{prefix}-{unique}"));
        fs::create_dir_all(&path).expect("create temporary test directory");
        Self { path }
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

#[test]
fn is_negative_fixture_file_recognizes_ui_and_codegen_fail() {
    assert!(is_negative_fixture_file(Path::new(
        "tests/ui/let_shadowing.ql"
    )));
    assert!(is_negative_fixture_file(Path::new(
        "tests/codegen/fail/dynamic_task_handle.ql"
    )));
    assert!(is_negative_fixture_file(Path::new(
        "app/tests/ui/import_alias.ql"
    )));
}

#[test]
fn is_negative_fixture_file_leaves_ordinary_sources_alone() {
    assert!(!is_negative_fixture_file(Path::new(
        "stdlib/packages/string/src/lib.ql"
    )));
    assert!(!is_negative_fixture_file(Path::new(
        "stdlib/packages/string/tests/smoke.ql"
    )));
    assert!(!is_negative_fixture_file(Path::new(
        "tests/ffi/pass/c_integer.ql"
    )));
}

#[test]
fn context_for_a_file_with_no_manifest_above_it_is_none() {
    let dir = TestDir::new("ql-check-files-context-loose");
    let file = dir.write("loose.ql", "fn main() -> Int { return 0 }\n");

    let mut contexts = CheckFilePackageContexts::default();
    assert!(contexts.context_for(&file).is_none());
}

#[test]
fn context_for_shares_one_context_per_package() {
    let dir = TestDir::new("ql-check-files-context-shared");
    let lib = dir.write("app/qlang.toml", "[package]\nname = \"app\"\n");
    assert!(lib.is_file());
    let first_file = dir.write(
        "app/src/lib.ql",
        "package app\n\npub fn one() -> Int { return 1 }\n",
    );
    let second_file = dir.write("app/src/other.ql", "pub fn two() -> Int { return 2 }\n");

    let mut contexts = CheckFilePackageContexts::default();
    let first = contexts
        .context_for(&first_file)
        .expect("lib has a package");
    let second = contexts
        .context_for(&second_file)
        .expect("other has a package");
    assert!(std::rc::Rc::ptr_eq(&first, &second));
}

#[test]
fn context_for_a_negative_fixture_is_none_even_inside_a_package() {
    let dir = TestDir::new("ql-check-files-context-fixture");
    dir.write("app/qlang.toml", "[package]\nname = \"app\"\n");
    let fixture = dir.write(
        "app/tests/ui/unknown_member.ql",
        "fn main() -> Int { return \"abc\".len() }\n",
    );

    let mut contexts = CheckFilePackageContexts::default();
    assert!(contexts.context_for(&fixture).is_none());
}

#[test]
fn bridged_source_adds_the_package_under_test_bridge_to_a_package_test() {
    let dir = TestDir::new("ql-check-files-context-under-test");
    dir.write("app/qlang.toml", "[package]\nname = \"app\"\n");
    dir.write(
        "app/src/lib.ql",
        "package app\n\npub fn first_byte(text: String) -> Int {\n    return 1\n}\n",
    );
    let test_source = "use app.first_byte\n\nfn main() -> Int {\n    return first_byte(\"a\")\n}\n";
    let test_file = dir.write("app/tests/smoke.ql", test_source);

    let mut contexts = CheckFilePackageContexts::default();
    let context = contexts
        .context_for(&test_file)
        .expect("test has a package");
    let bridged = context
        .bridged_source(&test_file, test_source)
        .expect("the test file gains a bridge");

    assert!(bridged.starts_with(test_source.trim_end()));
    assert!(bridged.contains("__ql_bridge"));
}

#[test]
fn bridged_source_leaves_a_file_needing_nothing_alone() {
    let dir = TestDir::new("ql-check-files-context-plain");
    dir.write("app/qlang.toml", "[package]\nname = \"app\"\n");
    let source = "package app\n\npub fn one() -> Int { return 1 }\n";
    let lib = dir.write("app/src/lib.ql", source);

    let mut contexts = CheckFilePackageContexts::default();
    let context = contexts.context_for(&lib).expect("lib has a package");
    assert!(context.bridged_source(&lib, source).is_none());
}
