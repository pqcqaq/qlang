use ql_ast::{
    EnumDecl, EnumVariant, ExtendBlock, ExternBlock, FieldDecl, FunctionDecl, GenericParam,
    GlobalDecl, ImplBlock, Item, ItemKind, Param, ReceiverKind, StructDecl, TraitDecl,
    TypeAliasDecl, TypeExpr, TypeExprKind, VariantFields, Visibility, WherePredicate,
};
use ql_lexer::TokenKind;

use super::Parser;
use crate::ParseError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FunctionBodyMode {
    Required,
    Optional,
    Forbidden,
}

impl Parser {
    pub(super) fn parse_item(&mut self) -> Option<Item> {
        let start = self.current_start();
        let visibility = if self.eat(TokenKind::Pub) {
            Visibility::Public
        } else {
            Visibility::Private
        };

        let (is_async, is_unsafe) = self.parse_item_modifiers();

        let kind = match self.current().kind {
            TokenKind::Fn => {
                let function_start = self.current_start();
                self.bump();
                self.parse_function_decl(
                    function_start,
                    visibility,
                    is_async,
                    is_unsafe,
                    None,
                    if self.is_interface_mode() {
                        FunctionBodyMode::Optional
                    } else {
                        FunctionBodyMode::Required
                    },
                )
                .ok()
                .map(ItemKind::Function)
            }
            TokenKind::Const => {
                self.bump();
                self.parse_global_decl(visibility).ok().map(ItemKind::Const)
            }
            TokenKind::Static => {
                self.bump();
                self.parse_global_decl(visibility)
                    .ok()
                    .map(ItemKind::Static)
            }
            TokenKind::Type => {
                self.bump();
                self.parse_type_alias(visibility, false)
                    .ok()
                    .map(ItemKind::TypeAlias)
            }
            TokenKind::Opaque => {
                self.bump();
                self.expect(TokenKind::Type, "expected `type` after `opaque`")
                    .ok()?;
                self.parse_type_alias(visibility, true)
                    .ok()
                    .map(ItemKind::TypeAlias)
            }
            TokenKind::Data => {
                self.bump();
                self.expect(
                    TokenKind::Struct,
                    "expected `struct` after `data` (`data` is a reserved keyword: `data struct` \
                     declares a copyable struct)",
                )
                .ok()?;
                self.parse_struct(visibility, true)
                    .ok()
                    .map(ItemKind::Struct)
            }
            TokenKind::Struct => {
                self.bump();
                self.parse_struct(visibility, false)
                    .ok()
                    .map(ItemKind::Struct)
            }
            TokenKind::Enum => {
                self.bump();
                self.parse_enum(visibility).ok().map(ItemKind::Enum)
            }
            TokenKind::Trait => {
                self.bump();
                self.parse_trait(visibility).ok().map(ItemKind::Trait)
            }
            TokenKind::Impl => {
                self.bump();
                self.parse_impl().ok().map(ItemKind::Impl)
            }
            TokenKind::Extend => {
                self.bump();
                self.parse_extend().ok().map(ItemKind::Extend)
            }
            TokenKind::Extern => {
                self.bump();
                // `extern struct Name { ... }` is a type the bridge copied out
                // of a dependency interface, not a C ABI declaration, so it
                // parses as a struct that only carries layout and visibility.
                // The `extern` keyword is spelled without an ABI string, which
                // is exactly what tells the two apart.
                if self.at(TokenKind::Struct) || self.at(TokenKind::Data) {
                    let is_data = self.eat(TokenKind::Data);
                    if !is_data {
                        self.bump();
                    }
                    self.parse_struct(visibility, is_data)
                        .ok()
                        .map(|mut struct_decl| {
                            struct_decl.is_extern = true;
                            ItemKind::Struct(struct_decl)
                        })
                } else if self.at(TokenKind::Enum) {
                    self.bump();
                    self.parse_enum(visibility).ok().map(|mut enum_decl| {
                        enum_decl.is_extern = true;
                        ItemKind::Enum(enum_decl)
                    })
                } else {
                    self.parse_extern_item(visibility, is_async, is_unsafe).ok()
                }
            }
            _ => {
                if is_async || is_unsafe {
                    self.error_here("expected `fn` after item modifier");
                } else if let Some(suggestion) = self.item_keyword_suggestion() {
                    let found = self.current().text.clone();
                    self.error_here(&format!(
                        "expected item declaration, found `{found}`: did you mean `{suggestion}`?"
                    ));
                } else {
                    self.error_here("expected item declaration");
                }
                None
            }
        }?;

        Some(Item::new(self.span_from(start), kind))
    }

