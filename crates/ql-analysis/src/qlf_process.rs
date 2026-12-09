//! The process contract between the compiler and the self-hosted `qlf`
//! frontend.
//!
//! Everything that talks to `qlf` as an external process lives here so that the
//! boundary has one documented shape:
//!
//! * **path resolution**: `--qlf <path>` (absolute, relative to the current
//!   directory, spaces and non-ASCII characters included), else the `QL_QLF`
//!   environment variable, else the canonical build artifact of
//!   `ql build selfhost/frontend --emit exe`: `<cwd>/selfhost/frontend/target/ql/debug/main.exe`,
//!   then `.../release/main.exe`, then the newest executable in those two
//!   directories. The contract deliberately does not depend on a file called
//!   `qlf.exe`.
//! * **timeout**: one bound per invocation, default [`DEFAULT_FRONTEND_TIMEOUT`]
//!   (60 s), overridable through `QL_QLF_TIMEOUT_MS` or programmatically through
//!   [`crate::FrontendOptions::timeout`]. A process that runs past the deadline
//!   is killed and reported as a timeout diagnostic.
//! * **capture**: stdout and stderr are captured to files (never pipes, so a
//!   chatty frontend cannot deadlock the compiler) and surfaced in diagnostics;
//!   long output is summarized instead of pasted whole.
//! * **version validation**: `qlf --version` is probed when supported; a
//!   reported contract version other than [`QLF_CONTRACT_VERSION`] fails the
//!   build. When `--version` is not supported (today's `qlf` prints its usage
//!   and exits 2) the `--help` output must advertise the `--stage`/`--emit wire`
//!   capability the driver depends on. A probe that cannot run at all is not
//!   fatal here: the stage invocation that follows reports the real failure.
//! * **diagnostics**: paths in diagnostics are rendered with `/` separators on
//!   every platform, so the text is grep-stable (Windows accepts `/` in paths);
//!   the filesystem still receives the original path.
//! * **exit codes**: `0` success, `1` stage failure, `2` usage/unsupported stage,
//!   `3` input/output error; everything else collapses into one `E-FRONTEND`
//!   diagnostic that quotes the captured output.
//!
//! The module is crate-private; the user-facing contract is documented on
//! [`crate::FrontendOptions`] and in `tools/README.md`.

use std::ffi::OsStr;
use std::ffi::OsString;
use std::fs;
use std::io::Read;
use std::path::Path;
use std::path::PathBuf;
use std::process::Child;
use std::process::Command;
use std::process::ExitStatus;
use std::process::Stdio;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::Instant;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use ql_diagnostics::Diagnostic;
use ql_diagnostics::FRONTEND_CODE;

/// Environment variable consulted when `--qlf` is not passed.
pub const QLF_ENV_VAR: &str = "QL_QLF";

/// Environment variable overriding the per-invocation timeout.
pub const QLF_TIMEOUT_ENV_VAR: &str = "QL_QLF_TIMEOUT_MS";

/// Default bound on one `qlf` invocation.
pub const DEFAULT_FRONTEND_TIMEOUT: Duration = Duration::from_secs(60);

/// Version of the process contract this compiler speaks.
///
/// The wire format versions (`QFW_FORMAT_VERSION`, `AST_WIRE_VERSION`,
/// `HIR_WIRE_VERSION`) guard the payload; this constant guards the process
/// interface (flags, exit codes, capture rules). It is advertised by
/// `qlf --version` when the frontend supports it; without `--version` the
/// capability probe of `--help` stands in for the version check.
pub const QLF_CONTRACT_VERSION: u32 = 1;

/// Upper bound accepted from `QL_QLF_TIMEOUT_MS` (24 hours).
const MAX_TIMEOUT_MILLIS: u64 = 86_400_000;

/// Amount of captured stdout/stderr text kept in diagnostics.
const CAPTURE_LIMIT: usize = 2000;

/// Disambiguates capture files created by probes and stages of one process.
static CAPTURE_SEQUENCE: AtomicUsize = AtomicUsize::new(0);

