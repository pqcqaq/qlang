# 自举路线图

> 最后同步：2026-12-07。能力清单以 [当前支持基线](/roadmap/current-supported-surface) 为准；本页只保留自举的判断、阻塞项与推进切片。

自举是 Qlang 的语言目标：用 Qlang 写 Qlang 编译器。本页把这条目标拆成判定标准、当前阻塞项和四个阶段。当前事实面以 [开发计划](/roadmap/development-plan) 与 [当前支持基线](/roadmap/current-supported-surface) 为准。

## 判定标准

自举分三档。每档都有自己的验收方式。只做前一档、不开始后一档也算进度。

| 档位 | 内容 | 验收 |
| --- | --- | --- |
| B0 标准库自举 | `stdlib` 全部用 Qlang 写成，不再依赖 Rust 侧桥接 | `ql test stdlib --link-input <libql_runtime.a>` 全绿，且 16 个包的 `src/lib.ql` 覆盖现有 public API |
| B1 前端自举 | `ql-lexer`、`ql-parser`、`ql-hir` 三步用 Qlang 重写 | 用 Qlang 版前端解析 `fixtures/parser/` 与 `crates/` 下全部回归语料，结果与 Rust 版逐字节一致 **（✅ 2026-12-08 达成：882 条 × 4 stage = 3528/3528；B36 旧口径 3452/3452）** |
| B2 完全自举 | 前端加 typeck、MIR、codegen 全部用 Qlang 写 | stage1 由 Rust 版编译；stage2 由 stage1 编译；stage2 再编译自己能复现同一份产物 |

B0 是当前唯一应该开工的档位。B1 要等语言能表达树和链表。B2 要等 B1 稳定。

## 当前结论

语言现在写不出编译器。这不是进度不够，而是缺几类构造。以下每条都在本仓库实测，报错原文照录。

### 没有内置容器

- 没有语言级 `Box`；`Box[Int]` 报 `unresolved type `Box``。`std.memory` 有库级的 `Box[T] { pointer: *mut T }` 与 `Block`，是 `pub struct` 而不是内建类型。
- 没有语言内置的 `Vec`。可增长数组现在是 `std.array` 的库级模式：`struct Vec[T] { store: *mut T, length: Int, slots: Int }` 加 `impl[T] Vec[T]` 的 10 个方法（`new`、`&self` 的 `len` / `capacity` / `is_empty` / `at`、`var self` 的 `set` / `push` / `pop` / `clear`、`move self` 的 `free`；`realloc` / `free` 走 `extern "c"`，另有 `vec_alloc` / `vec_release` 两个非泛型入口）。回归：`ramdon_tests/executable_examples/69_sync_growable_vec_with_heap_allocation.ql`（退出码 142）、`fixtures/codegen/pass/vec_grow_container.ql`。
- 堆入口仍只有两条：codegen 内联的 runtime 支持，以及用户自己 `extern "c"` 声明 `malloc` / `realloc` / `free`。证据：`crates/ql-codegen-llvm/src/emitter.rs` 的 `render_runtime_heap_declarations`。没有语言级 `alloc` / `dealloc`。
- 裸指针的缺口已补齐：`*p = v` 写穿、指针加减整数、指针相减、指针有序比较、指针互转与指针转整数都已实现（见 `## 已修的阻塞项`）。`&arr[i]` / `&holder.field` 取地址自 2026-12-03 起也已可用；裸指针的 `*` 偏移仍没有越界检查，但**定长数组按运行期下标取值**在 2026-12-05 起先 `icmp ult` 再 `getelementptr`，越界 `llvm.trap`。

### 字符串是只读视图

2026-12-04 复测，下列报错原文不变。

- LLVM 表示是 `{ ptr, i64 }`。证据：`crates/ql-codegen-llvm/src/abi.rs:22`。
- 布局固定 16 字节。证据：`crates/ql-codegen-llvm/src/abi.rs:26`。
- `s[0]` **已可读**（2026-12-05）：取第 0 个**字节**、类型 `Int`；下标必须是 `Int`，负字面量编译期报错，写穿仍报 `assignment through indexing is not supported yet`。旧的 `indexing is not supported on type `String`; only arrays and tuples are indexable` 已不再出现。
- `s.len()` 报 `unknown member `len` on type `String`。`String` 上没有方法，读它要靠库：`std.string` 的 2 个自由函数（`adopt` / `join`）与 21 个 `extend String` 方法（`len` / `byte_at` / `slice` / `concat` / `index_of` / `replace` / `split_into` / `cell` / `set_byte` 等）。方法必须先 `use std.string.String.{len}` 声明才挂到 `String` 上，只 `use std.string` 仍报 `unknown member`；挂上之后两种写法都可用：方法式 `text.len()` 与 `std.string` 的自由函数式。**`std.string` 自己的方法不能写成 `str.len(text)`**——`use std.string as str` 后 `str.len(text)` 报 `imported value lowering yet: `std.string` has no declaration in this module`，因为 `len` 是 `extend String` 的成员而不是包级函数；`std.array` 的 `len` 是包级自由函数，所以 `arr.len(values)` 可用。跨包 `extend String { pub fn len }` 也能给 `String` 加方法，但消费者必须写 `use dep.String.len` 才会挂上。实证（2026-12-04）：`text.len()` + `text.byte_at(1)` + `text.cell()` + `adopt(block, 3)` + `built.set_byte(0, 97)` 一起跑通，退出码 228。
- `a + b` 报 `binary operator + expects numeric operands, found String and String`；拼接用 `std.string` 的 `concat`。
- 能做的：当参数、当返回、`==`、字典序比较、放进 struct 字段，以及在库层做长度、切片、拼接、查找与替换。
- `for c in s` **已可用**（2026-12-05）：按字节迭代、每轮一个 `Int`，与 `s[i]` 同一个字节序列；不可迭代的值改在类型检查报 `cannot iterate over a value of type `{ty}``。

### 字面量缺一半

`as` 转换与窄整数字面量已于 2026-11-29 补齐（见 `## 已修的阻塞项`）。剩下的是字面量种类与字符串内容：

- `char` 与 `Bytes` 类型存在于 `Ty`，但 `'a'` 报 `unexpected character`。
- `b"abc"` 报 `unresolved value b`。
- `let b: Bytes = "abc"` 报 `local binding value has type mismatch`。
- 十六进制、二进制、八进制、下划线写法到 2026-11-29 之前原样进 LLVM IR，clang 直接拒绝。这一条已修，见 `## 已修的阻塞项`。

### 集合仍以定长为主

