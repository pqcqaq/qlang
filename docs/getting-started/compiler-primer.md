# 编译器、术语与生态入门

> 最后同步：2026-11-29

## 这篇文档写给谁

这页面向第一次系统接触编译器与工具链的读者。

它做两件事：

- 给出一张稳定的术语与分层地图。
- 把通用概念对到本仓库的 18 个 crate。

所有关于本仓库的说法都以 `crates/*` 的代码为准。

## 先记住一张总地图

一个编译型语言项目通常有这些层次：

```text
源码
  -> 词法分析（Lexer）
  -> 语法分析（Parser）
  -> AST
  -> 名称解析（Resolve）
  -> 类型检查（Type Check）
  -> 中间表示（HIR / MIR / LLVM IR）
  -> 所有权与数据流分析
  -> 代码生成（Codegen）
  -> 目标产物（.ll / .o / .obj / .a / .lib / .so / .dll / 可执行文件）
```

外围还有：

```text
  - 诊断系统（错误信息、span、fix-it）
  - 格式化器（Formatter）
  - LSP / 编辑器支持
  - 运行时（Runtime）
  - 标准库（Stdlib）
  - 构建 / 测试 / 文档 / FFI 工具
```

## 1. 编译器到底在做什么

编译器做四件事：

1. 把源码变成工具能稳定处理的结构。
2. 检查语法和语义错误。
3. 产出可执行文件、库或更底层的中间代码。
4. 给编辑器提供跳转、补全、重构等能力。

现代编译器项目还要承担：

- 落地语言规则。
- 做 IDE 语义服务的唯一真相源。
- 产出诊断与修复建议。
- 定义构建与互操作边界。
- 维护测试和回归。

## 2. 一条完整编译流水线，按层理解

### 2.1 源码、词法、Token

编译器先做词法分析，把文本切成 `Token`。

例如：

```ql
let answer = add(40, 2)
```

会被切成 `let`、`answer`、`=`、`add`、`(`、`40`、`,`、`2`、`)`。

这一步只解决“字符长什么样”。lexer 关心：

- 标识符
- 关键字
- 数字和字符串字面量
- 运算符和分隔符
- 注释和空白
- 每个 token 的源码位置

### 2.2 语法分析和 AST

parser 按语法把 token 组织成树，也就是 `AST`。

AST 更接近源码原貌。它回答：

- 这里是函数声明还是变量声明。
- 这里是 `if` 表达式还是 `match`。
- 谁包着谁。
- 哪些部分属于参数列表、返回类型、函数体。

AST 是 formatter、parser 诊断和 lowering 的输入。

### 2.3 名称解析、作用域和符号

AST 不含名字的含义。编译器还要知道：

- 变量 `x` 指的是哪一个 `x`。
- `User` 是类型名、模块名，还是别的东西。
- `self` 在当前上下文是否合法。
- 某个名字是局部绑定、参数、导入项，还是顶层定义。

这一步叫 `名称解析`。它靠 `作用域（scope）` 规则，把同名的字符对应到真实定义点。

缺这一步，类型检查、跳转定义、查找引用都做不稳。

### 2.4 类型检查和类型推断

类型检查提前发现整类逻辑错误，例如：

- 把字符串传给需要整数的位置。
- 条件表达式不是 `Bool`。
- 调用了一个不可调用的值。
- 返回值类型和函数签名不一致。

类型推断让编译器从上下文补出部分类型。推断不等于取消规则，它只是替人写重复类型。

本仓库目前是 first-pass typing。完整的类型推断和 trait solver 未支持。

### 2.5 HIR、MIR、IR：为什么还要中间表示

不同阶段需要的数据形态不同，所以要分层。

- `AST` 保留源码形状。
- `HIR` 更适合语义分析，会把语法糖正规化。
- `MIR` 更适合控制流、清理和所有权分析。
- `IR` 更靠近后端，例如 LLVM IR。

成熟编译器不会拿 AST 直接做完所有事。它逐层把问题转成更适合该层的形态。

### 2.6 控制流图、所有权分析、优化

代码进入 `MIR` 后，可以做与正确性和性能相关的分析：

- 控制流图（CFG）分析。
- 所有权、移动后使用、清理时机检查。
- 闭包捕获与逃逸事实分析。
- 死代码消除、常量折叠、内联等优化。

这里要分清两件事。

本仓库已有 CFG、moved-state、cleanup、closure capture 这类分析。

它们分别在 `crates/ql-mir` 与 `crates/ql-borrowck`。

