# LSP TypeScript Parity Roadmap

> 最后同步：2026-11-29。能力清单以 [当前支持基线](/roadmap/current-supported-surface) 为准；本页只保留 parity 的判断与剩余工作。

目标不是复制 TypeScript Server，而是把 Qlang 的日常编辑体验做到稳定、可测、可维护。

## 已落地

- TextMate grammar 覆盖当前 lexer keyword set（`editors/vscode/qlang/syntaxes/qlang.tmLanguage.json`）。
- keyword hover、keyword/snippet completion、completionItem/resolve 已接入。
- semantic tokens 支持 full/range。
- formatting 支持 document/range/on-type，并复用 `ql fmt`。
- signature help、inlay hints、folding range、selection range 有基础实现。
- code action/resolve、organize imports、code lens 有基础实现。
- implementation、workspace symbol、保守 workspace rename 已覆盖当前 workspace/dependency 切片。
- call hierarchy 和 type hierarchy 已覆盖 same-file 基础路径。

## 事实核对（2026-11-29）

initialize 声明的能力见 `crates/ql-lsp/src/backend/capabilities.rs`：`textDocumentSync` 为 FULL，另含 `selectionRange`、`hover`、`definition`、`declaration`、`typeDefinition`、`implementation`、`references`、`documentHighlight`、`documentLink`、`documentSymbol`、`workspaceSymbol`、`callHierarchy`、`codeLens`、`completion`、`signatureHelp`、`codeAction`、`documentFormatting`、`rangeFormatting`、`onTypeFormatting`、`foldingRange`、`semanticTokens`、`inlayHint`、`rename`（`prepareProvider: true`）。

`typeHierarchy` 不在标准能力表里，走 experimental 动态注册（`crates/ql-lsp/src/backend.rs:132-144`）。

三条能力有明确上限：

- code action 只有 `QUICKFIX` 与 `source.organizeImports`。
- organize imports 只排序去重连续 `use` 行，不删未使用导入（`crates/ql-lsp/src/backend.rs:561-590`）。
- call hierarchy 与 type hierarchy 的邻居解析以 same-file 为主（`crates/ql-analysis/src/analysis_queries.rs:312`）。

## 下一步顺序

1. 先补 `ql-analysis` query，不在 LSP 层复制语义。
2. 扩 workspace diagnostics 和 package preflight。
3. 扩 dependency-backed definition/references/implementation/hierarchy。
4. 扩 source actions：remove unused imports、fix all、match branch、trait stubs。
5. 扩真实 workspace 的 code lens、file-operation hooks 和 request-level 回归。

## 边界

- TypeScript 只是能力形状参考，不是实现模板。
- 关键字颜色主要来自 grammar；semantic tokens 负责语义层。
- open document source 优先于磁盘 `.qi`。
- 声明 capability 前必须有 request-level 回归。

## 验证

```powershell
cargo test -p ql-lsp --test request_smoke
cargo test -p ql-lsp --test bridge
cd editors/vscode/qlang
npm run compile
npm run test:grammar
```

`npm run test:grammar` 在 `editors/vscode/qlang/package.json` 里定义为 `node scripts/check-grammar.js`。
