//! `ql fix` migrations for syntax that was retired from the language.
//!
//! `ql fix --async` performs the mechanical part of the stackless-async
//! retirement described in `docs/design/concurrency.md` section 10.3:
//!
//! - `async fn f` becomes `fn f`
//! - `await f(...)` on an async call becomes the call itself
//! - any other `await value` becomes `value.join()`
//! - `spawn f(...)` on an async call becomes `go f(...)`
//! - `for await x in values` becomes `for x in values`
//!
//! Sites whose rewrite depends on a type or on the handle that was already
//! running (for example `spawn handle` or a `for await` over task handles) are
//! reported as `must-review` instead of being guessed, and the command exits
//! with a non-zero status while such sites remain.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use ql_driver::write_file_atomically;
use ql_lexer::{Token, TokenKind, lex};

use crate::cli_utils::normalize_path;

/// One rewrite that the codemod refuses to perform automatically.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MustReview {
    /// Byte offset into the original source where the site starts.
    pub offset: usize,
    /// Why the site needs a human decision.
    pub message: String,
}

/// Result of rewriting one source file.
#[derive(Debug)]
pub(crate) struct RewriteOutcome {
    /// The rewritten source text.
    pub rewritten: String,
    /// Number of mechanical edits that were applied.
    pub edits: usize,
    /// Sites that need a human decision.
    pub must_review: Vec<MustReview>,
}

#[derive(Debug)]
struct Edit {
    start: usize,
    end: usize,
    replacement: String,
}

pub(crate) fn fix_path(args: impl Iterator<Item = String>) -> Result<(), u8> {
    let (write, paths) = parse_fix_args(args)?;
    let mut files = Vec::new();
    for path in &paths {
        for file in collect_sources(Path::new(path)).map_err(|message| {
            eprintln!("error: `ql fix --async` {message}");
            1
        })? {
            files.push(file);
        }
    }

    let mut changed = 0usize;
    let mut must_review = 0usize;
    let mut edits = 0usize;
    for file in &files {
        let source = fs::read_to_string(file).map_err(|error| {
            eprintln!(
                "error: failed to read `{}`: {error}",
                normalize_path(file.as_path())
            );
            1
        })?;
        let outcome = rewrite_source(&source).map_err(|message| {
            eprintln!(
                "error: failed to rewrite `{}`: {message}",
                normalize_path(file.as_path())
            );
            1
        })?;
        if write && outcome.rewritten != source {
            write_file_atomically(file, &outcome.rewritten).map_err(|error| {
                eprintln!(
                    "error: failed to write `{}` atomically: {error}",
                    normalize_path(file.as_path())
                );
                1
            })?;
        } else if !write {
            print!("{}", outcome.rewritten);
        }
        for site in &outcome.must_review {
            must_review += 1;
            eprintln!(
                "must-review: {}:{}: {}",
                normalize_path(file.as_path()),
                line_of(&source, site.offset),
                site.message
            );
        }
        if outcome.rewritten != source {
            changed += 1;
        }
        edits += outcome.edits;
    }

    println!(
        "ql fix --async: {} file(s) scanned, {} rewritten, {} edit(s), {} must-review site(s)",
        files.len(),
        changed,
        edits,
        must_review
    );

    if must_review > 0 { Err(1) } else { Ok(()) }
}

fn parse_fix_args(args: impl Iterator<Item = String>) -> Result<(bool, Vec<String>), u8> {
    let mut write = false;
    let mut async_mode = false;
    let mut paths = Vec::new();
    for arg in args {
        match arg.as_str() {
            "--write" => write = true,
            "--async" => async_mode = true,
            other if other.starts_with('-') => {
                eprintln!("error: unknown `ql fix` option `{other}`");
                return Err(1);
            }
            other => paths.push(other.to_owned()),
        }
    }
    if !async_mode {
        eprintln!("error: `ql fix` expects a migration mode; only `--async` is supported");
        return Err(1);
    }
    if paths.is_empty() {
        eprintln!("error: `ql fix --async` expects a file or directory path");
        return Err(1);
    }
    Ok((write, paths))
}

