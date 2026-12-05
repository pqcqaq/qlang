# 实现算法与分层边界

## 文档范围

这页记录当前代码实际采用的算法、每层的输入输出，以及新功能应该接入的位置。

未支持的形状一律写“未支持”并给出边界。已落地能力都给出 `path:line` 作为证据。

## 端到端实现总览

| 子系统 | 当前输入 | 当前输出 | 核心算法 | 当前稳定边界 |
| --- | --- | --- | --- | --- |
| `ql-span` | 原始 byte offset | `Span` 与行列换算 | 纯定位数据结构 | 不承载词法或语义逻辑 |
| `ql-lexer` | 源码字符串 | token 流 + recoverable lex errors | 单游标字符扫描 | 只做词法切分 |
| `ql-ast` | — | 直接带 span 的语法树 | 数据结构定义 | 保留源码表面结构 |
| `ql-parser` | 源码字符串 | AST + parser diagnostics | 手写递归下降 + precedence climbing + postfix loop | item / expr / pattern / stmt 分治 |
| `ql-diagnostics` | 各层 diagnostics | 统一文本渲染 | span 定位 + primary label 先行 | 诊断模型独立于前端和后端 |
| `ql-fmt` | AST | 稳定格式化文本 | AST 定向 pretty-print | 不依赖 resolve / typeck |
| `ql-hir` | AST | arena-backed HIR | 结构化 lowering + 语法糖正规化 | 只做语义前置正规化，不做求解 |
| `ql-resolve` | HIR | scope graph + resolution map + 保守诊断 | 先 seed，再按 lexical scope 递归解析 | 值/类型命名空间分离，只绑 root |
| `ql-typeck` | HIR + resolution | first-pass types + semantic diagnostics | 结构化递归检查 + `unknown` 受控退化 | 不做完整约束求解 |
| `ql-analysis` | 源码 | 聚合分析快照 | 顺序编排 + 双阶段 query index | CLI/LSP 共用分析入口 |
| `ql-project` | manifest path + 包/工作区根 | manifest graph + `.qi` 状态 + 接口摘要 | TOML 解析 + 源码发现 + 接口渲染 | 不复制语言语义，只依赖 `ql-ast` / `ql-lexer` / `ql-parser` |
| `ql-mir` | HIR + resolution + typeck | 结构化 MIR body | 显式 CFG lowering + local/scope/cleanup 分配 | 为 ownership / codegen 提供中层 |
| `ql-borrowck` | MIR + HIR/type info | ownership facts + diagnostics | worklist 前向数据流 | 聚焦 moved-vs-usable 与 cleanup/capture 事实 |
| `ql-runtime` | — | runtime capability 与 hook 契约 | 纯数据表 | 只声明 ABI，不实现运行时 |
| `ql-codegen-llvm` | HIR + MIR + resolution + typeck + hook 签名 | 文本 LLVM IR 或 codegen diagnostics | 受控子集 lowering 到 IR 文本 | 不链接 libLLVM |
| `ql-driver` | 文件路径 + build/ffi options | `.ll` / `.o` / `.exe` / `.dll` / `.a` / `.h` | 分析编排 + 外部工具链调用 + C surface 投影 | CLI 不直接碰构建细节 |
| `ql-cli` | 命令行参数 | 文本输出 / 进程退出码 | 薄分发层 | 不重复实现 analysis/build logic |
| `ql-lsp` | 文档文本 + LSP 请求 | diagnostics / hover / definition / references / rename | 文档缓存 + analysis 重算 + 协议桥接 | 不复制编译器语义 |

外部依赖只有三处，其余 crate 只依赖仓内 crate。
`toml` / `serde_json`：`ql-cli`、`ql-project`。
`tokio` / `tower-lsp`：`ql-lsp`（`tower` / `futures-util` 仅在 dev-dependencies）。
没有任何 LLVM 绑定。

## 前端基础层

### Span And Source Mapping

`ql-span` 是前端与工具层共享的最底层定位抽象。

- `Span { start, end }` 统一用 byte offset（`crates/ql-span/src/types.rs:4`）。
- `len` / `is_empty` / `contains` 是仅有的区间操作（`crates/ql-span/src/types.rs:14-24`）。
- 行列换算已存在：`LineIndex::new` 记录每行起点，`line_col` 用 `partition_point` 找行号（`crates/ql-span/src/types.rs:39`、`:51`）。
- `locate(source, span)` 返回带行列的 `SourceLocation`（`crates/ql-span/src/lookup.rs:3`）。

内部各层始终用 byte offset。行列换算只在两个边界发生。

- diagnostics 渲染走 `ql_span::locate`（`crates/ql-diagnostics/src/render.rs:30`）。
- LSP 桥接用自己的 `line_starts`（`crates/ql-lsp/src/bridge.rs:2172`）与 UTF-16 换算（`crates/ql-lsp/src/bridge.rs:51` 的 `position_to_offset` 为换算入口）。

### Lexer

当前 lexer 是手写单游标扫描器，不依赖生成器（`crates/ql-lexer/src/lexer.rs`）。

核心算法：

1. `Lexer::new` 用 `char_indices()` 预先拿到 `(offset, char)` 序列（`crates/ql-lexer/src/lexer.rs:21`）。
2. `lex_all` 按当前字符分派，空白直接跳过（`:26`、`:31`）。
3. `//` 行注释到行尾，`/* */` 块注释未闭合时报 `unterminated block comment`（`:37-66`）。
4. `f"` 进 format 字符串分支，`"` 进普通字符串分支（`:69`、`:77`）。
5. 数字进 `lex_number`（`:378`），标识符与关键字进 `lex_ident_or_keyword`（`:435`）。
6. 反引号进 escaped identifier 分支（`:343`）。
7. 其余符号按单字符或双字符分派。
8. 词法错误只记录不终止。结束时总追加一个 `Eof` token（`:294`）。

数据结构：

- `Token { kind, text, span }`（`crates/ql-lexer/src/token.rs:7`）。
- `LexError { message, span }`（`crates/ql-lexer/src/token.rs:15`）。
- `TokenKind` 是手写枚举（`crates/ql-lexer/src/token.rs:22`），`FormatString` 与 `String` 并列（`:27`）。

未支持的边界：

- lexer 不做缩进语义。
- lexer 不拆插值片段：`FormatString` 只保存整段源文本（`crates/ql-lexer/src/lexer.rs:318` 的 `lex_string` 在 `:329` 取 `self.source[content_start..end]`，实测于 2026-12-02）。
- lexer 不产出宏 token tree。

### Parser

当前 parser 是手写递归下降，表达式部分用 precedence climbing 加 postfix loop（`crates/ql-parser/src/parser/`）。

核心算法：