    fn parse_item_modifiers(&mut self) -> (bool, bool) {
        let is_async = false;
        let mut is_unsafe = false;

        loop {
            if self.at(TokenKind::LegacyAsync) {
                let span = self.current().span;
                self.bump();
                self.error_at(
                    span,
                    "`async fn` was removed from the language: write `fn` and start work with `go f(args)`",
                );
                continue;
            }

            if !is_unsafe && self.eat(TokenKind::Unsafe) {
                is_unsafe = true;
                continue;
            }

            break;
        }

        (is_async, is_unsafe)
    }

    fn parse_global_decl(&mut self, visibility: Visibility) -> Result<GlobalDecl, ()> {
        let name = self.expect_ident_token("expected global name")?;
        self.expect(TokenKind::Colon, "expected `:` after global name")?;
        let ty = self.parse_type()?;
        let value = if self.eat(TokenKind::Eq) {
            self.parse_expr()?
        } else if self.is_interface_mode() {
            self.interface_placeholder_expr()
        } else {
            self.error_here("expected `=` after global type");
            return Err(());
        };
        self.eat(TokenKind::Semi);

        Ok(GlobalDecl {
            visibility,
            name: name.text,
            name_span: name.span,
            ty,
            value,
        })
    }

    fn parse_type_alias(
        &mut self,
        visibility: Visibility,
        is_opaque: bool,
    ) -> Result<TypeAliasDecl, ()> {
        let name = self.expect_ident_token("expected type alias name")?;
        let generics = self.parse_generic_params()?;
        self.expect(TokenKind::Eq, "expected `=` in type alias")?;
        let ty = self.parse_type()?;
        self.eat(TokenKind::Semi);

        Ok(TypeAliasDecl {
            visibility,
            is_opaque,
            name: name.text,
            name_span: name.span,
            generics,
            ty,
        })
    }

    fn parse_struct(&mut self, visibility: Visibility, is_data: bool) -> Result<StructDecl, ()> {
        let name = self.expect_ident_token("expected struct name")?;
        let generics = self.parse_generic_params()?;
        self.expect(TokenKind::LBrace, "expected `{` after struct name")?;
        let fields = self.parse_field_list(true)?;
        self.expect(TokenKind::RBrace, "expected `}` after struct fields")?;

        Ok(StructDecl {
            visibility,
            is_extern: false,
            is_data,
            name: name.text,
            name_span: name.span,
            generics,
            fields,
        })
    }

    fn parse_enum(&mut self, visibility: Visibility) -> Result<EnumDecl, ()> {
        let name = self.expect_ident_token("expected enum name")?;
        let generics = self.parse_generic_params()?;
        self.expect(TokenKind::LBrace, "expected `{` after enum name")?;
        let mut variants = Vec::new();
        while !self.at(TokenKind::RBrace) && !self.at(TokenKind::Eof) {
            let variant_name = self.expect_ident_token("expected enum variant name")?;
            let fields = if self.eat(TokenKind::LParen) {
                let mut types = Vec::new();
                while !self.at(TokenKind::RParen) && !self.at(TokenKind::Eof) {
                    types.push(self.parse_type()?);
                    if !self.eat(TokenKind::Comma) {
                        break;
                    }
                }
                self.expect(TokenKind::RParen, "expected `)` after enum tuple fields")?;
                VariantFields::Tuple(types)
            } else if self.eat(TokenKind::LBrace) {
                let fields = self.parse_field_list(true)?;
                self.expect(TokenKind::RBrace, "expected `}` after enum named fields")?;
                VariantFields::Struct(fields)
            } else {
                VariantFields::Unit
            };

            variants.push(EnumVariant {
                name: variant_name.text,
                name_span: variant_name.span,
                fields,
            });

            self.eat(TokenKind::Comma);
        }

        self.expect(TokenKind::RBrace, "expected `}` after enum body")?;
        Ok(EnumDecl {
            visibility,
            is_extern: false,
            name: name.text,
            name_span: name.span,
            generics,
            variants,
        })
    }

