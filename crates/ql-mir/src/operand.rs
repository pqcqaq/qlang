use crate::ids::{ClosureId, LocalId};
use ql_ast::{BinaryOp, Path, UnaryOp};
use ql_hir::{ExprId, FunctionRef, ItemId};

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
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Operand {
    Place(Place),
    Constant(Constant),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Constant {
    Integer(String),
    String { value: String, is_format: bool },
    Bool(bool),
    None,
    Void,
    Function { function: FunctionRef, name: String },
    Item { item: ItemId, name: String },
    Import(Path),
    UnresolvedName(String),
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
    },
    Binary {
        left: Operand,
        op: BinaryOp,
        right: Operand,
    },
    Unary {
        op: UnaryOp,
        operand: Operand,
    },
    AggregateStruct {
        path: Path,
        fields: Vec<AggregateField>,
    },
    Closure {
        closure: ClosureId,
    },
    Question(Operand),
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
