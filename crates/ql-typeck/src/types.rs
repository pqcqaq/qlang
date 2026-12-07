use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

use ql_hir::{
    ArrayLen, Function, FunctionRef, GenericParam, ItemId, ItemKind, Module, Param, TypeId,
    TypeKind,
};
use ql_resolve::{BuiltinType, ImportBinding, ResolutionMap, TypeResolution};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Ty {
    Unknown,
    Builtin(BuiltinType),
    Generic(String),
    Array {
        element: Box<Ty>,
        len: TyArrayLen,
    },
    Item {
        item_id: ItemId,
        name: String,
        args: Vec<Ty>,
    },
    Import {
        path: String,
        args: Vec<Ty>,
    },
    Named {
        path: String,
        args: Vec<Ty>,
    },
    Pointer {
        is_const: bool,
        inner: Box<Ty>,
    },
    Tuple(Vec<Ty>),
    TaskHandle(Box<Ty>),
    Callable {
        params: Vec<Ty>,
        ret: Box<Ty>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TyArrayLen {
    Known(usize),
    Generic(String),
}

impl TyArrayLen {
    pub fn compatible_with(&self, actual: &Self) -> bool {
        matches!(
            (self, actual),
            (Self::Generic(_), _) | (_, Self::Generic(_))
        ) || self == actual
    }

    pub fn as_known(&self) -> Option<usize> {
        match self {
            Self::Known(len) => Some(*len),
            Self::Generic(_) => None,
        }
    }
}

impl fmt::Display for TyArrayLen {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Known(len) => write!(f, "{len}"),
            Self::Generic(name) => f.write_str(name),
        }
    }
}

impl Ty {
    pub fn is_unknown(&self) -> bool {
        matches!(self, Self::Unknown)
    }

    pub fn is_bool(&self) -> bool {
        matches!(self, Self::Builtin(BuiltinType::Bool))
    }

    pub fn is_numeric(&self) -> bool {
        matches!(
            self,
            Self::Builtin(
                BuiltinType::Int
                    | BuiltinType::UInt
                    | BuiltinType::I8
                    | BuiltinType::I16
                    | BuiltinType::I32
                    | BuiltinType::I64
                    | BuiltinType::ISize
                    | BuiltinType::U8
                    | BuiltinType::U16
                    | BuiltinType::U32
                    | BuiltinType::U64
                    | BuiltinType::USize
                    | BuiltinType::F32
                    | BuiltinType::F64
            )
        )
    }

    /// Whether the type still names an unknown type anywhere in it.
    ///
    /// This is stricter than [`Ty::contains_unresolved`]: a type parameter that
    /// only the enclosing generic instantiation will pin down is deferred, not
    /// unknown, while a type inference failed to determine at all is unknown.
    pub fn contains_unknown(&self) -> bool {
        match self {
            Self::Unknown => true,
            Self::Generic(_) => false,
            Self::Array { element, .. } => element.contains_unknown(),
            Self::Pointer { inner, .. } | Self::TaskHandle(inner) => inner.contains_unknown(),
            Self::Tuple(items) => items.iter().any(Self::contains_unknown),
            Self::Item { args, .. }
            | Self::Import { args, .. }
            | Self::Named { args, .. } => args.iter().any(Self::contains_unknown),
            Self::Callable { params, ret } => {
                params.iter().any(Self::contains_unknown) || ret.contains_unknown()
            }
            Self::Builtin(_) => false,
        }
    }

    /// Whether the type still names a type parameter or an unknown type
    /// anywhere in it, so it is not a type a value can have once the
    /// program is concrete.
    pub fn contains_unresolved(&self) -> bool {
        match self {
            Self::Generic(_) => true,
            _ => self.contains_unknown(),
        }
    }

    /// Whether the type mentions a type parameter anywhere in it.
    ///
    /// A generic body may hold a value whose concrete type only the enclosing
    /// instantiation pins down. Such a value can still own something
    /// (`struct Holder[T] { value: T }`), so the drop glue walk has to treat it
    /// as droppable and let code generation decide per instantiation.
    pub fn contains_generic(&self) -> bool {
        match self {
            Self::Generic(_) => true,
            Self::Array { element, len } => {
                element.contains_generic() || matches!(len, TyArrayLen::Generic(_))
            }
            Self::Pointer { inner, .. } | Self::TaskHandle(inner) => inner.contains_generic(),
            Self::Tuple(items) => items.iter().any(Self::contains_generic),
            Self::Item { args, .. } | Self::Import { args, .. } | Self::Named { args, .. } => {
                args.iter().any(Self::contains_generic)
            }
            Self::Callable { params, ret } => {
                params.iter().any(Self::contains_generic) || ret.contains_generic()
            }
            Self::Unknown | Self::Builtin(_) => false,
        }
    }

    pub fn is_never(&self) -> bool {
        matches!(self, Self::Builtin(BuiltinType::Never))
    }

    pub fn task_output(&self) -> Option<&Ty> {
        match self {
            Self::TaskHandle(output) => Some(output),
            _ => None,
        }
    }

    pub fn compatible_with(&self, actual: &Ty) -> bool {
        match (self, actual) {
            (Ty::Unknown, _) | (_, Ty::Unknown) => true,
            // `Never` is the bottom type: no value of that type can ever exist, so a `Never`
            // actual coerces to every expected type. The reverse does not hold — only `Never`
            // (or `Unknown`) is a valid expected `Never`, which the `Builtin` arm below
            // already enforces.
            (_, Ty::Builtin(BuiltinType::Never)) => true,
            (Ty::Builtin(left), Ty::Builtin(right)) => left == right,
            (Ty::Generic(_), _) | (_, Ty::Generic(_)) => true,
            (
                Ty::Array {
                    element: left_element,
                    len: left_len,
                },
                Ty::Array {
                    element: right_element,
                    len: right_len,
                },
            ) => left_len.compatible_with(right_len) && left_element.compatible_with(right_element),
            (
                Ty::Item {
                    item_id: left_item,
                    args: left_args,
                    ..
                },
                Ty::Item {
                    item_id: right_item,
                    args: right_args,
                    ..
                },
            ) => {
                left_item == right_item
                    && left_args.len() == right_args.len()
                    && left_args
                        .iter()
                        .zip(right_args)
                        .all(|(left, right)| left.compatible_with(right))
            }
            (
                Ty::Import {
                    path: left_path,
                    args: left_args,
                },
                Ty::Import {
                    path: right_path,
                    args: right_args,
                },
            )
            | (
                Ty::Named {
                    path: left_path,
                    args: left_args,
                },
                Ty::Named {
                    path: right_path,
                    args: right_args,
                },
            ) => {
                left_path == right_path
                    && left_args.len() == right_args.len()
                    && left_args
                        .iter()
                        .zip(right_args)
                        .all(|(left, right)| left.compatible_with(right))
            }
            (
                Ty::Pointer {
                    is_const: left_const,
                    inner: left_inner,
                },
                Ty::Pointer {
                    is_const: right_const,
                    inner: right_inner,
                },
            ) => {
                // A `*mut T` value coerces to `*const T`, but not the reverse. An untyped raw
                // null pointer, which is how a bare `none` lowers, carries neither a pointee nor a
                // mutability, so it is compatible with every raw pointer.
                let left_is_untyped_null = *left_const && left_inner.is_unknown();
                let right_is_untyped_null = *right_const && right_inner.is_unknown();
                left_is_untyped_null
                    || right_is_untyped_null
                    || ((!right_const || *left_const) && left_inner.compatible_with(right_inner))
            }
            (Ty::Tuple(left_items), Ty::Tuple(right_items)) => {
                left_items.len() == right_items.len()
                    && left_items
                        .iter()
                        .zip(right_items)
                        .all(|(left, right)| left.compatible_with(right))
            }
            (Ty::TaskHandle(left), Ty::TaskHandle(right)) => left.compatible_with(right),
            (
                Ty::Callable {
                    params: left_params,
                    ret: left_ret,
                },
                Ty::Callable {
                    params: right_params,
                    ret: right_ret,
                },
            ) => {
                left_params.len() == right_params.len()
                    && left_params
                        .iter()
                        .zip(right_params)
                        .all(|(left, right)| left.compatible_with(right))
                    && left_ret.compatible_with(right_ret)
            }
            _ => false,
        }
    }

