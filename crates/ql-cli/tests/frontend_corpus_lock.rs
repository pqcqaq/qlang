//! Frozen DP5 frontend-parity corpus regression.
//!
//! The B1 frontend acceptance pins a frozen corpus: `tools/frontend-corpus.txt`
//! lists every tracked `.ql`/`.qi` file with its tier, and
//! `tools/frontend-corpus.lock` stores the SHA-256 of each file. The PowerShell
//! harness (`tools/frontend-diff.ps1 -CheckOnly`) validates both by hand; this
//! test turns that validation into `cargo test`.
//!
//! `tools/frontend-corpus.txt` is treated as the single source of truth:
//!
//! * the corpus is exactly 917 lines, canonically ordered (tier order, then
//!   ordinal path order inside each tier) and matches the tier rules,
//! * every corpus path exists in the worktree and is tracked by git,
//! * the lock has one SHA-256 per corpus path, in ordinal path order, and each
//!   digest matches the current file bytes,
//! * tracked files that a tier rule covers must appear in the corpus, so adding
//!   a fixture without refreshing the frozen corpus fails the gate. Tracked
//!   `.ql`/`.qi` files that no tier rule covers are outside the DP5 corpus by
//!   construction and are not forced in (the corpus, not `git ls-files`, decides
//!   membership).
//!
//! At this commit `git ls-files -- '*.ql' '*.qi'` and the corpus happen to hold
//! the same 917 paths; the per-line tracking check above keeps that honest
//! without making every future tracked `.ql` file corpus-mandatory.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const CORPUS_PATH: &str = "tools/frontend-corpus.txt";
const LOCK_PATH: &str = "tools/frontend-corpus.lock";

/// Frozen corpus size: 895 `.ql` + 22 `.qi` (G18 varself + io scope_drop + QFW wire.ql + closure S1/S2 examples + closurecallee helper + go-closure ui negative).
const CORPUS_LINES: usize = 931;
const QL_LINES: usize = 909;
const QI_LINES: usize = 22;

/// Frozen per-tier line counts, in `T0..T4` order.
const TIER_COUNTS: [usize; 5] = [32, 63, 304, 118, 414];

struct CorpusRow {
    tier: &'static str,
    path: String,
}

impl CorpusRow {
    fn tier_rank(&self) -> usize {
        tier_rank(self.tier).expect("corpus rows only store known tiers")
    }
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("ql-cli lives in <workspace>/crates/ql-cli")
        .to_path_buf()
}

/// Read a frozen ASCII/LF file and enforce the on-disk contract shared by the
/// corpus and the lock: printable ASCII (tabs allowed), LF line endings, no
/// blank lines, exactly one trailing LF.
fn read_declared_text(root: &Path, relative: &str) -> String {
    let bytes = fs::read(root.join(relative))
        .unwrap_or_else(|error| panic!("failed to read `{relative}`: {error}"));
    assert!(!bytes.is_empty(), "`{relative}` must not be empty");
    for (index, &byte) in bytes.iter().enumerate() {
        assert!(
            byte == b'\n' || byte == b'\t' || (0x20u8..=0x7e).contains(&byte),
            "`{relative}`: byte {index} is 0x{byte:02x}, expected printable ASCII, tab or LF",
        );
    }
    assert!(
        !bytes.contains(&b'\r'),
        "`{relative}` must use LF line endings",
    );
    assert!(
        bytes.ends_with(b"\n"),
        "`{relative}` must end with exactly one LF",
    );
    assert!(
        !bytes.ends_with(b"\n\n"),
        "`{relative}` must end with exactly one LF, found a blank trailing line",
    );
    let text = String::from_utf8(bytes).expect("ASCII contract checked above");
    assert!(
        !text.lines().any(str::is_empty),
        "`{relative}` must not contain blank lines",
    );
    text
}

fn tier_rank(tier: &str) -> Option<usize> {
    match tier {
        "T0" => Some(0),
        "T1" => Some(1),
        "T2" => Some(2),
        "T3" => Some(3),
        "T4" => Some(4),
        _ => None,
    }
}

