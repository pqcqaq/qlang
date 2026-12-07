use std::collections::BTreeSet;

use ql_ast::{
    Block, Expr, ExprKind, FunctionDecl, ItemKind, Module, Param, Pattern, PatternKind, Stmt,
    StmtKind, TypeExpr, TypeExprKind, Visibility,
};

/// 编译器内置 `Drop` 的唯一方法名，与 typeck 的 `DROP_METHOD_NAME` 对应。
const DROP_METHOD_NAME: &str = "drop";

/// Renders the `impl` block a consumer needs to call a generic dependency type's
/// inherent methods.
///
/// A non-generic method crosses the package boundary as an `extern "c"` forwarder
/// whose receiver names one concrete struct. A method declared on `impl[T] Vec[T]`
/// has no such single receiver type, and the consumer's root module only ever
/// gets the struct declaration, so `v.len()` resolves to no member at all.
///
/// Mirroring the dependency's own generic `impl` block into the consumer keeps the
/// method generic over every instantiation the consumer uses, so one mirrored
/// block serves `Vec[Int]` and `Vec[Bool]` alike. The block is rendered from
/// the dependency's source text, so the receiver, parameters, return type, and
/// body stay exactly what the dependency compiled.
///
/// A method is mirrored only when its body still resolves in the consumer: it may
/// read the receiver's own fields, construct the mirrored struct, and call local
/// and standard-library names, but it may not name another declaration or an
/// import of the dependency's module, because those do not travel across the
/// boundary.
///
/// A generic parameter in the signature is no reason to skip a method. The
/// consumer's own monomorphization lowers the mirrored block once per
/// instantiation it uses, so `push(var self, value: T)` and `at(self) -> T`
/// both become concrete there; the backend's older "a `T` receiver or parameter
/// only behind a pointer" restriction is gone (see
/// `docs/design/monomorphization.md` §1.5). Skipping them left the consumer
/// with no member at all.
///
/// The one case a mirrored block cannot serve is a consumer that never
/// instantiates the type: the block then has no body to lower and the
/// dependency's template would be emitted as written. That is why the block is
/// only rendered for a type the consumer actually requires, which is the caller's
/// `required_types_by_module_path` filter; a type reached only through another
/// type's signature is emitted with that other block.
/// The mirrored `impl` block plus the helper bindings its bodies need.
pub(crate) struct RenderedGenericMethodMirror {
    /// One `extern "c"` declaration plus `const` alias per dependency
    /// function a mirrored body calls, in the order the methods named them.
    pub(crate) helper_forwarders: Vec<String>,
    /// The names of the methods the block actually contains. A bare-name import
    /// of one of them needs an extra module-level forwarder, and a method the
    /// mirror skipped has none to forward to.
    pub(crate) mirrored_methods: BTreeSet<String>,
    /// The `impl[T] T[T] { .. }` block.
    pub(crate) block: String,
}

