//! 清单解析测试：`[package].preprocess` / `[package].include`。
//!
//! 只测只读解析（`load_package_preprocess_config`），不触发任何构建；解析失败的
//! 字段必须报错而不是静默忽略，避免用户以为预处理开了实际没开。

use std::fs;
use std::path::{Path, PathBuf};

use ql_project::load_package_preprocess_config;

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let unique = format!(
            "ql-project-manifest-preprocess-{tag}-{}-{}",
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

#[test]
fn package_without_preprocess_defaults_to_disabled() {
    let temp = TempDir::new("disabled");
    let source = temp.write("src/lib.ql", "fn id(x: Int) -> Int { return x }\n");
    temp.write("qlang.toml", "[package]\nname = \"app\"\n");

    let config = load_package_preprocess_config(&source)
        .expect("清单应能解析")
        .expect("src/ 应能找到所属包");
    assert!(!config.enabled, "缺省必须关闭预处理");
    assert!(config.include.is_empty());
    assert!(
        config.package_root.join("qlang.toml").is_file(),
        "package_root 应指向包含 qlang.toml 的目录，得到：{}",
        config.package_root.display()
    );
    assert!(config.manifest_path.ends_with("qlang.toml"));
}

#[test]
fn preprocess_true_and_include_list_are_parsed() {
    let temp = TempDir::new("enabled");
    let source = temp.write("src/main.ql", "fn main() -> Int { return 0 }\n");
    temp.write(
        "qlang.toml",
        "[package]\nname = \"app\"\npreprocess = true\ninclude = [\"include\", \"vendor/c\" ]\n",
    );

    let config = load_package_preprocess_config(&source)
        .expect("清单应能解析")
        .expect("src/ 应能找到所属包");
    assert!(config.enabled);
    assert_eq!(config.include, vec!["include", "vendor/c"]);
    assert!(
        config.package_root.join("qlang.toml").is_file(),
        "package_root 应指向包含 qlang.toml 的目录，得到：{}",
        config.package_root.display()
    );
}

#[test]
fn preprocess_string_aliases_are_accepted() {
    let temp = TempDir::new("aliases");
    let source = temp.write("main.ql", "fn main() -> Int { return 0 }\n");

    temp.write(
        "qlang.toml",
        "[package]\nname = \"app\"\npreprocess = \"qlpp\"\n",
    );
    let config = load_package_preprocess_config(&source)
        .expect("qlpp 别名应能解析")
        .expect("应能找到所属包");
    assert!(config.enabled);

    temp.write(
        "qlang.toml",
        "[package]\nname = \"app\"\npreprocess = \"none\"\n",
    );
    let config = load_package_preprocess_config(&source)
        .expect("none 别名应能解析")
        .expect("应能找到所属包");
    assert!(!config.enabled);
}

#[test]
fn invalid_preprocess_value_fails_closed() {
    let temp = TempDir::new("invalid");
    let source = temp.write("main.ql", "fn main() -> Int { return 0 }\n");
    temp.write("qlang.toml", "[package]\nname = \"app\"\npreprocess = 1\n");

    let error = load_package_preprocess_config(&source).expect_err("非布尔值必须报错");
    let message = error.to_string();
    assert!(
        message.contains("preprocess"),
        "错误信息应指出 `[package].preprocess`，得到：{message}"
    );
}

#[test]
fn invalid_include_value_fails_closed() {
    let temp = TempDir::new("invalid-include");
    let source = temp.write("main.ql", "fn main() -> Int { return 0 }\n");
    temp.write(
        "qlang.toml",
        "[package]\nname = \"app\"\ninclude = \"include\"\n",
    );

    let error = load_package_preprocess_config(&source).expect_err("字符串 include 必须报错");
    let message = error.to_string();
    assert!(
        message.contains("include"),
        "错误信息应指出 `[package].include`，得到：{message}"
    );
}

#[test]
fn file_outside_any_package_returns_none() {
    let temp = TempDir::new("standalone");
    // 临时目录是系统临时目录的子目录，向上没有 `qlang.toml`。
    let source = temp.write("main.ql", "fn main() -> Int { return 0 }\n");

    let config = load_package_preprocess_config(&source).expect("不在包内不是错误");
    assert!(config.is_none(), "不在包内的文件应保持既有行为（不预处理）");
}
