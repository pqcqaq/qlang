//! `QLFE 1` dump implementation.
//!
//! Determinism rules for every record below:
//!
//! - output is pure ASCII with LF line endings and exactly one trailing LF;
//! - no `HashMap` iteration order, no timestamps, no absolute paths;
//! - child records are emitted in the explicit order fixed by the walkers here;
//! - every record ends up on exactly one line (values are escaped).

use ql_ast as ast;
use ql_hir as hir;
use ql_lexer as lexer;
use ql_parser;
use ql_span::{LineIndex, Span};

/// One dump stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Tokens,
    Span,
    Ast,
    Hir,
    HirSchema,
    TokenKinds,
    Wire,
}

impl Stage {
    /// Parse a `--stage` value.
    pub fn parse(value: &str) -> Option<Stage> {
        match value {
            "tokens" => Some(Stage::Tokens),
            "span" => Some(Stage::Span),
            "ast" => Some(Stage::Ast),
            "hir" => Some(Stage::Hir),
            "hir-schema" => Some(Stage::HirSchema),
            "token-kinds" => Some(Stage::TokenKinds),
            "wire" => Some(Stage::Wire),
            _ => None,
        }
    }

    /// Stable stage name used in `META` and output file names.
    pub fn name(self) -> &'static str {
        match self {
            Stage::Tokens => "tokens",
            Stage::Span => "span",
            Stage::Ast => "ast",
            Stage::Hir => "hir",
            Stage::HirSchema => "hir-schema",
            Stage::TokenKinds => "token-kinds",
            Stage::Wire => "wire",
        }
    }

    /// Static stages do not read source files.
    pub fn is_static(self) -> bool {
        matches!(self, Stage::HirSchema | Stage::TokenKinds)
    }
}

/// How a source file is read: surface `.ql` source or `.qi` interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Source,
    Interface,
}

impl Mode {
    /// Stable mode name used in `META`.
    pub fn name(self) -> &'static str {
        match self {
            Mode::Source => "source",
            Mode::Interface => "interface",
        }
    }
}

/// One rendered file.
pub struct FileDump {
    /// Complete `QLFE 1` text, ASCII only, LF line endings.
    pub text: String,
}

/// Which QFW frame(s) an oracle wire dump contains.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WireStage {
    /// The full reference blob: one AST frame followed by one HIR frame.
    Both,
    /// Only the AST frame, byte-identical to `qlf --stage ast --emit wire`.
    Ast,
    /// Only the HIR frame, byte-identical to `qlf --stage hir --emit wire`.
    Hir,
}

impl WireStage {
    /// Parse the `--wire-stage` value.
    pub fn parse(text: &str) -> Option<WireStage> {
        match text {
            "both" => Some(WireStage::Both),
            "ast" => Some(WireStage::Ast),
            "hir" => Some(WireStage::Hir),
            _ => None,
        }
    }

    /// Stable name used in diagnostics and help text.
    pub fn name(self) -> &'static str {
        match self {
            WireStage::Both => "both",
            WireStage::Ast => "ast",
            WireStage::Hir => "hir",
        }
    }
}

/// Encode one input as the binary `QFW 1` wire reference.
///
/// The result is the reference encoding of the two frontend stages the self-hosted
/// frontend must produce: one AST frame followed by one HIR frame. Each frame is
/// `QFW1`, a stage byte, a little-endian format version, the source SHA-256, a
/// little-endian payload length and the payload.
pub fn wire_bytes(source: &str, bytes: &[u8], interface: bool) -> Result<Vec<u8>, String> {
    wire_bytes_for(source, bytes, interface, WireStage::Both)
}

/// Encode one input as one selected QFW frame, or as the full `Both` blob.
///
/// `Ast`/`Hir` emit exactly the bytes `qlf --emit wire` writes for that stage,
/// which is what the self-hosted frontend is compared against.
pub fn wire_bytes_for(
    source: &str,
    bytes: &[u8],
    interface: bool,
    stage: WireStage,
) -> Result<Vec<u8>, String> {
    let (_, lex_errors) = lexer::lex(source);
    if let Some(first) = lex_errors.first() {
        return Err(format!(
            "lex error at {}..{}: {}",
            first.span.start, first.span.end, first.message
        ));
    }

    let parsed = if interface {
        ql_parser::parse_interface_source(source)
    } else {
        ql_parser::parse_source(source)
    };
    let module = match parsed {
        Ok(module) => module,
        Err(errors) => {
            return Err(match errors.first() {
                Some(first) => format!(
                    "parse error at {}..{}: {}",
                    first.span.start, first.span.end, first.message
                ),
                None => "parse error".to_string(),
            });
        }
    };

    let digest = sha256_digest(bytes);
    let mut wire = match stage {
        WireStage::Both | WireStage::Ast => ast::wire::ast_qfw_encode(&module, digest),
        WireStage::Hir => Vec::new(),
    };
    if stage != WireStage::Ast {
        let lowered = hir::lower_module(&module);
        wire.extend_from_slice(&hir::wire::hir_qfw_encode(&lowered, digest));
    }
    Ok(wire)
}

/// Render `source` as a `QLFE 1` dump for `stage`.
///
/// `bytes` is the raw file content and is only used for the `META` digest.
pub fn dump_file(
    relative: &str,
    source: &str,
    bytes: &[u8],
    interface: bool,
    stage: Stage,
) -> FileDump {
    let mode = if interface {
        Mode::Interface
    } else {
        Mode::Source
    };

    let mut dump = Dump::new(source);
    match stage {
        Stage::Tokens => dump.tokens_stage(source),
        Stage::Span => dump.span_stage(source),
        Stage::Ast => dump.ast_stage(source, interface),
        Stage::Hir => dump.hir_stage(source, interface),
        Stage::Wire => panic!("wire stage is emitted as a binary QFW frame"),
        Stage::HirSchema | Stage::TokenKinds => {
            panic!("static stage `{}` must be produced by dump_static", stage.name())
        }
    }

    let counts = format!(
        "lines={} tokens={} trivia={} errors={} nodes={}",
        dump.lines(),
        dump.tokens,
        dump.trivia,
        dump.errors,
        dump.nodes
    );

    let mut text = String::with_capacity(dump.records.len() + 256);
    text.push_str("FILE \"");
    text.push_str(&esc(relative));
    text.push_str("\"\nMETA sha256=\"");
    text.push_str(&sha256_hex(bytes));
    text.push_str("\" mode=\"");
    text.push_str(mode.name());
    text.push_str("\" stage=\"");
    text.push_str(stage.name());
    text.push_str("\" counts=\"");
    text.push_str(&counts);
    text.push_str("\"\n");
    text.push_str(&dump.records);
    text.push_str("END\n");

    FileDump { text }
}

/// Render a stage that does not depend on an input file.
pub fn dump_static(stage: Stage) -> String {
    match stage {
        Stage::HirSchema => {
            let mut text = String::with_capacity(HIR_SCHEMA.len() + 8);
            text.push_str(HIR_SCHEMA);
            text.push_str("END\n");
            text
        }
        Stage::TokenKinds => {
            let mut text = String::with_capacity(ALL_TOKEN_KINDS.len() * 40 + 8);
            for (index, kind) in ALL_TOKEN_KINDS.iter().enumerate() {
                text.push_str("TOKENKIND idx=");
                text.push_str(&index.to_string());
                text.push_str(" name=\"");
                text.push_str(&format!("{:?}", kind));
                text.push_str("\"\n");
            }
            text.push_str("END\n");
            text
        }
        Stage::Tokens | Stage::Span | Stage::Ast | Stage::Hir | Stage::Wire => {
            panic!("stage `{}` is not static", stage.name())
        }
    }
}

/// Mutable dump accumulator.
struct Dump {
    records: String,
    nodes: usize,
    tokens: usize,
    trivia: usize,
    errors: usize,
    newlines: usize,
    line_index: LineIndex,
}

impl Dump {
    fn new(source: &str) -> Dump {
        Dump {
            records: String::with_capacity(source.len() * 2),
            nodes: 0,
            tokens: 0,
            trivia: 0,
            errors: 0,
            newlines: source.as_bytes().iter().filter(|byte| **byte == b'\n').count(),
            line_index: LineIndex::new(source),
        }
    }

    fn lines(&self) -> usize {
        self.newlines + 1
    }

    fn record(&mut self, line: String) {
        self.records.push_str(&line);
        self.records.push('\n');
    }

    fn span_text(&self, span: Span) -> String {
        let start = self.line_index.line_col(span.start);
        let end = self.line_index.line_col(span.end);
        format!("{}:{}-{}:{}", start.line, start.column, end.line, end.column)
    }

    fn attr_span(&self, key: &str, span: Span) -> String {
        format!(" {}=\"{}\"", key, self.span_text(span))
    }

    fn attr_opt_span(&self, key: &str, span: Option<Span>) -> String {
        match span {
            Some(span) => self.attr_span(key, span),
            None => format!(" {}=\"\"", key),
        }
    }

    fn node(&mut self, path: &str, kind: &str, span: Span, extras: &str) {
        self.nodes += 1;
        let span_text = self.span_text(span);
        let line = format!(
            "NODE path=\"{}\" kind=\"{}\" span=\"{}\" bytes=\"{}-{}\"{}",
            esc(path),
            esc(kind),
            span_text,
            span.start,
            span.end,
            extras
        );
        self.record(line);
    }

    fn leaf(&mut self, path: &str, kind: &str, span: Span) {
        self.node(path, kind, span, "");
    }

    fn diag(&mut self, index: usize, prefix: &str, span: Span, message: &str) {
        self.errors += 1;
        let span_text = self.span_text(span);
        let line = format!(
            "DIAG idx={} code=\"{}-{}\" span=\"{}\" msg=\"{}\"",
            index,
            prefix,
            index + 1,
            span_text,
            esc(message)
        );
        self.record(line);
    }

    // ---------------------------------------------------------------- stages

    fn tokens_stage(&mut self, source: &str) {
        let output = lexer::lex_with_trivia(source);
        let mut trivia_index = 0usize;
        let mut token_index = 0usize;

        loop {
            let take_trivia = match (output.trivia.get(trivia_index), output.tokens.get(token_index)) {
                (Some(comment), Some(token)) => comment.span.start <= token.span.start,
                (Some(_), None) => true,
                (None, Some(_)) => false,
                (None, None) => break,
            };

            if take_trivia {
                let comment = &output.trivia[trivia_index];
                let kind = if comment.is_block { "block" } else { "line" };
                let span_text = self.span_text(comment.span);
                let line = format!(
                    "TRIV kind=\"{}\" text=\"{}\" span=\"{}\"",
                    kind,
                    esc(&comment.text),
                    span_text
                );
                self.trivia += 1;
                self.record(line);
                trivia_index += 1;
            } else {
                let token = &output.tokens[token_index];
                let eof = if token.kind == lexer::TokenKind::Eof {
                    " eof=\"1\""
                } else {
                    ""
                };
                let span_text = self.span_text(token.span);
                let line = format!(
                    "TOK idx={} kind=\"{:?}\" text=\"{}\" span=\"{}\"{}",
                    token_index,
                    token.kind,
                    esc(&token.text),
                    span_text,
                    eof
                );
                self.tokens += 1;
                self.record(line);
                token_index += 1;
            }
        }

        for (index, error) in output.errors.iter().enumerate() {
            self.diag(index, "E-LEX", error.span, &error.message);
        }
    }

    fn span_stage(&mut self, source: &str) {
        let mut starts: Vec<usize> = vec![0];
        for (index, byte) in source.as_bytes().iter().enumerate() {
            if *byte == b'\n' {
                starts.push(index + 1);
            }
        }
        for (index, start) in starts.iter().enumerate() {
            let line = format!("LINE idx={} start={}", index, start);
            self.record(line);
        }
    }

    fn ast_stage(&mut self, source: &str, interface: bool) {
        let module = match self.parse_module(source, interface) {
            Some(module) => module,
            None => return,
        };
        self.ast_module(&module);
    }

    fn hir_stage(&mut self, source: &str, interface: bool) {
        let module = match self.parse_module(source, interface) {
            Some(module) => module,
            None => return,
        };
        let lowered = hir::lower_module(&module);
        self.hir_module(&lowered);
        for (index, diagnostic) in lowered.pattern_diagnostics.iter().enumerate() {
            self.diag(index, "E-LOWER", diagnostic.span, &diagnostic.message);
        }
    }

