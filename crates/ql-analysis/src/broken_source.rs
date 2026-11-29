//! Token-level scanning of sources that do not parse.

use std::collections::HashMap;
use std::collections::HashSet;

use ql_lexer::Token;
use ql_lexer::TokenKind;
use ql_lexer::lex;
use ql_resolve::ImportBinding;
use ql_span::Span;

use crate::binding::dependency_struct_binding_for_definition_target;
use crate::completion_sites::dependency_member_site_in_broken_source;
use crate::query::SymbolKind;
use crate::types::{
    BrokenSourceDependencyImportOccurrence, BrokenSourceDependencyMemberSite,
    BrokenSourceLocalCandidate, BrokenSourceParameterCandidate, BrokenSourceValueCandidate,
    BrokenSourceValueSegment, BrokenSourceValueSegmentKind, DependencyDefinitionTarget,
    DependencyInterface, DependencyMethodTarget, DependencyResolvedTarget, DependencyStructBinding,
    DependencyStructFieldTarget, DependencySymbol, DependencyValueBinding,
    DependencyValueDefinitionRename, DependencyValueOccurrence, PackageAnalysis,
    dependency_value_target_for_occurrence,
};
pub(crate) fn dependency_import_bindings_in_tokens(tokens: &[Token]) -> Vec<ImportBinding> {
    let mut bindings = Vec::new();
    let mut index = 0usize;
    while index < tokens.len() {
        if tokens[index].kind != TokenKind::Use {
            index += 1;
            continue;
        }

        let Some((next_index, use_bindings)) =
            dependency_import_bindings_after_use(tokens, index + 1)
        else {
            index += 1;
            continue;
        };
        bindings.extend(use_bindings);
        index = next_index.max(index + 1);
    }
    bindings
}

fn dependency_import_bindings_after_use(
    tokens: &[Token],
    index: usize,
) -> Option<(usize, Vec<ImportBinding>)> {
    let (prefix, mut index) = dependency_import_path_in_tokens(tokens, index)?;
    if tokens.get(index).map(|token| token.kind) == Some(TokenKind::Dot)
        && tokens.get(index + 1).map(|token| token.kind) == Some(TokenKind::LBrace)
    {
        index += 2;
        let mut bindings = Vec::new();
        loop {
            if tokens.get(index).map(|token| token.kind) == Some(TokenKind::RBrace) {
                return Some((index + 1, bindings));
            }

            let item = dependency_import_ident_token(tokens, index)?;
            let item_name = item.text.clone();
            let item_span = item.span;
            index += 1;

            let (alias, alias_span, next_index) = dependency_import_alias_in_tokens(tokens, index)?;
            index = next_index;

            let mut path = prefix.clone();
            path.segments.push(item_name.clone());
            path.segment_spans.push(item_span);
            bindings.push(ImportBinding {
                local_name: alias.unwrap_or(item_name),
                definition_span: alias_span.unwrap_or(item_span),
                path,
            });

            match tokens.get(index).map(|token| token.kind) {
                Some(TokenKind::Comma) => index += 1,
                Some(TokenKind::RBrace) => return Some((index + 1, bindings)),
                _ => return None,
            }
        }
    }

    let (alias, alias_span, index) = dependency_import_alias_in_tokens(tokens, index)?;
    let local_name = alias.unwrap_or_else(|| prefix.segments.last().cloned().unwrap_or_default());
    let definition_span = alias_span
        .or_else(|| prefix.last_segment_span())
        .unwrap_or_default();
    Some((
        index,
        vec![ImportBinding {
            local_name,
            definition_span,
            path: prefix,
        }],
    ))
}

fn dependency_import_path_in_tokens(
    tokens: &[Token],
    index: usize,
) -> Option<(ql_ast::Path, usize)> {
    let mut index = index;
    let first = dependency_import_ident_token(tokens, index)?;
    let mut segments = vec![first.text.clone()];
    let mut spans = vec![first.span];
    index += 1;

    while tokens.get(index).map(|token| token.kind) == Some(TokenKind::Dot)
        && tokens.get(index + 1).map(|token| token.kind) == Some(TokenKind::Ident)
    {
        let segment = &tokens[index + 1];
        segments.push(segment.text.clone());
        spans.push(segment.span);
        index += 2;
    }

    Some((ql_ast::Path::with_spans(segments, spans), index))
}

fn dependency_import_alias_in_tokens(
    tokens: &[Token],
    index: usize,
) -> Option<(Option<String>, Option<Span>, usize)> {
    if tokens.get(index).map(|token| token.kind) != Some(TokenKind::As) {
        return Some((None, None, index));
    }

    let alias = dependency_import_ident_token(tokens, index + 1)?;
    Some((Some(alias.text.clone()), Some(alias.span), index + 2))
}

fn dependency_import_ident_token(tokens: &[Token], index: usize) -> Option<&Token> {
    let token = tokens.get(index)?;
    (token.kind == TokenKind::Ident).then_some(token)
}

pub(crate) fn dependency_import_occurrence_in_broken_source(
    package: &PackageAnalysis,
    source: &str,
    offset: usize,
) -> Option<BrokenSourceDependencyImportOccurrence> {
    dependency_import_occurrences_in_broken_source(package, source)
        .into_iter()
        .find(|occurrence| occurrence.span.contains(offset))
}