本仓库没有自己的优化 pass 管线。

`ql build` 把文本 LLVM IR 交给外部 `clang`。本仓库不做死代码消除、常量折叠或内联。

### 2.7 诊断系统

好的诊断至少要有：

- 错误种类。
- 稳定的位置范围（span）。
- 主问题和次要提示。
- 必要时的修复建议。

诊断做得晚或做得弱，LSP、测试快照、CLI 输出都会跟着变差。

本仓库的诊断结构与渲染统一在 `crates/ql-diagnostics`。

### 2.8 代码生成、目标文件和链接

通过语义阶段后，编译器才进入代码生成。

典型路径：

```text
语言中间表示
  -> 目标后端 IR（例如 LLVM IR）
  -> 对象文件（.o / .obj）
  -> 链接器
  -> 可执行文件或库
```

常见产物：

- `.ll`：LLVM IR 文本
- `.o` / `.obj`：对象文件
- `.a` / `.lib`：静态库
- `.so` / `.dll` / `.dylib`：动态库
- 可执行文件：最终程序

本仓库的划分是：

- `crates/ql-codegen-llvm` 产出文本 LLVM IR，不链接 libLLVM。
- `crates/ql-driver` 调外部 `clang` 生成 obj、exe、dylib。
- 静态库由 `llvm-ar` 或 `llvm-lib` 归档。

环境变量 `QLANG_CLANG` 可以覆盖 clang 路径。

`QLANG_AR` 覆盖归档工具，`QLANG_AR_STYLE=lib|ar` 指定归档风格。

### 2.9 运行时、标准库和 FFI

只做 parser 和 codegen 的语言项目落不了地。还必须处理：

- 标准库怎么组织。
- 运行时要不要存在、负责什么。
- 如何和 C、C++、Rust 互操作。
- 构建系统如何交付库、头文件和链接参数。

所以编译器项目往往会长成工具链项目。

本仓库的运行时目前只有 hook 合同。

具体内容见 `crates/ql-runtime`。S3 起 `try_join`、`std.task.detach`、`std.task.cancelled` 已实现，ABI 为 v1.2（新增 `qlrt_task_detach`）。

## 3. 常见专有名词速查

### 3.1 前端和语言表面

| 名词 | 简单解释 | 你可以怎么理解 |
| --- | --- | --- |
| 词法分析 / Lexer | 把源码文本切成 token | 先按字形切块 |
| Token | 词法单元 | 关键字、标识符、数字、符号等最小块 |
| 语法分析 / Parser | 把 token 组织成语法结构 | 按规则搭树 |
| 语法 / Syntax | 代码怎么写才算合法 | 表面形状规则 |
| 语义 / Semantics | 代码到底是什么意思 | 运行和类型上的真实规则 |
| Grammar | 语法规则集合 | parser 参考的句法说明书 |
| AST | 抽象语法树 | 接近源码原貌的结构化树 |
| 优先级 / Precedence | 运算谁先结合 | 例如乘法先于加法 |
| 结合性 / Associativity | 同优先级运算如何分组 | 例如左结合、右结合 |
| 语法糖 / Syntactic Sugar | 写法更方便的表面能力 | 底层会展开成更基本形式 |

### 3.2 语义和中间表示

| 名词 | 简单解释 | 你可以怎么理解 |
| --- | --- | --- |
| Scope | 作用域 | 一个名字在哪些地方可见 |
| Symbol | 符号 | 一个可被引用的定义实体 |
| Name Resolution | 名称解析 | 把名字绑到真正定义上 |
| Type Checking | 类型检查 | 检查类型是否匹配 |
| Type Inference | 类型推断 | 让编译器补出部分类型 |
| HIR | 高层中间表示 | 比 AST 更适合语义分析 |
| MIR | 中层中间表示 | 比 HIR 更适合控制流和所有权分析 |
| IR | 中间表示 | 介于源码和目标代码之间的表示 |
| Lowering | 降低表示层级 | 把一种表示转成更适合下一层的表示 |
| Desugaring | 语法糖展开 | 把好写的表面语法还原成基础结构 |
| Pass | 编译阶段中的一次处理 | 例如一个 analyze pass 或 optimize pass |
| CFG | 控制流图 | 程序可能如何跳转的图 |
| SSA | 静态单赋值形式 | 一种常见 IR 组织方式，便于优化 |
| Monomorphization | 单态化 | 把泛型为具体类型生成专门代码 |
| Ownership | 所有权 | 谁负责一个值的生命周期 |
| Borrow Checking | 借用检查 | 检查别名、可变性、生命周期是否合法 |