    fn parse_module(&mut self, source: &str, interface: bool) -> Option<ast::Module> {
        let (_, lex_errors) = lexer::lex(source);
        if !lex_errors.is_empty() {
            for (index, error) in lex_errors.iter().enumerate() {
                self.diag(index, "E-LEX", error.span, &error.message);
            }
            return None;
        }

        let parsed = if interface {
            ql_parser::parse_interface_source(source)
        } else {
            ql_parser::parse_source(source)
        };
        match parsed {
            Ok(module) => Some(module),
            Err(errors) => {
                for (index, error) in errors.iter().enumerate() {
                    self.diag(index, "E-PARSE", error.span, &error.message);
                }
                None
            }
        }
    }

    // ------------------------------------------------------------- AST walk

    fn ast_module(&mut self, module: &ast::Module) {
        if let Some(package) = &module.package {
            self.ast_package("package", package);
        }
        for (index, use_decl) in module.uses.iter().enumerate() {
            let path = format!("use.{}", index);
            self.ast_use(&path, use_decl);
        }
        for (index, item) in module.items.iter().enumerate() {
            let path = format!("item.{}", index);
            self.ast_item(&path, item);
        }
    }

    fn ast_package(&mut self, path: &str, package: &ast::PackageDecl) {
        let span = path_span(&package.path);
        self.leaf(path, "Package", span);
        let child = format!("{}.path", path);
        self.ast_path(&child, &package.path);
    }

    fn ast_use(&mut self, path: &str, use_decl: &ast::UseDecl) {
        let span = path_span(&use_decl.prefix);
        let group_length = use_decl.group.as_ref().map(|group| group.len()).unwrap_or(0);
        let extras = format!(
            "{}{}{}{}",
            attr_opt_str("alias", use_decl.alias.as_deref()),
            self.attr_opt_span("alias_span", use_decl.alias_span),
            attr_num("group", group_length),
            attr_num("prefix_segments", use_decl.prefix.segments.len())
        );
        self.node(path, "Use", span, &extras);

        let child = format!("{}.prefix", path);
        self.ast_path(&child, &use_decl.prefix);

        if let Some(group) = &use_decl.group {
            for (index, item) in group.iter().enumerate() {
                let child = format!("{}.group.{}", path, index);
                let extras = format!(
                    "{}{}{}{}",
                    attr_str("name", &item.name),
                    self.attr_span("name_span", item.name_span),
                    attr_opt_str("alias", item.alias.as_deref()),
                    self.attr_opt_span("alias_span", item.alias_span)
                );
                self.node(&child, "UseItem", item.name_span, &extras);
            }
        }
    }

    fn ast_path(&mut self, path: &str, value: &ast::Path) {
        let span = path_span(value);
        let extras = attr_num("segments", value.segments.len());
        self.node(path, "Path", span, &extras);
        for (index, segment) in value.segments.iter().enumerate() {
            let child = format!("{}.segment.{}", path, index);
            let segment_span = value.segment_span(index);
            let extras = format!(
                "{}{}",
                attr_str("text", segment),
                attr_bool("has_span", segment_span.is_some())
            );
            self.node(&child, "PathSegment", segment_span.unwrap_or_default(), &extras);
        }
    }

    fn ast_item(&mut self, path: &str, item: &ast::Item) {
        match &item.kind {
            ast::ItemKind::Function(function) => {
                self.ast_function(path, item.span, function);
            }
            ast::ItemKind::Const(global) => {
                self.ast_global(path, "Const", item.span, global);
            }
            ast::ItemKind::Static(global) => {
                self.ast_global(path, "Static", item.span, global);
            }
            ast::ItemKind::Struct(decl) => {
                self.ast_struct(path, item.span, decl);
            }
            ast::ItemKind::Enum(decl) => {
                self.ast_enum(path, item.span, decl);
            }
            ast::ItemKind::Trait(decl) => {
                self.ast_trait(path, item.span, decl);
            }
            ast::ItemKind::Impl(block) => {
                self.ast_impl(path, item.span, block);
            }
            ast::ItemKind::Extend(block) => {
                self.ast_extend(path, item.span, block);
            }
            ast::ItemKind::TypeAlias(decl) => {
                self.ast_type_alias(path, item.span, decl);
            }
            ast::ItemKind::ExternBlock(block) => {
                self.ast_extern_block(path, item.span, block);
            }
        }
    }

    fn ast_function(&mut self, path: &str, span: Span, function: &ast::FunctionDecl) {
        let extras = format!(
            "{}{}{}{}{}{}{}",
            attr_str("vis", vis_name(&function.visibility)),
            attr_bool("is_async", function.is_async),
            attr_bool("is_unsafe", function.is_unsafe),
            attr_opt_str("abi", function.abi.as_deref()),
            attr_str("name", &function.name),
            self.attr_span("name_span", function.name_span),
            attr_num("generics", function.generics.len())
        );
        self.node(path, "Function", span, &extras);

        for (index, generic) in function.generics.iter().enumerate() {
            let child = format!("{}.generic.{}", path, index);
            self.ast_generic(&child, generic);
        }
        for (index, param) in function.params.iter().enumerate() {
            let child = format!("{}.param.{}", path, index);
            self.ast_param(&child, param);
        }
        if let Some(return_type) = &function.return_type {
            let child = format!("{}.ret", path);
            self.ast_type(&child, return_type);
        }
        for (index, predicate) in function.where_clause.iter().enumerate() {
            let child = format!("{}.where.{}", path, index);
            self.ast_where(&child, predicate);
        }
        if let Some(body) = &function.body {
            let child = format!("{}.body", path);
            self.ast_block(&child, body);
        }
    }

    fn ast_param(&mut self, path: &str, param: &ast::Param) {
        match param {
            ast::Param::Regular {
                name,
                name_span,
                is_borrow,
                ty,
                default,
                ..
            } => {
                let extras = format!(
                    "{}{}{}",
                    attr_str("name", name),
                    self.attr_span("name_span", *name_span),
                    if *is_borrow {
                        attr_bool("is_borrow", true)
                    } else {
                        String::new()
                    }
                );
                self.node(path, "ParamRegular", *name_span, &extras);
                let child = format!("{}.ty", path);
                self.ast_type(&child, ty);
                if let Some(default) = default {
                    let child = format!("{}.default", path);
                    self.ast_expr(&child, default.as_ref());
                }
            }
            ast::Param::Receiver { kind, span } => {
                let extras = attr_str("receiver", receiver_name(*kind));
                self.node(path, "ParamReceiver", *span, &extras);
            }
        }
    }

    fn ast_generic(&mut self, path: &str, generic: &ast::GenericParam) {
        let extras = format!(
            "{}{}",
            attr_str("name", &generic.name),
            self.attr_span("name_span", generic.name_span)
        );
        self.node(path, "GenericParam", generic.name_span, &extras);
        for (index, bound) in generic.bounds.iter().enumerate() {
            let child = format!("{}.bound.{}", path, index);
            self.ast_path(&child, bound);
        }
    }

    fn ast_where(&mut self, path: &str, predicate: &ast::WherePredicate) {
        self.leaf(path, "WherePredicate", predicate.target.span);
        let child = format!("{}.target", path);
        self.ast_type(&child, &predicate.target);
        for (index, bound) in predicate.bounds.iter().enumerate() {
            let child = format!("{}.bound.{}", path, index);
            self.ast_path(&child, bound);
        }
    }

    fn ast_global(&mut self, path: &str, kind: &str, span: Span, global: &ast::GlobalDecl) {
        let extras = format!(
            "{}{}{}",
            attr_str("vis", vis_name(&global.visibility)),
            attr_str("name", &global.name),
            self.attr_span("name_span", global.name_span)
        );
        self.node(path, kind, span, &extras);
        let child = format!("{}.ty", path);
        self.ast_type(&child, &global.ty);
        let child = format!("{}.value", path);
        self.ast_expr(&child, &global.value);
    }

    fn ast_struct(&mut self, path: &str, span: Span, decl: &ast::StructDecl) {
        let extras = format!(
            "{}{}{}{}{}{}",
            attr_str("vis", vis_name(&decl.visibility)),
            attr_bool("is_extern", decl.is_extern),
            attr_bool("is_data", decl.is_data),
            attr_str("name", &decl.name),
            self.attr_span("name_span", decl.name_span),
            attr_num("fields", decl.fields.len())
        );
        self.node(path, "Struct", span, &extras);
        for (index, generic) in decl.generics.iter().enumerate() {
            let child = format!("{}.generic.{}", path, index);
            self.ast_generic(&child, generic);
        }
        for (index, field) in decl.fields.iter().enumerate() {
            let child = format!("{}.field.{}", path, index);
            self.ast_field(&child, field);
        }
    }

    fn ast_field(&mut self, path: &str, field: &ast::FieldDecl) {
        let extras = format!(
            "{}{}{}",
            attr_bool("is_pub", field.is_pub),
            attr_str("name", &field.name),
            self.attr_span("name_span", field.name_span)
        );
        self.node(path, "Field", field.name_span, &extras);
        let child = format!("{}.ty", path);
        self.ast_type(&child, &field.ty);
        if let Some(default) = &field.default {
            let child = format!("{}.default", path);
            self.ast_expr(&child, default);
        }
    }

    fn ast_enum(&mut self, path: &str, span: Span, decl: &ast::EnumDecl) {
        let extras = format!(
            "{}{}{}{}{}",
            attr_str("vis", vis_name(&decl.visibility)),
            attr_bool("is_extern", decl.is_extern),
            attr_str("name", &decl.name),
            self.attr_span("name_span", decl.name_span),
            attr_num("variants", decl.variants.len())
        );
        self.node(path, "Enum", span, &extras);
        for (index, generic) in decl.generics.iter().enumerate() {
            let child = format!("{}.generic.{}", path, index);
            self.ast_generic(&child, generic);
        }
        for (index, variant) in decl.variants.iter().enumerate() {
            let child = format!("{}.variant.{}", path, index);
            self.ast_variant(&child, variant);
        }
    }

    fn ast_variant(&mut self, path: &str, variant: &ast::EnumVariant) {
        let fields = match &variant.fields {
            ast::VariantFields::Unit => "unit",
            ast::VariantFields::Tuple(_) => "tuple",
            ast::VariantFields::Struct(_) => "struct",
        };
        let extras = format!(
            "{}{}{}",
            attr_str("name", &variant.name),
            self.attr_span("name_span", variant.name_span),
            attr_str("fields", fields)
        );
        self.node(path, "EnumVariant", variant.name_span, &extras);
        match &variant.fields {
            ast::VariantFields::Unit => {}
            ast::VariantFields::Tuple(types) => {
                for (index, ty) in types.iter().enumerate() {
                    let child = format!("{}.tuple.{}", path, index);
                    self.ast_type(&child, ty);
                }
            }
            ast::VariantFields::Struct(fields) => {
                for (index, field) in fields.iter().enumerate() {
                    let child = format!("{}.field.{}", path, index);
                    self.ast_field(&child, field);
                }
            }
        }
    }

    fn ast_trait(&mut self, path: &str, span: Span, decl: &ast::TraitDecl) {
        let extras = format!(
            "{}{}{}{}",
            attr_str("vis", vis_name(&decl.visibility)),
            attr_str("name", &decl.name),
            self.attr_span("name_span", decl.name_span),
            attr_num("methods", decl.methods.len())
        );
        self.node(path, "Trait", span, &extras);
        for (index, generic) in decl.generics.iter().enumerate() {
            let child = format!("{}.generic.{}", path, index);
            self.ast_generic(&child, generic);
        }
        for (index, function) in decl.methods.iter().enumerate() {
            let child = format!("{}.method.{}", path, index);
            self.ast_function(&child, function.span, function);
        }
    }

    fn ast_impl(&mut self, path: &str, span: Span, block: &ast::ImplBlock) {
        let extras = format!(
            "{}{}",
            attr_num("generics", block.generics.len()),
            attr_num("methods", block.methods.len())
        );
        self.node(path, "Impl", span, &extras);
        for (index, generic) in block.generics.iter().enumerate() {
            let child = format!("{}.generic.{}", path, index);
            self.ast_generic(&child, generic);
        }
        if let Some(trait_ty) = &block.trait_ty {
            let child = format!("{}.trait_ty", path);
            self.ast_type(&child, trait_ty);
        }
        let child = format!("{}.target", path);
        self.ast_type(&child, &block.target);
        for (index, predicate) in block.where_clause.iter().enumerate() {
            let child = format!("{}.where.{}", path, index);
            self.ast_where(&child, predicate);
        }
        for (index, function) in block.methods.iter().enumerate() {
            let child = format!("{}.method.{}", path, index);
            self.ast_function(&child, function.span, function);
        }
    }

