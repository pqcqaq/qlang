//! 用户类型操作符协议（M4.2a）：`a + b` 什么时候等价于 `a.op_add(b)`。
//!
//! 设计动机：Qlang 不要 `impl Add for Pair` 这种独立于类型的实现声明，也不要
//! 编译器内置的「操作符表」扩展点。唯一的声明点是**方法名本身**——同包某个
//! `impl`/`extend` 块里出现 `op_add`，`Pair + Pair` 就会被解析到它。于是：
//!
//! 1. 前缀 `op_` 即声明。方法名是普通名字，只是保留前缀让编译器和用户都能
//!    一眼认出「这是操作符语义」，不需要 `use`、不需要注册、没有隐式实现；
//! 2. 普通方法名（`add`）永不参与，避免把已有的普通方法静默变成操作符；
//! 3. 签名由用户方法自己决定：`+` 返回什么类型、接收者是消费 `self` 还是借用
//!    `&self`、右操作数是否被移动，全部照普通方法调用的规则走（MIR 也按普通
//!    方法调用降级）。M4.2a 只要求右操作数类型与接收者名义同型，返回类型不限；
//! 4. 内建语义永远优先：数值/指针/内建 `String`/相等比较在 `check_binary`
//!    里先命中就返回，不会走到这里（比如 `extend String { fn op_add }` 不会
//!    改变 `"a" + "b"` 的内建拼接）。
//!
//! 这个模块只放「协议表 + 签名校验 + 诊断构造」这些与 `Checker` 内部状态无关
//! 的部分，方法查找本身留在 `typing.rs`（它要用成员解析的 impl/extend/trait
//! 优先级）。M4.2b 增加了比较操作符（`op_lt`/`op_le`/`op_gt`/`op_ge`，必须返回
//! `Bool`）和跨包 imported 通道（消费者侧的 `Ty::Import` 操作数从 `.qi` 方法表
//! 决议，方法查找与歧义/私有诊断仍由 `typing.rs` 负责）；协议名之外的 `op_*`
//! 声明和保留的 `op_eq`/`op_ne` 在这里统一生成诊断。

use ql_ast::BinaryOp;
use ql_diagnostics::{Diagnostic, Label};
use ql_span::Span;

use crate::types::Ty;
use crate::typing::Signature;

/// 一个参与操作符解析的协议：源码符号 + 约定的方法名 + 语义分类。
///
/// 分类决定签名校验的严格程度：算术操作符允许任意返回类型，比较操作符必须
/// 返回 `Bool`（它要直接当作条件使用）。把「这个符号属于哪类语义」显式记下来，
/// 新增符号时不用再猜。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OperatorProtocol {
    pub symbol: &'static str,
    pub method: &'static str,
    pub category: ProtocolCategory,
}

/// 操作符的语义分类。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProtocolCategory {
    /// `+ - * / %`：左右同型，返回类型由方法决定。
    Arithmetic,
    /// `< <= > >=`：左右同型，方法必须返回 `Bool`。
    Comparison,
}

/// 操作符协议认识的全部方法名，按源码符号顺序排列。
///
/// 这张表是「保留前缀」的唯一真相来源：`op_` 开头但不在这里也不在
/// [`RESERVED_METHODS`] 里的名字会在声明处直接报错，防止用户以为
/// `op_foo` 已经被协议接管。
pub const PROTOCOL_METHODS: [&str; 9] = [
    "op_add", "op_sub", "op_mul", "op_div", "op_rem", "op_lt", "op_le", "op_gt", "op_ge",
];

/// 为后续里程碑保留、但当前明确不实现的方法名。
///
/// `==`/`!=` 目前只有内建的分量逐项比较语义；把它们挂到协议上会让同一段
/// `==` 同时有内建比较和方法调用两条归约路径，所以 M4.2b 只诊断、不解析。
pub const RESERVED_METHODS: [&str; 2] = ["op_eq", "op_ne"];

/// 操作符到协议名的映射。
///
/// 相等比较故意不在表里（见 [`RESERVED_METHODS`]）：`==`/`!=` 仍由
/// `check_binary` 的内建规则处理，声明 `op_eq`/`op_ne` 会在声明处报诊断。
pub fn protocol_for(op: BinaryOp) -> Option<OperatorProtocol> {
    let (symbol, method, category) = match op {
        BinaryOp::Add => ("+", "op_add", ProtocolCategory::Arithmetic),
        BinaryOp::Sub => ("-", "op_sub", ProtocolCategory::Arithmetic),
        BinaryOp::Mul => ("*", "op_mul", ProtocolCategory::Arithmetic),
        BinaryOp::Div => ("/", "op_div", ProtocolCategory::Arithmetic),
        BinaryOp::Rem => ("%", "op_rem", ProtocolCategory::Arithmetic),
        BinaryOp::Lt => ("<", "op_lt", ProtocolCategory::Comparison),
        BinaryOp::LtEq => ("<=", "op_le", ProtocolCategory::Comparison),
        BinaryOp::Gt => (">", "op_gt", ProtocolCategory::Comparison),
        BinaryOp::GtEq => (">=", "op_ge", ProtocolCategory::Comparison),
        _ => return None,
    };
    Some(OperatorProtocol {
        symbol,
        method,
        category,
    })
}