pub(crate) fn dependency_import_occurrences_in_broken_source(
    package: &PackageAnalysis,
    source: &str,
) -> Vec<BrokenSourceDependencyImportOccurrence> {
    let (tokens, _) = lex(source);
    let resolved_bindings = dependency_resolved_import_targets_in_tokens(package, &tokens);
    tokens
        .iter()
        .enumerate()
        .filter_map(|(index, token)| {
            let (binding, target) = resolved_bindings.get(token.text.as_str())?;
            let is_definition = token.span == binding.definition_span;
            if !is_definition
                && !dependency_import_token_matches_broken_source_reference_context(
                    &tokens,
                    index,
                    target.kind,
                )
            {
                return None;
            }
            Some(BrokenSourceDependencyImportOccurrence {
                local_name: binding.local_name.clone(),
                span: token.span,
                is_definition,
                target: target.clone(),
            })
        })
        .collect()
}

pub(crate) fn dependency_value_occurrence_in_broken_source(
    package: &PackageAnalysis,
    source: &str,
    offset: usize,
) -> Option<DependencyValueOccurrence> {
    dependency_value_occurrences_in_broken_source(package, source)
        .into_iter()
        .find(|occurrence| occurrence.reference_span.contains(offset))
}

pub(crate) fn dependency_value_occurrences_in_broken_source(
    package: &PackageAnalysis,
    source: &str,
) -> Vec<DependencyValueOccurrence> {
    let (tokens, _) = lex(source);
    let import_spans = dependency_import_occurrences_in_broken_source(package, source)
        .into_iter()
        .map(|occurrence| occurrence.span)
        .collect::<HashSet<_>>();
    let definition_counts = broken_source_definition_counts_in_tokens(&tokens);
    let import_targets = dependency_resolved_import_targets_in_tokens(package, &tokens);
    let import_struct_bindings = dependency_struct_import_bindings_in_tokens(package, &tokens);

    let mut bindings = broken_source_parameter_candidates_in_tokens(&tokens)
        .into_iter()
        .filter(|candidate| definition_counts.get(candidate.name.as_str()) == Some(&1usize))
        .filter_map(|candidate| {
            let type_root = candidate.type_root?;
            let dependency = import_struct_bindings.get(type_root.as_str())?.clone();
            Some(DependencyValueBinding {
                kind: SymbolKind::Parameter,
                local_name: candidate.name,
                definition_span: candidate.span,
                definition_rename: DependencyValueDefinitionRename::Direct,
                dependency,
            })
        })
        .collect::<Vec<_>>();
    let mut known_bindings = bindings
        .iter()
        .map(|binding| (binding.local_name.clone(), binding.dependency.clone()))
        .collect::<HashMap<_, _>>();

    for candidate in broken_source_local_candidates_in_tokens(&tokens) {
        if definition_counts.get(candidate.name.as_str()) != Some(&1usize) {
            continue;
        }

        let Some(rhs_value) = candidate.rhs_value.as_ref() else {
            continue;
        };
        let dependency = dependency_struct_binding_for_broken_source_value_candidate(
            package,
            &known_bindings,
            &import_struct_bindings,
            &import_targets,
            rhs_value,
        );
        let Some(dependency) = dependency else {
            continue;
        };

        known_bindings.insert(candidate.name.clone(), dependency.clone());
        bindings.push(DependencyValueBinding {
            kind: SymbolKind::Local,
            local_name: candidate.name,
            definition_span: candidate.span,
            definition_rename: DependencyValueDefinitionRename::Direct,
            dependency,
        });
    }

    let mut occurrences = Vec::new();
    for binding in bindings {
        if definition_counts.get(binding.local_name.as_str()) != Some(&1usize) {
            continue;
        }

        for (index, token) in tokens.iter().enumerate() {
            if token.kind != TokenKind::Ident || token.text != binding.local_name {
                continue;
            }
            if token.span != binding.definition_span
                && (import_spans.contains(&token.span)
                    || !dependency_value_token_matches_broken_source_reference_context(
                        &tokens, index,
                    ))
            {
                continue;
            }

            occurrences.push(DependencyValueOccurrence {
                kind: binding.kind,
                local_name: binding.local_name.clone(),
                reference_span: token.span,
                definition_span: binding.definition_span,
                definition_rename: binding.definition_rename.clone(),
                package_name: binding.dependency.package_name.clone(),
                manifest_path: binding.dependency.manifest_path.clone(),
                source_path: binding.dependency.source_path.clone(),
                struct_name: binding.dependency.struct_name.clone(),
                path: binding.dependency.path.clone(),
                is_definition: token.span == binding.definition_span,
            });
        }
    }
    occurrences.sort_by_key(|occurrence| {
        (
            occurrence.reference_span.start,
            occurrence.reference_span.end,
        )
    });
    occurrences.dedup_by(|left, right| {
        left.reference_span == right.reference_span
            && left.definition_span == right.definition_span
            && left.local_name == right.local_name
            && left.kind == right.kind
    });
    occurrences
}

fn dependency_struct_binding_for_broken_source_value_candidate(
    package: &PackageAnalysis,
    known_bindings: &HashMap<String, DependencyStructBinding>,
    import_struct_bindings: &HashMap<String, DependencyStructBinding>,
    import_targets: &HashMap<String, (ImportBinding, DependencyResolvedTarget)>,
    candidate: &BrokenSourceValueCandidate,
) -> Option<DependencyStructBinding> {
    let binding = known_bindings
        .get(candidate.root_name.as_str())
        .filter(|_| {
            !candidate.root_called
                && !candidate.root_question_unwrap
                && !candidate.root_indexed_iterable
        })
        .cloned()
        .or_else(|| {
            import_struct_bindings
                .get(candidate.root_name.as_str())
                .filter(|_| {
                    !candidate.root_called
                        && !candidate.root_question_unwrap
                        && !candidate.root_indexed_iterable
                })
                .cloned()
        })
        .or_else(|| {
            import_targets
                .get(candidate.root_name.as_str())
                .and_then(|(_, target)| {
                    dependency_struct_binding_for_broken_source_import_target(
                        package,
                        target,
                        candidate.root_called,
                        candidate.root_question_unwrap,
                        candidate.root_indexed_iterable,
                    )
                })
        })?;

    dependency_struct_binding_for_broken_source_segments(package, binding, &candidate.segments)
}