### 3.3 后端、产物和互操作

| 名词 | 简单解释 | 你可以怎么理解 |
| --- | --- | --- |
| Codegen | 代码生成 | 把中间表示翻译到目标后端 |
| Backend | 后端 | 更靠近目标平台的一层 |
| Object File | 对象文件 | 还没链接成最终程序的机器码片段 |
| Linker | 链接器 | 把多个对象文件和库拼成最终产物 |
| Static Library | 静态库 | 构建时被打进目标程序 |
| Dynamic Library | 动态库 | 运行时加载的库 |
| ABI | 应用二进制接口 | 二进制层面的调用约定和布局规则 |
| FFI | 外部函数接口 | 不同语言之间的调用边界 |
| Runtime | 运行时 | 程序运行时需要的一层支持 |
| Stdlib | 标准库 | 语言官方提供的基础库 |
| AOT | 预先编译 | 先编译成目标产物再运行 |
| JIT | 即时编译 | 运行时边执行边编译 |

### 3.4 工程、工具和生态

| 名词 | 简单解释 | 你可以怎么理解 |
| --- | --- | --- |
| Diagnostics | 诊断系统 | 错误、警告、note、help 的统一输出 |
| Span | 源码位置范围 | 错误和跳转锚点的基础 |
| Formatter | 格式化器 | 把代码排成统一风格 |
| LSP | 语言服务器协议 | 编辑器和语言服务之间的协议 |
| Incremental Compilation | 增量编译 | 只重新编译受影响的部分 |
| Fixture | 测试夹具 | 测试输入样例 |
| Snapshot Test | 快照测试 | 锁定某个输出结果防回归 |
| Workspace | 工作区 | 多包、多 crate、多模块工程的统一组织 |
| Package Manager | 包管理器 | 管依赖、版本、发布和锁文件 |
| RFC | 设计提案机制 | 重大变化先写提案再落地 |

这些是通用术语，不代表本仓库都已实现。

本仓库有本地 workspace 与 lockfile。但没有 registry、版本求解和 publish 流程。

本仓库没有增量编译，也没有 RFC 目录或提案流程。

## 4. 初学者最常见的误区

- `Parser` 只是前端的一层，不等于编译器。
- `AST` 接近源码形状。稳定语义要在 resolve、typeck、HIR、MIR 之后才有。
- `LLVM` 不决定语法、类型系统、所有权规则、LSP 体验和工具链边界。
- 诊断不是“能报错”就算完成。还要稳定 span、主次标签、可测试输出和复用。
- 标准库与运行时不是一回事。前者是 API，后者是运行支撑。
- 好的 LSP 依赖稳定分析结果和统一语义真相源。
- 接管后端不等于接管优化。用 LLVM IR 也可能完全不做优化。

## 5. 一门编程语言项目的完整生态

把编译器理解成“把源码变机器码的程序”，会低估工程量。

| 生态部件 | 作用 | 为什么重要 |
| --- | --- | --- |
| 编译器前端 | lexer、parser、AST、diagnostics | 决定语言能不能被稳定读懂 |
| 语义层 | resolve、typeck、query system | 决定规则能否解释、工具能否共用 |
| 中层表示 | HIR、MIR、IR | 决定分析和后端能否长期维护 |
| 后端 | codegen、链接、产物输出 | 决定语言能否真的交付程序或库 |
| CLI | `build`、`check`、`fmt`、`test` | 决定日常开发是否顺手 |
| Formatter | 统一代码风格 | 降低风格分裂和 review 成本 |
| LSP | hover、definition、references、completion | 决定编辑器体验是否现代 |
| Runtime / Stdlib | 基础 API、资源模型、并发模型 | 决定语言能否写真实工程 |
| FFI / ABI 工具 | 头文件、桥接、链接辅助 | 决定能否接入现实世界 |
| 测试体系 | unit、fixture、snapshot、integration、ffi | 决定项目能否长期稳定演进 |
| 文档与设计稿 | 愿景、规范、路线图、阶段进展 | 决定决策能否沉淀和复盘 |
| 示例 | example、template | 决定新用户能不能上手 |

本仓库在这张表上的现状：

- 有：前端、语义层、HIR/MIR、LLVM 后端、CLI、Formatter、LSP、stdlib、FFI 头文件、测试体系。
- 有：文档站与 starter 模板。
- 未支持：增量编译、registry 与版本求解、publish 流程。
- 未支持：预编译 release、基准测试和 RFC 机制。