    fn ast_extend(&mut self, path: &str, span: Span, block: &ast::ExtendBlock) {
        let extras = format!(
            "{}{}",
            attr_num("generics", block.generics.len()),
            attr_num("methods", block.methods.len())
        );
        self.node(path, "Extend", span, &extras);
        for (index, generic) in block.generics.iter().enumerate() {
            let child = format!("{}.generic.{}", path, index);
            self.ast_generic(&child, generic);
        }
        let child = format!("{}.target", path);
        self.ast_type(&child, &block.target);
        for (index, predicate) in block.where_clause.iter().enumerate() {
            let child = format!("{}.where.{}", path, index);
            self.ast_where(&child, predicate);
        }
        for (index, function) in block.methods.iter().enumerate() {
            let child = format!("{}.method.{}", path, index);
            self.ast_function(&child, function.span, function);
        }
    }

    fn ast_type_alias(&mut self, path: &str, span: Span, decl: &ast::TypeAliasDecl) {
        let extras = format!(
            "{}{}{}{}{}",
            attr_str("vis", vis_name(&decl.visibility)),
            attr_bool("is_opaque", decl.is_opaque),
            attr_str("name", &decl.name),
            self.attr_span("name_span", decl.name_span),
            attr_num("generics", decl.generics.len())
        );
        self.node(path, "TypeAlias", span, &extras);
        for (index, generic) in decl.generics.iter().enumerate() {
            let child = format!("{}.generic.{}", path, index);
            self.ast_generic(&child, generic);
        }
        let child = format!("{}.ty", path);
        self.ast_type(&child, &decl.ty);
    }

    fn ast_extern_block(&mut self, path: &str, span: Span, block: &ast::ExternBlock) {
        let extras = format!(
            "{}{}{}",
            attr_str("vis", vis_name(&block.visibility)),
            attr_str("abi", &block.abi),
            attr_num("functions", block.functions.len())
        );
        self.node(path, "ExternBlock", span, &extras);
        for (index, function) in block.functions.iter().enumerate() {
            let child = format!("{}.function.{}", path, index);
            self.ast_function(&child, function.span, function);
        }
    }

    fn ast_type(&mut self, path: &str, value: &ast::TypeExpr) {
        match &value.kind {
            ast::TypeExprKind::Pointer { is_const, inner } => {
                let extras = attr_bool("is_const", *is_const);
                self.node(path, "TypePointer", value.span, &extras);
                let child = format!("{}.inner", path);
                self.ast_type(&child, inner);
            }
            ast::TypeExprKind::Array { element, len } => {
                let extras = attr_str("len", len);
                self.node(path, "TypeArray", value.span, &extras);
                let child = format!("{}.element", path);
                self.ast_type(&child, element);
            }
            ast::TypeExprKind::Named { path: name, args } => {
                let extras = attr_num("args", args.len());
                self.node(path, "TypeNamed", value.span, &extras);
                let child = format!("{}.path", path);
                self.ast_path(&child, name);
                for (index, arg) in args.iter().enumerate() {
                    let child = format!("{}.arg.{}", path, index);
                    self.ast_type(&child, arg);
                }
            }
            ast::TypeExprKind::Tuple(items) => {
                let extras = attr_num("items", items.len());
                self.node(path, "TypeTuple", value.span, &extras);
                for (index, item) in items.iter().enumerate() {
                    let child = format!("{}.item.{}", path, index);
                    self.ast_type(&child, item);
                }
            }
            ast::TypeExprKind::Callable { params, ret } => {
                let extras = attr_num("params", params.len());
                self.node(path, "TypeCallable", value.span, &extras);
                for (index, param) in params.iter().enumerate() {
                    let child = format!("{}.param.{}", path, index);
                    self.ast_type(&child, param);
                }
                let child = format!("{}.ret", path);
                self.ast_type(&child, ret);
            }
        }
    }

    fn ast_block(&mut self, path: &str, block: &ast::Block) {
        self.leaf(path, "Block", block.span);
        for (index, statement) in block.statements.iter().enumerate() {
            let child = format!("{}.stmt.{}", path, index);
            self.ast_stmt(&child, statement);
        }
        if let Some(tail) = &block.tail {
            let child = format!("{}.tail", path);
            self.ast_expr(&child, tail);
        }
    }

    fn ast_stmt(&mut self, path: &str, statement: &ast::Stmt) {
        match &statement.kind {
            ast::StmtKind::Let {
                mutable,
                pattern,
                ty,
                value,
            } => {
                let extras = attr_bool("mutable", *mutable);
                self.node(path, "StmtLet", statement.span, &extras);
                let child = format!("{}.pattern", path);
                self.ast_pattern(&child, pattern);
                if let Some(ty) = ty {
                    let child = format!("{}.ty", path);
                    self.ast_type(&child, ty);
                }
                let child = format!("{}.value", path);
                self.ast_expr(&child, value);
            }
            ast::StmtKind::Return(value) => {
                self.leaf(path, "StmtReturn", statement.span);
                if let Some(value) = value {
                    let child = format!("{}.value", path);
                    self.ast_expr(&child, value);
                }
            }
            ast::StmtKind::Defer(value) => {
                self.leaf(path, "StmtDefer", statement.span);
                let child = format!("{}.expr", path);
                self.ast_expr(&child, value);
            }
            ast::StmtKind::Break => self.leaf(path, "StmtBreak", statement.span),
            ast::StmtKind::Continue => self.leaf(path, "StmtContinue", statement.span),
            ast::StmtKind::While { condition, body } => {
                self.leaf(path, "StmtWhile", statement.span);
                let child = format!("{}.condition", path);
                self.ast_expr(&child, condition);
                let child = format!("{}.body", path);
                self.ast_block(&child, body);
            }
            ast::StmtKind::Loop { body } => {
                self.leaf(path, "StmtLoop", statement.span);
                let child = format!("{}.body", path);
                self.ast_block(&child, body);
            }
            ast::StmtKind::For {
                is_await,
                pattern,
                iterable,
                body,
            } => {
                let extras = attr_bool("is_await", *is_await);
                self.node(path, "StmtFor", statement.span, &extras);
                let child = format!("{}.pattern", path);
                self.ast_pattern(&child, pattern);
                let child = format!("{}.iterable", path);
                self.ast_expr(&child, iterable);
                let child = format!("{}.body", path);
                self.ast_block(&child, body);
            }
            ast::StmtKind::Expr { expr, terminated } => {
                let extras = attr_bool("terminated", *terminated);
                self.node(path, "StmtExpr", statement.span, &extras);
                let child = format!("{}.expr", path);
                self.ast_expr(&child, expr);
            }
        }
    }

