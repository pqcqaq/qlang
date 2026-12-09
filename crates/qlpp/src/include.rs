//! 头文件查找与路径显示。
//!
//! 解析规则（与 C 预处理一致）：`#include "path"` 先相对**包含者所在目录**找，
//! 再按 `-I` 给的顺序逐个目录找；绝对路径直接使用。路径只做词法处理，
//! 不做大小写/短名映射（Windows 上用 `fs::canonicalize` 做同一文件判定）。

use std::fs;
use std::path::{Component, Path, PathBuf};

/// 在包含者目录与 `-I` 目录里查找头文件；找不到时返回中文错误消息。
pub(crate) fn resolve_include(
    requested: &str,
    including_file: &Path,
    include_dirs: &[PathBuf],
) -> Result<PathBuf, String> {
    let requested_path = Path::new(requested);
    if requested_path.is_absolute() {
        if requested_path.is_file() {
            return Ok(requested_path.to_path_buf());
        }
        return Err(format!("找不到头文件 \"{requested}\""));
    }

    let mut search_dirs: Vec<PathBuf> = Vec::with_capacity(1 + include_dirs.len());
    if let Some(parent) = including_file.parent() {
        search_dirs.push(parent.to_path_buf());
    }
    search_dirs.extend(include_dirs.iter().cloned());

    for directory in &search_dirs {
        let candidate = directory.join(requested_path);
        if candidate.is_file() {
            return Ok(candidate);
        }
    }
    Err(format!(
        "找不到头文件 \"{requested}\"，请检查相对路径或用 -I 指定搜索目录"
    ))
}

/// 去掉 Windows 上 `fs::canonicalize` 加上的 `\\?\` 逐字前缀，便于诊断阅读。
///
/// 非 Windows 或本来就是普通路径时原样返回。`\\?\UNC\server\share` 这类 UNC 前缀
/// 只去掉 `\\?\`（显示成 `UNC/server/share`），实际文件操作不依赖这里的字符串。
fn without_verbatim_prefix(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix("\\\\?\\") {
        Some(rest) => PathBuf::from(rest),
        None => path.to_path_buf(),
    }
}

/// 面向用户的路径显示：词法规范化后，在 `cwd` 之下显示相对路径（用 `/` 分隔）。
pub(crate) fn display_path(canonical: &Path, cwd: &Path) -> String {
    let lexical = lexical_normalize(&without_verbatim_prefix(canonical));
    let cwd = without_verbatim_prefix(cwd);
    if let Ok(relative) = lexical.strip_prefix(&cwd)
        && !relative.as_os_str().is_empty()
    {
        return relative.to_string_lossy().replace('\\', "/");
    }
    lexical.to_string_lossy().replace('\\', "/")
}

/// 纯词法规范化：消除 `.` 与可抵消的 `..`，不做任何文件系统访问。
pub(crate) fn lexical_normalize(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !normalized.pop() {
                    normalized.push(component.as_os_str());
                }
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    normalized
}

/// `fs::canonicalize` 的便捷封装（失败时退回词法规范化，便于诊断输出）。
pub(crate) fn canonical_or_lexical(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| lexical_normalize(path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    #[test]
    fn resolves_relative_to_including_file() {
        let temp = TempDir::new("resolve-relative");
        let main = temp.file("inc/main.ql", "let x = 1;\n");
        temp.file("inc/sub/a.qlh", "let a = 1;\n");
        let resolved = resolve_include("sub/a.qlh", &main, &[]).unwrap();
        assert_eq!(resolved, temp.path.join("inc").join("sub").join("a.qlh"));
    }

    #[test]
    fn falls_back_to_include_dirs() {
        let temp = TempDir::new("resolve-include-dirs");
        let main = temp.file("inc/main.ql", "");
        temp.file("other/b.qlh", "");
        let include_dir = temp.path.join("other");
        assert!(resolve_include("b.qlh", &main, &[]).is_err());
        let resolved = resolve_include("b.qlh", &main, std::slice::from_ref(&include_dir)).unwrap();
        assert_eq!(resolved, include_dir.join("b.qlh"));
        // 包含者目录优先生效。
        temp.file("inc/a.qlh", "first\n");
        temp.file("other/a.qlh", "second\n");
        let resolved = resolve_include("a.qlh", &main, &[include_dir]).unwrap();
        assert_eq!(resolved, temp.path.join("inc").join("a.qlh"));
    }

    #[test]
    fn handles_absolute_and_missing_paths() {
        let temp = TempDir::new("resolve-absolute");
        let main = temp.file("inc/main.ql", "");
        let header = temp.file("abs/header.qlh", "");
        let absolute = fs::canonicalize(&header).unwrap();
        let resolved = resolve_include(&absolute.to_string_lossy(), &main, &[]).unwrap();
        assert_eq!(resolved, absolute);

        let error = resolve_include("nope.qlh", &main, &[]).unwrap_err();
        assert!(error.contains("找不到头文件"), "{error}");
        assert!(error.contains("nope.qlh"), "{error}");
    }

    #[test]
    fn displays_paths_relative_to_cwd() {
        let temp = TempDir::new("display-path");
        let file = temp.file("a/b.qlh", "");
        let canonical = fs::canonicalize(&file).unwrap();
        let cwd = fs::canonicalize(temp.path.as_path()).unwrap();
        assert_eq!(display_path(&canonical, &cwd), "a/b.qlh");

        let elsewhere = Path::new("/definitely/not/under/cwd.qlh");
        let shown = display_path(elsewhere, &cwd);
        assert!(!shown.contains('\\'), "{shown}");
    }

    #[test]
    fn normalizes_paths_lexically() {
        let normalized = lexical_normalize(Path::new("a/./b/../c"));
        assert_eq!(normalized, PathBuf::from("a").join("c"));
        assert_eq!(
            lexical_normalize(Path::new("/a/b/../c")),
            PathBuf::from("/a/c")
        );
    }
}
