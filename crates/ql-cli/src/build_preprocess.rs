//! 构建管线里的 `qlpp` 预处理器接线（M1）。
//!
//! 连接点只有两处：读取源文件之后、交给驱动前端之前。规则：
//! - **包级开关**：`[package].preprocess = true|false`（缺省 `false`）。关闭时**完全不**
//!   调用 `qlpp`，源文本与今天逐字节一致。
//! - **开启时**：`ql build`/`run`/`test` 的每个目标源文件都先过一遍 `qlpp`，
//!   展开后的文本直接送进既有前端路径（不落临时文件）。
//! - **诊断**：`qlpp` 自己的预处理错误（找不到头文件、`#error`、`#if` 表达式写错等）
//!   转成编译器诊断，定位在**源头文件**的行列上；预处理成功后再出现的编译诊断，
//!   按 `SourceMap` 在尾部追加 `(from <源文件>:<行>)` 提示（设计文档 §5.4 的 v1 策略）。
//!
//! 包根与追加 `-I` 目录来自 `qlang.toml`，见 `docs/design/preprocess-pipeline.md`。

use std::path::{Path, PathBuf};

use ql_diagnostics::{Diagnostic as CompilerDiagnostic, Label};
use ql_driver::{BuildError, BuildOptions};
use ql_span::{Span, locate};

/// 一次成功预处理的结果：展开文本 + 行映射。
#[derive(Debug)]
pub(crate) struct PreprocessedBuildSource {
    /// 展开后的纯源码，直接替代原文件文本进入前端。
    pub(crate) text: String,
    /// 生成行 → 源文件/源行，用于诊断尾部提示。
    pub(crate) sourcemap: qlpp::SourceMap,
}

/// 为一个待构建源文件准备 `qlpp` 选项；包未开启预处理时返回 `None`。
///
/// 失败（清单字段写错、`include` 目录不存在）一律 fail-closed：返回
/// [`BuildError::InvalidInput`]，由构建错误出口打印 `error: ...` 并退出 1。
pub(crate) fn qlpp_options_for(
    path: &Path,
    options: &BuildOptions,
) -> Result<Option<qlpp::Options>, BuildError> {
    let config = ql_project::load_package_preprocess_config(path).map_err(|error| {
        // `ProjectError` 的 Display 里已经带清单路径（`invalid manifest `<path>``），
        // 这里不再重复被构建的源码路径，避免把「清单路径」误读成「源文件路径」。
        BuildError::InvalidInput(format!(
            "failed to load `[package].preprocess` config: {error}"
        ))
    })?;
    let Some(config) = config else {
        return Ok(None);
    };
    if !config.enabled {
        return Ok(None);
    }

    // 预处理器与编译器看同一个目标平台，避免 `#ifdef QLANG_PLATFORM_*` 与
    // codegen 的平台分叉；架构暂不随构建选项变化，沿用宿主。
    let mut preprocess_options = qlpp::Options::default();
    let platform = options.toolchain.platform.unwrap_or_default();
    if platform.is_bare_metal() {
        preprocess_options = preprocess_options.with_platform(qlpp::Platform::Bare);
    }

    // 包根先进搜索路径（`#include "include/x.qlh"` 可直接写包内相对路径），
    // 再按清单顺序追加 `[package].include`。
    let package_root = config.package_root.clone();
    preprocess_options = preprocess_options.with_include_dir(package_root.clone());
    for entry in &config.include {
        let directory = resolve_include_entry(&package_root, entry);
        if !directory.is_dir() {
            return Err(BuildError::InvalidInput(format!(
                "`[package].include` entry `{entry}` is not a directory (resolved to `{}`)",
                directory.display()
            )));
        }
        preprocess_options = preprocess_options.with_include_dir(directory);
    }

    // `--stdlib=next` 选中的 stdlib 根若带 `include/`，一并进搜索路径（M2/M3 的
    // 平台头文件会放这里；当前没有该目录时静默跳过）。
    if let Some(include) = crate::cli_stdlib::selected_stdlib_include_root() {
        preprocess_options = preprocess_options.with_include_dir(include);
    }

    Ok(Some(preprocess_options))
}

