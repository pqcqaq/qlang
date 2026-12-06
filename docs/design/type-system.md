# 类型系统

## 设计目标

结论：类型系统同时服务四类需求。

1. 业务代码不啰嗦
2. 系统代码有约束
3. 给 lowering 与优化留清晰边界
4. 给 LSP 与重构工具稳定信息

本页只写设计意图与缺口，能力全景见[当前支持基线](/roadmap/current-supported-surface)。

## 核心类型

结论：基础类型、数组、元组、结构、指针与可调用类型已落地。

- 基础：`Bool`、`Int`、`UInt`、定宽整数与浮点、`Char`、`String`、`Bytes`、`Void`
- 复合：`[T; N]`、`(A, B)`、`struct`、`enum`
- 指针：`*T`、`*const T`、`*mut T`
- 可调用：`(A, B) -> C`
- 底类型：`Never`（只能作函数返回类型，见下）

集合定义在 `crates/ql-resolve/src/binding.rs` 的 `BuiltinType`。`crates/ql-typeck/src/types.rs` 的 `Ty` 另加数组、元组、指针、`TaskHandle` 与可调用。

指针类型 `*T`、`*const T`、`*mut T` 都已可声明，`*p` 解引用与 `&x` 取地址也已落地，两者都要求在 `unsafe {}` 里：块外 `&x` 报 `taking the address of a value requires an `unsafe` block`，块外 `*p` 报 `dereferencing a raw pointer requires an `unsafe` block`。

取地址只接受有槽位的 place：局部绑定、参数、`self`，以及由它们投影出的字段或元素（`&holder.value`、`&values[i]`、`&outer.inner.value`，**实测于 2026-12-03**），其它表达式报 `cannot take the address of this expression; only local bindings, and fields or elements projected from them, can be borrowed into a raw pointer`（判定在 `crates/ql-typeck/src/typing.rs` 的 `address_of_place`，`Local` / `Param` / `SelfValue` 起点加 `address_of_index_place` 的元素判定）。投影出的指针 const 性随**基绑定**：`var` 基出 `*mut T`，`let` 基与参数出 `*const T`。解引用只对指针成立，`*number`（`number` 是 `Int`）报 `cannot dereference `Int`; only raw pointers can be dereferenced`。

`*p = v` 指针写穿同样落地，但只对 `*mut T` 成立：对 `*const T` 写报 `cannot write through a `*const` pointer; it was not declared `*mut``，块外写报 `writing through a raw pointer requires an `unsafe` block`。指针算术与比较也在 `unsafe` 门控内，块外分别报 `raw pointer arithmetic requires an `unsafe` block` 与 `comparing raw pointers requires an `unsafe` block`。`*mut T` 可赋值给 `*const T`，反向不行（`let w: *mut Int = read_only` 报类型不匹配）。

实测可跑通的组合：`var value: Int = 8`、`let writable: *mut Int = unsafe { &value }`、`let read_only: *const Int = unsafe { &value }`、`let copy: Int = unsafe { *read_only }`、`unsafe { *writable = 42 }`、`let missing: *const Int = none`、`let is_null: Bool = writable == none`。这段 `ql check` 通过，`ql build --emit exe` 后运行返回 42。

`Never` 是底类型，只能作函数返回类型：`fn boom() -> Never` 的函数体可以只有一条 `exit(code);`（`extern "c" fn exit(code: Int) -> Never` 声明），不需要任何回到值的分支；调用方在 `-> Int` 函数里把这次调用当语句写，`if` 的另一支返回时分支合流取 `Int`。实测 `fn pick(value: Int) -> Int { if value > 0 { return value } fail(3) }` 通过 `ql check`，`ql build --emit exe` 后走到 `fail(3)` 时退出码 3、走到 `return value` 时返回正常值。`Never` 作参数类型或字段类型报 `` `Never` cannot be used as a parameter type `` / `` `Never` cannot be used as a field type ``。一个没有 `-> Never` 的 `extern "c" fn exit(code: Int)` 仍报 ``expected `Never`, found `Void` ``，所以库作者要写 `-> Never`。

切片 `Slice[T]` 未实现：`Ty` 无对应变体，实测 `Slice[Int]` 报 ``unresolved type `Slice` ``。这是目标，不是现状。

## 标准代数类型

结论：`Option[T]` 与 `Result[T, E]` 是普通包，不是语言核心代数类型。设计意图仍是让两者进入核心。

两者由 `std.option` / `std.result` 提供，公开面是 `some`、`none_option`、`is_some`、`unwrap_or`、`is_ok`、`ok_or`、`to_option`、（`Result` 侧另有 `is_err` 等）泛型函数；**没有** `ok` / `err` 自由构造函数（2026-12-02 实测：`Result` 包的 12 个 `pub fn` 名单里没有这两项），构造 `Result` 用 `Result.Ok(..)` / `Result.Err(..)` 变体路径。concrete 的 `IntOption` 等类型已从 stdlib 删除。