- 数组类型只有 `{ element, len }`。证据：`crates/ql-typeck/src/types.rs:17`。
- 数组字面量不能拼接：`[a, 4]` 报 `array literal item has type mismatch`。
- `a.len()` 在数组上报 `unknown member `len` on type `[Int; 3]`；`extend [Int; N]` 能补上这类方法，但泛型接收者还不能生成代码。**订正（2026-12-06，W2 phase2）**：`extend [Int; N]` / `extend [T, N] [T; N]` 的方法现在能生成代码并按接收者长度各实例化一份（例 111 exit 79）；`a.len()` 仍报 `unknown member`，因为 `std.array` 还没有给数组补 `len` 方法。
- `std.array` 现在有 22 个 `pub fn`：10 个定长数组 helper 加 `Vec[T]` 的 10 个方法与 `vec_alloc` / `vec_release`（实测于 2026-12-05）。可增长容器只到库级模式（见 `### 没有内置容器`），没有语言内置容器类型。
- 关联容器有了库级实现：`std.hashmap` 的 `MapIntInt` 是 `Int` 到 `Int` 的开放寻址表（`map_new` / `map_insert` / `map_get` / `map_remove` / `map_contains` 等，实测于 2026-12-02）。够写以 `Int` 为键的符号表索引；键类型要换成 `String` 还得自己写一份。
- 编译器需要可增长的 token 流、诊断表、符号表、图节点表。`Vec[T]` 模式够表达，但缺语言层容器与容量/生命周期便利。

### 泛型进不了后端

- 泛型函数体已能按调用点实例化 lower（2026-12-05）：后端 `mono::function_instantiations` 从 MIR 调用图做工作队列闭包，`__inst_<type>` 每实例化一份；泛型体内实参仍写 `T` 的调用也支持（延迟实例化），`impl[T]`/`extend[T]` 方法体按块实例化展开。
- 仍不支持：数组长度泛型实例化（`[T; N]`）、跨包 `.qi` 里的泛型实例化；泛型函数**当值**用仍拒绝，但只报一条 ``generic function `identity` can only be used as a call, not as a value`` 诊断（2026-12-05 起），不再有 `T` 参数/返回值级联。
  **订正（2026-12-06，W2 phase2）**：单包内的数组长度泛型实例化已落地——`[T; N]` 的函数、`impl`/`extend` 方法、`return N`/`[v; N]`/`N - 1` 都按长度单体化；跨包 `.qi` 的长度泛型**函数**也可用。仍不支持：跨包数组 `extend` 方法（C ABI 桥无法为未知长度生成 wrapper，现为明确 ``unknown member `m` on type `[Int; N]` `` 前端诊断，非 ICE）、长度表达式语法（`[Int; 3 + 1]`，R10 out of scope）、`fn f[N]() -> Int` 这类没有长度位置的泛型参数的值实参（`f[3]()` turbofish 无语法）。证据：`fixtures/codegen/pass/length_generics_values.ql`、`fixtures/codegen/pass/length_generics_extend_methods.ql`、`crates/ql-cli/tests/codegen_length_generics_ir.rs`、可执行例 110/111、`crates/ql-cli/tests/project_run_dependency_length_generics.rs`。
- 泛型 struct 现在能部分用：`let b: Box2[Int] = Box2 { value: 42 }` 这类由上下文推断字面量的写法能 `ql build`；显式写 `Box2[Int] { value: 42 }` 仍报 ``expected `;` or end of block``。泛型 impl 的方法也已能 lower（2026-12-01）。
- 跨包导入值现在走 module-qualified bridge：本地项目依赖 `stdlib` 后可以导入类型与函数并构建运行（2026-12-02 实测）。`extend <builtin>` 方法**按裸名**导入后当值用也已接通（2026-12-03，见 `docs/design/stdlib-api.md` 的 E3 与 `crates/ql-cli/tests/project_run_dependency_builtin_method_values.rs`）；普通泛型自由函数当值报的是 `does not support generic functions yet`（`crates/ql-codegen-llvm/src/emitter.rs:1167`），与 `imported value lowering`（`:7133`）是两条不同的拒绝路径（订正于 2026-12-03：此前把前者记成了后者）。
- monomorphization 只差长度泛型与跨包 `.qi` 两角（2026-12-05）：泛型自由函数、泛型 `impl`/`extend` 方法体、延迟实例化都已按实例 lower；`[T; N]` 的长度实参还没有地方记录（`Rvalue::Call.type_arguments` 只有 `Vec<Ty>`）。
  **订正（2026-12-06，W2 phase2）**：上述两角已补上——`Rvalue::Call` 现在同时带 `type_arguments: Vec<Ty>` 与 `length_arguments: Vec<TyArrayLen>`（`crates/ql-mir/src/operand.rs`），单体化按 `(类型替换, 长度替换)` 双键实例化并各发射一份函数体/方法体；跨包 `.qi` 导出的长度泛型函数由 bridge 按调用点数组绑定长度（`project_run_dependency_length_generics.rs`）。剩余一角是跨包数组 `extend` 方法（ABI 桥无法为未知长度生成 wrapper），见上一条订正。

### 文件 I/O 已有，进程 I/O 仍没有

- 文件 I/O 已经不是阻塞项。`std.io` 是纯 Qlang 包：`open` 返回一个持有 `FILE*` 的 `File`，`impl Drop for File` 在作用域结束时关闭它，`File` 自己就是调用面（实测于 2026-12-05：`is_open` / `read` / `write` / `seek` / `size` 是 `&self` 方法，`close(move self)` 是唯一的提前归还；`FileHandle` 那个可复制视图已随 `&self` 落地删掉，`file.handle.X(..)` 现在写作 `file.X(..)`）。另有一次性的 `write_file` / `read_file` / `exists` / `remove_file` / `rename_file` / `create_dir` / `remove_dir` / `join_path`。路径走 `_w` 系列入口，非 ASCII 路径可用；位置是 64 位。回归：`stdlib/packages/io/tests/smoke.ql` 的 17 个 case。已经在用它的真实程序：`examples/record-report`。
- `ql-runtime` 现在有 native 实现：fiber 调度（栈池、switch、park/wake）与 ABI v1.3 的 39 个符号（15 个 task/scope + 9 个 chan + 11 个 atomic + 4 个 thread）。证据：`crates/ql-runtime/src/fiber/` 与 `crates/ql-runtime/src/capability.rs`。
- 进程 I/O 仍没有：既没有语言级的 `exec`，也没有 `ql-runtime` 的受控封装。要起子进程只能自己 `extern "c"` 声明 `system` 之类。

### 命令行参数进得了 `main`，进程参数面仍窄

- `fn main(argc: Int, argv: *mut *mut U8) -> Int` 已可用（2026-12-05）。宿主包装 `define i32 @main(i32 %argc, ptr %argv)` 把 C 的 `argc`/`argv` 交给 Qlang 入口，`argc` 先 `sext i32 %argc to i64`；返回值仍按 `trunc i64 … to i32` 当退出码。实测于 2026-12-05：`return argc` 的包 `ql run app -- a b c` 退出 4、不带参数退出 1；`unsafe` 里读 `argv[1]` 首字节，`-- A` 退出 65、`-- "hello world"` 退出 104。回归：`fixtures/codegen/pass/main_with_arguments.ql`、`tests/codegen/pass/main_with_arguments.ll`、`crates/ql-cli/tests/project_run_basic.rs`。
- 参数面仍然只是裸 C 数组：没有 `String`、没有 `Vec[String]`、没有长度或越界的那种视图。要按字符串用还是自己走裸指针加 `none` 判断，`argv` 的 `*mut *mut U8` 与语言里的 `*mut` 一致。
- `async fn main` 不接受这两个参数（报 ``entry function `main` cannot take `argc`/`argv` parameters when it is `async` in the P4 backend foundation``），别的入口形状也报诊断而不是崩溃；原因写在诊断的 `note` 里。

