//! 预处理引擎：逐文件处理、条件栈、宏表、包含解析与源映射记录。
//!
//! 输出约定：**每个源文件物理行恰好对应一行输出**。指令行、被条件编译跳过的行
//! 都输出为空行；`#include` 行输出空行，随后插入被包含文件的输出。因此
//! 输出行号与源行号只差“之前插入的被包含文件行数”，源映射逐行记录来源。

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::diag::Diagnostic;
use crate::expr::{self, MacroLookup};
use crate::include::{canonical_or_lexical, display_path, lexical_normalize, resolve_include};
use crate::macros::{MacroTable, expand_line, include_guard_start, is_meaningful_line};
use crate::parser::{self, Directive};
use crate::sourcemap::SourceMap;
use crate::text::{char_column, split_lines, strip_bom};
use crate::{Arch, Options, Platform, Preprocessed};

/// v1 不允许作为宏名出现的名字（`defined` 是表达式关键字；`__FILE__`/`__LINE__`
/// 只出现在诊断里，见 README）。
const RESERVED_MACRO_NAMES: [&str; 3] = ["defined", "__FILE__", "__LINE__"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CondKind {
    If,
    Ifdef,
    Ifndef,
}

/// 一个打开的条件分支。
struct CondFrame {
    kind: CondKind,
    name: Option<String>,
    /// 当前分支是否参与输出（父分支活动 && 本分支条件成立）。
    active: bool,
    /// 外层分支是否活动（`#elif`/`#else` 重新判断时用）。
    parent_active: bool,
    /// 同组里是否已有分支成立（决定后续 `#elif`/`#else` 是否活动）。
    taken: bool,
    seen_else: bool,
    /// `#if`/`#ifdef`/`#ifndef` 所在行号（未闭合诊断用）。
    line: usize,
}

/// 一次文件处理（包含栈里的一帧）。
struct Frame {
    /// 打开文件时用的路径（相对包含解析的基准）。
    absolute: PathBuf,
    /// 规范化路径，用于循环/重复包含判定。
    canonical: PathBuf,
    /// 面向用户的显示路径。
    display: String,
    lines: Vec<String>,
    index: usize,
    conditions: Vec<CondFrame>,
    block_comment: bool,
    /// 包含保护候选宏（文件第一行有意义内容是 `#ifndef NAME` 时）。
    guard_candidate: Option<String>,
    /// 包含保护的 `#endif` 是否在文件末尾正常收尾。
    guard_closed: bool,
    saw_meaningful: bool,
    pragma_once: bool,
}

impl Frame {
    fn new(absolute: PathBuf, canonical: PathBuf, display: String, lines: Vec<String>) -> Self {
        Frame {
            absolute,
            canonical,
            display,
            lines,
            index: 0,
            conditions: Vec::new(),
            block_comment: false,
            guard_candidate: None,
            guard_closed: false,
            saw_meaningful: false,
            pragma_once: false,
        }
    }
}

pub(crate) struct Engine<'a> {
    options: &'a Options,
    cwd: PathBuf,
    macros: MacroTable,
    text: String,
    sourcemap: SourceMap,
    diagnostics: Vec<Diagnostic>,
    frames: Vec<Frame>,
    /// 设置过 `#pragma once` 的文件。
    once_files: HashSet<PathBuf>,
    /// 识别出的包含保护：文件路径 → 保护宏名。
    include_guards: HashMap<PathBuf, String>,
}

impl<'a> Engine<'a> {
    pub(crate) fn new(options: &'a Options) -> Self {
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let mut engine = Engine {
            options,
            cwd: canonical_or_lexical(&cwd),
            macros: MacroTable::new(),
            text: String::new(),
            sourcemap: SourceMap::new(String::new()),
            diagnostics: Vec::new(),
            frames: Vec::new(),
            once_files: HashSet::new(),
            include_guards: HashMap::new(),
        };
        if options.builtin_macros {
            engine.define_builtins();
        }
        // `-D` 在最后应用，可以覆盖内置宏。
        for (name, value) in &options.defines {
            engine.macros.define_silent(name, value.clone());
        }
        engine
    }