/// A resolved `qlf` executable and the timeout every invocation uses.
#[derive(Clone, Debug)]
pub struct QlfProcess {
    program: PathBuf,
    timeout: Duration,
}

impl QlfProcess {
    /// Resolve the frontend executable and the per-invocation timeout.
    ///
    /// `explicit` is the `--qlf` value, `configured_timeout` is an
    /// already-resolved timeout (tests and API callers); `root` is the
    /// directory the default artifact paths are resolved against (normally the
    /// compiler's current working directory).
    pub fn resolve(
        explicit: Option<&Path>,
        configured_timeout: Option<Duration>,
        root: &Path,
    ) -> Result<Self, Vec<Diagnostic>> {
        let program_env = std::env::var_os(QLF_ENV_VAR);
        let timeout_env = std::env::var_os(QLF_TIMEOUT_ENV_VAR);
        let program = resolve_program(explicit, program_env.as_deref(), root)?;
        let timeout = resolve_timeout(configured_timeout, timeout_env.as_deref())?;
        Ok(Self { program, timeout })
    }

    /// The executable that stage invocations run.
    pub fn program(&self) -> &Path {
        &self.program
    }

    /// Validate the process-level contract of the frontend.
    ///
    /// A definite version/capability mismatch is an error; a probe that cannot
    /// be spawned or that times out is ignored because the stage invocation
    /// that follows reports the same condition with a stage-specific message.
    pub fn probe_contract(&self, capture_dir: &Path) -> Result<(), Vec<Diagnostic>> {
        let version = run(
            &self.program,
            &[OsString::from("--version")],
            self.timeout,
            capture_dir,
            "contract probe (`--version`)",
        );
        let Ok(version) = version else {
            return Ok(());
        };
        if version.exit_code == Some(0) {
            match parse_contract_version(&version.stdout) {
                Some(reported) if reported != QLF_CONTRACT_VERSION => {
                    return Err(frontend_error(format!(
                        "the self-hosted frontend `{}` reports qlf contract version {reported}, \
                         but this compiler requires version {QLF_CONTRACT_VERSION}; rebuild the \
                         frontend with `ql build selfhost/frontend --emit exe`",
                        display_path(&self.program)
                    )));
                }
                Some(_) => return Ok(()),
                None => {}
            }
        }

        let help = run(
            &self.program,
            &[OsString::from("--help")],
            self.timeout,
            capture_dir,
            "contract probe (`--help`)",
        );
        let Ok(help) = help else {
            return Ok(());
        };
        if help.exit_code != Some(0) {
            return Ok(());
        }
        let text = help.stdout.trim();
        if text.is_empty() {
            // A frontend that answers `--help` with silence advertises nothing;
            // the stage invocation is the real check.
            return Ok(());
        }
        if text.contains("--stage") && text.contains("--emit") {
            return Ok(());
        }
        Err(frontend_error(format!(
            "the self-hosted frontend `{}` does not speak the wire stage contract: its `--help` \
             output does not mention `--stage` and `--emit wire`: {}",
            display_path(&self.program),
            summarize(text)
        )))
    }

    /// Run one frontend invocation and return its captured output.
    ///
    /// `label` names the invocation in diagnostics (`stage \`ast\``, a probe,
    /// ...). The process is killed when it runs past [`Self::timeout`].
    pub fn run(
        &self,
        arguments: &[OsString],
        label: &str,
        capture_dir: &Path,
    ) -> Result<ProcessOutput, Vec<Diagnostic>> {
        run(&self.program, arguments, self.timeout, capture_dir, label)
    }
}

/// Captured result of one frontend invocation.
#[derive(Clone, Debug)]
pub struct ProcessOutput {
    /// Exit code, or `None` when the process was terminated by a signal.
    pub exit_code: Option<i32>,
    /// Everything the process wrote to stdout (possibly truncated by callers).
    pub stdout: String,
    /// Everything the process wrote to stderr (possibly truncated by callers).
    pub stderr: String,
}