### 表达式面偏窄

- 闭包用 `(x: Int) => x` 或 `(x) => x`，捕获也能用；`|x: Int| x` 不是 Qlang 写法，报 `expected expression`。
- 或模式 `1 | 2 =>` 已于 2026-12-07 支持（此前报 `expected `=>` in match arm`）。
- 元组字段访问 `p.0` 报 `expected expression`；`p[0]` 与 `let (a, b) = p` 可用。
- 范围模式 `0..10 =>` 已于 2026-12-07 支持（半开 `[0, 10)`、边界须整数字面量、仅分支顶层；仍然不支持 `0..=10`、负数边界与绑定范围）。
- `loop` 只是语句。`let x = loop { break 1 }` 报 `expected expression`。
- struct 模式进 `match` 已可用：`match p { Point { x: 7, y: 9 } => 11, _ => 22 }` 能编译运行（2026-12-02 实测）；或模式、元组模式与范围模式于 2026-12-07 落地（struct 模式缺字段现在只给 warning）。
- 关联函数调用已可用：`impl User { pub fn from_id(id: Int) -> User }` 之后 `User.from_id(1)` 能编译运行（2026-12-02 实测）。

### 没有 prelude

- `Result`、`Option` 不在预置作用域。`fn f() -> Result[Int, Int]` 报 `unresolved type Result`。
- 必须写 `use std.result.{Result}`。`use` 语句不接受行尾分号，写 `use std.result.{Result};` 报 `expected item declaration`。
- 组导入可用：`use std.option.{Option}`、`use dep.{Handle, open_handle, write_marker}` 都能 `ql check` 通过并运行（2026-12-02 实测）。
- 模块限定调用跨多个依赖也可用：`use std.array as arr` 加 `use std.string as str` 后，`arr.len(values)` 与 `str.adopt(block, 3)` 同时可用（2026-12-04 实测；`str.len(text)` 不行，`len` 是 `extend String` 的成员，见 `### 字符串是只读视图`）。
- 每个文件都要显式 `use`，`use` 语句不接受行尾分号这一点不变。编译器内部类型用起来会很啰嗦。这不是阻塞项，但会一直挂着。

## 已修的阻塞项

开工后已修掉的条目，留档用于说明“阻塞项清单不长在”：

- 用户类型的算术操作符（M4.2a，2026-12-07 实测）。同包 `impl`/`extend` 块里写前缀协议方法 `op_add` / `op_sub` / `op_mul` / `op_div` / `op_rem`，左右同一个具名类型（含泛型实例）时 `+ - * / %` 就调用对应方法；返回类型由方法决定，接收者支持 `self`/`&self`/`var self`。typeck 复用成员查找的 impl > extend 优先级（`crates/ql-typeck/src/operator_protocol.rs` + `typing.rs:4377`），MIR 降成普通方法调用，后端零改动。自举意义：树、链表、定点数这类机器里自建的类型现在能写 `a + b` 而不是一堆 `add` 调用；限制：跨包 `.qi` 通道、比较操作符、`==`/`!=`、`+=` 未做（M4.2b）。回归：`crates/ql-typeck/tests/operator_protocol.rs`（14 条）、`fixtures/codegen/pass/operator_protocol*.ql` + `tests/codegen/pass/operator_protocol*.ll`、`ramdon_tests/executable_examples/133_sync_operators_struct.ql` 与 `134_sync_operators_generic.ql`（均 exit 42）、`crates/ql-cli/tests/project_run_operator_protocol.rs`。设计口径见 `docs/design/operator-overloading.md` §2.5。

