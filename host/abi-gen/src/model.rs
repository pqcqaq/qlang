//! In-memory model of the host ABI single source (`host/abi/*.abi`).
//!
//! Everything here is plain data: the parser fills it, the generators render it,
//! and the contract test mirrors it. Rendering order is always declaration order
//! of the source file, so the generated artifacts are deterministic.

/// Return type of an ABI symbol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetType {
    /// `i64`: C `int64_t`; `>= 0` is success, `< 0` is `-errno`.
    I64,
    /// `void`: C `void`.
    Void,
}

impl RetType {
    /// Spelling of the type in a C declaration.
    pub fn c_name(self) -> &'static str {
        match self {
            Self::I64 => "int64_t",
            Self::Void => "void",
        }
    }

    /// Spelling of the type in a Qlang `extern "c"` declaration.
    pub fn ql_name(self) -> &'static str {
        match self {
            Self::I64 => "Int",
            Self::Void => "Void",
        }
    }
}

/// Parameter type in the `.abi` grammar.
///
/// `bytes` and `buf` each expand into a pointer plus an `int64_t` length or
/// capacity, matching the mapping documented in `host/abi/host-v1.abi`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamType {
    /// `i64`: one `int64_t` parameter.
    I64,
    /// `bytes`: `const uint8_t *name, int64_t name_len` (read-only buffer).
    Bytes,
    /// `buf`: `uint8_t *name, int64_t name_cap` (caller-owned output buffer).
    Buf,
    /// `ptr`: one `int64_t` raw address; the caller keeps it valid for the call.
    Ptr,
}

impl ParamType {
    /// Parse a type name from the single source.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "i64" => Some(Self::I64),
            "bytes" => Some(Self::Bytes),
            "buf" => Some(Self::Buf),
            "ptr" => Some(Self::Ptr),
            _ => None,
        }
    }

    /// Spelling of the type name in the single source.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::I64 => "i64",
            Self::Bytes => "bytes",
            Self::Buf => "buf",
            Self::Ptr => "ptr",
        }
    }
}

/// One declared parameter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Param {
    pub name: String,
    pub ty: ParamType,
    /// 1-based line in the `.abi` source, for diagnostics.
    pub line: usize,
}

/// A target platform tag from the `platforms` column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    /// Every platform the host is built for.
    All,
    /// Hosted (OS-backed) platforms.
    Host,
    /// Bare-metal targets.
    Bare,
    /// POSIX platforms (Linux, macOS, ...).
    Posix,
    /// Win32.
    Win32,
}

impl Platform {
    /// Canonical order used when rendering a platform set.
    pub const ORDER: [Platform; 5] = [
        Platform::All,
        Platform::Host,
        Platform::Bare,
        Platform::Posix,
        Platform::Win32,
    ];

    /// Parse one `platforms` column entry.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "all" => Some(Self::All),
            "host" => Some(Self::Host),
            "bare" => Some(Self::Bare),
            "posix" => Some(Self::Posix),
            "win32" => Some(Self::Win32),
            _ => None,
        }
    }

    /// Spelling used in the single source and in the generated docs.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Host => "host",
            Self::Bare => "bare",
            Self::Posix => "posix",
            Self::Win32 => "win32",
        }
    }

    /// Position in the canonical order.
    pub fn index(self) -> usize {
        Self::ORDER
            .iter()
            .position(|platform| *platform == self)
            .expect("ORDER lists every platform")
    }
}

/// A non-empty, duplicate-free set of platform tags in canonical order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformSet(Vec<Platform>);

impl PlatformSet {
    /// Build a set from the already validated tags. The caller guarantees that
    /// the set is non-empty, duplicate-free, and that `all` is alone.
    pub fn new(tags: Vec<Platform>) -> Self {
        let mut tags = tags;
        tags.sort_by_key(|platform| platform.index());
        tags.dedup();
        Self(tags)
    }

    /// Tags in canonical order.
    pub fn tags(&self) -> &[Platform] {
        &self.0
    }

    /// Whether the symbol is declared for every platform.
    pub fn is_all(&self) -> bool {
        self.0 == [Platform::All]
    }
}

impl std::fmt::Display for PlatformSet {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = self
            .0
            .iter()
            .map(|platform| platform.as_str())
            .collect::<Vec<_>>()
            .join(",");
        formatter.write_str(&text)
    }
}

/// One `[functions]` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Function {
    pub name: String,
    pub ret: RetType,
    pub params: Vec<Param>,
    pub platforms: PlatformSet,
    /// Owning slice of the host layer (`mem`, `io`, `fs`, ...).
    pub owner: String,
    /// One-line Chinese description; may be empty.
    pub doc: String,
    /// 1-based line in the `.abi` source.
    pub line: usize,
}