/// Resolve the frontend path from an explicit path, the environment, or the
/// default build-artifact locations under `root`.
pub fn resolve_program(
    explicit: Option<&Path>,
    env_value: Option<&OsStr>,
    root: &Path,
) -> Result<PathBuf, Vec<Diagnostic>> {
    if let Some(path) = explicit {
        return check_program_path(path);
    }
    if let Some(value) = env_value.filter(|value| !value.is_empty()) {
        return check_program_path(Path::new(value));
    }
    let candidates = default_candidates(root);
    for candidate in &candidates {
        if candidate.is_file() {
            return Ok(candidate.clone());
        }
    }
    let tried = candidates
        .iter()
        .map(|candidate| display_path(candidate))
        .collect::<Vec<_>>()
        .join(", ");
    Err(frontend_error(format!(
        "`--frontend=selfhost` needs `--qlf <path>` or the `{QLF_ENV_VAR}` environment variable; \
         no self-hosted frontend was found (tried: {tried})"
    )))
}

fn check_program_path(path: &Path) -> Result<PathBuf, Vec<Diagnostic>> {
    if !path.is_file() {
        return Err(frontend_error(format!(
            "the self-hosted frontend `{}` does not exist",
            display_path(path)
        )));
    }
    Ok(path.to_path_buf())
}

/// Default frontend locations, in contract order.
///
/// The canonical artifact of `ql build selfhost/frontend --emit exe` is
/// `selfhost/frontend/target/ql/debug/main.exe`; the release profile and then
/// the newest executable in either directory are accepted as fallbacks. Legacy
/// `qlf.exe` locations are intentionally not consulted.
pub fn default_candidates(root: &Path) -> Vec<PathBuf> {
    let debug = root.join("selfhost/frontend/target/ql/debug");
    let release = root.join("selfhost/frontend/target/ql/release");
    let mut candidates = vec![
        debug.join("main.exe"),
        release.join("main.exe"),
        debug.join("main"),
        release.join("main"),
    ];
    candidates.extend(newest_files(&debug));
    candidates.extend(newest_files(&release));
    let mut unique = Vec::with_capacity(candidates.len());
    for candidate in candidates {
        if !unique.contains(&candidate) {
            unique.push(candidate);
        }
    }
    unique
}

fn newest_files(directory: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(directory) else {
        return Vec::new();
    };
    let mut files: Vec<(SystemTime, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if cfg!(windows) {
            let is_executable = path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"));
            if !is_executable {
                continue;
            }
        }
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        if !metadata.is_file() {
            continue;
        }
        files.push((metadata.modified().unwrap_or(UNIX_EPOCH), path));
    }
    files.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| right.1.cmp(&left.1)));
    files.into_iter().map(|(_, path)| path).collect()
}

/// Resolve the per-invocation timeout.
///
/// Precedence: an explicit value, then `QL_QLF_TIMEOUT_MS`, then
/// [`DEFAULT_FRONTEND_TIMEOUT`]. An empty environment value means "unset"; a
/// value that is not a positive whole number of milliseconds is an error.
pub fn resolve_timeout(
    configured: Option<Duration>,
    env_value: Option<&OsStr>,
) -> Result<Duration, Vec<Diagnostic>> {
    if let Some(timeout) = configured {
        return Ok(timeout);
    }
    let Some(value) = env_value else {
        return Ok(DEFAULT_FRONTEND_TIMEOUT);
    };
    let Some(text) = value.to_str() else {
        return Err(frontend_error(format!(
            "`{QLF_TIMEOUT_ENV_VAR}` must be a whole number of milliseconds, but the value is not \
             valid Unicode"
        )));
    };
    let text = text.trim();
    if text.is_empty() {
        return Ok(DEFAULT_FRONTEND_TIMEOUT);
    }
    let Ok(millis) = text.parse::<u64>() else {
        return Err(frontend_error(format!(
            "`{QLF_TIMEOUT_ENV_VAR}` must be a whole number of milliseconds, got `{text}`"
        )));
    };
    if millis == 0 || millis > MAX_TIMEOUT_MILLIS {
        return Err(frontend_error(format!(
            "`{QLF_TIMEOUT_ENV_VAR}` must be between 1 and {MAX_TIMEOUT_MILLIS} milliseconds, \
             got `{text}`"
        )));
    }
    Ok(Duration::from_millis(millis))
}