/// [`render_dependency_generic_method_mirror`], also reporting the helper
/// bindings the mirrored bodies need at the consumer's module level.
///
/// A declaration rendered here is a module item, so a caller mirroring several
/// types of one module has to dedupe the list itself.
pub(crate) fn render_dependency_generic_method_mirror_with_helpers(
    consumer: &Module,
    module: &Module,
    contents: &str,
    type_name: &str,
    generic_names: &[String],
) -> Option<RenderedGenericMethodMirror> {
    if generic_names.is_empty() {
        return None;
    }
    let mut unavailable_names = dependency_module_unavailable_names(module, consumer);
    // The struct itself does travel: the bridge renders its declaration into the
    // consumer, so a body may construct it (`return Holder { value: v }`) the
    // same way the dependency wrote it. A consumer that already declares the name
    // is a bridge conflict, reported before this runs.
    unavailable_names.remove(type_name);
    let declared_by_consumer = consumer_declared_method_names(consumer, type_name);

    let mut mirrored_methods = BTreeSet::new();
    let mut rendered_methods = Vec::new();
    let mut rendered_destructor = None;
    let mut helper_forwarders = Vec::new();
    let helper_names = BTreeSet::new();
    for item in &module.items {
        let ItemKind::Impl(impl_block) = &item.kind else {
            continue;
        };
        if !dependency_impl_block_targets_generic_type(impl_block, type_name, generic_names) {
            continue;
        }
        // S1a：普通 trait 实现的 trait 本身不必在消费方存在，所以照旧跳过；
        // `Drop` 是编译器内置 trait，两端都认识，它的泛型实现可以和固有 impl
        // 一样整块镜像——镜像过去的 `drop` 体才是消费方销毁依赖泛型值的依据。
        if let Some(trait_ty) = &impl_block.trait_ty {
            if !is_generic_drop_trait_expr(trait_ty) || rendered_destructor.is_some() {
                continue;
            }
            for method in &impl_block.methods {
                if method.name != DROP_METHOD_NAME {
                    continue;
                }
                // 析构方法在 trait impl 里按语言规则就是无 `pub` 的，
                // 所以这里放宽可见性检查。
                let Some(helper_names_used) =
                    mirror_method_helper_names(method, &unavailable_names, true)
                else {
                    continue;
                };
                let Some(bindings) = helper_bindings(
                    consumer,
                    module,
                    contents,
                    &helper_names_used,
                    &helper_names,
                ) else {
                    continue;
                };
                helper_forwarders.extend(bindings);
                rendered_destructor = Some(render_mirrored_method_source(contents, method));
            }
            continue;
        }
        for method in &impl_block.methods {
            if !mirrored_methods.insert(method.name.clone())
                || declared_by_consumer.contains(&method.name)
            {
                continue;
            }
            let Some(helper_names_used) =
                mirror_method_helper_names(method, &unavailable_names, false)
            else {
                continue;
            };
            let Some(bindings) = helper_bindings(
                consumer,
                module,
                contents,
                &helper_names_used,
                &helper_names,
            ) else {
                continue;
            };
            helper_forwarders.extend(bindings);
            let rendered = render_mirrored_method_source(contents, method);
            rendered_methods.push(rendered);
        }
    }
    if rendered_methods.is_empty() && rendered_destructor.is_none() {
        return None;
    }

    let generics = format!("[{}]", generic_names.join(", "));
    let receiver = format!("{type_name}{generics}");
    let mut rendered_blocks = Vec::new();
    if !rendered_methods.is_empty() {
        let mut rendered = format!("impl{generics} {receiver} {{\n");
        for method in rendered_methods {
            rendered.push_str(&method);
            rendered.push('\n');
        }
        rendered.push('}');
        rendered_blocks.push(rendered);
    }
    // S1a：析构实现单独成块。镜像过来的是依赖包自己编译过的 `drop` 体，
    // 消费方的单态化按自己的实例降低它，因此不需要新的运行时符号，
    // 也不改 `.qi` 版本。
    if let Some(destructor) = rendered_destructor {
        let mut rendered = format!("impl{generics} Drop for {receiver} {{\n");
        rendered.push_str(&destructor);
        rendered.push('\n');
        rendered.push('}');
        rendered_blocks.push(rendered);
    }
    Some(RenderedGenericMethodMirror {
        helper_forwarders,
        mirrored_methods,
        block: rendered_blocks.join("\n\n"),
    })
}

