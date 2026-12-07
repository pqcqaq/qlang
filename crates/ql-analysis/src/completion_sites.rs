//! Locating struct-field completion sites in parsed and broken sources.

use ql_ast::ItemKind as AstItemKind;
use ql_lexer::Token;
use ql_lexer::TokenKind;
use ql_lexer::lex;
use ql_span::Span;

use crate::broken_source::broken_source_value_candidate_with_stop_in_tokens;
use crate::types::{
    BrokenSourceDependencyMemberSite, BrokenSourceValueSegmentKind,
    DependencyStructFieldCompletionSite,
};
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LocalStructFieldCompletionSite {
    pub(crate) root_name: String,
    pub(crate) excluded_field_names: Vec<String>,
}

pub(crate) fn local_struct_field_completion_site(
    module: &ql_ast::Module,
    offset: usize,
) -> Option<LocalStructFieldCompletionSite> {
    for item in &module.items {
        if let Some(site) = local_struct_field_completion_site_in_item(item, offset) {
            return Some(site);
        }
    }
    None
}

fn local_struct_field_completion_site_in_item(
    item: &ql_ast::Item,
    offset: usize,
) -> Option<LocalStructFieldCompletionSite> {
    match &item.kind {
        AstItemKind::Function(function) => function
            .body
            .as_ref()
            .and_then(|body| local_struct_field_completion_site_in_block(body, offset)),
        AstItemKind::Const(global) | AstItemKind::Static(global) => {
            local_struct_field_completion_site_in_expr(&global.value, offset)
        }
        AstItemKind::Struct(struct_decl) => struct_decl.fields.iter().find_map(|field| {
            field
                .default
                .as_ref()
                .and_then(|default| local_struct_field_completion_site_in_expr(default, offset))
        }),
        AstItemKind::Trait(trait_decl) => trait_decl.methods.iter().find_map(|method| {
            method
                .body
                .as_ref()
                .and_then(|body| local_struct_field_completion_site_in_block(body, offset))
        }),
        AstItemKind::Impl(impl_block) => impl_block.methods.iter().find_map(|method| {
            method
                .body
                .as_ref()
                .and_then(|body| local_struct_field_completion_site_in_block(body, offset))
        }),
        AstItemKind::Extend(extend_block) => extend_block.methods.iter().find_map(|method| {
            method
                .body
                .as_ref()
                .and_then(|body| local_struct_field_completion_site_in_block(body, offset))
        }),
        AstItemKind::TypeAlias(_) | AstItemKind::Enum(_) | AstItemKind::ExternBlock(_) => None,
    }
}

fn local_struct_field_completion_site_in_block(
    block: &ql_ast::Block,
    offset: usize,
) -> Option<LocalStructFieldCompletionSite> {
    for stmt in &block.statements {
        if let Some(site) = local_struct_field_completion_site_in_stmt(stmt, offset) {
            return Some(site);
        }
    }
    block
        .tail
        .as_ref()
        .and_then(|tail| local_struct_field_completion_site_in_expr(tail, offset))
}

fn local_struct_field_completion_site_in_stmt(
    stmt: &ql_ast::Stmt,
    offset: usize,
) -> Option<LocalStructFieldCompletionSite> {
    match &stmt.kind {
        ql_ast::StmtKind::Let { pattern, value, .. } => {
            local_struct_field_completion_site_in_pattern(pattern, offset)
                .or_else(|| local_struct_field_completion_site_in_expr(value, offset))
        }
        ql_ast::StmtKind::Return(Some(expr))
        | ql_ast::StmtKind::Defer(expr)
        | ql_ast::StmtKind::Expr { expr, .. } => {
            local_struct_field_completion_site_in_expr(expr, offset)
        }
        ql_ast::StmtKind::While { condition, body } => {
            local_struct_field_completion_site_in_expr(condition, offset)
                .or_else(|| local_struct_field_completion_site_in_block(body, offset))
        }
        ql_ast::StmtKind::Loop { body } => {
            local_struct_field_completion_site_in_block(body, offset)
        }
        ql_ast::StmtKind::For {
            pattern,
            iterable,
            body,
            ..
        } => local_struct_field_completion_site_in_pattern(pattern, offset)
            .or_else(|| local_struct_field_completion_site_in_expr(iterable, offset))
            .or_else(|| local_struct_field_completion_site_in_block(body, offset)),
        ql_ast::StmtKind::Return(None) | ql_ast::StmtKind::Break | ql_ast::StmtKind::Continue => {
            None
        }
    }
}

