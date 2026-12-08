use std::collections::HashMap;

use ql_ast as ast;
use ql_span::Span;

use crate::{
    ArrayLen, Block, CallArg, Enum, EnumVariant, Expr, ExprKind, Extend, ExternBlock, Field,
    Function, GenericParam, Global, Impl, Item, ItemId, ItemKind, Local, MatchArm, Module, Param,
    Pattern, PatternField, PatternKind, ReceiverParam, RegularParam, Stmt, StmtKind, Struct,
    StructLiteralField, Trait, Type, TypeAlias, TypeId, TypeKind, VariantFields, WherePredicate,
};

/// Lower a parsed AST module into the semantic HIR container used by later phases.
pub fn lower_module(ast: &ast::Module) -> Module {
    Lowerer::new().lower_module(ast)
}

struct Lowerer {
    module: Module,
    /// 本模块里以整数字面量初始化的 `const`，只用于把 `[T; NAME]` 里的名字
    /// 折成具体长度；不做通用常量求值。
    const_lengths: HashMap<String, usize>,
    /// 当前正在 lowered 的声明所处的长度/类型参数名。名字在此列表里时永远
    /// 保持 `ArrayLen::Generic`，因为它在实例化前没有具体值；否则同名 `const`
    /// 会被误折。
    active_generics: Vec<String>,
}

impl Lowerer {
    fn new() -> Self {
        Self {
            module: Module::default(),
            const_lengths: HashMap::new(),
            active_generics: Vec::new(),
        }
    }

    fn lower_module(mut self, ast: &ast::Module) -> Module {
        self.module.package = ast.package.clone();
        self.module.uses = ast.uses.clone();
        self.const_lengths = collect_const_lengths(ast);

        for item in &ast.items {
            let item_id = self.lower_item(item);
            self.module.items.push(item_id);
        }

        self.module
    }

    fn lower_item(&mut self, item: &ast::Item) -> ItemId {
        let kind = match &item.kind {
            ast::ItemKind::Function(function) => ItemKind::Function(self.lower_function(function)),
            ast::ItemKind::Const(global) => ItemKind::Const(self.lower_global(global, item.span)),
            ast::ItemKind::Static(global) => ItemKind::Static(self.lower_global(global, item.span)),
            ast::ItemKind::Struct(struct_decl) => {
                ItemKind::Struct(self.lower_struct(struct_decl, item.span))
            }
            ast::ItemKind::Enum(enum_decl) => ItemKind::Enum(self.lower_enum(enum_decl, item.span)),
            ast::ItemKind::Trait(trait_decl) => {
                ItemKind::Trait(self.lower_trait(trait_decl, item.span))
            }
            ast::ItemKind::Impl(impl_block) => {
                ItemKind::Impl(self.lower_impl(impl_block, item.span))
            }
            ast::ItemKind::Extend(extend_block) => {
                ItemKind::Extend(self.lower_extend(extend_block, item.span))
            }
            ast::ItemKind::TypeAlias(alias) => {
                ItemKind::TypeAlias(self.lower_type_alias(alias, item.span))
            }
            ast::ItemKind::ExternBlock(extern_block) => {
                ItemKind::ExternBlock(self.lower_extern_block(extern_block, item.span))
            }
        };

        self.module.alloc_item(Item {
            span: item.span,
            kind,
        })
    }

    fn lower_function(&mut self, function: &ast::FunctionDecl) -> Function {
        let generics = self.lower_generics(&function.generics, function.span);
        self.push_generic_names(&generics);
        let params = function
            .params
            .iter()
            .map(|param| self.lower_param(param))
            .collect();
        let return_type = function
            .return_type
            .as_ref()
            .map(|ty| self.lower_type_expr(ty));
        let where_clause = self.lower_where_clause(&function.where_clause);
        let body = function.body.as_ref().map(|block| self.lower_block(block));
        self.pop_generic_names(generics.len());

        Function {
            span: function.span,
            visibility: function.visibility.clone(),
            is_async: function.is_async,
            is_unsafe: function.is_unsafe,
            abi: function.abi.clone(),
            generics,
            name: function.name.clone(),
            name_span: function.name_span,
            params,
            return_type,
            where_clause,
            body,
        }
    }

