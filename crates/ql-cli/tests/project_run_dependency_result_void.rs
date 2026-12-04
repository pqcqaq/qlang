mod support;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::{
    TempDir, executable_output_path, expect_exit_code, expect_file_exists, expect_silent_output,
    ql_command, run_command_capture, static_library_output_path, workspace_root,
};

fn toolchain_available(context: &str) -> bool {
    let Ok(_toolchain) = discover_toolchain(&ToolchainOptions::default()) else {
        eprintln!(
            "skipping {context}: no clang-style compiler found via ql-driver toolchain discovery"
        );
        return false;
    };
    true
}

/// A dependency may export a function returning `Result[Void, E]`: a `Void`
/// payload is the zero-sized payload a variant with no fields already has, so the
/// enum's layout, its `Ok(())` literal and the consumer's `match` on it all
/// cross the package boundary like any other enum.
#[test]
fn run_package_path_supports_a_dependency_exporting_a_void_payload_result() {
    if !toolchain_available("`ql run` dependency `Result[Void, E]` test") {
        return;
    }

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-run-dependency-result-void");
    let dep_root = temp.path().join("results");
    let project_root = temp.path().join("app");
    std::fs::create_dir_all(dep_root.join("src"))
        .expect("create dependency source tree for the `Result[Void, E]` test");
    std::fs::create_dir_all(project_root.join("src"))
        .expect("create app source tree for the `Result[Void, E]` test");

    temp.write(
        "results/qlang.toml",
        r#"
[package]
name = "results"
"#,
    );
    temp.write(
        "results/src/lib.ql",
        r#"
pub enum Result[V, E] {
    Ok(V),
    Err(E),
}

pub fn run() -> Result[Void, Int] {
    return Result.Ok(())
}

fn fail() -> Result[Void, Int] {
    return Result.Err(7)
}

/// Keeps an `Err` instantiation inside this package: the variant's `Int` payload
/// is lowered here, so the consumer's own lowering covers the `Ok` side only.
pub fn demo() -> Int {
    return match fail() {
        Result.Ok(unit) => 0,
        Result.Err(reason) => reason,
    }
}
"#,
    );
    temp.write(
        "app/qlang.toml",
        r#"
[package]
name = "app"

[dependencies]
results = "../results"
"#,
    );
    temp.write(
        "app/src/main.ql",
        r#"
use results.run as run
use results.demo as demo
use results.Result as Result

fn main() -> Int {
    let first: Result[Void, Int] = run()
    let code: Int = match first {
        Result.Ok(unit) => 35,
        Result.Err(reason) => reason,
    }
    if demo() != 7 {
        return 1
    }
    return code + demo()
}
"#,
    );

    let dep_output = static_library_output_path(&dep_root.join("target/ql/debug"), "lib");
    let interface_output = dep_root.join("results.qi");
    let executable_output = executable_output_path(&project_root.join("target/ql/debug"), "main");

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["run"]).arg(&project_root);
    let output = run_command_capture(&mut command, "`ql run` dependency `Result[Void, E]`");
    let (stdout, stderr) = expect_exit_code(
        "project-run-dependency-result-void",
        "package path run matching on a dependency's `Result[Void, Int]`",
        &output,
        42,
    )
    .expect("a dependency exporting `Result[Void, Int]` should be callable and matchable");
    expect_silent_output(
        "project-run-dependency-result-void",
        "package path run matching on a dependency's `Result[Void, Int]`",
        &stdout,
        &stderr,
    )
    .expect("the `Result[Void, E]` program should leave stdout/stderr to the program");
    expect_file_exists(
        "project-run-dependency-result-void",
        &interface_output,
        "synced dependency interface",
        "package path run matching on a dependency's `Result[Void, Int]`",
    )
    .expect("the `Result[Void, E]` program should emit the dependency interface");
    expect_file_exists(
        "project-run-dependency-result-void",
        &dep_output,
        "dependency package artifact",
        "package path run matching on a dependency's `Result[Void, Int]`",
    )
    .expect("the `Result[Void, E]` program should build the dependency package artifact");
    expect_file_exists(
        "project-run-dependency-result-void",
        &executable_output,
        "package executable",
        "package path run matching on a dependency's `Result[Void, Int]`",
    )
    .expect("the `Result[Void, E]` program should emit the executable artifact");
}