fn dependency_struct_binding_for_broken_source_segments(
    package: &PackageAnalysis,
    mut binding: DependencyStructBinding,
    segments: &[BrokenSourceValueSegment],
) -> Option<DependencyStructBinding> {
    for segment in segments {
        binding = match segment.kind {
            BrokenSourceValueSegmentKind::Field => {
                let field = binding.fields.get(&segment.name)?;
                let target = if segment.indexed_iterable {
                    if segment.question_unwrap {
                        field
                            .question_iterable_element_type_definition
                            .as_ref()
                            .or(field.iterable_element_type_definition.as_ref())?
                    } else {
                        field.iterable_element_type_definition.as_ref()?
                    }
                } else if segment.question_unwrap {
                    field
                        .question_type_definition
                        .as_ref()
                        .or(field.type_definition.as_ref())?
                } else {
                    field.type_definition.as_ref()?
                };
                dependency_struct_binding_for_definition_target(package, target)?
            }
            BrokenSourceValueSegmentKind::Method => {
                let method = binding.methods.get(&segment.name)?;
                let target = if segment.indexed_iterable {
                    if segment.question_unwrap {
                        method
                            .question_iterable_element_type_definition
                            .as_ref()
                            .or(method.iterable_element_type_definition.as_ref())?
                    } else {
                        method.iterable_element_type_definition.as_ref()?
                    }
                } else if segment.question_unwrap {
                    method
                        .question_return_type_definition
                        .as_ref()
                        .or(method.return_type_definition.as_ref())?
                } else {
                    method.return_type_definition.as_ref()?
                };
                dependency_struct_binding_for_definition_target(package, target)?
            }
        };
    }

    Some(binding)
}

fn broken_source_definition_counts_in_tokens(tokens: &[Token]) -> HashMap<String, usize> {
    let mut counts = HashMap::new();
    for binding in dependency_import_bindings_in_tokens(tokens) {
        *counts.entry(binding.local_name).or_insert(0) += 1;
    }
    for candidate in broken_source_parameter_candidates_in_tokens(tokens) {
        *counts.entry(candidate.name).or_insert(0) += 1;
    }
    for candidate in broken_source_local_candidates_in_tokens(tokens) {
        *counts.entry(candidate.name).or_insert(0) += 1;
    }
    for name in broken_source_item_definition_names_in_tokens(tokens) {
        *counts.entry(name).or_insert(0) += 1;
    }
    counts
}

fn broken_source_parameter_candidates_in_tokens(
    tokens: &[Token],
) -> Vec<BrokenSourceParameterCandidate> {
    let mut candidates = Vec::new();
    let mut index = 0usize;
    while index < tokens.len() {
        if tokens[index].kind != TokenKind::Fn {
            index += 1;
            continue;
        }

        index += 1;
        while index < tokens.len()
            && !matches!(tokens[index].kind, TokenKind::LParen | TokenKind::Eof)
        {
            index += 1;
        }
        if tokens.get(index).map(|token| token.kind) != Some(TokenKind::LParen) {
            continue;
        }

        index += 1;
        let mut depth = 1usize;
        while index < tokens.len() && depth > 0 {
            match tokens[index].kind {
                TokenKind::LParen => depth += 1,
                TokenKind::RParen => depth = depth.saturating_sub(1),
                TokenKind::Ident
                    if depth == 1
                        && tokens.get(index + 1).map(|token| token.kind)
                            == Some(TokenKind::Colon) =>
                {
                    candidates.push(BrokenSourceParameterCandidate {
                        name: tokens[index].text.clone(),
                        span: tokens[index].span,
                        type_root: tokens
                            .get(index + 2)
                            .filter(|token| token.kind == TokenKind::Ident)
                            .map(|token| token.text.clone()),
                    });
                }
                _ => {}
            }
            index += 1;
        }
    }
    candidates
}

fn broken_source_local_candidates_in_tokens(tokens: &[Token]) -> Vec<BrokenSourceLocalCandidate> {
    let mut candidates = Vec::new();
    let mut index = 0usize;
    while index < tokens.len() {
        if !matches!(tokens[index].kind, TokenKind::Let | TokenKind::Var) {
            index += 1;
            continue;
        }

        let Some(name_token) = tokens
            .get(index + 1)
            .filter(|token| token.kind == TokenKind::Ident)
        else {
            index += 1;
            continue;
        };
        if !matches!(
            tokens.get(index + 2).map(|token| token.kind),
            Some(TokenKind::Eq | TokenKind::Colon)
        ) {
            index += 1;
            continue;
        }

        let mut rhs_root = None;
        let mut cursor = index + 2;
        while cursor < tokens.len() {
            match tokens[cursor].kind {
                TokenKind::Eq => {
                    rhs_root = broken_source_value_candidate_in_tokens(tokens, cursor + 1);
                    break;
                }
                TokenKind::Eof | TokenKind::RBrace => break,
                _ => cursor += 1,
            }
        }

        candidates.push(BrokenSourceLocalCandidate {
            name: name_token.text.clone(),
            span: name_token.span,
            rhs_value: rhs_root,
        });
        index += 1;
    }
    candidates
}