    pub fn from_function(module: &Module, resolution: &ResolutionMap, function: &Function) -> Ty {
        let params = function
            .params
            .iter()
            .filter_map(|param| match param {
                Param::Regular(param) => Some(lower_type(module, resolution, param.ty)),
                Param::Receiver(_) => None,
            })
            .collect();
        let ret = Box::new({
            let output = function
                .return_type
                .map(|type_id| lower_type(module, resolution, type_id))
                .unwrap_or_else(void_ty);
            if function.is_async {
                Ty::TaskHandle(Box::new(output))
            } else {
                output
            }
        });

        Ty::Callable { params, ret }
    }

    pub fn from_function_ref(
        module: &Module,
        resolution: &ResolutionMap,
        function_ref: FunctionRef,
    ) -> Ty {
        Self::from_function(module, resolution, module.function(function_ref))
    }
}

impl fmt::Display for Ty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Ty::Unknown => f.write_str("<unknown>"),
            Ty::Builtin(builtin) => f.write_str(builtin_name(*builtin)),
            Ty::Generic(name) => f.write_str(name),
            Ty::Array { element, len } => write!(f, "[{element}; {len}]"),
            Ty::Item { name, args, .. } => write_named(f, name, args),
            Ty::Import { path, args } | Ty::Named { path, args } => write_named(f, path, args),
            Ty::Pointer { is_const, inner } => {
                if *is_const {
                    write!(f, "*const {inner}")
                } else {
                    write!(f, "*mut {inner}")
                }
            }
            Ty::Tuple(items) => {
                f.write_str("(")?;
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{item}")?;
                }
                if items.len() == 1 {
                    f.write_str(",")?;
                }
                f.write_str(")")
            }
            Ty::TaskHandle(output) => write!(f, "Task[{output}]"),
            Ty::Callable { params, ret } => {
                f.write_str("(")?;
                for (index, param) in params.iter().enumerate() {
                    if index > 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{param}")?;
                }
                write!(f, ") -> {ret}")
            }
        }
    }
}

pub fn lower_type(module: &Module, resolution: &ResolutionMap, type_id: TypeId) -> Ty {
    let ty = module.ty(type_id);
    match &ty.kind {
        TypeKind::Pointer { is_const, inner } => Ty::Pointer {
            is_const: *is_const,
            inner: Box::new(lower_type(module, resolution, *inner)),
        },
        TypeKind::Array { element, len } => Ty::Array {
            element: Box::new(lower_type(module, resolution, *element)),
            len: match len {
                ArrayLen::Known(len) => TyArrayLen::Known(*len),
                ArrayLen::Generic(name) => TyArrayLen::Generic(name.clone()),
            },
        },
        TypeKind::Named { path, args } => {
            let args: Vec<_> = args
                .iter()
                .map(|&arg| lower_type(module, resolution, arg))
                .collect();
            let path_text = path.segments.join(".");
            let is_single_segment = path.segments.len() == 1;
            if is_single_segment
                && path_text == "Task"
                && args.len() == 1
                && resolution.type_resolution(type_id).is_none()
            {
                return Ty::TaskHandle(Box::new(args.into_iter().next().unwrap()));
            }
            // 保守降级（语句级诊断恢复的吸收规则）：解析阶段对单段未知类型名
            // 已经报过 `unresolved type`，这里把它降级为 `Ty::Unknown`（吸收型
            // 错误类型），而不是继续当作 `Ty::Named` 参与后续比较。`Ty::Unknown`
            // 在与任何类型做 `compatible_with` 比较时都返回真，于是只吸收该语句
            // 下游的检查（值类型比对、cast、sizeof 等），不再把解析错误级联成
            // 与本处无关的类型不匹配；同一函数体内后续语句的独立错误仍照常报出。
            //
            // 只降级单段路径：多段路径（如 `a.Missing`）没有解析结果时解析阶段
            // 不产生任何诊断，降级会静默掩盖错误，因此保留 `Ty::Named` 让后续
            // 检查继续报出；`Task`/`Drop` 是编译器内建的“无解析结果”类型，
            // 必须保留各自语义，也不能降级。
            if is_single_segment
                && resolution.type_resolution(type_id).is_none()
                && path_text != "Task"
                && path_text != "Drop"
            {
                return Ty::Unknown;
            }
            match resolution.type_resolution(type_id) {
                Some(TypeResolution::Builtin(builtin)) if is_single_segment => {
                    Ty::Builtin(*builtin)
                }
                Some(TypeResolution::Generic(_)) if is_single_segment => Ty::Generic(path_text),
                Some(TypeResolution::Item(item_id)) if is_single_segment => Ty::Item {
                    item_id: *item_id,
                    name: item_display_name(module, *item_id),
                    args,
                },
                Some(TypeResolution::Import(import_binding)) if is_single_segment => {
                    if let Some(item_id) = local_item_for_import_binding(module, import_binding) {
                        Ty::Item {
                            item_id,
                            name: item_display_name(module, item_id),
                            args,
                        }
                    } else {
                        Ty::Import {
                            path: import_binding.path.segments.join("."),
                            args,
                        }
                    }
                }
                Some(TypeResolution::Builtin(_))
                | Some(TypeResolution::Generic(_))
                | Some(TypeResolution::Item(_))
                | Some(TypeResolution::Import(_))
                | None => Ty::Named {
                    path: path_text,
                    args,
                },
            }
        }
        TypeKind::Tuple(items) => Ty::Tuple(
            items
                .iter()
                .map(|&item| lower_type(module, resolution, item))
                .collect(),
        ),
        TypeKind::Callable { params, ret } => Ty::Callable {
            params: params
                .iter()
                .map(|&param| lower_type(module, resolution, param))
                .collect(),
            ret: Box::new(lower_type(module, resolution, *ret)),
        },
    }
}

pub(crate) fn generic_type_substitutions(
    generics: &[GenericParam],
    args: &[Ty],
) -> Option<BTreeMap<String, Ty>> {
    if args.is_empty() {
        return Some(BTreeMap::new());
    }
    if generics.len() != args.len() {
        return None;
    }

    Some(
        generics
            .iter()
            .zip(args.iter())
            .map(|(generic, arg)| (generic.name.clone(), arg.clone()))
            .collect(),
    )
}