/// A dependency may export `std.io`'s `remove_file`-shaped answer — a
/// `Result[Void, IoError]` — and the consumer may match both arms on it.
///
/// This is the shape the standard library itself now uses for the four actions
/// that only have something to say on failure (`remove_file` / `rename_file` /
/// `create_dir` / `remove_dir`): the `Ok` arm carries `()`, the `Err` arm
/// carries the *exporting* package's error enum. A consumer that names that
/// enum across the boundary is the case a same-package test cannot reach, so the
/// fixture keeps the two halves in separate packages: `dep` returns
/// `remove_file`'s value unchanged, `app` matches `Ok` against a passing file
/// and `Err` against a second removal of the now-absent file. The two arms are
/// summed to `42`, so a run that took the wrong arm on either call is not 42.
#[test]
fn run_package_path_matches_a_dependency_re_exporting_the_void_payload_result() {
    if !toolchain_available("`ql run` dependency re-exporting `Result[Void, IoError]` test") {
        return;
    }

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-run-dependency-result-void-std-io");
    let dep_root = temp.path().join("dep");
    let project_root = temp.path().join("app");
    std::fs::create_dir_all(dep_root.join("src"))
        .expect("create dependency source tree for the `std.io` `Result[Void, IoError]` test");
    std::fs::create_dir_all(project_root.join("src"))
        .expect("create app source tree for the `std.io` `Result[Void, IoError]` test");
    let io_path = workspace_root.join("stdlib/packages/io");
    let result_path = workspace_root.join("stdlib/packages/result");

    temp.write(
        "dep/qlang.toml",
        &format!(
            "[package]\nname = \"dep\"\n\n[dependencies]\n\"std.io\" = \"{}\"\n\"std.result\" = \"{}\"\n",
            io_path.display().to_string().replace('\\', "/"),
            result_path.display().to_string().replace('\\', "/")
        ),
    );
    temp.write(
        "dep/src/lib.ql",
        "\
use std.io.IoError as IoError
use std.io.remove_file as remove_file
use std.io.write_file as write_file
use std.result.Result as Result

/// Writes `text` and answers the byte count, or `-1` when nothing was written.
pub fn put(path: String, text: String) -> Int {
    let stored: Result[Int, IoError] = write_file(path, text)
    return match stored {
        Result.Ok(count) => count,
        Result.Err(reason) => 0 - 1,
    }
}

/// `remove_file` answers `Result[Void, IoError]`; this hands that shape
/// straight across the package boundary.
pub fn clean_up(path: String) -> Result[Void, IoError] {
    return remove_file(path)
}
",
    );
    temp.write(
        "app/qlang.toml",
        &format!(
            "[package]\nname = \"app\"\n\n[dependencies]\ndep = \"../dep\"\n\"std.io\" = \"{}\"\n\"std.result\" = \"{}\"\n",
            io_path.display().to_string().replace('\\', "/"),
            result_path.display().to_string().replace('\\', "/")
        ),
    );
    temp.write(
        "app/src/main.ql",
        "\
use dep.clean_up as clean_up
use dep.put as put
use std.io.IoError as IoError
use std.result.Result as Result

fn main() -> Int {
    let written: Int = put(\"scratch.txt\", \"scratch\")
    if written != 7 {
        return 1
    }
    let first: Result[Void, IoError] = clean_up(\"scratch.txt\")
    let matched: Int = match first {
        Result.Ok(unit) => 40,
        Result.Err(reason) => 0,
    }
    let again: Result[Void, IoError] = clean_up(\"scratch.txt\")
    let second: Int = match again {
        Result.Ok(unit) => 0,
        Result.Err(reason) => 2,
    }
    return matched + second
}
",
    );

    let dep_output = static_library_output_path(&dep_root.join("target/ql/debug"), "lib");
    let interface_output = dep_root.join("dep.qi");
    let executable_output = executable_output_path(&project_root.join("target/ql/debug"), "main");

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["run"]).arg(&project_root);
    let output = run_command_capture(
        &mut command,
        "`ql run` dependency re-exporting `Result[Void, IoError]`",
    );
    let (stdout, stderr) = expect_exit_code(
        "project-run-dependency-result-void-std-io",
        "package path run matching on a dependency's `Result[Void, IoError]`",
        &output,
        42,
    )
    .expect(
        "a dependency re-exporting `remove_file`'s `Result[Void, IoError]` should be matchable",
    );
    expect_silent_output(
        "project-run-dependency-result-void-std-io",
        "package path run matching on a dependency's `Result[Void, IoError]`",
        &stdout,
        &stderr,
    )
    .expect("the `Result[Void, IoError]` program should leave stdout/stderr to the program");
    expect_file_exists(
        "project-run-dependency-result-void-std-io",
        &interface_output,
        "synced dependency interface",
        "package path run matching on a dependency's `Result[Void, IoError]`",
    )
    .expect("the `Result[Void, IoError]` program should emit the dependency interface");
    expect_file_exists(
        "project-run-dependency-result-void-std-io",
        &dep_output,
        "dependency package artifact",
        "package path run matching on a dependency's `Result[Void, IoError]`",
    )
    .expect("the `Result[Void, IoError]` program should build the dependency package artifact");
    expect_file_exists(
        "project-run-dependency-result-void-std-io",
        &executable_output,
        "package executable",
        "package path run matching on a dependency's `Result[Void, IoError]`",
    )
    .expect("the `Result[Void, IoError]` program should emit the executable artifact");
}