/// `name` 是否是协议认识的九个方法名之一。
pub fn is_protocol_method(name: &str) -> bool {
    PROTOCOL_METHODS.contains(&name)
}

/// `name` 是否是协议保留、但当前未实现的 `op_eq`/`op_ne`。
pub fn is_reserved_method(name: &str) -> bool {
    RESERVED_METHODS.contains(&name)
}

/// 声明处对一个 `op_` 前缀方法名的校验；合法名字返回 `None`。
///
/// 只检查 `op_` 前缀的名字：普通方法（`add`）仍是普通方法，不参与协议也
/// 不报错。`op_eq`/`op_ne` 与「未知 `op_*`」分开报，是因为前者是用户可预期
/// 的「以后会有」，后者通常是把符号猜错了（比如 `op_mod`）。
pub(crate) fn method_name_diagnostic(span: Span, name: &str) -> Option<Diagnostic> {
    if !name.starts_with("op_") || is_protocol_method(name) {
        return None;
    }
    let diagnostic = if is_reserved_method(name) {
        Diagnostic::error(format!(
            "operator protocol method `{name}` is reserved but not implemented"
        ))
        .with_label(Label::new(span).with_message("reserved operator method declared here"))
        .with_note(
            "`==` and `!=` still use the built-in structural equality; user-defined equality \
             is a later milestone. Remove this declaration or rename the method",
        )
    } else {
        Diagnostic::error(format!("`{name}` is not an operator protocol method"))
            .with_label(Label::new(span).with_message("unknown operator method declared here"))
            .with_note(format!(
                "recognized operator protocol methods are `{}`",
                PROTOCOL_METHODS.join("`, `")
            ))
    };
    Some(diagnostic)
}

/// 协议方法与 `a OP b` 形状不符的原因。
///
/// 每一项都对应一条用户能立刻改掉的写法错误：缺接收者、参数个数不对、参数带
/// 默认值、参数类型和右操作数不兼容。返回 `None` 之外的情况都让操作符决议失败，
/// 这样错误只报一次（签名问题比「未定义」更具体，不再补 undefined 诊断）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignatureProblem {
    /// 方法没有 `self`/`&self` 接收者：`a OP b` 的左边必须是接收者。
    MissingReceiver,
    /// 除接收者外不是恰好一个普通参数：右操作数只能对应一个参数。
    ParameterCount { found: usize },
    /// 右操作数参数带默认值：二元运算没有「省略右操作数」的写法。
    DefaultValue,
    /// 右操作数参数类型与右操作数不兼容。
    ParameterType { expected: Ty, found: Ty },
}

/// 协议方法返回类型不合格的原因（M4.2b）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReturnProblem {
    /// 比较操作符的协议方法返回了非 `Bool` 类型。
    ComparisonMustReturnBool { found: Ty },
}

/// 校验协议方法的签名是否真的能承接 `a OP b`。
///
/// `has_receiver` 由调用方从 HIR 形参表读出（`Signature::from_function` 已经滤掉
/// 接收者），`right_ty` 是右操作数的类型，`compatible` 是类型检查器自己的
/// `value_compatible`（透明别名展开等规则只有一份，不能在这里重写）。
pub(crate) fn check_signature(
    has_receiver: bool,
    signature: &Signature,
    right_ty: &Ty,
    compatible: impl Fn(&Ty, &Ty) -> bool,
) -> Result<(), SignatureProblem> {
    if !has_receiver {
        return Err(SignatureProblem::MissingReceiver);
    }
    if signature.params.len() != 1 {
        return Err(SignatureProblem::ParameterCount {
            found: signature.params.len(),
        });
    }
    let param = &signature.params[0];
    if param.has_default {
        return Err(SignatureProblem::DefaultValue);
    }
    if !compatible(&param.ty, right_ty) {
        return Err(SignatureProblem::ParameterType {
            expected: param.ty.clone(),
            found: right_ty.clone(),
        });
    }
    Ok(())
}

/// 跨包 imported 通道的签名校验：参数类型已经从 `.qi` 展开，没有默认值信息。
///
/// `.qi` 方法表只收录带接收者的方法，所以缺接收者的情形不会出现在这里；
/// 其余规则与同包通道一致（恰好一个右操作数参数、类型可兼容）。
pub(crate) fn check_imported_signature(
    param_tys: &[Ty],
    right_ty: &Ty,
    compatible: impl Fn(&Ty, &Ty) -> bool,
) -> Result<(), SignatureProblem> {
    if param_tys.len() != 1 {
        return Err(SignatureProblem::ParameterCount {
            found: param_tys.len(),
        });
    }
    if !compatible(&param_tys[0], right_ty) {
        return Err(SignatureProblem::ParameterType {
            expected: param_tys[0].clone(),
            found: right_ty.clone(),
        });
    }
    Ok(())
}

