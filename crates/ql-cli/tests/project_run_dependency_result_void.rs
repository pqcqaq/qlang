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
