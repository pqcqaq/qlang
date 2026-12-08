//! Dev-only frontend oracle for the Qlang bootstrap.
//!
//! Dumps lexer/parser/HIR state as the deterministic `QLFE 1` text format
//! described in `target/b1design/plan.md` section 4.2. This binary is a bootstrap
//! reference, not a shipped command: it is not published, it has no `ql`
//! subcommand, and it only runs when built explicitly with
//! `cargo run -p ql-frontend-oracle`.
//!
//! Exit codes: `0` success, `2` usage error, `3` I/O or encoding error.
//! Frontend diagnostics are data in the dump, never a process failure.

mod corpus;
mod dump;

use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process;

use dump::Mode;
use dump::Stage;

const USAGE: &str = "\
ql-frontend-oracle - deterministic QLFE 1 frontend dumps (dev-only)

USAGE:
    ql-frontend-oracle --stage <STAGE> [OPTIONS] [FILE ...]

STAGES:
    tokens       TRIV/TOK records plus lexer diagnostics
    span         LINE records: line-start offset table
    ast          NODE records from ql-parser plus parse diagnostics
    hir          NODE/LOCAL records from ql-hir plus lowering diagnostics
    hir-schema   HIR structure inventory (SCHEMA/SCHEMA_ID/SCHEMA_ARENA)
    wire         QFW 1 binary: AST frame followed by HIR frame
    token-kinds  every TokenKind in declaration order (TOKENKIND)

OPTIONS:
    --stage <STAGE>      required; one of the stages above
    --wire-stage <WIRE>  wire only: both (default) | ast | hir single frame
    --out <DIR>          write `<relative/_>.qlfe` files under DIR (default: stdout)
    --root <DIR>         corpus root used for relative paths (default: .)
    --tier <TIER>        enumerate a whole tier: T0|T1|T2|T3|T4|all
    --mode <MODE>        auto (default) | source | interface
    -h, --help           print this help

When FILE arguments are given they are dumped in command-line order; otherwise
--tier must be given and files are dumped in sorted repository-relative order.
";

fn main() {
    process::exit(run());
}