- `const` 常量长度写进数组类型位置（2026-12-06）。模块级 `const CAP: Int = 4`（初值是整数字面量）现在能当结构体字段、参数与返回类型的数组长度用：HIR lowering 把名字折成具体数字，所以 `struct Holder { items: [Int; CAP] }` + `fn make() -> Holder` 不再被后端以 ``requires concrete array length for return type `[Int; 4]` ``（原报错里还带着未解析的 `CAP`）拒绝；字段读的 GEP 索引、ABI 都按具体长度生成。实现在 `crates/ql-hir/src/lower.rs`（`const_lengths` 表 + `array_length`，长度泛型参数优先于同名 `const`）。回归：`fixtures/codegen/pass/const_array_field_length.ql` + `tests/codegen/pass/const_array_field_length.ll`、`crates/ql-cli/tests/codegen_const_array_length_ir.rs`、可执行例 `ramdon_tests/executable_examples/114_const_array_length_field.ql`（exit 41，2026-12-06 实测）、`crates/ql-typeck/tests/typing.rs` 的 `accepts_const_backed_array_lengths_in_type_positions` 与 `reports_const_backed_array_length_mismatch_in_struct_literal`。仍未做：初值不是整数字面量的 `const`（如 `const N: Int = 2 + 2`）在类型位置仍保留为未解析长度名（`ql check` 通过、`ql build` 由后端报需要具体长度）。
- `const` 常量长度写进重复数组字面量（2026-12-06）。上一项把 `const` 折进类型位置后，重复数组字面量的长度走同一套折叠：`const CAP: Int = 5` 之后 `let ones: [Int; CAP] = [1; CAP]` 校验通过，IR 里是 5 个 `insertvalue` 与 `[5 x i64]` 参数 ABI，不再报 ``array repeat length `CAP` must be an array length generic``。零长度数组（`[Int; 0]`、`[0; 0]`、`[]`）在本次改动前就已合法，G2 报告里的 `[0; CAP]` 只是 const 长度名缺口，不需要放宽长度检查。实现在 `crates/ql-hir/src/lower.rs` 的 `lower_expr` RepeatArray 分支改用 `array_length`，`crates/ql-typeck/src/typing.rs` 的 `check_repeat_array_literal` 对“初值非整数字面量的 `const`”补 note（`is_non_literal_const`）。回归：`fixtures/codegen/pass/const_array_repeat_length.ql` + `tests/codegen/pass/const_array_repeat_length.ll`、`crates/ql-cli/tests/codegen_const_array_length_ir.rs`、可执行例 `ramdon_tests/executable_examples/115_const_array_repeat_length.ql`（exit 41，2026-12-06 实测）、`crates/ql-typeck/tests/typing.rs` 的 `accepts_const_backed_repeat_array_lengths` 与 `reports_non_literal_const_repeat_array_length`。
- 循环体按语句位置检查（2026-12-06）。G3 报告里 `while` 体尾 `if/else` 两个分支尾值类型不同（`flag = false` 得 `Bool`、`count = count + 1` 得 `Int`）会报 ``if branches must produce a consistent type``，而同样的 `if` 挪到函数体里当语句就正常。根因不是 `if` 规则，而是 `StmtKind::While|Loop|For` 用值位置的 `check_block` 检查循环体：体尾表达式被当作块值、与姐妹分支统一。修复：新增 `check_block_statement_scoped`（语句位置检查 + 保留每轮任务句柄作用域），三个循环语句改用它；取值位置的 `if` 仍走原来的逐分支统一。回归：`fixtures/codegen/pass/loop_body_tail_if_statement.ql` + `tests/codegen/pass/loop_body_tail_if_statement.ll`、`crates/ql-cli/tests/codegen_loop_body_tail_if_ir.rs`、可执行例 `ramdon_tests/executable_examples/116_loop_body_tail_if_statement.ql`（exit 31，2026-12-06 实测）、`crates/ql-typeck/tests/typing.rs` 的 `accepts_discarded_if_statement_branch_values_in_loop_bodies` 与 `reports_value_position_if_branch_type_mismatch`；`docs/design/syntax.md` 的「循环」边界补了这条规则。
- `String` 拼接写法的诊断与 `unknown member` 的依赖提示（2026-12-06）。G4 不改语言语义：`+` 仍只重载数值与指针，`a + b` 继续报 ``binary operator `+` expects numeric operands, found `String` and `String```，但这条诊断对 `String`/`String` 组合追加一条 note 指向 `a.concat(b)` 与 `use std.string.String.concat`（数值加法诊断逐字节不变），实现在 `crates/ql-typeck/src/typing.rs` 的二元运算失败分支。`unknown member` 诊断则补上可操作性：ql-analysis 在加载依赖接口后扫依赖包里的 `extend <类型>` 块，命中同名 `pub` 方法时报 `` `std.string` defines `concat` for `String` in src/lib.ql; import it with `use std.string.String.concat` ``，没有依赖定义同名方法时消息逐字节不变，实现在 `crates/ql-analysis/src/unknown_member_hints.rs` 与 `package.rs` 的早期错误返回路径（typeck 自己拿不到依赖接口，所以提示必须在这一层补）。拼接写法与限制写进 `docs/design/syntax.md` 的「字符串拼接」：方法与 `use std.string.String.concat`（或组导入 `use std.string.String.{concat, len}`）之后 `a.concat(b)` 可用，**单文件入口没有依赖桥仍报 `unknown member`**，`f"..."` 不做插值。实测于 2026-12-06：包模式下 `"ab".concat("cd")` 后 `len` 得 4、`joined[1]` 得 98（`ql run` exit 138，`len*10 + 98`）；漏导入时 `ql check` 报 unknown member 并附上述 note。回归：`crates/ql-typeck/tests/string_concatenation.rs`（2 条）、`crates/ql-cli/tests/project_check_dependency_unknown_member_hints.rs`（2 条）。仍未做：`+` 的字符串重载、单文件模式的依赖桥。
- `String` 索引与 `for` 迭代（2026-12-05）。`s[i]` 读第 `i` 个字节、类型 `Int`，`for byte in s` 按字节迭代；下标必须 `Int`，负字面量编译期报 ``string index `-1` is negative``，不设编译期上界，**运行期每次取字节都先 `icmp ult` 比对运行期长度、越界走 `llvm.trap`**（2026-12-05 实测：`"abc"[3]` 以 `0xC000001D` 终止、退出码 `-1073741795`，`"abc"[2]` 得 99），常量下标同样检查，写穿仍被类型检查拒绝。可迭代性同时收紧：`for value in 0` 从 codegen 报错提前到类型检查报 ``cannot iterate over a value of type `Int```。实现在 `crates/ql-typeck/src/typing.rs` 的 `check_bracket` 与 `iterable_item_ty`、`crates/ql-codegen-llvm/src/{layout,emitter,renderer,shapes,abi}.rs` 的投影与 for 循环 lowering。回归：`ramdon_tests/executable_examples/99_sync_string_index_and_iterator.ql`（退出码 42）、`tests/codegen/pass/string_index_and_iteration.ll`、`crates/ql-typeck/tests/typing.rs` 的 6 个新回归、`crates/ql-cli/tests/project_run_dependency_string_index_iteration.rs`、`tests/codegen/pass/string_index_bounds_check.ll`、`crates/ql-cli/tests/string_index_bounds_trap.rs`、`ramdon_tests/executable_examples/103_sync_string_index_bounds_trap.ql`（trap 退出码 `-1073741795`，2026-12-05 实测）。
- `&self` / `&mut self` 接收者（2026-12-05）。方法接收者现在有五种拼写：`&self`（按 place 传、方法体只读、调用点不要求可写 place）、`&mut self`（`var self` 的另一种拼写，写回调用者，IR 逐字节相同）、`self`、`var self`、`move self`。接在这条之后，`std.string` 的 10 个只读方法改成 `&self`，`std.memory` 的三个 `Block` 字段访问器与 `std.hashmap` 的 `state_read` / `state_write` 直接删掉（就地读字段），`std.io` 不再以「没有 `&self`」解释它的两个类型。实现在 `crates/ql-parser/src/parser/item.rs`、`crates/ql-ast/src/items.rs` 的 `ReceiverKind`、`crates/ql-mir/src/lower.rs`、`crates/ql-codegen-llvm/src/emitter.rs` 的 `by_reference`；回归：`fixtures/codegen/pass/ref_self_receiver_call.ql`、`fixtures/codegen/pass/ref_mut_self_receiver_write_back.ql`、`ramdon_tests/executable_examples/102_sync_ref_self_receiver.ql`（退出码 42）、`crates/ql-cli/tests/project_run_dependency_ref_self_receiver.rs`、`crates/ql-typeck/tests/typing.rs` 的成对诊断。仍未做：接收者重载、借用检查、生命周期。
- 位运算（2026-11-29）。`& | ^ << >>` 与一元 `~` 已实现，优先级与 Rust 一致，作用在 `Int` 上。实现在 `crates/ql-lexer/src/token.rs`、`crates/ql-parser/src/parser/expr.rs`、`crates/ql-codegen-llvm/src/renderer.rs`。回归：`ramdon_tests/executable_examples/62_sync_bitwise_and_shift_expressions.ql` 与 `tests/codegen/pass/bitwise_operators.ll`。
- `as` 转换与窄整数字面量（2026-11-29）。整型之间可互转，`let n: U8 = 200` 这类字面量按期望类型落地并做范围检查。实现在 `crates/ql-ast/src/expr.rs`、`crates/ql-parser/src/parser/expr.rs`、`crates/ql-typeck/src/typing.rs`、`crates/ql-codegen-llvm/src/naming.rs`。回归：`ramdon_tests/executable_examples/63_sync_integer_cast_and_narrow_literals.ql` 与 `tests/codegen/pass/integer_cast_operators.ll`。
- 裸指针（2026-11-29）。`*const T` / `*mut T` 类型、`&x` 取地址、`*p` 解引用、`none` 空值、指针 `==` / `!=` 已实现，解引用与取地址要求 `unsafe {}`。实现在 `crates/ql-ast/src/expr.rs` 的 `UnaryOp::Deref` / `AddressOf`、`crates/ql-parser/src/parser/expr.rs` 的一元产生式、`crates/ql-typeck/src/typing.rs` 的 `require_unsafe_context`、`crates/ql-codegen-llvm/src/abi.rs` 的 `Ty::Pointer` 映射。回归：`ramdon_tests/executable_examples/64_sync_raw_pointer_address_and_deref.ql`（退出码 66）、`65_sync_raw_pointer_none_null_values.ql`（退出码 42）、`tests/codegen/pass/raw_pointers.ll`。当时未做的 `*p = v` 赋值与指针算术已在 2026-11-30 补齐（见下方条目）；`*const` 到 `*mut` 的隐式转换仍需显式 cast。
- 整数常量归一化（2026-11-29）。十六进制、二进制、八进制、下划线写法现在先转成十进制再进 LLVM IR。实现在 `crates/ql-codegen-llvm/src/literals.rs`，接线在 `crates/ql-codegen-llvm/src/renderer.rs` 的三处常量渲染与 `src/analysis.rs` 的两处 match pattern 渲染。回归：`ramdon_tests/executable_examples/61_sync_integer_literal_radix_normalization.ql` 与 `tests/codegen/pass/integer_literal_radix_normalization.ll`。
- 裸指针写穿与算术（2026-11-30）。`*p = v`、`p + n` / `p - n`、指针相减、指针有序比较、`&x` 的 const 跟随绑定、指针互转与指针转整数已实现。回归：`ramdon_tests/executable_examples/66_sync_raw_pointer_write_through_and_arithmetic.ql`（退出码 42）、`67_sync_raw_pointer_binding_address_identity.ql`（42）、`70_sync_raw_pointer_retype_and_address_casts.ql`（42）、`71_sync_raw_pointer_loop_address_of.ql`（42），以及 `fixtures/codegen/pass/pointer_write_through_and_arithmetic.ql`、`pointer_casts.ql`。仍未做：`&arr[i]` / `&holder.field` 取地址、越界偏移检查、整数转指针。
- 可增长 `Vec` 库模式（2026-11-30，2026-12-05 方法化）。`std.array` 的 `Vec[T]` 用裸指针与 `extern "c"` 的 `realloc` / `free` 表达；2026-12-05 起表面是 `impl[T] Vec[T]` 的 10 个方法（`&self` 读、`var self` 改、`move self` 释放），11 个 `vec_*` 自由函数已删。回归：`ramdon_tests/executable_examples/69_sync_growable_vec_with_heap_allocation.ql`（退出码 142）与 `tests/codegen/pass/vec_grow_container.ll`。2026-12-01 的 API 收敛删掉了 `vec_at_or`（当时 12 个），2026-12-05 方法化之后`vec_*` 自由函数一个不剩，只剩 `vec_alloc` / `vec_release` 两个非泛型分配器入口。
- 泛型返回类型从调用实参推断（2026-11-30）。`fn identity[T](value: T) -> T` 这类返回类型可复用实参类型。实现在 `crates/ql-typeck/src/types.rs` 与 `typing.rs`，回归 `crates/ql-typeck/tests/generics.rs`。
- 跨包导入值的模块限定 bridge（2026-11-30）。依赖 `stdlib` 的项目可以导入并使用其公开函数与类型。实现在 `crates/ql-cli/src/dependency_bridge_package_import_values.rs` 与 `dependency_bridge_package_imports.rs`。
- `var self` 按引用写回（2026-11-30）。`extend` 方法的 `var self` 现在写回调用方。回归：`ramdon_tests/executable_examples/72_sync_var_self_receiver_write_back.ql`（退出码 42）与 `tests/codegen/pass/var_self_receiver_write_back.ll`。
- 接收者拼写 `&self` / `&mut self`（2026-12-05）。`&mut self` 是 `var self` 的另一种拼写——两者生成的 LLVM IR 只差函数名与 `source_filename`（`tests/codegen/pass/ref_mut_self_receiver_write_back.ll`）。`&self` 是唯一的新语义：接收者按 place 传入、方法体只读，**调用点不要求可写 place**，所以 `let` 绑定、参数与临时值都能调（此前每个方法都按值收一份接收者，大聚合上是一次拷贝）。`self` 的类型仍是 `impl`/`extend` 的目标类型，语言里没有 `&T`，接收者重载仍不做。回归：`tests/codegen/pass/ref_self_receiver_call.ll`、`ramdon_tests/executable_examples/100_sync_ref_self_receiver.ql`（退出码 42）、`crates/ql-cli/tests/project_run_dependency_ref_self_receiver.rs`。标准库采纳：`std.string` 十个只读方法改 `&self`，`std.memory` / `std.hashmap` 的字段访问器删掉。
- 析构、`match` 的 struct 模式与泛型 impl 方法（2026-12-01）。作用域出口与 `?` 的错误边上都会发 drop glue；drop flag 让移动出去的值跳过析构，聚合先跑自己的析构再跑可析构字段，数组按索引顺序逐个析构。struct 模式分支用 `extractvalue` 加 `icmp eq` 比较每个字面量字段，简写字段在分支块里绑定。泛型 impl 方法按实际用到的 (impl, substitution) 各生成一个 `__inst_` 实例，`Pair[Int]` 与 `Pair[Bool]` 不再共享同一份方法体。实现在 `crates/ql-codegen-llvm/src/mono.rs`。回归：`ramdon_tests/executable_examples/77_sync_destructors_run_at_scope_exit.ql`（退出码 42）、`78_sync_generic_impl_method_instantiations.ql`（42）、`79_sync_match_struct_destructuring.ql`（42）、`80_sync_moves_and_field_drops_run_once.ql`（42）、`81_sync_array_elements_drop_in_index_order.ql`（42）。
- `?` 的真实传播与类型检查（2026-12-01）。`expr?` 在 MIR 里降成成功边与失败边两条路径，失败边按 `return` 把错误值交回调用方，并在返回前跑完本帧的 `defer` 与析构。类型检查同时收紧：操作数不是 `Result` 或 `Option` 时报 `` the `?` operator expects a `Result` or `Option` value, found `Step` ``，证据 `crates/ql-typeck/src/typing.rs:1527`。实测于 2026-12-02：`use std.result.Result as Result` 的项目里 `let inner: Int = take(value)?` 走成功路径退出 43，走错误路径退出 39。回归：`ramdon_tests/executable_examples/82_sync_question_mark_early_return_cleanup.ql`（退出码 42）、`crates/ql-cli/tests/codegen_cleanup_question_marks.rs`。
- 符号按模块身份限定（2026-12-02）。`llvm_symbol_name(module_identity, item_id, name)` 把模块身份写进符号名，identity 是包名加源文件名 stem（例如 `std.io__lib`），两个包各有一个 `lib` 不再撞符号；`extern "c"` 导出的符号不限定。实现在 `crates/ql-codegen-llvm/src/naming.rs:541`。回归：`crates/ql-cli/tests/project_run_dependency_symbol_mangling.rs`；当时 140 份 golden IR 已按新符号名重基线，现在 `tests/codegen/pass/` 有 106 份 `.ll`（实测于 2026-12-06）。
- `ql test` 转发被测包自己的析构（2026-12-02）。`ql test <pkg>` 生成的测试外壳现在会渲染被测包的 `impl Drop` 转发器，包内带析构的类型在测试进程里也能在作用域出口析构。回归：`crates/ql-cli/src/dependency_bridge_package_under_test_collection_tests.rs` 的 `package_under_test_collection_includes_drop_forwarders`。
- 跨包 `impl Drop` 与 `std.io` 的 RAII（2026-12-01，`std.io` 侧 2026-12-02）。接口文件现在记录 `impl Drop`，消费侧生成本地 `impl Drop` 并转发到依赖导出的 `extern "c"` 入口；在此之前，带析构的值跨包要么静默泄漏要么析构两次。`std.io` 的 `File` 直接用这条通道在作用域结束时关闭 `FILE*`，重复关闭幂等（写作时 `FileHandle` 是可复制的视图，实测于 2026-12-05：那个视图已随 `&self` 落地删掉，`File` 一个类型兼任拥有者与调用面）。实测于 2026-12-02：依赖包声明 `pub struct Handle` 加 `impl Drop` 写标记文件，消费侧 `ql run` 退出 42 且标记文件存在。回归：`crates/ql-cli/tests/project_run_dependency_destructor.rs`、`stdlib/packages/io/tests/smoke.ql`。
- 关联调用（2026-12-01）。`Type.method(...)` 与 `impl[T] X[T]` 的方法现在有跨包转发器，消费侧可以调 `User.from_id(1)`。实测于 2026-12-02：`impl User { pub fn from_id(id: Int) -> User }` 之后 `User.from_id(1)` 的 `ql run` 退出 42。回归：`crates/ql-cli/tests/codegen_associated_calls_ir.rs`、`ramdon_tests/executable_examples/75_sync_associated_function_calls.ql`（退出码 42）。
- 依赖里 `extend` 内置类型的方法（2026-12-01）。依赖包写 `extend String { pub fn len }`，消费侧 `use dep.String.len` 之后 `text.len()` 可达，走的是 struct 方法已有的 source-splice 通道；两个包给同一个内置类型扩同名方法是诊断而不是悄悄择一。实测于 2026-12-02：`use probe.extlib.String.len` 加 `text.len()` 的 `ql run` 退出 40。注意 `use dep` 这种裸包名不行，要写 `use dep.Type.method`。回归：`crates/ql-cli/tests/project_run_dependency_builtin_extend_methods.rs`。
- 组导入与模块限定调用跨包（2026-12-01）。`use pkg.{a, b}` 与 `use pkg as p` 现在都能进 bridge，不再只支持单名 `use`。实测于 2026-12-02：`use std.option.{Option}`、`use dep.{Handle, open_handle, write_marker}`，以及 `use std.array as arr` 之后 `arr.len(values)` 的 `ql run` 退出 42（2026-12-04 订正：当时的 `str.len(text)` 分母其实是 `extend String` 的成员，不能那样调用，见 `### 字符串是只读视图`）。回归：`crates/ql-cli/tests/project_run_dependency_group_imports.rs`。

