use ql_ast::{FunctionDecl, ItemKind, Module, Param};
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
        // A generic implementation needs the trait's type arguments substituted
        // into the copied body, which this forwarder does not render.
        if !impl_block.generics.is_empty() {
            continue;
        }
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

        let rendered = format!("extend {} {{\n{}\n}}", target.trim(), indent(&methods));
        if !forwarders.contains(&rendered) {
            forwarders.push(rendered);
        }
    }
    forwarders.join("\n\n")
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