pub(crate) fn substitute_generic_ty(ty: Ty, substitutions: &BTreeMap<String, Ty>) -> Ty {
    if substitutions.is_empty() {
        return ty;
    }

    match ty {
        Ty::Generic(name) => substitutions
            .get(&name)
            .cloned()
            .unwrap_or(Ty::Generic(name)),
        Ty::Array { element, len } => Ty::Array {
            element: Box::new(substitute_generic_ty(*element, substitutions)),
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
                .map(|arg| substitute_generic_ty(arg, substitutions))
                .collect(),
        },
        Ty::Import { path, args } => Ty::Import {
            path,
            args: args
                .into_iter()
                .map(|arg| substitute_generic_ty(arg, substitutions))
                .collect(),
        },
        Ty::Named { path, args } => Ty::Named {
            path,
            args: args
                .into_iter()
                .map(|arg| substitute_generic_ty(arg, substitutions))
                .collect(),
        },
        Ty::Pointer { is_const, inner } => Ty::Pointer {
            is_const,
            inner: Box::new(substitute_generic_ty(*inner, substitutions)),
        },
        Ty::Tuple(items) => Ty::Tuple(
            items
                .into_iter()
                .map(|item| substitute_generic_ty(item, substitutions))
                .collect(),
        ),
        Ty::TaskHandle(output) => {
            Ty::TaskHandle(Box::new(substitute_generic_ty(*output, substitutions)))
        }
        Ty::Callable { params, ret } => Ty::Callable {
            params: params
                .into_iter()
                .map(|param| substitute_generic_ty(param, substitutions))
                .collect(),
            ret: Box::new(substitute_generic_ty(*ret, substitutions)),
        },
        other => other,
    }
}

/// Generic arguments inferred for one call: type parameters bound to actual types
/// and array length parameters bound to actual lengths.
#[derive(Clone, Debug, Default)]
pub(crate) struct GenericBindings {
    types: BTreeMap<String, Ty>,
    /// 每个调用点钉死的数组长度参数。
    ///
    /// 绑定的是完整的 [`TyArrayLen`] 而不是具体长度：泛型体把自身的长度参数
    /// 透传给被调函数（`inner[N]`）时，被调参数被钉在符号长度上，而不是数字。
    lengths: BTreeMap<String, TyArrayLen>,
    /// 同一组实参把同一个长度参数钉成两个不同长度的冲突记录。
    length_conflicts: BTreeMap<String, (TyArrayLen, TyArrayLen)>,
}

impl GenericBindings {
    /// The concrete type a type parameter was bound to, when the call pinned it.
    pub(crate) fn type_binding(&self, name: &str) -> Option<&Ty> {
        self.types.get(name)
    }

    /// 调用点钉死的数组长度参数，未推断出时返回 `None`。
    pub(crate) fn length_binding(&self, name: &str) -> Option<&TyArrayLen> {
        self.lengths.get(name)
    }

    /// 长度参数的冲突：`(参数名, 首个绑定, 与之冲突的绑定)`，按首次出现顺序。
    pub(crate) fn length_conflicts(
        &self,
    ) -> impl Iterator<Item = (&str, &TyArrayLen, &TyArrayLen)> {
        self.length_conflicts
            .iter()
            .map(|(name, (first, second))| (name.as_str(), first, second))
    }

    /// Add the type parameters `other` pinned down that `self` left open.
    ///
    /// A call is bound by its arguments and its result slot alike:
    /// `let n: *mut Int = null_ptr();` names its type parameter nowhere
    /// but in the type its result is stored into. A parameter both bind is
    /// already bound, so `other` only ever adds.
    pub(crate) fn fill_open_types(&mut self, other: &GenericBindings) {
        for (name, ty) in &other.types {
            if self.types.contains_key(name) {
                continue;
            }
            self.types.insert(name.clone(), ty.clone());
        }
    }

    /// 补上 `other` 推断出的、`self` 仍留空的数组长度参数。
    ///
    /// 回填发生在类型参数之后，因为长度参数常常只能从返回槽位或形参的
    /// 嵌套数组结构里推出来；已有绑定保持不变，`other` 只增不改。
    pub(crate) fn fill_open_lengths(&mut self, other: &GenericBindings) {
        for (name, len) in &other.lengths {
            if self.lengths.contains_key(name) {
                continue;
            }
            self.lengths.insert(name.clone(), len.clone());
        }
    }
}

/// Collect the array length parameters `ty` spells, e.g. `N` in `[Int; N]`.
///
/// A length parameter is not a type parameter: it is bound through
/// [`GenericBindings::lengths`] and a call that leaves one open is a limitation
/// of length generics, not an uninferable type argument.
pub(crate) fn collect_array_length_generic_names(ty: &Ty, names: &mut BTreeSet<String>) {
    match ty {
        Ty::Unknown | Ty::Builtin(_) | Ty::Generic(_) => {}
        Ty::Array { element, len } => {
            if let TyArrayLen::Generic(name) = len {
                names.insert(name.clone());
            }
            collect_array_length_generic_names(element, names);
        }
        Ty::Item { args, .. } | Ty::Import { args, .. } | Ty::Named { args, .. } => {
            for arg in args {
                collect_array_length_generic_names(arg, names);
            }
        }
        Ty::Pointer { inner, .. } | Ty::TaskHandle(inner) => {
            collect_array_length_generic_names(inner, names);
        }
        Ty::Tuple(items) => {
            for item in items {
                collect_array_length_generic_names(item, names);
            }
        }
        Ty::Callable { params, ret } => {
            for param in params {
                collect_array_length_generic_names(param, names);
            }
            collect_array_length_generic_names(ret, names);
        }
    }
}

/// 函数声明的数组长度参数名，按声明顺序返回。
///
/// 长度参数和类型参数共用 `function.generics` 这一个形参列表，只有出现在形参
/// 或返回类型数组长度位置上的名字才是长度参数。长度参数需要单独的通道传递：
/// 它绑定的是长度而不是类型，`[T; N]` 里的 `N` 不能当成类型实参。
pub fn function_array_length_generics(
    module: &Module,
    resolution: &ResolutionMap,
    function: &Function,
) -> Vec<String> {
    let mut length_names = BTreeSet::new();
    for param in &function.params {
        if let Param::Regular(param) = param {
            collect_array_length_generic_names(
                &lower_type(module, resolution, param.ty),
                &mut length_names,
            );
        }
    }
    if let Some(return_type) = function.return_type {
        collect_array_length_generic_names(
            &lower_type(module, resolution, return_type),
            &mut length_names,
        );
    }
    function
        .generics
        .iter()
        .map(|generic| generic.name.clone())
        .filter(|name| length_names.contains(name))
        .collect()
}

/// Infer the substitutions for a call by structurally matching each declared
/// parameter type against the actual argument type. A type parameter that no
/// argument pins down, or that two arguments pin down differently, stays unbound,
/// so its occurrences keep the original `Ty::Generic` instead of widening to
/// `Ty::Unknown`.
pub(crate) fn infer_generic_bindings(
    generics: &[String],
    params: &[Ty],
    args: &[Ty],
) -> GenericBindings {
    let declared: BTreeSet<&str> = generics.iter().map(String::as_str).collect();
    let mut bindings = GenericBindings::default();
    let mut conflicts = BTreeSet::new();

    for (param, actual) in params.iter().zip(args.iter()) {
        collect_generic_bindings(param, actual, &declared, &mut bindings, &mut conflicts);
    }

    for name in conflicts {
        bindings.types.remove(&name);
        bindings.lengths.remove(&name);
    }
    bindings
}

