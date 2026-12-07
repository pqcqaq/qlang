//! Renaming of colliding sibling-module items during package inlining.
//!
//! [`crate::package_sibling_merge`] inlines a package's own sibling modules
//! into one build unit. Two modules of one package may declare top-level items
//! of the same name (for example a re-exporting wrapper `esc` that calls
//! `dump.esc`). Once the modules are inlined, both declarations would land in
//! one unit, and `use <package>.<module>.<name>` would resolve by the last path
//! segment to whichever declaration comes first — which is how a wrapper ends
//! up calling itself.
//!
//! The fix is to keep every declaration but give a colliding sibling item a
//! fresh name, and to rewrite every reference that resolved to that item:
//! the declaration itself, bare references inside the sibling module body, and
//! the last segment of the `use` paths that import it. References are found by
//! walking the syntax tree with local-scope tracking so a local binding that
//! shadows the name is left alone.
//!
//! The target module's own items are never renamed: its declarations are the
//! ones the unit is compiled around, and a same-package import of a sibling
//! item simply becomes an import of the renamed declaration.
//!
//! 为什么在合并阶段改名而不是在 codegen 里按 import 的完整路径解析：合并后的单元
//! 已经丢掉了“这个名字来自哪个模块”的信息，后端只拿得到裸名字；要让 codegen 按
//! 完整路径绑定，就得把来源信息一路带进 HIR/MIR 解析链。改名在“还知道来源”的
//! 合并阶段一次做完，后端继续只按名字绑定本地声明；代价只是同包内同名的兄弟项在
//! 合并单元里换了名字（对外 IR 的符号名随之变化），无同名冲突的包 IR 逐字节不变。

use std::collections::{BTreeMap, BTreeSet};

use ql_ast::{
    Block, CallArg, ClosureParam, Expr, ExprKind, ExtendBlock, ImplBlock, Item, ItemKind, Module,
    Param, Pattern, PatternKind, StmtKind, TypeExpr, TypeExprKind, UseDecl,
};
use ql_span::Span;

use crate::dependency_bridge_imports::collect_top_level_definition_names;
use crate::dependency_bridge_package_imports::{
    collect_qualified_symbol_references, module_import_aliases,
};
use crate::package_sibling_merge::{item_definition_name, item_source_text};

/// Prefix of every synthesized collision-free item name.
const FRESH_NAME_PREFIX: &str = "__ql_sibling_";

/// One synthesized rename table per reachable sibling module.
#[derive(Debug, Default)]
pub(crate) struct SiblingRenamePlan {
    /// The package path each sibling module is imported by, in the same order
    /// as `rewrite_target_source_for_renames` and `merge_sibling_modules_with_plan`
    /// receive the modules.
    pub(crate) module_paths: Vec<Vec<String>>,
    /// The `original name -> fresh name` table of each sibling module.
    pub(crate) renames: Vec<BTreeMap<String, String>>,
}

