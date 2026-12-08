//! Cargo regression tests for the dev-only `ql-frontend-oracle` dump tool.
//!
//! The B1 frontend-parity acceptance used to be performed by hand: run the
//! oracle, eyeball the QLFE dump, and spot-check that a second run agreed. These
//! tests turn that manual step into a deterministic gate:
//!
//! * the same input produces byte-identical dumps on every run,
//! * dumps stay plain ASCII with exactly one trailing LF, matching the QLFE
//!   contract enforced by the `frontend-diff` harness (`tools/frontend-diff.ps1`),
//! * the `FILE` header stays repository-relative, so no machine path leaks into
//!   committed fixtures,
//! * the recorded `META sha256` really is the SHA-256 of the input bytes.
//!
//! The harness-level `-Stage all` selector is expanded by the PowerShell tooling
//! into `tokens`, `span`, `ast` and `hir`; the oracle binary itself does not
//! accept `--stage all`, so these tests iterate the four concrete stages.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Concrete per-file stages, in the order the `-Stage all` harness expands.
const FILE_STAGES: [&str; 4] = ["tokens", "span", "ast", "hir"];

/// A small but representative T0 sample: two passing parser fixtures, one
/// negative parser fixture, and a real selfhost frontend source file.
const INPUTS: [&str; 4] = [
    "fixtures/parser/pass/basic.ql",
    "fixtures/parser/pass/control_flow.ql",
    "fixtures/parser/fail/bad_match.ql",
    "selfhost/frontend/src/lexer.ql",
];

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("ql-frontend-oracle lives in <workspace>/crates/ql-frontend-oracle")
        .to_path_buf()
}

fn run_oracle(root: &Path, args: &[&str]) -> Vec<u8> {
    let output = Command::new(env!("CARGO_BIN_EXE_ql-frontend-oracle"))
        .current_dir(root)
        .args(args)
        .output()
        .unwrap_or_else(|error| panic!("failed to launch ql-frontend-oracle: {error}"));
    assert!(
        output.status.success(),
        "`ql-frontend-oracle {}` failed with {}\nstdout:\n{}\nstderr:\n{}",
        args.join(" "),
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    output.stdout
}

fn dump_input(root: &Path, stage: &str, input: &str) -> Vec<u8> {
    run_oracle(root, &["--stage", stage, input])
}

/// Enforce the byte-level QLFE contract: printable ASCII plus LF only, exactly
/// one trailing LF, and a closing `END` record.
fn assert_ascii_lf_contract(label: &str, stdout: &[u8]) {
    assert!(!stdout.is_empty(), "{label}: oracle produced no output");
    for (index, &byte) in stdout.iter().enumerate() {
        assert!(
            byte == b'\n' || (0x20u8..=0x7e).contains(&byte),
            "{label}: byte {index} is 0x{byte:02x}, expected printable ASCII or LF",
        );
    }
    assert!(
        !stdout.contains(&b'\r'),
        "{label}: dump must use LF line endings, found CR",
    );
    assert!(
        stdout.ends_with(b"\n"),
        "{label}: dump must end with a single LF",
    );
    assert!(
        !stdout.ends_with(b"\n\n"),
        "{label}: dump must end with exactly one LF, found a blank trailing line",
    );
    let text = String::from_utf8(stdout.to_vec()).expect("ASCII check above guarantees UTF-8");
    assert!(
        text.lines().last() == Some("END"),
        "{label}: dump must close with an `END` record",
    );
}

fn meta_field<'a>(meta_line: &'a str, key: &str) -> &'a str {
    let prefix = format!("{key}=\"");
    let start = meta_line
        .find(&prefix)
        .unwrap_or_else(|| panic!("META line is missing `{key}`: {meta_line}"))
        + prefix.len();
    let rest = &meta_line[start..];
    let end = rest
        .find('"')
        .unwrap_or_else(|| panic!("META field `{key}` is not terminated: {meta_line}"));
    &rest[..end]
}

/// Assert the file header/metadata shape and that the dump does not leak the
/// workspace location.
fn assert_file_dump_contract(root: &Path, stage: &str, input: &str, stdout: &[u8]) {
    let label = format!("stage={stage} input={input}");
    assert_ascii_lf_contract(&label, stdout);
    let text = String::from_utf8(stdout.to_vec()).expect("ASCII contract checked above");
    let mut lines = text.lines();
    let file_line = lines.next().expect("dump has a FILE header");
    assert_eq!(
        file_line,
        format!("FILE \"{input}\""),
        "{label}: FILE header must be repo-relative with `/` separators",
    );
    let meta_line = lines.next().expect("dump has a META line");
    assert!(
        meta_line.starts_with("META "),
        "{label}: second line must be the META record, got `{meta_line}`",
    );
    assert_eq!(
        meta_field(meta_line, "stage"),
        stage,
        "{label}: META stage must match the requested stage",
    );
    assert_eq!(
        meta_field(meta_line, "mode"),
        "source",
        "{label}: `.ql` inputs must be dumped in source mode",
    );

    let canonical_root = fs::canonicalize(root).expect("workspace root must canonicalize");
    let root_native = canonical_root.to_string_lossy().into_owned();
    let root_forward = root_native.replace('\\', "/");
    assert!(
        !text.contains(&root_native) && !text.contains(&root_forward),
        "{label}: dump must not contain the absolute workspace path",
    );
    let canonical_input = fs::canonicalize(root.join(input))
        .unwrap_or_else(|error| panic!("failed to canonicalize `{input}`: {error}"));
    let input_native = canonical_input.to_string_lossy().into_owned();
    let input_forward = input_native.replace('\\', "/");
    assert!(
        !text.contains(&input_native) && !text.contains(&input_forward),
        "{label}: dump must not contain the absolute input path",
    );
}

#[test]
fn file_dumps_are_byte_deterministic_for_every_stage_and_input() {
    let root = workspace_root();
    for input in INPUTS {
        for stage in FILE_STAGES {
            let first = dump_input(&root, stage, input);
            let second = dump_input(&root, stage, input);
            assert_eq!(
                first, second,
                "stage={stage} input={input}: two oracle runs must produce byte-identical dumps",
            );
            assert_file_dump_contract(&root, stage, input, &first);
        }
    }
}

#[test]
fn static_stage_dumps_are_deterministic_and_ascii() {
    let root = workspace_root();
    for stage in ["token-kinds", "hir-schema"] {
        let first = run_oracle(&root, &["--stage", stage]);
        let second = run_oracle(&root, &["--stage", stage]);
        assert_eq!(
            first, second,
            "stage={stage}: static stage dumps must be byte-identical across runs",
        );
        assert_ascii_lf_contract(stage, &first);
    }
}

#[test]
fn meta_sha256_binds_the_dump_to_the_input_bytes() {
    let root = workspace_root();
    for input in INPUTS {
        let bytes = fs::read(root.join(input))
            .unwrap_or_else(|error| panic!("failed to read `{input}`: {error}"));
        let expected = sha256_hex(&bytes);
        for stage in FILE_STAGES {
            let stdout = dump_input(&root, stage, input);
            let text = String::from_utf8(stdout).expect("dump is ASCII");
            let meta_line = text
                .lines()
                .nth(1)
                .unwrap_or_else(|| panic!("stage={stage} input={input}: missing META line"));
            assert_eq!(
                meta_field(meta_line, "sha256"),
                expected,
                "stage={stage} input={input}: META sha256 must hash the raw input bytes",
            );
        }
    }
}

/// Minimal SHA-256 so the regression does not grow a new dependency; the
/// workspace does not otherwise use one and the oracle's own helper is private.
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