1. 入口是 `parse_source`，返回 `Result<Module, Vec<ParseError>>`（`crates/ql-parser/src/parser/mod.rs:13`）。
2. `parse_interface_source` 是同一套 parser 的接口文件入口（`crates/ql-parser/src/parser/mod.rs:18`）。
3. 表达式先走 `parse_binary_expr(min_prec, mode)`（`crates/ql-parser/src/parser/expr.rs:105`）。
4. 循环里按当前 token 得 `(op, prec, right_assoc)`：`=` 为 1 且右结合，`||` 2，`&&` 3，`==`/`!=` 4，比较 5，加减 6，乘除取余 7。
5. `prec < min_prec` 时跳出；否则按 `prec` 或 `prec + 1` 递归（`:105-150`）。
6. postfix 由 `parse_postfix_expr` 循环吸收 call、member、bracket、后缀 `?` 与 struct literal（`:280-360`）。
7. prefix 由 `parse_prefix_expr` 处理（`:152`）。
8. 结构体字面量歧义由 `StructLiteralMode` 控制：`Allow` 与 `HeadProjected` 两种（`:8-11`）。
9. `parse_expr` 用 `Allow`，`parse_head_expr` 用 `HeadProjected`（`:14`、`:18`）。
10. `if` 条件与 match scrutinee 走 `HeadProjected`（`:40`、`:69`）。
11. `while` 条件与 `for` iterable 都调用 `parse_head_expr`（`crates/ql-parser/src/parser/stmt.rs:80`、`:104`）。`parse_head_expr` 内部用 `StructLiteralMode::HeadProjected`，见 `crates/ql-parser/src/parser/expr.rs:18-20`。
12. `HeadProjected` 下先试吃 struct literal，后面没有 `.` 或 `[` 就回滚（`:361-370`）。
13. `parse_paren_or_closure` 也是回溯点：closure 解析失败就回滚，按括号表达式重解析（`:219-232`）。
14. `looks_like_struct_literal` 只看 `{` 后两个 token（`:554-566`）。

数据与约束：

- AST 节点全部带 span（`crates/ql-ast/src/expr.rs:10-11` 的 `pub struct Expr { pub span: Span, .. }`，实测于 2026-12-02）。
- declaration name、generic param、param、pattern field、struct literal field、named call arg、closure param 都保留精确 name span。
- 语法树保留接近源码的表面结构，方便 formatter 与 parser diagnostics。

未支持的边界：parser 不做语义恢复、不做宏展开、不做 desugaring。

### Diagnostics Renderer

`ql-diagnostics` 是独立 crate，各层只构造 `Diagnostic` 与 `Label`（`crates/ql-diagnostics/src/diagnostic.rs:23`、`:51`）。

渲染算法：

1. `render_diagnostics(path, source, diagnostics)` 逐条渲染（`crates/ql-diagnostics/src/render.rs:7`）。
2. 头部位置取第一个 primary label 的 span，没有 label 时退化为空 span（`:18-29`）。
3. 头行格式为 `severity: path:line:column: message`（`:32-39`）。
4. 每个 label 用 `slice_for_line` 取源码行打印（`:44-56`）。
5. CLI 与测试消费同一份渲染结果。

### Formatter

`ql-fmt` 仍是 AST 定向格式化，不做语义分析后再格式化。

- `format_source` 源码直通（`crates/ql-fmt/src/entry.rs:10`）。
- `format_module` 递归 item / type / stmt / pattern / expr（`crates/ql-fmt/src/entry.rs:15`）。
- 只输出单一风格，不提供样式选项。
- 依赖语法，不依赖 resolve / typeck。

## 语义前端层

### HIR Lowering

`ql-hir` 把 AST 整理成稳定、可引用、适合后续语义层消费的结构。

- 入口 `lower_module(ast) -> Module`（`crates/ql-hir/src/lower.rs:12`）。
- `Module` 为 item / type / block / stmt / pattern / expr / local 各存一个 arena（`crates/ql-hir/src/node.rs:19-30`）。
- `Lowerer` 顺序遍历 module，逐项进 `lower_item`（`crates/ql-hir/src/lower.rs:16`、`:39`）。
- 每个节点拿到稳定 ID，`LocalId` 在 lowering 时就建立。
- 语法糖在这里做第一层正规化：结构体 pattern shorthand 补成 binding pattern，字面量 shorthand 补成 `Name("field")`（`:400`、`:444`、`:556`）。
- 节点保留 span，并额外保留更精确的 name span。

HIR 不做名称解析与约束求解。查询系统与增量分析要能拆走，前提是 HIR 只正规化不求解。

### Name Resolution

`ql-resolve` 构建 lexical scope graph 与 resolution map，查找逻辑不散落进 type checker。

- 入口 `resolve_module(module) -> ResolutionMap`（`crates/ql-resolve/src/resolver.rs:16`）。
- `resolve()` 顺序固定：`seed_builtins` → `seed_imports` → `seed_top_level_items` → 逐项 `resolve_item`（`:51`、`:61`、`:71`、`:86`、`:158`）。
- `seed_imports` 把 import 构建成 source-backed `ImportBinding`，支持 `use ...::{a, b}` 分组与直接导入。
- `seed_top_level_items` 让 function 只进值命名空间，const/static 进值项，struct 同时进类型与值。
- 进入 function、block、closure、match arm、for-loop 时创建子 scope。
- `ResolutionMap` 字段（`crates/ql-resolve/src/map.rs:12-26`）：
  - `scopes`、`value_paths`、`type_paths`、`pattern_paths`、`struct_literal_paths`。
  - 每个语法范围各有一张 scope 表。
  - 另有 `async_function_scopes` 标记 async 函数体作用域。

当前保守策略：

- path 只绑定首段：`lookup_value_path` / `lookup_type_path` 只取 `segments.first()`（`crates/ql-resolve/src/resolver.rs:837-842` 的 `lookup_value_path`、`:843-848` 的 `lookup_type_path`，实测于 2026-12-02）。
- 代码注释也写明“intentionally conservative today”（`crates/ql-resolve/src/map.rs:32`，实测于 2026-12-02）。
- 未解析诊断只在单段 path root 命中时报：类型位置（`crates/ql-resolve/src/resolver.rs:502-506`）、path pattern（`:592-598`，另见 `:604` 的 `TupleStruct` 与 `:616` 的 `Struct`）、struct literal（`:749-757`，实测于 2026-12-02）。
- 多段 path 的未解析不报，避免 import / module / prelude 规则未定前产生假阳性。
- 裸 `Name` 表达式只有一段，查不到时仍报 `unresolved`（`:675-678` 的 `unresolved_value_diagnostic`，实测于 2026-12-02）。
- `self` 在 receiver 作用域外使用报专门诊断（`:671-674` 与 `:801-804` 的 `invalid_self_diagnostic`，实测于 2026-12-02）。

`ql-typeck`、`ql-analysis`、`ql-lsp` 都消费同一份 resolution 结果，不重复遍历。

### First-pass Type Checking