impl SiblingRenamePlan {
    pub(crate) fn module_path(&self, index: usize) -> &[String] {
        self.module_paths
            .get(index)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub(crate) fn renames(&self, index: usize) -> &BTreeMap<String, String> {
        static EMPTY: BTreeMap<String, String> = BTreeMap::new();
        self.renames.get(index).unwrap_or(&EMPTY)
    }

    /// The fresh name of `name` declared by the sibling module at `index`.
    pub(crate) fn rename(&self, index: usize, name: &str) -> Option<&str> {
        self.renames
            .get(index)
            .and_then(|table| table.get(name))
            .map(String::as_str)
    }

    /// The module a renderable `use` path imports a single item from.
    ///
    /// The path names the module plus the item (`use pkg.mod.item`), so the
    /// module is matched by every segment except the last one. The deepest
    /// matching module wins, which mirrors how a path is reached through nested
    /// module declarations.
    fn module_for_single_import(&self, prefix: &[String]) -> Option<usize> {
        if prefix.len() < 2 {
            return None;
        }
        let module = &prefix[..prefix.len() - 1];
        self.module_paths
            .iter()
            .rposition(|path| path.as_slice() == module)
    }

    /// The module a group `use` path (`use pkg.mod.{a, b}`) imports from.
    fn module_for_group_import(&self, prefix: &[String]) -> Option<usize> {
        self.module_paths
            .iter()
            .rposition(|path| path.as_slice() == prefix)
    }

    /// The span edits that rename this `use` declaration's imported last segments.
    pub(crate) fn use_decl_replacements(&self, use_decl: &UseDecl) -> Vec<(Span, String)> {
        let prefix = &use_decl.prefix.segments;
        let mut replacements = Vec::new();
        match &use_decl.group {
            None => {
                let Some(index) = self.module_for_single_import(prefix) else {
                    return replacements;
                };
                let last = prefix.len() - 1;
                let Some(fresh) = self.rename(index, &prefix[last]) else {
                    return replacements;
                };
                if let Some(span) = use_decl.prefix.segment_spans.get(last)
                    && !span.is_empty()
                {
                    replacements.push((*span, fresh.to_owned()));
                }
            }
            Some(items) => {
                let Some(index) = self.module_for_group_import(prefix) else {
                    return replacements;
                };
                for item in items {
                    let Some(fresh) = self.rename(index, &item.name) else {
                        continue;
                    };
                    if !item.name_span.is_empty() {
                        replacements.push((item.name_span, fresh.to_owned()));
                    }
                }
            }
        }
        replacements
    }

    /// Renders a `use` declaration with the renamed segments substituted.
    pub(crate) fn render_use_decl(&self, use_decl: &UseDecl) -> String {
        let mut prefix_segments = use_decl.prefix.segments.clone();
        match &use_decl.group {
            None => {
                if let Some(index) = self.module_for_single_import(&use_decl.prefix.segments)
                    && let Some(last) = prefix_segments.last_mut()
                    && let Some(fresh) = self.rename(index, last)
                {
                    *last = fresh.to_owned();
                }
            }
            Some(_) => {}
        }
        let mut rendered = format!("use {}", prefix_segments.join("."));
        if let Some(group) = &use_decl.group {
            let module = self.module_for_group_import(&use_decl.prefix.segments);
            let items = group
                .iter()
                .map(|item| {
                    let name = module
                        .and_then(|index| self.rename(index, &item.name))
                        .unwrap_or(&item.name);
                    match &item.alias {
                        Some(alias) => format!("{name} as {alias}"),
                        None => name.to_owned(),
                    }
                })
                .collect::<Vec<_>>();
            rendered.push_str(".{");
            rendered.push_str(&items.join(", "));
            rendered.push('}');
        }
        if let Some(alias) = &use_decl.alias {
            rendered.push_str(" as ");
            rendered.push_str(alias);
        }
        rendered
    }

    /// The bare names this module imports from a renamed sibling item, keyed by
    /// the name the module writes in its own body.
    ///
    /// An unaliased import of a renamed item binds the fresh name, so a bare
    /// reference must follow the rename. An aliased import binds the alias,
    /// which a bare reference already uses, so there is nothing to rewrite.
    pub(crate) fn visible_bindings(&self, module: &Module) -> BTreeMap<String, String> {
        let mut bindings = BTreeMap::new();
        for use_decl in &module.uses {
            match &use_decl.group {
                None => {
                    let prefix = &use_decl.prefix.segments;
                    if prefix.len() < 2 {
                        continue;
                    }
                    if use_decl.alias.is_some() {
                        // The alias binds the name in the body, so the body does
                        // not move; only the imported path segment does.
                        continue;
                    }
                    let Some(index) = self.module_for_single_import(prefix) else {
                        continue;
                    };
                    let imported = &prefix[prefix.len() - 1];
                    let Some(fresh) = self.rename(index, imported) else {
                        continue;
                    };
                    bindings.insert(imported.clone(), fresh.to_owned());
                }
                Some(items) => {
                    if use_decl.alias.is_some() {
                        continue;
                    }
                    let Some(index) = self.module_for_group_import(&use_decl.prefix.segments)
                    else {
                        continue;
                    };
                    for item in items {
                        if item.alias.is_some() {
                            continue;
                        }
                        if let Some(fresh) = self.rename(index, &item.name) {
                            bindings.insert(item.name.clone(), fresh.to_owned());
                        }
                    }
                }
            }
        }
        bindings
    }
}

/// The package path a module is imported by, mirroring
/// `crate::package_sibling_merge::module_import_path`.
fn module_import_path(module: &Module, package_name: &str) -> Vec<String> {
    match &module.package {
        Some(package) if !package.path.segments.is_empty() => package.path.segments.clone(),
        _ if package_name.is_empty() => Vec::new(),
        _ => package_name.split('.').map(str::to_owned).collect(),
    }
}

/// Builds the rename plan for the sibling modules being inlined into `target`.
///
/// The target module's own declarations never move. Among sibling modules the
/// first declaration of a name keeps it (that is the declaration a same-package
/// import of that module reaches in the real package) and every later
/// declaration of the same name is renamed.
pub(crate) fn plan_sibling_renames(
    target_module: &Module,
    sibling_modules: &[(String, Module)],
    package_name: &str,
) -> SiblingRenamePlan {
    let mut occupied = collect_top_level_definition_names(target_module);

    let mut plan = SiblingRenamePlan {
        module_paths: sibling_modules
            .iter()
            .map(|(_, module)| module_import_path(module, package_name))
            .collect(),
        renames: Vec::new(),
    };

    for (index, (_, module)) in sibling_modules.iter().enumerate() {
        let module_path = &plan.module_paths[index];
        let mut table = BTreeMap::new();
        for item in &module.items {
            let Some(name) = item_definition_name(&item.kind) else {
                continue;
            };
            if occupied.insert(name.to_owned()) {
                continue;
            }
            let base = format!(
                "{FRESH_NAME_PREFIX}{}{}",
                if module_path.is_empty() {
                    String::new()
                } else {
                    format!("{}_{}", module_path.join("_"), "")
                },
                name
            );
            let mut fresh = base.clone();
            let mut suffix = 2usize;
            while !occupied.insert(fresh.clone()) {
                fresh = format!("{base}_{suffix}");
                suffix += 1;
            }
            table.insert(name.to_owned(), fresh);
        }
        plan.renames.push(table);
    }

    plan
}

/// Rewrites the target unit source so its `use` declarations and module-qualified
/// reads point at the renamed sibling declarations.
///
/// Returns `None` when nothing needs to change.
pub(crate) fn rewrite_target_source_for_renames(
    target_source: &str,
    target_module: &Module,
    sibling_modules: &[(String, Module)],
    plan: &SiblingRenamePlan,
    package_paths: &[Vec<String>],
) -> Option<String> {
    let mut replacements = Vec::new();
    for use_decl in &target_module.uses {
        replacements.extend(plan.use_decl_replacements(use_decl));
    }

    let mut visible = plan.visible_bindings(target_module);
    visible.retain(|name, _| !collect_top_level_definition_names(target_module).contains(name));
    if !visible.is_empty() {
        for item in &target_module.items {
            collect_item_replacements(item, &visible, &[], &mut replacements);
        }
    }

    let mut aliases = Vec::new();
    for package_path in package_paths {
        for alias in module_import_aliases(target_module, package_path) {
            if !aliases.contains(&alias) {
                aliases.push(alias);
            }
        }
    }
    if !aliases.is_empty() {
        let target_names = collect_top_level_definition_names(target_module);
        let mut seen = BTreeSet::new();
        for (index, (_, sibling_module)) in sibling_modules.iter().enumerate() {
            for item in &sibling_module.items {
                let Some(name) = item_definition_name(&item.kind) else {
                    continue;
                };
                if !seen.insert(name.to_owned()) || target_names.contains(name) {
                    continue;
                }
                let replacement = plan.rename(index, name).unwrap_or(name).to_owned();
                for span in collect_qualified_symbol_references(target_module, &aliases, name) {
                    replacements.push((span, replacement.clone()));
                }
            }
        }
    }

    let rewritten = rewrite_text(target_source, replacements);
    if rewritten == target_source {
        None
    } else {
        Some(rewritten)
    }
}

/// Rewrites one sibling item's source text for inlining: the declaration name
/// and every reference that resolves to a renamed declaration.
///
/// `visible` maps the names this module's body may use to their fresh names.
/// `module_path` is the module's own package path, used to recognize a
/// fully-qualified reference to one of its own items.
pub(crate) fn rewrite_sibling_item_text(
    source: &str,
    item: &Item,
    visible: &BTreeMap<String, String>,
    module_path: &[String],
) -> Option<String> {
    let raw = item_source_text(source, item.span)?;
    let mut replacements = Vec::new();
    if let Some(name) = item_definition_name(&item.kind)
        && let Some(fresh) = visible.get(name)
        && let Some(span) = item_name_span(&item.kind)
        && span.start >= item.span.start
    {
        replacements.push((span, fresh.clone()));
    }
    collect_item_replacements(item, visible, module_path, &mut replacements);
    // The walker reports absolute spans; the item text starts at `item.span.start`.
    let shifted = replacements
        .into_iter()
        .filter(|(span, _)| span.start >= item.span.start && span.end <= item.span.end)
        .map(|(span, text)| {
            (
                Span::new(span.start - item.span.start, span.end - item.span.start),
                text,
            )
        })
        .collect();
    Some(rewrite_text(&raw, shifted))
}

/// The span of an item's declared name, when it has one.
fn item_name_span(kind: &ItemKind) -> Option<Span> {
    match kind {
        ItemKind::Function(function) => Some(function.name_span),
        ItemKind::Const(global) | ItemKind::Static(global) => Some(global.name_span),
        ItemKind::Struct(struct_decl) => Some(struct_decl.name_span),
        ItemKind::Enum(enum_decl) => Some(enum_decl.name_span),
        ItemKind::Trait(trait_decl) => Some(trait_decl.name_span),
        ItemKind::TypeAlias(alias) => Some(alias.name_span),
        ItemKind::Impl(_) | ItemKind::Extend(_) | ItemKind::ExternBlock(_) => None,
    }
}

/// Applies non-overlapping span replacements; later (right-most) edits win the
/// overlap check so one malformed span cannot corrupt the rest.
fn rewrite_text(text: &str, mut replacements: Vec<(Span, String)>) -> String {
    if replacements.is_empty() {
        return text.to_owned();
    }
    replacements.sort_by_key(|(span, _)| std::cmp::Reverse(span.start));
    let mut rewritten = text.to_owned();
    let mut next_start = rewritten.len();
    for (span, replacement) in replacements {
        if span.end > next_start
            || span.start >= span.end
            || span.end > rewritten.len()
            || !rewritten.is_char_boundary(span.start)
            || !rewritten.is_char_boundary(span.end)
        {
            continue;
        }
        rewritten.replace_range(span.start..span.end, &replacement);
        next_start = span.start;
    }
    rewritten
}

/// The local names in scope while walking one expression or block.
#[derive(Default)]
struct ScopeStack {
    scopes: Vec<BTreeSet<String>>,
}

impl ScopeStack {
    fn push(&mut self) {
        self.scopes.push(BTreeSet::new());
    }

