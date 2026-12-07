# 编译器流水线

> 最后同步：2026-11-30（提交口径 2026-11-29，2529 个提交）

## 实现语言选择

工具链用 Rust 实现，口径是 edition 2024。

- 内存安全与并发安全适合长期维护大型编译器。
- 生态里有成熟的 parser、diagnostics、arena、LSP 方案。
- 构建 CLI、增量缓存与测试工具的成本更低。

前端不链接 LLVM 库。仓库没有 `llvm-sys`、`inkwell` 依赖。后端只产出文本 LLVM IR。

分层细节见 [实现算法与分层边界](/architecture/implementation-algorithms)。

## 总体流水线

主路径是 AST -> HIR -> resolve -> typeck -> MIR -> 文本 LLVM IR。

```text
source
  -> ql-lexer          # token
  -> ql-parser         # ql-ast
  -> ql-hir            # AST -> HIR，稳定 ID
  -> ql-resolve        # scope graph
  -> ql-typeck         # 类型检查与语义诊断
  -> ql-mir            # CFG、cleanup、local
  -> ql-borrowck       # ownership facts
  -> ql-codegen-llvm  # 文本 LLVM IR（返回 String）
  -> ql-driver         # 调外部 clang / llvm-ar / llvm-lib 落地产物
```

`backend specialization / monomorphization` 只是 generic codegen 的扩展位。仓库里没有独立的 monomorphization pass。

`ql-analysis` 把 parse 到 borrowck 的全部结果聚合成一个 `Analysis`。CLI、LSP 和 project queries 共用它。

## 分层原则

### AST

AST 贴近源码，只承载语法结构，不承载语义。

- `item` / `type` / `stmt` / `pattern` / `expr` 节点都直接携带 span。
- span 从第一个版本就带，避免 LSP 和 diagnostics 反向逼迫 AST 重构。
- 控制流头部表达式有独立解析约束。`if` / `while` / `for` / `match` 头部不会被结构体字面量歧义污染。
- parser 按职责拆成 `item` / `expr` / `pattern` / `stmt` 模块，不回到单个巨型文件。
- 函数签名抽象同时服务普通函数、trait item 和 extern item。

### HIR

HIR 是语义导向的前端表示，也是 LSP 查询的基础。

- `ql-hir` 负责 AST 到 HIR 的 lowering。
- `item` / `type` / `block` / `stmt` / `pattern` / `expr` / `local` 各进独立 arena。
- 从第一天引入稳定 ID。pattern 里的绑定名在 lowering 时转成 `LocalId`。
- AST 保留精确 name span。范围包括 declaration name、generic param、param、pattern field、struct literal field、named call arg、closure param。
- HIR 在 lowering 时正规化 surface shorthand。`Point { x }` 的 pattern 字段变成真实 binding pattern。
- 同一套正规化把结构体字面量字段变成真实 `Name("x")` 表达式。
- HIR 保留 span，供 diagnostics、name resolution 和 IDE 查询复用。

HIR 只是语义前置层。名称解析、约束求解和查询系统不塞进这一层。

`crates/ql-hir/tests/lowering.rs` 覆盖 shorthand 正规化、closure param span 和 named call arg span。

### Name Resolution

名称解析单独成层，位于 HIR 之上。作用域与名称查找不散落进 type checker。

- `ql-resolve` 构造 lexical scope graph。
- 它建立值命名空间与类型命名空间的第一层引用关系。
- scope graph 覆盖 module、callable、block、closure、match arm 和 for-loop binding scope。
- 它保留 item scope 与 function scope，`ql-analysis` 不必重放遍历顺序。
- receiver parameter 的精确 span 已从 AST 打通到 HIR。查询锚定 `self` / `var self` / `move self` 本身。
- named path 保留 segment span，`Command.Retry(...)` 能锚定尾段 token。
- import alias 先固化成 source-backed `ImportBinding`，再进入 query index。

