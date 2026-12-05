use std::collections::{BTreeMap, BTreeSet};

use ql_ast::{Block, FunctionDecl, ItemKind, Module, Param, Visibility};

use super::call_spans::collect_named_callees;
use super::enum_bindings::EnumTypeBindings;
use super::function_bindings::{FunctionTypeBindings, dependency_imported_local_names};
use super::instantiations;
use super::rendering::{
    apply_specialized_body_rewrites, dependency_public_function_specialized_local_forwarder_name,
    render_dependency_bridge_generic_params_with_substitutions,
    render_dependency_bridge_param_list_with_substitutions,
    render_dependency_bridge_return_suffix_with_substitutions, replace_generic_identifiers,
    span_text,
};
use super::struct_bindings::StructTypeBindings;
use super::{
    HelperForwarder, SourceRewrite, SpecializationModule, supports_local_function_specialization,
    supports_public_function_specialization,
};
use crate::dependency_bridge_names::{
    render_imported_dependency_public_function_export_declaration,
    render_imported_dependency_public_function_local_alias,
    supports_dependency_public_function_import_bridge,
};

pub(super) struct SpecializedForwarderRenderContext<'a, 'm> {
    function_bindings: &'a FunctionTypeBindings,
    enum_bindings: &'a EnumTypeBindings,
    struct_bindings: &'a StructTypeBindings,
    rendered_specializations: &'a mut BTreeSet<String>,
    helper_forwarders: &'a mut BTreeMap<String, HelperForwarder>,
    declarations: &'a mut Vec<String>,
    specialization_modules: &'a [SpecializationModule<'m>],
    /// Modules the *dependency* references transitively. A copied body may call a
    /// name the dependency imported from one of its own dependencies, and that
    /// package is what those names resolve against.
    imported_name_modules: &'a [SpecializationModule<'m>],
}