fn local_struct_field_completion_site_in_pattern(
    pattern: &ql_ast::Pattern,
    offset: usize,
) -> Option<LocalStructFieldCompletionSite> {
    match &pattern.kind {
        ql_ast::PatternKind::Tuple(items)
        | ql_ast::PatternKind::Array(items)
        | ql_ast::PatternKind::TupleStruct { items, .. } => items
            .iter()
            .find_map(|item| local_struct_field_completion_site_in_pattern(item, offset)),
        ql_ast::PatternKind::Struct { path, fields, .. } => {
            local_struct_pattern_field_completion_site(path, fields, offset).or_else(|| {
                fields.iter().find_map(|field| {
                    field.pattern.as_ref().and_then(|pattern| {
                        local_struct_field_completion_site_in_pattern(pattern, offset)
                    })
                })
            })
        }
        ql_ast::PatternKind::Name(_)
        | ql_ast::PatternKind::Path(_)
        | ql_ast::PatternKind::Integer(_)
        | ql_ast::PatternKind::String(_)
        | ql_ast::PatternKind::Bool(_)
        | ql_ast::PatternKind::NoneLiteral
        | ql_ast::PatternKind::Range { .. }
        | ql_ast::PatternKind::Wildcard => None,
        ql_ast::PatternKind::Or(alternatives) => alternatives
            .iter()
            .find_map(|alternative| {
                local_struct_field_completion_site_in_pattern(alternative, offset)
            }),
    }
}

fn local_struct_field_completion_site_in_expr(
    expr: &ql_ast::Expr,
    offset: usize,
) -> Option<LocalStructFieldCompletionSite> {
    match &expr.kind {
        ql_ast::ExprKind::Go(call) => local_struct_field_completion_site_in_expr(call, offset),
        ql_ast::ExprKind::Scope(block) => {
            local_struct_field_completion_site_in_block(block, offset)
        }
        ql_ast::ExprKind::Tuple(items) | ql_ast::ExprKind::Array(items) => items
            .iter()
            .find_map(|item| local_struct_field_completion_site_in_expr(item, offset)),
        ql_ast::ExprKind::RepeatArray { value, .. } => {
            local_struct_field_completion_site_in_expr(value, offset)
        }
        ql_ast::ExprKind::Cast { expr, .. } => {
            local_struct_field_completion_site_in_expr(expr, offset)
        }
        ql_ast::ExprKind::Block(block) | ql_ast::ExprKind::Unsafe(block) => {
            local_struct_field_completion_site_in_block(block, offset)
        }
        ql_ast::ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => local_struct_field_completion_site_in_expr(condition, offset)
            .or_else(|| local_struct_field_completion_site_in_block(then_branch, offset))
            .or_else(|| {
                else_branch
                    .as_ref()
                    .and_then(|expr| local_struct_field_completion_site_in_expr(expr, offset))
            }),
        ql_ast::ExprKind::Match { value, arms } => {
            local_struct_field_completion_site_in_expr(value, offset).or_else(|| {
                arms.iter().find_map(|arm| {
                    local_struct_field_completion_site_in_pattern(&arm.pattern, offset)
                        .or_else(|| {
                            arm.guard.as_ref().and_then(|guard| {
                                local_struct_field_completion_site_in_expr(guard, offset)
                            })
                        })
                        .or_else(|| local_struct_field_completion_site_in_expr(&arm.body, offset))
                })
            })
        }
        ql_ast::ExprKind::Closure { body, .. } => {
            local_struct_field_completion_site_in_expr(body, offset)
        }
        ql_ast::ExprKind::Call { callee, args } => {
            local_struct_field_completion_site_in_expr(callee, offset).or_else(|| {
                args.iter().find_map(|arg| match arg {
                    ql_ast::CallArg::Positional(expr) => {
                        local_struct_field_completion_site_in_expr(expr, offset)
                    }
                    ql_ast::CallArg::Named { value, .. } => {
                        local_struct_field_completion_site_in_expr(value, offset)
                    }
                })
            })
        }
        ql_ast::ExprKind::Member { object, .. } | ql_ast::ExprKind::Question(object) => {
            local_struct_field_completion_site_in_expr(object, offset)
        }
        ql_ast::ExprKind::Bracket { target, items } => {
            local_struct_field_completion_site_in_expr(target, offset).or_else(|| {
                items
                    .iter()
                    .find_map(|item| local_struct_field_completion_site_in_expr(item, offset))
            })
        }
        ql_ast::ExprKind::StructLiteral { path, fields } => {
            local_struct_literal_field_completion_site(path, fields, offset).or_else(|| {
                fields.iter().find_map(|field| {
                    field
                        .value
                        .as_ref()
                        .and_then(|value| local_struct_field_completion_site_in_expr(value, offset))
                })
            })
        }
        ql_ast::ExprKind::Binary { left, right, .. } => {
            local_struct_field_completion_site_in_expr(left, offset)
                .or_else(|| local_struct_field_completion_site_in_expr(right, offset))
        }
        ql_ast::ExprKind::Unary { expr, .. } => {
            local_struct_field_completion_site_in_expr(expr, offset)
        }
        ql_ast::ExprKind::Name(_)
        | ql_ast::ExprKind::Integer(_)
        | ql_ast::ExprKind::String { .. }
        | ql_ast::ExprKind::Bool(_)
        | ql_ast::ExprKind::NoneLiteral => None,
        ql_ast::ExprKind::SizeOf { .. } => None,
    }
}