    fn ast_expr(&mut self, path: &str, expr: &ast::Expr) {
        match &expr.kind {
            ast::ExprKind::Name(name) => {
                let extras = attr_str("name", name);
                self.node(path, "ExprName", expr.span, &extras);
            }
            ast::ExprKind::Integer(text) => {
                let extras = attr_str("text", text);
                self.node(path, "ExprInteger", expr.span, &extras);
            }
            ast::ExprKind::String { value, is_format } => {
                let extras = format!(
                    "{}{}",
                    attr_str("value", value),
                    attr_bool("is_format", *is_format)
                );
                self.node(path, "ExprString", expr.span, &extras);
            }
            ast::ExprKind::Bool(value) => {
                let extras = attr_bool("value", *value);
                self.node(path, "ExprBool", expr.span, &extras);
            }
            ast::ExprKind::NoneLiteral => self.leaf(path, "ExprNone", expr.span),
            ast::ExprKind::Tuple(items) => {
                let extras = attr_num("items", items.len());
                self.node(path, "ExprTuple", expr.span, &extras);
                for (index, item) in items.iter().enumerate() {
                    let child = format!("{}.item.{}", path, index);
                    self.ast_expr(&child, item);
                }
            }
            ast::ExprKind::Array(items) => {
                let extras = attr_num("items", items.len());
                self.node(path, "ExprArray", expr.span, &extras);
                for (index, item) in items.iter().enumerate() {
                    let child = format!("{}.item.{}", path, index);
                    self.ast_expr(&child, item);
                }
            }
            ast::ExprKind::RepeatArray {
                value,
                len,
                len_span,
            } => {
                let extras = format!(
                    "{}{}",
                    attr_str("len", len),
                    self.attr_span("len_span", *len_span)
                );
                self.node(path, "ExprRepeatArray", expr.span, &extras);
                let child = format!("{}.value", path);
                self.ast_expr(&child, value);
            }
            ast::ExprKind::Block(block) => {
                self.leaf(path, "ExprBlock", expr.span);
                let child = format!("{}.block", path);
                self.ast_block(&child, block);
            }
            ast::ExprKind::Unsafe(block) => {
                self.leaf(path, "ExprUnsafe", expr.span);
                let child = format!("{}.block", path);
                self.ast_block(&child, block);
            }
            ast::ExprKind::Go(value) => {
                self.leaf(path, "ExprGo", expr.span);
                let child = format!("{}.expr", path);
                self.ast_expr(&child, value);
            }
            ast::ExprKind::Scope(block) => {
                self.leaf(path, "ExprScope", expr.span);
                let child = format!("{}.block", path);
                self.ast_block(&child, block);
            }
            ast::ExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.leaf(path, "ExprIf", expr.span);
                let child = format!("{}.condition", path);
                self.ast_expr(&child, condition);
                let child = format!("{}.then", path);
                self.ast_block(&child, then_branch);
                if let Some(else_branch) = else_branch {
                    let child = format!("{}.else", path);
                    self.ast_expr(&child, else_branch);
                }
            }
            ast::ExprKind::Match { value, arms } => {
                let extras = attr_num("arms", arms.len());
                self.node(path, "ExprMatch", expr.span, &extras);
                let child = format!("{}.value", path);
                self.ast_expr(&child, value);
                for (index, arm) in arms.iter().enumerate() {
                    let child = format!("{}.arm.{}", path, index);
                    self.ast_match_arm(&child, arm);
                }
            }
            ast::ExprKind::Closure {
                is_move,
                params,
                body,
            } => {
                let extras = format!(
                    "{}{}",
                    attr_bool("is_move", *is_move),
                    attr_num("params", params.len())
                );
                self.node(path, "ExprClosure", expr.span, &extras);
                for (index, param) in params.iter().enumerate() {
                    let child = format!("{}.param.{}", path, index);
                    self.ast_closure_param(&child, param);
                }
                let child = format!("{}.body", path);
                self.ast_expr(&child, body);
            }
            ast::ExprKind::Call { callee, args } => {
                let extras = attr_num("args", args.len());
                self.node(path, "ExprCall", expr.span, &extras);
                let child = format!("{}.callee", path);
                self.ast_expr(&child, callee);
                for (index, arg) in args.iter().enumerate() {
                    let child = format!("{}.arg.{}", path, index);
                    self.ast_call_arg(&child, arg);
                }
            }
            ast::ExprKind::Member {
                object,
                field,
                field_span,
            } => {
                let extras = format!(
                    "{}{}",
                    attr_str("field", field),
                    self.attr_span("field_span", *field_span)
                );
                self.node(path, "ExprMember", expr.span, &extras);
                let child = format!("{}.object", path);
                self.ast_expr(&child, object);
            }
            ast::ExprKind::Bracket { target, items } => {
                let extras = attr_num("items", items.len());
                self.node(path, "ExprBracket", expr.span, &extras);
                let child = format!("{}.target", path);
                self.ast_expr(&child, target);
                for (index, item) in items.iter().enumerate() {
                    let child = format!("{}.item.{}", path, index);
                    self.ast_expr(&child, item);
                }
            }
            ast::ExprKind::StructLiteral { path: name, fields } => {
                let extras = attr_num("fields", fields.len());
                self.node(path, "ExprStructLiteral", expr.span, &extras);
                let child = format!("{}.path", path);
                self.ast_path(&child, name);
                for (index, field) in fields.iter().enumerate() {
                    let child = format!("{}.field.{}", path, index);
                    self.ast_struct_literal_field(&child, field);
                }
            }
            ast::ExprKind::Binary { left, op, right } => {
                let extras = attr_str("op", binary_name(*op));
                self.node(path, "ExprBinary", expr.span, &extras);
                let child = format!("{}.left", path);
                self.ast_expr(&child, left);
                let child = format!("{}.right", path);
                self.ast_expr(&child, right);
            }
            ast::ExprKind::Unary { op, expr: value } => {
                let extras = attr_str("op", unary_name(*op));
                self.node(path, "ExprUnary", expr.span, &extras);
                let child = format!("{}.expr", path);
                self.ast_expr(&child, value);
            }
            ast::ExprKind::Question(value) => {
                self.leaf(path, "ExprQuestion", expr.span);
                let child = format!("{}.expr", path);
                self.ast_expr(&child, value);
            }
            ast::ExprKind::Cast { expr: value, ty } => {
                self.leaf(path, "ExprCast", expr.span);
                let child = format!("{}.expr", path);
                self.ast_expr(&child, value);
                let child = format!("{}.ty", path);
                self.ast_type(&child, ty);
            }
            ast::ExprKind::SizeOf { ty, is_align } => {
                let extras = attr_bool("is_align", *is_align);
                self.node(path, "ExprSizeOf", expr.span, &extras);
                let child = format!("{}.ty", path);
                self.ast_type(&child, ty);
            }
        }
    }

    fn ast_match_arm(&mut self, path: &str, arm: &ast::MatchArm) {
        self.leaf(path, "MatchArm", arm.pattern.span);
        let child = format!("{}.pattern", path);
        self.ast_pattern(&child, &arm.pattern);
        if let Some(guard) = &arm.guard {
            let child = format!("{}.guard", path);
            self.ast_expr(&child, guard);
        }
        let child = format!("{}.body", path);
        self.ast_expr(&child, &arm.body);
    }

    fn ast_call_arg(&mut self, path: &str, arg: &ast::CallArg) {
        match arg {
            ast::CallArg::Positional(value) => {
                self.leaf(path, "CallArgPositional", value.span);
                let child = format!("{}.value", path);
                self.ast_expr(&child, value);
            }
            ast::CallArg::Named {
                name,
                name_span,
                value,
            } => {
                let extras = format!(
                    "{}{}",
                    attr_str("name", name),
                    self.attr_span("name_span", *name_span)
                );
                self.node(path, "CallArgNamed", *name_span, &extras);
                let child = format!("{}.value", path);
                self.ast_expr(&child, value);
            }
        }
    }

    fn ast_struct_literal_field(&mut self, path: &str, field: &ast::StructLiteralField) {
        let extras = format!(
            "{}{}",
            attr_str("name", &field.name),
            self.attr_span("name_span", field.name_span)
        );
        self.node(path, "StructLiteralField", field.name_span, &extras);
        if let Some(value) = &field.value {
            let child = format!("{}.value", path);
            self.ast_expr(&child, value);
        }
    }

    fn ast_closure_param(&mut self, path: &str, param: &ast::ClosureParam) {
        let extras = format!(
            "{}{}",
            attr_str("name", &param.name),
            self.attr_span("decl_span", param.span)
        );
        self.node(path, "ClosureParam", param.span, &extras);
        if let Some(ty) = &param.ty {
            let child = format!("{}.ty", path);
            self.ast_type(&child, ty);
        }
    }

    fn ast_pattern(&mut self, path: &str, pattern: &ast::Pattern) {
        match &pattern.kind {
            ast::PatternKind::Name(name) => {
                let extras = attr_str("name", name);
                self.node(path, "PatternName", pattern.span, &extras);
            }
            ast::PatternKind::Or(items) => {
                let extras = attr_num("items", items.len());
                self.node(path, "PatternOr", pattern.span, &extras);
                for (index, item) in items.iter().enumerate() {
                    let child = format!("{}.item.{}", path, index);
                    self.ast_pattern(&child, item);
                }
            }
            ast::PatternKind::Tuple(items) => {
                let extras = attr_num("items", items.len());
                self.node(path, "PatternTuple", pattern.span, &extras);
                for (index, item) in items.iter().enumerate() {
                    let child = format!("{}.item.{}", path, index);
                    self.ast_pattern(&child, item);
                }
            }
            ast::PatternKind::Array(items) => {
                let extras = attr_num("items", items.len());
                self.node(path, "PatternArray", pattern.span, &extras);
                for (index, item) in items.iter().enumerate() {
                    let child = format!("{}.item.{}", path, index);
                    self.ast_pattern(&child, item);
                }
            }
            ast::PatternKind::Path(name) => {
                self.leaf(path, "PatternPath", pattern.span);
                let child = format!("{}.path", path);
                self.ast_path(&child, name);
            }
            ast::PatternKind::TupleStruct { path: name, items } => {
                let extras = attr_num("items", items.len());
                self.node(path, "PatternTupleStruct", pattern.span, &extras);
                let child = format!("{}.path", path);
                self.ast_path(&child, name);
                for (index, item) in items.iter().enumerate() {
                    let child = format!("{}.item.{}", path, index);
                    self.ast_pattern(&child, item);
                }
            }
            ast::PatternKind::Struct {
                path: name,
                fields,
                has_rest,
            } => {
                let extras = format!(
                    "{}{}",
                    attr_num("fields", fields.len()),
                    attr_bool("has_rest", *has_rest)
                );
                self.node(path, "PatternStruct", pattern.span, &extras);
                let child = format!("{}.path", path);
                self.ast_path(&child, name);
                for (index, field) in fields.iter().enumerate() {
                    let child = format!("{}.field.{}", path, index);
                    self.ast_pattern_field(&child, field);
                }
            }
            ast::PatternKind::Integer(text) => {
                let extras = attr_str("text", text);
                self.node(path, "PatternInteger", pattern.span, &extras);
            }
            ast::PatternKind::Range { start, end } => {
                let extras = format!(
                    "{}{}",
                    attr_opt_str("start", start.as_deref()),
                    attr_opt_str("end", end.as_deref())
                );
                self.node(path, "PatternRange", pattern.span, &extras);
            }
            ast::PatternKind::String(text) => {
                let extras = attr_str("text", text);
                self.node(path, "PatternString", pattern.span, &extras);
            }
            ast::PatternKind::Bool(value) => {
                let extras = attr_bool("value", *value);
                self.node(path, "PatternBool", pattern.span, &extras);
            }
            ast::PatternKind::NoneLiteral => self.leaf(path, "PatternNone", pattern.span),
            ast::PatternKind::Wildcard => self.leaf(path, "PatternWildcard", pattern.span),
        }
    }

    fn ast_pattern_field(&mut self, path: &str, field: &ast::PatternField) {
        let extras = format!(
            "{}{}",
            attr_str("name", &field.name),
            self.attr_span("name_span", field.name_span)
        );
        self.node(path, "PatternField", field.name_span, &extras);
        if let Some(pattern) = &field.pattern {
            let child = format!("{}.pattern", path);
            self.ast_pattern(&child, pattern);
        }
    }

    // ------------------------------------------------------------- HIR walk

    fn hir_module(&mut self, module: &hir::Module) {
        if let Some(package) = &module.package {
            self.ast_package("package", package);
        }
        for (index, use_decl) in module.uses.iter().enumerate() {
            let path = format!("use.{}", index);
            self.ast_use(&path, use_decl);
        }
        for (index, id) in module.items.iter().enumerate() {
            let path = format!("item.{}", index);
            self.hir_item(module, &path, *id);
        }
        for (index, local) in module.locals().iter().enumerate() {
            let ty = match local.ty {
                Some(id) => id.index().to_string(),
                None => String::new(),
            };
            let span_text = self.span_text(local.span);
            let line = format!(
                "LOCAL id=\"{}\" name=\"{}\" span=\"{}\" ty=\"{}\"",
                index,
                esc(&local.name),
                span_text,
                ty
            );
            self.record(line);
        }
    }

    fn hir_item(&mut self, module: &hir::Module, path: &str, id: hir::ItemId) {
        let item = module.item(id);
        let span = item.span;
        let index = id.index();
        match &item.kind {
            hir::ItemKind::Function(function) => {
                self.hir_function(module, path, span, function, Some(index));
            }
            hir::ItemKind::Const(global) => {
                self.hir_global(module, path, "Const", span, global, index);
            }
            hir::ItemKind::Static(global) => {
                self.hir_global(module, path, "Static", span, global, index);
            }
            hir::ItemKind::Struct(decl) => {
                self.hir_struct(module, path, span, decl, index);
            }
            hir::ItemKind::Enum(decl) => {
                self.hir_enum(module, path, span, decl, index);
            }
            hir::ItemKind::Trait(decl) => {
                self.hir_trait(module, path, span, decl, index);
            }
            hir::ItemKind::Impl(block) => {
                self.hir_impl(module, path, span, block, index);
            }
            hir::ItemKind::Extend(block) => {
                self.hir_extend(module, path, span, block, index);
            }
            hir::ItemKind::TypeAlias(decl) => {
                self.hir_type_alias(module, path, span, decl, index);
            }
            hir::ItemKind::ExternBlock(block) => {
                self.hir_extern_block(module, path, span, block, index);
            }
        }
    }

    fn hir_function(
        &mut self,
        module: &hir::Module,
        path: &str,
        span: Span,
        function: &hir::Function,
        id: Option<usize>,
    ) {
        let mut extras = String::new();
        if let Some(id) = id {
            extras.push_str(&attr_num("id", id));
        }
        extras.push_str(&attr_str("vis", vis_name(&function.visibility)));
        extras.push_str(&attr_bool("is_async", function.is_async));
        extras.push_str(&attr_bool("is_unsafe", function.is_unsafe));
        extras.push_str(&attr_opt_str("abi", function.abi.as_deref()));
        extras.push_str(&attr_str("name", &function.name));
        extras.push_str(&self.attr_span("name_span", function.name_span));
        extras.push_str(&attr_num("generics", function.generics.len()));
        self.node(path, "Function", span, &extras);

        for (index, generic) in function.generics.iter().enumerate() {
            let child = format!("{}.generic.{}", path, index);
            self.hir_generic(module, &child, generic);
        }
        for (index, param) in function.params.iter().enumerate() {
            let child = format!("{}.param.{}", path, index);
            self.hir_param(module, &child, param);
        }
        if let Some(return_type) = function.return_type {
            let child = format!("{}.ret", path);
            self.hir_type(module, &child, return_type);
        }
        for (index, predicate) in function.where_clause.iter().enumerate() {
            let child = format!("{}.where.{}", path, index);
            self.hir_where(module, &child, predicate);
        }
        if let Some(body) = function.body {
            let child = format!("{}.body", path);
            self.hir_block(module, &child, body);
        }
    }

    fn hir_param(&mut self, module: &hir::Module, path: &str, param: &hir::Param) {
        match param {
            hir::Param::Regular(regular) => {
                let extras = format!(
                    "{}{}{}",
                    attr_str("name", &regular.name),
                    self.attr_span("name_span", regular.name_span),
                    if regular.is_borrow {
                        attr_bool("is_borrow", true)
                    } else {
                        String::new()
                    }
                );
                self.node(path, "ParamRegular", regular.name_span, &extras);
                let child = format!("{}.ty", path);
                self.hir_type(module, &child, regular.ty);
                if let Some(default) = regular.default {
                    let child = format!("{}.default", path);
                    self.hir_expr(module, &child, default);
                }
            }
            hir::Param::Receiver(receiver) => {
                let extras = attr_str("receiver", receiver_name(receiver.kind));
                self.node(path, "ParamReceiver", receiver.span, &extras);
            }
        }
    }

    fn hir_generic(
        &mut self,
        module: &hir::Module,
        path: &str,
        generic: &hir::GenericParam,
    ) {
        let _ = module;
        let extras = format!(
            "{}{}",
            attr_str("name", &generic.name),
            self.attr_span("name_span", generic.name_span)
        );
        self.node(path, "GenericParam", generic.name_span, &extras);
        for (index, bound) in generic.bounds.iter().enumerate() {
            let child = format!("{}.bound.{}", path, index);
            self.ast_path(&child, bound);
        }
    }

    fn hir_where(&mut self, module: &hir::Module, path: &str, predicate: &hir::WherePredicate) {
        let span = module.ty(predicate.target).span;
        self.leaf(path, "WherePredicate", span);
        let child = format!("{}.target", path);
        self.hir_type(module, &child, predicate.target);
        for (index, bound) in predicate.bounds.iter().enumerate() {
            let child = format!("{}.bound.{}", path, index);
            self.ast_path(&child, bound);
        }
    }

    fn hir_global(
        &mut self,
        module: &hir::Module,
        path: &str,
        kind: &str,
        span: Span,
        global: &hir::Global,
        id: usize,
    ) {
        let extras = format!(
            "{}{}{}{}",
            attr_num("id", id),
            attr_str("vis", vis_name(&global.visibility)),
            attr_str("name", &global.name),
            self.attr_span("name_span", global.name_span)
        );
        self.node(path, kind, span, &extras);
        let child = format!("{}.ty", path);
        self.hir_type(module, &child, global.ty);
        let child = format!("{}.value", path);
        self.hir_expr(module, &child, global.value);
    }

    fn hir_struct(
        &mut self,
        module: &hir::Module,
        path: &str,
        span: Span,
        decl: &hir::Struct,
        id: usize,
    ) {
        let extras = format!(
            "{}{}{}{}{}{}{}",
            attr_num("id", id),
            attr_str("vis", vis_name(&decl.visibility)),
            attr_bool("is_extern", decl.is_extern),
            attr_bool("is_data", decl.is_data),
            attr_str("name", &decl.name),
            self.attr_span("name_span", decl.name_span),
            attr_num("fields", decl.fields.len())
        );
        self.node(path, "Struct", span, &extras);
        for (index, generic) in decl.generics.iter().enumerate() {
            let child = format!("{}.generic.{}", path, index);
            self.hir_generic(module, &child, generic);
        }
        for (index, field) in decl.fields.iter().enumerate() {
            let child = format!("{}.field.{}", path, index);
            self.hir_field(module, &child, field);
        }
    }

    fn hir_field(&mut self, module: &hir::Module, path: &str, field: &hir::Field) {
        let extras = format!(
            "{}{}{}",
            attr_bool("is_pub", field.is_pub),
            attr_str("name", &field.name),
            self.attr_span("name_span", field.name_span)
        );
        self.node(path, "Field", field.name_span, &extras);
        let child = format!("{}.ty", path);
        self.hir_type(module, &child, field.ty);
        if let Some(default) = field.default {
            let child = format!("{}.default", path);
            self.hir_expr(module, &child, default);
        }
    }

    fn hir_enum(
        &mut self,
        module: &hir::Module,
        path: &str,
        span: Span,
        decl: &hir::Enum,
        id: usize,
    ) {
        let extras = format!(
            "{}{}{}{}{}{}",
            attr_num("id", id),
            attr_str("vis", vis_name(&decl.visibility)),
            attr_bool("is_extern", decl.is_extern),
            attr_str("name", &decl.name),
            self.attr_span("name_span", decl.name_span),
            attr_num("variants", decl.variants.len())
        );
        self.node(path, "Enum", span, &extras);
        for (index, generic) in decl.generics.iter().enumerate() {
            let child = format!("{}.generic.{}", path, index);
            self.hir_generic(module, &child, generic);
        }
        for (index, variant) in decl.variants.iter().enumerate() {
            let child = format!("{}.variant.{}", path, index);
            self.hir_variant(module, &child, variant);
        }
    }

    fn hir_variant(&mut self, module: &hir::Module, path: &str, variant: &hir::EnumVariant) {
        let fields = match &variant.fields {
            hir::VariantFields::Unit => "unit",
            hir::VariantFields::Tuple(_) => "tuple",
            hir::VariantFields::Struct(_) => "struct",
        };
        let extras = format!(
            "{}{}{}",
            attr_str("name", &variant.name),
            self.attr_span("name_span", variant.name_span),
            attr_str("fields", fields)
        );
        self.node(path, "EnumVariant", variant.name_span, &extras);
        match &variant.fields {
            hir::VariantFields::Unit => {}
            hir::VariantFields::Tuple(types) => {
                for (index, ty) in types.iter().enumerate() {
                    let child = format!("{}.tuple.{}", path, index);
                    self.hir_type(module, &child, *ty);
                }
            }
            hir::VariantFields::Struct(fields) => {
                for (index, field) in fields.iter().enumerate() {
                    let child = format!("{}.field.{}", path, index);
                    self.hir_field(module, &child, field);
                }
            }
        }
    }

    fn hir_trait(
        &mut self,
        module: &hir::Module,
        path: &str,
        span: Span,
        decl: &hir::Trait,
        id: usize,
    ) {
        let extras = format!(
            "{}{}{}{}{}",
            attr_num("id", id),
            attr_str("vis", vis_name(&decl.visibility)),
            attr_str("name", &decl.name),
            self.attr_span("name_span", decl.name_span),
            attr_num("methods", decl.methods.len())
        );
        self.node(path, "Trait", span, &extras);
        for (index, generic) in decl.generics.iter().enumerate() {
            let child = format!("{}.generic.{}", path, index);
            self.hir_generic(module, &child, generic);
        }
        for (index, function) in decl.methods.iter().enumerate() {
            let child = format!("{}.method.{}", path, index);
            self.hir_function(module, &child, function.span, function, None);
        }
    }

    fn hir_impl(
        &mut self,
        module: &hir::Module,
        path: &str,
        span: Span,
        block: &hir::Impl,
        id: usize,
    ) {
        let extras = format!(
            "{}{}{}",
            attr_num("id", id),
            attr_num("generics", block.generics.len()),
            attr_num("methods", block.methods.len())
        );
        self.node(path, "Impl", span, &extras);
        for (index, generic) in block.generics.iter().enumerate() {
            let child = format!("{}.generic.{}", path, index);
            self.hir_generic(module, &child, generic);
        }
        if let Some(trait_ty) = block.trait_ty {
            let child = format!("{}.trait_ty", path);
            self.hir_type(module, &child, trait_ty);
        }
        let child = format!("{}.target", path);
        self.hir_type(module, &child, block.target);
        for (index, predicate) in block.where_clause.iter().enumerate() {
            let child = format!("{}.where.{}", path, index);
            self.hir_where(module, &child, predicate);
        }
        for (index, function) in block.methods.iter().enumerate() {
            let child = format!("{}.method.{}", path, index);
            self.hir_function(module, &child, function.span, function, None);
        }
    }

    fn hir_extend(
        &mut self,
        module: &hir::Module,
        path: &str,
        span: Span,
        block: &hir::Extend,
        id: usize,
    ) {
        let extras = format!(
            "{}{}{}",
            attr_num("id", id),
            attr_num("generics", block.generics.len()),
            attr_num("methods", block.methods.len())
        );
        self.node(path, "Extend", span, &extras);
        for (index, generic) in block.generics.iter().enumerate() {
            let child = format!("{}.generic.{}", path, index);
            self.hir_generic(module, &child, generic);
        }
        let child = format!("{}.target", path);
        self.hir_type(module, &child, block.target);
        for (index, predicate) in block.where_clause.iter().enumerate() {
            let child = format!("{}.where.{}", path, index);
            self.hir_where(module, &child, predicate);
        }
        for (index, function) in block.methods.iter().enumerate() {
            let child = format!("{}.method.{}", path, index);
            self.hir_function(module, &child, function.span, function, None);
        }
    }

    fn hir_type_alias(
        &mut self,
        module: &hir::Module,
        path: &str,
        span: Span,
        decl: &hir::TypeAlias,
        id: usize,
    ) {
        let extras = format!(
            "{}{}{}{}{}{}",
            attr_num("id", id),
            attr_str("vis", vis_name(&decl.visibility)),
            attr_bool("is_opaque", decl.is_opaque),
            attr_str("name", &decl.name),
            self.attr_span("name_span", decl.name_span),
            attr_num("generics", decl.generics.len())
        );
        self.node(path, "TypeAlias", span, &extras);
        for (index, generic) in decl.generics.iter().enumerate() {
            let child = format!("{}.generic.{}", path, index);
            self.hir_generic(module, &child, generic);
        }
        let child = format!("{}.ty", path);
        self.hir_type(module, &child, decl.ty);
    }

    fn hir_extern_block(
        &mut self,
        module: &hir::Module,
        path: &str,
        span: Span,
        block: &hir::ExternBlock,
        id: usize,
    ) {
        let extras = format!(
            "{}{}{}{}",
            attr_num("id", id),
            attr_str("vis", vis_name(&block.visibility)),
            attr_str("abi", &block.abi),
            attr_num("functions", block.functions.len())
        );
        self.node(path, "ExternBlock", span, &extras);
        for (index, function) in block.functions.iter().enumerate() {
            let child = format!("{}.function.{}", path, index);
            self.hir_function(module, &child, function.span, function, None);
        }
    }

    fn hir_type(&mut self, module: &hir::Module, path: &str, id: hir::TypeId) {
        let value = module.ty(id);
        match &value.kind {
            hir::TypeKind::Pointer { is_const, inner } => {
                let extras = format!(
                    "{}{}",
                    attr_num("id", id.index()),
                    attr_bool("is_const", *is_const)
                );
                self.node(path, "TypePointer", value.span, &extras);
                let child = format!("{}.inner", path);
                self.hir_type(module, &child, *inner);
            }
            hir::TypeKind::Array { element, len } => {
                let len_text = match len {
                    hir::ArrayLen::Known(value) => value.to_string(),
                    hir::ArrayLen::Generic(name) => name.clone(),
                };
                let extras = format!(
                    "{}{}",
                    attr_num("id", id.index()),
                    attr_str("len", &len_text)
                );
                self.node(path, "TypeArray", value.span, &extras);
                let child = format!("{}.element", path);
                self.hir_type(module, &child, *element);
            }
            hir::TypeKind::Named { path: name, args } => {
                let extras = format!(
                    "{}{}",
                    attr_num("id", id.index()),
                    attr_num("args", args.len())
                );
                self.node(path, "TypeNamed", value.span, &extras);
                let child = format!("{}.path", path);
                self.ast_path(&child, name);
                for (index, arg) in args.iter().enumerate() {
                    let child = format!("{}.arg.{}", path, index);
                    self.hir_type(module, &child, *arg);
                }
            }
            hir::TypeKind::Tuple(items) => {
                let extras = format!(
                    "{}{}",
                    attr_num("id", id.index()),
                    attr_num("items", items.len())
                );
                self.node(path, "TypeTuple", value.span, &extras);
                for (index, item) in items.iter().enumerate() {
                    let child = format!("{}.item.{}", path, index);
                    self.hir_type(module, &child, *item);
                }
            }
            hir::TypeKind::Callable { params, ret } => {
                let extras = format!(
                    "{}{}",
                    attr_num("id", id.index()),
                    attr_num("params", params.len())
                );
                self.node(path, "TypeCallable", value.span, &extras);
                for (index, param) in params.iter().enumerate() {
                    let child = format!("{}.param.{}", path, index);
                    self.hir_type(module, &child, *param);
                }
                let child = format!("{}.ret", path);
                self.hir_type(module, &child, *ret);
            }
        }
    }

    fn hir_block(&mut self, module: &hir::Module, path: &str, id: hir::BlockId) {
        let value = module.block(id);
        let extras = format!(
            "{}{}",
            attr_num("id", id.index()),
            attr_num("statements", value.statements.len())
        );
        self.node(path, "Block", value.span, &extras);
        for (index, statement) in value.statements.iter().enumerate() {
            let child = format!("{}.stmt.{}", path, index);
            self.hir_stmt(module, &child, *statement);
        }
        if let Some(tail) = value.tail {
            let child = format!("{}.tail", path);
            self.hir_expr(module, &child, tail);
        }
    }

    fn hir_stmt(&mut self, module: &hir::Module, path: &str, id: hir::StmtId) {
        let stmt = module.stmt(id);
        match &stmt.kind {
            hir::StmtKind::Let {
                mutable,
                pattern,
                ty,
                value,
            } => {
                let extras = format!(
                    "{}{}",
                    attr_num("id", id.index()),
                    attr_bool("mutable", *mutable)
                );
                self.node(path, "StmtLet", stmt.span, &extras);
                let child = format!("{}.pattern", path);
                self.hir_pattern(module, &child, *pattern);
                if let Some(ty) = ty {
                    let child = format!("{}.ty", path);
                    self.hir_type(module, &child, *ty);
                }
                let child = format!("{}.value", path);
                self.hir_expr(module, &child, *value);
            }
            hir::StmtKind::Return(value) => {
                let extras = attr_num("id", id.index());
                self.node(path, "StmtReturn", stmt.span, &extras);
                if let Some(value) = value {
                    let child = format!("{}.value", path);
                    self.hir_expr(module, &child, *value);
                }
            }
            hir::StmtKind::Defer(value) => {
                let extras = attr_num("id", id.index());
                self.node(path, "StmtDefer", stmt.span, &extras);
                let child = format!("{}.expr", path);
                self.hir_expr(module, &child, *value);
            }
            hir::StmtKind::Break => {
                let extras = attr_num("id", id.index());
                self.node(path, "StmtBreak", stmt.span, &extras);
            }
            hir::StmtKind::Continue => {
                let extras = attr_num("id", id.index());
                self.node(path, "StmtContinue", stmt.span, &extras);
            }
            hir::StmtKind::While { condition, body } => {
                let extras = attr_num("id", id.index());
                self.node(path, "StmtWhile", stmt.span, &extras);
                let child = format!("{}.condition", path);
                self.hir_expr(module, &child, *condition);
                let child = format!("{}.body", path);
                self.hir_block(module, &child, *body);
            }
            hir::StmtKind::Loop { body } => {
                let extras = attr_num("id", id.index());
                self.node(path, "StmtLoop", stmt.span, &extras);
                let child = format!("{}.body", path);
                self.hir_block(module, &child, *body);
            }
            hir::StmtKind::For {
                is_await,
                pattern,
                iterable,
                body,
            } => {
                let extras = format!(
                    "{}{}",
                    attr_num("id", id.index()),
                    attr_bool("is_await", *is_await)
                );
                self.node(path, "StmtFor", stmt.span, &extras);
                let child = format!("{}.pattern", path);
                self.hir_pattern(module, &child, *pattern);
                let child = format!("{}.iterable", path);
                self.hir_expr(module, &child, *iterable);
                let child = format!("{}.body", path);
                self.hir_block(module, &child, *body);
            }
            hir::StmtKind::Expr { expr, terminated } => {
                let extras = format!(
                    "{}{}",
                    attr_num("id", id.index()),
                    attr_bool("terminated", *terminated)
                );
                self.node(path, "StmtExpr", stmt.span, &extras);
                let child = format!("{}.expr", path);
                self.hir_expr(module, &child, *expr);
            }
        }
    }

    fn hir_pattern(&mut self, module: &hir::Module, path: &str, id: hir::PatternId) {
        let node_value = module.pattern(id);
        let mut extras = attr_num("id", id.index());
        match &node_value.kind {
            hir::PatternKind::Binding(local) => {
                extras.push_str(&attr_num("local", local.index()));
                self.node(path, "PatternBinding", node_value.span, &extras);
            }
            hir::PatternKind::Tuple(items) => {
                extras.push_str(&attr_num("items", items.len()));
                self.node(path, "PatternTuple", node_value.span, &extras);
                for (index, item) in items.iter().enumerate() {
                    let child = format!("{}.item.{}", path, index);
                    self.hir_pattern(module, &child, *item);
                }
            }
            hir::PatternKind::Array(items) => {
                extras.push_str(&attr_num("items", items.len()));
                self.node(path, "PatternArray", node_value.span, &extras);
                for (index, item) in items.iter().enumerate() {
                    let child = format!("{}.item.{}", path, index);
                    self.hir_pattern(module, &child, *item);
                }
            }
            hir::PatternKind::Path(name) => {
                self.node(path, "PatternPath", node_value.span, &extras);
                let child = format!("{}.path", path);
                self.ast_path(&child, name);
            }
            hir::PatternKind::TupleStruct { path: name, items } => {
                extras.push_str(&attr_num("items", items.len()));
                self.node(path, "PatternTupleStruct", node_value.span, &extras);
                let child = format!("{}.path", path);
                self.ast_path(&child, name);
                for (index, item) in items.iter().enumerate() {
                    let child = format!("{}.item.{}", path, index);
                    self.hir_pattern(module, &child, *item);
                }
            }
            hir::PatternKind::Struct {
                path: name,
                fields,
                has_rest,
            } => {
                extras.push_str(&attr_num("fields", fields.len()));
                extras.push_str(&attr_bool("has_rest", *has_rest));
                self.node(path, "PatternStruct", node_value.span, &extras);
                let child = format!("{}.path", path);
                self.ast_path(&child, name);
                for (index, field) in fields.iter().enumerate() {
                    let child = format!("{}.field.{}", path, index);
                    self.hir_pattern_field(module, &child, field);
                }
            }
            hir::PatternKind::Integer(text) => {
                extras.push_str(&attr_str("text", text));
                self.node(path, "PatternInteger", node_value.span, &extras);
            }
            hir::PatternKind::String(text) => {
                extras.push_str(&attr_str("text", text));
                self.node(path, "PatternString", node_value.span, &extras);
            }
            hir::PatternKind::Bool(value) => {
                extras.push_str(&attr_bool("value", *value));
                self.node(path, "PatternBool", node_value.span, &extras);
            }
            hir::PatternKind::NoneLiteral => {
                self.node(path, "PatternNone", node_value.span, &extras);
            }
            hir::PatternKind::Wildcard => {
                self.node(path, "PatternWildcard", node_value.span, &extras);
            }
        }
    }

    fn hir_pattern_field(
        &mut self,
        module: &hir::Module,
        path: &str,
        field: &hir::PatternField,
    ) {
        let extras = format!(
            "{}{}{}",
            attr_str("name", &field.name),
            self.attr_span("name_span", field.name_span),
            attr_bool("is_shorthand", field.is_shorthand)
        );
        self.node(path, "PatternField", field.name_span, &extras);
        let child = format!("{}.pattern", path);
        self.hir_pattern(module, &child, field.pattern);
    }

    fn hir_expr(&mut self, module: &hir::Module, path: &str, id: hir::ExprId) {
        let expr_value = module.expr(id);
        match &expr_value.kind {
            hir::ExprKind::Name(name) => {
                let extras = format!(
                    "{}{}",
                    attr_num("id", id.index()),
                    attr_str("name", name)
                );
                self.node(path, "ExprName", expr_value.span, &extras);
            }
            hir::ExprKind::Integer(text) => {
                let extras = format!(
                    "{}{}",
                    attr_num("id", id.index()),
                    attr_str("text", text)
                );
                self.node(path, "ExprInteger", expr_value.span, &extras);
            }
            hir::ExprKind::String { value, is_format } => {
                let extras = format!(
                    "{}{}{}",
                    attr_num("id", id.index()),
                    attr_str("value", value),
                    attr_bool("is_format", *is_format)
                );
                self.node(path, "ExprString", expr_value.span, &extras);
            }
            hir::ExprKind::Bool(flag) => {
                let extras = format!(
                    "{}{}",
                    attr_num("id", id.index()),
                    attr_bool("value", *flag)
                );
                self.node(path, "ExprBool", expr_value.span, &extras);
            }
            hir::ExprKind::NoneLiteral => {
                let extras = attr_num("id", id.index());
                self.node(path, "ExprNone", expr_value.span, &extras);
            }
            hir::ExprKind::Tuple(items) => {
                let extras = format!(
                    "{}{}",
                    attr_num("id", id.index()),
                    attr_num("items", items.len())
                );
                self.node(path, "ExprTuple", expr_value.span, &extras);
                for (index, item) in items.iter().enumerate() {
                    let child = format!("{}.item.{}", path, index);
                    self.hir_expr(module, &child, *item);
                }
            }
            hir::ExprKind::Array(items) => {
                let extras = format!(
                    "{}{}",
                    attr_num("id", id.index()),
                    attr_num("items", items.len())
                );
                self.node(path, "ExprArray", expr_value.span, &extras);
                for (index, item) in items.iter().enumerate() {
                    let child = format!("{}.item.{}", path, index);
                    self.hir_expr(module, &child, *item);
                }
            }
            hir::ExprKind::RepeatArray {
                value: element,
                len,
                len_span,
            } => {
                let len_text = match len {
                    hir::ArrayLen::Known(value) => value.to_string(),
                    hir::ArrayLen::Generic(name) => name.clone(),
                };
                let extras = format!(
                    "{}{}{}",
                    attr_num("id", id.index()),
                    attr_str("len", &len_text),
                    self.attr_span("len_span", *len_span)
                );
                self.node(path, "ExprRepeatArray", expr_value.span, &extras);
                let child = format!("{}.value", path);
                self.hir_expr(module, &child, *element);
            }
            hir::ExprKind::Block(block) => {
                let extras = attr_num("id", id.index());
                self.node(path, "ExprBlock", expr_value.span, &extras);
                let child = format!("{}.block", path);
                self.hir_block(module, &child, *block);
            }
            hir::ExprKind::Unsafe(block) => {
                let extras = attr_num("id", id.index());
                self.node(path, "ExprUnsafe", expr_value.span, &extras);
                let child = format!("{}.block", path);
                self.hir_block(module, &child, *block);
            }
            hir::ExprKind::Go(inner) => {
                let extras = attr_num("id", id.index());
                self.node(path, "ExprGo", expr_value.span, &extras);
                let child = format!("{}.expr", path);
                self.hir_expr(module, &child, *inner);
            }
            hir::ExprKind::Scope(block) => {
                let extras = attr_num("id", id.index());
                self.node(path, "ExprScope", expr_value.span, &extras);
                let child = format!("{}.block", path);
                self.hir_block(module, &child, *block);
            }
            hir::ExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                let extras = attr_num("id", id.index());
                self.node(path, "ExprIf", expr_value.span, &extras);
                let child = format!("{}.condition", path);
                self.hir_expr(module, &child, *condition);
                let child = format!("{}.then", path);
                self.hir_block(module, &child, *then_branch);
                if let Some(else_branch) = else_branch {
                    let child = format!("{}.else", path);
                    self.hir_expr(module, &child, *else_branch);
                }
            }
            hir::ExprKind::Match { value: subject, arms } => {
                let extras = format!(
                    "{}{}",
                    attr_num("id", id.index()),
                    attr_num("arms", arms.len())
                );
                self.node(path, "ExprMatch", expr_value.span, &extras);
                let child = format!("{}.value", path);
                self.hir_expr(module, &child, *subject);
                for (index, arm) in arms.iter().enumerate() {
                    let child = format!("{}.arm.{}", path, index);
                    self.hir_match_arm(module, &child, arm);
                }
            }
            hir::ExprKind::Closure {
                is_move,
                params,
                body,
            } => {
                let extras = format!(
                    "{}{}{}",
                    attr_num("id", id.index()),
                    attr_bool("is_move", *is_move),
                    attr_num("params", params.len())
                );
                self.node(path, "ExprClosure", expr_value.span, &extras);
                for (index, local) in params.iter().enumerate() {
                    let child = format!("{}.local.{}", path, index);
                    let binding = module.local(*local);
                    let extras = format!(
                        "{}{}",
                        attr_num("local", local.index()),
                        self.attr_span("decl_span", binding.span)
                    );
                    self.node(&child, "LocalRef", binding.span, &extras);
                }
                let child = format!("{}.body", path);
                self.hir_expr(module, &child, *body);
            }
            hir::ExprKind::Call { callee, args } => {
                let extras = format!(
                    "{}{}",
                    attr_num("id", id.index()),
                    attr_num("args", args.len())
                );
                self.node(path, "ExprCall", expr_value.span, &extras);
                let child = format!("{}.callee", path);
                self.hir_expr(module, &child, *callee);
                for (index, arg) in args.iter().enumerate() {
                    let child = format!("{}.arg.{}", path, index);
                    self.hir_call_arg(module, &child, arg);
                }
            }
            hir::ExprKind::Member {
                object,
                field,
                field_span,
            } => {
                let extras = format!(
                    "{}{}{}",
                    attr_num("id", id.index()),
                    attr_str("field", field),
                    self.attr_span("field_span", *field_span)
                );
                self.node(path, "ExprMember", expr_value.span, &extras);
                let child = format!("{}.object", path);
                self.hir_expr(module, &child, *object);
            }
            hir::ExprKind::Bracket { target, items } => {
                let extras = format!(
                    "{}{}",
                    attr_num("id", id.index()),
                    attr_num("items", items.len())
                );
                self.node(path, "ExprBracket", expr_value.span, &extras);
                let child = format!("{}.target", path);
                self.hir_expr(module, &child, *target);
                for (index, item) in items.iter().enumerate() {
                    let child = format!("{}.item.{}", path, index);
                    self.hir_expr(module, &child, *item);
                }
            }
            hir::ExprKind::StructLiteral { path: name, fields } => {
                let extras = format!(
                    "{}{}",
                    attr_num("id", id.index()),
                    attr_num("fields", fields.len())
                );
                self.node(path, "ExprStructLiteral", expr_value.span, &extras);
                let child = format!("{}.path", path);
                self.ast_path(&child, name);
                for (index, field) in fields.iter().enumerate() {
                    let child = format!("{}.field.{}", path, index);
                    self.hir_struct_literal_field(module, &child, field);
                }
            }
            hir::ExprKind::Binary { left, op, right } => {
                let extras = format!(
                    "{}{}",
                    attr_num("id", id.index()),
                    attr_str("op", binary_name(*op))
                );
                self.node(path, "ExprBinary", expr_value.span, &extras);
                let child = format!("{}.left", path);
                self.hir_expr(module, &child, *left);
                let child = format!("{}.right", path);
                self.hir_expr(module, &child, *right);
            }
            hir::ExprKind::Unary { op, expr: inner } => {
                let extras = format!(
                    "{}{}",
                    attr_num("id", id.index()),
                    attr_str("op", unary_name(*op))
                );
                self.node(path, "ExprUnary", expr_value.span, &extras);
                let child = format!("{}.expr", path);
                self.hir_expr(module, &child, *inner);
            }
            hir::ExprKind::Question(inner) => {
                let extras = attr_num("id", id.index());
                self.node(path, "ExprQuestion", expr_value.span, &extras);
                let child = format!("{}.expr", path);
                self.hir_expr(module, &child, *inner);
            }
            hir::ExprKind::Cast { expr: inner, ty } => {
                let extras = attr_num("id", id.index());
                self.node(path, "ExprCast", expr_value.span, &extras);
                let child = format!("{}.expr", path);
                self.hir_expr(module, &child, *inner);
                let child = format!("{}.ty", path);
                self.hir_type(module, &child, *ty);
            }
            hir::ExprKind::SizeOf { ty, is_align } => {
                let extras = format!(
                    "{}{}",
                    attr_num("id", id.index()),
                    attr_bool("is_align", *is_align)
                );
                self.node(path, "ExprSizeOf", expr_value.span, &extras);
                let child = format!("{}.ty", path);
                self.hir_type(module, &child, *ty);
            }
        }
    }

    fn hir_match_arm(&mut self, module: &hir::Module, path: &str, arm: &hir::MatchArm) {
        let span = module.pattern(arm.pattern).span;
        self.leaf(path, "MatchArm", span);
        let child = format!("{}.pattern", path);
        self.hir_pattern(module, &child, arm.pattern);
        if let Some(guard) = arm.guard {
            let child = format!("{}.guard", path);
            self.hir_expr(module, &child, guard);
        }
        let child = format!("{}.body", path);
        self.hir_expr(module, &child, arm.body);
    }

    fn hir_call_arg(&mut self, module: &hir::Module, path: &str, arg: &hir::CallArg) {
        match arg {
            hir::CallArg::Positional(value) => {
                let span = module.expr(*value).span;
                self.leaf(path, "CallArgPositional", span);
                let child = format!("{}.value", path);
                self.hir_expr(module, &child, *value);
            }
            hir::CallArg::Named {
                name,
                name_span,
                value,
            } => {
                let extras = format!(
                    "{}{}",
                    attr_str("name", name),
                    self.attr_span("name_span", *name_span)
                );
                self.node(path, "CallArgNamed", *name_span, &extras);
                let child = format!("{}.value", path);
                self.hir_expr(module, &child, *value);
            }
        }
    }

    fn hir_struct_literal_field(
        &mut self,
        module: &hir::Module,
        path: &str,
        field: &hir::StructLiteralField,
    ) {
        let extras = format!(
            "{}{}{}",
            attr_str("name", &field.name),
            self.attr_span("name_span", field.name_span),
            attr_bool("is_shorthand", field.is_shorthand)
        );
        self.node(path, "StructLiteralField", field.name_span, &extras);
        let child = format!("{}.value", path);
        self.hir_expr(module, &child, field.value);
    }
}