impl<'a, 'm> SpecializedForwarderRenderContext<'a, 'm> {
    pub(super) fn new(
        function_bindings: &'a FunctionTypeBindings,
        enum_bindings: &'a EnumTypeBindings,
        struct_bindings: &'a StructTypeBindings,
        specialization_modules: &'a [SpecializationModule<'m>],
        imported_name_modules: &'a [SpecializationModule<'m>],
        rendered_specializations: &'a mut BTreeSet<String>,
        helper_forwarders: &'a mut BTreeMap<String, HelperForwarder>,
        declarations: &'a mut Vec<String>,
    ) -> Self {
        Self {
            function_bindings,
            enum_bindings,
            struct_bindings,
            rendered_specializations,
            helper_forwarders,
            declarations,
            specialization_modules,
            imported_name_modules,
        }
    }

    pub(super) fn render_public_function_specialized_forwarder(
        &mut self,
        module_import_path: &[String],
        function: &FunctionDecl,
        contents: &str,
        specialization_module: &Module,
        substitutions: &BTreeMap<String, String>,
    ) -> Option<()> {
        let params = render_dependency_bridge_param_list_with_substitutions(
            function,
            contents,
            substitutions,
        );
        let return_suffix = render_dependency_bridge_return_suffix_with_substitutions(
            function,
            contents,
            substitutions,
        );
        let specialized_name = dependency_public_function_specialized_local_forwarder_name(
            module_import_path,
            &function.name,
            function,
            substitutions,
        );
        if !self
            .rendered_specializations
            .insert(specialized_name.clone())
        {
            return Some(());
        }

        let body_call_rewrites = self.collect_specialized_body_call_rewrites(
            module_import_path,
            function,
            contents,
            specialization_module,
            substitutions,
        )?;

        self.collect_specialized_body_helper_forwarders(
            module_import_path,
            function,
            contents,
            specialization_module,
        );

        let body = render_specialized_forwarder_body(
            function,
            contents,
            substitutions,
            &body_call_rewrites,
        )?;
        let generic_params =
            render_dependency_bridge_generic_params_with_substitutions(function, substitutions);

        self.declarations.push(format!(
            "fn {specialized_name}{generic_params}({params}){return_suffix} {body}"
        ));
        Some(())
    }

    /// Forwards the concrete (non-generic) helpers a copied body calls.
    ///
    /// A specialized forwarder pastes the dependency function's body into the
    /// consuming package, so every plain name that body calls has to resolve
    /// there. Rewriting the calls to other generic functions is handled by
    /// [`Self::collect_specialized_body_call_rewrites`]; a body that only calls
    /// concrete helpers of its own package (`vec_alloc`, `vec_release`) is
    /// otherwise unrenderable in the consumer. Those helpers are already
    /// exported by the dependency library as `__ql_bridge_<module>_<symbol>`,
    /// so re-declaring one as an `extern "c" fn` plus a `const <name>` alias
    /// makes the unqualified call in the copied body resolve.
    ///
    /// Only symbols the consuming module does not already have matter: a name the
    /// root imports by its bare name is already declared by the non-generic
    /// forwarder branch, and a root-level definition of the same name wins.
    fn collect_specialized_body_helper_forwarders(
        &mut self,
        module_import_path: &[String],
        function: &FunctionDecl,
        contents: &str,
        specialization_module: &Module,
    ) {
        let Some(body) = function.body.as_ref() else {
            return;
        };
        self.collect_specialized_body_helper_forwarders_for_body(
            module_import_path,
            body,
            contents,
            specialization_module,
        );
    }

    /// Forwards or copies every bare name `body` calls.
    ///
    /// Split from the entry point above so a helper that had to be copied into
    /// the consumer (see [`Self::copy_package_private_helper`]) is walked the
    /// same way as the first copied body: the names its body calls are exactly
    /// as unresolved in the consumer as the dependency generic body's were.
    fn collect_specialized_body_helper_forwarders_for_body(
        &mut self,
        module_import_path: &[String],
        body: &Block,
        contents: &str,
        specialization_module: &Module,
    ) {
        for callee in collect_named_callees(body) {
            self.collect_specialized_body_helper(
                module_import_path,
                &callee.name,
                contents,
                specialization_module,
            );
        }
    }

    /// Makes one bare name of a copied body resolve in the consuming package.
    ///
    /// The dependency library only exports `__ql_bridge_<module>_<symbol>` for
    /// each of its *public* non-generic functions, so a bare-name call is
    /// served in one of four ways, in the order the dependency's own resolution
    /// takes them:
    ///
    /// - a `pub` non-generic function: declared as the export symbol plus a
    ///   `const` alias (the link target lives in the dependency library);
    /// - a private non-generic function: its *source* is copied, because the
    ///   dependency exports no symbol for it. See
    ///   [`Self::copy_package_private_helper`] for why a copy is safe here;
    /// - an `extern "c"` C entry point: its declaration is re-emitted, since
    ///   the export-wrapper pass skips declarations with an ABI;
    /// - a name the dependency `use`d from another package: the defining
    ///   package's own bridge export is bound to that name. See
    ///   [`Self::bind_dependency_imported_name`] for why the link holds.
    ///
    /// A name already served (or being copied right now) is skipped, which is
    /// what bounds a cycle: `a` calls `b` calls `a` copies each exactly once
    /// and stops.
    fn collect_specialized_body_helper(
        &mut self,
        module_import_path: &[String],
        name: &str,
        contents: &str,
        specialization_module: &Module,
    ) {
        if self.helper_forwarders.contains_key(name) {
            return;
        }
        if let Some(helper) = private_package_helper(specialization_module, name) {
            self.copy_package_private_helper(
                module_import_path,
                helper,
                contents,
                specialization_module,
            );
            return;
        }
        if let Some(helper) = concrete_package_helper(specialization_module, name) {
            // The copied body spells the helper by its bare name, so the `const`
            // alias is what has to exist; the export declaration is shared with
            // the module's non-generic forwarder pass and rendered only when
            // that pass did not already emit it.
            if let (Some(declaration), Some(local_alias)) = (
                render_imported_dependency_public_function_export_declaration(
                    module_import_path,
                    helper,
                    contents,
                ),
                render_imported_dependency_public_function_local_alias(
                    module_import_path,
                    helper,
                    contents,
                    name,
                ),
            ) {
                self.helper_forwarders.insert(
                    name.to_owned(),
                    HelperForwarder::Export {
                        declaration,
                        local_alias,
                    },
                );
            }
            return;
        }
        if let Some(declaration) =
            concrete_package_extern_declaration(specialization_module, name, contents)
        {
            self.helper_forwarders.insert(
                name.to_owned(),
                HelperForwarder::ExternDeclaration(declaration),
            );
            return;
        }
        self.bind_dependency_imported_name(name, specialization_module);
    }

    /// Copies one private non-generic helper of the dependency into the consumer.
    ///
    /// A private helper is reached by no exported symbol -- the dependency's
    /// library emits `__ql_bridge_*` only for its public functions -- so the
    /// only way the copied generic body can call it is to copy the helper too.
    /// The copy is a plain `fn`, never `pub fn`: the consumer gains one local
    /// definition, not a new public name.
    ///
    /// A value-semantics function is safe to copy: it owns its parameters,
    /// returns its result and touches no dependency state, so the copy behaves
    /// exactly like the call into the dependency. A helper that reads or writes a
    /// package-level `static` is *not* copied -- a copy would name whichever
    /// `static` of that name the consumer has, and the dependency's mutable
    /// state would silently diverge. Such a helper is left unresolved, which is
    /// the diagnostic the bridge reported before this pass existed.
    ///
    /// The copy is declared before its own callees are walked, so a mutually
    /// recursive pair (`a` calls `b`, `b` calls `a`) copies each once: the
    /// second visit finds the name already declared and stops.
    fn copy_package_private_helper(
        &mut self,
        module_import_path: &[String],
        helper: &FunctionDecl,
        contents: &str,
        specialization_module: &Module,
    ) {
        let Some(body) = helper.body.as_ref() else {
            return;
        };
        if helper_body_mentions_package_static(body, contents, specialization_module) {
            return;
        }
        let substitutions = BTreeMap::new();
        let Some(body_call_rewrites) = self.collect_specialized_body_call_rewrites(
            module_import_path,
            helper,
            contents,
            specialization_module,
            &substitutions,
        ) else {
            return;
        };
        let Some(rendered_body) = render_specialized_forwarder_body(
            helper,
            contents,
            &substitutions,
            &body_call_rewrites,
        ) else {
            return;
        };
        let params = render_dependency_bridge_param_list_with_substitutions(
            helper,
            contents,
            &substitutions,
        );
        let return_suffix = render_dependency_bridge_return_suffix_with_substitutions(
            helper,
            contents,
            &substitutions,
        );
        let name = helper.name.clone();
        self.helper_forwarders.insert(
            name.clone(),
            HelperForwarder::Definition(format!(
                "fn {name}({params}){return_suffix} {rendered_body}"
            )),
        );
        self.collect_specialized_body_helper_forwarders_for_body(
            module_import_path,
            body,
            contents,
            specialization_module,
        );
    }

    /// Binds a name the dependency `use`d from another package.
    ///
    /// `use std.string.join as base_join` is a declaration of the *dependency*
    /// module; the consumer's root module never sees it, so the copied body's
    /// `base_join(...)` names nothing there. Re-emitting the `use` is not
    /// enough: the consumer's own source has no `std.string` reference in its
    /// manifest, so its resolver keeps the path in MIR and the backend reports
    /// "imported value lowering" for a symbol the consumer never declared.
    ///
    /// The defining package *does* export the function through its own bridge
    /// (`__ql_bridge_std_string_join`), and the consumer links the whole
    /// reference closure -- it links the dependency that links the defining
    /// package -- so that symbol is resolvable at link time without the consumer
    /// naming the defining package in its manifest. Declaring it plus a `const`
    /// alias under the dependency's local name therefore makes the copied body's
    /// call resolve, and keeps the single definition in the defining package.
    ///
    /// A name neither the dependency nor the closure exports (a method imported
    /// through an `extend` block, say) is left alone: no signature to render.
    fn bind_dependency_imported_name(&mut self, name: &str, specialization_module: &Module) {
        let Some(source) = imported_name_source(specialization_module, name) else {
            return;
        };
        for defining in self
            .specialization_modules
            .iter()
            .chain(self.imported_name_modules.iter())
            .copied()
        {
            if defining.module_import_path != source.module_import_path {
                continue;
            }
            let Some(function) = concrete_package_helper(defining.module, &source.symbol) else {
                continue;
            };
            let Some(export_declaration) =
                render_imported_dependency_public_function_export_declaration(
                    &source.module_import_path,
                    function,
                    defining.contents,
                )
            else {
                continue;
            };
            let Some(local_alias) = render_imported_dependency_public_function_local_alias(
                &source.module_import_path,
                function,
                defining.contents,
                name,
            ) else {
                continue;
            };
            // One `extern "c"` declaration per exported symbol: the same
            // function imported under two names gets one declaration and one
            // `const` per local name, not two declarations of one symbol.
            let already_declared = self.helper_forwarders.values().any(|rendered| {
                matches!(
                    rendered,
                    HelperForwarder::Export {
                        declaration,
                        ..
                    } if declaration == &export_declaration
                )
            });
            self.helper_forwarders.insert(
                name.to_owned(),
                HelperForwarder::Export {
                    declaration: if already_declared {
                        String::new()
                    } else {
                        export_declaration
                    },
                    local_alias,
                },
            );
            return;
        }
    }

    fn collect_specialized_body_call_rewrites(
        &mut self,
        module_import_path: &[String],
        function: &FunctionDecl,
        contents: &str,
        specialization_module: &Module,
        substitutions: &BTreeMap<String, String>,
    ) -> Option<Vec<SourceRewrite>> {
        let mut body_call_rewrites = Vec::new();
        self.collect_specialized_body_call_rewrites_for_targets(
            module_import_path,
            function,
            contents,
            specialization_module,
            substitutions,
            &mut body_call_rewrites,
        )?;
        Some(body_call_rewrites)
    }

    fn collect_specialized_body_call_rewrites_for_targets(
        &mut self,
        caller_module_import_path: &[String],
        caller_function: &FunctionDecl,
        caller_contents: &str,
        caller_module: &Module,
        caller_substitutions: &BTreeMap<String, String>,
        body_call_rewrites: &mut Vec<SourceRewrite>,
    ) -> Option<()> {
        for target in specialized_body_call_targets(
            caller_module_import_path,
            caller_contents,
            caller_module,
            self.specialization_modules,
        ) {
            let instantiations =
                instantiations::collect_specialized_body_call_instantiations_for_local_names(
                    caller_function,
                    target.callee,
                    &target.local_names,
                    caller_substitutions,
                    self.function_bindings,
                    self.enum_bindings,
                    self.struct_bindings,
                );
            self.render_specialized_body_call_rewrites_for_callee(
                target,
                instantiations,
                body_call_rewrites,
            )?;
        }
        Some(())
    }

    fn render_specialized_body_call_rewrites_for_callee<I>(
        &mut self,
        target: SpecializedBodyCallTarget<'_>,
        instantiations: I,
        body_call_rewrites: &mut Vec<SourceRewrite>,
    ) -> Option<()>
    where
        I: IntoIterator<Item = instantiations::PublicFunctionCallInstantiation>,
    {
        for instantiation in instantiations {
            self.render_specialized_body_call_rewrite(
                target.clone(),
                instantiation,
                body_call_rewrites,
            )?;
        }
        Some(())
    }

    fn render_specialized_body_call_rewrite(
        &mut self,
        target: SpecializedBodyCallTarget<'_>,
        instantiation: instantiations::PublicFunctionCallInstantiation,
        body_call_rewrites: &mut Vec<SourceRewrite>,
    ) -> Option<()> {
        if !has_complete_generic_substitutions(target.callee, &instantiation.substitutions) {
            return None;
        }
        self.render_public_function_specialized_forwarder(
            target.module_import_path,
            target.callee,
            target.contents,
            target.module,
            &instantiation.substitutions,
        )?;
        body_call_rewrites.push(specialized_call_rewrite(
            target.module_import_path,
            target.callee,
            &instantiation.substitutions,
            instantiation.callee_span,
        ));
        Some(())
    }
}

