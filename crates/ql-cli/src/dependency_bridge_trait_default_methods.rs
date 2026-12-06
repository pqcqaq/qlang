//! Cross-package trait default method bridges.
//!
//! A dependency that declares a trait with a default method hands the consumer
//! only its `.qi`. A consumer call of that method on a dependency type has to
//! lower *some* function: the backend only emits receiver methods whose target
//! type is a concrete `impl`/`extend` target, so a bare declaration is not
//! enough. The interface records the default bodies and every
//! `impl Trait for Type` block; this module turns those records into the same
//! shape the single-package forwarder pass produces locally:
//!
//! * the trait declaration, so a consumer bound `[T: DepTrait]` resolves;
//! * `impl DepTrait for DepType`, so a bound call finds a concrete receiver;
//! * `extend DepType { ... }` copies of the default bodies, so the concrete call
//!   and the bound call both lower to a real function;
//! * `extend LocalType { ... }` copies for a consumer-local `impl DepTrait for
//!   LocalType`, produced by the same forwarder pass.
//!
//! Everything is rendered as source text, exactly like the rest of the bridge:
//! no vtable, no indirect call. A consumer declaration always wins: a trait,
//! method or impl the consumer already spells itself is left alone.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ql_ast::{FunctionDecl, ImplBlock, Item, ItemKind, Module, TypeExpr, TypeExprKind};
use ql_parser::parse_source;
use ql_project::{
    InterfaceModule, ProjectManifest, default_interface_path, load_interface_artifact,
    load_project_manifest, load_reference_manifests, package_name,
};
use ql_span::Span;

use crate::build_plan::{
    PrepareProjectTargetBuildError, report_project_build_dependency_error,
    target_prep_dependency_interface_failure, target_prep_dependency_manifest_failure,
};
use crate::dependency_bridge_imports::{
    collect_imported_dependency_externs, dependency_extern_is_imported,
};
use crate::dependency_bridge_modules::dependency_interface_module_import_path;
use crate::dependency_bridge_public_type_renames::DependencyTypeRenames;
use crate::dependency_bridge_public_types::{
    collect_dependency_public_function_type_dependencies, dependency_public_type_bridge_candidates,
};
use crate::dependency_bridge_reporting::report_dependency_interface_load_failure;
use crate::project_manifest_paths::reference_manifest_path;
use crate::trait_default_method_forwarders::render_trait_default_method_forwarders;

#[derive(Default)]
pub(crate) struct RenderedDependencyTraitDefaultMethods {
    pub(crate) declarations: String,
    pub(crate) required_types_by_module_path: BTreeMap<Vec<String>, BTreeSet<String>>,
}

/// Render the cross-package trait bridges for a consumer source.
pub(crate) fn render_direct_dependency_trait_default_methods(
    command_label: &str,
    manifest_path: &Path,
    source: &str,
    required_types_by_module_path: &BTreeMap<Vec<String>, BTreeSet<String>>,
    report_failure: bool,
) -> Result<RenderedDependencyTraitDefaultMethods, u8> {
    let consumer = parse_consumer_module(source);
    let type_renames =
        crate::dependency_bridge_public_type_renames::direct_dependency_type_renames_for_source(
            manifest_path,
            source,
        );
    let manifest = load_project_manifest(manifest_path).map_err(|error| {
        if report_failure {
            report_project_build_dependency_error(command_label, None, &error);
        }
        1
    })?;
    let direct_dependencies = load_reference_manifests(&manifest).map_err(|error| {
        if report_failure {
            report_project_build_dependency_error(command_label, Some(manifest_path), &error);
        }
        1
    })?;

    let mut renderer = TraitBridgeRenderer::new(&consumer, source, required_types_by_module_path);
    for dependency in direct_dependencies {
        let dependency_package = package_name(&dependency).map_err(|error| {
            if report_failure {
                report_project_build_dependency_error(command_label, Some(manifest_path), &error);
            }
            1
        })?;
        let interface_path = default_interface_path(&dependency).map_err(|error| {
            if report_failure {
                report_project_build_dependency_error(command_label, Some(manifest_path), &error);
            }
            1
        })?;
        let artifact = load_interface_artifact(&interface_path).map_err(|error| {
            if report_failure {
                report_dependency_interface_load_failure(
                    command_label,
                    manifest_path,
                    "dependency trait default method bridges",
                    &interface_path,
                    error,
                );
            }
            1
        })?;
        renderer.render_dependency(dependency_package, &artifact.modules, &type_renames);
    }

    Ok(renderer.finish())
}