/// 校验协议方法的返回类型：算术不限，比较必须返回 `Bool`。
///
/// `Unknown` 一律放行：推断失败时再叠一条「返回类型不是 Bool」只会制造级联
/// 噪音，真正的原因（未定义的方法/未解析的类型）另有诊断。
pub(crate) fn check_return(
    category: ProtocolCategory,
    ret_ty: &Ty,
    is_bool: impl Fn(&Ty) -> bool,
) -> Result<(), ReturnProblem> {
    if category != ProtocolCategory::Comparison || ret_ty.is_unknown() || is_bool(ret_ty) {
        return Ok(());
    }
    Err(ReturnProblem::ComparisonMustReturnBool {
        found: ret_ty.clone(),
    })
}

/// `a OP b` 在左右名义同型、但该类型没有定义协议方法时的诊断。
///
/// 消息保持「`+` 对 `Pair` 未定义」的直白说法（`Pair + Pair` 不是数值，旧文案
/// 「expects numeric operands」会把用户引向数值方向）；note 给出可复制的写法，
/// 其中 `op_add` 的接收者与返回类型按操作数类型填，用户改个函数体就能编译。
pub(crate) fn undefined_diagnostic(span: Span, protocol: OperatorProtocol, ty: &Ty) -> Diagnostic {
    Diagnostic::error(format!(
        "binary operator `{}` is not defined for `{ty}`",
        protocol.symbol
    ))
    .with_label(Label::new(span).with_message("expression here"))
    .with_note(format!(
        "define `fn {}(self, other: {ty}) -> {ty}` in an `impl` or `extend` block of `{ty}` to make `{}` usable on these values",
        protocol.method, protocol.symbol
    ))
}

/// 找到了协议方法、但它的签名承接不了 `a OP b` 时的诊断。
pub(crate) fn signature_diagnostic(
    span: Span,
    protocol: OperatorProtocol,
    problem: &SignatureProblem,
) -> Diagnostic {
    let method = protocol.method;
    let message = match problem {
        SignatureProblem::MissingReceiver => format!(
            "operator protocol method `{method}` must take `self` or `&self` as its first parameter"
        ),
        SignatureProblem::ParameterCount { found } => format!(
            "operator protocol method `{method}` must take exactly one parameter besides its receiver, found {found}"
        ),
        SignatureProblem::DefaultValue => format!(
            "operator protocol method `{method}` cannot default its right-operand parameter"
        ),
        SignatureProblem::ParameterType { expected, found } => format!(
            "operator protocol method `{method}` expects `{expected}` as its right operand, found `{found}`"
        ),
    };
    Diagnostic::error(message).with_label(Label::new(span).with_message("expression here"))
}

/// 比较协议方法返回了非 `Bool` 类型时的诊断（M4.2b）。
pub(crate) fn return_diagnostic(
    span: Span,
    protocol: OperatorProtocol,
    problem: &ReturnProblem,
) -> Diagnostic {
    match problem {
        ReturnProblem::ComparisonMustReturnBool { found } => Diagnostic::error(format!(
            "operator protocol method `{}` must return `Bool` for `{}`, found `{found}`",
            protocol.method, protocol.symbol
        ))
        .with_label(Label::new(span).with_message("expression here"))
        .with_note(format!(
            "comparison operators produce a boolean; change the return type of `{}` to `Bool`",
            protocol.method
        )),
    }
}

/// 左右操作数是否「名义同型」——协议解析的门槛。
///
/// 要求两侧都是具名类型（`Ty::Item`）且 `item_id` 相同，泛型实参逐个双向
/// `compatible_with`。只要求单向兼容会放过 `Pair[Int] + Pair[Unknown]` 之外的
/// 含糊组合；`Unknown`（推断失败）和泛型参数本身都不是 `Ty::Item`，因此
/// `T + T` 不会误命中协议，仍走原来的诊断。
pub(crate) fn same_nominal_operand_ty(left: &Ty, right: &Ty) -> bool {
    let (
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
    ) = (left, right)
    else {
        return false;
    };
    if left_item != right_item || left_args.len() != right_args.len() {
        return false;
    }
    left_args
        .iter()
        .zip(right_args)
        .all(|(left, right)| left.compatible_with(right) && right.compatible_with(left))
}

/// 跨包通道的「名义同型」：左右都是同一个 imported 类型（`.qi` 里的路径相同），
/// 泛型实参逐个双向兼容。
///
/// 与 [`same_nominal_operand_ty`] 分开，是因为 imported 类型没有本地 `item_id`；
/// 路径已经是消费者解析后的完整拼写（`dep.Point`），可以直接比较。
pub(crate) fn same_imported_operand_ty(left: &Ty, right: &Ty) -> bool {
    let (
        Ty::Import {
            path: left_path,
            args: left_args,
        },
        Ty::Import {
            path: right_path,
            args: right_args,
        },
    ) = (left, right)
    else {
        return false;
    };
    if left_path != right_path || left_args.len() != right_args.len() {
        return false;
    }
    left_args
        .iter()
        .zip(right_args)
        .all(|(left, right)| left.compatible_with(right) && right.compatible_with(left))
}
