use std::borrow::Cow;
use std::fs;
use std::path::Path;

use ql_driver::{BuildError, BuildOptions};

use crate::build_preprocess;
use crate::build_source_rewrites::local_generic_source_override;

#[derive(Debug)]
pub(crate) struct PreparedSingleSource<'a> {
    source: Cow<'a, str>,
    /// `qlpp` 预处理生成的源映射；`preprocess=false`（默认）时恒为 `None`，
    /// 诊断路径与今天完全一致。
    sourcemap: Option<qlpp::SourceMap>,
}

impl<'a> PreparedSingleSource<'a> {
    pub(crate) fn source(&self) -> &str {
        &self.source
    }

    /// 供构建失败后给编译诊断补「展开前来源」提示用。
    pub(crate) fn sourcemap(&self) -> Option<&qlpp::SourceMap> {
        self.sourcemap.as_ref()
    }
}

pub(crate) fn prepare_single_source<'a>(
    path: &Path,
    source_override: Option<&'a str>,
    options: &BuildOptions,
) -> Result<PreparedSingleSource<'a>, BuildError> {
    let Some(source_override) = source_override else {
        return prepare_single_source_from_file(path, options);
    };

    // 项目构建已经把包内源码合并成一段文本；包级 `preprocess=true` 时对这段
    // 文本做预处理（`#include`/`#define` 的物理行 1:1 映射到合并文本）。
    let Some(preprocessed) =
        build_preprocess::preprocess_package_source(path, source_override, options)?
    else {
        return Ok(PreparedSingleSource {
            source: Cow::Borrowed(source_override),
            sourcemap: None,
        });
    };
    Ok(PreparedSingleSource {
        source: Cow::Owned(preprocessed.text),
        sourcemap: Some(preprocessed.sourcemap),
    })
}

fn prepare_single_source_from_file(
    path: &Path,
    options: &BuildOptions,
) -> Result<PreparedSingleSource<'static>, BuildError> {
    if !path.is_file() {
        return Err(BuildError::InvalidInput(format!(
            "`{}` is not a file",
            path.display()
        )));
    }

    let source = fs::read_to_string(path).map_err(|error| BuildError::Io {
        path: path.to_path_buf(),
        error,
    })?;
    let Some(preprocessed) = build_preprocess::preprocess_package_file(path, options)? else {
        let source = local_generic_source_override(&source).unwrap_or(source);
        return Ok(PreparedSingleSource {
            source: Cow::Owned(source),
            sourcemap: None,
        });
    };
    // 预处理先展开宏/头文件，再走既有的泛型语法兼容改写（与用户直接写展开后
    // 的源码等价；行数不变，源映射仍然有效）。
    let source = local_generic_source_override(&preprocessed.text).unwrap_or(preprocessed.text);
    Ok(PreparedSingleSource {
        source: Cow::Owned(source),
        sourcemap: Some(preprocessed.sourcemap),
    })
}

#[cfg(test)]
#[path = "build_single_source_input_tests.rs"]
mod tests;