fn local_struct_pattern_field_completion_site(
    path: &ql_ast::Path,
    fields: &[ql_ast::PatternField],
    offset: usize,
) -> Option<LocalStructFieldCompletionSite> {
    let root_name = path.segments.first()?.clone();
    let current = fields.iter().find(|field| {
        field.pattern.is_some()
            && dependency_struct_field_completion_span_contains(field.name_span, offset)
    })?;
    let mut excluded_field_names = fields
        .iter()
        .filter(|field| field.name != current.name)
        .map(|field| field.name.clone())
        .collect::<Vec<_>>();
    excluded_field_names.sort();
    excluded_field_names.dedup();
    Some(LocalStructFieldCompletionSite {
        root_name,
        excluded_field_names,
    })
}

fn local_struct_literal_field_completion_site(
    path: &ql_ast::Path,
    fields: &[ql_ast::StructLiteralField],
    offset: usize,
) -> Option<LocalStructFieldCompletionSite> {
    let root_name = path.segments.first()?.clone();
    let current = fields.iter().find(|field| {
        field.value.is_some()
            && dependency_struct_field_completion_span_contains(field.name_span, offset)
    })?;
    let mut excluded_field_names = fields
        .iter()
        .filter(|field| field.name != current.name)
        .map(|field| field.name.clone())
        .collect::<Vec<_>>();
    excluded_field_names.sort();
    excluded_field_names.dedup();
    Some(LocalStructFieldCompletionSite {
        root_name,
        excluded_field_names,
    })
}

pub(crate) fn dependency_struct_field_completion_site(
    module: &ql_ast::Module,
    offset: usize,
) -> Option<DependencyStructFieldCompletionSite> {
    for item in &module.items {
        if let Some(site) = dependency_struct_field_completion_site_in_item(item, offset) {
            return Some(site);
        }
    }
    None
}