/// Infer the type arguments a call pins down when an argument is itself still a
/// type parameter.
///
/// This is [`infer_generic_bindings`]'s deferred counterpart: `inner(w)` with
/// `w: Wrap[T]` instantiates `U` at `T`, and the enclosing instantiation of the
/// body makes `T` concrete. Only the call-site record uses this - type checking
/// itself keeps refusing to bind a parameter to a still-generic argument, so a
/// mismatch inside a generic body is still reported.
pub(crate) fn infer_deferred_generic_bindings(
    generics: &[String],
    params: &[Ty],
    args: &[Ty],
) -> GenericBindings {
    let declared: BTreeSet<&str> = generics.iter().map(String::as_str).collect();
    let mut bindings = GenericBindings::default();
    let mut conflicts = BTreeSet::new();

    for (param, actual) in params.iter().zip(args.iter()) {
        collect_deferred_bindings(param, actual, &declared, &mut bindings, &mut conflicts);
    }

    for name in conflicts {
        bindings.types.remove(&name);
        bindings.lengths.remove(&name);
    }
    bindings
}

fn collect_deferred_bindings(
    param: &Ty,
    actual: &Ty,
    declared: &BTreeSet<&str>,
    bindings: &mut GenericBindings,
    conflicts: &mut BTreeSet<String>,
) {
    if actual.is_unknown() {
        return;
    }

    match (param, actual) {
        (Ty::Generic(name), actual) => {
            if declared.contains(name.as_str()) {
                bind_deferred_type(name, actual, bindings, conflicts);
            }
        }
        (
            Ty::Array {
                element: param_element,
                len: param_len,
            },
            Ty::Array {
                element: actual_element,
                len: actual_len,
            },
        ) => {
            // 泛型体把自身长度参数透传给被调函数（`inner[N]`）时，被调参数被钉
            // 在符号长度上；只有完全未知的长度才表示这个参数留待后续推断。
            if let TyArrayLen::Generic(name) = param_len
                && declared.contains(name.as_str())
            {
                bind_generic_length(name, actual_len, bindings, conflicts);
            }
            collect_deferred_bindings(param_element, actual_element, declared, bindings, conflicts)
        }
        (
            Ty::Item {
                item_id: param_item,
                args: param_args,
                ..
            },
            Ty::Item {
                item_id: actual_item,
                args: actual_args,
                ..
            },
        ) => {
            if param_item == actual_item {
                collect_deferred_arg_bindings(
                    param_args,
                    actual_args,
                    declared,
                    bindings,
                    conflicts,
                );
            }
        }
        (
            Ty::Import {
                path: param_path,
                args: param_args,
            },
            Ty::Import {
                path: actual_path,
                args: actual_args,
            },
        )
        | (
            Ty::Named {
                path: param_path,
                args: param_args,
            },
            Ty::Named {
                path: actual_path,
                args: actual_args,
            },
        ) => {
            if param_path == actual_path {
                collect_deferred_arg_bindings(
                    param_args,
                    actual_args,
                    declared,
                    bindings,
                    conflicts,
                );
            }
        }
        (
            Ty::Pointer {
                inner: param_inner, ..
            },
            Ty::Pointer {
                inner: actual_inner, ..
            },
        ) => collect_deferred_bindings(param_inner, actual_inner, declared, bindings, conflicts),
        (Ty::Tuple(param_items), Ty::Tuple(actual_items)) => collect_deferred_arg_bindings(
            param_items,
            actual_items,
            declared,
            bindings,
            conflicts,
        ),
        (Ty::TaskHandle(param_output), Ty::TaskHandle(actual_output)) => {
            collect_deferred_bindings(param_output, actual_output, declared, bindings, conflicts)
        }
        (
            Ty::Callable {
                params: param_params,
                ret: param_ret,
            },
            Ty::Callable {
                params: actual_params,
                ret: actual_ret,
            },
        ) => {
            collect_deferred_arg_bindings(
                param_params,
                actual_params,
                declared,
                bindings,
                conflicts,
            );
            collect_deferred_bindings(param_ret, actual_ret, declared, bindings, conflicts);
        }
        _ => {}
    }
}

fn collect_deferred_arg_bindings(
    param_args: &[Ty],
    actual_args: &[Ty],
    declared: &BTreeSet<&str>,
    bindings: &mut GenericBindings,
    conflicts: &mut BTreeSet<String>,
) {
    if param_args.len() != actual_args.len() {
        return;
    }
    for (param, actual) in param_args.iter().zip(actual_args.iter()) {
        collect_deferred_bindings(param, actual, declared, bindings, conflicts);
    }
}

fn bind_deferred_type(
    name: &str,
    actual: &Ty,
    bindings: &mut GenericBindings,
    conflicts: &mut BTreeSet<String>,
) {
    if conflicts.contains(name) {
        return;
    }
    match bindings.types.get(name) {
        Some(existing) if existing == actual => {}
        Some(_) => {
            conflicts.insert(name.to_string());
        }
        None => {
            bindings.types.insert(name.to_string(), actual.clone());
        }
    }
}

fn collect_generic_bindings(
    param: &Ty,
    actual: &Ty,
    declared: &BTreeSet<&str>,
    bindings: &mut GenericBindings,
    conflicts: &mut BTreeSet<String>,
) {
    if actual.is_unknown() {
        return;
    }

    match (param, actual) {
        (Ty::Generic(name), actual) => {
            if declared.contains(name.as_str()) {
                bind_generic_type(name, actual, bindings, conflicts);
            }
        }
        (
            Ty::Array {
                element: param_element,
                len: param_len,
            },
            Ty::Array {
                element: actual_element,
                len: actual_len,
            },
        ) => {
            // 只有具体长度能钉死数组长度参数；长度未知或本身是符号长度时，
            // 由延迟推断（`collect_deferred_bindings`）接手，这里不绑定。
            if let (TyArrayLen::Generic(name), TyArrayLen::Known(_)) = (param_len, actual_len)
                && declared.contains(name.as_str())
            {
                bind_generic_length(name, actual_len, bindings, conflicts);
            }
            collect_generic_bindings(param_element, actual_element, declared, bindings, conflicts);
        }
        (
            Ty::Item {
                item_id: param_item,
                args: param_args,
                ..
            },
            Ty::Item {
                item_id: actual_item,
                args: actual_args,
                ..
            },
        ) => {
            if param_item == actual_item {
                collect_generic_arg_bindings(
                    param_args,
                    actual_args,
                    declared,
                    bindings,
                    conflicts,
                );
            }
        }
        (
            Ty::Import {
                path: param_path,
                args: param_args,
            },
            Ty::Import {
                path: actual_path,
                args: actual_args,
            },
        )
        | (
            Ty::Named {
                path: param_path,
                args: param_args,
            },
            Ty::Named {
                path: actual_path,
                args: actual_args,
            },
        ) => {
            if param_path == actual_path {
                collect_generic_arg_bindings(
                    param_args,
                    actual_args,
                    declared,
                    bindings,
                    conflicts,
                );
            }
        }
        (
            Ty::Pointer {
                inner: param_inner, ..
            },
            Ty::Pointer {
                inner: actual_inner,
                ..
            },
        ) => {
            collect_generic_bindings(param_inner, actual_inner, declared, bindings, conflicts);
        }
        (Ty::Tuple(param_items), Ty::Tuple(actual_items)) => {
            collect_generic_arg_bindings(param_items, actual_items, declared, bindings, conflicts);
        }
        (Ty::TaskHandle(param_output), Ty::TaskHandle(actual_output)) => {
            collect_generic_bindings(param_output, actual_output, declared, bindings, conflicts);
        }
        (
            Ty::Callable {
                params: param_params,
                ret: param_ret,
            },
            Ty::Callable {
                params: actual_params,
                ret: actual_ret,
            },
        ) => {
            collect_generic_arg_bindings(
                param_params,
                actual_params,
                declared,
                bindings,
                conflicts,
            );
            collect_generic_bindings(param_ret, actual_ret, declared, bindings, conflicts);
        }
        _ => {}
    }
}