    fn parse_trait(&mut self, visibility: Visibility) -> Result<TraitDecl, ()> {
        let name = self.expect_ident_token("expected trait name")?;
        let generics = self.parse_generic_params()?;
        self.expect(TokenKind::LBrace, "expected `{` after trait name")?;
        let mut methods = Vec::new();

        while !self.at(TokenKind::RBrace) && !self.at(TokenKind::Eof) {
            let method_visibility = if self.eat(TokenKind::Pub) {
                Visibility::Public
            } else {
                Visibility::Private
            };
            let (is_async, is_unsafe) = self.parse_item_modifiers();
            let function_start = self.current_start();
            self.expect(TokenKind::Fn, "expected `fn` in trait body")?;
            methods.push(self.parse_function_decl(
                function_start,
                method_visibility,
                is_async,
                is_unsafe,
                None,
                FunctionBodyMode::Optional,
            )?);
            self.eat(TokenKind::Semi);
        }

        self.expect(TokenKind::RBrace, "expected `}` after trait body")?;
        Ok(TraitDecl {
            visibility,
            name: name.text,
            name_span: name.span,
            generics,
            methods,
        })
    }

    fn parse_impl(&mut self) -> Result<ImplBlock, ()> {
        let generics = self.parse_generic_params()?;
        let first = self.parse_type()?;
        let (trait_ty, target) = if self.eat(TokenKind::For) {
            let target = self.parse_type()?;
            (Some(first), target)
        } else {
            (None, first)
        };
        let where_clause = self.parse_where_clause()?;

        self.expect(TokenKind::LBrace, "expected `{` after impl header")?;
        let mut methods = Vec::new();

        while !self.at(TokenKind::RBrace) && !self.at(TokenKind::Eof) {
            let visibility = if self.eat(TokenKind::Pub) {
                Visibility::Public
            } else {
                Visibility::Private
            };
            let (is_async, is_unsafe) = self.parse_item_modifiers();
            let function_start = self.current_start();
            self.expect(TokenKind::Fn, "expected `fn` in impl block")?;
            methods.push(self.parse_function_decl(
                function_start,
                visibility,
                is_async,
                is_unsafe,
                None,
                if self.is_interface_mode() {
                    FunctionBodyMode::Optional
                } else {
                    FunctionBodyMode::Required
                },
            )?);
        }

        self.expect(TokenKind::RBrace, "expected `}` after impl block")?;
        Ok(ImplBlock {
            generics,
            trait_ty,
            target,
            where_clause,
            methods,
        })
    }

    fn parse_extend(&mut self) -> Result<ExtendBlock, ()> {
        // `extend [T; N] { .. }` names its generics implicitly through the
        // target, so a bracket that starts the target must not be consumed as a
        // generic parameter list. Both readings start with `[`, so the parameter
        // list is parsed speculatively and rolled back when it does not fit.
        let checkpoint = self.idx;
        let error_count = self.errors.len();
        let generics = match self.parse_generic_params() {
            Ok(generics) => generics,
            Err(()) => {
                self.idx = checkpoint;
                self.errors.truncate(error_count);
                Vec::new()
            }
        };
        let target = self.parse_type()?;
        let where_clause = self.parse_where_clause()?;
        self.expect(TokenKind::LBrace, "expected `{` after extend target")?;
        let mut methods = Vec::new();

        while !self.at(TokenKind::RBrace) && !self.at(TokenKind::Eof) {
            let visibility = if self.eat(TokenKind::Pub) {
                Visibility::Public
            } else {
                Visibility::Private
            };
            let (is_async, is_unsafe) = self.parse_item_modifiers();
            let function_start = self.current_start();
            self.expect(TokenKind::Fn, "expected `fn` in extend block")?;
            methods.push(self.parse_function_decl(
                function_start,
                visibility,
                is_async,
                is_unsafe,
                None,
                if self.is_interface_mode() {
                    FunctionBodyMode::Optional
                } else {
                    FunctionBodyMode::Required
                },
            )?);
        }

        self.expect(TokenKind::RBrace, "expected `}` after extend block")?;
        Ok(ExtendBlock {
            generics,
            target,
            where_clause,
            methods,
        })
    }

