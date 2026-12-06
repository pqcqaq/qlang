use ql_ast::{FunctionDecl, GenericParam, ItemKind, Module, Param, Path, TypeExpr, TypeExprKind};
use ql_parser::parse_source;

/// Render the methods a trait provides for an implementation that omits them, as
/// `extend` blocks on the implemented type.
///
/// A trait method that carries a body is provided by the trait, so an
/// implementation of that trait makes it a member of the receiver without
/// restating it. The type checker resolves such a call against the trait's
/// declaration, but the backend can only emit a receiver method whose type is a
/// concrete `impl`/`extend` target, so the call has no function to lower.
/// Materialising the trait's body as an `extend` method gives it one, and the
/// body is copied verbatim so the two stages see the same code.
///
/// A generic implementation gets its parameters back on the `extend` copy:
/// `impl[T] Named for Pair[T]` forwards to `extend [T] Pair[T]`. The block then
/// monomorphises once per instantiation of its target type, exactly like the
/// `impl` it copies, so a bound call lands on the copy for the instantiated
/// receiver type instead of falling back to the trait declaration.
pub(crate) fn render_trait_default_method_forwarders(source: &str) -> String {
    let Ok(module) = parse_source(source) else {
        return String::new();
    };

    let mut forwarders = Vec::new();
    for item in &module.items {
        let ItemKind::Impl(impl_block) = &item.kind else {
            continue;
        };
        let Some(trait_ty) = &impl_block.trait_ty else {
            continue;
        };
        // A generic implementation is forwarded with its own type parameters:
        // `impl[T] Named for Pair[T]` becomes `extend [T] Pair[T]`, so the copy
        // is a generic `extend` block that monomorphises per receiver type.
        let Some(generics) =
            extend_generic_params(source, &impl_block.generics, &impl_block.target)
        else {
            continue;
        };
        let Some(trait_decl) = trait_decl_named(&module, source, trait_ty.span) else {
            continue;
        };
        if !trait_decl.generics.is_empty() {
            continue;
        }
        let target = span_text(source, impl_block.target.span);
        if target.trim().is_empty() {
            continue;
        }

        let mut methods = Vec::new();
        for declared in &trait_decl.methods {
            if !is_forwardable_default(declared) {
                continue;
            }
            if impl_block
                .methods
                .iter()
                .any(|method| method.name == declared.name)
            {
                continue;
            }
            let body = span_text(source, declared.span);
            if body.trim().is_empty() {
                continue;
            }
            methods.push(body.trim().to_owned());
        }
        if methods.is_empty() {
            continue;
        }

        let rendered = format!(
            "extend {generics}{} {{\n{}\n}}",
            target.trim(),
            indent(&methods)
        );
        if !forwarders.contains(&rendered) {
            forwarders.push(rendered);
        }
    }
    forwarders.join("\n\n")
}

/// The generic parameter list a generic `impl` header contributes to its
/// `extend` copy, or `None` when the copy cannot be spelled.
///
/// `impl[T] Named for Pair[T]` forwards to `extend [T] Pair[T]`, so every block
/// parameter has to reappear as a target type argument in declaration order:
/// that is what lets the `extend` block instantiate exactly like the original
/// block. A parameter the target leaves unconstrained has no argument to bind
/// on the copy, so such a block is not forwarded (and keeps its diagnostic).
fn extend_generic_params(
    source: &str,
    generics: &[GenericParam],
    target: &TypeExpr,
) -> Option<String> {
    if generics.is_empty() {
        return Some(String::new());
    }
    let TypeExprKind::Named { args, .. } = &target.kind else {
        return None;
    };
    if args.len() != generics.len() {
        return None;
    }
    for (argument, generic) in args.iter().zip(generics) {
        let TypeExprKind::Named { path, args } = &argument.kind else {
            return None;
        };
        if !args.is_empty() || path.segments.len() != 1 || path.segments[0] != generic.name {
            return None;
        }
    }

    let rendered = generics
        .iter()
        .map(|generic| {
            if generic.bounds.is_empty() {
                return generic.name.clone();
            }
            let bounds = generic
                .bounds
                .iter()
                .map(|bound| path_text(source, bound))
                .collect::<Vec<_>>()
                .join(" + ");
            format!("{}: {bounds}", generic.name)
        })
        .collect::<Vec<_>>()
        .join(", ");
    Some(format!("[{rendered}] "))
}

/// The source text of a type/trait path, falling back to its segments when the
/// parser did not record spans.
fn path_text(source: &str, path: &Path) -> String {
    match (path.first_segment_span(), path.last_segment_span()) {
        (Some(first), Some(last)) => span_text(source, ql_span::Span::new(first.start, last.end)),
        _ => path.segments.join("::"),
    }
}

/// The trait declaration a `impl Trait for Type` header names. The trait is
/// named by the last segment, so a qualified `pkg::Trait` resolves too.
fn trait_decl_named<'a>(
    module: &'a Module,
    source: &str,
    trait_ty_span: ql_span::Span,
) -> Option<&'a ql_ast::TraitDecl> {
    let path = span_text(source, trait_ty_span);
    let name = path.rsplit("::").next().unwrap_or(&path).trim();
    if name.is_empty() {
        return None;
    }
    module.items.iter().find_map(|item| match &item.kind {
        ItemKind::Trait(trait_decl) if trait_decl.name == name => Some(trait_decl),
        _ => None,
    })
}

/// Whether `method` is a trait method the trait provides for its
/// implementations: one that carries a body and takes a receiver, which is what
/// makes it a member of an implementing type.
fn is_forwardable_default(method: &FunctionDecl) -> bool {
    method.body.is_some()
        && matches!(method.params.first(), Some(Param::Receiver { .. }))
        && method.generics.is_empty()
        && method.where_clause.is_empty()
        && !method.is_async
        && !method.is_unsafe
        && method.abi.is_none()
}

/// The text between two byte offsets, or nothing when it is not a whole slice.
fn span_text(source: &str, span: ql_span::Span) -> String {
    source
        .get(span.start..span.end)
        .unwrap_or_default()
        .to_owned()
}

fn indent(methods: &[String]) -> String {
    methods
        .iter()
        .flat_map(|method| method.lines())
        .map(|line| {
            if line.trim().is_empty() {
                String::new()
            } else {
                format!("    {line}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
#[path = "trait_default_method_forwarders_tests.rs"]
mod tests;