`ql-typeck` 是真实的类型检查层，仍保持 first-pass 定位。

- `analyze_module` = `typing::analyze_module` + `duplicates::check_module`（`crates/ql-typeck/src/checker.rs:215`，实测于 2026-12-02）。
- `check_module` 只是 `analyze_module(...).into_diagnostics()` 的薄包装，丢掉 query 数据（`crates/ql-typeck/src/checker.rs:210`，实测于 2026-12-02）。
主流程分四步（`crates/ql-typeck/src/typing.rs:133` 的 `analyze_module`，实测于 2026-12-02）：

1. `typing::analyze_module` 建 checker。
2. `check_module` 逐 item 走 `check_function`，记返回类型、参数类型与 `self_type`（`:330`、`:394`）。
3. `check_block` 线性检查，产出 block tail 类型（`:521`）。
4. `check_expr(expr, expected)` 递归分派（`:677`）。

结果写入 `TypeckResult`（`crates/ql-typeck/src/checker.rs:128-138`，实测于 2026-12-02）。
- `TypeckResult` 字段：`diagnostics`、`expr_types`、`pattern_types`、`local_types`、`member_targets`。
- 字段为 private，只经 `expr_ty` / `pattern_ty` / `local_ty` / `member_target` 读（`:149-162`，实测于 2026-12-02）。
- `member_targets` 记录 field / method 的真实目标，后续 query 直接复用。
- HIR 类型投影用 `lower_type(module, resolution, type_id)`（`crates/ql-typeck/src/types.rs:310`，实测于 2026-12-02）。

类型合流规则：

- `value_compatible` 判定 expected 与 actual 兼容（`crates/ql-typeck/src/typing.rs:222`，递归内核 `value_compatible_inner` 在 `:266`，实测于 2026-12-02）。
- `unify_branch_types` 两侧兼容时取非 `unknown` 的一侧；不兼容时报 `... must produce a consistent type, found ...` 并返回 `Ty::Unknown`（`:4063`，消息模板在 `:4069`）。
- `unify_flowing_branch_types` 额外看两侧是否 falls through，决定结果取左、右还是 `Void`（`:4079`）。
- 无法可靠建模处退化为 `Ty::Unknown`，已落地的诊断照常给出。

已实际执行的检查：

- 返回值类型、`if` / `while` / match guard 的 `Bool` 条件。
- callable arity 与实参类型、closure 对 expected callable type。
- tuple 解构 arity、fixed array `[T; N]` 长度、数组字面量元素推断。
- array / tuple 索引类型与 tuple 越界。
- 相等比较操作数兼容、可变绑定与非绑定赋值目标。
- struct literal 字段存在性与类型、非法 struct-literal root、非法 projection receiver。
- struct member 存在性、ambiguous method。
- 非法 pattern root、path-pattern root、const/static path-pattern 折叠、pattern root 与字面量兼容。
- 调用非 callable。

未支持的边界：

- 不假装实现完整约束求解；泛型实参推断与 trait 约束仍在推进。
- 深层 module-path、cross-file 语义仍按“未支持”处理，不升级成硬错误。

### Unified Analysis And Query Index

`ql-analysis` 是 CLI 与 LSP 共用的分析总入口。

`analyze_source(source)` 的编排顺序固定（函数体在 `crates/ql-analysis/src/package.rs:32-38`，实测于 2026-12-02）：

1. `parse_source`，失败直接返回 diagnostics。
2. `lower_module`。
3. `resolve_module`。
4. `analyze_types`，即 `ql-typeck::analyze_module` 的别名（`crates/ql-analysis/src/package.rs:19`）。
5. `lower_mir_with_typeck`。
6. `analyze_borrowck`。
7. `QueryIndex::build`。
8. `collect_runtime_requirements` 收集 async 相关 runtime 需求。
9. 合并 resolution / typeck / borrowck diagnostics，返回 `Analysis`。

`Analysis` 持有九项：ast、hir、mir、resolution、typeck、borrowck、index、runtime_requirements、diagnostics（`crates/ql-analysis/src/types.rs:22`）。
前三层结果是 ast、hir、mir，语义层结果是 resolution、typeck、borrowck。

- `analyze_package` 读 manifest 后逐文件分析（`crates/ql-analysis/src/package.rs:110`，实测于 2026-12-02）。
- `render_mir` / `render_borrowck` 供 `ql mir` / `ql ownership` 使用（`crates/ql-analysis/src/analysis_queries.rs:286`、`:290`）。

`QueryIndex` 是双阶段索引（`crates/ql-analysis/src/query.rs:264`）：

1. `index_definitions` 先登记 item、function、param、generic、self、local 的定义位置（`:908`）。
2. 再登记 struct field completion root、async context、loop control context 与 completion 支持数据。
3. `index_uses` 遍历 type / pattern / expr，把 use-site 映射到已登记 symbol（`:939`）。
4. occurrence 按 `(span.len(), span.start, span.end)` 排序，查询时最窄 span 优先命中（`:823`）。
5. `occurrence_at` 用 `span.contains(offset)` 取首个命中（`:605`）。

`SymbolKey` 的取值原则：

- item / extern function / variant / field / method / local / param / generic / receiver `self` 用真实语义 ID。
- 没有可解析语义 ID 的定义点退化为 `DefinitionSpan`。
- import alias 用 source-backed `ImportBinding`。
- builtin type 用可稳定分组的轻量 key。

查询入口都在 `Analysis` 上（`crates/ql-analysis/src/analysis_queries.rs:32-290`）：
`symbol_at`、`hover_at`、`definition_at`、`references_at`、`completions_at`。
另外五个：`call_hierarchy_item_at`、`type_hierarchy_item_at`、`prepare_rename_at`、`rename_at`、`semantic_tokens`。

rename 算法建立在同一套 occurrence 之上（`crates/ql-analysis/src/query.rs:461`、`:474`）：

1. 用 `occurrence_at` 找当前最窄命中。
2. 只放行引用面已证明稳定的 symbol kind。
3. 新名字先过 lexer 级标识符校验；裸关键字直接拒绝，需要时要求转义标识符。
4. 复用同一 `SymbolKey` 收集同文件 occurrence，按源码顺序产出 text edit。
5. 目标是 local struct field 时，把 shorthand 字面量与 pattern 改写为显式标签。
6. 从 shorthand token 发起且绑定到可改名的 symbol 时，同样改写成 `field_label: new_name`。

可以 rename 的对象：type alias、struct、enum、trait、function、const、static。
还可以是：variant、field、唯一 candidate 的 method、local、parameter、generic、import。

刻意不开放 rename 的对象：

- ambiguous method / member surface。
- receiver `self`。
- builtin type。
- 从 shorthand struct field token 本身发起的 field rename。
- cross-file symbol。

`Analysis::completions_at` 按三层依次尝试（`crates/ql-analysis/src/analysis_queries.rs:250-255`）：

