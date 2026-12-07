use ql_ast::{
    Block, CallArg, Expr, ExprKind, ItemKind, MatchArm, Module, Param, Pattern, PatternKind, Stmt,
    StmtKind,
};
use ql_span::Span;

/// Aliases a root module gives to a dependency module through a plain
/// `use <package> as <alias>` declaration.
///
/// A grouped import (`use std.core.{max_int}`) binds the item names directly,
/// and a single-item import (`use std.core.max_int as max_int`) binds one
/// symbol, so both are already nameable without an alias. Only the whole
/// module import leaves the root source with `<alias>.<symbol>` member
/// expressions, which the resolver folds back to the package path and the
/// backend cannot lower on its own.
pub(crate) fn module_import_aliases(module: &Module, module_import_path: &[String]) -> Vec<String> {
    let mut aliases = Vec::new();
    for use_decl in &module.uses {
        if use_decl.group.is_some() || use_decl.prefix.segments != module_import_path {
            continue;
        }
        let alias = use_decl
            .alias
            .clone()
            .or_else(|| use_decl.prefix.segments.last().cloned());
        if let Some(alias) = alias
            && !aliases.contains(&alias)
        {
            aliases.push(alias);
        }
    }
    aliases
}

/// Spans of the member expressions that read one symbol through a module alias.
///
/// The span covers the whole `alias.symbol` expression so a rewrite replaces
/// both the member access and its `alias.` prefix.
pub(crate) fn collect_qualified_symbol_references(
    module: &Module,
    aliases: &[String],
    symbol: &str,
) -> Vec<Span> {
    let mut references = Vec::new();
    if aliases.is_empty() || shadows_any_alias(module, aliases) {
        return references;
    }
    for item in &module.items {
        match &item.kind {
            ItemKind::Function(function) => {
                if let Some(body) = &function.body {
                    collect_block_references(body, aliases, symbol, &mut references);
                }
            }
            ItemKind::Const(global) | ItemKind::Static(global) => {
                collect_expr_references(&global.value, aliases, symbol, &mut references);
            }
            ItemKind::Impl(impl_block) => {
                for method in &impl_block.methods {
                    if let Some(body) = &method.body {
                        collect_block_references(body, aliases, symbol, &mut references);
                    }
                }
            }
            ItemKind::Extend(extend_block) => {
                for method in &extend_block.methods {
                    if let Some(body) = &method.body {
                        collect_block_references(body, aliases, symbol, &mut references);
                    }
                }
            }
            ItemKind::Struct(_)
            | ItemKind::Enum(_)
            | ItemKind::Trait(_)
            | ItemKind::TypeAlias(_)
            | ItemKind::ExternBlock(_) => {}
        }
    }
    references
}

fn collect_block_references(
    block: &Block,
    aliases: &[String],
    symbol: &str,
    references: &mut Vec<Span>,
) {
    for statement in &block.statements {
        collect_statement_references(statement, aliases, symbol, references);
    }
    if let Some(tail) = &block.tail {
        collect_expr_references(tail, aliases, symbol, references);
    }
}

fn collect_statement_references(
    statement: &Stmt,
    aliases: &[String],
    symbol: &str,
    references: &mut Vec<Span>,
) {
    match &statement.kind {
        StmtKind::Let { pattern, value, .. } => {
            collect_pattern_references(pattern, aliases, symbol, references);
            collect_expr_references(value, aliases, symbol, references);
        }
        StmtKind::Return(value) => {
            if let Some(value) = value {
                collect_expr_references(value, aliases, symbol, references);
            }
        }
        StmtKind::Defer(expr) | StmtKind::Expr { expr, .. } => {
            collect_expr_references(expr, aliases, symbol, references);
        }
        StmtKind::While { condition, body } => {
            collect_expr_references(condition, aliases, symbol, references);
            collect_block_references(body, aliases, symbol, references);
        }
        StmtKind::Loop { body } => {
            collect_block_references(body, aliases, symbol, references);
        }
        StmtKind::For {
            pattern,
            iterable,
            body,
            ..
        } => {
            collect_pattern_references(pattern, aliases, symbol, references);
            collect_expr_references(iterable, aliases, symbol, references);
            collect_block_references(body, aliases, symbol, references);
        }
        StmtKind::Break | StmtKind::Continue => {}
    }
}