没有自动 prelude：使用前要显式 `use std.option`。`none` 是关键字，但它只是裸指针的空值（出现在 `Ty::Pointer` 上下文里），不是 `Option` 的缺失值字面量：把 `none` 拿去当 `Option[Int]` 用报 ``none` is only supported as a raw pointer value, found `std.option.Option[Int]``。`Option` 的空值写 `Option.None` 或 `none_option()`。

stdlib 是普通 workspace：`stdlib/qlang.toml` 列出 17 个成员 = 16 个包（`core`、`option`、`result`、`array`、`test`、`string`、`io`、`memory`、`strconv`、`hashmap`、`out`、`input`、`task`、`chan`、`atomic`、`thread`）+ `examples/starter`（实测于 2026-12-06），用本地路径依赖。没有 registry，也没有自动注入。

## 可调用值

结论：`(A, B) -> C` 是唯一函数类型写法。`fn(A, B) -> C` 在类型位置报 `expected identifier path segment`。

顶层函数与闭包都能赋给可调用类型，闭包经可调用类型调用可生成 IR。

### 规则

实例方法引用可用：取 `u.get` 得到一个可调用的值，再 `f()` 调用。实测 `let f = u.get; return f()` 走 `ql run` 返回 42（2026-12-02）。

## 元组与多值返回

结论：多返回值统一按元组处理，不引入额外的“多返回参数”实体。解构、模式匹配与泛型都复用元组。

实测 `fn two() -> (Int, Int)` 配 `let (a, b) = two()` 可用。语义明确的多个值宜用具名 `struct`。

## 泛型与约束

结论：参数化泛型与 trait 约束已落地。

- 泛型参数写在 `[]`，支持类型参数与长度泛型：`fn identity[T](value: T) -> T`、`repeat_array[T, N](value: T) -> [T; N]`
- 复杂约束放 `where`
- 调用点不写类型实参，靠推断

实测 `identity[Int](1)` 被当成索引访问并报错。长度泛型 `N` 可在函数体内作 `Int` 读取，`return N` 生成 `store i64 3`。

trait 方法在 `check` 阶段可用。类型检查器在成员查找里同时看 `impl` 方法、`extend` 方法，以及 trait 自带函数体的默认方法——`impl Trait for Type` 没重述默认方法时，`value.method()` 依然解析成功（2026-12-02）。生成代码时内置类型上只能走 `extend`（`extend Int` 的 `3.double()` 端到端可用），struct 上 `impl` 与 `extend` 都可走通。后端只发射 receiver 类型是具体 `impl`/`extend` 目标的方法，所以带函数体的 trait 方法在构造代码前会被复制成所实现类型上的 `extend` 块，`ql check` 与 `ql build` 因而看到同一份代码。

泛型体里的成员查找按上界解析：`[T: Named]` 的 `value.name()` 解析到 `Named` 声明的方法，`value` 的具体类型在 `ql check` 阶段不必已知；这样 `ql check` 不会为一个最终构建不出来的程序亮绿灯。实参类型未实现上界时，调用点报 `type `X` does not implement `Named`, which the bound on `T` requires`。

期望类型上下文是工作项，属目标。完整泛型单态化未完成，见[当前支持基线](/roadmap/current-supported-surface)。

类型别名按实参展开：非 opaque 的 `type` 在成员访问、方法接收者、下标与下标赋值投影上透明，泛型别名 `type Pair[T] = (T, T)` 的 `Pair[Int]` 可以赋值和下标；别名环报一条 `cyclic type alias` 诊断，不再被深度上限静默截断。同一展开也施加于 LLVM 后端的类型分派点：`transparent_backend_value_ty` 对字段投影、`match` 的检测索与解构、别名泛型 `struct` 的字面量与标注都带上参数替换；`opaque type` 不展开，仍然是名义类型。

## trait / protocol

结论：只有静态分发落地。

trait 用于静态分发与能力约束。object-safe 动态分发未实现：类型检查器里没有 `dyn` 与 object-safe 概念。trait 自动派生与 orphan rule 也未实现。

跨包的 trait 实现尚未桥接：接口产物只记录 `impl` 块里的 `pub` 方法，`impl Trait for DepType` 里非 `pub` 的方法（trait 方法通常不写 `pub`）不会进 `.qi`；消费方也还推不出"我用到的方法需要哪些具体类型"，所以跨包按 `[T: DepTrait]` 调用依赖包类型上的 trait 方法仍会报 `unknown member`。这是 `ql check` 通过、`ql build` 失败的一处已知缺口。

## 推断策略

结论：推断只减少样板，不制造谜语。局部变量允许推断，公共 API 的返回值尽量显式，跨模块的复杂泛型尽量显式。

## 可空性

结论：Qlang 不采用默认 `null` 模型。

缺失值用 `Option[T]`，空值写 `Option.None` 或 `none_option()`，不是 `none`——`none` 只作裸指针的空值（见上）。FFI 边界把空指针转成受控类型：未实现，目前靠手写 `extern "c"` 指针参数。