// ------------------------------------------------------------------ helpers

const HEX: &[u8; 16] = b"0123456789abcdef";

fn esc(text: &str) -> String {
    let mut output = String::with_capacity(text.len() + 8);
    for byte in text.bytes() {
        match byte {
            b'\\' => output.push_str("\\\\"),
            b'"' => output.push_str("\\\""),
            b'\n' => output.push_str("\\n"),
            b'\t' => output.push_str("\\t"),
            0x20..=0x7e => output.push(byte as char),
            _ => {
                output.push_str("\\x");
                output.push(HEX[(byte >> 4) as usize] as char);
                output.push(HEX[(byte & 0x0f) as usize] as char);
            }
        }
    }
    output
}

fn attr_str(key: &str, value: &str) -> String {
    format!(" {}=\"{}\"", key, esc(value))
}

fn attr_opt_str(key: &str, value: Option<&str>) -> String {
    match value {
        Some(value) => attr_str(key, value),
        None => format!(" {}=\"\"", key),
    }
}

fn attr_num(key: &str, value: usize) -> String {
    format!(" {}=\"{}\"", key, value)
}

fn attr_bool(key: &str, value: bool) -> String {
    if value {
        format!(" {}=\"1\"", key)
    } else {
        format!(" {}=\"0\"", key)
    }
}