fn collect_pattern_references(
    pattern: &Pattern,
    aliases: &[String],
    symbol: &str,
    references: &mut Vec<Span>,
) {
    match &pattern.kind {
        PatternKind::Tuple(items) | PatternKind::Array(items) => {
            for item in items {
                collect_pattern_references(item, aliases, symbol, references);
            }
        }
        PatternKind::TupleStruct { items, .. } => {
            for item in items {
                collect_pattern_references(item, aliases, symbol, references);
            }
        }
        PatternKind::Struct { fields, .. } => {
            for field in fields {
                if let Some(field_pattern) = &field.pattern {
                    collect_pattern_references(field_pattern, aliases, symbol, references);
                }
            }
        }
        PatternKind::Name(_)
        | PatternKind::Path(_)
        | PatternKind::Integer(_)
        | PatternKind::String(_)
        | PatternKind::Bool(_)
        | PatternKind::NoneLiteral
        | PatternKind::Range { .. }
        | PatternKind::Wildcard => {}
        PatternKind::Or(alternatives) => {
            for alternative in alternatives {
                collect_pattern_references(alternative, aliases, symbol, references);
            }
        }
    }
}

fn collect_expr_references(
    expr: &Expr,
    aliases: &[String],
    symbol: &str,
    references: &mut Vec<Span>,
) {
    match &expr.kind {
        // S1: `go`/`scope` 暂不参与依赖桥扫描（并发 lowering 尚未实现）。
        ExprKind::Go(_) | ExprKind::Scope(_) => {}
        ExprKind::Member { object, field, .. } => {
            if field == symbol
                && let ExprKind::Name(object_name) = &object.kind
                && aliases.iter().any(|alias| alias == object_name)
            {
                references.push(expr.span);
            }
            collect_expr_references(object, aliases, symbol, references);
        }
        ExprKind::Call { callee, args } => {
            collect_expr_references(callee, aliases, symbol, references);
            for arg in args {
                collect_expr_references(call_arg_expr(arg), aliases, symbol, references);
            }
        }
        ExprKind::Tuple(items) | ExprKind::Array(items) => {
            for item in items {
                collect_expr_references(item, aliases, symbol, references);
            }
        }
        ExprKind::Bracket { target, items } => {
            collect_expr_references(target, aliases, symbol, references);
            for item in items {
                collect_expr_references(item, aliases, symbol, references);
            }
        }
        ExprKind::RepeatArray { value, .. }
        | ExprKind::Unary { expr: value, .. }
        | ExprKind::Question(value)
        | ExprKind::Cast { expr: value, .. } => {
            collect_expr_references(value, aliases, symbol, references);
        }
        ExprKind::Block(block) | ExprKind::Unsafe(block) => {
            collect_block_references(block, aliases, symbol, references);
        }
        ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => {
            collect_expr_references(condition, aliases, symbol, references);
            collect_block_references(then_branch, aliases, symbol, references);
            if let Some(else_branch) = else_branch {
                collect_expr_references(else_branch, aliases, symbol, references);
            }
        }
        ExprKind::Match { value, arms } => {
            collect_expr_references(value, aliases, symbol, references);
            for arm in arms {
                collect_match_arm_references(arm, aliases, symbol, references);
            }
        }
        ExprKind::Closure { body, .. } => {
            collect_expr_references(body, aliases, symbol, references);
        }
        ExprKind::StructLiteral { fields, .. } => {
            for field in fields {
                if let Some(value) = &field.value {
                    collect_expr_references(value, aliases, symbol, references);
                }
            }
        }
        ExprKind::Binary { left, right, .. } => {
            collect_expr_references(left, aliases, symbol, references);
            collect_expr_references(right, aliases, symbol, references);
        }
        ExprKind::Name(_)
        | ExprKind::Integer(_)
        | ExprKind::String { .. }
        | ExprKind::Bool(_)
        | ExprKind::SizeOf { .. }
        | ExprKind::NoneLiteral => {}
    }
}

