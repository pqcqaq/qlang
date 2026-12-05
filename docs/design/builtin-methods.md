# 内置类型的方法扩展

结论：内置类型（`Int`、`Bool`、`String`、数组 `[T; N]`、元组、指针、`Callable`）上的方法，一律由 `extend` 块定义，语言不新增“内建方法”语法，也不在编译器里另建硬编码方法表。`self` 取值语义，`var self` 是唯一的可写回形式，借用由编译器在 ABI 层推断、不暴露语法。机制已在 2026-11-30 落地（`c0bf4455 feat: call extend methods declared for built in types and generic arrays`）：成员解析对这些接收者放行（`crates/ql-typeck/src/typing.rs:3823` 的 `supports_extend_methods`），`arr.first()`、`text.len()`、`value.doubled()` 已能检查、能生成、能跑出正确结果。当前剩下的差距（2026-12-02 复核）：泛型接收者（`extend [T; N]`、`extend[T] Option[T]`）能检查不能生成代码；`var self` 的写回已落地（同包与跨包都按 place 传参，实测于 2026-12-02）；方法不能重载（同名不同签名也报 duplicate/ambiguous）。**`extend` 方法跨模块/跨包可见性已接通**：`use` 到即可用，不再是差距。

本文定义“方法机制”与“哪些 API 做成方法”。具体签名的最终形态归 `docs/design/standard-library.md`（包 API 表），本文不重复那张表。

## 0. 实测基线

以下每条都用仓库内的 `<repo>/target/lead2/debug/ql.exe` 实跑过（`ql check <file>` → `ql build <file> --emit exe -o <exe>` → 运行取退出码）；探针文件在 `<repo>/target/docs-methods2/` 下，下表“证据”列的文件名即探针文件名。

状态分四档：**可用**（`check` 与 `build` 都过，运行得到期望值）；**可用但需自己声明 `extend`**（机制可用，但标准库还没提供该方法，不写 `extend` 就只是 `unknown member`）；**能检查不能生成**（`ql check` exit 0、`ql build` 报后端限制）；**不可用**（`ql check` 即失败）。

| 事实 | 状态 | 证据 |
| --- | --- | --- |
| `extend Int { pub fn doubled(self) -> Int { ... } }` + `value.doubled()` | 可用（2026-11-30，`c0bf4455`） | `p01_int_call` check/build exit 0，运行 42 |
| 字面量接收者 `3.doubled()`、`(21).doubled()`、裸 `5.doubled()` | 可用 | `p02_int_literal_receiver` 运行 48；`p37_literal_bare` 运行 10 |
| `extend [Int; 3]` + `values.first()` | 可用 | `p03_array_call` 运行 7 |
| `extend String` + `text.len()` | 可用但需自己声明 `extend` | `p04_string_call` 运行 3；不写 `extend` 时 `p56_string_no_extend` exit 1 |
| 带参数方法 `clamp_to(self, low: Int, high: Int)` + `value.clamp_to(3, 5)` | 可用 | `p05_params` 运行 5 |
| `impl` 与 `extend` 同名 | 可用（`impl` 胜） | `p06_impl_vs_extend` 运行 42 |
| `extend Bool` / `extend (Int, Int)` / `extend *Int` / `extend (Int) -> Int` 接收者 | 可用 | `p39_bool_extend` 运行 9；`p27_tuple_receiver` 运行 7；`p28_pointer_receiver` 声明 exit 0；`p29_callable_receiver` 运行 42 |
| `extend` 方法接收闭包参数 `transform: (Int) -> Int` 并调用 | 可用 | `p19_closure_param` 运行 42 |
| 方法返回元组并解构 `let (value, ok) = values.at(1)` | 可用 | `p20_tuple_return` 运行 8 |
| 两个不同名的 `extend` 作用同一类型 | 可用 | `p24_two_extends_different_names` 运行 35；`p44_extend_int_split_blocks` 运行 12 |
| 用户 struct 的 `impl` 方法调用 `c.get()` | 可用 | `p42_struct_impl_example_a` 运行 42 |
| `extend Counter`（名义类型）上补方法 | 可用 | `p50_extend_named_struct_method` 运行 42 |
| 自由函数泛型数组 `fn array_first[N](values: [Int; N]) -> Int` | 可用（对照写法，不再是唯一选择） | `p41_free_fn_workaround` 运行 7 |
| `impl Trait for Int` 的声明 | 可用（纯声明能过 `check`/`build`） | `p21b_trait_for_int_decl` exit 0 |
| `impl Trait for Int` 的方法调用 | 不可用 | `p21_trait_for_int` exit 1（`unknown member`） |
| `extend [T; N]` / `extend [Int; N]` / `extend[T] Boxed[T]` / `extend[T] Option[T]` | 能检查不能生成 | `p08_generic_array_decl`/`p09_generic_array_len_only`/`p10e_boxed_annotated`/`p26_extend_option` `check` exit 0、`build` exit 1 |
| `extend Option[Int]`（具体化，不带类型参数） | 可用 | `p26b_extend_option_concrete` 运行 3 |
| `impl Int { pub fn tripled ... }` + 调用 | 不可用（内置类型只认 `extend`；声明本身能过：`p40_impl_int_decl_only` exit 0） | `p07_impl_builtin` exit 1 |
| 方法值 `let f = value.doubled`（不调用与调用） | 可用但需自己声明 `extend`（`f()` 可用，但捕获的是接收者的**位置**而非取值，且不能当 `() -> Int` 实参传） | `p14_method_value` 运行 42；`p14b` 不调用 exit 0；`p53_builtin_method_value_capture` 运行 6（`value` 改为 3 后 `3 + 3`）；`p54_*` 传参运行得垃圾值 |
| 同名方法不同签名（重载） | 不可用 | `p46_method_overload_same_block`/`p47_method_overload_split_blocks` exit 1 |
| 同名自由函数重载 | 可用（2026-11-30，`a93fbf1a`） | `p22_overload` 运行 9；同签名仍报错 `p52_same_type_redefinition` |
| 泛型体算术 `T + T` | 不可用 | `p15_generic_arith` exit 1 |
| `var self` 写回 | 同包、跨包都可用（2026-12-02 复核，`923fb28b`） | 接收者按 place 传参：`impl Counter { fn bump(var self) }` 里对字段的写能在调用方读回（`fixtures/codegen/pass/var_self_receiver_write_back.ql` 覆盖绑定、字段投影、数组下标与 `extend` 方法四路）；跨包同理（`crates/ql-cli/tests/project_run_dependency_var_self_writeback.rs` 的 `run_package_path_keeps_a_dependency_var_self_write`）。旧记录“同包可用、跨包静默丢失”即 task-33，已修 |
| 泛型函数体里调方法（`fn call_it[T](value: T) { value.doubled() }`） | 能检查不能生成 | `p48_generic_body_member` `check` exit 0、`build` exit 1 |
| `extend` 方法跨模块 / 跨包可见 | 可用（`use` 到即可，2026-12-02 复核） | 跨包 `use dep.String.size` 后 `text.size()`、`use dep.twice` 后 `twice(21)` 都按预期返回，`ql run` exit 42；去掉 `use` 报 `unknown member`。回归 `crates/ql-cli/tests/project_run_dependency_builtin_extend_methods.rs:72-76` |
| `String` 连下标都不支持，这是“方法面”之外的另一条缺口 | 不可用 | `p25_string_index` exit 1 |

报错原文（逐字；2026-11-30 之后的行为，措辞已由 `member access is not supported on type` 统一改为 `unknown member` `name` on type `T`；以 `check target/docs-methods2/<file>` 的相对路径形式调用时报出）。

方法不存在（`Int` 上没有 `extend` 声明它，或接收者类型与 `extend` 目标不匹配）：

```text
error: target/docs-methods2/p11_missing_method.ql:9:12: unknown member `tripled` on type `Int`
      return value.tripled()
             ^^^^^^^^ member access here
```

```text
error: target/docs-methods2/p12_receiver_len_mismatch.ql:9:12: unknown member `first` on type `[Int; 2]`
      return values.first()
             ^^^^^^^^ member access here
```

`String` 不写 `extend` 就没有方法（`String` 自身不带方法）：

