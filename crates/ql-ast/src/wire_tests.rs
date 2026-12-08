//! Round-trip and rejection tests for the AST QFW codec.
//!
//! These tests build the tree by hand: `ql-ast` cannot depend on `ql-parser`
//! even as a dev-dependency, because `ql-parser` already depends on `ql-ast`.

use super::*;
use crate::items::Item;

fn span(start: usize, end: usize) -> Span {
    Span::new(start, end)
}

fn text(value: &str) -> String {
    value.to_string()
}

fn path_of(segments: &[&str]) -> Path {
    let mut names = Vec::with_capacity(segments.len());
    let mut spans = Vec::with_capacity(segments.len());
    for (index, segment) in segments.iter().enumerate() {
        names.push(text(segment));
        spans.push(span(index, index + 1));
    }
    Path::with_spans(names, spans)
}

fn named(span: Span, name: &str) -> TypeExpr {
    TypeExpr::new(
        span,
        TypeExprKind::Named {
            path: path_of(&[name]),
            args: vec![],
        },
    )
}

fn expr(span: Span, kind: ExprKind) -> Expr {
    Expr::new(span, kind)
}

fn empty_block(span: Span) -> Block {
    Block {
        span,
        statements: vec![],
        tail: None,
    }
}

fn sample_module() -> Module {
    let mut module = Module {
        package: None,
        uses: vec![],
        items: vec![],
    };
    module.package = Some(PackageDecl {
        path: path_of(&["demo", "wire"]),
    });
    module.uses.push(UseDecl {
        prefix: path_of(&["core", "io"]),
        group: Some(vec![UseItem {
            name: text("print"),
            name_span: span(11, 16),
            alias: Some(text("p")),
            alias_span: Some(span(17, 18)),
        }]),
        alias: None,
        alias_span: None,
    });
    module.uses.push(UseDecl {
        prefix: path_of(&["std"]),
        group: None,
        alias: Some(text("s")),
        alias_span: Some(span(20, 21)),
    });

    module.items.push(Item::new(
        span(20, 200),
        ItemKind::Function(FunctionDecl {
            span: span(20, 200),
            visibility: Visibility::Public,
            is_async: true,
            is_unsafe: false,
            abi: Some(text("C")),
            generics: vec![GenericParam {
                name: text("T"),
                name_span: span(28, 29),
                bounds: vec![path_of(&["Any"])],
            }],
            name: text("helper"),
            name_span: span(30, 36),
            params: vec![
                Param::Regular {
                    name: text("value"),
                    name_span: span(37, 42),
                    ty: named(span(43, 46), "Int"),
                    is_borrow: true,
                    default: Some(Box::new(expr(
                        span(47, 48),
                        ExprKind::Integer(text("0")),
                    ))),
                },
                Param::Receiver {
                    kind: ReceiverKind::Shared,
                    span: span(49, 50),
                },
            ],
            return_type: Some(TypeExpr::new(
                span(51, 60),
                TypeExprKind::Pointer {
                    is_const: true,
                    inner: Box::new(TypeExpr::new(
                        span(52, 55),
                        TypeExprKind::Array {
                            element: Box::new(named(span(53, 54), "U8")),
                            len: text("16"),
                        },
                    )),
                },
            )),
            where_clause: vec![WherePredicate {
                target: named(span(61, 62), "T"),
                bounds: vec![path_of(&["Any"])],
            }],
            body: Some(Block {
                span: span(63, 200),
                statements: vec![
                    Stmt::new(
                        span(64, 120),
                        StmtKind::Let {
                            mutable: true,
                            pattern: Pattern::new(
                                span(65, 70),
                                PatternKind::Tuple(vec![
                                    Pattern::new(span(66, 67), PatternKind::Name(text("a"))),
                                    Pattern::new(
                                        span(68, 69),
                                        PatternKind::Or(vec![
                                            Pattern::new(span(68, 69), PatternKind::Wildcard),
                                            Pattern::new(
                                                span(68, 69),
                                                PatternKind::Range {
                                                    start: Some(text("1")),
                                                    end: None,
                                                },
                                            ),
                                        ]),
                                    ),
                                ]),
                            ),
                            ty: Some(named(span(71, 74), "Int")),
                            value: expr(
                                span(75, 100),
                                ExprKind::StructLiteral {
                                    path: path_of(&["Point"]),
                                    fields: vec![
                                        StructLiteralField {
                                            name: text("x"),
                                            name_span: span(76, 77),
                                            value: Some(expr(
                                                span(78, 80),
                                                ExprKind::Binary {
                                                    left: Box::new(expr(
                                                        span(78, 79),
                                                        ExprKind::Name(text("a")),
                                                    )),
                                                    op: BinaryOp::Add,
                                                    right: Box::new(expr(
                                                        span(79, 80),
                                                        ExprKind::Integer(text("1")),
                                                    )),
                                                },
                                            )),
                                        },
                                        StructLiteralField {
                                            name: text("y"),
                                            name_span: span(81, 82),
                                            value: None,
                                        },
                                    ],
                                },
                            ),
                        },
                    ),
                    Stmt::new(
                        span(121, 190),
                        StmtKind::Expr {
                            expr: expr(
                                span(122, 189),
                                ExprKind::Match {
                                    value: Box::new(expr(
                                        span(123, 124),
                                        ExprKind::Name(text("point")),
                                    )),
                                    arms: vec![MatchArm {
                                        pattern: Pattern::new(
                                            span(125, 130),
                                            PatternKind::TupleStruct {
                                                path: path_of(&["Shape", "Circle"]),
                                                items: vec![Pattern::new(
                                                    span(126, 129),
                                                    PatternKind::Name(text("radius")),
                                                )],
                                            },
                                        ),
                                        guard: Some(expr(
                                            span(131, 140),
                                            ExprKind::Call {
                                                callee: Box::new(expr(
                                                    span(132, 133),
                                                    ExprKind::Name(text("ok")),
                                                )),
                                                args: vec![
                                                    CallArg::Positional(expr(
                                                        span(134, 135),
                                                        ExprKind::String {
                                                            value: text("hi"),
                                                            is_format: true,
                                                        },
                                                    )),
                                                    CallArg::Named {
                                                        name: text("flag"),
                                                        name_span: span(136, 140),
                                                        value: expr(
                                                            span(137, 139),
                                                            ExprKind::Bool(false),
                                                        ),
                                                    },
                                                ],
                                            },
                                        )),
                                        body: expr(
                                            span(141, 150),
                                            ExprKind::Closure {
                                                is_move: true,
                                                params: vec![ClosureParam {
                                                    name: text("v"),
                                                    span: span(142, 143),
                                                    ty: Some(named(span(144, 147), "Int")),
                                                }],
                                                body: Box::new(expr(
                                                    span(148, 149),
                                                    ExprKind::RepeatArray {
                                                        value: Box::new(expr(
                                                            span(148, 149),
                                                            ExprKind::Bool(true),
                                                        )),
                                                        len: text("2"),
                                                        len_span: span(148, 149),
                                                    },
                                                )),
                                            },
                                        ),
                                    }],
                                },
                            ),
                            terminated: true,
                        },
                    ),
                ],
                tail: Some(Box::new(expr(
                    span(191, 199),
                    ExprKind::If {
                        condition: Box::new(expr(span(191, 192), ExprKind::NoneLiteral)),
                        then_branch: empty_block(span(193, 195)),
                        else_branch: Some(Box::new(expr(
                            span(196, 199),
                            ExprKind::SizeOf {
                                ty: named(span(197, 198), "Int"),
                                is_align: false,
                            },
                        ))),
                    },
                ))),
            }),
        }),
    ));

    module
        .items
        .push(Item::new(span(200, 240), ItemKind::Const(GlobalDecl {
            visibility: Visibility::Private,
            name: text("LIMIT"),
            name_span: span(206, 211),
            ty: named(span(213, 216), "Int"),
            value: expr(span(219, 220), ExprKind::Integer(text("4"))),
        })));
    module.items.push(Item::new(
        span(240, 300),
        ItemKind::Static(GlobalDecl {
            visibility: Visibility::Public,
            name: text("GLOBAL"),
            name_span: span(247, 253),
            ty: named(span(255, 258), "Int"),
            value: expr(span(261, 262), ExprKind::Integer(text("4"))),
        }),
    ));
    module.items.push(Item::new(
        span(300, 360),
        ItemKind::Struct(StructDecl {
            visibility: Visibility::Private,
            is_extern: true,
            is_data: false,
            name: text("Handle"),
            name_span: span(309, 315),
            generics: vec![GenericParam {
                name: text("U"),
                name_span: span(316, 317),
                bounds: vec![],
            }],
            fields: vec![FieldDecl {
                is_pub: false,
                name: text("raw"),
                name_span: span(326, 329),
                ty: named(span(331, 334), "Int"),
                default: Some(expr(span(333, 334), ExprKind::Integer(text("0")))),
            }],
        }),
    ));
    module.items.push(Item::new(
        span(360, 420),
        ItemKind::Enum(EnumDecl {
            visibility: Visibility::Public,
            is_extern: false,
            name: text("Shape"),
            name_span: span(369, 374),
            generics: vec![],
            variants: vec![
                EnumVariant {
                    name: text("Unit"),
                    name_span: span(380, 384),
                    fields: VariantFields::Unit,
                },
                EnumVariant {
                    name: text("Circle"),
                    name_span: span(390, 396),
                    fields: VariantFields::Tuple(vec![named(span(397, 400), "Int")]),
                },
                EnumVariant {
                    name: text("Rect"),
                    name_span: span(406, 410),
                    fields: VariantFields::Struct(vec![FieldDecl {
                        is_pub: true,
                        name: text("width"),
                        name_span: span(412, 417),
                        ty: named(span(419, 422), "Int"),
                        default: None,
                    }]),
                },
            ],
        }),
    ));
    module.items.push(Item::new(
        span(420, 470),
        ItemKind::Trait(TraitDecl {
            visibility: Visibility::Public,
            name: text("Describe"),
            name_span: span(428, 436),
            generics: vec![],
            methods: vec![FunctionDecl {
                span: span(437, 460),
                visibility: Visibility::Private,
                is_async: false,
                is_unsafe: false,
                abi: None,
                generics: vec![],
                name: text("describe"),
                name_span: span(438, 446),
                params: vec![],
                return_type: Some(named(span(450, 453), "Int")),
                where_clause: vec![],
                body: None,
            }],
        }),
    ));
    module.items.push(Item::new(
        span(470, 500),
        ItemKind::Impl(ImplBlock {
            generics: vec![],
            trait_ty: Some(named(span(472, 480), "Describe")),
            target: named(span(482, 489), "Handle"),
            where_clause: vec![],
            methods: vec![],
        }),
    ));
    module.items.push(Item::new(
        span(500, 530),
        ItemKind::Extend(ExtendBlock {
            generics: vec![],
            target: named(span(510, 517), "Handle"),
            where_clause: vec![],
            methods: vec![],
        }),
    ));
    module.items.push(Item::new(
        span(530, 560),
        ItemKind::TypeAlias(TypeAliasDecl {
            visibility: Visibility::Public,
            is_opaque: true,
            name: text("Count"),
            name_span: span(537, 542),
            generics: vec![],
            ty: named(span(545, 548), "Int"),
        }),
    ));
    module.items.push(Item::new(
        span(560, 600),
        ItemKind::ExternBlock(ExternBlock {
            visibility: Visibility::Private,
            abi: text("C"),
            functions: vec![],
        }),
    ));
    module
}