- `sizeof` / `alignof`（2026-12-04）。`sizeof(Int)` = 8、`sizeof(Pair)` = 16、`alignof(U16)` = 2，泛型体里 `sizeof(T)` 按实例化折叠；无布局的类型（`Never`、函数指针）在 typeck 报 `does not accept a type without a layout`。实现在 `crates/ql-codegen-llvm/src/renderer.rs` 的 `render_rvalue` / `render_const_expr` 与 `crates/ql-codegen-llvm/src/emitter.rs` 的 `loadable_abi_layout`。回归：`ramdon_tests/executable_examples/95_sync_sizeof_builtin.ql`。
- 聚合的结构相等（2026-12-04）。`struct`、`enum`（tag 与载荷）、tuple、定长数组、含 `String` 字段的聚合都可用 `==` / `!=`：struct 逐字段比较后 `and`，enum 先比 tag 再按各变体载荷比较，`String` 字段比内容，指针字段比地址。类型检查与后端共用同一张可比较性表（`crates/ql-typeck/src/types.rs` 的 `structurally_comparable`），所以 `ql check` 与 `ql run` 不会一个放过一个拒绝。回归：`ramdon_tests/executable_examples/96_sync_aggregate_equality.ql`、`tests/codegen/pass/aggregate_equality.ll`。
- 嵌套在 payload 里的 enum 变体 `match`（2026-12-04）。`Outer.Wrap(Inner.Empty)` 这类模式与混合臂的穷尽性都支持，后端只比 tag，载荷里的字面量仍拒绝。回归：`ramdon_tests/executable_examples/97_sync_match_nested_enum_payload.ql`、`tests/codegen/pass/match_nested_enum_payload.ll`、`crates/ql-typeck/tests/typing.rs`。
- 跨包泛型桥的两处缺口（2026-12-04）。①泛型体调依赖自己的**私有** helper：现在把 helper 连同泛型体一起复制进消费者（渲染成普通 `fn`，不泄漏 `pub fn`；helper 提到依赖的 `static` 时仍拒绝，因为复制会绑到消费者侧同名符号）；②泛型体调**依赖从别包 `use` 进来的名字**：绑定到定义包自己的 `__ql_bridge_*` 导出，链接靠消费者的引用闭包。回归：`crates/ql-cli/tests/project_run_dependency_generic_private_helper.rs`（5 条）。
- 隐式返回类型跨包（2026-12-04）。`pub fn notify(text: String) { }` 没有写 `-> ...` 时，桥接渲染成 `Void` 而不是 `()`，与显式 `-> Void` 同一个拼写（此前两者不一致，任何消费者都会在全局值类型检查处失败）。回归：`crates/ql-cli/tests/project_run_dependency_implicit_void.rs`（3 条）与 `crates/ql-cli/src/dependency_bridge_names_tests.rs` 的 3 条单测。
- 关联函数的跨包桥（2026-12-05）。`impl Thing { pub fn make(v: Int) -> Thing }`、`extend Int { pub fn answer() -> Int }` 这类**没有接收者**的成员，现在与带接收者的方法走同一条两段桥：导出侧 `extern "c" pub fn __ql_bridge_method_<module>_<Type>_<name>(...)`（关联函数的体直接复制进包装，因为 `Type.name()` 这种拼写对内置类型没有可调目标），消费侧一个 `const` 别名 + 内置类型方法转发器。实测于 2026-12-05：`use dep.answer as answer` + `answer()` 退出 42、`use dep.Thing.make as make_thing` 后 `make_thing(41)` 与 `made.peek()` 一起退出 42。回归：`crates/ql-cli/tests/project_run_dependency_associated_functions.rs`。仍未做：消费者直接写 `Thing.make(...)` 而自己不写 `impl Thing`。
- 运行期数组下标的越界 trap（2026-12-05）。见 `## 已经能用的` 里的裸指针一条与 `docs/roadmap/current-supported-surface.md`。
- `String` 的三个原语（2026-12-04）。`std.string` 的 `extend String` 增加 `cell(&self) -> *const U8`（2026-12-05 之前写作 `cell(self)`）与 `set_byte(var self, index: Int, byte: Int) -> Bool`，包级增加 `adopt(block: *mut U8, bytes: Int) -> String`，四个包此前各自手写的 `text_base` / `build` / `store_byte` 可以退役。`adopt` 必须是包级自由函数，因为 `extend` 块里**没有接收者**的成员目前生成不了跨包桥（`dependency_bridge_names.rs` 先求接收者种类）；这是待修的语言缺口。
- 带 `argc`/`argv` 的入口（2026-12-05）。`fn main(argc: Int, argv: *mut *mut U8) -> Int` 现在能 `ql build` / `ql run`：宿主包装是 `define i32 @main(i32 %argc, ptr %argv)`，`argc` `sext` 成 `Int` 的 `i64` 后与 `argv` 一起交给 Qlang 入口，退出码照旧 `trunc i64 … to i32`；无参 `fn main` 的包装 IR 一个字节没变。实现在 `crates/ql-codegen-llvm/src/emitter.rs` 的 `entry_takes_host_argc_argv` 与 `render_host_entry_wrapper`，形状判定在 `build_signature` 里给诊断（`async fn main` 带参数、以及别的参数组合各有一条）。实测于 2026-12-05：`return argc` 的包 `ql run app -- a b c` 退出 4、不带参数退出 1；`unsafe` 读 `argv[1]` 首字节 `-- A` 退出 65。回归：`fixtures/codegen/pass/main_with_arguments.ql`、`tests/codegen/pass/main_with_arguments.ll`、`crates/ql-cli/tests/project_run_basic.rs` 的 `run_package_path_hands_argc_and_argv_to_a_parameterized_main`、`crates/ql-codegen-llvm/src/tests/basics.rs` 的五个用例。

