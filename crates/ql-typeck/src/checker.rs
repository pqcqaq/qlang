use std::collections::{HashMap, HashSet};

use ql_diagnostics::{Diagnostic, Label};
use ql_hir::{ExprId, FunctionRef, ItemId, LocalId, Module, PatternId};
use ql_resolve::ResolutionMap;

use crate::{drop_impl, duplicates, trait_impls, type_size, typing};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FieldTarget {
    pub item_id: ItemId,
    pub field_index: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MethodTarget {
    pub item_id: ItemId,
    pub method_index: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MemberTarget {
    Field(FieldTarget),
    Method(MethodTarget),
}

/// Which enum a [`QuestionPlan`] is about.
///
/// A module that declares the enum itself has an [`ItemId`] for it. A module that
/// only imports one — `use std.result.Result` with no dependency declaration in
/// scope, which is what a single-file `ql check` or an interface emission sees —
/// has no local item at all, so the enum is identified by the imported path the
/// module wrote. Both forms describe the same two-variant shape, and the operator
/// treats them alike; only the identity differs.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum FallibleEnum {
    /// The enum is declared in this module at this item.
    Local(ItemId),
    /// The enum is imported under this dotted path (for example `std.result.Result`).
    Imported { path: String },
}

/// How `expr?` acts on a checked fallible value: which variant carries the value the
/// operator evaluates to, and which variant carries the error it returns unchanged.
///
/// Later phases read this instead of re-deriving the enum shape, so the operator and its
/// diagnostics keep one authority.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuestionPlan {
    /// The fallible enum both sides of the operator agree on.
    pub fallible: FallibleEnum,
    /// Index of the variant the operator reads the success value out of.
    pub success_variant: usize,
    /// Index of the variant the operator returns early with, when the enum carries an error.
    pub error_variant: Option<usize>,
    /// The payload type the operator evaluates to.
    pub success: crate::Ty,
    /// The payload type the error path hands to the caller unchanged.
    pub error: Option<crate::Ty>,
}

impl FallibleEnum {
    /// The declared name of the variant at `index`.
    ///
    /// A local enum answers from its declaration. An imported enum can only be the
    /// well-known `Result`/`Option` shape [`crate::checker::well_known_fallible_enum`]
    /// recognizes, so the index maps straight onto that shape's fixed variant names.
    pub fn variant_name(&self, index: usize, module: &Module) -> Option<String> {
        match self {
            Self::Local(item_id) => match &module.item(*item_id).kind {
                ql_hir::ItemKind::Enum(enum_decl) => enum_decl
                    .variants
                    .get(index)
                    .map(|variant| variant.name.clone()),
                _ => None,
            },
            Self::Imported { path } => {
                let shape = well_known_fallible_enum(path)?;
                shape
                    .variant_names
                    .get(index)
                    .map(|name| (*name).to_owned())
            }
        }
    }
}