fn dependency_struct_field_completion_site_in_item(
    item: &ql_ast::Item,
    offset: usize,
) -> Option<DependencyStructFieldCompletionSite> {
    match &item.kind {
        AstItemKind::Function(function) => function
            .body
            .as_ref()
            .and_then(|body| dependency_struct_field_completion_site_in_block(body, offset)),
        AstItemKind::Const(global) | AstItemKind::Static(global) => {
            dependency_struct_field_completion_site_in_expr(&global.value, offset)
        }
        AstItemKind::Struct(struct_decl) => struct_decl.fields.iter().find_map(|field| {
            field.default.as_ref().and_then(|default| {
                dependency_struct_field_completion_site_in_expr(default, offset)
            })
        }),
        AstItemKind::Trait(trait_decl) => trait_decl.methods.iter().find_map(|method| {
            method
                .body
                .as_ref()
                .and_then(|body| dependency_struct_field_completion_site_in_block(body, offset))
        }),
        AstItemKind::Impl(impl_block) => impl_block.methods.iter().find_map(|method| {
            method
                .body
                .as_ref()
                .and_then(|body| dependency_struct_field_completion_site_in_block(body, offset))
        }),
        AstItemKind::Extend(extend_block) => extend_block.methods.iter().find_map(|method| {
            method
                .body
                .as_ref()
                .and_then(|body| dependency_struct_field_completion_site_in_block(body, offset))
        }),
        AstItemKind::TypeAlias(_) | AstItemKind::Enum(_) | AstItemKind::ExternBlock(_) => None,
    }
}

fn dependency_struct_field_completion_site_in_block(
    block: &ql_ast::Block,
    offset: usize,
) -> Option<DependencyStructFieldCompletionSite> {
    for stmt in &block.statements {
        if let Some(site) = dependency_struct_field_completion_site_in_stmt(stmt, offset) {
            return Some(site);
        }
    }
    block
        .tail
        .as_ref()
        .and_then(|tail| dependency_struct_field_completion_site_in_expr(tail, offset))
}

fn dependency_struct_field_completion_site_in_stmt(
    stmt: &ql_ast::Stmt,
    offset: usize,
) -> Option<DependencyStructFieldCompletionSite> {
    match &stmt.kind {
        ql_ast::StmtKind::Let { pattern, value, .. } => {
            dependency_struct_field_completion_site_in_pattern(pattern, offset)
                .or_else(|| dependency_struct_field_completion_site_in_expr(value, offset))
        }
        ql_ast::StmtKind::Return(Some(expr))
        | ql_ast::StmtKind::Defer(expr)
        | ql_ast::StmtKind::Expr { expr, .. } => {
            dependency_struct_field_completion_site_in_expr(expr, offset)
        }
        ql_ast::StmtKind::While { condition, body } => {
            dependency_struct_field_completion_site_in_expr(condition, offset)
                .or_else(|| dependency_struct_field_completion_site_in_block(body, offset))
        }
        ql_ast::StmtKind::Loop { body } => {
            dependency_struct_field_completion_site_in_block(body, offset)
        }
        ql_ast::StmtKind::For {
            pattern,
            iterable,
            body,
            ..
        } => dependency_struct_field_completion_site_in_pattern(pattern, offset)
            .or_else(|| dependency_struct_field_completion_site_in_expr(iterable, offset))
            .or_else(|| dependency_struct_field_completion_site_in_block(body, offset)),
        ql_ast::StmtKind::Return(None) | ql_ast::StmtKind::Break | ql_ast::StmtKind::Continue => {
            None
        }
    }
}

fn dependency_struct_field_completion_site_in_pattern(
    pattern: &ql_ast::Pattern,
    offset: usize,
) -> Option<DependencyStructFieldCompletionSite> {
    match &pattern.kind {
        ql_ast::PatternKind::Tuple(items)
        | ql_ast::PatternKind::Array(items)
        | ql_ast::PatternKind::TupleStruct { items, .. } => items
            .iter()
            .find_map(|item| dependency_struct_field_completion_site_in_pattern(item, offset)),
        ql_ast::PatternKind::Struct { path, fields, .. } => {
            dependency_struct_pattern_field_completion_site(path, fields, offset).or_else(|| {
                fields.iter().find_map(|field| {
                    field.pattern.as_ref().and_then(|pattern| {
                        dependency_struct_field_completion_site_in_pattern(pattern, offset)
                    })
                })
            })
        }
        ql_ast::PatternKind::Name(_)
        | ql_ast::PatternKind::Path(_)
        | ql_ast::PatternKind::Integer(_)
        | ql_ast::PatternKind::String(_)
        | ql_ast::PatternKind::Bool(_)
        | ql_ast::PatternKind::NoneLiteral
        | ql_ast::PatternKind::Range { .. }
        | ql_ast::PatternKind::Wildcard => None,
        ql_ast::PatternKind::Or(alternatives) => alternatives
            .iter()
            .find_map(|alternative| {
                dependency_struct_field_completion_site_in_pattern(alternative, offset)
            }),
    }
}

