//! Command line entry point of `abi-gen`.
//!
//! Exit codes: `0` success / outputs in sync, `1` `--check` found stale or
//! missing artifacts, `2` usage or input error.

use std::path::PathBuf;
use std::process::ExitCode;

use abi_gen::{Artifact, check, generate, parse_file};

const USAGE: &str = "\
abi-gen -- generate the Qlang host ABI artifacts from a single-source .abi file

Usage:
    abi-gen <abi-file> --out <dir> [--check]

Arguments:
    <abi-file>     ABI single source (for example host/abi/host-v1.abi)
    --out <dir>    Directory the four artifacts are written under:
                     host/ql_host.h
                     host/abi-gen/out/std.host/src/lib.ql
                     docs/design/host-abi.md
                     host/abi-gen/out/contract_test.c
    --check        Regenerate in memory, compare with <dir>, exit 1 when any
                   committed artifact is stale or missing. Never writes. CI use.
    -h, --help     Print this help.

Exit codes:
    0  artifacts written, or --check found everything up to date
    1  --check found stale or missing artifacts (a diff summary is printed)
    2  usage, I/O or ABI parse error

The output is deterministic: no timestamps, no absolute paths, declaration
order preserved. Run it from the repository root with `--out .`.
";

#[derive(Debug)]
struct Options {
    abi_file: PathBuf,
    out_dir: PathBuf,
    check: bool,
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::from(2)
        }
    }
}

fn run() -> Result<ExitCode, String> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let Some(options) = parse_args(arguments)? else {
        print!("{USAGE}");
        return Ok(ExitCode::SUCCESS);
    };

    let abi = parse_file(&options.abi_file)?;
    let artifacts = generate(&abi);
    if options.check {
        check_artifacts(&options, &artifacts)
    } else {
        write_artifacts(&options, &artifacts)
    }
}

fn parse_args(arguments: Vec<String>) -> Result<Option<Options>, String> {
    let mut abi_file: Option<PathBuf> = None;
    let mut out_dir: Option<PathBuf> = None;
    let mut check = false;
    let mut arguments = arguments.into_iter();

    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "-h" | "--help" => return Ok(None),
            "--check" => {
                if check {
                    return Err("`--check` was given more than once".to_string());
                }
                check = true;
            }
            "--out" => {
                let value = arguments
                    .next()
                    .ok_or_else(|| "`--out` needs a directory argument".to_string())?;
                set_out_dir(&mut out_dir, value)?;
            }
            other if other.starts_with("--out=") => {
                set_out_dir(&mut out_dir, other["--out=".len()..].to_string())?;
            }
            other if other.starts_with('-') => {
                return Err(format!("unknown option `{other}` (try --help)"));
            }
            other => {
                if abi_file.is_some() {
                    return Err(format!(
                        "unexpected extra argument `{other}` (only one <abi-file> is accepted)"
                    ));
                }
                abi_file = Some(PathBuf::from(other));
            }
        }
    }

    Ok(Some(Options {
        abi_file: abi_file.ok_or_else(|| "missing <abi-file> (try --help)".to_string())?,
        out_dir: out_dir.ok_or_else(|| "missing `--out <dir>` (try --help)".to_string())?,
        check,
    }))
}

fn set_out_dir(slot: &mut Option<PathBuf>, value: String) -> Result<(), String> {
    if value.is_empty() {
        return Err("`--out` needs a non-empty directory".to_string());
    }
    if slot.is_some() {
        return Err("`--out` was given more than once".to_string());
    }
    *slot = Some(PathBuf::from(value));
    Ok(())
}

fn write_artifacts(options: &Options, artifacts: &[Artifact]) -> Result<ExitCode, String> {
    for artifact in artifacts {
        let path = options.out_dir.join(artifact.path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
        }
        // `abi-gen` emits LF only, regardless of the host platform.
        std::fs::write(&path, artifact.contents.as_bytes())
            .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
    }
    println!(
        "abi-gen: wrote {} files under {}",
        artifacts.len(),
        options.out_dir.display()
    );
    Ok(ExitCode::SUCCESS)
}

fn check_artifacts(options: &Options, artifacts: &[Artifact]) -> Result<ExitCode, String> {
    let mismatches = check::check(&options.out_dir, artifacts)?;
    if mismatches.is_empty() {
        println!(
            "abi-gen: all {} generated files are up to date under {}",
            artifacts.len(),
            options.out_dir.display()
        );
        return Ok(ExitCode::SUCCESS);
    }

    for mismatch in &mismatches {
        eprintln!("{}", check::describe(mismatch));
    }
    eprintln!(
        "abi-gen: {} of {} generated files are stale or missing under {}",
        mismatches.len(),
        artifacts.len(),
        options.out_dir.display()
    );
    eprintln!("abi-gen: rerun without `--check` to regenerate");
    Ok(ExitCode::from(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    #[test]
    fn parses_the_documented_invocation() {
        let options = parse_args(args(&["abi/host-v1.abi", "--out", ".", "--check"]))
            .unwrap()
            .unwrap();
        assert_eq!(options.abi_file, PathBuf::from("abi/host-v1.abi"));
        assert_eq!(options.out_dir, PathBuf::from("."));
        assert!(options.check);
    }

    #[test]
    fn accepts_out_equals_form() {
        let options = parse_args(args(&["x.abi", "--out=out"])).unwrap().unwrap();
        assert_eq!(options.out_dir, PathBuf::from("out"));
        assert!(!options.check);
    }

    #[test]
    fn help_wins_over_other_arguments() {
        assert!(parse_args(args(&["--check", "--help"])).unwrap().is_none());
    }

    #[test]
    fn rejects_missing_required_arguments() {
        assert!(parse_args(args(&[])).is_err());
        assert!(parse_args(args(&["x.abi"])).is_err());
        assert!(parse_args(args(&["--out", "."])).is_err());
    }

    #[test]
    fn rejects_unknown_options_and_extras() {
        assert!(parse_args(args(&["x.abi", "--out", ".", "--nope"])).is_err());
        assert!(parse_args(args(&["a.abi", "b.abi", "--out", "."])).is_err());
        assert!(parse_args(args(&["x.abi", "--out", ".", "--check", "--check"])).is_err());
        assert!(parse_args(args(&["x.abi", "--out"])).is_err());
    }
}
