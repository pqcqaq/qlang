//! Frontend selection for analysis.
//!
//! The default frontend is the in-tree Rust frontend ([`crate::analyze_source`]).
//! With `--frontend=selfhost` the lowering stage is delegated to the
//! self-hosted `qlf` executable, which renders the HIR as a `QFW 1` wire frame
//! (the AST still comes from the in-tree parser in S1; the self-hosted AST
//! encoder is S1b). This module owns that contract:
//!
//! * path resolution: `--qlf <path>`, else the `QL_QLF` environment variable;
//! * version validation: the `QFW 1` header must name the HIR stage at the
//!   supported format version and carry the SHA-256 of the exact source Rust
//!   analyzed (`ql_ast::wire::sha256`), so a stale artifact is rejected;
//! * a bounded timeout per stage invocation;
//! * captured stderr: any stderr output fails the run instead of being ignored;
//! * exit-code to [`Diagnostic`] mapping, all diagnostics carrying
//!   [`ql_diagnostics::FRONTEND_CODE`]; unmapped codes collapse to `E-FRONTEND`;
//! * a re-encoding self check: every decoded frame is encoded again by the Rust
//!   reference encoder and must reproduce the input bytes exactly, otherwise the
//!   run fails with an `internal compiler error` diagnostic.
//!
//! A self-hosted run never falls back to the Rust frontend implicitly; retrying
//! requires an explicit `--frontend=rust`.

use std::fs;
use std::io::Read;
use std::path::Path;
use std::path::PathBuf;
use std::process::Child;
use std::process::Command;
use std::process::Stdio;
use std::time::Duration;
use std::time::Instant;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use ql_diagnostics::Diagnostic;
use ql_diagnostics::FRONTEND_CODE;

use crate::package::analyze_ast_and_hir;
use crate::root_binding::parse_errors_to_diagnostics;

/// Environment variable consulted when `--qlf` is not passed.
pub const QLF_ENV_VAR: &str = "QL_QLF";

/// Default bound on one `qlf` stage invocation.
pub const DEFAULT_FRONTEND_TIMEOUT: Duration = Duration::from_secs(60);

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
    pub kind: FrontendKind,
    pub qlf: Option<PathBuf>,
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

    fn timeout(&self) -> Duration {
        self.timeout.unwrap_or(DEFAULT_FRONTEND_TIMEOUT)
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
    let qlf = resolve_qlf(options)?;
    let digest = ql_ast::wire::sha256(source.as_bytes());

    // S1 scope: the self-hosted frontend owns the HIR wire frame; the AST is
    // still parsed by the in-tree frontend (the self-hosted AST encoder is
    // S1b). The AST codec is exercised here anyway: the frame the Rust
    // reference encoder builds from that AST must decode and re-encode to the
    // exact same bytes before analysis starts.
    let ast = ql_parser::parse_source(source).map_err(parse_errors_to_diagnostics)?;
    let ast_bytes = ql_ast::wire::ast_qfw_encode(&ast, digest);
    let ast_frame = ql_ast::wire::ast_qfw_decode(&ast_bytes).map_err(|error| {
        frontend_error(format!(
            "the Rust AST wire frame failed to decode: {error}"
        ))
    })?;
    if ast_frame.source_sha256 != digest {
        return Err(internal_error(
            "the Rust AST wire frame carries a different source digest",
        ));
    }
    let ast_reencoded = ql_ast::wire::ast_qfw_encode(&ast_frame.module, digest);
    if ast_reencoded != ast_bytes {
        return Err(internal_error(
            "AST wire re-encoding differs from the Rust reference encoder",
        ));
    }

    let workspace = FrontendWorkspace::create(source_path)?;
    let hir_bytes = run_stage(&qlf, &workspace, "hir", options.timeout())?;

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
        return Err(internal_error("HIR wire re-encoding differs from the frontend output"));
    }

    Ok(analyze_ast_and_hir(source, ast, hir_frame.module))
}

fn resolve_qlf(options: &FrontendOptions) -> Result<PathBuf, Vec<Diagnostic>> {
    let explicit = options
        .qlf
        .clone()
        .or_else(|| std::env::var_os(QLF_ENV_VAR).map(PathBuf::from));
    let Some(path) = explicit else {
        return Err(frontend_error(format!(
            "`--frontend=selfhost` needs `--qlf <path>` or the `{QLF_ENV_VAR}` environment variable"
        )));
    };
    if !path.is_file() {
        return Err(frontend_error(format!(
            "the self-hosted frontend `{}` does not exist",
            path.display()
        )));
    }
    Ok(path)
}