fn tier_name(rank: usize) -> &'static str {
    match rank {
        0 => "T0",
        1 => "T1",
        2 => "T2",
        3 => "T3",
        4 => "T4",
        other => panic!("unknown tier rank {other}"),
    }
}

/// Mirror `Get-TierForPath` from `tools/frontend-diff.ps1` so the frozen corpus
/// and the harness agree on where a file belongs. Order matters: directory rules
/// are checked before the `.qi` extension rule.
fn expected_tier(relative: &str) -> Option<&'static str> {
    if relative.starts_with("selfhost/frontend/")
        || relative.starts_with("fixtures/parser/pass/")
        || relative.starts_with("fixtures/parser/fail/")
    {
        return Some("T0");
    }
    if relative.starts_with("tests/ui/") {
        return Some("T1");
    }
    if relative.starts_with("fixtures/codegen/pass/")
        || relative.starts_with("fixtures/codegen/affine_reject/")
        || relative.starts_with("fixtures/codegen/bare/")
        || relative.starts_with("tests/codegen/fail/")
        || relative.starts_with("fixtures/fmt/")
    {
        return Some("T2");
    }
    if relative.starts_with("stdlib/packages/")
        || relative.starts_with("stdlib2/")
        || relative.starts_with("stdlib/examples/")
        || relative.starts_with("examples/")
        || relative.starts_with("tests/ffi/")
    {
        return Some("T3");
    }
    if relative.starts_with("host/abi-gen/out/") {
        return Some("T3");
    }
    if relative.starts_with("host/abi-gen/tests/fixtures/") {
        return Some("T2");
    }
    if relative.starts_with("ramdon_tests/") {
        return Some("T4");
    }
    if relative.ends_with(".qi") {
        return Some("T3");
    }
    None
}

fn assert_canonical_path(relative: &str, context: &str) {
    assert!(!relative.is_empty(), "{context}: empty path");
    assert!(
        !relative.contains('\\'),
        "{context}: path `{relative}` must use `/` separators",
    );
    assert!(
        !relative.starts_with('/'),
        "{context}: path `{relative}` must be repository-relative",
    );
    assert!(
        !relative.starts_with("../")
            && !relative.contains("/../")
            && !relative.ends_with("/.."),
        "{context}: path `{relative}` must not contain `..` components",
    );
    assert!(
        !relative.starts_with("./"),
        "{context}: path `{relative}` must not start with `./`",
    );
    assert!(
        relative.ends_with(".ql") || relative.ends_with(".qi"),
        "{context}: path `{relative}` must be a `.ql`/`.qi` file",
    );
}

fn load_corpus(root: &Path) -> Vec<CorpusRow> {
    let text = read_declared_text(root, CORPUS_PATH);
    let mut rows = Vec::new();
    let mut seen = BTreeSet::new();
    for (index, line) in text.lines().enumerate() {
        let line_number = index + 1;
        let Some((tier, path)) = line.split_once('\t') else {
            panic!("{CORPUS_PATH} line {line_number}: expected `<tier><TAB><path>`, got `{line}`");
        };
        assert!(
            tier_rank(tier).is_some(),
            "{CORPUS_PATH} line {line_number}: unknown tier `{tier}`",
        );
        assert!(
            !path.contains('\t'),
            "{CORPUS_PATH} line {line_number}: path must not contain a tab",
        );
        let context = format!("{CORPUS_PATH} line {line_number}");
        assert_canonical_path(path, &context);

        let Some(tier_name) = expected_tier(path) else {
            panic!("{context}: path `{path}` matches no frontend tier rule");
        };
        assert_eq!(
            tier_name, tier,
            "{context}: tier mismatch for `{path}` (listed={tier} expected={tier_name})",
        );
        assert!(
            root.join(path).is_file(),
            "{context}: corpus path `{path}` does not exist in the worktree",
        );
        assert!(
            seen.insert(path.to_owned()),
            "{context}: duplicate corpus path `{path}`",
        );
        rows.push(CorpusRow {
            tier: tier_name,
            path: path.to_owned(),
        });
    }
    rows
}