    fn parse_extern_item(
        &mut self,
        inherited_visibility: Visibility,
        is_async: bool,
        is_unsafe: bool,
    ) -> Result<ItemKind, ()> {
        if is_async {
            self.error_here("`extern` items cannot be `async`");
            return Err(());
        }

        let abi = self.expect_abi_string()?;
        if self.eat(TokenKind::LBrace) {
            let mut functions = Vec::new();
            while !self.at(TokenKind::RBrace) && !self.at(TokenKind::Eof) {
                let visibility = if self.eat(TokenKind::Pub) {
                    Visibility::Public
                } else {
                    Visibility::Private
                };
                let (_, fn_is_unsafe) = self.parse_item_modifiers();
                let function_start = self.current_start();
                self.expect(TokenKind::Fn, "expected `fn` in extern block")?;
                functions.push(self.parse_function_decl(
                    function_start,
                    visibility,
                    false,
                    is_unsafe || fn_is_unsafe,
                    Some(abi.clone()),
                    FunctionBodyMode::Forbidden,
                )?);
                self.eat(TokenKind::Semi);
            }
            self.expect(TokenKind::RBrace, "expected `}` after extern block")?;
            return Ok(ItemKind::ExternBlock(ExternBlock {
                visibility: inherited_visibility,
                abi,
                functions,
            }));
        }

        let visibility = if self.eat(TokenKind::Pub) {
            Visibility::Public
        } else {
            inherited_visibility
        };
        let (_, fn_is_unsafe) = self.parse_item_modifiers();
        let function_start = self.current_start();
        self.expect(TokenKind::Fn, "expected `fn` after extern ABI")?;
        let function = self.parse_function_decl(
            function_start,
            visibility,
            false,
            is_unsafe || fn_is_unsafe,
            Some(abi),
            FunctionBodyMode::Optional,
        )?;
        Ok(ItemKind::Function(function))
    }

    fn parse_function_decl(
        &mut self,
        start: usize,
        visibility: Visibility,
        is_async: bool,
        is_unsafe: bool,
        abi: Option<String>,
        body_mode: FunctionBodyMode,
    ) -> Result<FunctionDecl, ()> {
        let name = self.expect_ident_token("expected function name")?;
        let generics = self.parse_generic_params()?;
        self.expect(TokenKind::LParen, "expected `(` after function name")?;
        let params = self.parse_params()?;
        self.expect(TokenKind::RParen, "expected `)` after parameter list")?;
        let return_type = if self.eat(TokenKind::Arrow) {
            Some(self.parse_type()?)
        } else {
            None
        };
        let where_clause = self.parse_where_clause()?;
        let body = match body_mode {
            FunctionBodyMode::Required => Some(self.parse_block()?),
            FunctionBodyMode::Optional => {
                if self.at(TokenKind::LBrace) {
                    Some(self.parse_block()?)
                } else {
                    None
                }
            }
            FunctionBodyMode::Forbidden => None,
        };

        Ok(FunctionDecl {
            span: self.span_from(start),
            visibility,
            is_async,
            is_unsafe,
            abi,
            generics,
            name: name.text,
            name_span: name.span,
            params,
            return_type,
            where_clause,
            body,
        })
    }

    fn interface_placeholder_expr(&self) -> ql_ast::Expr {
        let span = self.current().span;
        ql_ast::Expr::new(
            span,
            ql_ast::ExprKind::Name("__ql_interface_placeholder".to_owned()),
        )
    }

    /// Whether the `&` at the cursor starts a receiver (`&self`) rather than a
    /// type or an expression: the word after it must be `self`.
    ///
    /// `mut` is a contextual word, not a keyword token, so `&mut self` is
    /// matched by text the same way `*mut T` is.
    fn reference_receiver_ahead(&self) -> bool {
        if self.nth_kind(1) == TokenKind::SelfKw {
            return true;
        }
        let is_mut_word = match self.tokens.get(self.idx + 1) {
            Some(token) => token.kind == TokenKind::Ident && token.text == "mut",
            None => false,
        };
        is_mut_word && self.nth_kind(2) == TokenKind::SelfKw
    }