/// 预处理磁盘上的包源文件（包未开启预处理时返回 `Ok(None)`）。
pub(crate) fn preprocess_package_file(
    path: &Path,
    options: &BuildOptions,
) -> Result<Option<PreprocessedBuildSource>, BuildError> {
    let Some(preprocess_options) = qlpp_options_for(path, options)? else {
        return Ok(None);
    };
    match qlpp::preprocess_file(path, &preprocess_options) {
        Ok(preprocessed) => Ok(Some(PreprocessedBuildSource {
            text: preprocessed.text,
            sourcemap: preprocessed.sourcemap,
        })),
        Err(diagnostics) => Err(preprocess_failure(path, &diagnostics)),
    }
}

/// 预处理已经是内存文本的构建单元（项目构建合并后的源码）；包未开启预处理时返回
/// `Ok(None)`。`origin` 只用于诊断/源映射里的显示路径。
pub(crate) fn preprocess_package_source(
    path: &Path,
    source: &str,
    options: &BuildOptions,
) -> Result<Option<PreprocessedBuildSource>, BuildError> {
    let Some(preprocess_options) = qlpp_options_for(path, options)? else {
        return Ok(None);
    };
    let origin = display_origin(path);
    match qlpp::preprocess_str(source, &origin, &preprocess_options) {
        Ok(preprocessed) => Ok(Some(PreprocessedBuildSource {
            text: preprocessed.text,
            sourcemap: preprocessed.sourcemap,
        })),
        Err(diagnostics) => Err(preprocess_failure(path, &diagnostics)),
    }
}

/// 把 `qlpp` 预处理诊断转成编译器诊断。
///
/// `qlpp` 的诊断本身就带「源文件:行:列」，转换后由既有诊断渲染器打印
/// `error: <文件>:<行>:<列>: <消息>`；不同文件的其余诊断降级成第一条的 note，
/// 保证一次能看到全部预处理错误。
fn preprocess_failure(path: &Path, diagnostics: &[qlpp::Diagnostic]) -> BuildError {
    let primary_file = diagnostics
        .first()
        .map(|diagnostic| diagnostic.file.clone())
        .unwrap_or_else(|| display_origin(path));
    let primary_path = resolve_diagnostic_path(&primary_file, path);
    let source = std::fs::read_to_string(&primary_path).unwrap_or_default();

    let mut compiler_diagnostics = Vec::with_capacity(diagnostics.len());
    let mut other_file_notes = Vec::new();
    for diagnostic in diagnostics {
        if diagnostic.file == primary_file {
            let span = span_for_location(&source, diagnostic.line, diagnostic.column);
            compiler_diagnostics.push(
                CompilerDiagnostic::error(diagnostic.message.clone()).with_label(Label::new(span)),
            );
        } else {
            other_file_notes.push(format!(
                "{}:{}:{}: {}",
                diagnostic.file, diagnostic.line, diagnostic.column, diagnostic.message
            ));
        }
    }

    if compiler_diagnostics.is_empty() {
        compiler_diagnostics.push(CompilerDiagnostic::error("预处理失败"));
    }
    if let Some(first) = compiler_diagnostics.first_mut() {
        first.notes.extend(other_file_notes);
    }

    BuildError::Diagnostics {
        path: primary_path,
        source,
        diagnostics: compiler_diagnostics,
    }
}

/// 给预处理成功后的编译诊断补上「展开前来源」提示。
///
/// 打不开源映射（`preprocess=false`）时原样返回，保证默认路径逐字节不变。
pub(crate) fn annotate_preprocessed_diagnostics(
    error: BuildError,
    sourcemap: Option<&qlpp::SourceMap>,
) -> BuildError {
    let BuildError::Diagnostics {
        path,
        source,
        mut diagnostics,
    } = error
    else {
        return error;
    };
    let Some(sourcemap) = sourcemap else {
        return BuildError::Diagnostics {
            path,
            source,
            diagnostics,
        };
    };

    for diagnostic in &mut diagnostics {
        let Some(span) = primary_or_first_span(diagnostic) else {
            continue;
        };
        let location = locate(&source, span);
        let Some((origin_file, origin_line)) = sourcemap.origin_of(location.start.line) else {
            continue;
        };
        if origin_line == location.start.line {
            continue;
        }
        let note = format!(
            "预处理来源：{}:{}（展开前行号；该行由 qlpp 展开/内联而来）",
            origin_file, origin_line
        );
        if !diagnostic.notes.contains(&note) {
            diagnostic.notes.push(note);
        }
    }

    BuildError::Diagnostics {
        path,
        source,
        diagnostics,
    }
}

