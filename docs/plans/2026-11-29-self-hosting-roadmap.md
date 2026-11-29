# 自举路线图

> 最后同步：2026-11-29。能力清单以 [当前支持基线](/roadmap/current-supported-surface) 为准；本页只保留自举的判断、阻塞项与推进切片。

自举是 Qlang 的语言目标：用 Qlang 写 Qlang 编译器。本页把这条目标拆成判定标准、当前阻塞项和四个阶段。当前事实面以 [开发计划](/roadmap/development-plan) 与 [当前支持基线](/roadmap/current-supported-surface) 为准。

## 判定标准

自举分三档。每档都有自己的验收方式。只做前一档、不开始后一档也算进度。

| 档位 | 内容 | 验收 |
| --- | --- | --- |
| B0 标准库自举 | `stdlib` 全部用 Qlang 写成，不再依赖 Rust 侧桥接 | `ql test stdlib` 全绿，且 5 个包的 `src/lib.ql` 覆盖现有 public API |
| B1 前端自举 | `ql-lexer`、`ql-parser`、`ql-hir` 三步用 Qlang 重写 | 用 Qlang 版前端解析 `fixtures/parser/` 与 `crates/` 下全部回归语料，结果与 Rust 版逐字节一致 |
| B2 完全自举 | 前端加 typeck、MIR、codegen 全部用 Qlang 写 | stage1 由 Rust 版编译；stage2 由 stage1 编译；stage2 再编译自己能复现同一份产物 |

B0 是当前唯一应该开工的档位。B1 要等语言能表达树和链表。B2 要等 B1 稳定。

## 当前结论

语言现在写不出编译器。这不是进度不够，而是缺几类构造。以下每条都在本仓库实测，报错原文照录。

### 没有容器

- 没有 `Box`、`Vec`。编译器所有结构都在这两者上，树与链表无处可写。
- `malloc` 只出现在 codegen 内联的 runtime 支持里。证据：`crates/ql-codegen-llvm/src/emitter.rs:7056` 的 `render_runtime_heap_declarations`。
- 用户代码可以用 `extern "c"` 声明 `malloc` 并调用 `malloc(8)`，构建通过；配合裸指针可读写这块内存。这是唯一一条可用的堆入口。
- 裸指针的剩余缺口是 `*p = v` 赋值与指针算术，写入仍需先转成数组或成员投影的赋值路径。

### 字符串是只读视图

- LLVM 表示是 `{ ptr, i64 }`。证据：`crates/ql-codegen-llvm/src/abi.rs:22`。
- 布局固定 16 字节。证据：`crates/ql-codegen-llvm/src/abi.rs:26`。
- `s[0]` 报 `indexing is not supported on type String; only arrays and tuples are indexable`。
- `s.len()` 报 `unknown member `len` on type `String``（`extend String` 能自己给 `String` 加方法，标准库还没这么写）。
- `a + b` 报 `binary operator + expects numeric operands, found String and String`。
- 能做的：当参数、当返回、`==`、字典序比较、放进 struct 字段。
- `for c in s` 过 `ql check`，到 codegen 报 `does not support for lowering yet`。字符串扫描无处可写。

### 字面量缺一半

`as` 转换与窄整数字面量已于 2026-11-29 补齐（见 `## 已修的阻塞项`）。剩下的是字面量种类与字符串内容：

- `char` 与 `Bytes` 类型存在于 `Ty`，但 `'a'` 报 `unexpected character`。
- `b"abc"` 报 `unresolved value b`。
- `let b: Bytes = "abc"` 报 `local binding value has type mismatch`。
- 十六进制、二进制、八进制、下划线写法到 2026-11-29 之前原样进 LLVM IR，clang 直接拒绝。这一条已修，见 `## 已修的阻塞项`。

### 集合只有定长

