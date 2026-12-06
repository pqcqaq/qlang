use crate::ids::{ClosureId, LocalId};
use ql_ast::{BinaryOp, Path, UnaryOp};
use ql_hir::{ExprId, FunctionRef, ItemId};
use ql_resolve::BuiltinType;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub base: LocalId,
    pub projections: Vec<ProjectionElem>,
}

impl Place {
    pub fn local(local: LocalId) -> Self {
        Self {
            base: local,
            projections: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProjectionElem {
    Field(String),
    TupleIndex(usize),
    Index(Box<Operand>),
    /// Reads the raw pointer stored in the place so far and projects to its pointee, so the
    /// resulting place is an address computed at run time instead of a local slot.
    Deref,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Operand {
    Place(Place),
    Constant(Constant),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Constant {
    Integer { value: String, ty: BuiltinType },
    String { value: String, is_format: bool },
    Bool(bool),
    None,
    Void,
    Function { function: FunctionRef, name: String },
    Item { item: ItemId, name: String },
    Import(Path),
    /// 数组长度参数（`[T; N]` 里的 `N`）作为一个值出现。
    ///
    /// 长度参数不是运行期地址：它由调用点决定，实例化时已经钉成具体数字，
    /// 所以 MIR 只保留名字，由后端在渲染实例化后的函数体时折叠成整型常量。
    ArrayLength(String),
    UnresolvedName(String),
}

impl Constant {
    pub fn integer(value: impl Into<String>) -> Self {
        Self::Integer {
            value: value.into(),
            ty: BuiltinType::Int,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Rvalue {
    Use(Operand),
    Tuple(Vec<Operand>),
    Array(Vec<Operand>),
    RepeatArray {
        value: Operand,
        len: ql_hir::ArrayLen,
    },
    AggregateTupleStruct {
        path: Path,
        items: Vec<Operand>,
    },
    Call {
        callee: Operand,
        args: Vec<CallArgument>,
        /// The concrete type arguments this call pinned down for a generic
        /// callee, in the callee's declaration order; empty for every
        /// non-generic call, and for a generic call whose arguments did not
        /// make every type parameter concrete.
        ///
        /// It is a property of this call site, not of the callee: the same
        /// generic function is instantiated once per distinct list.
        type_arguments: Vec<ql_typeck::Ty>,
        /// 调用点钉死的数组长度实参，按被调函数声明为长度参数（`[T; N]` 里的
        /// `N`）的顺序；不是泛型调用或长度没推断出来时为空。
        ///
        /// 和 `type_arguments` 分开：长度实参是长度而不是类型，它决定数组的
        /// 布局，后端每个具体长度都要生成一份实例。
        length_arguments: Vec<ql_typeck::TyArrayLen>,
    },
    Binary {
        left: Operand,
        op: BinaryOp,
        right: Operand,
    },
    /// `String + String`（M4.1）：两段字节顺序相接，结果是一个新分配的
    /// `String`。
    ///
    /// 单独成一个 rvalue 而不是继续用 `Binary`：它是编译器内建的拼接，
    /// 有自己的所有权语义（两个操作数都被消耗）和唯一一套 lowering
    /// （malloc + memcpy），后端不需要再去猜 `+` 在这里是数值还是拼接。
    StringConcat {
        left: Operand,
        right: Operand,
    },
    Unary {
        op: UnaryOp,
        operand: Operand,
    },
    Cast {
        operand: Operand,
        ty: ql_typeck::Ty,
    },
    AggregateStruct {
        path: Path,
        fields: Vec<AggregateField>,
    },
    Closure {
        closure: ClosureId,
    },
    Question(Operand),
    /// 句柄式 `go f(args)`：产出一个可被消费的仿射任务句柄（C-01/T-01）。
    ///
    /// 后端为每个调用点生成一个 `__go_thunk_*` 入口，把实参打包进环境缓冲区后
    /// 调用 `qlrt_task_spawn`；返回值是 `Task[T]`，与同步调用完全不同（E-01）。
    TaskSpawn {
        callee: Operand,
        args: Vec<CallArgument>,
        type_arguments: Vec<ql_typeck::Ty>,
        length_arguments: Vec<ql_typeck::TyArrayLen>,
        /// 任务返回类型 `T`（不是 `Task[T]`），决定结果缓冲区尺寸。
        result_ty: ql_typeck::Ty,
    },
    /// `sizeof(T)` / `alignof(T)`.
    ///
    /// The value is the ABI size or alignment of `ty`, a compile-time constant
    /// that only the backend's layout pass can compute; it is kept as its own
    /// rvalue so no runtime call is invented for it and so generic
    /// substitutions still reach the type before it is folded.
    SizeOf {
        ty: ql_typeck::Ty,
        is_align: bool,
    },
    OpaqueExpr(ExprId),
}

#[derive(Clone, Debug, PartialEq)]
pub struct CallArgument {
    pub name: Option<String>,
    pub value: Operand,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AggregateField {
    pub name: String,
    pub value: Operand,
}
