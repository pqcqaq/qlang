//! Staleness detection for `--check`.
//!
//! The comparison is deliberately tolerant of line endings: Git checkouts on
//! Windows may hand back CRLF even though the committed blob (and the generated
//! text) is LF. Only content drift is reported; LF enforcement stays Git's job.

use std::path::Path;

use crate::generate::Artifact;

/// Why one generated artifact differs from its committed copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MismatchKind {
    /// The committed file does not exist yet.
    Missing,
    /// Contents drifted.
    Stale {
        /// 1-based first differing line; `None` when only the trailing newline
        /// differs.
        first_diff_line: Option<usize>,
        /// Lines only present in the committed file.
        removed: usize,
        /// Lines only present in the fresh output.
        added: usize,
    },
}

/// One stale or missing artifact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mismatch {
    /// Artifact path relative to the `--out` directory.
    pub path: &'static str,
    pub kind: MismatchKind,
}

/// Normalize CRLF to LF so Windows checkouts compare cleanly.
pub fn normalize_newlines(text: &str) -> String {
    if text.contains("\r\n") {
        text.replace("\r\n", "\n")
    } else {
        text.to_string()
    }
}

/// Compare every artifact against the files under `out_dir`.
pub fn check(out_dir: &Path, artifacts: &[Artifact]) -> Result<Vec<Mismatch>, String> {
    let mut mismatches = Vec::new();
    for artifact in artifacts {
        let path = out_dir.join(artifact.path);
        match std::fs::read(&path) {
            Ok(committed) => {
                if committed == artifact.contents.as_bytes() {
                    continue;
                }
                let committed = String::from_utf8_lossy(&committed);
                let Some(kind) = classify(&committed, &artifact.contents) else {
                    // Line endings are Git's business; only content drift is
                    // stale, so a CRLF checkout compares clean.
                    continue;
                };
                mismatches.push(Mismatch {
                    path: artifact.path,
                    kind,
                });
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                mismatches.push(Mismatch {
                    path: artifact.path,
                    kind: MismatchKind::Missing,
                });
            }
            Err(error) => {
                return Err(format!("cannot read {}: {error}", path.display()));
            }
        }
    }
    Ok(mismatches)
}

fn classify(committed: &str, fresh: &str) -> Option<MismatchKind> {
    let old = normalize_newlines(committed);
    let new = normalize_newlines(fresh);
    if old == new {
        return None;
    }
    let (first_diff_line, removed, added) = diff_lines(&old, &new);
    Some(MismatchKind::Stale {
        first_diff_line,
        removed,
        added,
    })
}

/// Human-readable one-line summary for CI logs.
pub fn describe(mismatch: &Mismatch) -> String {
    match &mismatch.kind {
        MismatchKind::Missing => format!("missing  {}: file does not exist", mismatch.path),
        MismatchKind::Stale {
            first_diff_line: Some(line),
            removed,
            added,
        } => format!(
            "stale    {}: first diff at line {line} (-{removed}/+{added} lines)",
            mismatch.path
        ),
        MismatchKind::Stale {
            first_diff_line: None,
            removed,
            added,
        } => format!(
            "stale    {}: only the trailing newline differs (-{removed}/+{added} lines)",
            mismatch.path
        ),
    }
}

/// First differing line (1-based, `None` = identical line sequence) plus the
/// number of lines removed/added, derived from a longest-common-subsequence of
/// lines. Files are small (a few hundred lines); a coarse fallback guards
/// pathological hand-edited inputs.
fn diff_lines(old: &str, new: &str) -> (Option<usize>, usize, usize) {
    let old_lines: Vec<&str> = old.lines().collect();
    let new_lines: Vec<&str> = new.lines().collect();

    let mut shared = 0;
    let limit = old_lines.len().min(new_lines.len());
    while shared < limit && old_lines[shared] == new_lines[shared] {
        shared += 1;
    }
    let first_diff_line = if shared < limit || old_lines.len() != new_lines.len() {
        Some(shared + 1)
    } else {
        None
    };

    let cells = old_lines.len().saturating_mul(new_lines.len());
    if cells > 4_000_000 {
        return (first_diff_line, old_lines.len(), new_lines.len());
    }
    let common = lcs_len(&old_lines, &new_lines);
    (
        first_diff_line,
        old_lines.len() - common,
        new_lines.len() - common,
    )
}

fn lcs_len(old: &[&str], new: &[&str]) -> usize {
    if old.is_empty() || new.is_empty() {
        return 0;
    }
    let mut previous = vec![0usize; new.len() + 1];
    let mut current = vec![0usize; new.len() + 1];
    for old_line in old {
        for (index, new_line) in new.iter().enumerate() {
            current[index + 1] = if old_line == new_line {
                previous[index] + 1
            } else {
                previous[index + 1].max(current[index])
            };
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[new.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn artifact(contents: &str) -> Artifact {
        Artifact {
            path: "x.txt",
            contents: contents.to_string(),
        }
    }

    fn classify_pair(committed: &str, fresh: &str) -> Option<MismatchKind> {
        classify(committed, fresh)
    }

    #[test]
    fn identical_content_is_not_stale() {
        let dir = temp_dir("identical");
        std::fs::write(dir.join("x.txt"), "a\nb\n").unwrap();
        let found = check(&dir, &[artifact("a\nb\n")]).unwrap();
        assert!(found.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_file_is_reported() {
        let dir = temp_dir("missing");
        let found = check(&dir, &[artifact("a\n")]).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].kind, MismatchKind::Missing);
        assert!(describe(&found[0]).contains("missing"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn crlf_checkout_is_not_stale() {
        assert_eq!(classify_pair("a\r\nb\r\n", "a\nb\n"), None);
    }

    #[test]
    fn drift_reports_first_line_and_counts() {
        let kind = classify_pair("a\nb\nc\n", "a\nB\nc\nd\n");
        match kind {
            Some(MismatchKind::Stale {
                first_diff_line: Some(2),
                removed: 1,
                added: 2,
            }) => {}
            other => panic!("unexpected classification: {other:?}"),
        }
    }

    #[test]
    fn trailing_newline_drift_is_called_out() {
        let kind = classify_pair("a\nb\n", "a\nb");
        assert_eq!(
            kind,
            Some(MismatchKind::Stale {
                first_diff_line: None,
                removed: 0,
                added: 0,
            })
        );
        let mismatch = Mismatch {
            path: "x.txt",
            kind: kind.expect("trailing newline drift"),
        };
        assert!(describe(&mismatch).contains("trailing newline"));
    }

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let mut path = std::env::temp_dir();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        path.push(format!(
            "abi-gen-check-{tag}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path).unwrap();
        path
    }
}