/// Binds each bare name a mirrored body calls to its package's export symbol.
///
/// A mirrored body is copied as source, so a call it writes to one of the
/// dependency package's own concrete functions names nothing in the consumer.
/// The dependency library does export `__ql_bridge_<module>_<symbol>` for
/// each of its `pub` non-generic functions, and the consumer links the
/// reference closure, so declaring that symbol plus a `const` alias under the
/// body's own name makes the call resolve while the single definition stays in
/// the dependency. This is what lets a generic body that allocates (`Vec`'s
/// `push` calls `vec_alloc`) cross the boundary at all.
///
/// `None` when any name cannot be served that way: a generic or `extern "c"`
/// dependency function has no such export, and a name bound to a non-function
/// item is not a call the consumer could complete.
fn helper_bindings(
    consumer: &Module,
    module: &Module,
    contents: &str,
    helper_names_used: &BTreeSet<String>,
    already_bound: &BTreeSet<String>,
) -> Option<Vec<String>> {
    let module_import_path = module
        .package
        .as_ref()
        .map(|package| package.path.segments.clone())
        .unwrap_or_default();
    let mut bindings = Vec::new();
    for name in helper_names_used {
        if already_bound.contains(name) {
            continue;
        }
        // A name the consumer imports itself is already forwarded by the public
        // function pass, so binding it here again would declare one `const`
        // twice.
        let mut symbol_path = module_import_path.clone();
        symbol_path.push(name.clone());
        if consumer_binds_use(consumer, &symbol_path, name) {
            continue;
        }
        let function = module.items.iter().find_map(|item| match &item.kind {
            ItemKind::Function(function)
                if function.name == *name
                    && crate::dependency_bridge_names::supports_dependency_public_function_import_bridge(
                        function,
                    ) =>
            {
                Some(function)
            }
            _ => None,
        })?;
        let declaration =
            crate::dependency_bridge_names::render_imported_dependency_public_function_export_declaration(
                &module_import_path,
                function,
                contents,
            )?;
        let local_alias =
            crate::dependency_bridge_names::render_imported_dependency_public_function_local_alias(
                &module_import_path,
                function,
                contents,
                name,
            )?;
        bindings.push(format!("{declaration}\n\n{local_alias}"));
    }
    Some(bindings)
}

/// Whether an `impl` block writes exactly the struct's own generic parameters as
/// its target's arguments, i.e. the spelling a consumer can mirror.
///
/// `impl[T] Vec[T]` qualifies; `impl Vec[Int]` and `impl[U] Vec[U]` do not,
/// because their method bodies name generic parameters this module never
/// introduces into the consumer.
fn dependency_impl_block_targets_generic_type(
    impl_block: &ql_ast::ImplBlock,
    type_name: &str,
    generic_names: &[String],
) -> bool {
    let impl_generic_names = impl_block
        .generics
        .iter()
        .map(|generic| generic.name.as_str())
        .collect::<Vec<_>>();
    if impl_generic_names != generic_names.iter().map(String::as_str).collect::<Vec<_>>() {
        return false;
    }
    let TypeExprKind::Named { path, args } = &impl_block.target.kind else {
        return false;
    };
    if path.segments.last().map(String::as_str) != Some(type_name)
        || args.len() != generic_names.len()
    {
        return false;
    }
    args.iter().zip(generic_names).all(|(arg, generic_name)| {
        matches!(&arg.kind, TypeExprKind::Named { path, args }
            if args.is_empty()
                && path.segments.len() == 1
                && path.segments.first() == Some(generic_name))
    })
}

fn function_param_names(function: &FunctionDecl) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for param in &function.params {
        if let Param::Regular { name, .. } = param {
            names.insert(name.clone());
        }
    }
    names
}

fn collect_block_local_names(block: &Block, names: &mut BTreeSet<String>) {
    for statement in &block.statements {
        match &statement.kind {
            StmtKind::Let { pattern, .. } => collect_pattern_names(pattern, names),
            StmtKind::While { body, .. } | StmtKind::Loop { body } => {
                collect_block_local_names(body, names);
            }
            StmtKind::For { pattern, body, .. } => {
                collect_pattern_names(pattern, names);
                collect_block_local_names(body, names);
            }
            _ => {}
        }
    }
    if let Some(tail) = &block.tail {
        collect_expression_local_names(tail, names);
    }
}

fn collect_expression_local_names(expression: &Expr, names: &mut BTreeSet<String>) {
    match &expression.kind {
        ExprKind::Block(block) | ExprKind::Unsafe(block) => {
            collect_block_local_names(block, names);
        }
        ExprKind::If {
            then_branch,
            else_branch,
            ..
        } => {
            collect_block_local_names(then_branch, names);
            if let Some(else_branch) = else_branch {
                collect_expression_local_names(else_branch, names);
            }
        }
        ExprKind::Match { arms, .. } => {
            for arm in arms {
                collect_pattern_names(&arm.pattern, names);
                collect_expression_local_names(&arm.body, names);
            }
        }
        ExprKind::Closure { params, body, .. } => {
            for param in params {
                names.insert(param.name.clone());
            }
            collect_expression_local_names(body, names);
        }
        _ => {}
    }
}

