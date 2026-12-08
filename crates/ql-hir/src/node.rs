use crate::ids::{BlockId, ExprId, ItemId, LocalId, PatternId, StmtId, TypeId};
use ql_ast::{PackageDecl, Path, ReceiverKind, UseDecl, Visibility};
use ql_span::Span;
use std::fmt;

use crate::body::{Block, Expr, Local, Pattern, Stmt};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FunctionRef {
    Item(ItemId),
    TraitMethod { item: ItemId, index: usize },
    ImplMethod { item: ItemId, index: usize },
    ExtendMethod { item: ItemId, index: usize },
    ExternBlockMember { block: ItemId, index: usize },
}

/// 一条由 HIR 降级阶段发现的模式诊断。
///
/// 只带 span 和消息：真正的 [`ql_diagnostics::Diagnostic`] 由 typeck 构造，
/// 这样 ql-hir 不必依赖诊断库，诊断的严重级别也统一由 typeck 决定。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatternLoweringDiagnostic {
    pub span: Span,
    pub message: String,
}

/// Semantic-ready module lowered out of the surface AST.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Module {
    pub package: Option<PackageDecl>,
    pub uses: Vec<UseDecl>,
    pub items: Vec<ItemId>,
    /// HIR 降级阶段发现的模式限制（嵌套的或模式、嵌套/非 match 位置的区间模式）。
    ///
    /// 降级器本身没有诊断通道，又不能让这些节点原样进入 MIR（否则每个后端都要
    /// 认识它们），所以在这里留一张小表，由 typeck 统一汇进诊断流。
    pub pattern_diagnostics: Vec<PatternLoweringDiagnostic>,
    item_data: Vec<Item>,
    type_data: Vec<Type>,
    block_data: Vec<Block>,
    stmt_data: Vec<Stmt>,
    pattern_data: Vec<Pattern>,
    expr_data: Vec<Expr>,
    local_data: Vec<Local>,
}

impl Module {
    /// 记录一条降级阶段的模式诊断，交给 typeck 汇总。
    pub fn record_pattern_diagnostic(&mut self, span: Span, message: impl Into<String>) {
        self.pattern_diagnostics.push(PatternLoweringDiagnostic {
            span,
            message: message.into(),
        });
    }

    pub fn item(&self, id: ItemId) -> &Item {
        &self.item_data[id.index()]
    }

    pub fn ty(&self, id: TypeId) -> &Type {
        &self.type_data[id.index()]
    }

    pub fn block(&self, id: BlockId) -> &Block {
        &self.block_data[id.index()]
    }

    pub fn stmt(&self, id: StmtId) -> &Stmt {
        &self.stmt_data[id.index()]
    }

    pub fn pattern(&self, id: PatternId) -> &Pattern {
        &self.pattern_data[id.index()]
    }

    pub fn expr(&self, id: ExprId) -> &Expr {
        &self.expr_data[id.index()]
    }

    pub fn local(&self, id: LocalId) -> &Local {
        &self.local_data[id.index()]
    }

    pub fn function(&self, function_ref: FunctionRef) -> &Function {
        match function_ref {
            FunctionRef::Item(item_id) => match &self.item(item_id).kind {
                ItemKind::Function(function) => function,
                _ => panic!("HIR function reference must point at a top-level function item"),
            },
            FunctionRef::TraitMethod { item, index } => match &self.item(item).kind {
                ItemKind::Trait(trait_decl) => trait_decl
                    .methods
                    .get(index)
                    .expect("HIR trait method reference index must be valid"),
                _ => panic!("HIR trait method reference must point at a trait item"),
            },
            FunctionRef::ImplMethod { item, index } => match &self.item(item).kind {
                ItemKind::Impl(impl_block) => impl_block
                    .methods
                    .get(index)
                    .expect("HIR impl method reference index must be valid"),
                _ => panic!("HIR impl method reference must point at an impl item"),
            },
            FunctionRef::ExtendMethod { item, index } => match &self.item(item).kind {
                ItemKind::Extend(extend_block) => extend_block
                    .methods
                    .get(index)
                    .expect("HIR extend method reference index must be valid"),
                _ => panic!("HIR extend method reference must point at an extend item"),
            },
            FunctionRef::ExternBlockMember { block, index } => match &self.item(block).kind {
                ItemKind::ExternBlock(extern_block) => extern_block
                    .functions
                    .get(index)
                    .expect("HIR extern function reference index must be valid"),
                _ => panic!("HIR extern function reference must point at an extern block item"),
            },
        }
    }