    fn pop(&mut self) {
        self.scopes.pop();
    }

    fn bind(&mut self, name: &str) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_owned());
        }
    }

    fn is_bound(&self, name: &str) -> bool {
        self.scopes.iter().any(|scope| scope.contains(name))
    }
}

fn collect_item_replacements(
    item: &Item,
    visible: &BTreeMap<String, String>,
    module_path: &[String],
    out: &mut Vec<(Span, String)>,
) {
    match &item.kind {
        ItemKind::Function(function) => {
            collect_function_replacements(function, visible, module_path, out);
        }
        ItemKind::Const(global) | ItemKind::Static(global) => {
            collect_type_replacements(&global.ty, visible, module_path, out);
            collect_expr_replacements(
                &global.value,
                &ScopeStack::default(),
                visible,
                module_path,
                out,
            );
        }
        ItemKind::Struct(struct_decl) => {
            collect_generic_replacements(&struct_decl.generics, visible, out);
            for field in &struct_decl.fields {
                collect_type_replacements(&field.ty, visible, module_path, out);
                if let Some(default) = &field.default {
                    collect_expr_replacements(
                        default,
                        &ScopeStack::default(),
                        visible,
                        module_path,
                        out,
                    );
                }
            }
        }
        ItemKind::Enum(enum_decl) => {
            collect_generic_replacements(&enum_decl.generics, visible, out);
            for variant in &enum_decl.variants {
                match &variant.fields {
                    ql_ast::VariantFields::Unit => {}
                    ql_ast::VariantFields::Tuple(types) => {
                        for ty in types {
                            collect_type_replacements(ty, visible, module_path, out);
                        }
                    }
                    ql_ast::VariantFields::Struct(fields) => {
                        for field in fields {
                            collect_type_replacements(&field.ty, visible, module_path, out);
                            if let Some(default) = &field.default {
                                collect_expr_replacements(
                                    default,
                                    &ScopeStack::default(),
                                    visible,
                                    module_path,
                                    out,
                                );
                            }
                        }
                    }
                }
            }
        }
        ItemKind::Trait(trait_decl) => {
            collect_generic_replacements(&trait_decl.generics, visible, out);
            for method in &trait_decl.methods {
                collect_function_replacements(method, visible, module_path, out);
            }
        }
        ItemKind::Impl(block) => {
            collect_impl_replacements(block, None, visible, module_path, out);
        }
        ItemKind::Extend(block) => {
            collect_impl_replacements(
                &ImplBlock {
                    generics: block.generics.clone(),
                    trait_ty: None,
                    target: block.target.clone(),
                    where_clause: block.where_clause.clone(),
                    methods: block.methods.clone(),
                },
                None,
                visible,
                module_path,
                out,
            );
        }
        ItemKind::TypeAlias(alias) => {
            collect_generic_replacements(&alias.generics, visible, out);
            collect_type_replacements(&alias.ty, visible, module_path, out);
        }
        ItemKind::ExternBlock(block) => {
            for function in &block.functions {
                collect_function_replacements(function, visible, module_path, out);
            }
        }
    }
}

