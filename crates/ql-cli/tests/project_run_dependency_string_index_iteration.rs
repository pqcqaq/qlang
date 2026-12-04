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

/// `String` indexing and iteration are language-level facts about the builtin
/// type, so a dependency may index and iterate a `String` parameter it received
/// from its consumer. Nothing about either operation is package-local: the
/// dependency's function is specialized into the consumer's executable like any
/// other, and the byte it reads or yields is an `Int` on both sides.
#[test]
fn run_package_path_indexes_and_iterates_a_string_across_the_boundary() {
    if !toolchain_available("`ql run` dependency `String` indexing and iteration test") {
        return;
    }

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-run-string-index-iteration");
    let dep_root = temp.path().join("texts");
    let project_root = temp.path().join("app");
    std::fs::create_dir_all(dep_root.join("src"))
        .expect("create dependency source tree for the `String` indexing test");
    std::fs::create_dir_all(project_root.join("src"))
        .expect("create app source tree for the `String` indexing test");

    temp.write(
        "texts/qlang.toml",
        r#"
[package]
name = "texts"
"#,
    );
    temp.write(
        "texts/src/lib.ql",
        r#"
pub fn first_byte(text: String) -> Int {
    return text[0]
}

pub fn sum_bytes(text: String) -> Int {
    var total = 0
    for byte in text {
        total = total + byte
    }
    return total
}
"#,
    );
    temp.write(
        "app/qlang.toml",
        r#"
[package]
name = "app"

[dependencies]
texts = "../texts"
"#,
    );
    // `first_byte("hello")` is `h` = 104 and `sum_bytes("abc")` is
    // 97 + 98 + 99 = 294, so `294 - 104 - 148` is 42.
    temp.write(
        "app/src/main.ql",
        r#"
use texts.first_byte as first_byte
use texts.sum_bytes as sum_bytes

fn main() -> Int {
    let head = first_byte("hello")
    let total = sum_bytes("abc")
    return total - head - 148
}
"#,
    );

    let dep_output = static_library_output_path(&dep_root.join("target/ql/debug"), "lib");
    let interface_output = dep_root.join("texts.qi");
    let executable_output = executable_output_path(&project_root.join("target/ql/debug"), "main");

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["run"]).arg(&project_root);
    let output = run_command_capture(&mut command, "`ql run` dependency `String` indexing");
    let (stdout, stderr) = expect_exit_code(
        "project-run-dependency-string-index-iteration",
        "package path run calling a dependency function that indexes and iterates its `String` parameter",
        &output,
        42,
    )
    .expect("a dependency should be able to index and iterate a `String` parameter");
    expect_silent_output(
        "project-run-dependency-string-index-iteration",
        "package path run calling a dependency function that indexes and iterates its `String` parameter",
        &stdout,
        &stderr,
    )
    .expect("the `String` indexing program should leave stdout/stderr to the program");
    expect_file_exists(
        "project-run-dependency-string-index-iteration",
        &interface_output,
        "synced dependency interface",
        "package path run calling a dependency function that indexes and iterates its `String` parameter",
    )
    .expect("the `String` indexing program should emit the dependency interface");
    expect_file_exists(
        "project-run-dependency-string-index-iteration",
        &dep_output,
        "dependency package artifact",
        "package path run calling a dependency function that indexes and iterates its `String` parameter",
    )
    .expect("the `String` indexing program should build the dependency package artifact");
    expect_file_exists(
        "project-run-dependency-string-index-iteration",
        &executable_output,
        "package executable",
        "package path run calling a dependency function that indexes and iterates its `String` parameter",
    )
    .expect("the `String` indexing program should emit the executable artifact");
}