/// The two-variant enum shape a well-known imported path names, in declaration order.
///
/// Only the two paths the stdlib publishes a fallible enum under are recognized. Any
/// other imported path is not known to be fallible, so the operator keeps refusing
/// it instead of guessing a shape from its name.
pub(crate) struct WellKnownFallibleEnum {
    /// The imported type path this shape was recognized from, as written by the module.
    pub path: &'static str,
    /// Variant names in declaration order, so a variant index names a variant.
    pub variant_names: [&'static str; 2],
    /// How many type arguments the enum takes.
    pub generic_arity: usize,
}

/// The path `std.result.Result` and its `Ok(T)` / `Err(E)` shape.
const RESULT_PATH: &str = "std.result.Result";
/// The path `std.option.Option` and its `Some(T)` / `None` shape.
const OPTION_PATH: &str = "std.option.Option";

/// The well-known fallible enum an imported type path names, if it is one of the two
/// shapes the operator understands without a dependency declaration in scope.
pub(crate) fn well_known_fallible_enum(path: &str) -> Option<WellKnownFallibleEnum> {
    if path == RESULT_PATH {
        return Some(WellKnownFallibleEnum {
            path: RESULT_PATH,
            variant_names: ["Ok", "Err"],
            generic_arity: 2,
        });
    }
    if path == OPTION_PATH {
        return Some(WellKnownFallibleEnum {
            path: OPTION_PATH,
            variant_names: ["Some", "None"],
            generic_arity: 1,
        });
    }
    None
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TypeckResult {
    diagnostics: Vec<Diagnostic>,
    expr_types: HashMap<ExprId, crate::Ty>,
    pattern_types: HashMap<PatternId, crate::Ty>,
    local_types: HashMap<LocalId, crate::Ty>,
    member_targets: HashMap<ExprId, MemberTarget>,
    call_targets: HashMap<ExprId, FunctionRef>,
    call_type_arguments: HashMap<ExprId, Vec<crate::Ty>>,
    /// 每个泛型调用点钉死的数组长度实参，按被调函数声明的长度参数顺序。
    call_array_lengths: HashMap<ExprId, Vec<crate::TyArrayLen>>,
    nonexhaustive_matches: HashSet<ExprId>,
    question_plans: HashMap<ExprId, QuestionPlan>,
    drop_impls: drop_impl::DropImpls,
}

impl TypeckResult {
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    pub fn into_diagnostics(self) -> Vec<Diagnostic> {
        self.diagnostics
    }

    pub fn expr_ty(&self, expr_id: ExprId) -> Option<&crate::Ty> {
        self.expr_types.get(&expr_id)
    }

    pub fn pattern_ty(&self, pattern_id: PatternId) -> Option<&crate::Ty> {
        self.pattern_types.get(&pattern_id)
    }

    pub fn local_ty(&self, local_id: LocalId) -> Option<&crate::Ty> {
        self.local_types.get(&local_id)
    }

    pub fn member_target(&self, expr_id: ExprId) -> Option<MemberTarget> {
        self.member_targets.get(&expr_id).copied()
    }

    /// Return the overload candidate chosen for a call whose callee names an
    /// overloaded function, so later phases call the selected declaration.
    pub fn call_target(&self, callee: ExprId) -> Option<FunctionRef> {
        self.call_targets.get(&callee).copied()
    }

    /// The concrete type arguments a call of a generic callee pinned down, in
    /// the callee's declaration order, when they are all concrete.
    ///
    /// `None` means the call is not a generic instantiation the backend can
    /// lower: either the callee declares no generics, or an argument did not
    /// pin one of them to a concrete type (a call inside a generic body
    /// whose own call sites supply the type later).
    pub fn call_type_arguments(&self, callee: ExprId) -> Option<&[crate::Ty]> {
        self.call_type_arguments
            .get(&callee)
            .map(std::vec::Vec::as_slice)
    }

    /// 调用点钉死的数组长度实参，按被调函数声明的长度参数顺序。
    ///
    /// 与 [`Self::call_type_arguments`] 并列但独立：长度参数不是类型参数，
    /// 后端按「元素类型 + 长度」生成实例，长度必须以数字形式单独传下去。
    /// `None` 表示这个调用没有可用的长度实例（不是泛型调用，或某个长度参数
    /// 没被钉死）——此时调用只可能留在调用点内联处理。
    pub fn call_array_lengths(&self, callee: ExprId) -> Option<&[crate::TyArrayLen]> {
        self.call_array_lengths
            .get(&callee)
            .map(std::vec::Vec::as_slice)
    }

    /// Iterate every call whose callee names an overloaded function together
    /// with the declaration the type checker selected for it.
    pub fn call_targets(&self) -> impl Iterator<Item = (ExprId, FunctionRef)> + '_ {
        self.call_targets
            .iter()
            .map(|(&callee, &function)| (callee, function))
    }

    /// The compiler-known `Drop` implementations, so later phases can call a
    /// destructor by id.
    pub fn drop_impls(&self) -> &drop_impl::DropImpls {
        &self.drop_impls
    }

    /// How `expr?` acts on the value it was applied to, so later phases lower the
    /// operator from this plan instead of re-deriving the enum shape.
    pub fn question_plan(&self, expr_id: ExprId) -> Option<&QuestionPlan> {
        self.question_plans.get(&expr_id)
    }

    /// Reports whether a `match` was already diagnosed as non-exhaustive, so later stages can
    /// keep a fallthrough from reading a value that no arm produced.
    pub fn match_is_nonexhaustive(&self, expr_id: ExprId) -> bool {
        self.nonexhaustive_matches.contains(&expr_id)
    }

    /// Every type this analysis assigned to an expression, pattern, or local.
    ///
    /// Backends use it to find the concrete instantiations a generic item is used at, because the
    /// instantiation is only known where a value of the instantiated type appears.
    pub fn known_types(&self) -> impl Iterator<Item = &crate::Ty> + '_ {
        self.expr_types
            .values()
            .chain(self.pattern_types.values())
            .chain(self.local_types.values())
    }
}