    /// Eats the contextual `mut` word if it is at the cursor.
    fn eat_mut_word(&mut self) -> bool {
        if self.at(TokenKind::Ident) && self.current().text == "mut" {
            self.bump();
            true
        } else {
            false
        }
    }

    fn parse_params(&mut self) -> Result<Vec<Param>, ()> {
        let mut params = Vec::new();
        while !self.at(TokenKind::RParen) && !self.at(TokenKind::Eof) {
            if self.at(TokenKind::SelfKw)
                || (self.at(TokenKind::Var) && self.nth_kind(1) == TokenKind::SelfKw)
                || (self.at(TokenKind::MoveKw) && self.nth_kind(1) == TokenKind::SelfKw)
                || (self.at(TokenKind::Amp) && self.reference_receiver_ahead())
            {
                let start = self.current_start();
                let receiver = if self.eat(TokenKind::Var) {
                    self.expect(TokenKind::SelfKw, "expected `self` after `var`")?;
                    ReceiverKind::Mutable
                } else if self.eat(TokenKind::MoveKw) {
                    self.expect(TokenKind::SelfKw, "expected `self` after `move`")?;
                    ReceiverKind::Move
                } else if self.eat(TokenKind::Amp) {
                    let is_mut = self.eat_mut_word();
                    self.expect(TokenKind::SelfKw, "expected `self` after `&`")?;
                    if is_mut {
                        ReceiverKind::Exclusive
                    } else {
                        ReceiverKind::Shared
                    }
                } else {
                    self.expect(TokenKind::SelfKw, "expected `self`")?;
                    ReceiverKind::ReadOnly
                };
                params.push(Param::Receiver {
                    kind: receiver,
                    span: self.span_from(start),
                });
            } else {
                let name = self.expect_ident_token("expected parameter name")?;
                self.expect(TokenKind::Colon, "expected `:` after parameter name")?;
                let (ty, is_borrow) = self.parse_param_type()?;
                let default = if self.eat(TokenKind::Eq) {
                    Some(Box::new(self.parse_expr()?))
                } else {
                    None
                };
                params.push(Param::Regular {
                    name: name.text,
                    name_span: name.span,
                    ty,
                    is_borrow,
                    default,
                });
            }

            if !self.eat(TokenKind::Comma) {
                break;
            }
        }
        Ok(params)
    }

    /// Parse a regular parameter's type, accepting the read-only borrow
    /// spelling `x: &T`.
    ///
    /// The `&` is not a type constructor: there is no standalone `&T` type in
    /// the language (and therefore no reference locals, fields or returns), so
    /// the parameter parser strips it and reports it separately. Every other
    /// type position rejects `&` in [`Parser::parse_type_inner`].
    fn parse_param_type(&mut self) -> Result<(TypeExpr, bool), ()> {
        if !self.at(TokenKind::Amp) {
            return Ok((self.parse_type()?, false));
        }
        let amp_span = self.current().span;
        self.bump();
        let is_mut = self.eat_mut_word();
        if is_mut {
            self.error_at(
                amp_span,
                "mutable borrow types `&mut T` are not supported yet; use `&T` for a read-only borrow",
            );
        }
        // Parse the underlying type either way: recovery (and the type checker)
        // then work on a well-formed type instead of cascading over the rest of
        // the parameter list.
        let inner = self.parse_type()?;
        Ok((inner, !is_mut))
    }

    fn parse_field_list(&mut self, allow_default: bool) -> Result<Vec<FieldDecl>, ()> {
        let mut fields = Vec::new();
        while !self.at(TokenKind::RBrace) && !self.at(TokenKind::Eof) {
            // A field is part of the type's interface unless it says
            // otherwise: no marker publishes it, `pub` spells that out, and
            // `opaque` withholds it. Either marker may be written first.
            let mut is_opaque = self.eat(TokenKind::Opaque);
            if !is_opaque {
                let _ = self.eat(TokenKind::Pub);
                is_opaque = self.eat(TokenKind::Opaque);
            }
            let is_pub = !is_opaque;
            let name = self.expect_ident_token("expected field name")?;
            self.expect(TokenKind::Colon, "expected `:` after field name")?;
            let ty = self.parse_type()?;
            let default = if allow_default && self.eat(TokenKind::Eq) {
                Some(self.parse_expr()?)
            } else {
                None
            };
            fields.push(FieldDecl {
                is_pub,
                name: name.text,
                name_span: name.span,
                ty,
                default,
            });

            if !self.eat(TokenKind::Comma) {
                break;
            }
        }
        Ok(fields)
    }

