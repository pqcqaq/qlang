//! 跨包（`.qi` 接口）的长度泛型：依赖包里声明 `[T; N]` 的函数在消费者包里
//! 直接可用，长度参数由调用点的具体数组绑定；反过来，依赖包给数组挂的
//! `extend` 方法目前跨不过 C ABI 桥（每个长度的 ABI 都不同，依赖包无法为
//! 未知的消费者实例化生成 `extern "c"` wrapper），消费者必须看到明确的前端
//! 诊断，而不是 ICE 或者后端报错。

mod support;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::project_run_dependencies::{
    expect_dependency_run_project_exits, write_dependency_run_project,
};
use support::{
    expect_exit_code, expect_stderr_contains, ql_command, run_command_capture,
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

/// 依赖包的 `.qi` 里带长度泛型签名（`head[N]([Int; N])`、`tail_first[N]([Int; N])`），
/// 消费者用具体长度调用时长度在消费者侧绑定并实例化。
#[test]
fn run_package_path_binds_dependency_length_generics_from_concrete_arrays() {
    if !toolchain_available("`ql run` dependency length generic function test") {
        return;
    }

    let fixture = write_dependency_run_project(
        "ql-project-run-dependency-length-generic-function",
        r#"
pub fn head[N](values: [Int; N]) -> Int {
    return values[0]
}

pub fn tail_first[N](values: [Int; N]) -> Int {
    return values[N - 1]
}
"#,
        r#"
use dep.head as head
use dep.tail_first as tail_first

fn main() -> Int {
    let values: [Int; 3] = [7, 8, 9]
    return head(values) + tail_first(values)
}
"#,
    );
    expect_dependency_run_project_exits(
        "project-run-dependency-length-generic-function",
        "package path run with dependency length generic functions",
        "`ql run` dependency length generic function",
        &fixture,
        16,
    );
}

/// 依赖包里的 `extend [Int; N] { pub fn head ... }` 不能跨包转发：桥只转发
/// 名字确定的 builtin 目标（`extend String` 之类），数组目标的 ABI 依赖长度。
/// 消费者调用时必须得到“没有这个成员”的清晰诊断。
#[test]
fn run_package_path_reports_unbridged_dependency_array_extend_method() {
    if !toolchain_available("`ql run` dependency array extend method limitation test") {
        return;
    }

    let fixture = write_dependency_run_project(
        "ql-project-run-dependency-array-extend-method",
        r#"
extend [Int; N] {
    pub fn head(self) -> Int {
        return self[0]
    }
}
"#,
        r#"
fn main() -> Int {
    let values: [Int; 3] = [7, 8, 9]
    return values.head()
}
"#,
    );

    let mut command = ql_command(&workspace_root());
    command.current_dir(fixture.temp.path());
    command.args(["run"]).arg(&fixture.project_root);
    let output = run_command_capture(
        &mut command,
        "`ql run` dependency array extend method limitation",
    );
    let (stdout, stderr) = expect_exit_code(
        "project-run-dependency-array-extend-method",
        "package path run with a dependency's array extend method",
        &output,
        1,
    )
    .expect("the unbridged array extend method should fail the build");
    assert!(
        stdout.is_empty(),
        "the failing build should not print to stdout: {stdout:?}"
    );
    expect_stderr_contains(
        "project-run-dependency-array-extend-method",
        "package path run with a dependency's array extend method",
        &stderr,
        "unknown member `head` on type `[Int; 3]`",
    )
    .expect("the consumer should see a front-end unknown-member diagnostic, not a backend error");
}