## 已经能用的

这些是自举的地基，不需要重做：

- `std.sync` 的四个同步类型（**实测于 2026-12-07**，S4.1）：`WaitGroup`（`new`/`add`/`done`/`wait`/`free`，计数归零时按等待者数逐一唤醒）、`Semaphore`（`new`/`acquire`/`try_acquire`/`release`/`available`/`free`，许可数 = 可用许可 - 等待欠账，`initial = 0` 合法）、`Mutex`（`new`/`lock`/`unlock`/`free`，显式配对、无 RAII guard）与 `Once`（`new`/`do`/`status`/`free`，`do` 返回 `Bool`）。共 4 类型、19 方法、0 自由函数（`stdlib/packages/sync/src/lib.ql` 389 行），建在 ABI v1.4 既有的 `qlrt_atomic_*` + `qlrt_chan_*` 上、**不新增符号**（`docs/design/concurrency.md` §11.6）。证据：`ql test stdlib` **30 passed / 0 failed**（末次复测）、`ramdon_tests/executable_examples/135_sync_semaphore.ql`（退出 42）、项目态 `crates/ql-cli/tests/project_run_s4_sync.rs` 跑 `examples/sync-sema`（退出 42）。仍未做：`Condvar`、RAII guard（`Mutex` 需手工 `unlock`）。