fn load_lock(root: &Path) -> Vec<(String, String)> {
    let text = read_declared_text(root, LOCK_PATH);
    let mut entries = Vec::new();
    let mut seen = BTreeSet::new();
    for (index, line) in text.lines().enumerate() {
        let line_number = index + 1;
        let bytes = line.as_bytes();
        let context = format!("{LOCK_PATH} line {line_number}");
        assert!(
            bytes.len() > 66,
            "{context}: expected `<sha256>  <path>`, got `{line}`",
        );
        let (sha, rest) = line.split_at(64);
        assert!(
            sha.bytes().all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase()),
            "{context}: first 64 characters must be a lowercase hex sha256 digest",
        );
        assert!(
            rest.starts_with("  "),
            "{context}: expected exactly two spaces after the digest",
        );
        let path = &rest[2..];
        assert_canonical_path(path, &context);
        assert!(
            seen.insert(path.to_owned()),
            "{context}: duplicate lock path `{path}`",
        );
        entries.push((sha.to_owned(), path.to_owned()));
    }
    entries
}

fn assert_sha256_matches(root: &Path, sha: &str, path: &str) {
    let bytes = fs::read(root.join(path))
        .unwrap_or_else(|error| panic!("failed to read locked path `{path}`: {error}"));
    let actual = sha256_hex(&bytes);
    assert_eq!(
        actual, sha,
        "sha256 drift for `{path}`: lock={sha} actual={actual}",
    );
}

#[test]
fn corpus_is_frozen_canonical_and_tier_consistent() {
    let root = workspace_root();
    let rows = load_corpus(&root);

    assert_eq!(
        rows.len(),
        CORPUS_LINES,
        "{CORPUS_PATH} must stay at the frozen {CORPUS_LINES}-line corpus",
    );
    let ql = rows
        .iter()
        .filter(|row| row.path.ends_with(".ql"))
        .count();
    let qi = rows
        .iter()
        .filter(|row| row.path.ends_with(".qi"))
        .count();
    assert_eq!((ql, qi), (QL_LINES, QI_LINES), "frozen .ql/.qi split changed");

    for (rank, expected) in TIER_COUNTS.iter().enumerate() {
        let actual = rows.iter().filter(|row| row.tier_rank() == rank).count();
        assert_eq!(
            actual,
            *expected,
            "{} line count changed: expected {expected}, got {actual}",
            tier_name(rank),
        );
    }

    // Canonical ordering: T0..T4 groups, ordinal path order inside each group.
    let mut expected_order = Vec::with_capacity(rows.len());
    for rank in 0..TIER_COUNTS.len() {
        let mut group = rows
            .iter()
            .filter(|row| row.tier_rank() == rank)
            .map(|row| row.path.clone())
            .collect::<Vec<_>>();
        group.sort();
        expected_order.extend(group);
    }
    let actual_order = rows
        .iter()
        .map(|row| row.path.clone())
        .collect::<Vec<_>>();
    assert_eq!(
        actual_order, expected_order,
        "{CORPUS_PATH} is not in canonical order (tier order, then ordinal path)",
    );
}

#[test]
fn corpus_paths_exist_and_are_tracked_by_git() {
    let root = workspace_root();
    let rows = load_corpus(&root);
    let Some(tracked) = tracked_corpus_paths(&root) else {
        return;
    };

    let missing: Vec<&str> = rows
        .iter()
        .map(|row| row.path.as_str())
        .filter(|path| !tracked.contains(*path))
        .collect();
    assert!(
        missing.is_empty(),
        "corpus paths are not tracked by git: {missing:?}",
    );

    // Any tracked file that a tier rule covers belongs in the frozen corpus;
    // otherwise the T4/DP5 denominator silently drifts.
    let corpus_paths: BTreeSet<&str> = rows.iter().map(|row| row.path.as_str()).collect();
    let untracked_in_corpus: Vec<&str> = tracked
        .iter()
        .map(|path| path.as_str())
        .filter(|path| expected_tier(*path).is_some() && !corpus_paths.contains(*path))
        .collect();
    assert!(
        untracked_in_corpus.is_empty(),
        "tracked tier files are missing from {CORPUS_PATH}: {untracked_in_corpus:?}",
    );
}