1. `semantic_completions_at`：已解析的 member 与 enum variant path（`crates/ql-analysis/src/query.rs:537`）。
2. `local_struct_field_completions_at`：struct literal / pattern 上按 root 类型列字段（`crates/ql-analysis/src/analysis_queries.rs:273`）。
3. `lexical_completions_at`：同文件 lexical scope 兜底（`crates/ql-analysis/src/query.rs:542`）。

lexical 层的算法（`crates/ql-analysis/src/query.rs:542-571`）：

1. 建 site 时记录 `CompletionSite { span, scope, namespace }`（`:700-704`）。
2. 同时把该 scope 的 value / type binding 预先映射成 `SymbolData`（`:711-715`）。
3. 查询时取覆盖当前位置的最窄 site，同宽时按 namespace 秩排出 value 优先（`completion_site_at`，`:619-631`、`:3418-3422`）。
4. 沿 `parent` 收集可见 binding，用名字去重以保 shadowing（`:548-559`）。
5. 结果按 label、detail 排序（`:565-569`）。

completion 的未支持边界：

- 只覆盖同文件 lexical scope、已解析 member token、已解析 enum variant path。
- 不为 ambiguous member、parse error、incomplete member token 伪造结果。
- 不做 cross-file / package-indexed completion。

semantic tokens 直接投影 occurrence（`crates/ql-analysis/src/query.rs:588`）：

1. 取 occurrence 的 `span` 与 `SymbolKind` 组成 `SemanticTokenOccurrence`。
2. 按 `(span.start, span.end, kind)` 排序，再按 `(span, kind)` 去重。
3. LSP bridge 把 `SymbolKind` 映射到固定 legend。
4. 编码为 delta line / delta start 序列。

未支持边界：unresolved、ambiguous、parse-error token 不产语义高亮；跨文件分类为未支持。

## 中层表示与所有权分析

### MIR Lowering

`ql-mir` 是 Qlang 自己的结构化中层，不是 LLVM IR 的薄壳。

- `lower_module(hir, resolution)` 为入口，`lower_module_with_typeck` 额外携带 typeck 结果（`crates/ql-mir/src/lower.rs:18`、`:23`）。
- `BodyBuilder::lower()` 顺序固定（`crates/ql-mir/src/lower.rs:854`）：
  1. 分配 Function scope。
  2. 新建 entry 与 return block。
  3. 分配 `$return` local，`LocalOrigin::ReturnSlot`（`:863`）。
  4. return block 直接挂 `TerminatorKind::Return`。
  5. `lower_params` 把 param 与 `self` 绑到 local（`:902`）。
  6. 函数体走 `lower_scoped_block`（`:1008`）。
- 语句与表达式分四个入口：`lower_stmt`、`lower_expr_to_operand`（`:1096`、`:1345`）。
- 另两个写入入口是 `lower_expr_into_target`、`lower_expr_to_place`（`:1731`、`:1914`）。
- 需要中间值时分配 temp local。
- `defer` 记为 cleanup registration：`crates/ql-mir/src/lower.rs:1164` 的 `alloc_cleanup` + `:1167` 的 `CleanupKind::Defer { expr }`（`实测于 2026-12-02`）。（旧版记的 `crates/ql-mir/src/module.rs:160` 今天是 `fn scope_exit_has_work`，cleanup 种类判定在 `module.rs:148-149`。）
- `alloc_cleanup` 分配 `CleanupAction { kind, span }`，`kind` 是 `CleanupKind` 的一个臂（`crates/ql-mir/src/scope.rs:27-32`、`:34-45`；今天有 `Defer { expr }` 与 `Drop { local }` 两臂）。
- 随后插 `StatementKind::RegisterCleanup`（`crates/ql-mir/src/decl.rs:67`）。
- scope 退出由 `emit_scope_exit` 处理（`crates/ql-mir/src/lower.rs:2874`）：先倒序跑 `cleanups`（`:2889` 的 `RunCleanup`），再跑 `emit_scope_drops`（`:2811`），最后倒序插 `StorageDead`（`:2896-2901`，实测于 2026-12-02）。
- 同一处还插 `StatementKind::RunCleanup`（`crates/ql-mir/src/lower.rs:2892`、`crates/ql-mir/src/decl.rs:70`，实测于 2026-12-02）。
- `new_block` 先给 `TerminatorKind::Terminate` 占位，后续由 CFG 结构覆盖；未接上的块就停在这里（`crates/ql-mir/src/lower.rs:2998` 的 `new_block`，占位在 `:3004`，实测于 2026-12-02）。

已 lower 成显式 CFG 的结构：block tail value、`if`、`while`、`loop`、`break`、`continue`、`return`。
`if` / `while` / `loop` 用 `Branch` 与 `Goto` 拼块（`crates/ql-mir/src/lower.rs:1205-1221` 的 `while`、`:1795` 起的 `if`；`Branch` 构造在 `:1216`、`:1822`、`:1913`，实测于 2026-12-02）。

仍保留为结构化 terminator 的结构（`crates/ql-mir/src/decl.rs:82-105`）：

- `Match { scrutinee, arms, else_target }`（构造在 `crates/ql-mir/src/lower.rs:1890`；`:1622` 是 `lower_question` 的调用点，函数在 `:1647`，实测于 2026-12-02）。
- `ForLoop { iterable, item_local, is_await, body_target, exit_target }`（构造在 `crates/ql-mir/src/lower.rs:1274`；`:1177-1180` 是 `break` 的处理，实测于 2026-12-02）。

`TerminatorKind` 没有单独的 await 变体：async 迭代只靠 `ForLoop::is_await` 标记。
local、block、scope、cleanup、closure identity 都是稳定 ID。
closure capture 已 materialize 到 `ClosureDecl`。

字段含 `is_move`、`captures`、`capture_binding_locals`，定义在 `crates/ql-mir/src/closure.rs:14-24`。

### Borrow / Ownership Facts

`ql-borrowck` 不是完整 borrow checker，是可扩展的前向 ownership facts 分析器。

- 入口 `analyze_module(hir, resolution, typeck, mir) -> BorrowckResult`（`crates/ql-borrowck/src/analyze.rs:20`）。
- 每个 body 一个 `BodyAnalyzer`（`:45`）。
- 字段预存 ownership 前置事实：binding local、immutable binding value、param local、receiver local、index refinement。

主算法是 worklist 前向数据流（`:429`）：

1. 初始 state 全为 `LocalState::Unavailable`（`:431`）。
2. entry/exit state 存 `Vec<Option<..>>`，只对已到达 block 生效。
3. 从 entry 起 `VecDeque` 推进 worklist（`:436`）。
4. 每个 block 调 `transfer_block`，内部按 `apply_statement`、`apply_terminator`、`apply_rvalue` 推进（`:508`、`:541`、`:612`、`:634`）。
5. exit state 变化时用 `merge_state_vec` 合并后继并重新入队（`:3843`）。
6. CFG 稳定后带 reporter 再走一遍，产出用户可见 diagnostics。