fn collect_generic_arg_bindings(
    param_args: &[Ty],
    actual_args: &[Ty],
    declared: &BTreeSet<&str>,
    bindings: &mut GenericBindings,
    conflicts: &mut BTreeSet<String>,
) {
    if param_args.len() != actual_args.len() {
        return;
    }
    for (param, actual) in param_args.iter().zip(actual_args.iter()) {
        collect_generic_bindings(param, actual, declared, bindings, conflicts);
    }
}

fn bind_generic_type(
    name: &str,
    actual: &Ty,
    bindings: &mut GenericBindings,
    conflicts: &mut BTreeSet<String>,
) {
    // An unknown or still-generic argument does not pin this parameter down, and
    // binding it to a placeholder would only hide later mismatches.
    if matches!(actual, Ty::Unknown | Ty::Generic(_)) || conflicts.contains(name) {
        return;
    }
    match bindings.types.get(name) {
        Some(existing) if existing == actual => {}
        Some(_) => {
            conflicts.insert(name.to_string());
        }
        None => {
            bindings.types.insert(name.to_string(), actual.clone());
        }
    }
}

fn bind_generic_length(
    name: &str,
    len: &TyArrayLen,
    bindings: &mut GenericBindings,
    conflicts: &mut BTreeSet<String>,
) {
    if conflicts.contains(name) {
        return;
    }
    match bindings.lengths.get(name) {
        Some(existing) if existing == len => {}
        Some(existing) => {
            // 记下两个长度，好让调用点报出「实参把长度参数钉成了两个值」，
            // 而不是误判成类型参数不可推断。
            bindings
                .length_conflicts
                .insert(name.to_string(), (existing.clone(), len.clone()));
            conflicts.insert(name.to_string());
        }
        None => {
            bindings.lengths.insert(name.to_string(), len.clone());
        }
    }
}

/// Substitute inferred type parameters and inferred array lengths into `ty`.
pub(crate) fn substitute_generic_bindings(ty: Ty, bindings: &GenericBindings) -> Ty {
    let ty = substitute_generic_ty(ty, &bindings.types);
    substitute_generic_array_lengths(ty, &bindings.lengths)
}

fn substitute_generic_array_lengths(ty: Ty, lengths: &BTreeMap<String, TyArrayLen>) -> Ty {
    if lengths.is_empty() {
        return ty;
    }

    match ty {
        Ty::Array { element, len } => Ty::Array {
            element: Box::new(substitute_generic_array_lengths(*element, lengths)),
            len: match len {
                TyArrayLen::Generic(name) => lengths
                    .get(&name)
                    .cloned()
                    .unwrap_or(TyArrayLen::Generic(name)),
                len => len,
            },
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
                .map(|arg| substitute_generic_array_lengths(arg, lengths))
                .collect(),
        },
        Ty::Import { path, args } => Ty::Import {
            path,
            args: args
                .into_iter()
                .map(|arg| substitute_generic_array_lengths(arg, lengths))
                .collect(),
        },
        Ty::Named { path, args } => Ty::Named {
            path,
            args: args
                .into_iter()
                .map(|arg| substitute_generic_array_lengths(arg, lengths))
                .collect(),
        },
        Ty::Pointer { is_const, inner } => Ty::Pointer {
            is_const,
            inner: Box::new(substitute_generic_array_lengths(*inner, lengths)),
        },
        Ty::Tuple(items) => Ty::Tuple(
            items
                .into_iter()
                .map(|item| substitute_generic_array_lengths(item, lengths))
                .collect(),
        ),
        Ty::TaskHandle(output) => {
            Ty::TaskHandle(Box::new(substitute_generic_array_lengths(*output, lengths)))
        }
        Ty::Callable { params, ret } => Ty::Callable {
            params: params
                .into_iter()
                .map(|param| substitute_generic_array_lengths(param, lengths))
                .collect(),
            ret: Box::new(substitute_generic_array_lengths(*ret, lengths)),
        },
        other => other,
    }
}

pub(crate) fn local_item_for_import_binding(
    module: &Module,
    import_binding: &ImportBinding,
) -> Option<ItemId> {
    let name = import_binding.path.segments.last()?;

    module
        .items
        .iter()
        .copied()
        .find(|item_id| match &module.item(*item_id).kind {
            ItemKind::Function(function) => function.name == *name,
            ItemKind::Const(global) | ItemKind::Static(global) => global.name == *name,
            ItemKind::Struct(struct_decl) => struct_decl.name == *name,
            ItemKind::Enum(enum_decl) => enum_decl.name == *name,
            ItemKind::Trait(trait_decl) => trait_decl.name == *name,
            ItemKind::TypeAlias(alias) => alias.name == *name,
            ItemKind::Impl(_) | ItemKind::Extend(_) | ItemKind::ExternBlock(_) => false,
        })
}

pub(crate) fn item_display_name(module: &Module, item_id: ItemId) -> String {
    match &module.item(item_id).kind {
        ItemKind::Function(function) => function.name.clone(),
        ItemKind::Const(global) | ItemKind::Static(global) => global.name.clone(),
        ItemKind::Struct(struct_decl) => struct_decl.name.clone(),
        ItemKind::Enum(enum_decl) => enum_decl.name.clone(),
        ItemKind::Trait(trait_decl) => trait_decl.name.clone(),
        ItemKind::TypeAlias(alias) => alias.name.clone(),
        ItemKind::Impl(_) | ItemKind::Extend(_) | ItemKind::ExternBlock(_) => "<item>".to_owned(),
    }
}

/// Whether `ty`'s values can be compared for structural equality: every
/// component of a struct, enum payload, tuple or fixed array is itself
/// comparable, recursively.
///
/// The backend lowers `==` on an aggregate as a comparison of every component
/// in turn, so it can only accept the types this predicate accepts. Type
/// checking asks the same question, which keeps `ql check` and `ql build` from
/// disagreeing about one comparison: a struct with a `Void` field is rejected by
/// both instead of type checking and then failing during code generation.
///
/// The comparable leaves are the ones the backend can compare on its own:
/// integers, floats, `Bool`, `String` (by contents), and raw pointers (by
/// address). A function value is not comparable; `Unknown` and generic
/// parameters stay accepted so a generic body still type checks before it is
/// instantiated.
pub fn structurally_comparable(module: &Module, resolution: &ResolutionMap, ty: &Ty) -> bool {
    structurally_comparable_inner(module, resolution, ty, 0)
}

/// Bounds the recursion so a recursive aggregate reached by value, which has no
/// finite layout, terminates instead of recursing until the stack overflows.
const MAX_STRUCTURAL_COMPARABILITY_DEPTH: usize = 64;