`ql check` 的流水线是 parser -> HIR lowering -> resolve -> semantic checks。

当前支持 best-effort 解析。覆盖范围：

- local binding、regular param、receiver `self`。
- generic param、top-level item、import alias。
- builtin type、struct literal root、pattern path root。

诊断保持保守，只报绝对可靠的错误。

multi-segment unresolved global 与 unresolved type 仍然延后。原因是 import / module / prelude 语义还没稳定。

回归在 `crates/ql-resolve/tests/`，按 value / type / scopes / rendering 分组。

### Type Checking

`ql-typeck` 是真实类型检查层，不只是 duplicate checker。

已落地的检查：

- duplicate-oriented diagnostics。
- return-value 类型检查。
- `if` / `while` / match guard 的 `Bool` 条件检查。
- callable 调用的 arity 与 argument type 检查。
- top-level `const` / `static` 值引用的声明类型传播。
- tuple 多返回值 destructuring 的第一层约束。
- direct closure 对 expected callable type 的 first-pass 检查。
- struct 与 enum struct-variant literal 的 field / missing-field 检查。
- 源码层 fixed array 类型 `[T; N]`，长度字面量 lower 成统一语义长度。
- homogeneous array literal 推断，并在 fixed-array 上下文复用声明元素类型。
- 保守 tuple / array indexing。覆盖 array element projection、可折叠整数常量索引、immutable local alias 索引、index 类型检查与 tuple 越界诊断。
- equality operand 兼容性检查与 comparison 数值兼容性检查。
- `=` 的赋值检查。约束 `var` local 与 `var self`，并拒绝 `const` / `static` / function / import binding。
- 已开放的写入面：tuple index、struct field、fixed-array literal index。
- 已开放的 dynamic array 写入：非 `Task[...]` 元素的赋值，以及 `Task[...]` 的保守写入与重初始化子集。
- struct member existence 检查。
- same-file local import alias 的 value / callable typing。
- ambiguous method 的显式 type diagnostics。
- invalid projection receiver 给出显式诊断。
- invalid struct-literal root 给出显式诊断。
- invalid pattern-root shape 给出显式诊断。
- invalid path-pattern root 给出显式诊断。
- 以上四类都不退化成 `unknown`。
- same-file `const` / `static` 的 path-pattern literal folding 与 pattern root / literal 兼容性检查。
- struct pattern unknown-field 检查。

当前保守边界：

- 未解析成员调用、通用索引协议、import prelude 细节仍退化为 `unknown`。
- local import alias 的 value / callable typing 只限 same-file、single-segment、可规范化到本地 function / const / static 的场景。foreign import 与更深的 module graph 延后。
- invalid projection / struct-literal root / pattern-root 诊断只在“类型已知且明确不支持”时触发。
- 非标量 `const` / `static` 的 bare path pattern 报 unsupported。cross-file 与更深 module path 继续保守。
- ambiguous method 的编辑查询只接受唯一 candidate。
- 完整 trait solving、泛型实参推断、effect checking、flow-sensitive narrowing 都未支持。
- 默认参数只停留在语言设计稿，没有进入 AST / HIR / type checker。

回归在 `crates/ql-typeck/tests/`，按 duplicates / typing / rendering / async_typing 分组。

### Analysis Boundary

`ql-analysis` 是 parse / HIR / resolve / typeck 的统一分析入口。

`analyze_source` 在 parse 成功后始终返回可查询的 `Analysis`。`Analysis` 暴露：

- AST / HIR snapshot。
- `ResolutionMap`。
- `TypeckResult`。
- 聚合后的 diagnostics。
- `expr` / `pattern` / `local` 的第一层类型查询。
- 基于源码 offset 的 `symbol_at` / `hover_at` / `definition_at` / `references_at` / `prepare_rename_at` / `rename_at`。
- 基于源码 offset 的 `completions_at`。
- 基于源码文件快照的 `semantic_tokens`。

