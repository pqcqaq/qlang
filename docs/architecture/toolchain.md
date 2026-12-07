# 工具链设计

> 最后同步：2026-11-30（提交口径 2026-11-29，2529 个提交）

## 目标

工具链由三部分组成：统一 CLI、共享 analysis 边界、project-aware 工作流。

实现分层见 [实现算法与分层边界](/architecture/implementation-algorithms)。

## 命令入口

入口是 `ql`，版本 0.1.0。

命令集合以 `crates/ql-cli/src/cli_usage.rs` 与 `crates/ql-cli/src/main.rs` 的分发为准。

```text
ql --version | ql version
ql check <file-or-dir> [--sync-interfaces] [--json]
ql fmt <file> [--write]
ql mir <file>
ql ownership <file>
ql runtime <file>
ql build <file-or-dir> [--emit llvm-ir|asm|obj|exe|dylib|staticlib] ...
ql run <file-or-dir> ...
ql test <file-or-dir> ...
ql project <subcommand> ...
ql ffi header <file> [--surface exports|imports|both] [-o <output>]
```

四个只读子工具各自输出一层中间结果，不落地产物：

- `ql mir` 渲染 MIR。输出 `body 0 add_one (item#0)`、`entry=bb0 return=bb1`、locals 与 scopes。
- `ql ownership` 渲染 ownership facts。输出 `ownership add_one` 与 locals / blocks。
- `ql runtime` 输出 runtime 要求。无要求时打印 `runtime requirements: none`。
- `ql fmt` 打印格式化结果。带 `--write` 时原子写回源文件。注释原样保留（`//`、`///`、`/* */` 的文本逐字节不变，只规范化其周围的排版），实测于 2026-12-03。

`ql check` 与 `ql build` 复用 `ql-analysis` 的分析快照。

## 关键子工具

### `ql build`

`ql build` 接受单个 `.ql` 文件，或 package / workspace 入口。

- 复用 analysis 完成 parse / HIR / resolve / typeck / MIR。
- 无语义错误时调 `ql-codegen-llvm` 产出文本 LLVM IR。
- 需要二进制产物时调外部 `clang` 与 `llvm-ar` / `llvm-lib`。

```powershell
ql build demo.ql
ql build demo --emit exe
ql build demo --profile release
ql build workspace --package app --target src/main.ql
ql build workspace --list
ql build workspace --json
```

默认输出根是 `target/ql/<profile>/`。单文件默认 `--emit llvm-ir`。

package / workspace 的 library target 默认 `--emit staticlib`。这个默认由 `project_target_build_options` 在未显式给 `--emit` 时套用。

显式给 `--emit` 时以命令行为准，单文件与 project 路径一致。

`--emit` 取值 `llvm-ir` / `asm` / `obj` / `exe` / `dylib` / `staticlib`。其它值报 `error: unsupported build emit target`。

`--header` 只在 `dylib` 与 `staticlib` 下有效，其它 emit 报 `build-side C header generation only supports ...`。

工具链发现规则见 `crates/ql-driver/src/toolchain.rs`：`QLANG_CLANG`、`QLANG_AR`、`QLANG_AR_STYLE` 可覆盖默认探测。

`QLANG_LEGACY_LOCAL_GENERIC_SPECIALIZATION` 控制 CLI 的本地泛型特化开关：默认开启，把本包泛型函数按调用现场展开成源码副本；设为 `0` / `off` / `false` / `no` 时关闭，改由 `ql-codegen-llvm` 按实例化各生成一份函数体（`ql_<module>_<index>_<name>__inst_<type>`）。延迟实例化（泛型体内的调用实参仍写 `T`，由外层实例化再解析）在开关两侧都能 lower（2026-12-05）：后端把 `Rvalue::Call.type_arguments` 按当前函数实例化的 substitutions 替换，并从调用图做工作队列闭包，泛型 `impl`/`extend` 方法体按块实例化各展开一次。开关关闭后仍被拒绝的形状：数组长度泛型（`[T; N]`）、泛型函数**当值**用（无调用点可定实例化），以及跨包 `.qi` 签名里的泛型实例化。

### codegen 中间产物与 `--keep-codegen`

`ql build` 默认把 codegen 中间产物（`.codegen.ll` / `.codegen.obj`）写进输出目录下的
`<output_dir>/.tmp/<pid>.<nanos>/` 暂存目录，而不是散落在输出目录顶层：