    fn lower_param(&mut self, param: &ast::Param) -> Param {
        match param {
            ast::Param::Regular {
                name,
                name_span,
                ty,
                is_borrow,
                default,
            } => Param::Regular(RegularParam {
                name: name.clone(),
                name_span: *name_span,
                ty: if *is_borrow {
                    // `&T` has no HIR type of its own: a borrow parameter is a
                    // read-only pointer, which is both the ABI the backend
                    // already lowers for `*const T` and the access it can
                    // enforce (writes through a const pointer are rejected).
                    let inner = self.lower_type_expr(ty);
                    let span = ty.span;
                    self.module.alloc_type(Type {
                        span,
                        kind: TypeKind::Pointer {
                            is_const: true,
                            inner,
                        },
                    })
                } else {
                    self.lower_type_expr(ty)
                },
                is_borrow: *is_borrow,
                default: default.as_deref().map(|expr| self.lower_expr(expr)),
            }),
            ast::Param::Receiver { kind, span } => Param::Receiver(ReceiverParam {
                kind: *kind,
                span: *span,
            }),
        }
    }

    fn lower_generics(
        &mut self,
        generics: &[ast::GenericParam],
        fallback_span: Span,
    ) -> Vec<GenericParam> {
        generics
            .iter()
            .map(|generic| GenericParam {
                name: generic.name.clone(),
                name_span: prefer_span(generic.name_span, fallback_span),
                bounds: generic.bounds.clone(),
            })
            .collect()
    }

    /// 把一组声明的泛型参数记进作用域，随后的类型/签名 lowering 看到这些
    /// 名字时保持 `ArrayLen::Generic`。
    fn push_generic_names(&mut self, generics: &[GenericParam]) {
        self.active_generics
            .extend(generics.iter().map(|generic| generic.name.clone()));
    }

    fn pop_generic_names(&mut self, count: usize) {
        self.active_generics
            .truncate(self.active_generics.len() - count);
    }

    /// 解析 `[T; NAME]` 与 `[value; NAME]` 的长度。字面量最优先；然后是当前
    /// 声明作用域里的泛型参数（实例化前没有具体值，必须留给 mono 折叠）；
    /// 最后才看模块级整数字面量 `const`。泛型优先于 `const` 是为了让同名
    /// `const N` 不劫持 `struct S[N] { xs: [Int; N] }` 的字段类型。
    ///
    /// 长度位置永远不可能引用局部变量（重复数组的长度不是运行期表达式），
    /// 所以这里只按模块级名字折叠，不考虑函数内同名局部绑定遮蔽 `const`；
    /// 真要用运行期值当长度本来就会被 typeck 拒绝。
    fn array_length(&self, len: &str) -> ArrayLen {
        if let Some(len) = ast::parse_usize_literal(len) {
            return ArrayLen::Known(len);
        }
        if self.active_generics.iter().any(|generic| generic == len) {
            return ArrayLen::Generic(len.to_owned());
        }
        match self.const_lengths.get(len) {
            Some(len) => ArrayLen::Known(*len),
            None => ArrayLen::Generic(len.to_owned()),
        }
    }

    fn lower_where_clause(&mut self, predicates: &[ast::WherePredicate]) -> Vec<WherePredicate> {
        predicates
            .iter()
            .map(|predicate| WherePredicate {
                target: self.lower_type_expr(&predicate.target),
                bounds: predicate.bounds.clone(),
            })
            .collect()
    }

    fn lower_global(&mut self, global: &ast::GlobalDecl, span: Span) -> Global {
        Global {
            span,
            visibility: global.visibility.clone(),
            name: global.name.clone(),
            name_span: global.name_span,
            ty: self.lower_type_expr(&global.ty),
            value: self.lower_expr(&global.value),
        }
    }