pub(crate) fn render_direct_dependency_trait_default_methods_quiet(
    manifest_path: &Path,
    source: &str,
    required_types_by_module_path: &BTreeMap<Vec<String>, BTreeSet<String>>,
) -> Result<RenderedDependencyTraitDefaultMethods, PrepareProjectTargetBuildError> {
    let consumer = parse_consumer_module(source);
    let type_renames =
        crate::dependency_bridge_public_type_renames::direct_dependency_type_renames_for_source(
            manifest_path,
            source,
        );
    let manifest = load_project_manifest(manifest_path)
        .map_err(|error| target_prep_dependency_manifest_failure(None, &error))?;
    let direct_dependencies = manifest
        .references
        .packages
        .iter()
        .map(|reference| {
            let reference_path = reference_manifest_path(&manifest, reference);
            load_project_manifest(&reference_path).map_err(|error| {
                target_prep_dependency_manifest_failure(Some(&reference_path), &error)
            })
        })
        .collect::<Result<Vec<ProjectManifest>, _>>()?;

    let mut renderer = TraitBridgeRenderer::new(&consumer, source, required_types_by_module_path);
    for dependency in direct_dependencies {
        let dependency_package = package_name(&dependency)
            .map(str::to_owned)
            .map_err(|error| {
                target_prep_dependency_manifest_failure(Some(&dependency.manifest_path), &error)
            })?;
        let interface_path = default_interface_path(&dependency).map_err(|error| {
            target_prep_dependency_manifest_failure(Some(&dependency.manifest_path), &error)
        })?;
        let artifact = load_interface_artifact(&interface_path).map_err(|error| {
            target_prep_dependency_interface_failure(
                &dependency.manifest_path,
                &dependency_package,
                &interface_path,
                error,
            )
        })?;
        renderer.render_dependency(&dependency_package, &artifact.modules, &type_renames);
    }

    Ok(renderer.finish())
}

fn parse_consumer_module(source: &str) -> Module {
    parse_source(source).unwrap_or_else(|_| Module {
        package: None,
        uses: Vec::new(),
        items: Vec::new(),
    })
}

/// Trait bridge state shared by every dependency of one consumer.
struct TraitBridgeRenderer<'a> {
    consumer: &'a Module,
    consumer_source: &'a str,
    required_types_by_module_path: &'a BTreeMap<Vec<String>, BTreeSet<String>>,
    sections: Vec<String>,
    discovered_required_types: BTreeMap<Vec<String>, BTreeSet<String>>,
    /// Trait names already mirrored: two dependency modules that both spell the
    /// same trait name would render a duplicate declaration.
    emitted_traits: BTreeSet<String>,
    /// `(trait, target)` pairs already rendered for the consumer's own impls.
    emitted_consumer_impls: BTreeSet<(String, String)>,
    declared_root_names: BTreeSet<String>,
    consumer_impl_traits: BTreeSet<String>,
}

impl<'a> TraitBridgeRenderer<'a> {
    fn new(
        consumer: &'a Module,
        consumer_source: &'a str,
        required_types_by_module_path: &'a BTreeMap<Vec<String>, BTreeSet<String>>,
    ) -> Self {
        Self {
            consumer,
            consumer_source,
            required_types_by_module_path,
            sections: Vec::new(),
            discovered_required_types: BTreeMap::new(),
            emitted_traits: BTreeSet::new(),
            emitted_consumer_impls: BTreeSet::new(),
            declared_root_names: consumer_declared_root_names(consumer),
            consumer_impl_traits: consumer_impl_trait_names(consumer),
        }
    }

    fn consumer_source(&self) -> &str {
        self.consumer_source
    }

    fn finish(self) -> RenderedDependencyTraitDefaultMethods {
        RenderedDependencyTraitDefaultMethods {
            declarations: self.sections.join("\n\n"),
            required_types_by_module_path: self.discovered_required_types,
        }
    }

    fn render_dependency(
        &mut self,
        dependency_package: &str,
        modules: &[InterfaceModule],
        type_renames: &DependencyTypeRenames,
    ) {
        for module in modules {
            collect_dependency_module_trait_default_methods(
                self,
                dependency_package,
                module,
                type_renames,
            );
        }
    }
}