## 6. 编译器领域常见技术路线

### 6.1 解释器、编译器、转译器

- `解释器`：直接执行或逐步求值源码、字节码。
- `编译器`：把源码翻译成更低层、更接近机器的产物。
- `转译器`：把一种高级语言翻译成另一种高级语言，例如 TypeScript 到 JavaScript。

这三条路线可以并存。一个语言项目可以同时有解释执行、AOT 编译和 LSP。

### 6.2 手写前端 vs 生成器

- 手写 lexer / parser：控制力强，适合需要精确诊断和长期演化的项目。
- 生成器：上手快，但错误恢复和诊断定制受限。

选择取决于项目目标。本仓库手写。

### 6.3 自己写后端 vs 站在 LLVM 上

- 自写后端：自由度高，成本极大。
- LLVM 后端：快速获得成熟 IR、优化和目标平台支持。

很多新语言先站在 LLVM 上，把精力放在语言规则和工具链边界。

站在 LLVM 上有两种接法：

- 链接 libLLVM（`llvm-sys`、`inkwell` 之类）。
- 只产出文本 LLVM IR，再调外部 `clang`。

本仓库选第二种。它不引入 LLVM 链接依赖，代价是要有外部 clang。

### 6.4 GC、手工内存、所有权推断

- GC 路线：开发体验轻，但运行时和 FFI 成本更高。
- 手工内存路线：贴近底层，心智负担大。
- 所有权与借用推断路线：试图兼顾安全和性能。

这类选择会反向影响语法、类型系统、运行时、诊断和工具链。

本仓库走所有权与清理分析路线，不做 GC。

## 7. 把这些概念映射到 Qlang 仓库

本仓库可以当作一张“编译器地图对应实物”的样本。

| 概念 | Qlang 中的目录 / crate | 当前职责 |
| --- | --- | --- |
| 源码位置与 span | `crates/ql-span` | 统一位置范围和行列换算基础 |
| Lexer | `crates/ql-lexer` | 把源码切成 token |
| AST | `crates/ql-ast` | 源码导向语法树定义 |
| Parser | `crates/ql-parser` | 递归下降解析和 parser diagnostics |
| Formatter | `crates/ql-fmt` | 基于 AST 的格式化 |
| 统一诊断模型 | `crates/ql-diagnostics` | parser、semantic、backend 共用诊断结构和渲染 |
| HIR | `crates/ql-hir` | AST 到更适合语义分析的高层中间表示 |
| 名称解析 | `crates/ql-resolve` | 作用域图和 resolution map |
| 类型检查 | `crates/ql-typeck` | first-pass typing 和语义诊断 |
| 统一分析入口 | `crates/ql-analysis` | 把 parse、HIR、resolve、typeck、query 串起来 |
| MIR | `crates/ql-mir` | 控制流、cleanup、closure facts 的中层表示 |
| Ownership 分析 | `crates/ql-borrowck` | moved-state、cleanup、closure capture 事实分析 |
| 运行时 hook 合同 | `crates/ql-runtime` | task/executor 抽象与 runtime hook ABI 合同 |
| 项目、workspace 与 `.qi` 接口 | `crates/ql-project` | manifest graph、`.qi` 路径与状态、interface load/render |
| LLVM 后端 | `crates/ql-codegen-llvm` | 受控子集的文本 LLVM IR 生成 |
| Build 与 FFI 编排 | `crates/ql-driver` | `build`、header emit、外部工具链调用、产物落盘 |
| CLI | `crates/ql-cli` | `check`、`build`、`run`、`test`、`project`、`ffi`、`fmt`、`mir`、`ownership`、`runtime` |
| LSP | `crates/ql-lsp` | hover、definition、references、completion、rename、`workspace/symbol` 等 |
| 黑盒诊断测试 | `tests/ui` | 锁定最终 CLI 诊断输出 |
| 黑盒 codegen / FFI 测试 | `tests/codegen`、`tests/ffi` | 锁定产物和真实 C / Rust 宿主互操作行为 |
| executable smoke 语料 | `ramdon_tests/` | committed sync / 并发可执行 smoke corpus |
| 设计与路线图 | `docs/` | 愿景、语言设计、架构、路线图、阶段进展 |

仓库里没有的目录：`.github/`、`spec/`、`rfcs/`、`benchmarks/`。

## 8. Qlang 当前阶段，放到总地图里看

已建立的阶段地基：

