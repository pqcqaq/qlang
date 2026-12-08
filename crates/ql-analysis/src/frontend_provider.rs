//! Frontend selection for analysis.
//!
//! The default frontend is the in-tree Rust frontend ([`crate::analyze_source`]).
//! With `--frontend=selfhost` the AST and the HIR are both produced by the
//! self-hosted `qlf` executable as `QFW 1` wire frames. The process side of
//! that boundary (path resolution, timeout, capture, version probe, exit-code
//! classification) lives in [`crate::qlf_process`]; this module owns the wire
//! contract layered on top:
//!
//! * the `QFW 1` header must name the requested stage at the supported format
//!   version and carry the SHA-256 of the exact source Rust analyzed
//!   (`ql_ast::wire::sha256`), so a stale artifact is rejected;
//! * every decoded frame is encoded again by the Rust reference encoder and
//!   must reproduce the input bytes exactly, otherwise the run fails with an
//!   `internal compiler error` diagnostic.
//!
//! A self-hosted run never falls back to the Rust frontend implicitly; retrying
//! requires an explicit `--frontend=rust`.
//!
//! The five externally visible failure classes each have a stable diagnostic
//! text, and every one of them makes `ql` exit non-zero (the build reports the
//! diagnostic as an error):
//!
//! | class | diagnostic contains |
//! |---|---|
//! | frontend not found | ``the self-hosted frontend `<path>` does not exist`` / ``needs `--qlf <path>` ... (tried: ...)`` |
//! | version mismatch | ``reports qlf contract version`` / ``does not speak the wire stage contract`` |
//! | exit code != 0 | ``rejected the invocation (exit code 2`` / ``could not read or write an input (exit code 3)`` / ``failed with exit code`` |
//! | timeout | ``timed out after <ms> ms (limit from `QL_QLF_TIMEOUT_MS`)`` |
//! | stderr non-empty | ``wrote to stderr: <captured text>`` |
//!
//! The path/timeout environment variables (`QL_QLF`, `QL_QLF_TIMEOUT_MS`) and
//! the default artifact locations are documented in `tools/README.md`.

use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use ql_diagnostics::Diagnostic;
use ql_diagnostics::FRONTEND_CODE;

use crate::package::analyze_ast_and_hir;
use crate::qlf_process::QlfProcess;
use crate::qlf_process::frontend_error;
use crate::qlf_process::summarize;

/// Which frontend produces the AST and HIR.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FrontendKind {
    /// The in-tree Rust frontend (default; byte-identical to the historical build).
    #[default]
    Rust,
    /// The self-hosted `qlf` executable producing `QFW 1` frames.
    Selfhost,
}

impl FrontendKind {
    /// Stable spelling used by the command line and diagnostics.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Rust => "rust",
            Self::Selfhost => "selfhost",
        }
    }

    /// Parse a `--frontend` value.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "rust" => Some(Self::Rust),
            "selfhost" => Some(Self::Selfhost),
            _ => None,
        }
    }
}

/// Frontend selection carried by the driver and the command line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FrontendOptions {
    /// Selected frontend; the default never spawns an external process.
    pub kind: FrontendKind,
    /// Path passed with `--qlf`. `None` consults the `QL_QLF` environment
    /// variable and then the default build-artifact locations under the
    /// compiler's working directory (`selfhost/frontend/target/ql/debug/main.exe`,
    /// then `.../release/main.exe`, then the newest executable in those
    /// directories).
    pub qlf: Option<PathBuf>,
    /// Bound on one `qlf` invocation. `None` consults `QL_QLF_TIMEOUT_MS` and
    /// finally the 60 s default; a process that runs past the bound is killed
    /// and reported as a timeout diagnostic.
    pub timeout: Option<Duration>,
}

impl FrontendOptions {
    /// The Rust frontend with default settings.
    pub fn rust() -> Self {
        Self::default()
    }

    /// The self-hosted frontend using `qlf`.
    pub fn selfhost(qlf: impl Into<PathBuf>) -> Self {
        Self {
            kind: FrontendKind::Selfhost,
            qlf: Some(qlf.into()),
            timeout: None,
        }
    }
}

/// Analyze `source` with the selected frontend.
///
/// `source_path` is the on-disk path of `source`; the self-hosted frontend is
/// spawned with that file as input, so it must still exist.
pub fn analyze_source_with_frontend(
    source: &str,
    source_path: &Path,
    options: &FrontendOptions,
) -> Result<crate::Analysis, Vec<Diagnostic>> {
    match options.kind {
        FrontendKind::Rust => crate::analyze_source(source),
        FrontendKind::Selfhost => analyze_selfhost(source, source_path, options),
    }
}

