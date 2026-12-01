mod support;

use std::path::Path;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::{
    TempDir, expect_exit_code, expect_file_exists, expect_silent_output, ql_command,
    run_command_capture, static_library_output_path, workspace_root,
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

/// A consumer that reaches one dependency symbol through two different import
/// paths must not link two copies of the same bridge forwarder.
///
/// `helper.twice` is imported directly by the consumer and indirectly by `dep`,
/// so both packages need a callable binding for it. Only the exporting package
/// may define a link symbol for it; a per-importer forwarder would be emitted
/// into both the dependency library and the consumer object under one name and
/// the linker would report `multiple definition` of it.
#[test]
fn run_package_path_keeps_one_bridge_definition_for_a_shared_dependency_symbol() {
    if !toolchain_available("`ql run` shared dependency symbol bridge link test") {
        return;
    }

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-run-bridge-link-duplicates");
    let helper_root = temp.path().join("helper");
    let dep_root = temp.path().join("dep");
    let project_root = temp.path().join("app");
    std::fs::create_dir_all(helper_root.join("src")).expect("create helper source tree");
    std::fs::create_dir_all(dep_root.join("src")).expect("create dependency source tree");
    std::fs::create_dir_all(project_root.join("src")).expect("create package source tree");

    temp.write(
        "helper/qlang.toml",
        r#"
[package]
name = "helper"
"#,
    );
    temp.write(
        "helper/src/lib.ql",
        "pub fn twice(value: Int) -> Int {\n    return value * 2\n}\n",
    );
    temp.write(
        "dep/qlang.toml",
        r#"
[package]
name = "dep"

[dependencies]
helper = "../helper"
"#,
    );
    temp.write(
        "dep/src/lib.ql",
        "use helper.twice as twice\n\npub fn grow(value: Int) -> Int {\n    return twice(value) + 1\n}\n",
    );
    temp.write(
        "app/qlang.toml",
        r#"
[package]
name = "app"

[dependencies]
dep = "../dep"
helper = "../helper"
"#,
    );
    temp.write(
        "app/src/main.ql",
        "use dep.grow as grow\nuse helper.twice as twice\n\nfn main() -> Int {\n    let doubled: (Int) -> Int = twice\n    return grow(3) + doubled(18)\n}\n",
    );

    let helper_output = static_library_output_path(&helper_root.join("target/ql/debug"), "lib");
    let dep_output = static_library_output_path(&dep_root.join("target/ql/debug"), "lib");
    let executable_output = project_root.join("target/ql/debug/main.exe");

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["run"]).arg(&project_root);
    let output = run_command_capture(
        &mut command,
        "`ql run` shared dependency symbol bridge link",
    );
    let (stdout, stderr) = expect_exit_code(
        "project-run-bridge-link-duplicates",
        "package path run with a shared dependency symbol",
        &output,
        43,
    )
    .expect("a shared dependency symbol must bridge without a duplicate bridge definition");
    expect_silent_output(
        "project-run-bridge-link-duplicates",
        "package path run with a shared dependency symbol",
        &stdout,
        &stderr,
    )
    .expect("shared dependency symbol program should leave stdout/stderr to the program");
    expect_file_exists(
        "project-run-bridge-link-duplicates",
        &helper_output,
        "transitive helper package artifact",
        "package path run with a shared dependency symbol",
    )
    .expect("shared dependency symbol program should build the helper package artifact");
    expect_file_exists(
        "project-run-bridge-link-duplicates",
        &dep_output,
        "dependency package artifact",
        "package path run with a shared dependency symbol",
    )
    .expect("shared dependency symbol program should build the dependency package artifact");
    expect_file_exists(
        "project-run-bridge-link-duplicates",
        &executable_output,
        "package executable",
        "package path run with a shared dependency symbol",
    )
    .expect("shared dependency symbol program should emit the executable artifact");
}

/// A dependency built as a library must not export a per-importer bridge
/// forwarder: it only declares the exporting package's `__ql_bridge_` symbol.
#[test]
fn build_package_path_keeps_dependency_forwarders_out_of_the_library() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-build-bridge-link-duplicates");
    let helper_root = temp.path().join("helper");
    let dep_root = temp.path().join("dep");
    let project_root = temp.path().join("app");
    std::fs::create_dir_all(helper_root.join("src")).expect("create helper source tree");
    std::fs::create_dir_all(dep_root.join("src")).expect("create dependency source tree");
    std::fs::create_dir_all(project_root.join("src")).expect("create package source tree");

    temp.write(
        "helper/qlang.toml",
        r#"
[package]
name = "helper"
"#,
    );
    temp.write(
        "helper/src/lib.ql",
        "pub fn twice(value: Int) -> Int {\n    return value * 2\n}\n",
    );
    temp.write(
        "dep/qlang.toml",
        r#"
[package]
name = "dep"

[dependencies]
helper = "../helper"
"#,
    );
    temp.write(
        "dep/src/lib.ql",
        "use helper.twice as twice\n\npub fn grow(value: Int) -> Int {\n    return twice(value) + 1\n}\n",
    );
    temp.write(
        "app/qlang.toml",
        r#"
[package]
name = "app"

[dependencies]
dep = "../dep"
helper = "../helper"
"#,
    );
    temp.write(
        "app/src/main.ql",
        "use dep.grow as grow\nuse helper.twice as twice\n\nfn main() -> Int {\n    let doubled: (Int) -> Int = twice\n    return grow(3) + doubled(18)\n}\n",
    );

    let dep_output = static_library_output_path(&dep_root.join("target/ql/debug"), "lib");
    let consumer_ir = project_root.join("target/ql/debug/main.ll");

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["build"]).arg(&project_root);
    let output = run_command_capture(
        &mut command,
        "`ql build` shared dependency symbol bridge link",
    );
    expect_file_exists(
        "project-build-bridge-link-duplicates",
        &dep_output,
        "dependency package artifact",
        "package path build with a shared dependency symbol",
    )
    .unwrap_or_else(|error| panic!("{error}\n{}", String::from_utf8_lossy(&output.stderr)));
    expect_file_exists(
        "project-build-bridge-link-duplicates",
        &consumer_ir,
        "consumer llvm-ir artifact",
        "package path build with a shared dependency symbol",
    )
    .unwrap_or_else(|error| panic!("{error}\n{}", String::from_utf8_lossy(&output.stderr)));

    let library = read_text(&dep_output);
    assert!(
        !library.contains("__ql_bridge_local_"),
        "a dependency library must not export a bridge forwarder, found one in {}",
        dep_output.display()
    );
    assert!(
        library.contains("__ql_bridge_helper_twice"),
        "a dependency library must export the bridged symbol from its own source, found none in {}",
        dep_output.display()
    );

    let consumer = read_text(&consumer_ir);
    assert!(
        !consumer.contains("__ql_bridge_local_"),
        "a consumer must reference the dependency bridge symbol instead of defining a forwarder, found one in {}",
        consumer_ir.display()
    );
    assert!(
        consumer.contains("declare i64 @__ql_bridge_helper_twice(i64)"),
        "a consumer must declare the dependency bridge symbol it calls, found none in {}",
        consumer_ir.display()
    );
}