状态模型（`crates/ql-borrowck/src/result.rs:63-67`）：

- `LocalState::{Unavailable, Available, Moved(MoveInfo)}`。
- `Moved` 携带 `MoveCertainty::{Definite, Maybe}`、`origins` 与按字段/索引切分的 `path_moves`（`crates/ql-borrowck/src/moves.rs:5-9`）。
- `BodyFacts` 输出 owner、name、blocks、events、closures（`crates/ql-borrowck/src/result.rs:33-39`）。

当前真实生效的事实：

- `StorageLive` / `StorageDead` 把 local 在 `Available` / `Unavailable` 之间切换（`crates/ql-borrowck/src/analyze.rs:633-634`，另一处合并分支在 `:2886`，实测于 2026-12-02）。
- direct local receiver 只有一个 `move self` method 候选时触发 consume（`unique_move_receiver_reason`，`:1123`）。
- 判定条件写在 `:1162`：候选数为 1、全是 move receiver。
- `RunCleanup` 驱动 deferred expr 的 read / consume / root write（`apply_cleanup`，`:2796`）。
- cleanup 的 LIFO 顺序作为 note 写进 deferred 诊断（`:3808`）。
- `move` closure 创建时消费 direct-local capture，非 `move` capture 记为 read（`:1021-1049`）。
- closure 的 escape 分四类记录（`crates/ql-borrowck/src/closure.rs:17-22`）。
- 四类是 `Return`、`CallArgument`、`CallCallee`、`CapturedByClosure`。
- 记录点在 `crates/ql-borrowck/src/analyze.rs:2869`（`ClosureEscapeKind::Return`）、`:2921`（`CallCallee`）、`:2929`（`CallArgument`）、`:2958`（`CapturedByClosure`，实测于 2026-12-02）。

未支持的边界：没有 borrow kind / lifetime 求解，没有完整 call contract。drop elaboration **已经做了**：`CleanupKind::Drop` + `$drop_flag` + `run_cleanup` 链，作用域退出自动析构（struct 字段与数组元素递归，`crates/ql-typeck/src/drop_impl.rs:90 fn needs_drop`）。落点：`crates/ql-mir/src/scope.rs:34-45`、`crates/ql-mir/src/lower.rs:2659 register_drop`、`:2732 register_param_drop`、`:2755 emit_reassignment_drop_flag`、`:2811 emit_scope_drops`、`:2874 emit_scope_exit`（实测于 2026-12-02）。这些要在此框架上扩，而不是回 HIR 做影子分析。

## 后端与工具链层

### LLVM Backend

`ql-codegen-llvm` 只消费上游分析结果，输出**文本 LLVM IR**。

- 入口 `emit_module(CodegenInput) -> Result<String, CodegenError>`（`crates/ql-codegen-llvm/src/api.rs:36`，`CodegenInput` 在 `:18`，实测于 2026-12-02）。
- `CodegenInput` 字段：`module_name`、`mode`、`inline_runtime_support`、`hir`、`mir`、`resolution`、`typeck`、`runtime_hooks`（`:18`）。
- `CodegenMode::{Program, Library}` 决定是否生成宿主入口（`:13`）。
- 返回类型是 `String`，即 IR 文本。
- 仓库不链接 libLLVM。`crates/ql-codegen-llvm/Cargo.toml` 的依赖全为仓内 crate。
- `Cargo.lock` 里没有 `llvm-sys`，也没有 `inkwell`。
- module 头由 `render_module` 手写（`crates/ql-codegen-llvm/src/emitter.rs:7663`，实测于 2026-12-02）。
- 头里依次写：`; generated by ql-codegen-llvm P4 backend foundation`、`ModuleID`、`source_filename`、`target triple`（`:6866` 起，triple 在 `:6880`）。
- target triple 由编译期 `ARCH` / `OS` 映射，例如 x86_64 Windows 用 `x86_64-pc-windows-msvc`（`crates/ql-codegen-llvm/src/naming.rs:525-533` 的 `default_target_triple`，`windows` 臂在 `:528`，实测于 2026-12-02）。

当前 lowering 顺序（`ModuleEmitter::emit`，`crates/ql-codegen-llvm/src/emitter.rs:152`，实测于 2026-12-02）：

1. 定函数集合：Program 从入口做可达性遍历，Library 走 `collect_library_functions`（`:89-95`、`:458`、`:480`、`:493`）。
2. 逐个建签名；Program 模式入口还要过 `main` 形状校验（`:98-105`、`:1051-1075`）。
3. 只对 `FunctionBodyStyle::Definition` 的函数做 body 准备（`:111-124`）。
4. 收集 body 里的 closure 与 const closure 目标，递归到不动点（`:130-190`）。
5. 收集 string literal 的全局名（`:196`、`:201`）。
6. `render_module` 一次性写出文本 IR（`:198`）。
7. Program 模式另生成宿主 `define i32 @main()` 包装（`render_host_entry_wrapper`，`:7005`）。
8. `inline_runtime_support` 为真或 Program 模式时，把 runtime hook 的 IR 支持内联进同一份 module（`render_program_runtime_support`，`:7118`）。

符号与导出规则：

- 带 body 的顶层 `extern "c"` 用稳定 C 符号名，不走内部 mangled 名。
- Library 模式导出可达 free function，并保留 reachable `extern "c"` 声明，避免 direct-call library 丢声明。

> S2 说明（实测于 2026-12-06）：旧 `async`/`await`/`spawn` 前端入口已删除，下面是暂留但已不可达的内部表示描述，仅作历史参考。

async lowering 策略是“runtime hook 契约 + thunk”，不自建未来状态机：

1. async body 额外发射 `{llvm_name}__async_body`（`crates/ql-codegen-llvm/src/emitter.rs:1295`，实测于 2026-12-02）。
2. 任务创建包装的入口名是 `{llvm_name}__async_entry`（`:7224`）。
3. 入口按需检查 hook：`ExecutorSpawn`、`TaskAwait`、`TaskResultRelease`、`AsyncTaskCreate`、`AsyncFrameAlloc`（`:990-1044`）。
4. 缺 hook 时返回 unsupported diagnostic，不 panic。
5. `async fn main` 的宿主包装按 `task_create → executor_spawn → task_await → load → task_result_release` 取退出码（`:7005` 起）。
6. hook 的返回类型、参数与调用约定来自 `ql-runtime`（`crates/ql-runtime/src/hook.rs:223-235`，`"ccc"` 在 `:231`），约定为 `ccc`。

`ql-runtime` 只声明契约，不实现任何函数：

