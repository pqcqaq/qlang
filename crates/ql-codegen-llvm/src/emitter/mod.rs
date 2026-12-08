//! `ModuleEmitter`: whole-module discovery, signature collection, and IR assembly.

mod closures;

use crate::error::CodegenError;
use crate::legacy_hooks::{RuntimeHook, RuntimeHookSignature};
use ql_ast::{BinaryOp, UnaryOp, Visibility};
use ql_diagnostics::{Diagnostic, Label};
use ql_hir::{self as hir};
use ql_hir::{FunctionRef, ItemId, ItemKind, Param, PatternKind};
use ql_mir::{self as mir};
use ql_mir::{Constant, LocalOrigin, Operand, Place, Rvalue, StatementKind, TerminatorKind};
use ql_resolve::{BuiltinType, TypeResolution};
use ql_span::Span;
use ql_typeck::{MethodTarget, Ty, TyArrayLen, lower_type, structurally_comparable};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::fmt::Write;

use crate::abi::{
    align_to, const_or_static_item_integer_literal, const_or_static_item_type,
    for_await_index_slot_name, for_await_len_slot_name, llvm_string_aggregate_ty,
    llvm_string_literal_bytes, lower_llvm_type, scalar_abi_layout, string_loadable_abi_layout,
};
use crate::analysis::{
    GuardScalarKind, callable_elided_block_tail_expr, const_expr_sync_function_ref,
    const_or_static_callable_closure_target, const_or_static_callable_function_ref,
    guard_call_arg_expr, guard_direct_callee_function, guard_expr_place_with_ty,
    guard_literal_source_expr, guard_method_callee, guard_scalar_kind_for_ty,
    local_item_for_import_path, local_item_for_value_resolution, ordered_guard_call_args,
    ordered_guard_call_args_with_params, pattern_kind, pattern_literal_bool, pattern_literal_int,
    pattern_literal_string, resolved_enum_variant_index_for_pattern,
    runtime_task_backed_item_value, runtime_task_iterable_item_value,
    supported_cleanup_bool_match_pattern, supported_cleanup_integer_match_pattern,
    supported_cleanup_string_match_pattern, task_backed_item_root_expr,
    task_iterable_item_root_expr,
};
use crate::api::{CodegenInput, CodegenMode};
use crate::layout::{
    AsyncFrameField, AsyncFrameLayout, AsyncTaskHandleInfo, AsyncTaskResultLayout, EnumLowering,
    EnumPayloadStorageLowering, EnumVariantFieldLowering, EnumVariantLowering, FunctionBodyStyle,
    FunctionSignature, LoadableAbiLayout, ParamSignature, PreparedFunction, ResolvedProjectionStep,
    SignatureTable, StringLiteralKey, StructFieldLowering, TypeInferenceContext,
    callable_ty_from_signature, cleanup_call_result_ty,
};
use crate::literals::{check_integer_literals, static_global_init_text};
use crate::naming::{
    backend_value_compatible, backend_value_is_bool, both_raw_pointers, dedupe_diagnostics,
    for_iterable_slot_name, function_body_owner, function_sort_key, is_comparable_ty,
    is_integer_ty, is_numeric_ty, is_pointer_equality, is_pointer_ty, is_void_ty,
    library_function_refs, llvm_slot_name, llvm_symbol_name, lowered_param_index,
    receiver_param_type, sanitize_symbol, transparent_backend_value_ty, unsupported, void_ty,
};
use crate::platform::PlatformSpec;
use crate::renderer::FunctionRenderer;
use crate::shapes::{
    SupportedForLoopIterableKind, SupportedForLoopIterableRoot, cleanup_for_iterable_shape,
    known_array_len,
};

thread_local! {
    // Aggregate types whose layout is being unfolded on this thread.
    //
    // `lower_llvm_type`, `loadable_abi_layout` and `enum_lowering` build a value
    // out of their subterms, so they cannot prune a cycle by returning early the
    // way a `bool` walker can; without this a by-value cycle that `ql check`
    // lets through would unfold until the stack runs out. The layout functions are
    // reached through `&self` from many call sites, so the set lives beside the
    // call stack rather than in the emitter.
    static TYPE_UNFOLDING: std::cell::RefCell<Vec<(ItemId, Vec<Ty>)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Marks one aggregate as being unfolded for as long as it lives. Dropping it
/// removes the aggregate again, so sibling fields may name the same type.
struct TypeUnfoldingGuard {
    key: (ItemId, Vec<Ty>),
}

impl TypeUnfoldingGuard {
    /// `None` when the same aggregate is already being unfolded further up.
    fn enter(item_id: ItemId, args: &[Ty]) -> Option<Self> {
        let key = (item_id, args.to_vec());
        let entered = TYPE_UNFOLDING.with(|unfolding| {
            let mut unfolding = unfolding.borrow_mut();
            if unfolding.contains(&key) {
                return false;
            }
            unfolding.push(key.clone());
            true
        });
        entered.then_some(Self { key })
    }
}

impl Drop for TypeUnfoldingGuard {
    fn drop(&mut self) {
        TYPE_UNFOLDING.with(|unfolding| {
            let mut unfolding = unfolding.borrow_mut();
            if let Some(index) = unfolding.iter().position(|key| *key == self.key) {
                unfolding.remove(index);
            }
        });
    }
}

/// `go`/`scope` 降级放进模块的补充内容。
///
/// 渲染阶段只拿得到 `&ModuleEmitter`，所以 thunk 与 qlrt 声明先登记在这里，
/// 由 `render_module` 在函数体全部渲染完之后统一拼接。
#[derive(Default)]
pub(crate) struct ConcurrencySupport {
    /// 实际用到的 `qlrt_*` 入口，按名字排序后输出 declare。
    symbols: BTreeSet<&'static str>,
    /// thunk 键 -> (符号名, 函数定义文本)。
    thunks: BTreeMap<String, (String, String)>,
    /// 已经分配过的 thunk 符号名，避免不同键撞名。
    used_thunk_names: BTreeSet<String>,
}

impl ConcurrencySupport {
    fn thunk_name(&mut self, hint: &str) -> String {
        let base = format!("__go_thunk_{}", sanitize_llvm_identifier(hint));
        if self.used_thunk_names.insert(base.clone()) {
            return base;
        }
        let mut suffix = 1u32;
        loop {
            let candidate = format!("{base}_{suffix}");
            if self.used_thunk_names.insert(candidate.clone()) {
                return candidate;
            }
            suffix += 1;
        }
    }
}

/// 把 callee 的 LLVM 符号改写成可以拼进 thunk 名字的标识符。
fn sanitize_llvm_identifier(name: &str) -> String {
    let mut sanitized = String::with_capacity(name.len());
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            sanitized.push(ch);
        } else {
            sanitized.push('_');
        }
    }
    sanitized
}

/// 运行时入口的 LLVM 声明。
///
/// 这些符号由 ql-runtime 的 staticlib 提供；新 golden 只应出现 declare，
/// 不允许把旧 async 的内联运行时定义带进来。
///
/// `usize` 类参数的宽度按平台取（[`PlatformSpec::abi_word_ty`]）：ABI v1.3 把
/// 它们固定成 u64，所以宿主与 32 位裸机都声明 i64，运行时负责把 `usize` 抬宽；
/// 这样 codegen 不需要在任何目标上插 trunc/zext，调用点的值语义保持不变。
pub(crate) fn qlrt_declaration(symbol: &'static str, platform: &PlatformSpec) -> String {
    let word = platform.abi_word_ty();
    match symbol {
        "qlrt_task_spawn" => {
            format!("declare ptr @qlrt_task_spawn(ptr, ptr, {word}, {word}, {word})")
        }
        "qlrt_scope_spawn" => {
            format!("declare ptr @qlrt_scope_spawn(ptr, ptr, {word}, {word}, {word})")
        }
        "qlrt_task_join" => "declare ptr @qlrt_task_join(ptr)".to_owned(),
        "qlrt_task_free" => "declare void @qlrt_task_free(ptr)".to_owned(),
        "qlrt_task_try_join" => "declare i1 @qlrt_task_try_join(ptr)".to_owned(),
        "qlrt_task_detach" => "declare void @qlrt_task_detach(ptr)".to_owned(),
        "qlrt_task_cancel" => "declare void @qlrt_task_cancel(ptr)".to_owned(),
        "qlrt_task_cancelled" => "declare i1 @qlrt_task_cancelled(ptr)".to_owned(),
        "qlrt_scope_enter" => "declare ptr @qlrt_scope_enter()".to_owned(),
        "qlrt_scope_exit" => "declare void @qlrt_scope_exit(ptr)".to_owned(),
        _ => String::new(),
    }
}

/// nursery 句柄在函数入口占用的栈槽名。
pub(crate) fn ql_scope_slot_name(scope: mir::ScopeId) -> String {
    format!("%ql_go_scope_s{}", scope.index())
}

/// 函数体里出现过的 nursery 进入点，按首次出现顺序去重。
pub(crate) fn concurrency_scope_enter_ids(body: &mir::MirBody) -> Vec<mir::ScopeId> {
    let mut scopes = Vec::new();
    for block_id in body.block_ids() {
        for statement_id in &body.block(block_id).statements {
            if let StatementKind::ScopeEnter { scope } = body.statement(*statement_id).kind
                && !scopes.contains(&scope)
            {
                scopes.push(scope);
            }
        }
    }
    scopes
}

pub(crate) struct ModuleEmitter<'a> {
    pub(crate) input: CodegenInput<'a>,
    pub(crate) signatures: SignatureTable,
    /// Instantiations of every generic `impl`/`extend` block, by block item.
    ///
    /// A method of such a block lowers once per entry here; a block with no
    /// concrete instantiation is not emitted at all.
    pub(crate) impl_instantiations: HashMap<hir::ItemId, Vec<crate::mono::ImplInstantiation>>,
    /// Instantiations of every generic free function, by function item.
    ///
    /// A generic function lowers once per concrete list of type arguments
    /// its call sites pinned down; a function nothing calls concretely has
    /// no entry and is not emitted, the same rule a generic struct follows.
    pub(crate) function_instantiations: HashMap<hir::ItemId, Vec<crate::mono::ImplInstantiation>>,
    pub(crate) const_closure_llvm_names: HashMap<hir::ExprId, String>,
    pub(crate) string_literal_llvm_names: HashMap<StringLiteralKey, String>,
    /// Diagnostics raised while rendering, where the renderer cannot fail.
    ///
    /// Rendering runs after every check that can reject a body, so a problem
    /// found there is a backend bug; it is reported against the span instead of
    /// crashing the compiler.
    renderer_diagnostics: RefCell<Vec<Diagnostic>>,
    /// `go`/`scope` 降级按需登记的 thunk 与运行时声明。
    concurrency: RefCell<ConcurrencySupport>,
    /// P2a：env-first callable thunk（键 = thunk 符号名，值 = 函数定义文本）。
    ///
    /// 闭包体与具名函数作为一等值被调用时都需要一个 env-first 适配器；
    /// thunk 名由目标符号派生，所以同一个目标只会生成一次。
    callable_thunks: RefCell<BTreeMap<String, String>>,
}

impl<'a> ModuleEmitter<'a> {
    pub(crate) fn new(input: CodegenInput<'a>) -> Self {
        Self {
            input,
            signatures: SignatureTable::new(),
            impl_instantiations: HashMap::new(),
            function_instantiations: HashMap::new(),
            const_closure_llvm_names: HashMap::new(),
            string_literal_llvm_names: HashMap::new(),
            renderer_diagnostics: RefCell::new(Vec::new()),
            concurrency: RefCell::new(ConcurrencySupport::default()),
            callable_thunks: RefCell::new(BTreeMap::new()),
        }
    }

    /// 登记一个 env-first callable thunk；同名只保留第一份定义。
    pub(crate) fn register_callable_thunk(&self, name: &str, definition: String) {
        self.callable_thunks
            .borrow_mut()
            .entry(name.to_owned())
            .or_insert(definition);
    }

    /// 这个符号的 env-first callable thunk 是否已经生成。
    pub(crate) fn has_callable_thunk(&self, name: &str) -> bool {
        self.callable_thunks.borrow().contains_key(name)
    }

    /// Record a diagnostic raised during rendering.
    ///
    /// `emit` returns the collected diagnostics as the module error, so a
    /// renderer that cannot lower one construct reports it and skips the
    /// construct instead of panicking.
    pub(crate) fn report_renderer_diagnostic(&self, diagnostic: Diagnostic) {
        self.renderer_diagnostics.borrow_mut().push(diagnostic);
    }

    /// 记下这次编译需要链接的运行时入口；`render_module` 统一输出声明。
    pub(crate) fn mark_qlrt_symbol(&self, symbol: &'static str) {
        self.concurrency.borrow_mut().symbols.insert(symbol);
    }

    /// 取得或生成一个 `go` thunk。
    ///
    /// `key` 由 callee 符号与实参/结果的 LLVM ABI 组成：调用点形状相同的
    /// `go` 共用一个 thunk。`build` 只在首次生成时执行。
    pub(crate) fn concurrency_thunk(
        &self,
        key: &str,
        hint: &str,
        build: impl FnOnce(&str) -> String,
    ) -> String {
        let mut concurrency = self.concurrency.borrow_mut();
        if let Some((name, _)) = concurrency.thunks.get(key) {
            return name.clone();
        }
        let name = concurrency.thunk_name(hint);
        let body = build(&name);
        concurrency
            .thunks
            .insert(key.to_owned(), (name.clone(), body));
        name
    }

    /// Symbol of one item of this module, qualified by the module identity.
    ///
    /// Every item symbol of one module goes through here (and the signature
    /// table is filled from the same function), so a definition and the calls to
    /// it always agree.
    pub(crate) fn symbol_name(&self, item_id: hir::ItemId, name: &str) -> String {
        llvm_symbol_name(self.input.module_name, item_id, name)
    }

    pub(crate) fn emit(mut self) -> Result<String, CodegenError> {
        // Reachability asks which destructor a droppable local resolves to, and
        // for a generic body that answer depends on the instantiation mono
        // discovered, so the instantiations have to exist before the walk.
        self.impl_instantiations = crate::mono::block_instantiations(&self.input);
        self.function_instantiations =
            crate::mono::function_instantiations(&self.input, &self.impl_instantiations);
        let (entry, reachable) = match self.input.mode {
            CodegenMode::Program => {
                let entry = self.find_entry_function()?;
                (Some(entry), self.collect_reachable_functions(vec![entry]))
            }
            CodegenMode::Library => (None, self.collect_library_functions()),
        };
        let mut diagnostics = Vec::new();

        // A literal no integer type can hold would otherwise be written into IR as its
        // source text and reinterpreted by the assembler.
        diagnostics.append(&mut check_integer_literals(self.input.hir));

        // 单包 trait 的 bound 调用在 MIR 里是 `TraitMethod`；泛型体只 lower
        // 一次，所以可达集里先出现的是符号化模板。在逐实例化构建签名时顺带
        // 把该 body 里的 bound 调用解析成具体方法（RFC §5），把解析出的方法
        // 追加进可达集，让它和普通方法一样被签名、prepared、渲染。这里用
        // 下标循环：解析出的方法在循环中途才进入可达集。
        let mut reachable = reachable;
        let mut reachable_set: HashSet<FunctionRef> = reachable.iter().copied().collect();
        let mut resolved_trait_methods: HashSet<FunctionRef> = HashSet::new();
        let mut unresolved_trait_methods: Vec<FunctionRef> = Vec::new();
        let mut processed = 0;
        while processed < reachable.len() {
            let function_ref = reachable[processed];
            processed += 1;
            // trait 方法自身没有 body：它是否可达完全由调用点解析决定，解析
            // 成功时可达集里只保留具体方法，trait 引用本身不进签名表。
            if matches!(function_ref, FunctionRef::TraitMethod { .. }) {
                continue;
            }
            let instantiations = match &function_ref {
                FunctionRef::Item(item) => self
                    .function_instantiations
                    .get(item)
                    .cloned()
                    .unwrap_or_default(),
                FunctionRef::ImplMethod { item, .. } | FunctionRef::ExtendMethod { item, .. } => {
                    self.impl_instantiations
                        .get(item)
                        .cloned()
                        .unwrap_or_default()
                }
                _ => Vec::new(),
            };
            // A method of a generic `impl`/`extend` block exists only as one body
            // per instantiation of the block, so a block this module never
            // instantiates contributes no body at all. Its methods are still in the
            // library root set (`library_function_refs` walks every item that has a
            // body), but emitting them as a template would ask the backend to lower
            // the block's type parameters. A consumer that imports the dependency
            // mirrors the block and instantiates it on its own side, which is where
            // the body is emitted.
            if instantiations.is_empty()
                && matches!(
                    &function_ref,
                    FunctionRef::ImplMethod { item, .. } | FunctionRef::ExtendMethod { item, .. }
                        if self.block_is_generic(*item)
                )
            {
                continue;
            }
            let instantiations = if instantiations.is_empty() {
                vec![None]
            } else {
                instantiations.into_iter().map(Some).collect()
            };
            let is_entry = entry == Some(function_ref);
            for instantiation in instantiations {
                match self.build_signature(function_ref, is_entry, instantiation.as_ref()) {
                    Ok(signature) => {
                        if signature.body_style == FunctionBodyStyle::Definition
                            && let Some(body) = self
                                .input
                                .mir
                                .body_for_owner(function_body_owner(function_ref))
                        {
                            let mut resolved = Vec::new();
                            self.resolve_bound_calls_in_body(
                                body,
                                &signature,
                                &mut resolved_trait_methods,
                                &mut resolved,
                                &mut unresolved_trait_methods,
                            );
                            for function in resolved {
                                for reached in self.collect_reachable_functions(vec![function]) {
                                    if reachable_set.insert(reached) {
                                        reachable.push(reached);
                                    }
                                }
                            }
                        }
                        self.signatures.insert(signature);
                    }
                    Err(mut errors) => diagnostics.append(&mut errors),
                }
            }
        }

        // 没能解析成具体方法的 bound 调用仍按既有诊断报错（例如泛型 impl
        // 块没有实例化、receiver 类型推断不出具体类型），保持负例诊断稳定。
        let mut unresolved_trait_methods: Vec<FunctionRef> = unresolved_trait_methods
            .into_iter()
            .chain(reachable.iter().copied().filter(|function_ref| {
                matches!(function_ref, FunctionRef::TraitMethod { .. })
                    && !resolved_trait_methods.contains(function_ref)
            }))
            .collect();
        unresolved_trait_methods.sort_by_key(|function_ref| function_sort_key(*function_ref));
        unresolved_trait_methods.dedup();
        for function_ref in unresolved_trait_methods {
            match self.build_signature(function_ref, entry == Some(function_ref), None) {
                Ok(_) => {}
                Err(mut errors) => diagnostics.append(&mut errors),
            }
        }

        if !diagnostics.is_empty() {
            return Err(CodegenError::new(dedupe_diagnostics(diagnostics)));
        }

        // A destructor the drop glue may name has to have a signature before the
        // renderer reaches it: rendering is not fallible, so a destructor that is
        // reachable but unlowered would surface as a panic instead of a
        // diagnostic. Reaching here with a gap means the reachable set and the
        // drop glue disagree, which is a backend bug — but it is reported, not
        // crashed on.
        diagnostics.append(&mut self.check_drop_glue_signatures(&reachable));

        let mut prepared = Vec::new();
        for function_ref in &reachable {
            let signatures = self.signatures.of(*function_ref).to_vec();
            for signature in signatures {
                if signature.body_style != FunctionBodyStyle::Definition {
                    continue;
                }

                match self.prepare_function(signature) {
                    Ok(function) => prepared.push(function),
                    Err(mut errors) => diagnostics.append(&mut errors),
                }
            }
        }

        if !diagnostics.is_empty() {
            return Err(CodegenError::new(dedupe_diagnostics(diagnostics)));
        }

        let mut prepared_closures = Vec::new();
        for function in &prepared {
            self.collect_prepared_closures(
                function.signature.function_ref,
                &function.signature.llvm_name,
                function,
                &mut prepared_closures,
                &mut diagnostics,
            );
        }

        let mut const_closure_targets = VecDeque::new();
        let mut seen_const_closures = HashSet::new();
        for function in &prepared {
            self.collect_const_closure_targets_in_body(
                &function.body,
                &mut const_closure_targets,
                &mut seen_const_closures,
            );
        }
        for closure in &prepared_closures {
            self.collect_const_closure_targets_in_body(
                &closure.body,
                &mut const_closure_targets,
                &mut seen_const_closures,
            );
        }

        while let Some((item_id, closure_expr)) = const_closure_targets.pop_front() {
            match self.prepare_const_closure(item_id, closure_expr) {
                Ok(prepared_const_closure) => {
                    self.const_closure_llvm_names.insert(
                        closure_expr,
                        prepared_const_closure.signature.llvm_name.clone(),
                    );

                    let previous_len = prepared_closures.len();
                    self.collect_prepared_closures(
                        FunctionRef::Item(item_id),
                        &prepared_const_closure.signature.llvm_name,
                        &prepared_const_closure,
                        &mut prepared_closures,
                        &mut diagnostics,
                    );
                    self.collect_const_closure_targets_in_body(
                        &prepared_const_closure.body,
                        &mut const_closure_targets,
                        &mut seen_const_closures,
                    );
                    for closure in &prepared_closures[previous_len..] {
                        self.collect_const_closure_targets_in_body(
                            &closure.body,
                            &mut const_closure_targets,
                            &mut seen_const_closures,
                        );
                    }
                    prepared_closures.push(prepared_const_closure);
                }
                Err(mut errors) => diagnostics.append(&mut errors),
            }
        }

        if !diagnostics.is_empty() {
            return Err(CodegenError::new(dedupe_diagnostics(diagnostics)));
        }

        self.string_literal_llvm_names = self.collect_string_literal_llvm_names();

        let module = self.render_module(&reachable, &prepared, &prepared_closures, entry);
        let renderer_diagnostics = self.renderer_diagnostics.take();
        if !renderer_diagnostics.is_empty() {
            return Err(CodegenError::new(dedupe_diagnostics(renderer_diagnostics)));
        }
        Ok(module)
    }

    /// The instantiation a call refers to.
    ///
    /// A callee with one signature is never ambiguous, so the common call pays
    /// nothing. When it has several, the call itself says which one it is:
    /// the type arguments it pinned down (a generic free function, whose
    /// instantiations differ by nothing else) or the receiver's type (a
    /// method of a generic block). A call has no receiver when it names an
    /// associated function (`Slot.make(40)`) or goes through a path
    /// (`Pair.make`), and then the type expected of the call's result is the
    /// fallback: one instantiation's return type is what that position wants.
    pub(crate) fn signature_for_call(
        &self,
        function: &FunctionRef,
        type_arguments: &[Ty],
        length_arguments: &[TyArrayLen],
        receiver_ty: impl FnOnce() -> Option<Ty>,
        expected_ty: Option<&Ty>,
    ) -> Option<&FunctionSignature> {
        match self.signatures.of(*function) {
            [] => None,
            [only] => Some(only),
            candidates => {
                // 数组长度实参也要一起匹配：`f[Int, 3]` 和 `f[Int, 4]` 的类型
                // 实参相同、只有长度不同，光看类型实参会挑错实例。
                if (!type_arguments.is_empty() || !length_arguments.is_empty())
                    && let Some(signature) = candidates.iter().find(|signature| {
                        signature.impl_args == type_arguments
                            && signature.length_args == length_arguments
                    })
                {
                    return Some(signature);
                }
                if let Some(receiver_ty) = receiver_ty()
                    && let Some(signature) = candidates.iter().find(|signature| {
                        signature
                            .receiver_ty
                            .as_ref()
                            .is_some_and(|ty| ty == &receiver_ty)
                    })
                {
                    return Some(signature);
                }
                let expected_ty = expected_ty?;
                candidates
                    .iter()
                    .find(|signature| &signature.return_ty == expected_ty)
            }
        }
    }

    fn collect_string_literal_llvm_names(&self) -> HashMap<StringLiteralKey, String> {
        let mut literals = HashMap::new();
        let mut next_index = 0usize;

        for &item_id in &self.input.hir.items {
            self.collect_string_literals_in_item(item_id, &mut literals, &mut next_index);
        }

        literals
    }

    fn collect_string_literals_in_item(
        &self,
        item_id: ItemId,
        literals: &mut HashMap<StringLiteralKey, String>,
        next_index: &mut usize,
    ) {
        match &self.input.hir.item(item_id).kind {
            ItemKind::Function(function) => {
                self.collect_string_literals_in_function(function, literals, next_index);
            }
            ItemKind::Const(global) | ItemKind::Static(global) => {
                self.collect_string_literals_in_expr(global.value, literals, next_index);
            }
            ItemKind::Struct(struct_decl) => {
                for field in &struct_decl.fields {
                    if let Some(default) = field.default {
                        self.collect_string_literals_in_expr(default, literals, next_index);
                    }
                }
            }
            ItemKind::Enum(enum_decl) => {
                for variant in &enum_decl.variants {
                    let hir::VariantFields::Struct(fields) = &variant.fields else {
                        continue;
                    };
                    for field in fields {
                        if let Some(default) = field.default {
                            self.collect_string_literals_in_expr(default, literals, next_index);
                        }
                    }
                }
            }
            ItemKind::Trait(trait_decl) => {
                for method in &trait_decl.methods {
                    self.collect_string_literals_in_function(method, literals, next_index);
                }
            }
            ItemKind::Impl(impl_decl) => {
                for method in &impl_decl.methods {
                    self.collect_string_literals_in_function(method, literals, next_index);
                }
            }
            ItemKind::Extend(extend_decl) => {
                for method in &extend_decl.methods {
                    self.collect_string_literals_in_function(method, literals, next_index);
                }
            }
            ItemKind::TypeAlias(_) | ItemKind::ExternBlock(_) => {}
        }
    }

    fn collect_string_literals_in_function(
        &self,
        function: &hir::Function,
        literals: &mut HashMap<StringLiteralKey, String>,
        next_index: &mut usize,
    ) {
        let Some(body) = function.body else {
            return;
        };
        self.collect_string_literals_in_block(body, literals, next_index);
    }

    fn collect_string_literals_in_block(
        &self,
        block_id: hir::BlockId,
        literals: &mut HashMap<StringLiteralKey, String>,
        next_index: &mut usize,
    ) {
        let block = self.input.hir.block(block_id);
        for &statement_id in &block.statements {
            self.collect_string_literals_in_stmt(statement_id, literals, next_index);
        }
        if let Some(tail) = block.tail {
            self.collect_string_literals_in_expr(tail, literals, next_index);
        }
    }

    fn collect_string_literals_in_stmt(
        &self,
        statement_id: hir::StmtId,
        literals: &mut HashMap<StringLiteralKey, String>,
        next_index: &mut usize,
    ) {
        match &self.input.hir.stmt(statement_id).kind {
            hir::StmtKind::Let { value, .. } | hir::StmtKind::Defer(value) => {
                self.collect_string_literals_in_expr(*value, literals, next_index);
            }
            hir::StmtKind::Return(value) => {
                if let Some(value) = value {
                    self.collect_string_literals_in_expr(*value, literals, next_index);
                }
            }
            hir::StmtKind::While { condition, body } => {
                self.collect_string_literals_in_expr(*condition, literals, next_index);
                self.collect_string_literals_in_block(*body, literals, next_index);
            }
            hir::StmtKind::Loop { body } => {
                self.collect_string_literals_in_block(*body, literals, next_index);
            }
            hir::StmtKind::For { iterable, body, .. } => {
                self.collect_string_literals_in_expr(*iterable, literals, next_index);
                self.collect_string_literals_in_block(*body, literals, next_index);
            }
            hir::StmtKind::Expr { expr, .. } => {
                self.collect_string_literals_in_expr(*expr, literals, next_index);
            }
            hir::StmtKind::Break | hir::StmtKind::Continue => {}
        }
    }