    /// 处理一个入口文件。
    pub(crate) fn run_file(mut self, path: &Path) -> Result<Preprocessed, Vec<Diagnostic>> {
        let absolute = if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.cwd.join(path)
        };
        let absolute = lexical_normalize(&absolute);
        let display = match fs::canonicalize(&absolute) {
            Ok(canonical) => display_path(&canonical, &self.cwd),
            Err(_) => display_path(&absolute, &self.cwd),
        };
        let Some(lines) = self.read_source(&absolute, &display) else {
            return Err(self.diagnostics);
        };
        let canonical = canonical_or_lexical(&absolute);
        self.sourcemap = SourceMap::new(display.clone());
        self.process_file(absolute, canonical, display, lines);
        self.finish()
    }

    /// 处理一段内存源码（测试与工具用）。
    pub(crate) fn run_str(
        mut self,
        source: &str,
        origin: &str,
    ) -> Result<Preprocessed, Vec<Diagnostic>> {
        let display = origin.to_string();
        let origin_path = Path::new(origin);
        let absolute = if origin_path.is_absolute() {
            origin_path.to_path_buf()
        } else {
            self.cwd.join(origin_path)
        };
        let absolute = lexical_normalize(&absolute);
        let canonical = canonical_or_lexical(&absolute);
        self.sourcemap = SourceMap::new(display.clone());
        self.process_file(
            absolute,
            canonical,
            display,
            split_lines(strip_bom(source))
                .into_iter()
                .map(str::to_string)
                .collect(),
        );
        self.finish()
    }

    fn finish(self) -> Result<Preprocessed, Vec<Diagnostic>> {
        if self.diagnostics.is_empty() {
            Ok(Preprocessed {
                text: self.text,
                sourcemap: self.sourcemap,
            })
        } else {
            Err(self.diagnostics)
        }
    }

    fn read_source(&mut self, path: &Path, display: &str) -> Option<Vec<String>> {
        match fs::read_to_string(path) {
            Ok(contents) => Some(
                split_lines(strip_bom(&contents))
                    .into_iter()
                    .map(str::to_string)
                    .collect(),
            ),
            Err(error) => {
                self.diagnostics.push(Diagnostic::new(
                    display.to_string(),
                    1,
                    1,
                    format!("无法读取文件 \"{display}\"：{error}"),
                ));
                None
            }
        }
    }

    fn define_builtins(&mut self) {
        // 只定义“当前生效”的平台/架构宏（值为 "1"）。不生效的候选宏保持未定义，
        // 这样 `#ifdef X` 与 `#if defined(X)` 的判定一致；`#if` 里未定义宏按 0 处理。
        let platform_suffix = match self.options.platform {
            Platform::Windows => "WINDOWS",
            Platform::Linux => "LINUX",
            Platform::MacOs => "MACOS",
            Platform::Bare => "BARE",
        };
        for prefix in ["QLANG_PLATFORM_", "QLANG_OS_", "QL_OS_"] {
            self.macros
                .define_silent(&format!("{prefix}{platform_suffix}"), "1".to_string());
        }

        let arch_suffix = match self.options.arch {
            Arch::X86_64 => Some("X86_64"),
            Arch::Aarch64 => Some("AARCH64"),
            Arch::Unknown => None,
        };
        if let Some(suffix) = arch_suffix {
            for prefix in ["QLANG_ARCH_", "QL_ARCH_"] {
                self.macros
                    .define_silent(&format!("{prefix}{suffix}"), "1".to_string());
            }
        }

        if self.options.platform == Platform::Bare {
            self.macros
                .define_silent("QLANG_TARGET_BARE", "1".to_string());
            self.macros.define_silent("QL_TARGET_BARE", "1".to_string());
        } else {
            for prefix in ["QLANG_FEATURE_", "QL_FEATURE_"] {
                for feature_name in ["THREADS", "FS", "CONSOLE"] {
                    self.macros
                        .define_silent(&format!("{prefix}{feature_name}"), "1".to_string());
                }
            }
        }

        self.macros.define_silent("QLANG", "1".to_string());
        self.macros
            .define_silent("QL_PREPROCESSOR", "1".to_string());
    }

    fn process_file(
        &mut self,
        absolute: PathBuf,
        canonical: PathBuf,
        display: String,
        lines: Vec<String>,
    ) {
        self.frames
            .push(Frame::new(absolute, canonical, display, lines));
        loop {
            let Some((line, number)) = self.current_line() else {
                break;
            };
            self.process_line(&line, number);
        }
        self.finish_file();
    }

    fn current_line(&mut self) -> Option<(String, usize)> {
        let frame = self.frames.last_mut()?;
        let line = frame.lines.get(frame.index)?.clone();
        frame.index += 1;
        Some((line, frame.index))
    }

    fn finish_file(&mut self) {
        let Some(frame) = self.frames.pop() else {
            return;
        };
        if let Some(condition) = frame.conditions.last() {
            self.diagnostics.push(Diagnostic::new(
                frame.display.clone(),
                condition.line,
                1,
                "条件指令没有对应的 #endif".to_string(),
            ));
        }
        if self.options.include_guard_detection
            && !frame.pragma_once
            && frame.guard_closed
            && let Some(name) = frame.guard_candidate.as_deref()
            && self.macros.is_defined(name)
        {
            self.include_guards
                .insert(frame.canonical.clone(), name.to_string());
        }
    }

    fn process_line(&mut self, line: &str, line_number: usize) {
        let frame_index = self.frames.len() - 1;

        // 包含保护检测：只看文件第一行有意义的内容。
        {
            let frame = &mut self.frames[frame_index];
            if !frame.saw_meaningful && is_meaningful_line(line) {
                frame.saw_meaningful = true;
                if let Some(name) = include_guard_start(line) {
                    frame.guard_candidate = Some(name.to_string());
                }
            }
        }

        let display = self.frames[frame_index].display.clone();
        let active = self.frames[frame_index]
            .conditions
            .last()
            .map(|condition| condition.active)
            .unwrap_or(true);

        if !parser::is_directive_line(line) {
            self.sourcemap.push(display.clone(), line_number);
            if !active {
                self.text.push('\n');
                return;
            }
            let expanded = {
                let macros = &self.macros;
                let frame = &mut self.frames[frame_index];
                expand_line(line, macros, &mut frame.block_comment)
            };
            self.text.push_str(&expanded);
            self.text.push('\n');
            return;
        }

        if !active {
            let keyword = parser::directive_keyword(line).unwrap_or("");
            if matches!(
                keyword,
                "if" | "ifdef" | "ifndef" | "elif" | "else" | "endif"
            ) {
                match parser::parse(line) {
                    Ok(directive) => {
                        self.emit_blank(&display, line_number);
                        self.handle_conditional(&display, line_number, directive);
                    }
                    Err(error) => {
                        self.emit_blank(&display, line_number);
                        self.push_parse_error(&display, line_number, &error);
                    }
                }
            } else {
                self.emit_blank(&display, line_number);
            }
            return;
        }

        match parser::parse(line) {
            Ok(directive) => {
                self.emit_blank(&display, line_number);
                if is_conditional(&directive) {
                    self.handle_conditional(&display, line_number, directive);
                } else {
                    self.handle_directive(&directive, &display, line_number);
                }
            }
            Err(error) => {
                self.emit_blank(&display, line_number);
                self.push_parse_error(&display, line_number, &error);
            }
        }
    }

    fn emit_blank(&mut self, display: &str, line_number: usize) {
        self.sourcemap.push(display.to_string(), line_number);
        self.text.push('\n');
    }

    fn push_parse_error(&mut self, display: &str, line_number: usize, error: &parser::ParseError) {
        self.diagnostics.push(Diagnostic::new(
            display.to_string(),
            line_number,
            error.column as usize,
            format!("预处理指令错误：{}", error.message),
        ));
    }

    fn push_diag(&mut self, display: &str, line_number: usize, column: u32, message: String) {
        self.diagnostics.push(Diagnostic::new(
            display.to_string(),
            line_number,
            column as usize,
            message,
        ));
    }

    fn handle_directive(&mut self, directive: &Directive, display: &str, line_number: usize) {
        match directive {
            Directive::Include { path, column } => {
                self.handle_include(path, display, line_number, *column);
            }
            Directive::Define {
                name,
                value,
                column,
            } => {
                if RESERVED_MACRO_NAMES.contains(&name.as_str()) {
                    let message = if name == "defined" {
                        "不能定义宏 \"defined\"".to_string()
                    } else {
                        format!("\"{name}\" 只作为诊断信息提供，v1 不支持把它定义成宏")
                    };
                    self.push_diag(display, line_number, *column, message);
                    return;
                }
                if let Err(message) =
                    self.macros
                        .define_at(name, value.clone(), display, line_number)
                {
                    self.push_diag(display, line_number, *column, message);
                }
            }
            Directive::Undef { name } => {
                if RESERVED_MACRO_NAMES.contains(&name.as_str()) {
                    self.push_diag(
                        display,
                        line_number,
                        1,
                        format!("不能取消定义保留名字 \"{name}\""),
                    );
                    return;
                }
                self.macros.undefine(name);
            }
            Directive::Error { message, column } => {
                self.push_diag(display, line_number, *column, message.clone());
            }
            Directive::PragmaOnce => {
                let frame = self.frames.last_mut().expect("处理指令时一定有当前文件");
                frame.pragma_once = true;
                let canonical = frame.canonical.clone();
                self.once_files.insert(canonical);
            }
            Directive::PragmaOther { .. } | Directive::Null => {}
            // 条件指令由 handle_conditional 统一处理，不应走到这里。
            Directive::If { .. }
            | Directive::Ifdef { .. }
            | Directive::Ifndef { .. }
            | Directive::Elif { .. }
            | Directive::Else
            | Directive::Endif => {}
        }
    }

    fn handle_include(&mut self, requested: &str, display: &str, line_number: usize, column: u32) {
        let frame_index = self.frames.len() - 1;
        let including_absolute = self.frames[frame_index].absolute.clone();
        let resolved =
            match resolve_include(requested, &including_absolute, &self.options.include_dirs) {
                Ok(path) => path,
                Err(message) => {
                    // 找不到头文件是「这条指令没配好」：列指向 directive 起点（`#`，第 1 列），
                    // 与 README 的 `文件:行:列` 示例一致。路径字面量的列对用户定位没有帮助，
                    // 行号已经足够说明是哪条 `#include`。
                    self.push_diag(display, line_number, 1, message);
                    return;
                }
            };
        let canonical = match fs::canonicalize(&resolved) {
            Ok(canonical) => canonical,
            Err(error) => {
                self.push_diag(
                    display,
                    line_number,
                    column,
                    format!("无法读取头文件 \"{requested}\"：{error}"),
                );
                return;
            }
        };

        if self.once_files.contains(&canonical) {
            return;
        }
        if let Some(guard) = self.include_guards.get(&canonical).cloned()
            && self.macros.is_defined(&guard)
        {
            return;
        }
        if let Some(position) = self
            .frames
            .iter()
            .position(|frame| frame.canonical == canonical)
        {
            let mut chain: Vec<String> = self.frames[position..]
                .iter()
                .map(|frame| frame.display.clone())
                .collect();
            chain.push(display_path(&canonical, &self.cwd));
            self.push_diag(
                display,
                line_number,
                column,
                format!("检测到循环包含：{}", chain.join(" -> ")),
            );
            return;
        }
        if self.frames.len() >= self.options.max_include_depth {
            self.push_diag(
                display,
                line_number,
                column,
                format!(
                    "包含层级超过上限 {}（可能存在包含链过深）",
                    self.options.max_include_depth
                ),
            );
            return;
        }

        let included_display = display_path(&canonical, &self.cwd);
        let Some(lines) = self.read_source(&canonical, &included_display) else {
            return;
        };
        self.process_file(canonical.clone(), canonical, included_display, lines);
    }

    fn handle_conditional(&mut self, display: &str, line_number: usize, directive: Directive) {
        // 当前分支是否活动：决定开头的 `#if`/`#ifdef`/`#ifndef` 是否求值。
        let current_active = self
            .frames
            .last()
            .and_then(|frame| frame.conditions.last())
            .map(|condition| condition.active)
            .unwrap_or(true);
        match directive {
            Directive::If { expression, column } => {
                let condition = if current_active {
                    match self.evaluate_expression(&expression, display, line_number, column) {
                        Some(value) => value != 0,
                        None => false,
                    }
                } else {
                    false
                };
                self.push_conditional(CondKind::If, None, condition, line_number);
            }
            Directive::Ifdef { name } => {
                let condition = current_active && self.macros.is_defined(&name);
                self.push_conditional(CondKind::Ifdef, Some(name), condition, line_number);
            }
            Directive::Ifndef { name } => {
                let condition = current_active && !self.macros.is_defined(&name);
                self.push_conditional(CondKind::Ifndef, Some(name), condition, line_number);
            }
            Directive::Elif { expression, column } => {
                let stack_empty = self
                    .frames
                    .last()
                    .map(|frame| frame.conditions.is_empty())
                    .unwrap_or(true);
                if stack_empty {
                    self.push_diag(
                        display,
                        line_number,
                        1,
                        "多余的 #elif：没有匹配的 #if".to_string(),
                    );
                    return;
                }
                // `#elif` 的“外层是否活动”指它所在条件组的父分支，而不是当前分支，
                // 否则 `#if 0 ... #elif 1` 永远无法激活后面的分支。
                let group_parent_active = self
                    .frames
                    .last()
                    .and_then(|frame| frame.conditions.last())
                    .map(|condition| condition.parent_active)
                    .unwrap_or(false);
                let seen_else = self
                    .frames
                    .last()
                    .and_then(|frame| frame.conditions.last())
                    .map(|condition| condition.seen_else)
                    .unwrap_or(false);
                if seen_else {
                    self.push_diag(
                        display,
                        line_number,
                        1,
                        "#else 之后不能再出现 #elif".to_string(),
                    );
                    return;
                }
                let condition = if group_parent_active {
                    match self.evaluate_expression(&expression, display, line_number, column) {
                        Some(value) => value != 0,
                        None => false,
                    }
                } else {
                    false
                };
                let frame = self.frames.last_mut().expect("上面已检查");
                let condition_frame = frame.conditions.last_mut().expect("上面已检查");
                let was_taken = condition_frame.taken;
                let parent_active = condition_frame.parent_active;
                condition_frame.active = parent_active && !was_taken && condition;
                if condition && parent_active {
                    condition_frame.taken = true;
                }
            }
            Directive::Else => {
                let stack_empty = self
                    .frames
                    .last()
                    .map(|frame| frame.conditions.is_empty())
                    .unwrap_or(true);
                if stack_empty {
                    self.push_diag(
                        display,
                        line_number,
                        1,
                        "多余的 #else：没有匹配的 #if".to_string(),
                    );
                    return;
                }
                let seen_else = self
                    .frames
                    .last()
                    .and_then(|frame| frame.conditions.last())
                    .map(|condition| condition.seen_else)
                    .unwrap_or(false);
                if seen_else {
                    self.push_diag(display, line_number, 1, "重复的 #else".to_string());
                    return;
                }
                let frame = self.frames.last_mut().expect("上面已检查");
                let condition_frame = frame.conditions.last_mut().expect("上面已检查");
                let was_taken = condition_frame.taken;
                let parent_active = condition_frame.parent_active;
                condition_frame.seen_else = true;
                condition_frame.active = parent_active && !was_taken;
                condition_frame.taken = true;
            }
            Directive::Endif => {
                let stack_empty = self
                    .frames
                    .last()
                    .map(|frame| frame.conditions.is_empty())
                    .unwrap_or(true);
                if stack_empty {
                    self.push_diag(
                        display,
                        line_number,
                        1,
                        "多余的 #endif：没有匹配的 #if".to_string(),
                    );
                    return;
                }
                let frame = self.frames.last_mut().expect("上面已检查");
                let closed = frame.conditions.pop().expect("上面已检查");
                if frame.conditions.is_empty()
                    && closed.kind == CondKind::Ifndef
                    && frame.guard_candidate.as_deref() == closed.name.as_deref()
                {
                    frame.guard_closed = true;
                }
            }
            _ => {}
        }
    }

    fn push_conditional(
        &mut self,
        kind: CondKind,
        name: Option<String>,
        condition: bool,
        line_number: usize,
    ) {
        let parent_active = self
            .frames
            .last()
            .and_then(|frame| frame.conditions.last())
            .map(|condition| condition.active)
            .unwrap_or(true);
        let frame = self.frames.last_mut().expect("条件指令一定有当前文件");
        frame.conditions.push(CondFrame {
            kind,
            name,
            active: parent_active && condition,
            parent_active,
            taken: condition,
            seen_else: false,
            line: line_number,
        });
    }

    fn evaluate_expression(
        &mut self,
        expression: &str,
        display: &str,
        line_number: usize,
        column: u32,
    ) -> Option<i64> {
        match expr::evaluate(expression, &self.macros) {
            Ok(value) => Some(value),
            Err(error) => {
                let column = column + char_column(expression, error.offset).saturating_sub(1);
                self.push_diag(
                    display,
                    line_number,
                    column,
                    format!("#if 表达式错误：{}", error.message),
                );
                None
            }
        }
    }
}

