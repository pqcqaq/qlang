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
- 指针：`*T`、`*const T`
- 可调用：`(A, B) -> C`
- 底类型：`Never`

集合定义在 `crates/ql-resolve/src/binding.rs` 的 `BuiltinType`。`crates/ql-typeck/src/types.rs` 的 `Ty` 另加数组、元组、指针、`TaskHandle` 与可调用。

指针只有类型与声明，没有解引用语法：`*p` 报 `expected expression`。

`Never` 只作返回类型。分支合流不把 `Never` 当子类型，与 `Int` 混用报分支类型不一致。

切片 `Slice[T]` 未实现：`Ty` 无对应变体，实测 `Slice[Int]` 报 ``unresolved type `Slice` ``。这是目标，不是现状。

## 标准代数类型

结论：`Option[T]` 与 `Result[T, E]` 是普通包，不是语言核心代数类型。设计意图仍是让两者进入核心。

两者由 `std.option` / `std.result` 提供，公开面是 `some`、`none_option`、`is_some`、`unwrap_or`、`ok`、`err`、`is_ok`、`ok_or`、`to_option` 等泛型函数。concrete 的 `IntOption` 等类型已从 stdlib 删除。

没有自动 prelude：使用前要显式 `use std.option`。`none` 是关键字，可作缺失值字面量。

stdlib 是普通 workspace：`stdlib/qlang.toml` 列出 5 个包，用本地路径依赖。没有 registry，也没有自动注入。

## 可调用值

结论：`(A, B) -> C` 是唯一函数类型写法。`fn(A, B) -> C` 在类型位置报 `expected identifier path segment`。

顶层函数与闭包都能赋给可调用类型，闭包经可调用类型调用可生成 IR。

### 规则

实例方法引用不作为 P0 语法糖。

## 元组与多值返回

结论：多返回值统一按元组处理，不引入额外的“多返回参数”实体。解构、模式匹配与泛型都复用元组。

实测 `fn two() -> (Int, Int)` 配 `let (a, b) = two()` 可用。语义明确的多个值宜用具名 `struct`。

## 泛型与约束

结论：参数化泛型与 trait 约束已落地。

- 泛型参数写在 `[]`，支持类型参数与长度泛型：`fn identity[T](value: T) -> T`、`repeat_array[T, N](value: T) -> [T; N]`
- 复杂约束放 `where`
- 调用点不写类型实参，靠推断

实测 `identity[Int](1)` 被当成索引访问并报错。长度泛型 `N` 可在函数体内作 `Int` 读取，`return N` 生成 `store i64 3`。

trait 方法在 `check` 阶段可用；生成代码时 `Int` 上报 ``member access is not supported on type `Int` ``，struct 上可走通。

期望类型上下文是工作项，属目标。完整泛型单态化与泛型 alias lowering 未完成，见[当前支持基线](/roadmap/current-supported-surface)。

## trait / protocol

结论：只有静态分发落地。

trait 用于静态分发与能力约束。object-safe 动态分发未实现：类型检查器里没有 `dyn` 与 object-safe 概念。trait 自动派生与 orphan rule 也未实现。

## 推断策略

结论：推断只减少样板，不制造谜语。局部变量允许推断，公共 API 的返回值尽量显式，跨模块的复杂泛型尽量显式。

## 可空性

结论：Qlang 不采用默认 `null` 模型。

缺失值用 `Option[T]`，字面量是 `none`。FFI 边界把空指针转成受控类型：未实现，目前靠手写 `extern "c"` 指针参数。

## 流敏感与保真推断

结论：方向保留，类型收窄未实现。

目标是 `if`、`match`、`guard` 与提前返回后的事实进入类型检查，可空类型在非空判断后收窄，判别字段驱动安全访问。

现状只有控制流合流：`ControlFlowSummary` 只记 `falls_through`、`returns`、`breaks`、`continues`，用于判断函数体是否保证返回。if 分支与尾表达式要求类型合流。固定数组下标与布尔索引的收窄在 `ql-borrowck`，与类型检查器无关。`is` 只是词法关键字，没有 parser 产生式，`if value is Foo` 报语法错误。

## 效果边界

结论：P0 只显式化 `unsafe`、`async`、`ffi` 三类边界。

- `unsafe`：`unsafe {}` 已门控裸指针的解引用与取地址，块外使用报 `dereferencing a raw pointer requires an `unsafe` block`
- `async`：`async fn`、`await`、`spawn`、`for await` 已落地
- `ffi`：`extern "c"` 声明与导出已落地

后续再扩 `throws`、`Send` / `Sync` 与 `io` / `alloc` / `blocking`。效果系统整体未支持，见[当前支持基线](/roadmap/current-supported-surface)。

## 红线

- 不引入默认动态类型
- 不允许隐式缩窄转换
- 不提供破坏布局可预测性的隐藏装箱
- 不用“神奇协变/逆变捷径”替代清晰规则
- 不让结构类型代替名义类型