fn collect_match_arm_references(
    arm: &MatchArm,
    aliases: &[String],
    symbol: &str,
    references: &mut Vec<Span>,
) {
    collect_pattern_references(&arm.pattern, aliases, symbol, references);
    if let Some(guard) = &arm.guard {
        collect_expr_references(guard, aliases, symbol, references);
    }
    collect_expr_references(&arm.body, aliases, symbol, references);
}

fn call_arg_expr(arg: &CallArg) -> &Expr {
    match arg {
        CallArg::Positional(expr) | CallArg::Named { value: expr, .. } => expr,
    }
}

/// Whether any binding in the root module reuses an import alias as a value name.
///
/// A `let` or a parameter named like the alias turns `<alias>.<symbol>` into a
/// member read of that local value, so the rewrites stay disabled for the whole
/// module rather than guessing at the shadowing scope.
fn shadows_any_alias(module: &Module, aliases: &[String]) -> bool {
    let mut bound_names = Vec::new();
    for item in &module.items {
        match &item.kind {
            ItemKind::Function(function) => collect_function_bindings(function, &mut bound_names),
            ItemKind::Impl(impl_block) => {
                for method in &impl_block.methods {
                    collect_function_bindings(method, &mut bound_names);
                }
            }
            ItemKind::Extend(extend_block) => {
                for method in &extend_block.methods {
                    collect_function_bindings(method, &mut bound_names);
                }
            }
            ItemKind::Const(global) | ItemKind::Static(global) => {
                collect_expr_bindings(&global.value, &mut bound_names);
            }
            ItemKind::Struct(_)
            | ItemKind::Enum(_)
            | ItemKind::Trait(_)
            | ItemKind::TypeAlias(_)
            | ItemKind::ExternBlock(_) => {}
        }
    }
    bound_names
        .iter()
        .any(|name| aliases.iter().any(|alias| alias == name))
}

fn collect_function_bindings(function: &ql_ast::FunctionDecl, bound_names: &mut Vec<String>) {
    for param in &function.params {
        if let Param::Regular { name, .. } = param {
            bound_names.push(name.clone());
        }
    }
    if let Some(body) = &function.body {
        collect_block_bindings(body, bound_names);
    }
}

fn collect_block_bindings(block: &Block, bound_names: &mut Vec<String>) {
    for statement in &block.statements {
        collect_statement_bindings(statement, bound_names);
    }
    if let Some(tail) = &block.tail {
        collect_expr_bindings(tail, bound_names);
    }
}

fn collect_statement_bindings(statement: &Stmt, bound_names: &mut Vec<String>) {
    match &statement.kind {
        StmtKind::Let { pattern, value, .. } => {
            collect_pattern_bindings(pattern, bound_names);
            collect_expr_bindings(value, bound_names);
        }
        StmtKind::Return(value) => {
            if let Some(value) = value {
                collect_expr_bindings(value, bound_names);
            }
        }
        StmtKind::Defer(expr) | StmtKind::Expr { expr, .. } => {
            collect_expr_bindings(expr, bound_names);
        }
        StmtKind::While { condition, body } => {
            collect_expr_bindings(condition, bound_names);
            collect_block_bindings(body, bound_names);
        }
        StmtKind::Loop { body } => collect_block_bindings(body, bound_names),
        StmtKind::For {
            pattern,
            iterable,
            body,
            ..
        } => {
            collect_pattern_bindings(pattern, bound_names);
            collect_expr_bindings(iterable, bound_names);
            collect_block_bindings(body, bound_names);
        }
        StmtKind::Break | StmtKind::Continue => {}
    }
}