fn collect_sources(path: &Path) -> Result<Vec<PathBuf>, String> {
    if path.is_file() {
        return Ok(vec![path.to_path_buf()]);
    }
    if !path.is_dir() {
        return Err(format!("path `{}` does not exist", normalize_path(path)));
    }
    let mut sources = Vec::new();
    let mut pending = vec![path.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let entries = fs::read_dir(&dir).map_err(|error| {
            format!(
                "failed to read directory `{}`: {error}",
                normalize_path(&dir)
            )
        })?;
        for entry in entries {
            let entry = entry
                .map_err(|error| format!("failed to read `{}`: {error}", normalize_path(&dir)))?;
            let entry_path = entry.path();
            if entry_path.is_dir() {
                pending.push(entry_path);
            } else if entry_path
                .extension()
                .is_some_and(|extension| extension == "ql")
            {
                sources.push(entry_path);
            }
        }
    }
    sources.sort();
    Ok(sources)
}

fn line_of(source: &str, offset: usize) -> usize {
    source[..offset.min(source.len())]
        .bytes()
        .filter(|byte| *byte == b'\n')
        .count()
        + 1
}

/// Rewrites one source text from the retired async surface to `go`/`Task`.
pub(crate) fn rewrite_source(source: &str) -> Result<RewriteOutcome, String> {
    let (tokens, errors) = lex(source);
    if let Some(error) = errors.first() {
        return Err(format!(
            "lex error at byte {}: {:?}",
            error.span.start, error.message
        ));
    }
    let tokens: Vec<Token> = tokens
        .into_iter()
        .filter(|token| token.kind != TokenKind::Eof)
        .collect();
    if tokens.is_empty() {
        return Ok(RewriteOutcome {
            rewritten: source.to_owned(),
            edits: 0,
            must_review: Vec::new(),
        });
    }

    let aliases = collect_use_aliases(&tokens);
    let async_functions = collect_async_functions(&tokens, &aliases);
    let mut edits: Vec<Edit> = Vec::new();
    let mut must_review = Vec::new();
    let mut exempt: HashSet<usize> = HashSet::new();

    for (index, token) in tokens.iter().enumerate() {
        match token.kind {
            TokenKind::LegacyAsync => {
                edits.push(delete_token_with_trailing_space(source, token));
            }
            TokenKind::LegacyAwait => {
                if index > 0 && tokens[index - 1].kind == TokenKind::For {
                    edits.push(delete_token_with_trailing_space(source, token));
                    must_review.push(MustReview {
                        offset: token.span.start,
                        message: "`for await` was rewritten to `for`; if the iterable yields task handles, call `join()` on each element inside the body".to_owned(),
                    });
                    continue;
                }
                let Some(operand_start) = next_index(&tokens, index + 1) else {
                    return Err("`await` without an operand".to_owned());
                };
                let Some(operand_end) = expr_end(&tokens, operand_start) else {
                    return Err("could not find the end of the `await` operand".to_owned());
                };
                edits.push(delete_token_with_trailing_space(source, token));
                if is_direct_async_call(&tokens, &aliases, &async_functions, operand_start) {
                    respawn_call_is_exempt(&mut exempt, operand_start);
                } else {
                    edits.push(Edit {
                        start: tokens[operand_end].span.end,
                        end: tokens[operand_end].span.end,
                        replacement: ".join()".to_owned(),
                    });
                }
            }
            TokenKind::LegacySpawn => {
                let Some(operand_start) = next_index(&tokens, index + 1) else {
                    return Err("`spawn` without an operand".to_owned());
                };
                let callee_name = tokens
                    .get(operand_start)
                    .filter(|candidate| candidate.kind == TokenKind::Ident)
                    .map(|candidate| candidate.text.clone());
                let callee_is_async = callee_name.as_deref().is_some_and(|name| {
                    async_functions.contains(&canonical(&aliases, name))
                        && tokens
                            .get(operand_start + 1)
                            .is_some_and(|candidate| candidate.kind == TokenKind::LParen)
                });
                if callee_is_async {
                    edits.push(Edit {
                        start: token.span.start,
                        end: token.span.end,
                        replacement: "go".to_owned(),
                    });
                    exempt.insert(operand_start);
                } else {
                    must_review.push(MustReview {
                        offset: token.span.start,
                        message: "`spawn` on an existing value has no mechanical rewrite; move the `go` to the call or helper that produced the task handle, or drop `spawn` when the value is already a started handle".to_owned(),
                    });
                }
            }
            _ => {}
        }
    }

    for (index, token) in tokens.iter().enumerate() {
        if token.kind != TokenKind::Ident {
            continue;
        }
        let name = canonical(&aliases, &token.text);
        if !async_functions.contains(&name) || exempt.contains(&index) {
            continue;
        }
        let Some(next) = next_index(&tokens, index + 1) else {
            continue;
        };
        if tokens[next].kind != TokenKind::LParen {
            continue;
        }
        if !is_call_position(&tokens, index) {
            continue;
        }
        edits.push(Edit {
            start: token.span.start,
            end: token.span.start,
            replacement: "go ".to_owned(),
        });
    }

    let rewritten = apply_edits(source, &mut edits)?;
    Ok(RewriteOutcome {
        rewritten,
        edits: edits.len(),
        must_review,
    })
}