fn dependency_struct_field_completion_site_in_expr(
    expr: &ql_ast::Expr,
    offset: usize,
) -> Option<DependencyStructFieldCompletionSite> {
    match &expr.kind {
        ql_ast::ExprKind::Go(call) => dependency_struct_field_completion_site_in_expr(call, offset),
        ql_ast::ExprKind::Scope(block) => {
            dependency_struct_field_completion_site_in_block(block, offset)
        }
        ql_ast::ExprKind::Tuple(items) | ql_ast::ExprKind::Array(items) => items
            .iter()
            .find_map(|item| dependency_struct_field_completion_site_in_expr(item, offset)),
        ql_ast::ExprKind::RepeatArray { value, .. } => {
            dependency_struct_field_completion_site_in_expr(value, offset)
        }
        ql_ast::ExprKind::Cast { expr, .. } => {
            dependency_struct_field_completion_site_in_expr(expr, offset)
        }
        ql_ast::ExprKind::Block(block) | ql_ast::ExprKind::Unsafe(block) => {
            dependency_struct_field_completion_site_in_block(block, offset)
        }
        ql_ast::ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => dependency_struct_field_completion_site_in_expr(condition, offset)
            .or_else(|| dependency_struct_field_completion_site_in_block(then_branch, offset))
            .or_else(|| {
                else_branch
                    .as_ref()
                    .and_then(|expr| dependency_struct_field_completion_site_in_expr(expr, offset))
            }),
        ql_ast::ExprKind::Match { value, arms } => {
            dependency_struct_field_completion_site_in_expr(value, offset).or_else(|| {
                arms.iter().find_map(|arm| {
                    dependency_struct_field_completion_site_in_pattern(&arm.pattern, offset)
                        .or_else(|| {
                            arm.guard.as_ref().and_then(|guard| {
                                dependency_struct_field_completion_site_in_expr(guard, offset)
                            })
                        })
                        .or_else(|| {
                            dependency_struct_field_completion_site_in_expr(&arm.body, offset)
                        })
                })
            })
        }
        ql_ast::ExprKind::Closure { body, .. } => {
            dependency_struct_field_completion_site_in_expr(body, offset)
        }
        ql_ast::ExprKind::Call { callee, args } => {
            dependency_struct_field_completion_site_in_expr(callee, offset).or_else(|| {
                args.iter().find_map(|arg| match arg {
                    ql_ast::CallArg::Positional(expr) => {
                        dependency_struct_field_completion_site_in_expr(expr, offset)
                    }
                    ql_ast::CallArg::Named { value, .. } => {
                        dependency_struct_field_completion_site_in_expr(value, offset)
                    }
                })
            })
        }
        ql_ast::ExprKind::Member { object, .. } | ql_ast::ExprKind::Question(object) => {
            dependency_struct_field_completion_site_in_expr(object, offset)
        }
        ql_ast::ExprKind::Bracket { target, items } => {
            dependency_struct_field_completion_site_in_expr(target, offset).or_else(|| {
                items
                    .iter()
                    .find_map(|item| dependency_struct_field_completion_site_in_expr(item, offset))
            })
        }
        ql_ast::ExprKind::StructLiteral { path, fields } => {
            dependency_struct_literal_field_completion_site(path, fields, offset).or_else(|| {
                fields.iter().find_map(|field| {
                    field.value.as_ref().and_then(|value| {
                        dependency_struct_field_completion_site_in_expr(value, offset)
                    })
                })
            })
        }
        ql_ast::ExprKind::Binary { left, right, .. } => {
            dependency_struct_field_completion_site_in_expr(left, offset)
                .or_else(|| dependency_struct_field_completion_site_in_expr(right, offset))
        }
        ql_ast::ExprKind::Unary { expr, .. } => {
            dependency_struct_field_completion_site_in_expr(expr, offset)
        }
        ql_ast::ExprKind::Name(_)
        | ql_ast::ExprKind::Integer(_)
        | ql_ast::ExprKind::String { .. }
        | ql_ast::ExprKind::Bool(_)
        | ql_ast::ExprKind::NoneLiteral => None,
        ql_ast::ExprKind::SizeOf { .. } => None,
    }
}