fn collect_impl_replacements(
    block: &ImplBlock,
    _extend: Option<&ExtendBlock>,
    visible: &BTreeMap<String, String>,
    module_path: &[String],
    out: &mut Vec<(Span, String)>,
) {
    collect_generic_replacements(&block.generics, visible, out);
    if let Some(trait_ty) = &block.trait_ty {
        collect_type_replacements(trait_ty, visible, module_path, out);
    }
    collect_type_replacements(&block.target, visible, module_path, out);
    for predicate in &block.where_clause {
        collect_type_replacements(&predicate.target, visible, module_path, out);
        for bound in &predicate.bounds {
            collect_path_replacements(bound, visible, module_path, out);
        }
    }
    for method in &block.methods {
        collect_function_replacements(method, visible, module_path, out);
    }
}

fn collect_generic_replacements(
    params: &[ql_ast::GenericParam],
    visible: &BTreeMap<String, String>,
    out: &mut Vec<(Span, String)>,
) {
    for param in params {
        for bound in &param.bounds {
            collect_path_replacements(bound, visible, &[], out);
        }
    }
}

// `collect_generic_replacements` is also used for where-predicate targets: a
// type expression needs the same walk, so route it through the type walker.
fn collect_type_replacements(
    ty: &TypeExpr,
    visible: &BTreeMap<String, String>,
    module_path: &[String],
    out: &mut Vec<(Span, String)>,
) {
    match &ty.kind {
        TypeExprKind::Pointer { inner, .. } => {
            collect_type_replacements(inner, visible, module_path, out);
        }
        TypeExprKind::Array { element, .. } => {
            collect_type_replacements(element, visible, module_path, out);
        }
        TypeExprKind::Named { path, args } => {
            collect_path_replacements(path, visible, module_path, out);
            for arg in args {
                collect_type_replacements(arg, visible, module_path, out);
            }
        }
        TypeExprKind::Tuple(types) => {
            for ty in types {
                collect_type_replacements(ty, visible, module_path, out);
            }
        }
        TypeExprKind::Callable { params, ret } => {
            for param in params {
                collect_type_replacements(param, visible, module_path, out);
            }
            collect_type_replacements(ret, visible, module_path, out);
        }
    }
}