    fn lower_struct(&mut self, struct_decl: &ast::StructDecl, span: Span) -> Struct {
        let generics = self.lower_generics(&struct_decl.generics, span);
        self.push_generic_names(&generics);
        let fields = struct_decl
            .fields
            .iter()
            .map(|field| self.lower_field(field, span))
            .collect();
        self.pop_generic_names(generics.len());

        Struct {
            span,
            visibility: struct_decl.visibility.clone(),
            is_extern: struct_decl.is_extern,
            is_data: struct_decl.is_data,
            name: struct_decl.name.clone(),
            name_span: struct_decl.name_span,
            generics,
            fields,
        }
    }

    fn lower_field(&mut self, field: &ast::FieldDecl, fallback_span: Span) -> Field {
        let default = field.default.as_ref().map(|expr| self.lower_expr(expr));
        let span = field
            .default
            .as_ref()
            .map(|expr| expr.span)
            .unwrap_or(field.ty.span);

        Field {
            is_pub: field.is_pub,
            name: field.name.clone(),
            name_span: prefer_span(field.name_span, prefer_span(span, fallback_span)),
            ty: self.lower_type_expr(&field.ty),
            default,
        }
    }

    fn lower_enum(&mut self, enum_decl: &ast::EnumDecl, span: Span) -> Enum {
        let generics = self.lower_generics(&enum_decl.generics, span);
        self.push_generic_names(&generics);
        let variants = enum_decl
            .variants
            .iter()
            .map(|variant| self.lower_variant(variant, span))
            .collect();
        self.pop_generic_names(generics.len());

        Enum {
            span,
            visibility: enum_decl.visibility.clone(),
            is_extern: enum_decl.is_extern,
            name: enum_decl.name.clone(),
            name_span: enum_decl.name_span,
            generics,
            variants,
        }
    }

    fn lower_variant(&mut self, variant: &ast::EnumVariant, fallback_span: Span) -> EnumVariant {
        let fields = match &variant.fields {
            ast::VariantFields::Unit => VariantFields::Unit,
            ast::VariantFields::Tuple(items) => {
                VariantFields::Tuple(items.iter().map(|ty| self.lower_type_expr(ty)).collect())
            }
            ast::VariantFields::Struct(fields) => VariantFields::Struct(
                fields
                    .iter()
                    .map(|field| self.lower_field(field, fallback_span))
                    .collect(),
            ),
        };

        EnumVariant {
            name: variant.name.clone(),
            name_span: prefer_span(variant.name_span, fallback_span),
            fields,
        }
    }

    fn lower_trait(&mut self, trait_decl: &ast::TraitDecl, span: Span) -> Trait {
        let generics = self.lower_generics(&trait_decl.generics, span);
        self.push_generic_names(&generics);
        let methods = trait_decl
            .methods
            .iter()
            .map(|method| self.lower_function(method))
            .collect();
        self.pop_generic_names(generics.len());

        Trait {
            span,
            visibility: trait_decl.visibility.clone(),
            name: trait_decl.name.clone(),
            name_span: trait_decl.name_span,
            generics,
            methods,
        }
    }

    fn lower_impl(&mut self, impl_block: &ast::ImplBlock, span: Span) -> Impl {
        let generics = self.lower_generics(&impl_block.generics, span);
        self.push_generic_names(&generics);
        let trait_ty = impl_block
            .trait_ty
            .as_ref()
            .map(|ty| self.lower_type_expr(ty));
        let target = self.lower_type_expr(&impl_block.target);
        let where_clause = self.lower_where_clause(&impl_block.where_clause);
        let methods = impl_block
            .methods
            .iter()
            .map(|method| self.lower_function(method))
            .collect();
        self.pop_generic_names(generics.len());

        Impl {
            span,
            generics,
            trait_ty,
            target,
            where_clause,
            methods,
        }
    }

    fn lower_extend(&mut self, extend_block: &ast::ExtendBlock, span: Span) -> Extend {
        let generics = self.lower_generics(&extend_block.generics, span);
        self.push_generic_names(&generics);
        let target = self.lower_type_expr(&extend_block.target);
        let where_clause = self.lower_where_clause(&extend_block.where_clause);
        let methods = extend_block
            .methods
            .iter()
            .map(|method| self.lower_function(method))
            .collect();
        self.pop_generic_names(generics.len());

        Extend {
            span,
            generics,
            target,
            where_clause,
            methods,
        }
    }