fn collect_dependency_module_trait_default_methods(
    renderer: &mut TraitBridgeRenderer<'_>,
    dependency_package: &str,
    module: &InterfaceModule,
    type_renames: &DependencyTypeRenames,
) {
    let module_import_path =
        dependency_interface_module_import_path(dependency_package, &module.syntax);
    let owned_traits = owned_public_traits(&module.syntax);
    if owned_traits.is_empty() {
        return;
    }

    // Types the consumer spells through this dependency: every type required by
    // another bridge section plus every imported type name.
    let mut required = renderer
        .required_types_by_module_path
        .get(&module_import_path)
        .cloned()
        .unwrap_or_default();
    let imported_externs = collect_imported_dependency_externs(
        renderer.consumer,
        &BTreeSet::from([module_import_path.clone()]),
    );
    let type_candidates = dependency_public_type_bridge_candidates(&module.syntax);
    for type_name in type_candidates.keys() {
        if dependency_extern_is_imported(&imported_externs, &module_import_path, type_name) {
            required.insert(type_name.clone());
        }
    }

    let mut needed_traits = BTreeSet::new();
    let mut needed_impls: Vec<(&Item, &ImplBlock, String, String)> = Vec::new();
    for item in &module.syntax.items {
        let ItemKind::Impl(impl_block) = &item.kind else {
            continue;
        };
        let Some(trait_ty) = &impl_block.trait_ty else {
            continue;
        };
        let Some(trait_name) = type_expr_base_name(trait_ty) else {
            continue;
        };
        let Some((_, trait_decl)) = owned_traits.get(&trait_name) else {
            // A standard-library or consumer-defined trait: the plain method
            // forwarders already keep those members callable.
            continue;
        };
        let Some(target_name) = type_expr_base_name(&impl_block.target) else {
            continue;
        };
        // The local forwarder pass does not understand generic traits.
        if !trait_decl.generics.is_empty() {
            continue;
        }
        let needed = required.contains(&target_name)
            || consumer_mentions_type(renderer.consumer, &target_name);
        if !needed {
            continue;
        }
        if consumer_declares_impl_of(renderer.consumer, &trait_name, &target_name) {
            continue;
        }
        needed_traits.insert(trait_name.clone());
        needed_impls.push((item, impl_block, trait_name, target_name));
    }
    for trait_name in &renderer.consumer_impl_traits {
        if let Some((_, trait_decl)) = owned_traits.get(trait_name)
            && trait_decl.generics.is_empty()
        {
            needed_traits.insert(trait_name.clone());
        }
    }
    if needed_traits.is_empty() {
        return;
    }

    // Trait declaration text, keyed by trait name. Kept even when the
    // declaration was already mirrored by another dependency: the forwarder pass
    // below parses the whole synthetic source and needs the trait in it.
    let mut trait_texts = BTreeMap::new();
    for trait_name in &needed_traits {
        let Some((trait_item, _)) = owned_traits.get(trait_name) else {
            continue;
        };
        if renderer.declared_root_names.contains(trait_name) {
            // A consumer declaration of the same name keeps its own meaning.
            continue;
        }
        let text = span_text(&module.contents, trait_item.span)
            .trim()
            .to_owned();
        if text.is_empty() {
            continue;
        }
        trait_texts.insert(trait_name.clone(), text);
    }

    let mut module_sections = Vec::new();
    let mut emitted_impls = BTreeSet::new();
    for (item, impl_block, trait_name, target_name) in needed_impls {
        let consumer_methods = consumer_method_names_on_type(renderer.consumer, &target_name);
        let restated = impl_block
            .methods
            .iter()
            .map(|method| method.name.clone())
            .collect::<BTreeSet<_>>();
        let Some(header) = impl_header_text(&module.contents, item.span) else {
            continue;
        };
        if !emitted_impls.insert((trait_name.clone(), target_name.clone())) {
            continue;
        }
        module_sections.push(render_impl_copy(
            &module.contents,
            &header,
            impl_block,
            &consumer_methods,
        ));
        let inherited = inherited_default_bodies(
            &module.contents,
            &module.syntax,
            &trait_name,
            &restated,
            &consumer_methods,
        );
        if let Some(extend) = render_extend_copy(&header, &inherited) {
            module_sections.push(extend);
        }
    }

    // A consumer-local `impl DepTrait for Local` needs the same `extend` copies
    // the single-package forwarder pass would produce; run that pass over just
    // the declarations involved so nothing else is duplicated.
    if !trait_texts.is_empty() {
        let mut synthetic = trait_texts
            .values()
            .cloned()
            .collect::<Vec<_>>()
            .join("\n\n");
        synthetic.push_str("\n\n");
        let mut consumer_impls = Vec::new();
        for item in &renderer.consumer.items {
            let ItemKind::Impl(impl_block) = &item.kind else {
                continue;
            };
            let Some(trait_ty) = &impl_block.trait_ty else {
                continue;
            };
            let Some(trait_name) = type_expr_base_name(trait_ty) else {
                continue;
            };
            let Some(target_name) = type_expr_base_name(&impl_block.target) else {
                continue;
            };
            if !trait_texts.contains_key(&trait_name) {
                continue;
            }
            if !renderer
                .emitted_consumer_impls
                .insert((trait_name.clone(), target_name.clone()))
            {
                continue;
            }
            consumer_impls.push(span_text(renderer.consumer_source(), item.span).to_owned());
        }
        if !consumer_impls.is_empty() {
            synthetic.push_str(&consumer_impls.join("\n\n"));
            let extend_copies = render_trait_default_method_forwarders(&synthetic);
            if !extend_copies.is_empty() {
                module_sections.push(extend_copies);
            }
        }
    }

    if module_sections.is_empty() {
        return;
    }

    // Trait declarations come first: the impl records and the extend copies name
    // them.
    let mut rendered = Vec::new();
    for (trait_name, text) in &trait_texts {
        if renderer.emitted_traits.insert(trait_name.clone()) {
            rendered.push(text.clone());
        }
    }
    rendered.extend(module_sections);
    let text = type_renames.apply(&module_import_path, &rendered.join("\n\n"));
    renderer.sections.push(text);

    // Types named by a mirrored trait signature have to be mirrored too, or the
    // consumer's merged source names an undeclared type.
    for trait_name in &needed_traits {
        let Some((_, trait_decl)) = owned_traits.get(trait_name) else {
            continue;
        };
        let entry = renderer
            .discovered_required_types
            .entry(module_import_path.clone())
            .or_default();
        for method in &trait_decl.methods {
            entry.extend(collect_dependency_public_function_type_dependencies(
                method,
                &type_candidates,
            ));
        }
    }
}

