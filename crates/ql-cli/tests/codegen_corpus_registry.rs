//! IR 语料注册守卫：把 2026-12-08 IR 测试审计的「注册空洞」钉成常驻断言。
//!
//! 审计口径下，`tests/codegen/**/*.ll` 的黄金 IR 只有被某条 cargo 集成测试
//! 当作断言目标（`run_pass_case` / `expect_snapshot_matches`）消费时才算
//! 「已注册」。语料一旦脱钩，测试不会变红，只会悄悄失效：
//!
//! 1. `.ll` 没有同名 `.ql` 源 fixture；
//! 2. `.ll` 存在但没有任何测试断言它（孤儿 golden）；
//! 3. 测试里字面量引用的 codegen 路径在盘上不存在（悬空引用）；
//! 4. 可执行用例把 `expected_exit` 写成 0（空 `main` 的 0 会冒充成功）。
//!
//! 本文件把这四类空洞变成失败用例：新增 golden 必须同时带源 fixture 与一条
//! 消费它的 IR 断言测试，否则 `cargo test -p ql-cli --test codegen_corpus_registry`
//! 直接红。

mod support;

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use support::workspace_root;

/// 本守卫自身的文件名：扫描测试源码时跳过它，否则守卫里出现的路径字面量会
/// 让「是否被测试引用」的断言恒真。
const GUARD_FILE: &str = "codegen_corpus_registry.rs";

/// 集成测试源码目录（`crates/ql-cli/tests`）。
fn tests_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests")
}

/// 黄金 IR 语料根（`tests/codegen`）。
fn codegen_root(root: &Path) -> PathBuf {
    root.join("tests").join("codegen")
}

/// 相对 `root` 的 `/` 分隔路径，便于和测试源码里的字面量直接比较。
fn relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn file_stem(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// 递归收集 `dir` 下指定扩展名的文件。
fn collect_with_extension(dir: &Path, extension: &str, out: &mut Vec<PathBuf>) {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) => panic!("read dir `{}`: {error}", dir.display()),
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_with_extension(&path, extension, out);
        } else if path.extension().and_then(|value| value.to_str()) == Some(extension) {
            out.push(path);
        }
    }
}

struct TestSource {
    name: String,
    text: String,
}

/// 读取 `crates/ql-cli/tests` 顶层的集成测试源码（跳过本守卫）。
fn test_sources() -> Vec<TestSource> {
    let dir = tests_dir();
    let entries = match fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(error) => panic!("read dir `{}`: {error}", dir.display()),
    };
    let mut sources = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|value| value.to_str()) != Some("rs") {
            continue;
        }
        let name = path
            .file_name()
            .map(|value| value.to_string_lossy().into_owned())
            .unwrap_or_default();
        if name == GUARD_FILE {
            continue;
        }
        let text = fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("read `{}`: {error}", path.display()));
        sources.push(TestSource { name, text });
    }
    sources
}

/// 一条黄金 IR 是否被某个测试源码消费：字面量要么引用 stem（动态列表写法
/// `"annotated_local_closure_build"`），要么引用完整相对路径。
fn mentions(source: &TestSource, golden_relative: &str, golden_stem: &str) -> bool {
    source.text.contains(&format!("\"{golden_stem}\""))
        || source.text.contains(&format!("\"{golden_relative}\""))
}

/// 该测试源码是否真的对 IR 做了断言（整文件比对 / 快照比对）。
fn asserts_ir(source: &TestSource) -> bool {
    source.text.contains("run_pass_case") || source.text.contains("expect_snapshot_matches")
}