fn collect_path_replacements(
    path: &ql_ast::Path,
    visible: &BTreeMap<String, String>,
    module_path: &[String],
    out: &mut Vec<(Span, String)>,
) {
    let segments = &path.segments;
    let rewrite_index = if segments.len() == 1 {
        Some(0)
    } else if !module_path.is_empty()
        && segments.len() == module_path.len() + 1
        && segments[..module_path.len()] == module_path[..]
    {
        Some(segments.len() - 1)
    } else if visible.contains_key(&segments[0]) {
        // `Enum.Variant` or a type-qualified constant: only the first segment
        // can name the item.
        Some(0)
    } else {
        None
    };
    let Some(index) = rewrite_index else {
        return;
    };
    let Some(fresh) = visible.get(&segments[index]) else {
        return;
    };
    let Some(span) = path.segment_spans.get(index) else {
        return;
    };
    if !span.is_empty() {
        out.push((*span, fresh.to_owned()));
    }
}

fn collect_function_replacements(
    function: &ql_ast::FunctionDecl,
    visible: &BTreeMap<String, String>,
    module_path: &[String],
    out: &mut Vec<(Span, String)>,
) {
    collect_generic_replacements(&function.generics, visible, out);
    let mut scope = ScopeStack::default();
    scope.push();
    for param in &function.params {
        match param {
            Param::Regular {
                name, ty, default, ..
            } => {
                collect_type_replacements(ty, visible, module_path, out);
                if let Some(default) = default {
                    collect_expr_replacements(default, &scope, visible, module_path, out);
                }
                scope.bind(name);
            }
            Param::Receiver { .. } => scope.bind("self"),
        }
    }
    if let Some(return_type) = &function.return_type {
        collect_type_replacements(return_type, visible, module_path, out);
    }
    for predicate in &function.where_clause {
        collect_type_replacements(&predicate.target, visible, module_path, out);
        for bound in &predicate.bounds {
            collect_path_replacements(bound, visible, module_path, out);
        }
    }
    if let Some(body) = &function.body {
        collect_block_replacements(body, &mut scope, visible, module_path, out);
    }
    scope.pop();
}