fn statement_kinds(block: &Block) -> Vec<StmtKind> {
    block
        .statements
        .iter()
        .map(|statement| statement.kind.clone())
        .collect()
}

#[test]
fn roundtrips_every_ast_variant() {
    let module = sample_module();
    let digest = sha256(b"hand built ast sample");
    let bytes = ast_qfw_encode(&module, digest);
    let decoded = ast_qfw_decode(&bytes).expect("well-formed QFW must decode");
    assert_eq!(decoded.source_sha256, digest);
    assert_eq!(decoded.module, module);
    assert_eq!(decoded.module.items.len(), 10);
    // `Path` equality ignores spans, so check that the spans survived too.
    assert_eq!(
        decoded.module.package.as_ref().unwrap().path.segment_spans,
        module.package.as_ref().unwrap().path.segment_spans
    );
    let reencoded = ast_qfw_encode(&decoded.module, decoded.source_sha256);
    assert_eq!(reencoded, bytes);
}

#[test]
fn encode_is_deterministic() {
    let module = sample_module();
    let first = ast_qfw_encode(&module, [3u8; 32]);
    let second = ast_qfw_encode(&module, [3u8; 32]);
    assert_eq!(first, second);
}

#[test]
fn decodes_statement_and_expression_payloads() {
    let module = sample_module();
    let bytes = ast_qfw_encode(&module, [0u8; 32]);
    let decoded = ast_qfw_decode(&bytes).unwrap();
    let function = match &decoded.module.items[0].kind {
        ItemKind::Function(function) => function,
        other => panic!("unexpected first item: {other:?}"),
    };
    let block = function.body.as_ref().unwrap();
    assert_eq!(statement_kinds(block).len(), 2);
}