- 递归与互递归函数。
- `while` 循环；`defer` 按作用域 LIFO 执行。
- `struct`、嵌套 struct、字段赋值、`o.inner.v` 链式取字段。
- 定长数组、数组索引与索引赋值、多维数组 `[[Int; 2]; 2]`。
- `enum` 带 payload；`match` 支持整数字面量、布尔、字符串字面量、payload 绑定、guard、嵌套与无兜底分支（2026-11-30 实测）。`struct` 解构在 `let Point { x, y } = p` 绑定与 `match` 的 struct 模式里都可用；struct 模式分支按字面量字段比较、简写字段在分支里绑定（2026-12-02 实测：`Point { x: 7, y: 9 } => 11, _ => 22` 的 `ql run` 退出 42）；或模式、元组模式与范围模式于 2026-12-07 落地。
- `match` 可作表达式，`if` 可作表达式。
- `trait` 声明与 `impl Trait for Type`；`extend` 给 struct 加方法。
- `extern "c"` 块、`unsafe {}` 块、`ql ffi header` 生成头文件。
- 泛型 free function 的按调用点实例化（含泛型体内延迟实例化，2026-12-05）；泛型返回类型可从调用实参推断；上下文推断字面量的泛型 struct 可用（`let b: Box2[Int] = Box2 { value: 42 }`）；数组长度泛型参数可当 `Int` 读。**W2（2026-12-06）**：`[T; N]` 的函数/`impl`/`extend` 方法按长度实例化，长度参数在体里折叠成具体数字（`return N`、`[v; N]`、`v[N - 1]`）；隐式泛型 `extend [T, N] [T; N]` 按接收者反推 `T`/`N`。证据：`fixtures/codegen/pass/length_generics_values.ql`、`fixtures/codegen/pass/length_generics_extend_methods.ql`、例 110/111。
- 函数值传递与调用。
- 函数返回 struct 与返回定长数组，调用点取值可用。
- 函数返回 `Option` 与 `Result` 已能在调用点 lower（2026-11-30 实测，见 `### 没有 prelude`）。
- `?` 有真实的错误传播语义（2026-12-01 起）。`let inner: Int = take(value)?` 在成功时取到内值、失败时从当前函数提前返回错误，返回前跑完本帧的 `defer` 与析构。实测于 2026-12-02：`use std.result.Result as Result` 的项目里成功路径退出 43、错误路径退出 39。操作数不是 `Result` 或 `Option` 时是类型错误，不再是语法接受。
- `go`/`scope`/仿射 `Task[T]`（**实测于 2026-12-06**，S1.5）：`let handle = go f(args)` 得到句柄，`handle.join()` / `handle.cancel()` 消费句柄；语句式 `go f();` 与 `scope { ... }` 由 nursery 在出口按 spawn 顺序 join（嵌套 LIFO）。IR 金样 `tests/codegen/pass/go_*.ll`、可执行例 `ramdon_tests/executable_examples/106`–`109`。可执行产物需要 `--link-input` 指向 `ql-runtime` 的 staticlib（当时 ABI v1.1，S3 起 v1.2）。S3 补齐：`try_join`（返回 `Option[T]`）、`std.task` 包的 `yield`/`cancelled`/`detach`，ABI v1.2。仍未做：显式 `Task[T]` 类型注解语法。
- 裸指针：`*const T` / `*mut T`、`&x` 取地址、`*p` 解引用、`none` 空值、`*p = v` 写穿、指针算术与相减、指针有序比较、指针互转与指针转整数（`==` / `!=` 含与 `none`）。多级指针与 struct 字段里的指针同样可用。`&arr[i]` / `&holder.field` 取地址自 2026-12-03 起可用。定长数组的运行期下标取值在 2026-12-05 起先 `icmp ult` 再 `getelementptr`，越界 `llvm.trap`（`crates/ql-cli/tests/array_index_bounds_trap.rs`）。未实现：裸指针 `*` 偏移的越界检查、整数转指针。

## 阶段

四个阶段按依赖排序。每阶段都有自己的出口标准，不以日历计。

### 阶段 A：能写非平凡程序

目标：一段几千行的 Qlang 代码能编译、运行、不靠 Rust 侧桥接。