#[test]
fn every_codegen_golden_is_registered_by_an_ir_assertion() {
    let root = workspace_root();
    let sources = test_sources();
    let mut goldens = Vec::new();
    collect_with_extension(&codegen_root(&root), "ll", &mut goldens);
    assert!(
        !goldens.is_empty(),
        "expected golden `.ll` files under `tests/codegen`, found none"
    );

    let mut failures = Vec::new();
    for golden in &goldens {
        let golden_relative = relative(&root, golden);
        let golden_stem = file_stem(golden);
        let consumers: Vec<&TestSource> = sources
            .iter()
            .filter(|source| mentions(source, &golden_relative, &golden_stem))
            .collect();
        if consumers.is_empty() {
            failures.push(format!(
                "{golden_relative}: 没有任何测试引用（孤儿 golden）"
            ));
            continue;
        }
        if !consumers.iter().any(|source| asserts_ir(source)) {
            let names = consumers
                .iter()
                .map(|source| source.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            failures.push(format!(
                "{golden_relative}: 只被引用、未作为 IR 断言目标（引用于 {names}）"
            ));
        }
    }

    assert!(
        failures.is_empty(),
        "IR 语料注册空洞（新增 golden 时必须同时接入一条 IR 断言测试）:\n  {}",
        failures.join("\n  ")
    );
}

#[test]
fn every_codegen_golden_has_a_mirrored_fixture() {
    let root = workspace_root();
    let mut goldens = Vec::new();
    collect_with_extension(&codegen_root(&root), "ll", &mut goldens);
    assert!(
        !goldens.is_empty(),
        "expected golden `.ll` files under `tests/codegen`, found none"
    );

    let mut failures = Vec::new();
    for golden in &goldens {
        let golden_relative = relative(&root, golden);
        if !golden_relative.ends_with(".ll") {
            failures.push(format!("{golden_relative}: 不是 `.ll` 文件"));
            continue;
        }
        let mut fixture_relative = golden_relative.replacen("tests/codegen", "fixtures/codegen", 1);
        fixture_relative.truncate(fixture_relative.len() - ".ll".len());
        fixture_relative.push_str(".ql");
        if !root.join(&fixture_relative).is_file() {
            failures.push(format!(
                "{golden_relative}: 缺少同 stem 的源 fixture `{fixture_relative}`"
            ));
        }
    }

    assert!(
        failures.is_empty(),
        "黄金 IR 缺少源 fixture:\n  {}",
        failures.join("\n  ")
    );
}

/// 从一段 Rust 源码里取出形如 `"tests/codegen/...{ll,ql,txt,h,obj}"` 的
/// 字面量路径（跳过带 `{...}` 占位符的 `format!` 片段）。
fn codegen_path_literals(text: &str) -> Vec<String> {
    let mut literals = Vec::new();
    let mut rest = text;
    loop {
        let Some(start) = rest.find('"') else { break };
        rest = &rest[start + 1..];
        let Some(end) = rest.find('"') else { break };
        let literal = &rest[..end];
        rest = &rest[end + 1..];
        if literal.contains('{') || literal.contains('}') || literal.contains('\\') {
            continue;
        }
        if !(literal.starts_with("tests/codegen/") || literal.starts_with("fixtures/codegen/")) {
            continue;
        }
        if literal.ends_with(".ll")
            || literal.ends_with(".ql")
            || literal.ends_with(".txt")
            || literal.ends_with(".h")
            || literal.ends_with(".obj")
        {
            literals.push(literal.to_string());
        }
    }
    literals
}

#[test]
fn every_codegen_path_literal_resolves_on_disk() {
    let root = workspace_root();
    let mut failures = Vec::new();
    for source in test_sources() {
        for literal in codegen_path_literals(&source.text) {
            if !root.join(&literal).is_file() {
                failures.push(format!("{}: 引用了不存在的 `{literal}`", source.name));
            }
        }
    }

    assert!(
        failures.is_empty(),
        "悬空的 codegen 路径引用（补 fixture 或改断言）:\n  {}",
        failures.join("\n  ")
    );
}

#[test]
fn no_executable_example_expects_a_zero_exit_code() {
    let mut failures = Vec::new();
    for source in test_sources() {
        if !source.name.starts_with("executable_example") {
            continue;
        }
        for (index, line) in source.text.lines().enumerate() {
            let compact = line.split_whitespace().collect::<Vec<_>>().join(" ");
            if compact.starts_with("expected_exit: 0") || compact.contains("expected_exit: 0,") {
                failures.push(format!("{}:{}: {}", source.name, index + 1, line.trim()));
            }
        }
    }

    assert!(
        failures.is_empty(),
        "可执行用例不得把成功路径写成 `expected_exit: 0`（空 main 的 0 会冒充成功，用 42 哨兵）:\n  {}",
        failures.join("\n  ")
    );
}