impl Function {
    /// C parameter list, including the `bytes`/`buf` expansions.
    pub fn c_params(&self) -> String {
        let mut rendered = Vec::new();
        for param in &self.params {
            match param.ty {
                ParamType::I64 => rendered.push(format!("int64_t {}", param.name)),
                ParamType::Bytes => {
                    rendered.push(format!("const uint8_t *{}", param.name));
                    rendered.push(format!("int64_t {}_len", param.name));
                }
                ParamType::Buf => {
                    rendered.push(format!("uint8_t *{}", param.name));
                    rendered.push(format!("int64_t {}_cap", param.name));
                }
                ParamType::Ptr => rendered.push(format!("int64_t {}", param.name)),
            }
        }
        if rendered.is_empty() {
            "void".to_string()
        } else {
            rendered.join(", ")
        }
    }

    /// C declaration without the trailing semicolon.
    pub fn c_signature(&self) -> String {
        format!("{} {}({})", self.ret.c_name(), self.name, self.c_params())
    }

    /// C parameter list with types only (no names), for function-pointer
    /// declarators in the contract test.
    pub fn c_param_types(&self) -> String {
        let mut rendered = Vec::new();
        for param in &self.params {
            match param.ty {
                ParamType::I64 => rendered.push("int64_t"),
                ParamType::Bytes => {
                    rendered.push("const uint8_t *");
                    rendered.push("int64_t");
                }
                ParamType::Buf => {
                    rendered.push("uint8_t *");
                    rendered.push("int64_t");
                }
                ParamType::Ptr => rendered.push("int64_t"),
            }
        }
        if rendered.is_empty() {
            "void".to_string()
        } else {
            rendered.join(", ")
        }
    }

    /// Qlang parameter list, including the `bytes`/`buf` expansions.
    pub fn ql_params(&self) -> String {
        let mut rendered = Vec::new();
        for param in &self.params {
            match param.ty {
                ParamType::I64 => rendered.push(format!("{}: Int", param.name)),
                ParamType::Bytes => {
                    rendered.push(format!("{}: *const U8", param.name));
                    rendered.push(format!("{}_len: Int", param.name));
                }
                ParamType::Buf => {
                    rendered.push(format!("{}: *mut U8", param.name));
                    rendered.push(format!("{}_cap: Int", param.name));
                }
                ParamType::Ptr => rendered.push(format!("{}: Int", param.name)),
            }
        }
        rendered.join(", ")
    }

    /// Qlang `extern "c"` declaration line, without a trailing semicolon.
    pub fn ql_signature(&self) -> String {
        format!(
            "fn {}({}) -> {}",
            self.name,
            self.ql_params(),
            self.ret.ql_name()
        )
    }
}

/// One `[errno]` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Errno {
    pub name: String,
    pub value: i64,
    /// 1-based line in the `.abi` source.
    pub line: usize,
}

/// The parsed single source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Abi {
    /// File name of the input (`host-v1.abi`), never an absolute path.
    pub source_name: String,
    pub functions: Vec<Function>,
    pub errnos: Vec<Errno>,
}

impl Abi {
    /// Errno names referenced from a function's doc text as `-ENAME`, in first
    /// appearance order and without duplicates.
    ///
    /// The parser has already checked that every referenced name exists in the
    /// `[errno]` table.
    pub fn errno_refs(&self, function: &Function) -> Vec<String> {
        errno_refs_in_doc(&function.doc)
    }

    /// Look up an errno entry by name.
    pub fn errno(&self, name: &str) -> Option<&Errno> {
        self.errnos.iter().find(|errno| errno.name == name)
    }
}

/// Scan a doc string for `-ENAME` references.
///
/// `-errno` (lowercase, the generic convention marker) does not match; only the
/// POSIX-style `-E...` names do.
pub fn errno_refs_in_doc(doc: &str) -> Vec<String> {
    let bytes = doc.as_bytes();
    let mut refs: Vec<String> = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'-'
            && index + 2 < bytes.len()
            && bytes[index + 1] == b'E'
            && (bytes[index + 2].is_ascii_uppercase() || bytes[index + 2].is_ascii_digit())
        {
            let start = index + 1;
            let mut end = index + 2;
            while end < bytes.len()
                && (bytes[end].is_ascii_uppercase()
                    || bytes[end].is_ascii_digit()
                    || bytes[end] == b'_')
            {
                end += 1;
            }
            // Every byte of `start..end` is ASCII, so this slice is in bounds.
            let name = &doc[start..end];
            if !refs.iter().any(|seen| seen == name) {
                refs.push(name.to_string());
            }
            index = end;
        } else {
            index += 1;
        }
    }
    refs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errno_refs_ignore_generic_marker() {
        assert_eq!(
            errno_refs_in_doc("返回字节数 / -errno，缺失为 -ENOENT；再见 -ENOENT。"),
            vec!["ENOENT".to_string()]
        );
    }

    #[test]
    fn errno_refs_keep_appearance_order() {
        assert_eq!(
            errno_refs_in_doc("-EACCES 或 -ENOENT 或 -EACCES"),
            vec!["EACCES".to_string(), "ENOENT".to_string()]
        );
    }

    #[test]
    fn platform_set_is_canonical() {
        let set = PlatformSet::new(vec![Platform::Win32, Platform::Host]);
        assert_eq!(set.to_string(), "host,win32");
        assert!(!set.is_all());
        assert!(PlatformSet::new(vec![Platform::All]).is_all());
    }
}
