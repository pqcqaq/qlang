mod support;

use std::path::Path;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::{
    TempDir, expect_exit_code, expect_silent_output, ql_command, run_command_capture,
    workspace_root,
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

fn read_text(path: &Path) -> String {
    std::fs::read(path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
        .iter()
        .map(|byte| char::from(*byte))
        .collect()
}

/// A consumer and its dependency each define a first item named `shared`.
///
/// The item index restarts at zero in every module, so a symbol built from the
/// index and the leaf name alone is the same string in both translation units
/// and the link fails with `multiple definition of 'ql_0_shared'`. The emitted
/// symbol must carry the defining module's identity instead.
#[test]
fn run_package_path_keeps_identically_named_symbols_of_two_packages_distinct() {
    if !toolchain_available("`ql run` symbol mangling test") {
        return;
    }

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-run-symbol-mangling");
    let dep_root = temp.path().join("dep");
    let project_root = temp.path().join("app");
    std::fs::create_dir_all(dep_root.join("src")).expect("create dependency source tree");
    std::fs::create_dir_all(project_root.join("src")).expect("create package source tree");

    temp.write(
        "dep/qlang.toml",
        r#"
[package]
name = "dep"
"#,
    );
    temp.write(
        "dep/src/lib.ql",
        "pub fn shared() -> Int {\n    return 1\n}\n\npub fn other() -> Int {\n    return 2\n}\n",
    );
    temp.write(
        "app/qlang.toml",
        r#"
[package]
name = "app"

[dependencies]
dep = "../dep"
"#,
    );
    temp.write(
        "app/src/main.ql",
        "use dep.other as dependency_other\n\nfn shared() -> Int {\n    return 3\n}\n\nfn main() -> Int {\n    return shared() * 13 + dependency_other()\n}\n",
    );

    let consumer_ir = project_root.join("target/ql/debug/main.ll");

    let mut build = ql_command(&workspace_root);
    build.current_dir(temp.path());
    build.args(["build"]).arg(&project_root);
    let build_output = run_command_capture(&mut build, "`ql build` identically named symbols");
    let consumer = read_text(&consumer_ir);
    assert!(
        !consumer.contains("@ql_0_shared"),
        "an emitted symbol must not be built from the item index alone, found `ql_0_shared` in {}",
        consumer_ir.display()
    );
    assert!(
        consumer.contains("define i64 @ql_app__main_"),
        "a consumer symbol must carry its module identity, found none in {}",
        consumer_ir.display()
    );
    assert!(
        consumer.contains("declare i64 @__ql_bridge_dep_other()"),
        "a consumer must still call the dependency through its bridge symbol, found none in {}",
        consumer_ir.display()
    );

    let mut run = ql_command(&workspace_root);
    run.current_dir(temp.path());
    run.args(["run"]).arg(&project_root);
    let output = run_command_capture(&mut run, "`ql run` identically named symbols");
    let (stdout, stderr) = expect_exit_code(
        "project-run-symbol-mangling",
        "package path run with identically named symbols",
        &output,
        41,
    )
    .unwrap_or_else(|error| panic!("{error}\n{}", String::from_utf8_lossy(&build_output.stderr)));
    expect_silent_output(
        "project-run-symbol-mangling",
        "package path run with identically named symbols",
        &stdout,
        &stderr,
    )
    .expect("identically named symbol program should leave stdout/stderr to the program");
}