fn collect_pattern_names(pattern: &Pattern, names: &mut BTreeSet<String>) {
    match &pattern.kind {
        PatternKind::Name(name) => {
            names.insert(name.clone());
        }
        PatternKind::Tuple(items) | PatternKind::Array(items) => {
            for item in items {
                collect_pattern_names(item, names);
            }
        }
        PatternKind::TupleStruct { items, .. } => {
            for item in items {
                collect_pattern_names(item, names);
            }
        }
        PatternKind::Struct { fields, .. } => {
            for field in fields {
                if let Some(pattern) = &field.pattern {
                    collect_pattern_names(pattern, names);
                } else {
                    names.insert(field.name.clone());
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
                collect_pattern_names(alternative, names);
            }
        }
    }
}

/// The unavailable names a method body calls, when every one of them is a plain
/// function call the consumer can bind to its package's export symbol.
///
/// `Some(names)` means the body resolves in the consumer once those names are
/// bound (see [`helper_bindings`]); `None` means it names something no binding
/// can serve, so the method cannot be mirrored.
///
/// A name used as a call target is the servable case: a caller that mirrors
/// the body can declare the dependency's export symbol under that name. A name
/// used any other way (a value, a type, a struct literal) has no such export
/// to point at.
fn mirror_method_helper_names(
    method: &FunctionDecl,
    unavailable_names: &BTreeSet<String>,
    allow_private: bool,
) -> Option<BTreeSet<String>> {
    if (!allow_private && method.visibility != Visibility::Public)
        || method.abi.is_some()
        || method.is_async
        || method.is_unsafe
        || !method.generics.is_empty()
        || !method.where_clause.is_empty()
    {
        return None;
    }
    let receiver_offset = match method.params.first() {
        Some(Param::Receiver { .. }) => 1,
        Some(Param::Regular { .. }) | None => 0,
    };
    if !method
        .params
        .iter()
        .skip(receiver_offset)
        .all(|param| matches!(param, Param::Regular { .. }))
    {
        return None;
    }
    let body = method.body.as_ref()?;

    let mut locals = function_param_names(method);
    collect_block_local_names(body, &mut locals);
    let mut check = NameAvailability {
        locals: &locals,
        unavailable_names,
        unavailable: false,
        called: BTreeSet::new(),
    };
    check.visit_block(body);
    if check.unavailable {
        return None;
    }
    Some(check.called)
}

struct NameAvailability<'a> {
    locals: &'a BTreeSet<String>,
    unavailable_names: &'a BTreeSet<String>,
    unavailable: bool,
    /// The unavailable names the body uses as a call target.
    called: BTreeSet<String>,
}