    fn lower_type_alias(&mut self, alias: &ast::TypeAliasDecl, span: Span) -> TypeAlias {
        let generics = self.lower_generics(&alias.generics, span);
        self.push_generic_names(&generics);
        let ty = self.lower_type_expr(&alias.ty);
        self.pop_generic_names(generics.len());

        TypeAlias {
            span,
            visibility: alias.visibility.clone(),
            is_opaque: alias.is_opaque,
            name: alias.name.clone(),
            name_span: alias.name_span,
            generics,
            ty,
        }
    }

    fn lower_extern_block(&mut self, extern_block: &ast::ExternBlock, span: Span) -> ExternBlock {
        ExternBlock {
            span,
            visibility: extern_block.visibility.clone(),
            abi: extern_block.abi.clone(),
            functions: extern_block
                .functions
                .iter()
                .map(|function| self.lower_function(function))
                .collect(),
        }
    }

    fn lower_type_expr(&mut self, ty: &ast::TypeExpr) -> TypeId {
        let kind = match &ty.kind {
            ast::TypeExprKind::Pointer { is_const, inner } => TypeKind::Pointer {
                is_const: *is_const,
                inner: self.lower_type_expr(inner),
            },
            ast::TypeExprKind::Array { element, len } => TypeKind::Array {
                element: self.lower_type_expr(element),
                len: self.array_length(len),
            },
            ast::TypeExprKind::Named { path, args } => TypeKind::Named {
                path: path.clone(),
                args: args.iter().map(|arg| self.lower_type_expr(arg)).collect(),
            },
            ast::TypeExprKind::Tuple(items) => TypeKind::Tuple(
                items
                    .iter()
                    .map(|item| self.lower_type_expr(item))
                    .collect(),
            ),
            ast::TypeExprKind::Callable { params, ret } => TypeKind::Callable {
                params: params
                    .iter()
                    .map(|param| self.lower_type_expr(param))
                    .collect(),
                ret: self.lower_type_expr(ret),
            },
        };

        self.module.alloc_type(Type {
            span: ty.span,
            kind,
        })
    }

    fn lower_block(&mut self, block: &ast::Block) -> crate::BlockId {
        let statements = block
            .statements
            .iter()
            .map(|stmt| self.lower_stmt(stmt))
            .collect();
        let tail = block.tail.as_ref().map(|expr| self.lower_expr(expr));

        self.module.alloc_block(Block {
            span: block.span,
            statements,
            tail,
        })
    }

    fn lower_stmt(&mut self, stmt: &ast::Stmt) -> crate::StmtId {
        let kind = match &stmt.kind {
            ast::StmtKind::Let {
                mutable,
                pattern,
                ty,
                value,
            } => StmtKind::Let {
                mutable: *mutable,
                pattern: self.lower_pattern(pattern),
                ty: ty.as_ref().map(|ty| self.lower_type_expr(ty)),
                value: self.lower_expr(value),
            },
            ast::StmtKind::Return(expr) => {
                StmtKind::Return(expr.as_ref().map(|expr| self.lower_expr(expr)))
            }
            ast::StmtKind::Defer(expr) => StmtKind::Defer(self.lower_expr(expr)),
            ast::StmtKind::Break => StmtKind::Break,
            ast::StmtKind::Continue => StmtKind::Continue,
            ast::StmtKind::While { condition, body } => StmtKind::While {
                condition: self.lower_expr(condition),
                body: self.lower_block(body),
            },
            ast::StmtKind::Loop { body } => StmtKind::Loop {
                body: self.lower_block(body),
            },
            ast::StmtKind::For {
                is_await,
                pattern,
                iterable,
                body,
            } => StmtKind::For {
                is_await: *is_await,
                pattern: self.lower_pattern(pattern),
                iterable: self.lower_expr(iterable),
                body: self.lower_block(body),
            },
            ast::StmtKind::Expr { expr, terminated } => StmtKind::Expr {
                expr: self.lower_expr(expr),
                terminated: *terminated,
            },
        };

        self.module.alloc_stmt(Stmt {
            span: stmt.span,
            kind,
        })
    }