fn collect_block_replacements(
    block: &Block,
    scope: &mut ScopeStack,
    visible: &BTreeMap<String, String>,
    module_path: &[String],
    out: &mut Vec<(Span, String)>,
) {
    scope.push();
    for statement in &block.statements {
        match &statement.kind {
            StmtKind::Let {
                pattern, ty, value, ..
            } => {
                if let Some(ty) = ty {
                    collect_type_replacements(ty, visible, module_path, out);
                }
                collect_expr_replacements(value, scope, visible, module_path, out);
                bind_pattern(pattern, scope);
            }
            StmtKind::Return(value) => {
                if let Some(value) = value {
                    collect_expr_replacements(value, scope, visible, module_path, out);
                }
            }
            StmtKind::Defer(expr) => {
                collect_expr_replacements(expr, scope, visible, module_path, out);
            }
            StmtKind::Break | StmtKind::Continue => {}
            StmtKind::While { condition, body } => {
                collect_expr_replacements(condition, scope, visible, module_path, out);
                collect_block_replacements(body, scope, visible, module_path, out);
            }
            StmtKind::Loop { body } => {
                collect_block_replacements(body, scope, visible, module_path, out);
            }
            StmtKind::For {
                pattern,
                iterable,
                body,
                ..
            } => {
                collect_expr_replacements(iterable, scope, visible, module_path, out);
                scope.push();
                bind_pattern(pattern, scope);
                collect_block_replacements(body, scope, visible, module_path, out);
                scope.pop();
            }
            StmtKind::Expr { expr, .. } => {
                collect_expr_replacements(expr, scope, visible, module_path, out);
            }
        }
    }
    if let Some(tail) = &block.tail {
        collect_expr_replacements(tail, scope, visible, module_path, out);
    }
    scope.pop();
}