- 成功构建：整目录删除，输出目录不残留任何 `*.codegen.*` 文件；
- 构建失败（工具链错误、panic、进程被强杀）：保留该暂存目录便于排查，stderr 用
  `note: preserved intermediate artifact at ...` 逐条给出路径；`--json` 失败报告的
  `intermediate_ir` 仍是该 IR 路径；
- 每次构建开始时会清扫 `.tmp` 下已退出进程留下的陈旧暂存目录；
- `ql build --keep-codegen`（`ql run` / `ql test` 同样接受）在成功构建后保留本次的
  暂存目录，并用 `note: kept codegen intermediates at ...` 打印路径；`ql build --json`
  的 target 对象在保留时额外带 `intermediate_dir` 字段。

### `ql run`

`ql run` 按 executable build 规则构建并执行程序。

```powershell
ql run demo.ql
ql run workspace --bin app --profile release
ql run demo.ql -- --flag
```

程序入口是 `fn main() -> Int`。返回值即进程退出码。

带命令行的程序写 `fn main(argc: Int, argv: *mut *mut U8) -> Int`：宿主包装 `define i32 @main(i32 %argc, ptr %argv)` 把 C 的 `argc`/`argv` 交给它，`argc` 含程序名。实测于 2026-12-05：`ql run app -- a b c` 配 `return argc` 退出 4，`unsafe` 里读 `argv[1]` 首字节配 `-- A` 退出 65。`async fn main` 已随 S2 删除（旧语法现在只给迁移诊断），别的入口形状也有诊断。

### `ql test`

`ql test` 递归执行 `tests/**/*.ql`。

```powershell
ql test demo.ql
ql test workspace --list
ql test workspace --filter smoke
ql test workspace/tests/smoke.ql
```

- 单文件、package 与 workspace 入口都支持。
- `--target` 指定单个测试文件，`--filter` 按子串过滤，`--list` 只列出不执行。
- `--package` 只适用于 package / workspace / project-aware 入口。重复包名、非法包名和损坏成员元数据会在执行前报错。
- 测试产物落在 `<package_root>/target/ql/<profile>/tests/<relative>/<file>`。
- 相对包根位于 `tests/ui` 的用例走 UI 语义，其余走 smoke 语义。

### `ql project`

`ql project` 管理 package / workspace 的 manifest 与依赖图。

| 子命令 | 作用 |
| --- | --- |
| `init [dir]` | 生成单包、`--workspace` 或 `--stdlib <path>` 模板 |
| `add` / `remove` | 增删 workspace 成员，`remove` 支持 `--cascade` |
| `add-dependency` / `remove-dependency` | 增删本地 path 依赖 |
| `status` | 打印 manifest 种类、状态与成员接口状态 |
| `targets` / `target add` | 列出 build target，或补一个 `--bin` |
| `dependencies` / `dependents` | 查询正反依赖 |
| `graph` | 输出依赖图 |
| `lock` | 写 `qlang.lock`，`--check` 只校验 |
| `emit-interface` | 写 `.qi`，支持 `--changed-only` 与 `--check` |

`--json` 在 `status` / `targets` / `graph` / `dependencies` / `dependents` / `lock` 上可用。

`ql project init --help` 未支持，会报 `unknown ... option`。

## 包与工作区

manifest 是最小可用子集。解析在 `crates/ql-project/src/manifest.rs`，编辑在 `crates/ql-project/src/edit.rs`。

| 键 | 语义 |
| --- | --- |
| `[package].name` | 必填字符串，包名 |
| `[workspace].members` | 字符串数组，workspace 成员目录，可缺省 |
| `[dependencies]` | 本地 path 依赖表，值可为字符串或 `{ path = "..." }` |
| `[references].packages` | 旧的 path 依赖写法，与 `[dependencies]` 合并去重 |
| `[lib]` 的 `path` | 库 target 的入口文件，唯一允许的键 |
| `[[bin]]` 的 `path` | 二进制 target 的入口文件，唯一允许的键 |
| `[profile].default` | 只允许 `debug` 或 `release`，且 `[profile]` 只有这一个键 |

