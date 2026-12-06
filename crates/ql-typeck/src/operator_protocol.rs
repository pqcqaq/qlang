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
//! 优先级）。M4.2b 增加比较操作符和跨包 imported 通道时，只需要扩展这张表和
//! `SignatureProblem`，不用改类型检查钩子记录下来的形状。

use ql_ast::BinaryOp;
use ql_diagnostics::{Diagnostic, Label};
use ql_span::Span;

use crate::types::Ty;
use crate::typing::Signature;

/// 一个参与操作符解析的协议：源码符号 + 约定的方法名 + 语义分类。
///
/// 分类目前只影响签名校验的严格程度（算术操作符允许任意返回类型），把「这个
/// 符号属于哪类语义」显式记下来，M4.2b 加比较符时不用再猜。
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
}

/// 算术操作符到协议名的映射。
///
/// `==`/`!=` 故意不在表里：相等比较有内建的分量逐项比较语义（M2），用户自定义
/// 相等是后续里程碑；混进这张表会让同一段 `==` 同时有「内建比较」和「方法调用」
/// 两种归约路径，而 M4.2a 明确不碰 `==`/`!=`。
pub fn protocol_for(op: BinaryOp) -> Option<OperatorProtocol> {
    let (symbol, method) = match op {
        BinaryOp::Add => ("+", "op_add"),
        BinaryOp::Sub => ("-", "op_sub"),
        BinaryOp::Mul => ("*", "op_mul"),
        BinaryOp::Div => ("/", "op_div"),
        BinaryOp::Rem => ("%", "op_rem"),
        _ => return None,
    };
    Some(OperatorProtocol {
        symbol,
        method,
        category: ProtocolCategory::Arithmetic,
    })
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