位置语义查询覆盖：

- top-level item name、local binding、regular parameter、generic parameter、receiver `self`。
- enum variant token（definition、pattern use、constructor use）。
- struct field member token、唯一 impl / extend method member token。
- named type root、pattern path root、struct literal root。
- import alias 的 source-backed hover / definition / 同文件 reference / 同文件 rename / semantic token。
- builtin type 的 hover / references / semantic token。builtin 没有 source-backed definition 与 rename。

查询一律从 `QueryIndex` 的 occurrence 出。LSP 只做协议投影，不重新猜语义。

same-file rename 已开放的符号：

- function、`const`、`static`、`struct`、`enum`、variant、trait、type alias。
- field、method（唯一 candidate）、local、parameter、generic、import。

仍未开放 rename 的情况有五种：

- ambiguous method、receiver、builtin type。
- 从 shorthand field token 发起的 field rename。
- cross-file rename。

completion 当前覆盖四类位置：

- 同文件 lexical scope。
- parsed member token。
- parsed enum variant path。
- local import alias 到本地 enum item 的 follow-through。

semantic tokens 只覆盖已经进入 `QueryIndex` 的 source-backed symbol。

回归在 `crates/ql-analysis/tests/`，含 `queries.rs`、`package_queries.rs`、`package_symbols.rs`、`package_rename.rs`、`package_completion.rs`。

### MIR

MIR 用显式 CFG 表达控制流与所有权动作，是 borrow、escape、drop 和 codegen 的输入。

`ql-mir` 承接 HIR -> MIR lowering，body 包含：

- 稳定的 body / block / statement / local / scope / cleanup ID。
- basic block 与 terminator 结构。
- local / temp / return slot / lexical scope。
- `defer` 注册与显式 cleanup 步骤；cleanup 有两种 `CleanupKind`：`Defer { expr }` 与 `Drop { local }`（`crates/ql-mir/src/scope.rs:34-45`）。

`if` / block tail / `while` / `loop` / `break` / `continue` 已 lower 到显式 CFG。`match` 与 `for` 保持为结构化高层 terminator，不硬编码成状态机。

`ql-borrowck` 是 MIR 之上的独立 ownership facts 层。

- 它只跟踪 MIR local 的 moved-vs-usable 状态，不是完整 borrow checker。
- block entry / exit 状态、read / write / consume 事件与 merge 规则已固定成可测试输出。
- 只有一种用户可见消费语义会触发诊断：direct local receiver、唯一匹配的 method candidate、`move self`。
- `RunCleanup` 驱动 deferred expr 的 read / consume / root-write，LIFO 顺序影响诊断；同一个 `RunCleanup` 也驱动 `CleanupKind::Drop` 的代码生成（`crates/ql-codegen-llvm/src/renderer.rs:172-175` 按 `kind` 分两臂，`Drop` 走 `render_drop_glue`）。作用域退出顺序固定为 `defer` → 析构 → `StorageDead`（`crates/ql-mir/src/lower.rs:2823-2831`），所以析构的诊断排在 deferred expr 之后。
- `move self` 的消费时机在参数求值之后。
- `move` closure 创建会消费 direct-local captures；普通 capture 记一次真实 read。
- closure 有稳定 MIR identity。`ql ownership` 渲染保守 may-escape facts。

`ql-analysis` 把 MIR 与 ownership 结果纳入统一快照。`ql mir` 与 `ql ownership` 直接渲染文本。

回归在 `crates/ql-mir/tests/lowering.rs` 与 `crates/ql-borrowck/tests/ownership.rs`。

## 查询系统

编译器、CLI、LSP 和 package queries 复用同一查询边界。它不是增量数据库。

今天真实存在的边界：