    fn parse_generic_params(&mut self) -> Result<Vec<GenericParam>, ()> {
        if !self.eat(TokenKind::LBracket) {
            return Ok(Vec::new());
        }

        let mut params = Vec::new();
        while !self.at(TokenKind::RBracket) && !self.at(TokenKind::Eof) {
            let name = self.expect_ident_token("expected generic parameter name")?;
            let bounds = if self.eat(TokenKind::Colon) {
                self.parse_bound_list()?
            } else {
                Vec::new()
            };
            params.push(GenericParam {
                name: name.text,
                name_span: name.span,
                bounds,
            });
            if !self.eat(TokenKind::Comma) {
                break;
            }
        }

        self.expect(TokenKind::RBracket, "expected `]` after generic parameters")?;
        Ok(params)
    }

    fn parse_where_clause(&mut self) -> Result<Vec<WherePredicate>, ()> {
        if !self.eat(TokenKind::Where) {
            return Ok(Vec::new());
        }

        let mut predicates = Vec::new();
        while !self.at(TokenKind::LBrace)
            && !self.at(TokenKind::Semi)
            && !self.at(TokenKind::Eof)
            && !self.at(TokenKind::RParen)
        {
            let target = self.parse_type()?;
            self.expect(TokenKind::Colon, "expected `:` in where predicate")?;
            let bounds = self.parse_bound_list()?;
            predicates.push(WherePredicate { target, bounds });

            if !self.eat(TokenKind::Comma) {
                break;
            }
        }

        Ok(predicates)
    }

    fn parse_bound_list(&mut self) -> Result<Vec<ql_ast::Path>, ()> {
        let mut bounds = vec![self.parse_path()?];
        while self.eat(TokenKind::Plus) {
            bounds.push(self.parse_path()?);
        }
        Ok(bounds)
    }

    fn expect_abi_string(&mut self) -> Result<String, ()> {
        if self.at(TokenKind::String) {
            Ok(self.bump().text)
        } else {
            self.error_here("expected ABI string after `extern`");
            Err(())
        }
    }

    pub(super) fn parse_type(&mut self) -> Result<TypeExpr, ()> {
        self.enter_nesting("type")?;
        let result = self.parse_type_inner();
        self.exit_nesting();
        result
    }

