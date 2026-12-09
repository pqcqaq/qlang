//! Parser for the host ABI single source (`.abi`).
//!
//! The grammar is line oriented:
//!
//! ```text
//! # header: comments only ('#' lines, blank lines)
//! [functions]
//! name | ret | params | platforms | owner | doc
//! [errno]
//! NAME | value
//! ```
//!
//! * a function row has six `|`-separated columns; the doc column is the last
//!   one and may itself contain `|`;
//! * `ret` is `i64` or `void`;
//! * a parameter is `name:type` with `type` in `i64`, `bytes`, `buf`, `ptr`;
//! * `platforms` is a comma separated list of `all`, `host`, `bare`, `posix`,
//!   `win32`; `all` must be alone;
//! * an errno row has two columns, the error name and its positive value; rows
//!   must be strictly ascending by value.
//!
//! Every error is reported with its 1-based source line. Cross-row checks
//! (duplicate names, ascending errno table, doc references to unknown errnos)
//! run only when the row-level pass is clean, so a malformed row never causes a
//! cascade of misleading follow-up errors.

use crate::model::{Abi, Errno, Function, Param, ParamType, Platform, PlatformSet, RetType};

/// One parse error, tied to a 1-based source line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub line: usize,
    pub message: String,
}

impl Diagnostic {
    fn new(line: usize, message: impl Into<String>) -> Self {
        Self {
            line,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for Diagnostic {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "line {}: {}", self.line, self.message)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Functions,
    Errno,
}

/// Parse a `.abi` document. On success the declaration order of the source is
/// preserved, which is what makes the generated artifacts deterministic.
pub fn parse(text: &str, source_name: &str) -> Result<Abi, Vec<Diagnostic>> {
    // A UTF-8 BOM is not part of the grammar; tolerate editors that add one.
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut diagnostics = Vec::new();
    let mut section: Option<Section> = None;
    let mut functions = Vec::new();
    let mut errnos = Vec::new();

    for (index, raw) in text.lines().enumerate() {
        let line = index + 1;
        let text_line = raw.strip_suffix('\r').unwrap_or(raw);
        let trimmed = text_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }

        if trimmed.starts_with('[') {
            match section_header(trimmed) {
                Some("functions") => {
                    if section == Some(Section::Functions) {
                        diagnostics.push(Diagnostic::new(line, "duplicate `[functions]` section"));
                    } else if section == Some(Section::Errno) {
                        diagnostics.push(Diagnostic::new(
                            line,
                            "`[functions]` must come before `[errno]`",
                        ));
                    } else {
                        section = Some(Section::Functions);
                    }
                }
                Some("errno") => {
                    if section == Some(Section::Errno) {
                        diagnostics.push(Diagnostic::new(line, "duplicate `[errno]` section"));
                    } else if section.is_none() {
                        diagnostics.push(Diagnostic::new(
                            line,
                            "missing `[functions]` section before `[errno]`",
                        ));
                        section = Some(Section::Errno);
                    } else {
                        section = Some(Section::Errno);
                    }
                }
                Some(other) => diagnostics.push(Diagnostic::new(
                    line,
                    format!("unknown section `[{other}]` (only `[functions]` and `[errno]` exist)"),
                )),
                None => diagnostics.push(Diagnostic::new(
                    line,
                    "malformed section header (write `[functions]` or `[errno]`)",
                )),
            }
            continue;
        }

        match section {
            None => diagnostics.push(Diagnostic::new(
                line,
                "content outside a section (the header is comments only; start with `[functions]`)",
            )),
            Some(Section::Functions) => match parse_function(trimmed, line) {
                Ok(function) => functions.push(function),
                Err(diagnostic) => diagnostics.push(diagnostic),
            },
            Some(Section::Errno) => match parse_errno(trimmed, line) {
                Ok(errno) => errnos.push(errno),
                Err(diagnostic) => diagnostics.push(diagnostic),
            },
        }
    }

    if diagnostics.is_empty() {
        cross_validate(&functions, &errnos, &mut diagnostics);
    }

    if !diagnostics.is_empty() {
        diagnostics.sort_by_key(|diagnostic| diagnostic.line);
        return Err(diagnostics);
    }

    Ok(Abi {
        source_name: source_name.to_string(),
        functions,
        errnos,
    })
}

/// Text between `[` and `]`, if the line is exactly a section header.
fn section_header(trimmed: &str) -> Option<&str> {
    trimmed.strip_prefix('[')?.strip_suffix(']').map(str::trim)
}

fn parse_function(text: &str, line: usize) -> Result<Function, Diagnostic> {
    let cells: Vec<&str> = text.splitn(6, '|').map(str::trim).collect();
    if cells.len() != 6 {
        return Err(Diagnostic::new(
            line,
            format!(
                "[functions] row needs 6 `|`-separated columns \
                 (name | ret | params | platforms | owner | doc), found {}",
                cells.len()
            ),
        ));
    }

    let name_cell = cells[0];
    if name_cell.contains('(') || name_cell.contains(')') {
        return Err(Diagnostic::new(
            line,
            format!(
                "function name `{name_cell}` must be the bare symbol name \
                 (no `()`; parameters go in the params column)"
            ),
        ));
    }
    validate_identifier(name_cell, line, "function name")?;
    let name = name_cell;

    let ret = match cells[1] {
        "i64" => RetType::I64,
        "void" => RetType::Void,
        "" => {
            return Err(Diagnostic::new(
                line,
                "missing return type (write `i64` or `void`)",
            ));
        }
        other => {
            return Err(Diagnostic::new(
                line,
                format!("unknown return type `{other}` (only `i64` and `void` exist)"),
            ));
        }
    };

    let params = parse_params(cells[2], line)?;
    let platforms = parse_platforms(cells[3], line)?;

    let owner = cells[4];
    if owner.is_empty() {
        return Err(Diagnostic::new(
            line,
            "missing owner (the host-layer slice, for example `mem` or `fs`)",
        ));
    }
    if !owner
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || character == '_' || character == '-')
    {
        return Err(Diagnostic::new(
            line,
            format!("owner `{owner}` must be a plain word (letters, digits, `_` or `-`)"),
        ));
    }