    fn collect_string_literals_in_expr(
        &self,
        expr_id: hir::ExprId,
        literals: &mut HashMap<StringLiteralKey, String>,
        next_index: &mut usize,
    ) {
        match &self.input.hir.expr(expr_id).kind {
            hir::ExprKind::String { value, .. } => {
                let key = StringLiteralKey {
                    value: value.clone(),
                };
                literals.entry(key).or_insert_with(|| {
                    let llvm_name = format!("ql_str_{}", *next_index);
                    *next_index += 1;
                    llvm_name
                });
            }
            hir::ExprKind::Tuple(items) | hir::ExprKind::Array(items) => {
                for &item in items {
                    self.collect_string_literals_in_expr(item, literals, next_index);
                }
            }
            hir::ExprKind::RepeatArray { value, .. } => {
                self.collect_string_literals_in_expr(*value, literals, next_index);
            }
            hir::ExprKind::Block(block_id) | hir::ExprKind::Unsafe(block_id) => {
                self.collect_string_literals_in_block(*block_id, literals, next_index);
            }
            // S1 并发节点：typeck 在 codegen 之前就会拒绝，这里仍按调用/块收集字面量。
            hir::ExprKind::Go(call) => {
                self.collect_string_literals_in_expr(*call, literals, next_index);
            }
            hir::ExprKind::Scope(block_id) => {
                self.collect_string_literals_in_block(*block_id, literals, next_index);
            }
            hir::ExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.collect_string_literals_in_expr(*condition, literals, next_index);
                self.collect_string_literals_in_block(*then_branch, literals, next_index);
                if let Some(other) = else_branch {
                    self.collect_string_literals_in_expr(*other, literals, next_index);
                }
            }
            hir::ExprKind::Match { value, arms } => {
                self.collect_string_literals_in_expr(*value, literals, next_index);
                for arm in arms {
                    self.collect_string_literals_in_pattern(arm.pattern, literals, next_index);
                    if let Some(guard) = arm.guard {
                        self.collect_string_literals_in_expr(guard, literals, next_index);
                    }
                    self.collect_string_literals_in_expr(arm.body, literals, next_index);
                }
            }
            hir::ExprKind::Closure { body, .. }
            | hir::ExprKind::Question(body)
            | hir::ExprKind::Cast { expr: body, .. } => {
                self.collect_string_literals_in_expr(*body, literals, next_index);
            }
            hir::ExprKind::Call { callee, args } => {
                self.collect_string_literals_in_expr(*callee, literals, next_index);
                for arg in args {
                    match arg {
                        hir::CallArg::Positional(value) => {
                            self.collect_string_literals_in_expr(*value, literals, next_index);
                        }
                        hir::CallArg::Named { value, .. } => {
                            self.collect_string_literals_in_expr(*value, literals, next_index);
                        }
                    }
                }
            }
            hir::ExprKind::Member { object, .. } => {
                self.collect_string_literals_in_expr(*object, literals, next_index);
            }
            hir::ExprKind::Bracket { target, items } => {
                self.collect_string_literals_in_expr(*target, literals, next_index);
                for &item in items {
                    self.collect_string_literals_in_expr(item, literals, next_index);
                }
            }
            hir::ExprKind::StructLiteral { fields, .. } => {
                for field in fields {
                    self.collect_string_literals_in_expr(field.value, literals, next_index);
                }
            }
            hir::ExprKind::Binary { left, right, .. } => {
                self.collect_string_literals_in_expr(*left, literals, next_index);
                self.collect_string_literals_in_expr(*right, literals, next_index);
            }
            hir::ExprKind::Unary { expr, .. } => {
                self.collect_string_literals_in_expr(*expr, literals, next_index);
            }
            hir::ExprKind::Name(_)
            | hir::ExprKind::Integer(_)
            | hir::ExprKind::Bool(_)
            | hir::ExprKind::SizeOf { .. }
            | hir::ExprKind::NoneLiteral => {}
        }
    }

    fn collect_string_literals_in_pattern(
        &self,
        pattern_id: hir::PatternId,
        literals: &mut HashMap<StringLiteralKey, String>,
        next_index: &mut usize,
    ) {
        match pattern_kind(self.input.hir, pattern_id) {
            PatternKind::String(value) => {
                let key = StringLiteralKey {
                    value: value.clone(),
                };
                literals.entry(key).or_insert_with(|| {
                    let llvm_name = format!("ql_str_{}", *next_index);
                    *next_index += 1;
                    llvm_name
                });
            }
            PatternKind::Tuple(items)
            | PatternKind::Array(items)
            | PatternKind::TupleStruct { items, .. } => {
                for item in items {
                    self.collect_string_literals_in_pattern(*item, literals, next_index);
                }
            }
            PatternKind::Struct { fields, .. } => {
                for field in fields {
                    self.collect_string_literals_in_pattern(field.pattern, literals, next_index);
                }
            }
            PatternKind::Binding(_)
            | PatternKind::Path(_)
            | PatternKind::Integer(_)
            | PatternKind::Bool(_)
            | PatternKind::NoneLiteral
            | PatternKind::Wildcard => {}
        }
    }

    fn find_entry_function(&self) -> Result<FunctionRef, CodegenError> {
        self.input
            .hir
            .items
            .iter()
            .copied()
            .find(|&item_id| {
                matches!(
                    &self.input.hir.item(item_id).kind,
                    ItemKind::Function(function) if function.name == "main"
                )
            })
            .map(FunctionRef::Item)
            .ok_or_else(|| {
                CodegenError::new(vec![
                    Diagnostic::error("missing entry function `main`").with_note(
                        "program-mode codegen currently builds single-file native-style modules from a top-level `main` function",
                    ),
                ])
            })
    }

    fn collect_library_functions(&self) -> Vec<FunctionRef> {
        let mut roots = self
            .input
            .hir
            .items
            .iter()
            .copied()
            .flat_map(|item_id| library_function_refs(self.input.hir, item_id))
            .collect::<Vec<_>>();
        roots.sort_by_key(|function_ref| function_sort_key(*function_ref));
        self.collect_reachable_functions(roots)
    }

    /// Report every destructor the drop glue can name but that has no signature.
    ///
    /// The renderer emits a destructor call from `body.drop_target` and from the
    /// type of every droppable field, array element, and tuple item. None of those
    /// is a statement naming a function, so the reachable set has to collect them
    /// separately; when it does not, the renderer would have no signature to name
    /// the call with. Reporting it keeps a backend inconsistency a diagnostic
    /// instead of a panic.
    fn check_drop_glue_signatures(&self, reachable: &[FunctionRef]) -> Vec<Diagnostic> {
        let mut diagnostics = Vec::new();
        for function_ref in reachable {
            let Some(body) = self
                .input
                .mir
                .body_for_owner(function_body_owner(*function_ref))
            else {
                continue;
            };
            // A generic body is lowered once but rendered once per instantiation,
            // so its drop glue has to be checked once per signature: whether a
            // place owns anything, and which destructor answers for it, depends on
            // the instantiation.
            for signature in self.signatures.of(*function_ref) {
                for local in body.drop_flags().map(|(local, _)| local) {
                    let Some(ty) = body.drop_type(local) else {
                        continue;
                    };
                    let ty = signature.specialize_ty(ty);
                    self.check_drop_type_signatures(&ty, signature, body.span, &mut diagnostics, 0);
                }
                // A local tracked per owning leaf has no single flag left, but its
                // container type still needs the same per-instantiation check.
                for (local, _) in body.partial_drop_locals() {
                    let Some(ty) = body.drop_type(local) else {
                        continue;
                    };
                    let ty = signature.specialize_ty(ty);
                    self.check_drop_type_signatures(&ty, signature, body.span, &mut diagnostics, 0);
                }
                self.check_partial_field_moves(body, signature, &mut diagnostics);
                // A value an assignment overwrites is destroyed through an inline
                // cleanup that carries no drop flag and no local type: the cleanup
                // names the place's type instead.
                for cleanup in body.cleanups() {
                    match &cleanup.kind {
                        mir::CleanupKind::DropPlace { ty, .. }
                        | mir::CleanupKind::DropPart { ty, .. } => {
                            let ty = signature.specialize_ty(ty);
                            self.check_drop_type_signatures(
                                &ty,
                                signature,
                                body.span,
                                &mut diagnostics,
                                0,
                            );
                        }
                        // A loop's remaining-element cleanup destroys elements of
                        // the iterable's element type, named by the cleanup.
                        mir::CleanupKind::DropRemaining { element_ty, .. } => {
                            let ty = signature.specialize_ty(element_ty);
                            self.check_drop_type_signatures(
                                &ty,
                                signature,
                                body.span,
                                &mut diagnostics,
                                0,
                            );
                        }
                        mir::CleanupKind::Defer { .. } | mir::CleanupKind::Drop { .. } => {}
                    }
                }
            }
        }
        diagnostics
    }

    /// A move out of a field of an aggregate is only sound when the aggregate
    /// does not own the moved field: the container's own drop glue would
    /// otherwise destroy the same value a second time at scope exit. `borrowck`
    /// rejects that for concrete types, but a generic body is lowered once and
    /// whether the container owns the field depends on the instantiation, so it
    /// has to be checked once per signature.
    fn check_partial_field_moves(
        &self,
        body: &mir::MirBody,
        signature: &FunctionSignature,
        diagnostics: &mut Vec<Diagnostic>,
    ) {
        let local_types = self.seed_local_types(body, signature);
        let async_task_handles: HashMap<mir::LocalId, AsyncTaskHandleInfo> = HashMap::new();

        for statement in body.statements() {
            let (place, span) = match &statement.kind {
                mir::StatementKind::Assign {
                    value: mir::Rvalue::Use(mir::Operand::Place(place)),
                    ..
                }
                | mir::StatementKind::BindPattern {
                    source: mir::Operand::Place(place),
                    ..
                } => (place, statement.span),
                _ => continue,
            };
            if place.projections.is_empty()
                || place
                    .projections
                    .iter()
                    .any(|projection| matches!(projection, mir::ProjectionElem::Deref))
            {
                continue;
            }
            let Some(local_ty) = local_types.get(&place.base).cloned() else {
                continue;
            };
            let local_ty = signature.specialize_ty(&local_ty);
            if !self.input.typeck.drop_impls().needs_drop(&local_ty)
                || self.input.typeck.drop_impls().method(&local_ty).is_some()
            {
                continue;
            }
            let Some(place_ty) = self.infer_place_type(
                body,
                place,
                &local_types,
                &async_task_handles,
                &mut Vec::new(),
                span,
            ) else {
                continue;
            };
            let place_ty = signature.specialize_ty(&place_ty);
            if !self.input.typeck.drop_impls().needs_drop(&place_ty) {
                continue;
            }
            // A static move is tracked per leaf: the local has one drop flag per
            // owning leaf (see `DropImpls::owning_leaf_paths`), so the moved
            // field's flag is cleared and the container's exit destroys exactly
            // the leaves still present. A runtime index cannot name which leaf it
            // moved, so it stays rejected.
            let static_path = place.projections.iter().all(|projection| match projection {
                mir::ProjectionElem::Field(_) | mir::ProjectionElem::TupleIndex(_) => true,
                mir::ProjectionElem::Index(index) => matches!(
                    index.as_ref(),
                    mir::Operand::Constant(mir::Constant::Integer { .. })
                ),
                mir::ProjectionElem::Deref => false,
            });
            if static_path
                && self
                    .input
                    .typeck
                    .drop_impls()
                    .owning_leaf_paths(&local_ty)
                    .is_some()
            {
                continue;
            }
            diagnostics.push(unsupported(
                span,
                format!(
                    "cannot move out of a field of `{local_ty}` at this instantiation: `{local_ty}` owns a value of type `{place_ty}`, so dropping it after the field was moved out would destroy that value a second time"
                ),
            ));
        }
    }

    fn check_drop_type_signatures(
        &self,
        ty: &Ty,
        signature: &FunctionSignature,
        span: ql_span::Span,
        diagnostics: &mut Vec<Diagnostic>,
        depth: usize,
    ) {
        if depth > MAX_FIELD_DESTRUCTOR_DEPTH {
            return;
        }
        if let Some(target) = self.input.typeck.drop_impls().method(ty) {
            self.check_destructor_signature(target, ty, span, diagnostics);
        }
        match ty {
            Ty::Array { element, .. } => {
                let element = signature.specialize_ty(element);
                self.check_drop_type_signatures(&element, signature, span, diagnostics, depth + 1);
            }
            Ty::Tuple(items) => {
                let items = items
                    .iter()
                    .map(|item| signature.specialize_ty(item))
                    .collect::<Vec<_>>();
                for item in &items {
                    self.check_drop_type_signatures(item, signature, span, diagnostics, depth + 1);
                }
            }
            Ty::Item { .. } => {
                if let Ok(lowering) = self.enum_lowering(ty, span, "destructor field") {
                    for variant in &lowering.variants {
                        for field in &variant.fields {
                            self.check_drop_type_signatures(
                                &field.ty,
                                signature,
                                span,
                                diagnostics,
                                depth + 1,
                            );
                        }
                    }
                    return;
                }
                let Ty::Item { item_id, args, .. } = &ty else {
                    return;
                };
                let ItemKind::Struct(struct_decl) = &self.input.hir.item(*item_id).kind else {
                    return;
                };
                // 字段类型写在 struct 自己的泛型作用域里，必须按该 struct 的实例化
                // 特化，不能沿用外层函数体的替换表（原因见
                // `item_field_substitutions`）。
                let (item_names, item_lengths) = item_field_substitutions(
                    &struct_decl.generics,
                    args,
                    &signature.substitutions,
                    &signature.lengths,
                );
                let fields = struct_decl
                    .fields
                    .iter()
                    .map(|field| {
                        specialize_body_ty(
                            &lower_type(self.input.hir, self.input.resolution, field.ty),
                            &item_names,
                            &item_lengths,
                        )
                    })
                    .collect::<Vec<_>>();
                for field_ty in &fields {
                    self.check_drop_type_signatures(
                        field_ty,
                        signature,
                        span,
                        diagnostics,
                        depth + 1,
                    );
                }
            }
            _ => {}
        }
    }

    fn check_destructor_signature(
        &self,
        target: MethodTarget,
        ty: &Ty,
        span: ql_span::Span,
        diagnostics: &mut Vec<Diagnostic>,
    ) {
        let function = method_function_ref(self.input.hir, target);
        if self.signatures.destructor_for(function, ty).is_some() {
            return;
        }
        diagnostics.push(unsupported(
            span,
            format!(
                "a destructor reached by drop glue should be collected; `{}` has no lowered \
                 signature taking `{ty}` — it destroys the type it is declared for, so another \
                 instantiation of that type cannot use it",
                self.input.hir.function(function).name
            ),
        ));
    }

    fn collect_reachable_functions(&self, roots: Vec<FunctionRef>) -> Vec<FunctionRef> {
        let mut queue = VecDeque::from(roots);
        let mut visited = HashSet::new();
        let mut ordered = Vec::new();

        while let Some(function_ref) = queue.pop_front() {
            if !visited.insert(function_ref) {
                continue;
            }

            ordered.push(function_ref);

            let FunctionBodyStyle::Definition = self
                .signatures
                .get(&function_ref)
                .map(|signature| signature.body_style)
                .unwrap_or_else(|| {
                    if self.input.hir.function(function_ref).body.is_some() {
                        FunctionBodyStyle::Definition
                    } else {
                        FunctionBodyStyle::Declaration
                    }
                })
            else {
                continue;
            };
            let Some(body) = self
                .input
                .mir
                .body_for_owner(function_body_owner(function_ref))
            else {
                continue;
            };

            self.collect_body_callees(function_ref, body, &mut queue);
        }

        ordered.sort_by_key(|function_ref| function_sort_key(*function_ref));
        ordered
    }

    /// Collect every function one lowered body names: direct callees,
    /// functions used as values, and the destructors its drop glue reaches.
    ///
    /// A closure body is not a body of its own - `MirModule::bodies()` never
    /// lists it - and is prepared and rendered as part of the function that
    /// defines the closure. Whatever a closure body calls is therefore only
    /// reachable through the enclosing body, so closure bodies nested in
    /// `body` are walked here as well, under the same enclosing
    /// `function_ref`.
    fn collect_body_callees(
        &self,
        function_ref: FunctionRef,
        body: &mir::MirBody,
        mut queue: &mut VecDeque<FunctionRef>,
    ) {
        for block in body.blocks() {
            for statement_id in &block.statements {
                match &body.statement(*statement_id).kind {
                    StatementKind::Assign { value, .. } | StatementKind::Eval { value } => {
                        self.collect_rvalue_callees(value, &mut queue);
                    }
                    StatementKind::BindPattern { source, .. } => {
                        self.collect_operand_function_values(source, &mut queue);
                    }
                    StatementKind::RegisterCleanup { cleanup } => {
                        let cleanup = body.cleanup(*cleanup);
                        match &cleanup.kind {
                            mir::CleanupKind::Defer { expr } => {
                                self.collect_guard_expr_callees(*expr, &mut queue);
                            }
                            mir::CleanupKind::DropPlace { .. } => {}
                            mir::CleanupKind::DropPart { .. } => {}
                            mir::CleanupKind::Drop { .. } => {
                                // Destructors are registered on the scope rather
                                // than by a `RegisterCleanup` statement, so they
                                // are collected from `MirScope::drops` below.
                            }
                            // Remaining-element drops call the element destructor
                            // directly; they name no expression of this body.
                            mir::CleanupKind::DropRemaining { .. } => {}
                        }
                    }
                    StatementKind::TaskSpawnScope { callee, args, .. } => {
                        if let Some(function) = self.resolve_direct_callee_function(callee) {
                            queue.push_back(function);
                        }
                        self.collect_operand_function_values(callee, &mut queue);
                        for arg in args {
                            self.collect_operand_function_values(&arg.value, &mut queue);
                        }
                    }
                    StatementKind::TaskJoin { task, .. }
                    | StatementKind::TaskCancel { task }
                    | StatementKind::TaskTryJoin { task, .. }
                    | StatementKind::TaskDetach { task }
                    | StatementKind::TaskCheckCancelled { task, .. } => {
                        self.collect_operand_function_values(task, &mut queue);
                    }
                    StatementKind::ScopeEnter { .. } | StatementKind::ScopeExit { .. } => {}
                    StatementKind::StorageLive { .. }
                    | StatementKind::StorageDead { .. }
                    | StatementKind::RunCleanup { .. } => {}
                }
            }
            if let TerminatorKind::ForLoop { iterable, .. } = &block.terminator.kind {
                let item_id = match iterable {
                    Operand::Constant(Constant::Item { item, .. }) => Some(*item),
                    Operand::Constant(Constant::Import(path)) => {
                        local_item_for_import_path(self.input.hir, path)
                    }
                    _ => None,
                };
                if let Some(item_id) = item_id
                    && let Some((value_expr, _)) = runtime_task_iterable_item_value(
                        self.input.hir,
                        self.input.resolution,
                        item_id,
                    )
                {
                    self.collect_guard_expr_callees(value_expr, &mut queue);
                }
            }
            if let TerminatorKind::Match { arms, .. } = &block.terminator.kind {
                for arm in arms {
                    if let Some(guard) = arm.guard {
                        self.collect_guard_expr_callees(guard, &mut queue);
                    }
                }
            }
        }

        // A destructor is reached through the droppable local's type rather
        // than through an expression, so its body is reached from the scope's
        // drop list instead of from a statement. A local whose type declares
        // no destructor of its own reaches its fields' destructors instead,
        // which drop glue calls one by one. A place an assignment overwrites
        // is destroyed inline, not at scope exit, so its destructor is not
        // reachable from `scope.drops` either.
        let specializations = self.body_specializations(function_ref);
        for cleanup in body.cleanups() {
            let ty = match &cleanup.kind {
                mir::CleanupKind::DropPlace { ty, .. } | mir::CleanupKind::DropPart { ty, .. } => {
                    ty
                }
                // A loop's remaining-element cleanup destroys values of the
                // element type named by the cleanup.
                mir::CleanupKind::DropRemaining { element_ty, .. } => element_ty,
                mir::CleanupKind::Defer { .. } | mir::CleanupKind::Drop { .. } => continue,
            };
            for (names, lengths) in &specializations {
                let ty = specialize_body_ty(ty, names, lengths);
                self.collect_value_destructors_of_ty(&ty, names, lengths, &mut queue);
            }
        }
        for scope in body.scopes() {
            for cleanup in &scope.drops {
                if let mir::CleanupKind::Drop { local } = &body.cleanup(*cleanup).kind {
                    let Some(drop_ty) = body.drop_type(*local) else {
                        continue;
                    };
                    // Which destructor answers for the local, if any, is a
                    // per-instantiation question for a generic body.
                    for (names, lengths) in &specializations {
                        let ty = specialize_body_ty(drop_ty, names, lengths);
                        self.collect_value_destructors_of_ty(&ty, names, lengths, &mut queue);
                    }
                }
            }
        }

        for closure_id in body.closure_ids() {
            if let Some(closure_body) = body.closure(closure_id).lowered_body.as_deref() {
                self.collect_body_callees(function_ref, closure_body, queue);
            }
        }
    }

    fn collect_rvalue_callees(&self, value: &Rvalue, queue: &mut VecDeque<FunctionRef>) {
        match value {
            Rvalue::Use(operand) | Rvalue::Question(operand) => {
                self.collect_operand_function_values(operand, queue);
            }
            Rvalue::Tuple(items) | Rvalue::Array(items) => {
                for item in items {
                    self.collect_operand_function_values(item, queue);
                }
            }
            Rvalue::RepeatArray { value, .. } => {
                self.collect_operand_function_values(value, queue);
            }
            Rvalue::Call { callee, args, .. } => {
                if let Some(function) = self.resolve_direct_callee_function(callee) {
                    queue.push_back(function);
                }
                self.collect_operand_function_values(callee, queue);
                for arg in args {
                    self.collect_operand_function_values(&arg.value, queue);
                }
            }
            Rvalue::TaskSpawn { callee, args, .. } => {
                if let Some(function) = self.resolve_direct_callee_function(callee) {
                    queue.push_back(function);
                }
                self.collect_operand_function_values(callee, queue);
                for arg in args {
                    self.collect_operand_function_values(&arg.value, queue);
                }
            }
            Rvalue::Binary { left, right, .. } | Rvalue::StringConcat { left, right } => {
                self.collect_operand_function_values(left, queue);
                self.collect_operand_function_values(right, queue);
            }
            Rvalue::Unary { operand, .. } | Rvalue::Cast { operand, .. } => {
                self.collect_operand_function_values(operand, queue);
            }
            Rvalue::AggregateTupleStruct { items, .. } => {
                for item in items {
                    self.collect_operand_function_values(item, queue);
                }
            }
            Rvalue::AggregateStruct { fields, .. } => {
                for field in fields {
                    self.collect_operand_function_values(&field.value, queue);
                }
            }
            // A closure names its body by id; that body is walked by
            // `collect_body_callees` (it is not a body of its own), so nothing
            // this rvalue can name is collected here.
            Rvalue::Closure { .. } | Rvalue::SizeOf { .. } | Rvalue::OpaqueExpr(_) => {}
        }
    }

    fn collect_operand_function_values(
        &self,
        operand: &Operand,
        queue: &mut VecDeque<FunctionRef>,
    ) {
        match operand {
            Operand::Constant(Constant::Function { function, .. }) => queue.push_back(*function),
            Operand::Constant(Constant::Item { item, .. }) => {
                if let Some((value_expr, _)) =
                    runtime_task_backed_item_value(self.input.hir, self.input.resolution, *item)
                {
                    self.collect_guard_expr_callees(value_expr, queue);
                    return;
                }
                match &self.input.hir.item(*item).kind {
                    ItemKind::Function(_) => {
                        queue.push_back(FunctionRef::Item(*item));
                    }
                    ItemKind::Const(global) | ItemKind::Static(global) => {
                        self.collect_guard_expr_callees(global.value, queue);
                    }
                    _ => {}
                }
            }
            Operand::Constant(Constant::Import(path)) => {
                let Some(item_id) = local_item_for_import_path(self.input.hir, path) else {
                    return;
                };
                if let Some((value_expr, _)) =
                    runtime_task_backed_item_value(self.input.hir, self.input.resolution, item_id)
                {
                    self.collect_guard_expr_callees(value_expr, queue);
                    return;
                }
                if matches!(&self.input.hir.item(item_id).kind, ItemKind::Function(_)) {
                    queue.push_back(FunctionRef::Item(item_id));
                    return;
                }
                match &self.input.hir.item(item_id).kind {
                    ItemKind::Const(global) | ItemKind::Static(global) => {
                        self.collect_guard_expr_callees(global.value, queue);
                    }
                    _ => {}
                }
            }
            Operand::Place(_)
            | Operand::Constant(
                Constant::Integer { .. }
                | Constant::String { .. }
                | Constant::Bool(_)
                | Constant::None
                | Constant::Void
                | Constant::ArrayLength(_)
                | Constant::UnresolvedName(_),
            ) => {}
        }
    }

    fn collect_guard_expr_callees(&self, expr_id: hir::ExprId, queue: &mut VecDeque<FunctionRef>) {
        let mut visited_items = HashSet::new();
        self.collect_guard_expr_callees_with_const_items(expr_id, queue, &mut visited_items);
    }

    fn collect_guard_expr_callees_with_const_items(
        &self,
        expr_id: hir::ExprId,
        queue: &mut VecDeque<FunctionRef>,
        visited_items: &mut HashSet<ItemId>,
    ) {
        let mut visited = HashSet::new();
        if let Some(function) = const_expr_sync_function_ref(
            self.input.hir,
            self.input.resolution,
            expr_id,
            &mut visited,
        ) {
            queue.push_back(function);
        }

        match &self.input.hir.expr(expr_id).kind {
            hir::ExprKind::Call { callee, args } => {
                if let Some(function) =
                    guard_direct_callee_function(self.input.hir, self.input.resolution, *callee)
                {
                    queue.push_back(function);
                } else if let Some(method) =
                    guard_method_callee(self.input.hir, self.input.typeck, *callee)
                {
                    queue.push_back(method.function);
                }
                self.collect_guard_expr_callees_with_const_items(*callee, queue, visited_items);
                for arg in args {
                    self.collect_guard_expr_callees_with_const_items(
                        guard_call_arg_expr(arg),
                        queue,
                        visited_items,
                    );
                }
            }
            hir::ExprKind::Unary { expr, .. } => {
                self.collect_guard_expr_callees_with_const_items(*expr, queue, visited_items)
            }
            hir::ExprKind::Binary { left, right, .. } => {
                self.collect_guard_expr_callees_with_const_items(*left, queue, visited_items);
                self.collect_guard_expr_callees_with_const_items(*right, queue, visited_items);
            }
            hir::ExprKind::Member { object, .. } => {
                self.collect_guard_expr_callees_with_const_items(*object, queue, visited_items);
            }
            hir::ExprKind::Bracket { target, items } => {
                self.collect_guard_expr_callees_with_const_items(*target, queue, visited_items);
                for item in items {
                    self.collect_guard_expr_callees_with_const_items(*item, queue, visited_items);
                }
            }
            hir::ExprKind::Block(block_id) | hir::ExprKind::Unsafe(block_id) => {
                self.collect_guard_block_callees(*block_id, queue);
            }
            // S1 并发节点：typeck 在 codegen 之前就会拒绝，这里按调用/块继续收集。
            hir::ExprKind::Go(call) => {
                self.collect_guard_expr_callees_with_const_items(*call, queue, visited_items)
            }
            hir::ExprKind::Scope(block_id) => self.collect_guard_block_callees(*block_id, queue),
            hir::ExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.collect_guard_expr_callees_with_const_items(*condition, queue, visited_items);
                self.collect_guard_block_callees(*then_branch, queue);
                if let Some(other) = else_branch {
                    self.collect_guard_expr_callees_with_const_items(*other, queue, visited_items);
                }
            }
            hir::ExprKind::Match { value, arms } => {
                self.collect_guard_expr_callees_with_const_items(*value, queue, visited_items);
                for arm in arms {
                    if let Some(guard) = arm.guard {
                        self.collect_guard_expr_callees_with_const_items(
                            guard,
                            queue,
                            visited_items,
                        );
                    }
                    self.collect_guard_expr_callees_with_const_items(
                        arm.body,
                        queue,
                        visited_items,
                    );
                }
            }
            hir::ExprKind::Tuple(items) | hir::ExprKind::Array(items) => {
                for item in items {
                    self.collect_guard_expr_callees_with_const_items(*item, queue, visited_items);
                }
            }
            hir::ExprKind::RepeatArray { value, .. } => {
                self.collect_guard_expr_callees_with_const_items(*value, queue, visited_items);
            }
            hir::ExprKind::StructLiteral { fields, .. } => {
                for field in fields {
                    self.collect_guard_expr_callees_with_const_items(
                        field.value,
                        queue,
                        visited_items,
                    );
                }
            }
            hir::ExprKind::Closure { body, .. }
            | hir::ExprKind::Question(body)
            | hir::ExprKind::Cast { expr: body, .. } => {
                self.collect_guard_expr_callees_with_const_items(*body, queue, visited_items);
            }
            hir::ExprKind::Name(_) => {
                if let Some(item_id) =
                    task_backed_item_root_expr(self.input.hir, self.input.resolution, expr_id)
                    && let Some((value_expr, _)) = runtime_task_backed_item_value(
                        self.input.hir,
                        self.input.resolution,
                        item_id,
                    )
                {
                    self.collect_guard_expr_callees_with_const_items(
                        value_expr,
                        queue,
                        visited_items,
                    );
                    return;
                }
                if let Some(value_resolution) = self.input.resolution.expr_resolution(expr_id)
                    && let Some(item_id) =
                        local_item_for_value_resolution(self.input.hir, value_resolution)
                    && visited_items.insert(item_id)
                {
                    match &self.input.hir.item(item_id).kind {
                        ItemKind::Function(_) => queue.push_back(FunctionRef::Item(item_id)),
                        ItemKind::Const(global) | ItemKind::Static(global) => {
                            self.collect_guard_expr_callees_with_const_items(
                                global.value,
                                queue,
                                visited_items,
                            );
                        }
                        _ => {}
                    }
                    visited_items.remove(&item_id);
                }
            }
            hir::ExprKind::Integer(_)
            | hir::ExprKind::String { .. }
            | hir::ExprKind::Bool(_)
            | hir::ExprKind::SizeOf { .. }
            | hir::ExprKind::NoneLiteral => {}
        }
    }

    fn collect_guard_block_callees(
        &self,
        block_id: hir::BlockId,
        queue: &mut VecDeque<FunctionRef>,
    ) {
        let block = self.input.hir.block(block_id);
        for statement_id in &block.statements {
            self.collect_guard_statement_callees(*statement_id, queue);
        }
        if let Some(tail) = block.tail {
            self.collect_guard_expr_callees(tail, queue);
        }
    }

    fn collect_guard_statement_callees(
        &self,
        statement_id: hir::StmtId,
        queue: &mut VecDeque<FunctionRef>,
    ) {
        match &self.input.hir.stmt(statement_id).kind {
            hir::StmtKind::Expr { expr, .. } => self.collect_guard_expr_callees(*expr, queue),
            hir::StmtKind::Let { value, .. } => self.collect_guard_expr_callees(*value, queue),
            hir::StmtKind::While { condition, body } => {
                self.collect_guard_expr_callees(*condition, queue);
                self.collect_guard_block_callees(*body, queue);
            }
            hir::StmtKind::Loop { body } => {
                self.collect_guard_block_callees(*body, queue);
            }
            hir::StmtKind::For { iterable, body, .. } => {
                self.collect_guard_expr_callees(*iterable, queue);
                self.collect_guard_block_callees(*body, queue);
            }
            hir::StmtKind::Return(_)
            | hir::StmtKind::Defer(_)
            | hir::StmtKind::Break
            | hir::StmtKind::Continue => {}
        }
    }

    /// Whether `item` is an `impl`/`extend` block declared generic, and so has no
    /// single body to emit for its methods.
    fn block_is_generic(&self, item: hir::ItemId) -> bool {
        // 判据与 trait 派发解析共用一份：两者必须对“这个块是否需要实例化”
        // 给出相同答案，否则解析出的方法会被当成模板发射。
        crate::trait_dispatch::block_is_generic(self.input.hir, self.input.resolution, item)
    }

    /// 把渲染/类型推断遇到的 callee 换成静态派发的具体方法。
    ///
    /// 只对 `TraitMethod` 生效：泛型体里的 bound 调用在 MIR 里保持 trait
    /// 方法引用，调用点还原出 receiver 的具体类型后换成 impl/extend 方法
    /// （RFC §5）。解析不到时原样返回，让既有诊断报告不支持。
    pub(crate) fn resolve_bound_callee(
        &self,
        function: FunctionRef,
        receiver_ty: Option<&Ty>,
    ) -> FunctionRef {
        let Some(receiver_ty) = receiver_ty else {
            return function;
        };
        crate::trait_dispatch::resolve_bound_method(
            self.input.hir,
            self.input.resolution,
            &self.impl_instantiations,
            function,
            receiver_ty,
        )
        .unwrap_or(function)
    }

    /// 解析一个已实例化 body 里的 bound 方法调用。
    ///
    /// 局部类型来自 `seed_local_types(signature)`，所以推导出的 receiver
    /// 类型已经是该实例化下的具体类型，可以直接做静态派发；解析出的方法
    /// 由调用方加入可达集，跟普通方法一样构建签名与函数体。
    fn resolve_bound_calls_in_body(
        &self,
        body: &mir::MirBody,
        signature: &FunctionSignature,
        resolved_trait_methods: &mut HashSet<FunctionRef>,
        resolved: &mut Vec<FunctionRef>,
        unresolved: &mut Vec<FunctionRef>,
    ) {
        let local_types = self.seed_local_types(body, signature);
        let async_task_handles: HashMap<mir::LocalId, AsyncTaskHandleInfo> = HashMap::new();
        for statement in body.statements() {
            let value = match &statement.kind {
                StatementKind::Assign { value, .. } | StatementKind::Eval { value } => value,
                _ => continue,
            };
            let Rvalue::Call { callee, args, .. } = value else {
                continue;
            };
            let Some(function) = self.resolve_direct_callee_function(callee) else {
                continue;
            };
            if !matches!(function, FunctionRef::TraitMethod { .. }) {
                continue;
            }
            let receiver_ty = args.first().and_then(|receiver| match &receiver.value {
                Operand::Place(place) => self.infer_place_type(
                    body,
                    place,
                    &local_types,
                    &async_task_handles,
                    &mut Vec::new(),
                    statement.span,
                ),
                _ => None,
            });
            // 推断告警不在这里报：能渲染的调用点必须无歧义，否则按未解析
            // 处理，交给既有诊断。
            let resolved_function = receiver_ty.as_ref().and_then(|receiver_ty| {
                crate::trait_dispatch::resolve_bound_method(
                    self.input.hir,
                    self.input.resolution,
                    &self.impl_instantiations,
                    function,
                    receiver_ty,
                )
            });
            match resolved_function {
                Some(inner) if inner != function => {
                    resolved_trait_methods.insert(function);
                    resolved.push(inner);
                }
                _ => unresolved.push(function),
            }
        }
    }

    fn build_signature(
        &self,
        function_ref: FunctionRef,
        is_entry: bool,
        instantiation: Option<&crate::mono::ImplInstantiation>,
    ) -> Result<FunctionSignature, Vec<Diagnostic>> {
        let function = self.lookup_function(function_ref)?;
        let mut diagnostics = Vec::new();
        // A method of a generic `impl`/`extend` block is one body per
        // instantiation of that block: every type this signature mentions is read
        // through the instantiation's substitutions.
        let specializations = instantiation
            .map(|instantiation| instantiation.substitutions.clone())
            .unwrap_or_default();
        // 长度绑定和类型替换分开走：`[T; N]` 的元素类型靠 `specializations`，
        // 长度靠 `specialized_lengths`，两套都应用完才是这个实例的真实类型。
        let specialized_lengths = instantiation
            .map(|instantiation| instantiation.lengths.clone())
            .unwrap_or_default();
        let specialize = |ty: &Ty| {
            let ty = if specializations.is_empty() {
                ty.clone()
            } else {
                crate::layout::substitute_generic_names(ty, &specializations)
            };
            crate::layout::substitute_generic_lengths(ty, &specialized_lengths)
        };
        let body_style = if function.body.is_some() {
            FunctionBodyStyle::Definition
        } else {
            FunctionBodyStyle::Declaration
        };
        // 用户写的 `extern "c"` 声明（含 `extern "c" fn ...` 与 extern 块成员）：
        // C 侧形参是裸函数指针，callable 形参要在这里降成裸 `ptr` 并在调用点用
        // C 约定适配器（见 `render_c_fn_pointer_argument`）。
        // 跨包 bridge 的 `extern "c"` 声明同样没有 body，但依赖包静态库由 QL
        // 编译，形参按 QL ABI 传 16B 聚合，不能降成裸 `ptr`；bridge 符号由
        // ql-cli 统一生成、固定以 `__ql_bridge_` 开头。
        let is_foreign_declaration = body_style == FunctionBodyStyle::Declaration
            && function.abi.as_deref() == Some("c")
            && !function.name.starts_with("__ql_bridge_");

        // A generic function is not itself a body to lower: it exists as one
        // body per concrete instantiation. Reaching here without one means the
        // function was used as a value rather than called (there is no explicit
        // type-argument syntax to name an instantiation), and that is the only
        // construct the backend refuses. Stop here so the report is this one
        // diagnostic instead of a cascade about the bare type parameters.
        //
        // The entry function is not called by the program itself, so a generic
        // entry keeps the long-standing "does not support generic functions"
        // report instead: nothing can name the instantiation of an entry.
        if !function.generics.is_empty() && instantiation.is_none() {
            if !is_entry {
                diagnostics.push(unsupported(
                    function.span,
                    format!(
                        "generic function `{}` can only be used as a call, not as a value; \
                         call it directly so its type arguments are known",
                        function.name
                    ),
                ));
                return Err(diagnostics);
            }
            diagnostics.push(unsupported(
                function.span,
                "LLVM IR backend foundation does not support generic functions yet",
            ));
        }
        if body_style == FunctionBodyStyle::Definition {
            match function.abi.as_deref() {
                Some("c") | None => {}
                Some(_) => diagnostics.push(unsupported(
                    function.span,
                    "LLVM IR backend foundation only supports `extern \"c\"` function definitions yet",
                )),
            }
        }
        if body_style == FunctionBodyStyle::Declaration {
            match function.abi.as_deref() {
                Some("c") => {}
                Some(_) => diagnostics.push(unsupported(
                    function.span,
                    "LLVM IR backend foundation only supports `extern \"c\"` declarations yet",
                )),
                None => diagnostics.push(
                    Diagnostic::error(format!("function `{}` has no body to lower", function.name))
                        .with_label(Label::new(function.span)),
                ),
            }
        }

        let mut params = Vec::new();
        for param in &function.params {
            match param {
                Param::Regular(param) => {
                    let ty =
                        specialize(&lower_type(self.input.hir, self.input.resolution, param.ty));
                    // P2a：`extern "c"` 声明的函数类型形参在 C 侧是**裸函数指针**
                    // （8B `ptr`），而不是 QL 的 16B `{ code, env }` 聚合。声明里
                    // 必须写 `ptr`，否则 C ABI 的寄存器布局与运行时约定不一致。
                    // 调用点由 `render_c_fn_pointer_argument` 生成 C 约定适配器。
                    // 只有用户写的 `extern` 块声明才是 C ABI；跨包 bridge
                    // 转发函数同样没有 body，但它的形参按 QL ABI 传递（16B
                    // 聚合），不能降成裸 `ptr`。
                    let is_c_foreign_callable =
                        is_foreign_declaration && matches!(ty, Ty::Callable { .. });
                    if is_c_foreign_callable {
                        params.push(ParamSignature {
                            name: param.name.clone(),
                            llvm_ty: "ptr".to_owned(),
                            ty,
                            by_reference: false,
                        });
                        continue;
                    }
                    match self.lower_llvm_type(&ty, param.name_span, "parameter type") {
                        Ok(llvm_ty) => params.push(ParamSignature {
                            name: param.name.clone(),
                            ty,
                            llvm_ty,
                            by_reference: false,
                        }),
                        Err(error) => diagnostics.push(error),
                    }
                }
                Param::Receiver(receiver) => {
                    let Some(ty) =
                        receiver_param_type(self.input.hir, self.input.resolution, function_ref)
                            .map(|ty| specialize(&ty))
                    else {
                        diagnostics.push(unsupported(
                            receiver.span,
                            "LLVM IR backend foundation only supports receiver methods with a concrete impl/extend target type",
                        ));
                        continue;
                    };
                    // A reference receiver passes the caller's place by address: a
                    // `var self` / `&mut self` method writes through it, a `&self`
                    // method reads through it. A by-value receiver is copied.
                    let by_reference = matches!(
                        receiver.kind,
                        ql_ast::ReceiverKind::Mutable
                            | ql_ast::ReceiverKind::Exclusive
                            | ql_ast::ReceiverKind::Shared
                    );
                    let receiver_llvm_ty = if by_reference {
                        "ptr".to_owned()
                    } else {
                        match self.lower_llvm_type(&ty, receiver.span, "receiver parameter type") {
                            Ok(llvm_ty) => llvm_ty,
                            Err(error) => {
                                diagnostics.push(error);
                                continue;
                            }
                        }
                    };
                    params.push(ParamSignature {
                        name: "self".to_owned(),
                        ty,
                        llvm_ty: receiver_llvm_ty,
                        by_reference,
                    });
                }
            }
        }

        let llvm_name = match body_style {
            FunctionBodyStyle::Definition => match function.abi.as_deref() {
                Some("c") => sanitize_symbol(&function.name),
                _ => self.symbol_name(
                    self.input.hir.function_owner_item(function_ref),
                    &function.name,
                ),
            },
            FunctionBodyStyle::Declaration => sanitize_symbol(&function.name),
        };

        let body_return_ty = function
            .return_type
            .map(|type_id| specialize(&lower_type(self.input.hir, self.input.resolution, type_id)))
            .unwrap_or_else(void_ty);
        let (body_return_llvm_ty, async_result_layout) =
            if function.is_async && body_style == FunctionBodyStyle::Definition {
                match self.build_async_task_result_layout(&body_return_ty, function.span) {
                    Ok(layout) => (layout.body_llvm_ty().to_owned(), Some(layout)),
                    Err(error) => {
                        diagnostics.push(error);
                        (String::new(), None)
                    }
                }
            } else {
                match self.lower_llvm_type(&body_return_ty, function.span, "return type") {
                    Ok(llvm_ty) => (llvm_ty, None),
                    Err(error) => {
                        diagnostics.push(error);
                        (String::new(), None)
                    }
                }
            };
        let mut return_ty = body_return_ty.clone();
        let mut return_llvm_ty = body_return_llvm_ty.clone();
        let mut async_body_llvm_name = None;
        let mut async_frame_layout = None;

        if function.is_async {
            match body_style {
                FunctionBodyStyle::Definition => {
                    // async fn main is now supported in program mode: the host entry wrapper
                    // (render_host_entry_wrapper) drives the full task lifecycle
                    // (task_create → executor_spawn → task_await → load result →
                    // task_result_release) and returns an i32 exit code to the OS.
                    // These extra hooks are only required when lowering the host entry.
                    if is_entry
                        && self.input.mode == CodegenMode::Program
                        && (self.has_runtime_hook(RuntimeHook::TaskAwait)
                            || self.has_runtime_hook(RuntimeHook::TaskResultRelease))
                    {
                        if !self.has_runtime_hook(RuntimeHook::ExecutorSpawn) {
                            diagnostics.push(unsupported(
                                function.span,
                                "LLVM IR backend foundation requires the `executor-spawn` runtime hook before lowering `async fn main`",
                            ));
                        }
                        if !self.has_runtime_hook(RuntimeHook::TaskAwait) {
                            diagnostics.push(unsupported(
                                function.span,
                                "LLVM IR backend foundation requires the `task-await` runtime hook before lowering `async fn main`",
                            ));
                        }
                        if !self.has_runtime_hook(RuntimeHook::TaskResultRelease) {
                            diagnostics.push(unsupported(
                                function.span,
                                "LLVM IR backend foundation requires the `task-result-release` runtime hook before lowering `async fn main`",
                            ));
                        }
                    }
                    if !self.has_runtime_hook(RuntimeHook::AsyncTaskCreate) {
                        diagnostics.push(unsupported(
                            function.span,
                            "LLVM IR backend foundation requires the `async-task-create` runtime hook before lowering `async fn` bodies",
                        ));
                    }
                    if !params.is_empty() && !self.has_runtime_hook(RuntimeHook::AsyncFrameAlloc) {
                        diagnostics.push(unsupported(
                            function.span,
                            "LLVM IR backend foundation requires the `async-frame-alloc` runtime hook before lowering parameterized `async fn` bodies",
                        ));
                    }
                    if !params.is_empty() {
                        match self.build_async_frame_layout(&params, function.span) {
                            Ok(layout) => async_frame_layout = Some(layout),
                            Err(error) => diagnostics.push(error),
                        }
                    }

                    return_ty = Ty::Unknown;
                    return_llvm_ty = "ptr".to_owned();
                    async_body_llvm_name = Some(format!("{llvm_name}__async_body"));
                }
                FunctionBodyStyle::Declaration => diagnostics.push(unsupported(
                    function.span,
                    "LLVM IR backend foundation does not support `async fn` declarations yet",
                )),
            }
        }

        if is_entry {
            if body_style != FunctionBodyStyle::Definition {
                diagnostics.push(
                    Diagnostic::error(
                        "entry function `main` must have a body in the P4 backend foundation",
                    )
                    .with_label(Label::new(function.span)),
                );
            }
            if function.is_async && !params.is_empty() {
                diagnostics.push(
                    Diagnostic::error(
                        "entry function `main` cannot take `argc`/`argv` parameters when it is `async` in the P4 backend foundation",
                    )
                    .with_label(Label::new(function.span))
                    .with_note(
                        "the host entry wrapper drives `async fn main` through the task runtime and cannot hand it `argc`/`argv` yet",
                    ),
                );
            } else if !params.is_empty() && !entry_takes_host_argc_argv(&params) {
                diagnostics.push(
                    Diagnostic::error(
                        "entry function `main` must take no parameters or exactly `argc: Int, argv: *mut *mut U8` in the P4 backend foundation",
                    )
                    .with_label(Label::new(function.span))
                    .with_note(
                        "the host `@main` wrapper passes the C `argc`/`argv` pair to that second shape only",
                    ),
                );
            }
            if function.abi.is_some() {
                diagnostics.push(Diagnostic::error(
                    "entry function `main` must use the default Qlang ABI in the current native build pipeline",
                )
                .with_label(Label::new(function.span))
                .with_note("use a separate `extern \"c\"` helper when you need a stable exported C symbol"));
            }
            if !matches!(
                body_return_ty,
                Ty::Builtin(BuiltinType::Int) | Ty::Builtin(BuiltinType::Void)
            ) {
                diagnostics.push(Diagnostic::error(
                    "entry function `main` must return `Int` or `Void` in the P4 backend foundation",
                )
                .with_label(Label::new(function.span)));
            }
        }

        if !diagnostics.is_empty() {
            return Err(diagnostics);
        }

        let (impl_args, length_args, receiver_ty, substitutions_used, lengths_used) =
            match instantiation {
                Some(instantiation) => (
                    instantiation.args().to_vec(),
                    instantiation.length_args.clone(),
                    instantiation.receiver_ty.clone(),
                    instantiation.substitutions.clone(),
                    instantiation.lengths.clone(),
                ),
                None => (
                    Vec::new(),
                    Vec::new(),
                    None,
                    BTreeMap::new(),
                    BTreeMap::new(),
                ),
            };
        // One symbol per instantiation: two instantiations of one method must not
        // share a name, or LLVM would keep whichever body it saw first.
        // 数组长度同样是布局的一部分：`f[Int, 3]` 与 `f[Int, 4]` 是两个函数体。
        let llvm_name = if impl_args.is_empty() && length_args.is_empty() {
            llvm_name
        } else {
            crate::naming::instantiated_symbol_name(&llvm_name, &impl_args, &length_args)
        };
        Ok(FunctionSignature {
            function_ref,
            impl_args,
            receiver_ty,
            substitutions: substitutions_used,
            lengths: lengths_used,
            length_args,
            name: function.name.clone(),
            llvm_name,
            span: function.span,
            body_return_ty,
            body_return_llvm_ty,
            return_ty,
            return_llvm_ty,
            params,
            body_style,
            is_foreign_declaration,
            is_async: function.is_async,
            async_body_llvm_name,
            async_frame_layout,
            async_result_layout,
        })
    }

    pub(crate) fn resolve_direct_callee_function(&self, callee: &Operand) -> Option<FunctionRef> {
        match callee {
            Operand::Constant(Constant::Function { function, .. }) => Some(*function),
            Operand::Constant(Constant::Import(path)) => {
                let item_id = local_item_for_import_path(self.input.hir, path)?;
                match &self.input.hir.item(item_id).kind {
                    ItemKind::Function(_) => Some(FunctionRef::Item(item_id)),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn infer_function_value_type(
        &self,
        function: FunctionRef,
        diagnostics: &mut Vec<Diagnostic>,
        span: Span,
    ) -> Option<Ty> {
        // A generic function exists only as one body per instantiation, so it
        // has no address to take; only a call says which body is meant.
        if let FunctionRef::Item(item) = function
            && let ItemKind::Function(function) = &self.input.hir.item(item).kind
            && !function.generics.is_empty()
        {
            diagnostics.push(unsupported(
                span,
                "LLVM IR backend foundation does not support generic functions yet",
            ));
            return None;
        }
        let Some(signature) = self.signatures.get(&function) else {
            diagnostics.push(unsupported(
                span,
                "LLVM IR backend foundation could not resolve the function declaration for this value",
            ));
            return None;
        };
        Some(callable_ty_from_signature(signature))
    }

    fn infer_const_or_static_item_type(
        &self,
        item_id: ItemId,
        diagnostics: &mut Vec<Diagnostic>,
        span: Span,
    ) -> Option<Ty> {
        let (ItemKind::Const(global) | ItemKind::Static(global)) =
            &self.input.hir.item(item_id).kind
        else {
            return None;
        };
        let ty = lower_type(self.input.hir, self.input.resolution, global.ty);
        if !matches!(ty, Ty::Callable { .. }) {
            return Some(ty);
        }

        let mut visited = HashSet::new();
        let Some(function) = const_or_static_callable_function_ref(
            self.input.hir,
            self.input.resolution,
            item_id,
            &mut visited,
        ) else {
            if const_or_static_callable_closure_target(
                self.input.hir,
                self.input.resolution,
                item_id,
                &mut visited,
            )
            .is_some()
            {
                return Some(ty);
            }
            diagnostics.push(unsupported(
                span,
                "LLVM IR backend foundation does not support callable const/static values yet",
            ));
            return None;
        };

        self.infer_function_value_type(function, diagnostics, span)
    }

    pub(crate) fn ordered_call_args<'b>(
        &self,
        args: &'b [mir::CallArgument],
        signature: &FunctionSignature,
    ) -> Option<Vec<&'b mir::CallArgument>> {
        if args.iter().all(|arg| arg.name.is_none()) {
            return (args.len() == signature.params.len()).then(|| args.iter().collect());
        }

        let mut ordered = vec![None; signature.params.len()];
        let mut next_positional = 0usize;

        for arg in args {
            let index = if let Some(name) = arg.name.as_deref() {
                signature
                    .params
                    .iter()
                    .position(|param| param.name == name)?
            } else {
                while next_positional < ordered.len() && ordered[next_positional].is_some() {
                    next_positional += 1;
                }
                if next_positional == ordered.len() {
                    return None;
                }
                let index = next_positional;
                next_positional += 1;
                index
            };

            if ordered[index].is_some() {
                return None;
            }
            ordered[index] = Some(arg);
        }

        ordered.into_iter().collect()
    }

    fn supports_cleanup_action(
        &self,
        cleanup: &mir::CleanupAction,
        body: &mir::MirBody,
        local_types: &HashMap<mir::LocalId, Ty>,
    ) -> bool {
        match &cleanup.kind {
            mir::CleanupKind::Defer { expr } => {
                self.supports_cleanup_expr(*expr, body, local_types)
            }
            // A destructor call is a direct call to the `drop` method, so it needs
            // nothing from the `defer` expression whitelist. Its own lowering checks
            // that the method's signature is supported.
            mir::CleanupKind::Drop { .. } => true,
            // Inline drop of an overwritten value: the renderer emits the same
            // destructor call and field glue a scope-exit drop does.
            mir::CleanupKind::DropPlace { .. } => true,
            // One owning leaf of a local tracked per leaf: same destructor call
            // and field glue as a whole-value drop, run behind the leaf's flag.
            mir::CleanupKind::DropPart { .. } => true,
            // Remaining-element drops: same destructor + field glue, emitted in a
            // loop over the array or unrolled over a tuple.
            mir::CleanupKind::DropRemaining { .. } => true,
        }
    }

    fn supports_cleanup_expr(
        &self,
        expr_id: hir::ExprId,
        body: &mir::MirBody,
        local_types: &HashMap<mir::LocalId, Ty>,
    ) -> bool {
        self.supports_cleanup_expr_with_loop(expr_id, false, body, local_types)
    }

    fn supports_cleanup_expr_with_loop(
        &self,
        expr_id: hir::ExprId,
        in_cleanup_loop: bool,
        body: &mir::MirBody,
        local_types: &HashMap<mir::LocalId, Ty>,
    ) -> bool {
        match &self.input.hir.expr(expr_id).kind {
            hir::ExprKind::Call { callee, args } => {
                self.supports_cleanup_call_expr(*callee, args, None, body, local_types)
            }
            hir::ExprKind::Block(block_id) | hir::ExprKind::Unsafe(block_id) => self
                .supports_cleanup_block_expr_with_loop(
                    *block_id,
                    in_cleanup_loop,
                    body,
                    local_types,
                ),
            // A `?` leaves through its own early-return edge, so it never belongs to
            // a cleanup fragment: refuse it here instead of letting the renderer meet
            // a branch it has no labels for. A cast stays transparent.
            hir::ExprKind::Question(_) => false,
            hir::ExprKind::Cast { expr: inner, .. } => {
                self.supports_cleanup_expr_with_loop(*inner, in_cleanup_loop, body, local_types)
            }
            hir::ExprKind::Unary {
                op: UnaryOp::Await,
                expr,
            } => {
                let Some(task_ty) = self.input.typeck.expr_ty(*expr) else {
                    return false;
                };
                matches!(task_ty, Ty::TaskHandle(_))
                    && self.supports_cleanup_value_expr(*expr, task_ty, body, local_types)
            }
            hir::ExprKind::Unary {
                op: UnaryOp::Spawn,
                expr,
            } => {
                let Some(task_ty) = self.input.typeck.expr_ty(*expr) else {
                    return false;
                };
                matches!(task_ty, Ty::TaskHandle(_))
                    && self.supports_cleanup_value_expr(*expr, task_ty, body, local_types)
            }
            hir::ExprKind::Binary {
                left,
                op: BinaryOp::Assign,
                right,
            } => self.supports_cleanup_assignment_expr(*left, *right, body, local_types),
            hir::ExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.supports_cleanup_bool_expr(*condition, body, local_types)
                    && self.supports_cleanup_block_expr_with_loop(
                        *then_branch,
                        in_cleanup_loop,
                        body,
                        local_types,
                    )
                    && else_branch.is_none_or(|expr| {
                        self.supports_cleanup_expr_with_loop(
                            expr,
                            in_cleanup_loop,
                            body,
                            local_types,
                        )
                    })
            }
            hir::ExprKind::Match { value, arms } => self.supports_cleanup_match_expr_with_loop(
                *value,
                arms,
                in_cleanup_loop,
                body,
                local_types,
            ),
            _ => false,
        }
    }

    fn supports_cleanup_block_expr_with_loop(
        &self,
        block_id: hir::BlockId,
        in_cleanup_loop: bool,
        body: &mir::MirBody,
        local_types: &HashMap<mir::LocalId, Ty>,
    ) -> bool {
        self.supports_cleanup_block_with_tail(
            block_id,
            false,
            in_cleanup_loop,
            body,
            local_types,
            |this, tail, loop_scope, cleanup_body, cleanup_local_types| {
                this.supports_cleanup_expr_with_loop(
                    tail,
                    loop_scope,
                    cleanup_body,
                    cleanup_local_types,
                )
            },
        )
    }

    fn supports_cleanup_block_with_tail(
        &self,
        block_id: hir::BlockId,
        require_tail: bool,
        in_cleanup_loop: bool,
        body: &mir::MirBody,
        local_types: &HashMap<mir::LocalId, Ty>,
        tail_support: impl Fn(
            &Self,
            hir::ExprId,
            bool,
            &mir::MirBody,
            &HashMap<mir::LocalId, Ty>,
        ) -> bool,
    ) -> bool {
        let block = self.input.hir.block(block_id);
        block.statements.iter().all(|statement_id| {
            self.supports_cleanup_statement_with_loop(
                *statement_id,
                in_cleanup_loop,
                body,
                local_types,
            )
        }) && match block.tail {
            Some(tail) => tail_support(self, tail, in_cleanup_loop, body, local_types),
            None => !require_tail,
        }
    }

    fn supports_cleanup_statement_with_loop(
        &self,
        statement_id: hir::StmtId,
        in_cleanup_loop: bool,
        body: &mir::MirBody,
        local_types: &HashMap<mir::LocalId, Ty>,
    ) -> bool {
        match &self.input.hir.stmt(statement_id).kind {
            hir::StmtKind::Let { pattern, value, .. } => {
                self.supports_cleanup_let_pattern(*pattern)
                    && self
                        .cleanup_let_expected_ty(*pattern, *value)
                        .is_some_and(|expected_ty| {
                            self.supports_cleanup_value_expr(*value, expected_ty, body, local_types)
                        })
            }
            hir::StmtKind::Expr { expr, .. } => {
                if let hir::ExprKind::Binary {
                    left,
                    op: BinaryOp::Assign,
                    right,
                } = &self.input.hir.expr(*expr).kind
                    && self.supports_cleanup_callable_assignment_expr(*left, *right)
                {
                    return true;
                }
                self.supports_cleanup_expr_with_loop(*expr, in_cleanup_loop, body, local_types)
            }
            hir::StmtKind::While {
                condition,
                body: while_body,
            } => {
                self.supports_cleanup_bool_expr(*condition, body, local_types)
                    && self.supports_cleanup_block_expr_with_loop(
                        *while_body,
                        true,
                        body,
                        local_types,
                    )
            }
            hir::StmtKind::Loop { body: loop_body } => {
                self.supports_cleanup_block_expr_with_loop(*loop_body, true, body, local_types)
            }
            hir::StmtKind::For {
                is_await,
                pattern,
                iterable,
                body: for_body,
            } => {
                let supports_cleanup_for_await = if *is_await {
                    let Some(iterable_ty) = self.input.typeck.expr_ty(*iterable) else {
                        return false;
                    };
                    let Some((_, element_ty, _)) = cleanup_for_iterable_shape(iterable_ty) else {
                        return false;
                    };
                    !matches!(element_ty, Ty::TaskHandle(_))
                        || (self.has_runtime_hook(RuntimeHook::TaskAwait)
                            && self.has_runtime_hook(RuntimeHook::TaskResultRelease))
                } else {
                    true
                };
                supports_cleanup_for_await
                    && self.supports_cleanup_for_pattern(*pattern)
                    && self.supports_cleanup_for_iterable(*iterable, body, local_types)
                    && self.supports_cleanup_block_expr_with_loop(
                        *for_body,
                        true,
                        body,
                        local_types,
                    )
            }
            hir::StmtKind::Break | hir::StmtKind::Continue => in_cleanup_loop,
            hir::StmtKind::Return(_) | hir::StmtKind::Defer(_) => false,
        }
    }

    fn supports_cleanup_callable_assignment_expr(
        &self,
        target_expr: hir::ExprId,
        value_expr: hir::ExprId,
    ) -> bool {
        let Some(target_ty) = self.input.typeck.expr_ty(target_expr) else {
            return false;
        };
        if is_void_ty(target_ty) || !matches!(target_ty, Ty::Callable { .. }) {
            return false;
        }
        self.input
            .typeck
            .expr_ty(value_expr)
            .is_some_and(|value_ty| target_ty.compatible_with(value_ty))
    }

    fn supports_cleanup_let_pattern(&self, pattern: hir::PatternId) -> bool {
        match pattern_kind(self.input.hir, pattern) {
            PatternKind::Binding(_) | PatternKind::Wildcard => true,
            PatternKind::Tuple(items) => items
                .iter()
                .all(|item| self.supports_cleanup_let_pattern(*item)),
            PatternKind::Array(items) => items
                .iter()
                .all(|item| self.supports_cleanup_let_pattern(*item)),
            PatternKind::Struct { fields, .. } => fields
                .iter()
                .all(|field| self.supports_cleanup_let_pattern(field.pattern)),
            _ => false,
        }
    }

    pub(crate) fn cleanup_let_expected_ty(
        &self,
        pattern: hir::PatternId,
        value: hir::ExprId,
    ) -> Option<&Ty> {
        match pattern_kind(self.input.hir, pattern) {
            PatternKind::Binding(local) => self.input.typeck.local_ty(*local),
            PatternKind::Tuple(_)
            | PatternKind::Array(_)
            | PatternKind::Struct { .. }
            | PatternKind::Wildcard => self.input.typeck.expr_ty(value),
            _ => None,
        }
    }

    fn supports_cleanup_for_pattern(&self, pattern: hir::PatternId) -> bool {
        match pattern_kind(self.input.hir, pattern) {
            PatternKind::Binding(_) | PatternKind::Wildcard => true,
            PatternKind::Tuple(items) => items
                .iter()
                .all(|item| self.supports_cleanup_for_pattern(*item)),
            PatternKind::Array(items) => items
                .iter()
                .all(|item| self.supports_cleanup_for_pattern(*item)),
            PatternKind::Struct { fields, .. } => fields
                .iter()
                .all(|field| self.supports_cleanup_for_pattern(field.pattern)),
            _ => false,
        }
    }

    fn supports_match_catch_all_pattern(&self, pattern: hir::PatternId, scrutinee_ty: &Ty) -> bool {
        match pattern_kind(self.input.hir, pattern) {
            PatternKind::Binding(_) | PatternKind::Wildcard => true,
            PatternKind::Tuple(items) => {
                let Ty::Tuple(item_tys) = scrutinee_ty else {
                    return false;
                };
                items.len() == item_tys.len()
                    && items.iter().zip(item_tys.iter()).all(|(item, item_ty)| {
                        self.supports_match_catch_all_pattern(*item, item_ty)
                    })
            }
            PatternKind::Array(items) => {
                let Ty::Array { element, len } = scrutinee_ty else {
                    return false;
                };
                known_array_len(len).is_some_and(|len| items.len() == len)
                    && items
                        .iter()
                        .all(|item| self.supports_match_catch_all_pattern(*item, element))
            }
            PatternKind::Struct { fields, .. } => {
                let Ok(field_layouts) = self.struct_field_lowerings(
                    scrutinee_ty,
                    Span::default(),
                    "cleanup match pattern",
                ) else {
                    return false;
                };
                fields.iter().all(|field| {
                    field_layouts
                        .iter()
                        .find(|layout| layout.name == field.name)
                        .is_some_and(|layout| {
                            self.supports_match_catch_all_pattern(field.pattern, &layout.ty)
                        })
                })
            }
            _ => false,
        }
    }

    /// Classify one match arm pattern for the aggregate `match` lowering.
    ///
    /// Only patterns that destructure an aggregate (tuple, fixed array, or struct)
    /// qualify; the scalar scrutinee branches above own the literal-only cases.
    /// Returns `Some(false)` when every leaf is a binding or a wildcard (the arm
    /// always matches), `Some(true)` when the arm also tests literal sub-patterns,
    /// and `None` when the backend cannot lower the pattern at all.
    fn match_destructure_pattern_tests(
        &self,
        pattern: hir::PatternId,
        scrutinee_ty: &Ty,
    ) -> Option<bool> {
        match pattern_kind(self.input.hir, pattern) {
            PatternKind::Binding(_) | PatternKind::Wildcard => Some(false),
            PatternKind::Tuple(items) => {
                let Ty::Tuple(item_tys) = scrutinee_ty else {
                    return None;
                };
                if items.len() != item_tys.len() {
                    return None;
                }
                let mut tests = false;
                for (item, item_ty) in items.iter().zip(item_tys.iter()) {
                    tests |= self.match_destructure_subpattern_tests(*item, item_ty)?;
                }
                Some(tests)
            }
            PatternKind::Array(items) => {
                let Ty::Array { element, len } = scrutinee_ty else {
                    return None;
                };
                let len = known_array_len(len)?;
                if items.len() != len {
                    return None;
                }
                let mut tests = false;
                for item in items {
                    tests |= self.match_destructure_subpattern_tests(*item, element)?;
                }
                Some(tests)
            }
            PatternKind::Struct { fields, .. } => {
                let Ok(field_layouts) = self.struct_field_lowerings(
                    scrutinee_ty,
                    Span::default(),
                    "match struct pattern",
                ) else {
                    return None;
                };
                let mut tests = false;
                for field in fields {
                    let layout = field_layouts
                        .iter()
                        .find(|layout| layout.name == field.name)?;
                    tests |= self.match_destructure_subpattern_tests(field.pattern, &layout.ty)?;
                }
                Some(tests)
            }
            _ => None,
        }
    }

    /// Classify one leaf or nested element of an aggregate match pattern.
    ///
    /// Literal leaves must be tested by the backend, so only integer and boolean
    /// literals are accepted; a string literal would need a branchy comparison
    /// sequence inside one dispatch block, which this lowering does not build.
    fn match_destructure_subpattern_tests(&self, pattern: hir::PatternId, ty: &Ty) -> Option<bool> {
        Some(match pattern_kind(self.input.hir, pattern) {
            PatternKind::Binding(_) | PatternKind::Wildcard => false,
            PatternKind::Integer(_) => is_integer_ty(ty),
            PatternKind::Bool(_) => matches!(ty, Ty::Builtin(BuiltinType::Bool)),
            PatternKind::Path(_) => {
                pattern_literal_int(self.input.hir, self.input.resolution, pattern).is_some()
                    && is_integer_ty(ty)
                    || pattern_literal_bool(self.input.hir, self.input.resolution, pattern)
                        .is_some()
                        && matches!(ty, Ty::Builtin(BuiltinType::Bool))
            }
            PatternKind::Tuple(items) => {
                let Ty::Tuple(item_tys) = ty else {
                    return None;
                };
                if items.len() != item_tys.len() {
                    return None;
                }
                let mut tests = false;
                for (item, item_ty) in items.iter().zip(item_tys.iter()) {
                    tests |= self.match_destructure_subpattern_tests(*item, item_ty)?;
                }
                tests
            }
            PatternKind::Array(items) => {
                let Ty::Array { element, len } = ty else {
                    return None;
                };
                let len = known_array_len(len)?;
                if items.len() != len {
                    return None;
                }
                let mut tests = false;
                for item in items {
                    tests |= self.match_destructure_subpattern_tests(*item, element)?;
                }
                tests
            }
            PatternKind::Struct { fields, .. } => {
                let Ok(field_layouts) =
                    self.struct_field_lowerings(ty, Span::default(), "match struct pattern")
                else {
                    return None;
                };
                let mut tests = false;
                for field in fields {
                    let layout = field_layouts
                        .iter()
                        .find(|layout| layout.name == field.name)?;
                    tests |= self.match_destructure_subpattern_tests(field.pattern, &layout.ty)?;
                }
                tests
            }
            // String and enum-payload patterns keep their existing diagnostics.
            PatternKind::String(_) | PatternKind::TupleStruct { .. } | PatternKind::NoneLiteral => {
                return None;
            }
        })
    }

    /// Whether an enum arm pattern is one the enum `match` lowering can compare.
    ///
    /// The lowering compares the variant tag of the scrutinee, and of every enum
    /// payload a pattern descends into, so a nested path must name a variant and
    /// every nested sub-pattern must be a binding, a wildcard, or a shape this
    /// comparison walks. A literal nested in a payload is not compared by the tag
    /// tests, so it stays rejected instead of matching every payload of its
    /// variant.
    fn enum_payload_pattern_is_supported(&self, pattern: hir::PatternId) -> bool {
        if matches!(pattern_kind(self.input.hir, pattern), PatternKind::Path(_)) {
            return true;
        }
        self.nested_enum_payload_pattern_is_supported(pattern)
    }

    fn nested_enum_payload_pattern_is_supported(&self, pattern: hir::PatternId) -> bool {
        match pattern_kind(self.input.hir, pattern) {
            PatternKind::Binding(_) | PatternKind::Wildcard => true,
            PatternKind::Path(_) => resolved_enum_variant_index_for_pattern(
                self.input.hir,
                self.input.resolution,
                pattern,
            )
            .is_some(),
            PatternKind::Tuple(items) | PatternKind::Array(items) => items
                .iter()
                .all(|item| self.nested_enum_payload_pattern_is_supported(*item)),
            PatternKind::TupleStruct { items, .. } => items
                .iter()
                .all(|item| self.nested_enum_payload_pattern_is_supported(*item)),
            PatternKind::Struct { fields, .. } => fields
                .iter()
                .all(|field| self.nested_enum_payload_pattern_is_supported(field.pattern)),
            PatternKind::Integer(_)
            | PatternKind::String(_)
            | PatternKind::Bool(_)
            | PatternKind::NoneLiteral => false,
        }
    }

    /// Whether some sub-pattern of an arm's enum payload tests a nested variant.
    ///
    /// The arm's own variant tag is compared by the dispatch block, so only the
    /// payload is walked here. A `true` sends the arm through the nested pattern
    /// comparison, which tests the outer tag too.
    fn enum_arm_tests_nested_variant(&self, pattern: hir::PatternId) -> bool {
        match pattern_kind(self.input.hir, pattern) {
            PatternKind::TupleStruct { items, .. } => items
                .iter()
                .any(|item| self.enum_payload_tests_nested_variant(*item)),
            PatternKind::Struct { fields, .. } => fields
                .iter()
                .any(|field| self.enum_payload_tests_nested_variant(field.pattern)),
            _ => false,
        }
    }

    fn enum_payload_tests_nested_variant(&self, pattern: hir::PatternId) -> bool {
        let names_variant = || {
            resolved_enum_variant_index_for_pattern(self.input.hir, self.input.resolution, pattern)
                .is_some()
        };
        match pattern_kind(self.input.hir, pattern) {
            PatternKind::Binding(_) | PatternKind::Wildcard => false,
            PatternKind::Path(_) => names_variant(),
            PatternKind::Tuple(items) | PatternKind::Array(items) => items
                .iter()
                .any(|item| self.enum_payload_tests_nested_variant(*item)),
            PatternKind::TupleStruct { items, .. } => {
                names_variant()
                    || items
                        .iter()
                        .any(|item| self.enum_payload_tests_nested_variant(*item))
            }
            PatternKind::Struct { fields, .. } => {
                names_variant()
                    || fields
                        .iter()
                        .any(|field| self.enum_payload_tests_nested_variant(field.pattern))
            }
            PatternKind::Integer(_)
            | PatternKind::String(_)
            | PatternKind::Bool(_)
            | PatternKind::NoneLiteral => false,
        }
    }

    fn supports_destructuring_bind_pattern(&self, pattern: hir::PatternId) -> bool {
        match pattern_kind(self.input.hir, pattern) {
            PatternKind::Binding(_)
            | PatternKind::Wildcard
            | PatternKind::Integer(_)
            | PatternKind::String(_)
            | PatternKind::Bool(_) => true,
            PatternKind::Path(_) => {
                pattern_literal_bool(self.input.hir, self.input.resolution, pattern).is_some()
                    || pattern_literal_int(self.input.hir, self.input.resolution, pattern).is_some()
                    || pattern_literal_string(self.input.hir, self.input.resolution, pattern)
                        .is_some()
                    || resolved_enum_variant_index_for_pattern(
                        self.input.hir,
                        self.input.resolution,
                        pattern,
                    )
                    .is_some()
            }
            PatternKind::Tuple(items) => items
                .iter()
                .all(|item| self.supports_destructuring_bind_pattern(*item)),
            PatternKind::Array(items) => items
                .iter()
                .all(|item| self.supports_destructuring_bind_pattern(*item)),
            PatternKind::TupleStruct { items, .. } => items
                .iter()
                .all(|item| self.supports_destructuring_bind_pattern(*item)),
            PatternKind::Struct { fields, .. } => fields
                .iter()
                .all(|field| self.supports_destructuring_bind_pattern(field.pattern)),
            _ => false,
        }
    }

    pub(crate) fn literal_source_expr(&self, expr_id: hir::ExprId) -> Option<hir::ExprId> {
        let mut visited = HashSet::new();
        let source = guard_literal_source_expr(
            self.input.hir,
            self.input.resolution,
            expr_id,
            &mut visited,
        )?;
        (source != expr_id).then_some(source)
    }

    fn supports_cleanup_for_iterable(
        &self,
        expr_id: hir::ExprId,
        body: &mir::MirBody,
        local_types: &HashMap<mir::LocalId, Ty>,
    ) -> bool {
        let Some(iterable_ty) = self.input.typeck.expr_ty(expr_id) else {
            return false;
        };
        let Some(_) = cleanup_for_iterable_shape(iterable_ty) else {
            return false;
        };
        if task_iterable_item_root_expr(self.input.hir, self.input.resolution, expr_id).is_some() {
            return self
                .lower_llvm_type(
                    iterable_ty,
                    self.input.hir.expr(expr_id).span,
                    "cleanup for iterable",
                )
                .is_ok();
        }
        self.supports_cleanup_value_expr(expr_id, iterable_ty, body, local_types)
    }

    fn supports_cleanup_match_expr_with_loop(
        &self,
        value_expr: hir::ExprId,
        arms: &[hir::MatchArm],
        in_cleanup_loop: bool,
        body: &mir::MirBody,
        local_types: &HashMap<mir::LocalId, Ty>,
    ) -> bool {
        let Some(scrutinee_ty) = self.input.typeck.expr_ty(value_expr) else {
            return false;
        };

        if scrutinee_ty.is_bool() {
            return self.supports_cleanup_bool_expr(value_expr, body, local_types)
                && arms.iter().all(|arm| {
                    supported_cleanup_bool_match_pattern(
                        self.input.hir,
                        self.input.resolution,
                        arm.pattern,
                    )
                    .is_some()
                        && arm.guard.is_none_or(|guard| {
                            self.supports_cleanup_bool_expr(guard, body, local_types)
                        })
                        && self.supports_cleanup_expr_with_loop(
                            arm.body,
                            in_cleanup_loop,
                            body,
                            local_types,
                        )
                });
        }

        if scrutinee_ty.compatible_with(&Ty::Builtin(BuiltinType::Int)) {
            return self.supports_cleanup_scalar_expr(value_expr, body, local_types)
                && arms.iter().all(|arm| {
                    supported_cleanup_integer_match_pattern(
                        self.input.hir,
                        self.input.resolution,
                        arm.pattern,
                    )
                    .is_some()
                        && arm.guard.is_none_or(|guard| {
                            self.supports_cleanup_bool_expr(guard, body, local_types)
                        })
                        && self.supports_cleanup_expr_with_loop(
                            arm.body,
                            in_cleanup_loop,
                            body,
                            local_types,
                        )
                });
        }

        if scrutinee_ty.compatible_with(&Ty::Builtin(BuiltinType::String)) {
            return self.supports_cleanup_value_expr(value_expr, scrutinee_ty, body, local_types)
                && arms.iter().all(|arm| {
                    supported_cleanup_string_match_pattern(
                        self.input.hir,
                        self.input.resolution,
                        arm.pattern,
                    )
                    .is_some()
                        && arm.guard.is_none_or(|guard| {
                            self.supports_cleanup_bool_expr(guard, body, local_types)
                        })
                        && self.supports_cleanup_expr_with_loop(
                            arm.body,
                            in_cleanup_loop,
                            body,
                            local_types,
                        )
                });
        }

        self.supports_cleanup_value_expr(value_expr, scrutinee_ty, body, local_types)
            && arms.iter().all(|arm| {
                self.supports_match_catch_all_pattern(arm.pattern, scrutinee_ty)
                    && arm.guard.is_none_or(|guard| {
                        self.supports_cleanup_bool_expr(guard, body, local_types)
                    })
                    && self.supports_cleanup_expr_with_loop(
                        arm.body,
                        in_cleanup_loop,
                        body,
                        local_types,
                    )
            })
    }

    fn cleanup_assignment_target_ty(
        &self,
        target_expr: hir::ExprId,
        body: &mir::MirBody,
        local_types: &HashMap<mir::LocalId, Ty>,
    ) -> Option<Ty> {
        let (_, target_ty) = guard_expr_place_with_ty(
            self.input.hir,
            self.input.resolution,
            body,
            local_types,
            None,
            target_expr,
        )?;

        if is_void_ty(&target_ty)
            || self
                .lower_llvm_type(
                    &target_ty,
                    self.input.hir.expr(target_expr).span,
                    "cleanup assignment target",
                )
                .is_err()
        {
            return None;
        }

        Some(target_ty)
    }

    fn supports_cleanup_assignment_expr_as_scalar_kind(
        &self,
        target_expr: hir::ExprId,
        value_expr: hir::ExprId,
        expected_kind: GuardScalarKind,
        body: &mir::MirBody,
        local_types: &HashMap<mir::LocalId, Ty>,
    ) -> bool {
        let Some(target_ty) = self.cleanup_assignment_target_ty(target_expr, body, local_types)
        else {
            return false;
        };
        if guard_scalar_kind_for_ty(self.input.hir, self.input.resolution, &target_ty)
            != Some(expected_kind)
        {
            return false;
        }

        match expected_kind {
            GuardScalarKind::Bool => self.supports_cleanup_bool_expr(value_expr, body, local_types),
            GuardScalarKind::Int => {
                self.supports_cleanup_scalar_expr(value_expr, body, local_types)
            }
        }
    }

    fn supports_cleanup_assignment_expr(
        &self,
        target_expr: hir::ExprId,
        value_expr: hir::ExprId,
        body: &mir::MirBody,
        local_types: &HashMap<mir::LocalId, Ty>,
    ) -> bool {
        let Some(target_ty) = self.cleanup_assignment_target_ty(target_expr, body, local_types)
        else {
            return false;
        };

        self.supports_cleanup_value_expr(value_expr, &target_ty, body, local_types)
    }

    fn supports_cleanup_call_expr(
        &self,
        callee_expr: hir::ExprId,
        args: &[hir::CallArg],
        expected_ty: Option<&Ty>,
        body: &mir::MirBody,
        local_types: &HashMap<mir::LocalId, Ty>,
    ) -> bool {
        if let Some(function) =
            guard_direct_callee_function(self.input.hir, self.input.resolution, callee_expr)
        {
            let Some(signature) = self.signatures.get(&function) else {
                return false;
            };
            let actual_ty = cleanup_call_result_ty(signature);
            if let Some(expected_ty) = expected_ty
                && (is_void_ty(&actual_ty) || !expected_ty.compatible_with(&actual_ty))
            {
                return false;
            }
            let Some(ordered_args) = ordered_guard_call_args(args, signature) else {
                return false;
            };
            return ordered_args
                .into_iter()
                .zip(signature.params.iter())
                .all(|(arg, param)| {
                    self.supports_cleanup_value_expr(
                        guard_call_arg_expr(arg),
                        &param.ty,
                        body,
                        local_types,
                    )
                });
        }

        // A method call is a direct call to the method with the receiver as
        // argument zero, so its arguments map onto the signature after the
        // receiver parameter the same way a plain call's arguments do. An
        // associated function reached through its type name has no receiver, so
        // its arguments map onto the whole parameter list.
        if let Some(method) = guard_method_callee(self.input.hir, self.input.typeck, callee_expr) {
            let Some(signature) = self.signatures.get(&method.function) else {
                return false;
            };
            let actual_ty = cleanup_call_result_ty(signature);
            if let Some(expected_ty) = expected_ty
                && (is_void_ty(&actual_ty) || !expected_ty.compatible_with(&actual_ty))
            {
                return false;
            }
            let param_rest = match method.object {
                Some(object) => {
                    let Some((receiver_param, param_rest)) = signature.params.split_first() else {
                        return false;
                    };
                    if receiver_param.by_reference {
                        // A `var self` receiver is passed as the address of the
                        // caller's place, so the deferred call can only lower
                        // when the receiver expression is a place whose type
                        // matches.
                        let Some((_, receiver_ty)) = guard_expr_place_with_ty(
                            self.input.hir,
                            self.input.resolution,
                            body,
                            local_types,
                            None,
                            object,
                        ) else {
                            return false;
                        };
                        if !receiver_param.ty.compatible_with(&receiver_ty) {
                            return false;
                        }
                    } else if !self.supports_cleanup_value_expr(
                        object,
                        &receiver_param.ty,
                        body,
                        local_types,
                    ) {
                        return false;
                    }
                    param_rest
                }
                None => signature.params.as_slice(),
            };
            let Some(ordered_args) = ordered_guard_call_args_with_params(args, param_rest) else {
                return false;
            };
            return ordered_args
                .into_iter()
                .zip(param_rest.iter())
                .all(|(arg, param)| {
                    self.supports_cleanup_value_expr(
                        guard_call_arg_expr(arg),
                        &param.ty,
                        body,
                        local_types,
                    )
                });
        }

        let Some(callee_ty) = self.input.typeck.expr_ty(callee_expr) else {
            return false;
        };
        let Ty::Callable { params, ret } = callee_ty else {
            return false;
        };
        if !self.supports_cleanup_value_expr(callee_expr, callee_ty, body, local_types) {
            return false;
        }
        if let Some(expected_ty) = expected_ty
            && (is_void_ty(ret.as_ref()) || !expected_ty.compatible_with(ret.as_ref()))
        {
            return false;
        }
        if args.len() != params.len()
            || args
                .iter()
                .any(|arg| matches!(arg, hir::CallArg::Named { .. }))
        {
            return false;
        }
        args.iter().zip(params.iter()).all(|(arg, param_ty)| {
            self.supports_cleanup_value_expr(guard_call_arg_expr(arg), param_ty, body, local_types)
        })
    }

    fn supports_cleanup_value_expr(
        &self,
        expr_id: hir::ExprId,
        expected_ty: &Ty,
        body: &mir::MirBody,
        local_types: &HashMap<mir::LocalId, Ty>,
    ) -> bool {
        if is_void_ty(expected_ty) {
            return false;
        }

        match &self.input.hir.expr(expr_id).kind {
            hir::ExprKind::Call { callee, args } => {
                return self.supports_cleanup_call_expr(
                    *callee,
                    args,
                    Some(expected_ty),
                    body,
                    local_types,
                );
            }
            hir::ExprKind::Binary {
                left,
                op: BinaryOp::Assign,
                right,
            } => {
                let Some(target_ty) = self.cleanup_assignment_target_ty(*left, body, local_types)
                else {
                    return false;
                };
                return expected_ty.compatible_with(&target_ty)
                    && self.supports_cleanup_value_expr(*right, &target_ty, body, local_types);
            }
            hir::ExprKind::Block(block_id) | hir::ExprKind::Unsafe(block_id) => {
                if matches!(expected_ty, Ty::Callable { .. })
                    && let Some(tail) = callable_elided_block_tail_expr(
                        self.input.hir,
                        self.input.resolution,
                        *block_id,
                    )
                {
                    return self.supports_cleanup_value_expr(tail, expected_ty, body, local_types);
                }
                return self.supports_cleanup_block_with_tail(
                    *block_id,
                    true,
                    false,
                    body,
                    local_types,
                    |this: &Self, tail, _, _, _| {
                        this.supports_cleanup_value_expr(tail, expected_ty, body, local_types)
                    },
                );
            }
            hir::ExprKind::Question(_) => {
                return false;
            }
            hir::ExprKind::Cast { expr: inner, .. } => {
                return self.supports_cleanup_value_expr(*inner, expected_ty, body, local_types);
            }
            hir::ExprKind::Unary {
                op: UnaryOp::Await,
                expr,
            } => {
                let Some(task_ty) = self.input.typeck.expr_ty(*expr) else {
                    return false;
                };
                let Ty::TaskHandle(result_ty) = task_ty else {
                    return false;
                };
                return expected_ty.compatible_with(result_ty.as_ref())
                    && self.supports_cleanup_value_expr(*expr, task_ty, body, local_types);
            }
            hir::ExprKind::Unary {
                op: UnaryOp::Spawn,
                expr,
            } => {
                let Some(task_ty) = self.input.typeck.expr_ty(*expr) else {
                    return false;
                };
                let Ty::TaskHandle(_) = task_ty else {
                    return false;
                };
                return expected_ty.compatible_with(task_ty)
                    && self.supports_cleanup_value_expr(*expr, task_ty, body, local_types);
            }
            hir::ExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                return self.supports_cleanup_bool_expr(*condition, body, local_types)
                    && self.supports_cleanup_block_with_tail(
                        *then_branch,
                        true,
                        false,
                        body,
                        local_types,
                        |this, tail, _, cleanup_body, cleanup_local_types| {
                            this.supports_cleanup_value_expr(
                                tail,
                                expected_ty,
                                cleanup_body,
                                cleanup_local_types,
                            )
                        },
                    )
                    && else_branch.is_some_and(|other| {
                        self.supports_cleanup_value_expr(other, expected_ty, body, local_types)
                    });
            }
            hir::ExprKind::Match { value, arms } => {
                let Some(scrutinee_ty) = self.input.typeck.expr_ty(*value) else {
                    return false;
                };

                if scrutinee_ty.is_bool() {
                    return self.supports_cleanup_bool_expr(*value, body, local_types)
                        && arms.iter().all(|arm| {
                            supported_cleanup_bool_match_pattern(
                                self.input.hir,
                                self.input.resolution,
                                arm.pattern,
                            )
                            .is_some()
                                && arm.guard.is_none_or(|guard| {
                                    self.supports_cleanup_bool_expr(guard, body, local_types)
                                })
                                && self.supports_cleanup_value_expr(
                                    arm.body,
                                    expected_ty,
                                    body,
                                    local_types,
                                )
                        });
                }

                if scrutinee_ty.compatible_with(&Ty::Builtin(BuiltinType::Int)) {
                    return self.supports_cleanup_scalar_expr(*value, body, local_types)
                        && arms.iter().all(|arm| {
                            supported_cleanup_integer_match_pattern(
                                self.input.hir,
                                self.input.resolution,
                                arm.pattern,
                            )
                            .is_some()
                                && arm.guard.is_none_or(|guard| {
                                    self.supports_cleanup_bool_expr(guard, body, local_types)
                                })
                                && self.supports_cleanup_value_expr(
                                    arm.body,
                                    expected_ty,
                                    body,
                                    local_types,
                                )
                        });
                }

                if scrutinee_ty.compatible_with(&Ty::Builtin(BuiltinType::String)) {
                    return self.supports_cleanup_value_expr(
                        *value,
                        scrutinee_ty,
                        body,
                        local_types,
                    ) && arms.iter().all(|arm| {
                        supported_cleanup_string_match_pattern(
                            self.input.hir,
                            self.input.resolution,
                            arm.pattern,
                        )
                        .is_some()
                            && arm.guard.is_none_or(|guard| {
                                self.supports_cleanup_bool_expr(guard, body, local_types)
                            })
                            && self.supports_cleanup_value_expr(
                                arm.body,
                                expected_ty,
                                body,
                                local_types,
                            )
                    });
                }

                return self.supports_cleanup_value_expr(*value, scrutinee_ty, body, local_types)
                    && arms.iter().all(|arm| {
                        self.supports_match_catch_all_pattern(arm.pattern, scrutinee_ty)
                            && arm.guard.is_none_or(|guard| {
                                self.supports_cleanup_bool_expr(guard, body, local_types)
                            })
                            && self.supports_cleanup_value_expr(
                                arm.body,
                                expected_ty,
                                body,
                                local_types,
                            )
                    });
            }
            hir::ExprKind::Tuple(items) => {
                let Some(actual_ty) = self.input.typeck.expr_ty(expr_id) else {
                    return false;
                };
                let Ty::Tuple(expected_items) = actual_ty else {
                    return false;
                };
                return expected_ty.compatible_with(actual_ty)
                    && expected_items.len() == items.len()
                    && items
                        .iter()
                        .zip(expected_items.iter())
                        .all(|(item, item_ty)| {
                            self.supports_cleanup_value_expr(*item, item_ty, body, local_types)
                        });
            }
            hir::ExprKind::Array(items) => {
                let Some(actual_ty) = self.input.typeck.expr_ty(expr_id) else {
                    return false;
                };
                let Ty::Array { element, len } = actual_ty else {
                    return false;
                };
                return expected_ty.compatible_with(actual_ty)
                    && known_array_len(len).is_some_and(|len| len == items.len())
                    && items.iter().all(|item| {
                        self.supports_cleanup_value_expr(*item, element.as_ref(), body, local_types)
                    });
            }
            hir::ExprKind::RepeatArray { value, .. } => {
                let Some(actual_ty) = self.input.typeck.expr_ty(expr_id) else {
                    return false;
                };
                let Ty::Array { element, len } = actual_ty else {
                    return false;
                };
                return expected_ty.compatible_with(actual_ty)
                    && known_array_len(len).is_some()
                    && self.supports_cleanup_value_expr(
                        *value,
                        element.as_ref(),
                        body,
                        local_types,
                    );
            }
            hir::ExprKind::StructLiteral { fields, .. } => {
                let Some(actual_ty) = self.input.typeck.expr_ty(expr_id) else {
                    return false;
                };
                let Ok(field_layouts) = self.struct_field_lowerings(
                    actual_ty,
                    self.input.hir.expr(expr_id).span,
                    "cleanup value",
                ) else {
                    return false;
                };
                return expected_ty.compatible_with(actual_ty)
                    && fields.iter().all(|field| {
                        field_layouts
                            .iter()
                            .find(|layout| layout.name == field.name)
                            .is_some_and(|layout| {
                                self.supports_cleanup_value_expr(
                                    field.value,
                                    &layout.ty,
                                    body,
                                    local_types,
                                )
                            })
                    });
            }
            _ => {}
        }

        if let Some(source_expr) = self.literal_source_expr(expr_id) {
            return self.supports_cleanup_value_expr(source_expr, expected_ty, body, local_types);
        }

        let Some(actual_ty) = self.input.typeck.expr_ty(expr_id) else {
            return false;
        };
        if !expected_ty.compatible_with(actual_ty)
            || self
                .lower_llvm_type(
                    actual_ty,
                    self.input.hir.expr(expr_id).span,
                    "cleanup value",
                )
                .is_err()
        {
            return false;
        }

        if expected_ty.is_bool() {
            self.supports_cleanup_bool_expr(expr_id, body, local_types)
        } else if expected_ty.compatible_with(&Ty::Builtin(BuiltinType::Int)) {
            self.supports_cleanup_scalar_expr(expr_id, body, local_types)
        } else {
            matches!(
                &self.input.hir.expr(expr_id).kind,
                hir::ExprKind::Name(_)
                    | hir::ExprKind::Member { .. }
                    | hir::ExprKind::Bracket { .. }
                    | hir::ExprKind::Tuple(_)
                    | hir::ExprKind::Array(_)
                    | hir::ExprKind::StructLiteral { .. }
                    | hir::ExprKind::String { .. }
            )
        }
    }

    fn supports_cleanup_bool_expr(
        &self,
        expr_id: hir::ExprId,
        body: &mir::MirBody,
        local_types: &HashMap<mir::LocalId, Ty>,
    ) -> bool {
        if let hir::ExprKind::Binary {
            left,
            op: BinaryOp::Assign,
            right,
        } = &self.input.hir.expr(expr_id).kind
        {
            return self.supports_cleanup_assignment_expr_as_scalar_kind(
                *left,
                *right,
                GuardScalarKind::Bool,
                body,
                local_types,
            );
        }

        let Some(actual_ty) = self.input.typeck.expr_ty(expr_id) else {
            return false;
        };
        if !actual_ty.is_bool() {
            return false;
        }

        if let Some(source_expr) = self.literal_source_expr(expr_id) {
            return self.supports_cleanup_bool_expr(source_expr, body, local_types);
        }

        match &self.input.hir.expr(expr_id).kind {
            hir::ExprKind::Bool(_)
            | hir::ExprKind::Name(_)
            | hir::ExprKind::Member { .. }
            | hir::ExprKind::Bracket { .. } => true,
            hir::ExprKind::Binary {
                left,
                op: BinaryOp::Assign,
                right,
            } => self.supports_cleanup_assignment_expr_as_scalar_kind(
                *left,
                *right,
                GuardScalarKind::Bool,
                body,
                local_types,
            ),
            hir::ExprKind::Call { callee, args } => {
                self.supports_cleanup_call_expr(*callee, args, Some(actual_ty), body, local_types)
            }
            hir::ExprKind::Binary { left, op, right } => match op {
                BinaryOp::AndAnd | BinaryOp::OrOr => {
                    self.supports_cleanup_bool_expr(*left, body, local_types)
                        && self.supports_cleanup_bool_expr(*right, body, local_types)
                }
                BinaryOp::EqEq
                | BinaryOp::BangEq
                | BinaryOp::Lt
                | BinaryOp::LtEq
                | BinaryOp::Gt
                | BinaryOp::GtEq => {
                    self.supports_cleanup_scalar_expr(*left, body, local_types)
                        && self.supports_cleanup_scalar_expr(*right, body, local_types)
                }
                BinaryOp::Add
                | BinaryOp::Sub
                | BinaryOp::Mul
                | BinaryOp::Div
                | BinaryOp::Rem
                | BinaryOp::BitOr
                | BinaryOp::BitXor
                | BinaryOp::BitAnd
                | BinaryOp::Shl
                | BinaryOp::Shr
                | BinaryOp::Assign => false,
            },
            hir::ExprKind::Unary {
                op: UnaryOp::Not,
                expr,
            } => self.supports_cleanup_bool_expr(*expr, body, local_types),
            hir::ExprKind::Unary {
                op: UnaryOp::Await,
                expr,
            } => {
                let Some(task_ty) = self.input.typeck.expr_ty(*expr) else {
                    return false;
                };
                let Ty::TaskHandle(result_ty) = task_ty else {
                    return false;
                };
                actual_ty.compatible_with(result_ty.as_ref())
                    && self.supports_cleanup_value_expr(*expr, task_ty, body, local_types)
            }
            hir::ExprKind::Block(block_id) | hir::ExprKind::Unsafe(block_id) => self
                .supports_cleanup_block_with_tail(
                    *block_id,
                    true,
                    false,
                    body,
                    local_types,
                    |this: &Self, tail, _, _, _| {
                        this.supports_cleanup_bool_expr(tail, body, local_types)
                    },
                ),
            hir::ExprKind::Question(_) => false,
            hir::ExprKind::Cast { expr: inner, .. } => {
                self.supports_cleanup_bool_expr(*inner, body, local_types)
            }
            _ => false,
        }
    }

    fn supports_cleanup_scalar_expr(
        &self,
        expr_id: hir::ExprId,
        body: &mir::MirBody,
        local_types: &HashMap<mir::LocalId, Ty>,
    ) -> bool {
        if let hir::ExprKind::Binary {
            left,
            op: BinaryOp::Assign,
            right,
        } = &self.input.hir.expr(expr_id).kind
        {
            return self.supports_cleanup_assignment_expr_as_scalar_kind(
                *left,
                *right,
                GuardScalarKind::Int,
                body,
                local_types,
            );
        }

        let Some(actual_ty) = self.input.typeck.expr_ty(expr_id) else {
            return false;
        };
        if !actual_ty.compatible_with(&Ty::Builtin(BuiltinType::Int)) {
            return false;
        }

        if let Some(source_expr) = self.literal_source_expr(expr_id) {
            return self.supports_cleanup_scalar_expr(source_expr, body, local_types);
        }

        match &self.input.hir.expr(expr_id).kind {
            hir::ExprKind::Integer(_)
            | hir::ExprKind::Name(_)
            | hir::ExprKind::Member { .. }
            | hir::ExprKind::Bracket { .. } => true,
            hir::ExprKind::Binary {
                left,
                op: BinaryOp::Assign,
                right,
            } => self.supports_cleanup_assignment_expr_as_scalar_kind(
                *left,
                *right,
                GuardScalarKind::Int,
                body,
                local_types,
            ),
            hir::ExprKind::Call { callee, args } => {
                self.supports_cleanup_call_expr(*callee, args, Some(actual_ty), body, local_types)
            }
            hir::ExprKind::Binary { left, op, right } => match op {
                BinaryOp::Add
                | BinaryOp::Sub
                | BinaryOp::Mul
                | BinaryOp::Div
                | BinaryOp::Rem
                | BinaryOp::BitOr
                | BinaryOp::BitXor
                | BinaryOp::BitAnd
                | BinaryOp::Shl
                | BinaryOp::Shr => {
                    self.supports_cleanup_scalar_expr(*left, body, local_types)
                        && self.supports_cleanup_scalar_expr(*right, body, local_types)
                }
                BinaryOp::AndAnd
                | BinaryOp::OrOr
                | BinaryOp::EqEq
                | BinaryOp::BangEq
                | BinaryOp::Lt
                | BinaryOp::LtEq
                | BinaryOp::Gt
                | BinaryOp::GtEq
                | BinaryOp::Assign => false,
            },
            hir::ExprKind::Unary {
                op: UnaryOp::Neg | UnaryOp::BitNot,
                expr,
            } => self.supports_cleanup_scalar_expr(*expr, body, local_types),
            hir::ExprKind::Unary {
                op: UnaryOp::Await,
                expr,
            } => {
                let Some(task_ty) = self.input.typeck.expr_ty(*expr) else {
                    return false;
                };
                let Ty::TaskHandle(result_ty) = task_ty else {
                    return false;
                };
                actual_ty.compatible_with(result_ty.as_ref())
                    && self.supports_cleanup_value_expr(*expr, task_ty, body, local_types)
            }
            hir::ExprKind::Block(block_id) | hir::ExprKind::Unsafe(block_id) => self
                .supports_cleanup_block_with_tail(
                    *block_id,
                    true,
                    false,
                    body,
                    local_types,
                    |this: &Self, tail, _, _, _| {
                        this.supports_cleanup_scalar_expr(tail, body, local_types)
                    },
                ),
            hir::ExprKind::Question(_) => false,
            hir::ExprKind::Cast { expr: inner, .. } => {
                self.supports_cleanup_scalar_expr(*inner, body, local_types)
            }
            _ => false,
        }
    }

    fn seed_expected_temp_from_operand(
        &self,
        body: &mir::MirBody,
        operand: &Operand,
        expected_ty: &Ty,
        local_types: &mut HashMap<mir::LocalId, Ty>,
    ) {
        let Operand::Place(place) = operand else {
            return;
        };
        if !place.projections.is_empty() {
            return;
        }
        self.seed_direct_temp_local_type(body, place.base, expected_ty, local_types);
    }

    fn seed_expected_temp_from_tuple_items(
        &self,
        body: &mir::MirBody,
        items: &[Operand],
        expected_ty: &Ty,
        local_types: &mut HashMap<mir::LocalId, Ty>,
    ) {
        let Ty::Tuple(expected_items) = expected_ty else {
            return;
        };
        for (item, expected_item_ty) in items.iter().zip(expected_items.iter()) {
            self.seed_expected_temp_from_operand(body, item, expected_item_ty, local_types);
        }
    }

    fn seed_expected_temp_from_array_items(
        &self,
        body: &mir::MirBody,
        items: &[Operand],
        expected_ty: &Ty,
        local_types: &mut HashMap<mir::LocalId, Ty>,
    ) {
        let Ty::Array { element, .. } = expected_ty else {
            return;
        };
        for item in items {
            self.seed_expected_temp_from_operand(body, item, element, local_types);
        }
    }

    fn seed_expected_temp_from_struct_fields(
        &self,
        body: &mir::MirBody,
        fields: &[mir::AggregateField],
        expected_ty: &Ty,
        local_types: &mut HashMap<mir::LocalId, Ty>,
    ) {
        let Ok(field_layouts) =
            self.struct_field_lowerings(expected_ty, Span::default(), "expected struct value type")
        else {
            return;
        };
        for field in fields {
            let Some(expected_field_ty) = field_layouts
                .iter()
                .find(|info| info.name == field.name)
                .map(|info| &info.ty)
            else {
                continue;
            };
            self.seed_expected_temp_from_operand(
                body,
                &field.value,
                expected_field_ty,
                local_types,
            );
        }
    }

    fn seed_direct_temp_local_type(
        &self,
        body: &mir::MirBody,
        local_id: mir::LocalId,
        expected_ty: &Ty,
        local_types: &mut HashMap<mir::LocalId, Ty>,
    ) {
        if !Self::is_useful_expected_temp_type(expected_ty) {
            return;
        }
        if local_types.contains_key(&local_id) {
            return;
        }
        if matches!(body.local(local_id).origin, LocalOrigin::Temp { .. }) {
            local_types.insert(local_id, expected_ty.clone());
        }
    }

    fn is_useful_expected_temp_type(ty: &Ty) -> bool {
        match ty {
            Ty::Unknown | Ty::Generic(_) => false,
            Ty::Builtin(_) => true,
            Ty::Array { element, .. } => Self::is_useful_expected_temp_type(element),
            Ty::Item { args, .. } | Ty::Import { args, .. } | Ty::Named { args, .. } => {
                args.iter().all(Self::is_useful_expected_temp_type)
            }
            Ty::Pointer { inner, .. } | Ty::TaskHandle(inner) => {
                Self::is_useful_expected_temp_type(inner)
            }
            Ty::Tuple(items) => items.iter().all(Self::is_useful_expected_temp_type),
            Ty::Callable { params, ret } => {
                params.iter().all(Self::is_useful_expected_temp_type)
                    && Self::is_useful_expected_temp_type(ret)
            }
        }
    }

    pub(crate) fn binding_local_for_pattern(
        &self,
        body: &mir::MirBody,
        pattern: hir::PatternId,
    ) -> Option<mir::LocalId> {
        let PatternKind::Binding(local) = pattern_kind(self.input.hir, pattern) else {
            return None;
        };
        body.local_ids().find(|candidate| {
            matches!(
                body.local(*candidate).origin,
                LocalOrigin::Binding(hir_local) if hir_local == *local
            )
        })
    }

    fn seed_local_types(
        &self,
        body: &mir::MirBody,
        signature: &FunctionSignature,
    ) -> HashMap<mir::LocalId, Ty> {
        let mut local_types = HashMap::new();

        for local_id in body.local_ids() {
            let local = body.local(local_id);
            let ty = match &local.origin {
                LocalOrigin::ReturnSlot => Some(signature.body_return_ty.clone()),
                LocalOrigin::Param { index } => {
                    signature.params.get(*index).map(|param| param.ty.clone())
                }
                LocalOrigin::CapturedParam { position, .. } => signature
                    .params
                    .get(*position)
                    .map(|param| param.ty.clone()),
                LocalOrigin::Binding(hir_local) => self
                    .input
                    .typeck
                    .local_ty(*hir_local)
                    .map(|ty| signature.specialize_ty(ty))
                    .map(|ty| {
                        // A binding declared by a package-qualified type name
                        // (`let value: qual.S`) is recorded by the type checker
                        // as `Ty::Named`, which has no layout; resolve it to the
                        // declaration the name's last segment identifies.
                        self.resolve_declared_struct_ty(Some(&ty)).unwrap_or(ty)
                    }),
                LocalOrigin::Receiver => signature.params.first().map(|param| param.ty.clone()),
                LocalOrigin::Temp { .. } => {
                    // A `static` place is not a temp even though it carries a
                    // temp origin: its value lives in the module global.
                    if let mir::LocalKind::Static { item } = local.kind {
                        self.input
                            .mir
                            .static_global(item)
                            .map(|global| global.ty.clone())
                    } else {
                        None
                    }
                }
            };

            if let Some(ty) = ty {
                local_types.insert(local_id, ty);
            }
        }

        local_types
    }

    fn collect_async_task_handles(
        &self,
        body: &mir::MirBody,
    ) -> HashMap<mir::LocalId, AsyncTaskHandleInfo> {
        let mut handles = HashMap::new();

        for block in body.blocks() {
            for statement_id in &block.statements {
                let statement = body.statement(*statement_id);
                let StatementKind::Assign { place, value } = &statement.kind else {
                    continue;
                };
                if !place.projections.is_empty() {
                    continue;
                }
                let Rvalue::Call { callee, .. } = value else {
                    continue;
                };
                let Some(function) = self.resolve_direct_callee_function(callee) else {
                    continue;
                };
                let Some(signature) = self.signatures.get(&function) else {
                    continue;
                };
                if !signature.is_async {
                    continue;
                }
                let Some(result_layout) = signature.async_result_layout.clone() else {
                    continue;
                };

                handles.insert(
                    place.base,
                    AsyncTaskHandleInfo {
                        result_ty: signature.body_return_ty.clone(),
                        result_layout,
                    },
                );
            }
        }

        handles
    }

    fn collect_task_handle_place_aliases(
        &self,
        body: &mir::MirBody,
        local_types: &HashMap<mir::LocalId, Ty>,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> HashMap<mir::LocalId, mir::Place> {
        let mut aliases = HashMap::new();

        for block in body.blocks() {
            for statement_id in &block.statements {
                let statement = body.statement(*statement_id);
                let StatementKind::BindPattern {
                    pattern,
                    source: Operand::Place(source_place),
                    mutable,
                } = &statement.kind
                else {
                    continue;
                };
                if *mutable {
                    continue;
                }
                let Some(binding_local) = self.binding_local_for_pattern(body, *pattern) else {
                    continue;
                };
                let Some(binding_ty) = local_types.get(&binding_local) else {
                    continue;
                };
                if !self.ty_contains_task_handles(binding_ty, statement.span, diagnostics) {
                    continue;
                }
                aliases.insert(binding_local, source_place.clone());
            }
        }

        aliases
    }

    fn ty_contains_task_handles(
        &self,
        ty: &Ty,
        span: Span,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> bool {
        self.ty_contains_task_handles_inner(ty, span, diagnostics, &mut Vec::new())
    }

    /// `visited` holds the aggregate instantiations on the path being walked, so a
    /// type that mentions itself through a raw pointer is answered once instead of
    /// being unfolded until the stack runs out.
    fn ty_contains_task_handles_inner(
        &self,
        ty: &Ty,
        span: Span,
        diagnostics: &mut Vec<Diagnostic>,
        visited: &mut Vec<(ItemId, Vec<Ty>)>,
    ) -> bool {
        match ty {
            Ty::TaskHandle(_) => true,
            Ty::Array { element, .. } | Ty::Pointer { inner: element, .. } => {
                self.ty_contains_task_handles_inner(element, span, diagnostics, visited)
            }
            Ty::Tuple(items) => items
                .iter()
                .any(|item| self.ty_contains_task_handles_inner(item, span, diagnostics, visited)),
            Ty::Item { item_id, args, .. } => match &self.input.hir.item(*item_id).kind {
                ItemKind::Struct(_) | ItemKind::Enum(_) => {
                    let key = (*item_id, args.clone());
                    if visited.contains(&key) {
                        return false;
                    }
                    visited.push(key.clone());
                    let contains = match &self.input.hir.item(*item_id).kind {
                        ItemKind::Struct(_) => {
                            match self.struct_field_lowerings(
                                ty,
                                span,
                                "task-handle alias analysis",
                            ) {
                                Ok(fields) => fields.iter().any(|field| {
                                    self.ty_contains_task_handles_inner(
                                        &field.ty,
                                        span,
                                        diagnostics,
                                        visited,
                                    )
                                }),
                                Err(error) => {
                                    diagnostics.push(error);
                                    false
                                }
                            }
                        }
                        _ => match self.enum_lowering(ty, span, "task-handle alias analysis") {
                            Ok(lowering) => lowering
                                .variants
                                .iter()
                                .flat_map(|variant| variant.fields.iter())
                                .any(|field| {
                                    self.ty_contains_task_handles_inner(
                                        &field.ty,
                                        span,
                                        diagnostics,
                                        visited,
                                    )
                                }),
                            Err(error) => {
                                diagnostics.push(error);
                                false
                            }
                        },
                    };
                    visited.pop();
                    contains
                }
                ItemKind::TypeAlias(alias) if args.is_empty() => {
                    let target_ty = lower_type(self.input.hir, self.input.resolution, alias.ty);
                    self.ty_contains_task_handles_inner(&target_ty, span, diagnostics, visited)
                }
                _ => false,
            },
            _ => false,
        }
    }

    /// Defense in depth for the type checker. A bare `none` lowers to a raw null pointer value, so
    /// landing it in a slot whose type is not a raw pointer would emit IR whose value type does not
    /// match the slot. Report that as unsupported instead of emitting mistyped IR.
    fn reject_none_in_non_pointer_slot(
        &self,
        operand: &Operand,
        expected_ty: Option<&Ty>,
        diagnostics: &mut Vec<Diagnostic>,
        span: Span,
    ) {
        if !matches!(operand, Operand::Constant(Constant::None)) {
            return;
        }
        let Some(expected_ty) = expected_ty else {
            return;
        };
        let expected_ty =
            transparent_backend_value_ty(self.input.hir, self.input.resolution, expected_ty);
        if is_pointer_ty(&expected_ty) {
            return;
        }
        diagnostics.push(unsupported(
            span,
            format!(
                "LLVM IR backend foundation does not support `none` in a non-pointer slot yet, found `{expected_ty}`"
            ),
        ));
    }
    fn infer_rvalue_type(
        &self,
        value: &Rvalue,
        expected_ty: Option<&Ty>,
        ctx: &mut TypeInferenceContext<'_>,
        span: Span,
    ) -> Option<Ty> {
        match value {
            Rvalue::TaskSpawn {
                callee,
                args,
                result_ty,
                ..
            } => {
                let _ = self.infer_operand_type(
                    ctx.body,
                    callee,
                    ctx.local_types,
                    ctx.async_task_handles,
                    ctx.diagnostics,
                    span,
                );
                for arg in args {
                    let _ = self.infer_operand_type(
                        ctx.body,
                        &arg.value,
                        ctx.local_types,
                        ctx.async_task_handles,
                        ctx.diagnostics,
                        span,
                    );
                }
                Some(Ty::TaskHandle(Box::new(result_ty.clone())))
            }
            Rvalue::Use(operand) => {
                self.reject_none_in_non_pointer_slot(operand, expected_ty, ctx.diagnostics, span);
                self.infer_operand_type(
                    ctx.body,
                    operand,
                    ctx.local_types,
                    ctx.async_task_handles,
                    ctx.diagnostics,
                    span,
                )
            }
            Rvalue::Question(operand) => self.infer_operand_type(
                ctx.body,
                operand,
                ctx.local_types,
                ctx.async_task_handles,
                ctx.diagnostics,
                span,
            ),
            Rvalue::Cast { ty, .. } => Some(ty.clone()),
            Rvalue::SizeOf { .. } => Some(Ty::Builtin(BuiltinType::Int)),
            Rvalue::Call {
                callee,
                args,
                type_arguments,
                length_arguments,
            } => {
                if let Some(function) = self.resolve_direct_callee_function(callee) {
                    // 泛型体里的 bound 方法调用在 MIR 里是 `TraitMethod`。
                    // 这个上下文已按实例化代入泛型，先按 receiver 的具体类型
                    // 解析成具体方法（RFC §5），再照常查签名。
                    let function = if matches!(function, FunctionRef::TraitMethod { .. }) {
                        let receiver_ty = args.first().and_then(|receiver| {
                            self.infer_operand_type(
                                ctx.body,
                                &receiver.value,
                                ctx.local_types,
                                ctx.async_task_handles,
                                &mut Vec::new(),
                                span,
                            )
                        });
                        self.resolve_bound_callee(function, receiver_ty.as_ref())
                    } else {
                        function
                    };
                    // The call is written in the generic body's terms: its type
                    // arguments may still name this body's parameters, and only
                    // the instantiation substitutes them out.
                    let type_arguments = type_arguments
                        .iter()
                        .map(|argument| {
                            crate::layout::substitute_generic_names(argument, ctx.substitutions)
                        })
                        .collect::<Vec<_>>();
                    let length_arguments = length_arguments
                        .iter()
                        .map(|argument| {
                            crate::layout::specialize_length_argument(argument, ctx.lengths)
                        })
                        .collect::<Vec<_>>();
                    let Some(signature) = self.signature_for_call(
                        &function,
                        &type_arguments,
                        &length_arguments,
                        || {
                            let receiver = args.first()?;
                            self.infer_operand_type(
                                ctx.body,
                                &receiver.value,
                                ctx.local_types,
                                ctx.async_task_handles,
                                &mut Vec::new(),
                                span,
                            )
                        },
                        expected_ty,
                    ) else {
                        ctx.diagnostics.push(unsupported(
                            span,
                            "LLVM IR backend foundation could not pick an instantiation for this direct call",
                        ));
                        return None;
                    };

                    let Some(ordered_args) = self.ordered_call_args(args, signature) else {
                        ctx.diagnostics.push(unsupported(
                            span,
                            "LLVM IR backend foundation could not map call arguments to direct callee parameters",
                        ));
                        return None;
                    };

                    for arg in ordered_args {
                        let _ = self.infer_operand_type(
                            ctx.body,
                            &arg.value,
                            ctx.local_types,
                            ctx.async_task_handles,
                            ctx.diagnostics,
                            span,
                        );
                    }

                    if signature.is_async {
                        None
                    } else {
                        Some(signature.return_ty.clone())
                    }
                } else {
                    let Some(callee_ty) = self.infer_operand_type(
                        ctx.body,
                        callee,
                        ctx.local_types,
                        ctx.async_task_handles,
                        ctx.diagnostics,
                        span,
                    ) else {
                        return None;
                    };
                    let Ty::Callable { params, ret } = callee_ty else {
                        ctx.diagnostics.push(unsupported(
                            span,
                            "LLVM IR backend foundation only supports direct resolved function calls or callable operands",
                        ));
                        return None;
                    };
                    if args.iter().any(|arg| arg.name.is_some()) || args.len() != params.len() {
                        ctx.diagnostics.push(unsupported(
                            span,
                            "LLVM IR backend foundation could not map call arguments to callable parameters",
                        ));
                        return None;
                    }

                    for (arg, param_ty) in args.iter().zip(params.iter()) {
                        let _ = self.infer_operand_type(
                            ctx.body,
                            &arg.value,
                            ctx.local_types,
                            ctx.async_task_handles,
                            ctx.diagnostics,
                            span,
                        );
                        let _ = param_ty;
                    }

                    Some(ret.as_ref().clone())
                }
            }
            Rvalue::Binary {
                left,
                op: BinaryOp::Assign,
                right,
            } => {
                let Operand::Place(place) = left else {
                    ctx.diagnostics.push(unsupported(
                        span,
                        "LLVM IR backend foundation currently requires assignment expressions to target a mutable place",
                    ));
                    return None;
                };
                let target_ty = self.assignment_place_type(
                    ctx.body,
                    place,
                    ctx.local_types,
                    ctx.async_task_handles,
                    span,
                    ctx.diagnostics,
                )?;
                let value_ty = self.infer_operand_type(
                    ctx.body,
                    right,
                    ctx.local_types,
                    ctx.async_task_handles,
                    ctx.diagnostics,
                    span,
                )?;
                if !backend_value_compatible(
                    self.input.hir,
                    self.input.resolution,
                    &target_ty,
                    &value_ty,
                ) {
                    ctx.diagnostics.push(unsupported(
                        span,
                        "LLVM IR backend foundation currently requires assignment expressions to store a value compatible with the target place",
                    ));
                    return None;
                }
                Some(target_ty)
            }
            // M4.1：`String + String` 由后端直接发射 malloc/memcpy，结果类型固定
            // 是 `String`；两个操作数必须已经归一化成 `String`。
            Rvalue::StringConcat { left, right } => {
                let left_ty = self.infer_operand_type(
                    ctx.body,
                    left,
                    ctx.local_types,
                    ctx.async_task_handles,
                    ctx.diagnostics,
                    span,
                )?;
                let right_ty = self.infer_operand_type(
                    ctx.body,
                    right,
                    ctx.local_types,
                    ctx.async_task_handles,
                    ctx.diagnostics,
                    span,
                )?;
                self.validate_string_concat_operands(&left_ty, &right_ty, span, ctx.diagnostics)
            }
            Rvalue::Binary { left, op, right } => {
                let left_ty = self.infer_operand_type(
                    ctx.body,
                    left,
                    ctx.local_types,
                    ctx.async_task_handles,
                    ctx.diagnostics,
                    span,
                )?;
                let right_ty = self.infer_operand_type(
                    ctx.body,
                    right,
                    ctx.local_types,
                    ctx.async_task_handles,
                    ctx.diagnostics,
                    span,
                )?;
                self.validate_binary_operands(*op, &left_ty, &right_ty, span, ctx.diagnostics)
            }
            Rvalue::Unary { op, operand } => match op {
                UnaryOp::Not => {
                    let operand_ty = self.infer_operand_type(
                        ctx.body,
                        operand,
                        ctx.local_types,
                        ctx.async_task_handles,
                        ctx.diagnostics,
                        span,
                    )?;
                    if backend_value_is_bool(self.input.hir, self.input.resolution, &operand_ty) {
                        Some(Ty::Builtin(BuiltinType::Bool))
                    } else {
                        ctx.diagnostics.push(unsupported(
                            span,
                            "LLVM IR backend foundation only supports `!` on `Bool` operands",
                        ));
                        None
                    }
                }
                UnaryOp::Neg => {
                    let operand_ty = self.infer_operand_type(
                        ctx.body,
                        operand,
                        ctx.local_types,
                        ctx.async_task_handles,
                        ctx.diagnostics,
                        span,
                    )?;
                    let operand_ty = transparent_backend_value_ty(
                        self.input.hir,
                        self.input.resolution,
                        &operand_ty,
                    );
                    if is_numeric_ty(&operand_ty) {
                        Some(operand_ty)
                    } else {
                        ctx.diagnostics.push(unsupported(
                            span,
                            "LLVM IR backend foundation only supports numeric negation",
                        ));
                        None
                    }
                }
                UnaryOp::BitNot => {
                    let operand_ty = self.infer_operand_type(
                        ctx.body,
                        operand,
                        ctx.local_types,
                        ctx.async_task_handles,
                        ctx.diagnostics,
                        span,
                    )?;
                    let operand_ty = transparent_backend_value_ty(
                        self.input.hir,
                        self.input.resolution,
                        &operand_ty,
                    );
                    if is_integer_ty(&operand_ty) {
                        Some(operand_ty)
                    } else {
                        ctx.diagnostics.push(unsupported(
                            span,
                            format!(
                                "LLVM IR backend foundation only supports bitwise negation on integer operands, found `{operand_ty}`"
                            ),
                        ));
                        None
                    }
                }
                UnaryOp::Await => {
                    if !self.has_runtime_hook(RuntimeHook::TaskAwait) {
                        ctx.diagnostics.push(unsupported(
                                span,
                                "LLVM IR backend foundation requires the `task-await` runtime hook before lowering `await` expressions",
                            ));
                        return None;
                    }
                    if !self.has_runtime_hook(RuntimeHook::TaskResultRelease) {
                        ctx.diagnostics.push(unsupported(
                                span,
                                "LLVM IR backend foundation requires the `task-result-release` runtime hook before lowering `await` expressions",
                            ));
                        return None;
                    }

                    let Operand::Place(place) = operand else {
                        ctx.diagnostics.push(unsupported(
                            span,
                            "LLVM IR backend foundation currently requires `await` operands to lower through a task-handle place",
                        ));
                        return None;
                    };
                    let Some(operand_ty) = self.infer_operand_type(
                        ctx.body,
                        operand,
                        ctx.local_types,
                        ctx.async_task_handles,
                        ctx.diagnostics,
                        span,
                    ) else {
                        return None;
                    };
                    if !place.projections.is_empty() && !matches!(operand_ty, Ty::TaskHandle(_)) {
                        ctx.diagnostics.push(unsupported(
                            span,
                            "LLVM IR backend foundation does not support field or index projections yet",
                        ));
                        return None;
                    }

                    match operand_ty {
                        Ty::TaskHandle(result_ty) => Some(*result_ty),
                        _ => {
                            ctx.diagnostics.push(unsupported(
                                span,
                                "LLVM IR backend foundation could not resolve the async task handle consumed by `await`",
                            ));
                            None
                        }
                    }
                }
                UnaryOp::Spawn => {
                    if !self.has_runtime_hook(RuntimeHook::ExecutorSpawn) {
                        ctx.diagnostics.push(unsupported(
                            span,
                            "LLVM IR backend foundation requires the `executor-spawn` runtime hook before lowering `spawn` expressions",
                        ));
                        return None;
                    }

                    let Operand::Place(place) = operand else {
                        ctx.diagnostics.push(unsupported(
                            span,
                            "LLVM IR backend foundation currently requires `spawn` operands to lower through a task-handle place",
                        ));
                        return None;
                    };
                    let Some(operand_ty) = self.infer_operand_type(
                        ctx.body,
                        operand,
                        ctx.local_types,
                        ctx.async_task_handles,
                        ctx.diagnostics,
                        span,
                    ) else {
                        return None;
                    };
                    if !place.projections.is_empty() && !matches!(operand_ty, Ty::TaskHandle(_)) {
                        ctx.diagnostics.push(unsupported(
                            span,
                            "LLVM IR backend foundation does not support field or index projections yet",
                        ));
                        return None;
                    }

                    match operand_ty {
                        Ty::TaskHandle(result_ty) => Some(Ty::TaskHandle(result_ty)),
                        _ => {
                            ctx.diagnostics.push(unsupported(
                                span,
                                "LLVM IR backend foundation could not resolve the async task handle consumed by `spawn`",
                            ));
                            None
                        }
                    }
                }
                UnaryOp::Deref => {
                    let operand_ty = self.infer_operand_type(
                        ctx.body,
                        operand,
                        ctx.local_types,
                        ctx.async_task_handles,
                        ctx.diagnostics,
                        span,
                    )?;
                    match transparent_backend_value_ty(
                        self.input.hir,
                        self.input.resolution,
                        &operand_ty,
                    ) {
                        Ty::Pointer { inner, .. } => Some(*inner),
                        _ => {
                            ctx.diagnostics.push(unsupported(
                                span,
                                "LLVM IR backend foundation only supports dereferencing raw pointers",
                            ));
                            None
                        }
                    }
                }
                UnaryOp::AddressOf => {
                    let operand_ty = self.infer_operand_type(
                        ctx.body,
                        operand,
                        ctx.local_types,
                        ctx.async_task_handles,
                        ctx.diagnostics,
                        span,
                    )?;
                    Some(Ty::Pointer {
                        is_const: false,
                        inner: Box::new(operand_ty),
                    })
                }
            },
            Rvalue::Tuple(items) => {
                let mut item_types = Vec::with_capacity(items.len());
                for item in items {
                    item_types.push(self.infer_operand_type(
                        ctx.body,
                        item,
                        ctx.local_types,
                        ctx.async_task_handles,
                        ctx.diagnostics,
                        span,
                    )?);
                }
                Some(Ty::Tuple(item_types))
            }
            Rvalue::Array(items) => self.infer_array_rvalue_type(items, expected_ty, ctx, span),
            Rvalue::RepeatArray { value, len } => {
                self.infer_repeat_array_rvalue_type(value, len, expected_ty, ctx, span)
            }
            Rvalue::AggregateTupleStruct { path, items } => {
                self.infer_tuple_struct_rvalue_type(path, items, expected_ty, ctx, span)
            }
            Rvalue::AggregateStruct { path, fields } => {
                self.infer_struct_rvalue_type(path, fields, expected_ty, ctx, span)
            }
            Rvalue::Closure { closure } => {
                let closure = ctx.body.closure(*closure);
                if closure.lowered_body.is_none() {
                    ctx.diagnostics
                        .push(self.cannot_lower_capturing_closure_diagnostic(closure.span));
                    None
                } else {
                    self.input.typeck.expr_ty(closure.expr).cloned()
                }
            }
            Rvalue::OpaqueExpr(_) => {
                ctx.diagnostics.push(unsupported(
                    span,
                    "LLVM IR backend foundation encountered an opaque expression that still needs MIR elaboration",
                ));
                None
            }
        }
    }

    fn infer_struct_rvalue_type(
        &self,
        path: &ql_ast::Path,
        fields: &[mir::AggregateField],
        expected_ty: Option<&Ty>,
        ctx: &mut TypeInferenceContext<'_>,
        span: Span,
    ) -> Option<Ty> {
        let struct_ty = expected_ty
            .filter(|ty| matches!(ty, Ty::Item { .. }))
            .map(|ty| transparent_backend_value_ty(self.input.hir, self.input.resolution, ty))
            .or_else(|| self.resolve_local_struct_path(path))
            .or_else(|| self.resolve_declared_struct_ty(expected_ty));
        let Some(struct_ty) = struct_ty else {
            ctx.diagnostics.push(unsupported(
                span,
                "LLVM IR backend foundation could not resolve the struct type for this aggregate value",
            ));
            return None;
        };

        let field_layouts = match &struct_ty {
            Ty::Item { item_id, .. } => match &self.input.hir.item(*item_id).kind {
                ItemKind::Struct(_) => {
                    match self.struct_field_lowerings(&struct_ty, span, "struct value type") {
                        Ok(layouts) => layouts,
                        Err(error) => {
                            ctx.diagnostics.push(error);
                            return None;
                        }
                    }
                }
                ItemKind::Enum(_) => {
                    let enum_lowering =
                        match self.enum_lowering(&struct_ty, span, "enum value type") {
                            Ok(lowering) => lowering,
                            Err(error) => {
                                ctx.diagnostics.push(error);
                                return None;
                            }
                        };
                    let (_, variant) = match self.enum_variant_lowering_for_path(
                        &enum_lowering,
                        path,
                        &struct_ty,
                        span,
                        "enum value type",
                    ) {
                        Ok(variant) => variant,
                        Err(error) => {
                            ctx.diagnostics.push(error);
                            return None;
                        }
                    };
                    if variant.fields.iter().any(|field| field.name.is_none()) {
                        ctx.diagnostics.push(unsupported(
                            span,
                            "LLVM IR backend foundation only supports enum struct-variant literals here",
                        ));
                        return None;
                    }
                    variant
                        .fields
                        .iter()
                        .map(|field| StructFieldLowering {
                            name: field.name.clone().expect("checked named enum field"),
                            ty: field.ty.clone(),
                            llvm_ty: field.llvm_ty.clone(),
                        })
                        .collect()
                }
                _ => {
                    ctx.diagnostics.push(unsupported(
                        span,
                        "LLVM IR backend foundation could not resolve the struct type for this aggregate value",
                    ));
                    return None;
                }
            },
            _ => {
                ctx.diagnostics.push(unsupported(
                    span,
                    "LLVM IR backend foundation could not resolve the struct type for this aggregate value",
                ));
                return None;
            }
        };

        for field in fields {
            let Some(expected_field) = field_layouts.iter().find(|info| info.name == field.name)
            else {
                ctx.diagnostics.push(unsupported(
                    span,
                    "LLVM IR backend foundation encountered a struct field that was not present in the lowered declaration",
                ));
                continue;
            };
            let Some(actual_ty) = self.infer_operand_type(
                ctx.body,
                &field.value,
                ctx.local_types,
                ctx.async_task_handles,
                ctx.diagnostics,
                span,
            ) else {
                continue;
            };
            if !backend_value_compatible(
                self.input.hir,
                self.input.resolution,
                &expected_field.ty,
                &actual_ty,
            ) {
                ctx.diagnostics.push(unsupported(
                    span,
                    "LLVM IR backend foundation encountered a struct field value whose lowered type did not match the declaration",
                ));
            }
        }

        Some(struct_ty)
    }

    fn infer_tuple_struct_rvalue_type(
        &self,
        path: &ql_ast::Path,
        items: &[Operand],
        expected_ty: Option<&Ty>,
        ctx: &mut TypeInferenceContext<'_>,
        span: Span,
    ) -> Option<Ty> {
        let enum_ty = expected_ty
            .filter(|ty| matches!(ty, Ty::Item { .. }))
            .map(|ty| transparent_backend_value_ty(self.input.hir, self.input.resolution, ty))
            // `try_join` 的结果类型是 `std.option.Option[T]` 的导入拼写；调用点
            // 写了 `use std.option.Option as Option` 时按导入模块解析出枚举项。
            .or_else(|| self.resolve_declared_enum_ty(expected_ty))
            .or_else(|| self.resolve_local_struct_path(path));
        let Some(enum_ty) = enum_ty else {
            ctx.diagnostics.push(unsupported(
                span,
                "LLVM IR backend foundation could not resolve the enum type for this aggregate value",
            ));
            return None;
        };

        let enum_lowering = match self.enum_lowering(&enum_ty, span, "enum value type") {
            Ok(lowering) => lowering,
            Err(error) => {
                ctx.diagnostics.push(error);
                return None;
            }
        };
        let (_, variant) = match self.enum_variant_lowering_for_path(
            &enum_lowering,
            path,
            &enum_ty,
            span,
            "enum value type",
        ) {
            Ok(variant) => variant,
            Err(error) => {
                ctx.diagnostics.push(error);
                return None;
            }
        };
        if variant.fields.iter().any(|field| field.name.is_some()) {
            ctx.diagnostics.push(unsupported(
                span,
                "LLVM IR backend foundation only supports enum unit/tuple-variant literals here",
            ));
            return None;
        }
        if items.len() != variant.fields.len() {
            ctx.diagnostics.push(unsupported(
                span,
                "LLVM IR backend foundation encountered an enum variant literal with the wrong arity",
            ));
            return None;
        }

        for (item, expected_field) in items.iter().zip(variant.fields.iter()) {
            let Some(actual_ty) = self.infer_operand_type(
                ctx.body,
                item,
                ctx.local_types,
                ctx.async_task_handles,
                ctx.diagnostics,
                span,
            ) else {
                continue;
            };
            if !backend_value_compatible(
                self.input.hir,
                self.input.resolution,
                &expected_field.ty,
                &actual_ty,
            ) && !ql_typeck::same_valueless_value(&expected_field.ty, &actual_ty)
            {
                ctx.diagnostics.push(unsupported(
                    span,
                    "LLVM IR backend foundation encountered an enum variant value whose lowered type did not match the declaration",
                ));
            }
        }

        Some(enum_ty)
    }

    fn infer_array_rvalue_type(
        &self,
        items: &[Operand],
        expected_ty: Option<&Ty>,
        ctx: &mut TypeInferenceContext<'_>,
        span: Span,
    ) -> Option<Ty> {
        let expected_array = match expected_ty {
            Some(Ty::Array { element, len }) => Some((element.as_ref().clone(), len.clone())),
            _ => None,
        };
        if let Some((_, expected_len)) = expected_array.as_ref()
            && let Some(expected_len) = known_array_len(expected_len)
            && items.len() != expected_len
        {
            ctx.diagnostics.push(unsupported(
                span,
                "LLVM IR backend foundation encountered an array literal whose length no longer matches the expected array type",
            ));
            return None;
        }
        if items.is_empty() && expected_array.is_none() {
            ctx.diagnostics.push(unsupported(
                span,
                "LLVM IR backend foundation cannot infer the element type of an empty array literal without an expected array type",
            ));
            return None;
        }

        let mut element_ty = expected_array
            .as_ref()
            .map(|(element, _)| element.clone())
            .unwrap_or(Ty::Unknown);
        for item in items {
            let item_ty = self.infer_operand_type(
                ctx.body,
                item,
                ctx.local_types,
                ctx.async_task_handles,
                ctx.diagnostics,
                span,
            )?;

            if expected_array.is_none() && element_ty.is_unknown() && !item_ty.is_unknown() {
                element_ty = item_ty;
                continue;
            }

            if item_ty.is_unknown() {
                continue;
            }

            let expected_element = expected_array
                .as_ref()
                .map(|(element, _)| element)
                .unwrap_or(&element_ty);
            if !backend_value_compatible(
                self.input.hir,
                self.input.resolution,
                expected_element,
                &item_ty,
            ) {
                ctx.diagnostics.push(unsupported(
                    span,
                    "LLVM IR backend foundation currently requires array literals to lower to one compatible element type",
                ));
                return None;
            }
        }

        if element_ty.is_unknown() {
            ctx.diagnostics.push(unsupported(
                span,
                "LLVM IR backend foundation could not resolve the element type of this array literal",
            ));
            return None;
        }

        Some(Ty::Array {
            element: Box::new(element_ty),
            len: TyArrayLen::Known(items.len()),
        })
    }

    fn infer_repeat_array_rvalue_type(
        &self,
        value: &Operand,
        len: &hir::ArrayLen,
        expected_ty: Option<&Ty>,
        ctx: &mut TypeInferenceContext<'_>,
        span: Span,
    ) -> Option<Ty> {
        let expected_array = match expected_ty {
            Some(Ty::Array { element, len }) => Some((element.as_ref().clone(), len.clone())),
            _ => None,
        };
        let repeat_len = match len {
            hir::ArrayLen::Known(len) => TyArrayLen::Known(*len),
            // 重复数组字面量 `[value; N]` 的长度可能是外层的长度参数：这个体已经
            // 按实例化渲染，`N` 必须落成具体数字，否则本地类型无法给出布局。
            hir::ArrayLen::Generic(name) => ctx
                .lengths
                .get(name.as_str())
                .map(|len| TyArrayLen::Known(*len))
                .unwrap_or_else(|| TyArrayLen::Generic(name.clone())),
        };
        if let Some((_, expected_len)) = expected_array.as_ref()
            && !expected_len.compatible_with(&repeat_len)
        {
            ctx.diagnostics.push(unsupported(
                span,
                "LLVM IR backend foundation encountered a repeat-array literal whose length no longer matches the expected array type",
            ));
            return None;
        }

        let value_ty = self.infer_operand_type(
            ctx.body,
            value,
            ctx.local_types,
            ctx.async_task_handles,
            ctx.diagnostics,
            span,
        )?;
        let element_ty = expected_array
            .as_ref()
            .map(|(element, _)| element.clone())
            .unwrap_or_else(|| value_ty.clone());
        if !backend_value_compatible(
            self.input.hir,
            self.input.resolution,
            &element_ty,
            &value_ty,
        ) {
            ctx.diagnostics.push(unsupported(
                span,
                "LLVM IR backend foundation currently requires repeat-array values to match the expected element type",
            ));
            return None;
        }

        Some(Ty::Array {
            element: Box::new(element_ty),
            len: repeat_len,
        })
    }

    fn infer_operand_type(
        &self,
        body: &mir::MirBody,
        operand: &Operand,
        local_types: &HashMap<mir::LocalId, Ty>,
        async_task_handles: &HashMap<mir::LocalId, AsyncTaskHandleInfo>,
        diagnostics: &mut Vec<Diagnostic>,
        span: Span,
    ) -> Option<Ty> {
        match operand {
            Operand::Place(place) => self.infer_place_type(
                body,
                place,
                local_types,
                async_task_handles,
                diagnostics,
                span,
            ),
            Operand::Constant(constant) => match constant {
                Constant::Integer { ty, .. } => Some(Ty::Builtin(*ty)),
                Constant::String { .. } => Some(Ty::Builtin(BuiltinType::String)),
                Constant::Bool(_) => Some(Ty::Builtin(BuiltinType::Bool)),
                Constant::Void => Some(void_ty()),
                Constant::Function { function, .. } => {
                    self.infer_function_value_type(*function, diagnostics, span)
                }
                Constant::Item { item, .. } => match &self.input.hir.item(*item).kind {
                    ItemKind::Const(_) | ItemKind::Static(_) => {
                        self.infer_const_or_static_item_type(*item, diagnostics, span)
                    }
                    _ => {
                        diagnostics.push(unsupported(
                            span,
                            "LLVM IR backend foundation does not support item values here",
                        ));
                        None
                    }
                },
                Constant::None => Some(Ty::Pointer {
                    is_const: true,
                    inner: Box::new(Ty::Unknown),
                }),
                Constant::Import(path) => local_item_for_import_path(self.input.hir, path)
                    .and_then(|item_id| match &self.input.hir.item(item_id).kind {
                        ItemKind::Function(_) => self.infer_function_value_type(
                            FunctionRef::Item(item_id),
                            diagnostics,
                            span,
                        ),
                        ItemKind::Const(_) | ItemKind::Static(_) => {
                            self.infer_const_or_static_item_type(item_id, diagnostics, span)
                        }
                        _ => None,
                    })
                    .or_else(|| {
                        // The import path of an item this module declares
                        // nowhere: the bridge that carries it to the consumer
                        // named it differently (or not at all), so there is no
                        // item to lower here. Naming the item is the part a
                        // reader can act on -- the message itself only reports
                        // that the bridge is missing one.
                        let imported = path.segments.join(".");
                        diagnostics.push(unsupported(
                            span,
                            format!(
                                "LLVM IR backend foundation does not support imported value lowering yet: `{imported}` has no declaration in this module"
                            ),
                        ));
                        None
                    }),
                Constant::ArrayLength(_) => {
                    // 长度参数是 `Int` 类型的值；具体数字由实例化决定，渲染时折叠。
                    Some(Ty::Builtin(BuiltinType::Int))
                }
                Constant::UnresolvedName(_) => {
                    diagnostics.push(unsupported(
                        span,
                        "LLVM IR backend foundation cannot lower unresolved names",
                    ));
                    None
                }
            },
        }
    }

    pub(crate) fn infer_place_type(
        &self,
        body: &mir::MirBody,
        place: &Place,
        local_types: &HashMap<mir::LocalId, Ty>,
        async_task_handles: &HashMap<mir::LocalId, AsyncTaskHandleInfo>,
        diagnostics: &mut Vec<Diagnostic>,
        span: Span,
    ) -> Option<Ty> {
        let mut current_ty = self.resolve_place_base_type(
            body,
            place,
            local_types,
            async_task_handles,
            diagnostics,
            span,
        )?;

        for projection in &place.projections {
            if let mir::ProjectionElem::Index(index) = projection {
                let index_ty = self.infer_operand_type(
                    body,
                    index,
                    local_types,
                    async_task_handles,
                    diagnostics,
                    span,
                )?;
                if !index_ty.is_unknown()
                    && !backend_value_compatible(
                        self.input.hir,
                        self.input.resolution,
                        &Ty::Builtin(BuiltinType::Int),
                        &index_ty,
                    )
                {
                    diagnostics.push(unsupported(
                        span,
                        format!(
                            "LLVM IR backend foundation currently requires index projections to use `Int`, found `{index_ty}`"
                        ),
                    ));
                    return None;
                }
            }

            let step = match self.resolve_projection_step(&current_ty, projection, span) {
                Ok(step) => step,
                Err(error) => {
                    diagnostics.push(error);
                    return None;
                }
            };
            current_ty = step.output_ty();
        }

        Some(current_ty)
    }

    fn resolve_place_base_type(
        &self,
        body: &mir::MirBody,
        place: &Place,
        local_types: &HashMap<mir::LocalId, Ty>,
        async_task_handles: &HashMap<mir::LocalId, AsyncTaskHandleInfo>,
        diagnostics: &mut Vec<Diagnostic>,
        span: Span,
    ) -> Option<Ty> {
        local_types.get(&place.base).cloned().or_else(|| {
            if let Some(handle) = async_task_handles.get(&place.base) {
                return Some(Ty::TaskHandle(Box::new(handle.result_ty.clone())));
            }
            if diagnostics.is_empty() {
                diagnostics.push(
                    Diagnostic::error(format!(
                        "could not resolve LLVM type for local `{}`",
                        body.local(place.base).name
                    ))
                    .with_label(Label::new(span)),
                );
            }
            None
        })
    }

    pub(crate) fn resolve_projection_step(
        &self,
        current_ty: &Ty,
        projection: &mir::ProjectionElem,
        span: Span,
    ) -> Result<ResolvedProjectionStep, Diagnostic> {
        match projection {
            mir::ProjectionElem::Field(field) => {
                let (index, field) = self.struct_field_projection(current_ty, field, span)?;
                Ok(ResolvedProjectionStep::Field {
                    index,
                    ty: field.ty,
                })
            }
            mir::ProjectionElem::TupleIndex(index) => match current_ty {
                Ty::Tuple(items) => items
                    .get(*index)
                    .cloned()
                    .map(|ty| ResolvedProjectionStep::TupleIndex { index: *index, ty })
                    .ok_or_else(|| {
                        unsupported(
                            span,
                            format!(
                                "LLVM IR backend foundation could not project tuple index `{index}` from `{current_ty}`"
                            ),
                        )
                    }),
                _ => Err(unsupported(
                    span,
                    format!(
                        "LLVM IR backend foundation does not support tuple projection on `{current_ty}` yet"
                    ),
                )),
            },
            mir::ProjectionElem::Index(index) => match current_ty {
                Ty::Array { element, .. } => Ok(ResolvedProjectionStep::ArrayIndex {
                    ty: element.as_ref().clone(),
                }),
                // A `String` is a byte buffer: the projection reads one byte and
                // widens it, so the place's LLVM type is `i64`, not `i8`.
                Ty::Builtin(BuiltinType::String) => Ok(ResolvedProjectionStep::StringByte {
                    ty: Ty::Builtin(BuiltinType::Int),
                }),
                Ty::Tuple(items) => {
                    let index = self.parse_tuple_projection_index(index, current_ty, span)?;
                    items.get(index).cloned().map_or_else(
                        || {
                            Err(unsupported(
                                span,
                                format!(
                                    "LLVM IR backend foundation could not project tuple index `{index}` from `{current_ty}`"
                                ),
                            ))
                        },
                        |ty| Ok(ResolvedProjectionStep::TupleIndex { index, ty }),
                    )
                }
                _ => Err(unsupported(
                    span,
                    format!(
                        "LLVM IR backend foundation does not support index projection on `{current_ty}` yet"
                    ),
                )),
            },
            mir::ProjectionElem::Deref => match current_ty {
                Ty::Pointer { inner, .. } => Ok(ResolvedProjectionStep::PointerDeref {
                    ty: inner.as_ref().clone(),
                }),
                _ => Err(unsupported(
                    span,
                    format!(
                        "LLVM IR backend foundation does not support dereference projection on `{current_ty}` yet"
                    ),
                )),
            },
        }
    }

    fn struct_field_projection(
        &self,
        ty: &Ty,
        field: &str,
        span: Span,
    ) -> Result<(usize, StructFieldLowering), Diagnostic> {
        let fields = self.struct_field_lowerings(ty, span, "field projection")?;
        fields
            .into_iter()
            .enumerate()
            .find(|(_, candidate)| candidate.name == field)
            .ok_or_else(|| {
                unsupported(
                    span,
                    format!(
                        "LLVM IR backend foundation could not resolve field `{field}` on `{ty}`"
                    ),
                )
            })
    }

    fn parse_tuple_projection_index(
        &self,
        index: &Operand,
        current_ty: &Ty,
        span: Span,
    ) -> Result<usize, Diagnostic> {
        let raw = match index {
            Operand::Constant(Constant::Integer { value: raw, .. }) => raw.as_str(),
            Operand::Constant(Constant::Item { item, .. }) => {
                let Some(value) = const_or_static_item_integer_literal(
                    self.input.hir,
                    self.input.resolution,
                    *item,
                ) else {
                    return Err(unsupported(
                        span,
                        format!(
                            "LLVM IR backend foundation currently requires tuple projection on `{current_ty}` to use an integer literal index"
                        ),
                    ));
                };
                return ql_ast::parse_usize_literal(&value.to_string()).ok_or_else(|| {
                    unsupported(
                        span,
                        format!(
                            "LLVM IR backend foundation currently requires tuple projection on `{current_ty}` to use a non-negative integer literal index"
                        ),
                    )
                });
            }
            Operand::Constant(Constant::Import(path)) => {
                let Some(item_id) = local_item_for_import_path(self.input.hir, path) else {
                    return Err(unsupported(
                        span,
                        format!(
                            "LLVM IR backend foundation currently requires tuple projection on `{current_ty}` to use an integer literal index"
                        ),
                    ));
                };
                let Some(value) = const_or_static_item_integer_literal(
                    self.input.hir,
                    self.input.resolution,
                    item_id,
                ) else {
                    return Err(unsupported(
                        span,
                        format!(
                            "LLVM IR backend foundation currently requires tuple projection on `{current_ty}` to use an integer literal index"
                        ),
                    ));
                };
                return ql_ast::parse_usize_literal(&value.to_string()).ok_or_else(|| {
                    unsupported(
                        span,
                        format!(
                            "LLVM IR backend foundation currently requires tuple projection on `{current_ty}` to use a non-negative integer literal index"
                        ),
                    )
                });
            }
            _ => {
                return Err(unsupported(
                    span,
                    format!(
                        "LLVM IR backend foundation currently requires tuple projection on `{current_ty}` to use an integer literal index"
                    ),
                ));
            }
        };

        ql_ast::parse_usize_literal(raw).ok_or_else(|| {
            unsupported(
                span,
                format!(
                    "LLVM IR backend foundation currently requires tuple projection on `{current_ty}` to use a non-negative integer literal index"
                ),
            )
        })
    }

    /// 校验 M4.1 的 `String + String`：两侧必须是（透明别名归一化后的）
    /// `String`，结果也按 `String` 记账。类型检查已经保证正常程序只有这一种
    /// 组合能走到这里；这个校验兜住泛型实例化/透明别名等后端才看得见的形状。
    fn validate_string_concat_operands(
        &self,
        left_ty: &Ty,
        right_ty: &Ty,
        span: Span,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Option<Ty> {
        let left_ty = transparent_backend_value_ty(self.input.hir, self.input.resolution, left_ty);
        let right_ty =
            transparent_backend_value_ty(self.input.hir, self.input.resolution, right_ty);
        let string_ty = Ty::Builtin(BuiltinType::String);
        if left_ty == string_ty && right_ty == string_ty {
            Some(string_ty)
        } else {
            diagnostics.push(unsupported(
                span,
                format!(
                    "LLVM IR backend foundation only supports `String + String` concatenation, found `{left_ty}` and `{right_ty}`"
                ),
            ));
            None
        }
    }

    fn validate_binary_operands(
        &self,
        op: BinaryOp,
        left_ty: &Ty,
        right_ty: &Ty,
        span: Span,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Option<Ty> {
        let left_ty = transparent_backend_value_ty(self.input.hir, self.input.resolution, left_ty);
        let right_ty =
            transparent_backend_value_ty(self.input.hir, self.input.resolution, right_ty);

        // Subtracting two raw pointers yields an `Int` element count instead of a pointer, so it
        // must also be classified before the same-lowered-type requirement below.
        if op == BinaryOp::Sub && is_pointer_ty(&left_ty) && is_pointer_ty(&right_ty) {
            return Some(Ty::Builtin(BuiltinType::Int));
        }

        // Raw pointer arithmetic mixes a pointer with an integer offset, so it must be classified
        // before the same-lowered-type requirement below.
        if matches!(op, BinaryOp::Add | BinaryOp::Sub) && is_pointer_ty(&left_ty) {
            if is_integer_ty(&right_ty) || right_ty.is_unknown() {
                return Some(left_ty);
            }
            diagnostics.push(unsupported(
                span,
                format!(
                    "LLVM IR backend foundation does not support pointer arithmetic on `{left_ty}` and `{right_ty}` yet"
                ),
            ));
            return None;
        }

        // Raw pointer equality may compare a typed pointer against the untyped `none`
        // null constant, so allow a pointer pair when either pointee is unknown.
        if left_ty != right_ty
            && !(is_pointer_equality(op) && both_raw_pointers(&left_ty, &right_ty))
        {
            diagnostics.push(unsupported(
                span,
                "LLVM IR backend foundation currently requires binary operands to have the same lowered type",
            ));
            return None;
        }

        match op {
            BinaryOp::OrOr | BinaryOp::AndAnd => {
                panic!("short-circuit boolean operators should lower structurally in MIR")
            }
            BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Rem => {
                if is_numeric_ty(&left_ty) {
                    Some(left_ty)
                } else {
                    diagnostics.push(unsupported(
                        span,
                        "LLVM IR backend foundation only supports numeric arithmetic",
                    ));
                    None
                }
            }
            BinaryOp::EqEq | BinaryOp::BangEq => {
                if is_pointer_ty(&left_ty) {
                    return Some(Ty::Builtin(BuiltinType::Bool));
                }
                // Equality on an aggregate compares it component by component, so
                // it needs every component to be comparable on its own. A generic
                // operand is excluded: it is not a value the renderer can take
                // apart, and a comparison inside a generic body is checked once
                // that body is instantiated.
                if is_comparable_ty(&left_ty)
                    || matches!(left_ty, Ty::Builtin(BuiltinType::String))
                    || (!matches!(left_ty, Ty::Generic(_))
                        && structurally_comparable(self.input.hir, self.input.resolution, &left_ty))
                {
                    Some(Ty::Builtin(BuiltinType::Bool))
                } else {
                    diagnostics.push(unsupported(
                        span,
                        format!(
                            "LLVM IR backend foundation cannot compare `{left_ty}` structurally"
                        ),
                    ));
                    None
                }
            }
            BinaryOp::Gt | BinaryOp::GtEq | BinaryOp::Lt | BinaryOp::LtEq => {
                if is_comparable_ty(&left_ty) || matches!(left_ty, Ty::Builtin(BuiltinType::String))
                {
                    Some(Ty::Builtin(BuiltinType::Bool))
                } else if is_pointer_ty(&left_ty) && is_pointer_ty(&right_ty) {
                    Some(Ty::Builtin(BuiltinType::Bool))
                } else {
                    diagnostics.push(unsupported(
                        span,
                        "LLVM IR backend foundation only supports integer, float, bool, string, or raw pointer ordered comparisons",
                    ));
                    None
                }
            }
            BinaryOp::BitAnd
            | BinaryOp::BitOr
            | BinaryOp::BitXor
            | BinaryOp::Shl
            | BinaryOp::Shr => {
                if is_integer_ty(&left_ty) {
                    Some(left_ty)
                } else {
                    diagnostics.push(unsupported(
                        span,
                        format!(
                            "LLVM IR backend foundation only supports bitwise and shift operators on integer operands, found `{left_ty}`"
                        ),
                    ));
                    None
                }
            }
            BinaryOp::Assign => {
                diagnostics.push(unsupported(
                    span,
                    "LLVM IR backend foundation does not support assignment expressions yet",
                ));
                None
            }
        }
    }

    fn assignment_place_type(
        &self,
        body: &mir::MirBody,
        place: &Place,
        local_types: &HashMap<mir::LocalId, Ty>,
        async_task_handles: &HashMap<mir::LocalId, AsyncTaskHandleInfo>,
        span: Span,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Option<Ty> {
        if place.projections.is_empty() {
            return local_types.get(&place.base).cloned().or_else(|| {
                async_task_handles
                    .get(&place.base)
                    .map(|handle| Ty::TaskHandle(Box::new(handle.result_ty.clone())))
            });
        }

        let mut current_ty = self.resolve_place_base_type(
            body,
            place,
            local_types,
            async_task_handles,
            diagnostics,
            span,
        )?;

        for projection in &place.projections {
            if let mir::ProjectionElem::Index(index) = projection {
                let index_ty = self.infer_operand_type(
                    body,
                    index,
                    local_types,
                    async_task_handles,
                    diagnostics,
                    span,
                )?;
                if !index_ty.is_unknown()
                    && !backend_value_compatible(
                        self.input.hir,
                        self.input.resolution,
                        &Ty::Builtin(BuiltinType::Int),
                        &index_ty,
                    )
                {
                    diagnostics.push(unsupported(
                        span,
                        format!(
                            "LLVM IR backend foundation currently requires index projections to use `Int`, found `{index_ty}`"
                        ),
                    ));
                    return None;
                }
            }

            let step = match self.resolve_projection_step(&current_ty, projection, span) {
                Ok(step) => step,
                Err(error) => {
                    diagnostics.push(error);
                    return None;
                }
            };

            match (&projection, &step) {
                (mir::ProjectionElem::Field(_), ResolvedProjectionStep::Field { .. })
                | (mir::ProjectionElem::TupleIndex(_), ResolvedProjectionStep::TupleIndex { .. })
                | (mir::ProjectionElem::Index(_), ResolvedProjectionStep::TupleIndex { .. })
                | (mir::ProjectionElem::Index(_), ResolvedProjectionStep::ArrayIndex { .. }) => {}
                (mir::ProjectionElem::Deref, ResolvedProjectionStep::PointerDeref { .. }) => {
                    // Writing through a pointer is only meaningful for mutable raw pointers; type
                    // checking rejects the `*const` case first, so this guards the backend's own
                    // invariant instead of silently storing into read-only memory.
                    if !matches!(
                        current_ty,
                        Ty::Pointer {
                            is_const: false,
                            ..
                        }
                    ) {
                        diagnostics.push(unsupported(
                            span,
                            format!(
                                "LLVM IR backend foundation does not support writing through `{current_ty}` yet"
                            ),
                        ));
                        return None;
                    }
                }
                _ => {
                    diagnostics.push(unsupported(
                        span,
                        "LLVM IR backend foundation does not support this assignment place yet",
                    ));
                    return None;
                }
            }

            current_ty = step.output_ty();
        }

        Some(current_ty)
    }

    fn require_supported_bind_pattern(
        &self,
        pattern: hir::PatternId,
        span: Span,
        diagnostics: &mut Vec<Diagnostic>,
    ) {
        let supported = match pattern_kind(self.input.hir, pattern) {
            PatternKind::Binding(_)
            | PatternKind::Integer(_)
            | PatternKind::String(_)
            | PatternKind::Bool(_)
            | PatternKind::Wildcard => true,
            PatternKind::Path(_) => {
                pattern_literal_bool(self.input.hir, self.input.resolution, pattern).is_some()
                    || pattern_literal_int(self.input.hir, self.input.resolution, pattern).is_some()
                    || pattern_literal_string(self.input.hir, self.input.resolution, pattern)
                        .is_some()
                    || resolved_enum_variant_index_for_pattern(
                        self.input.hir,
                        self.input.resolution,
                        pattern,
                    )
                    .is_some()
            }
            PatternKind::Tuple(items) => items
                .iter()
                .all(|item| self.supports_destructuring_bind_pattern(*item)),
            PatternKind::Array(items) => items
                .iter()
                .all(|item| self.supports_destructuring_bind_pattern(*item)),
            PatternKind::TupleStruct { items, .. } => items
                .iter()
                .all(|item| self.supports_destructuring_bind_pattern(*item)),
            PatternKind::Struct { fields, .. } => fields
                .iter()
                .all(|field| self.supports_destructuring_bind_pattern(field.pattern)),
            _ => false,
        };

        if !supported {
            diagnostics.push(unsupported(
                span,
                "LLVM IR backend foundation only supports binding, wildcard, literal, or tuple/tuple-struct/struct/fixed-array destructuring binding patterns",
            ));
        }
    }

    fn lookup_function(
        &self,
        function_ref: FunctionRef,
    ) -> Result<&hir::Function, Vec<Diagnostic>> {
        match function_ref {
            FunctionRef::Item(item_id) => match &self.input.hir.item(item_id).kind {
                ItemKind::Function(function) => Ok(function),
                _ => Err(vec![
                    Diagnostic::error(
                        "LLVM IR backend foundation can only lower free function declarations",
                    )
                    .with_label(Label::new(self.input.hir.item(item_id).span)),
                ]),
            },
            FunctionRef::TraitMethod { item, index } => match &self.input.hir.item(item).kind {
                ItemKind::Trait(trait_decl) => Ok(trait_decl
                    .methods
                    .get(index)
                    .expect("trait method index should be valid")),
                _ => Err(vec![
                    Diagnostic::error(
                        "LLVM IR backend foundation expected a trait method declaration",
                    )
                    .with_label(Label::new(self.input.hir.item(item).span)),
                ]),
            },
            FunctionRef::ImplMethod { item, index } => match &self.input.hir.item(item).kind {
                ItemKind::Impl(impl_block) => Ok(impl_block
                    .methods
                    .get(index)
                    .expect("impl method index should be valid")),
                _ => Err(vec![
                    Diagnostic::error(
                        "LLVM IR backend foundation expected an impl method declaration",
                    )
                    .with_label(Label::new(self.input.hir.item(item).span)),
                ]),
            },
            FunctionRef::ExtendMethod { item, index } => match &self.input.hir.item(item).kind {
                ItemKind::Extend(extend_block) => Ok(extend_block
                    .methods
                    .get(index)
                    .expect("extend method index should be valid")),
                _ => Err(vec![
                    Diagnostic::error(
                        "LLVM IR backend foundation expected an extend method declaration",
                    )
                    .with_label(Label::new(self.input.hir.item(item).span)),
                ]),
            },
            FunctionRef::ExternBlockMember { block, index } => {
                match &self.input.hir.item(block).kind {
                    ItemKind::ExternBlock(extern_block) => Ok(extern_block
                        .functions
                        .get(index)
                        .expect("extern function index should be valid")),
                    _ => Err(vec![
                    Diagnostic::error(
                        "LLVM IR backend foundation expected an extern block function declaration",
                    )
                    .with_label(Label::new(self.input.hir.item(block).span)),
                ]),
                }
            }
        }
    }

    fn render_module(
        &self,
        reachable: &[FunctionRef],
        functions: &[PreparedFunction],
        closures: &[PreparedFunction],
        entry: Option<FunctionRef>,
    ) -> String {
        let mut output = String::new();
        let _ = writeln!(
            output,
            "; generated by ql-codegen-llvm P4 backend foundation"
        );
        let _ = writeln!(output, "; ModuleID = '{}'", self.input.module_name);
        let _ = writeln!(
            output,
            "source_filename = \"{}.ql\"",
            self.input.source_file
        );
        let _ = writeln!(
            output,
            "target triple = \"{}\"",
            self.input.platform.llvm_triple
        );
        // datalayout 只对裸机显式写出：宿主 IR 从不含这一行，写出来会改动既有 golden 的字节。
        if let Some(data_layout) = self.input.platform.data_layout {
            let _ = writeln!(output, "target datalayout = \"{data_layout}\"");
        }

        let mut body = String::new();
        for function_ref in reachable {
            let lowered = functions
                .iter()
                .filter(|function| function.signature.function_ref == *function_ref)
                .collect::<Vec<_>>();
            if lowered.is_empty() {
                // A body that was not prepared is only ever a declaration, but a
                // generic method still has one declaration per instantiation.
                for signature in self.signatures.of(*function_ref) {
                    body.push('\n');
                    self.render_declaration(&mut body, signature);
                }
                continue;
            }

            for function in lowered {
                body.push('\n');
                self.render_function(&mut body, function);
            }
        }

        if let Some(entry) = entry
            && let Some(entry_function) = functions
                .iter()
                .find(|function| function.signature.function_ref == entry)
        {
            body.push('\n');
            self.render_host_entry_wrapper(&mut body, entry_function);
        }

        let mut closures = closures.iter().collect::<Vec<_>>();
        closures.sort_by(|left, right| left.signature.llvm_name.cmp(&right.signature.llvm_name));
        for closure in closures {
            body.push('\n');
            self.render_function(&mut body, closure);
        }

        // `go`/`scope` 的 fiber 降级按需生成：thunk 体进 body，qlrt 入口
        // 进声明区，避免把旧 async 的内联运行时带进新 IR。
        {
            let concurrency = self.concurrency.borrow();
            for (_, thunk) in concurrency.thunks.values() {
                body.push('\n');
                body.push_str(thunk);
            }
            for symbol in &concurrency.symbols {
                let declaration = qlrt_declaration(symbol, &self.input.platform);
                if declaration.is_empty() {
                    continue;
                }
                output.push('\n');
                output.push_str(&declaration);
                output.push('\n');
            }
        }

        // P2a：env-first callable 适配器与闭包体一起进 body。
        {
            let callable_thunks = self.callable_thunks.borrow();
            for (_, definition) in callable_thunks.iter() {
                body.push('\n');
                body.push_str(definition);
            }
        }

        if body.contains("call void @llvm.trap()") {
            output.push('\n');
            output.push_str("declare void @llvm.trap()\n");
        }

        if body.contains("call i32 @memcmp(") {
            output.push('\n');
            let memcmp_declaration = format!(
                "declare i32 @memcmp(ptr, ptr, {})\n",
                self.input.platform.memcmp_length_ty()
            );
            output.push_str(&memcmp_declaration);
        }

        // M4.1 `String + String` 直接发射 malloc/memcpy（不绕 stdlib 的 extern
        // 声明），这里按实际调用补声明。长度参数与 `Int`/`String` 的长度同宽，
        // 用平台的 ABI 字宽而不是写死 i64。
        if body.contains("call ptr @malloc(") && !body.contains("declare ptr @malloc(") {
            output.push('\n');
            let malloc_declaration = format!(
                "declare ptr @malloc({})\n",
                self.input.platform.abi_word_ty()
            );
            output.push_str(&malloc_declaration);
        }

        // P2a：闭包值的 env 缓冲在最后一个 drop 点 free（free(NULL) 是 no-op）。
        if body.contains("call void @free(") && !body.contains("declare void @free(") {
            output.push('\n');
            output.push_str("declare void @free(ptr)\n");
        }

        if body.contains("call ptr @memcpy(") && !body.contains("declare ptr @memcpy(") {
            output.push('\n');
            let memcpy_declaration = format!(
                "declare ptr @memcpy(ptr, ptr, {})\n",
                self.input.platform.abi_word_ty()
            );
            output.push_str(&memcpy_declaration);
        }

        if !self.string_literal_llvm_names.is_empty() {
            output.push('\n');
            self.render_string_literal_globals(&mut output);
        }

        if !self.input.mir.static_globals().is_empty() {
            output.push('\n');
            self.render_static_globals(&mut output);
        }

        output.push_str(&body);
        output
    }

    fn render_string_literal_globals(&self, output: &mut String) {
        let mut literals = self.string_literal_llvm_names.iter().collect::<Vec<_>>();
        literals.sort_by(|left, right| left.1.cmp(right.1));

        for (key, llvm_name) in literals {
            let llvm_bytes = llvm_string_literal_bytes(&key.value);
            let len = key.value.as_bytes().len() + 1;
            let _ = writeln!(
                output,
                "@{llvm_name} = private unnamed_addr constant [{len} x i8] c\"{llvm_bytes}\""
            );
        }
    }

    /// The storage object of every `static` of this module.
    ///
    /// One `@<symbol> = global <ty> <init>` per `static` whose initializer
    /// folds to a literal. Its value therefore exists for the whole run: every
    /// read loads it and every write stores to it, instead of each use site
    /// re-materializing the initializer.
    ///
    /// Linkage follows visibility: a private `static` is `internal`, so two
    /// translation units may both define one of that name, while a `pub static`
    /// is an ordinary external definition a consumer can link against. A
    /// dependency's `pub static` is nevertheless re-declared in each consumer's
    /// build unit (`ql-cli/src/dependency_bridge_public_value_declarations`), so
    /// across packages it behaves like a per-consumer copy rather than one
    /// shared object.
    fn render_static_globals(&self, output: &mut String) {
        for global in self.input.mir.static_globals() {
            let ItemKind::Static(static_decl) = &self.input.hir.item(global.item).kind else {
                continue;
            };
            let Ok(llvm_ty) = self.lower_llvm_type(&global.ty, static_decl.span, "static type")
            else {
                continue;
            };
            let linkage = match static_decl.visibility {
                Visibility::Public => "global",
                Visibility::Private => "internal global",
            };
            let _ = writeln!(
                output,
                "@{} = {linkage} {llvm_ty} {}",
                self.symbol_name(global.item, &global.name),
                static_global_init_text(&global.init)
            );
        }
    }

    fn render_host_entry_wrapper(&self, output: &mut String, entry: &PreparedFunction) {
        // `async fn main` never reaches a parameterized host wrapper: build_signature
        // rejects that shape, and the task lifecycle below has no place for `argc`.
        let host_argc_argv = entry_takes_host_argc_argv(&entry.signature.params);
        if host_argc_argv {
            output.push_str("define i32 @main(i32 %argc, ptr %argv) {\n");
        } else {
            output.push_str("define i32 @main() {\n");
        }
        output.push_str("entry:\n");
        let host_arguments = if host_argc_argv {
            // The body declares `argc: Int` (i64) and `argv: *mut *mut U8`
            // (ptr); the C entry hands us an i32 count, so widen it.
            output.push_str("  %entry_argc = sext i32 %argc to i64\n");
            "(i64 %entry_argc, ptr %argv)"
        } else {
            "()"
        };

        if entry.signature.is_async
            && self.has_runtime_hook(RuntimeHook::ExecutorSpawn)
            && self.has_runtime_hook(RuntimeHook::TaskAwait)
            && self.has_runtime_hook(RuntimeHook::TaskResultRelease)
        {
            // async fn main: drive the full task lifecycle to get the exit code.
            //
            // Sequence (per RuntimeHook contracts in ql-runtime/src/lib.rs):
            //   task    = @ql_N_main()                             ← task_create wrapper
            //   join    = qlrt_executor_spawn(null, task)          ← submit to default executor
            //   res_ptr = qlrt_task_await(join)                    ← block until done
            //   ret_val = load <RetTy>, ptr res_ptr                ← extract payload
            //             qlrt_task_result_release(res_ptr)        ← free payload buffer
            //             ret i32 (trunc ret_val / 0 for void)
            let spawn_hook = self
                .runtime_hook_signature(RuntimeHook::ExecutorSpawn)
                .expect("async fn main lowering should require the executor-spawn runtime hook");
            let await_hook = self
                .runtime_hook_signature(RuntimeHook::TaskAwait)
                .expect("async fn main lowering should require the task-await runtime hook");
            let release_hook = self
                .runtime_hook_signature(RuntimeHook::TaskResultRelease)
                .expect(
                    "async fn main lowering should require the task-result-release runtime hook",
                );

            // Call the task-create wrapper (returns opaque task ptr).
            let _ = writeln!(
                output,
                "  %async_main_task = call ptr @{}{host_arguments}",
                entry.signature.llvm_name
            );
            // Spawn into the default executor (null = implicit executor placeholder).
            let _ = writeln!(
                output,
                "  %async_main_join = call {} @{}(ptr null, ptr %async_main_task)",
                spawn_hook.return_type.llvm_ir(),
                spawn_hook.hook.symbol_name(),
            );
            // Await the join handle; returns result_ptr.
            let _ = writeln!(
                output,
                "  %async_main_res = call {} @{}(ptr %async_main_join)",
                await_hook.return_type.llvm_ir(),
                await_hook.hook.symbol_name(),
            );

            if is_void_ty(&entry.signature.body_return_ty) {
                // Void async main: release the (empty) payload and return 0.
                let _ = writeln!(
                    output,
                    "  call {} @{}(ptr %async_main_res)",
                    release_hook.return_type.llvm_ir(),
                    release_hook.hook.symbol_name(),
                );
                output.push_str("  ret i32 0\n");
            } else {
                // Load the result payload, release it, then return exit code.
                let _ = writeln!(
                    output,
                    "  %async_main_ret = load {}, ptr %async_main_res",
                    entry.signature.body_return_llvm_ty,
                );
                let _ = writeln!(
                    output,
                    "  call {} @{}(ptr %async_main_res)",
                    release_hook.return_type.llvm_ir(),
                    release_hook.hook.symbol_name(),
                );
                output.push_str("  %async_main_exit = trunc i64 %async_main_ret to i32\n");
                output.push_str("  ret i32 %async_main_exit\n");
            }
        } else if is_void_ty(&entry.signature.return_ty) {
            let _ = writeln!(
                output,
                "  call {} @{}{host_arguments}",
                entry.signature.return_llvm_ty, entry.signature.llvm_name
            );
            output.push_str("  ret i32 0\n");
        } else {
            let _ = writeln!(
                output,
                "  %entry_ret = call {} @{}{host_arguments}",
                entry.signature.return_llvm_ty, entry.signature.llvm_name
            );
            output.push_str("  %entry_exit = trunc i64 %entry_ret to i32\n");
            output.push_str("  ret i32 %entry_exit\n");
        }

        output.push_str("}\n");
    }

    /// 旧 async hook 已退休（语言面移除、符号不再声明/定义）：恒为 false，
    /// 让不可达的遗留 lowering 分支走"不支持"诊断而不是发射调用。
    fn has_runtime_hook(&self, _hook: RuntimeHook) -> bool {
        false
    }

    /// 退休 hook 没有签名：遗留 lowering 只会在不可达分支里查它。
    pub(crate) fn runtime_hook_signature(
        &self,
        _hook: RuntimeHook,
    ) -> Option<RuntimeHookSignature> {
        None
    }

    fn render_declaration(&self, output: &mut String, function: &FunctionSignature) {
        let params = function
            .params
            .iter()
            .map(|param| param.llvm_ty.clone())
            .collect::<Vec<_>>()
            .join(", ");
        let _ = writeln!(
            output,
            "declare {} @{}({params})",
            function.return_llvm_ty, function.llvm_name
        );
    }

    fn render_function(&self, output: &mut String, function: &PreparedFunction) {
        if function.signature.is_async {
            self.render_async_function(output, function);
            return;
        }
        self.render_function_body(output, function, &function.signature.llvm_name);
    }

    fn render_async_function(&self, output: &mut String, function: &PreparedFunction) {
        let body_name = function
            .signature
            .async_body_llvm_name
            .as_deref()
            .expect("async functions should have a dedicated body symbol");
        let entry_name = format!("{}__async_entry", function.signature.llvm_name);
        self.render_function_body(output, function, body_name);
        output.push('\n');
        self.render_async_task_entry_thunk(output, function, body_name, &entry_name);
        output.push('\n');
        self.render_async_task_wrapper(output, function, &entry_name);
    }

    fn render_async_task_entry_thunk(
        &self,
        output: &mut String,
        function: &PreparedFunction,
        body_name: &str,
        entry_name: &str,
    ) {
        let result_layout = function
            .signature
            .async_result_layout
            .as_ref()
            .expect("async functions should precompute a task result layout");
        let _ = writeln!(output, "define ptr @{entry_name}(ptr %frame) {{");
        output.push_str("entry:\n");
        match result_layout {
            AsyncTaskResultLayout::Void => {
                let _ = writeln!(
                    output,
                    "  call {} @{}(ptr %frame)",
                    function.signature.body_return_llvm_ty, body_name
                );
                output.push_str("  %async_result_ptr = call ptr @malloc(i64 1)\n");
            }
            AsyncTaskResultLayout::Loadable { llvm_ty, align, .. } => {
                let _ = writeln!(
                    output,
                    "  %async_result = call {} @{}(ptr %frame)",
                    llvm_ty, body_name
                );
                let _ = writeln!(
                    output,
                    "  %async_result_ptr = call ptr @malloc(i64 {})",
                    result_layout.storage_size()
                );
                let _ = writeln!(
                    output,
                    "  store {} %async_result, ptr %async_result_ptr, align {}",
                    llvm_ty, align
                );
            }
        }
        output.push_str("  ret ptr %async_result_ptr\n");
        output.push_str("}\n");
    }

    fn render_async_task_wrapper(
        &self,
        output: &mut String,
        function: &PreparedFunction,
        entry_name: &str,
    ) {
        let task_create_hook = self
            .runtime_hook_signature(RuntimeHook::AsyncTaskCreate)
            .expect("async body lowering should require the async-task-create runtime hook");
        let params = function
            .signature
            .params
            .iter()
            .enumerate()
            .map(|(index, param)| {
                let _ = &param.name;
                format!("{} %arg{index}", param.llvm_ty)
            })
            .collect::<Vec<_>>()
            .join(", ");
        let _ = writeln!(
            output,
            "define {} @{}({params}) {{",
            function.signature.return_llvm_ty, function.signature.llvm_name
        );
        output.push_str("entry:\n");
        let frame = if let Some(layout) = &function.signature.async_frame_layout {
            let frame_alloc_hook = self
                .runtime_hook_signature(RuntimeHook::AsyncFrameAlloc)
                .expect(
                    "parameterized async body lowering should require the async-frame-alloc runtime hook",
                );
            output.push_str(&format!(
                "  %async_frame = call {} @{}(i64 {}, i64 {})\n",
                frame_alloc_hook.return_type.llvm_ir(),
                frame_alloc_hook.hook.symbol_name(),
                layout.size,
                layout.align
            ));
            for field in &layout.fields {
                output.push_str(&format!(
                    "  %async_frame_field{} = getelementptr inbounds {}, ptr %async_frame, i32 0, i32 {}\n",
                    field.param_index, layout.llvm_ty, field.param_index
                ));
                output.push_str(&format!(
                    "  store {} %arg{}, ptr %async_frame_field{}\n",
                    field.llvm_ty, field.param_index, field.param_index
                ));
            }
            "%async_frame"
        } else {
            "null"
        };
        let temp = "%async_task";
        let _ = writeln!(
            output,
            "  {temp} = call {} @{}(ptr @{}, ptr {frame})",
            task_create_hook.return_type.llvm_ir(),
            task_create_hook.hook.symbol_name(),
            entry_name
        );
        let _ = writeln!(output, "  ret {} {temp}", function.signature.return_llvm_ty);
        output.push_str("}\n");
    }

    fn render_function_body(
        &self,
        output: &mut String,
        function: &PreparedFunction,
        llvm_name: &str,
    ) {
        let body = &function.body;
        let params = if function.signature.is_async {
            "ptr %frame".to_owned()
        } else {
            function
                .signature
                .params
                .iter()
                .enumerate()
                .map(|(index, param)| {
                    let _ = &param.name;
                    format!("{} %arg{index}", param.llvm_ty)
                })
                .collect::<Vec<_>>()
                .join(", ")
        };
        let _ = writeln!(
            output,
            "define {} @{}({params}) {{",
            function.signature.body_return_llvm_ty, llvm_name
        );
        output.push_str("entry:\n");
        if function.signature.is_async {
            match function.signature.async_result_layout.as_ref() {
                Some(AsyncTaskResultLayout::Void) => {
                    debug_assert!(is_void_ty(&function.signature.body_return_ty));
                }
                Some(AsyncTaskResultLayout::Loadable {
                    llvm_ty,
                    _size: _,
                    align,
                }) => {
                    // Zero-sized fixed arrays and recursive aggregates containing only
                    // zero-sized fields are still valid loadable async results.
                    debug_assert!(*align > 0);
                    debug_assert_eq!(llvm_ty, &function.signature.body_return_llvm_ty);
                }
                None => debug_assert!(false, "async definitions should precompute a result layout"),
            }
        }

        let receiver_pointer_local = function
            .signature
            .params
            .first()
            .filter(|param| param.by_reference)
            .and(
                body.local_ids()
                    .find(|local_id| matches!(body.local(*local_id).origin, LocalOrigin::Receiver)),
            );
        for local_id in body.local_ids() {
            if matches!(body.local(local_id).kind, mir::LocalKind::Static { .. }) {
                // A `static` place is a module global, not a stack slot.
                continue;
            }
            if function.async_task_handles.contains_key(&local_id)
                || receiver_pointer_local == Some(local_id)
            {
                let _ = writeln!(output, "  {} = alloca ptr", llvm_slot_name(body, local_id));
                continue;
            }
            let ty = function
                .local_types
                .get(&local_id)
                .expect("prepared locals should all have types");
            if is_void_ty(ty) {
                continue;
            }
            let llvm_ty = self
                .lower_llvm_type(ty, body.local(local_id).span, "local type")
                .expect("prepared local types should already be supported");
            let _ = writeln!(
                output,
                "  {} = alloca {}",
                llvm_slot_name(body, local_id),
                llvm_ty
            );
        }
        for scope in concurrency_scope_enter_ids(body) {
            // nursery 句柄槽：ScopeEnter 写、ScopeExit 读。
            let _ = writeln!(output, "  {} = alloca ptr", ql_scope_slot_name(scope));
        }
        for block_id in body.block_ids() {
            let Some(loop_lowering) = function.supported_for_loops.get(&block_id) else {
                continue;
            };
            let _ = writeln!(
                output,
                "  {} = alloca i64",
                for_await_index_slot_name(block_id)
            );
            // A place-rooted `String` has no length slot: its length is projected in
            // the loop header, where the binding is already stored.
            if matches!(
                loop_lowering.iterable_kind,
                SupportedForLoopIterableKind::String
            ) && !matches!(
                loop_lowering.iterable_root,
                SupportedForLoopIterableRoot::Place(_)
            ) {
                let _ = writeln!(
                    output,
                    "  {} = alloca i64",
                    for_await_len_slot_name(block_id)
                );
            }
        }
        for block_id in body.block_ids() {
            let Some(loop_lowering) = function.supported_for_loops.get(&block_id) else {
                continue;
            };
            let ty = match &loop_lowering.iterable_root {
                SupportedForLoopIterableRoot::Item(item_id) => {
                    let Some(ty) =
                        const_or_static_item_type(self.input.hir, self.input.resolution, *item_id)
                    else {
                        panic!(
                            "prepared `for` lowering for block {:?} should only materialize const/static iterable roots",
                            block_id
                        );
                    };
                    ty
                }
                SupportedForLoopIterableRoot::Constant(_) => Ty::Builtin(BuiltinType::String),
                SupportedForLoopIterableRoot::Place(_) => continue,
            };
            let llvm_ty = self
                .lower_llvm_type(
                    &ty,
                    body.block(block_id).terminator.span,
                    "for iterable type",
                )
                .expect("prepared const/static `for` iterable should have a lowered LLVM type");
            let _ = writeln!(
                output,
                "  {} = alloca {}",
                for_iterable_slot_name(block_id),
                llvm_ty
            );
        }

        for local_id in body.local_ids() {
            let local = body.local(local_id);
            let Some(index) = lowered_param_index(local) else {
                continue;
            };
            if let Some(layout) = &function.signature.async_frame_layout {
                let field = layout
                    .fields
                    .get(index)
                    .expect("async frame layout should cover every lowered parameter");
                let _ = writeln!(
                    output,
                    "  %async_body_frame_field{index} = getelementptr inbounds {}, ptr %frame, i32 0, i32 {}",
                    layout.llvm_ty, field.param_index
                );
                let _ = writeln!(
                    output,
                    "  %async_body_frame_value{index} = load {}, ptr %async_body_frame_field{index}",
                    field.llvm_ty
                );
                let _ = writeln!(
                    output,
                    "  store {} %async_body_frame_value{index}, ptr {}",
                    field.llvm_ty,
                    llvm_slot_name(body, local_id)
                );
                continue;
            }
            let param = &function.signature.params[index];
            let _ = writeln!(
                output,
                "  store {} %arg{}, ptr {}",
                param.llvm_ty,
                index,
                llvm_slot_name(body, local_id)
            );
        }
        for (index, local_id) in function.param_binding_locals.iter().enumerate() {
            let param = &function.signature.params[index];
            let _ = writeln!(
                output,
                "  store {} %arg{}, ptr {}",
                param.llvm_ty,
                index,
                llvm_slot_name(body, *local_id)
            );
        }
        for block_id in body.block_ids() {
            if function.supported_for_loops.contains_key(&block_id) {
                let _ = writeln!(
                    output,
                    "  store i64 -1, ptr {}",
                    for_await_index_slot_name(block_id)
                );
            }
        }

        let mut renderer = FunctionRenderer {
            emitter: self,
            body,
            prepared: function,
            next_temp: 0,
            cleanup_loop_labels: Vec::new(),
            cleanup_path_open: true,
            cleanup_bindings: Vec::new(),
            cleanup_capturing_closure_bindings: Vec::new(),
        };
        for block_id in body.block_ids() {
            let Some(loop_lowering) = renderer
                .prepared
                .supported_for_loops
                .get(&block_id)
                .cloned()
            else {
                continue;
            };
            renderer.render_for_loop_iterable_initialization(output, block_id, &loop_lowering);
        }

        let _ = writeln!(output, "  br label %bb{}", body.entry.index());

        for block_id in body.block_ids() {
            let block = body.block(block_id);
            let _ = writeln!(output, "bb{}:", block_id.index());
            for statement_id in &block.statements {
                renderer.render_statement(output, block_id, body.statement(*statement_id));
            }
            renderer.render_terminator(output, block_id, &block.terminator);
        }
        for block_id in body.block_ids() {
            let Some(loop_lowering) = function.supported_for_loops.get(&block_id) else {
                continue;
            };
            renderer.render_for_await_setup_block(output, block_id, loop_lowering);
        }

        output.push_str("}\n");
    }

    pub(crate) fn build_async_task_result_layout(
        &self,
        ty: &Ty,
        span: Span,
    ) -> Result<AsyncTaskResultLayout, Diagnostic> {
        if is_void_ty(ty) {
            return Ok(AsyncTaskResultLayout::Void);
        }

        let llvm_ty = self.lower_llvm_type(ty, span, "async task result type")?;
        let layout = self.loadable_abi_layout(ty, span, "async task result type")?;

        Ok(AsyncTaskResultLayout::Loadable {
            llvm_ty,
            _size: layout.size,
            align: layout.align,
        })
    }

    fn build_async_frame_layout(
        &self,
        params: &[ParamSignature],
        span: Span,
    ) -> Result<AsyncFrameLayout, Diagnostic> {
        let mut fields = Vec::with_capacity(params.len());
        let mut field_types = Vec::with_capacity(params.len());
        let mut size = 0;
        let mut align = 1;

        for (index, param) in params.iter().enumerate() {
            let layout = self.loadable_abi_layout(&param.ty, span, "async fn frame field type")?;
            size = align_to(size, layout.align);
            size += layout.size;
            align = align.max(layout.align);
            field_types.push(param.llvm_ty.clone());
            fields.push(AsyncFrameField {
                param_index: index,
                llvm_ty: param.llvm_ty.clone(),
            });
        }

        Ok(AsyncFrameLayout {
            llvm_ty: format!("{{ {} }}", field_types.join(", ")),
            size: align_to(size, align),
            align,
            fields,
        })
    }

    /// Enter `item_id` into the set of aggregates whose layout is being unfolded
    /// and return the token that leaves it again. A type that is already being
    /// unfolded has no finite layout, so this reports it with the same shape of
    /// message type checking uses for a by-value cycle.
    fn enter_unfolding(
        item_id: ItemId,
        args: &[Ty],
        ty: &Ty,
        span: Span,
        context: &str,
    ) -> Result<TypeUnfoldingGuard, Diagnostic> {
        match TypeUnfoldingGuard::enter(item_id, args) {
            Some(entered) => Ok(entered),
            None => Err(Diagnostic::error(format!(
                "recursive type `{ty}` has no finite layout for {context}"
            ))
            .with_label(Label::new(span))),
        }
    }

    pub(crate) fn lower_llvm_type(
        &self,
        ty: &Ty,
        span: Span,
        context: &str,
    ) -> Result<String, Diagnostic> {
        match ty {
            Ty::Array { element, len } => {
                let element_llvm_ty = self.lower_llvm_type(element, span, context)?;
                let Some(len) = known_array_len(len) else {
                    return Err(unsupported(
                        span,
                        format!(
                            "LLVM IR backend foundation requires concrete array length for {context} `{ty}`"
                        ),
                    ));
                };
                Ok(format!("[{len} x {element_llvm_ty}]"))
            }
            Ty::Builtin(BuiltinType::String) => Ok(llvm_string_aggregate_ty().to_owned()),
            Ty::Tuple(items) => {
                if items.iter().any(is_void_ty) {
                    return Err(Diagnostic::error(format!(
                        "LLVM IR backend foundation does not support {context} `{ty}` yet"
                    ))
                    .with_label(Label::new(span)));
                }

                let field_types = items
                    .iter()
                    .map(|item| self.lower_llvm_type(item, span, context))
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(format!("{{ {} }}", field_types.join(", ")))
            }
            Ty::Item { item_id, args, .. } => {
                // A transparent `type` alias has the layout of its target, so it
                // lowers exactly like the direct spelling — including a generic
                // alias such as `type IntWrap = Wrap[Int]`, whose target needs
                // its arguments substituted before it can be lowered.
                let expanded_ty =
                    transparent_backend_value_ty(self.input.hir, self.input.resolution, ty);
                if expanded_ty != *ty {
                    return self.lower_llvm_type(&expanded_ty, span, context);
                }
                let _unfolding = Self::enter_unfolding(*item_id, args, ty, span, context)?;
                match &self.input.hir.item(*item_id).kind {
                    ItemKind::Struct(_) => {
                        let fields = self.struct_field_lowerings(ty, span, context)?;
                        Ok(format!(
                            "{{ {} }}",
                            fields
                                .iter()
                                .map(|field| field.llvm_ty.clone())
                                .collect::<Vec<_>>()
                                .join(", ")
                        ))
                    }
                    ItemKind::Enum(_) => Ok(self.enum_lowering(ty, span, context)?.llvm_ty),
                    _ => lower_llvm_type(ty, span, context),
                }
            }
            _ => lower_llvm_type(ty, span, context),
        }
    }

    pub(crate) fn loadable_abi_layout(
        &self,
        ty: &Ty,
        span: Span,
        context: &str,
    ) -> Result<LoadableAbiLayout, Diagnostic> {
        match ty {
            Ty::Array { element, len } => {
                let element = self.loadable_abi_layout(element, span, context)?;
                let Some(len) = known_array_len(len) else {
                    return Err(unsupported(
                        span,
                        format!(
                            "LLVM IR backend foundation requires concrete array length for {context} `{ty}`"
                        ),
                    ));
                };
                Ok(LoadableAbiLayout {
                    size: element.size * (len as u64),
                    align: element.align,
                })
            }
            Ty::Builtin(BuiltinType::String) => {
                Ok(string_loadable_abi_layout(&self.input.platform))
            }
            Ty::Tuple(items) => {
                if items.iter().any(is_void_ty) {
                    return Err(Diagnostic::error(format!(
                        "LLVM IR backend foundation does not support {context} `{ty}` yet"
                    ))
                    .with_label(Label::new(span)));
                }

                let mut size = 0;
                let mut align = 1;
                for item in items {
                    let layout = self.loadable_abi_layout(item, span, context)?;
                    size = align_to(size, layout.align);
                    size += layout.size;
                    align = align.max(layout.align);
                }
                Ok(LoadableAbiLayout {
                    size: align_to(size, align),
                    align,
                })
            }
            Ty::Item { item_id, args, .. } => {
                // A transparent `type` alias has the layout of its target, so
                // its ABI size and alignment are the target's.
                let expanded_ty =
                    transparent_backend_value_ty(self.input.hir, self.input.resolution, ty);
                if expanded_ty != *ty {
                    return self.loadable_abi_layout(&expanded_ty, span, context);
                }
                let _unfolding = Self::enter_unfolding(*item_id, args, ty, span, context)?;
                match &self.input.hir.item(*item_id).kind {
                    ItemKind::Struct(_) => {
                        // Keep struct layout recursive so async payloads and projected reads share
                        // one aggregate contract instead of growing per-shape special cases.
                        let mut size = 0;
                        let mut align = 1;
                        for field in self.struct_field_lowerings(ty, span, context)? {
                            let layout = self.loadable_abi_layout(&field.ty, span, context)?;
                            size = align_to(size, layout.align);
                            size += layout.size;
                            align = align.max(layout.align);
                        }
                        Ok(LoadableAbiLayout {
                            size: align_to(size, align),
                            align,
                        })
                    }
                    ItemKind::Enum(_) => Ok(self.enum_lowering(ty, span, context)?.layout),
                    _ => {
                        let layout = scalar_abi_layout(ty, &self.input.platform, span, context)?;
                        Ok(LoadableAbiLayout {
                            size: layout.size,
                            align: layout.align,
                        })
                    }
                }
            }
            _ => {
                let layout = scalar_abi_layout(ty, &self.input.platform, span, context)?;
                Ok(LoadableAbiLayout {
                    size: layout.size,
                    align: layout.align,
                })
            }
        }
    }

    pub(crate) fn struct_field_lowerings(
        &self,
        ty: &Ty,
        span: Span,
        context: &str,
    ) -> Result<Vec<StructFieldLowering>, Diagnostic> {
        // A struct written by its package-qualified path reaches code generation
        // as `Ty::Named`/`Ty::Import` rather than `Ty::Item`, so resolve it to
        // the declaration its last segment names before giving up on it.
        let declared_ty = self.resolve_declared_struct_ty(Some(ty));
        let ty = declared_ty.as_ref().unwrap_or(ty);
        // A transparent `type` alias names the very type it expands to, so this
        // struct's fields are the target's fields. Dispatching on the alias item
        // itself would treat it as an opaque nominal type and reject a projection
        // the type checker already accepted.
        let expanded_ty = transparent_backend_value_ty(self.input.hir, self.input.resolution, ty);
        let ty = &expanded_ty;
        let Ty::Item { item_id, args, .. } = ty else {
            return Err(Diagnostic::error(format!(
                "LLVM IR backend foundation does not support {context} `{ty}` yet"
            ))
            .with_label(Label::new(span)));
        };
        let item = self.input.hir.item(*item_id);
        let ItemKind::Struct(struct_decl) = &item.kind else {
            if let ItemKind::TypeAlias(alias) = &item.kind {
                return Err(unsupported(
                    span,
                    format!(
                        "LLVM IR backend foundation cannot see through `type` alias `{}` for {context} because it is opaque or does not resolve to a struct",
                        alias.name
                    ),
                ));
            }
            return Err(Diagnostic::error(format!(
                "LLVM IR backend foundation does not support {context} `{ty}` yet"
            ))
            .with_label(Label::new(span)));
        };
        let substitutions =
            self.generic_type_substitutions(&struct_decl.generics, args, ty, span, context)?;

        struct_decl
            .fields
            .iter()
            .map(|field| {
                let ty = self.substitute_generic_ty(
                    lower_type(self.input.hir, self.input.resolution, field.ty),
                    &substitutions,
                );
                if is_void_ty(&ty) {
                    return Err(Diagnostic::error(format!(
                        "LLVM IR backend foundation does not support {context} `{ty}` yet"
                    ))
                    .with_label(Label::new(span)));
                }
                let llvm_ty = self.lower_llvm_type(&ty, span, context)?;
                Ok(StructFieldLowering {
                    name: field.name.clone(),
                    ty,
                    llvm_ty,
                })
            })
            .collect()
    }

    pub(crate) fn enum_lowering(
        &self,
        ty: &Ty,
        span: Span,
        context: &str,
    ) -> Result<EnumLowering, Diagnostic> {
        // An aliased enum spelling reaches dispatch as the alias item, but its tag
        // and payload layout are the target enum's. Expand the transparent alias
        // first so an aliased spelling lowers exactly like the direct one.
        let expanded_ty = transparent_backend_value_ty(self.input.hir, self.input.resolution, ty);
        let ty = &expanded_ty;
        let Ty::Item { item_id, args, .. } = ty else {
            return Err(Diagnostic::error(format!(
                "LLVM IR backend foundation does not support {context} `{ty}` yet"
            ))
            .with_label(Label::new(span)));
        };
        let item = self.input.hir.item(*item_id);
        let ItemKind::Enum(enum_decl) = &item.kind else {
            if let ItemKind::TypeAlias(alias) = &item.kind {
                return Err(unsupported(
                    span,
                    format!(
                        "LLVM IR backend foundation cannot see through `type` alias `{}` for {context} because it is opaque or does not resolve to an enum",
                        alias.name
                    ),
                ));
            }
            return Err(Diagnostic::error(format!(
                "LLVM IR backend foundation does not support {context} `{ty}` yet"
            ))
            .with_label(Label::new(span)));
        };
        let substitutions =
            self.generic_type_substitutions(&enum_decl.generics, args, ty, span, context)?;

        let mut variants = Vec::with_capacity(enum_decl.variants.len());
        let mut max_payload_size = 0;
        let mut max_payload_align = 1;
        let mut payload_declared = false;

        for variant in &enum_decl.variants {
            let mut fields = Vec::new();
            let mut payload_size = 0;
            let mut payload_align = 1;

            match &variant.fields {
                hir::VariantFields::Unit => {}
                hir::VariantFields::Tuple(items) => {
                    for &type_id in items {
                        let ty = self.substitute_generic_ty(
                            lower_type(self.input.hir, self.input.resolution, type_id),
                            &substitutions,
                        );
                        let (llvm_ty, layout) =
                            self.enum_payload_field_layout(&ty, span, context)?;
                        payload_size = align_to(payload_size, layout.align);
                        payload_size += layout.size;
                        payload_align = payload_align.max(layout.align);
                        fields.push(EnumVariantFieldLowering {
                            name: None,
                            ty,
                            llvm_ty,
                        });
                    }
                }
                hir::VariantFields::Struct(named_fields) => {
                    for field in named_fields {
                        let ty = self.substitute_generic_ty(
                            lower_type(self.input.hir, self.input.resolution, field.ty),
                            &substitutions,
                        );
                        let (llvm_ty, layout) =
                            self.enum_payload_field_layout(&ty, span, context)?;
                        payload_size = align_to(payload_size, layout.align);
                        payload_size += layout.size;
                        payload_align = payload_align.max(layout.align);
                        fields.push(EnumVariantFieldLowering {
                            name: Some(field.name.clone()),
                            ty,
                            llvm_ty,
                        });
                    }
                }
            }

            // A variant "has a payload" when it declares fields, whether or not
            // those fields take any space: a `Void` payload is zero-sized but is
            // still a field the patterns and the `?` operator destructure, so the
            // payload type exists for it (an empty `{}` tuple) and the zero
            // bytes it asks for still round-trip through the field GEP.
            let payload_llvm_ty = (!fields.is_empty()).then(|| {
                format!(
                    "{{ {} }}",
                    fields
                        .iter()
                        .map(|field| field.llvm_ty.clone())
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            });
            if payload_llvm_ty.is_some() {
                max_payload_size = max_payload_size.max(align_to(payload_size, payload_align));
                max_payload_align = max_payload_align.max(payload_align);
                payload_declared = true;
            }

            variants.push(EnumVariantLowering {
                name: variant.name.clone(),
                fields,
                payload_llvm_ty,
            });
        }

        // A payload that is declared but takes no bytes keeps a storage slot: the
        // `[0 x i8]` array is a well-formed zero-sized LLVM type, so the tag
        // and payload GEPs a payload-bearing variant needs stay well-typed
        // while the storage costs nothing. The enum keeps the same `{ i64, … }`
        // shape a byte-sized payload gives it, so its layout, alignment and every
        // pattern-lowering path stay the ones they already were.
        let storage = if max_payload_size == 0 {
            payload_declared.then(|| EnumPayloadStorageLowering {
                llvm_ty: "[0 x i8]".to_owned(),
                size: 0,
                align: 1,
            })
        } else {
            Some(self.enum_payload_storage_lowering(
                max_payload_size,
                max_payload_align,
                span,
                context,
            )?)
        };

        let layout = if let Some(storage) = &storage {
            let size = align_to(8, storage.align) + storage.size;
            let align = 8u64.max(storage.align);
            LoadableAbiLayout {
                size: align_to(size, align),
                align,
            }
        } else {
            LoadableAbiLayout { size: 8, align: 8 }
        };
        let llvm_ty = if let Some(storage) = &storage {
            format!("{{ i64, {} }}", storage.llvm_ty)
        } else {
            "{ i64 }".to_owned()
        };

        Ok(EnumLowering {
            llvm_ty,
            layout,
            storage,
            variants,
        })
    }

    /// The LLVM spelling of one enum payload field, and its ABI size and
    /// alignment.
    ///
    /// A `Void` payload is **zero-sized**: it has no value to store, so it
    /// occupies no bytes and asks for no alignment. That is what lets
    /// `Result[Void, E]` exist at all — its `Ok` variant is tag-only, exactly
    /// like a variant declared with no fields. A `Void` field of a *struct* is
    /// still rejected elsewhere: a struct is not a tagged union, so a member
    /// with no layout would leave the struct's own layout undefined.
    ///
    /// `void` is not a storable LLVM type, so the payload field is spelled as
    /// the empty struct `{}` rather than as `void`. LLVM gives `{}` size 0 and
    /// alignment 1, so the field's GEP and any zeroinitializer round-trip
    /// stays well-typed.
    fn enum_payload_field_layout(
        &self,
        ty: &Ty,
        span: Span,
        context: &str,
    ) -> Result<(String, LoadableAbiLayout), Diagnostic> {
        if is_void_ty(ty) {
            return Ok(("{}".to_owned(), LoadableAbiLayout { size: 0, align: 1 }));
        }
        let llvm_ty = self.lower_llvm_type(ty, span, context)?;
        let layout = self.loadable_abi_layout(ty, span, context)?;
        Ok((llvm_ty, layout))
    }

    fn enum_payload_storage_lowering(
        &self,
        size: u64,
        align: u64,
        span: Span,
        context: &str,
    ) -> Result<EnumPayloadStorageLowering, Diagnostic> {
        let element_llvm_ty = match align {
            1 => "i8",
            2 => "i16",
            4 => "i32",
            8 => "i64",
            _ => {
                return Err(Diagnostic::error(format!(
                    "LLVM IR backend foundation does not support {context} payload alignment `{align}` yet"
                ))
                .with_label(Label::new(span)))
            }
        };
        let count = size.div_ceil(align);
        Ok(EnumPayloadStorageLowering {
            llvm_ty: format!("[{count} x {element_llvm_ty}]"),
            size: count * align,
            align,
        })
    }

    fn generic_type_substitutions(
        &self,
        generics: &[hir::GenericParam],
        args: &[Ty],
        ty: &Ty,
        span: Span,
        context: &str,
    ) -> Result<BTreeMap<String, Ty>, Diagnostic> {
        if generics.is_empty() && args.is_empty() {
            return Ok(BTreeMap::new());
        }
        if generics.len() != args.len() {
            return Err(Diagnostic::error(format!(
                "LLVM IR backend foundation does not support {context} `{ty}` yet"
            ))
            .with_label(Label::new(span)));
        }
        Ok(generics
            .iter()
            .zip(args.iter())
            .map(|(generic, arg)| (generic.name.clone(), arg.clone()))
            .collect())
    }

    fn substitute_generic_ty(&self, ty: Ty, substitutions: &BTreeMap<String, Ty>) -> Ty {
        if substitutions.is_empty() {
            return ty;
        }
        match ty {
            Ty::Generic(name) => substitutions
                .get(&name)
                .cloned()
                .unwrap_or(Ty::Generic(name)),
            Ty::Array { element, len } => Ty::Array {
                element: Box::new(self.substitute_generic_ty(*element, substitutions)),
                len,
            },
            Ty::Item {
                item_id,
                name,
                args,
            } => Ty::Item {
                item_id,
                name,
                args: args
                    .into_iter()
                    .map(|arg| self.substitute_generic_ty(arg, substitutions))
                    .collect(),
            },
            Ty::Import { path, args } => Ty::Import {
                path,
                args: args
                    .into_iter()
                    .map(|arg| self.substitute_generic_ty(arg, substitutions))
                    .collect(),
            },
            Ty::Named { path, args } => Ty::Named {
                path,
                args: args
                    .into_iter()
                    .map(|arg| self.substitute_generic_ty(arg, substitutions))
                    .collect(),
            },
            Ty::Pointer { is_const, inner } => Ty::Pointer {
                is_const,
                inner: Box::new(self.substitute_generic_ty(*inner, substitutions)),
            },
            Ty::Tuple(items) => Ty::Tuple(
                items
                    .into_iter()
                    .map(|item| self.substitute_generic_ty(item, substitutions))
                    .collect(),
            ),
            Ty::TaskHandle(output) => {
                Ty::TaskHandle(Box::new(self.substitute_generic_ty(*output, substitutions)))
            }
            Ty::Callable { params, ret } => Ty::Callable {
                params: params
                    .into_iter()
                    .map(|param| self.substitute_generic_ty(param, substitutions))
                    .collect(),
                ret: Box::new(self.substitute_generic_ty(*ret, substitutions)),
            },
            other => other,
        }
    }

    pub(crate) fn enum_variant_lowering_for_path<'b>(
        &self,
        enum_lowering: &'b EnumLowering,
        path: &ql_ast::Path,
        ty: &Ty,
        span: Span,
        context: &str,
    ) -> Result<(usize, &'b EnumVariantLowering), Diagnostic> {
        let Some(variant_name) = path.segments.last() else {
            return Err(Diagnostic::error(format!(
                "LLVM IR backend foundation does not support {context} `{ty}` yet"
            ))
            .with_label(Label::new(span)));
        };
        enum_lowering
            .variants
            .iter()
            .enumerate()
            .find(|(_, variant)| variant.name == *variant_name)
            .ok_or_else(|| {
                Diagnostic::error(format!(
                    "LLVM IR backend foundation could not resolve enum variant `{variant_name}` on `{ty}`"
                ))
                .with_label(Label::new(span))
            })
    }

    /// Resolve a type that reached code generation as an unresolved declared name
    /// to the struct declaration it names.
    ///
    /// A type written by its package-qualified path (`qual.S`) is recorded by
    /// the type checker as `Ty::Import`/`Ty::Named`, not as `Ty::Item`, because
    /// name resolution follows a type path to a declaration only when the path is
    /// a single segment. The declaration is part of this module's HIR when the
    /// build bridged it out of the declaring package, and the path's last
    /// segment names it.
    ///
    /// Only an unambiguous match resolves. A path whose leading segment is not an
    /// import of this module, a name nothing here declares, and a name declared
    /// more than once all stay unresolved and leave the caller's own diagnostic.
    fn resolve_declared_struct_ty(&self, expected_ty: Option<&Ty>) -> Option<Ty> {
        let (path, args) = match expected_ty? {
            Ty::Import { path, args } | Ty::Named { path, args } => (path, args),
            _ => return None,
        };
        let segments: Vec<&str> = path.split('.').collect();
        let name = self.imported_qualified_type_name(&segments)?;
        let mut candidates = self.input.hir.items.iter().copied().filter(|item_id| {
            match &self.input.hir.item(*item_id).kind {
                ItemKind::Struct(struct_decl) => struct_decl.name == *name,
                _ => false,
            }
        });
        let item_id = candidates.next()?;
        if candidates.next().is_some() {
            return None;
        }
        Some(Ty::Item {
            item_id,
            name: name.to_owned(),
            args: args.clone(),
        })
    }

    /// The enum name a package-qualified type path ends in.
    ///
    /// 与 [`Self::resolve_declared_struct_ty`] 同一套规则，只是筛枚举：`try_join`
    /// 的结果类型在 typeck 里是 `std.option.Option[T]` 的导入拼写，需要在这里
    /// 解析成真正声明了 `Some`/`None` 的枚举项，才能构造结果值。
    fn resolve_declared_enum_ty(&self, expected_ty: Option<&Ty>) -> Option<Ty> {
        let (path, args) = match expected_ty? {
            Ty::Import { path, args } | Ty::Named { path, args } => (path, args),
            _ => return None,
        };
        let segments: Vec<&str> = path.split('.').collect();
        let name = self.imported_qualified_type_name(&segments)?;
        let mut candidates = self.input.hir.items.iter().copied().filter(|item_id| {
            match &self.input.hir.item(*item_id).kind {
                ItemKind::Enum(enum_decl) => enum_decl.name == *name,
                _ => false,
            }
        });
        let item_id = candidates.next()?;
        if candidates.next().is_some() {
            return None;
        }
        Some(Ty::Item {
            item_id,
            name: name.to_owned(),
            args: args.clone(),
        })
    }

    /// The struct name a package-qualified type path ends in, when the leading
    /// segment really names an imported module.
    ///
    /// `qual.S` writes an imported module first and the type last, while
    /// `Color.Pick` writes a type declared here first and one of its variants
    /// last. Only the first spelling may be resolved by its last segment, and only
    /// when the leading segment is an import of this module: a path that merely
    /// looks qualified (`other.S`) stays unresolved.
    fn imported_qualified_type_name<'seg>(&self, segments: &'seg [&str]) -> Option<&'seg str> {
        let (qualifier, name) = (segments.first()?, segments.last()?);
        if segments.len() < 2 || qualifier == name || self.names_local_type_item(qualifier) {
            return None;
        }
        self.names_imported_module(qualifier).then_some(name)
    }

    /// Whether `name` heads an import of this module, either as the first segment
    /// of a `use` path or as a module-scope import binding.
    fn names_imported_module(&self, name: &str) -> bool {
        self.input.hir.uses.iter().any(|use_decl| {
            use_decl
                .prefix
                .segments
                .first()
                .is_some_and(|first| first == name)
        }) || self
            .input
            .resolution
            .scopes
            .scopes()
            .iter()
            .flat_map(|scope| scope.type_bindings.iter())
            .any(|binding| {
                binding.name == name && matches!(binding.resolution, TypeResolution::Import(_))
            })
    }

    /// Whether `name` names a struct or enum declared in this module.
    fn names_local_type_item(&self, name: &str) -> bool {
        self.input.hir.items.iter().copied().any(|item_id| {
            match &self.input.hir.item(item_id).kind {
                ItemKind::Struct(struct_decl) => struct_decl.name == name,
                ItemKind::Enum(enum_decl) => enum_decl.name == name,
                _ => false,
            }
        })
    }

    fn resolve_local_struct_path(&self, path: &ql_ast::Path) -> Option<Ty> {
        let name = path.segments.first()?;
        let mut candidates = HashSet::new();

        let segments: Vec<&str> = path.segments.iter().map(String::as_str).collect();
        let qualified_struct_name = self.imported_qualified_type_name(&segments);

        for item_id in self.input.hir.items.iter().copied() {
            if matches!(
                &self.input.hir.item(item_id).kind,
                ItemKind::Struct(struct_decl)
                    if path.segments.len() == 1 && struct_decl.name == *name
                        || qualified_struct_name == Some(struct_decl.name.as_str())
            ) || matches!(
                &self.input.hir.item(item_id).kind,
                ItemKind::Enum(enum_decl) if enum_decl.name == *name
            ) {
                candidates.insert(item_id);
            }
        }

        for scope in self.input.resolution.scopes.scopes() {
            for binding in &scope.type_bindings {
                if binding.name != *name {
                    continue;
                }
                match &binding.resolution {
                    TypeResolution::Item(item_id) => {
                        candidates.insert(*item_id);
                    }
                    TypeResolution::Import(import_binding) => {
                        let Some(target_name) = import_binding.path.segments.last() else {
                            continue;
                        };
                        for item_id in self.input.hir.items.iter().copied() {
                            if matches!(
                                &self.input.hir.item(item_id).kind,
                                ItemKind::Struct(struct_decl) if struct_decl.name == *target_name
                            ) || matches!(
                                &self.input.hir.item(item_id).kind,
                                ItemKind::Enum(enum_decl) if enum_decl.name == *target_name
                            ) {
                                candidates.insert(item_id);
                            }
                        }
                    }
                    TypeResolution::Builtin(_) | TypeResolution::Generic(_) => {}
                }
            }
        }

        let mut candidates = candidates.into_iter();
        let item_id = candidates.next()?;
        if candidates.next().is_some() {
            return None;
        }

        match &self.input.hir.item(item_id).kind {
            ItemKind::Struct(struct_decl) => Some(Ty::Item {
                item_id,
                name: struct_decl.name.clone(),
                args: Vec::new(),
            }),
            ItemKind::Enum(enum_decl) => Some(Ty::Item {
                item_id,
                name: enum_decl.name.clone(),
                args: Vec::new(),
            }),
            _ => None,
        }
    }
}

/// The function a method target names, mirroring ql_mir's lowering helper so
/// drop glue can reach the destructor a `CleanupKind::Drop` names by target.
pub(crate) fn method_function_ref(module: &hir::Module, target: MethodTarget) -> FunctionRef {
    match &module.item(target.item_id).kind {
        ItemKind::Trait(_) => FunctionRef::TraitMethod {
            item: target.item_id,
            index: target.method_index,
        },
        ItemKind::Impl(_) => FunctionRef::ImplMethod {
            item: target.item_id,
            index: target.method_index,
        },
        ItemKind::Extend(_) => FunctionRef::ExtendMethod {
            item: target.item_id,
            index: target.method_index,
        },
        other => panic!("expected method-bearing item, got {other:?}"),
    }
}

impl<'a> ModuleEmitter<'a> {
    /// Collect the destructors of the droppable fields of the type `target`'s
    /// `drop` belongs to, recursively.
    ///
    /// A destructor destroys its value and then its fields, so a wrapped `File`
    /// inside an `impl Drop` struct is released by the field's destructor and not
    /// by the wrapper's body. Reaching that glue needs the field's destructor in
    /// the function list even though no expression names it.
    /// The substitutions each body of `function_ref` is lowered under.
    ///
    /// Reachability is computed before the signature table exists, so it cannot
    /// read a body's instantiation back from `SignatureTable`; it reads the
    /// instantiations mono discovered instead. A body of a generic block that the
    /// module never instantiates contributes no body at all, exactly like the
    /// signature build skips it.
    fn body_specializations(
        &self,
        function_ref: FunctionRef,
    ) -> Vec<(BTreeMap<String, Ty>, BTreeMap<String, usize>)> {
        let instantiations = match &function_ref {
            FunctionRef::Item(item) => self
                .function_instantiations
                .get(item)
                .cloned()
                .unwrap_or_default(),
            FunctionRef::ImplMethod { item, .. } | FunctionRef::ExtendMethod { item, .. } => self
                .impl_instantiations
                .get(item)
                .cloned()
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        if instantiations.is_empty() {
            if matches!(
                &function_ref,
                FunctionRef::ImplMethod { item, .. } | FunctionRef::ExtendMethod { item, .. }
                    if self.block_is_generic(*item)
            ) {
                return Vec::new();
            }
            return vec![(BTreeMap::new(), BTreeMap::new())];
        }
        instantiations
            .into_iter()
            .map(|instantiation| (instantiation.substitutions, instantiation.lengths))
            .collect()
    }

    fn collect_field_destructors_of_ty(
        &self,
        ty: &Ty,
        names: &BTreeMap<String, Ty>,
        lengths: &BTreeMap<String, usize>,
        queue: &mut VecDeque<FunctionRef>,
        depth: usize,
        visited: &mut HashSet<Ty>,
    ) {
        if depth > MAX_FIELD_DESTRUCTOR_DEPTH {
            return;
        }
        match ty {
            Ty::Array { element, .. } => {
                let element = specialize_body_ty(element, names, lengths);
                self.collect_value_destructors_visited(
                    &element,
                    names,
                    lengths,
                    queue,
                    depth + 1,
                    visited,
                );
            }
            Ty::Tuple(items) => {
                let items = items
                    .iter()
                    .map(|item| specialize_body_ty(item, names, lengths))
                    .collect::<Vec<_>>();
                for item in &items {
                    self.collect_value_destructors_visited(
                        item,
                        names,
                        lengths,
                        queue,
                        depth + 1,
                        visited,
                    );
                }
            }
            Ty::Item { item_id, args, .. } => {
                let item = self.input.hir.item(*item_id);
                // 字段类型写在 item 自己的泛型作用域里，遍历时必须用该 item 的
                // 实例化表，不能用外层函数体的 `names`/`lengths`（原因见
                // `item_field_substitutions`）。
                let (item_names, item_lengths) = match &item.kind {
                    ItemKind::Struct(struct_decl) => {
                        item_field_substitutions(&struct_decl.generics, args, names, lengths)
                    }
                    ItemKind::Enum(enum_decl) => {
                        item_field_substitutions(&enum_decl.generics, args, names, lengths)
                    }
                    _ => return,
                };
                let fields = match &item.kind {
                    ItemKind::Struct(struct_decl) => struct_decl
                        .fields
                        .iter()
                        .map(|field| lower_type(self.input.hir, self.input.resolution, field.ty))
                        .collect::<Vec<_>>(),
                    ItemKind::Enum(enum_decl) => enum_decl
                        .variants
                        .iter()
                        .flat_map(|variant| match &variant.fields {
                            hir::VariantFields::Unit => Vec::new(),
                            hir::VariantFields::Tuple(items) => items
                                .iter()
                                .map(|&item| {
                                    lower_type(self.input.hir, self.input.resolution, item)
                                })
                                .collect::<Vec<_>>(),
                            hir::VariantFields::Struct(fields) => fields
                                .iter()
                                .map(|field| {
                                    lower_type(self.input.hir, self.input.resolution, field.ty)
                                })
                                .collect::<Vec<_>>(),
                        })
                        .collect::<Vec<_>>(),
                    _ => return,
                };
                for field_ty in &fields {
                    let field_ty = specialize_body_ty(field_ty, &item_names, &item_lengths);
                    self.collect_value_destructors_visited(
                        &field_ty,
                        &item_names,
                        &item_lengths,
                        queue,
                        depth + 1,
                        visited,
                    );
                }
            }
            _ => {}
        }
    }

    /// Collect the destructor of the value at `ty` itself, then the destructors
    /// of the droppable parts of that value.
    ///
    /// The renderer destroys a value in exactly that order, so every destructor it
    /// may name has to be reachable: an array element or a tuple item whose type
    /// declares `Drop` is named by no expression, only by the drop glue.
    fn collect_value_destructors_of_ty(
        &self,
        ty: &Ty,
        names: &BTreeMap<String, Ty>,
        lengths: &BTreeMap<String, usize>,
        queue: &mut VecDeque<FunctionRef>,
    ) {
        let mut visited = HashSet::new();
        self.collect_value_destructors_visited(ty, names, lengths, queue, 0, &mut visited);
    }

    fn collect_value_destructors_visited(
        &self,
        ty: &Ty,
        names: &BTreeMap<String, Ty>,
        lengths: &BTreeMap<String, usize>,
        queue: &mut VecDeque<FunctionRef>,
        depth: usize,
        visited: &mut HashSet<Ty>,
    ) {
        if depth > MAX_FIELD_DESTRUCTOR_DEPTH {
            return;
        }
        // 每个类型只走一次：析构函数本来就会在队列里按函数去重，正常 IR 不变；
        // 而未来出现间接自引用（`Box[Node]`）时，同一个类型不会被反复展开。
        if !visited.insert(ty.clone()) {
            return;
        }
        if let Some(target) = self.input.typeck.drop_impls().method(ty) {
            queue.push_back(method_function_ref(self.input.hir, target));
        }
        self.collect_field_destructors_of_ty(ty, names, lengths, queue, depth, visited);
    }
}

/// 析构遍历跟随嵌套字段类型的最大深度。
///
/// `visited` 只能挡住结构不变的自引用；若自引用每次参数都在变，就会不断产生新类型，
/// 所以再设一个深度上限。当前语言没有类型会嵌套到这个深度；上限只是防止未来出现
/// 间接类型（堆分配指针属于后续里程碑）时把编译器递归到死。
const MAX_FIELD_DESTRUCTOR_DEPTH: usize = 256;

/// 读取泛型 item 字段类型时，该 item 在一个具体实例下的替换表。
///
/// 字段类型写在 item 自己的泛型作用域里：`Pair[T]` 的 `value: T` 中的 `T` 是 `Pair`
/// 的参数，所以在 `Pair[Bool]` 这个实例下读这些字段，必须把 `Pair` 的 `generics`
/// 与实例的 `args` 绑定。
///
/// 调用方传来的 `names`/`lengths` 属于*外层*实例化：`shout[T]` 以 `Pair[Bool]`
/// 实例化时，它的 `T` 是整个 `Pair[Bool]`。把这张外层表套到 `Pair` 自己的 `T` 上，
/// 字段会被代换回 `Pair[Bool]` 本身，遍历永远到不了叶子，于是无限递归
/// （`trait_generic_impl_default_method` fixture 就是这样把编译器栈撑爆的）。外层表
/// 只作兜底：item 还没有匹配的实例化（泛型模板）时才用它；非泛型 item 不可能引用
/// 外层泛型。
fn item_field_substitutions(
    generics: &[hir::GenericParam],
    args: &[Ty],
    outer_names: &BTreeMap<String, Ty>,
    outer_lengths: &BTreeMap<String, usize>,
) -> (BTreeMap<String, Ty>, BTreeMap<String, usize>) {
    if generics.is_empty() && args.is_empty() {
        return (BTreeMap::new(), BTreeMap::new());
    }
    if generics.len() == args.len() {
        let names = generics
            .iter()
            .zip(args)
            .map(|(generic, arg)| (generic.name.clone(), arg.clone()))
            .collect();
        // item 的泛型只有类型参数（长度泛型只出现在函数和 extend 块上），
        // 所以长度绑定沿用外层的即可。
        return (names, outer_lengths.clone());
    }
    (outer_names.clone(), outer_lengths.clone())
}

/// Whether these parameters are the one entry shape the host wrapper can serve:
/// `fn main(argc: Int, argv: *mut *mut U8)`. `argc` widens from the C
/// `i32` and `argv` is the C `char **` as an opaque pointer.
fn specialize_body_ty(
    ty: &Ty,
    names: &BTreeMap<String, Ty>,
    lengths: &BTreeMap<String, usize>,
) -> Ty {
    if names.is_empty() && lengths.is_empty() {
        return ty.clone();
    }
    let ty = if names.is_empty() {
        ty.clone()
    } else {
        crate::layout::substitute_generic_names(ty, names)
    };
    crate::layout::substitute_generic_lengths(ty, lengths)
}

fn entry_takes_host_argc_argv(params: &[ParamSignature]) -> bool {
    let [argc, argv] = params else {
        return false;
    };
    matches!(argc.ty, Ty::Builtin(BuiltinType::Int))
        && argc.llvm_ty == "i64"
        && !argc.by_reference
        && !argv.by_reference
        && argv.llvm_ty == "ptr"
        && matches!(
            &argv.ty,
            Ty::Pointer {
                is_const: false,
                inner,
            } if matches!(
                inner.as_ref(),
                Ty::Pointer {
                    is_const: false,
                    inner,
                } if matches!(inner.as_ref(), Ty::Builtin(BuiltinType::U8))
            )
        )
}