- `RuntimeCapability::{AsyncFunctionBodies, TaskSpawn, TaskAwait, AsyncIteration}`（`crates/ql-runtime/src/capability.rs:7`）。
- `RuntimeHook` 枚举含 `AsyncFrameAlloc`、`AsyncTaskCreate`、`ExecutorSpawn`（`crates/ql-runtime/src/hook.rs:49`）。
- 另三个 hook 是 `TaskAwait`、`TaskResultRelease`、`AsyncIterNext`。
- 枚举注释里写明 `__async_entry` thunk 的形状。
- `RuntimeHookSignature` 提供 `render_contract` 与 `render_llvm_declaration`（`crates/ql-runtime/src/hook.rs:223`、`:234`、`:249`）。
- `ql-analysis` 收集需求侧：`collect_runtime_requirements` 扫 HIR 产出 `RuntimeRequirement`（`crates/ql-analysis/src/runtime.rs:13`、`:35`）。

支持面按“形状白名单”推进，不是全语言直通。
已支持：顶层 free function、带 body 的顶层 `extern "c"`、`extern "c"` 声明与 extern block 声明。
已支持的类型：`Bool`、`Void`、`Int` / `UInt` / `I8`–`I64` / `U8`–`U64` / `ISize` / `USize`、`F32` / `F64`、`String`、`Callable`、`TaskHandle`。
聚合类型已支持：已知长度 `Array`、非 void `Tuple`、`Struct`、`Enum`、无参 `TypeAlias`。

类型映射对 builtin 形状写在 `crates/ql-codegen-llvm/src/abi.rs:38-85 fn lower_llvm_type`；聚合类型（`Ty::Item`）的 lowering 在 `crates/ql-codegen-llvm/src/emitter.rs:8439 fn lower_llvm_type`（`Ty::Item` 分支在 `:8473`）与 `:8586 fn struct_field_lowerings`；`loadable_abi_layout`（`:8499`）里另有一份 `Ty::Item` 分支在 `:8543`。（旧版记的 `emitter.rs:7632-7652` 附近没有 `Ty::Item` 分支。）
已支持的控制流：分支、`while`、`loop`、`break` / `continue`、`return`、白名单内 `match` 与 `for`、直接调用。
`Char`、`Bytes`、`Never` 落 `_` 默认分支报 unsupported（`crates/ql-codegen-llvm/src/abi.rs:83-86` 的兜底臂）；`Pointer` **不落兜底**：`crates/ql-codegen-llvm/src/abi.rs:68` 就是 `Ty::Pointer { .. } => Ok("ptr")`（实测于 2026-12-02）。

这几条 diagnostic 是“该形状超出受控子矩阵”的兜底，不是整类语法一律不做：

- generic function 不发射：`crates/ql-codegen-llvm/src/emitter.rs:1124-1129` 在 `!function.generics.is_empty()` 时报 `LLVM IR backend foundation does not support generic functions yet`（旧版此处记的行号是一个分支的尾 `}`；`collect_operand_function_values` 定义在 `emitter.rs:848`，符号一律按定义处查）。
- `match` 只支持 `SupportedMatchLowering` 里的八种形状（`crates/ql-codegen-llvm/src/shapes.rs:182-214`）。
  分别是 `Bool`、`GuardOnly`、`BoolGuarded`、`Integer`、`IntegerGuarded`、`String`、`StringGuarded`、`Enum`。
  其余形状报 unsupported（`crates/ql-codegen-llvm/src/emitter.rs:3835` 的 `does not support `match` lowering yet`，实测于 2026-12-02）。
- `for` / `for await` 只支持 iterable 是已知长度 `Array` 或同型 `Tuple`（`crates/ql-codegen-llvm/src/shapes.rs:140-143`、`:151-170`）。
- 其余 iterable 形状报 unsupported（`crates/ql-codegen-llvm/src/emitter.rs:3859-3862` 的 `for await` / `for` 两条消息，实测于 2026-12-02）。
- cleanup 支持 `CleanupKind::Defer` 与 `CleanupKind::Drop`：`defer` 的表达式要在 `supports_cleanup_expr` 白名单内（`crates/ql-codegen-llvm/src/emitter.rs:4489`），`Drop` 臂直接放行（`:4485`，判定入口 `:4472 fn supports_cleanup_action`）。
- 其余 cleanup 报 unsupported（`crates/ql-codegen-llvm/src/emitter.rs:3287` 判定、`:3291` 的 diagnostic）。
- callable 的 const/static value 只在能解析到唯一 function 或 closure 目标时发射（`crates/ql-codegen-llvm/src/emitter.rs:4425` 的 `does not support callable const/static values yet`，实测于 2026-12-02）。
- 解析不到唯一目标时报 unsupported（`:4023`）。
- field 与 index projection 的少数类型组合走不通时报 unsupported（`crates/ql-codegen-llvm/src/emitter.rs:6510`、`:6555` 的 `does not support field or index projections yet`，实测于 2026-12-02）。

未支持形态一律返回结构化 diagnostic，不 panic，也不静默产出错误 IR。

虽然 MIR 已能表达 `Match`、`ForLoop`、cleanup，后端只实现了其中一部分。缺口记在后端，不要反向改前端结构去迎合。

### Build Driver And Native Artifact Orchestration

`ql-driver` 把“分析成功”变成“产物成功”。它不做 CLI 参数解析，也不做语义分析。

`build_file` 调用链（`crates/ql-driver/src/build.rs:257` 的 `intermediate_ir`、`:269` 的 `build_file`、`:273` 的 `build_file_with_link_inputs`，源码读入后在 `:290` 转 `build_source_with_link_inputs`，实测于 2026-12-02）：

1. 校验输入是单文件，读源码。
2. 若带 C header 请求，先确认 `emit` 是 `dylib` 或 `staticlib`，否则返回 invalid input（`:289-291`）。
3. `prepare_build_codegen` 跑 `analyze_source`（`:345`）。
4. 有 error 直接返回 `BuildError::Diagnostics`，带源码与 diagnostics。
5. 计算导出符号、收集 runtime hook 签名，生成 `module_name`。
6. 调 `emit_module` 拿文本 IR，`inline_runtime_support` 只在 `dylib` 时为真（`:372`）。
7. `resolve_build_outputs` 解析输出路径，缺省走 `default_output_path`。
8. 建目录并 `acquire_build_output_locks`：按 `.name.ql-build.lock` 目录锁去重排序（`:614`、`:642`）。
9. `emit_build_artifact` 按 `BuildEmit` 分派（`:519`）。
   `llvm-ir` 走 `write_file_atomically`（`crates/ql-driver/src/atomic_write.rs:8`），其余走外部工具链。

展开 `BuildEmit` 的 6 种输出（`crates/ql-driver/src/build.rs:123-131`）：