fn respawn_call_is_exempt(exempt: &mut HashSet<usize>, operand_start: usize) {
    exempt.insert(operand_start);
}

fn collect_use_aliases(tokens: &[Token]) -> HashMap<String, String> {
    let mut aliases = HashMap::new();
    for (index, token) in tokens.iter().enumerate() {
        if token.kind != TokenKind::Use {
            continue;
        }
        let mut cursor = index + 1;
        let mut statement = Vec::new();
        while cursor < tokens.len() && tokens[cursor].kind != TokenKind::Semi {
            statement.push(cursor);
            cursor += 1;
            if statement.len() > 8 {
                break;
            }
        }
        let names: Vec<&str> = statement
            .iter()
            .map(|position| tokens[*position].text.as_str())
            .collect();
        for window in statement.windows(3) {
            if tokens[window[0]].kind == TokenKind::Ident
                && tokens[window[1]].kind == TokenKind::As
                && tokens[window[2]].kind == TokenKind::Ident
            {
                aliases.insert(
                    tokens[window[2]].text.clone(),
                    tokens[window[0]].text.clone(),
                );
            }
        }
        let _ = names;
    }
    aliases
}

fn collect_async_functions(tokens: &[Token], aliases: &HashMap<String, String>) -> HashSet<String> {
    let mut functions = HashSet::new();
    for (index, token) in tokens.iter().enumerate() {
        if token.kind != TokenKind::LegacyAsync {
            continue;
        }
        let mut cursor = index + 1;
        if tokens
            .get(cursor)
            .is_some_and(|candidate| candidate.kind == TokenKind::Unsafe)
        {
            cursor += 1;
        }
        if !tokens
            .get(cursor)
            .is_some_and(|candidate| candidate.kind == TokenKind::Fn)
        {
            continue;
        }
        if let Some(name) = tokens.get(cursor + 1)
            && name.kind == TokenKind::Ident
        {
            functions.insert(canonical(aliases, &name.text));
        }
    }
    functions
}

fn canonical(aliases: &HashMap<String, String>, name: &str) -> String {
    let mut current = name.to_owned();
    let mut seen = HashSet::new();
    while let Some(next) = aliases.get(&current) {
        if !seen.insert(current.clone()) {
            break;
        }
        current = next.clone();
    }
    current
}