## 流敏感与保真推断

结论：方向保留，类型收窄未实现。

目标是 `if`、`match`、`guard` 与提前返回后的事实进入类型检查，可空类型在非空判断后收窄，判别字段驱动安全访问。

现状只有控制流合流：`ControlFlowSummary` 只记 `falls_through`、`returns`、`breaks`、`continues`，用于判断函数体是否保证返回。if 分支与尾表达式要求类型合流。固定数组下标与布尔索引的收窄在 `ql-borrowck`，与类型检查器无关。`is` 只是词法关键字，没有 parser 产生式，`if value is Foo` 报语法错误。

## 效果边界

结论：P0 只显式化 `unsafe`、`ffi` 两类边界。

- `unsafe`：`unsafe {}` 已门控裸指针的解引用（`*p`）、取地址（`&x`）、写穿（`*p = v`）、指针算术与指针比较。块外使用报 `dereferencing a raw pointer requires an `unsafe` block`、`taking the address of a value requires an `unsafe` block`、`writing through a raw pointer requires an `unsafe` block`、`raw pointer arithmetic requires an `unsafe` block`、`comparing raw pointers requires an `unsafe` block`
- `async`：`async fn`、`await`、`spawn`、`for await` 已于 S2 删除，旧写法现在只报迁移诊断
- `ffi`：`extern "c"` 声明与导出已落地

后续再扩 `throws`、`Send` / `Sync` 与 `io` / `alloc` / `blocking`。效果系统整体未支持，见[当前支持基线](/roadmap/current-supported-surface)。

## 包的公开面与可见性

结论：包不得导出提及了本包未导出类型的公开面，这条在产出接口时检查。

`.qi` 是另一个包唯一能编译到的东西，所以它写出来的每个类型名都必须从那边解析得到。包内不写 `pub` 声明一个类型、只在包内使用，是合法的；一旦某个公开项提及它，`.qi` 里就会出现一个消费者永远解析不到的类型名。此前这个泄漏由后端暴露：消费者照字面量构造依赖里的私有 `struct Guard`，得到的是 ``could not resolve the struct type for this aggregate value``（LLVM IR 后端），指向 `Guard { … }` 这一处用法，离真正原因很远；公开结构体的字段提及私有类型（`pub struct Outer { opaque inner: Inner }`）更绕一层，消费者拿到的是生成出来的 `.qi` 里的 ``unresolved type `Inner` ``——那是个消费者从没写过的文件。

规则：包不得导出提及了本包未导出类型的公开面。检查点放在接口产出（`crates/ql-cli/src/project_interfaces/emission.rs` 的逐文件循环，判定在 `crates/ql-project/src/interface_visibility.rs` 的 `module_interface_violations`），按源文件作用域做：Qlang 的每个 `.ql` 都是独立作用域，跨文件引用类型本来就报 ``unresolved type``，所以「导出」的单位就是单文件，与 `.qi` 一个来源段一一对应。检查覆盖面是公开函数签名（参数、返回、`where`）、公开常量与静态类型、公开结构体字段、公开枚举变体载荷、公开 trait 的方法、公开类型别名目标、`extern` 块里的函数，以及带 `pub` 方法的 `impl` / `extend` 块的接收者与目标类型；泛型参数与 `use` 进来的名字不算，它们各自有归属。

类型没导出的包不写出 `.qi`：报错后按既有的 `SourceFailure` 路径失败，不留半成品档案给消费者加载。私有类型在自己包内照旧可用——内部构造函数、私有函数返回它、只带析构的 `impl Drop`（析构实现本来就不带 `pub`，它发布的是「这个值有析构」这件事，不是可调用面）都不触发。

实测，依赖只有私有 `struct Guard` 与 `pub fn make_guard(addr: *mut Int) -> Guard`，`ql project emit-interface dep/qlang.toml` 失败：

```
error: dep/src/lib.ql:5:38: struct `Guard` is private to package `dep` and cannot appear in the interface of public function `make_guard`
  pub fn make_guard(addr: *mut Int) -> Guard {
                                       ^^^^^
  struct Guard {
         ^^^^^ `Guard` is declared here
  note: a package publishes only the types it declares `pub`; mark `Guard` `pub`, or keep it out of every public signature
error: `ql project emit-interface` found 1 failing source file(s)
note: failing package manifest: dep/qlang.toml
hint: rerun `ql project emit-interface dep/qlang.toml` after fixing the package sources
```

消费者一侧同一份报告经 `ql check --sync-interfaces app/qlang.toml` 原样打印，不再是后端或 `.qi` 解析的错误。诊断码 `interface-private-type`。

## 红线

- 不引入默认动态类型
- 不允许隐式缩窄转换
- 不提供破坏布局可预测性的隐藏装箱
- 不用“神奇协变/逆变捷径”替代清晰规则
- 不让结构类型代替名义类型