| emit | 产物 | 步骤 |
| --- | --- | --- |
| `llvm-ir` | `{stem}.ll` | 直接写文本 IR |
| `asm` | `{stem}.s` | 中间 IR → 外部 clang `-S -x ir` |
| `obj` | `{stem}.obj` / `.o` | 中间 IR → 外部 clang `-c -x ir` |
| `exe` | `{stem}.exe` / `{stem}` | 中间 IR → obj → 外部 clang 链接 |
| `dylib` | `{stem}.dll` / `lib{stem}.dylib` / `lib{stem}.so` | 先筛 public `extern "c"` 导出符号，为空则 invalid input；再链接 |
| `staticlib` | `{stem}.lib` / `lib{stem}.a` | obj → 外部 archiver |

- 默认 `emit` 是 `llvm-ir`（`:124-125`），所以 `ql build x.ql` 默认只出 `.ll`。
- 默认输出根是 `target/ql/<profile>/`（`:814`）。
- profile 只有 `debug` / `release`，默认 `debug`（`:147-155`）。
- 中间产物名带纳秒时间戳：`{stem}.{nanos}.codegen.{ext}`（`:1031`）。
- `codegen_mode` 把 `llvm-ir` / `asm` / `obj` / `exe` 映射到 Program，其余到 Library（`:1115`）。
- C header 失败时删掉刚生成的主产物，再把 header 错误映射回 build error（`:329`、`:798`）。

外部工具链全部在 `crates/ql-driver/src/toolchain.rs`：

- `discover_toolchain` 统一探测 clang 与 archiver（`:363`）。
- clang 优先顺序：显式 options → 环境变量 `QLANG_CLANG` → PATH 候选 `clang.exe/.cmd/.bat/clang` → Windows 常见安装目录（`:377`）。
- `compile_llvm_ir_to_object` 与 `compile_llvm_ir_to_assembly`（`:88`、`:103`）。
- `link_object_to_executable` 与 `link_object_to_dynamic_library`（`:118`、`:143`）。
- `archive_object_to_static_library`（`:255`）。
- macOS 动态库用 `-dynamiclib`，其他平台用 `-shared`。
- Windows 动态库导出按工具链分流：MSVC 走 `-Xlinker` + `/EXPORT:<symbol>`（`:202-225`），MinGW 写 `<stem>.export.def` 模块定义文件后当链接输入（`:701`）；判断在 `:192` 的 `windows_export_arguments`。
- archiver 走 `QLANG_AR` 与环境变量 `QLANG_AR_STYLE`；`Ar` 风格跑 `rcs <out> <obj>`，`Lib` 风格跑 `/NOLOGO /OUT:<out> <obj>`（`:255`、`:398-402`）。
- Windows 候选含 `llvm-ar`、`llvm-lib`、`lib.exe`；非 Windows 用 `llvm-ar` 与 `ar`（`:481`）。

`emit_c_header` 算法（`crates/ql-driver/src/ffi.rs:117`）：

1. 校验单文件输入，读源码，复用 `analyze_source`，保证与 build 路径同源。
2. `emit_c_header_from_analysis` 作为内部 helper，让 build 侧复用已有的 `source + Analysis`（`:142`）。
3. 按 `CHeaderSurface::{Exports, Imports, Both}` 分类候选函数（`:16`）。
4. `exports` 只取 public 顶层 `extern "c"` 定义（`:436-451`）。
   `imports` 取无 body 的 `extern "c"` 声明与 extern block 成员。
   `both` 按 `module.items` 顺序合并（`:292-321`）。
5. 拒绝 generics、`where`、`async`、`unsafe fn`。
6. 用 `ql-typeck::lower_type` 把 HIR 类型投影到当前 C 支持矩阵。
7. 输出顺序：include guard、`#include <stdbool.h>`、`#include <stdint.h>`、`extern "C"` 包装、声明列表（`:467-497`）。
   有 `String` 参数或返回时先补 `ql_string` typedef。
8. 默认路径按 surface 分：`target/ql/ffi/{stem}.h`、`{stem}.imports.h`、`{stem}.ffi.h`（`:232-256`）。
9. include guard 按最终头文件名生成，三份头可以并存（`:625`）。
10. `ql ffi header` 默认写 `target/ql/ffi/`（`:232-251`）。
   `ql build --header*` 默认写主产物同目录（`crates/ql-cli/src/build_outputs.rs:145-166` 的 `default_build_header_output_path` 取 `artifact_path.parent()`，实测于 2026-12-02）。

头文件生成建立在 analysis 之后。CLI 不重新扫语法树，也不手写第二套类型映射。

### CLI Dispatch Layer

`ql-cli` 是有意保持克制的薄入口。

- `main` 返回 `ExitCode`，`run()` 返回 `Result<(), u8>`（`crates/ql-cli/src/main.rs:107`、`:114`，实测于 2026-12-02）。
- `is_version_command` 先处理 `--version` / `version`，多带参数报错（判定函数在 `crates/ql-cli/src/cli_version.rs:4`，调用点在 `crates/ql-cli/src/main.rs:121`，实测于 2026-12-02）。
- 其余按命令名路由（`crates/ql-cli/src/main.rs:123-171`）。

命令与目标 crate：

| 命令 | 入口 | 落到 |
| --- | --- | --- |
| `check` | `check_cli_path` | `ql-analysis`（含 project 模式）、`ql-project` |
| `build` | `build_cli_path` | `ql-driver`、`ql-project` |
| `run` | `run_cli_path` | `ql-driver` 产物后直接执行 |
| `test` | `test_cli_path` | `test_discovery` + 执行 |
| `project` | `project_*_commands` | `ql-project` |
| `ffi header` | `ffi_path` | `ql-driver::ffi` |
| `fmt` | `fmt_path` | `ql-fmt` |
| `mir` / `ownership` / `runtime` | `mir_path` / `ownership_path` / `runtime_path` | `ql-analysis` 的 `render_mir` / `render_borrowck` / runtime requirements |

`ql project` 的查询子命令：`targets`、`status`、`graph`、`dependents`、`dependencies`（`crates/ql-cli/src/cli_usage.rs:18-27`）。
维护与生命周期子命令分两组。
第一组：`target add`、`lock`、`emit-interface`。
第二组：`init`、`add`、`remove`、`add-dependency`、`remove-dependency`（`crates/ql-cli/src/cli_usage.rs:29-38`，实测于 2026-12-02）。

命令全表在 `crates/ql-cli/src/cli_usage.rs:4-46`。
支持的命令分组列出。
`ql build` 的 `--emit` 六个值与 `ql-driver` 的 `BuildEmit` 一一对应。
`ql-cli/src` 按子域拆文件：`build_*`、`run_*`、`test_*`、`test_discovery/*`、`dependency_bridge_*`、`cli_*`。

`project_*` 再分四个文件：`project_query_commands`、`project_maintenance_commands`。

另两个是 `project_lifecycle_commands`、`project_dependency_commands`。

统一在 CLI 侧完成的只有：diagnostics 渲染、JSON 报告、退出码映射。

CLI 必须保持薄：分析、构建、格式化写回 CLI 后，LSP 与测试就无法复用同一份实现。

