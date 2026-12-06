//! M4.2a 算术操作符协议在真实工程里的端到端回归。
//!
//! `ramdon_tests/executable_examples/132/133_*.ql` 钉的是单文件例子，这一层钉的
//! 是**包内多文件的真实调用**：`lib.ql` 里 `extend Point` 声明的 `op_add` 在
//! `main.ql` 里通过 `a + b` 使用，要求方法解析走完整条包内路径（不是单文件的
//! 宽松模式）。`ql check` 与 `ql run` 双跑：check 必须安静通过（说明协议在
//! 类型检查阶段就决议成方法调用），run 用退出码证明 MIR/codegen 真的调了那个
//! 方法，而不是把结构体当整数算。
//!
//! 用一个不依赖标准库的包，避免测试把工具链之外的因素卷进来。

mod support;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::{
    TempDir, expect_exit_code, expect_silent_output, expect_stdout_contains_all, ql_command,
    run_command_capture, workspace_root,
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

/// `Point` 的五个 op_* 方法放在 `lib.ql`，`main.ql` 里逐条使用并做断言。
const LIB_SOURCE: &str = r#"
// 同包用户类型的算术操作符协议：`Point + Point` 会解析到这里的 `op_add`。
pub struct Point { x: Int, y: Int }

extend Point {
    pub fn op_add(self, other: Point) -> Point {
        return Point { x: self.x + other.x, y: self.y + other.y }
    }

    pub fn op_sub(&self, other: Point) -> Point {
        return Point { x: self.x - other.x, y: self.y - other.y }
    }

    pub fn op_mul(self, other: Point) -> Point {
        return Point { x: self.x * other.x, y: self.y * other.y }
    }

    pub fn op_div(self, other: Point) -> Point {
        return Point { x: self.x / other.x, y: self.y / other.y }
    }

    pub fn op_rem(self, other: Point) -> Point {
        return Point { x: self.x % other.x, y: self.y % other.y }
    }
}
"#;

const MAIN_SOURCE: &str = r#"
use app.Point

fn total(point: Point) -> Int {
    return point.x + point.y
}

fn main() -> Int {
    let a = Point { x: 12, y: 6 }
    let b = Point { x: 4, y: 3 }
    let sum = a + b
    if total(sum) != 25 {
        return 1
    }
    let left = Point { x: 12, y: 6 }
    let right = Point { x: 4, y: 3 }
    let difference = left - right
    if difference.x != 8 {
        return 2
    }
    if difference.y != 3 {
        return 3
    }
    if left.x != 12 {
        return 4
    }
    let m = Point { x: 2, y: 3 }
    let factor = Point { x: 4, y: 5 }
    let product = m * factor
    if product.x != 8 {
        return 5
    }
    if product.y != 15 {
        return 6
    }
    let dividend = Point { x: 17, y: 9 }
    let divisor = Point { x: 5, y: 4 }
    let quotient = dividend / divisor
    let remainder = quotient % divisor
    if remainder.x != 3 {
        return 7
    }
    if remainder.y != 2 {
        return 8
    }
    return 42
}
"#;

fn write_operator_package() -> TempDir {
    let temp = TempDir::new("ql-project-operator-protocol");
    let project_root = temp.path().join("app");
    std::fs::create_dir_all(project_root.join("src")).expect("create package source tree");
    temp.write(
        "app/qlang.toml",
        r#"# 最简包声明。
[package]
name = "app"
"#,
    );
    temp.write("app/src/lib.ql", LIB_SOURCE);
    temp.write("app/src/main.ql", MAIN_SOURCE);
    temp
}

#[test]
fn project_check_then_run_resolves_the_operator_protocol_across_files() {
    if !toolchain_available("project operator protocol check/run test") {
        return;
    }

    let workspace_root = workspace_root();
    let temp = write_operator_package();
    let project_root = temp.path().join("app");

    // 第一步 `ql check`：包内多文件都要在 package 语境里通过类型检查。
    let mut check = ql_command(&workspace_root);
    check.arg("check").arg(&project_root);
    let output = run_command_capture(&mut check, "`ql check` operator protocol package");
    let (stdout, stderr) = support::expect_success(
        "operator-protocol-project",
        "`ql check` operator protocol package",
        &output,
    )
    .expect("operator protocol package should pass `ql check`");
    expect_stdout_contains_all(
        "operator-protocol-project",
        &stdout,
        &["ok:", "lib.ql", "main.ql"],
    )
    .expect("both package files should be reported as checked");
    assert!(
        stderr.is_empty(),
        "a protocol-using package should not report diagnostics, got: {stderr}"
    );

    // 第二步 `ql run`：退出码 42 说明每个 `a OP b` 都真的调到了对应方法。
    let mut run = ql_command(&workspace_root);
    run.args(["run"]).arg(&project_root);
    let output = run_command_capture(&mut run, "`ql run` operator protocol package");
    let (stdout, stderr) = expect_exit_code(
        "operator-protocol-project",
        "`ql run` operator protocol package",
        &output,
        42,
    )
    .expect("operator protocol package should run and exit 42");
    expect_silent_output(
        "operator-protocol-project",
        "`ql run` operator protocol package",
        &stdout,
        &stderr,
    )
    .expect("operator protocol package should stay silent");
}