- 依赖只支持本地 path。版本号与 registry 依赖未支持。
- `[lib]` / `[[bin]]` 的未知键会被拒绝。
- 编辑侧实现在同文件的 `entry("dependencies")` / `entry("bin")` 一带。
- 锁文件名为 `qlang.lock`。

`ql project targets` 对 workspace 会按成员展开 target。

## 标准库

`stdlib` 是仓库内普通 Qlang workspace，不是内置 prelude，也不是 registry 包。

```text
stdlib/
├─ qlang.toml            # [workspace].members
├─ qlang.lock
├─ README.md
├─ packages/{core,option,result,array,test,string,io,memory,strconv,hashmap,out,in,task,chan,atomic,thread}
└─ examples/starter       # ql project init --stdlib 的模板
```

这个 workspace 今天有 16 个包（2026-12-06 复核）。manifest 的最小形态只写 `[package].name`：`std.core`、`std.option`、`std.string`、`std.io`、`std.hashmap` 就是这样。其余包额外写 `[dependencies]`，指向上游包：`std.result` → `../option`；`std.array` → `../core` + `../option`；`std.test` → `../array` + `../core` + `../option` + `../result`；`std.memory` → `../core`；`std.strconv` → `../core` + `../string`。

`[lib]` 表可以省略。没写时 `discover_package_build_targets` 回退到 `src/lib.ql`，条件是文件存在。`ql project targets` 因此仍列出 `lib: src/lib.ql`。

`[[bin]]` 表省略时同样回退到 `src/main.ql` 与 `src/bin/` 下的 `.ql` 文件。

| 包 | 职责 | 依赖 |
| --- | --- | --- |
| `std.core` | 基础类型与核心 API | 无 |
| `std.option` | `Option` carrier | 无 |
| `std.result` | `Result` carrier | `std.option` |
| `std.array` | canonical array API | `std.core` |
| `std.test` | 测试断言 | `std.array`、`std.core`、`std.option`、`std.result` |
| `std.string` | `String` 的查找、切分、大小写转换、拼接与替换 | 无 |
| `std.io` | `File`（拥有者兼调用面，`is_open`/`read`/`write`/`seek`/`size`/`close` 六个方法）与文件级读写入口 | 无 |
| `std.memory` | `alloc_bytes` / `realloc_bytes` / `*[T]` 与 `Box` / `Block` 一族裸内存操作 | `std.core` |
| `std.strconv` | 整数与字符串互转 | `std.core`、`std.string` |
| `std.hashmap` | `HashMap[K, V]` 的 `map_*` 一族 | 无 |
| `std.out` | 控制台输出：`write*` / `print_*` 自由函数与 `Line` 构造器 | `std.option`、`std.string` |
| `std.input` | 控制台输入 | `std.option`、`std.string` |
| `std.task` | `Task[T]` 的运行时辅助：`yield()`、`cancelled()`、`detach(task)`（`Task[T]` 本身是编译器内建） | 无 |
| `std.chan` | `Chan[T]` 消息通道（`send`/`recv`/`try_recv`/`close`） | `std.option` |
| `std.atomic` | `AtomicInt`/`AtomicBool`/`AtomicPtr[T]` 与内存序函数 | 无 |
| `std.thread` | 受控阻塞 worker（`sleep(ms)`、`workers()`） | 无 |

`stdlib/examples/starter` 是 package `stdlib.starter`，含 `lib` 与 `bin` 两个 target。

`ql project init --stdlib <path>` 从这个模板复制工程。

约定两条：

- 优先 generic carrier 与 canonical array API，不新增具体 carrier 或固定 arity wrapper。
- 模板生成的工程必须能直接跑 `ql check/build/run/test`。

## 接口产物

接口产物是 `.qi` 文件，写在包根目录，文件名为 `<package>.qi`。

- 供下游类型检查加载，不必重新解析全部依赖源码。
- 供 LSP 导航与补全。
- 状态由 `interface_artifact_status` 判定，含 valid 与 stale。
- `ql check --sync-interfaces` 在 package / workspace 入口下写 `.qi`，并输出 `loaded interface: ...`。
- 单文件入口下 `--sync-interfaces` 无效果。该开关只在 project 路径生效。
- `ql project emit-interface` 与 `ql build --emit-interface` 可单独产出。
- `ql project status` 会打印每个成员的接口状态。