/// Run the current Phase 2 semantic checks over lowered HIR plus name-resolution data.
pub fn check_module(module: &Module, resolution: &ResolutionMap) -> Vec<Diagnostic> {
    analyze_module(module, resolution).into_diagnostics()
}

/// Run duplicate and first-pass typing checks and preserve queryable semantic results.
pub fn analyze_module(module: &Module, resolution: &ResolutionMap) -> TypeckResult {
    analyze_module_with_imported_methods(module, resolution, &crate::ImportedMethodTable::new())
}

/// Like [`analyze_module`], but member lookup on imported types also consults the
/// public methods their defining packages declare.
///
/// A `use dep.Bag` import carries the package's public `impl`/`extend` methods, so
/// `bag.push(value)` resolves without a per-method import. Callers without a
/// dependency interface (bare sources, interface emission) keep the plain entry
/// point above, whose empty table leaves every existing behaviour unchanged.
pub fn analyze_module_with_imported_methods(
    module: &Module,
    resolution: &ResolutionMap,
    imported_methods: &crate::ImportedMethodTable,
) -> TypeckResult {
    let trait_impls = trait_impls::check_module(module, resolution);
    let typing = typing::analyze_module(
        module,
        resolution,
        trait_impls.ignored_impls(),
        imported_methods,
    );
    let known_types = typing
        .expr_types
        .values()
        .chain(typing.pattern_types.values())
        .chain(typing.local_types.values())
        .cloned()
        .collect::<Vec<_>>();
    let (drop_diagnostics, drop_impls) =
        drop_impl::check_module(module, resolution, &typing.member_targets, &known_types);
    let mut diagnostics = duplicates::check_module(module);
    diagnostics.extend(type_size::check_module(module, resolution));
    // HIR 降级阶段发现的模式限制（嵌套的或模式 / 区间模式）也归 typeck 输出，
    // 这样 `ql check` 只有一条诊断通道，错误顺序也稳定（先降级、后类型）。
    diagnostics.extend(module.pattern_diagnostics.iter().map(|issue| {
        Diagnostic::error(issue.message.clone())
            .with_label(Label::new(issue.span).with_message("pattern here"))
    }));
    diagnostics.extend(trait_impls.diagnostics);
    diagnostics.extend(typing.diagnostics);
    diagnostics.extend(drop_diagnostics);

    TypeckResult {
        diagnostics,
        expr_types: typing.expr_types,
        pattern_types: typing.pattern_types,
        local_types: typing.local_types,
        member_targets: typing.member_targets,
        call_targets: typing.call_targets,
        call_type_arguments: typing.call_type_arguments,
        call_array_lengths: typing.call_array_lengths,
        nonexhaustive_matches: typing.nonexhaustive_matches,
        question_plans: typing.question_plans,
        drop_impls,
    }
}
