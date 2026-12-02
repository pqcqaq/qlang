mod support;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::{
    TempDir, executable_output_path, expect_exit_code, expect_file_exists, expect_silent_output,
    ql_command, run_command_capture, workspace_root,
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

/// `ql build`/`ql run` compile one source string per build target, so a
/// `use <own package>.<item>` of a sibling module had nothing to lower against:
/// it worked under `ql test` (whose package-under-test bridge appends the
/// aliases) and failed under `ql run` with `LLVM IR backend foundation does
/// not support imported value lowering yet`. The package's own modules are now
/// inlined into every build unit of the package, so such an import resolves to
/// an ordinary local declaration.
#[test]
fn run_package_path_lowers_a_same_package_import_of_a_sibling_item() {
    if !toolchain_available("`ql run` same-package import test") {
        return;
    }

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-run-same-package-import");
    let project_root = temp.path().join("app");
    std::fs::create_dir_all(project_root.join("src"))
        .expect("create same-package import source tree");
    temp.write(
        "app/qlang.toml",
        r#"
[package]
name = "app"
"#,
    );
    temp.write(
        "app/src/lib.ql",
        r#"
pub const BASE: Int = 40

pub type Amount = Int

pub struct Pair {
    left: Int,
    right: Int,
}

pub fn pair(left: Int, right: Int) -> Pair {
    return Pair { left: left, right: right }
}

pub fn pair_total(pair: Pair) -> Amount {
    return pair.left + pair.right
}

pub fn answer() -> Int {
    return BASE + 2
}
"#,
    );
    temp.write(
        "app/src/main.ql",
        r#"
use app.{Amount, Pair, answer, pair, pair_total}

fn main() -> Int {
    let item: Pair = pair(1, 1)
    let total: Amount = pair_total(item)
    return answer() - total
}
"#,
    );

    let output_path = executable_output_path(&project_root.join("target/ql/debug"), "main");
    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["run"]).arg(&project_root);
    let output = run_command_capture(&mut command, "`ql run` same-package import");
    let (stdout, stderr) = expect_exit_code(
        "project-run-same-package-import",
        "package path run of a same-package sibling item import",
        &output,
        40,
    )
    .expect("`ql run` should lower a same-package sibling item import");
    expect_silent_output(
        "project-run-same-package-import",
        "package path run of a same-package sibling item import",
        &stdout,
        &stderr,
    )
    .expect("same-package import program should leave stdout/stderr to the program");
    expect_file_exists(
        "project-run-same-package-import",
        &output_path,
        "package executable",
        "package path run of a same-package sibling item import",
    )
    .expect("same-package import program should emit the executable artifact");
}