fn dependency_struct_pattern_field_completion_site(
    path: &ql_ast::Path,
    fields: &[ql_ast::PatternField],
    offset: usize,
) -> Option<DependencyStructFieldCompletionSite> {
    let root_name = path.segments.first()?;
    let current = fields.iter().find(|field| {
        field.pattern.is_some()
            && dependency_struct_field_completion_span_contains(field.name_span, offset)
    })?;
    let mut excluded_field_names = fields
        .iter()
        .filter(|field| field.name != current.name)
        .map(|field| field.name.clone())
        .collect::<Vec<_>>();
    excluded_field_names.sort();
    excluded_field_names.dedup();
    Some(DependencyStructFieldCompletionSite {
        root_name: root_name.clone(),
        excluded_field_names,
    })
}

fn dependency_struct_literal_field_completion_site(
    path: &ql_ast::Path,
    fields: &[ql_ast::StructLiteralField],
    offset: usize,
) -> Option<DependencyStructFieldCompletionSite> {
    let root_name = path.segments.first()?;
    let current = fields.iter().find(|field| {
        field.value.is_some()
            && dependency_struct_field_completion_span_contains(field.name_span, offset)
    })?;
    let mut excluded_field_names = fields
        .iter()
        .filter(|field| field.name != current.name)
        .map(|field| field.name.clone())
        .collect::<Vec<_>>();
    excluded_field_names.sort();
    excluded_field_names.dedup();
    Some(DependencyStructFieldCompletionSite {
        root_name: root_name.clone(),
        excluded_field_names,
    })
}

pub(crate) fn dependency_struct_field_completion_span_contains(span: Span, offset: usize) -> bool {
    span.start <= offset && offset <= span.end
}

pub(crate) fn dependency_struct_field_completion_site_in_broken_source_tokens(
    tokens: &[Token],
    offset: usize,
) -> Option<DependencyStructFieldCompletionSite> {
    let field_index = tokens.iter().enumerate().find_map(|(index, token)| {
        (token.kind == TokenKind::Ident
            && dependency_struct_field_completion_span_contains(token.span, offset))
        .then_some(index)
    })?;
    dependency_struct_field_completion_site_from_broken_source_tokens(tokens, field_index)
}

fn dependency_struct_field_completion_site_from_broken_source_tokens(
    tokens: &[Token],
    field_index: usize,
) -> Option<DependencyStructFieldCompletionSite> {
    let field_token = tokens.get(field_index)?;
    if field_token.kind != TokenKind::Ident {
        return None;
    }

    let lbrace_index =
        dependency_struct_field_completion_lbrace_index_in_broken_source(tokens, field_index)?;
    if !dependency_struct_field_completion_is_current_field_in_broken_source(
        tokens,
        lbrace_index,
        field_index,
    ) {
        return None;
    }

    let mut excluded_field_names =
        dependency_struct_field_completion_excluded_names_in_broken_source(
            tokens,
            lbrace_index,
            field_index,
        );
    excluded_field_names.retain(|name| name != &field_token.text);
    excluded_field_names.sort();
    excluded_field_names.dedup();
    Some(DependencyStructFieldCompletionSite {
        root_name: dependency_struct_field_completion_root_name_in_broken_source(
            tokens,
            lbrace_index,
        )?,
        excluded_field_names,
    })
}

