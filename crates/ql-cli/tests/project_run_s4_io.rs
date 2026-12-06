//! S4.3 的端到端回归：并发读写示例 `examples/io-async`。
//!
//! 示例依赖 `std.io` 的新 `AsyncFile` 面，所以它必须走项目态（单文件模式
//! import 不了 stdlib），并且 `ql run` 要能通过 `--link-input` 链接 ql-runtime
//! 静态库，把 `qlrt_io_*` 带进可执行文件。这就是 S4.3 的端到端契约：
//! 一个真实程序在 fiber 上并发读/写文件，IOCP reactor（Windows）或同步兜底
//! （其它平台）在背后完成它们。
//!
//! 测试在与 `examples/stdlib-pipeline` 相同的位置原地跑示例：工作目录是仓库
//! 根，示例自己把轨迹写进 gitignored 的 `target/examples/io-async/`，成功时
//! 退出码 `42` 且不打印任何东西。

mod support;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::{
    expect_exit_code, expect_silent_output, ql_command, run_command_capture, workspace_root,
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

#[test]
fn run_committed_io_async_example_end_to_end() {
    if !toolchain_available("`ql run` io-async example test") {
        return;
    }

    let workspace_root = workspace_root();
    let example_root = workspace_root.join("examples/io-async");
    assert!(
        example_root.join("src/main.ql").is_file(),
        "[project-run-s4-io] expected committed example source at `{}`",
        example_root.join("src/main.ql").display()
    );

    // 静态库解析交给测试 support：它用 gnu target 构建，正是 clang/mingw 链接
    // 需要的 ABI。CLI 的自动解析也认识 `--link-input` 已经给了运行时库。
    let Some(staticlib) = support::fiber_runtime_staticlib() else {
        eprintln!("skipping S4.3 io-async example run: ql-runtime staticlib unavailable");
        return;
    };

    // 上一轮的产物会让"这次真的写了"变得不可证，所以先清掉。
    for name in ["alpha.txt", "beta.txt", "gamma.txt"] {
        let _ = std::fs::remove_file(workspace_root.join("target/examples/io-async").join(name));
    }

    let mut command = ql_command(&workspace_root);
    command.current_dir(&workspace_root);
    command
        .args(["run"])
        .arg(&example_root)
        .args(["--link-input"])
        .arg(&staticlib);
    let output = run_command_capture(&mut command, "`ql run` io-async example");
    let (stdout, stderr) = expect_exit_code(
        "project-run-s4-io",
        "committed io-async example run",
        &output,
        42,
    )
    .expect("the committed io-async example should build, run concurrently and exit 42");
    expect_silent_output(
        "project-run-s4-io",
        "committed io-async example run",
        &stdout,
        &stderr,
    )
    .expect("the io-async program prints nothing; the exit code is its whole result channel");

    // 三个文件是三步并发 I/O 的产物，长度钉住每条路径真的走到了。
    // `alpha.txt` 在并发读之后又被句柄面重写成 `ALPHA`（5 字节），
    // 所以 5/9/11 分别是"重写后 alpha"、"beta"、"gamma"。
    for (name, expected) in [
        ("alpha.txt", 5u64),
        ("beta.txt", 9u64),
        ("gamma.txt", 11u64),
    ] {
        let path = workspace_root.join("target/examples/io-async").join(name);
        let metadata = std::fs::metadata(&path)
            .unwrap_or_else(|error| panic!("expected `{}` after the run: {error}", path.display()));
        assert_eq!(
            metadata.len(),
            expected,
            "[project-run-s4-io] `{}` should be {expected} bytes after the run",
            path.display()
        );
    }
}