    fn lower_binding_local(&mut self, name: &str, span: Span) -> crate::PatternId {
        let local = self.module.alloc_local(Local {
            name: name.to_owned(),
            span,
            ty: None,
        });
        self.module.alloc_pattern(Pattern {
            span,
            kind: PatternKind::Binding(local),
        })
    }

    fn lower_name_expr_shorthand(&mut self, name: &str, span: Span) -> crate::ExprId {
        self.module.alloc_expr(Expr {
            span,
            kind: ExprKind::Name(name.to_owned()),
        })
    }

    fn lower_pattern(&mut self, pattern: &ast::Pattern) -> crate::PatternId {
        // 嵌套或模式：只有 match 分支顶层才展开成多个分支（见 lower_match_arm）。
        // 出现在 let/tuple/struct 等嵌套位置时没有独立作用域，直接报诊断并只保留
        // 第一个分支，让后续阶段还能继续跑完。
        if let ast::PatternKind::Or(alternatives) = &pattern.kind {
            let first = alternatives
                .first()
                .expect("or pattern has at least one alternative");
            self.module.record_pattern_diagnostic(
                pattern.span,
                "or patterns are only supported at the top level of a match arm",
            );
            return self.lower_pattern(first);
        }
        if let ast::PatternKind::Name(name) = &pattern.kind {
            return self.lower_binding_local(name, pattern.span);
        }

        let kind = match &pattern.kind {
            ast::PatternKind::Name(_) => unreachable!("name patterns return early as bindings"),
            ast::PatternKind::Or(_) => unreachable!("or patterns return early as a diagnostic"),
            ast::PatternKind::Tuple(items) => {
                PatternKind::Tuple(items.iter().map(|item| self.lower_pattern(item)).collect())
            }
            ast::PatternKind::Array(items) => {
                PatternKind::Array(items.iter().map(|item| self.lower_pattern(item)).collect())
            }
            ast::PatternKind::Path(path) => PatternKind::Path(path.clone()),
            ast::PatternKind::TupleStruct { path, items } => PatternKind::TupleStruct {
                path: path.clone(),
                items: items.iter().map(|item| self.lower_pattern(item)).collect(),
            },
            ast::PatternKind::Struct {
                path,
                fields,
                has_rest,
            } => PatternKind::Struct {
                path: path.clone(),
                fields: fields
                    .iter()
                    .map(|field| {
                        let name_span = prefer_span(field.name_span, pattern.span);
                        let field_pattern = match &field.pattern {
                            Some(pattern) => self.lower_pattern(pattern),
                            None => self.lower_binding_local(&field.name, name_span),
                        };

                        PatternField {
                            name: field.name.clone(),
                            name_span,
                            pattern: field_pattern,
                            is_shorthand: field.pattern.is_none(),
                        }
                    })
                    .collect(),
                has_rest: *has_rest,
            },
            ast::PatternKind::Integer(value) => PatternKind::Integer(value.clone()),
            // 非 match 顶层的区间模式无法降级成守卫：报诊断后按通配符处理，
            // 使类型检查/MIR 仍能往下走并给出后续诊断。
            ast::PatternKind::Range { .. } => {
                self.module.record_pattern_diagnostic(
                    pattern.span,
                    "range patterns are only supported at the top level of a match arm",
                );
                PatternKind::Wildcard
            }
            ast::PatternKind::String(value) => PatternKind::String(value.clone()),
            ast::PatternKind::Bool(value) => PatternKind::Bool(*value),
            ast::PatternKind::NoneLiteral => PatternKind::NoneLiteral,
            ast::PatternKind::Wildcard => PatternKind::Wildcard,
        };

        self.module.alloc_pattern(Pattern {
            span: pattern.span,
            kind,
        })
    }