#[derive(Clone)]
struct SpecializedBodyCallTarget<'a> {
    module_import_path: &'a [String],
    contents: &'a str,
    module: &'a Module,
    callee: &'a FunctionDecl,
    local_names: BTreeSet<String>,
}

fn specialized_body_call_targets<'target, 'modules>(
    module_import_path: &'target [String],
    contents: &'target str,
    module: &'target Module,
    specialization_modules: &[SpecializationModule<'modules>],
) -> Vec<SpecializedBodyCallTarget<'target>>
where
    'modules: 'target,
{
    let mut targets = same_module_specialized_call_targets(module_import_path, contents, module);
    targets.extend(imported_specialized_call_targets(
        module,
        specialization_modules,
    ));
    targets
}

fn same_module_specialized_call_targets<'a>(
    module_import_path: &'a [String],
    contents: &'a str,
    module: &'a Module,
) -> Vec<SpecializedBodyCallTarget<'a>> {
    specializable_functions(module, supports_local_function_specialization)
        .map(|callee| SpecializedBodyCallTarget {
            module_import_path,
            contents,
            module,
            callee,
            local_names: BTreeSet::from([callee.name.clone()]),
        })
        .collect()
}

fn imported_specialized_call_targets<'target, 'modules>(
    caller_module: &Module,
    specialization_modules: &[SpecializationModule<'modules>],
) -> Vec<SpecializedBodyCallTarget<'target>>
where
    'modules: 'target,
{
    let mut targets = Vec::new();
    for target_module in specialization_modules.iter().copied() {
        for callee in specializable_functions(
            target_module.module,
            supports_public_function_specialization,
        ) {
            let local_names = dependency_imported_local_names(
                caller_module,
                target_module.module_import_path,
                callee.name.as_str(),
            );
            if local_names.is_empty() {
                continue;
            }
            targets.push(SpecializedBodyCallTarget {
                module_import_path: target_module.module_import_path,
                contents: target_module.contents,
                module: target_module.module,
                callee,
                local_names,
            });
        }
    }
    targets
}

fn specializable_functions<'a>(
    module: &'a Module,
    supports: impl Fn(&FunctionDecl) -> bool + 'a,
) -> impl Iterator<Item = &'a FunctionDecl> + 'a {
    module
        .items
        .iter()
        .filter_map(|item| match &item.kind {
            ql_ast::ItemKind::Function(function) => Some(function),
            _ => None,
        })
        .filter(move |function| supports(function) && function.body.is_some())
}

