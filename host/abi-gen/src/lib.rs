//! `abi-gen` turns the Qlang host ABI single source (`host/abi/host-v1.abi`)
//! into the four committed artifacts:
//!
//! | artifact | path (relative to `--out`) |
//! | --- | --- |
//! | C11 header | `host/ql_host.h` |
//! | Qlang package | `host/abi-gen/out/std.host/src/lib.ql` |
//! | design table | `docs/design/host-abi.md` |
//! | C11 contract test | `host/abi-gen/out/contract_test.c` |
//!
//! The crate is deliberately standalone (its own `Cargo.toml` with an empty
//! `[workspace]` table), so it never widens the repository workspace build.
//! It has no dependencies and no build script.
//!
//! Everything is deterministic: the parsed source keeps declaration order, the
//! generated text contains no timestamps and no absolute paths, so the same
//! `.abi` file always produces byte-identical output. `--check` relies on that
//! property to fail CI when a committed artifact has gone stale.

pub mod check;
pub mod generate;
pub mod model;
pub mod parser;

use std::path::Path;

pub use check::{Mismatch, MismatchKind, check, describe, normalize_newlines};
pub use generate::{
    ABI_VERSION, Artifact, CONTRACT_PATH, DOC_PATH, HEADER_PATH, QL_PACKAGE, QL_PATH, generate,
};
pub use model::{Abi, Errno, Function, Param, ParamType, Platform, PlatformSet, RetType};
pub use parser::{Diagnostic, parse};

/// Parse a `.abi` file from disk.
///
/// A parse failure is rendered as a multi-line message with 1-based line
/// numbers; the caller prints it as is.
pub fn parse_file(path: &Path) -> Result<Abi, String> {
    let bytes =
        std::fs::read(path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let text = String::from_utf8(bytes).map_err(|_| {
        format!(
            "{} is not valid UTF-8 (the ABI single source must be UTF-8 text)",
            path.display()
        )
    })?;
    let source_name = path
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or("input.abi")
        .to_string();
    parse(&text, &source_name).map_err(|diagnostics| format_diagnostics(path, &diagnostics))
}

/// Render parse diagnostics with `file:line:` prefixes.
pub fn format_diagnostics(path: &Path, diagnostics: &[Diagnostic]) -> String {
    let mut text = format!(
        "{}: {} problem(s) in the ABI single source",
        path.display(),
        diagnostics.len()
    );
    for diagnostic in diagnostics {
        text.push('\n');
        text.push_str(&format!(
            "{}:{}: {}",
            path.display(),
            diagnostic.line,
            diagnostic.message
        ));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_error_message_has_line_numbers() {
        let dir = std::env::temp_dir().join(format!(
            "abi-gen-lib-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tiny.abi");
        std::fs::write(&path, "[functions]\na | i32 | | all | mem | x\n").unwrap();

        let message = parse_file(&path).expect_err("wrong return type must fail");
        assert!(message.contains("tiny.abi:2:"), "{message}");
        assert!(message.contains("unknown return type"), "{message}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parse_file_uses_the_file_name_as_source_name() {
        let dir = std::env::temp_dir().join(format!(
            "abi-gen-lib-name-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("demo.abi");
        std::fs::write(&path, "[functions]\na | i64 | | all | mem | x\n").unwrap();

        let abi = parse_file(&path).expect("valid file parses");
        assert_eq!(abi.source_name, "demo.abi");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
