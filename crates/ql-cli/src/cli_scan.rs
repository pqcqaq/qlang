use std::fs;
use std::path::{Component, Path, PathBuf};

/// Options controlling which `.ql` files a directory scan collects.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ScanOptions {
    /// Skip `tests/ui` negative fixtures. `ql check` enables this in file mode
    /// by default so the check baseline is not widened by UI negative tests;
    /// `ql check --include-ui-negatives` turns it back off.
    pub(crate) skip_ui_negatives: bool,
}

pub(crate) fn collect_ql_files(path: &Path) -> Result<Vec<PathBuf>, std::io::Error> {
    collect_ql_files_with_options(path, ScanOptions::default())
}

pub(crate) fn collect_ql_files_with_options(
    path: &Path,
    options: ScanOptions,
) -> Result<Vec<PathBuf>, std::io::Error> {
    if path.is_file() {
        return Ok(vec![path.to_path_buf()]);
    }

    let mut files = Vec::new();
    collect_ql_files_recursive(path, path, options, &mut files)?;
    files.sort();
    Ok(files)
}

fn collect_ql_files_recursive(
    root: &Path,
    path: &Path,
    options: ScanOptions,
    files: &mut Vec<PathBuf>,
) -> Result<(), std::io::Error> {
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let entry_path = entry.path();
        if entry_path.is_dir() {
            if should_skip_directory(root, &entry_path, options) {
                continue;
            }
            collect_ql_files_recursive(root, &entry_path, options, files)?;
        } else if is_ql_file(&entry_path) && !should_skip_file(root, &entry_path) {
            files.push(entry_path);
        }
    }
    Ok(())
}

fn is_ql_file(path: &Path) -> bool {
    path.extension().and_then(|ext| ext.to_str()) == Some("ql")
}

fn should_skip_directory(root: &Path, path: &Path, options: ScanOptions) -> bool {
    if path == root {
        return false;
    }

    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };

    name.starts_with('.')
        || matches!(
            name,
            "target" | "node_modules" | "dist" | "build" | "coverage" | "fixtures" | "ramdon_tests"
        )
        || is_negative_fixture_path(root, path)
        || (options.skip_ui_negatives && is_ui_negative_directory(root, path))
}

/// `tests/ui` (at any nesting depth) holds UI negative fixtures.
fn is_ui_negative_directory(root: &Path, path: &Path) -> bool {
    let Ok(relative) = path.strip_prefix(root) else {
        return false;
    };

    let mut components = relative.components().filter_map(component_name);
    let Some(name) = components.next_back() else {
        return false;
    };
    name == "ui" && components.next_back() == Some("tests")
}

fn should_skip_file(root: &Path, path: &Path) -> bool {
    if path == root {
        return false;
    }

    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with('.'))
        || is_negative_fixture_path(root, path)
}

fn is_negative_fixture_path(root: &Path, path: &Path) -> bool {
    let Ok(relative) = path.strip_prefix(root) else {
        return false;
    };

    let mut saw_fixtures = false;
    for component in relative.components().filter_map(component_name) {
        if component == "fixtures" {
            saw_fixtures = true;
            continue;
        }

        if saw_fixtures && component == "fail" {
            return true;
        }
    }

    false
}

fn component_name(component: Component<'_>) -> Option<&str> {
    match component {
        Component::Normal(segment) => segment.to_str(),
        _ => None,
    }
}

#[cfg(test)]
#[path = "cli_scan_tests.rs"]
mod tests;