```text
error: target/docs-methods2/p56_string_no_extend.ql:3:12: unknown member `len` on type `String`
      return text.len()
             ^^^^^^^^ member access here
```

`impl Int` / `impl Trait for Int` 的方法不进内置类型的方法解析：

```text
error: target/docs-methods2/p07_impl_builtin.ql:9:12: unknown member `tripled` on type `Int`
      return value.tripled()
             ^^^^^^^^ member access here
```

```text
error: target/docs-methods2/p21_trait_for_int.ql:13:12: unknown member `show` on type `Int`
      return value.show()
             ^^^^^^^^ member access here
```

`extend [T; N]`（`check` 过，`build` 卡在接收者与返回类型上的类型参数）：

```text
error: target/docs-methods2/p08_generic_array_decl.ql:2:26: LLVM IR backend foundation does not support receiver parameter type `T` yet
      pub fn first_generic(self) -> T {
                           ^^^^
error: target/docs-methods2/p08_generic_array_decl.ql:2:9: LLVM IR backend foundation does not support return type `T` yet
      pub fn first_generic(self) -> T {
          ^^^^^^^^
```

`extend [Int; N]`（方法体读 `N` 已能通过 `check`，`build` 要具体长度）：

```text
error: target/docs-methods2/p09_generic_array_len_only.ql:2:18: LLVM IR backend foundation requires concrete array length for receiver parameter type `[Int; N]`
      pub fn count(self) -> Int {
                   ^^^^
```

泛型体算术：

```text
error: target/docs-methods2/p15_generic_arith.ql:3:16: binary operator `+` expects numeric operands, found `T` and `T`
          return self[0] + self[1]
                 ^^^^^^^^ expression here
```

跨两个 `extend` 块同名方法（声明通过、调用报歧义）与同一 `extend` 块内同名：

```text
error: target/docs-methods2/p13_ambiguous.ql:15:12: ambiguous method `doubled` on type `Int`; multiple matching methods found
      return value.doubled()
             ^^^^^^^^ member access here
```

```text
error: target/docs-methods2/p18_same_block_dup.ql:6:12: duplicate method in extend block `bump`
      pub fn bump(self) -> Int {
             ^^^^ first seen here
      pub fn bump(self) -> Int {
             ^^^^ duplicate here
```

同名方法即使签名不同也报同一对错（`p46` 同块、`p47` 跨块）——方法不支持重载：

```text
error: target/docs-methods2/p46_method_overload_same_block.ql:6:12: duplicate method in extend block `scaled`
      pub fn scaled(self) -> Int {
             ^^^^^^ first seen here
      pub fn scaled(self, factor: Int) -> Int {
             ^^^^^^ duplicate here
```

方法值（`let f = value.doubled`）的类型是 `() -> Int`（接收者已绑定），不能当 `(Int) -> Int` 用：

```text
error: target/docs-methods2/p14c_method_value_typed.ql:14:18: call argument has type mismatch: expected `(Int) -> Int`, found `() -> Int`
      return apply(f)
                   ^ expression here
```

`String` 自身仍没有方法（`s.len()` 报 `unknown member `len` on type `String`），但它现在**可以索引**（**实测于 2026-12-05**）：`text[0]` 取第 0 个字节、类型 `Int`，所以 `text[0]` 与 `extend String` 的 `byte_at(0)` 同值。
与 `docs/design/syntax.md:714-716` 的记载一致（“`extend` 对内置类型同样可用……泛型方法只能解析与检查、还不能生成代码”）。`docs/design/syntax.md:30` 的“已实现/未支持”表那行已经回改为 `extend`（内建类型）“已实现（2026-11-30）”，与本文口径一致（实测于 2026-12-02）。

### 0.1 三个完整示例（实跑）

示例 A（可用）：用户 struct 的 `impl` 方法——端到端可用，也是内置类型方法对齐的目标形态。

```ql
package sample.impl_method

struct Counter {
    value: Int,
}

impl Counter {
    pub fn get(self) -> Int {
        return self.value
    }
}

fn main() -> Int {
    let counter = Counter { value: 42 }
    return counter.get()
}
```

`ql check` exit 0，`ql build --emit exe` exit 0，运行 exit 42。

示例 B（可用，但已降级为对照写法）：泛型自由函数拿长度与首元素。示例 C 可用之后，这条不再是“唯一能做的方法形态”。

```ql
package sample.workaround_free_fn

fn array_first[N](values: [Int; N]) -> Int {
    return values[0]
}

fn main() -> Int {
    let values = [7, 8, 9]
    return array_first(values)
}
```

`ql check` exit 0，`ql build --emit exe` exit 0，运行 exit 7。

示例 C（**2026-11-30 起可用**）：同样的意图写成方法形式——同一个文件在本文写下第一版时 `check` exit 1，现在端到端可用。

```ql
package sample.method_missing

extend [Int; 3] {
    pub fn first(self) -> Int {
        return self[0]
    }
}