**出口标准已达成（实测于 2026-12-02）。** `examples/record-report` 是一份 2803 行的纯 Qlang 程序（`src/lib.ql`，加 360 行的 `tests/smoke.ql`，实测于 2026-12-06），只依赖 `stdlib` 的 7 个包，没有任何 Rust 侧桥接。`ql check`、`ql build`、`ql run`、`ql test` 在 `examples/record-report` 上全部退出 0，`ql test` 输出 `1 passed; 0 failed`。门在 `crates/ql-cli/tests/project_run_examples_record_report.rs`。 另一个同类证据是 `examples/qlvm`（**实测于 2026-12-06**）：2169 行物理行的纯 Qlang 栈式字节码 VM、两遍汇编器与反汇编器，`ql check`/`build`/`run`/`test` 全部退出 0，`ql run` 自报 28 条 PASS 且 `checks failed: 0`，门在 `crates/ql-cli/tests/project_run_examples_qlvm.rs`。

阶段 A 已完成的条目：

- 窄整数字面量与 `as` 转换：`USize`、`U8`、`I32` 等。已于 2026-11-29 完成，见 `## 已修的阻塞项`。
- 位运算：`&`、`|`、`^`、`<<`、`>>`、`~`。已于 2026-11-29 完成，见 `## 已修的阻塞项`。
- 指针：`*const T` / `*mut T` 的类型、`none` 空值、`*p` 解引用、`&x` 取地址、`unsafe` 门控；写穿与指针算术已于 2026-11-30 完成，见 `## 已修的阻塞项`。
- 堆：`Vec[T]` 库模式与 `malloc` / `free` 的 C ABI 路径已落地。`examples/record-report` 用 `std.memory` 与 `std.hashmap` 的库级容器完成聚合与排序。
- 文件 I/O：`std.io` 的 `File` 一个类型（拥有者兼调用面，六个方法在它上面）用 RAII 关闭，`ql-runtime` 侧仍只有能力枚举与 hook 契约（实测于 2026-12-05；2026-12-02 那版是 `File` / `FileHandle` 两个类型）。`examples/record-report` 读写流水账与报告都走它。
- 析构、`?` 的真实传播、struct 模式 `match`、关联调用、依赖里的 `extend` 方法：见 `## 已修的阻塞项`。

阶段 A 仍没有的（这些挡着下一个例子，不挡已达成的那条出口标准）：

- 语言级 `String` 操作：**索引与 `for` 已落地**（2026-12-05），剩下的缺口是 `a + b` 仍报 ``binary operator `+` expects numeric operands``；`String` 自身没有方法，方法来自 `std.string` 的 `extend String`（`use std.string.String.{len}` 之后 `text.len()`）。文本处理仍只能走库（2026-12-04 实测：`text.len()` / `text.byte_at(i)` / `text.cell()` / `text.set_byte(i, b)` 与自由函数 `adopt` 一起跑通）。
- `&arr[i]` 与 `&holder.field` 取地址**已可用**（`7a31f106`，2026-12-04 实测：常量下标与运行时下标都可，`&holder.value` 在 `let holder` 上是 `*const Int`、在 `var holder` 上是 `*mut Int`）。仍报错的只剩临时值与调用结果的投影：`&make(42).value` 报 `cannot take the address of this expression; only local bindings, and fields or elements projected from them, can be borrowed into a raw pointer`。
- 语言级 `Box[T]`：没有内置 `Box`，`unresolved type `Box``；`std.memory` 的 `Box[T]` 是库级 struct，得自己 `impl Drop` 或手动 `dealloc`。
- `p.0` 元组字段访问（仍报 `expected expression`）。或模式、元组模式、范围模式与 struct 模式完整性检查已于 2026-12-07 落地；`match` 另已支持 struct 解构、enum payload、嵌套 unit 变体与 guard（2026-12-04）。
- 可变参数声明或数组初始化，替代固定 arity 包装。

### 阶段 B：能写编译器前端

目标：lexer、parser、HIR 三步能用 Qlang 重写。

- 可增长集合：`Vec[T]` 库模式已落地（`push`、`len`、`at`/`set` 已有）；仍缺语言内置容器与 `into` 数组、自动容量/析构规则。
- `HashMap` 或等价的关联容器，供符号表用。现状：`std.hashmap` 有 `MapIntInt`（开放寻址，`Int` 键到 `Int` 值，含 `map_insert` / `map_get` / `map_remove` / `map_contains` / `map_len`），`String` 键的容器还没写。字符串符号表要先解决 `String` 键的哈希与所有权。
- 泛型 struct 与泛型函数体直接 lower，不再只靠调用点展开。现状：上下文推断字面量的泛型 struct 可用；泛型 impl 方法按实例 lower（2026-12-01）；泛型 free function 体按调用点实例 lower 且支持泛型体内延迟实例化（2026-12-05）。仍缺长度泛型实例化与跨包 `.qi` 泛型。
  **订正（2026-12-06，W2 phase2）**：长度泛型实例化已缺转有——单包 `[T; N]` 的函数、`impl`/`extend` 方法按长度 lower，长度参数在实例化后的体里折叠为常量；跨包 `.qi` 长度泛型函数也可用。仍缺：跨包数组 `extend` 方法、长度表达式语法。
- 完整 `match`：或模式、元组模式、嵌套 pattern、整数范围、struct 解构。现状（2026-12-07 实测）：上述全部可用；剩余边界是或模式各 alternative 不各带 guard、`p.0`（见上）与 `let` 位置的部分嵌套形态。
- 闭包与函数值：`(x: Int) => x` 的完整形态，含捕获。
- `?` 的真实传播语义已于 2026-12-01 完成（见 `## 已修的阻塞项`），不再是本阶段的前置条件。
- 错误恢复：多处诊断累积，而不是遇到第一个错就停。

出口标准：B1 档验收通过，即 Qlang 版前端与 Rust 版前端对同一语料输出一致。

**已达成的记录（2026-12-08 12:56，2026-12-08 傍晚按冻结口径订正）**：B1 出口已通过。`selfhost/frontend` 的 4 个 stage（tokens/span/ast/hir）在**冻结语料 882 条（860 `.ql` + 22 `.qi`；T0/T1/T2/T3/T4 = 31/52/297/104/398）**上对 `ql-frontend-oracle` 逐字节一致：`frontend-diff -Tier all -Stage all` = **3528/3528 PASS、0 diff / 0 known / 0 error**（B38b，main `bf28e6b9`）；此前 B36 在旧口径（863 条）上 3452/3452 全绿（qlf sha256 `3ffc876e…`，HEAD `9518e509`），P2a 后语料刷新为 868 条、最终冻结为 882 条。T1 `.stderr` 52/52（冻结口径；B36 时 47/47）；`ql test selfhost/frontend` 12/12、`ql test stdlib` 40/40（冻结口径；B36 时 32/32）。细节见 `docs/plans/2026-12-08-b1-frontend-decisions.md` §3 与 `docs/plans/2026-12-08-b1-frontend-plan.md` §3–§4。后续：B1.5 bridge 拆除、B2 默认前端替换。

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