fn bind_pattern(pattern: &Pattern, scope: &mut ScopeStack) {
    match &pattern.kind {
        PatternKind::Name(name) => scope.bind(name),
        PatternKind::Or(patterns) | PatternKind::Tuple(patterns) | PatternKind::Array(patterns) => {
            for pattern in patterns {
                bind_pattern(pattern, scope);
            }
        }
        PatternKind::Path(_)
        | PatternKind::TupleStruct { .. }
        | PatternKind::Struct { .. }
        | PatternKind::Integer(_)
        | PatternKind::Range { .. }
        | PatternKind::String(_)
        | PatternKind::Bool(_)
        | PatternKind::NoneLiteral
        | PatternKind::Wildcard => {}
    }
}

fn collect_pattern_replacements(
    pattern: &Pattern,
    visible: &BTreeMap<String, String>,
    module_path: &[String],
    out: &mut Vec<(Span, String)>,
) {
    match &pattern.kind {
        PatternKind::Or(patterns) | PatternKind::Tuple(patterns) | PatternKind::Array(patterns) => {
            for pattern in patterns {
                collect_pattern_replacements(pattern, visible, module_path, out);
            }
        }
        PatternKind::Path(path) => {
            collect_path_replacements(path, visible, module_path, out);
        }
        PatternKind::TupleStruct { path, items } => {
            collect_path_replacements(path, visible, module_path, out);
            for item in items {
                collect_pattern_replacements(item, visible, module_path, out);
            }
        }
        PatternKind::Struct { path, fields, .. } => {
            collect_path_replacements(path, visible, module_path, out);
            for field in fields {
                if let Some(pattern) = &field.pattern {
                    collect_pattern_replacements(pattern, visible, module_path, out);
                }
            }
        }
        PatternKind::Name(_)
        | PatternKind::Integer(_)
        | PatternKind::Range { .. }
        | PatternKind::String(_)
        | PatternKind::Bool(_)
        | PatternKind::NoneLiteral
        | PatternKind::Wildcard => {}
    }
}