fn main() -> Int {
    let values = [7, 8, 9]
    return values.first()
}
```

`ql check` exit 0，`ql build --emit exe` exit 0，运行 exit 7（`p35_example_c`）。

复跑方式：把上面任一段存成 `<repo>/target/docs-methods2/<name>.ql`（注意存成 LF），再 `<repo>/target/lead2/debug/ql.exe check <repo>/target/docs-methods2/<name>.ql`；`build` 加 `--emit exe -o <repo>/target/docs-methods2/<name>.exe`，然后直接运行该 exe 取退出码。本文引用的探针文件在 `<repo>/target/docs-methods2/` 下保留，文件名与行号与上文一致。

### 0.2 跨模块与跨包的可见性（2026-11 记录 → 2026-12-02 订正）

**订正**：本节原来的结论“`extend` 方法只对声明所在的模块内可见”**已不成立**。今天跨包可见性已接通：`use <pkg>.<Type>.<method>`（或分组 `use <pkg>.<Type>.{m1, m2}`）之后方法可用，与自由函数同一套“`use` 到才可见”的规则；不 `use` 仍报 ``unknown member `m` on type `T```。实测（2026-12-02，`<repo>/target/lead9/debug/ql.exe run`）：依赖包 `extdep` 里 `extend String { pub fn size(self) -> Int { return 3 } }`，消费包 `use extdep.String.size` 后 `text.size()` 得 3、`use extdep.twice` 后 `twice(21)` 得 42，`exit 42`；去掉 `use` 后报 `unknown member`。回归测试：`crates/ql-cli/tests/project_run_dependency_builtin_extend_methods.rs:72-76`、`crates/ql-cli/tests/project_test_current_package_builtin_extend_methods.rs:205-217`。

以下是当时的反例，保留作对照（当年它们确实报 `unknown member`）：

- 跨包：`pkgprobe` 里 `pkga` 的 `extend Int { pub fn doubled }` 确实写进了 `pkga.qi` 接口，`pkgb` 里 `use pkga.doubled`、`use pkga.{twice, doubled}` 之后 `value.doubled()` 仍报 ``unknown member `doubled` on type `Int```；同文件里 `use pkga.twice` 调自由函数正常。
- 同包跨模块：`mpkg` 里 `mpkg`（`src/lib.ql`）声明的 `extend Int`，在 `mpkg.extra`（`src/extra.ql`）里 `use mpkg.doubled` + `21.doubled()` 同样报 `unknown member`；同一对文件里 `use mpkg.twice` 调自由函数 exit 0。
- 对照：`impl` 方法跨包可用（`pkgprobe` 里 `pkga` 的 `pub struct Counter` + `impl Counter { fn get }`，`pkgb` `use pkga.Counter` 后 `counter.get()` exit 0）。

另一条相关边界：`use pkga.*` 这种写法本身不是这个语言的语法（报 `expected `{` after `.` in grouped use`），分组导入要写 `use pkga.{twice}`。

复跑：`ql check target\docs-methods2\pkgprobe\pkgB`（跨包）与 `ql check target\docs-methods2\mpkg`（同包跨模块），两条现在都 exit 1、报上面那句 `unknown member`。`pkgA/pkga.qi` 需要时用 `ql project emit-interface target\docs-methods2\pkgprobe\pkgA` 重生成（这条命令会连同 workspace 里其它成员一起检查，所以 `pkgB` 那个坏文件也会被报一遍，但 `wrote interface: ...pkga.qi` 仍会先写出来；看 `.qi` 里的 `extend` 块用 `Get-Content target\docs-methods2\pkgprobe\pkgA\pkga.qi`）。`pkgB` 的 `src/lib.ql` 现在停在“跨包 extend 方法”那一版（`use pkga.{twice, doubled}` + `value.doubled()`）；把它改成 `use pkga.twice` + `twice(value)` 或 `use pkga.Counter` + `counter.get()` 就是上文的两个对照。

## A. 语言级设计

### A.1 目标与非目标

目标四条：

1. `arr.first()`、`text.len()`、`value.abs()` 的写法与用户 struct 的 `user.twice()` 完全同构：声明用 `extend`，调用用 `.`，语义用同一套规则。
2. 方法集可被标准库与用户以同一方式扩展，不存在“编译器认识、用户写不出”的方法。
3. `self` 不引入生命周期与借用语法（与 `docs/design/runtime-memory.md:23-26` 的“值语义优先”一致）。
4. 同一类型的同名方法有唯一、可预测的裁决规则，并与函数重载同一口径。

非目标：

- 不做运算符重载。`a + b` 走 `Ty` 的数字规则，`p15` 的报错就是它的边界；运算符重载是另一份设计。
- 不做 trait 的默认方法、泛型约束求解（`docs/design/syntax.md:363` 已写“完整 trait solver / 泛型约束求解未支持”）。
- ~~不做 `&self` 显式借用接收者~~——**已做（2026-12-05）**：`&self` 与 `&mut self` 是接收者的两个拼写，不是借用类型（`self` 的类型仍是实现目标类型，语言里没有 `&T`），见 A.3。仍然没有的是借用**检查**与生命周期，所以共享所有权仍要裸指针 + `unsafe`（`docs/design/runtime-memory.md:24`）。

### A.2 机制选择：`extend` 是唯一入口

结论：内置类型的方法只通过 `extend` 声明，不引入第二套“内建方法”机制。

被否掉的方案是“在编译器里维护 `Int`/`[T; N]` 的方法表”。它的诱人之处是快：不用碰类型系统，`arr.first()` 在 builtin 表里查一次就出签名。但代价更贵：

- 方法签名会变成编译器内部数据。标准库的 `.qi` 接口文件里没有它，跨包用户看不到 `arr.first` 的来源——错误信息只能写“builtin method”，用户无法点进定义、补全也列不出定义位置。
- 标准库已经用自由函数写了同一批能力（写作时举的是 `stdlib/packages/array/src/lib.ql` 的 `first_array`、`len_array`、`at_array_or` 与 `stdlib/packages/core/src/lib.ql` 的 `abs_int`、`clamp_int`、`sign_int`。**2026-12-02 实测**：这些名字**一个都不存在**了——`std.core` 今天叫 `abs`/`min`/`max`/`clamp`/`sign`/`compare`，`std.array` 里没有 `first_array`/`len_array`/`at_array_or`，`at` 回 `Option[T]`、`index_of` 回 `Option[Int]`；改名来自 `77c3743d` 的 Go 风格去类型后缀，实测于 2026-12-02）。会形成“编译器内建表 + 标准库自由函数”两份实现，改一处漏一处。
- 用户无法给 `String` 补方法，只能改编译器；这与“诊断要告诉用户怎么改”的原则（`docs/design/principles.md`）冲突。

因此：方法一律是 `extend` 块里的函数，编译器只负责把“`extend` 的目标类型”从 `Ty::Item` 放宽到所有可命名类型。收益是三处复用——解析器不新增语法、`ql-typeck` 的 `select_member_target`/`select_method_target` 不新增表、`ql-analysis` 的成员补全不新增数据源。

代价（三条都已发生，前两条已还清）：

- 接收者 ABI：`impl`/`extend` 的方法要靠 `receiver_param_type`（`crates/ql-codegen-llvm/src/naming.rs:696-714`）从 `Impl`/`Extend` 的 `target` 拿到接收者 `Ty`，再在 `crates/ql-codegen-llvm/src/emitter.rs:1169-1198` 转成 LLVM 类型（`Param::Receiver` 分支，`var self` 走 `ptr`）。具体接收者（`Int`、`Bool`、`String`、`[Int; 3]`、`Counter`……）已通；带类型参数的接收者还卡在这里（`p08`/`p09`/`p26` 的 `does not support receiver parameter type` / `requires concrete array length`）。
- `extend` 块的泛型参数：`Extend` 节点必须带 `generics`，否则 `extend [T; N]` 的 `T`/`N` 无处绑定。现已补上：`crates/ql-ast/src/items.rs:216` 的 `ExtendBlock { generics, target, where_clause, methods }`、`crates/ql-hir/src/node.rs:308-314` 的 `Extend { span, generics, target, where_clause, methods }`（与 `:298-305` 的 `Impl` 对齐），`crates/ql-resolve/src/resolver.rs:333` 的 `implicit_extend_generics` 从 target 隐式收集 `T`、`N`（裸名字做 target 时不收集，所以 `extend T { .. }` 仍报 ``unresolved type `T```，`p43`）。
- 后端单态化：泛型接收者要按调用点单态化才能生成代码，这一步还没做（见 C 阶段 3）。

### A.3 `self` 的语义（核心）

结论：`&self` 是按位置传入、方法体不许写它，`&mut self` / `var self` 是按位置传入并写回（同一种接收者的两个拼写），`self` 是按值传入，`move self` 是消耗接收者。五种拼写之外不新增接收者形态。

| 接收者 | 语义 | 能否改接收者 | 接收者能否继续用 | 接收者必须是什么 |
| --- | --- | --- | --- | --- |
| `&self` | 按 place 传入，方法体只读 | 否（写 `self.f` 报 ``cannot assign to immutable receiver `self`; use `var self```） | 能 | 任意表达式，含 `let` 绑定、参数与临时值 |
| `&mut self` | 按 place 传入并写回 | 是 | 能（看到写回后的值） | 必须是可写 place（`var` 绑定、字段、下标） |
| `self` | 值（聚合值与 `String` 隐式复制） | 否 | 能 | 任意表达式，含字面量与临时值 |
| `var self` | 按 place 传入并写回（`&mut self` 的另一种拼写） | 是 | 能（看到写回后的值） | 必须是 place（变量、字段、下标） |
| `move self` | 消耗（移动检查） | 是（所有权已转移） | 不能 | 必须是 place 或临时值 |

两个按引用拼写的 ABI：第一个 LLVM 参数对 `&self`、`&mut self`、`var self` 都是 `ptr`，方法体里 `self` 的类型仍是 `impl`/`extend` 的目标类型——`self` 不是 `&T`，这里没有 Ref 类型。`&mut self` 与 `var self` 生成的代码逐字节同形（`tests/codegen/pass/ref_mut_self_receiver_write_back.ll` 与 `var_self_receiver_write_back.ll` 只差函数名与 `source_filename`），所以选哪个拼写是读代码的人的事，不是语义的事。`&self` 与 `var self` 的唯一区别在调用点：`&self` 不要求可写 place，`let` 绑定、参数与临时值都能调（`ramdon_tests/executable_examples/100_sync_ref_self_receiver.ql`；`fixtures/codegen/pass/ref_self_receiver_call.ql`）。

`&self` 里 `self` 是**一根指向调用者 place 的指针**，所以 `(&self) as *const T` 一次就是调用者的地址、`self.f` 是一次字段读。`std.string` 的 `address_of` / `width_of` 的两个函数体原样搬进 `extend String { fn base(&self) ... }` 后逐项验证通过（短串、长串、字段投影、临时值、空串，2026-12-05 实测 exit 42），**但没有采纳**：`extend` 里非 `pub` 的成员不会拼进消费者，而 `join[N]` 这类泛型方法体是**复制**进消费者包的，于是在消费侧 `separator.width()` 报 ``unknown member `width` on type `String```（`ql test stdlib` 里 `stdlib/packages/string/tests/smoke.ql:395` 实测），两个函数因此留在包里当自由函数。要采纳它们，得先让 `extend` 的私有成员随泛型体一起复制（与 2026-12-04 的私有 helper 复制同一条通道）。

接收者重载仍不做：`&self` 与 `var self` 同名方法在 `crates/ql-hir` 的 duplicates 检查里是同一个身份，声明两份报重复。

为什么 `self` 选值语义而不是借用：

1. 语言没有借用语法。词法器只有 `&&`，用户写不出引用（`docs/design/runtime-memory.md:24`）。若 `self` 定义成“借用”，“借用到哪里结束”必然出现在报错里，而用户无法用语法表达它——这与 `docs/design/runtime-memory.md` 的第一条目标（日常代码不写显式生命周期）直接矛盾。
2. 值语义让链式读方法天然安全：`values.first()`、`text.len()`、`point.bump()` 都不消耗、不改变接收者，也不会触发 `move` 诊断。
3. 与既有语义一致：`let b = a` 后两侧都可继续使用（`docs/design/runtime-memory.md:23`），`self` 只是同一条规则的另一种用法。

值语义的真实代价必须写清：`self` 按值传入时聚合值会被复制，`[Int; 1024]` 上一次 `values.first()` 就是 O(n)。缓解方式是 ABI 层的接收者借用优化，不是语言语义：当方法体没有 `move self`、没有 `var self`、也没有把 `self` 存进容器或闭包时，codegen 可以按地址传入接收者而不复制，语义上仍然是值。这是“编译器负责的复杂工作”（`docs/design/runtime-memory.md:28-36` 表格里“自动借用：未实现”那一行），也是本设计里唯一允许编译器自由发挥的地方。

为什么 `var self` 必须是 place：写回需要一个可写地址。`5.bump()` 这类临时接收者上调用 `var self` 方法必须报错，而不是悄悄丢掉写回。这条缺陷（task-33）的根因是方法调用的接收者（`ExprKind::Member` 的 `object`）一律按取值降成第 0 个 `CallArgument`，没有按 `ReceiverKind` 分流。**已修**（`923fb28b fix(ql-mir): pass a var self receiver through by place`，实测于 2026-12-02）：`crates/ql-mir/src/lower.rs:2025` 的 `lower_receiver_operand` 先看声明首参，是 `var self` 就走 `lower_expr_to_place` 得 `Operand::Place`（保留 `Deref` 投影），否则才退回 `lower_expr_to_operand`；调用点在 `:2066-2075`。配套的接收者形态诊断也在 typeck 侧落地：`crates/ql-typeck/src/typing.rs:3485` 的 `check_var_self_receiver_place` 对非 place / 只读绑定的接收者报 ``cannot call a `var self` method on a temporary value; bind it to a mutable variable first``（`:3514`）。因此就地修改方法（`arr.push`/`arr.sort`）不再有这道阻塞，但它们是否进第一版方法集仍取决于阶段 4 的其余项与标准库迁移（阶段 6）。

`move self` 沿用已有移动检查（`ql-borrowck`）：``local `x` was used after move`` 的现有诊断不用改。方法集第一版不使用 `move self`：内置类型的值小且可复制，没有“必须消耗”的理由。

### A.4 方法表的注册位置

结论：方法表有两层，但只有一层是真源。

- 真源：`extend` 块所在的 `.ql` 源码，包括标准库包（`stdlib/packages/*`）。方法集就是 `Module.items` 里 `ItemKind::Extend` 的并集，没有第二份副本。
- 索引：`ql-typeck` 的既有线性扫描。`crates/ql-typeck/src/typing.rs:3841` 的 `select_member_target` 定“字段还是方法”，`:3969` 的 `select_method_target` 遍历 `self.module.items`，用 `lower_type` + `compatible_with` 筛 `Impl`/`Extend` 的 `methods`。本文只把它的目标类型判断从 `Ty::Item` 放宽到“任何成员类型”（`:3823` 的 `supports_extend_methods`），不新建表。
- 可见性：**已与自由函数同一套**（2026-12-02 复核）——`use` 到才可见，跨包/跨模块都已接通（§0.2 订正段）。`.qi` 接口里的 `extend` 块由读取侧并进 `use` 到的方法集：`use std.array.{first, len}` 之后 `arr.first` 在作用域内（分组导入要写 `{..}`，`use std.array.*` 这种通配写法不是本语言的语法，`pkgprobe` 实测报 ``expected `{` after `.` in grouped use``），不做“内置类型方法自动全局可见”的特例——否则 `std.core`/`std.array` 的方法会与用户自己的 `extend Int` 无条件撞名。这条是本设计当前最大的未完成项（C 阶段 6 的前置）。

被否掉的备选是“在 `Ty::Builtin` 上挂 `methods` 字段”。它会让 `Ty` 从纯类型变成带环境的对象：`Ty`（`crates/ql-typeck/src/types.rs:12-44`）被大量按值比较与克隆（`compatible_with`、诊断格式化），挂方法集会让每次类型比较都带上方法表，且每次新增 `extend` 块都要回填所有已存在的 `Ty` 实例。线性扫描在单模块规模下足够快，且现有实现已经证明它对 `impl`/`extend` 成立。

### A.5 命名与表面

结论：方法名对标 TypeScript，但**只保留 Qlang 今天或阶段 1–3 能表示的那部分**；返回“可能不存在”的一律 Go 式 `(v, ok)`，`Option[T]` 版本另起名字，不让 `.first()` 隐式依赖 `use std.option.{some, none_option}`。**订正（2026-12-02，实测于 2026-12-02）**：`(v, ok)` 这条**已被标准库的实际选择推翻**——`std.array.at` 回 `Option[T]`、`std.array.index_of` 回 `Option[Int]`、`std.string` 的 `byte_at`/`index_of`/`last_index_of` 回 `Option[Int]`、`std.hashmap.map_get` 回 `Option[Int]`，而 `(T, Bool)` 在 `stdlib/` 里**一个都不剩**。理由见 `docs/design/stdlib-api.md` §2 规则 5：`(T, Bool)` 把“没取到值”的原因压成一个 `False`，而 `Option` 的跨包返回早已可用。所以下面 §A.5/§B.4 里凡是写 `(v, ok)` 的条目都是**提案面**，与今天的实现不一致；方法形态本身（`arr.first()`/`text.len()`）仍未落地。

| 目标类型 | 第一版方法面 | 状态与阻塞 |
| --- | --- | --- |
| `Int` | `abs`、`min(other)`、`max(other)`、`clamp(low, high)`、`sign`、`compare(other)` | 机制上无阻塞（具体接收者已通）；写作时 `std.core` 的 `abs_int`/`min_int`/`max_int`/`clamp_int`/`sign_int`/`compare_int` 一一对应，尚未迁移（C 阶段 6）。**2026-12-02 实测**：那些 `_int` 名字已删，`std.core` 今天是 `abs`/`min`/`max`/`clamp`/`sign`/`compare` 六个**自由函数**（名字已按 `77c3743d` 的 Go 风格去类型后缀，与方法面一致；实测于 2026-12-02），方法形态仍未迁移 |
| `Bool` | 不加方法 | 布尔能力全被 `!`/`&&`/`\|\|`/`^` 覆盖，加方法是噪声；`std.core` 的 9 个布尔 wrapper 直接删（与 `docs/design/standard-library.md` 同口径） |
| `[T; N]` | `len()`、`first()`、`last()`、`at(index) -> (T, Bool)`、`contains(value) -> Bool`、`index_of(value) -> (Int, Bool)`、`reverse()`、`repeat`（自由函数）、`sort()`、`slice(start, end)`（**2026-12-02 实测**：`at`/`index_of` 的 `(…, Bool)` 是提案——`std.array` 今天在自由函数位置上就叫 `at -> Option[T]`、`index_of -> Option[Int]`，`first`/`last`/`contains` 是方法时才有的名字，都未落地） | 按**具体长度**写的 `extend [Int; 3]` 已通（`p03`）；`len`/`first`/`last`/`at`/`contains`/`reverse` 要真正“一份服务所有长度”还需阶段 3 的单态化，现在只能 `check`；`sort` 第一版返回**新数组**（值语义下可写），原地版要阶段 4 的 `var self`；`slice` 需要长度泛型运算，阶段 3 后另议 |
| `String` | `len()`、`is_empty()`、`contains(sub)`、`starts_with`、`ends_with`、`trim()`、`to_upper()`、`to_lower()`、`split(sep)`、`at(index)` | 方法机制已通（`extend String` + `self == other` 可用，`p38`）；`len()` 为字节长度（UTF-8），需要 codegen 内建读长度——见 A.8 的例外；`split` 要返回 `[String; N]` 或视图类型，阶段 3 后另议；`at(index)` 与 `p25` 的下标缺口同源，暂缓 |
| `Option[T]` / `Result[T, E]` | `is_some`/`is_none`/`unwrap_or(fallback)`/`unwrap`/`expect(msg)`/`map(transform)`；Result 侧 `is_ok`/`is_err`/`unwrap_or`/`map`/`map_err` | 具体化版本可用（`extend Option[Int]`，`p26b` 运行 3）；`extend Option[T]` 只到 `check`（`p26` 的 `build` 卡在接收者 `T`），阶段 3 后可用；`map` **不受函数类型限制**（`p19` 已实测 `extend` 方法可以接收 `(Int) -> Int` 并调用），但返回 `Option[U]` 需要两个类型参数，阶段 3 后另议 |

几条硬规则：

- 名字不带类型后缀（`len` 不是 `len_array`），类型由接收者决定——这正是 `std.core`、`std.array` 里同族函数能压缩成 `n.abs()`、`arr.len()` 的原因（`77c3743d` 起标准库名字就不带类型后缀；写作时记 `std.core` 55 个，**2026-12-02 实测** 是 16 个 `pub fn`，`len_array` 这类名字也已经不在库里）。
- 名词式读方法不加 `get_`，动词式操作直接用动词（`reverse`、`sort`、`trim`）。
- 返回“可能不存在”的用 `(v, ok)`，**不用 `_or` 后缀**、**不用 `Option` 作返回值**（除非方法名明确是 `to_option`）。**订正（2026-12-02，实测于 2026-12-02）**：这条与今天的实现相反——标准库现在恰恰**用 `Option` 作返回值**（`at`/`index_of`/`byte_at`/`last_index_of`/`map_get`/`map_slot_key`/`map_slot_value` 全是 `Option[Int]`/`Option[T]`），而 `_or` 后缀（`first_or`/`last_or`/`vec_at_or`）**已从库里删掉**。可见的一半（不用 `_or` 后缀）已经落地，`(v, ok)` 那一半被 `Option` 取代；理由在 `docs/design/stdlib-api.md` §2 规则 5。
- `Bool` 上不定义任何方法；`String` 上不定义返回 `char` 的方法（没有 `char` 类型）。

### A.6 同名方法与重载

结论：同一目标类型上，同名方法**目前一律不许**——同签名不同签名都算冲突；裁决顺序固定为 `impl` → `extend`。这与**自由函数**已经不同：自由函数自 `a93fbf1a`（2026-11-30）起支持按参数类型/个数重载（`p22` 运行 9，只有签名完全相同时报 `duplicate overload of`，`p52`），方法侧的重载还没做（C 阶段 5）。

- 现状（方法）：同一 `extend` 块内同名，无论签名是否相同，都在声明处报 ``duplicate method in extend block `scaled```（`p18`、`p46`）；跨两个 `extend` 块同名，声明通过、调用报 ``ambiguous method `bump` on type `Point`; multiple matching methods found``（`p13`、`p34`、`p47`）。`p46`/`p47` 说明“靠签名区分”这条路现在一点都没走通：`scaled()` 与 `scaled(factor: Int)` 也报同一对错。
- 现状（自由函数）：允许同名、不同参数类型或个数（`p22`）；同名同签名报 `duplicate overload of `max`: parameter types are the same `(Int, Int)`; overloads must differ in parameter types or parameter count`（`p52`）。
- 结论（目标口径）：方法重载解析应当与函数重载共用同一套签名匹配（阶段 5），因为 `.ql` 的顶层没有命名空间层级，重名若允许“后定义覆盖前定义”，跨包 `use` 的顺序就会改变语义；而 overload 是用户真正需要的能力（`arr.first()` 与 `arr.first(predicate)`）。
- 错的方向（跨块同名现在报调用处 `ambiguous`）：应当前移到声明处。理由：调用处报 ambiguous 时用户已经写完实现，而重名在声明时就是确定的；同时 “ambiguous” 这个措辞会与未来的重载解析歧义混淆（重载歧义该说“which overload”，重名该说“already defined”）。
- `impl` 与 `extend` 同名冲突：`impl` 胜（`p06_impl_vs_extend` 的 `check` 与 `ql build` 都是 exit 0，运行 exit 42，走的是 `impl` 的实现）。理由：`impl` 是类型自己的方法，`extend` 是外部延展；“内在优先”的自然读法，也与 Rust 的 inherent-over-trait 一致。这条不报错，但要在 `docs/design/syntax.md` 的“扩展方法”节补一句“`impl` 优先于 `extend`”。

### A.7 与 trait 的关系

结论：`extend` 不实现 trait；trait 方法只经 `impl Trait for Type` 进入方法解析。三者的分工是“`impl` 管类型自身、`extend` 管外部延展、trait 管契约”。

- 语法上不提供 `extend Type impl Trait`。`extend` 的语义是“给一个已有类型加方法”，不是“声明它满足某契约”；把两者混在一起会让“某类型是否满足 trait”取决于谁在什么时候写了哪个 `extend`，跨包不可判定。
- `impl Trait for Int` 目前能通过 `check` 与 `build`（`p21b`），但方法调用仍不可用（`p07` 的 `impl Int`、`p21` 的 `impl Show for Int` 都报 ``unknown member``）。纳入成员解析的放行范围（`:3537` 的 `supports_extend_methods`）**刻意只含 `extend` 侧**：`impl` 方法的目标仍是名义类型，内置类型上的 `impl` 尚未进解析路径。
- 冲突裁决顺序固定为 `impl`（含 `impl Trait for T`）→ `extend`，与 A.6 一致。当前 `MethodSource` 只有 `Impl`/`Extend` 两个变体（`crates/ql-typeck/src/typing.rs:6556`），trait 方法实际以 `Impl` 的身份出现，不需要第三档。
- trait 的默认方法体、泛型约束求解不在本设计（`docs/design/syntax.md:363` 已记“未支持”）。

### A.8 例外：确实无法用 `extend` 表达的少数

结论：只留两类，且都要在 `docs/design/standard-library.md` 里标明“内建，不可被用户 `extend` 覆盖”。

1. `String.len()` 若要求**字节长度常数时间**：`extend String` 里拿不到长度，只能遍历。若允许遍历实现，就不需要例外；若要求 O(1)，需要 codegen 内建读 `{i64 len, *U8 ptr}` 的首字段。倾向“先用 `extend` 遍历实现”，等性能成为问题时再内建。
2. `[T; N].sort()` 若要求**原地排序**：需要 `var self` 写回（阶段 4），在此之前用返回新数组的值语义版，不需要例外。

这两条之外没有“内建方法”。`arr.first()` 这种纯转发能力**没有理由**做成内建——标准库能写、用户也能写，这正是 A.2 的取舍。

### A.9 规则汇总

```text
extend 目标可为：Ty::Item、Ty::Builtin、Ty::Array、Ty::Tuple、Ty::Pointer、Ty::Callable
extend 不支持：Ty::Generic（未单态化）、Ty::Unknown、未 use 的跨包名义类型
接收者：self（值）/ var self（place 写回，已落地）/ move self（消耗）
方法解析顺序：同一目标类型上 impl > extend；同层同名 = 错误（同块在声明处、跨块在调用处）
方法不支持重载；自由函数支持重载
方法值：`let f = x.m` 可用（捕获接收者位置，类型 `() -> Int`），不能当 `(Int) -> T` 传
可见性：仅同一模块内（跨模块/跨包未接起来）
```

## B. 分层实现方案

### B.1 分层视图

下文 `crates/...:NN` 的行号实测于 2026-12-02、以主线 `178137bc` 及其后续提交为准（`crates/ql-typeck/src/typing.rs` 在该版本上 6588 行；旧记录写的 `c8ea8ad5` 那一版是 4856 行，其中的 `:2563`/`:2606-2608`/`:2609`/`:2595`/`:2584`/`:2620`/`:2627`/`:2681` 已整体下移，本文已按新版本回改）；工作区若带着别的未提交改动，行号会整体偏移，按符号名（`check_member`、`supports_extend_methods`、`select_method_target`、`receiver_param_type`）搜更稳。

| 层 | 现状锚点 | 本设计要改的事 |
| --- | --- | --- |
| `ql-ast` | `crates/ql-ast/src/items.rs:216` `ExtendBlock { generics, target, where_clause, methods }` | 无（`generics` 已加） |
| `ql-hir` | `crates/ql-hir/src/node.rs:308-314` `Extend { span, generics, target, where_clause, methods }` | 无（与 `:298-305` 的 `Impl` 已对齐） |
| `ql-resolve` | `crates/ql-resolve/src/resolver.rs:329` `implicit_extend_generics`（`:219` 调用处） | 只剩“裸名字 target 不收集”的有意限制（`p43`） |
| `ql-typeck` | `crates/ql-typeck/src/typing.rs:3559` `check_member`（`:3632` 用 `:3823` 的 `supports_extend_methods` 放行）、`:3841` `select_member_target`、`:3969` `select_method_target` | 已完成：内置/数组/元组/指针/`Callable` 接收者纳入解析，消息面统一为 `unknown member`（`:3677`） |
| `ql-mir` | `crates/ql-mir/src/lower.rs:2043` `lower_call_rvalue`（`:2066-2075` 的接收者分支调 `:2025` 的 `lower_receiver_operand`：声明首参是 `var self` 时走 `lower_expr_to_place` + `Operand::Place`，否则 `lower_expr_to_operand`，结果作第 0 个 `CallArgument`）；`:2191` `resolve_method_value_expr` 负责 `ExprKind::Member` → 方法值 | `var self` 的接收者从“取值”改成“取地址 + 写回”（已做，`923fb28b`；实测于 2026-12-02） |
| `ql-codegen-llvm` | `crates/ql-codegen-llvm/src/naming.rs:696-714` `receiver_param_type`；`crates/ql-codegen-llvm/src/emitter.rs:1169-1198` | 具体接收者 ABI 已通；泛型接收者/返回类型要单态化（未做） |
| `ql-analysis` | `crates/ql-analysis/src/query.rs:3091-3110` `member_completion_items` 的 `let Ty::Item { .. } = object_ty else { return Vec::new(); }`（`:3092-3094`） | 内置类型接收者也返回候选（未做，仍是唯一堵点） |
| `ql-fmt` | `crates/ql-fmt/src/items.rs:144` `format_extend`、`:233-235` 三种接收者渲染 | 无需改（`ql fmt` 对 `extend` 块正常：`extend   Int   {` 被规整为 `extend Int {`，`pub fn   doubled( self )` 规整为 `pub fn doubled(self) -> Int {`，`self+self` 规整为 `self + self`，`p36_fmt`；`ql fmt` 默认只打印到 stdout，改盘要 `--write`） |

### B.2 `ql-typeck`：把内置类型纳入成员解析（已完成）

`check_member`（`crates/ql-typeck/src/typing.rs:3559`）现在这样分工：

1. `:3632` 用 `if !matches!(lookup_ty, Ty::Item { .. }) && !self.supports_extend_methods(&lookup_ty) { return Ty::Unknown; }` 守住入口，`supports_extend_methods`（`:3537`）的白名单是 `Ty::Builtin(_) | Ty::Array { .. } | Ty::Pointer { .. } | Ty::Tuple(_) | Ty::Callable { .. }`。`Ty::Unknown` **刻意不放行**（`:3534-3536` 的注释）：它必须静默，否则会随手匹配到第一个 `extend` 块。
2. 之后走 `select_member_target`（`:3555`）：先查方法（`select_method_target`，`:3609`，`MethodSource::Impl` 与 `Extend` 都扫）、再查字段、最后 `SelectedMember::Missing`。
3. 消息面：`SelectedMember::Missing` 报 ``unknown member `field` on type `T```（`:3391`），`AmbiguousMethod` 报 ``ambiguous method ...``（`:3380`）。旧的 `should_report_invalid_member_receiver` 已删，只剩 `should_report_invalid_index_target`（`:3548`）。理由：`member access is not supported` 是“这个类型还不支持成员访问”的临时口子，方法面放开后它只会误导用户去找编译器 bug。

签名侧不用改：`Signature::from_function`（`crates/ql-typeck/src/typing.rs:6594-6612`）已经过滤 `Param::Receiver(_)`（`:6610`），接收者不计入实参个数；方法调用的接收者由 MIR 侧补成第 0 个 `CallArgument`。这意味着 `arr.first()` 在 typeck 眼里是“零实参调用”，`arr.at(1)` 是“一实参调用”——`p20` 的元组返回已经验证这条路走得通。

### B.3 `ql-mir` + `ql-codegen-llvm`：接收者 ABI

`extend Int { fn doubled(self) -> Int }` 现在能生成代码：`receiver_param_type`（`crates/ql-codegen-llvm/src/naming.rs:696-714`）对 `FunctionRef::ImplMethod`/`ExtendMethod` 返回 `lower_type(target)`，`crates/ql-codegen-llvm/src/emitter.rs:1169-1198` 先试它、拿不到才报 `only supports receiver methods with a concrete impl/extend target type`，拿得到就 `lower_llvm_type`。所以：

- `Ty::Builtin(i64/bool)` 接收者：直接用标量参数，无新增工作（`p01`/`p39`）。
- `Ty::Builtin(String)` 接收者：走已有 `llvm_string_aggregate_ty()` / `string_loadable_abi_layout()`（`crates/ql-codegen-llvm/src/abi.rs:21`、`:25`），与按值传参的既有路径一致（`p04`/`p38`）。
- `Ty::Array` 接收者：按聚合值传入，具体长度可用（`p03`）；泛型长度在 `lower_llvm_type` 与 `loadable_abi_layout` 两处就被拒（`crates/ql-codegen-llvm/src/emitter.rs:8439` 的 `lower_llvm_type`、`:8499` 的 `loadable_abi_layout` 里的 `Ty::Array` 分支，报 `requires concrete array length`），要等阶段 3 的单态化。第一版不做借用优化，先按值传，并把 `[Int; N]` 的 `N` 限制在小规模。
- `var self` 写回：**同包与跨包都已可用**（2026-12-02 复核：`923fb28b` 之后跨包路径也按 place 传参，`crates/ql-cli/tests/project_run_dependency_var_self_writeback.rs` 里依赖包的 `var self` 方法写回后调用方读到新值）。`crates/ql-mir/src/lower.rs:676` 的 `takes_receiver` 判“有无接收者”，`ReceiverKind` 的分流在其后的 `lower_receiver_operand`（`:2025`）。

### B.4 哪些 API 做成方法（与 `standard-library.md` 分工）

分工：本文只定“哪些成方法、方法面遵守什么规则”；`docs/design/standard-library.md` 定“每个方法的确切签名与返回类型”。两边以“目标类型 + 方法名”为键对齐，本文不重复那张表。

判断标准三条：

1. 第一个参数是接收者本身的自由函数 → 做成方法。写作时举的是 `stdlib/packages/core/src/lib.ql` 的 `abs_int(value)`、`clamp_int(value)`、`sign_int(value)`、`is_even_int(value)` 与 `stdlib/packages/array/src/lib.ql` 的 `first_array`、`last_array`、`len_array`、`contains_array`、`count_array`、`reverse_array`、`sum_int_array`/`max_int_array`/`min_int_array`/`all_bool_array`/`any_bool_array`/`none_bool_array`、`at_array_or`。**2026-12-02 实测：这 16 个名字一个都不存在**（改名来自 `77c3743d` 的 Go 风格去类型后缀；第一版方法集与改名后的清单见 B 节）。今天的同族函数是 `std.core.abs`/`min`/`max`/`clamp`/`sign`/`compare`（16 个自由函数，0 个方法）、`std.array.len`/`is_empty`/`at`/`contains`/`index_of`/`count`/`any`/`all`/`reverse`/`sort`（22 个自由函数，0 个方法）。
2. 接收者不是第一个参数的（构造、二元、作用于两个值的）留在自由函数：写作时举的 `repeat_array[T, N](value)`、`distance_to_range_int`、`lower_bound_int` 也已不在库里（**2026-12-02 实测**）；今天这一类的例子是 `std.core` 的 `div(left, right)`/`rem(left, right)`、`std.array` 的 `sort(values, before)`、`std.array.vec_push[T]`、`std.test.assert_eq`；`Option.Some(...)`/`Result.Ok(...)` 是枚举构造（变体，不是函数），`std.option`/`std.result` 的构造也留在自由函数（实测于 2026-12-02）。
3. 返回“可能不存在”的方法用已实测可用的 `(T, Bool)` 元组（`p20` 验证），`Option[T]` 形态另设一个名字，避免 `.first()` 隐式依赖 `use std.option.{some, none_option}`。具体叫什么由 `docs/design/standard-library.md` 定。**订正（2026-12-02，实测于 2026-12-02）**：`docs/design/standard-library.md` 定下来的正是**另一边**：`std.array.at -> Option[T]`、`std.array.index_of -> Option[Int]`、`std.string.byte_at/index_of/last_index_of -> Option[Int]`、`std.hashmap.map_get -> Option[Int]`，`(T, Bool)` 在 `stdlib/` 里已经清零。原因见 `docs/design/stdlib-api.md` §2 规则 5（`(T, Bool)` 把不同失败压成一个 `False`，且 `Option` 跨包返回可用）。**本条与今天的实现相反，按提案读**。

`std.option`/`std.result` 的 `is_some`/`is_none`/`unwrap_or`/`is_ok` 是“接收者就是枚举值”的典型，应由 `extend Option[T]` 提供——这需要阶段 3 的单态化（`extend Option[T]` 现在只能 `check`，`p26`）。

### B.5 诊断与补全

- 补全：`crates/ql-analysis/src/query.rs:3091-3110` 的 `member_completion_items` 开头 `let Ty::Item { item_id, .. } = object_ty else { return Vec::new(); }`（`:3092-3094`）**仍是唯一堵点**：类型检查放开了、补全没放开，所以内置接收者上按一个 `.` 什么都列不出来。内置与数组接收者要复用 `MemberCompletionSource::{Impl,Extend}`（`crates/ql-analysis/src/query.rs:694`、`:3101`/`:3107`）的现有分支，只把“按目标类型筛 `extend_block.target`”的既有遍历（`crates/ql-analysis/src/member_completion.rs:240` 对 `AstItemKind::Extend` 已按 `extend_block.target` 建接收者绑定）从 `Ty::Item` 放宽。
- 诊断文本：`unknown member` 已统一（B.2）；`ambiguous method` 与 `duplicate method in extend block` 已存在。还缺三种：方法存在于未 `use` 的包时提示 `use std.array.{first, len}`；接收者不是 place 却调 `var self` 方法（原先静默，现已报错：`crates/ql-typeck/src/typing.rs:3485` 的 `check_var_self_receiver_place`）；重名在声明处报 `already defined`（现在跨块只在调用处报）。
- 方法值（`let f = value.doubled`）：类型检查与 codegen 都已放行（`p14` 运行 42、`p14b` 不调用也过），但语义还没定死、且有一个正确性缺陷——捕获的是接收者的**位置**（`p53`：`value` 改成 3 之后 `f()` 得 6），类型是 `() -> Int`（`p14c`）。把它当实参跨调用边界传时**编译通过、运行得垃圾值**（`p54_method_value_zero_arg_param`/`p54b`/`p54d` 运行返回随机大数）。所以第一版方法集不依赖方法值，这条列为 D.2 的第一个未决。

## C. 分步实施计划

六个阶段，每阶段都能独立验收；阶段 6 依赖 `docs/design/standard-library.md` 的最终签名表，可以最后做。阶段 1、2 已完成，其余按新暴露的差距重排。

### 阶段 1：成员解析放开（`arr.first()` 通过检查）——已完成（2026-11-30，`c0bf4455`）

- 改：`crates/ql-typeck`（`check_member` 的早退改走 `supports_extend_methods`）、`crates/ql-ast`/`crates/ql-hir`/`crates/ql-parser`/`crates/ql-resolve`（`extend` 块的泛型与隐式收集）。
- 验收（已达成）：`p01_int_call`（`extend Int` + `value.doubled()`）exit 0；`p11_missing_method` 那类报错从 `member access is not supported` 变为 `unknown member`；`p03_array_call`/`p04_string_call` exit 0。
- 未随本阶段完成的两件：`ql-analysis` 的成员补全（B.5，仍是 `Ty::Item` 才出候选）、`docs/design/syntax.md:30` 的 `extend` 内建类型行（今天写的是“已实现（2026-11-30）”）还需与本文口径对齐。

### 阶段 2：接收者 ABI 与内置接收者的代码生成——已完成（2026-11-30，`c0bf4455`）

- 改：`crates/ql-codegen-llvm`（`receiver_param_type` 对 `Impl`/`Extend` 取 target、`emitter.rs` 的接收者参数与返回类型）、`crates/ql-mir`（确认 `lower_call_rvalue` 已把接收者降成第 0 个 `CallArgument`）。
- 验收（已达成）：`ql build --emit exe` 后运行，`extend Int { fn doubled }` → 42（`p01`）、`extend [Int; 3] { fn first }` → 7（`p03`）、示例 C → 7（`p35`）、`extend String` → 3（`p04`）、`extend Int { fn clamp_to(self, low, high) }` → 5（`p05`）。
- 遗留：`impl Trait for Int` 的方法仍不进解析（A.7）。

### 阶段 3：泛型接收者的单态化（`extend [T; N]`、`extend Option[T]`）——未做（能检查不能生成）

- 现状：`extend [T; N]`、`extend[T] Boxed[T]`、`extend[T] Option[T]` 都能 `check` exit 0，方法体里 `return N`（`p09`）与 `return self[0]`（`p30`）也能过检查；`ql build` 报 `does not support receiver parameter type `T` yet`（`p08`/`p10e`/`p26`）或 `requires concrete array length for receiver parameter type `[Int; N]``（`p09`/`p30`）。具体化版本已能用：`extend Option[Int]`（`p26b` 运行 3）。
- 改：`crates/ql-codegen-llvm`（按调用点单态化 `Impl`/`Extend` 的方法，`lower_llvm_type` 对 `TyArrayLen::Generic` 的路径）——`ql-resolve` 与 `ql-typeck` 侧已完成。
- 验收：`p08`/`p09`/`p10e`/`p26` 的 `ql build` 从 exit 1 变为 exit 0，运行得到期望值。
- 前置：泛型算术未实现（`p15` 的 ``binary operator `+` expects numeric operands, found `T` and `T```）会卡住“泛型方法体里做 `T` 运算”的写法，例如 `extend [T; N] { fn sum(self) -> T }` 不成立；若方法只做转发（`self[0]`、`return N`）则不受影响，可以先把转发类方法放出来。

### 阶段 4：`var self` 写回与接收者形态诊断——已做（2026-12-02 复核）

- 现状（2026-11 记录，已不成立）：当时 `impl Counter { fn bump(var self) }` 的写回静默丢失（运行 42，期望 82），`5.bump()` 这类字面量接收者连报错都没有（运行 6）。
- 已落地的改法（实测于 2026-12-02）：`crates/ql-mir`（`crates/ql-mir/src/lower.rs:2025` 的 `lower_receiver_operand` 按声明首参是否为 `var self` 走 `lower_expr_to_place` 取 place、否则 `lower_expr_to_operand`；调用点 `:2066-2075`；`:2191` 的 `resolve_method_value_expr` 仍负责 `ExprKind::Member` → 方法值）、`crates/ql-codegen-llvm`（`crates/ql-codegen-llvm/src/emitter.rs:1182` 起按 `ReceiverKind::Mutable` 把接收者参数落成 `ptr`，写回后的 SSA 由 place 保证）、`crates/ql-typeck`（`crates/ql-typeck/src/typing.rs:3485` 的 `check_var_self_receiver_place` 对非 place / 只读绑定接收者报错）。
- 验收（两条现已满足）：`var self` 方法里对字段的写能被调用方读回（`fixtures/codegen/pass/var_self_receiver_write_back.ql` 断言绑定、字段投影、数组元素与 `extend` 方法四路写回，返回 42）；字面量接收者调 `var self` 方法**报错**而不是静默丢弃写回（`crates/ql-typeck/tests/typing.rs:2011-2015` 断言 `cannot call a `var self` method on a temporary value; bind it to a mutable variable first`）。
- 完成标志：写回在 `impl` 与 `extend`（含内置目标）上一致（上面的 `var_self_receiver_write_back.ql` 里第 4 路就是 `extend` 方法）；错误信息给出“接收者不是可写位置”（`typing.rs:3514` 与 `crates/ql-typeck/src/typing.rs:3508` 两条）。
- 后续：修改型方法（`arr.push`/`arr.sort`）不再被这里阻塞，剩下的门槛是标准库迁移（阶段 6）。

### 阶段 5：同名方法裁决与重载——未做（自由函数重载已完成，方法侧未做）

- 现状：`p46`（同块 `scaled()` 与 `scaled(factor: Int)`）报 `duplicate method in extend block`；`p47`（跨块同名不同签名）报两处 `ambiguous method`；`p18`/`p34` 同签名的情形同样。自由函数侧已按签名重载（`p22` 运行 9，`p52` 同签名才报 `duplicate overload`）。
- 改：`crates/ql-resolve`（声明处重名检查，含跨 `extend` 块；把函数重载那套签名比较复用到方法上）、`crates/ql-typeck`（`select_method_target` 返回多候选时按签名筛、按 `impl > extend` 排序、剩余歧义报“which overload”）。
- 验收：`p47`（跨块同名）从“调用处 `ambiguous method`”变为“声明处重名错误”；`p46` 的两个不同签名能共存并各自解析到正确实现；`p18`（同块同签名）保持 ``duplicate method in extend block``；`p06`（`impl` 与 `extend` 同名）保持 exit 0 且运行 42。
- 完成标志：`arr.first()` 与 `arr.first(predicate)` 两个重载共存；`arr.first()` 只指向零参那个。
- 前置：无硬前置（函数重载已落地 `a93fbf1a`），但方法重载解析必须与函数重载共用同一套签名匹配，否则两套规则会分叉。

### 阶段 6：可见性接通与标准库迁移——未做

- 现状（2026-12-02 复核）：**可见性已接通**（跨模块/跨包 `use` 到即可用，§0.2 订正段）。**`extend` 块（2026-12-02 实测，`git grep -n '^extend ' -- stdlib` 在 HEAD `4c350b21`）**：写作时记“`stdlib/` 的 10 个包里仍然没有任何 `extend` 块，命中 0”——**这句今天不成立**。`stdlib/packages/string/src/lib.ql:617` 有一个 `extend String { … }` 块，18 个方法（`len`、`is_empty`、`byte_at`、`order`、`starts_with`、`ends_with`、`index_of`、`last_index_of`、`contains`、`concat`、`slice`、`repeat`、`trim`、`to_upper`、`to_lower`、`replace`、`split_count`、`split_into`），并随 `.qi` 导出（`stdlib/packages/string/std.string.qi:16`）。除此之外**没有**第二个 `extend` 块：`std.core`、`std.array`、`std.option`、`std.result` 的方法形态**仍未提供**，它们的 38 个方法里其余 20 个长在 `impl` 上（`std.io` 的 `File` 6 个（2026-12-05 实测：`FileHandle` 那层已删，六个方法直接在 `File` 上；写作时是 `File`/`FileHandle` 8 个）、`std.out` 的 `Line` 11 个、`std.hashmap` 的 `MapIntInt` 1 个）。所以 §3 目标表里“`Int` 上 `abs`/`min`/`max`…”那几行还是空的。
- 改：先接跨模块/跨包的方法表（`.qi` 已带 `extend` 块，缺的是读取侧把方法并进 `use` 到的方法集），再改 `stdlib/packages/core/src/lib.ql`、`stdlib/packages/array/src/lib.ql`、`stdlib/packages/option`/`result` 的 `extend` 块；`stdlib/*/*.qi` 接口重生成。
- 验收：`ql project emit-interface stdlib --check` exit 0；`mpkg`/`pkgprobe` 那两份跨模块、跨包用例从 `unknown member` 变为 exit 0；每个迁移后的方法有对应的 `check` 通过示例，原自由函数名在过渡期保留。
- 完成标志：`std.array` 的 `first_array`/`len_array`/`contains_array` 等有方法形态，`std.option` 的 `is_some`/`unwrap_or` 以 `extend Option[T]` 形式存在；`docs/design/standard-library.md` 的 API 表与本文的方法清单一一对应。**2026-12-02 实测：这条完成标志的措辞本身已过时**——那三个 `*_array` 名字不存在了（`std.array` 今天叫 `at`/`len`/`contains`/`index_of`，且回 `Option`），所以“有方法形态”应当读成“`std.array.at`/`len`/`contains`/`index_of` 有 `arr.at(i)`/`arr.len()` 形态”。今天离它最近的证据是 `std.string` 的 `extend String` 已落地（`text.len()`/`text.byte_at(0)` 可用，探针 `target/docs-result/probes/m1` exit 234），而 `std.array`/`std.option` 的 `extend` 块**仍然一个都没有**。
- 前置：阶段 3（`Option[T]`/`Result[T, E]` 的方法要泛型接收者）、阶段 4（修改型方法）；`docs/design/standard-library.md` 定稿。

## D. 未决问题与已知风险

### D.1 已定但需要复述的风险

1. 值语义的复制成本：`[Int; N]` 上的 `self` 方法按值传，大数组上每次读方法都是 O(n)。缓解是 A.3 的接收者借用优化（ABI 层），它是“编译器负责的复杂工作”的新增一项，不是本设计能省的。
2. `var self` 写回（原 task-33）：已修（2026-12-02 复核），修改型方法的阻塞解除；`docs/` 里再出现“跨包静默丢写回”的说法都是旧记录。
3. 方法可见性随 `use`：`std.core` 的 `abs` 若做成方法，用户必须 `use std.core.{abs}`——不自动全局可见。这会出现“内置类型方法感觉不像内置”的反馈，但不做特例的理由见 A.4。跨模块/跨包的方法表今天已接通（§0.2 订正段），这条现在就是实际形态。
4. 方法值现在“能跑但语义未定”：`p53` 捕获的是接收者位置（写后读新值），`p54*` 跨调用边界传参生成错误代码。任何设计只按 `p14` 的 exit 0 就宣称方法值可用，都会踩到这两条。

### D.2 未决

- 方法值（`let f = value.doubled`）：现在是“部分可用”——`let f = x.m` + `f()` 可用，接收者按位置捕获（`p53`：`var value = 21; let f = value.doubled; value = 3; f()` 得 6）；类型是 `() -> Int`（`p14c`），与 `docs/design/syntax.md:674` 的“实例方法引用也已实现”对齐。要定的是“捕获值还是捕获位置”（值语义下捕获值会隐式复制一次，成本不显式）与**跨调用边界传参的正确性**（`p54*` 现在生成错误代码），这两条都归 C 阶段 4 之后单独评估。
- `String` 的下标与迭代：`p25` 的 ``indexing is not supported on type `String``` 与方法面没有直接关系，但 `text.split()`/`text.chars()` 要落地就得先有字符串视图类型；不在本设计范围，需要在 `docs/design/standard-library.md` 的 `std.string` 部分单独定。
- `extend` 的孤儿规则：跨包给别人的类型加方法要不要限制（Rust 的 orphan rule）？跨包**已经可见**（§0.2 订正段），所以同名方法/歧义已经会以真实调用的形式出现；需要定“包内先声明者优先 + 冲突报错”。
- 泛型算术（`p15`）：`extend [T; N] { fn total(self) -> T }` 需要 `T` 的 `+`，这是独立缺口，不属本设计但会限制方法集的上限。
- 内置类型上的 `impl`（A.7）：`impl Int { fn tripled }` 声明合法但不进解析（`p07`），`impl Show for Int` 同理（`p21`）。要么明确“内置类型只能 `extend`，`impl Int` 报错”，要么让 `impl` 也进解析；现在是“声明放过、调用报 `unknown member`”，三者都不理想。
