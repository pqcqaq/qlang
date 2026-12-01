//! Reject struct and enum types that embed themselves by value.
//!
//! A by-value cycle such as `struct A { b: B } struct B { a: A }` has no
//! finite size: no layout exists for it, so lowering one would unfold the type
//! until the compiler runs out of stack. Reporting the cycle here keeps every
//! aggregate the back end lowers finite. Recursion through a raw pointer or a task
//! handle stays legal, because neither one embeds the value.

use std::collections::{BTreeMap, BTreeSet};

use ql_diagnostics::{Diagnostic, Label};
use ql_hir::{Field, ItemId, ItemKind, Module, VariantFields};
use ql_resolve::ResolutionMap;
use ql_span::Span;

use crate::types::{
    Ty, generic_type_substitutions, item_display_name, lower_type, substitute_generic_ty,
};

/// One edge of the by-value graph: an aggregate a field embeds.
struct Edge {
    item_id: ItemId,
    args: Vec<Ty>,
    field: FieldRef,
}

/// One instantiation on the by-value path being expanded.
struct Step {
    item_id: ItemId,
    /// The field this step was reached through, for the diagnostic labels.
    via: Option<FieldRef>,
}

/// The field a path step was reached through.
struct FieldRef {
    name: String,
    span: Span,
    ty_text: String,
}

pub(crate) fn check_module(module: &Module, resolution: &ResolutionMap) -> Vec<Diagnostic> {
    let mut checker = Checker {
        module,
        resolution,
        diagnostics: Vec::new(),
        reported: BTreeSet::new(),
    };

    for &item_id in &module.items {
        let generics = match &module.item(item_id).kind {
            ItemKind::Struct(struct_decl) => &struct_decl.generics,
            ItemKind::Enum(enum_decl) => &enum_decl.generics,
            _ => continue,
        };
        let args = generics
            .iter()
            .map(|generic| Ty::Generic(generic.name.clone()))
            .collect();
        checker.walk(item_id, args, None, &mut Vec::new());
    }

    checker.diagnostics
}

struct Checker<'a> {
    module: &'a Module,
    resolution: &'a ResolutionMap,
    diagnostics: Vec<Diagnostic>,
    /// The member sets already reported, so a cycle is reported once.
    reported: BTreeSet<Vec<usize>>,
}