/// The public traits a dependency interface module declares, by name.
fn owned_public_traits(module: &Module) -> BTreeMap<String, (&Item, &ql_ast::TraitDecl)> {
    let mut traits = BTreeMap::new();
    for item in &module.items {
        if let ItemKind::Trait(trait_decl) = &item.kind
            && trait_decl.visibility == ql_ast::Visibility::Public
        {
            traits.insert(trait_decl.name.clone(), (item, trait_decl));
        }
    }
    traits
}

fn consumer_declared_root_names(consumer: &Module) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for item in &consumer.items {
        match &item.kind {
            ItemKind::Function(decl) => {
                names.insert(decl.name.clone());
            }
            ItemKind::Struct(decl) => {
                names.insert(decl.name.clone());
            }
            ItemKind::Enum(decl) => {
                names.insert(decl.name.clone());
            }
            ItemKind::Trait(decl) => {
                names.insert(decl.name.clone());
            }
            ItemKind::TypeAlias(decl) => {
                names.insert(decl.name.clone());
            }
            ItemKind::Const(decl) | ItemKind::Static(decl) => {
                names.insert(decl.name.clone());
            }
            _ => {}
        }
    }
    names
}

/// Whether the consumer spells a type name at all: through a `use` path, an
/// `impl`/`extend` target, or an `impl Trait for` header.
fn consumer_mentions_type(consumer: &Module, type_name: &str) -> bool {
    for use_decl in &consumer.uses {
        if use_decl.prefix.segments.last().map(String::as_str) == Some(type_name) {
            return true;
        }
        if let Some(group) = &use_decl.group
            && group.iter().any(|item| item.name == type_name)
        {
            return true;
        }
    }
    consumer.items.iter().any(|item| match &item.kind {
        ItemKind::Impl(impl_block) => {
            type_expr_base_name(&impl_block.target).as_deref() == Some(type_name)
        }
        ItemKind::Extend(extend_block) => {
            type_expr_base_name(&extend_block.target).as_deref() == Some(type_name)
        }
        _ => false,
    })
}

fn consumer_impl_trait_names(consumer: &Module) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for item in &consumer.items {
        if let ItemKind::Impl(impl_block) = &item.kind
            && let Some(trait_ty) = &impl_block.trait_ty
            && let Some(name) = type_expr_base_name(trait_ty)
        {
            names.insert(name);
        }
    }
    names
}