#[test]
fn lock_pins_every_corpus_path_to_its_worktree_sha256() {
    let root = workspace_root();
    let rows = load_corpus(&root);
    let lock = load_lock(&root);

    assert_eq!(
        lock.len(),
        rows.len(),
        "{LOCK_PATH} entry count must match the {} corpus lines",
        rows.len(),
    );

    let corpus_paths: BTreeSet<&str> = rows.iter().map(|row| row.path.as_str()).collect();
    let lock_paths: BTreeSet<&str> = lock.iter().map(|(_, path)| path.as_str()).collect();
    assert_eq!(
        lock_paths, corpus_paths,
        "{LOCK_PATH} path set must match {CORPUS_PATH}",
    );

    let lock_order = lock
        .iter()
        .map(|(_, path)| path.clone())
        .collect::<Vec<_>>();
    let mut sorted_order = lock_order.clone();
    sorted_order.sort();
    assert_eq!(
        lock_order, sorted_order,
        "{LOCK_PATH} must be in canonical ordinal path order",
    );

    for (sha, path) in &lock {
        assert_sha256_matches(&root, sha, path);
    }
}

fn tracked_corpus_paths(root: &Path) -> Option<BTreeSet<String>> {
    let output = match Command::new("git")
        .current_dir(root)
        .args(["ls-files", "-z", "--", "*.ql", "*.qi"])
        .output()
    {
        Ok(output) => output,
        Err(error) => {
            eprintln!("skipping git tracking checks: failed to launch git: {error}");
            return None;
        }
    };
    assert!(
        output.status.success(),
        "`git ls-files` failed: {}",
        String::from_utf8_lossy(&output.stderr).trim(),
    );
    let mut tracked = BTreeSet::new();
    for raw in output.stdout.split(|byte| *byte == 0) {
        if raw.is_empty() {
            continue;
        }
        let path = String::from_utf8(raw.to_vec()).expect("git paths are UTF-8");
        tracked.insert(path);
    }
    Some(tracked)
}

/// Minimal SHA-256 so the regression does not add a dependency; the workspace
/// does not otherwise use one and the oracle's helper is private to its crate.
fn sha256_hex(bytes: &[u8]) -> String {
    #[rustfmt::skip]
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
        0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];

    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_length = (bytes.len() as u64).wrapping_mul(8);
    let mut message = bytes.to_vec();
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_length.to_be_bytes());

    for chunk in message.chunks_exact(64) {
        let mut words = [0u32; 64];
        for (index, word) in chunk.chunks_exact(4).enumerate() {
            words[index] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for index in 16..64 {
            let s0 = words[index - 15].rotate_right(7)
                ^ words[index - 15].rotate_right(18)
                ^ (words[index - 15] >> 3);
            let s1 = words[index - 2].rotate_right(17)
                ^ words[index - 2].rotate_right(19)
                ^ (words[index - 2] >> 10);
            words[index] = words[index - 16]
                .wrapping_add(s0)
                .wrapping_add(words[index - 7])
                .wrapping_add(s1);
        }

        let mut a = state[0];
        let mut b = state[1];
        let mut c = state[2];
        let mut d = state[3];
        let mut e = state[4];
        let mut f = state[5];
        let mut g = state[6];
        let mut h = state[7];

        for index in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[index])
                .wrapping_add(words[index]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    }

    let mut rendered = String::with_capacity(64);
    for word in state {
        rendered.push_str(&format!("{word:08x}"));
    }
    rendered
}