    /// Parse one type; nesting is checked by [`Parser::parse_type`].
    fn parse_type_inner(&mut self) -> Result<TypeExpr, ()> {
        let start = self.current_start();
        if self.at(TokenKind::Amp) {
            // `&T` is only meaningful on a parameter, where
            // [`Parser::parse_param_type`] consumes it. Anywhere else a borrow
            // type would name a reference value the language cannot store,
            // pass back or return, so report it and keep the underlying type
            // for recovery.
            let amp_span = self.current().span;
            self.bump();
            let is_mut = self.eat_mut_word();
            if is_mut {
                self.error_at(
                    amp_span,
                    "mutable borrow types `&mut T` are not supported yet; use `&T` for a read-only borrow",
                );
            } else {
                self.error_at(
                    amp_span,
                    "borrow types `&T` are only allowed on function parameters",
                );
            }
            return self.parse_type();
        }
        if self.eat(TokenKind::Star) {
            // `mut` is a contextual word, not a keyword token, so match it by text.
            let is_const = if self.eat(TokenKind::Const) {
                true
            } else {
                if self.at(TokenKind::Ident) && self.current().text == "mut" {
                    self.bump();
                }
                false
            };
            let inner = self.parse_type()?;
            return Ok(TypeExpr::new(
                self.span_from(start),
                TypeExprKind::Pointer {
                    is_const,
                    inner: Box::new(inner),
                },
            ));
        }

        if self.eat(TokenKind::LBracket) {
            let element = self.parse_type()?;
            self.expect(TokenKind::Semi, "expected `;` after array element type")?;
            let len = if self.at(TokenKind::Int) || self.at(TokenKind::Ident) {
                self.bump()
            } else {
                self.error_here("expected array length literal or generic length after `;`");
                return Err(());
            };
            if len.kind == TokenKind::Int && ql_ast::parse_usize_literal(&len.text).is_none() {
                self.errors.push(ParseError {
                    message: "array length literal must fit in `usize`".into(),
                    span: len.span,
                });
                return Err(());
            }
            self.expect(TokenKind::RBracket, "expected `]` after array type")?;

            return Ok(TypeExpr::new(
                self.span_from(start),
                TypeExprKind::Array {
                    element: Box::new(element),
                    len: len.text,
                },
            ));
        }

        if self.eat(TokenKind::LParen) {
            let mut inner = Vec::new();
            let mut saw_comma = false;
            while !self.at(TokenKind::RParen) && !self.at(TokenKind::Eof) {
                inner.push(self.parse_type()?);
                if self.eat(TokenKind::Comma) {
                    saw_comma = true;
                } else {
                    break;
                }
            }
            self.expect(TokenKind::RParen, "expected `)` after type list")?;

            if self.eat(TokenKind::Arrow) {
                let ret = self.parse_type()?;
                return Ok(TypeExpr::new(
                    self.span_from(start),
                    TypeExprKind::Callable {
                        params: inner,
                        ret: Box::new(ret),
                    },
                ));
            }

            if inner.len() == 1 && !saw_comma {
                return Ok(inner.into_iter().next().unwrap());
            }

            return Ok(TypeExpr::new(
                self.span_from(start),
                TypeExprKind::Tuple(inner),
            ));
        }

        let path = self.parse_path()?;
        let args = if self.eat(TokenKind::LBracket) {
            let mut args = Vec::new();
            while !self.at(TokenKind::RBracket) && !self.at(TokenKind::Eof) {
                args.push(self.parse_type()?);
                if !self.eat(TokenKind::Comma) {
                    break;
                }
            }
            self.expect(TokenKind::RBracket, "expected `]` after generic arguments")?;
            args
        } else {
            Vec::new()
        };

        Ok(TypeExpr::new(
            self.span_from(start),
            TypeExprKind::Named { path, args },
        ))
    }

    /// Closest item-start keyword when a top-level word looks like a typo of
    /// one; used to turn "expected item declaration" into a suggestion.
    fn item_keyword_suggestion(&self) -> Option<&'static str> {
        if self.current().kind != TokenKind::Ident {
            return None;
        }
        const ITEM_KEYWORDS: &[&str] = &[
            "fn", "const", "static", "type", "opaque", "struct", "data", "enum", "trait", "impl",
            "extend", "extern", "pub", "unsafe",
        ];
        let word = self.current().text.as_str();
        ITEM_KEYWORDS
            .iter()
            .copied()
            .map(|keyword| (edit_distance(word, keyword), keyword))
            .filter(|(distance, keyword)| *distance > 0 && *distance <= typo_budget(keyword))
            .min_by_key(|(distance, _)| *distance)
            .map(|(_, keyword)| keyword)
    }
}

/// How many edits a keyword of this length may be away from a typed word before
/// suggesting it stops being plausible.
fn typo_budget(keyword: &str) -> usize {
    if keyword.chars().count() <= 3 {
        1
    } else {
        2
    }
}

/// Plain Levenshtein distance over chars; inputs are keywords and single words,
/// so the quadratic table stays tiny.
fn edit_distance(left: &str, right: &str) -> usize {
    let left: Vec<char> = left.chars().collect();
    let right: Vec<char> = right.chars().collect();
    let mut previous: Vec<usize> = (0..=right.len()).collect();
    let mut current = vec![0usize; right.len() + 1];

    for (row, left_char) in left.iter().enumerate() {
        current[0] = row + 1;
        for (column, right_char) in right.iter().enumerate() {
            let substitution = previous[column] + usize::from(left_char != right_char);
            current[column + 1] = (previous[column + 1] + 1)
                .min(current[column] + 1)
                .min(substitution);
        }
        std::mem::swap(&mut previous, &mut current);
    }

    previous[right.len()]
}