    Ok(Function {
        name: name.to_string(),
        ret,
        params,
        platforms,
        owner: owner.to_string(),
        doc: cells[5].to_string(),
        line,
    })
}

fn parse_params(cell: &str, line: usize) -> Result<Vec<Param>, Diagnostic> {
    if cell.is_empty() {
        return Ok(Vec::new());
    }

    let mut params: Vec<Param> = Vec::new();
    for chunk in cell.split(',') {
        let chunk = chunk.trim();
        if chunk.is_empty() {
            return Err(Diagnostic::new(
                line,
                "empty parameter (drop the extra comma, or leave the params column empty)",
            ));
        }
        let (name, ty) = chunk.split_once(':').ok_or_else(|| {
            Diagnostic::new(
                line,
                format!("parameter `{chunk}` must be written as `name:type`"),
            )
        })?;
        let name = name.trim();
        let ty = ty.trim();
        validate_identifier(name, line, "parameter name")?;
        let ty = ParamType::parse(ty).ok_or_else(|| {
            Diagnostic::new(
                line,
                format!(
                    "unknown parameter type `{ty}` for `{name}` \
                     (only `i64`, `bytes`, `buf` and `ptr` exist)"
                ),
            )
        })?;
        if params.iter().any(|existing| existing.name == name) {
            return Err(Diagnostic::new(
                line,
                format!("duplicate parameter name `{name}`"),
            ));
        }
        params.push(Param {
            name: name.to_string(),
            ty,
            line,
        });
    }
    Ok(params)
}

fn parse_platforms(cell: &str, line: usize) -> Result<PlatformSet, Diagnostic> {
    if cell.is_empty() {
        return Err(Diagnostic::new(
            line,
            "missing platform tags (use `all` for every platform)",
        ));
    }

    let mut tags: Vec<Platform> = Vec::new();
    for chunk in cell.split(',') {
        let chunk = chunk.trim();
        let platform = Platform::parse(chunk).ok_or_else(|| {
            Diagnostic::new(
                line,
                format!(
                    "unknown platform `{chunk}` \
                     (only `all`, `host`, `bare`, `posix` and `win32` exist)"
                ),
            )
        })?;
        if tags.contains(&platform) {
            return Err(Diagnostic::new(
                line,
                format!("duplicate platform `{chunk}`"),
            ));
        }
        tags.push(platform);
    }

    if tags.contains(&Platform::All) && tags.len() > 1 {
        return Err(Diagnostic::new(
            line,
            "`all` must not be combined with other platform tags",
        ));
    }

    Ok(PlatformSet::new(tags))
}

fn parse_errno(text: &str, line: usize) -> Result<Errno, Diagnostic> {
    let cells: Vec<&str> = text.splitn(3, '|').map(str::trim).collect();
    if cells.len() < 2 {
        return Err(Diagnostic::new(
            line,
            "[errno] row needs 2 `|`-separated columns (NAME | value)",
        ));
    }
    if cells.len() == 3 && !cells[2].is_empty() {
        return Err(Diagnostic::new(
            line,
            format!("unexpected extra `[errno]` column `{}`", cells[2]),
        ));
    }

    let name = cells[0];
    validate_identifier(name, line, "errno name")?;
    let value_text = cells[1];
    let value: i64 = value_text.parse().map_err(|_| {
        Diagnostic::new(
            line,
            format!("errno value `{value_text}` is not an integer"),
        )
    })?;
    if value <= 0 || value > i64::from(i32::MAX) {
        return Err(Diagnostic::new(
            line,
            format!("errno value {value} must be positive and fit in an `int`"),
        ));
    }

    Ok(Errno {
        name: name.to_string(),
        value,
        line,
    })
}

