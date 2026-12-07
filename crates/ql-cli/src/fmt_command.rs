use std::fs;
use std::path::{Path, PathBuf};

use ql_analysis::parse_errors_to_diagnostics;
use ql_driver::{BuildError, acquire_build_output_locks, write_file_atomically};
use ql_fmt::format_source;

use crate::cli_diagnostics::print_diagnostics;
use crate::cli_utils::normalize_path;

#[derive(Clone, Copy, PartialEq, Eq)]
enum FmtMode {
    /// Print the formatted source to stdout (the historical default).
    Stdout,
    /// Rewrite the source in place.
    Write,
    /// Do not touch the source: report every file whose formatting would change
    /// and fail when at least one of them is not formatted.
    Check,
}

pub(crate) fn fmt_path(args: impl Iterator<Item = String>) -> Result<(), u8> {
    let (path, mode) = parse_fmt_args(args)?;
    match mode {
        FmtMode::Check => check_paths(Path::new(&path)),
        FmtMode::Stdout | FmtMode::Write => format_path(Path::new(&path), mode == FmtMode::Write),
    }
}

fn parse_fmt_args(args: impl Iterator<Item = String>) -> Result<(String, FmtMode), u8> {
    let mut mode = None;
    let mut path = None;

    for arg in args {
        match arg.as_str() {
            "--write" => {
                if mode == Some(FmtMode::Check) {
                    eprintln!("error: `ql fmt` accepts only one of `--check` and `--write`");
                    return Err(1);
                }
                mode = Some(FmtMode::Write);
            }
            "--check" => {
                if mode == Some(FmtMode::Write) {
                    eprintln!("error: `ql fmt` accepts only one of `--check` and `--write`");
                    return Err(1);
                }
                mode = Some(FmtMode::Check);
            }
            other if other.starts_with('-') => {
                eprintln!("error: unknown `ql fmt` option `{other}`");
                return Err(1);
            }
            other => {
                if path.is_some() {
                    eprintln!("error: unknown `ql fmt` argument `{other}`");
                    return Err(1);
                }
                path = Some(other.to_owned());
            }
        }
    }

    let Some(path) = path else {
        eprintln!("error: `ql fmt` expects a file path");
        return Err(1);
    };

    Ok((path, mode.unwrap_or(FmtMode::Stdout)))
}

pub(crate) fn format_path(path: &Path, write: bool) -> Result<(), u8> {
    let _source_lock = if write {
        Some(
            acquire_build_output_locks(vec![path.to_path_buf()])
                .map_err(format_source_lock_error_message)
                .map_err(|message| {
                    eprintln!(
                        "error: `ql fmt --write` failed to lock source `{}`: {message}",
                        normalize_path(path)
                    );
                    1
                })?,
        )
    } else {
        None
    };

    let source = fs::read_to_string(path).map_err(|error| {
        eprintln!("error: failed to read `{}`: {error}", path.display());
        1
    })?;

    match format_source(&source) {
        Ok(formatted) => {
            // Writing an unchanged file would bump its modification time, and
            // `.qi` freshness is decided by comparing those times, so a
            // formatting pass that changes nothing must not touch the file.
            if write && formatted != source {
                write_file_atomically(path, &formatted).map_err(|error| {
                    eprintln!(
                        "error: failed to write formatted source `{}` atomically: {error}",
                        normalize_path(path)
                    );
                    1
                })?;
            } else if !write {
                print!("{formatted}");
            }
            Ok(())
        }
        Err(errors) => {
            report_format_errors(path, &source, errors);
            Err(1)
        }
    }
}

/// `ql fmt --check`: report every `.ql` file under `path` (a single file or a
/// directory tree) that is not formatted, without writing anything.
///
/// The exit code is non-zero when at least one file would change, so CI can use
/// it as a formatting gate.
fn check_paths(path: &Path) -> Result<(), u8> {
    let mut files = Vec::new();
    collect_ql_files(path, &mut files)?;
    files.sort();

    let mut unformatted = Vec::new();
    for file in files {
        let source = fs::read_to_string(&file).map_err(|error| {
            eprintln!("error: failed to read `{}`: {error}", file.display());
            1
        })?;
        match format_source(&source) {
            Ok(formatted) => {
                if formatted != source {
                    unformatted.push(file);
                }
            }
            Err(errors) => {
                report_format_errors(&file, &source, errors);
                return Err(1);
            }
        }
    }

    for file in &unformatted {
        println!("{}", normalize_path(file));
    }

    if unformatted.is_empty() {
        Ok(())
    } else {
        Err(1)
    }
}

/// Appends every `.ql` file at or under `path`, skipping hidden directories and
/// build output (`target`) so a check from the repository root stays cheap.
fn collect_ql_files(path: &Path, files: &mut Vec<PathBuf>) -> Result<(), u8> {
    if !path.exists() {
        eprintln!("error: `ql fmt --check` path does not exist: `{}`", path.display());
        return Err(1);
    }

    if path.is_file() {
        files.push(path.to_path_buf());
        return Ok(());
    }

    let entries = fs::read_dir(path).map_err(|error| {
        eprintln!(
            "error: failed to read directory `{}`: {error}",
            path.display()
        );
        1
    })?;
    for entry in entries {
        let entry = entry.map_err(|error| {
            eprintln!(
                "error: failed to read directory `{}`: {error}",
                path.display()
            );
            1
        })?;
        let entry_path = entry.path();
        let file_type = entry.file_type().map_err(|error| {
            eprintln!(
                "error: failed to read `{}`: {error}",
                entry_path.display()
            );
            1
        })?;
        if file_type.is_dir() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.') || name == "target" {
                continue;
            }
            collect_ql_files(&entry_path, files)?;
        } else if file_type.is_file() && entry_path.extension().is_some_and(|ext| ext == "ql") {
            files.push(entry_path);
        }
    }
    Ok(())
}

fn report_format_errors(path: &Path, source: &str, errors: Vec<ql_parser::ParseError>) {
    print_diagnostics(path, source, &parse_errors_to_diagnostics(errors));
}

fn format_source_lock_error_message(error: BuildError) -> String {
    match error {
        BuildError::Io { path, error } => format!(
            "failed to acquire source file lock `{}`: {error}",
            normalize_path(&path)
        ),
        BuildError::InvalidInput(message) => message,
        BuildError::Diagnostics { path, .. } => format!(
            "failed to acquire source file lock while diagnostics were reported for `{}`",
            normalize_path(&path)
        ),
        BuildError::Toolchain { error, .. } => format!("{error}"),
    }
}