fn is_conditional(directive: &Directive) -> bool {
    matches!(
        directive,
        Directive::If { .. }
            | Directive::Ifdef { .. }
            | Directive::Ifndef { .. }
            | Directive::Elif { .. }
            | Directive::Else
            | Directive::Endif
    )
}

/// 让 `MacroTable` 直接满足表达式的宏查询接口。
impl MacroLookup for MacroTable {
    fn is_defined(&self, name: &str) -> bool {
        MacroTable::is_defined(self, name)
    }

    fn value(&self, name: &str) -> Option<&str> {
        MacroTable::value(self, name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;
    use crate::{Options, Platform, preprocess_file};

    fn temp_options() -> Options {
        Options::default()
    }

    /// 内存源码跑一遍（比 `crate::preprocess_str` 少传一个 `&Options`，测试里更顺手）。
    fn preprocess_str(source: &str, origin: &str) -> Result<Preprocessed, Vec<Diagnostic>> {
        Engine::new(&temp_options()).run_str(source, origin)
    }

    fn line_origin_is(
        result: &Preprocessed,
        generated_line: usize,
        file_suffix: &str,
        line: usize,
    ) {
        let (file, origin_line) = result
            .sourcemap
            .origin_of(generated_line)
            .unwrap_or_else(|| panic!("第 {generated_line} 行没有映射"));
        assert!(
            file.ends_with(file_suffix),
            "第 {generated_line} 行来源应为 {file_suffix}，实际 {file}"
        );
        assert_eq!(origin_line, line, "第 {generated_line} 行源行号不对");
    }

    #[test]
    fn includes_relative_file_and_maps_lines() {
        let temp = TempDir::new("engine-include");
        temp.file("a.qlh", "#define VALUE 7\nlet a = 1;\n");
        let main = temp.file("main.ql", "#include \"a.qlh\"\nlet y = VALUE;\n");
        let result = preprocess_file(&main, &temp_options()).expect("预处理应成功");

        assert_eq!(result.text, "\n\nlet a = 1;\nlet y = 7;\n");
        assert_eq!(result.sourcemap.generated_line_count(), 4);
        line_origin_is(&result, 1, "main.ql", 1);
        line_origin_is(&result, 2, "a.qlh", 1);
        line_origin_is(&result, 3, "a.qlh", 2);
        line_origin_is(&result, 4, "main.ql", 2);
    }

    #[test]
    fn handles_nested_includes_in_order() {
        let temp = TempDir::new("engine-nested");
        temp.file("b.qlh", "let b = 1;\n");
        temp.file("a.qlh", "let a = 1;\n#include \"b.qlh\"\nlet a2 = 2;\n");
        let main = temp.file("main.ql", "#include \"a.qlh\"\nlet main = 1;\n");
        let result = preprocess_file(&main, &temp_options()).expect("预处理应成功");
        assert_eq!(
            result.text,
            "\nlet a = 1;\n\nlet b = 1;\nlet a2 = 2;\nlet main = 1;\n"
        );
        line_origin_is(&result, 2, "a.qlh", 1);
        line_origin_is(&result, 4, "b.qlh", 1);
        line_origin_is(&result, 5, "a.qlh", 3);
        line_origin_is(&result, 6, "main.ql", 2);
    }

    #[test]
    fn searches_include_dirs() {
        let temp = TempDir::new("engine-include-dirs");
        let main = temp.file("src/main.ql", "#include \"shared.qlh\"\nlet x = 1;\n");
        temp.file("include/shared.qlh", "let shared = 1;\n");
        let mut options = temp_options();
        options.include_dirs = vec![temp.path.join("include")];
        let result = preprocess_file(&main, &options).expect("预处理应成功");
        assert!(result.text.contains("let shared = 1;"), "{}", result.text);

        let without_dirs = preprocess_file(&main, &temp_options());
        assert!(without_dirs.is_err(), "没有 -I 时应找不到头文件");
    }

    #[test]
    fn detects_include_cycle() {
        let temp = TempDir::new("engine-cycle");
        temp.file("a.qlh", "#include \"b.qlh\"\nlet a = 1;\n");
        temp.file("b.qlh", "#include \"a.qlh\"\nlet b = 1;\n");
        let main = temp.file("main.ql", "#include \"a.qlh\"\n");
        let diagnostics = preprocess_file(&main, &temp_options()).expect_err("循环包含应报错");
        let message = diagnostics
            .iter()
            .map(|diagnostic| diagnostic.message.as_str())
            .find(|message| message.contains("循环包含"))
            .expect("应有循环包含诊断");
        assert!(message.contains("a.qlh"), "{message}");
        assert!(message.contains("b.qlh"), "{message}");
    }

    #[test]
    fn detects_self_include_cycle() {
        let temp = TempDir::new("engine-self-cycle");
        let main = temp.file("main.ql", "#include \"main.ql\"\n");
        let diagnostics = preprocess_file(&main, &temp_options()).expect_err("自包含应报错");
        assert!(
            diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("循环包含")),
            "{diagnostics:?}"
        );
    }

    #[test]
    fn respects_pragma_once() {
        let temp = TempDir::new("engine-pragma-once");
        temp.file("once.qlh", "#pragma once\nlet only = 1;\n");
        let main = temp.file(
            "main.ql",
            "#include \"once.qlh\"\n#include \"once.qlh\"\nlet end = 1;\n",
        );
        let result = preprocess_file(&main, &temp_options()).expect("预处理应成功");
        assert_eq!(
            result.text.matches("let only = 1;").count(),
            1,
            "{}",
            result.text
        );
        assert!(result.text.contains("let end = 1;"), "{}", result.text);
    }

    #[test]
    fn optimizes_include_guards() {
        let temp = TempDir::new("engine-guard");
        temp.file(
            "guard.qlh",
            "#ifndef GUARD_QLH\n#define GUARD_QLH\nlet guarded = 1;\n#endif\n",
        );
        let main = temp.file(
            "main.ql",
            "#include \"guard.qlh\"\n#include \"guard.qlh\"\nlet end = 1;\n",
        );
        let result = preprocess_file(&main, &temp_options()).expect("预处理应成功");
        assert_eq!(
            result.text.matches("let guarded = 1;").count(),
            1,
            "{}",
            result.text
        );
    }

    #[test]
    fn reports_missing_include() {
        let temp = TempDir::new("engine-missing");
        let main = temp.file("main.ql", "#include \"nope.qlh\"\nlet x = 1;\n");
        let diagnostics = preprocess_file(&main, &temp_options()).expect_err("缺头文件应报错");
        let diagnostic = diagnostics
            .iter()
            .find(|diagnostic| diagnostic.message.contains("找不到头文件"))
            .expect("应有找不到头文件的诊断");
        assert_eq!(diagnostic.line, 1);
        // 列指向 directive 起点（`#`，第 1 列），不是路径字面量的引号处。
        assert_eq!(diagnostic.column, 1);
        assert!(diagnostic.file.ends_with("main.ql"), "{}", diagnostic.file);
    }

    #[test]
    fn skips_includes_in_inactive_groups() {
        let temp = TempDir::new("engine-inactive-include");
        let main = temp.file(
            "main.ql",
            "#if 0\n#include \"missing.qlh\"\n#error \"不应触发\"\n#endif\nlet x = 1;\n",
        );
        let result = preprocess_file(&main, &temp_options()).expect("非活动分支里的指令应被跳过");
        assert!(result.text.contains("let x = 1;"), "{}", result.text);
    }

    #[test]
    fn preserves_line_numbers_with_blank_lines() {
        let result = preprocess_str("#define A 1\nlet x = A;\n\nlet y = 2;\n", "inline.ql")
            .expect("预处理应成功");
        assert_eq!(result.text, "\nlet x = 1;\n\nlet y = 2;\n");
        assert_eq!(result.sourcemap.generated_line_count(), 4);
        assert_eq!(result.sourcemap.origin_of(2), Some(("inline.ql", 2)));
        assert_eq!(result.sourcemap.origin_of(4), Some(("inline.ql", 4)));
    }

    #[test]
    fn leaves_file_and_line_markers_alone() {
        let result = preprocess_str("let x = __FILE__;\nlet l = __LINE__;\n", "markers.ql")
            .expect("预处理应成功");
        assert_eq!(result.text, "let x = __FILE__;\nlet l = __LINE__;\n");
    }

    #[test]
    fn reports_error_directive() {
        let diagnostics = preprocess_str("#error \"不支持裸机\"\nlet x = 1;\n", "inline.ql")
            .expect_err("#error 应产生诊断");
        let diagnostic = &diagnostics[0];
        assert_eq!(diagnostic.file, "inline.ql");
        assert_eq!(diagnostic.line, 1);
        assert_eq!(diagnostic.message, "不支持裸机");
    }

    #[test]
    fn reports_unterminated_conditional_and_stray_directives() {
        let diagnostics =
            preprocess_str("#if 1\nlet x = 1;\n", "inline.ql").expect_err("未闭合条件应报错");
        assert!(
            diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("#endif")),
            "{diagnostics:?}"
        );

        let diagnostics = preprocess_str("#elif 1\n", "inline.ql").expect_err("多余 #elif 应报错");
        assert!(
            diagnostics[0].message.contains("多余的 #elif"),
            "{diagnostics:?}"
        );

        let diagnostics = preprocess_str("#endif\n", "inline.ql").expect_err("多余 #endif 应报错");
        assert!(
            diagnostics[0].message.contains("多余的 #endif"),
            "{diagnostics:?}"
        );
    }