fn collect_expr_replacements(
    expr: &Expr,
    scope: &ScopeStack,
    visible: &BTreeMap<String, String>,
    module_path: &[String],
    out: &mut Vec<(Span, String)>,
) {
    match &expr.kind {
        ExprKind::Name(name) => {
            if let Some(fresh) = visible.get(name)
                && !scope.is_bound(name)
                && !expr.span.is_empty()
            {
                out.push((expr.span, fresh.clone()));
            }
        }
        ExprKind::Integer(_)
        | ExprKind::String { .. }
        | ExprKind::Bool(_)
        | ExprKind::NoneLiteral => {}
        ExprKind::Tuple(exprs) | ExprKind::Array(exprs) => {
            for expr in exprs {
                collect_expr_replacements(expr, scope, visible, module_path, out);
            }
        }
        ExprKind::RepeatArray { value, .. } => {
            collect_expr_replacements(value, scope, visible, module_path, out);
        }
        ExprKind::Block(block) | ExprKind::Unsafe(block) | ExprKind::Scope(block) => {
            let mut scope = clone_scope(scope);
            collect_block_replacements(block, &mut scope, visible, module_path, out);
        }
        ExprKind::Go(inner) | ExprKind::Question(inner) => {
            collect_expr_replacements(inner, scope, visible, module_path, out);
        }
        ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => {
            collect_expr_replacements(condition, scope, visible, module_path, out);
            let mut branch_scope = clone_scope(scope);
            collect_block_replacements(then_branch, &mut branch_scope, visible, module_path, out);
            if let Some(else_branch) = else_branch {
                collect_expr_replacements(else_branch, scope, visible, module_path, out);
            }
        }
        ExprKind::Match { value, arms } => {
            collect_expr_replacements(value, scope, visible, module_path, out);
            for arm in arms {
                let mut arm_scope = clone_scope(scope);
                arm_scope.push();
                bind_pattern(&arm.pattern, &mut arm_scope);
                collect_pattern_replacements(&arm.pattern, visible, module_path, out);
                if let Some(guard) = &arm.guard {
                    collect_expr_replacements(guard, &arm_scope, visible, module_path, out);
                }
                collect_expr_replacements(&arm.body, &arm_scope, visible, module_path, out);
            }
        }
        ExprKind::Closure { params, body, .. } => {
            let mut closure_scope = clone_scope(scope);
            closure_scope.push();
            for param in params {
                bind_closure_param(param, &mut closure_scope);
            }
            collect_expr_replacements(body, &closure_scope, visible, module_path, out);
        }
        ExprKind::Call { callee, args } => {
            collect_expr_replacements(callee, scope, visible, module_path, out);
            for arg in args {
                match arg {
                    CallArg::Positional(expr) => {
                        collect_expr_replacements(expr, scope, visible, module_path, out);
                    }
                    CallArg::Named { value, .. } => {
                        collect_expr_replacements(value, scope, visible, module_path, out);
                    }
                }
            }
        }
        ExprKind::Member { object, .. } => {
            collect_expr_replacements(object, scope, visible, module_path, out);
        }
        ExprKind::Bracket { target, items } => {
            collect_expr_replacements(target, scope, visible, module_path, out);
            for item in items {
                collect_expr_replacements(item, scope, visible, module_path, out);
            }
        }
        ExprKind::StructLiteral { path, fields } => {
            collect_path_replacements(path, visible, module_path, out);
            for field in fields {
                if let Some(value) = &field.value {
                    collect_expr_replacements(value, scope, visible, module_path, out);
                }
            }
        }
        ExprKind::Binary { left, right, .. } => {
            collect_expr_replacements(left, scope, visible, module_path, out);
            collect_expr_replacements(right, scope, visible, module_path, out);
        }
        ExprKind::Unary { expr, .. } => {
            collect_expr_replacements(expr, scope, visible, module_path, out);
        }
        ExprKind::Cast { expr, ty } => {
            collect_expr_replacements(expr, scope, visible, module_path, out);
            collect_type_replacements(ty, visible, module_path, out);
        }
        ExprKind::SizeOf { ty, .. } => {
            collect_type_replacements(ty, visible, module_path, out);
        }
    }
}

fn bind_closure_param(param: &ClosureParam, scope: &mut ScopeStack) {
    scope.bind(&param.name);
    if let Some(ty) = &param.ty {
        // A closure parameter type cannot name a renamed local item in a way
        // that changes binding, so it is left untouched.
        let _ = ty;
    }
}

fn clone_scope(scope: &ScopeStack) -> ScopeStack {
    ScopeStack {
        scopes: scope.scopes.clone(),
    }
}
