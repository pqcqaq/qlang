//! Integer literal normalization for textual LLVM IR.
//!
//! Source literals keep their written form (`0xFF`, `1_000`) through the front end. LLVM
//! accepts only decimal integer constants, so every place that turns a literal into IR text
//! goes through [`llvm_integer_literal`].

/// Render a Qlang integer literal as a decimal LLVM constant.
///
/// Literals the front end accepted but that do not fit `i64` keep their written form, so a
/// diagnostic still points at the source text instead of at a wrapped value.
pub(crate) fn llvm_integer_literal(raw: &str) -> String {
    match ql_ast::parse_i64_literal(raw) {
        Some(value) => value.to_string(),
        None => raw.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::llvm_integer_literal;

    #[test]
    fn collapses_every_radix_to_decimal() {
        assert_eq!(llvm_integer_literal("255"), "255");
        assert_eq!(llvm_integer_literal("0xFF"), "255");
        assert_eq!(llvm_integer_literal("0Xff"), "255");
        assert_eq!(llvm_integer_literal("0b1010"), "10");
        assert_eq!(llvm_integer_literal("0o17"), "15");
        assert_eq!(llvm_integer_literal("1_000"), "1000");
        assert_eq!(llvm_integer_literal("0x7FFF_FFFF"), "2147483647");
        assert_eq!(llvm_integer_literal("-0x10"), "-16");
    }

    #[test]
    fn keeps_unrepresentable_literals_as_written() {
        assert_eq!(
            llvm_integer_literal("0xFFFFFFFFFFFFFFFF"),
            "0xFFFFFFFFFFFFFFFF"
        );
    }
}