fn structurally_comparable_inner(
    module: &Module,
    resolution: &ResolutionMap,
    ty: &Ty,
    depth: usize,
) -> bool {
    if depth >= MAX_STRUCTURAL_COMPARABILITY_DEPTH {
        return false;
    }

    if let Some(target) = transparent_value_alias_target(module, resolution, ty) {
        return structurally_comparable_inner(module, resolution, &target, depth + 1);
    }

    match ty {
        Ty::Unknown | Ty::Generic(_) => true,
        Ty::Builtin(builtin) => matches!(
            builtin,
            BuiltinType::Bool
                | BuiltinType::Int
                | BuiltinType::UInt
                | BuiltinType::I8
                | BuiltinType::I16
                | BuiltinType::I32
                | BuiltinType::I64
                | BuiltinType::ISize
                | BuiltinType::U8
                | BuiltinType::U16
                | BuiltinType::U32
                | BuiltinType::U64
                | BuiltinType::USize
                | BuiltinType::F32
                | BuiltinType::F64
                | BuiltinType::String
        ),
        Ty::Pointer { .. } => true,
        Ty::Array { element, .. } => {
            structurally_comparable_inner(module, resolution, element, depth + 1)
        }
        Ty::Tuple(items) => items
            .iter()
            .all(|item| structurally_comparable_inner(module, resolution, item, depth + 1)),
        Ty::Item { item_id, args, .. } => {
            structurally_comparable_item(module, resolution, *item_id, args, depth)
        }
        Ty::Import { path, args } | Ty::Named { path, args } => {
            match resolve_local_aggregate_item(module, resolution, path) {
                Some(item_id) => {
                    structurally_comparable_item(module, resolution, item_id, args, depth)
                }
                None => false,
            }
        }
        Ty::Callable { .. } | Ty::TaskHandle(_) => false,
    }
}

fn structurally_comparable_item(
    module: &Module,
    resolution: &ResolutionMap,
    item_id: ItemId,
    args: &[Ty],
    depth: usize,
) -> bool {
    match &module.item(item_id).kind {
        ItemKind::Struct(struct_decl) => generic_type_substitutions(&struct_decl.generics, args)
            .is_some_and(|substitutions| {
                struct_decl.fields.iter().all(|field| {
                    structurally_comparable_inner(
                        module,
                        resolution,
                        &substitute_generic_ty(
                            lower_type(module, resolution, field.ty),
                            &substitutions,
                        ),
                        depth + 1,
                    )
                })
            }),
        ItemKind::Enum(enum_decl) => generic_type_substitutions(&enum_decl.generics, args)
            .is_some_and(|substitutions| {
                enum_decl
                    .variants
                    .iter()
                    .all(|variant| match &variant.fields {
                        ql_hir::VariantFields::Unit => true,
                        ql_hir::VariantFields::Tuple(items) => items.iter().all(|&item| {
                            structurally_comparable_inner(
                                module,
                                resolution,
                                &substitute_generic_ty(
                                    lower_type(module, resolution, item),
                                    &substitutions,
                                ),
                                depth + 1,
                            )
                        }),
                        ql_hir::VariantFields::Struct(fields) => fields.iter().all(|field| {
                            structurally_comparable_inner(
                                module,
                                resolution,
                                &substitute_generic_ty(
                                    lower_type(module, resolution, field.ty),
                                    &substitutions,
                                ),
                                depth + 1,
                            )
                        }),
                    })
            }),
        // An opaque alias has no components to compare, and every other item
        // kind is not a value type.
        ItemKind::TypeAlias(_)
        | ItemKind::Function(_)
        | ItemKind::Const(_)
        | ItemKind::Static(_)
        | ItemKind::Trait(_)
        | ItemKind::Impl(_)
        | ItemKind::Extend(_)
        | ItemKind::ExternBlock(_) => false,
    }
}

/// The target of a transparent `type` alias; `None` when `ty` is not one.
fn transparent_value_alias_target(
    module: &Module,
    resolution: &ResolutionMap,
    ty: &Ty,
) -> Option<Ty> {
    let Ty::Item { item_id, args, .. } = ty else {
        return None;
    };
    let ItemKind::TypeAlias(alias) = &module.item(*item_id).kind else {
        return None;
    };
    if alias.is_opaque || alias.generics.len() != args.len() {
        return None;
    }
    let substitutions = generic_type_substitutions(&alias.generics, args)?;
    Some(substitute_generic_ty(
        lower_type(module, resolution, alias.ty),
        &substitutions,
    ))
}

/// The struct or enum item a `Ty::Import`/`Ty::Named` path names, resolved by
/// the same rule code generation uses: only a package-qualified spelling
/// (`qual.S`) resolves by its last segment, and only when the leading segment
/// really names an import of this module.
fn resolve_local_aggregate_item(
    module: &Module,
    resolution: &ResolutionMap,
    path: &str,
) -> Option<ItemId> {
    let segments: Vec<&str> = path.split('.').collect();
    let (qualifier, name) = (segments.first()?, segments.last()?);
    if segments.len() < 2 || qualifier == name || names_local_type_item(module, qualifier) {
        return None;
    }
    if !names_imported_module(module, resolution, qualifier) {
        return None;
    }

    let mut candidates =
        module
            .items
            .iter()
            .copied()
            .filter(|item_id| match &module.item(*item_id).kind {
                ItemKind::Struct(struct_decl) => struct_decl.name == *name,
                ItemKind::Enum(enum_decl) => enum_decl.name == *name,
                _ => false,
            });
    let item_id = candidates.next()?;
    if candidates.next().is_some() {
        return None;
    }
    Some(item_id)
}

fn names_local_type_item(module: &Module, name: &str) -> bool {
    module
        .items
        .iter()
        .copied()
        .any(|item_id| match &module.item(item_id).kind {
            ItemKind::Struct(struct_decl) => struct_decl.name == name,
            ItemKind::Enum(enum_decl) => enum_decl.name == name,
            _ => false,
        })
}

/// Whether `name` heads an import of this module, either as the first segment
/// of a `use` path or as a module-scope import binding.
fn names_imported_module(module: &Module, resolution: &ResolutionMap, name: &str) -> bool {
    module.uses.iter().any(|use_decl| {
        use_decl
            .prefix
            .segments
            .first()
            .is_some_and(|first| first == name)
    }) || resolution
        .scopes
        .scopes()
        .iter()
        .flat_map(|scope| scope.type_bindings.iter())
        .any(|binding| {
            binding.name == name && matches!(binding.resolution, TypeResolution::Import(_))
        })
}

pub(crate) fn void_ty() -> Ty {
    Ty::Builtin(BuiltinType::Void)
}

/// `Void` and the unit tuple `()` are one value spelled two ways: neither
/// carries any information, so a value of one satisfies the other.
///
/// They differ in what a *slot* of their type means. `()` is a real tuple
/// with size 0 and alignment 1, so a `()` slot exists and holds nothing.
/// `Void` is the result type of a function that returns nothing, and a
/// `Void` slot has no layout at all, which is why a `Void` local or
/// parameter stays rejected. The equivalence therefore applies where a value is
/// passed and never where one is stored: a call argument may be `()` where
/// `Void` is expected and the reverse, while `let x: Void = ()` keeps its
/// own diagnostic.
pub fn same_valueless_value(left: &Ty, right: &Ty) -> bool {
    let is_void = |ty: &Ty| matches!(ty, Ty::Builtin(BuiltinType::Void));
    let is_unit = |ty: &Ty| matches!(ty, Ty::Tuple(items) if items.is_empty());
    (is_void(left) && is_unit(right)) || (is_unit(left) && is_void(right))
}

/// The type of an expression that never produces a value on any path: an `if` whose branches both
/// leave the expression, or a `match` whose arms all do.
///
/// A branch that never falls through is a bottom value, so the expression it is part of has no
/// value either. Typing it as the bottom type keeps that reachable: `Never` is compatible with
/// every expected type, so `let x: Int = if flag { return 1 } else { return 2 }` type checks
/// even though `x` is never bound.
pub(crate) fn never_ty() -> Ty {
    Ty::Builtin(BuiltinType::Never)
}

