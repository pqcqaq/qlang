//! Qlang 预处理器（`qlpp`）：把带预处理指令的 Qlang 源码展开成纯源码，
//! 同时产出「生成行 → 源文件/源行」的源映射。
//!
//! v1 的指令集（**对象宏**，没有函数宏）：
//! `#include "path"`、`#define NAME value`、`#undef NAME`、
//! `#ifdef`/`#ifndef`/`#if`/`#elif`/`#else`/`#endif`、`#error "msg"`、
//! `#pragma once`。`#if` 支持整数常量、`defined(NAME)`、比较、`&&`/`||`/`!`
//! 与括号。细节见 README。
//!
//! 典型用法：
//! ```no_run
//! use qlpp::{preprocess_file, Options};
//!
//! # fn main() -> Result<(), Vec<qlpp::Diagnostic>> {
//! let options = Options::default();
//! let result = preprocess_file("src/main.ql", &options)?;
//! println!("{}", result.text);
//! # Ok(())
//! # }
//! ```

#![forbid(unsafe_code)]
#![deny(missing_docs)]

use std::path::{Path, PathBuf};

mod diag;
mod engine;
mod expr;
mod include;
mod json;
mod macros;
mod parser;
mod sourcemap;
mod text;

#[cfg(test)]
mod test_support;

pub use diag::Diagnostic;
pub use sourcemap::{Mapping, SourceMap};

/// 目标平台。决定内置宏里哪一个 `QLANG_PLATFORM_*`/`QLANG_OS_*` 取 1。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    /// Windows。
    Windows,
    /// Linux。
    Linux,
    /// macOS。
    MacOs,
    /// 裸机（无宿主 OS）。
    Bare,
}

impl Platform {
    /// 当前编译目标（`qlpp` 自身被编译到的平台）。
    pub const fn host() -> Platform {
        if cfg!(target_os = "windows") {
            Platform::Windows
        } else if cfg!(target_os = "linux") {
            Platform::Linux
        } else if cfg!(target_os = "macos") {
            Platform::MacOs
        } else {
            Platform::Bare
        }
    }
}

/// 目标架构。决定内置宏里哪一个 `QLANG_ARCH_*` 取 1。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arch {
    /// x86-64。
    X86_64,
    /// ARM64。
    Aarch64,
    /// 未知/不关心：`QLANG_ARCH_*` 全为 0。
    Unknown,
}

impl Arch {
    /// 当前编译目标（`qlpp` 自身被编译到的架构）。
    pub const fn host() -> Arch {
        if cfg!(target_arch = "x86_64") {
            Arch::X86_64
        } else if cfg!(target_arch = "aarch64") {
            Arch::Aarch64
        } else {
            Arch::Unknown
        }
    }
}

/// 预处理选项。用 [`Options::default`] 再按需改字段。
#[derive(Debug, Clone)]
pub struct Options {
    /// `-I` 搜索目录；找 `#include` 时先查被包含文件所在目录，再按顺序查这里。
    pub include_dirs: Vec<PathBuf>,
    /// `-D NAME=VALUE`：在最后应用（可以覆盖内置平台宏）。
    pub defines: Vec<(String, String)>,
    /// 目标平台，默认取宿主。
    pub platform: Platform,
    /// 目标架构，默认取宿主。
    pub arch: Arch,
    /// `#include` 最大嵌套深度，默认 64。
    pub max_include_depth: usize,
    /// 是否启用包含保护优化（`#ifndef GUARD`/`#define GUARD`/`#endif` 包裹整个文件时，
    /// 第二次包含直接跳过）。默认开启。
    pub include_guard_detection: bool,
    /// 是否注入内置平台宏（`QLANG_PLATFORM_*` 等）。默认开启；测试内置宏时建议关闭。
    pub builtin_macros: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            include_dirs: Vec::new(),
            defines: Vec::new(),
            platform: Platform::host(),
            arch: Arch::host(),
            max_include_depth: 64,
            include_guard_detection: true,
            builtin_macros: true,
        }
    }
}

impl Options {
    /// 追加一个 `-I` 目录。
    #[must_use]
    pub fn with_include_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.include_dirs.push(dir.into());
        self
    }

    /// 追加一个 `-D` 宏；值缺省时由调用方传 `"1"`。
    #[must_use]
    pub fn with_define(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.defines.push((name.into(), value.into()));
        self
    }

    /// 设置目标平台（用于跨平台条件编译与测试）。
    #[must_use]
    pub fn with_platform(mut self, platform: Platform) -> Self {
        self.platform = platform;
        self
    }

    /// 设置目标架构。
    #[must_use]
    pub fn with_arch(mut self, arch: Arch) -> Self {
        self.arch = arch;
        self
    }
}

/// 预处理结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preprocessed {
    /// 展开后的纯源码：**每个输入物理行恰好一行输出**（指令行/被跳过行为空行），
    /// 因此下游报错时可以直接按行号回查源映射。
    pub text: String,
    /// 生成行 → 源位置。
    pub sourcemap: SourceMap,
}

impl Preprocessed {
    /// 把 `text` 的行号（1 基）映射回源文件与源行号。
    pub fn origin_of(&self, generated_line: usize) -> Option<(&str, usize)> {
        self.sourcemap.origin_of(generated_line)
    }
}

/// 预处理磁盘上的一个文件。
///
/// 返回 Err 时带着**全部**诊断（不会停在第一条错误上），便于一次看清所有问题。
pub fn preprocess_file(
    path: impl AsRef<Path>,
    options: &Options,
) -> Result<Preprocessed, Vec<Diagnostic>> {
    engine::Engine::new(options).run_file(path.as_ref())
}

/// 预处理一段内存里的源码；`origin` 是用于诊断与源映射的显示路径。
pub fn preprocess_str(
    source: &str,
    origin: &str,
    options: &Options,
) -> Result<Preprocessed, Vec<Diagnostic>> {
    engine::Engine::new(options).run_str(source, origin)
}