fn path_span(path: &ast::Path) -> Span {
    match (path.first_segment_span(), path.last_segment_span()) {
        (Some(first), Some(last)) => Span::new(first.start, last.end),
        _ => Span::default(),
    }
}

fn vis_name(visibility: &ast::Visibility) -> &'static str {
    match visibility {
        ast::Visibility::Private => "private",
        ast::Visibility::Public => "public",
    }
}

fn receiver_name(kind: ast::ReceiverKind) -> &'static str {
    match kind {
        ast::ReceiverKind::ReadOnly => "readonly",
        ast::ReceiverKind::Mutable => "mutable",
        ast::ReceiverKind::Move => "move",
        ast::ReceiverKind::Exclusive => "exclusive",
        ast::ReceiverKind::Shared => "shared",
    }
}

fn binary_name(op: ast::BinaryOp) -> &'static str {
    match op {
        ast::BinaryOp::Assign => "Assign",
        ast::BinaryOp::OrOr => "OrOr",
        ast::BinaryOp::AndAnd => "AndAnd",
        ast::BinaryOp::BitOr => "BitOr",
        ast::BinaryOp::BitXor => "BitXor",
        ast::BinaryOp::BitAnd => "BitAnd",
        ast::BinaryOp::Shl => "Shl",
        ast::BinaryOp::Shr => "Shr",
        ast::BinaryOp::Add => "Add",
        ast::BinaryOp::Sub => "Sub",
        ast::BinaryOp::Mul => "Mul",
        ast::BinaryOp::Div => "Div",
        ast::BinaryOp::Rem => "Rem",
        ast::BinaryOp::EqEq => "EqEq",
        ast::BinaryOp::BangEq => "BangEq",
        ast::BinaryOp::Gt => "Gt",
        ast::BinaryOp::GtEq => "GtEq",
        ast::BinaryOp::Lt => "Lt",
        ast::BinaryOp::LtEq => "LtEq",
    }
}