- P1：前端最小闭环。
- P2：HIR、名称解析、first-pass typing、统一诊断、最小 query/LSP。
- P3：结构化 MIR、ownership facts、cleanup-aware 分析、closure 基础。
- P4：LLVM 后端、`ql build`、object / exe / staticlib / dylib 路径。
- P5：最小可用 C FFI 闭环，含头文件生成。
- P6：same-file 的 query、rename、completion、semantic tokens 与 LSP 对齐。
- P7：进行中，保守扩 async、runtime、staticlib、Rust interop。
- P8：进行中，package/workspace manifest、`.qi` interface、依赖支撑的跨文件工具。

阶段状态以 [阶段总览](/roadmap/phase-progress) 为准。

### 8.1 现在如何用 CLI 起一个最小工作区

`ql-cli` 可以直接生成 package 和 workspace 骨架。

初始化 package：

```bash
ql project init demo-package
```

初始化并依赖仓库内 stdlib：

```bash
ql project init demo-package --stdlib <repo>/stdlib
```

第二条会写入 quoted-key 形式的本地依赖。

模板从 `<repo>/stdlib/examples/starter` 复制。

模板产出三个文件：`src/lib.ql`、`src/main.ql`、`tests/smoke.ql`。

初始化 workspace：

```bash
ql project init demo-workspace --workspace --name app
```

结构是：

```text
demo-workspace/
  qlang.toml
  packages/
    app/
      qlang.toml
      src/lib.ql
      src/main.ql
      tests/smoke.ql
```

生成后可以立刻执行：

```bash
ql project graph demo-workspace
ql check demo-workspace
```

有 clang 时还可以继续：

```bash
ql build demo-workspace
ql run demo-workspace
ql test demo-workspace
```

关于产物和默认行为：

- 单文件 `ql build x.ql` 默认只产出 LLVM IR，落在 `target/ql/debug/<stem>.ll`。
- 要可执行文件必须加 `--emit exe`。
- 对项目目录执行 `ql build` 时，还会写 lib 静态库与 `.qi` 接口。
- 只构建 bin 用 `ql build <dir> --bin main`。
- `ql run` 把进程退出码设为 `fn main() -> Int` 的返回值。
- `ql test` 也把 main 的返回值当测试结果。返回 42 会报 `FAILED, reason: test process exited with code 42`。

不要把 `ql check .` 当成「仓库整体通过」：在仓库根直接跑它会 exit 1，报错来自 `tests/codegen` 与 `tests/ui` 的负例。

跨包执行仍是保守切片。它覆盖 direct dependency 的这些入口：

- bridgeable public `const` 与 `static`。
- 受限的 public 顶层函数。
- direct-call 多实例泛型特化。
- public `extern "c"` 符号。
- public `struct`、`enum`、`type alias` 声明桥接。
- 这些 struct 上的受限 public receiver method forwarder。

未使用的泛型依赖导入会被忽略。实际调用但推不出单态化参数仍会报错。更宽的跨包 lowering 未支持。

继续阅读：

1. [项目愿景](/vision)
2. [编译器流水线](/architecture/compiler-pipeline)
3. [实现算法与分层边界](/architecture/implementation-algorithms)
4. [工具链设计](/architecture/toolchain)
5. [阶段总览](/roadmap/phase-progress)
6. [开发计划](/roadmap/development-plan)

## 9. 初学者建议怎么学这件事

如果你从零开始，按下面顺序学。

### 第一步：先搞清层

先记住这些层：

- lexer
- parser
- AST
- resolve
- typeck
- MIR / IR
- codegen
- linker
- runtime / stdlib / FFI / LSP

### 第二步：把“源码到产物”的路径想通

至少要能讲清：

- 源码怎么变成 token。
- token 怎么变成 AST。
- AST 怎么进入语义层。
- 语义层怎么定下名字和类型。
- 中间表示为什么要分层。
- 最终怎么变成对象文件、库和可执行文件。

### 第三步：开始看一个真实仓库

本仓库适合这一步，因为 crate 边界清楚。建议顺序：

1. 先看 [编译器流水线](/architecture/compiler-pipeline)。
2. 再看 [实现算法与分层边界](/architecture/implementation-algorithms)。
3. 然后对照 `crates/` 逐个理解。
4. 最后看某个具体阶段的实现。

### 第四步：把编译器当成系统工程

后面会经常遇到这些问题：

- 诊断怎么设计。
- 测试怎么防回归。
- LSP 怎么复用语义真相源。
- ABI / FFI 怎么做稳。
- 设计决策怎么沉淀。

这些都属于编译器工程。
