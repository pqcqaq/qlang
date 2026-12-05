//! S1.5:`go`/`scope` 的包级 `.qi` 接口生成冒烟测试。
//!
//! 显式 `Task[T]` 类型语法和 `.qi` 里的并发标记属于 S2;S1.5 的要求只是
//! 含并发语法的包在 `ql project emit-interface` 下不崩溃,写出的接口仍然
//! 是 v1 格式的合法文本。

mod support;

use std::fs;
use std::path::PathBuf;

use support::{
    TempDir, expect_file_exists, expect_stderr_not_contains, expect_success, ql_command,
    read_normalized_file, run_command_capture,
};

fn find_interface_files(root: &std::path::Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        let Ok(entries) = fs::read_dir(&directory) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|extension| extension == "qi") {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

#[test]
fn fiber_concurrency_package_interface_is_emitted_without_crashing() {
    let temp = TempDir::new("ql-fiber-interface");
    temp.write(
        "qlang.toml",
        "[package]\nname = \"tests.fiber_interface\"\n\n[[bin]]\npath = \"src/main.ql\"\n",
    );
    temp.write(
        "src/main.ql",
        r#"fn compute(value: Int) -> Int {
    return value + 1
}

fn main() -> Int {
    let handle = go compute(41)
    let scoped = scope {
        go compute(7);
        5
    }
    return handle.join() + scoped
}
"#,
    );

    let mut command = ql_command(temp.path());
    command.args(["project", "emit-interface"]).arg(temp.path());
    let output = run_command_capture(
        &mut command,
        "`ql project emit-interface` on a fiber concurrency package",
    );
    expect_success(
        "fiber-interface-package",
        "`ql project emit-interface`",
        &output,
    )
    .expect("`ql project emit-interface` should succeed for a fiber package");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("wrote interface:"),
        "expected emit-interface to report the written file, got: {stdout}"
    );
    expect_stderr_not_contains(
        "fiber-interface-package",
        "`ql project emit-interface`",
        &String::from_utf8_lossy(&output.stderr),
        "not implemented",
    )
    .expect("fiber interface emission should not report deferred lowering");

    let interfaces = find_interface_files(temp.path());
    assert_eq!(
        interfaces.len(),
        1,
        "expected exactly one interface file, got: {interfaces:?}"
    );
    let interface_path = &interfaces[0];
    expect_file_exists(
        "fiber-interface-package",
        interface_path,
        "fiber package interface file",
        "`ql project emit-interface`",
    )
    .expect("fiber package interface file should exist");
    assert_eq!(
        interface_path.file_name().and_then(|name| name.to_str()),
        Some("tests.fiber_interface.qi"),
        "interface file should be named after the package"
    );

    let interface = read_normalized_file(interface_path, "fiber package interface file");
    assert!(
        interface.starts_with("// qlang interface v1"),
        "expected the v1 interface header, got:\n{interface}"
    );
    assert!(
        interface.contains("// package: tests.fiber_interface"),
        "expected the package header, got:\n{interface}"
    );
    assert!(
        !interface.contains("fn main"),
        "private entry points should not leak into the interface:\n{interface}"
    );
}