fn broken_source_value_candidate_in_tokens(
    tokens: &[Token],
    start_index: usize,
) -> Option<BrokenSourceValueCandidate> {
    broken_source_value_candidate_with_end_in_tokens(tokens, start_index)
        .map(|(candidate, _)| candidate)
}

fn broken_source_value_candidate_with_end_in_tokens(
    tokens: &[Token],
    start_index: usize,
) -> Option<(BrokenSourceValueCandidate, usize)> {
    let (mut candidate, mut cursor) = match tokens.get(start_index)?.kind {
        TokenKind::Ident => {
            broken_source_ident_value_candidate_with_end_in_tokens(tokens, start_index)?
        }
        TokenKind::LParen => {
            broken_source_parenthesized_value_candidate_with_end_in_tokens(tokens, start_index)?
        }
        _ => return None,
    };
    loop {
        if tokens.get(cursor).map(|token| token.kind) != Some(TokenKind::Dot) {
            break;
        }
        let name_token = tokens.get(cursor + 1)?;
        if name_token.kind != TokenKind::Ident {
            break;
        }
        cursor += 2;

        let kind = if tokens.get(cursor).map(|token| token.kind) == Some(TokenKind::LParen) {
            cursor = token_index_after_balanced_parens(tokens, cursor)?;
            BrokenSourceValueSegmentKind::Method
        } else {
            BrokenSourceValueSegmentKind::Field
        };
        let question_unwrap =
            if tokens.get(cursor).map(|token| token.kind) == Some(TokenKind::Question) {
                cursor += 1;
                true
            } else {
                false
            };
        let (next_cursor, indexed_iterable) =
            token_index_after_bracket_chain(tokens, cursor).unwrap_or((cursor, false));
        cursor = next_cursor;
        candidate.segments.push(BrokenSourceValueSegment {
            name: name_token.text.clone(),
            kind,
            question_unwrap,
            indexed_iterable,
        });
    }

    Some((candidate, cursor))
}

fn broken_source_ident_value_candidate_with_end_in_tokens(
    tokens: &[Token],
    start_index: usize,
) -> Option<(BrokenSourceValueCandidate, usize)> {
    let root = tokens.get(start_index)?;
    if root.kind != TokenKind::Ident {
        return None;
    }

    let mut cursor = start_index + 1;
    let root_called = if tokens.get(cursor).map(|token| token.kind) == Some(TokenKind::LParen) {
        cursor = token_index_after_balanced_parens(tokens, cursor)?;
        true
    } else {
        false
    };
    let root_question_unwrap =
        if tokens.get(cursor).map(|token| token.kind) == Some(TokenKind::Question) {
            cursor += 1;
            true
        } else {
            false
        };
    let (next_cursor, root_indexed_iterable) =
        token_index_after_bracket_chain(tokens, cursor).unwrap_or((cursor, false));
    cursor = next_cursor;

    Some((
        BrokenSourceValueCandidate {
            root_name: root.text.clone(),
            root_span: root.span,
            root_called,
            root_question_unwrap,
            root_indexed_iterable,
            segments: Vec::new(),
        },
        cursor,
    ))
}

fn broken_source_parenthesized_value_candidate_with_end_in_tokens(
    tokens: &[Token],
    start_index: usize,
) -> Option<(BrokenSourceValueCandidate, usize)> {
    if tokens.get(start_index).map(|token| token.kind) != Some(TokenKind::LParen) {
        return None;
    }

    let close_after = token_index_after_balanced_parens(tokens, start_index)?;
    let mut candidate =
        broken_source_parenthesized_value_candidate_in_tokens(tokens, start_index, close_after)?;
    let mut cursor = close_after;
    let outer_question_unwrap =
        if tokens.get(cursor).map(|token| token.kind) == Some(TokenKind::Question) {
            cursor += 1;
            true
        } else {
            false
        };
    if outer_question_unwrap {
        if candidate.root_question_unwrap {
            return None;
        }
        candidate.root_question_unwrap = true;
    }
    let (next_cursor, outer_indexed_iterable) =
        token_index_after_bracket_chain(tokens, cursor).unwrap_or((cursor, false));
    if outer_indexed_iterable {
        if candidate.root_indexed_iterable {
            return None;
        }
        candidate.root_indexed_iterable = true;
    }
    cursor = next_cursor;

    Some((candidate, cursor))
}

fn broken_source_parenthesized_value_candidate_in_tokens(
    tokens: &[Token],
    open_index: usize,
    close_after: usize,
) -> Option<BrokenSourceValueCandidate> {
    let inner_start = open_index + 1;
    let inner_end = close_after.checked_sub(1)?;
    if inner_start >= inner_end {
        return None;
    }

    if let Some((candidate, end)) =
        broken_source_value_candidate_with_end_in_tokens(tokens, inner_start)
        && end == inner_end
    {
        return Some(candidate);
    }

    match tokens.get(inner_start)?.kind {
        TokenKind::If => broken_source_if_value_candidate_in_tokens(tokens, inner_start, inner_end),
        TokenKind::Match => {
            broken_source_match_value_candidate_in_tokens(tokens, inner_start, inner_end)
        }
        _ => None,
    }
}