impl NameAvailability<'_> {
    fn visit_block(&mut self, block: &Block) {
        for statement in &block.statements {
            self.visit_statement(statement);
        }
        if let Some(tail) = &block.tail {
            self.visit_expression(tail);
        }
    }

    fn visit_statement(&mut self, statement: &Stmt) {
        match &statement.kind {
            StmtKind::Let { ty, value, .. } => {
                if let Some(ty) = ty {
                    self.visit_type(ty);
                }
                self.visit_expression(value);
            }
            StmtKind::Return(Some(expression)) | StmtKind::Defer(expression) => {
                self.visit_expression(expression);
            }
            StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => {}
            StmtKind::While { condition, body } => {
                self.visit_expression(condition);
                self.visit_block(body);
            }
            StmtKind::Loop { body } => self.visit_block(body),
            StmtKind::For {
                pattern,
                iterable,
                body,
                ..
            } => {
                self.visit_pattern(pattern);
                self.visit_expression(iterable);
                self.visit_block(body);
            }
            StmtKind::Expr { expr, .. } => self.visit_expression(expr),
        }
    }

    fn visit_expression(&mut self, expression: &Expr) {
        match &expression.kind {
            // S1: `go`/`scope` 暂不参与依赖桥扫描（并发 lowering 尚未实现）。
            ExprKind::Go(_) | ExprKind::Scope(_) => {}
            ExprKind::Name(name) => self.visit_name(name),
            ExprKind::Integer(_)
            | ExprKind::String { .. }
            | ExprKind::Bool(_)
            | ExprKind::NoneLiteral
            | ExprKind::RepeatArray { .. } => {}
            ExprKind::Tuple(items) | ExprKind::Array(items) => {
                for item in items {
                    self.visit_expression(item);
                }
            }
            ExprKind::Block(block) | ExprKind::Unsafe(block) => self.visit_block(block),
            ExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.visit_expression(condition);
                self.visit_block(then_branch);
                if let Some(else_branch) = else_branch {
                    self.visit_expression(else_branch);
                }
            }
            ExprKind::Match { value, arms } => {
                self.visit_expression(value);
                for arm in arms {
                    self.visit_pattern(&arm.pattern);
                    if let Some(guard) = &arm.guard {
                        self.visit_expression(guard);
                    }
                    self.visit_expression(&arm.body);
                }
            }
            ExprKind::Closure { body, .. } => self.visit_expression(body),
            ExprKind::Call { callee, args } => {
                if let ExprKind::Name(name) = &callee.kind
                    && !self.locals.contains(name)
                    && self.unavailable_names.contains(name)
                {
                    self.called.insert(name.clone());
                } else {
                    self.visit_expression(callee);
                }
                for arg in args {
                    match arg {
                        ql_ast::CallArg::Positional(value) => self.visit_expression(value),
                        ql_ast::CallArg::Named { value, .. } => self.visit_expression(value),
                    }
                }
            }
            ExprKind::Member { object, .. } => self.visit_expression(object),
            ExprKind::Bracket { target, items } => {
                self.visit_expression(target);
                for item in items {
                    self.visit_expression(item);
                }
            }
            ExprKind::StructLiteral { path, fields } => {
                if let Some(name) = path.segments.first()
                    && self.unavailable_names.contains(name)
                {
                    self.unavailable = true;
                }
                for field in fields {
                    if let Some(value) = &field.value {
                        self.visit_expression(value);
                    }
                }
            }
            ExprKind::Binary { left, right, .. } => {
                self.visit_expression(left);
                self.visit_expression(right);
            }
            ExprKind::Unary { expr, .. } | ExprKind::Question(expr) => {
                self.visit_expression(expr);
            }
            ExprKind::Cast { expr, ty } => {
                self.visit_expression(expr);
                self.visit_type(ty);
            }
            ExprKind::SizeOf { ty, .. } => self.visit_type(ty),
        }
    }

    fn visit_pattern(&mut self, pattern: &Pattern) {
        match &pattern.kind {
            PatternKind::TupleStruct { path, items } => {
                self.visit_path_name(path);
                for item in items {
                    self.visit_pattern(item);
                }
            }
            PatternKind::Struct { path, fields, .. } => {
                self.visit_path_name(path);
                for field in fields {
                    if let Some(pattern) = &field.pattern {
                        self.visit_pattern(pattern);
                    }
                }
            }
            PatternKind::Path(path) => self.visit_path_name(path),
            PatternKind::Tuple(items) | PatternKind::Array(items) => {
                for item in items {
                    self.visit_pattern(item);
                }
            }
            _ => {}
        }
    }

    fn visit_path_name(&mut self, path: &ql_ast::Path) {
        if let Some(name) = path.segments.first() {
            self.visit_name(name);
        }
    }

    fn visit_type(&mut self, ty: &TypeExpr) {
        match &ty.kind {
            TypeExprKind::Pointer { inner, .. } => self.visit_type(inner),
            TypeExprKind::Array { element, .. } => self.visit_type(element),
            TypeExprKind::Named { path, args } => {
                self.visit_path_name(path);
                for arg in args {
                    self.visit_type(arg);
                }
            }
            TypeExprKind::Tuple(items) => {
                for item in items {
                    self.visit_type(item);
                }
            }
            TypeExprKind::Callable { params, ret } => {
                for param in params {
                    self.visit_type(param);
                }
                self.visit_type(ret);
            }
        }
    }

    fn visit_name(&mut self, name: &str) {
        if name == "self" || self.locals.contains(name) {
            return;
        }
        if self.unavailable_names.contains(name) {
            self.unavailable = true;
        }
    }
}

