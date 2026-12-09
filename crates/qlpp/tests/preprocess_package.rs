//! 集成测试：包级预处理（`qlang.toml` + 包根 + `#ifdef`/`#include`）。
//!
//! 这里只测 `qlpp` 的库 API（编译器侧怎么接见 `crates/ql-cli/tests/
//! build_preprocess_pipeline.rs`）。夹具是磁盘上的真实包，不用 mock：
//! - 包根相对 `#include`：头文件里的平台宏按目标平台分支展开；
//! - 展开后行数与源映射 1:1，编译器诊断可以回到头的行；
//! - 预处理错误（找不到头文件）失败并用源文件行列定位。

use std::fs;
use std::path::{Path, PathBuf};

use qlpp::{Options, Platform};

/// 自建临时目录（Drop 时删除），qlpp 没有 dev-dependencies。
struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let unique = format!(
            "qlpp-preprocess-package-{tag}-{}-{}",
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

    fn write(&self, relative: &str, contents: &str) -> PathBuf {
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

/// 宿主平台对应的夹具分支值，保证测试在 Windows/Linux/macOS 都能过。
fn expected_host_branch() -> i32 {
    match Platform::host() {
        Platform::Windows => 1,
        Platform::Linux => 2,
        Platform::MacOs => 3,
        Platform::Bare => 4,
    }
}

#[test]
fn package_include_expands_platform_ifdef() {
    let temp = TempDir::new("platform");
    temp.write(
        "include/platform.qlh",
        "#if defined(QLANG_PLATFORM_WINDOWS)\nlet platform = 1;\n\
         #elif defined(QLANG_PLATFORM_LINUX)\nlet platform = 2;\n\
         #elif defined(QLANG_PLATFORM_MACOS)\nlet platform = 3;\n\
         #else\nlet platform = 4;\n#endif\n",
    );
    let main = temp.write(
        "main.ql",
        "#include \"include/platform.qlh\"\n\nfn main() -> Int {\n    return platform\n}\n",
    );

    let options = Options::default().with_include_dir(temp.path());
    let preprocessed = qlpp::preprocess_file(&main, &options).expect("包内相对 include 应能展开");

    assert!(
        preprocessed
            .text
            .contains(&format!("let platform = {};", expected_host_branch())),
        "平台宏分支应按宿主平台展开，实际输出：\n{}",
        preprocessed.text
    );
    assert!(
        !preprocessed.text.contains("#include"),
        "预处理结果不应残留 #include 指令"
    );

    // 头文件里展开出来的行必须能映射回头文件本身，供编译器诊断回查。
    let head_line = preprocessed
        .text
        .lines()
        .position(|line| line.contains("let platform"))
        .map(|index| index + 1)
        .expect("展开结果里应有越台分支");
    let (origin_file, origin_line) = preprocessed
        .origin_of(head_line)
        .expect("头文件展开行必须有源映射");
    assert!(
        origin_file.ends_with("platform.qlh"),
        "源映射应指回头文件，得到 {origin_file}:{origin_line}"
    );
    assert!(origin_line >= 1, "源映射行号应为 1 基");
}

#[test]
fn missing_include_fails_with_source_location() {
    let temp = TempDir::new("missing");
    let main = temp.write(
        "main.ql",
        "fn main() -> Int {\n    return 0\n}\n#include \"nope.qlh\"\n",
    );

    let diagnostics =
        qlpp::preprocess_file(&main, &Options::default()).expect_err("缺失头文件必须报错");
    assert!(!diagnostics.is_empty(), "应至少有一条诊断");
    let first = &diagnostics[0];
    assert!(
        first.message.contains("找不到头文件"),
        "诊断信息应说明找不到头文件，得到：{}",
        first.message
    );
    assert!(
        first.file.ends_with("main.ql"),
        "诊断应指回源文件，得到：{}",
        first.file
    );
    assert_eq!(first.line, 4, "错误应定位在 #include 那一行");
    assert_eq!(first.column, 1);
    assert!(
        first.render().contains("main.ql:4:1"),
        "渲染结果应带文件:行:列，得到：{}",
        first.render()
    );
}

#[test]
fn conditional_skipping_hides_inactive_branches() {
    let temp = TempDir::new("ifdef");
    let main = temp.write(
        "main.ql",
        "#define ENABLED 1\n#ifdef ENABLED\nlet active = 1;\n#else\nlet active = 2;\n#endif\n",
    );

    let preprocessed = qlpp::preprocess_file(&main, &Options::default()).expect("条件编译应能展开");
    assert!(preprocessed.text.contains("let active = 1;"));
    assert!(!preprocessed.text.contains("let active = 2;"));
}