#[test]
fn rejects_short_and_malformed_headers() {
    let module = sample_module();
    let bytes = ast_qfw_encode(&module, [0u8; 32]);
    for length in 0..QFW_HEADER_LEN {
        assert!(ast_qfw_decode(&bytes[..length]).is_err());
    }
    let mut wrong_magic = bytes.clone();
    wrong_magic[0] = b'X';
    assert!(ast_qfw_decode(&wrong_magic).is_err());
    let mut wrong_format = bytes.clone();
    wrong_format[5] = 9;
    assert!(ast_qfw_decode(&wrong_format).is_err());
    let mut wrong_stage = bytes.clone();
    wrong_stage[4] = STAGE_HIR;
    assert!(ast_qfw_decode(&wrong_stage).is_err());
    let mut trailing = bytes.clone();
    trailing.push(0);
    assert!(ast_qfw_decode(&trailing).is_err());
}

#[test]
fn rejects_truncated_payloads() {
    let module = sample_module();
    let bytes = ast_qfw_encode(&module, [0u8; 32]);
    for length in QFW_HEADER_LEN + 1..bytes.len() {
        assert!(
            ast_qfw_decode(&bytes[..length]).is_err(),
            "payload truncated to {length} bytes must be rejected"
        );
    }
}

#[test]
fn rejects_unknown_stage_version() {
    let module = sample_module();
    let mut bytes = ast_qfw_encode(&module, [0u8; 32]);
    bytes[QFW_HEADER_LEN] = 0x7F;
    bytes[QFW_HEADER_LEN + 1] = 0;
    assert!(ast_qfw_decode(&bytes).is_err());
}

#[test]
fn rejects_unknown_tags() {
    let module = sample_module();
    let bytes = ast_qfw_encode(&module, [0u8; 32]);
    let mut corrupted = bytes.clone();
    // Payload: u16 version, then the optional package tag (2 = some), then the
    // path segment count and segments; the first item tag sits after the two
    // uses. Simplest: corrupt the first item tag found by re-walking is
    // brittle, so corrupt a known tag position instead: the package tag.
    let package_tag = QFW_HEADER_LEN + 2;
    assert_eq!(corrupted[package_tag], 2);
    corrupted[package_tag] = 0xFF;
    assert!(ast_qfw_decode(&corrupted).is_err());
}