fn run_stage(
    qlf: &Path,
    workspace: &FrontendWorkspace,
    stage: &str,
    timeout: Duration,
) -> Result<Vec<u8>, Vec<Diagnostic>> {
    let out_dir = workspace.dir.join(stage);
    fs::create_dir_all(&out_dir).map_err(|error| {
        frontend_error(format!(
            "failed to create the frontend output directory `{}`: {error}",
            out_dir.display()
        ))
    })?;
    let stderr_path = workspace.dir.join(format!("{stage}.stderr"));
    let stderr_file = fs::File::create(&stderr_path).map_err(|error| {
        frontend_error(format!(
            "failed to create the frontend stderr capture file `{}`: {error}",
            stderr_path.display()
        ))
    })?;

    let mut child = Command::new(qlf)
        .arg("--stage")
        .arg(stage)
        .arg("--emit")
        .arg("wire")
        .arg("--root")
        .arg(&workspace.root)
        .arg("--out")
        .arg(&out_dir)
        .arg(&workspace.file_name)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::from(stderr_file))
        .spawn()
        .map_err(|error| {
            frontend_error(format!(
                "failed to run the self-hosted frontend `{}`: {error}",
                qlf.display()
            ))
        })?;

    let status = wait_with_timeout(&mut child, timeout).map_err(|message| {
        let _ = child.kill();
        let _ = child.wait();
        frontend_error(format!(
            "self-hosted frontend stage `{stage}` {message}"
        ))
    })?;

    let mut stderr = String::new();
    if let Ok(mut file) = fs::File::open(&stderr_path) {
        let _ = file.read_to_string(&mut stderr);
    }
    let stderr = stderr.trim();
    if !stderr.is_empty() {
        return Err(frontend_error(format!(
            "self-hosted frontend stage `{stage}` wrote to stderr: {stderr}"
        )));
    }

    let code = status.code().unwrap_or(-1);
    if code != 0 {
        return Err(match code {
            1 => frontend_error(format!(
                "self-hosted frontend stage `{stage}` reported a stage failure (exit code 1)"
            )),
            2 => frontend_error(format!(
                "self-hosted frontend stage `{stage}` rejected the invocation (exit code 2: usage or unsupported stage)"
            )),
            3 => frontend_error(format!(
                "self-hosted frontend stage `{stage}` could not read or write an input (exit code 3)"
            )),
            other => frontend_error(format!(
                "self-hosted frontend stage `{stage}` failed with exit code {other}"
            )),
        });
    }

    let wire_path = out_dir.join(format!("{}.qfw", workspace.file_name));
    fs::read(&wire_path).map_err(|error| {
        frontend_error(format!(
            "the self-hosted frontend did not produce `{}`: {error}",
            wire_path.display()
        ))
    })
}

fn wait_with_timeout(
    child: &mut Child,
    timeout: Duration,
) -> Result<std::process::ExitStatus, String> {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => {}
            Err(error) => return Err(format!("could not be observed: {error}")),
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "timed out after {} ms",
                timeout.as_millis()
            ));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn frontend_error(message: impl Into<String>) -> Vec<Diagnostic> {
    vec![Diagnostic::error(message.into()).with_code(FRONTEND_CODE)]
}

fn internal_error(message: &str) -> Vec<Diagnostic> {
    vec![Diagnostic::error(format!("internal compiler error: {message}"))
        .with_code(FRONTEND_CODE)
        .with_note("the self-hosted frontend and the Rust reference encoder disagree")])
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

#[cfg(test)]
mod tests {
    use super::wait_with_timeout;
    use std::process::Command;
    use std::process::Stdio;
    use std::time::Duration;

    /// A frontend that keeps running past the deadline must be reported as a
    /// timeout instead of hanging the compiler.
    #[test]
    fn wait_with_timeout_reports_a_slow_frontend() {
        let (program, arguments): (&str, [&str; 2]) = if cfg!(windows) {
            ("cmd", ["/C", "ping -n 4 127.0.0.1 >NUL"])
        } else {
            ("sh", ["-c", "sleep 3"])
        };
        let mut child = Command::new(program)
            .args(arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn a slow frontend stand-in");
        let error = wait_with_timeout(&mut child, Duration::from_millis(50))
            .expect_err("a slow frontend must time out");
        assert!(
            error.contains("timed out after"),
            "unexpected timeout error: {error}"
        );
        let _ = child.kill();
        let _ = child.wait();
    }
}