/// Interpret `qlf --version` output.
///
/// The accepted shape is `qlf <major>[.<minor>[.<patch>]]`, optionally with a
/// `v` prefix; anything else means "no version advertised".
pub fn parse_contract_version(stdout: &str) -> Option<u32> {
    let line = stdout.lines().next()?.trim();
    let mut parts = line.split_whitespace();
    if parts.next()? != "qlf" {
        return None;
    }
    let raw = parts.next()?;
    let raw = raw.strip_prefix('v').unwrap_or(raw);
    let major = raw.split('.').next()?;
    major.parse::<u32>().ok()
}

/// One bounded invocation with captured stdout/stderr.
fn run(
    program: &Path,
    arguments: &[OsString],
    timeout: Duration,
    capture_dir: &Path,
    label: &str,
) -> Result<ProcessOutput, Vec<Diagnostic>> {
    let sequence = CAPTURE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let prefix = format!("capture-{}-{sequence}", std::process::id());
    let stdout_path = capture_dir.join(format!("{prefix}-stdout.txt"));
    let stderr_path = capture_dir.join(format!("{prefix}-stderr.txt"));
    let stdout_file = fs::File::create(&stdout_path).map_err(|error| {
        frontend_error(format!(
            "failed to create the frontend stdout capture file `{}`: {error}",
            display_path(&stdout_path)
        ))
    })?;
    let stderr_file = fs::File::create(&stderr_path).map_err(|error| {
        frontend_error(format!(
            "failed to create the frontend stderr capture file `{}`: {error}",
            display_path(&stderr_path)
        ))
    })?;

    let spawned = Command::new(program)
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::from(stdout_file))
        .stderr(Stdio::from(stderr_file))
        .spawn();
    let mut child = match spawned {
        Ok(child) => child,
        Err(error) => {
            let _ = fs::remove_file(&stdout_path);
            let _ = fs::remove_file(&stderr_path);
            return Err(frontend_error(format!(
                "failed to run the self-hosted frontend `{}`: {error}",
                display_path(program)
            )));
        }
    };

    let status = match wait_with_timeout(&mut child, timeout) {
        Ok(status) => status,
        Err(message) => {
            let _ = child.kill();
            let _ = child.wait();
            let _ = fs::remove_file(&stdout_path);
            let _ = fs::remove_file(&stderr_path);
            return Err(frontend_error(format!(
                "self-hosted frontend {label} {message}"
            )));
        }
    };

    let stdout = read_capture(&stdout_path);
    let stderr = read_capture(&stderr_path);
    let _ = fs::remove_file(&stdout_path);
    let _ = fs::remove_file(&stderr_path);
    Ok(ProcessOutput {
        exit_code: status.code(),
        stdout,
        stderr,
    })
}

fn read_capture(path: &Path) -> String {
    let mut text = String::new();
    if let Ok(mut file) = fs::File::open(path) {
        let _ = file.read_to_string(&mut text);
    }
    text
}

/// Wait for a child process, giving up at the deadline.
fn wait_with_timeout(child: &mut Child, timeout: Duration) -> Result<ExitStatus, String> {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => {}
            Err(error) => return Err(format!("could not be observed: {error}")),
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "timed out after {} ms (limit from `{QLF_TIMEOUT_ENV_VAR}`)",
                timeout.as_millis()
            ));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Keep captured output readable inside a diagnostic.
pub fn summarize(text: &str) -> String {
    let text = text.trim();
    let total = text.chars().count();
    if total <= CAPTURE_LIMIT {
        return text.to_owned();
    }
    let half = CAPTURE_LIMIT / 2;
    let head: String = text.chars().take(half).collect();
    let tail: String = text.chars().skip(total - half).collect();
    format!(
        "{head}\n...[{} characters omitted]...\n{tail}",
        total - CAPTURE_LIMIT
    )
}

/// Render a path for diagnostics with `/` separators.
///
/// Compiler diagnostics use one separator convention so their text is
/// grep-stable across platforms; Windows accepts `/` in paths as well. Only the
/// rendering used in messages changes, the filesystem still receives the
/// original [`Path`].
pub fn display_path(path: &Path) -> String {
    path.display().to_string().replace('\\', "/")
}

