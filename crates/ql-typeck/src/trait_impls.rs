//! Validate every `impl Trait for Type` against the trait's declaration.
//!
//! Method selection is name-driven: an `impl` contributes whatever methods it
//! declares, and a call resolves against those names. Nothing used to compare an
//! implementation against its trait, so a missing method, a mismatched signature
//! and a second `impl` of the same trait for the same type were all accepted,
//! and the type silently stopped satisfying the trait it claimed.
//!
//! This pass reads the trait declaration an `impl` header names and checks, in
//! one place, that the implementation provides exactly the trait's methods with
//! the trait's signatures, and that no two implementations of one trait overlap.
//! The compiler-known `Drop` trait has its own rules (`drop_impl`) and no
//! declaration to compare against, so it is skipped here.
//!
//! Later phases resolve a call against every `impl` method of matching name, so a
//! duplicate implementation would make the method ambiguous at every call site.
//! A duplicate is reported *and* returned as [`TraitImpls::ignored_impls`], so
//! the typing pass keeps the surviving implementation resolvable.

use std::collections::{BTreeMap, HashMap, HashSet};

use ql_ast::ReceiverKind;
use ql_diagnostics::{Diagnostic, Label};
use ql_hir::{Function, GenericParam, ItemId, ItemKind, Module, Param, Trait, TypeId, TypeKind};
use ql_resolve::{ResolutionMap, TypeResolution};
use ql_span::Span;

use crate::types::{Ty, item_display_name, lower_type, substitute_generic_ty, void_ty};

/// What the trait-implementation pass reports and what it asks later passes to
/// ignore.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct TraitImpls {
    pub diagnostics: Vec<Diagnostic>,
    /// Implementations a later, overlapping `impl` shadows. The typing pass drops
    /// their methods so the surviving implementation keeps resolving.
    ignored_impls: HashSet<ItemId>,
}

impl TraitImpls {
    pub(crate) fn ignored_impls(&self) -> &HashSet<ItemId> {
        &self.ignored_impls
    }
}

/// Check every `impl Trait for Type` in `module` against its trait declaration.
pub(crate) fn check_module(module: &Module, resolution: &ResolutionMap) -> TraitImpls {
    let mut checker = Checker {
        module,
        resolution,
        diagnostics: Vec::new(),
        ignored_impls: HashSet::new(),
        claims: HashMap::new(),
    };
    checker.check_module();
    TraitImpls {
        diagnostics: checker.diagnostics,
        ignored_impls: checker.ignored_impls,
    }
}

struct Checker<'a> {
    module: &'a Module,
    resolution: &'a ResolutionMap,
    diagnostics: Vec<Diagnostic>,
    ignored_impls: HashSet<ItemId>,
    /// Implemented `(trait, target)` combinations already claimed by an earlier
    /// `impl`, with the header span a later conflicting one points back at.
    claims: HashMap<ItemId, Vec<Claim>>,
}

struct Claim {
    trait_args: Vec<ArgKey>,
    target: TargetKey,
    span: Span,
}

impl<'a> Checker<'a> {
    fn check_module(&mut self) {
        let items = self.module.items.clone();

        for item_id in items {
            let ItemKind::Impl(impl_block) = &self.module.item(item_id).kind else {
                continue;
            };
            let Some(trait_ty) = impl_block.trait_ty else {
                continue;
            };
            let Some((trait_item, trait_decl)) = self.trait_decl(trait_ty) else {
                continue;
            };

            let header_span = impl_header_span(self.module, item_id);
            let trait_args = self.trait_arguments(trait_ty);
            let target = lower_type(self.module, self.resolution, impl_block.target);
            let claim = Claim {
                trait_args: argument_keys(&trait_args, &impl_block.generics),
                target: TargetKey::of(&target, &impl_block.generics),
                span: header_span,
            };

            let trait_name = item_display_name(self.module, trait_item);
            let trait_impl_text = format!("impl {trait_name} for {target}");
            if let Some(first) = self.claiming_impl(trait_item, &claim) {
                self.diagnostics.push(
                    Diagnostic::error(format!(
                        "conflicting implementations of `{trait_name}` for `{target}`"
                    ))
                    .with_label(Label::new(header_span).with_message("duplicate implementation"))
                    .with_label(
                        Label::new(first.span)
                            .secondary()
                            .with_message("first implementation here"),
                    ),
                );
                self.ignored_impls.insert(item_id);
                continue;
            }
            let expected_arguments = trait_decl.generics.len();
            if claim.trait_args.len() != expected_arguments {
                self.diagnostics.push(
                    Diagnostic::error(format!(
                        "trait `{trait_name}` takes {expected_arguments} generic argument(s), \
                         but this implementation passes {}",
                        claim.trait_args.len()
                    ))
                    .with_label(Label::new(header_span).with_message("in this implementation")),
                );
                continue;
            }
            self.claims.entry(trait_item).or_default().push(claim);

            self.check_methods(
                trait_decl,
                impl_block,
                trait_ty,
                header_span,
                &trait_impl_text,
            );
        }
    }