/// The type of a bare `none` literal: an untyped `*const` raw null pointer.
///
/// Typing a bare `none` as [`Ty::Unknown`] would let it satisfy every expected type, so it
/// could reach the backend as a pointer stored into a non-pointer slot. Giving it the untyped raw
/// pointer type keeps it out of every non-pointer slot while still letting it be compared against
/// any raw pointer and stored into any raw pointer slot.
pub(crate) fn none_null_pointer_ty() -> Ty {
    Ty::Pointer {
        is_const: true,
        inner: Box::new(Ty::Unknown),
    }
}

pub(crate) fn integer_bit_width(builtin: BuiltinType) -> Option<u32> {
    match builtin {
        BuiltinType::Int
        | BuiltinType::UInt
        | BuiltinType::I64
        | BuiltinType::U64
        | BuiltinType::ISize
        | BuiltinType::USize => Some(64),
        BuiltinType::I32 | BuiltinType::U32 => Some(32),
        BuiltinType::I16 | BuiltinType::U16 => Some(16),
        BuiltinType::I8 | BuiltinType::U8 => Some(8),
        _ => None,
    }
}

pub(crate) fn integer_is_signed(builtin: BuiltinType) -> bool {
    matches!(
        builtin,
        BuiltinType::Int
            | BuiltinType::I8
            | BuiltinType::I16
            | BuiltinType::I32
            | BuiltinType::I64
            | BuiltinType::ISize
    )
}

pub(crate) fn integer_value_fits(builtin: BuiltinType, value: i64) -> bool {
    integer_value_fits_i128(builtin, i128::from(value))
}

/// Range check over the full width of every integer type.
///
/// `i64` is not wide enough to describe the ranges of the 64-bit unsigned types,
/// so the literal paths check the parsed value at `i128` width.
pub(crate) fn integer_value_fits_i128(builtin: BuiltinType, value: i128) -> bool {
    let Some(width) = integer_bit_width(builtin) else {
        return false;
    };
    if width >= 64 {
        return if integer_is_signed(builtin) {
            (i128::from(i64::MIN)..=i128::from(i64::MAX)).contains(&value)
        } else {
            (0..=i128::from(u64::MAX)).contains(&value)
        };
    }
    if integer_is_signed(builtin) {
        let limit = 1i128 << (width - 1);
        (-limit..limit).contains(&value)
    } else {
        value >= 0 && value < (1i128 << width)
    }
}

/// 目标类型里出现的泛型参数名，类型参数与长度参数各一组，按从左到右的顺序。
///
/// `extend` 块的目标类型可以隐式声明泛型（`extend [T; N]` 没有泛型列表，`T`
/// 和 `N` 是写在目标里的名字），所以泛型名不能只看 `block.generics`：能从
/// 目标类型本身读出来的名字才是最完整的来源。
pub fn target_generic_names(target: &Ty) -> (Vec<String>, Vec<String>) {
    let mut type_names = Vec::new();
    let mut length_names = Vec::new();
    collect_target_generic_names(target, &mut type_names, &mut length_names);
    (type_names, length_names)
}

fn collect_target_generic_names(
    target: &Ty,
    type_names: &mut Vec<String>,
    length_names: &mut Vec<String>,
) {
    match target {
        Ty::Generic(name) => {
            if !type_names.iter().any(|existing| existing == name) {
                type_names.push(name.clone());
            }
        }
        Ty::Array { element, len } => {
            collect_target_generic_names(element, type_names, length_names);
            if let TyArrayLen::Generic(name) = len
                && !length_names.iter().any(|existing| existing == name)
            {
                length_names.push(name.clone());
            }
        }
        Ty::Pointer { inner, .. } | Ty::TaskHandle(inner) => {
            collect_target_generic_names(inner, type_names, length_names);
        }
        Ty::Tuple(items) => {
            for item in items {
                collect_target_generic_names(item, type_names, length_names);
            }
        }
        Ty::Item { args, .. } | Ty::Import { args, .. } | Ty::Named { args, .. } => {
            for arg in args {
                collect_target_generic_names(arg, type_names, length_names);
            }
        }
        Ty::Callable { params, ret } => {
            for param in params {
                collect_target_generic_names(param, type_names, length_names);
            }
            collect_target_generic_names(ret, type_names, length_names);
        }
        Ty::Unknown | Ty::Builtin(_) => {}
    }
}

/// 从具体接收者类型反推一次块实例化，得到目标类型里每个泛型参数的绑定。
///
/// 目标里的泛型位置是“占位符”，具体类型是“值”：`[T; N]` 对上 `[Int; 3]`
/// 就得到 `T = Int`、`N = 3`。只要有一个泛型没被钉住，或者具体类型里还残留
/// 泛型/未知类型，就不算一次实例化。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockTargetBindings {
    /// 目标类型里出现的类型泛型名，按从左到右的顺序。
    pub type_names: Vec<String>,
    /// 目标类型里出现的长度泛型名，同样按从左到右的顺序。
    pub length_names: Vec<String>,
    /// 类型泛型 → 具体类型。
    pub substitutions: BTreeMap<String, Ty>,
    /// 长度泛型 → 具体长度。
    pub lengths: BTreeMap<String, usize>,
}

impl BlockTargetBindings {
    /// 按顺序取出类型实参，用于符号命名与签名匹配。
    pub fn type_arguments(&self) -> Vec<Ty> {
        self.type_names
            .iter()
            .filter_map(|name| self.substitutions.get(name).cloned())
            .collect()
    }

    /// 按顺序取出长度实参，用于符号命名与签名匹配。
    pub fn length_arguments(&self) -> Vec<TyArrayLen> {
        self.length_names
            .iter()
            .filter_map(|name| self.lengths.get(name).copied())
            .map(TyArrayLen::Known)
            .collect()
    }

    /// 目标类型本身在这些绑定下特化之后的具体类型。
    pub fn receiver_ty(&self, target: &Ty) -> Ty {
        let with_names = substitute_generic_ty(target.clone(), &self.substitutions);
        substitute_generic_lengths(with_names, &self.lengths)
    }
}

/// 把 `target` 里的泛型占位符与 `concrete` 对齐；对齐成功时每个占位符都有值。
pub fn match_block_target(target: &Ty, concrete: &Ty) -> Option<BlockTargetBindings> {
    if concrete.contains_unresolved() {
        return None;
    }
    let (type_names, length_names) = target_generic_names(target);
    let mut bindings = BlockTargetBindings {
        type_names,
        length_names,
        substitutions: BTreeMap::new(),
        lengths: BTreeMap::new(),
    };
    if !match_target_ty(target, concrete, &mut bindings) {
        return None;
    }
    if bindings
        .type_names
        .iter()
        .any(|name| !bindings.substitutions.contains_key(name))
        || bindings
            .length_names
            .iter()
            .any(|name| !bindings.lengths.contains_key(name))
    {
        return None;
    }
    Some(bindings)
}