/// The method names the consumer's own module already declares for the type.
///
/// A consumer may write its own `impl[T] Vec[T]` for a bridged generic type.
/// Duplicating one of its methods would redeclare the member, so a method the
/// consumer spelled itself keeps the consumer's definition.
fn consumer_declared_method_names(consumer: &Module, type_name: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for item in &consumer.items {
        let methods = match &item.kind {
            ItemKind::Impl(impl_block)
                if dependency_type_expr_targets_struct(&impl_block.target, type_name) =>
            {
                &impl_block.methods
            }
            ItemKind::Extend(extend_block)
                if dependency_type_expr_targets_struct(&extend_block.target, type_name) =>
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

fn dependency_type_expr_targets_struct(ty: &TypeExpr, type_name: &str) -> bool {
    match &ty.kind {
        TypeExprKind::Named { path, .. } => {
            path.segments.last().map(String::as_str) == Some(type_name)
        }
        _ => false,
    }
}

/// S1a：`trait_ty` 是否就是编译器内置的 `Drop`（单段路径、无类型实参）。
///
/// 镜像只认这一种 trait 实现；其它 trait 的实现仍然跳过，因为 trait 本身
/// 不一定在消费方存在，而 `Drop` 由编译器定义，两端天然一致。
fn is_generic_drop_trait_expr(trait_ty: &TypeExpr) -> bool {
    match &trait_ty.kind {
        TypeExprKind::Named { path, args } => {
            args.is_empty() && path.segments.len() == 1 && path.segments[0] == "Drop"
        }
        _ => false,
    }
}

/// The names a mirrored method body cannot fall back on in the consumer.
///
/// These are the dependency module's own top-level declarations plus every name
/// its `use` declarations bind: the bridge forwards a struct declaration and a
/// bridged signature, never the module the body was written inside.
///
/// An import is the one exception. `use std.memory.alloc_bytes as alloc_bytes`
/// names a path both packages can reach, so a consumer that binds the same name
/// to the same path resolves the mirrored body's call exactly as the dependency
/// did. Keeping such a name unavailable would skip every method that allocates,
/// which is most of them, for a reason the consumer does not share.
fn dependency_module_unavailable_names(module: &Module, consumer: &Module) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for item in &module.items {
        match &item.kind {
            ItemKind::Function(function) => names.insert(function.name.clone()),
            ItemKind::Const(global) | ItemKind::Static(global) => names.insert(global.name.clone()),
            ItemKind::Struct(struct_decl) => names.insert(struct_decl.name.clone()),
            ItemKind::Enum(enum_decl) => names.insert(enum_decl.name.clone()),
            ItemKind::Trait(trait_decl) => names.insert(trait_decl.name.clone()),
            ItemKind::TypeAlias(alias) => names.insert(alias.name.clone()),
            ItemKind::Impl(_) | ItemKind::Extend(_) | ItemKind::ExternBlock(_) => false,
        };
    }
    for use_decl in &module.uses {
        if let Some(group) = &use_decl.group {
            for item in group {
                let bound = item.alias.clone().unwrap_or_else(|| item.name.clone());
                let mut path = use_decl.prefix.segments.clone();
                path.push(item.name.clone());
                if !consumer_binds_use(consumer, &path, &bound) {
                    names.insert(bound);
                }
            }
            continue;
        }
        let Some(last) = use_decl.prefix.segments.last() else {
            continue;
        };
        let bound = use_decl.alias.clone().unwrap_or_else(|| last.clone());
        if !consumer_binds_use(consumer, &use_decl.prefix.segments, &bound) {
            names.insert(bound);
        }
    }
    names
}

/// Whether `consumer` binds `bound` to `path` with a `use` of its own, which
/// is what lets a mirrored body keep the call it wrote.
fn consumer_binds_use(consumer: &Module, path: &[String], bound: &str) -> bool {
    for use_decl in &consumer.uses {
        if let Some(group) = &use_decl.group {
            for item in group {
                let item_bound = item.alias.clone().unwrap_or_else(|| item.name.clone());
                let mut item_path = use_decl.prefix.segments.clone();
                item_path.push(item.name.clone());
                if item_bound == bound && item_path == path {
                    return true;
                }
            }
            continue;
        }
        let Some(last) = use_decl.prefix.segments.last() else {
            continue;
        };
        let use_bound = use_decl.alias.clone().unwrap_or_else(|| last.clone());
        if use_bound == bound && use_decl.prefix.segments == path {
            return true;
        }
    }
    false
}

/// Renders one mirrored method at the indentation an `impl` body wants.
///
/// `FunctionDecl::span` starts at the `fn` keyword, so the visibility has to be
/// written back. The remaining lines keep the dependency's own indentation,
/// re-based on the `fn` keyword's column and then indented one level.
fn render_mirrored_method_source(contents: &str, method: &FunctionDecl) -> String {
    let source = crate::dependency_bridge_names::span_text(contents, method.span);
    let source = source.trim();
    let base_column = method_source_indent_column(contents, method);
    let mut rendered = String::from("    ");
    rendered.push_str(
        crate::dependency_bridge_names::render_dependency_bridge_visibility_prefix(
            &method.visibility,
        ),
    );
    let mut lines = source.lines();
    if let Some(first) = lines.next() {
        rendered.push_str(first.trim_end());
    }
    for line in lines {
        rendered.push('\n');
        if line.trim().is_empty() {
            continue;
        }
        let stripped = line
            .strip_prefix(&" ".repeat(base_column))
            .unwrap_or_else(|| line.trim_start());
        rendered.push_str("    ");
        rendered.push_str(stripped.trim_end());
    }
    rendered
}

/// The column the dependency wrote a method's `fn` keyword at.
fn method_source_indent_column(contents: &str, method: &FunctionDecl) -> usize {
    let before = contents.get(..method.span.start).unwrap_or_default();
    let line_start = before.rfind('\n').map_or(0, |index| index + 1);
    before
        .get(line_start..)
        .map_or(0, |indent| indent.chars().take_while(|c| *c == ' ').count())
}

/// Renders the module-level forwarder a bare-name import of a generic
/// dependency type's associated function needs.
///
/// `use dep.Box2.make as make` binds the local name `make` to a dependency
/// symbol. For a non-generic associated function the plain method pass binds
/// that name to the exported symbol as a `const` alias, but a generic one has no
/// single instantiation to alias: `make` is generic over the type's parameters,
/// and every call site picks its own. The consumer can declare its own generic
/// free function -- its monomorphization lowers the body once per instantiation
/// it calls -- so the bridge renders a thin wrapper that forwards to the
/// mirrored associated function. That is what turns `make(41)` and
/// `ok(42, "e")` into resolvable local calls.
///
/// `None` for a receiver-bearing member (never a local callable), for a method
/// with its own generic parameters (the mirror does not copy those, so there is
/// nothing to forward to), and for a signature whose parameters are not plain
/// value parameters.
pub(crate) fn render_dependency_generic_associated_function_forwarder(
    contents: &str,
    type_name: &str,
    generic_names: &[String],
    method: &FunctionDecl,
    local_name: &str,
) -> Option<String> {
    if crate::dependency_bridge_names::dependency_bridge_method_takes_receiver(method)
        || !method.generics.is_empty()
    {
        return None;
    }
    let mut params = Vec::new();
    let mut args = Vec::new();
    for param in &method.params {
        let Param::Regular { name, ty, .. } = param else {
            return None;
        };
        params.push(format!(
            "{name}: {}",
            crate::dependency_bridge_names::span_text(contents, ty.span).trim()
        ));
        args.push(name.clone());
    }
    let return_suffix = match &method.return_type {
        Some(ty) => format!(
            " -> {}",
            crate::dependency_bridge_names::span_text(contents, ty.span).trim()
        ),
        None => format!(
            " -> {}",
            crate::dependency_bridge_names::IMPLICIT_RETURN_TYPE
        ),
    };
    let generics = if generic_names.is_empty() {
        String::new()
    } else {
        format!("[{}]", generic_names.join(", "))
    };
    Some(format!(
        "fn {local_name}{generics}({}){return_suffix} {{\n    return {type_name}.{}({});\n}}",
        params.join(", "),
        method.name,
        args.join(", ")
    ))
}
#[cfg(test)]
#[path = "dependency_bridge_generic_method_forwarders_tests.rs"]
mod tests;
