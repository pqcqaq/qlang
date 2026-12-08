use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use ql_driver::{BuildError, ToolchainError};

use super::*;

struct TestDir(PathBuf);

impl TestDir {
    fn new(name: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock should be after unix epoch")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "ql-cli-build-intermediates-{name}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create test directory");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn toolchain_error() -> ToolchainError {
    ToolchainError::InvocationFailed {
        program: "mock-clang".to_owned(),
        status: Some(1),
        stderr: "mock clang failure".to_owned(),
    }
}

fn write_staged_artifacts(root: &Path) -> (PathBuf, Vec<PathBuf>) {
    let staging = root
        .join("target")
        .join("ql")
        .join("debug")
        .join(".tmp")
        .join("1.2");
    fs::create_dir_all(&staging).expect("create staging directory");
    let ir = staging.join("sample.3.codegen.ll");
    let object = staging.join("sample.4.codegen.obj");
    fs::write(&ir, "ir").expect("write intermediate IR");
    fs::write(&object, "object").expect("write intermediate object");
    (staging, vec![ir, object])
}

#[test]
fn relocate_moves_preserved_artifacts_out_of_the_project_tree() {
    let temp = TestDir::new("relocate");
    let (staging, artifacts) = write_staged_artifacts(temp.path());
    let error = BuildError::Toolchain {
        error: toolchain_error(),
        preserved_artifacts: artifacts.clone(),
    };

    let relocated = relocate_failed_build_artifacts(error, false);

    let BuildError::Toolchain {
        preserved_artifacts,
        ..
    } = relocated
    else {
        panic!("relocation should keep the toolchain failure kind");
    };
    assert_eq!(preserved_artifacts.len(), artifacts.len());
    for (original, moved) in artifacts.iter().zip(&preserved_artifacts) {
        assert!(
            moved.is_file(),
            "relocated artifact `{}` should exist",
            moved.display()
        );
        assert_eq!(
            moved.file_name(),
            original.file_name(),
            "relocated artifact should keep its file name"
        );
        assert!(
            moved.starts_with(std::env::temp_dir()),
            "relocated artifact `{}` should live below the OS temp directory",
            moved.display()
        );
        assert!(
            !original.is_file(),
            "original artifact `{}` should be gone",
            original.display()
        );
    }
    assert!(!staging.is_dir(), "staging directory should be removed");
    assert!(
        !temp.path().join("target/ql/debug/.tmp").is_dir(),
        "the empty `.tmp` directory should be removed"
    );

    for moved in preserved_artifacts {
        let _ = fs::remove_file(moved);
    }
}

#[test]
fn keep_codegen_leaves_preserved_artifacts_in_place() {
    let temp = TestDir::new("keep-codegen");
    let (staging, artifacts) = write_staged_artifacts(temp.path());
    let error = BuildError::Toolchain {
        error: toolchain_error(),
        preserved_artifacts: artifacts.clone(),
    };

    let unchanged = relocate_failed_build_artifacts(error, true);

    let BuildError::Toolchain {
        preserved_artifacts,
        ..
    } = unchanged
    else {
        panic!("keep-codegen should keep the toolchain failure kind");
    };
    assert_eq!(preserved_artifacts, artifacts);
    assert!(
        staging.is_dir(),
        "keep-codegen should keep the staging directory"
    );
}

#[test]
fn non_toolchain_failures_are_returned_unchanged() {
    let error = relocate_failed_build_artifacts(BuildError::InvalidInput("boom".to_owned()), false);

    match error {
        BuildError::InvalidInput(message) => assert_eq!(message, "boom"),
        other => panic!("expected the original invalid-input failure, found {other:?}"),
    }
}

#[test]
fn artifacts_outside_the_driver_staging_directory_are_left_alone() {
    let temp = TestDir::new("foreign");
    let artifact = temp.path().join("sample.1.codegen.ll");
    fs::write(&artifact, "ir").expect("write intermediate IR");
    let error = BuildError::Toolchain {
        error: toolchain_error(),
        preserved_artifacts: vec![artifact.clone()],
    };

    let unchanged = relocate_failed_build_artifacts(error, false);

    let BuildError::Toolchain {
        preserved_artifacts,
        ..
    } = unchanged
    else {
        panic!("foreign artifacts should keep the toolchain failure kind");
    };
    assert_eq!(preserved_artifacts, vec![artifact.clone()]);
    assert!(artifact.is_file(), "foreign artifact should not be moved");
}