fn analyze_selfhost(
    source: &str,
    source_path: &Path,
    options: &FrontendOptions,
) -> Result<crate::Analysis, Vec<Diagnostic>> {
    let root = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let qlf = QlfProcess::resolve(options.qlf.as_deref(), options.timeout, &root)?;
    let digest = ql_ast::wire::sha256(source.as_bytes());

    let workspace = FrontendWorkspace::create(source_path)?;
    qlf.probe_contract(&workspace.dir)?;

    let ast_bytes = run_stage(&qlf, &workspace, "ast")?;
    let ast_frame = ql_ast::wire::ast_qfw_decode(&ast_bytes).map_err(|error| {
        frontend_error(format!(
            "the self-hosted frontend produced an invalid AST wire frame: {error}"
        ))
    })?;
    if ast_frame.source_sha256 != digest {
        return Err(frontend_error(
            "the self-hosted AST wire frame was produced for a different source text",
        ));
    }
    let ast_reencoded = ql_ast::wire::ast_qfw_encode(&ast_frame.module, digest);
    if ast_reencoded != ast_bytes {
        return Err(internal_error(
            "AST wire re-encoding differs from the frontend output",
        ));
    }

    let hir_bytes = run_stage(&qlf, &workspace, "hir")?;

    let hir_frame = ql_hir::wire::hir_qfw_decode(&hir_bytes).map_err(|error| {
        frontend_error(format!(
            "the self-hosted frontend produced an invalid HIR wire frame: {error}"
        ))
    })?;
    if hir_frame.source_sha256 != digest {
        return Err(frontend_error(
            "the self-hosted HIR wire frame was produced for a different source text",
        ));
    }
    let hir_reencoded = ql_hir::wire::hir_qfw_encode(&hir_frame.module, digest);
    if hir_reencoded != hir_bytes {
        return Err(internal_error(
            "HIR wire re-encoding differs from the frontend output",
        ));
    }

    Ok(analyze_ast_and_hir(source, ast_frame.module, hir_frame.module))
}

fn run_stage(
    qlf: &QlfProcess,
    workspace: &FrontendWorkspace,
    stage: &str,
) -> Result<Vec<u8>, Vec<Diagnostic>> {
    let out_dir = workspace.dir.join(stage);
    fs::create_dir_all(&out_dir).map_err(|error| {
        frontend_error(format!(
            "failed to create the frontend output directory `{}`: {error}",
            out_dir.display()
        ))
    })?;
    let arguments = [
        OsString::from("--stage"),
        OsString::from(stage),
        OsString::from("--emit"),
        OsString::from("wire"),
        OsString::from("--root"),
        workspace.root.clone().into_os_string(),
        OsString::from("--out"),
        out_dir.clone().into_os_string(),
        OsString::from(workspace.file_name.as_str()),
    ];
    let output = qlf.run(&arguments, &format!("stage `{stage}`"), &workspace.dir)?;
    let stdout = summarize(&output.stdout);
    let stderr = summarize(&output.stderr);

    if !stderr.is_empty() {
        let mut diagnostic = Diagnostic::error(format!(
            "self-hosted frontend stage `{stage}` wrote to stderr: {stderr}"
        ))
        .with_code(FRONTEND_CODE)
        .with_note(format!(
            "the self-hosted frontend `{}` exited with {}",
            qlf.program().display(),
            describe_exit(output.exit_code)
        ));
        if !stdout.is_empty() {
            diagnostic = diagnostic.with_note(format!("stdout: {stdout}"));
        }
        return Err(vec![diagnostic]);
    }

    let code = output.exit_code.unwrap_or(-1);
    if code != 0 {
        let mut message = match code {
            1 => format!(
                "self-hosted frontend stage `{stage}` reported a stage failure (exit code 1)"
            ),
            2 => format!(
                "self-hosted frontend stage `{stage}` rejected the invocation (exit code 2: usage or unsupported stage)"
            ),
            3 => format!(
                "self-hosted frontend stage `{stage}` could not read or write an input (exit code 3)"
            ),
            other => format!(
                "self-hosted frontend stage `{stage}` failed with exit code {other}"
            ),
        };
        if !stdout.is_empty() {
            message.push_str(&format!("; stdout: {stdout}"));
        }
        return Err(vec![Diagnostic::error(message).with_code(FRONTEND_CODE)]);
    }

    let wire_path = out_dir.join(format!("{}.qfw", workspace.file_name));
    fs::read(&wire_path).map_err(|error| {
        frontend_error(format!(
            "the self-hosted frontend did not produce `{}`: {error}",
            wire_path.display()
        ))
    })
}

fn describe_exit(exit_code: Option<i32>) -> String {
    match exit_code {
        Some(code) => format!("exit code {code}"),
        None => "no exit code (terminated by a signal)".to_owned(),
    }
}

fn internal_error(message: &str) -> Vec<Diagnostic> {
    vec![
        Diagnostic::error(format!("internal compiler error: {message}"))
            .with_code(FRONTEND_CODE)
            .with_note("the self-hosted frontend and the Rust reference encoder disagree"),
    ]
}

/// Temporary directory and input metadata for one frontend run.
struct FrontendWorkspace {
    dir: PathBuf,
    root: PathBuf,
    file_name: String,
}

impl FrontendWorkspace {
    fn create(source_path: &Path) -> Result<Self, Vec<Diagnostic>> {
        let file_name = source_path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| {
                frontend_error(format!(
                    "the input path `{}` has no usable file name",
                    source_path.display()
                ))
            })?
            .to_owned();
        let root = source_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "ql-frontend-{}-{stamp}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).map_err(|error| {
            frontend_error(format!(
                "failed to create the frontend workspace `{}`: {error}",
                dir.display()
            ))
        })?;
        Ok(Self {
            dir,
            root,
            file_name,
        })
    }
}

impl Drop for FrontendWorkspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}
