mod support;

use std::path::Path;
use std::process::Command;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::{
    TempDir, executable_output_path, expect_exit_code, expect_silent_output, run_command_capture,
    run_ql_build_capture, workspace_root,
};

const OUT_OF_BOUNDS_DIRECT: &str = r#"
fn pick(values: [Int; 3], index: Int) -> Int {
    return values[index]
}

fn main() -> Int {
    let values: [Int; 3] = [10, 20, 30]
    let index: Int = 3
    return pick(values, index)
}
"#;

const IN_BOUNDS_DIRECT: &str = r#"
fn pick(values: [Int; 3], index: Int) -> Int {
    return values[index]
}

fn main() -> Int {
    let values: [Int; 3] = [10, 20, 30]
    let index: Int = 1
    return pick(values, index)
}
"#;

const OUT_OF_BOUNDS_ADDRESS: &str = r#"
fn read_slot(values: [Int; 2], index: Int) -> Int {
    let slot: *const Int = unsafe { &values[index] }
    return unsafe { *slot }
}

fn main() -> Int {
    let values: [Int; 2] = [7, 8]
    let index: Int = 5
    return read_slot(values, index)
}
"#;

/// Exit status of a process that died through `llvm.trap`.
///
/// The trap instruction is `ud2` on x86, so Windows reports the exception
/// code `0xC000001D` (illegal instruction) and a Unix shell reports a
/// signal instead of an exit code.
fn is_trap_exit(status: &std::process::ExitStatus) -> bool {
    if let Some(code) = status.code() {
        return code == -1073741795i32;
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        return status.signal() == Some(4);
    }
    #[cfg(not(unix))]
    false
}

fn toolchain_available(context: &str) -> bool {
    let Ok(_toolchain) = discover_toolchain(&ToolchainOptions::default()) else {
        eprintln!(
            "skipping {context}: no clang-style compiler found via ql-driver toolchain discovery"
        );
        return false;
    };
    true
}

fn build_and_run(
    workspace_root: &Path,
    case_name: &str,
    source: &str,
    expected_out_of_bounds: bool,
) -> Result<(), String> {
    let temp = TempDir::new(&format!("ql-array-bounds-{case_name}"));
    let source_path = temp.write("main.ql", source);
    let output_path = executable_output_path(temp.path(), "artifact");
    let build_output = run_ql_build_capture(
        workspace_root,
        &source_path.to_string_lossy(),
        "exe",
        &output_path,
        &[],
    );
    expect_exit_code(case_name, "build", &build_output, 0)?;

    let mut run_command = Command::new(&output_path);
    run_command.current_dir(workspace_root);
    let run_output = run_command_capture(
        &mut run_command,
        format!("built executable `{}`", output_path.display()),
    );

    if expected_out_of_bounds {
        if is_trap_exit(&run_output.status) {
            return Ok(());
        }
        return Err(format!(
            "[{case_name}] expected an out-of-bounds array index to abort through `llvm.trap`, got {:?}",
            run_output.status,
        ));
    }

    let (run_stdout, run_stderr) =
        expect_exit_code(case_name, "runtime executable", &run_output, 20)?;
    expect_silent_output(case_name, "executable run", &run_stdout, &run_stderr)
}

#[test]
fn runtime_array_index_out_of_bounds_traps() {
    let workspace_root = workspace_root();
    if !toolchain_available("runtime array index bounds trap test") {
        return;
    }

    let mut failures = Vec::new();
    for (case_name, source, expected_out_of_bounds) in [
        ("out_of_bounds_direct", OUT_OF_BOUNDS_DIRECT, true),
        ("out_of_bounds_address", OUT_OF_BOUNDS_ADDRESS, true),
        ("in_bounds_direct", IN_BOUNDS_DIRECT, false),
    ] {
        if let Err(message) =
            build_and_run(&workspace_root, case_name, source, expected_out_of_bounds)
        {
            failures.push(message);
        }
    }

    assert!(
        failures.is_empty(),
        "runtime array index bounds checks:\n\n{}",
        failures.join("\n\n")
    );
}