    pub const fn function_owner_item(&self, function_ref: FunctionRef) -> ItemId {
        match function_ref {
            FunctionRef::Item(item_id)
            | FunctionRef::TraitMethod { item: item_id, .. }
            | FunctionRef::ImplMethod { item: item_id, .. }
            | FunctionRef::ExtendMethod { item: item_id, .. }
            | FunctionRef::ExternBlockMember { block: item_id, .. } => item_id,
        }
    }

    pub fn locals(&self) -> &[Local] {
        &self.local_data
    }

    /// Items in declaration order (used by the QFW encoder).
    pub fn items(&self) -> &[Item] {
        &self.item_data
    }

    /// Types in arena order (used by the QFW encoder).
    pub fn types(&self) -> &[Type] {
        &self.type_data
    }

    /// Blocks in arena order (used by the QFW encoder).
    pub fn blocks(&self) -> &[Block] {
        &self.block_data
    }

    /// Statements in arena order (used by the QFW encoder).
    pub fn stmts(&self) -> &[Stmt] {
        &self.stmt_data
    }

    /// Patterns in arena order (used by the QFW encoder).
    pub fn patterns(&self) -> &[Pattern] {
        &self.pattern_data
    }

    /// Expressions in arena order (used by the QFW encoder).
    pub fn exprs(&self) -> &[Expr] {
        &self.expr_data
    }

    /// Number of items in the item arena (used by the QFW encoder).
    pub fn item_count(&self) -> usize {
        self.item_data.len()
    }

    /// Number of types in the type arena (used by the QFW encoder).
    pub fn type_count(&self) -> usize {
        self.type_data.len()
    }

    /// Number of blocks in the block arena (used by the QFW encoder).
    pub fn block_count(&self) -> usize {
        self.block_data.len()
    }

    /// Number of statements in the statement arena (used by the QFW encoder).
    pub fn stmt_count(&self) -> usize {
        self.stmt_data.len()
    }

    /// Number of patterns in the pattern arena (used by the QFW encoder).
    pub fn pattern_count(&self) -> usize {
        self.pattern_data.len()
    }

    /// Number of expressions in the expression arena (used by the QFW encoder).
    pub fn expr_count(&self) -> usize {
        self.expr_data.len()
    }

    /// Number of locals in the local arena (used by the QFW encoder).
    pub fn local_count(&self) -> usize {
        self.local_data.len()
    }

    pub(crate) fn alloc_item(&mut self, item: Item) -> ItemId {
        let id = ItemId::from_index(self.item_data.len());
        self.item_data.push(item);
        id
    }

    pub(crate) fn alloc_type(&mut self, ty: Type) -> TypeId {
        let id = TypeId::from_index(self.type_data.len());
        self.type_data.push(ty);
        id
    }

    pub(crate) fn alloc_block(&mut self, block: Block) -> BlockId {
        let id = BlockId::from_index(self.block_data.len());
        self.block_data.push(block);
        id
    }

    pub(crate) fn alloc_stmt(&mut self, stmt: Stmt) -> StmtId {
        let id = StmtId::from_index(self.stmt_data.len());
        self.stmt_data.push(stmt);
        id
    }

    pub(crate) fn alloc_pattern(&mut self, pattern: Pattern) -> PatternId {
        let id = PatternId::from_index(self.pattern_data.len());
        self.pattern_data.push(pattern);
        id
    }

    pub(crate) fn alloc_expr(&mut self, expr: Expr) -> ExprId {
        let id = ExprId::from_index(self.expr_data.len());
        self.expr_data.push(expr);
        id
    }

    pub(crate) fn alloc_local(&mut self, local: Local) -> LocalId {
        let id = LocalId::from_index(self.local_data.len());
        self.local_data.push(local);
        id
    }
}