fn broken_source_if_value_candidate_in_tokens(
    tokens: &[Token],
    if_index: usize,
    end_index: usize,
) -> Option<BrokenSourceValueCandidate> {
    if tokens.get(if_index).map(|token| token.kind) != Some(TokenKind::If) {
        return None;
    }

    let then_open =
        token_index_of_top_level_kind(tokens, if_index + 1, end_index, TokenKind::LBrace)?;
    let then_close_after = token_index_after_balanced_braces(tokens, then_open)?;
    let then_candidate =
        broken_source_block_tail_value_candidate_in_tokens(tokens, then_open, then_close_after)?;
    if tokens.get(then_close_after).map(|token| token.kind) != Some(TokenKind::Else) {
        return None;
    }

    let else_start = then_close_after + 1;
    let else_candidate = match tokens.get(else_start)?.kind {
        TokenKind::LBrace => {
            let else_close_after = token_index_after_balanced_braces(tokens, else_start)?;
            if else_close_after != end_index {
                return None;
            }
            broken_source_block_tail_value_candidate_in_tokens(
                tokens,
                else_start,
                else_close_after,
            )?
        }
        TokenKind::If => broken_source_if_value_candidate_in_tokens(tokens, else_start, end_index)?,
        TokenKind::Match => {
            broken_source_match_value_candidate_in_tokens(tokens, else_start, end_index)?
        }
        _ => broken_source_value_candidate_ending_at_in_tokens(tokens, else_start, end_index)?,
    };

    broken_source_value_candidate_matches_shape(&then_candidate, &else_candidate)
        .then_some(then_candidate)
}

fn broken_source_match_value_candidate_in_tokens(
    tokens: &[Token],
    match_index: usize,
    end_index: usize,
) -> Option<BrokenSourceValueCandidate> {
    if tokens.get(match_index).map(|token| token.kind) != Some(TokenKind::Match) {
        return None;
    }

    let arms_open =
        token_index_of_top_level_kind(tokens, match_index + 1, end_index, TokenKind::LBrace)?;
    let arms_close_after = token_index_after_balanced_braces(tokens, arms_open)?;
    if arms_close_after != end_index {
        return None;
    }

    let mut cursor = arms_open + 1;
    let mut common = None::<BrokenSourceValueCandidate>;
    while cursor < end_index - 1 {
        let arrow_index =
            token_index_of_top_level_kind(tokens, cursor, end_index - 1, TokenKind::FatArrow)?;
        let body_start = arrow_index + 1;
        let candidate = match tokens.get(body_start)?.kind {
            TokenKind::LBrace => {
                let body_close_after = token_index_after_balanced_braces(tokens, body_start)?;
                let candidate = broken_source_block_tail_value_candidate_in_tokens(
                    tokens,
                    body_start,
                    body_close_after,
                )?;
                cursor = body_close_after;
                candidate
            }
            _ => {
                let body_end =
                    token_index_of_next_match_arm_separator(tokens, body_start, end_index - 1)
                        .unwrap_or(end_index - 1);
                let candidate = broken_source_value_candidate_ending_at_in_tokens(
                    tokens, body_start, body_end,
                )?;
                cursor = body_end;
                candidate
            }
        };

        match common.as_ref() {
            Some(existing)
                if !broken_source_value_candidate_matches_shape(existing, &candidate) =>
            {
                return None;
            }
            Some(_) => {}
            None => common = Some(candidate),
        }

        if tokens.get(cursor).map(|token| token.kind) == Some(TokenKind::Comma) {
            cursor += 1;
        }
    }

    common
}

fn broken_source_segments_with_stop_in_tokens(
    tokens: &[Token],
    mut cursor: usize,
    stop_index: usize,
) -> Option<Vec<BrokenSourceValueSegment>> {
    let mut segments = Vec::new();
    loop {
        if cursor == stop_index {
            return Some(segments);
        }
        if cursor > stop_index || tokens.get(cursor).map(|token| token.kind) != Some(TokenKind::Dot)
        {
            return None;
        }

        let name_token = tokens.get(cursor + 1)?;
        if name_token.kind != TokenKind::Ident {
            return None;
        }
        cursor += 2;

        let kind = if tokens.get(cursor).map(|token| token.kind) == Some(TokenKind::LParen) {
            cursor = token_index_after_balanced_parens(tokens, cursor)?;
            BrokenSourceValueSegmentKind::Method
        } else {
            BrokenSourceValueSegmentKind::Field
        };
        let question_unwrap =
            if tokens.get(cursor).map(|token| token.kind) == Some(TokenKind::Question) {
                cursor += 1;
                true
            } else {
                false
            };
        let (next_cursor, indexed_iterable) =
            token_index_after_bracket_chain(tokens, cursor).unwrap_or((cursor, false));
        cursor = next_cursor;
        if cursor > stop_index {
            return None;
        }
        segments.push(BrokenSourceValueSegment {
            name: name_token.text.clone(),
            kind,
            question_unwrap,
            indexed_iterable,
        });
    }
}

pub(crate) fn token_index_after_balanced_parens(
    tokens: &[Token],
    open_index: usize,
) -> Option<usize> {
    if tokens.get(open_index).map(|token| token.kind) != Some(TokenKind::LParen) {
        return None;
    }

    let mut depth = 1usize;
    let mut index = open_index + 1;
    while index < tokens.len() {
        match tokens[index].kind {
            TokenKind::LParen => depth += 1,
            TokenKind::RParen => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(index + 1);
                }
            }
            _ => {}
        }
        index += 1;
    }
    None
}

fn token_index_after_balanced_braces(tokens: &[Token], open_index: usize) -> Option<usize> {
    if tokens.get(open_index).map(|token| token.kind) != Some(TokenKind::LBrace) {
        return None;
    }

    let mut depth = 1usize;
    let mut index = open_index + 1;
    while index < tokens.len() {
        match tokens[index].kind {
            TokenKind::LBrace => depth += 1,
            TokenKind::RBrace => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(index + 1);
                }
            }
            _ => {}
        }
        index += 1;
    }
    None
}

