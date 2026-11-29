# 内置类型的方法扩展

结论：内置类型（`Int`、`Bool`、`String`、数组 `[T; N]`、元组、指针、`Callable`）上的方法，一律由 `extend` 块定义，语言不新增“内建方法”语法，也不在编译器里另建硬编码方法表。`self` 取值语义，`var self` 是唯一的可写回形式，借用由编译器在 ABI 层推断、不暴露语法。当前的全部差距集中在成员解析只认 `Ty::Item` 这一处（`crates/ql-typeck/src/typing.rs:2502-2571` 的 else 分支）：把 `Ty::Builtin`/`Ty::Array` 纳入已有方法解析，`arr.first()`、`text.len()` 就能过检查。

本文定义“方法机制”与“哪些 API 做成方法”。具体签名的最终形态归 `docs/design/standard-library.md`（包 API 表），本文不重复那张表。

## 0. 实测基线

以下每条都用 `D:\Develop\Projects\qlang\target\lead\debug\ql.exe check <file>` 实跑过（探针文件放在 `target\docs-methods\`，用完已删）。

| 事实 | 状态 | 证据 |
| --- | --- | --- |
| `extend Int { pub fn doubled(self) -> Int { ... } }` 单块声明 | 可用 | `probe01_extend_int_only.ql` exit 0 |
| `extend [Int; N]` / `extend String` / `extend Bool` 的**声明**（方法体不引用 `N`、且无调用点） | 可用 | `probe49_extend_array_len_decl_only.ql`/`probe16`/`probe34` exit 0 |
| `extend` 方法接收闭包参数 `transform: (Int) -> Int` 并调用 | 可用 | `probe22` exit 0，`ql build` + 运行 exit 3 |
| 用户 struct 的 `impl` 方法调用 `c.get()` | 可用 | `probe08` exit 0，运行 exit 42 |
| 方法返回元组并解构 `let (value, ok) = pair.at(0)` | 可用 | `probe38_tuple_return_method.ql` exit 0，`ql build` 成功 |
| 函数类型作参数/返回/局部变量，传 `(x) => x + 1` | 可用 | `probe09`（`check` exit 0，运行 exit 2）/`probe12`（运行 exit 42）/`probe14`（运行 exit 0）/`probe24`（运行 exit 42） |
| `impl Trait for Int` 的声明与实现 | 可用（纯检查） | `probe46_trait_for_int.ql` exit 0 |
| 两个不同名的 `extend` 作用同一类型 | 可用 | `probe18` exit 0 |
| 自由函数泛型数组 `fn array_first[N](values: [Int; N]) -> Int` | 可用（现有绕过写法） | `probe48_workaround_free_fn.ql` exit 0 |
| `extend Int` 后调用 `value.doubled()` | **不可用** | `probe02` exit 1 |
| 数组方法 `values.first()` / `values.total()` | **不可用** | `probe07`/`probe03` exit 1 |
| `String` 方法 `text.len()` / `text.split(",")` | **不可用** | `probe05`/`probe33` exit 1 |
| `Int` 方法 `value.abs()`、字面量接收者 `5.doubled()` | **不可用** | `probe32`/`probe41` exit 1 |
| `impl Int { pub fn doubled ... }` + 调用 | **不可用**（内置类型只认 `extend`） | `probe25` exit 1 |
| `extend [T; N]`（类型参数与长度参数） | **可用**（2026-11-30） | `extend [T; N]` 可解析可检查，方法体内不能对 `T` 做算术 |
| `extend [Int; N]` 方法体引用 `N` 或 `self[index]` | **不可用** | `probe39`/`probe43` exit 1 |
| 方法值 `let f = value.doubled`（不调用） | **不可用** | `probe37` exit 1 |
| 泛型体算术 `T + T` | **不可用** | `probe11` exit 1 |
| 同名自由函数重载 | **可用**（2026-11-30，task-28） | `68_sync_function_overload_dispatch.ql` exit 0 |

报错原文（按顺序对应上表，逐字；以 `check target/docs-methods/<file>` 的相对路径形式调用时报出）。

`extend Int` 后调用方法：

```text
error: target/docs-methods/probe02_extend_int_call.ql:11:12: member access is not supported on type `Int`
      return value.doubled()
             ^^^^^^^^ member access here
```

数组方法：

```text
error: target/docs-methods/probe07_array_first.ql:5:12: member access is not supported on type `[Int; 3]`
      return values.first()
             ^^^^^^^^ member access here
```

```text
error: target/docs-methods/probe03_extend_array_call.ql:11:12: member access is not supported on type `[Int; 3]`
      return values.total()
             ^^^^^^^^ member access here
```

`String` 方法：

```text
error: target/docs-methods/probe05_string_len.ql:5:12: member access is not supported on type `String`
      return text.len()
             ^^^^^^^^ member access here
```

`impl Int` 后调用：

```text
error: target/docs-methods/probe25_impl_builtin_int.ql:11:12: member access is not supported on type `Int`
      return value.doubled()
             ^^^^^^^^ member access here
