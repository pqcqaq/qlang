//! Corpus enumeration for the frontend oracle.
//!
//! Tiers mirror `target/b1design/plan.md` section 4.4. Every path is returned as a
//! repository-relative string with `/` separators, sorted byte-wise and
//! de-duplicated, so enumeration order is deterministic on every platform.
//!
//! Missing tier directories are skipped instead of failing: reduced checkouts
//! and worktrees without a tier still produce a usable (smaller) corpus, and the
//! dump itself never depends on a directory existing.

use std::fs;
use std::path::Path;

/// Source files only.
const QL: &[&str] = &["ql"];
/// Source files plus interface files.
const QL_QI: &[&str] = &["ql", "qi"];

const T0_DIRS: &[&str] = &["fixtures/parser/pass", "fixtures/parser/fail"];
const T1_DIRS: &[&str] = &["tests/ui"];
const T2_DIRS: &[&str] = &[
    "fixtures/codegen/pass",
    "fixtures/codegen/affine_reject",
    "fixtures/codegen/bare",
    "tests/codegen/fail",
];
const T3_DIRS: &[&str] = &["stdlib/packages", "examples", "stdlib/examples"];
const T4_DIRS: &[&str] = &["ramdon_tests"];

/// A group of directories that share one extension filter.
struct TierSpec {
    directories: &'static [&'static str],
    extensions: &'static [&'static str],
}

/// The tier names accepted by `--tier`.
pub fn tier_names() -> &'static [&'static str] {
    &["T0", "T1", "T2", "T3", "T4", "all"]
}

fn tier_specs(tier: &str) -> Option<Vec<TierSpec>> {
    let specs = match tier {
        "T0" => vec![TierSpec {
            directories: T0_DIRS,
            extensions: QL,
        }],
        "T1" => vec![TierSpec {
            directories: T1_DIRS,
            extensions: QL,
        }],
        "T2" => vec![TierSpec {
            directories: T2_DIRS,
            extensions: QL,
        }],
        "T3" => vec![TierSpec {
            directories: T3_DIRS,
            extensions: QL_QI,
        }],
        "T4" => vec![TierSpec {
            directories: T4_DIRS,
            extensions: QL,
        }],
        "all" => vec![
            TierSpec {
                directories: T0_DIRS,
                extensions: QL,
            },
            TierSpec {
                directories: T1_DIRS,
                extensions: QL,
            },
            TierSpec {
                directories: T2_DIRS,
                extensions: QL,
            },
            TierSpec {
                directories: T3_DIRS,
                extensions: QL_QI,
            },
            TierSpec {
                directories: T4_DIRS,
                extensions: QL,
            },
        ],
        _ => return None,
    };
    Some(specs)
}

/// Enumerate one tier under `root`, returning repository-relative `/` paths.
pub fn collect_tier(root: &Path, tier: &str) -> Result<Vec<String>, String> {
    let specs = tier_specs(tier).ok_or_else(|| {
        format!(
            "unknown tier `{}` (expected one of: {})",
            tier,
            tier_names().join(", ")
        )
    })?;

    let mut files: Vec<String> = Vec::new();
    for spec in specs {
        for directory in spec.directories {
            let relative = Path::new(directory);
            walk(root, relative, directory, spec.extensions, &mut files)?;
        }
    }

    files.sort();
    files.dedup();
    Ok(files)
}

fn walk(
    root: &Path,
    relative: &Path,
    relative_text: &str,
    extensions: &[&str],
    files: &mut Vec<String>,
) -> Result<(), String> {
    let directory = root.join(relative);
    let entries = match fs::read_dir(&directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(format!(
                "failed to read corpus directory `{}`: {}",
                relative_text, error
            ));
        }
    };

    for entry in entries {
        let entry = entry.map_err(|error| {
            format!(
                "failed to read corpus directory entry in `{}`: {}",
                relative_text, error
            )
        })?;
        let file_type = entry.file_type().map_err(|error| {
            format!(
                "failed to stat corpus directory entry in `{}`: {}",
                relative_text, error
            )
        })?;
        // Repository corpora never use symlinks; skipping them keeps traversal
        // terminating and independent of the host filesystem.
        if file_type.is_symlink() {
            continue;
        }

        let name = entry.file_name().to_string_lossy().into_owned();
        let child_text = format!("{}/{}", relative_text, name);
        if file_type.is_dir() {
            walk(root, &relative.join(&name), &child_text, extensions, files)?;
        } else if file_type.is_file() {
            let path = entry.path();
            let extension = match path.extension().and_then(|value| value.to_str()) {
                Some(extension) => extension,
                None => continue,
            };
            if extensions.contains(&extension) {
                files.push(child_text);
            }
        }
    }

    Ok(())
}