/// Build one E-FRONTEND diagnostic.
pub fn frontend_error(message: impl Into<String>) -> Vec<Diagnostic> {
    vec![Diagnostic::error(message.into()).with_code(FRONTEND_CODE)]
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;
    use std::path::PathBuf;
    use std::process::Command;
    use std::process::Stdio;
    use std::sync::atomic::AtomicUsize;
    use std::sync::atomic::Ordering;
    use std::time::Duration;
    use std::time::SystemTime;
    use std::time::UNIX_EPOCH;

    use super::default_candidates;
    use super::display_path;
    use super::parse_contract_version;
    use super::resolve_program;
    use super::resolve_timeout;
    use super::summarize;
    use super::wait_with_timeout;

    struct TestDir {
        path: PathBuf,
    }

    impl TestDir {
        fn new(label: &str) -> Self {
            static SEQUENCE: AtomicUsize = AtomicUsize::new(0);
            let unique = SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "ql-analysis-{label}-{}-{unique}",
                std::process::id()
            ));
            fs::create_dir_all(&path).expect("create test directory");
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }

        fn write(&self, relative: &str, contents: &str) -> PathBuf {
            let path = self.path.join(relative);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).expect("create parent directory");
            }
            fs::write(&path, contents).expect("write test file");
            path
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn set_modified(path: &Path, seconds: u64) {
        let file = fs::File::options()
            .write(true)
            .open(path)
            .expect("open file to stamp");
        file.set_modified(UNIX_EPOCH + Duration::from_secs(seconds))
            .expect("stamp file modification time");
    }

    /// The canonical artifact comes first, then the release artifact, and only
    /// then the newest executable in the same directories.
    #[test]
    fn default_candidates_follow_the_documented_order() {
        let root = TestDir::new("qlf-candidates");
        let debug_main = root.write("selfhost/frontend/target/ql/debug/main.exe", "");
        let release_main = root.write("selfhost/frontend/target/ql/release/main.exe", "");
        let debug_other = root.write("selfhost/frontend/target/ql/debug/other.exe", "");
        set_modified(&debug_main, 100);
        set_modified(&release_main, 100);
        set_modified(&debug_other, 200);

        let candidates = default_candidates(root.path());
        assert_eq!(
            candidates.first().map(PathBuf::as_path),
            Some(debug_main.as_path())
        );
        assert_eq!(
            candidates.get(1).map(PathBuf::as_path),
            Some(release_main.as_path())
        );
        assert!(
            candidates.contains(&debug_other),
            "the newest executable in a profile directory must be a fallback: {candidates:?}"
        );
        assert!(
            candidates.iter().all(|candidate| candidate
                .file_name()
                .is_none_or(|name| name != std::ffi::OsStr::new("qlf.exe"))),
            "the default contract must not depend on a file called `qlf.exe`: {candidates:?}"
        );
    }

    /// Newer files in one profile directory are listed before older ones.
    #[test]
    fn default_candidates_list_the_newest_executable_first() {
        let root = TestDir::new("qlf-newest");
        let older = root.write("selfhost/frontend/target/ql/debug/older.exe", "");
        let newer = root.write("selfhost/frontend/target/ql/debug/newer.exe", "");
        set_modified(&older, 100);
        set_modified(&newer, 200);

        let candidates = default_candidates(root.path());
        let older_index = candidates
            .iter()
            .position(|candidate| candidate == &older)
            .expect("older executable should be a candidate");
        let newer_index = candidates
            .iter()
            .position(|candidate| candidate == &newer)
            .expect("newer executable should be a candidate");
        assert!(
            newer_index < older_index,
            "newest executable must be listed first: {candidates:?}"
        );
    }

    /// An explicit `--qlf` wins over the environment and the defaults.
    #[test]
    fn resolve_program_prefers_the_explicit_path() {
        let root = TestDir::new("qlf-explicit");
        let explicit = root.write("bin/qlf with space 中文.cmd", "");
        let from_env = root.write("bin/from-env.cmd", "");

        let resolved = resolve_program(Some(&explicit), Some(from_env.as_os_str()), root.path())
            .expect("an explicit frontend path should resolve");
        assert_eq!(resolved, explicit);
    }

    /// `QL_QLF` is used when no `--qlf` was passed.
    #[test]
    fn resolve_program_uses_the_environment_variable() {
        let root = TestDir::new("qlf-env");
        let from_env = root.write("bin/qlf env.cmd", "");

        let resolved = resolve_program(None, Some(from_env.as_os_str()), root.path())
            .expect("an environment frontend path should resolve");
        assert_eq!(resolved, from_env);
    }

    /// Diagnostics render paths with `/` on every platform.
    #[test]
    fn display_path_uses_forward_slashes() {
        let path = PathBuf::from("root")
            .join("selfhost/frontend/target/ql/debug")
            .join("main.exe");
        assert_eq!(
            display_path(&path),
            "root/selfhost/frontend/target/ql/debug/main.exe"
        );
    }

    /// A missing frontend names both the switches and the default candidates.
    #[test]
    fn resolve_program_reports_the_candidates_when_nothing_exists() {
        let root = TestDir::new("qlf-missing");
        let error = resolve_program(None, None, root.path())
            .expect_err("a missing frontend must not resolve");
        let message = &error.first().expect("one diagnostic").message;
        assert!(
            message.contains("needs `--qlf <path>`"),
            "unexpected message: {message}"
        );
        assert!(
            message.contains("selfhost/frontend/target/ql/debug/main.exe"),
            "the default candidates must be listed: {message}"
        );
    }

    /// The timeout environment variable overrides the default and is validated.
    #[test]
    fn resolve_timeout_reads_the_environment() {
        assert_eq!(
            resolve_timeout(None, None).expect("default timeout"),
            Duration::from_secs(60)
        );
        assert_eq!(
            resolve_timeout(None, Some(std::ffi::OsStr::new("250"))).expect("250 ms"),
            Duration::from_millis(250)
        );
        assert_eq!(
            resolve_timeout(None, Some(std::ffi::OsStr::new("  "))).expect("empty means unset"),
            Duration::from_secs(60)
        );
        for invalid in ["abc", "0", "-5"] {
            let error = resolve_timeout(None, Some(std::ffi::OsStr::new(invalid)))
                .expect_err("an invalid timeout must be rejected");
            assert!(
                error[0].message.contains("QL_QLF_TIMEOUT_MS"),
                "unexpected message: {}",
                error[0].message
            );
        }
        assert_eq!(
            resolve_timeout(
                Some(Duration::from_millis(7)),
                Some(std::ffi::OsStr::new("1"))
            )
            .expect("an explicit timeout wins"),
            Duration::from_millis(7)
        );
    }

    #[test]
    fn parse_contract_version_accepts_major_versions_only() {
        assert_eq!(parse_contract_version("qlf 1"), Some(1));
        assert_eq!(parse_contract_version("qlf v1.4.0\n"), Some(1));
        assert_eq!(parse_contract_version("qlf 2"), Some(2));
        assert_eq!(parse_contract_version("qlf"), None);
        assert_eq!(parse_contract_version(""), None);
        assert_eq!(parse_contract_version("QFW1"), None);
    }

    #[test]
    fn summarize_keeps_long_output_readable() {
        let short = summarize("one line\n");
        assert_eq!(short, "one line");

        let long = "a".repeat(10_000);
        let summarized = summarize(&long);
        assert!(summarized.contains("characters omitted"));
        assert!(summarized.chars().count() < 2_100);
    }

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

    #[test]
    fn system_time_round_trips_through_modified() {
        // Guards the mtime-based ordering above against a platform where
        // `set_modified` silently does nothing.
        let root = TestDir::new("qlf-mtime");
        let path = root.write("stamp.txt", "");
        set_modified(&path, 500);
        let modified: SystemTime = fs::metadata(&path)
            .expect("metadata")
            .modified()
            .expect("modified");
        assert_eq!(
            modified
                .duration_since(UNIX_EPOCH)
                .expect("time after the epoch")
                .as_secs(),
            500
        );
    }
}