    /// The earlier `impl` whose head overlaps this one, if any.
    fn claiming_impl(&self, trait_item: ItemId, claim: &Claim) -> Option<&Claim> {
        self.claims.get(&trait_item)?.iter().find(|existing| {
            existing.target.overlaps(&claim.target)
                && existing.trait_args.len() == claim.trait_args.len()
                && existing
                    .trait_args
                    .iter()
                    .zip(&claim.trait_args)
                    .all(|(left, right)| left.overlaps(right))
        })
    }

    /// The trait declaration an `impl` header names, together with its item id.
    fn trait_decl(&self, trait_ty: TypeId) -> Option<(ItemId, &'a Trait)> {
        if !matches!(self.module.ty(trait_ty).kind, TypeKind::Named { .. }) {
            return None;
        }
        let Some(TypeResolution::Item(item_id)) = self.resolution.type_resolution(trait_ty) else {
            return None;
        };
        let ItemKind::Trait(trait_decl) = &self.module.item(*item_id).kind else {
            return None;
        };
        Some((*item_id, trait_decl))
    }

    /// The arguments the `impl` header passes to the trait's generic parameters.
    fn trait_arguments(&self, trait_ty: TypeId) -> Vec<Ty> {
        let TypeKind::Named { args, .. } = &self.module.ty(trait_ty).kind else {
            return Vec::new();
        };
        args.iter()
            .map(|&arg| lower_type(self.module, self.resolution, arg))
            .collect()
    }

    fn check_methods(
        &mut self,
        trait_decl: &'a Trait,
        impl_block: &'a ql_hir::Impl,
        trait_ty: TypeId,
        header_span: Span,
        trait_impl_text: &str,
    ) {
        let trait_args = self.trait_arguments(trait_ty);
        let impl_generics = positional_substitutions(&impl_block.generics, "#G");
        let trait_generics =
            trait_generics_substitution_map(trait_decl, &trait_args, &impl_generics);
        let trait_name = trait_decl.name.clone();

        for declared in &trait_decl.methods {
            // A trait method that carries a body is provided by the trait, so an
            // implementation does not have to repeat it.
            if declared.body.is_some() {
                continue;
            }
            let Some(provided) = impl_block
                .methods
                .iter()
                .find(|method| method.name == declared.name)
            else {
                self.diagnostics.push(
                    Diagnostic::error(format!(
                        "missing method `{}` in `{trait_impl_text}`",
                        declared.name
                    ))
                    .with_label(Label::new(header_span).with_message("implementation here"))
                    .with_label(
                        Label::new(declared.name_span)
                            .secondary()
                            .with_message("declared by the trait here"),
                    ),
                );
                continue;
            };

            let expected = MethodShape::of(
                self.module,
                self.resolution,
                declared,
                &trait_generics,
                &["#M", "#T"],
            );
            let actual = MethodShape::of(
                self.module,
                self.resolution,
                provided,
                &impl_generics,
                &["#M", "#I"],
            );
            if expected == actual {
                continue;
            }
            self.diagnostics.push(
                Diagnostic::error(format!(
                    "method `{}` in `{trait_impl_text}` has the wrong signature: \
                     trait declares `{}`, implementation declares `{}`",
                    declared.name,
                    render_signature(self.module, self.resolution, declared),
                    render_signature(self.module, self.resolution, provided),
                ))
                .with_label(Label::new(provided.name_span).with_message("implementation here"))
                .with_label(
                    Label::new(declared.name_span)
                        .secondary()
                        .with_message("declared by the trait here"),
                ),
            );
        }

        for provided in &impl_block.methods {
            if trait_decl
                .methods
                .iter()
                .any(|declared| declared.name == provided.name)
            {
                continue;
            }
            self.diagnostics.push(
                Diagnostic::error(format!(
                    "method `{}` is not a member of trait `{trait_name}`",
                    provided.name
                ))
                .with_label(Label::new(provided.name_span).with_message("this method"))
                .with_label(
                    Label::new(header_span)
                        .secondary()
                        .with_message("in this implementation"),
                ),
            );
        }
    }
}

/// The nominal identity of an `impl` header's target, used to detect two
/// implementations for types that can denote the same type.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct TargetKey {
    nominal: String,
    args: Vec<ArgKey>,
}

impl TargetKey {
    fn of(target: &Ty, generics: &[GenericParam]) -> Self {
        match target {
            Ty::Item {
                item_id,
                name,
                args,
            } => Self {
                nominal: format!("{name}/{}", item_id.index()),
                args: argument_keys(args, generics),
            },
            other => Self {
                nominal: other.to_string(),
                args: Vec::new(),
            },
        }
    }