fn dependency_struct_field_completion_lbrace_index_in_broken_source(
    tokens: &[Token],
    field_index: usize,
) -> Option<usize> {
    let mut brace_depth = 0usize;
    let mut paren_depth = 0usize;
    let mut bracket_depth = 0usize;
    for index in (0..field_index).rev() {
        match tokens.get(index)?.kind {
            TokenKind::RBrace => brace_depth += 1,
            TokenKind::RParen => paren_depth += 1,
            TokenKind::RBracket => bracket_depth += 1,
            TokenKind::LBrace => {
                if brace_depth == 0 && paren_depth == 0 && bracket_depth == 0 {
                    return Some(index);
                }
                brace_depth = brace_depth.saturating_sub(1);
            }
            TokenKind::LParen => paren_depth = paren_depth.saturating_sub(1),
            TokenKind::LBracket => bracket_depth = bracket_depth.saturating_sub(1),
            _ => {}
        }
    }
    None
}

fn dependency_struct_field_completion_root_name_in_broken_source(
    tokens: &[Token],
    lbrace_index: usize,
) -> Option<String> {
    let mut path_index = lbrace_index.checked_sub(1)?;
    while tokens.get(path_index)?.kind == TokenKind::Question {
        path_index = path_index.checked_sub(1)?;
    }
    if tokens.get(path_index)?.kind != TokenKind::Ident {
        return None;
    }

    let mut root_index = path_index;
    while root_index >= 2
        && tokens.get(root_index - 1).map(|token| token.kind) == Some(TokenKind::Dot)
        && tokens.get(root_index - 2).map(|token| token.kind) == Some(TokenKind::Ident)
    {
        root_index -= 2;
    }
    Some(tokens.get(root_index)?.text.clone())
}

fn dependency_struct_field_completion_is_current_field_in_broken_source(
    tokens: &[Token],
    lbrace_index: usize,
    field_index: usize,
) -> bool {
    let mut brace_depth = 0usize;
    let mut paren_depth = 0usize;
    let mut bracket_depth = 0usize;
    let mut previous_top_level = TokenKind::LBrace;
    for index in lbrace_index + 1..=field_index {
        let Some(token) = tokens.get(index) else {
            return false;
        };
        if index == field_index {
            return brace_depth == 0
                && paren_depth == 0
                && bracket_depth == 0
                && matches!(previous_top_level, TokenKind::LBrace | TokenKind::Comma);
        }

        match token.kind {
            TokenKind::LBrace => brace_depth += 1,
            TokenKind::RBrace => brace_depth = brace_depth.saturating_sub(1),
            TokenKind::LParen => paren_depth += 1,
            TokenKind::RParen => paren_depth = paren_depth.saturating_sub(1),
            TokenKind::LBracket => bracket_depth += 1,
            TokenKind::RBracket => bracket_depth = bracket_depth.saturating_sub(1),
            _ if brace_depth == 0 && paren_depth == 0 && bracket_depth == 0 => {
                previous_top_level = token.kind;
            }
            _ => {}
        }
    }
    false
}

fn dependency_struct_field_completion_excluded_names_in_broken_source(
    tokens: &[Token],
    lbrace_index: usize,
    field_index: usize,
) -> Vec<String> {
    let mut brace_depth = 0usize;
    let mut paren_depth = 0usize;
    let mut bracket_depth = 0usize;
    let mut previous_top_level = TokenKind::LBrace;
    let mut names = Vec::new();
    for index in lbrace_index + 1..field_index {
        let Some(token) = tokens.get(index) else {
            break;
        };
        match token.kind {
            TokenKind::LBrace => brace_depth += 1,
            TokenKind::RBrace => brace_depth = brace_depth.saturating_sub(1),
            TokenKind::LParen => paren_depth += 1,
            TokenKind::RParen => paren_depth = paren_depth.saturating_sub(1),
            TokenKind::LBracket => bracket_depth += 1,
            TokenKind::RBracket => bracket_depth = bracket_depth.saturating_sub(1),
            _ if brace_depth == 0 && paren_depth == 0 && bracket_depth == 0 => {
                if token.kind == TokenKind::Ident
                    && matches!(previous_top_level, TokenKind::LBrace | TokenKind::Comma)
                {
                    names.push(token.text.clone());
                }
                previous_top_level = token.kind;
            }
            _ => {}
        }
    }
    names
}