fn validate_identifier(name: &str, line: usize, what: &str) -> Result<(), Diagnostic> {
    let mut characters = name.chars();
    let valid = match characters.next() {
        Some(first) if first.is_ascii_alphabetic() || first == '_' => {
            characters.all(|character| character.is_ascii_alphanumeric() || character == '_')
        }
        _ => false,
    };
    if valid {
        Ok(())
    } else {
        Err(Diagnostic::new(
            line,
            format!("{what} `{name}` is not a valid C/Qlang identifier"),
        ))
    }
}

fn cross_validate(functions: &[Function], errnos: &[Errno], diagnostics: &mut Vec<Diagnostic>) {
    let mut seen_functions: Vec<&str> = Vec::new();
    for function in functions {
        if seen_functions.contains(&function.name.as_str()) {
            diagnostics.push(Diagnostic::new(
                function.line,
                format!("duplicate function name `{}`", function.name),
            ));
        } else {
            seen_functions.push(&function.name);
        }
    }

    let mut seen_errnos: Vec<&str> = Vec::new();
    for errno in errnos {
        if seen_errnos.contains(&errno.name.as_str()) {
            diagnostics.push(Diagnostic::new(
                errno.line,
                format!("duplicate errno name `{}`", errno.name),
            ));
        } else {
            seen_errnos.push(&errno.name);
        }
    }

    for pair in errnos.windows(2) {
        if pair[0].value >= pair[1].value {
            diagnostics.push(Diagnostic::new(
                pair[1].line,
                format!(
                    "the errno table must be strictly ascending by value: \
                     `{}` = {} follows `{}` = {}",
                    pair[1].name, pair[1].value, pair[0].name, pair[0].value
                ),
            ));
        }
    }

    for function in functions {
        for reference in crate::model::errno_refs_in_doc(&function.doc) {
            if !errnos.iter().any(|errno| errno.name == reference) {
                diagnostics.push(Diagnostic::new(
                    function.line,
                    format!(
                        "function `{}` refers to errno `-{reference}` in its doc, \
                         but `{reference}` is not declared in `[errno]`",
                        function.name
                    ),
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINIMAL: &str = "\
# a tiny ABI used by the unit tests
[functions]
a | i64 | | all | mem | 分配
b | void | p:ptr | host,win32 | mem | 释放 p
c | i64 | n:i64,data:bytes,out:buf | all | io | 写 n 字节 -ENOENT
[errno]
ENOENT | 2
EINVAL | 22
";

    fn parse_ok(text: &str) -> Abi {
        match parse(text, "test.abi") {
            Ok(abi) => abi,
            Err(diagnostics) => panic!("unexpected parse errors: {diagnostics:?}"),
        }
    }

    fn parse_error(text: &str) -> String {
        match parse(text, "test.abi") {
            Ok(_) => panic!("expected a parse error"),
            Err(diagnostics) => {
                assert!(!diagnostics.is_empty(), "an error must carry a diagnostic");
                diagnostics
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("; ")
            }
        }
    }

    #[test]
    fn parses_a_minimal_document() {
        let abi = parse_ok(MINIMAL);
        assert_eq!(abi.source_name, "test.abi");
        assert_eq!(abi.functions.len(), 3);
        assert_eq!(abi.errnos.len(), 2);

        let a = &abi.functions[0];
        assert_eq!(a.name, "a");
        assert_eq!(a.ret, RetType::I64);
        assert!(a.params.is_empty());
        assert!(a.platforms.is_all());
        assert_eq!(a.owner, "mem");
        assert_eq!(a.doc, "分配");
        assert_eq!(a.line, 3);

        let b = &abi.functions[1];
        assert_eq!(b.ret, RetType::Void);
        assert_eq!(b.params[0].ty, ParamType::Ptr);
        assert_eq!(b.platforms.to_string(), "host,win32");

        let c = &abi.functions[2];
        assert_eq!(c.params.len(), 3);
        assert_eq!(c.params[1].ty, ParamType::Bytes);
        assert_eq!(c.params[2].ty, ParamType::Buf);
        assert_eq!(abi.errno("ENOENT").unwrap().value, 2);
    }

    #[test]
    fn accepts_crlf_bom_and_trailing_whitespace() {
        let text = "\u{feff}# header \r\n[functions] \r\na | i64 | | all | mem | 分配 \r\n[errno] \r\nENOENT | 2 \r\n";
        let abi = parse_ok(text);
        assert_eq!(abi.functions.len(), 1);
        assert_eq!(abi.errnos.len(), 1);
    }

    #[test]
    fn doc_may_contain_pipes() {
        let abi = parse_ok("[functions]\na | i64 | | all | mem | a | b\n");
        assert_eq!(abi.functions[0].doc, "a | b");
    }

    #[test]
    fn rejects_content_before_the_first_section() {
        let message = parse_error("stray | i64 | | all | mem | x\n");
        assert!(message.contains("outside a section"), "{message}");
    }

    #[test]
    fn rejects_wrong_column_count() {
        let message = parse_error("[functions]\na | i64 | all | mem\n");
        assert!(message.contains("6 `|`-separated columns"), "{message}");
    }

    #[test]
    fn rejects_name_with_parentheses() {
        let message = parse_error("[functions]\nalloc(x) | i64 | | all | mem | x\n");
        assert!(message.contains("bare symbol name"), "{message}");
    }

    #[test]
    fn rejects_unknown_return_type() {
        let message = parse_error("[functions]\na | i32 | | all | mem | x\n");
        assert!(message.contains("unknown return type `i32`"), "{message}");
    }

    #[test]
    fn rejects_unknown_parameter_type() {
        let message = parse_error("[functions]\na | i64 | p:u8 | all | mem | x\n");
        assert!(message.contains("unknown parameter type `u8`"), "{message}");
    }

    #[test]
    fn rejects_parameter_without_type() {
        let message = parse_error("[functions]\na | i64 | p | all | mem | x\n");
        assert!(message.contains("`name:type`"), "{message}");
    }

    #[test]
    fn rejects_duplicate_parameter() {
        let message = parse_error("[functions]\na | i64 | p:i64,p:i64 | all | mem | x\n");
        assert!(
            message.contains("duplicate parameter name `p`"),
            "{message}"
        );
    }

    #[test]
    fn rejects_unknown_platform() {
        let message = parse_error("[functions]\na | i64 | | linux | mem | x\n");
        assert!(message.contains("unknown platform `linux`"), "{message}");
    }

    #[test]
    fn rejects_all_combined_with_other_platforms() {
        let message = parse_error("[functions]\na | i64 | | all,posix | mem | x\n");
        assert!(message.contains("`all` must not be combined"), "{message}");
    }

    #[test]
    fn rejects_missing_platform() {
        let message = parse_error("[functions]\na | i64 | | | mem | x\n");
        assert!(message.contains("missing platform tags"), "{message}");
    }

    #[test]
    fn rejects_duplicate_function() {
        let message =
            parse_error("[functions]\na | i64 | | all | mem | x\na | i64 | | all | mem | y\n");
        assert!(message.contains("duplicate function name `a`"), "{message}");
    }

    #[test]
    fn rejects_unknown_section() {
        let message = parse_error("[structs]\n");
        assert!(message.contains("unknown section `[structs]`"), "{message}");
    }

    #[test]
    fn rejects_errno_without_value() {
        let message = parse_error("[functions]\na | i64 | | all | mem | x\n[errno]\nENOENT\n");
        assert!(message.contains("2 `|`-separated columns"), "{message}");
    }

    #[test]
    fn rejects_non_positive_errno_value() {
        let message = parse_error("[functions]\na | i64 | | all | mem | x\n[errno]\nENOENT | 0\n");
        assert!(message.contains("must be positive"), "{message}");
    }

    #[test]
    fn rejects_descending_errno_table() {
        let message = parse_error(
            "[functions]\na | i64 | | all | mem | x\n[errno]\nENOENT | 22\nEINVAL | 2\n",
        );
        assert!(message.contains("strictly ascending"), "{message}");
    }

    #[test]
    fn rejects_duplicate_errno() {
        let message = parse_error(
            "[functions]\na | i64 | | all | mem | x\n[errno]\nENOENT | 2\nENOENT | 3\n",
        );
        assert!(
            message.contains("duplicate errno name `ENOENT`"),
            "{message}"
        );
    }

    #[test]
    fn rejects_doc_reference_to_undeclared_errno() {
        let message = parse_error("[functions]\na | i64 | | all | mem | 失败 -ENOENT\n");
        assert!(message.contains("not declared in `[errno]`"), "{message}");
    }

    #[test]
    fn rejects_functions_after_errno_section() {
        let message = parse_error(
            "[functions]\na | i64 | | all | mem | x\n[errno]\nENOENT | 2\n[functions]\n",
        );
        assert!(
            message.contains("`[functions]` must come before"),
            "{message}"
        );
    }
}