fn token_index_after_balanced_brackets(tokens: &[Token], open_index: usize) -> Option<usize> {
    if tokens.get(open_index).map(|token| token.kind) != Some(TokenKind::LBracket) {
        return None;
    }

    let mut depth = 1usize;
    let mut index = open_index + 1;
    while index < tokens.len() {
        match tokens[index].kind {
            TokenKind::LBracket => depth += 1,
            TokenKind::RBracket => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(index + 1);
                }
            }
            _ => {}
        }
        index += 1;
    }
    None
}

fn broken_source_block_tail_value_candidate_in_tokens(
    tokens: &[Token],
    open_index: usize,
    close_after: usize,
) -> Option<BrokenSourceValueCandidate> {
    if close_after <= open_index + 1 {
        return None;
    }
    broken_source_value_candidate_ending_at_in_tokens(tokens, open_index + 1, close_after - 1)
}

fn broken_source_value_candidate_ending_at_in_tokens(
    tokens: &[Token],
    start_index: usize,
    end_index: usize,
) -> Option<BrokenSourceValueCandidate> {
    if start_index >= end_index {
        return None;
    }

    (start_index..end_index).rev().find_map(|index| {
        broken_source_value_candidate_with_end_in_tokens(tokens, index)
            .and_then(|(candidate, cursor)| (cursor == end_index).then_some(candidate))
    })
}

pub(crate) fn broken_source_value_candidate_with_stop_in_tokens(
    tokens: &[Token],
    start_index: usize,
    stop_index: usize,
) -> Option<BrokenSourceValueCandidate> {
    let (mut candidate, mut cursor) = match tokens.get(start_index)?.kind {
        TokenKind::Ident => {
            broken_source_ident_value_candidate_with_end_in_tokens(tokens, start_index)?
        }
        TokenKind::LParen => {
            broken_source_parenthesized_value_candidate_with_end_in_tokens(tokens, start_index)?
        }
        _ => return None,
    };
    if cursor > stop_index {
        return None;
    }
    let segments = broken_source_segments_with_stop_in_tokens(tokens, cursor, stop_index)?;
    candidate.segments.extend(segments);
    cursor = stop_index;
    (cursor == stop_index).then_some(candidate)
}

fn broken_source_value_candidate_matches_shape(
    left: &BrokenSourceValueCandidate,
    right: &BrokenSourceValueCandidate,
) -> bool {
    left.root_name == right.root_name
        && left.root_called == right.root_called
        && left.root_question_unwrap == right.root_question_unwrap
        && left.root_indexed_iterable == right.root_indexed_iterable
        && left.segments == right.segments
}

fn token_index_of_top_level_kind(
    tokens: &[Token],
    start_index: usize,
    end_index: usize,
    expected: TokenKind,
) -> Option<usize> {
    let mut paren_depth = 0usize;
    let mut brace_depth = 0usize;
    let mut bracket_depth = 0usize;
    for index in start_index..end_index {
        match tokens.get(index)?.kind {
            TokenKind::LParen => paren_depth += 1,
            TokenKind::RParen => paren_depth = paren_depth.saturating_sub(1),
            TokenKind::LBrace => {
                if paren_depth == 0
                    && brace_depth == 0
                    && bracket_depth == 0
                    && expected == TokenKind::LBrace
                {
                    return Some(index);
                }
                brace_depth += 1;
            }
            TokenKind::RBrace => brace_depth = brace_depth.saturating_sub(1),
            TokenKind::LBracket => bracket_depth += 1,
            TokenKind::RBracket => bracket_depth = bracket_depth.saturating_sub(1),
            kind if kind == expected
                && paren_depth == 0
                && brace_depth == 0
                && bracket_depth == 0 =>
            {
                return Some(index);
            }
            _ => {}
        }
    }
    None
}

fn token_index_of_next_match_arm_separator(
    tokens: &[Token],
    start_index: usize,
    end_index: usize,
) -> Option<usize> {
    let mut paren_depth = 0usize;
    let mut brace_depth = 0usize;
    let mut bracket_depth = 0usize;
    for index in start_index..end_index {
        match tokens.get(index)?.kind {
            TokenKind::LParen => paren_depth += 1,
            TokenKind::RParen => paren_depth = paren_depth.saturating_sub(1),
            TokenKind::LBrace => brace_depth += 1,
            TokenKind::RBrace => brace_depth = brace_depth.saturating_sub(1),
            TokenKind::LBracket => bracket_depth += 1,
            TokenKind::RBracket => bracket_depth = bracket_depth.saturating_sub(1),
            TokenKind::Comma if paren_depth == 0 && brace_depth == 0 && bracket_depth == 0 => {
                return Some(index);
            }
            _ => {}
        }
    }
    None
}

fn token_index_after_bracket_chain(tokens: &[Token], mut cursor: usize) -> Option<(usize, bool)> {
    let mut indexed_iterable = false;
    while tokens.get(cursor).map(|token| token.kind) == Some(TokenKind::LBracket) {
        cursor = token_index_after_balanced_brackets(tokens, cursor)?;
        indexed_iterable = true;
    }
    Some((cursor, indexed_iterable))
}