/// The private concrete helper a copied generic body may call by its bare name.
///
/// The dependency library exports no symbol for a private function, so the
/// bridge has to copy the helper's source instead of aliasing an export. The
/// shape is deliberately the same value-semantics one [`concrete_package_helper`]
/// accepts, minus the visibility requirement: a plain, non-generic, non-`extern`
/// function with regular parameters and a body.
fn private_package_helper<'a>(module: &'a Module, name: &str) -> Option<&'a FunctionDecl> {
    module.items.iter().find_map(|item| match &item.kind {
        ItemKind::Function(function)
            if function.name == name
                && function.visibility == Visibility::Private
                && function.abi.is_none()
                && !function.is_async
                && !function.is_unsafe
                && function.generics.is_empty()
                && function.where_clause.is_empty()
                && function.body.is_some()
                && function
                    .params
                    .iter()
                    .all(|param| matches!(param, Param::Regular { .. })) =>
        {
            Some(function)
        }
        _ => None,
    })
}

/// Whether a helper body reads or writes one of its package's `static`s.
///
/// A copied helper is compiled in the consuming package, where a package-level
/// `static` of the same name is a *different* item -- the consumer's own, or
/// none at all. Copying a helper that touches that state would silently read
/// or update the wrong storage, so such a helper is not copied and the bridge
/// keeps reporting the unresolved name. A `static` the helper's own body
/// declares locally is not package-level and does not count.
fn helper_body_mentions_package_static(
    body: &ql_ast::Block,
    contents: &str,
    module: &Module,
) -> bool {
    let package_statics = module
        .items
        .iter()
        .filter_map(|item| match &item.kind {
            ItemKind::Static(static_decl) => Some(static_decl.name.as_str()),
            _ => None,
        })
        .collect::<BTreeSet<_>>();
    if package_statics.is_empty() {
        return false;
    }
    let body_source = span_text(contents, body.span);
    package_statics
        .iter()
        .any(|name| mentions_identifier(&body_source, name))
}

