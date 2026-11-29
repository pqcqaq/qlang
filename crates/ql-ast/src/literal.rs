/// Parse a lexer-style integer literal into `usize` when representable.
pub fn parse_usize_literal(text: &str) -> Option<usize> {
    let normalized = text.replace('_', "");
    if let Some(rest) = normalized
        .strip_prefix("0x")
        .or_else(|| normalized.strip_prefix("0X"))
    {
        usize::from_str_radix(rest, 16).ok()
    } else if let Some(rest) = normalized
        .strip_prefix("0b")
        .or_else(|| normalized.strip_prefix("0B"))
    {
        usize::from_str_radix(rest, 2).ok()
    } else if let Some(rest) = normalized
        .strip_prefix("0o")
        .or_else(|| normalized.strip_prefix("0O"))
    {
        usize::from_str_radix(rest, 8).ok()
    } else {
        normalized.parse::<usize>().ok()
    }
}

/// Parse a lexer-style integer literal into `i64` when representable.
pub fn parse_i64_literal(text: &str) -> Option<i64> {
    let normalized = text.replace('_', "");
    let (negative, digits) = if let Some(rest) = normalized.strip_prefix('-') {
        (true, rest)
    } else {
        (false, normalized.as_str())
    };
    let parsed = if let Some(rest) = digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"))
    {
        i64::from_str_radix(rest, 16).ok()
    } else if let Some(rest) = digits
        .strip_prefix("0b")
        .or_else(|| digits.strip_prefix("0B"))
    {
        i64::from_str_radix(rest, 2).ok()
    } else if let Some(rest) = digits
        .strip_prefix("0o")
        .or_else(|| digits.strip_prefix("0O"))
    {
        i64::from_str_radix(rest, 8).ok()
    } else {
        digits.parse::<i64>().ok()
    }?;

    if negative {
        parsed.checked_neg()
    } else {
        Some(parsed)
    }
}

/// Parse a lexer-style integer literal into `i128` when representable.
///
/// The front end keeps every literal in its written form, so a range check has to
/// be wide enough to see values outside `i64` before it can reject them.
pub fn parse_i128_literal(text: &str) -> Option<i128> {
    let normalized = text.replace('_', "");
    let (negative, digits) = if let Some(rest) = normalized.strip_prefix('-') {
        (true, rest)
    } else {
        (false, normalized.as_str())
    };
    let parsed = if let Some(rest) = digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"))
    {
        i128::from_str_radix(rest, 16).ok()
    } else if let Some(rest) = digits
        .strip_prefix("0b")
        .or_else(|| digits.strip_prefix("0B"))
    {
        i128::from_str_radix(rest, 2).ok()
    } else if let Some(rest) = digits
        .strip_prefix("0o")
        .or_else(|| digits.strip_prefix("0O"))
    {
        i128::from_str_radix(rest, 8).ok()
    } else {
        digits.parse::<i128>().ok()
    }?;

    if negative {
        parsed.checked_neg()
    } else {
        Some(parsed)
    }
}
