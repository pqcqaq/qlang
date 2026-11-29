# qlang VSCode 扩展

> 最后同步：2026-11-29

Qlang 的 VSCode thin client。

它只做四件事：语言注册、启动 `qlsp`、版本校验、配置转发。

语义能力全部来自 `crates/ql-lsp`，扩展侧没有语言逻辑。

## 这个扩展提供什么

- `.ql` 文件识别为 `qlang` 语言。
- 通过 stdio 启动 `qlsp` 并连接 language client。
- 扩展版本和 `serverInfo.version` 不一致时弹 warning。
- 配置 `qlang.server.path` 或 `qlang.server.args` 变化时重启 server。
- 命令 `Qlang: Restart Language Server` 手动重启。

其他行为：

- `version` 为 `0.1.0`，`engines.vscode` 为 `^1.90.0`，`publisher` 为 `qlang`。
- 无 bundled `qlsp`，未发布到 Marketplace。

## 语言贡献

| 项 | 值 |
| --- | --- |
| language id | `qlang` |
| 别名 | `Qlang`、`qlang` |
| 扩展名 | `.ql` |
| grammar scope | `source.qlang` |
| grammar 文件 | `./syntaxes/qlang.tmLanguage.json` |
| language configuration | `./language-configuration.json` |

`language-configuration.json` 定义行注释 `//` 与块注释 `/* */`。

它还定义括号对 `{}` `[]` `()`，以及配套的自动闭合和环绕配对。

## 语法高亮

`syntaxes/qlang.tmLanguage.json` 按当前 lexer 关键字集着色。

规则顺序是：注释、字符串、函数声明、类型声明、关键字、内建、常量、数字、转义标识符、运算符、标点。

`npm run test:grammar` 校验关键字的 scope 归属。

例如 `import` 不是关键字，`Option` / `Result` 不是内建。

## 开发

```powershell
cargo build -p ql-cli -p ql-lsp

cd editors/vscode/qlang
npm install
npm run compile
npm run test:grammar
```

`npm install` 需要联网。本文未在本地跑过这一步。

在 VSCode 打开本目录，运行 `Run qlang`。

该配置来自 `.vscode/launch.json`，启动前会先跑 `npm: compile`。

脚本：

| 脚本 | 作用 |
| --- | --- |
| `compile` | `tsc -p ./`，产出 `out/extension.js` |
| `watch` | `tsc -w -p ./` |
| `test:grammar` | `node scripts/check-grammar.js` |
| `package:vsix` | 编译后用 `npx @vscode/vsce` 输出到 `dist/` |

## `qlsp` 查找顺序

1. `qlang.server.path`
2. `<repo>/target/debug/qlsp.exe`
3. `<repo>/target/release/qlsp.exe`
4. `PATH` 中的 `qlsp`

相对路径以第一个 workspace 目录为基准。

没有 workspace 时，基准换成扩展目录。

配置路径不是文件时扩展直接报错，不再回退自动发现。

## 本地安装

没有 bundled server，也没有 Marketplace 包。

所有产物都从同一份 checkout 构建。

```powershell
cargo build -p ql-cli -p ql-lsp

cd editors/vscode/qlang
npm install
npm run package:vsix
code --install-extension dist/qlang-0.1.0.vsix
```

产物名固定为 `dist/qlang-<package.json version>.vsix`。

扩展不打包 `qlsp`。要用 `qlang.server.path` 指向它，或让它出现在 `PATH` 上。

确认 server：

```powershell
.\target\debug\qlsp.exe --version
```

输出是 `qlsp 0.1.0`。扩展版本也是 `0.1.0`，两者必须一致。

## 设置

| 设置 | 类型 | 作用 |
| --- | --- | --- |
| `qlang.server.path` | string | `qlsp` 的绝对路径或工作区相对路径；留空走自动发现 |
| `qlang.server.args` | string[] | 传给 `qlsp` 的额外参数 |

## 能力范围

`qlsp` 在 `initialize` 声明：

- 同步：textDocumentSync，open/close 与全文同步。
- 导航：hover、definition、declaration、typeDefinition、implementation、references、documentHighlight。
- 符号：documentSymbol、workspaceSymbol、foldingRange、selectionRange。
- 补全：completion（含 resolve）、signatureHelp。
- 编辑：document/range/on-type formatting、rename（含 prepare）、codeAction（含 resolve）、codeLens（含 resolve）。
- 附加：inlayHint、semanticTokens full 与 range、documentLink、callHierarchy。
- 实验：typeHierarchy 走 `experimental.typeHierarchyProvider`，客户端支持时再动态注册。

callHierarchy 和 typeHierarchy 只处理当前打开文档。

跨文件查询未支持。

`documentLink` 声明 `resolveProvider: false`。

它把已解析的 dependency import 链到对应 `.qi` 接口文件。

可靠面仍按保守口径推进。

以 `docs/roadmap/current-supported-surface.md` 为准。

## 边界

- diagnostics 按文档 push，不是 workspace-wide push。
- organize imports 只处理连续顶层 `use` block。
- 完整 workspace-wide rename、refactor、code action、references index 未支持。
- 未发布到 Marketplace。

## 链接

- [安装与版本配套](../../../docs/getting-started/install.md)
- [VSCode 插件文档](../../../docs/getting-started/vscode-extension.md)
- [当前支持基线](../../../docs/roadmap/current-supported-surface.md)