impl Checker<'_> {
    /// Depth-first search over by-value edges. `path` holds the aggregates being
    /// expanded, keyed by item id alone: any by-value restart of the same struct
    /// or enum is infinite whatever its type arguments are, because the layout of a
    /// value may not contain itself. Arguments only name the instantiation in the
    /// message.
    fn walk(
        &mut self,
        item_id: ItemId,
        args: Vec<Ty>,
        via: Option<FieldRef>,
        path: &mut Vec<Step>,
    ) {
        if let Some(index) = path.iter().position(|step| step.item_id == item_id) {
            self.report_cycle(&path[index..], via);
            return;
        }

        let edges = self.value_edges(item_id, &args);
        path.push(Step { item_id, via });
        for edge in edges {
            self.walk(edge.item_id, edge.args, Some(edge.field), path);
        }
        path.pop();
    }

    /// Every aggregate `item_id` embeds by value, one edge per field.
    fn value_edges(&self, item_id: ItemId, args: &[Ty]) -> Vec<Edge> {
        let mut edges = Vec::new();
        let mut aliases = Vec::new();
        match &self.module.item(item_id).kind {
            ItemKind::Struct(struct_decl) => {
                if let Some(substitutions) = generic_type_substitutions(&struct_decl.generics, args)
                {
                    self.field_edges(
                        &struct_decl.fields,
                        &substitutions,
                        &mut aliases,
                        &mut edges,
                    );
                }
            }
            ItemKind::Enum(enum_decl) => {
                let Some(substitutions) = generic_type_substitutions(&enum_decl.generics, args)
                else {
                    return edges;
                };
                for variant in &enum_decl.variants {
                    match &variant.fields {
                        VariantFields::Unit => {}
                        VariantFields::Tuple(items) => {
                            for &type_id in items {
                                let field_ty = substitute_generic_ty(
                                    lower_type(self.module, self.resolution, type_id),
                                    &substitutions,
                                );
                                let field = FieldRef {
                                    name: variant.name.clone(),
                                    span: variant.name_span,
                                    ty_text: field_ty.to_string(),
                                };
                                self.collect_edges(&field_ty, &field, &mut aliases, &mut edges);
                            }
                        }
                        VariantFields::Struct(fields) => {
                            self.field_edges(fields, &substitutions, &mut aliases, &mut edges);
                        }
                    }
                }
            }
            _ => {}
        }
        edges
    }

    fn field_edges(
        &self,
        fields: &[Field],
        substitutions: &BTreeMap<String, Ty>,
        aliases: &mut Vec<ItemId>,
        edges: &mut Vec<Edge>,
    ) {
        for field in fields {
            let field_ty = substitute_generic_ty(
                lower_type(self.module, self.resolution, field.ty),
                substitutions,
            );
            let reference = FieldRef {
                name: field.name.clone(),
                span: field.name_span,
                ty_text: field_ty.to_string(),
            };
            self.collect_edges(&field_ty, &reference, aliases, edges);
        }
    }

    /// Every aggregate `ty` embeds by value. Raw pointers and task handles do not
    /// embed their contents, so the walk stops there; an array embeds its element
    /// whatever its length, since a type that cannot be written down is not made
    /// finite by a length of zero.
    fn collect_edges(
        &self,
        ty: &Ty,
        field: &FieldRef,
        aliases: &mut Vec<ItemId>,
        edges: &mut Vec<Edge>,
    ) {
        match ty {
            Ty::Pointer { .. } | Ty::TaskHandle(_) => {}
            Ty::Builtin(_) | Ty::Generic(_) | Ty::Unknown | Ty::Callable { .. } => {}
            Ty::Import { .. } | Ty::Named { .. } => {}
            Ty::Array { element, .. } => self.collect_edges(element, field, aliases, edges),
            Ty::Tuple(items) => {
                for item in items {
                    self.collect_edges(item, field, aliases, edges);
                }
            }
            Ty::Item { item_id, args, .. } => match &self.module.item(*item_id).kind {
                ItemKind::Struct(_) | ItemKind::Enum(_) => edges.push(Edge {
                    item_id: *item_id,
                    args: args.clone(),
                    field: FieldRef {
                        name: field.name.clone(),
                        span: field.span,
                        ty_text: field.ty_text.clone(),
                    },
                }),
                ItemKind::TypeAlias(alias) => {
                    // An alias cycle is reported on its own; stop here so this
                    // walk cannot follow it forever.
                    if aliases.contains(item_id) {
                        return;
                    }
                    let Some(substitutions) = generic_type_substitutions(&alias.generics, args)
                    else {
                        return;
                    };
                    aliases.push(*item_id);
                    let target = substitute_generic_ty(
                        lower_type(self.module, self.resolution, alias.ty),
                        &substitutions,
                    );
                    self.collect_edges(&target, field, aliases, edges);
                    aliases.pop();
                }
                _ => {}
            },
        }
    }

    /// Report the cycle `cycle` closes back on its first member. A cycle is
    /// reported once even though every root that reaches it walks into it again,
    /// so one broken group of types yields one diagnostic.
    fn report_cycle(&mut self, cycle: &[Step], closing: Option<FieldRef>) {
        let Some(closing) = closing else {
            return;
        };
        let mut reported = cycle
            .iter()
            .map(|step| step.item_id.index())
            .collect::<Vec<_>>();
        reported.sort_unstable();
        if !self.reported.insert(reported) {
            return;
        }

        let names = cycle
            .iter()
            .map(|step| item_display_name(self.module, step.item_id))
            .collect::<Vec<_>>();
        // The field of each member that leads to the next one: the next member
        // was reached through it, and the last member is closed by `closing`.
        let mut chain = String::new();
        let mut labels = Vec::new();
        for (index, name) in names.iter().enumerate() {
            let outgoing = match cycle.get(index + 1) {
                Some(next) => next.via.as_ref().unwrap_or(&closing),
                None => &closing,
            };
            if index > 0 {
                chain.push_str(" -> ");
            }
            chain.push_str(&format!("{name}.{}", outgoing.name));
            let label = Label::new(outgoing.span).with_message(format!(
                "field `{}` embeds `{}` by value",
                outgoing.name, outgoing.ty_text
            ));
            labels.push(if index == 0 { label } else { label.secondary() });
        }
        chain.push_str(&format!(" -> {}", names[0]));

        let mut diagnostic = Diagnostic::error(format!(
            "recursive type `{}` has infinite size; the cycle is {chain}",
            names[0]
        ));
        for label in labels {
            diagnostic = diagnostic.with_label(label);
        }
        self.diagnostics.push(diagnostic);
    }
}