fn broken_source_item_definition_names_in_tokens(tokens: &[Token]) -> Vec<String> {
    tokens
        .iter()
        .enumerate()
        .filter_map(|(index, token)| match token.kind {
            TokenKind::Fn
            | TokenKind::Const
            | TokenKind::Static
            | TokenKind::Struct
            | TokenKind::Data
            | TokenKind::Enum
            | TokenKind::Trait
            | TokenKind::Type
            | TokenKind::Opaque => tokens
                .get(index + 1)
                .filter(|next| next.kind == TokenKind::Ident)
                .map(|next| next.text.clone()),
            _ => None,
        })
        .collect()
}

fn dependency_struct_import_bindings_in_tokens(
    package: &PackageAnalysis,
    tokens: &[Token],
) -> HashMap<String, DependencyStructBinding> {
    dependency_resolved_import_targets_in_tokens(package, tokens)
        .into_iter()
        .filter_map(|(local_name, (_, target))| {
            let binding = dependency_struct_binding_for_definition_target(
                package,
                &DependencyDefinitionTarget {
                    package_name: target.package_name,
                    manifest_path: target.manifest_path,
                    source_path: target.source_path,
                    kind: target.kind,
                    name: target.name,
                    path: target.path,
                    span: target.definition_span,
                },
            )?;
            Some((local_name, binding))
        })
        .collect()
}

pub(crate) fn dependency_symbol_for_broken_source_target<'a>(
    package: &'a PackageAnalysis,
    target: &DependencyResolvedTarget,
) -> Option<(&'a DependencyInterface, &'a DependencySymbol)> {
    let mut exact_matches = package
        .dependencies
        .iter()
        .filter(|dependency| {
            dependency.artifact.package_name == target.package_name
                && dependency.manifest.manifest_path == target.manifest_path
        })
        .flat_map(|dependency| {
            dependency
                .symbols()
                .iter()
                .filter(move |symbol| {
                    symbol.kind == target.kind
                        && symbol.name == target.name
                        && symbol.source_path == target.source_path
                })
                .map(move |symbol| (dependency, symbol))
        })
        .collect::<Vec<_>>();
    if exact_matches.len() == 1 {
        return exact_matches.pop();
    }

    let mut loose_matches = package
        .dependencies
        .iter()
        .filter(|dependency| {
            dependency.artifact.package_name == target.package_name
                && dependency.manifest.manifest_path == target.manifest_path
        })
        .flat_map(|dependency| {
            dependency
                .symbols()
                .iter()
                .filter(move |symbol| symbol.kind == target.kind && symbol.name == target.name)
                .map(move |symbol| (dependency, symbol))
        })
        .collect::<Vec<_>>();
    if loose_matches.len() != 1 {
        return None;
    }
    loose_matches.pop()
}

fn dependency_struct_binding_for_broken_source_import_target(
    package: &PackageAnalysis,
    target: &DependencyResolvedTarget,
    root_called: bool,
    root_question_unwrap: bool,
    root_indexed_iterable: bool,
) -> Option<DependencyStructBinding> {
    let (dependency, symbol) = dependency_symbol_for_broken_source_target(package, target)?;
    let target = match target.kind {
        SymbolKind::Function if root_called => {
            if root_indexed_iterable {
                if root_question_unwrap {
                    dependency.function_question_iterable_element_type_target(symbol)?
                } else {
                    dependency.function_iterable_element_type_target(symbol)?
                }
            } else if root_question_unwrap {
                dependency.function_question_return_type_target(symbol)?
            } else {
                dependency.function_return_type_target(symbol)?
            }
        }
        SymbolKind::Const | SymbolKind::Static if !root_called => {
            if root_indexed_iterable {
                if root_question_unwrap {
                    dependency.global_question_iterable_element_type_target(symbol)?
                } else {
                    dependency.global_iterable_element_type_target(symbol)?
                }
            } else if root_question_unwrap {
                dependency.global_question_type_target(symbol)?
            } else {
                dependency.global_type_target(symbol)?
            }
        }
        _ => return None,
    };
    dependency_struct_binding_for_definition_target(package, &target)
}

pub(crate) fn dependency_member_receiver_binding_in_broken_source(
    package: &PackageAnalysis,
    source: &str,
    site: &BrokenSourceDependencyMemberSite,
) -> Option<DependencyStructBinding> {
    let candidate = &site.receiver_candidate;
    let root_binding = dependency_value_occurrences_in_broken_source(package, source)
        .into_iter()
        .find(|occurrence| {
            !candidate.root_called
                && !candidate.root_question_unwrap
                && occurrence.reference_span == candidate.root_span
        })
        .and_then(|occurrence| dependency_value_target_for_occurrence(package, &occurrence))
        .and_then(|target| {
            dependency_struct_binding_for_definition_target(
                package,
                &DependencyDefinitionTarget {
                    package_name: target.package_name,
                    manifest_path: target.manifest_path,
                    source_path: target.source_path,
                    kind: SymbolKind::Struct,
                    name: target.struct_name,
                    path: target.path,
                    span: target.definition_span,
                },
            )
        })
        .or_else(|| {
            dependency_import_occurrences_in_broken_source(package, source)
                .into_iter()
                .find(|occurrence| occurrence.span == candidate.root_span)
                .and_then(|occurrence| {
                    dependency_struct_binding_for_broken_source_import_target(
                        package,
                        &occurrence.target,
                        candidate.root_called,
                        candidate.root_question_unwrap,
                        candidate.root_indexed_iterable,
                    )
                })
        })?;
    dependency_struct_binding_for_broken_source_segments(package, root_binding, &candidate.segments)
}

