//! Golden tests.
//!
//! 1. `tests/fixtures/minimal.abi` is rendered and compared byte for byte with
//!    the committed expected artifacts under `tests/fixtures/golden/`.
//! 2. The committed artifacts generated from the real single source
//!    (`host/abi/host-v1.abi`) are compared with a fresh in-memory generation,
//!    which is exactly what CI runs via `--check`.
//!
//! Committed expected files are read through `normalize_newlines`, so a CRLF
//! checkout on Windows still matches the LF generated text.

use std::path::{Path, PathBuf};

use abi_gen::{
    CONTRACT_PATH, DOC_PATH, HEADER_PATH, QL_PATH, check, generate, normalize_newlines, parse,
};

const FIXTURE: &str = include_str!("fixtures/minimal.abi");

fn fixture_artifacts() -> Vec<(&'static str, String)> {
    let abi = parse(FIXTURE, "minimal.abi").expect("fixture parses");
    generate(&abi)
        .into_iter()
        .map(|artifact| (artifact.path, artifact.contents))
        .collect()
}

fn golden(artifact_path: &str) -> String {
    let expected = match artifact_path {
        HEADER_PATH => include_str!("fixtures/golden/ql_host.h"),
        QL_PATH => include_str!("fixtures/golden/std.host/src/lib.ql"),
        DOC_PATH => include_str!("fixtures/golden/host-abi.md"),
        CONTRACT_PATH => include_str!("fixtures/golden/contract_test.c"),
        other => panic!("no golden file for {other}"),
    };
    normalize_newlines(expected)
}

#[test]
fn fixture_outputs_match_the_golden_files() {
    for (artifact_path, contents) in fixture_artifacts() {
        assert_eq!(
            contents,
            golden(artifact_path),
            "golden drift in {artifact_path}: update tests/fixtures/golden/ \
             with the new output if the change is intentional"
        );
    }
}

#[test]
fn fixture_generates_the_expected_grammar_features() {
    let header = golden(HEADER_PATH);
    assert!(header.contains("#define QLH_ERRNO_COUNT 2"));
    assert!(header.contains("void fixture_free(int64_t ptr);"));
    assert!(header.contains(
        "int64_t fixture_write(int64_t fd, const uint8_t *data, int64_t data_len, \
         uint8_t *out, int64_t out_cap);"
    ));
    assert!(header.contains("/* --- mmio --- */"));

    let ql = golden(QL_PATH);
    assert!(ql.contains("    fn fixture_free(ptr: Int) -> Void"));
    assert!(ql.contains("pub const EACCES: Int = 13"));

    let doc = golden(DOC_PATH);
    assert!(doc.contains("（仅 host, posix）"));
    assert!(doc.contains("（仅 bare）"));
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("host/abi-gen has two ancestors")
        .to_path_buf()
}

#[test]
fn real_abi_parses_with_the_documented_shape() {
    let path = repo_root().join("host/abi/host-v1.abi");
    let text = std::fs::read_to_string(&path).expect("read host-v1.abi");
    let abi = parse(&text, "host-v1.abi").expect("host-v1.abi parses");

    assert_eq!(abi.functions.len(), 42);
    assert_eq!(abi.errnos.len(), 38);

    let alloc = abi
        .functions
        .iter()
        .find(|function| function.name == "qlh_alloc")
        .expect("qlh_alloc exists");
    assert_eq!(alloc.c_signature(), "int64_t qlh_alloc(int64_t size)");
    assert_eq!(alloc.owner, "mem");

    let env_get = abi
        .functions
        .iter()
        .find(|function| function.name == "qlh_env_get")
        .expect("qlh_env_get exists");
    assert_eq!(
        env_get.c_signature(),
        "int64_t qlh_env_get(const uint8_t *name, int64_t name_len, \
         uint8_t *out, int64_t out_cap)"
    );
    assert_eq!(abi.errno_refs(env_get), vec!["ENOENT".to_string()]);

    let timeout = abi.errno("ETIMEDOUT").expect("ETIMEDOUT exists");
    assert_eq!(timeout.value, 110);
    assert!(
        abi.errno("EOVERFLOW")
            .is_some_and(|errno| errno.value == 75)
    );
}

#[test]
fn committed_artifacts_match_the_generator() {
    let root = repo_root();
    let path = root.join("host/abi/host-v1.abi");
    let text = std::fs::read_to_string(&path).expect("read host-v1.abi");
    let abi = parse(&text, "host-v1.abi").expect("host-v1.abi parses");
    let artifacts = generate(&abi);

    let mismatches = check::check(&root, &artifacts).expect("check runs");
    assert!(
        mismatches.is_empty(),
        "committed outputs are stale, run the generator: {:?}",
        mismatches
            .iter()
            .map(check::describe)
            .collect::<Vec<String>>()
    );
}