## IDE 与协议桥接层

### LSP Server

`ql-lsp` 是真实语言服务实现，不重复实现编译器语义。二进制名 `qlsp`（`crates/ql-lsp/Cargo.toml`）。

初始化声明能力以 `crates/ql-lsp/src/backend/capabilities.rs:25-77` 为准：

- `textDocumentSync` 为 full sync，含 open/close。
- `selectionRange`、`hover`、`definition`、`declaration`、`typeDefinition`。
- `implementation`、`references`、`documentHighlight`。
- `documentLink` 不提供 resolve（`:42-45`）。
- `documentSymbol`、`workspaceSymbol`、`callHierarchy`、`codeLens`（提供 resolve）。
- `completion` 触发字符为 `.`、`:`、`"`、`/`、`@`、`<`，提供 resolve（`:80-91`）。
- `signatureHelp` 触发字符为 `(`、`,`、`<`，重触发 `)`（`:93`）。
- `codeAction` 支持 `QUICKFIX` 与 `SOURCE_ORGANIZE_IMPORTS`，提供 resolve（`:101`）。
- `documentFormatting`、`documentRangeFormatting`、`documentOnTypeFormatting`（首个触发 `\n`，后续 `}`、`;`、`,`）。
- `foldingRange`、`semanticTokens`（range + full，legend 来自 `bridge::semantic_tokens_legend`）。
- `inlayHint`、`rename`（提供 prepare）。
- `experimental` 里 `typeHierarchyProvider` 为真，另报 `qlspDynamicTypeHierarchyProvider`（`:72-75`）。

运行算法：

1. `didOpen` / `didChange` 把文本写入 `DocumentStore`，重新分析并推 diagnostics（`:8335-8352`）。
2. `didClose` 从 store 删除文档并清空 diagnostics（`:8354-8359`）。
3. 每个 handler 先 `documents.get` 取文本，把 `Position` 转 byte offset（`crates/ql-lsp/src/bridge.rs:51`）。
4. 命中 workspace / package 上下文时走 `workspace_request_context_for_source`。
   该 context 同时带 package analysis、workspace 根与其它打开中的文档。
5. package analysis 失败时，`should_fallback_to_manifest_sources` 决定是否退到 manifest 源码（`crates/ql-lsp/src/backend.rs:421`）。
6. 其余走当前文件 `analyze_source` 的 same-file query surface。
   `analyze_source` 失败时 completion 退到 `completion_for_keywords`，semantic tokens 返回 `None`（`:8966-8970`、`:9195-9197`）。
7. dependency / workspace import 的保守路径由 `*_in_broken_source` helper 承担（`:1852` 起）。
   覆盖 hover、definition、typeDefinition、implementation、references、documentHighlight、受限 prepare/rename。
8. formatting 与 documentSymbol 只看单文件（`:9100`、`:9152`）。
   `document_formatting_edits` / `document_symbols_for_analysis` 失败时只发 warning，不报错。

`DocumentStore` 是 `tokio::sync::RwLock<HashMap<Url, String>>` 之上的薄封装（`crates/ql-lsp/src/store.rs:7-9`）。

`bridge.rs` 承担全部协议转换（`crates/ql-lsp/src/bridge.rs`）：

- `position_to_offset` 按 UTF-16 码元换算，非边界位置返回 `None`（`:51`）。
- `span_to_range`（`:77`）、`diagnostics_to_lsp`（`:84`）。
- `bridge.rs` 为每类请求提供投影函数（`crates/ql-lsp/src/bridge.rs`）。
- 覆盖 hover、navigation、references、completion、semantic token、call hierarchy、type hierarchy、rename。
- 每类有 `_for_analysis`、`_for_package_analysis`、`_for_dependency_*` 变体。

编译器内部保持 byte offset 与 span 语义，LSP 协议细节都留在桥接层。

## 分层扩展规则

### 规则 1：新语法先接 AST，再接 HIR 正规化

- 需要保留源码形态的留在 AST。
- 需要让后续语义层不再区分语法糖的，在 HIR lowering 里正规化。
- 不在 resolver / typeck 里临时判断“这个 AST 其实是某种缩写”。

### 规则 2：所有名字查找统一经过 `ql-resolve`

- `ql-typeck`、`ql-lsp`、`ql-codegen-llvm` 不自己查名字。
- 新的命名空间、item kind、import 规则先扩展 resolution map。

### 规则 3：类型检查优先新增受控信息，而不是扩大假阳性

- 不能稳定判断时显式回退到 `unknown`。
- 某条规则一旦被认定绝对可靠，就给明确诊断并加回归。

### 规则 4：ownership 规则必须基于 MIR facts 扩展

- 新的 move / borrow / drop / escape 规则加在 `ql-borrowck` 的状态机与事件模型上。
- 不回 HIR 做影子所有权分析。

### 规则 5：LLVM 支持面扩展不能反向污染前端

- 先让 MIR 能表达新语义。
- 再决定文本 IR 的 lowering 方案。
- 不为少写几行后端代码把中层改成 IR 风格。

### 规则 6：CLI 与 LSP 必须复用 `ql-analysis`

- completion、cross-file rename、更深 member 语义优先扩 query surface。
- 不在 `ql-cli` 或 `ql-lsp` 里各复制一份语义遍历。

### 规则 7：测试要沿分层布局

- 语法与格式化问题锁在 parser / fmt crate tests。
- 名称解析、类型检查、MIR、borrowck、codegen 各自先有 crate-local 回归。
- 仓库根 `tests/` 放黑盒回归：`tests/codegen/pass/*.ll`、`tests/codegen/fail/*.ql` 与 `.stderr`、`tests/ui/`、`tests/ffi/`。
- 引用测试状态时按实际跑出的结果写。
- 当前已知不绿一处，引用时必须写清。
- `cargo test -p ql-cli --test ffi`：已 5 passed / 0 failed；此前的 Windows + MinGW dylib 导出失败已修（`crates/ql-driver/src/toolchain.rs:192`）。
- 仓库根 `ql check .`：会扫到负例目录。

## 当前最适合作为下一步的扩展点

按算法与架构看，后续最稳的推进路径是：

1. `ql-resolve`：补 module / import / prelude 的严格规则，把 path 从只绑 root 扩到分段解析。
2. `ql-typeck`：把 callable / member / index 与泛型实参推断继续做实。
3. `ql-mir`：把 `match`、`for`、aggregate lowering 与 closure environment 做细，并给 async 补独立表示。
4. `ql-borrowck`：在现有数据流框架上加 call contract、borrow kind、drop / escape 规则。
5. `ql-codegen-llvm` + `ql-runtime`：按 MIR 能力继续扩 aggregate、cleanup、closure 与 ABI surface，async 侧把 hook 契约补到可直接对接真实运行时。

不走“在 CLI 或后端补一个特例”的路线，顺着已建立的分层向下推进。