    fn lower_expr(&mut self, expr: &ast::Expr) -> crate::ExprId {
        let kind = match &expr.kind {
            ast::ExprKind::Name(name) => ExprKind::Name(name.clone()),
            ast::ExprKind::Integer(value) => ExprKind::Integer(value.clone()),
            ast::ExprKind::String { value, is_format } => ExprKind::String {
                value: value.clone(),
                is_format: *is_format,
            },
            ast::ExprKind::Bool(value) => ExprKind::Bool(*value),
            ast::ExprKind::NoneLiteral => ExprKind::NoneLiteral,
            ast::ExprKind::Tuple(items) => {
                ExprKind::Tuple(items.iter().map(|item| self.lower_expr(item)).collect())
            }
            ast::ExprKind::Array(items) => {
                ExprKind::Array(items.iter().map(|item| self.lower_expr(item)).collect())
            }
            ast::ExprKind::RepeatArray {
                value,
                len,
                len_span,
            } => ExprKind::RepeatArray {
                value: self.lower_expr(value),
                len: self.array_length(len),
                len_span: *len_span,
            },
            ast::ExprKind::Block(block) => ExprKind::Block(self.lower_block(block)),
            ast::ExprKind::Unsafe(block) => ExprKind::Unsafe(self.lower_block(block)),
            // `go`/`scope` 是 S1 新增表面：HIR 只记录节点，语义（句柄仿射性、nursery
            // 归属）全部在 typeck/MIR 里实现，老的 async 路径不受影响。
            ast::ExprKind::Go(call) => ExprKind::Go(self.lower_expr(call)),
            ast::ExprKind::Scope(block) => ExprKind::Scope(self.lower_block(block)),
            ast::ExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => ExprKind::If {
                condition: self.lower_expr(condition),
                then_branch: self.lower_block(then_branch),
                else_branch: else_branch.as_ref().map(|expr| self.lower_expr(expr)),
            },
            ast::ExprKind::Match { value, arms } => ExprKind::Match {
                value: self.lower_expr(value),
                arms: arms
                    .iter()
                    .flat_map(|arm| self.lower_match_arm(arm))
                    .collect(),
            },
            ast::ExprKind::Closure {
                is_move,
                params,
                body,
            } => ExprKind::Closure {
                is_move: *is_move,
                params: params
                    .iter()
                    .map(|param| {
                        let ty = param.ty.as_ref().map(|ty| self.lower_type_expr(ty));
                        self.module.alloc_local(Local {
                            name: param.name.clone(),
                            span: param.span,
                            ty,
                        })
                    })
                    .collect(),
                body: self.lower_expr(body),
            },
            ast::ExprKind::Call { callee, args } => ExprKind::Call {
                callee: self.lower_expr(callee),
                args: args.iter().map(|arg| self.lower_call_arg(arg)).collect(),
            },
            ast::ExprKind::Member {
                object,
                field,
                field_span,
            } => ExprKind::Member {
                object: self.lower_expr(object),
                field: field.clone(),
                field_span: *field_span,
            },
            ast::ExprKind::Bracket { target, items } => ExprKind::Bracket {
                target: self.lower_expr(target),
                items: items.iter().map(|item| self.lower_expr(item)).collect(),
            },
            ast::ExprKind::StructLiteral { path, fields } => ExprKind::StructLiteral {
                path: path.clone(),
                fields: fields
                    .iter()
                    .map(|field| {
                        let name_span = prefer_span(field.name_span, expr.span);
                        let value = match &field.value {
                            Some(value) => self.lower_expr(value),
                            None => self.lower_name_expr_shorthand(&field.name, name_span),
                        };

                        StructLiteralField {
                            name: field.name.clone(),
                            name_span,
                            value,
                            is_shorthand: field.value.is_none(),
                        }
                    })
                    .collect(),
            },
            ast::ExprKind::Binary { left, op, right } => ExprKind::Binary {
                left: self.lower_expr(left),
                op: *op,
                right: self.lower_expr(right),
            },
            ast::ExprKind::Unary { op, expr } => ExprKind::Unary {
                op: *op,
                expr: self.lower_expr(expr),
            },
            ast::ExprKind::Question(expr) => ExprKind::Question(self.lower_expr(expr)),
            ast::ExprKind::Cast { expr, ty } => ExprKind::Cast {
                expr: self.lower_expr(expr),
                ty: self.lower_type_expr(ty),
            },
            ast::ExprKind::SizeOf { ty, is_align } => ExprKind::SizeOf {
                ty: self.lower_type_expr(ty),
                is_align: *is_align,
            },
        };

        self.module.alloc_expr(Expr {
            span: expr.span,
            kind,
        })
    }