    /// Whether two targets can denote one type: the same nominal type with the
    /// same number of arguments, each pair equal or left open on a side.
    fn overlaps(&self, other: &Self) -> bool {
        self.nominal == other.nominal
            && self.args.len() == other.args.len()
            && self
                .args
                .iter()
                .zip(&other.args)
                .all(|(left, right)| left.overlaps(right))
    }
}

/// One type argument of an `impl` header: open when the header leaves it to a
/// generic parameter, so it matches any argument in that position.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum ArgKey {
    Open,
    Concrete(String),
}

impl ArgKey {
    fn overlaps(&self, other: &Self) -> bool {
        matches!((self, other), (Self::Open, _) | (_, Self::Open)) || self == other
    }
}

fn argument_keys(args: &[Ty], generics: &[GenericParam]) -> Vec<ArgKey> {
    args.iter()
        .map(|arg| match arg {
            Ty::Generic(name) if generics.iter().any(|generic| generic.name == *name) => {
                ArgKey::Open
            }
            other => ArgKey::Concrete(other.to_string()),
        })
        .collect()
}

/// One method signature with every generic parameter replaced by a positional
/// placeholder, so two declarations become comparable even when they name their
/// parameters differently.
#[derive(Clone, Debug, PartialEq, Eq)]
struct MethodShape {
    is_async: bool,
    receiver: Option<ReceiverKind>,
    params: Vec<Ty>,
    ret: Ty,
}

impl MethodShape {
    fn of(
        module: &Module,
        resolution: &ResolutionMap,
        function: &Function,
        outer: &BTreeMap<String, Ty>,
        method_prefixes: &[&str; 2],
    ) -> Self {
        let own = positional_substitutions(&function.generics, method_prefixes[0]);
        let mut receiver = None;
        let mut params = Vec::new();
        for param in &function.params {
            match param {
                Param::Receiver(param) => receiver = Some(param.kind),
                Param::Regular(param) => {
                    let ty = lower_type(module, resolution, param.ty);
                    let ty = substitute_generic_ty(ty, outer);
                    params.push(substitute_generic_ty(ty, &own));
                }
            }
        }
        let ret = function
            .return_type
            .map(|type_id| lower_type(module, resolution, type_id))
            .unwrap_or_else(void_ty);
        let ret = substitute_generic_ty(substitute_generic_ty(ret, outer), &own);
        Self {
            is_async: function.is_async,
            receiver,
            params,
            ret,
        }
    }
}

/// Map every generic parameter of the trait to a placeholder, so a trait method's
/// use of them compares equal to the implementation's use of its own parameters.
fn trait_generics_substitution_map(
    trait_decl: &Trait,
    trait_args: &[Ty],
    impl_generics: &BTreeMap<String, Ty>,
) -> BTreeMap<String, Ty> {
    positional_substitutions(&trait_decl.generics, "#T")
        .into_iter()
        .enumerate()
        .map(|(index, (name, placeholder))| {
            let ty = trait_args
                .get(index)
                .cloned()
                .map(|arg| substitute_generic_ty(arg, impl_generics))
                .unwrap_or(placeholder);
            (name, ty)
        })
        .collect()
}

/// Map every declared generic parameter to a positional placeholder.
fn positional_substitutions(generics: &[GenericParam], prefix: &str) -> BTreeMap<String, Ty> {
    generics
        .iter()
        .enumerate()
        .map(|(index, generic)| {
            (
                generic.name.clone(),
                Ty::Generic(format!("{prefix}{index}")),
            )
        })
        .collect()
}

/// Render one declared signature the way the source spells it.
fn render_signature(module: &Module, resolution: &ResolutionMap, function: &Function) -> String {
    let mut params = Vec::new();
    for param in &function.params {
        match param {
            Param::Receiver(param) => params.push(
                match param.kind {
                    ReceiverKind::ReadOnly => "self",
                    ReceiverKind::Mutable => "var self",
                    ReceiverKind::Exclusive => "&mut self",
                    ReceiverKind::Shared => "&self",
                    ReceiverKind::Move => "move self",
                }
                .to_owned(),
            ),
            Param::Regular(param) => {
                let ty = lower_type(module, resolution, param.ty);
                params.push(format!("{}: {ty}", param.name));
            }
        }
    }
    let ret = function
        .return_type
        .map(|type_id| lower_type(module, resolution, type_id))
        .unwrap_or_else(void_ty);
    let prefix = if function.is_async { "async fn" } else { "fn" };
    format!("{prefix} {}({}) -> {ret}", function.name, params.join(", "))
}

/// The `impl ... for ...` header a diagnostic points at.
fn impl_header_span(module: &Module, impl_item: ItemId) -> Span {
    let item_span = module.item(impl_item).span;
    let ItemKind::Impl(impl_block) = &module.item(impl_item).kind else {
        return item_span;
    };
    let end = module.ty(impl_block.target).span.end.max(item_span.start);
    Span::new(item_span.start, end)
}