fn collect_pattern_bindings(pattern: &Pattern, bound_names: &mut Vec<String>) {
    match &pattern.kind {
        PatternKind::Name(name) => bound_names.push(name.clone()),
        PatternKind::Tuple(items) | PatternKind::Array(items) => {
            for item in items {
                collect_pattern_bindings(item, bound_names);
            }
        }
        PatternKind::TupleStruct { items, .. } => {
            for item in items {
                collect_pattern_bindings(item, bound_names);
            }
        }
        PatternKind::Struct { fields, .. } => {
            for field in fields {
                if let Some(field_pattern) = &field.pattern {
                    collect_pattern_bindings(field_pattern, bound_names);
                }
            }
        }
        PatternKind::Path(_)
        | PatternKind::Integer(_)
        | PatternKind::String(_)
        | PatternKind::Bool(_)
        | PatternKind::NoneLiteral
        | PatternKind::Range { .. }
        | PatternKind::Wildcard => {}
        PatternKind::Or(alternatives) => {
            for alternative in alternatives {
                collect_pattern_bindings(alternative, bound_names);
            }
        }
    }
}

fn collect_expr_bindings(expr: &Expr, bound_names: &mut Vec<String>) {
    match &expr.kind {
        // S1: `go`/`scope` 暂不参与依赖桥扫描（并发 lowering 尚未实现）。
        ExprKind::Go(_) | ExprKind::Scope(_) => {}
        ExprKind::Member { object, .. } => collect_expr_bindings(object, bound_names),
        ExprKind::Call { callee, args } => {
            collect_expr_bindings(callee, bound_names);
            for arg in args {
                collect_expr_bindings(call_arg_expr(arg), bound_names);
            }
        }
        ExprKind::Tuple(items) | ExprKind::Array(items) => {
            for item in items {
                collect_expr_bindings(item, bound_names);
            }
        }
        ExprKind::Bracket { target, items } => {
            collect_expr_bindings(target, bound_names);
            for item in items {
                collect_expr_bindings(item, bound_names);
            }
        }
        ExprKind::RepeatArray { value, .. } => {
            collect_expr_bindings(value, bound_names);
        }
        ExprKind::Block(block) | ExprKind::Unsafe(block) => {
            collect_block_bindings(block, bound_names)
        }
        ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => {
            collect_expr_bindings(condition, bound_names);
            collect_block_bindings(then_branch, bound_names);
            if let Some(else_branch) = else_branch {
                collect_expr_bindings(else_branch, bound_names);
            }
        }
        ExprKind::Match { value, arms } => {
            collect_expr_bindings(value, bound_names);
            for arm in arms {
                collect_pattern_bindings(&arm.pattern, bound_names);
                if let Some(guard) = &arm.guard {
                    collect_expr_bindings(guard, bound_names);
                }
                collect_expr_bindings(&arm.body, bound_names);
            }
        }
        ExprKind::Closure { params, body, .. } => {
            for param in params {
                bound_names.push(param.name.clone());
            }
            collect_expr_bindings(body, bound_names);
        }
        ExprKind::StructLiteral { fields, .. } => {
            for field in fields {
                if let Some(value) = &field.value {
                    collect_expr_bindings(value, bound_names);
                }
            }
        }
        ExprKind::Binary { left, right, .. } => {
            collect_expr_bindings(left, bound_names);
            collect_expr_bindings(right, bound_names);
        }
        ExprKind::Unary { expr: value, .. }
        | ExprKind::Question(value)
        | ExprKind::Cast { expr: value, .. } => collect_expr_bindings(value, bound_names),
        ExprKind::Name(_)
        | ExprKind::Integer(_)
        | ExprKind::String { .. }
        | ExprKind::Bool(_)
        | ExprKind::SizeOf { .. }
        | ExprKind::NoneLiteral => {}
    }
}

#[cfg(test)]
#[path = "dependency_bridge_package_imports_tests.rs"]
mod tests;