- `ql-analysis` 聚合 parse / HIR / resolve / typeck / MIR / borrowck，维护统一 query index。
- same-file 查询与 dependency-backed package queries 复用同一份 analysis identity。
- same-file 查询包括 symbol、hover、definition、references、rename、completion、semantic tokens。
- `ql-cli`、`ql-lsp`、`ql-project` 的 package / workspace 路径都建立在这条边界上。
- project-aware `ql build/run/test` 把 direct dependency 的 public `extern "c"` 符号投影到 root target 的输入。跨包 lowering 未支持。

好处是 `ql check` 与 `qlsp` 不各自维护一套语义逻辑。

后续若引入真正的增量查询数据库，它挂在这条边界后面，不重写并行语义实现。

## 诊断架构

诊断单独成层，由 `ql-diagnostics` 统一承载 `Diagnostic` / `Label` / renderer。

- `ql check` 同时输出 parser 与 semantic diagnostics。
- duplicate 诊断区分 primary / secondary label，header 锚定真实 duplicate 位置。
- duplicate 检查覆盖 10 类声明位置。
- 第一组：top-level definition、generic parameter、function parameter、enum variant。
- 第二组：trait / impl / extend method、pattern binding、struct field。
- 第三组：struct-pattern field、struct-literal field、named call arg。
- 调用参数结构检查拒绝“命名参数之后又出现位置参数”。
- span 与文件映射已实装。
- `ql check --json` 与 `ql build --json` 输出逐条 diagnostics。
- 每条含 `severity`、`message`、`labels`（带 offset 与行列）和 `notes`。
- 实现见 `crates/ql-cli/src/cli_json_diagnostics.rs`。

未支持：稳定的错误码体系、fix-it 建议、`code` 字段。diagnostics JSON 结构当前无版本号，属于可调整面。

## LLVM 后端边界

LLVM 只出现在 codegen 层。语义分析与中间表示保持解耦。

真实实现分两步：

1. `ql-codegen-llvm` 产出**文本 LLVM IR**。`emit_module(CodegenInput<'_>) -> Result<String, CodegenError>` 返回 `String`。
2. `ql-driver` 调外部 `clang` 与 `llvm-ar` / `llvm-lib` 落地产物。

`crates/ql-driver/src/toolchain.rs` 是工具链发现与调用的真相源：

- `QLANG_CLANG` 覆盖 clang 路径。缺省时在 PATH 上找 `clang.exe` / `clang.cmd` / `clang.bat`。
- `QLANG_AR` 覆盖 archiver 路径。Windows 候选 `llvm-ar` / `llvm-lib`，类 Unix 候选 `llvm-ar` / `ar`。
- `QLANG_AR_STYLE=lib|ar` 指定 archiver 风味。
- 两者缺失时报错并提示安装方式，不做静默回退。

产物映射（`crates/ql-driver/src/build.rs`）：

| `--emit` | 产物 | 执行工具 |
| --- | --- | --- |
| `llvm-ir` | `.ll` | 无 |
| `asm` | `.s` | `clang -S` |
| `obj` | `.o` / `.obj` | `clang -c` |
| `exe` | `.exe` / 无扩展 | `clang` 链接 |
| `dylib` | `.dll` / `.so` / `.dylib` | `clang -shared` |
| `staticlib` | `.lib` / `.a` | `llvm-ar` / `llvm-lib` |

`BuildEmit` 的 `Default` 是 `LlvmIr`。单文件 `ql build x.ql` 默认 `--emit llvm-ir`。

package / workspace 的 library target 默认 `--emit staticlib`，见 `crates/ql-cli/src/build_outputs.rs` 的 `project_target_build_options`。

默认输出路径是 `target/ql/<profile>/<stem><ext>`，由 `default_output_path` 计算。

其它后端边界：

