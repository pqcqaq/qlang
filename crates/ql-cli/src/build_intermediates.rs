//! Failure-path cleanup for build intermediates.
//!
//! The driver stages every intermediate of one build in
//! `<output_dir>/.tmp/<pid>.<nanos>/` and deletes that directory after a
//! successful build. A failed build keeps the staging directory so the LLVM IR
//! and object file can be inspected, which means a failed `ql build` still
//! leaves `.tmp` entries inside the project tree.
//!
//! This module moves those preserved artifacts into the operating system's
//! temporary directory when a build fails, so the project tree stays free of
//! build residue while the paths reported by the error (the stderr note and the
//! `--json` `preserved_artifacts` / `intermediate_ir` fields) keep pointing at
//! files that exist. `--keep-codegen` opts out: the user explicitly asked for
//! the intermediates and they stay next to the output.

use std::fs;
use std::path::{Path, PathBuf};

use ql_driver::BuildError;

/// Directory name the driver uses for one build's staging directory.
const CODEGEN_TEMP_DIR_NAME: &str = ".tmp";

/// Root below the OS temp directory that receives preserved failure artifacts.
const FAILED_CODEGEN_TEMP_ROOT: &str = "qlang/codegen";

/// Moves the intermediates preserved by a failed toolchain step into the OS
/// temp directory.
///
/// Errors that are not a toolchain failure, toolchain failures without
/// preserved artifacts, and `--keep-codegen` builds are returned unchanged.
/// Any I/O problem while relocating also returns the original error, so the
/// fallback is always the previous behaviour (artifacts stay in the project).
pub(crate) fn relocate_failed_build_artifacts(error: BuildError, keep_codegen: bool) -> BuildError {
    let (toolchain_error, preserved_artifacts) = match error {
        BuildError::Toolchain {
            error: toolchain_error,
            preserved_artifacts,
        } => (toolchain_error, preserved_artifacts),
        other => return other,
    };

    if keep_codegen {
        return BuildError::Toolchain {
            error: toolchain_error,
            preserved_artifacts,
        };
    }

    let Some(staging_dir) = shared_staging_dir(&preserved_artifacts) else {
        return BuildError::Toolchain {
            error: toolchain_error,
            preserved_artifacts,
        };
    };
    let Some(destination_dir) = allocate_failure_artifact_dir(&staging_dir) else {
        return BuildError::Toolchain {
            error: toolchain_error,
            preserved_artifacts,
        };
    };
    let Some(relocated) = move_artifacts(&preserved_artifacts, &destination_dir) else {
        let _ = fs::remove_dir_all(&destination_dir);
        return BuildError::Toolchain {
            error: toolchain_error,
            preserved_artifacts,
        };
    };

    remove_staging_dir(&staging_dir);
    BuildError::Toolchain {
        error: toolchain_error,
        preserved_artifacts: relocated,
    }
}

/// Returns the driver staging directory shared by every preserved artifact.
///
/// Only artifacts living directly in `<output_dir>/.tmp/<pid>.<nanos>/` are
/// relocated; anything unexpected is left alone so this cleanup can never move
/// files it does not own.
fn shared_staging_dir(artifacts: &[PathBuf]) -> Option<PathBuf> {
    let first = artifacts.first()?;
    let staging_dir = first.parent()?;
    if staging_dir
        .parent()
        .and_then(Path::file_name)
        .and_then(|name| name.to_str())
        != Some(CODEGEN_TEMP_DIR_NAME)
    {
        return None;
    }
    if artifacts
        .iter()
        .any(|artifact| artifact.parent() != Some(staging_dir))
    {
        return None;
    }
    Some(staging_dir.to_path_buf())
}

/// Allocates a fresh directory below the OS temp root for one failed build.
fn allocate_failure_artifact_dir(staging_dir: &Path) -> Option<PathBuf> {
    let root = std::env::temp_dir().join(FAILED_CODEGEN_TEMP_ROOT);
    fs::create_dir_all(&root).ok()?;
    let staging_name = staging_dir.file_name()?.to_str()?;
    for attempt in 0..64_u32 {
        let candidate = if attempt == 0 {
            root.join(staging_name)
        } else {
            root.join(format!("{staging_name}.{attempt}"))
        };
        match fs::create_dir(&candidate) {
            Ok(()) => return Some(candidate),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return None,
        }
    }
    None
}

/// Copies every existing artifact into `destination_dir` and removes the
/// original file. Returns the relocated paths on success.
fn move_artifacts(artifacts: &[PathBuf], destination_dir: &Path) -> Option<Vec<PathBuf>> {
    let mut relocated = Vec::with_capacity(artifacts.len());
    let mut copied = Vec::new();
    for artifact in artifacts {
        if !artifact.is_file() {
            relocated.push(artifact.clone());
            continue;
        }
        let file_name = artifact.file_name()?;
        let target = destination_dir.join(file_name);
        fs::copy(artifact, &target).ok()?;
        copied.push((artifact.clone(), target.clone()));
        relocated.push(target);
    }

    for (source, _) in copied {
        fs::remove_file(source).ok()?;
    }
    Some(relocated)
}

/// Removes the now-empty staging directory and its `.tmp` parent when nothing
/// else is staged there.
fn remove_staging_dir(staging_dir: &Path) {
    let _ = fs::remove_dir_all(staging_dir);
    if let Some(temp_root) = staging_dir.parent() {
        let _ = fs::remove_dir(temp_root);
    }
}

#[cfg(test)]
#[path = "build_intermediates_tests.rs"]
mod tests;