/// Whether `text` spells `identifier` as a whole identifier.
fn mentions_identifier(text: &str, identifier: &str) -> bool {
    let bytes = text.as_bytes();
    let mut index = 0usize;
    while index < bytes.len() {
        if let Some(next) = skip_comment_or_literal(bytes, index) {
            index = next;
            continue;
        }
        if !is_identifier_start_byte(bytes[index]) {
            index += 1;
            continue;
        }
        let start = index;
        index += 1;
        while index < bytes.len() && is_identifier_continue_byte(bytes[index]) {
            index += 1;
        }
        if &text[start..index] == identifier {
            return true;
        }
    }
    false
}

/// Skip one comment or string/char literal starting at `index`, when there is one.
fn skip_comment_or_literal(bytes: &[u8], index: usize) -> Option<usize> {
    let byte = *bytes.get(index)?;
    let is_line_comment = byte == b'/' && bytes.get(index + 1) == Some(&b'/');
    let is_block_comment = byte == b'/' && bytes.get(index + 1) == Some(&b'*');
    if !is_line_comment && !is_block_comment && byte != b'"' && byte != b'\'' {
        return None;
    }
    let mut end = index;
    if is_line_comment {
        while end < bytes.len() && bytes[end] != b'\n' {
            end += 1;
        }
    } else if is_block_comment {
        end = index + 2;
        while end < bytes.len() && !(bytes[end] == b'*' && bytes.get(end + 1) == Some(&b'/')) {
            end += 1;
        }
        end = (end + 2).min(bytes.len());
    } else {
        let quote = byte;
        end = index + 1;
        while end < bytes.len() {
            if bytes[end] == b'\\' {
                end += 2;
                continue;
            }
            if bytes[end] == quote {
                end += 1;
                break;
            }
            end += 1;
        }
        end = end.min(bytes.len());
    }
    Some(end)
}