    #[test]
    fn reports_conflicting_macro_redefinition() {
        let diagnostics = preprocess_str("#define A 1\n#define A 2\n", "inline.ql")
            .expect_err("冲突重定义应报错");
        assert!(diagnostics[0].message.contains("\"A\""), "{diagnostics:?}");
        assert!(diagnostics[0].message.contains("定义为"), "{diagnostics:?}");
    }

    #[test]
    fn evaluates_if_expressions() {
        let result = preprocess_str(
            "#if defined(QLANG) && (2 > 1) && !0\nlet ok = 1;\n#else\nlet bad = 1;\n#endif\n",
            "inline.ql",
        )
        .expect("预处理应成功");
        assert_eq!(result.text, "\nlet ok = 1;\n\n\n\n");
    }

    #[test]
    fn defines_platform_and_arch_builtins() {
        let source = "#ifdef QLANG_PLATFORM_WINDOWS\nlet win = 1;\n#endif\n#if defined(QLANG_OS_LINUX)\nlet linux = 1;\n#endif\n#if defined(QLANG_PLATFORM_WINDOWS) && defined(QLANG_PLATFORM_LINUX)\nlet both = 1;\n#endif\n";
        let mut options = temp_options();
        options.platform = Platform::Windows;
        let result = Engine::new(&options)
            .run_str(source, "inline.ql")
            .expect("预处理应成功");
        assert!(result.text.contains("let win = 1;"), "{}", result.text);
        assert!(!result.text.contains("let linux = 1;"), "{}", result.text);
        assert!(!result.text.contains("let both = 1;"), "{}", result.text);
    }