fn consumer_declares_impl_of(consumer: &Module, trait_name: &str, target_name: &str) -> bool {
    consumer.items.iter().any(|item| {
        let ItemKind::Impl(impl_block) = &item.kind else {
            return false;
        };
        impl_block
            .trait_ty
            .as_ref()
            .and_then(type_expr_base_name)
            .as_deref()
            == Some(trait_name)
            && type_expr_base_name(&impl_block.target).as_deref() == Some(target_name)
    })
}

fn consumer_method_names_on_type(consumer: &Module, type_name: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for item in &consumer.items {
        let methods: &[FunctionDecl] = match &item.kind {
            ItemKind::Impl(impl_block)
                if type_expr_base_name(&impl_block.target).as_deref() == Some(type_name) =>
            {
                &impl_block.methods
            }
            ItemKind::Extend(extend_block)
                if type_expr_base_name(&extend_block.target).as_deref() == Some(type_name) =>
            {
                &extend_block.methods
            }
            _ => continue,
        };
        for method in methods {
            names.insert(method.name.clone());
        }
    }
    names
}

fn type_expr_base_name(ty: &TypeExpr) -> Option<String> {
    match &ty.kind {
        TypeExprKind::Named { path, .. } => path.segments.last().cloned(),
        _ => None,
    }
}

fn span_text(source: &str, span: Span) -> &str {
    source.get(span.start..span.end).unwrap_or("")
}

/// The `impl` header text of an interface item, up to its body.
fn impl_header_text(contents: &str, item_span: Span) -> Option<String> {
    let text = span_text(contents, item_span);
    let brace = text.find('{')?;
    let header = text[..brace].trim_end();
    if header.is_empty() {
        None
    } else {
        Some(header.to_owned())
    }
}

/// `impl Trait for Type { restated methods }`, or an empty marker block.
fn render_impl_copy(
    interface_contents: &str,
    header: &str,
    impl_block: &ImplBlock,
    consumer_methods: &BTreeSet<String>,
) -> String {
    let mut methods = Vec::new();
    for method in &impl_block.methods {
        if consumer_methods.contains(&method.name) {
            continue;
        }
        // The interface records a restated implementation method with its body,
        // so the copy is a span of the artifact, not of the dependency source.
        let text = span_text(interface_contents, method.span).trim();
        if text.is_empty() {
            continue;
        }
        methods.push(text.to_owned());
    }
    render_block(header, &methods)
}

/// `extend Type { inherited default bodies }`, when there are any.
fn render_extend_copy(header: &str, inherited: &BTreeMap<String, String>) -> Option<String> {
    if inherited.is_empty() {
        return None;
    }
    let extend_header = extend_header_from_impl_header(header)?;
    let bodies = inherited.values().cloned().collect::<Vec<_>>();
    Some(render_block(&extend_header, &bodies))
}

fn extend_header_from_impl_header(header: &str) -> Option<String> {
    let rest = header.strip_prefix("impl")?;
    let (generics, rest) = if rest.starts_with('[') {
        let end = rest.find(']')?;
        (&rest[..=end], &rest[end + 1..])
    } else {
        ("", rest)
    };
    let rest = rest.trim_start();
    let (_, target) = rest.split_once(" for ")?;
    let target = target.trim();
    if target.is_empty() || target.contains(" where ") {
        return None;
    }
    let generics = if generics.is_empty() {
        String::new()
    } else {
        format!("{generics} ")
    };
    Some(format!("extend {generics}{target}"))
}

fn render_block(header: &str, methods: &[String]) -> String {
    if methods.is_empty() {
        return format!("{header} {{}}");
    }
    let rendered = methods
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
        .join("\n");
    format!("{header} {{\n{rendered}\n}}")
}

/// The trait's default bodies an impl block does not restate.
fn inherited_default_bodies(
    interface_contents: &str,
    interface_module: &Module,
    trait_name: &str,
    restated: &BTreeSet<String>,
    consumer_methods: &BTreeSet<String>,
) -> BTreeMap<String, String> {
    let mut bodies = BTreeMap::new();
    for item in &interface_module.items {
        let ItemKind::Trait(trait_decl) = &item.kind else {
            continue;
        };
        if trait_decl.name != trait_name {
            continue;
        }
        for method in &trait_decl.methods {
            if method.body.is_none()
                || restated.contains(&method.name)
                || consumer_methods.contains(&method.name)
            {
                continue;
            }
            let text = span_text(interface_contents, method.span).trim();
            if !text.is_empty() {
                bodies.insert(method.name.clone(), text.to_owned());
            }
        }
    }
    bodies
}

#[cfg(test)]
#[path = "dependency_bridge_trait_default_methods_tests.rs"]
mod tests;