fn unary_name(op: ast::UnaryOp) -> &'static str {
    match op {
        ast::UnaryOp::Not => "Not",
        ast::UnaryOp::BitNot => "BitNot",
        ast::UnaryOp::Neg => "Neg",
        ast::UnaryOp::Await => "Await",
        ast::UnaryOp::Spawn => "Spawn",
        ast::UnaryOp::Deref => "Deref",
        ast::UnaryOp::AddressOf => "AddressOf",
    }
}

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

const SHA256_H: [u32; 8] = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];

fn sha256_digest(bytes: &[u8]) -> [u8; 32] {
    let hex = sha256_hex(bytes);
    let mut digest = [0u8; 32];
    for (index, byte) in digest.iter_mut().enumerate() {
        let high = hex_digit(hex.as_bytes()[index * 2]);
        let low = hex_digit(hex.as_bytes()[index * 2 + 1]);
        *byte = (high << 4) | low;
    }
    digest
}

fn hex_digit(byte: u8) -> u8 {
    match byte {
        b'0'..=b'9' => byte - b'0',
        b'a'..=b'f' => byte - b'a' + 10,
        _ => 0,
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut state = SHA256_H;

    let mut padded: Vec<u8> = Vec::with_capacity(bytes.len() + 72);
    padded.extend_from_slice(bytes);
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    let bit_length = (bytes.len() as u64).wrapping_mul(8);
    padded.extend_from_slice(&bit_length.to_be_bytes());

    for chunk in padded.chunks_exact(64) {
        let mut schedule = [0u32; 64];
        for index in 0..16 {
            let offset = index * 4;
            schedule[index] = u32::from_be_bytes([
                chunk[offset],
                chunk[offset + 1],
                chunk[offset + 2],
                chunk[offset + 3],
            ]);
        }
        for index in 16..64 {
            let previous = schedule[index - 15];
            let smaller = schedule[index - 2];
            let s0 = previous.rotate_right(7) ^ previous.rotate_right(18) ^ (previous >> 3);
            let s1 = smaller.rotate_right(17) ^ smaller.rotate_right(19) ^ (smaller >> 10);
            schedule[index] = schedule[index - 16]
                .wrapping_add(s0)
                .wrapping_add(schedule[index - 7])
                .wrapping_add(s1);
        }

        let mut a = state[0];
        let mut b = state[1];
        let mut c = state[2];
        let mut d = state[3];
        let mut e = state[4];
        let mut f = state[5];
        let mut g = state[6];
        let mut h = state[7];

        for index in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let choose = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(choose)
                .wrapping_add(SHA256_K[index])
                .wrapping_add(schedule[index]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let majority = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(majority);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    }

    let mut output = String::with_capacity(64);
    for word in state {
        for shift in [24u32, 16, 8, 0] {
            let byte = ((word >> shift) & 0xff) as u8;
            output.push(HEX[(byte >> 4) as usize] as char);
            output.push(HEX[(byte & 0x0f) as usize] as char);
        }
    }
    output
}

// ------------------------------------------------------------- static tables

/// Every `ql_lexer::TokenKind`, in declaration order.
const ALL_TOKEN_KINDS: [lexer::TokenKind; 83] = [
    lexer::TokenKind::Eof,
    lexer::TokenKind::Ident,
    lexer::TokenKind::Int,
    lexer::TokenKind::String,
    lexer::TokenKind::FormatString,
    lexer::TokenKind::Package,
    lexer::TokenKind::Use,
    lexer::TokenKind::Pub,
    lexer::TokenKind::Const,
    lexer::TokenKind::Static,
    lexer::TokenKind::Let,
    lexer::TokenKind::Var,
    lexer::TokenKind::Fn,
    lexer::TokenKind::LegacyAsync,
    lexer::TokenKind::LegacyAwait,
    lexer::TokenKind::LegacySpawn,
    lexer::TokenKind::Defer,
    lexer::TokenKind::Return,
    lexer::TokenKind::Break,
    lexer::TokenKind::Continue,
    lexer::TokenKind::If,
    lexer::TokenKind::Else,
    lexer::TokenKind::Match,
    lexer::TokenKind::For,
    lexer::TokenKind::While,
    lexer::TokenKind::Loop,
    lexer::TokenKind::In,
    lexer::TokenKind::Where,
    lexer::TokenKind::Struct,
    lexer::TokenKind::Data,
    lexer::TokenKind::Enum,
    lexer::TokenKind::Trait,
    lexer::TokenKind::Impl,
    lexer::TokenKind::Extend,
    lexer::TokenKind::Type,
    lexer::TokenKind::Opaque,
    lexer::TokenKind::Extern,
    lexer::TokenKind::Unsafe,
    lexer::TokenKind::Is,
    lexer::TokenKind::As,
    lexer::TokenKind::Satisfies,
    lexer::TokenKind::NoneKw,
    lexer::TokenKind::TrueKw,
    lexer::TokenKind::FalseKw,
    lexer::TokenKind::SelfKw,
    lexer::TokenKind::MoveKw,
    lexer::TokenKind::LParen,
    lexer::TokenKind::RParen,
    lexer::TokenKind::LBrace,
    lexer::TokenKind::RBrace,
    lexer::TokenKind::LBracket,
    lexer::TokenKind::RBracket,
    lexer::TokenKind::Comma,
    lexer::TokenKind::Dot,
    lexer::TokenKind::DotDot,
    lexer::TokenKind::Colon,
    lexer::TokenKind::Semi,
    lexer::TokenKind::At,
    lexer::TokenKind::Arrow,
    lexer::TokenKind::FatArrow,
    lexer::TokenKind::Question,
    lexer::TokenKind::Eq,
    lexer::TokenKind::EqEq,
    lexer::TokenKind::Amp,
    lexer::TokenKind::AmpAmp,
    lexer::TokenKind::Pipe,
    lexer::TokenKind::PipePipe,
    lexer::TokenKind::Caret,
    lexer::TokenKind::Tilde,
    lexer::TokenKind::Bang,
    lexer::TokenKind::BangEq,
    lexer::TokenKind::Plus,
    lexer::TokenKind::Minus,
    lexer::TokenKind::Star,
    lexer::TokenKind::Slash,
    lexer::TokenKind::Percent,
    lexer::TokenKind::Lt,
    lexer::TokenKind::Gt,
    lexer::TokenKind::LtEq,
    lexer::TokenKind::GtEq,
    lexer::TokenKind::Shl,
    lexer::TokenKind::Shr,
    lexer::TokenKind::Underscore,
];

/// HIR structure inventory used by the `hir-schema` stage.
const HIR_SCHEMA: &str = r#"SCHEMA group="Module" field="package" type="Option<PackageDecl>"
SCHEMA group="Module" field="uses" type="Vec<UseDecl>"
SCHEMA group="Module" field="items" type="Vec<ItemId>"
SCHEMA group="Module" field="pattern_diagnostics" type="Vec<PatternLoweringDiagnostic>"
SCHEMA group="Function" field="span" type="Span"
SCHEMA group="Function" field="visibility" type="Visibility"
SCHEMA group="Function" field="is_async" type="bool"
SCHEMA group="Function" field="is_unsafe" type="bool"
SCHEMA group="Function" field="abi" type="Option<String>"
SCHEMA group="Function" field="generics" type="Vec<GenericParam>"
SCHEMA group="Function" field="name" type="String"
SCHEMA group="Function" field="name_span" type="Span"
SCHEMA group="Function" field="params" type="Vec<Param>"
SCHEMA group="Function" field="return_type" type="Option<TypeId>"
SCHEMA group="Function" field="where_clause" type="Vec<WherePredicate>"
SCHEMA group="Function" field="body" type="Option<BlockId>"
SCHEMA group="Param" variant="Regular" payload="RegularParam"
SCHEMA group="Param" variant="Receiver" payload="ReceiverParam"
SCHEMA group="RegularParam" field="name" type="String"
SCHEMA group="RegularParam" field="name_span" type="Span"
SCHEMA group="RegularParam" field="ty" type="TypeId"
SCHEMA group="RegularParam" field="is_borrow" type="bool"
SCHEMA group="RegularParam" field="default" type="Option<ExprId>"
SCHEMA group="ReceiverParam" field="kind" type="ReceiverKind"
SCHEMA group="ReceiverParam" field="span" type="Span"
SCHEMA group="GenericParam" field="name" type="String"
SCHEMA group="GenericParam" field="name_span" type="Span"
SCHEMA group="GenericParam" field="bounds" type="Vec<Path>"
SCHEMA group="WherePredicate" field="target" type="TypeId"
SCHEMA group="WherePredicate" field="bounds" type="Vec<Path>"
SCHEMA group="Global" field="span" type="Span"
SCHEMA group="Global" field="visibility" type="Visibility"
SCHEMA group="Global" field="name" type="String"
SCHEMA group="Global" field="name_span" type="Span"
SCHEMA group="Global" field="ty" type="TypeId"
SCHEMA group="Global" field="value" type="ExprId"
SCHEMA group="Struct" field="span" type="Span"
SCHEMA group="Struct" field="visibility" type="Visibility"
SCHEMA group="Struct" field="is_extern" type="bool"
SCHEMA group="Struct" field="is_data" type="bool"
SCHEMA group="Struct" field="name" type="String"
SCHEMA group="Struct" field="name_span" type="Span"
SCHEMA group="Struct" field="generics" type="Vec<GenericParam>"
SCHEMA group="Struct" field="fields" type="Vec<Field>"
SCHEMA group="Field" field="is_pub" type="bool"
SCHEMA group="Field" field="name" type="String"
SCHEMA group="Field" field="name_span" type="Span"
SCHEMA group="Field" field="ty" type="TypeId"
SCHEMA group="Field" field="default" type="Option<ExprId>"
SCHEMA group="Enum" field="span" type="Span"
SCHEMA group="Enum" field="visibility" type="Visibility"
SCHEMA group="Enum" field="is_extern" type="bool"
SCHEMA group="Enum" field="name" type="String"
SCHEMA group="Enum" field="name_span" type="Span"
SCHEMA group="Enum" field="generics" type="Vec<GenericParam>"
SCHEMA group="Enum" field="variants" type="Vec<EnumVariant>"
SCHEMA group="EnumVariant" field="name" type="String"
SCHEMA group="EnumVariant" field="name_span" type="Span"
SCHEMA group="EnumVariant" field="fields" type="VariantFields"
SCHEMA group="VariantFields" variant="Unit" payload=""
SCHEMA group="VariantFields" variant="Tuple" payload="Vec<TypeId>"
SCHEMA group="VariantFields" variant="Struct" payload="Vec<Field>"
SCHEMA group="Trait" field="span" type="Span"
SCHEMA group="Trait" field="visibility" type="Visibility"
SCHEMA group="Trait" field="name" type="String"
SCHEMA group="Trait" field="name_span" type="Span"
SCHEMA group="Trait" field="generics" type="Vec<GenericParam>"
SCHEMA group="Trait" field="methods" type="Vec<Function>"
SCHEMA group="Impl" field="span" type="Span"
SCHEMA group="Impl" field="generics" type="Vec<GenericParam>"
SCHEMA group="Impl" field="trait_ty" type="Option<TypeId>"
SCHEMA group="Impl" field="target" type="TypeId"
SCHEMA group="Impl" field="where_clause" type="Vec<WherePredicate>"
SCHEMA group="Impl" field="methods" type="Vec<Function>"
SCHEMA group="Extend" field="span" type="Span"
SCHEMA group="Extend" field="generics" type="Vec<GenericParam>"
SCHEMA group="Extend" field="target" type="TypeId"
SCHEMA group="Extend" field="where_clause" type="Vec<WherePredicate>"
SCHEMA group="Extend" field="methods" type="Vec<Function>"
SCHEMA group="TypeAlias" field="span" type="Span"
SCHEMA group="TypeAlias" field="visibility" type="Visibility"
SCHEMA group="TypeAlias" field="is_opaque" type="bool"
SCHEMA group="TypeAlias" field="name" type="String"
SCHEMA group="TypeAlias" field="name_span" type="Span"
SCHEMA group="TypeAlias" field="generics" type="Vec<GenericParam>"
SCHEMA group="TypeAlias" field="ty" type="TypeId"
SCHEMA group="ExternBlock" field="span" type="Span"
SCHEMA group="ExternBlock" field="visibility" type="Visibility"
SCHEMA group="ExternBlock" field="abi" type="String"
SCHEMA group="ExternBlock" field="functions" type="Vec<Function>"
SCHEMA group="Type" field="span" type="Span"
SCHEMA group="Type" field="kind" type="TypeKind"
SCHEMA group="TypeKind" variant="Pointer" payload="{is_const:bool,inner:TypeId}"
SCHEMA group="TypeKind" variant="Array" payload="{element:TypeId,len:ArrayLen}"
SCHEMA group="TypeKind" variant="Named" payload="{path:Path,args:Vec<TypeId>}"
SCHEMA group="TypeKind" variant="Tuple" payload="Vec<TypeId>"
SCHEMA group="TypeKind" variant="Callable" payload="{params:Vec<TypeId>,ret:TypeId}"
SCHEMA group="ArrayLen" variant="Known" payload="usize"
SCHEMA group="ArrayLen" variant="Generic" payload="String"
SCHEMA group="PatternLoweringDiagnostic" field="span" type="Span"
SCHEMA group="PatternLoweringDiagnostic" field="message" type="String"
SCHEMA group="FunctionRef" variant="Item" payload="ItemId"
SCHEMA group="FunctionRef" variant="TraitMethod" payload="{item:ItemId,index:usize}"
SCHEMA group="FunctionRef" variant="ImplMethod" payload="{item:ItemId,index:usize}"
SCHEMA group="FunctionRef" variant="ExtendMethod" payload="{item:ItemId,index:usize}"
SCHEMA group="FunctionRef" variant="ExternBlockMember" payload="{block:ItemId,index:usize}"
SCHEMA group="Block" field="span" type="Span"
SCHEMA group="Block" field="statements" type="Vec<StmtId>"
SCHEMA group="Block" field="tail" type="Option<ExprId>"
SCHEMA group="Stmt" field="span" type="Span"
SCHEMA group="Stmt" field="kind" type="StmtKind"
SCHEMA group="StmtKind" variant="Let" payload="{mutable:bool,pattern:PatternId,ty:Option<TypeId>,value:ExprId}"
SCHEMA group="StmtKind" variant="Return" payload="Option<ExprId>"
SCHEMA group="StmtKind" variant="Defer" payload="ExprId"
SCHEMA group="StmtKind" variant="Break" payload=""
SCHEMA group="StmtKind" variant="Continue" payload=""
SCHEMA group="StmtKind" variant="While" payload="{condition:ExprId,body:BlockId}"
SCHEMA group="StmtKind" variant="Loop" payload="{body:BlockId}"
SCHEMA group="StmtKind" variant="For" payload="{is_await:bool,pattern:PatternId,iterable:ExprId,body:BlockId}"
SCHEMA group="StmtKind" variant="Expr" payload="{expr:ExprId,terminated:bool}"
SCHEMA group="Pattern" field="span" type="Span"
SCHEMA group="Pattern" field="kind" type="PatternKind"
SCHEMA group="PatternKind" variant="Binding" payload="LocalId"
SCHEMA group="PatternKind" variant="Tuple" payload="Vec<PatternId>"
SCHEMA group="PatternKind" variant="Array" payload="Vec<PatternId>"
SCHEMA group="PatternKind" variant="Path" payload="Path"
SCHEMA group="PatternKind" variant="TupleStruct" payload="{path:Path,items:Vec<PatternId>}"
SCHEMA group="PatternKind" variant="Struct" payload="{path:Path,fields:Vec<PatternField>,has_rest:bool}"
SCHEMA group="PatternKind" variant="Integer" payload="String"
SCHEMA group="PatternKind" variant="String" payload="String"
SCHEMA group="PatternKind" variant="Bool" payload="bool"
SCHEMA group="PatternKind" variant="NoneLiteral" payload=""
SCHEMA group="PatternKind" variant="Wildcard" payload=""
SCHEMA group="PatternField" field="name" type="String"
SCHEMA group="PatternField" field="name_span" type="Span"
SCHEMA group="PatternField" field="pattern" type="PatternId"
SCHEMA group="PatternField" field="is_shorthand" type="bool"
SCHEMA group="Expr" field="span" type="Span"
SCHEMA group="Expr" field="kind" type="ExprKind"
SCHEMA group="ExprKind" variant="Name" payload="String"
SCHEMA group="ExprKind" variant="Integer" payload="String"
SCHEMA group="ExprKind" variant="String" payload="{value:String,is_format:bool}"
SCHEMA group="ExprKind" variant="Bool" payload="bool"
SCHEMA group="ExprKind" variant="NoneLiteral" payload=""
SCHEMA group="ExprKind" variant="Tuple" payload="Vec<ExprId>"
SCHEMA group="ExprKind" variant="Array" payload="Vec<ExprId>"
SCHEMA group="ExprKind" variant="RepeatArray" payload="{value:ExprId,len:ArrayLen,len_span:Span}"
SCHEMA group="ExprKind" variant="Block" payload="BlockId"
SCHEMA group="ExprKind" variant="Unsafe" payload="BlockId"
SCHEMA group="ExprKind" variant="Go" payload="ExprId"
SCHEMA group="ExprKind" variant="Scope" payload="BlockId"
SCHEMA group="ExprKind" variant="If" payload="{condition:ExprId,then_branch:BlockId,else_branch:Option<ExprId>}"
SCHEMA group="ExprKind" variant="Match" payload="{value:ExprId,arms:Vec<MatchArm>}"
SCHEMA group="ExprKind" variant="Closure" payload="{is_move:bool,params:Vec<LocalId>,body:ExprId}"
SCHEMA group="ExprKind" variant="Call" payload="{callee:ExprId,args:Vec<CallArg>}"
SCHEMA group="ExprKind" variant="Member" payload="{object:ExprId,field:String,field_span:Span}"
SCHEMA group="ExprKind" variant="Bracket" payload="{target:ExprId,items:Vec<ExprId>}"
SCHEMA group="ExprKind" variant="StructLiteral" payload="{path:Path,fields:Vec<StructLiteralField>}"
SCHEMA group="ExprKind" variant="Binary" payload="{left:ExprId,op:BinaryOp,right:ExprId}"
SCHEMA group="ExprKind" variant="Unary" payload="{op:UnaryOp,expr:ExprId}"
SCHEMA group="ExprKind" variant="Question" payload="ExprId"
SCHEMA group="ExprKind" variant="Cast" payload="{expr:ExprId,ty:TypeId}"
SCHEMA group="ExprKind" variant="SizeOf" payload="{ty:TypeId,is_align:bool}"
SCHEMA group="MatchArm" field="pattern" type="PatternId"
SCHEMA group="MatchArm" field="guard" type="Option<ExprId>"
SCHEMA group="MatchArm" field="body" type="ExprId"
SCHEMA group="CallArg" variant="Positional" payload="ExprId"
SCHEMA group="CallArg" variant="Named" payload="{name:String,name_span:Span,value:ExprId}"
SCHEMA group="StructLiteralField" field="name" type="String"
SCHEMA group="StructLiteralField" field="name_span" type="Span"
SCHEMA group="StructLiteralField" field="value" type="ExprId"
SCHEMA group="StructLiteralField" field="is_shorthand" type="bool"
SCHEMA group="Local" field="name" type="String"
SCHEMA group="Local" field="span" type="Span"
SCHEMA group="Local" field="ty" type="Option<TypeId>"
SCHEMA_ID name="ItemId"
SCHEMA_ID name="TypeId"
SCHEMA_ID name="BlockId"
SCHEMA_ID name="StmtId"
SCHEMA_ID name="PatternId"
SCHEMA_ID name="ExprId"
SCHEMA_ID name="LocalId"
SCHEMA_ARENA name="items" element="Item"
SCHEMA_ARENA name="types" element="Type"
SCHEMA_ARENA name="blocks" element="Block"
SCHEMA_ARENA name="stmts" element="Stmt"
SCHEMA_ARENA name="patterns" element="Pattern"
SCHEMA_ARENA name="exprs" element="Expr"
SCHEMA_ARENA name="locals" element="Local"
"#;