fn next_index(tokens: &[Token], start: usize) -> Option<usize> {
    (start..tokens.len()).find(|index| tokens[*index].kind != TokenKind::LegacyAsync)
}

fn is_call_position(tokens: &[Token], index: usize) -> bool {
    let previous = index
        .checked_sub(1)
        .and_then(|previous| tokens.get(previous));
    match previous {
        None => true,
        Some(token) => {
            !matches!(
                token.kind,
                TokenKind::Fn
                    | TokenKind::Use
                    | TokenKind::Dot
                    | TokenKind::Colon
                    | TokenKind::LegacySpawn
            ) && token.text != "go"
        }
    }
}

fn is_direct_async_call(
    tokens: &[Token],
    aliases: &HashMap<String, String>,
    async_functions: &HashSet<String>,
    start: usize,
) -> bool {
    let Some(callee) = tokens.get(start) else {
        return false;
    };
    if callee.kind != TokenKind::Ident
        || !async_functions.contains(&canonical(aliases, &callee.text))
    {
        return false;
    }
    if tokens.get(start + 1).map(|token| token.kind) != Some(TokenKind::LParen) {
        return false;
    }
    expr_end(tokens, start) == matching(tokens, start + 1, TokenKind::LParen, TokenKind::RParen)
}

fn expr_end(tokens: &[Token], start: usize) -> Option<usize> {
    let mut index = start;
    while tokens.get(index).is_some_and(|token| {
        matches!(
            token.kind,
            TokenKind::Minus | TokenKind::Bang | TokenKind::Amp | TokenKind::MoveKw
        )
    }) {
        index += 1;
    }
    match tokens.get(index)?.kind {
        TokenKind::LParen => {
            index = matching(tokens, index, TokenKind::LParen, TokenKind::RParen)? + 1;
        }
        TokenKind::LBracket => {
            index = matching(tokens, index, TokenKind::LBracket, TokenKind::RBracket)? + 1;
        }
        TokenKind::LBrace => {
            index = matching(tokens, index, TokenKind::LBrace, TokenKind::RBrace)? + 1;
        }
        _ => index += 1,
    }
    loop {
        match tokens.get(index).map(|token| token.kind) {
            Some(TokenKind::Dot) => {
                index += 1;
                if tokens.get(index).map(|token| token.kind) != Some(TokenKind::Ident) {
                    break;
                }
                index += 1;
                if tokens.get(index).map(|token| token.kind) == Some(TokenKind::LParen) {
                    index = matching(tokens, index, TokenKind::LParen, TokenKind::RParen)? + 1;
                }
            }
            Some(TokenKind::LBracket) => {
                index = matching(tokens, index, TokenKind::LBracket, TokenKind::RBracket)? + 1;
            }
            Some(TokenKind::LParen) => {
                index = matching(tokens, index, TokenKind::LParen, TokenKind::RParen)? + 1;
            }
            _ => break,
        }
    }
    Some(index - 1)
}

fn matching(
    tokens: &[Token],
    open: usize,
    open_kind: TokenKind,
    close_kind: TokenKind,
) -> Option<usize> {
    let mut depth = 0usize;
    for (index, token) in tokens.iter().enumerate().skip(open) {
        if token.kind == open_kind {
            depth += 1;
        } else if token.kind == close_kind {
            depth -= 1;
            if depth == 0 {
                return Some(index);
            }
        }
    }
    None
}

fn delete_token_with_trailing_space(source: &str, token: &Token) -> Edit {
    let mut end = token.span.end;
    let bytes = source.as_bytes();
    while end < bytes.len() && (bytes[end] == b' ' || bytes[end] == b'\t') {
        end += 1;
    }
    Edit {
        start: token.span.start,
        end,
        replacement: String::new(),
    }
}

