# VSCode 插件 `qlang`

> 最后同步：2026-11-29

`editors/vscode/qlang` 是 thin client。

它只管三件事：注册语言、启动 `qlsp`、转发配置。

语义能力全部来自 `crates/ql-lsp`。扩展本身不做解析或类型判断。

## 它做什么

- 把 `.ql` 文件注册为 `qlang` 语言。
- 通过 stdio 启动 `qlsp`。
- 比较扩展版本和 `serverInfo.version`，不一致时弹 warning。
- 配置变化时重启 language server。

扩展不携带 `qlsp` 二进制。

## 当前能力

能力面由 `initialize` 声明。

来源是 `crates/ql-lsp/src/backend/capabilities.rs`。

| 分类 | 能力 |
| --- | --- |
| 同步 | textDocumentSync，open/close 与全文同步（FULL） |
| 导航 | hover、keyword hover、definition、declaration、typeDefinition、implementation、references、documentHighlight |
| 符号 | documentSymbol、workspaceSymbol、foldingRange、selectionRange |
| 补全 | completion（触发字符 `.` `:` 反斜杠 `/` `@` `<`，含 resolve）、signatureHelp（`(` `,` `<`） |
| 编辑 | document/range/on-type formatting、rename（含 prepare）、codeAction（quickfix 与 `source.organizeImports`，含 resolve） |
| 附加 | codeLens（含 resolve）、inlayHint、semanticTokens full 与 range、documentLink、callHierarchy |
| 实验 | typeHierarchy |

`workspace/symbol` 扫工作区符号。

`documentLink` 把已解析的 dependency import 链到对应 `.qi` 接口文件。

`documentLink` 声明了 `resolveProvider: false`。点击直接跳转，不走 resolve。

## 层级能力的实际范围

callHierarchy 和 typeHierarchy 只处理当前打开文档。

两者都基于打开文档源码做 `analyze_source`，没有 workspace 分支。
准备结果、incoming/outgoing 调用以及 supertype/subtype 都只在本文件内成立。

`typeHierarchy` 不是一等 provider。

它写在 `initialize` 的 `experimental` 字段里：

- `experimental.typeHierarchyProvider` 恒为 `true`。
- `experimental.qlspDynamicTypeHierarchyProvider` 反映客户端是否声明动态注册能力。

客户端若声明 `textDocument.typeHierarchy.dynamicRegistration`，`qlsp` 会在 `initialized` 后动态注册。

注册走 `client/registerCapability`，registration id 为 `qlsp-type-hierarchy`。

注册失败只记一条 warning，不影响启动。

## 边界

- 没有 bundled `qlsp`。
- 没有 Marketplace 发布。
- diagnostics 按文档 push，不是 workspace-wide push。
- organize imports 只处理连续顶层 `use` block。
- rename、references、codeAction 仍是保守切片。
- 完整 workspace-wide 的 rename、refactor、code action、references index 未支持。
- 完整 dependency-aware backend 未支持。

`initialize` capability 回归测试锁在 `crates/ql-lsp/tests/initialize_capabilities.rs`。

同目录还有 `type_hierarchy_request.rs` 与 `call_hierarchy_request.rs`。

这两个文件锁定 same-file 行为。

## 开发模式

```powershell
cargo build -p ql-cli -p ql-lsp

cd editors/vscode/qlang
npm install
npm run compile
npm run test:grammar
```

`npm install` 需要联网。本文未在本地跑过这一步。

然后打开 `editors/vscode/qlang`，运行 `Run qlang`。

`Run qlang` 是 `.vscode/launch.json` 里的扩展调试配置。

启动前它会先跑 `npm: compile`。

`test:grammar` 校验 TextMate 语法的 scope 归属，不跑编译器。

## `qlsp` 查找顺序

1. `qlang.server.path`
2. `<repo>/target/debug/qlsp.exe`
3. `<repo>/target/release/qlsp.exe`
4. `PATH` 中的 `qlsp`

`<repo>` 由扩展目录向上三级得到。

也就是 `editors/vscode/qlang` 所在的仓库根。

`qlang.server.path` 填相对路径时，基准是第一个 workspace 目录。

没有 workspace 时，基准换成扩展目录。

配置的路径不是文件时，扩展直接报错，不再回退到自动发现。

## 配置

- `qlang.server.path`：`qlsp` 的绝对路径或工作区相对路径。留空走自动发现。
- `qlang.server.args`：传给 `qlsp` 的额外参数，字符串数组。

改这两项后扩展会重启 server。

也可以手动执行 `Qlang: Restart Language Server`。

## 继续阅读

- [安装与版本配套](/getting-started/install)
- [当前支持基线](/roadmap/current-supported-surface)
- [工具链设计](/architecture/toolchain)