    /// 降低一个 match 分支。
    ///
    /// 编译策略：或模式在 HIR 降级阶段就展开成多个 HIR 分支（每个分支有自己的
    /// 作用域，源码 body 按分支各降级一次，运行时按书写顺序短路）。因此 MIR 及
    /// 之后的阶段只看到普通模式，不需要认识或模式；区间模式同理展开成「绑定 +
    /// 比较守卫」。展开前先检查各备选绑定的名字集合一致，不一致时记录一条诊断，
    /// 这样 body 在每个分支的作用域里都能解析出同名绑定。
    fn lower_match_arm(&mut self, arm: &ast::MatchArm) -> Vec<MatchArm> {
        if let ast::PatternKind::Or(alternatives) = &arm.pattern.kind {
            // 或模式的每个备选必须绑定同一组名字：这是 Rust 的规则，也是本实现
            // 能安全展开的前提。展开后各分支共享同一份 body，只要名字集合一致，
            // body 在每个分支中的作用域都能解析出同名绑定。
            if let Some(first) = alternatives.first() {
                let expected = collect_pattern_binding_names(first);
                if let Some(inconsistent) = alternatives
                    .iter()
                    .skip(1)
                    .find(|alternative| collect_pattern_binding_names(alternative) != expected)
                {
                    self.module.record_pattern_diagnostic(
                        inconsistent.span,
                        "or-pattern alternatives must bind the same names".to_owned(),
                    );
                }
            }
            return alternatives
                .iter()
                .map(|alternative| self.lower_single_match_arm(alternative, arm))
                .collect();
        }
        vec![self.lower_single_match_arm(&arm.pattern, arm)]
    }

    fn lower_single_match_arm(
        &mut self,
        pattern: &ast::Pattern,
        arm: &ast::MatchArm,
    ) -> MatchArm {
        let guard = arm.guard.as_ref().map(|expr| self.lower_expr(expr));
        let body = self.lower_expr(&arm.body);
        if let ast::PatternKind::Range { start, end } = &pattern.kind {
            return self.lower_range_match_arm(
                pattern.span,
                start.as_deref(),
                end.as_deref(),
                guard,
                body,
            );
        }
        MatchArm {
            pattern: self.lower_pattern(pattern),
            guard,
            body,
        }
    }

    /// 把分支顶层的区间模式改写成「绑定 + 比较守卫」。
    ///
    /// 编译策略：区间模式不进入 MIR 的 `PatternKind`，而是展开成 `绑定 + 比较`：
    /// `0..10 => body` 变成 `__range_v if __range_v >= 0 && __range_v < 10 => body`，
    /// 与用户手写的守卫合并（`&&` 串联）。这样绑定分派、移动/借用检查和守卫比较
    /// 的代码生成全部复用已有路径，MIR/codegen 不需要新增区间指令。
    /// 语义是半开区间 `[start, end)`：`0..10` 匹配 0..=9；`a..` 上界无穷，`..b` 下界无穷。
    fn lower_range_match_arm(
        &mut self,
        span: Span,
        start: Option<&str>,
        end: Option<&str>,
        guard: Option<crate::ExprId>,
        body: crate::ExprId,
    ) -> MatchArm {
        let name = format!("__range_{}", span.start);
        let pattern = self.lower_binding_local(&name, span);
        let mut condition: Option<crate::ExprId> = None;
        if let Some(start) = start {
            let check = self.lower_range_bound_expr(&name, ast::BinaryOp::GtEq, start, span);
            condition = Some(match condition {
                Some(previous) => {
                    self.lower_binary_expr(previous, ast::BinaryOp::AndAnd, check, span)
                }
                None => check,
            });
        }
        if let Some(end) = end {
            let check = self.lower_range_bound_expr(&name, ast::BinaryOp::Lt, end, span);
            condition = Some(match condition {
                Some(previous) => {
                    self.lower_binary_expr(previous, ast::BinaryOp::AndAnd, check, span)
                }
                None => check,
            });
        }
        // 语法保证区间至少有一端常量端点。
        let condition = condition.expect("range pattern has at least one bound");
        let guard = match guard {
            Some(user_guard) => {
                self.lower_binary_expr(condition, ast::BinaryOp::AndAnd, user_guard, span)
            }
            None => condition,
        };
        MatchArm {
            pattern,
            guard: Some(guard),
            body,
        }
    }