fn apply_edits(source: &str, edits: &mut [Edit]) -> Result<String, String> {
    edits.sort_by_key(|edit| (edit.start, edit.end));
    let mut rewritten = String::with_capacity(source.len() + edits.len() * 4);
    let mut cursor = 0usize;
    for edit in edits.iter() {
        if edit.start < cursor {
            return Err(format!(
                "overlapping rewrite at byte {} (previous edit ended at {cursor})",
                edit.start
            ));
        }
        rewritten.push_str(&source[cursor..edit.start]);
        rewritten.push_str(&edit.replacement);
        cursor = edit.end;
    }
    rewritten.push_str(&source[cursor..]);
    Ok(rewritten)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fix(source: &str) -> RewriteOutcome {
        rewrite_source(source).expect("rewrite should succeed")
    }

    #[test]
    fn rewrites_async_function_and_awaited_call() {
        let source = "async fn fetch_value() -> Int {\n    return 1\n}\nasync fn load() -> Int {\n    return await fetch_value()\n}\n";
        let outcome = fix(source);
        assert_eq!(
            outcome.rewritten,
            "fn fetch_value() -> Int {\n    return 1\n}\nfn load() -> Int {\n    return fetch_value()\n}\n"
        );
        assert!(outcome.must_review.is_empty());
    }

    #[test]
    fn rewrites_await_on_handle_into_join() {
        let outcome = fix(
            "async fn work(value: Int) -> Int {\n    return value\n}\nasync fn main() -> Int {\n    let task = spawn work(1)\n    return await task\n}\n",
        );
        assert_eq!(
            outcome.rewritten,
            "fn work(value: Int) -> Int {\n    return value\n}\nfn main() -> Int {\n    let task = go work(1)\n    return task.join()\n}\n"
        );
    }

    #[test]
    fn reports_spawn_on_existing_handle_as_must_review() {
        let outcome = fix(
            "async fn main() -> Int {\n    let task = spawn existing\n    return await task\n}\n",
        );
        assert_eq!(outcome.must_review.len(), 1);
        assert!(
            outcome.must_review[0]
                .message
                .contains("`spawn` on an existing value")
        );
        assert!(outcome.rewritten.contains("let task = spawn existing"));
    }

    #[test]
    fn reports_for_await_as_must_review_and_keeps_for() {
        let outcome = fix(
            "async fn main() -> Int {\n    for await value in [1, 2] {\n        return value\n    }\n    return 0\n}\n",
        );
        assert_eq!(
            outcome.rewritten,
            "fn main() -> Int {\n    for value in [1, 2] {\n        return value\n    }\n    return 0\n}\n"
        );
        assert_eq!(outcome.must_review.len(), 1);
    }

    #[test]
    fn prefixes_go_on_async_calls_used_as_values() {
        let outcome = fix(
            "async fn work() -> Int {\n    return 1\n}\nasync fn main() -> Int {\n    let task = work()\n    return await task\n}\n",
        );
        assert_eq!(
            outcome.rewritten,
            "fn work() -> Int {\n    return 1\n}\nfn main() -> Int {\n    let task = go work()\n    return task.join()\n}\n"
        );
    }

    #[test]
    fn resolves_use_aliases_of_async_functions() {
        let outcome = fix(
            "async fn work() -> Int {\n    return 1\n}\nuse work as run\nfn main() -> Int {\n    let task = run()\n    return task.join()\n}\n",
        );
        assert_eq!(
            outcome.rewritten,
            "fn work() -> Int {\n    return 1\n}\nuse work as run\nfn main() -> Int {\n    let task = go run()\n    return task.join()\n}\n"
        );
    }

    #[test]
    fn rewriting_is_idempotent() {
        let first = fix(
            "async fn main() -> Int {\n    let task = spawn work(1)\n    return await task\n}\n",
        );
        let second = fix(&first.rewritten);
        assert_eq!(second.rewritten, first.rewritten);
        assert_eq!(second.edits, 0);
    }
}