/// Top-level definition stored in the HIR item arena.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub span: Span,
    pub kind: ItemKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ItemKind {
    Function(Function),
    Const(Global),
    Static(Global),
    Struct(Struct),
    Enum(Enum),
    Trait(Trait),
    Impl(Impl),
    Extend(Extend),
    TypeAlias(TypeAlias),
    ExternBlock(ExternBlock),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Function {
    pub span: Span,
    pub visibility: Visibility,
    pub is_async: bool,
    pub is_unsafe: bool,
    pub abi: Option<String>,
    pub generics: Vec<GenericParam>,
    pub name: String,
    pub name_span: Span,
    pub params: Vec<Param>,
    pub return_type: Option<TypeId>,
    pub where_clause: Vec<WherePredicate>,
    pub body: Option<BlockId>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Param {
    Regular(RegularParam),
    Receiver(ReceiverParam),
}

#[derive(Clone, Debug, PartialEq)]
pub struct RegularParam {
    pub name: String,
    pub name_span: Span,
    /// The parameter type as the backend sees it. A borrow parameter
    /// (`x: &T`) is stored as a `*const T` pointer: the borrow adds no ABI of
    /// its own, and `is_borrow` keeps the type checker able to tell it apart
    /// from a hand-written raw pointer parameter.
    pub ty: TypeId,
    /// `x: &T` — the parameter is a read-only borrow of the caller's place.
    /// Only borrow parameters may be declared with `&T`; the flag never
    /// appears on locals, fields or return types.
    pub is_borrow: bool,
    /// Constant expression inlined at call sites that omit this argument.
    pub default: Option<ExprId>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReceiverParam {
    pub kind: ReceiverKind,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GenericParam {
    pub name: String,
    pub name_span: Span,
    pub bounds: Vec<Path>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WherePredicate {
    pub target: TypeId,
    pub bounds: Vec<Path>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Global {
    pub span: Span,
    pub visibility: Visibility,
    pub name: String,
    pub name_span: Span,
    pub ty: TypeId,
    pub value: ExprId,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Struct {
    pub span: Span,
    pub visibility: Visibility,
    /// The declaration was copied out of another package's interface, so its
    /// non-`pub` fields are not reachable here: the type checker enforces
    /// field visibility only on these declarations.
    pub is_extern: bool,
    pub is_data: bool,
    pub name: String,
    pub name_span: Span,
    pub generics: Vec<GenericParam>,
    pub fields: Vec<Field>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    /// Whether the field is part of the type's published interface. The default
    /// is `true`; a field written `opaque name: T` is withheld, so another
    /// package can neither read it nor build the type without a constructor.
    pub is_pub: bool,
    pub name: String,
    pub name_span: Span,
    pub ty: TypeId,
    pub default: Option<ExprId>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Enum {
    pub span: Span,
    pub visibility: Visibility,
    /// See [`Struct::is_extern`].
    pub is_extern: bool,
    pub name: String,
    pub name_span: Span,
    pub generics: Vec<GenericParam>,
    pub variants: Vec<EnumVariant>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EnumVariant {
    pub name: String,
    pub name_span: Span,
    pub fields: VariantFields,
}

#[derive(Clone, Debug, PartialEq)]
pub enum VariantFields {
    Unit,
    Tuple(Vec<TypeId>),
    Struct(Vec<Field>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Trait {
    pub span: Span,
    pub visibility: Visibility,
    pub name: String,
    pub name_span: Span,
    pub generics: Vec<GenericParam>,
    pub methods: Vec<Function>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Impl {
    pub span: Span,
    pub generics: Vec<GenericParam>,
    pub trait_ty: Option<TypeId>,
    pub target: TypeId,
    pub where_clause: Vec<WherePredicate>,
    pub methods: Vec<Function>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Extend {
    pub span: Span,
    pub generics: Vec<GenericParam>,
    pub target: TypeId,
    pub where_clause: Vec<WherePredicate>,
    pub methods: Vec<Function>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TypeAlias {
    pub span: Span,
    pub visibility: Visibility,
    pub is_opaque: bool,
    pub name: String,
    pub name_span: Span,
    pub generics: Vec<GenericParam>,
    pub ty: TypeId,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExternBlock {
    pub span: Span,
    pub visibility: Visibility,
    pub abi: String,
    pub functions: Vec<Function>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Type {
    pub span: Span,
    pub kind: TypeKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArrayLen {
    Known(usize),
    Generic(String),
}

impl fmt::Display for ArrayLen {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Known(len) => write!(f, "{len}"),
            Self::Generic(name) => f.write_str(name),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum TypeKind {
    Pointer { is_const: bool, inner: TypeId },
    Array { element: TypeId, len: ArrayLen },
    Named { path: Path, args: Vec<TypeId> },
    Tuple(Vec<TypeId>),
    Callable { params: Vec<TypeId>, ret: TypeId },
}