`.qi` 当前只投影跨包的 public 面，不是完整模块 ABI。

- `pub trait` 的方法签名**连同默认体**一起记录；`impl Trait for Type` 记一段 impl 记录（重述了的方法带体，未重述的记成 `{}` 标记）。消费者靠这些记录把依赖 trait 的默认方法复制成 `extend`/`impl` 标记（M2-S3，2026-12-07）。
- 文件头仍是 `// qlang interface v1`：上述两类记录是可选段（无默认体、无 trait impl 时一个字不多写），旧 v1 产物照常可读、只是不桥接跨包 trait 默认方法。

## 编辑器体验

LSP 服务端是 `qlsp`，与 `ql` 同版本。

`qlsp` 的 initialize 能力见 `crates/ql-lsp/src/backend/capabilities.rs`：

| 能力 | 状态 |
| --- | --- |
| `textDocumentSync` | full，含 open / close |
| hover / definition / declaration / typeDefinition / implementation / references | 已支持 |
| documentHighlight / documentSymbol / workspaceSymbol | 已支持 |
| selectionRange / foldingRange | 已支持 |
| completion / signatureHelp | 已支持，completion 带 resolve |
| codeAction | 已支持，`QUICKFIX` 与 `SOURCE_ORGANIZE_IMPORTS` |
| formatting / rangeFormatting / onTypeFormatting | 已支持 |
| semanticTokens | range 与 full |
| codeLens / inlayHint | 已支持，codeLens 带 resolve |
| callHierarchy | 已支持 |
| rename | 已支持，`prepareProvider` 为 true |
| typeHierarchy | 走 experimental 动态注册 |

typeHierarchy 不在静态能力表里。它按 `experimental.typeHierarchyProvider` 与 `qlspDynamicTypeHierarchyProvider` 动态注册。

编辑器扩展在 `editors/vscode/qlang`。它是 thin client，不打包 `qlsp` 二进制。

- 扩展用 `vscode-languageclient` 连接服务端。
- `qlang.server.path` 留空时依次找 repo-local `target/debug/qlsp`、`target/release/qlsp`，最后回退 PATH。
- 命令 `qlang.restartLanguageServer` 重启服务端。

workspace-aware 支持范围以 [当前支持基线](/roadmap/current-supported-surface) 为准。

## 发布与生态

当前有 `qlang.lock` 和机器可消费的 JSON 输出。生态层仍是后置项。

未支持四项生态能力：registry 与 version solving、binary caching、doc hosting、模板市场。

## 当前已验证命令

以下命令在 `target\debug\ql.exe` 与 `target\debug\qlsp.exe`（均 0.1.0）上实跑过。退出码非 0 的情况在下面逐条说明。

```powershell
ql --version
ql build fixtures/codegen/pass/minimal_build.ql
ql run fixtures/codegen/pass/minimal_build.ql
ql check fixtures/codegen/pass/minimal_build.ql --json
ql check --sync-interfaces stdlib
ql test stdlib --list
ql test stdlib/packages/core/tests/smoke.ql
ql build stdlib --list
ql project targets stdlib
ql project status stdlib
ql project lock stdlib --check
ql mir fixtures/codegen/pass/minimal_build.ql
ql ownership fixtures/codegen/pass/minimal_build.ql
ql runtime fixtures/codegen/pass/minimal_build.ql
ql fmt fixtures/codegen/pass/minimal_build.ql
ql ffi header fixtures/codegen/pass/minimal_build.ql
qlsp --version
```

结果口径：

- `ql --version`、`ql version` 与 `qlsp --version` 都输出 `0.1.0`。
- `ql build` 默认写出 `target/ql/debug/minimal_build.ll`，退出 0。
- `ql run` 返回进程退出码 42，等于程序返回值。
- `ql check --json` 输出 schema `ql.check.v1`，退出 0。
- `ql check --sync-interfaces stdlib` 退出 0，打印 `loaded interface: ...`。
- `ql test stdlib --list` 报告 `6 discovered`，退出 0。
- `ql ffi header` 对没有 public `extern "c"` 函数体的文件退出 1 并报错，这是预期行为。

当前已知不绿一处：

- 仓库根 `ql check .` 退出 1，扫到有意保留的负例。

这份文档只描述当前工具链合同，不维护完整能力流水账。