fn match_target_ty(target: &Ty, concrete: &Ty, bindings: &mut BlockTargetBindings) -> bool {
    match (target, concrete) {
        (Ty::Generic(name), concrete) => {
            if concrete.contains_unresolved() {
                return false;
            }
            match bindings.substitutions.get(name) {
                Some(bound) => bound == concrete,
                None => {
                    bindings.substitutions.insert(name.clone(), concrete.clone());
                    true
                }
            }
        }
        (Ty::Builtin(target), Ty::Builtin(concrete)) => target == concrete,
        (
            Ty::Array {
                element: target_element,
                len: target_len,
            },
            Ty::Array {
                element: concrete_element,
                len: concrete_len,
            },
        ) => {
            match_target_len(target_len, concrete_len, bindings)
                && match_target_ty(target_element, concrete_element, bindings)
        }
        (
            Ty::Pointer {
                is_const: target_const,
                inner: target_inner,
            },
            Ty::Pointer {
                is_const: concrete_const,
                inner: concrete_inner,
            },
        ) => target_const == concrete_const && match_target_ty(target_inner, concrete_inner, bindings),
        (Ty::Tuple(target_items), Ty::Tuple(concrete_items)) => {
            target_items.len() == concrete_items.len()
                && target_items
                    .iter()
                    .zip(concrete_items)
                    .all(|(target, concrete)| match_target_ty(target, concrete, bindings))
        }
        (Ty::TaskHandle(target_inner), Ty::TaskHandle(concrete_inner)) => {
            match_target_ty(target_inner, concrete_inner, bindings)
        }
        (
            Ty::Item {
                item_id: target_item,
                args: target_args,
                ..
            },
            Ty::Item {
                item_id: concrete_item,
                args: concrete_args,
                ..
            },
        ) => {
            target_item == concrete_item
                && target_args.len() == concrete_args.len()
                && target_args
                    .iter()
                    .zip(concrete_args)
                    .all(|(target, concrete)| match_target_ty(target, concrete, bindings))
        }
        (
            Ty::Import {
                path: target_path,
                args: target_args,
            },
            Ty::Import {
                path: concrete_path,
                args: concrete_args,
            },
        )
        | (
            Ty::Named {
                path: target_path,
                args: target_args,
            },
            Ty::Named {
                path: concrete_path,
                args: concrete_args,
            },
        ) => {
            target_path == concrete_path
                && target_args.len() == concrete_args.len()
                && target_args
                    .iter()
                    .zip(concrete_args)
                    .all(|(target, concrete)| match_target_ty(target, concrete, bindings))
        }
        (
            Ty::Callable {
                params: target_params,
                ret: target_ret,
            },
            Ty::Callable {
                params: concrete_params,
                ret: concrete_ret,
            },
        ) => {
            target_params.len() == concrete_params.len()
                && target_params
                    .iter()
                    .zip(concrete_params)
                    .all(|(target, concrete)| match_target_ty(target, concrete, bindings))
                && match_target_ty(target_ret, concrete_ret, bindings)
        }
        _ => false,
    }
}

fn match_target_len(
    target: &TyArrayLen,
    concrete: &TyArrayLen,
    bindings: &mut BlockTargetBindings,
) -> bool {
    match (target, concrete) {
        (TyArrayLen::Known(target), TyArrayLen::Known(concrete)) => target == concrete,
        (TyArrayLen::Generic(name), TyArrayLen::Known(len)) => {
            match bindings.lengths.get(name) {
                Some(bound) => bound == len,
                None => {
                    bindings.lengths.insert(name.clone(), *len);
                    true
                }
            }
        }
        _ => false,
    }
}

/// 把类型里还残留的数组长度参数换成具体长度。
///
/// 类型检查阶段按接收者反推出来的长度绑定可能是数字（`[Int; 3]`），替换后
/// 的返回类型才能和调用方的具体类型对上。
pub fn substitute_generic_lengths(ty: Ty, lengths: &BTreeMap<String, usize>) -> Ty {
    if lengths.is_empty() {
        return ty;
    }
    match ty {
        Ty::Array { element, len } => Ty::Array {
            element: Box::new(substitute_generic_lengths(*element, lengths)),
            len: match len {
                TyArrayLen::Generic(name) => lengths
                    .get(&name)
                    .copied()
                    .map(TyArrayLen::Known)
                    .unwrap_or(TyArrayLen::Generic(name)),
                len => len,
            },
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
                .map(|arg| substitute_generic_lengths(arg, lengths))
                .collect(),
        },
        Ty::Import { path, args } => Ty::Import {
            path,
            args: args
                .into_iter()
                .map(|arg| substitute_generic_lengths(arg, lengths))
                .collect(),
        },
        Ty::Named { path, args } => Ty::Named {
            path,
            args: args
                .into_iter()
                .map(|arg| substitute_generic_lengths(arg, lengths))
                .collect(),
        },
        Ty::Pointer { is_const, inner } => Ty::Pointer {
            is_const,
            inner: Box::new(substitute_generic_lengths(*inner, lengths)),
        },
        Ty::Tuple(items) => Ty::Tuple(
            items
                .into_iter()
                .map(|item| substitute_generic_lengths(item, lengths))
                .collect(),
        ),
        Ty::TaskHandle(inner) => {
            Ty::TaskHandle(Box::new(substitute_generic_lengths(*inner, lengths)))
        }
        Ty::Callable { params, ret } => Ty::Callable {
            params: params
                .into_iter()
                .map(|param| substitute_generic_lengths(param, lengths))
                .collect(),
            ret: Box::new(substitute_generic_lengths(*ret, lengths)),
        },
        Ty::Unknown | Ty::Builtin(_) | Ty::Generic(_) => ty,
    }
}

fn builtin_name(builtin: BuiltinType) -> &'static str {
    match builtin {
        BuiltinType::Bool => "Bool",
        BuiltinType::Char => "Char",
        BuiltinType::String => "String",
        BuiltinType::Bytes => "Bytes",
        BuiltinType::Void => "Void",
        BuiltinType::Never => "Never",
        BuiltinType::Int => "Int",
        BuiltinType::UInt => "UInt",
        BuiltinType::I8 => "I8",
        BuiltinType::I16 => "I16",
        BuiltinType::I32 => "I32",
        BuiltinType::I64 => "I64",
        BuiltinType::ISize => "ISize",
        BuiltinType::U8 => "U8",
        BuiltinType::U16 => "U16",
        BuiltinType::U32 => "U32",
        BuiltinType::U64 => "U64",
        BuiltinType::USize => "USize",
        BuiltinType::F32 => "F32",
        BuiltinType::F64 => "F64",
    }
}

/// The builtin type a type name denotes, if any.
///
/// Dependency interfaces store method signatures as source type expressions, so
/// rebuilding those into [`Ty`] needs to recognize `Int`, `String`, ... without
/// going through the resolver's private builtin table.
pub fn builtin_type(name: &str) -> Option<BuiltinType> {
    let builtin = match name {
        "Bool" => BuiltinType::Bool,
        "Char" => BuiltinType::Char,
        "String" => BuiltinType::String,
        "Bytes" => BuiltinType::Bytes,
        "Void" => BuiltinType::Void,
        "Never" => BuiltinType::Never,
        "Int" => BuiltinType::Int,
        "UInt" => BuiltinType::UInt,
        "I8" => BuiltinType::I8,
        "I16" => BuiltinType::I16,
        "I32" => BuiltinType::I32,
        "I64" => BuiltinType::I64,
        "ISize" => BuiltinType::ISize,
        "U8" => BuiltinType::U8,
        "U16" => BuiltinType::U16,
        "U32" => BuiltinType::U32,
        "U64" => BuiltinType::U64,
        "USize" => BuiltinType::USize,
        "F32" => BuiltinType::F32,
        "F64" => BuiltinType::F64,
        _ => return None,
    };
    Some(builtin)
}

fn write_named(f: &mut fmt::Formatter<'_>, name: &str, args: &[Ty]) -> fmt::Result {
    f.write_str(name)?;
    if !args.is_empty() {
        f.write_str("[")?;
        for (index, arg) in args.iter().enumerate() {
            if index > 0 {
                f.write_str(", ")?;
            }
            write!(f, "{arg}")?;
        }
        f.write_str("]")?;
    }
    Ok(())
}