- 数组类型只有 `{ element, len }`。证据：`crates/ql-typeck/src/types.rs:14`。
- 数组字面量不能拼接：`[a, 4]` 报 `array literal item has type mismatch`。
- `a.len()` 在数组上报 `unknown member `len` on type `[Int; 3]`；`extend [Int; N]` 能补上这类方法，但泛型接收者还不能生成代码。
- `stdlib` 的 17 个 `std.array` 函数全是对定长数组的泛型包装。它们不是可增长容器。
- 编译器需要可增长的 token 流、诊断表、符号表、图节点表。

### 泛型进不了后端

- 泛型函数定义直接 lower 报 ``does not support generic functions yet``。证据：`crates/ql-codegen-llvm/src/emitter.rs:882`。
- 泛型 struct 报 ``does not support task-handle alias analysis `Box2` yet``。
- 泛型 struct 字面量 `Box2[Int] { value: 3 }` 连解析都过不去，报 ``expected `;` or end of block``。
- 跨包值 lower 报 ``does not support imported value lowering yet``。证据：`crates/ql-codegen-llvm/src/emitter.rs:6275`。
- 现在能用的只有 direct-call specialization：调用点先展开成具体实例，实例本身已无泛型参数。
- 泛型函数不被调用就不 lower，此时不报错；被当函数值取用才报 `does not support generic functions yet`。
- 泛型 struct 写成 `let b: Box2[Int] = Box2 { value: 3 }` 能过 `ql build`；把实参写进字面量才报解析错误。

### 没有文件与进程 I/O

- `ql-runtime` 只有能力枚举、hook 契约与 `InlineExecutor`。它没有 native 实现。证据：`crates/ql-runtime/src/capability.rs`、`crates/ql-runtime/src/hook.rs`。
- 读 `.ql`、写 `.ll`、调外部工具都要走 C ABI。`extern "c"` 已能调 `Int` 参数的函数。

### 表达式面偏窄

- 闭包用 `(x: Int) => x` 或 `(x) => x`，捕获也能用；`|x: Int| x` 不是 Qlang 写法，报 `expected expression`。
- 或模式 `1 | 2 =>` 报 `expected `=>` in match arm`。
- 元组字段访问 `p.0` 报 `expected expression`；`p[0]` 与 `let (a, b) = p` 可用。
- `match` 无范围模式：`0..10 =>` 报 ``expected `=>` in match arm``。
- 块后紧跟赋值的语句要手写 `;`。`if ... { }` 后面写 `b = 2` 报 ``expected `;` or end of block``。证据：`crates/ql-parser/src/parser/stmt.rs:140`。
- `loop` 只是语句。`let x = loop { break 1 }` 报 `expected expression`。

### 没有 prelude

- `Result`、`Option` 不在预置作用域。`fn f() -> Result[Int, Int]` 报 `unresolved type Result`。
- 必须写 `use std.result.{Result}`。`use` 语句不接受行尾分号，写 `use std.result.{Result};` 报 `expected item declaration`。
- `use` 之后 `Result`、`Option` 作返回类型仍被 codegen 拒：报 `does not support return type std.result.Result[Int, Int] yet`。根因是跨包类型不在后端白名单。
- 编译器内部类型用起来会很啰嗦。这不是阻塞项，但会一直挂着。

## 已修的阻塞项

开工后已修掉的条目，留档用于说明“阻塞项清单不长在”：

- 位运算（2026-11-29）。`& | ^ << >>` 与一元 `~` 已实现，优先级与 Rust 一致，作用在 `Int` 上。实现在 `crates/ql-lexer/src/token.rs`、`crates/ql-parser/src/parser/expr.rs`、`crates/ql-codegen-llvm/src/renderer.rs`。回归：`ramdon_tests/executable_examples/62_sync_bitwise_and_shift_expressions.ql` 与 `tests/codegen/pass/bitwise_operators.ll`。
- `as` 转换与窄整数字面量（2026-11-29）。整型之间可互转，`let n: U8 = 200` 这类字面量按期望类型落地并做范围检查。实现在 `crates/ql-ast/src/expr.rs`、`crates/ql-parser/src/parser/expr.rs`、`crates/ql-typeck/src/typing.rs`、`crates/ql-codegen-llvm/src/naming.rs`。回归：`ramdon_tests/executable_examples/63_sync_integer_cast_and_narrow_literals.ql` 与 `tests/codegen/pass/integer_cast_operators.ll`。
- 裸指针（2026-11-29）。`*const T` / `*mut T` 类型、`&x` 取地址、`*p` 解引用、`none` 空值、指针 `==` / `!=` 已实现，解引用与取地址要求 `unsafe {}`。实现在 `crates/ql-ast/src/expr.rs` 的 `UnaryOp::Deref` / `AddressOf`、`crates/ql-parser/src/parser/expr.rs` 的一元产生式、`crates/ql-typeck/src/typing.rs` 的 `require_unsafe_context`、`crates/ql-codegen-llvm/src/abi.rs` 的 `Ty::Pointer` 映射。回归：`ramdon_tests/executable_examples/64_sync_raw_pointer_address_and_deref.ql`（退出码 66）、`65_sync_raw_pointer_none_null_values.ql`（退出码 42）、`tests/codegen/pass/raw_pointers.ll`。未做的部分：`*p = v` 赋值、指针算术、`*const` 到 `*mut` 的隐式转换。
- 整数常量归一化（2026-11-29）。十六进制、二进制、八进制、下划线写法现在先转成十进制再进 LLVM IR。实现在 `crates/ql-codegen-llvm/src/literals.rs`，接线在 `crates/ql-codegen-llvm/src/renderer.rs` 的三处常量渲染与 `src/analysis.rs` 的两处 match pattern 渲染。回归：`ramdon_tests/executable_examples/61_sync_integer_literal_radix_normalization.ql` 与 `tests/codegen/pass/integer_literal_radix_normalization.ll`。

## 已经能用的

这些是自举的地基，不需要重做：

- 递归与互递归函数。
- `while` 循环；`defer` 按作用域 LIFO 执行。
- `struct`、嵌套 struct、字段赋值、`o.inner.v` 链式取字段。
- 定长数组、数组索引与索引赋值、多维数组 `[[Int; 2]; 2]`。
- `enum` 带 payload；`match` 支持整数字面量、布尔、字符串、payload 绑定、guard、嵌套、struct 解构、无兜底分支。
- `match` 可作表达式，`if` 可作表达式。
- `trait` 声明与 `impl Trait for Type`；`extend` 给 struct 加方法。
- `extern "c"` 块、`unsafe {}` 块、`ql ffi header` 生成头文件。
- 泛型 free function 的 direct-call specialization；数组长度泛型参数可当 `Int` 读。
- 函数值传递与调用。
- `?` 在 `Result` 返回位置上可解析。
- 函数返回 struct 与返回定长数组，调用点取值可用。
- 函数返回 `Option` 与 `Result` 只在不被调用时能 lower；一旦有调用点就报 `does not support return type std.result.Result[Int, Int] yet`，与 `### 没有 prelude` 同一根因。
- 裸指针：`*const T` / `*mut T`、`&x` 取地址、`*p` 解引用、`none` 空值、指针 `==` / `!=`（含与 `none`）。多级指针与 struct 字段里的指针同样可用。`*p = v` 与指针算术仍报错。