    #[test]
    fn applies_define_overrides() {
        let mut options = temp_options();
        options.defines = vec![
            ("FEATURE".to_string(), "2".to_string()),
            ("QLANG_PLATFORM_LINUX".to_string(), "1".to_string()),
        ];
        let result = Engine::new(&options)
            .run_str(
                "let value = FEATURE;\n#if defined(QLANG_PLATFORM_LINUX)\nlet linux = 1;\n#endif\n",
                "inline.ql",
            )
            .expect("预处理应成功");
        assert!(result.text.contains("let value = 2;"), "{}", result.text);
        assert!(result.text.contains("let linux = 1;"), "{}", result.text);
    }

    #[test]
    fn normalizes_crlf_and_strips_bom() {
        let result = preprocess_str("\u{feff}#define A 1\r\nlet x = A;\r\n", "crlf.ql")
            .expect("预处理应成功");
        assert_eq!(result.text, "\nlet x = 1;\n");
        assert!(!result.text.contains('\r'));
    }

    #[test]
    fn enforces_include_depth_limit() {
        let temp = TempDir::new("engine-depth");
        temp.file("a.qlh", "#include \"b.qlh\"\n");
        temp.file("b.qlh", "let b = 1;\n");
        let main = temp.file("main.ql", "#include \"a.qlh\"\n");
        let mut options = temp_options();
        options.max_include_depth = 1;
        let diagnostics = preprocess_file(&main, &options).expect_err("超过层级应报错");
        assert!(
            diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("包含层级")),
            "{diagnostics:?}"
        );
    }

    #[test]
    fn does_not_expand_inside_block_comments_across_lines() {
        let result =
            preprocess_str("#define A 1\n/* A\nA */ A\n", "comments.ql").expect("预处理应成功");
        assert_eq!(result.text, "\n/* A\nA */ 1\n");
    }
}