fn is_identifier_start_byte(byte: u8) -> bool {
    byte == b'_' || byte.is_ascii_alphabetic()
}

fn is_identifier_continue_byte(byte: u8) -> bool {
    byte == b'_' || byte.is_ascii_alphanumeric()
}

/// One name a dependency module `use`d from another package.
struct ImportedNameSource {
    module_import_path: Vec<String>,
    symbol: String,
}

/// Where the name a dependency module imports by its bare local name comes from.
///
/// Only the module-level `use` forms whose target is a symbol of another module
/// are considered: a group import (`use std.string.String.{len}`) names a
/// member, and a module alias (`use std.string as str`) names the module, so
/// neither binds one bare local name the copied body could call.
fn imported_name_source(module: &Module, name: &str) -> Option<ImportedNameSource> {
    for use_decl in &module.uses {
        if use_decl.group.is_some() {
            continue;
        }
        let segments = &use_decl.prefix.segments;
        let (symbol, symbol_path) = match &use_decl.alias {
            Some(alias) if alias == name => (segments.last()?, &segments[..segments.len() - 1]),
            Some(_) => continue,
            None if segments.last().is_some_and(|symbol| symbol == name) => {
                (segments.last()?, &segments[..segments.len() - 1])
            }
            None => continue,
        };
        if symbol_path.is_empty() {
            // A one-segment prefix is a package alias, not a symbol path.
            continue;
        }
        return Some(ImportedNameSource {
            module_import_path: symbol_path.to_vec(),
            symbol: symbol.clone(),
        });
    }
    None
}