```

`extend [T; N]`（类型参数与长度参数都进不去）：

```text
error: target/docs-methods/probe04_extend_generic_array.ql:3:9: unresolved type `T`
  extend [T; N] {
          ^ could not resolve this type in the current scope
error: target/docs-methods/probe04_extend_generic_array.ql:4:27: unresolved type `T`
      pub fn total(self) -> T {
                            ^ could not resolve this type in the current scope
```

`extend [Int; N]` 的方法体引用 `N`（长度参数在方法体里也不可见）：

```text
error: target/docs-methods/probe39_extend_len_generic_nonly.ql:5:20: unresolved value `N`
          if index < N {
                     ^ could not resolve this value in the current scope
error: target/docs-methods/probe39_extend_len_generic_nonly.ql:14:23: member access is not supported on type `[Int; 2]`
      let (value, ok) = values.at(1)
                        ^^^^^^^^ member access here
```

泛型体算术：

```text
error: target/docs-methods/probe11_generic_arith.ql:4:12: binary operator `+` expects numeric operands, found `T` and `T`
      return value + value
             ^^^^^^^^ expression here
```

跨两个 `extend` 块同名方法（声明通过、调用报歧义）与同一 `extend` 块内同名：

```text
error: target/docs-methods/probe20_two_extend_same_name_call.ql:21:12: ambiguous method `bump` on type `Point4`; multiple matching methods found
      return point.bump()
             ^^^^^^^^ member access here
```

```text
error: target/docs-methods/probe45_same_block_dup.ql:12:8: duplicate method in extend block `bump`
      fn bump(self) -> Int {
         ^^^^ first seen here
      fn bump(self) -> Int {
         ^^^^ duplicate here
```

`String` 连下标都不支持，这是“方法面”之外的另一条缺口：

```text
error: target/docs-methods/probe06_string_index.ql:5:12: indexing is not supported on type `String`; only arrays and tuples are indexable
      return text[0]
             ^^^^^^^ index access here
```

与 `docs/design/syntax.md:29-30`、`docs/design/syntax.md:702` 的记载一致（“`extend`（用户定义类型）已实现 / `extend`（`Int`、`String` 等内建类型）未支持”）。本文的目标就是消掉那一行的“未支持”。

### 0.1 三个完整示例（实跑）

示例 A（可用）：用户 struct 的 `impl` 方法——今天已经端到端可用，是内置类型方法要对齐的目标形态。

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

示例 B（可用）：绕开方法调用的现有写法——泛型自由函数拿长度与首元素。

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

示例 C（**当前不可用**）：同样的意图写成方法形式——声明能过，调用过不去。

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

`ql check` exit 1，原文：

```text
error: target/docs-methods/sample03_method_missing.ql:11:12: member access is not supported on type `[Int; 3]`
      return values.first()
             ^^^^^^^^ member access here
```

阶段 1+2 做完后，示例 C 应当变成「可用」（返回 7），并把示例 B 的绕过写法从推荐写法降级为对照。复跑方式：把上面任一段存成 `target\docs-methods\<name>.ql`（注意存成 LF），再 `D:\Develop\Projects\qlang\target\lead\debug\ql.exe check target\docs-methods\<name>.ql`；本文引用过的探针文件在写完本文后已删除，报错里的路径以当时的相对路径为准，文件名与行号不变。

## A. 语言级设计

### A.1 目标与非目标

目标四条：

1. `arr.first()`、`text.len()`、`value.abs()` 的写法与用户 struct 的 `user.twice()` 完全同构：声明用 `extend`，调用用 `.`，语义用同一套规则。
2. 方法集可被标准库与用户以同一方式扩展，不存在“编译器认识、用户写不出”的方法。
3. `self` 不引入生命周期与借用语法（与 `docs/design/runtime-memory.md:23-26` 的“值语义优先”一致）。
4. 同一类型的同名方法有唯一、可预测的裁决规则，并与 task-28 的函数重载同一口径。

非目标：

- 不做运算符重载。`a + b` 走 `Ty` 的数字规则，`probe11` 的报错就是它的边界；运算符重载是另一份设计。
- 不做 trait 的默认方法、泛型约束求解（`docs/design/syntax.md:326-350` 已写“完整 trait solver / 泛型约束求解未支持”）。
- 不做 `&self` 显式借用接收者（语言没有借用语法，见 `docs/design/runtime-memory.md:24`）。

### A.2 机制选择：`extend` 是唯一入口

结论：内置类型的方法只通过 `extend` 声明，不引入第二套“内建方法”机制。

被否掉的方案是“在编译器里维护 `Int`/`[T; N]` 的方法表”。它的诱人之处是快：不用碰类型系统，`arr.first()` 在 builtin 表里查一次就出签名。但代价更贵：

- 方法签名会变成编译器内部数据。标准库的 `.qi` 接口文件里没有它，跨包用户看不到 `arr.first` 的来源——错误信息只能写“builtin method”，用户无法点进定义、补全也列不出定义位置。
- 标准库已经用自由函数写了同一批能力（`stdlib/packages/array/src/lib.ql` 的 `first_array`、`len_array`、`at_array_or`；`stdlib/packages/core/src/lib.ql` 的 `abs_int`、`clamp_int`、`sign_int` 等）。会形成“编译器内建表 + 标准库自由函数”两份实现，改一处漏一处。
- 用户无法给 `String` 补方法，只能改编译器；这与“诊断要告诉用户怎么改”的原则（`docs/design/principles.md`）冲突。

因此：方法一律是 `extend` 块里的函数，编译器只负责把“`extend` 的目标类型”从 `Ty::Item` 放宽到所有可命名类型。收益是三处复用——解析器不新增语法、`ql-typeck` 的 `select_method_target` 不新增表、`ql-analysis` 的成员补全不新增数据源。

代价要认：

- `extend Int` 必须落地 `Impl`/`Extend` 的接收者 ABI。`crates/ql-codegen-llvm/src/naming.rs:558-576` 的 `receiver_param_type` 对 `Ty::Builtin` 能返回 `Ty`，但 `Ty::Item` 的 `Holder` 会在 `crates/ql-codegen-llvm/src/emitter.rs:925-943` 报“does not support ... yet”。
- `extend [T; N]` 需要 `Extend` 节点带泛型参数。当前 `crates/ql-hir/src/node.rs:297-302` 的 `Extend` 只有 `span`/`target`/`methods`，没有 `generics`（对照 `crates/ql-hir/src/node.rs:290-295` 的 `Impl` 有 `generics: Vec<GenericParam>`）。这是 `probe04`、`probe39` 失败的结构性根因。

### A.3 `self` 的语义（核心）

结论：`self` 是按值传入的接收者，`var self` 是按位置传入并写回，`move self` 是消耗接收者。三者之外不新增接收者形态。

| 接收者 | 语义 | 能否改接收者 | 接收者能否继续用 | 接收者必须是什么 |
| --- | --- | --- | --- | --- |
| `self` | 值（聚合值与 `String` 隐式复制） | 否 | 能 | 任意表达式，含字面量与临时值 |
| `var self` | 按 place 传入并写回 | 是 | 能（看到写回后的值） | 必须是 place（变量、字段、下标） |
| `move self` | 消耗（移动检查） | 是（所有权已转移） | 不能 | 必须是 place 或临时值 |

为什么 `self` 选值语义而不是借用：

1. 语言没有借用语法。词法器只有 `&&`，用户写不出引用（`docs/design/runtime-memory.md:24`）。若 `self` 定义成“借用”，“借用到哪里结束”必然出现在报错里，而用户无法用语法表达它——这与 `docs/design/runtime-memory.md` 的第一条目标（日常代码不写显式生命周期）直接矛盾。
2. 值语义让链式读方法天然安全：`values.first()`、`text.len()`、`point.bump()` 都不消耗、不改变接收者，也不会触发 `move` 诊断。
3. 与既有语义一致：`let b = a` 后两侧都可继续使用（`docs/design/runtime-memory.md:23`），`self` 只是同一条规则的另一种用法。

值语义的真实代价必须写清：`self` 按值传入时聚合值会被复制，`[Int; 1024]` 上一次 `values.first()` 就是 O(n)。缓解方式是 ABI 层的接收者借用优化，不是语言语义：当方法体没有 `move self`、没有 `var self`、也没有把 `self` 存进容器或闭包时，codegen 可以按地址传入接收者而不复制，语义上仍然是值。这是“编译器负责的复杂工作”（`docs/design/runtime-memory.md:28-36` 表格里“自动借用：未实现”那一行），也是本设计里唯一允许编译器自由发挥的地方。

为什么 `var self` 必须是 place：写回需要一个可写地址。`5.bump()` 这类临时接收者上调用 `var self` 方法必须报错，而不是悄悄丢掉写回。当前实现正好是“悄悄丢掉”——`probe29_var_self_extend.ql` 的 `check` 与 `ql build` 都是 exit 0，运行结果 exit 42 而非预期的 exit 82：`crates/ql-mir/src/lower.rs:1789` 把 `ExprKind::Member` 的 `object` 经 `lower_expr_to_operand`（取值，不是取地址）降成第 0 个实参，写回无处落地。这是 task-33 的已知缺陷，本文把它列为阶段 4 的验收对象；在它修好之前，标准库里任何修改接收者的方法都不能上线，所以 `arr.push`/`arr.sort` 这类就地修改方法不在第一版方法集里。

`move self` 沿用已有移动检查（`ql-borrowck`）：``local `x` was used after move`` 的现有诊断不用改。方法集第一版不使用 `move self`：内置类型的值小且可复制，没有“必须消耗”的理由。

### A.4 方法表的注册位置

结论：方法表有两层，但只有一层是真源。

- 真源：`extend` 块所在的 `.ql` 源码，包括标准库包（`stdlib/packages/*`）。方法集就是 `Module.items` 里 `ItemKind::Extend` 的并集，没有第二份副本。
- 索引：`ql-typeck` 的既有线性扫描。`crates/ql-typeck/src/typing.rs:2636-2692` 的 `select_method_target` 遍历 `self.module.items`，用 `lower_type` + `compatible_with` 筛 `Impl`/`Extend` 的 `methods`。本文只把它的目标类型判断从 `Ty::Item` 放宽到“任何成员类型”，不新建表。
- 可见性：由 `use` 决定。`std.array` 的方法要 `use std.array.*` 才在作用域内；这一点与自由函数完全一致，不做“内置类型方法自动全局可见”的特例——否则 `std.core`/`std.array` 的方法会与用户自己的 `extend Int` 无条件撞名。

被否掉的备选是“在 `Ty::Builtin` 上挂 `methods` 字段”。它会让 `Ty` 从纯类型变成带环境的对象：`Ty`（`crates/ql-typeck/src/types.rs:10-41`）被大量按值比较与克隆（`compatible_with`、诊断格式化），挂方法集会让每次类型比较都带上方法表，且每次新增 `extend` 块都要回填所有已存在的 `Ty` 实例。线性扫描在单模块规模下足够快，且现有实现已经证明它对 `impl`/`extend` 成立。

### A.5 命名与表面

结论：方法名对标 TypeScript，但**只保留 Qlang 今天或阶段 1–3 能表示的那部分**；返回“可能不存在”的一律 Go 式 `(v, ok)`，`Option[T]` 版本另起名字，不让 `.first()` 隐式依赖 `use std.option.*`。

| 目标类型 | 第一版方法面 | 状态与阻塞 |
| --- | --- | --- |
| `Int` | `abs`、`min(other)`、`max(other)`、`clamp(low, high)`、`sign`、`compare(other)` | 机制上无阻塞（阶段 1+2 即可）；`std.core` 的 `abs_int`/`min_int`/`max_int`/`clamp_int`/`sign_int`/`compare_int` 一一对应 |
| `Bool` | 不加方法 | 布尔能力全被 `!`/`&&`/`\|\|`/`^` 覆盖，加方法是噪声；`std.core` 的 9 个布尔 wrapper 直接删（与 `docs/design/standard-library.md` 同口径） |
| `[T; N]` | `len()`、`first()`、`last()`、`at(index) -> (T, Bool)`、`contains(value) -> Bool`、`index_of(value) -> (Int, Bool)`、`reverse()`、`repeat`（自由函数）、`sort()`、`slice(start, end)` | `len`/`first`/`last`/`at`/`contains`/`reverse` 只需阶段 1+2（长度参数 `N` 的读取要阶段 3，或先按具体长度写）；`sort` 第一版返回**新数组**（值语义下可写），原地版要阶段 4 的 `var self`；`slice` 需要长度泛型运算，阶段 3 后另议 |
| `String` | `len()`、`is_empty()`、`contains(sub)`、`starts_with`、`ends_with`、`trim()`、`to_upper()`、`to_lower()`、`split(sep)`、`at(index)` | `len()` 为字节长度（UTF-8），需要 codegen 内建读长度——见 A.8 的例外；`split` 要返回 `[String; N]` 或视图类型，阶段 3 后另议；`at(index)` 与 `probe06` 的下标缺口同源，暂缓 |
| `Option[T]` / `Result[T, E]` | `is_some`/`is_none`/`unwrap_or(fallback)`/`unwrap`/`expect(msg)`/`map(transform)`；Result 侧 `is_ok`/`is_err`/`unwrap_or`/`map`/`map_err` | 只需阶段 1+3（`extend Option[T]` 要泛型 `extend`）；`map` **不受函数类型限制**（`probe22` 已实测 `extend` 方法可以接收 `(Int) -> Int` 并调用），但返回 `Option[U]` 需要两个类型参数，阶段 3 后另议 |

几条硬规则：

- 名字不带类型后缀（`len` 不是 `len_array`），类型由接收者决定——这正是 `std.core` 的 55 个函数能压缩成 `n.abs()` 的原因。
- 名词式读方法不加 `get_`，动词式操作直接用动词（`reverse`、`sort`、`trim`）。
- 返回“可能不存在”的用 `(v, ok)`，**不用 `_or` 后缀**、**不用 `Option` 作返回值**（除非方法名明确是 `to_option`）。
- `Bool` 上不定义任何方法；`String` 上不定义返回 `char` 的方法（没有 `char` 类型）。

### A.6 同名方法与重载

结论：同一目标类型上，同名方法由签名区分（重载），签名完全相同则是编译错误；跨 `extend` 块的重名同样算“同一类型上的同名方法”，不合并、不遮蔽。裁决顺序固定为 `impl` → `extend`。

与 task-28（函数重载）同一口径，理由是同一条：`.ql` 的顶层没有命名空间层级，重名若允许“后定义覆盖前定义”，跨包 `use` 的顺序就会改变语义；而 overload 是用户真正需要的能力（`arr.first()` 与 `arr.first(predicate)`）。所以：

- 允许：同名、不同参数类型或个数（依赖 task-28 的重载解析）。
- 报错：同名、同签名，在声明处报，不是调用处。
- 现状偏差两处：
  - 同一 `extend` 块内同名：已在声明处报 ``duplicate method in extend block `bump```（`probe45`，原文见 §0），保留。
  - 跨两个 `extend` 块同名：现在声明通过、调用报 ``ambiguous method `bump` on type `Point4`; multiple matching methods found``（`probe20`）。这是错的方向——错误应前移到声明处。理由：调用处报 ambiguous 时用户已经写完实现，而重名在声明时就是确定的；同时 “ambiguous” 这个措辞会与未来的重载解析歧义混淆（重载歧义该说“which overload”，重名该说“already defined”）。
- `impl` 与 `extend` 同名冲突：`impl` 胜（`probe21_impl_and_extend_same_name.ql` 的 `check` 与 `ql build` 都是 exit 0，运行 exit 2，走的是 `impl` 的 `self.x + 1`）。理由：`impl` 是类型自己的方法，`extend` 是外部延展；“内在优先”的自然读法，也与 Rust 的 inherent-over-trait 一致。这条不报错，但要在 `docs/design/syntax.md` 的“扩展方法”节补一句“`impl` 优先于 `extend`”。

### A.7 与 trait 的关系

结论：`extend` 不实现 trait；trait 方法只经 `impl Trait for Type` 进入方法解析。三者的分工是“`impl` 管类型自身、`extend` 管外部延展、trait 管契约”。

- 语法上不提供 `extend Type impl Trait`。`extend` 的语义是“给一个已有类型加方法”，不是“声明它满足某契约”；把两者混在一起会让“某类型是否满足 trait”取决于谁在什么时候写了哪个 `extend`，跨包不可判定。
- `impl Trait for Int` 目前能通过 `check`（`probe46`），但方法调用仍不可用（`probe25` 的 `impl Int` 报 ``member access is not supported on type `Int```）。纳入 A.2 的放宽后，`impl Trait for Builtin` 的方法会作为 `FunctionRef::ImplMethod` 进入同一条解析路径（`crates/ql-hir/src/node.rs:9-15`）。
- 冲突裁决顺序固定为 `impl`（含 `impl Trait for T`）→ `extend`，与 A.6 一致。当前 `MethodSource` 只有 `Impl`/`Extend` 两个变体（`crates/ql-typeck/src/typing.rs:4356` 附近），trait 方法实际以 `Impl` 的身份出现，不需要第三档。
- trait 的默认方法体、泛型约束求解不在本设计（`docs/design/syntax.md:326-350` 已记“未支持”）。

### A.8 例外：确实无法用 `extend` 表达的少数

结论：只留两类，且都要在 `docs/design/standard-library.md` 里标明“内建，不可被用户 `extend` 覆盖”。

1. `String.len()` 若要求**字节长度常数时间**：`extend String` 里拿不到长度，只能遍历。若允许遍历实现，就不需要例外；若要求 O(1)，需要 codegen 内建读 `{i64 len, *U8 ptr}` 的首字段。倾向“先用 `extend` 遍历实现”，等性能成为问题时再内建。
2. `[T; N].sort()` 若要求**原地排序**：需要 `var self` 写回（阶段 4），在此之前用返回新数组的值语义版，不需要例外。

这两条之外没有“内建方法”。`arr.first()` 这种纯转发能力**没有理由**做成内建——标准库能写、用户也能写，这正是 A.2 的取舍。

### A.9 规则汇总

```text
extend 目标可为：Ty::Item、Ty::Builtin、Ty::Array、Ty::Tuple、Ty::Pointer、Ty::Callable
extend 不支持：Ty::Generic（未单态化）、Ty::Unknown、未 use 的跨包名义类型
接收者：self（值）/ var self（place 写回）/ move self（消耗）
方法解析顺序：同一目标类型上 impl > extend；同层同签名 = 声明处错误
方法值：暂不支持（见 D.2）
```

## B. 分层实现方案

### B.1 分层视图

| 层 | 现状锚点 | 本设计要改的事 |
| --- | --- | --- |
| `ql-ast` | `crates/ql-ast/src/items.rs:194-198` `ExtendBlock { target, methods }` | 加 `generics`（与 `Impl` 对齐） |
| `ql-hir` | `crates/ql-hir/src/node.rs:297-302` `Extend { span, target, methods }` | 加 `generics: Vec<GenericParam>` |
| `ql-resolve` | 泛型与长度参数的作用域 | `extend [T; N]` 的 `T`、`N` 进入方法体作用域 |
| `ql-typeck` | `crates/ql-typeck/src/typing.rs:2502-2571` `check_member` 的 `else` 分支；`:2636-2692` `select_method_target`；`:2573-2582` `should_report_invalid_member_receiver` | 把 `Ty::Builtin`/`Ty::Array`/`Ty::Tuple`/`Ty::Pointer`/`Ty::Callable` 纳入解析；消息面改成 `unknown member` |
| `ql-mir` | `crates/ql-mir/src/lower.rs:1771-1832` `lower_call_rvalue`；`crates/ql-mir/src/lower.rs:1313-1338` `ExprKind::Member` | `var self` 的接收者从“取值”改成“取地址 + 写回” |
| `ql-codegen-llvm` | `crates/ql-codegen-llvm/src/naming.rs:558-576` `receiver_param_type`；`crates/ql-codegen-llvm/src/emitter.rs:925-943` | 内置、数组、字符串接收者的参数与返回值 ABI |
| `ql-analysis` | `crates/ql-analysis/src/query.rs:3091-3110` `member_completion_items` 的 `let Ty::Item { .. } = object_ty else { return Vec::new(); }` | 内置类型接收者也返回候选 |
| `ql-fmt` | `crates/ql-fmt/src/items.rs:213-215` 已渲染三种接收者 | 无需改（`ql fmt --write` 对 `extend` 块正常：`extend   Int   {` 被规整为 `extend Int {`，方法体缩进与 `+` 两侧空格一并规整；`ql fmt` 默认只打印到 stdout，改盘要 `--write`） |

### B.2 `ql-typeck`：把内置类型纳入成员解析

三个改动点，全部在同一个函数族里：

1. `crates/ql-typeck/src/typing.rs:2502-2571` 的 `check_member`：删掉“非 `Ty::Item` 直接返回 `Ty::Unknown`”的早退，改为先查方法、再查字段、最后报未知成员。内置类型没有字段（`String` 的长度要做成方法不是字段），所以顺序不影响行为，但能让 `Ty::Array` 的 `.len` 日后要做成字段时有位置可放。
2. `crates/ql-typeck/src/typing.rs:2636-2692` 的 `select_method_target`：`object_ty` 与 `extend_block.target` 的比较已用 `compatible_with`，对 `[Int; 3]` 与 `[Int; 3]` 成立、对 `[Int; 3]` 与 `[Int; N]` 需要长度泛型可统一（阶段 3）。`MethodSource::Impl` 的扫描对 `Ty::Builtin` 要保留（`impl Int` 应当合法），`Extend` 扫描直接生效。
3. `crates/ql-typeck/src/typing.rs:2573-2582` 的 `should_report_invalid_member_receiver`：方法表未命中后不再报 ``member access is not supported on type``，改为与 enum 一致的 `unknown member`（`probe35` 的原文是 ``unknown member `is_some` on type `Maybe3```）。理由：``member access is not supported`` 是“这个类型还不支持成员访问”的临时口子，方法面放开后它只会误导用户去找编译器 bug。

签名侧不用改：`Signature::from_function`（`crates/ql-typeck/src/typing.rs:4380-4399`）已经过滤 `Param::Receiver(_)`，接收者不计入实参个数；方法调用的接收者由 MIR 侧补成第 0 个 `CallArgument`。这意味着 `arr.first()` 在 typeck 眼里是“零实参调用”，`arr.at(1)` 是“一实参调用”——`probe38` 的元组返回已经验证这条路走得通。

### B.3 `ql-mir` + `ql-codegen-llvm`：接收者 ABI

`extend Int { fn doubled(self) -> Int }` 编译失败的位置不在 typeck 而在 codegen：`receiver_param_type`（`crates/ql-codegen-llvm/src/naming.rs:558-576`）对 `FunctionRef::ExtendMethod` 返回 `lower_type(extend_block.target)`，`Ty::Item` 会在 `crates/ql-codegen-llvm/src/emitter.rs:925-943` 报“does not support ... yet”，`Ty::Builtin` 则能走到 `lower_llvm_type`。所以：

- `Ty::Builtin(i64/bool)` 接收者：直接用标量参数，无新增工作。
- `Ty::Builtin(String)` 接收者：走已有 `llvm_string_aggregate_ty()` / `string_loadable_abi_layout()`（`crates/ql-codegen-llvm/src/abi.rs` 的值布局），与按值传参的既有路径一致。
- `Ty::Array` 接收者：按聚合值传入（值与 `alloca` 的取舍见 A.3 的借用优化）。第一版不做借用优化，先按值传，并把 `[Int; N]` 的 `N` 限制在小规模；数组按值传参本身可用：`sample04_array_param.ql`（`fn total(values: [Int; 3])`）`check`/`build` 均 exit 0，运行 exit 6。
- `var self` 写回：`crates/ql-mir/src/lower.rs:1789` 需要区分接收者形态——`ReceiverKind::Mutable` 时对 `object` 取 place 地址，并在调用后把结果写回；`ReceiverKind::ReadOnly`/`Move` 维持现在取值。这一步与 task-33 是同一处代码，必须一起做，否则修改型方法一上线就是静默错值。

### B.4 哪些 API 做成方法（与 `standard-library.md` 分工）

分工：本文只定“哪些成方法、方法面遵守什么规则”；`docs/design/standard-library.md` 定“每个方法的确切签名与返回类型”。两边以“目标类型 + 方法名”为键对齐，本文不重复那张表。

判断标准三条：

1. 第一个参数是接收者本身的自由函数 → 做成方法。`stdlib/packages/core/src/lib.ql` 的 `abs_int(value)`、`clamp_int(value)`、`sign_int(value)`、`is_even_int(value)`；`stdlib/packages/array/src/lib.ql` 的 `first_array`、`last_array`、`len_array`、`contains_array`、`count_array`、`reverse_array`、`sum_int_array`/`max_int_array`/`min_int_array`/`all_bool_array`/`any_bool_array`/`none_bool_array`、`at_array_or`。
2. 接收者不是第一个参数的（构造、二元、作用于两个值的）留在自由函数：`repeat_array[T, N](value)`、`distance_to_range_int`、`lower_bound_int`；`std.option`/`std.result` 的 `some`/`none_option`/`ok`/`err` 是构造，留在自由函数。
3. 返回“可能不存在”的方法用已实测可用的 `(T, Bool)` 元组（`probe38` 验证），`Option[T]` 形态另设一个名字，避免 `.first()` 隐式依赖 `use std.option.*`。具体叫什么由 `docs/design/standard-library.md` 定。

`std.option`/`std.result` 的 `is_some`/`is_none`/`unwrap_or`/`is_ok` 是“接收者就是枚举值”的典型，应由 `extend Option[T]` 提供——这需要阶段 3 的 `extend` 块泛型（`extend Option[T]`）。

### B.5 诊断与补全

- 补全：`crates/ql-analysis/src/query.rs:3091-3110` 的 `member_completion_items` 开头 `let Ty::Item { item_id, .. } = object_ty else { return Vec::new(); }` 是唯一堵点。内置与数组接收者要复用 `MemberCompletionSource::{Impl,Extend}`（`crates/ql-analysis/src/query.rs:3107`）的现有分支，只把“按目标类型筛 `extend_block.target`”的既有遍历（`crates/ql-analysis/src/member_completion.rs:240-260` 对 `AstItemKind::Extend` 已按 `extend_block.target` 建接收者绑定）从 `Ty::Item` 放宽。
- 诊断文本新增三种：方法存在于未 `use` 的包时提示 `use std.array.*`（`probe36` 的非 `use` 场景报 ``unresolved value `some````，方法面应有对应提示）；接收者不是 place 却调 `var self` 方法；重名在声明处报 `already defined`。
- 方法值（`let f = value.doubled`，`probe37` 现在报 ``member access is not supported on type `Int```）不在第一版。原因：方法值要回答“捕获的是接收者的值还是位置”，值语义下 `let f = a.first` 会隐式复制一次 `a`，用户难看出成本；`docs/design/syntax.md:661` 已写“实例方法引用已实现”（`user.get_id` 可用），内置类型要与它对齐，等阶段 4 之后单独评估。

## C. 分步实施计划

六个阶段，每阶段都能独立验收；阶段 6 依赖 `docs/design/standard-library.md` 的最终签名表，可以最后做。

### 阶段 1：成员解析放开（`arr.first()` 通过检查）

- 改：`crates/ql-typeck`（`crates/ql-typeck/src/typing.rs` 的 `check_member`/`select_method_target`/`should_report_invalid_member_receiver`）、`crates/ql-analysis`（`crates/ql-analysis/src/query.rs` 的 `member_completion_items`）。
- 验收：`target\lead\debug\ql.exe check` 一份 `use std.array` + `extend [Int; 3] { fn total(self) -> Int }` + `values.total()` 的文件，exit 0；`probe07` 那类 `values.first()` 的报错从 ``member access is not supported`` 变为 `unknown member`（`use std.array` 后应为 exit 0）。
- 完成标志：`check` 层对 `extend` 目标为 `Ty::Builtin`/`Ty::Array`/`Ty::Builtin(String)` 的方法调用全部通过；`docs/design/syntax.md:30` 的那行“未支持”可以改写。
- 前置：无。这是唯一能立刻开工的阶段。

### 阶段 2：接收者 ABI 与内置接收者的代码生成

- 改：`crates/ql-codegen-llvm`（`crates/ql-codegen-llvm/src/naming.rs:558-576` 的 `receiver_param_type`、`crates/ql-codegen-llvm/src/emitter.rs:925-943` 的接收者参数、`crates/ql-codegen-llvm/src/abi.rs` 的数组与字符串值布局）、`crates/ql-mir`（确认 `lower_call_rvalue` 已把接收者降成第 0 个 `CallArgument`）。
- 验收：`ql build <file> --emit exe` 后运行，退出码即期望值（`extend Int { fn doubled }` → `42`；`extend [Int; 3] { fn total }` → `6`）。
- 完成标志：`check` 通过的文件能 `build` 并运行出正确结果；`Ty::Item` 的 `Holder` 之外没有新的“does not support ... yet”。
- 前置：阶段 1。

### 阶段 3：`extend` 块泛型（`extend [T; N]`、`extend Option[T]`）

- 改：`crates/ql-ast`（`crates/ql-ast/src/items.rs:194-198` 加 `generics`）、`crates/ql-hir`（`crates/ql-hir/src/node.rs:297-302` 加 `generics`）、`crates/ql-resolve`（`T` 与长度参数 `N` 进入方法体作用域）、`crates/ql-typeck`（`lower_type` 对 `Ty::Generic`、数组 `TyArrayLen::Generic`）、`crates/ql-codegen-llvm`（单态化）。
- 验收：`probe04`（`extend [T; N]`）与 `probe39`/`probe43`（方法体用 `N`）从 ``unresolved type `T``` / ``unresolved value `N``` 变为 exit 0。
- 完成标志：`extend [T; N]`、`extend Option[T]` 可声明，方法体可读 `N`、可下标 `self[index]`，泛型 struct 的 `impl` 与泛型 `extend` 都可用。
- 前置：task-12（`Vec`）——`Vec` 与 `[T; N]` 的泛型表示需要先定；泛型算术未实现（`probe11` 的 ``binary operator `+` expects numeric operands, found `T` and `T```）会卡住“泛型方法体里做 `T` 运算”的写法，例如 `extend [T; N] { fn sum(self) -> T }` 不成立；若方法只做转发（`self[0]`、`return N`）则不受影响，可以先把转发类方法放出来。

### 阶段 4：`var self` 写回与接收者形态诊断

- 改：`crates/ql-mir`（`crates/ql-mir/src/lower.rs:1789` 的 `lower_expr_to_operand` 按接收者形态切换为取 place 地址 + 写回；`crates/ql-mir/src/lower.rs:1313-1338` 的 `ExprKind::Member` 降级保持）、`crates/ql-codegen-llvm`（写回后的 SSA）、`crates/ql-typeck`（`var self` 方法对非 place 接收者报错）。
- 验收：`probe29_var_self_extend.ql` 的 `ql build` + 运行退出码从 `42` 变为 `82`；`5.bump()` 这类字面量接收者调 `var self` 方法报错，而不是静默丢弃。
- 完成标志：`var self` 的写回在 `impl` 与 `extend`（含内置目标）上一致；错误信息给出“接收者不是可写位置”。
- 前置：无硬前置（与 task-33 是同一处代码），但必须在阶段 2 之后，否则无内置接收者可测。

### 阶段 5：同名方法裁决与重载

- 改：`crates/ql-resolve`（声明处重名检查，含跨 `extend` 块）、`crates/ql-typeck`（`select_method_target` 返回多候选时按签名筛、按 `impl > extend` 排序、剩余歧义报“which overload”）。
- 验收：`probe20`（跨块同名）从“调用处 `ambiguous method`”变为“声明处重名错误”；`probe45`（同块同名）保持 ``duplicate method in extend block``；`probe21`（`impl` 与 `extend` 同名）保持 exit 0 且运行 exit 2。
- 完成标志：`arr.first()` 与 `arr.first(predicate)` 两个重载共存；`arr.first()` 只指向零参那个。
- 前置：task-28（函数重载）——方法重载解析必须与函数重载共用同一套签名匹配，否则两套规则会分叉。

### 阶段 6：标准库迁移与接口同步

- 改：`stdlib/packages/core/src/lib.ql`、`stdlib/packages/array/src/lib.ql`、`stdlib/packages/option`/`result` 的 `extend` 块；`stdlib/*/*.qi` 接口重生成。
- 验收：`ql project emit-interface stdlib --check` exit 0；每个迁移后的方法有对应的 `check` 通过示例，原自由函数名在过渡期保留（或按 `docs/design/standard-library.md` 的废弃策略处理）。
- 完成标志：`std.array` 的 `first_array`/`len_array`/`contains_array` 等有方法形态，`std.option` 的 `is_some`/`unwrap_or` 以 `extend Option[T]` 形式存在；`docs/design/standard-library.md` 的 API 表与本文的方法清单一一对应。
- 前置：阶段 1–5；`docs/design/standard-library.md` 定稿。

## D. 未决问题与已知风险

### D.1 已定但需要复述的风险

1. 值语义的复制成本：`[Int; N]` 上的 `self` 方法按值传，大数组上每次读方法都是 O(n)。缓解是 A.3 的接收者借用优化（ABI 层），它是“编译器负责的复杂工作”的新增一项，不是本设计能省的。
2. `var self` 必须先修：`probe29` 的静默丢写回是正确性缺陷，任何修改型方法上线前必须先到阶段 4。
3. 方法可见性随 `use`：`std.core` 的 `abs` 若做成方法，用户必须 `use std.core.*`——不自动全局可见。这会出现“内置类型方法感觉不像内置”的反馈，但不做特例的理由见 A.4。

### D.2 未决

- 方法值（`let f = value.doubled`）：`docs/design/syntax.md:661` 已写“实例方法引用已实现”，内置目标上要对齐到“捕获值还是捕获位置”。值语义下倾向“捕获值（隐式复制一次）”，但成本不显式，等阶段 4 后单独评估。
- `String` 的下标与迭代：`probe06` 的 ``indexing is not supported on type `String```` 与方法面没有直接关系，但 `text.split()`/`text.chars()` 要落地就得先有字符串视图类型；不在本设计范围，需要在 `docs/design/standard-library.md` 的 `std.string` 部分单独定。
- `extend` 的孤儿规则：跨包给别人的类型加方法要不要限制（Rust 的 orphan rule）？当前 `use` 即可 `extend`，不做限制。代价是两个包给同一类型加同名方法时，重名裁决落不到“声明处”（编译期看不到彼此），可能需要按“包内先声明者优先 + 冲突报错”再定。
- 泛型算术（`probe11`）：`extend [T; N] { fn total(self) -> T }` 需要 `T` 的 `+`，这是独立缺口，不属本设计但会限制方法集的上限。