pub(crate) fn dependency_member_site_in_broken_source(
    source: &str,
    offset: usize,
) -> Option<BrokenSourceDependencyMemberSite> {
    let (tokens, _) = lex(source);
    let member_index = tokens.iter().enumerate().find_map(|(index, token)| {
        (token.kind == TokenKind::Ident
            && dependency_struct_field_completion_span_contains(token.span, offset))
        .then_some(index)
    })?;
    dependency_member_site_in_broken_source_tokens(&tokens, member_index)
}

pub(crate) fn dependency_member_sites_in_broken_source(
    source: &str,
) -> Vec<BrokenSourceDependencyMemberSite> {
    let (tokens, _) = lex(source);
    tokens
        .iter()
        .enumerate()
        .filter_map(|(index, token)| {
            (token.kind == TokenKind::Ident)
                .then(|| dependency_member_site_in_broken_source_tokens(&tokens, index))
                .flatten()
        })
        .collect()
}

fn dependency_member_site_in_broken_source_tokens(
    tokens: &[Token],
    member_index: usize,
) -> Option<BrokenSourceDependencyMemberSite> {
    let member_token = tokens.get(member_index)?;
    if member_token.kind != TokenKind::Ident
        || tokens
            .get(member_index.checked_sub(1)?)
            .map(|token| token.kind)
            != Some(TokenKind::Dot)
    {
        return None;
    }

    let member_kind =
        if tokens.get(member_index + 1).map(|token| token.kind) == Some(TokenKind::LParen) {
            BrokenSourceValueSegmentKind::Method
        } else {
            BrokenSourceValueSegmentKind::Field
        };
    let stop_index = member_index.checked_sub(1)?;
    for start_index in (0..member_index).rev() {
        let Some(root_token) = tokens.get(start_index) else {
            continue;
        };
        if !matches!(root_token.kind, TokenKind::Ident | TokenKind::LParen) {
            continue;
        }
        if root_token.kind == TokenKind::Ident
            && start_index > 0
            && tokens.get(start_index - 1).map(|token| token.kind) == Some(TokenKind::Dot)
        {
            continue;
        }

        let Some(receiver_candidate) =
            broken_source_value_candidate_with_stop_in_tokens(tokens, start_index, stop_index)
        else {
            continue;
        };

        return Some(BrokenSourceDependencyMemberSite {
            receiver_candidate,
            member_span: member_token.span,
            member_name: member_token.text.clone(),
            member_kind,
        });
    }

    None
}

fn dependency_indexed_iterable_target_contains_block(block: &ql_ast::Block, offset: usize) -> bool {
    block
        .tail
        .as_ref()
        .is_some_and(|tail| dependency_indexed_iterable_target_contains(tail, offset))
}

pub(crate) fn dependency_indexed_iterable_target_contains(
    expr: &ql_ast::Expr,
    offset: usize,
) -> bool {
    match &expr.kind {
        ql_ast::ExprKind::Name(_) => {
            dependency_struct_field_completion_span_contains(expr.span, offset)
        }
        ql_ast::ExprKind::Member { field_span, .. } => {
            dependency_struct_field_completion_span_contains(*field_span, offset)
        }
        ql_ast::ExprKind::Call { callee, .. } => {
            dependency_indexed_iterable_target_contains(callee, offset)
        }
        ql_ast::ExprKind::Question(inner) => {
            dependency_indexed_iterable_target_contains(inner, offset)
        }
        ql_ast::ExprKind::Bracket { target, .. } => {
            dependency_indexed_iterable_target_contains(target, offset)
        }
        ql_ast::ExprKind::Block(block) | ql_ast::ExprKind::Unsafe(block) => {
            dependency_indexed_iterable_target_contains_block(block, offset)
        }
        ql_ast::ExprKind::If {
            then_branch,
            else_branch,
            ..
        } => {
            dependency_indexed_iterable_target_contains_block(then_branch, offset)
                || else_branch
                    .as_ref()
                    .is_some_and(|expr| dependency_indexed_iterable_target_contains(expr, offset))
        }
        ql_ast::ExprKind::Match { arms, .. } => arms
            .iter()
            .any(|arm| dependency_indexed_iterable_target_contains(&arm.body, offset)),
        _ => false,
    }
}
