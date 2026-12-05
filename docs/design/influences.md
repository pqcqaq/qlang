# 跨语言借鉴

## 目标

结论：吸收 Kotlin、Go、TypeScript 已验证的工程经验，不搬历史包袱。

- Kotlin 的开发者友好性
- Go 的工具链纪律与工程直白性
- TypeScript 的流式类型分析与大项目组织能力

每节先写借鉴点，再写落地状态。能力清单见[当前支持基线](/roadmap/current-supported-surface)。

## 从 Kotlin 借什么

### 1. Smart cast / 流敏感类型收窄

结论：设计目标保留，未实现。

目标形态是 `if x != none` 后分支内视为非空、`if value is Foo` 后收窄为 `Foo`、`match` 与提前 `return` 后收窄信息继续有效。

现状：`is` 只是词法关键字，parser 没有产生式，`if m is Msg.Text` 报 ``expected `{` to start block``。

已落地的是另外三件事：

- if 分支与尾表达式类型必须合流
- 提前 `return` 参与返回路径分析
- 布尔字面量与固定数组下标参与可达性判断

### 2. Data class 风格的数据建模

结论：语法已接受，语义未实现。

`data struct` 能解析，`is_data` 标记保留到 HIR，类型检查器不读这个标记。自动派生 `Eq` / `Hash` / `Debug`、`copy(...)`、解构增强、内建结构相等都未实现。

实测：`a.copy(x: 2)` 报 ``unknown member `copy` ``。聚合 `a == b` 能过 check，build 阶段报后端只支持整数、浮点、布尔与字符串比较。

### 3. 扩展方法

结论：模块级 `extend` 已落地，成员方法优先。

- `extend Type { ... }` 可解析、可检查、可生成代码
- 同名时 `impl` 方法优先于 `extend`，冲突有专门诊断
- 支持延迟解析的类型路径与块内方法调用（早期块内 `async` 方法已随 S2 删除）

原文的“扩展方法必须显式导入”今天有对应门控：跨包的 `extend` 方法要 `use` 到才可见，不 import 报 `unknown member`（2026-12-02 实测：跨包 `extend String` 的 `size` 在 `use dep.String.size` 后可用，去掉 `use` 后报 `unknown member`；回归测试 `crates/ql-cli/tests/project_run_dependency_builtin_extend_methods.rs:72-76`、`project_test_current_package_builtin_extend_methods.rs:205-217`）。

### 4. 命名参数和默认参数

结论：命名参数已落地，函数默认参数未实现。

- 命名传参可用：`shift(delta: 2, value: 3)`
- `struct` 字段可声明默认值
- 省略带默认值的字段时 `ql check` 通过，但 `ql build` 在 LLVM 后端生成聚合处 panic（`prepared struct aggregate at ... should provide every declared field`，`crates/ql-codegen-llvm/src/renderer.rs:7028-7029`）；默认值填充未接通
- 函数签名不支持 `port: Int = 8080`，报参数列表解析错误

## 从 Go 借什么

### 1. 工具链单一真相源

结论：单一 `ql` 入口已落地，能力面比参照物窄。

只有官方 `ql fmt`，没有第二套格式化器。构建、运行、测试、项目与接口产物都走 `ql` 子命令。没有 `ql doc`，也没有 `ql bench`。

### 2. 小接口哲学

结论：原则保留，标准库还没有能力 trait 层。

方向是小 trait 优先、能力 trait 优先于上帝接口，参照 `Reader`、`Writer`、`Hasher` 建模。现状：`stdlib/packages/*` 里没有 `trait` 声明，公开面是泛型函数。

### 3. `defer` 和资源清理直觉

结论：`defer` 已落地，闭环还差析构与取消语义。

`defer expr` 进 HIR 与 MIR，按 cleanup 顺序生成代码。与析构模型、`unsafe` 资源包装、异步取消的兼容仍是设计目标。

### 4. 包与项目组织纪律

结论：包与项目纪律已落地，`bench` / `doc` 不在列。

包名短、小写、语义明确。`ql test` 是一等入口。`ql bench` 与 `ql doc` 尚未提供。

### 5. 取消与上下文传播

结论：仅停留在设计方向。

取消原因、超时与上下文传播没有语言面语法。运行时契约里没有取消钩子，`async let`、`select`、`timeout` 都还不能解析。详见[并发模型](/design/concurrency)。（S2 起 `async let` / `for await` 已不在语言表面，相关能力留给 `scope` / `Task.cancel`。）

## 从 TypeScript 借什么

### 1. 控制流驱动的类型收窄

结论：方向保留，判别联合收窄未实现。

目标是基于 `match` 与 `if` 的分支收窄、标签联合与判别字段驱动的推导、更积极的空值传播。

现状：非穷尽 `match` 报诊断，带动态 `guard` 的臂不计入覆盖；`is` 收窄不可用。

### 2. `satisfies` 操作符

结论：未实现。

设计意图是保留具体推断结果的同时校验形状约束，设想写法是表达式后接 `satisfies Type`。`satisfies` 只是词法关键字，parser 没有产生式，仓库里也没有匿名对象字面量。

目前只能用显式类型标注表达同一意图：

```ql
let config: ServerConfig = ServerConfig {
    host: "127.0.0.1",
    port: 8080,
}
```

### 3. 项目引用与接口声明产物

结论：`.qi` 接口产物已落地。

工作区成员通过 `references` 显式引用。`ql project emit-interface` 输出公共 API 元数据 `.qi`。下游分析只读 `.qi` 取依赖符号，缺失时报 `InterfaceNotFound`。LSP 的 `documentLink` 指向该文件。

### 4. 编辑器体验前置

结论：编译器与 LSP 已共用语义层。

`crates/ql-analysis` 同时服务 `ql` 与 `qlsp`，补全、跳转、rename、diagnostics 来自同一查询入口。

## Qlang 最终吸收的增强点

结论：八条方向里两条落地、三条部分落地、三条仍是设计。

| # | 方向 | 状态 |
| --- | --- | --- |
| 1 | 流敏感类型收窄 | 未实现 |
| 2 | `data struct` 与 `copy(...)` | 仅语法接受 |
| 3 | 命名参数、默认参数、扩展方法 | 命名参数与 `extend` 已落地，其余未实现 |
| 4 | 单一官方工具链与统一格式化 | 已落地 |
| 5 | 小 trait 哲学 | 原则保留，标准库无 trait |
| 6 | async 取消上下文模型 | 未实现（S2 已删除 `async` 表面；取消由 `Task.cancel()` 提供） |
| 7 | `satisfies` 操作符 | 未实现 |
| 8 | project references 与 `.qi` 接口产物 | 已落地 |

## 明确不借什么

- 不借 Kotlin 的重 DSL 倾向作为默认写法
- 不借 Go 的弱表达性错误模型，Qlang 坚持 `Result`
- 不借 TypeScript 的结构类型默认化与过度宽松可选性
- 不借任何削弱 ABI 稳定性与内存模型清晰度的动态特性