///
/// The lookup is deliberately restricted to what the dependency library really
/// exports: a public function with no generics, no `extern` ABI and no
/// method receiver, which is exactly the shape the export-wrapper pass turns
/// into `extern "c" pub fn __ql_bridge_<module>_<symbol>`.
fn concrete_package_helper<'a>(module: &'a Module, name: &str) -> Option<&'a FunctionDecl> {
    module.items.iter().find_map(|item| match &item.kind {
        ItemKind::Function(function)
            if function.name == name
                && supports_dependency_public_function_import_bridge(function)
                && function.body.is_some() =>
        {
            Some(function)
        }
        _ => None,
    })
}

/// The `extern "c"` declaration of a C entry point the copied body calls.
///
/// A package declares its C entry points as `extern "c" pub fn exit(code: Int)`
/// or inside an `extern "c" { .. }` block, and its generic bodies call them by
/// the bare name. The export-wrapper pass skips declarations with an ABI, so a
/// copied body has no exported symbol to reach: the plain declaration has to be
/// re-emitted in the consuming package. The `pub` is dropped so the consumer
/// only gets the linkage, not a new exported name.
fn concrete_package_extern_declaration(
    module: &Module,
    name: &str,
    contents: &str,
) -> Option<String> {
    for item in &module.items {
        match &item.kind {
            ItemKind::Function(function)
                if function.name == name && function.abi.as_deref() == Some("c") =>
            {
                let declaration = span_text(contents, item.span)
                    .trim()
                    .replace("\"c\" pub fn ", "\"c\" fn ");
                return Some(declaration);
            }
            ItemKind::ExternBlock(extern_block) => {
                for function in &extern_block.functions {
                    if function.name == name {
                        // The function's own span already starts at `fn`, so the
                        // declaration is the ABI prefix in front of that text, not
                        // the prefix plus a second `fn` keyword.
                        let text = span_text(contents, function.span);
                        let signature = text.trim().strip_prefix("pub ").unwrap_or(text.trim());
                        let mut declaration = String::from("extern \"c\" ");
                        declaration.push_str(signature);
                        return Some(declaration);
                    }
                }
            }
            _ => {}
        }
    }
    None
}

fn render_specialized_forwarder_body(
    function: &FunctionDecl,
    contents: &str,
    substitutions: &BTreeMap<String, String>,
    body_call_rewrites: &[SourceRewrite],
) -> Option<String> {
    let body_span = function.body.as_ref()?.span;
    let body_source = span_text(contents, body_span);
    let leading_trim = body_source.len() - body_source.trim_start().len();
    let body_start = body_span.start + leading_trim;
    let body = apply_specialized_body_rewrites(body_source.trim(), body_start, body_call_rewrites);
    Some(replace_generic_identifiers(&body, substitutions))
}

pub(super) fn has_complete_generic_substitutions(
    function: &FunctionDecl,
    substitutions: &BTreeMap<String, String>,
) -> bool {
    function
        .generics
        .iter()
        .all(|generic| substitutions.contains_key(&generic.name))
}

pub(super) fn specialized_call_rewrite(
    module_import_path: &[String],
    function: &FunctionDecl,
    substitutions: &BTreeMap<String, String>,
    span: ql_span::Span,
) -> SourceRewrite {
    SourceRewrite {
        span,
        replacement: dependency_public_function_specialized_local_forwarder_name(
            module_import_path,
            &function.name,
            function,
            substitutions,
        ),
    }
}

#[cfg(test)]
#[path = "specialized_forwarders_tests.rs"]
mod specialized_forwarders_tests;