- `ql-codegen-llvm` 区分 program mode 与 library mode。前者把用户态 `main` lower 成内部符号并补宿主 wrapper，后者直接导出 free function 集合。
- 顶层函数与 `extern` block 声明统一走 `FunctionRef`，extern C direct call 能进入 typeck / MIR / LLVM IR。
- 顶层 `extern "c"` 函数定义使用稳定 C 符号名，不做内部 mangling。
- `dylib` 构建先投影 exported C symbol 列表，Windows 下转成 `/EXPORT:<symbol>` 链接参数。
- C header 投影有两处入口：`ql ffi header` 与 `ql build --header*`。build 侧只允许 `dylib` 与 `staticlib`。
- project-aware `build/run/test` 会把 direct dependency `.qi` 里的 public `extern "c"` 签名注入 root target，并在 link 时附上预构建的 dependency staticlib。

未支持四类后端边界：

- 独立 linker family discovery。
- runtime startup object。
- 任意 shared-library surface。
- 完整跨包 Qlang lowering。

## 测试策略

测试分四层：crate 内单元与回归、仓库根黑盒快照、夹具语料、真实宿主互操作。

| 层 | 位置 | 规模 |
| --- | --- | --- |
| crate 内回归 | `crates/*/tests/`、模块目录 `tests.rs`、`*_tests.rs`、`src/lib_tests.rs`、`src/tests/` | 按 crate 分组 |
| UI diagnostics 快照 | 夹具 `tests/ui/`，驱动 `crates/ql-cli/tests/ui.rs` | 42 组 `.ql` + `.stderr` |
| codegen 快照 | 夹具 `tests/codegen/{pass,fail}`，驱动 `crates/ql-cli/tests/` | 147 个黄金文件（134 个 `.ll` + 6 个 `.h` + 7 个 `.txt`，2026-12-07 实测）；失败侧 28 个 `.ql` 与 29 个 `.stderr` |
| FFI 快照与集成 | `tests/ffi/`、`crates/ql-cli/tests/ffi*.rs` | 12 个 pass 文件 |
| codegen 语料 | `fixtures/codegen/pass` | 236 个 `.ql`（2026-12-07 实测） |
| parser 语料 | `fixtures/parser/{pass,fail}` | 各 3 个 |
| executable smoke | `ramdon_tests/` | 393 个 `.ql`（`executable_examples` 171 + `async_program_surface_examples` 222；其中 sync 用例 148、fiber 9、project 11，另有 2 个 `README.md` 与 14 个 `.toml`；2026-12-07 实测；`git ls-files ramdon_tests` 共 409 个文件） |

- 黑盒用例驱动真实 `ql` 二进制，不直接调库函数。
- `tests/ffi/pass/*.header-surface` 为单个夹具声明 header surface，避免特判散回测试源码。
- 真实 FFI smoke 在同一次 `ql build --header-output` 里拿到 library artifact 与 C header，再让宿主消费生成的头文件。

当前回归状态只剩一处不绿：

- 仓库根 `ql check .` 退出 1。它扫到有意保留的负例，见 [仓库目录结构](/architecture/repository-structure) 的扫描与跳过规则。
- `cargo test -p ql-cli --test ffi` 已绿：5 passed / 0 failed。此前失败的 `ffi_exports_load_from_c_dynamic_harnesses` 与 `ffi_committed_examples_run` 已修，原因是 `crates/ql-driver/src/toolchain.rs:192` 的 `windows_export_arguments` 现在按工具链分流：MSVC 走 `-Xlinker /EXPORT:<symbol>`（`:203-208`），MinGW 改写 `<stem>.export.def` 模块定义文件后当输入传给 ld（`:210-225`，路径在 `:701`）。

`default_target_triple()` 在 Windows 上固定返回 `x86_64-pc-windows-msvc`（`crates/ql-codegen-llvm/src/naming.rs:490-491`）。它与 MinGW clang 的 triple 不一致，因此导出规则不能只看 triple，还要看 clang 程序路径（`toolchain.rs:229` 的 `windows_dynamic_library_export_style` 先试 triple、再回落到 `windows_export_style_from_program_path`）。

这也是目录结构设计要前置考虑的原因。目录职责见 [仓库目录结构](/architecture/repository-structure)。