pub(crate) fn dependency_struct_field_target_in_broken_source(
    package: &PackageAnalysis,
    source: &str,
    offset: usize,
) -> Option<DependencyStructFieldTarget> {
    let site = dependency_member_site_in_broken_source(source, offset)?;
    if site.member_kind != BrokenSourceValueSegmentKind::Field {
        return None;
    }
    let binding = dependency_member_receiver_binding_in_broken_source(package, source, &site)?;
    let field = binding.fields.get(&site.member_name)?.clone();
    Some(DependencyStructFieldTarget {
        reference_span: site.member_span,
        package_name: binding.package_name,
        manifest_path: binding.manifest_path,
        source_path: binding.source_path,
        struct_name: binding.struct_name,
        name: field.name.clone(),
        detail: field.detail.clone(),
        path: binding.path,
        definition_span: field.definition_span,
    })
}

pub(crate) fn dependency_method_target_in_broken_source(
    package: &PackageAnalysis,
    source: &str,
    offset: usize,
) -> Option<DependencyMethodTarget> {
    let site = dependency_member_site_in_broken_source(source, offset)?;
    if site.member_kind != BrokenSourceValueSegmentKind::Method {
        return None;
    }
    let binding = dependency_member_receiver_binding_in_broken_source(package, source, &site)?;
    let method = binding.methods.get(&site.member_name)?.clone();
    Some(DependencyMethodTarget {
        reference_span: site.member_span,
        package_name: binding.package_name,
        manifest_path: binding.manifest_path,
        source_path: method.source_path.clone(),
        struct_name: binding.struct_name,
        name: method.name.clone(),
        detail: method.detail.clone(),
        path: binding.path,
        definition_span: method.definition_span,
    })
}

pub(crate) fn dependency_resolved_import_targets_in_tokens(
    package: &PackageAnalysis,
    tokens: &[Token],
) -> HashMap<String, (ImportBinding, DependencyResolvedTarget)> {
    let mut grouped_bindings = HashMap::<String, Vec<ImportBinding>>::new();
    for binding in dependency_import_bindings_in_tokens(tokens) {
        grouped_bindings
            .entry(binding.local_name.clone())
            .or_default()
            .push(binding);
    }

    grouped_bindings
        .into_iter()
        .filter_map(|(local_name, bindings)| {
            let mut matches = bindings
                .into_iter()
                .filter_map(|binding| {
                    let (dependency, symbol) =
                        package.resolve_dependency_import_binding(&binding)?;
                    let definition_span = dependency.artifact_span_for(symbol)?;
                    let import_span = binding.definition_span;
                    Some((
                        binding,
                        DependencyResolvedTarget {
                            import_span,
                            package_name: dependency.artifact.package_name.clone(),
                            manifest_path: dependency.manifest.manifest_path.clone(),
                            source_path: symbol.source_path.clone(),
                            kind: symbol.kind,
                            name: symbol.name.clone(),
                            detail: symbol.detail.clone(),
                            path: dependency.interface_path.clone(),
                            definition_span,
                        },
                    ))
                })
                .collect::<Vec<_>>();
            if matches.len() != 1 {
                return None;
            }
            matches.pop().map(|resolved| (local_name, resolved))
        })
        .collect()
}

fn dependency_import_token_matches_broken_source_reference_context(
    tokens: &[Token],
    index: usize,
    kind: SymbolKind,
) -> bool {
    let prev_kind = index
        .checked_sub(1)
        .and_then(|index| tokens.get(index))
        .map(|token| token.kind);
    let next_kind = tokens.get(index + 1).map(|token| token.kind);

    if matches!(prev_kind, Some(TokenKind::Dot | TokenKind::As)) {
        return false;
    }

    if matches!(
        next_kind,
        Some(
            TokenKind::LParen
                | TokenKind::LBracket
                | TokenKind::LBrace
                | TokenKind::Dot
                | TokenKind::Question
        )
    ) {
        return true;
    }

    matches!(prev_kind, Some(TokenKind::Colon | TokenKind::Arrow))
        || matches!(
            (kind, next_kind),
            (
                SymbolKind::Struct | SymbolKind::Enum | SymbolKind::Trait | SymbolKind::TypeAlias,
                Some(TokenKind::Comma | TokenKind::RParen | TokenKind::Eq)
            ) | (SymbolKind::Trait, Some(TokenKind::For))
        )
}

fn dependency_value_token_matches_broken_source_reference_context(
    tokens: &[Token],
    index: usize,
) -> bool {
    let prev_kind = index
        .checked_sub(1)
        .and_then(|index| tokens.get(index))
        .map(|token| token.kind);
    let next_kind = tokens.get(index + 1).map(|token| token.kind);

    if matches!(
        prev_kind,
        Some(
            TokenKind::Dot
                | TokenKind::As
                | TokenKind::Colon
                | TokenKind::Use
                | TokenKind::Let
                | TokenKind::Var
                | TokenKind::Fn
                | TokenKind::Const
                | TokenKind::Static
                | TokenKind::Struct
                | TokenKind::Data
                | TokenKind::Enum
                | TokenKind::Trait
                | TokenKind::Type
                | TokenKind::Opaque
                | TokenKind::Package
        )
    ) {
        return false;
    }

    !matches!(next_kind, Some(TokenKind::Colon | TokenKind::As))
}

pub(crate) fn dependency_import_local_names_in_module(module: &ql_ast::Module) -> HashSet<String> {
    let mut local_names = HashSet::new();
    for use_decl in &module.uses {
        if let Some(group) = &use_decl.group {
            for item in group {
                let binding = ImportBinding::grouped(&use_decl.prefix, item);
                local_names.insert(binding.local_name);
            }
            continue;
        }

        let binding = ImportBinding::direct(use_decl);
        local_names.insert(binding.local_name);
    }
    local_names
}