fn run() -> i32 {
    let mut stage: Option<Stage> = None;
    let mut out: Option<PathBuf> = None;
    let mut root = PathBuf::from(".");
    let mut mode: Option<Mode> = None;
    let mut tier: Option<String> = None;
    let mut wire_stage: Option<dump::WireStage> = None;
    let mut files: Vec<String> = Vec::new();

    let mut arguments = env::args().skip(1);
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "-h" | "--help" => {
                print!("{}", USAGE);
                return 0;
            }
            "--stage" => {
                let value = match arguments.next() {
                    Some(value) => value,
                    None => return usage_error("--stage requires a value"),
                };
                let parsed = match Stage::parse(&value) {
                    Some(parsed) => parsed,
                    None => return usage_error(&format!("unknown stage `{}`", value)),
                };
                stage = Some(parsed);
            }
            "--out" => {
                let value = match arguments.next() {
                    Some(value) => value,
                    None => return usage_error("--out requires a directory"),
                };
                out = Some(PathBuf::from(value));
            }
            "--root" => {
                let value = match arguments.next() {
                    Some(value) => value,
                    None => return usage_error("--root requires a directory"),
                };
                root = PathBuf::from(value);
            }
            "--wire-stage" => {
                let value = match arguments.next() {
                    Some(value) => value,
                    None => return usage_error("--wire-stage requires a value"),
                };
                let parsed = match dump::WireStage::parse(&value) {
                    Some(parsed) => parsed,
                    None => return usage_error(&format!("unknown wire stage `{}`", value)),
                };
                wire_stage = Some(parsed);
            }
            "--tier" => {
                let value = match arguments.next() {
                    Some(value) => value,
                    None => return usage_error("--tier requires a tier name"),
                };
                tier = Some(value);
            }
            "--mode" => {
                let value = match arguments.next() {
                    Some(value) => value,
                    None => return usage_error("--mode requires a value"),
                };
                mode = match value.as_str() {
                    "auto" => None,
                    "source" => Some(Mode::Source),
                    "interface" => Some(Mode::Interface),
                    _ => {
                        return usage_error(&format!(
                            "unknown mode `{}` (expected auto, source, interface)",
                            value
                        ));
                    }
                };
            }
            other if other.starts_with("--") => {
                return usage_error(&format!("unknown option `{}`", other));
            }
            _ => files.push(argument),
        }
    }

    let stage = match stage {
        Some(stage) => stage,
        None => return usage_error("missing required --stage"),
    };

    if stage.is_static() {
        let text = dump::dump_static(stage);
        return match write_static(&out, stage.name(), &text) {
            Ok(()) => 0,
            Err(error) => {
                eprintln!("error: failed to write {} dump: {}", stage.name(), error);
                3
            }
        };
    }

    let inputs = match resolve_inputs(&root, tier.as_deref(), &files, mode) {
        Ok(inputs) => inputs,
        Err(message) => return usage_error(&message),
    };

    if files.is_empty() {
        eprintln!("oracle: stage={} inputs={}", stage.name(), inputs.len());
    }

    if stage == Stage::Wire {
        return dump_wire_inputs(&out, &inputs, wire_stage.unwrap_or(dump::WireStage::Both));
    }

    for input in &inputs {
        let bytes = match fs::read(&input.path) {
            Ok(bytes) => bytes,
            Err(error) => {
                eprintln!("error: failed to read `{}`: {}", input.relative, error);
                return 3;
            }
        };
        let source = match String::from_utf8(bytes.clone()) {
            Ok(source) => source,
            Err(_) => {
                eprintln!("error: input is not valid UTF-8: `{}`", input.relative);
                return 3;
            }
        };

        let dump = dump::dump_file(&input.relative, &source, &bytes, input.interface, stage);

        match &out {
            Some(directory) => {
                let filename = output_filename(&input.relative);
                if let Err(error) = fs::create_dir_all(directory) {
                    eprintln!(
                        "error: failed to create output directory `{}`: {}",
                        directory.display(),
                        error
                    );
                    return 3;
                }
                if let Err(error) = fs::write(directory.join(&filename), dump.text.as_bytes()) {
                    eprintln!("error: failed to write `{}`: {}", filename, error);
                    return 3;
                }
            }
            None => {
                if let Err(error) = write_stdout(&dump.text) {
                    if error.kind() == std::io::ErrorKind::BrokenPipe {
                        return 0;
                    }
                    eprintln!("error: failed to write stdout: {}", error);
                    return 3;
                }
            }
        }
    }

    0
}

struct Input {
    /// Repository-relative path with `/` separators, used in `FILE` records.
    relative: String,
    /// Absolute path used for reading.
    path: PathBuf,
    /// Whether the input is parsed with the interface entry point.
    interface: bool,
}

fn resolve_inputs(
    root: &Path,
    tier: Option<&str>,
    files: &[String],
    mode: Option<Mode>,
) -> Result<Vec<Input>, String> {
    let root_absolute = fs::canonicalize(root)
        .map_err(|error| format!("failed to resolve --root `{}`: {}", root.display(), error))?;

    let mut inputs: Vec<Input> = Vec::new();
    if !files.is_empty() {
        for file in files {
            let absolute = fs::canonicalize(file)
                .map_err(|error| format!("failed to resolve input `{}`: {}", file, error))?;
            let relative = absolute.strip_prefix(&root_absolute).map_err(|_| {
                format!(
                    "input `{}` is outside --root `{}`",
                    file,
                    root_absolute.display()
                )
            })?;
            let relative = relative_to_slash(relative)?;
            let interface = is_interface(mode, &relative);
            inputs.push(Input {
                relative,
                path: absolute,
                interface,
            });
        }
        return Ok(inputs);
    }

    let tier = match tier {
        Some(tier) => tier,
        None => {
            return Err(
                "no input: pass FILE arguments or --tier <T0|T1|T2|T3|T4|all>".to_string(),
            );
        }
    };
    let relatives = corpus::collect_tier(&root_absolute, tier)?;
    for relative in relatives {
        let path = root_absolute.join(&relative);
        let interface = is_interface(mode, &relative);
        inputs.push(Input {
            relative,
            path,
            interface,
        });
    }
    Ok(inputs)
}