## 阶段

四个阶段按依赖排序。每阶段都有自己的出口标准，不以日历计。

### 阶段 A：能写非平凡程序

目标：一段几千行的 Qlang 代码能编译、运行、不靠 Rust 侧桥接。

- 窄整数字面量与 `as` 转换：`USize`、`U8`、`I32` 等。已于 2026-11-29 完成，见 `## 已修的阻塞项`。
- 位运算：`&`、`|`、`^`、`<<`、`>>`、`~`。已于 2026-11-29 完成，见 `## 已修的阻塞项`。
- 指针：`*const T` / `*mut T` 的类型、`none` 空值、`*p` 解引用、`&x` 取地址、`unsafe` 门控。已于 2026-11-29 完成，见 `## 已修的阻塞项`。剩余 `*p = v` 赋值与指针算术尚未实现。
- 堆：`Box[T]` 或等价的 `alloc` / `dealloc` 内置，加上 `malloc`/`free` 的 C ABI 路径。
- 字符串：索引、`len`、切片、拼接、与 `Bytes` 互转。
- 文件 I/O：`open`/`read`/`write`/`close` 走 C ABI，加一个 `ql-runtime` 的受控封装。
- 可变参数声明或数组初始化，替代固定 arity 包装。

出口标准：`examples/` 下有一个纯 Qlang 的千行级程序，`ql build` 与 `ql run` 走通，且不含 Rust 代码。

### 阶段 B：能写编译器前端

目标：lexer、parser、HIR 三步能用 Qlang 重写。

- 可增长集合：`Vec[T]` 或等价的动态数组，带 `push`、`len`、索引、`into` 数组。
- `HashMap` 或等价的关联容器，供符号表用。
- 泛型 struct 与泛型函数体直接 lower，不再只靠调用点展开。
- 完整 `match`：或模式、元组模式、嵌套 pattern、整数范围。
- 闭包与函数值：`|x| x` 的完整形态，含捕获。
- `?` 走真正的错误传播语义，不再只是语法接受。
- 错误恢复：多处诊断累积，而不是遇到第一个错就停。

出口标准：B1 档验收通过，即 Qlang 版前端与 Rust 版前端对同一语料输出一致。

### 阶段 C：能写编译器后端

目标：MIR 与 LLVM 文本 IR 生成用 Qlang 写。

- 浮点与位运算完整面，含常量折叠。
- arena / 区域分配：无 GC 下的批量释放策略。
- trait 静态派发收口：现在只有直接 trait method 调用。
- 字符串拼接与格式化的零拷贝路径。
- 大量小对象的分配吞吐：这是编译器的性能前提。

出口标准：Qlang 版 codegen 产出的 `.ll` 能参与现有 `tests/codegen/` 的 pass 对照。

### 阶段 D：自举本体

目标：B2 档验收。

- 用 Qlang 重写整个流水线，保留 Rust 版作为 stage0。
- stage1 由 stage0 编译。
- stage2 由 stage1 编译。
- 校验 stage1 与 stage2 产出的 IR 一致。

出口标准：三阶段产物可复现；仓库能只靠 Qlang 版编译器跑通全部回归。

## 测试方式

自举的每一条能力都要有可执行语料，不能只补语法。

- 每条新增能力进 `ramdon_tests/` 的 `ExecutableExampleCase` 表，按既有流程加编号文件与期望退出码。
- 后端形状白名单变更要同步 `tests/codegen/pass/` 与 `tests/codegen/fail/`。
- 自举阶段的每个切片都要有真实项目 smoke，而不是只跑单文件。
- 语言能力未落地时，文档写“未支持”，不写“计划中可用”。

## 非目标

- 不为了自举引入 GC。
- 不为了自举做多后端。
- 不在 B0 档之前开 trait solver 或 effect system。
- 不做完整的 C++ 模板互操作。

## 归档

本页由 2026-11-29 的自举评估派生。评估结论依据当天实测，逐条附文件与行号。

后续阶段收口时，把该阶段的“已落地”清单移到对应阶段稿。本页只保留判定标准与剩余阻塞项。