    /// 合成区间端点比较：`<绑定名> <op> <端点字面量>`。
    fn lower_range_bound_expr(
        &mut self,
        name: &str,
        op: ast::BinaryOp,
        bound: &str,
        span: Span,
    ) -> crate::ExprId {
        let left = self.module.alloc_expr(Expr {
            span,
            kind: ExprKind::Name(name.to_owned()),
        });
        let right = self.module.alloc_expr(Expr {
            span,
            kind: ExprKind::Integer(bound.to_owned()),
        });
        self.lower_binary_expr(left, op, right, span)
    }

    fn lower_binary_expr(
        &mut self,
        left: crate::ExprId,
        op: ast::BinaryOp,
        right: crate::ExprId,
        span: Span,
    ) -> crate::ExprId {
        self.module.alloc_expr(Expr {
            span,
            kind: ExprKind::Binary { left, op, right },
        })
    }

    fn lower_call_arg(&mut self, arg: &ast::CallArg) -> CallArg {
        match arg {
            ast::CallArg::Positional(expr) => CallArg::Positional(self.lower_expr(expr)),
            ast::CallArg::Named {
                name,
                name_span,
                value,
            } => CallArg::Named {
                name: name.clone(),
                name_span: *name_span,
                value: self.lower_expr(value),
            },
        }
    }
}

fn collect_const_lengths(ast: &ast::Module) -> HashMap<String, usize> {
    let mut lengths = HashMap::new();
    for item in &ast.items {
        if let ast::ItemKind::Const(global) = &item.kind
            && let ast::ExprKind::Integer(text) = &global.value.kind
            && let Some(len) = ast::parse_usize_literal(text)
        {
            lengths.insert(global.name.clone(), len);
        }
    }
    lengths
}

fn prefer_span(candidate: Span, fallback: Span) -> Span {
    if candidate.is_empty() {
        fallback
    } else {
        candidate
    }
}

/// 收集模式里出现的绑定名（或模式要求每个备选绑定同一组名字）。
fn collect_pattern_binding_names(pattern: &ast::Pattern) -> std::collections::BTreeSet<String> {
    let mut names = std::collections::BTreeSet::new();
    collect_pattern_binding_names_into(pattern, &mut names);
    names
}

fn collect_pattern_binding_names_into(
    pattern: &ast::Pattern,
    names: &mut std::collections::BTreeSet<String>,
) {
    match &pattern.kind {
        ast::PatternKind::Name(name) => {
            names.insert(name.clone());
        }
        ast::PatternKind::Or(alternatives)
        | ast::PatternKind::Tuple(alternatives)
        | ast::PatternKind::Array(alternatives) => {
            for alternative in alternatives {
                collect_pattern_binding_names_into(alternative, names);
            }
        }
        ast::PatternKind::TupleStruct { items, .. } => {
            for item in items {
                collect_pattern_binding_names_into(item, names);
            }
        }
        ast::PatternKind::Struct { fields, .. } => {
            for field in fields {
                match &field.pattern {
                    Some(field_pattern) => {
                        collect_pattern_binding_names_into(field_pattern, names);
                    }
                    // 简写 `Point { x }` 同时是字段和绑定。
                    None => {
                        names.insert(field.name.clone());
                    }
                }
            }
        }
        ast::PatternKind::Range { .. }
        | ast::PatternKind::Path(_)
        | ast::PatternKind::Integer(_)
        | ast::PatternKind::String(_)
        | ast::PatternKind::Bool(_)
        | ast::PatternKind::NoneLiteral
        | ast::PatternKind::Wildcard => {}
    }
}