fn is_interface(mode: Option<Mode>, relative: &str) -> bool {
    match mode {
        Some(Mode::Source) => false,
        Some(Mode::Interface) => true,
        None => relative.ends_with(".qi"),
    }
}

fn relative_to_slash(relative: &Path) -> Result<String, String> {
    let mut parts: Vec<String> = Vec::new();
    for component in relative.components() {
        match component {
            std::path::Component::Normal(part) => {
                parts.push(part.to_string_lossy().into_owned());
            }
            other => {
                return Err(format!(
                    "unsupported path component `{:?}` in `{}`",
                    other,
                    relative.display()
                ));
            }
        }
    }
    Ok(parts.join("/"))
}

/// Write the binary `QFW 1` reference for every input.
fn dump_wire_inputs(out: &Option<PathBuf>, inputs: &[Input], stage: dump::WireStage) -> i32 {
    for input in inputs {
        let bytes = match fs::read(&input.path) {
            Ok(bytes) => bytes,
            Err(error) => {
                eprintln!("error: failed to read `{}`: {}", input.relative, error);
                return 3;
            }
        };
        let source = match String::from_utf8(bytes.clone()) {
            Ok(source) => source,
            Err(_) => {
                eprintln!("error: input is not valid UTF-8: `{}`", input.relative);
                return 3;
            }
        };
        let wire = match dump::wire_bytes_for(&source, &bytes, input.interface, stage) {
            Ok(wire) => wire,
            Err(message) => {
                eprintln!("error: {}: {}", input.relative, message);
                return 3;
            }
        };
        match out {
            Some(directory) => {
                if let Err(error) = fs::create_dir_all(directory) {
                    eprintln!(
                        "error: failed to create output directory `{}`: {}",
                        directory.display(),
                        error
                    );
                    return 3;
                }
                let filename = wire_output_filename(&input.relative);
                if let Err(error) = fs::write(directory.join(&filename), &wire) {
                    eprintln!("error: failed to write `{}`: {}", filename, error);
                    return 3;
                }
            }
            None => {
                if let Err(error) = write_stdout_bytes(&wire) {
                    if error.kind() == std::io::ErrorKind::BrokenPipe {
                        return 0;
                    }
                    eprintln!("error: failed to write stdout: {}", error);
                    return 3;
                }
            }
        }
    }
    0
}

fn wire_output_filename(relative: &str) -> String {
    let mut name = String::with_capacity(relative.len() + 5);
    for character in relative.chars() {
        if character == '/' {
            name.push('_');
        } else {
            name.push(character);
        }
    }
    name.push_str(".qfw");
    name
}

fn write_stdout_bytes(bytes: &[u8]) -> std::io::Result<()> {
    let stdout = std::io::stdout();
    let mut handle = stdout.lock();
    handle.write_all(bytes)?;
    handle.flush()
}

fn output_filename(relative: &str) -> String {
    let mut name = String::with_capacity(relative.len() + 6);
    for character in relative.chars() {
        if character == '/' {
            name.push('_');
        } else {
            name.push(character);
        }
    }
    name.push_str(".qlfe");
    name
}

fn write_static(out: &Option<PathBuf>, name: &str, text: &str) -> std::io::Result<()> {
    match out {
        Some(directory) => {
            fs::create_dir_all(directory)?;
            fs::write(directory.join(format!("{}.qlfe", name)), text.as_bytes())
        }
        None => write_stdout(text),
    }
}

fn write_stdout(text: &str) -> std::io::Result<()> {
    let stdout = std::io::stdout();
    let mut handle = stdout.lock();
    handle.write_all(text.as_bytes())?;
    handle.flush()
}

fn usage_error(message: &str) -> i32 {
    eprintln!("error: {}", message);
    eprintln!();
    eprint!("{}", USAGE);
    2
}