fn primary_or_first_span(diagnostic: &CompilerDiagnostic) -> Option<Span> {
    diagnostic
        .labels
        .iter()
        .find(|label| label.is_primary)
        .or_else(|| diagnostic.labels.first())
        .map(|label| label.span)
}

/// `[package].include` 条目相对包根解析；绝对路径原样使用。
fn resolve_include_entry(package_root: &Path, entry: &str) -> PathBuf {
    let entry = Path::new(entry);
    if entry.is_absolute() {
        entry.to_path_buf()
    } else {
        package_root.join(entry)
    }
}

fn display_origin(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// 把 `qlpp` 诊断里的显示路径还原成能读到的磁盘路径。
///
/// `qlpp` 的显示路径通常相对进程 cwd；项目构建时也可能相对包根。按
/// 「相对 cwd → 相对被构建文件所在目录 → 原样」的顺序回退，均不存在时返回原路径
/// （诊断渲染仍会打印文件与行列，只是没有源码片段）。
fn resolve_diagnostic_path(file: &str, build_path: &Path) -> PathBuf {
    let candidate = Path::new(file);
    if candidate.is_absolute() && candidate.is_file() {
        return candidate.to_path_buf();
    }
    if candidate.is_file() {
        return candidate.to_path_buf();
    }
    if let Some(parent) = build_path.parent() {
        let joined = parent.join(candidate);
        if joined.is_file() {
            return joined;
        }
    }
    candidate.to_path_buf()
}

/// 计算 1 基行列（列按字符计数，与 `qlpp` 一致）对应的字节区间。
///
/// 行/列越界时夹到文件末尾，保证渲染器不会 panic。
fn span_for_location(source: &str, line: usize, column: usize) -> Span {
    let Some((line_start, line_end)) = line_byte_bounds(source, line) else {
        return Span::new(source.len(), source.len());
    };
    let mut start = line_start;
    let mut remaining = column.saturating_sub(1);
    let mut characters = source[line_start..line_end].chars();
    while remaining > 0 {
        let Some(character) = characters.next() else {
            break;
        };
        start += character.len_utf8();
        remaining -= 1;
    }
    let end = characters
        .next()
        .map(|character| start + character.len_utf8())
        .unwrap_or(start);
    Span::new(start, end)
}

/// 返回 1 基行号对应的字节区间（不含行尾换行符）。
fn line_byte_bounds(source: &str, line: usize) -> Option<(usize, usize)> {
    if line == 0 {
        return None;
    }
    let mut current_line = 1;
    let mut line_start = 0;
    for (offset, character) in source.char_indices() {
        if character == '\n' {
            if current_line == line {
                return Some((line_start, offset));
            }
            current_line += 1;
            line_start = offset + 1;
        }
    }
    if current_line == line {
        return Some((line_start, source.len()));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn span_for_location_counts_characters_not_bytes() {
        let source = "中文 abc\nsecond\n";
        let span = span_for_location(source, 1, 3);
        // 第 1 行第 3 个字符是 `a`，字节偏移应为两个中文字符之后的 6。
        assert_eq!(span.start, 6);
        assert_eq!(span.end, 7);
    }

    #[test]
    fn span_for_location_clamps_out_of_range() {
        let source = "let x = 1;\n";
        let span = span_for_location(source, 99, 1);
        assert_eq!(span.start, source.len());
        assert_eq!(span.end, source.len());
        let span = span_for_location(source, 1, 99);
        assert_eq!(span.start, "let x = 1;".len());
    }

    #[test]
    fn include_entries_resolve_against_package_root() {
        let root = Path::new("/package");
        assert_eq!(
            resolve_include_entry(root, "include"),
            PathBuf::from("/package").join("include")
        );
        let absolute = std::env::temp_dir();
        assert_eq!(
            resolve_include_entry(root, &absolute.to_string_lossy()),
            absolute
        );
    }
}
