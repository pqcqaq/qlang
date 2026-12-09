//! 集成测试：真正跑一遍 `qlpp` 命令行。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// 自建临时目录（Drop 时删除），避免引入第三方依赖。
struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let unique = format!(
            "qlpp-cli-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        );
        let path = std::env::temp_dir().join(unique);
        fs::create_dir_all(&path).expect("应能创建临时目录");
        TempDir { path }
    }

    fn file(&self, relative: &str, contents: &str) -> PathBuf {
        let path = self.path.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("应能创建临时子目录");
        }
        fs::write(&path, contents).expect("应能写入临时文件");
        path
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn run_qlpp(arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_qlpp"))
        .args(arguments)
        .output()
        .expect("应能启动 qlpp")
}

#[test]
fn prints_preprocessed_text_to_stdout() {
    let temp = TempDir::new("text");
    let main = temp.file(
        "main.ql",
        "#define VALUE 5\nlet answer = VALUE;\n#if 0\nlet hidden = 1;\n#endif\n",
    );
    let output = run_qlpp(&[main.to_str().expect("路径应为 UTF-8")]);
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "\nlet answer = 5;\n\n\n\n"
    );
}

#[test]
fn writes_text_and_sourcemap_with_emit_both_and_include_dirs() {
    let temp = TempDir::new("both");
    temp.file("include/shared.qlh", "let shared = 1;\n");
    let main = temp.file(
        "src/main.ql",
        "#define LOCAL 1\n#include \"shared.qlh\"\nlet local = LOCAL;\n",
    );
    let include = temp.path().join("include");
    let output_path = temp.path().join("out/main.ql");
    let output = run_qlpp(&[
        main.to_str().expect("路径应为 UTF-8"),
        "-I",
        include.to_str().expect("路径应为 UTF-8"),
        "--emit",
        "both",
        "-o",
        output_path.to_str().expect("路径应为 UTF-8"),
    ]);
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let text = fs::read_to_string(&output_path).expect("应写出预处理文本");
    assert_eq!(text, "\n\nlet shared = 1;\nlet local = 1;\n");

    let sourcemap =
        fs::read_to_string(temp.path().join("out/main.ql.map")).expect("应写出 sidecar 源映射");
    assert!(sourcemap.contains("\"version\": 1"), "{sourcemap}");
    assert!(sourcemap.contains("\"generatedLine\": 4"), "{sourcemap}");
    // 入口文件显示路径相对于进程 cwd，这里只校验后缀，避免依赖 cwd。
    assert!(sourcemap.contains("src/main.ql\""), "{sourcemap}");
    assert!(sourcemap.contains("shared.qlh"), "{sourcemap}");
}

#[test]
fn reports_diagnostics_with_nonzero_exit_code() {
    let temp = TempDir::new("error");
    let main = temp.file("main.ql", "#error \"平台不受支持\"\n");
    let output = run_qlpp(&[main.to_str().expect("路径应为 UTF-8")]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("main.ql:1:2: 错误："), "{stderr}");
    assert!(stderr.contains("平台不受支持"), "{stderr}");
    assert!(output.stdout.is_empty(), "失败时不应输出预处理结果");
}

#[test]
fn rejects_missing_include_with_file_and_line() {
    let temp = TempDir::new("missing-include");
    let main = temp.file("main.ql", "let a = 1;\n#include \"nope.qlh\"\n");
    let output = run_qlpp(&[main.to_str().expect("路径应为 UTF-8")]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    // 找不到头文件的列指向 directive 起点（`#`，第 1 列），不是路径字面量的引号处。
    assert!(stderr.contains("main.ql:2:1: 错误："), "{stderr}");
    assert!(stderr.contains("找不到头文件"), "{stderr}");
}

#[test]
fn usage_errors_exit_with_code_two() {
    let output = run_qlpp(&[]);
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("用法：qlpp"));
}
